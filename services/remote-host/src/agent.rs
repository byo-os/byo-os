//! A client of the orchestrator that passes on what is on a screen, and does what the other computer does there. Several can
//! look at once, each at the screen that they want. It also has other devices show a screen of this one, and opens our app for those
//! that want that here.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::screens::Screens;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::out::{SharedOut, clean, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::tr;
use byo_peers::Error;
use byo_remote::peers::{self, device_of};
use byo_remote::screens::{Choice, FromHost, FromViewer, LETTING_GO, is_input};
use byo_remote_frames::clipboard::{Clips, Say};
use byo_remote_frames::link::Link;
use byo_remote_frames::messages::{Clip, Kind, Message as _, Size, State, ToHost, ToViewer};
use byo_remote_objects::VERSION;
use byo_remote_objects::hands::Hands;

use crate::links::{self, Caller, Linked};
use crate::places;
use crate::screen::{self, SESSION};
use crate::shows::{Next, Shows};
use crate::signs::{self, Signs};
use crate::stream::{self, Step};
use crate::switch::{Relay, Wants};

pub const APP: &str = "org.byo.RemoteDesktop";

/// Nobody is there to answer.
const ANSWERING: Duration = Duration::from_secs(60);

/// More at once can only be a mistake.
const MOST_WAITING: usize = 8;

/// Each needs a copy of the screen, and time to compress it.
const MOST_VIEWERS: usize = 8;

/// So many devices can have something shown here.
const MOST_ARRIVALS: usize = 4;

/// What opens our app without its list
const INCOMING: &str = "byo-remote-desktop:incoming";

pub enum Input {
    Commands(Vec<Command>),
    /// Someone has connected over SSH.
    New(UnixStream),
    /// A linked device wants to see a screen. The text is what [`Input::Control`] says as well.
    Looks(UnixStream, Linked, String),
    /// The same one also wants to do something there.
    Control(UnixStream, Linked, String),
    /// A linked device wants to have one of its screens shown here. It can be a copy, or one more.
    Arrived(UnixStream, Linked, bool),
    /// What was shown here is over.
    Left(u64),
    /// People are asked on the device that should show something.
    Asking(u64),
    Called(u64, Result<UnixStream, Error>),
    /// One of those says something.
    Said(u64, FromViewer),
    Gone(u64),
    /// The orchestrator has ended.
    End,
}

/// How someone has come here
#[derive(Debug, Clone, PartialEq)]
enum Door {
    Ssh,
    /// With what the stream for keys and pointers has to say as well
    Linked(Linked, String),
    /// Someone here wants to have a screen shown on this device.
    There(String),
}

struct New {
    link: Link,
    door: Door,
}

/// Who looks
pub struct Viewer {
    link: Link,
    pub name: String,
    door: Door,
    /// Whether they may do something, or only look
    pub has_hands: bool,
    hands: Hands,
    clips: Clips,
    /// The object that has the pictures
    source: String,
    /// The screen that they want to see, and the one that they do
    wished: Option<String>,
    copied: Option<String>,
    /// The connection that has keys and pointers, if that is another one
    control: Option<u64>,
    /// When it said something last
    heard: Instant,
    /// What the compositor of a session draws for it
    relay: Option<Relay>,
}

struct Asking {
    number: u64,
    link: Link,
    name: String,
    until: Instant,
}

struct Agent {
    kind: Kind,
    out: SharedOut,
    inputs: Sender<Input>,
    client: String,
    screens: Screens,
    /// What is on the clipboards, for those who come later
    clipboards: Vec<Command>,
    /// Of a session
    size: Size,
    /// Nobody has said yet what they want.
    new: HashMap<u64, New>,
    asking: Option<Asking>,
    viewers: BTreeMap<u64, Viewer>,
    /// Connections that only have keys and pointers, and for which viewer
    controls: HashMap<u64, (u64, Link)>,
    /// What sends the pictures of each of our objects that has some
    streams: HashMap<String, Sender<Step>>,
    shows: Shows,
    call: Caller,
    /// The names of linked devices
    devices: BTreeMap<String, String>,
    /// Objects that say that whoever controls this computer from elsewhere has administrator access
    elevations: BTreeSet<String>,
    folder: PathBuf,
    arrivals: BTreeMap<u64, Linked>,
    signs: Signs,
    next: u64,
    /// The desktop can't be shared at all.
    is_off: bool,
    is_over: bool,
}

pub fn run(kind: Kind) -> io::Result<()> {
    let folder = places::folder()?;
    let listener = places::listen(&places::socket(&folder, kind))?;
    let (sender, inputs) = mpsc::channel();
    let news = sender.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            match stream {
                Ok(stream) => {
                    if news.send(Input::New(stream)).is_err() {
                        return;
                    }
                }
                Err(e) => {
                    // There may be too many files open, which gets better.
                    tracing::warn!("nobody can connect: {e}");
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        }
    });
    let out = SharedOut::new(io::stdout());
    let asker = peers::asker(out.clone());
    let (commands, answers) = (sender.clone(), asker.clone());
    std::thread::spawn(move || {
        byo_kit::input::read(|all| {
            // Answers for threads don't have to wait for the main loop.
            for command in &all {
                answers.hear(command);
            }
            drop(commands.send(Input::Commands(all)));
        });
        let _ = commands.send(Input::End);
    });
    let call = links::caller(asker.clone(), sender.clone());
    let mut agent = Agent::new(kind, out, sender.clone(), call, folder.clone());
    if kind == Kind::Share {
        links::serve(&asker, &sender);
    }
    while !agent.is_over {
        match inputs.recv_timeout(agent.wait(Instant::now())) {
            Ok(input) => agent.input(input),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        agent.tick(Instant::now());
    }
    let _ = std::fs::remove_file(places::socket(&folder, kind));
    Ok(())
}

