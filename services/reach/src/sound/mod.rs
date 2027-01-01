//! Sound that goes to another device, or comes from there. PipeWire does everything with sound, and we carry its packets.
//!
//! There are two kinds: playing here what another device plays, and using its microphone. Whoever wants either opens the stream.

pub mod conf;
mod jitter;
pub mod run;

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use byo::Prop;
use byo_kit::alert::Alert;
use byo_kit::out::{flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};
use byo_kit::tr;
use byo_peers::Backoff;

use crate::messages::{Codec, Tune, encode};
use crate::outside::With;
use crate::peers::{Error, Info, Link, Service, Who};
use conf::{Config, Part, packet_time};
use jitter::{Jitter, Packet};
use run::{Event, Program};

pub const APP: &str = "org.byo.Trackpad";
const NOTHING: [Prop; 0] = [];

/// How often whoever takes the sound says that it is still there
const PULSE: u64 = 1000;
/// Without that for so long, nobody hears anything.
const SILENT: u64 = 2000;
/// After that, people have found something else to listen with.
const GONE: u64 = 30_000;
/// How long someone has to answer whether their microphone may be used
const ANSWERING: u64 = 60_000;
/// Seconds between two tries
const PAUSES: [u64; 5] = [0, 1, 2, 5, 10];
/// If the way takes so long, more has to be kept ready.
const FAR: f64 = 50.0;

const MOST: usize = 8;

/// Programs have numbers, so that what one says at its end isn't taken for the next.
static NEXT_PROGRAM: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Play,
    Microphone,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Play => "play",
            Self::Microphone => "microphone",
        }
    }

    pub fn of(name: &str) -> Option<Self> {
        [Self::Play, Self::Microphone]
            .into_iter()
            .find(|k| k.name() == name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Connecting,
    /// Someone is asked, here or there.
    Asking,
    On,
    /// It was on, and nobody answers any more.
    Lost,
}

impl State {
    fn word(self) -> &'static str {
        match self {
            Self::Connecting => "connecting",
            Self::Asking => "asking",
            Self::On => "on",
            Self::Lost => "lost",
        }
    }
}

struct Tunnel {
    /// Of its object
    number: u64,
    stream: u64,
    who: Who,
    kind: Kind,
    /// We have opened it.
    is_ours: bool,
    link: Option<Link>,
    program: Option<(u64, Box<dyn Program>)>,
    codec: Codec,
    /// What whoever takes the sound keeps ready
    latency: u32,
    info: Info,
    state: State,
    jitter: Option<Jitter>,
    /// When the other side was heard of last, and we have told them something
    heard: u64,
    told: u64,
    lost: Option<u64>,
    backoff: Backoff,
    /// Since when it works
    since: Option<u64>,
    again: Option<u64>,
    until: Option<u64>,
    /// What we have paused, as nobody would have heard it
    paused: Vec<String>,
    /// What is in the object
    shown: Vec<Prop>,
}

impl Tunnel {
    fn new(number: u64, stream: u64, who: Who, kind: Kind, is_ours: bool, now: u64) -> Self {
        Self {
            number,
            stream,
            who,
            kind,
            is_ours,
            link: None,
            program: None,
            codec: Codec::Opus,
            latency: 60,
            info: Info::default(),
            state: State::Connecting,
            jitter: None,
            heard: now,
            told: now,
            lost: None,
            backoff: Backoff::with(&PAUSES),
            since: None,
            again: None,
            until: None,
            paused: Vec::new(),
            shown: Vec::new(),
        }
    }

    /// Whether the sound begins here
    fn gives(&self) -> bool {
        (self.kind == Kind::Play) == self.is_ours
    }

    fn part(&self) -> Part {
        match (self.kind, self.is_ours) {
            (Kind::Play, true) => Part::Loudspeakers,
            (Kind::Play, false) => Part::Play,
            (Kind::Microphone, true) => Part::Microphone,
            (Kind::Microphone, false) => Part::Record,
        }
    }

    fn tell(&mut self, tune: &Tune, now: u64) {
        self.told = now;
        if let Some(link) = &self.link {
            link.send(encode(tune));
        }
    }