impl Agent {
    fn new(
        kind: Kind,
        out: SharedOut,
        inputs: Sender<Input>,
        call: Caller,
        folder: PathBuf,
    ) -> Self {
        let size = Size {
            width: 1280,
            height: 800,
            scale: 1.0,
        };
        let mut agent = Self {
            kind,
            out,
            inputs,
            client: std::env::var("BYO_CLIENT").unwrap_or_else(|_| "remote-screen".into()),
            screens: Screens::default(),
            clipboards: Vec::new(),
            size,
            new: HashMap::new(),
            asking: None,
            viewers: BTreeMap::new(),
            controls: HashMap::new(),
            streams: HashMap::new(),
            shows: Shows::default(),
            call,
            devices: BTreeMap::new(),
            elevations: BTreeSet::new(),
            folder,
            arrivals: BTreeMap::new(),
            signs: Signs::default(),
            next: 0,
            is_off: false,
            is_over: false,
        };
        agent
            .out
            .batch(|em| em.observe_many(&["screen", "clipboard"]));
        byo_kit::formats::observe(&agent.out);
        match kind {
            Kind::Session => {
                // Its pictures go on without anyone, so that whoever comes next sees something at once.
                agent.start_stream(SESSION);
                // Translators: Stands in for the name of a screen that is shown on another computer
                agent.page(|page| screen::make(SESSION, tr!("Remote"), size, false, page));
            }
            Kind::Share => {
                agent
                    .out
                    .batch(|em| em.observe_many(&["linked-device", "elevation"]));
                let allow = [
                    val("domain", "remote-desktop"),
                    val("key", "share"),
                    val("default", "ask"),
                ];
                agent.page(|page| {
                    page.put("setting", "share", &allow);
                    page.put("screen-host", "host", &[]);
                });
            }
        }
        agent
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn start_stream(&mut self, source: &str) {
        let stream = stream::start(self.out.clone());
        self.streams.insert(source.to_owned(), stream);
    }

    fn step(&self, source: &str, step: Step) {
        let stream = self.streams.get(source);
        if stream.is_some_and(|s| s.send(step).is_err()) {
            tracing::error!("the thread for pictures has ended");
        }
    }

    fn input(&mut self, input: Input) {
        let done = match input {
            Input::Commands(commands) => {
                commands.iter().for_each(|c| self.command(c));
                Ok(())
            }
            Input::New(stream) => self.connected(stream, Door::Ssh),
            Input::Looks(stream, from, token) => self.connected(stream, Door::Linked(from, token)),
            Input::Control(stream, from, token) => self.control(stream, &from, &token),
            Input::Arrived(stream, from, is_extra) => self.arrived(stream, from, is_extra),
            Input::Left(number) => {
                if self.arrivals.remove(&number).is_some() {
                    let id = format!("in-{number}");
                    self.page(|page| page.remove("incoming-screen", &id));
                }
                Ok(())
            }
            Input::Asking(attempt) => {
                self.shows.asking(attempt);
                self.show_signs();
                Ok(())
            }
            Input::Called(attempt, result) => self.called(attempt, result),
            Input::Said(number, message) => {
                self.said(number, message);
                Ok(())
            }
            Input::Gone(number) => {
                self.gone(number);
                Ok(())
            }
            Input::End => {
                self.is_over = true;
                Ok(())
            }
        };
        if let Err(e) = done {
            tracing::warn!("can't talk to who has connected: {e}");
        }
    }

    // -- What has its time ----------------------------------------------------

    /// When someone who holds something has to say so again
    fn holding(&self) -> impl Iterator<Item = (u64, Instant)> {
        let all = self.viewers.iter();
        let holding = all.filter(|(_, v)| v.control.is_some() && v.hands.is_holding());
        holding.map(|(n, v)| (*n, v.heard + Duration::from_millis(LETTING_GO)))
    }

    fn wait(&self, now: Instant) -> Duration {
        let asking = self.asking.iter().map(|a| a.until);
        let next = self.holding().map(|(_, at)| at).chain(asking).min();
        next.map_or(Duration::from_secs(3600), |at| {
            at.saturating_duration_since(now)
        })
    }

    fn tick(&mut self, now: Instant) {
        if self.asking.as_ref().is_some_and(|a| a.until <= now) {
            self.answered(false, false);
        }
        // Nobody knows whether the key is still down there, and here it would repeat forever.
        let late: Vec<u64> = self
            .holding()
            .filter(|(_, at)| *at <= now)
            .map(|(n, _)| n)
            .collect();
        for number in late {
            self.act(number, &ToHost::Release);
        }
    }

    // -- Who is connected -----------------------------------------------------

    /// Read what someone says in a thread.
    fn listen(&mut self, stream: UnixStream) -> io::Result<(u64, Link)> {
        self.next += 1;
        let number = self.next;
        let (mut reader, end) = (stream.try_clone()?, stream.try_clone()?);
        // Once nothing can be written, reading ends as well.
        let link = Link::new(stream, move || drop(end.shutdown(Shutdown::Both)));
        let inputs = self.inputs.clone();
        std::thread::spawn(move || {
            loop {
                match FromViewer::receive(&mut reader) {
                    Ok(Some(message)) => {
                        if inputs.send(Input::Said(number, message)).is_err() {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(e) => {
                        tracing::info!("the connection has ended: {e}");
                        break;
                    }
                }
            }
            let _ = inputs.send(Input::Gone(number));
        });
        Ok((number, link))
    }

    fn connected(&mut self, stream: UnixStream, door: Door) -> io::Result<()> {
        if self.new.len() >= MOST_WAITING {
            return Err(io::Error::other("too many at once"));
        }
        let (number, link) = self.listen(stream)?;
        self.new.insert(number, New { link, door });
        Ok(())
    }

    /// A linked device that looks may also do something from now on. `byo-devices` has asked people whether it may.
    fn control(&mut self, stream: UnixStream, from: &Linked, token: &str) -> io::Result<()> {
        let is_it = |viewer: &Viewer| match &viewer.door {
            Door::Linked(linked, own) => linked.device == from.device && own == token,
            _ => false,
        };
        let found = self.viewers.iter().find(|(_, v)| is_it(v));
        let Some(viewer) = found.map(|(n, _)| *n) else {
            return Err(io::Error::other("it doesn't look at a screen"));
        };
        let (number, link) = self.listen(stream)?;
        self.controls.insert(number, (viewer, link));
        let old = self
            .viewers
            .get_mut(&viewer)
            .and_then(|v| v.control.replace(number));
        if let Some((_, link)) = old.and_then(|old| self.controls.remove(&old)) {
            link.close();
        }
        self.set_hands(viewer, true);
        Ok(())
    }

    /// Whether someone may do something. They hear of it.
    fn set_hands(&mut self, number: u64, has_hands: bool) {
        let Some(viewer) = self.viewers.get_mut(&number) else {
            return;
        };
        viewer.heard = Instant::now();
        if viewer.has_hands == has_hands {
            return;
        }
        viewer.has_hands = has_hands;
        let mut page = Page::new(());
        match has_hands {
            true => viewer.hands.start(&mut page),
            false => viewer.hands.stop(&mut page),
        }
        page.send(&self.out);
        viewer.link.send(&ToViewer::State(state(has_hands)));
        viewer.clips.start_over(&self.out);
        // With hands, they show the pointer themselves.
        viewer.copied = None;
        self.copy(number);
        self.offer();
        self.show_signs();
    }

    fn gone(&mut self, number: u64) {
        if let Some(new) = self.new.remove(&number) {
            new.link.close();
            if let Door::There(device) = new.door {
                self.lost(&device);
            }
            return;
        }
        if let Some((viewer, link)) = self.controls.remove(&number) {
            link.close();
            if let Some(viewer) = self.viewers.get_mut(&viewer) {
                viewer.control = None;
            }
            return self.set_hands(viewer, false);
        }
        if self.asking.as_ref().is_some_and(|a| a.number == number) {
            self.answered(false, false);
        }
        if let Some(Door::There(device)) = self.leave(number, None) {
            self.lost(&device);
        }
    }

    fn said(&mut self, number: u64, message: FromViewer) {
        if let Some(new) = self.new.remove(&number) {
            return self.start(number, new, message);
        }
        if let Some((viewer, _)) = self.controls.get(&number) {
            let viewer = *viewer;
            if let Some(viewer) = self.viewers.get_mut(&viewer) {
                viewer.heard = Instant::now();
            }
            if let FromViewer::Usual(message) = message
                && is_input(&message)
            {
                self.act(viewer, &message);
            }
            return;
        }
        let Some(viewer) = self.viewers.get_mut(&number) else {
            return;
        };
        let (has_hands, source) = (viewer.has_hands, viewer.source.clone());
        let message = match message {
            FromViewer::Usual(message) => message,
            FromViewer::Choose(id) => {
                viewer.wished = Some(id);
                return self.copy(number);
            }
        };
        match message {
            ToHost::Objects(data) => {
                if let Some(relay) = &viewer.relay {
                    relay.pass(data);
                }
            }
            ToHost::Ping(number) => viewer.link.send(&ToViewer::Pong(number)),
            ToHost::Shown(frame) => self.step(&source, Step::Shown(frame)),
            ToHost::Resize(size) => self.resize(number, size),
            ToHost::Clip(clip) if has_hands => {
                let mut say = Say::new();
                let is_offer = matches!(clip, Clip::Offer { .. });
                viewer.clips.heard(clip, &self.out, &mut say);
                if is_offer {
                    viewer.clips.show(&self.out);
                }
                viewer.say(say);
            }
            // Someone who may only look can't end it, either. They can just leave.
            ToHost::End if self.kind == Kind::Session => {
                self.leave(number, Some(State::Ended));
                let nothing: [Prop; 0] = [];
                self.out
                    .batch(|em| em.request("end", 0, "orchestrator:session", &nothing));
            }
            // Someone there doesn't want to have it on their screen any more.
            ToHost::End => {
                if let Door::There(device) = viewer.door.clone() {
                    self.end_show(&device, None);
                }
            }
            // Linked devices have another stream for that, which was allowed by itself.
            message if has_hands && viewer.door == Door::Ssh => self.act(number, &message),
            _ => {}
        }
    }

    /// Do what someone does there.
    fn act(&mut self, number: u64, message: &ToHost) {
        let Some(viewer) = self.viewers.get_mut(&number).filter(|v| v.has_hands) else {
            return;
        };
        let mut page = Page::new(());
        viewer.hands.act(message, &mut page);
        page.send(&self.out);
    }

    /// The first message of someone
    fn start(&mut self, number: u64, new: New, message: FromViewer) {
        let New { link, door } = new;
        let FromViewer::Usual(ToHost::Start {
            kind,
            name,
            size,
            version,
            ..
        }) = message
        else {
            return link.close();
        };
        let refuse = |state: State| {
            link.send(&ToViewer::State(state));
            link.close();
        };
        if let Door::There(device) = &door {
            let name = self.name_of(device);
            return self.begin(number, link, name, door, size);
        }
        if kind != self.kind {
            return refuse(State::NoDesktop);
        }
        if kind == Kind::Session {
            // Whoever comes later has it, as with a session that someone has left open elsewhere.
            let all: Vec<u64> = self.viewers.keys().copied().collect();
            for old in all {
                self.leave(old, Some(State::Taken));
            }
            self.begin(number, link.clone(), name_from(&name), door, size);
            return self.draw_for(number, link, version);
        }
        if self.is_off {
            return refuse(State::Off);
        }
        if self.viewers.len() >= MOST_VIEWERS {
            return refuse(State::Busy);
        }
        if let Door::Linked(from, _) = &door {
            let name = from.name.clone();
            return self.begin(number, link, name, door, size);
        }
        // One question at a time
        if self.asking.is_some() {
            return refuse(State::Busy);
        }
        let name = name_from(&name);
        link.send(&ToViewer::State(State::Asking));
        self.page(|page| ask(&name, page));
        self.asking = Some(Asking {
            number,
            link,
            name,
            until: Instant::now() + ANSWERING,
        });
    }

    fn answered(&mut self, is_yes: bool, has_hands: bool) {
        let Some(asking) = self.asking.take() else {
            return;
        };
        self.page(|page| page.remove("alert", "ask"));
        if !is_yes {
            asking.link.send(&ToViewer::State(State::Denied));
            return asking.link.close();
        }
        let Asking {
            number, link, name, ..
        } = asking;
        self.begin(number, link, name, Door::Ssh, self.size);
        if has_hands {
            self.set_hands(number, true);
        } else if let Some(viewer) = self.viewers.get(&number) {
            viewer.link.send(&ToViewer::State(State::ReadyToLook));
        }
    }

    /// Someone looks from now on. For those who have asked over SSH, it isn't said here whether they may do something.
    fn begin(&mut self, number: u64, link: Link, name: String, door: Door, size: Size) {
        let source = match (self.kind, &door) {
            (Kind::Session, _) => SESSION.to_owned(),
            (_, Door::There(device)) => match self.shows.began(device, number, Instant::now()) {
                Some(source) => source,
                // It has been ended in the meantime.
                None => return link.close(),
            },
            _ => screen::copy_id(number),
        };
        if !self.streams.contains_key(&source) {
            self.start_stream(&source);
        }
        self.step(&source, Step::Viewer(Some(link.clone())));
        let mut clips = Clips::new(&self.client, None).numbered(number as u32);
        let mut nothing = Say::new();
        for command in &self.clipboards {
            clips.command(command, &self.out, &mut nothing);
        }
        let wished = match &door {
            Door::There(device) => self.shows.screen(device),
            _ => None,
        };
        let is_ssh = door == Door::Ssh;
        self.viewers.insert(
            number,
            Viewer {
                link: link.clone(),
                name,
                door,
                has_hands: false,
                hands: Hands::new(number),
                clips,
                source,
                wished,
                copied: None,
                control: None,
                heard: Instant::now(),
                relay: None,
            },
        );
        self.resize(number, size);
        match (self.kind, is_ssh) {
            (Kind::Session, _) => {
                self.set_hands(number, true);
                self.scale();
            }
            (_, true) => {}
            (_, false) => link.send(&ToViewer::State(State::ReadyToLook)),
        }
        self.copy(number);
        self.tell_pointer(number);
        self.show_signs();
        self.show_shows();
    }

    /// Have the session drawn for someone, or by them, if they can do that.
    fn draw_for(&mut self, number: u64, link: Link, version: u32) {
        let has_objects = version >= VERSION;
        if version > 0 {
            link.send(&ToViewer::Host {
                version: VERSION,
                has_objects,
            });
        }
        let wants = if has_objects {
            Wants::Objects
        } else {
            Wants::Pictures
        };
        if let Some(viewer) = self.viewers.get_mut(&number) {
            viewer.relay = Some(Relay::start(self.folder.clone(), wants, link));
        }
    }

    /// Someone doesn't look any more. They hear why, unless they are gone already. Returns how they have come.
    fn leave(&mut self, number: u64, why: Option<State>) -> Option<Door> {
        let mut viewer = self.viewers.remove(&number)?;
        if let Some(why) = why {
            viewer.link.send(&ToViewer::State(why));
        }
        viewer.link.close();
        if let Some((_, link)) = viewer.control.and_then(|c| self.controls.remove(&c)) {
            link.close();
        }
        self.step(&viewer.source, Step::Viewer(None));
        if viewer.has_hands {
            let mut page = Page::new(());
            viewer.hands.stop(&mut page);
            page.send(&self.out);
        }
        viewer.clips.start_over(&self.out);
        // The screen of a session stays, and so does what another device shows until that is over.
        if self.kind == Kind::Share && !matches!(viewer.door, Door::There(_)) {
            self.end_source(&viewer.source);
        }
        self.show_signs();
        Some(viewer.door)
    }

    fn leave_all(&mut self, why: State) {
        let devices: Vec<String> = self.shows.devices().map(str::to_owned).collect();
        for device in devices {
            self.end_show(&device, None);
        }
        let all: Vec<u64> = self.viewers.keys().copied().collect();
        for number in all {
            self.leave(number, Some(why));
        }
    }

    fn end_source(&mut self, source: &str) {
        self.streams.remove(source);
        self.page(|page| screen::end(source, page));
    }

    // -- Which screen ---------------------------------------------------------

    /// Those that people here see
    fn choices(&self) -> Vec<Choice> {
        let all = self.screens.iter().filter(|s| s.of.is_none());
        let all = all.enumerate().map(|(i, screen)| Choice {
            id: screen.id.clone(),
            name: match screen.name.as_str() {
                "" => tr!("Screen {number}", number = i + 1),
                name => name.to_owned(),
            },
        });
        all.collect()
    }

    /// Have pictures of the screen that someone wants to see, or else of the main one, which can be another one later.
    fn copy(&mut self, number: u64) {
        let choices = self.choices();
        let main = self.screens.main().map(|s| s.id.clone());
        let Some(viewer) = self.viewers.get_mut(&number) else {
            return;
        };
        if !viewer.source.starts_with("copy-") {
            return;
        }
        let wished = viewer.wished.as_ref();
        let wished = wished.filter(|w| choices.iter().any(|c| c.id == **w));
        let Some(of) = wished.cloned().or(main) else {
            return;
        };
        if viewer.copied.as_ref() == Some(&of) {
            return;
        }
        viewer.copied = Some(of.clone());
        let (source, has_pointer) = (viewer.source.clone(), !viewer.has_hands);
        viewer.link.send(&FromHost::Screens {
            all: choices,
            shown: of.clone(),
        });
        self.page(|page| screen::copy(&source, &of, has_pointer, page));
        self.scale();
    }

    /// There are other screens now, or the main one is another one.
    fn screens_changed(&mut self) {
        let all: Vec<u64> = self.viewers.keys().copied().collect();
        for number in all {
            if let Some(viewer) = self.viewers.get_mut(&number) {
                viewer.copied = None;
            }
            self.copy(number);
        }
        self.scale();
    }

    /// How many pixels there are for a logical one on what is sent, and where the pointer is on it
    fn scale(&mut self) {
        for viewer in self.viewers.values_mut() {
            let copied = viewer.copied.as_deref();
            let Some(screen) = screen::shown(&self.screens, &viewer.source, copied) else {
                continue;
            };
            viewer.hands.on(screen);
            if let Some(stream) = self.streams.get(&viewer.source) {
                let _ = stream.send(Step::Scale(screen.scale as f32));
            }
        }
    }

    fn resize(&mut self, number: u64, size: Size) {
        let Some(viewer) = self.viewers.get(&number) else {
            return;
        };
        if self.kind == Kind::Session {
            if self.size != size {
                self.size = size;
                self.page(|page| screen::resize(SESSION, tr!("Remote"), size, page));
            }
            return;
        }
        let Door::There(device) = &viewer.door else {
            return;
        };
        let name = self.name_of(device);
        let is_new = match self.shows.resize(device, size) {
            Next::Make => true,
            Next::Resize => false,
            Next::Nothing => return,
        };
        let source = viewer.source.clone();
        self.page(|page| match is_new {
            true => screen::make(&source, &name, size, true, page),
            false => screen::resize(&source, &name, size, page),
        });
    }

    // -- Screens of this computer on other devices ----------------------------

    fn name_of(&self, device: &str) -> String {
        let name = self.devices.get(device).map(String::as_str);
        name.unwrap_or(tr!("Another device")).to_owned()
    }

    /// `?show` and `?hide`. Returns what is wrong.
    fn show_request(&mut self, kind: &str, props: &[Prop]) -> Result<(), &'static str> {
        let device = get(props, "to").and_then(device_of).ok_or("no-device")?;
        if kind == "hide" {
            self.end_show(device, None);
            return Ok(());
        }
        if !self.devices.contains_key(device) {
            return Err("no-device");
        }
        let is_extra = match get(props, "mode") {
            Some("mirror") => false,
            Some("extend") => true,
            _ => return Err("no-mode"),
        };
        // Instead of what was shown there before
        self.end_show(device, None);
        self.next += 1;
        let source = match is_extra {
            true => screen::extra_id(self.next),
            false => screen::copy_id(self.next),
        };
        let screen = get(props, "screen").map(str::to_owned);
        let call = self
            .shows
            .start(device, source, screen, self.next, is_extra);
        (self.call)(call);
        self.show_signs();
        self.show_shows();
        Ok(())
    }

    fn called(&mut self, attempt: u64, result: Result<UnixStream, Error>) -> io::Result<()> {
        let Some(device) = self.shows.device_of(attempt) else {
            return Ok(());
        };
        match result {
            Ok(stream) => {
                let result = self.connected(stream, Door::There(device.clone()));
                if result.is_err() {
                    self.lost(&device);
                }
                result
            }
            Err(e) => {
                self.next += 1;
                match self.shows.failed(&device, &e, self.next, Instant::now()) {
                    Some(call) => (self.call)(call),
                    None => self.end_show(&device, Some(&e)),
                }
                self.show_signs();
                Ok(())
            }
        }
    }

    /// Another device doesn't show it any more, but nobody has ended that, so it goes on once it is back.
    fn lost(&mut self, device: &str) {
        self.next += 1;
        match self.shows.lost(device, self.next, Instant::now()) {
            Some(call) => (self.call)(call),
            None => self.end_show(device, Some(&Error::Lost)),
        }
        self.show_signs();
    }

    /// If someone has helped here, that is over as well, not only this look. Otherwise, they could come back without anyone being asked.
    fn end_help(&self, number: u64) {
        if let Some(Door::Linked(from, _)) = self.viewers.get(&number).map(|v| &v.door) {
            let device = [val("device", from.device.as_str())];
            self.out
                .batch(|em| em.request("end-help", number, byo_peers::LINK, &device));
        }
    }

    fn end_show(&mut self, device: &str, why: Option<&Error>) {
        let Some(ended) = self.shows.end(device) else {
            return;
        };
        if let Some(number) = ended.viewer {
            self.leave(number, Some(State::Ended));
        }
        self.end_source(&ended.source);
        if let Some(why) = why {
            let text = why.text(&self.name_of(device));
            self.page(|page| signs::problem(&text, page));
        }
        self.show_signs();
        self.show_shows();
    }

    /// Say on which devices something is shown.
    fn show_shows(&self) {
        if self.kind == Kind::Share {
            let (mirrored, extended) = self.shows.words();
            let props = [val("mirrored", mirrored), val("extended", extended)];
            self.page(|page| page.patch("screen-host", "host", &props));
        }
    }

    // -- Screens of other devices here ----------------------------------------

    /// Our app shows it. It finds the way there in an object.
    fn arrived(&mut self, stream: UnixStream, from: Linked, is_extra: bool) -> io::Result<()> {
        if self.arrivals.len() >= MOST_ARRIVALS {
            return Err(io::Error::other("too many screens at once"));
        }
        self.next += 1;
        let number = self.next;
        let id = format!("in-{number}");
        let path = self.folder.join(&id);
        let inputs = self.inputs.clone();
        links::hand_over(&path, stream, move || {
            drop(inputs.send(Input::Left(number)));
        })?;
        let props = [
            val("name", from.name.as_str()),
            val("device", from.device.as_str()),
            val("mode", if is_extra { "extend" } else { "mirror" }),
            val("path", path.to_string_lossy()),
        ];
        self.arrivals.insert(number, from);
        self.page(|page| page.put("incoming-screen", &id, &props));
        let open = [val("url", INCOMING)];
        self.out
            .batch(|em| em.request("open", number, "apps:opener", &open));
        Ok(())
    }

    // -- The clipboard --------------------------------------------------------

    fn offer(&mut self) {
        for viewer in self.viewers.values_mut().filter(|v| v.has_hands) {
            let mut say = Say::new();
            viewer.clips.offer(&mut say);
            viewer.say(say);
        }
    }

    /// Everyone has to hear of what was copied, also those who come later. Returns whether it was about that.
    fn clip(&mut self, command: &Command) -> bool {
        let is_about = |old: &Command, id: &str| matches!(old, Command::Upsert { id: old, .. } if **old == *id);
        match command {
            Command::Upsert { kind, id, .. } if kind == "clipboard" => {
                self.clipboards.retain(|c| !is_about(c, id));
                self.clipboards.push(command.clone());
            }
            Command::Destroy { kind, id } if kind == "clipboard" => {
                self.clipboards.retain(|c| !is_about(c, id));
            }
            Command::Request { kind, .. } if kind.as_str() == "paste" => {}
            Command::Response { kind, .. } if kind.as_str() == "paste" => {}
            _ => return false,
        }
        let mut is_ours = false;
        for viewer in self.viewers.values_mut() {
            let mut say = Say::new();
            is_ours |= viewer.clips.command(command, &self.out, &mut say);
            if viewer.has_hands {
                viewer.say(say);
            }
        }
        self.offer();
        is_ours || !matches!(command, Command::Request { .. })
    }

    // -- What people here see -------------------------------------------------

    /// As long as someone looks, everyone here can see that, and stop it. In the full screen, `byo-capture` has a dot for it, as for
    /// everything that sees the screen.
    fn show_signs(&mut self) {
        if self.kind == Kind::Session {
            return;
        }
        let is_admin = !self.elevations.is_empty();
        let mut lines = Vec::new();
        for (number, viewer) in &self.viewers {
            if !matches!(viewer.door, Door::There(_)) {
                lines.push(signs::Line::viewer(
                    *number,
                    &viewer.name,
                    viewer.has_hands,
                    is_admin,
                ));
            }
        }
        for (device, stage) in self.shows.stages() {
            lines.push(signs::Line::show(device, &self.name_of(device), stage));
        }
        let mut page = Page::new(());
        self.signs.show(lines, &mut page);
        page.send(&self.out);
    }

    fn with_signs(&mut self, f: impl FnOnce(&mut Signs, &mut Page)) {
        let mut page = Page::new(());
        f(&mut self.signs, &mut page);
        page.send(&self.out);
    }

    // -- Commands -------------------------------------------------------------

    fn command(&mut self, command: &Command) {
        if self.clip(command) {
            return;
        }
        if self.screens.apply(command) {
            return self.screens_changed();
        }
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let kind = kind.as_str();
                if kind == "frame"
                    && let Some(stream) = self.streams.get(&**id)
                    && stream.send(Step::Picture(*seq, props.clone())).is_ok()
                {
                    // The thread that reads it answers.
                    return;
                }
                let is_handled = self.event(kind, id, props);
                let answer = [val("handled", is_handled.to_string())];
                self.out.batch(|em| em.ack(kind, *seq, &answer));
            }
            Command::Request {
                kind, seq, props, ..
            } => {
                let kind = kind.as_str();
                let answer = match kind {
                    "show" | "hide" if self.kind == Kind::Share => self.show_request(kind, props),
                    _ => Err("unhandled"),
                };
                let answer: Vec<Prop> = answer.err().map(|e| val("error", e)).into_iter().collect();
                self.out.batch(|em| em.response(kind, *seq, &answer));
            }
            Command::Response {
                kind, seq, props, ..
            } if kind.as_str() == "open" && self.arrivals.contains_key(seq) => {
                if let Some(error) = get(props, "error") {
                    tracing::error!("can't show the screen of another device: {error}");
                }
            }
            Command::Upsert { kind, id, props } if kind == "linked-device" => {
                let is_this = byo_kit::props::has(props, "this");
                if let Some(device) = device_of(id).filter(|_| !is_this) {
                    let name = name_from(get(props, "name").unwrap_or_default());
                    self.devices.insert(device.to_owned(), name);
                }
            }
            Command::Upsert { kind, id, .. } if kind == "elevation" => {
                if self.elevations.insert(id.to_string()) {
                    self.show_signs();
                }
            }
            Command::Destroy { kind, id } if kind == "elevation" => {
                if self.elevations.remove(id.as_ref()) {
                    self.show_signs();
                }
            }
            Command::Patch { kind, id, props } if kind == "linked-device" => {
                if let (Some(device), Some(name)) = (device_of(id), get(props, "name"))
                    && let Some(old) = self.devices.get_mut(device)
                {
                    *old = name_from(name);
                }
            }
            Command::Destroy { kind, id } if kind == "linked-device" => {
                if let Some(device) = device_of(id) {
                    self.devices.remove(device);
                    self.end_show(device, None);
                }
            }
            _ => {}
        }
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        match (id, kind) {
            (_, "ping") => {}
            ("ask", "press") => match Answer::of(props).button {
                "allow" => self.answered(true, true),
                "look" => self.answered(true, false),
                _ => self.answered(false, false),
            },
            ("share", "change") => {
                self.is_off = get(props, "value") == Some("never");
                if self.is_off {
                    self.answered(false, false);
                    let all: Vec<u64> = self.viewers.keys().copied().collect();
                    for number in all {
                        let is_there = |v: &Viewer| matches!(v.door, Door::There(_));
                        if !self.viewers.get(&number).is_some_and(is_there) {
                            self.leave(number, Some(State::Ended));
                        }
                    }
                }
            }
            ("sign", "activate" | "open-menu") => self.with_signs(Signs::open_menu),
            ("sign", "close-menu") => self.with_signs(Signs::close_menu),
            ("sign-menu", "close") => self.with_signs(Signs::close_menu),
            ("stop", "activate") => {
                self.with_signs(Signs::close_menu);
                let all: Vec<u64> = self.viewers.keys().copied().collect();
                all.into_iter().for_each(|n| self.end_help(n));
                self.leave_all(State::Ended);
            }
            (id, "activate") if id.starts_with("end-") => {
                self.with_signs(Signs::close_menu);
                // `end-v-` and the number of a viewer, or `end-d-` and a device, with `-now` for those in notifications
                let id = id.strip_suffix("-now").unwrap_or(id);
                if let Some(device) = id.strip_prefix("end-d-") {
                    self.end_show(device, None);
                } else if let Some(Ok(number)) = id.strip_prefix("end-v-").map(str::parse) {
                    self.end_help(number);
                    self.leave(number, Some(State::Ended));
                }
            }
            (id, "close") if id.starts_with("note-") || id == "problem" => {
                self.page(|page| page.remove("notification", id));
            }
            (id, _) if screen::is_ours(id) => match screen::event(kind, props) {
                screen::Heard::Pointer(pointer) => {
                    let found = self.viewers.iter_mut().find(|(_, v)| v.source == id);
                    if let Some((number, viewer)) = found {
                        viewer.hands.pointer = pointer;
                        let number = *number;
                        self.tell_pointer(number);
                    }
                }
                screen::Heard::Gone => {
                    let found = self.viewers.iter().find(|(_, v)| v.source == id);
                    match found.map(|(number, viewer)| (*number, viewer.door.clone())) {
                        Some((_, Door::There(device))) => self.end_show(&device, None),
                        Some((number, _)) => drop(self.leave(number, Some(State::Ended))),
                        None => {}
                    }
                }
                screen::Heard::Nothing => return false,
            },
            _ => return false,
        }
        true
    }