    /// From when something is played until one hears it
    fn delay(&self) -> u32 {
        let way = (self.info.rtt / 2.0).clamp(0.0, 1000.0) as u32;
        self.latency + packet_time(self.codec) + way
    }

    fn id(&self) -> String {
        format!("sound{}", self.number)
    }

    /// Start its program, or start it again with other settings.
    fn run(&mut self, with: &mut With) -> bool {
        self.program = None;
        let number = NEXT_PROGRAM.fetch_add(1, Ordering::Relaxed);
        let config = Config {
            part: self.part(),
            number,
            device: self.who.device.clone(),
            label: self.who.name.clone(),
            codec: self.codec,
            latency: self.latency,
        };
        self.jitter = (!self.gives()).then(|| Jitter::new(self.latency));
        match with.outside.start(&config) {
            Ok(program) => self.program = Some((number, program)),
            Err(e) => tracing::warn!("no sound: {e}"),
        }
        self.program.is_some()
    }

    /// Someone else wants it, and may have it.
    fn begin(&mut self, with: &mut With) {
        self.until = None;
        if !self.run(with) {
            return self.tell(&Tune::Failed, with.now);
        }
        self.state = State::On;
        let latency = self.latency;
        self.tell(&Tune::Ready { latency }, with.now);
        self.show(with.page);
    }

    fn show(&mut self, page: &mut Page) {
        let mut props = vec![
            val("device", self.who.device.as_str()),
            val("name", self.who.name.as_str()),
            val("kind", self.kind.name()),
            val("state", self.state.word()),
        ];
        if self.state == State::On {
            // The network is never quite the same, and nobody has to hear of each millisecond.
            let delay = self.delay().next_multiple_of(10);
            props.push(val("latency", delay.to_string()));
        }
        if self.is_ours {
            props.push(flag("ours"));
        }
        if props != self.shown {
            page.put("sound-link", &self.id(), &props);
            self.shown = props;
        }
    }
}

/// All sound that goes somewhere
#[derive(Default)]
pub struct Sounds {
    all: Vec<Tunnel>,
    next: u64,
}

impl Sounds {
    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn at(&self, stream: u64) -> Option<usize> {
        self.all.iter().position(|t| t.stream == stream)
    }

    pub fn has(&self, stream: u64) -> bool {
        self.at(stream).is_some()
    }

    /// What people should see: who plays something here, or listens
    pub fn signs(&self) -> Vec<String> {
        let others = self
            .all
            .iter()
            .filter(|t| !t.is_ours && t.state == State::On);
        let sign = |t: &Tunnel| match t.kind {
            Kind::Play => tr!("“{device}” is playing sound here", device = t.who.name),
            Kind::Microphone => tr!("“{device}” is using the microphone", device = t.who.name),
        };
        others.map(sign).collect()
    }

    // -- What someone here wants ----------------------------------------------------------

    /// Returns its object, or a word for why not, with a text for people.
    pub fn start(
        &mut self,
        device: &str,
        kind: Kind,
        props: &[Prop],
        with: &mut With,
    ) -> Result<String, (&'static str, String)> {
        let Some(found) = with.world.device(device) else {
            return Err(("unknown", tr!("This device isn’t known.").into()));
        };
        if let Some(problem) = with.outside.sound_problem() {
            return Err(("not-supported", problem.into()));
        }
        let is_same = |t: &&Tunnel| t.is_ours && t.who.device == device && t.kind == kind;
        if let Some(old) = self.all.iter().find(is_same) {
            return Ok(old.id());
        }
        if self.all.len() >= MOST {
            return Err((
                "busy",
                tr!("Too many devices are connected for sound.").into(),
            ));
        }
        let is_far = found.way != "local";
        if is_far && with.world.is_metered() && !has(props, "anyway") {
            let text = tr!("Sound may use a lot of data, and this network is metered.");
            return Err(("metered", text.into()));
        }
        let wanted = match get(props, "profile") {
            Some("music") => 200,
            Some("cable") => 20,
            _ => 60,
        };
        let stream = with
            .passes
            .ask(device, Service::Sound, kind.name(), with.page);
        let who = Who {
            device: device.to_owned(),
            name: found.name,
            is_own: found.is_own,
            ..Who::default()
        };
        let mut tunnel = Tunnel::new(self.number(), stream, who, kind, true, with.now);
        tunnel.latency = jitter::first(wanted, is_far || found.rtt.is_some_and(|r| r > FAR));
        tunnel.show(with.page);
        let id = tunnel.id();
        self.all.push(tunnel);
        Ok(id)
    }

    /// Someone here has had enough of it. Returns whether there was one.
    pub fn end(&mut self, id: &str, page: &mut Page, now: u64) -> bool {
        let found = self.all.iter().position(|t| t.id() == id);
        if let Some(at) = found {
            self.remove(at, None, page, now);
        }
        found.is_some()
    }

    /// End all that others do here, or everything.
    pub fn stop(&mut self, is_all: bool, page: &mut Page, now: u64) {
        while let Some(at) = self.all.iter().position(|t| is_all || !t.is_ours) {
            self.remove(at, None, page, now);
        }
    }

    /// `why` is only shown if someone here has wanted it.
    fn remove(&mut self, at: usize, why: Option<String>, page: &mut Page, now: u64) {
        let mut tunnel = self.all.remove(at);
        tunnel.tell(&Tune::Stopped, now);
        if !tunnel.shown.is_empty() {
            page.remove("sound-link", &tunnel.id());
        }
        if tunnel.until.is_some() {
            page.remove("alert", &format!("ask-{}", tunnel.id()));
        }
        if let Some(why) = why.filter(|_| tunnel.is_ours) {
            let name = &tunnel.who.name;
            let summary = match tunnel.kind {
                Kind::Play => tr!("Sound isn’t playing on “{name}”", name),
                Kind::Microphone => tr!("The microphone of “{name}” isn’t available", name),
            };
            let note = [
                val("app", tr!("Sound")),
                val("app-id", APP),
                val("summary", summary),
                val("body", why),
                flag("transient"),
            ];
            page.put("notification", "sound-note", &note);
        }
    }

    // -- Streams -----------------------------------------------------------------------------

    pub fn asking(&mut self, stream: u64, page: &mut Page) {
        if let Some(at) = self.at(stream) {
            self.all[at].state = State::Asking;
            self.all[at].show(page);
        }
    }

    pub fn open(&mut self, stream: u64, link: Link, with: &mut With) {
        let Some(at) = self.at(stream) else {
            return;
        };
        let tunnel = &mut self.all[at];
        tunnel.link = Some(link);
        tunnel.heard = with.now;
        tunnel.state = State::Connecting;
        let (codec, latency) = (tunnel.codec, tunnel.latency);
        tunnel.tell(&Tune::Start { codec, latency }, with.now);
        tunnel.show(with.page);
    }

    /// Another device wants something. If it is nothing that we know, the link ends here.
    pub fn incoming(&mut self, stream: u64, who: Who, kind: Option<Kind>, link: Link, now: u64) {
        let Some(kind) = kind.filter(|_| self.all.len() < MOST) else {
            return;
        };
        let mut tunnel = Tunnel::new(self.number(), stream, who, kind, false, now);
        tunnel.link = Some(link);
        self.all.push(tunnel);
    }

    pub fn info(&mut self, stream: u64, info: Info, page: &mut Page) {
        if let Some(at) = self.at(stream) {
            let tunnel = &mut self.all[at];
            tunnel.info = info;
            if !tunnel.shown.is_empty() {
                tunnel.show(page);
            }
        }
    }

    pub fn packet(&mut self, stream: u64, data: &[u8], with: &mut With) {
        let Some(at) = self.at(stream) else {
            return;
        };
        let tunnel = &mut self.all[at];
        let Some(packet) = Packet::read(data).filter(|_| !tunnel.gives()) else {
            return;
        };
        let (Some((_, program)), Some(jitter)) = (&tunnel.program, &mut tunnel.jitter) else {
            return;
        };
        program.give(data);
        if let Some(more) = jitter.add(packet, with.now) {
            tracing::info!("{more} ms of sound are kept ready now, as there were gaps");
            tunnel.latency = more;
            tunnel.run(with);
            tunnel.tell(&Tune::Ready { latency: more }, with.now);
            if !tunnel.shown.is_empty() {
                tunnel.show(with.page);
            }
        }
    }