    /// What the pointer looks like
    fn tell_pointer(&self, number: u64) {
        if let Some(viewer) = self.viewers.get(&number) {
            let pointer = ToViewer::Pointer(viewer.hands.pointer.clone());
            viewer.link.send(&pointer);
        }
    }
}

impl Viewer {
    fn say(&self, clips: Say) {
        for clip in clips {
            match &clip {
                Clip::Data { .. } => self.link.send_later(&ToViewer::Clip(clip)),
                _ => self.link.send(&ToViewer::Clip(clip)),
            }
        }
    }
}

fn state(has_hands: bool) -> State {
    match has_hands {
        true => State::Ready,
        false => State::ReadyToLook,
    }
}

/// What another computer says that it is called
fn name_from(name: &str) -> String {
    match clean(&name.replace('\n', " "), 60).trim() {
        "" => tr!("Another computer").to_owned(),
        name => name.to_owned(),
    }
}

/// Only people can answer this, and Enter means no.
fn ask(name: &str, page: &mut Page) {
    let text = tr!(
        "Everything on this screen will be visible to the other computer. With control, it can also use all \
                of your apps and files. You can stop sharing in the menu bar at any time."
    );
    Alert::new(&tr!("Allow “{name}” to control this screen?", name))
        .text(text)
        .button("allow", tr!("Allow"))
        // Translators: A button that lets someone see the screen, but not control it
        .button("look", tr!("View Only"))
        .button("cancel", tr!("Don’t Allow"))
        .with("default", "cancel")
        .with("only-people", "true")
        .with("app-id", APP)
        .put("ask", page);
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo_kit::out::test_out;
    use byo_remote_frames::messages::wait_for_greeting;
    use std::cell::RefCell;
    use std::io::Write as _;
    use std::rc::Rc;

    use crate::links::Call;

    struct Test<F: Fn() -> String> {
        agent: Agent,
        inputs: mpsc::Receiver<Input>,
        calls: Rc<RefCell<Vec<Call>>>,
        take: F,
    }

    fn test(kind: Kind) -> Test<impl Fn() -> String> {
        let (out, take) = test_out();
        let (sender, inputs) = mpsc::channel();
        let calls = Rc::new(RefCell::new(Vec::new()));
        let called = calls.clone();
        let call = Box::new(move |call| called.borrow_mut().push(call));
        let agent = Agent::new(kind, out, sender, call, std::env::temp_dir());
        Test {
            agent,
            inputs,
            calls,
            take,
        }
    }

    impl<F: Fn() -> String> Test<F> {
        fn hears(&mut self, text: &str) -> String {
            let commands = parse(text).unwrap();
            self.agent.input(Input::Commands(commands));
            (self.take)()
        }

        /// What comes from connections
        fn work(&mut self, count: usize) -> String {
            for _ in 0..count {
                let input = self.inputs.recv_timeout(Duration::from_secs(10)).unwrap();
                self.agent.input(input);
            }
            (self.take)()
        }

        fn connect(&mut self, kind: Kind, name: &str) -> UnixStream {
            self.connect_as(kind, name, Input::New)
        }

        fn connect_as(
            &mut self,
            kind: Kind,
            name: &str,
            how: impl FnOnce(UnixStream) -> Input,
        ) -> UnixStream {
            let (mut own, other) = UnixStream::pair().unwrap();
            own.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            self.agent.input(how(other));
            let start = ToHost::Start {
                kind,
                name: name.into(),
                size: Size {
                    width: 1000,
                    height: 700,
                    scale: 2.0,
                },
                may_start: true,
                version: 0,
            };
            own.write_all(&start.to_bytes()).unwrap();
            own
        }
    }

    fn state(stream: &mut UnixStream) -> Option<State> {
        loop {
            match FromHost::receive(stream).unwrap()? {
                FromHost::Usual(ToViewer::State(state)) => return Some(state),
                _ => continue,
            }
        }
    }

    fn laptop() -> Linked {
        Linked {
            device: "d1".into(),
            name: "Laptop".into(),
        }
    }

    const TWO: &str = "+screen gpu:s1 name=Left x=0 y=0 width=1000 height=700 scale=2 main \
                       +screen gpu:s2 name=Right x=1000 y=0 width=800 height=600 scale=1";

    #[test]
    fn nobody_looks_before_someone_has_said_yes() {
        let mut t = test(Kind::Share);
        assert!((t.take)().contains("domain=remote-desktop key=share"));
        t.hears("+screen compositor:s1 width=1000 height=700 scale=2 main");
        let mut other = t.connect(Kind::Share, "Ana\u{1b}’s\nLaptop");
        let out = t.work(1);
        assert_eq!(state(&mut other), Some(State::Asking));
        assert!(
            out.contains("+alert ask") && out.contains("“Ana’s Laptop”"),
            "{out}"
        );
        assert!(out.contains("default=cancel") && out.contains("only-people"));
        assert!(!out.contains("+screen-copy") && !out.contains("+keyboard"));

        // Only one at a time
        let mut more = t.connect(Kind::Share, "B");
        t.work(1);
        assert_eq!(state(&mut more), Some(State::Busy));
        assert_eq!(state(&mut more), None);

        let out = t.hears("!press 0 ask button=look");
        assert!(
            out.contains("-alert ask") && out.contains("+screen-copy"),
            "{out}"
        );
        assert!(
            out.contains("+tray-item sign") && !out.contains("+keyboard"),
            "{out}"
        );
        assert_eq!(state(&mut other), Some(State::ReadyToLook));
        // Keys do nothing.
        while t.inputs.try_recv().is_ok() {}
        let text = ToHost::Text("rm".into()).to_bytes();
        other.write_all(&text).unwrap();
        assert_eq!(t.work(1), "");

        t.hears("!open-menu 0 sign");
        let out = t.hears("!activate 0 stop");
        assert!(
            out.contains("-screen-copy") && out.contains("-tray-item sign"),
            "{out}"
        );
        assert_eq!(state(&mut other), Some(State::Ended));
    }

    #[test]
    fn keys_and_pointers_arrive() {
        let mut t = test(Kind::Share);
        t.hears("+screen compositor:s1 x=0 y=0 width=1000 height=700 scale=2 main");
        let mut other = t.connect(Kind::Share, "A");
        t.work(1);
        let out = t.hears("!press 0 ask button=allow");
        assert!(out.contains("+keyboard"), "{out}");
        for message in [
            ToHost::Point { x: 3.0, y: 4.5 },
            ToHost::Button {
                button: 0,
                is_down: true,
                held: 0,
            },
        ] {
            other.write_all(&message.to_bytes()).unwrap();
        }
        let out = t.work(2);
        assert!(out.contains(".point compositor:pointer x=3 y=4.5"), "{out}");
        assert!(
            out.contains(".press compositor:pointer button=left"),
            "{out}"
        );
        // Nobody can let go of it any more.
        drop(other);
        let out = t.work(1);
        assert!(
            out.contains(".release compositor:pointer button=left"),
            "{out}"
        );
        assert!(out.contains("-screen-copy"), "{out}");
    }

    #[test]
    fn it_can_be_turned_off() {
        let mut t = test(Kind::Share);
        t.hears("!change 0 share value=never");
        let mut other = t.connect(Kind::Share, "A");
        let out = t.work(1);
        assert!(!out.contains("+alert"));
        assert_eq!(state(&mut other), Some(State::Off));
    }

    #[test]
    fn a_session_goes_to_whoever_comes_last() {
        let mut t = test(Kind::Session);
        assert!((t.take)().contains("+virtual-screen"));
        let mut first = t.connect(Kind::Session, "A");
        let out = t.work(1);
        assert!(
            out.contains("width=1000") && !out.contains("+tray-item"),
            "{out}"
        );
        assert_eq!(state(&mut first), Some(State::Ready));
        let mut second = t.connect(Kind::Session, "B");
        // The first one is also gone after this.
        t.work(1);
        assert_eq!(state(&mut first), Some(State::Taken));
        assert_eq!(state(&mut second), Some(State::Ready));
        second.write_all(&ToHost::End.to_bytes()).unwrap();
        let mut out = String::new();
        while !out.contains("?end 0 orchestrator:session") {
            out += &t.work(1);
        }
        assert_eq!(state(&mut second), Some(State::Ended));
    }

    #[test]
    fn linked_devices_look_first_and_choose() {
        let mut t = test(Kind::Share);
        t.hears(TWO);
        let looks = |stream| Input::Looks(stream, laptop(), "abc".into());
        let mut one = t.connect_as(Kind::Share, "x", looks);
        let out = t.work(1);
        // `byo-devices` has asked already.
        assert!(
            !out.contains("+alert") && !out.contains("+keyboard"),
            "{out}"
        );
        assert!(out.contains("of=gpu:s1 pointer"), "{out}");
        assert!(out.contains("“Laptop” can view this screen"), "{out}");
        assert_eq!(state(&mut one), Some(State::ReadyToLook));
        let choices = loop {
            if let FromHost::Screens { all, shown } = FromHost::receive(&mut one).unwrap().unwrap()
            {
                assert_eq!(shown, "gpu:s1");
                break all;
            }
        };
        assert_eq!(choices.len(), 2);
        let choose = FromViewer::Choose(choices[1].id.clone()).to_bytes();
        one.write_all(&choose).unwrap();
        assert!(t.work(1).contains("of=gpu:s2"));
        // One that doesn't exist
        one.write_all(&FromViewer::Choose("x y".into()).to_bytes())
            .unwrap();
        assert!(t.work(1).contains("of=gpu:s1"));

        // This stream isn't for keys.
        let text = ToHost::Text("rm".into()).to_bytes();
        one.write_all(&text).unwrap();
        assert_eq!(t.work(1), "");

        // Someone else looks at the same time.
        let mut other = t.connect(Kind::Share, "B");
        t.work(1);
        let out = t.hears("!press 0 ask button=look");
        assert!(out.contains("shared with 2 devices"), "{out}");
        assert_eq!(state(&mut other), Some(State::Asking));
        let out = t.hears("!activate 0 end-v-1");
        assert!(out.contains("?end-help 1 devices:link device=d1"), "{out}");
        assert_eq!(state(&mut one), Some(State::Ended));
        assert_eq!(t.agent.viewers.len(), 1);
    }

    #[test]
    fn control_is_a_stream_of_its_own() {
        let mut t = test(Kind::Share);
        t.hears(TWO);
        let looks = |stream| Input::Looks(stream, laptop(), "abc".into());
        let mut one = t.connect_as(Kind::Share, "x", looks);
        t.work(1);
        assert_eq!(state(&mut one), Some(State::ReadyToLook));
        let (mut keys, far) = UnixStream::pair().unwrap();
        // Something else, or someone else
        let wrong = UnixStream::pair().unwrap().0;
        t.agent.input(Input::Control(wrong, laptop(), "abd".into()));
        let mut ben = laptop();
        ben.device = "d2".into();
        let wrong = UnixStream::pair().unwrap().0;
        t.agent.input(Input::Control(wrong, ben, "abc".into()));
        assert_eq!((t.take)(), "");

        t.agent.input(Input::Control(far, laptop(), "abc".into()));
        let out = (t.take)();
        assert!(
            out.contains("+keyboard") && out.contains("of=gpu:s1"),
            "{out}"
        );
        assert!(!out.contains("of=gpu:s1 pointer"), "{out}");
        assert_eq!(state(&mut one), Some(State::Ready));

        // Everyone here sees that they may do more, as long as that is so.
        let out = t.hears("+elevation devices:e1 seat=remote until=99");
        assert!(out.contains("“Laptop” has administrator access"), "{out}");
        assert!(out.contains("Administrator access started"), "{out}");
        let out = t.hears("-elevation devices:e1");
        assert!(out.contains("“Laptop” can view and control"), "{out}");
        let down = ToHost::Button {
            button: 0,
            is_down: true,
            held: 0,
        };
        keys.write_all(&down.to_bytes()).unwrap();
        assert!(t.work(1).contains(".press gpu:pointer"));
        // It says nothing more, so nobody knows whether that is still pressed.
        let now = Instant::now();
        assert!(t.agent.wait(now) <= Duration::from_millis(LETTING_GO));
        t.agent.tick(now);
        assert_eq!((t.take)(), "");
        t.agent.tick(now + Duration::from_millis(LETTING_GO + 1));
        assert!((t.take)().contains(".release gpu:pointer"));
        assert!(t.agent.wait(now) > Duration::from_secs(60));

        drop(keys);
        assert!(t.work(1).contains("-keyboard"));
        assert_eq!(state(&mut one), Some(State::ReadyToLook));
        assert!(!t.agent.viewers.is_empty());
    }

    #[test]
    fn one_more_screen_on_another_device() {
        let mut t = test(Kind::Share);
        t.hears(TWO);
        let out = t.hears("?show 0 remote-host:host to=devices:tv mode=extend");
        assert!(out.contains(".show 0 error=no-device"), "{out}");
        t.hears("+linked-device devices:tv name=TV own state=online");
        let out = t.hears("?show 1 remote-host:host to=devices:tv mode=extend");
        assert!(out.contains("Connecting to “TV”"), "{out}");
        assert!(out.contains("extended=tv"), "{out}");
        let call = t.calls.borrow_mut().pop().unwrap();
        assert!(call.is_extra && call.device == "tv");
        let attempt = call.attempt;
        let accepts = |stream| Input::Called(attempt, Ok(stream));
        let mut tv = t.connect_as(Kind::Share, "x", accepts);
        let out = t.work(1);
        assert!(out.contains("+virtual-screen extra-"), "{out}");
        assert!(
            out.contains("name=TV width=1000 height=700 scale=2 pointer"),
            "{out}"
        );
        assert_eq!(state(&mut tv), Some(State::ReadyToLook));

        // It goes away. The screen stays, and it is called again.
        drop(tv);
        let out = t.work(1);
        assert!(!out.contains("-virtual-screen"), "{out}");
        assert!(out.contains("Waiting for “TV”"), "{out}");
        let call = t.calls.borrow_mut().pop().unwrap();
        let attempt = call.attempt;
        let accepts = |stream| Input::Called(attempt, Ok(stream));
        let mut tv = t.connect_as(Kind::Share, "x", accepts);
        assert!(!t.work(1).contains("+virtual-screen"));
        // Someone there has had enough of it.
        tv.write_all(&ToHost::End.to_bytes()).unwrap();
        let out = t.work(1);
        assert!(out.contains("-virtual-screen extra-"), "{out}");
        assert!(out.contains("-tray-item sign"), "{out}");
        assert!(t.calls.borrow().is_empty());
    }

    #[test]
    fn a_device_that_does_not_want_it() {
        let mut t = test(Kind::Share);
        t.hears(TWO);
        t.hears("+linked-device devices:tv name=TV own state=online");
        t.hears("?show 1 remote-host:host to=devices:tv mode=mirror screen=gpu:s2");
        let attempt = t.calls.borrow_mut().pop().unwrap().attempt;
        t.agent.input(Input::Asking(attempt));
        assert!((t.take)().contains("Waiting for approval on “TV”"));
        t.agent.input(Input::Called(attempt, Err(Error::Denied)));
        let out = (t.take)();
        assert!(out.contains("+notification problem"), "{out}");
        assert!(out.contains("“TV” doesn’t allow this."), "{out}");
        assert!(t.calls.borrow().is_empty());
    }

    #[test]
    fn a_screen_of_another_device_here() {
        let mut t = test(Kind::Share);
        let (mut far, near) = UnixStream::pair().unwrap();
        // The folder is one for all here.
        t.agent.next = 1_000_000 + u64::from(std::process::id());
        t.agent.input(Input::Arrived(near, laptop(), true));
        let out = (t.take)();
        assert!(
            out.contains("+incoming-screen in-") && out.contains("mode=extend"),
            "{out}"
        );
        assert!(
            out.contains("apps:opener") && out.contains(INCOMING),
            "{out}"
        );
        let id = format!("in-{}", t.agent.next);
        let mut app = UnixStream::connect(std::env::temp_dir().join(&id)).unwrap();
        byo_remote_frames::messages::greet(&mut far).unwrap();
        wait_for_greeting(&mut app).unwrap();
        drop(app);
        assert!(t.work(1).contains(&format!("-incoming-screen {id}")));
    }
}