    pub fn said(&mut self, stream: u64, data: &[u8], with: &mut With) {
        let (Some(at), Some(tune)) = (self.at(stream), Tune::decode(data)) else {
            return;
        };
        let tunnel = &mut self.all[at];
        tunnel.heard = with.now;
        match tune {
            Tune::Start { codec, latency } if !tunnel.is_ours => {
                if with.outside.sound_problem().is_some() {
                    tunnel.tell(&Tune::Failed, with.now);
                    return self.remove(at, None, with.page, with.now);
                }
                // The question is still open.
                if tunnel.until.is_some() {
                    return;
                }
                tunnel.codec = codec;
                tunnel.latency = jitter::first(latency, false);
                if tunnel.kind == Kind::Microphone && tunnel.state == State::Connecting {
                    tunnel.state = State::Asking;
                    tunnel.until = Some(with.now + ANSWERING);
                    return ask(&tunnel.id(), &tunnel.who, with.page);
                }
                tunnel.begin(with);
            }
            Tune::Ready { latency } if tunnel.is_ours => {
                if tunnel.gives() {
                    tunnel.latency = latency.min(1000);
                }
                if tunnel.program.is_none() && !tunnel.run(with) {
                    let why = tr!("PipeWire couldn’t be started.").to_owned();
                    return self.remove(at, Some(why), with.page, with.now);
                }
                self.is_back(at, with);
            }
            Tune::Failed if tunnel.is_ours => self.failed(at, with),
            Tune::Stopped => {
                let why = tr!("It was stopped there.").to_owned();
                self.remove(at, Some(why), with.page, with.now);
            }
            _ => {}
        }
    }

    /// It works, or does so again.
    fn is_back(&mut self, at: usize, with: &mut With) {
        let tunnel = &mut self.all[at];
        tunnel.state = State::On;
        tunnel.lost = None;
        tunnel.since.get_or_insert(with.now);
        for player in std::mem::take(&mut tunnel.paused) {
            // Not one that has gone, or that someone has started again
            if with.world.is_there(&player) {
                with.page.write(|em| em.event("play", 0, &player, &NOTHING));
            }
        }
        tunnel.show(with.page);
    }

    /// Someone's PipeWire can't do it that way.
    fn failed(&mut self, at: usize, with: &mut With) {
        let tunnel = &mut self.all[at];
        if tunnel.codec == Codec::Pcm {
            let why = tr!("PipeWire can’t send sound to other devices, here or there.").to_owned();
            return self.remove(at, Some(why), with.page, with.now);
        }
        tunnel.codec = Codec::Pcm;
        tunnel.program = None;
        let (codec, latency) = (tunnel.codec, tunnel.latency);
        tunnel.tell(&Tune::Start { codec, latency }, with.now);
    }

    /// Something from the programs
    pub fn event(&mut self, event: Event, with: &mut With) {
        let (Event::Packet(number, _) | Event::Ended { number, .. }) = &event;
        let is_it = |t: &Tunnel| t.program.as_ref().is_some_and(|(n, _)| n == number);
        let Some(at) = self.all.iter().position(is_it) else {
            // One that isn't needed any more
            return;
        };
        let tunnel = &mut self.all[at];
        match event {
            Event::Packet(_, data) => {
                let is_right = Packet::read(&data).is_some() && tunnel.state == State::On;
                if let Some(link) = tunnel.link.as_ref().filter(|_| is_right) {
                    link.send_datagram(data);
                }
            }
            Event::Ended { is_soon: true, .. } if tunnel.is_ours => self.failed(at, with),
            Event::Ended { .. } => {
                if !tunnel.is_ours {
                    tunnel.program = None;
                    tunnel.tell(&Tune::Failed, with.now);
                    if tunnel.codec == Codec::Opus {
                        // They will want to try it another way.
                        return;
                    }
                }
                let why = tr!("PipeWire has ended.").to_owned();
                self.remove(at, Some(why), with.page, with.now);
            }
        }
    }

    pub fn gone(&mut self, stream: u64, error: Option<&Error>, with: &mut With) {
        let Some(at) = self.at(stream) else {
            return;
        };
        let tunnel = &mut self.all[at];
        tunnel.link = None;
        let can_pass = error.is_none_or(Error::can_pass);
        // What was never on isn't tried again, as someone waits for it.
        let was_on = tunnel.lost.is_some() || tunnel.state == State::On;
        if !tunnel.is_ours || !can_pass || !was_on {
            let why = match error {
                Some(e) => e.text(&tunnel.who.name),
                None => tr!("The connection was lost.").to_owned(),
            };
            return self.remove(at, Some(why), with.page, with.now);
        }
        tunnel.lose(with);
        let since = tunnel.since.take();
        let lasted = since.map_or(0, |s| with.now.saturating_sub(s));
        let pause = tunnel.backoff.ended(Duration::from_millis(lasted));
        tunnel.again = Some(with.now + pause.as_millis() as u64);
    }

    // -- People ---------------------------------------------------------------------------------

    /// The answer to whether the microphone may be used. Returns whether that was the question.
    pub fn answered(&mut self, id: &str, is_yes: bool, with: &mut With) -> bool {
        let Some(id) = id.strip_prefix("ask-") else {
            return false;
        };
        let is_it = |t: &Tunnel| t.id() == id && t.until.is_some();
        if let Some(at) = self.all.iter().position(is_it) {
            if !is_yes {
                self.remove(at, None, with.page, with.now);
                return true;
            }
            with.page.remove("alert", &format!("ask-{id}"));
            self.all[at].begin(with);
        }
        true
    }

    // -- Time --------------------------------------------------------------------------------------

    pub fn next(&self) -> Option<u64> {
        let of = |t: &Tunnel| {
            let is_on = t.state == State::On;
            let pulse = (is_on && !t.is_ours).then_some(t.told + PULSE);
            let silent = (is_on && t.is_ours).then_some(t.heard + SILENT);
            let gone = t.lost.map(|since| since + GONE);
            [pulse, silent, gone, t.again, t.until]
                .into_iter()
                .flatten()
                .min()
        };
        self.all.iter().filter_map(of).min()
    }

    pub fn tick(&mut self, with: &mut With) {
        let now = with.now;
        for at in (0..self.all.len()).rev() {
            let tunnel = &mut self.all[at];
            if tunnel.until.is_some_and(|until| until <= now) {
                self.remove(at, None, with.page, now);
                continue;
            }
            let is_on = tunnel.state == State::On;
            if tunnel.is_ours && is_on && tunnel.heard + SILENT <= now {
                tunnel.lose(with);
            }
            if tunnel.lost.is_some_and(|since| since + GONE <= now) {
                let why = tr!("The connection was lost.").to_owned();
                self.remove(at, Some(why), with.page, now);
                continue;
            }
            if tunnel.again.is_some_and(|again| again <= now) {
                tunnel.again = None;
                let (device, kind) = (&tunnel.who.device, tunnel.kind.name());
                tunnel.stream = with.passes.ask(device, Service::Sound, kind, with.page);
            }
            if !tunnel.is_ours && is_on && tunnel.told + PULSE <= now {
                let latency = tunnel.latency;
                tunnel.tell(&Tune::Ready { latency }, now);
            }
        }
    }
}

impl Tunnel {
    /// Nobody hears it any more. What is played now waits, so that nobody misses it. If other loudspeakers were chosen
    /// meanwhile, it doesn't matter.
    fn lose(&mut self, with: &mut With) {
        if self.lost.is_some() {
            return;
        }
        self.lost = Some(self.heard);
        self.state = State::Lost;
        if self.kind == Kind::Play && with.world.is_chosen(&self.who.name) {
            self.paused = with.world.playing();
            for player in &self.paused {
                with.page.write(|em| em.event("pause", 0, player, &NOTHING));
            }
        }
        self.show(with.page);
    }
}

/// Only people can answer this, and Enter means no.
fn ask(id: &str, who: &Who, page: &mut Page) {
    let name = &who.name;
    Alert::new(&tr!("Allow “{name}” to use the microphone?", name))
        .text(tr!(
            "It hears everything around this device until you stop it in the menu bar."
        ))
        .button("allow", tr!("Allow"))
        .button("cancel", tr!("Don’t Allow"))
        .with("default", "cancel")
        .with("only-people", "true")
        .with("app-id", APP)
        .put(&format!("ask-{id}"), page);
}
