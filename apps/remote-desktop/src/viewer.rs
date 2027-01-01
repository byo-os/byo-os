//! A window with the screen of another computer. It connects, shows what comes, and sends what people do there.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use byo::mime::{self, TEXT};
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts, cut};
use byo_kit::props::{get, has, number};
use byo_kit::tr;
use byo_peers::{Asker, Backoff, Error};
use byo_remote::screens::{Choice, HOLDING, new_token};
use byo_remote_frames::clipboard::{Clips, Say};
use byo_remote_frames::link::Link;
use byo_remote_frames::messages::{self, Pointer, Size, State, ToHost, held};
use byo_remote_objects::{VERSION, near};
use byo_rfb::Event;

use crate::ask::{self, Question};
use crate::computers::{Computer, Kind};
use crate::fit::{self, Mode, Place};
use crate::ours::{self, Ours};
use crate::pointers::Pointers;
use crate::ssh::{self, Prompt, Why};
use crate::thumb::Thumb;
use crate::vnc::{self, Vnc};
use crate::{APP, Input, draw, linked};

/// While someone changes the size of the window, the other screen waits for them.
const SETTLED: Duration = Duration::from_millis(250);

const BEAT: Duration = Duration::from_secs(2);

/// Without an answer for that long, it is said that there is none.
const SILENT: Duration = Duration::from_secs(6);

/// In the full screen, the toolbar goes once the pointer is that far below it.
const BAR: f64 = 90.0;

/// If another device shows its screen here, the toolbar says so for that long at first.
const SAYING: Duration = Duration::from_secs(6);

/// How long to wait for the full screen, so that the other device makes its screen the right size at once
const FILLING: Duration = Duration::from_secs(1);

/// How long to wait for a device whose screen was here. That one tries for a minute.
const RETURNING: Duration = Duration::from_secs(75);

/// Text that is longer isn't pasted there.
const MOST_TEXT: u64 = 1 << 20;

/// What the windows need of the app
pub struct Env {
    pub out: SharedOut,
    /// Linked devices
    pub asker: Asker,
    pub sender: Sender<Input>,
    /// Where `ssh` asks for passwords
    pub folder: PathBuf,
    /// What the orchestrator calls us
    pub client: String,
    /// What this computer is called, for whoever is asked there
    pub name: String,
    pub has_clipboard: bool,
}

pub enum News {
    Ours(ours::News),
    Vnc(vnc::News),
    /// From `ssh`
    Asks(Question),
}

/// How to get to the other computer
#[derive(Debug, Clone, PartialEq)]
pub enum Way {
    /// With the address that people have entered
    Address,
    /// SSH to a linked device, for a session there. This is its `remote-computer`, which knows how.
    Shell(String),
    /// The screen of a linked device
    Linked { device: String, is_own: bool },
    /// A linked device wants to have its screen shown here. It is one that was made for this if `is_extra`.
    Here {
        device: String,
        path: PathBuf,
        is_extra: bool,
    },
}

enum Line {
    None,
    Ours(Ours),
    Vnc(Box<Vnc>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    /// The window has no size yet.
    New,
    /// What it waits for
    Waiting(String),
    Shown,
    /// It connects again by itself after a while.
    Lost(String),
    /// Why, and what the button says that connects again
    Stopped(String, &'static str),
}

/// Something that people are asked
enum Asked {
    Ssh(Question),
    /// A VNC server wants a password.
    Vnc,
    /// Whether to end the session
    End,
    /// Only something to read
    Note,
}

/// The text of a clipboard, which is all that VNC has
#[derive(Default)]
struct Text {
    /// Whoever has copied some here, and whether the other side has heard of it
    here: Option<String>,
    is_new: bool,
    /// The other side has some.
    is_there: bool,
    /// What we have on our clipboard from there
    copied: Option<(String, String)>,
    asked: Option<u64>,
}

pub struct Viewer {
    pub n: u32,
    pub computer: Computer,
    pub way: Way,
    /// The number of a `?reach`
    reaching: Option<u64>,
    line: Line,
    /// What comes from a connection before this one is too late.
    epoch: u32,
    pub phase: Phase,
    asked: Option<Asked>,
    /// Something was shown since the last time that someone connected by hand.
    was_shown: bool,
    /// Objects of a session couldn't be shown here.
    only_pictures: bool,
    /// The other computer has a newer version, and someone should know why it isn't as fast as it could be. `None` once they do.
    pub older: Option<bool>,
    backoff: Backoff,
    /// Since when it is shown
    since: Option<Instant>,
    retry: Option<Instant>,
    /// The other side lets us do something.
    is_allowed: bool,
    pub view_only: bool,
    /// What the stream for keys and pointers has to say, so that it belongs to that of the screen
    token: String,
    /// It was asked whether we may do something there, and whether someone wanted that just now.
    asks_control: Option<bool>,
    /// The screens there, and the one that is shown
    pub screens: Vec<Choice>,
    pub screen: String,
    /// What is pressed now, and when to say next that it still is
    held: BTreeSet<String>,
    hold: Option<Instant>,
    /// Until when the toolbar is there in the full screen without a pointer
    says: Option<Instant>,
    /// There is no reason for this window any more.
    pub is_over: bool,
    pub mode: Mode,
    /// A VNC server can change its size.
    can_resize: bool,
    pub is_full: bool,
    has_bar: bool,
    has_focus: bool,
    seat: String,
    /// Of the view, and how many pixels to draw for a logical one
    view: (f64, f64),
    scale: f32,
    /// The number of the `buffer`, and how large the screen in it is
    shown: Option<(u32, (f64, f64))>,
    place: Place,
    at: (f64, f64),
    resize: Option<Instant>,
    /// The size that the other side was told last
    wished: Option<Size>,
    beat: Option<Instant>,
    heard: Option<Instant>,
    latency: Option<Duration>,
    pointers: Pointers,
    clips: Clips,
    text: Text,
    next: u32,
    last: Option<Thumb>,
    pub drawn: Drawn,
}

/// What is in each place of the window
#[derive(Default)]
pub struct Drawn {
    pub bar: Parts,
    pub cover: Parts,
    pub menus: Parts,
}

impl Viewer {
    pub fn new(n: u32, computer: Computer, way: Way, env: &Env) -> Self {
        let sender = env.sender.clone();
        let asks = move |question| {
            let _ = sender.send(Input::News(n, 0, News::Asks(question)));
        };
        if let Err(e) = ask::listen(&env.folder.join(n.to_string()), asks) {
            tracing::error!("nobody can be asked for a password: {e}");
        }
        let mode = match (computer.kind, &way) {
            (Kind::Session, _) | (_, Way::Here { is_extra: true, .. }) => Mode::Match,
            _ => Mode::Fit,
        };
        Self {
            n,
            view_only: computer.view_only,
            computer,
            way,
            reaching: None,
            line: Line::None,
            epoch: 0,
            phase: Phase::New,
            asked: None,
            was_shown: false,
            only_pictures: false,
            older: Some(false),
            backoff: Backoff::with(&[1, 2, 4, 8, 16, 30]),
            since: None,
            retry: None,
            is_allowed: false,
            token: String::new(),
            asks_control: None,
            screens: Vec::new(),
            screen: String::new(),
            held: BTreeSet::new(),
            hold: None,
            says: None,
            is_over: false,
            mode,
            can_resize: false,
            is_full: false,
            has_bar: true,
            has_focus: false,
            seat: String::new(),
            view: (0.0, 0.0),
            scale: 1.0,
            shown: None,
            place: Place::default(),
            at: (0.0, 0.0),
            resize: None,
            wished: None,
            beat: None,
            heard: None,
            latency: None,
            pointers: Pointers::new(n),
            clips: Clips::new(&env.client, None).numbered(n),
            text: Text::default(),
            next: 0,
            last: None,
            drawn: Drawn::default(),
        }
    }

    fn page(&self, env: &Env, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&env.out);
    }

    fn id(&self, name: &str) -> String {
        format!("{name}{}", self.n)
    }

    pub fn draw(&mut self, env: &Env) {
        let mut page = Page::new(());
        draw::viewer(self, &mut page);
        page.send(&env.out);
    }

    /// Whether there is something to see that isn't old
    pub fn is_shown(&self) -> bool {
        self.phase == Phase::Shown
    }

    /// Whether the other side can be made as large as the window
    pub fn can_match(&self) -> bool {
        if let Way::Here { is_extra, .. } = self.way {
            return is_extra;
        }
        match self.computer.kind {
            Kind::Session => true,
            Kind::Share => false,
            Kind::Vnc => self.can_resize,
        }
    }

    /// Whether what people do goes to the other side
    pub fn can_act(&self) -> bool {
        self.is_shown() && self.is_allowed && !self.view_only
    }

    /// We may only look, and there is nobody to ask for more.
    pub fn is_locked(&self) -> bool {
        self.is_shown() && !self.is_allowed && !matches!(self.way, Way::Linked { .. })
    }

    pub fn is_view_only(&self) -> bool {
        self.view_only || (self.is_shown() && !self.is_allowed)
    }

    /// Whether another device wants to have its screen here
    pub fn is_here(&self) -> bool {
        matches!(self.way, Way::Here { .. })
    }

    /// Whether the other device could be asked for control
    pub fn can_ask(&self) -> bool {
        let is_linked = matches!(self.way, Way::Linked { .. });
        is_linked && self.is_shown() && !self.is_allowed && self.asks_control.is_none()
    }

    pub fn has_toolbar(&self) -> bool {
        !self.is_full || self.has_bar
    }

    /// What is below the title
    pub fn status(&self) -> String {
        if !self.is_shown() {
            return String::new();
        }
        match &self.way {
            Way::Here { is_extra: true, .. } => {
                return tr!("Uses this device as a display").to_owned();
            }
            Way::Here { .. } => return tr!("Shows its screen here").to_owned(),
            _ if self.asks_control.is_some() => return tr!("Requesting control…").to_owned(),
            _ => {}
        }
        let is_silent = self.heard.is_some_and(|h| h.elapsed() > SILENT);
        let time = match self.latency {
            _ if is_silent => tr!("Not responding").to_owned(),
            Some(time) if time < Duration::from_millis(1) => tr!("< 1 ms").to_owned(),
            Some(time) => tr!("{number} ms", number = time.as_millis()),
            None => String::new(),
        };
        match (self.can_act(), time.as_str()) {
            (true, _) => time,
            (false, "") => tr!("View only").to_owned(),
            (false, _) => tr!("View only · {time}", time),
        }
    }

    // -- Connecting -----------------------------------------------------------

    /// As soon as it is known how large it is
    fn is_ready(&self) -> bool {
        self.view.0 >= 1.0 && self.view.1 >= 1.0
    }

    fn size(&self) -> Size {
        let size = Size {
            width: self.view.0 as u32,
            height: self.view.1 as u32,
            scale: self.scale,
        };
        size.sensible()
    }

    /// Someone wants to have it, unlike [`Viewer::connect`], which is also for doing it again by itself.
    pub fn connect_now(&mut self, env: &Env) {
        (self.was_shown, self.since) = (false, None);
        self.backoff.reset();
        self.connect(env);
    }

    fn connect(&mut self, env: &Env) {
        self.end_line(env);
        if !self.is_ready() {
            self.phase = Phase::New;
            return;
        }
        self.phase = match &self.phase {
            Phase::Lost(why) => Phase::Lost(why.clone()),
            _ => Phase::Waiting(tr!("Connecting…").to_owned()),
        };
        let (n, epoch, sender) = (self.n, self.epoch, env.sender.clone());
        let door = env.folder.join(n.to_string());
        if self.computer.kind == Kind::Vnc {
            let tell = move |news| {
                let _ = sender.send(Input::News(n, epoch, News::Vnc(news)));
            };
            vnc::start(self.computer.clone(), door, tell);
            return self.draw(env);
        }
        let tell: ours::Tell = Arc::new(move |news| {
            let _ = sender.send(Input::News(n, epoch, News::Ours(news)));
        });
        if let Way::Shell(computer) = &self.way {
            // The keys are exchanged anew each time, and people may be asked for that.
            let seq = u64::from(n) << 32 | u64::from(epoch);
            self.reaching = Some(seq);
            let nothing: [Prop; 0] = [];
            env.out
                .batch(|em| em.request("reach", seq, computer, &nothing));
            return self.draw(env);
        }
        let start = self.start(env);
        match &self.way {
            Way::Linked { device, .. } => {
                match new_token() {
                    Ok(token) => self.token = token,
                    Err(e) => {
                        tracing::error!("there are no random numbers: {e}");
                        return self.gone(Why::Other, env);
                    }
                }
                let token = self.token.clone();
                linked::look(env.asker.clone(), device.clone(), token, start, tell);
            }
            Way::Here { path, .. } => linked::here(path.clone(), start, tell),
            _ => self.log_in(None, start, tell, env),
        }
        self.draw(env);
    }

    /// What the other side has to know first
    fn start(&mut self, env: &Env) -> ToHost {
        let size = self.size();
        self.wished = Some(size);
        let has_objects = self.computer.kind == Kind::Session && !self.only_pictures;
        let has_objects = has_objects && near::compositor().is_some();
        ToHost::Start {
            kind: match self.computer.kind {
                Kind::Share => messages::Kind::Share,
                _ => messages::Kind::Session,
            },
            name: env.name.clone(),
            size,
            // If a session has ended, nobody wants an empty one instead without knowing.
            may_start: !self.was_shown,
            version: if has_objects { VERSION } else { 0 },
        }
    }

    fn log_in(&mut self, linked: Option<&ssh::Linked>, start: ToHost, tell: ours::Tell, env: &Env) {
        let mut command = ssh::host(&self.computer, linked);
        ssh::prepare(&mut command, &env.folder.join(self.n.to_string()));
        match Ours::start(command, start, tell) {
            Ok(line) => self.line = Line::Ours(line),
            Err(why) => self.gone(why, env),
        }
    }

    /// The answer to `?reach`. Returns whether it was for this.
    pub fn reached(&mut self, seq: u64, props: &[Prop], env: &Env) -> bool {
        if self.reaching != Some(seq) {
            return false;
        }
        self.reaching = None;
        if let (Some(config), Some(host)) = (get(props, "config"), get(props, "host")) {
            let linked = ssh::Linked {
                config: config.to_owned(),
                host: host.to_owned(),
            };
            let (n, epoch, sender) = (self.n, self.epoch, env.sender.clone());
            let tell: ours::Tell = Arc::new(move |news| {
                let _ = sender.send(Input::News(n, epoch, News::Ours(news)));
            });
            let start = self.start(env);
            self.log_in(Some(&linked), start, tell, env);
            self.draw(env);
            return true;
        }
        let name = self.computer.title();
        let why = match get(props, "message") {
            Some(why) => cut(why, 400),
            None => tr!("Can’t connect to “{name}”", name),
        };
        self.gone(Why::Said(why, has(props, "again")), env);
        true
    }

    /// `byo-remote` says how it is with the `remote-computer`, such as that people are asked.
    pub fn noted(&mut self, note: &str, env: &Env) {
        let is_first = matches!(self.phase, Phase::Waiting(_));
        if self.reaching.is_some() && is_first && !note.is_empty() {
            self.phase = Phase::Waiting(note.to_owned());
            self.draw(env);
        }
    }

    /// Ask whether we may do something there, too. `is_wanted` if someone wants that just now, and so has to know why not.
    fn ask_control(&mut self, is_wanted: bool, env: &Env) {
        let Way::Linked { device, .. } = &self.way else {
            return;
        };
        if !self.can_ask() {
            return;
        }
        let (n, epoch, sender) = (self.n, self.epoch, env.sender.clone());
        let tell: ours::Tell = Arc::new(move |news| {
            let _ = sender.send(Input::News(n, epoch, News::Ours(news)));
        });
        linked::control(env.asker.clone(), device.clone(), self.token.clone(), tell);
        self.asks_control = Some(is_wanted);
        self.draw(env);
    }

    /// A device can be reached again.
    pub fn is_back(&mut self, device: &str) {
        let is_it = matches!(&self.way, Way::Linked { device: own, .. } if own == device);
        if is_it && self.retry.is_some() {
            self.retry = Some(Instant::now());
        }
    }

    /// A screen that was here comes again, after the connection was lost.
    pub fn come_back(&mut self, way: Way, env: &Env) {
        self.way = way;
        self.connect(env);
    }

    /// Nothing that comes from the connection now counts any more.
    fn end_line(&mut self, env: &Env) {
        self.epoch += 1;
        self.keep_thumb();
        self.line = Line::None;
        self.is_allowed = false;
        self.asks_control = None;
        self.reaching = None;
        self.held.clear();
        self.hold = None;
        self.can_resize = false;
        (self.retry, self.beat, self.heard, self.latency) = (None, None, None, None);
        (self.resize, self.wished) = (None, None);
        self.draw_pointer(env);
        self.end_question(env);
        self.clips.start_over(&env.out);
        self.text.is_there = false;
        self.text.is_new = self.text.here.is_some();
    }

    fn keep_thumb(&mut self) {
        let new = match &self.line {
            Line::Ours(line) => line.thumb(),
            Line::Vnc(line) => line.thumb(),
            Line::None => None,
        };
        // Before anything was shown, it would only be black.
        if self.was_shown && new.is_some() {
            self.last = new;
        }
    }

    /// The window is gone. Returns what it looked like last.
    pub fn finish(&mut self, env: &Env) -> Option<Thumb> {
        self.release();
        if let (Way::Here { .. }, Line::Ours(line)) = (&self.way, &self.line) {
            // Otherwise, the other device tries to have it here again.
            line.send(&ToHost::End);
        }
        self.end_line(env);
        if let Some((id, _)) = self.text.copied.take() {
            self.page(env, |page| page.remove("clipboard", &id));
        }
        self.page(env, |page| {
            if let Some((number, _)) = self.shown {
                page.remove("buffer", &self.buffer(number));
            }
            self.pointers.remove(page);
        });
        let _ = std::fs::remove_file(env.folder.join(self.n.to_string()));
        self.last.take()
    }

    /// The other side doesn't want to, or not any more, so there is no point in trying again.
    fn stop(&mut self, why: String, button: &'static str, env: &Env) {
        self.end_line(env);
        self.phase = Phase::Stopped(why, button);
        self.draw(env);
    }

    fn gone(&mut self, why: Why, env: &Env) {
        let name = self.computer.title().to_owned();
        if let Phase::Stopped(..) = self.phase {
            return self.end_line(env);
        }
        if self.is_here() {
            self.end_line(env);
            // The other device comes again if it can.
            self.is_over = !self.was_shown;
            self.phase = Phase::Lost(tr!("The connection to “{name}” was lost", name));
            self.retry = Some(Instant::now() + RETURNING);
            return self.draw(env);
        }
        if !(self.was_shown && why.can_pass()) {
            let text = why.text(&name, self.computer.kind == Kind::Vnc);
            return self.stop(text, tr!("Try Again"), env);
        }
        self.end_line(env);
        self.phase = Phase::Lost(tr!("The connection to “{name}” was lost", name));
        let lasted = self.since.take().map_or(Duration::ZERO, |s| s.elapsed());
        self.retry = Some(Instant::now() + self.backoff.ended(lasted));
        self.draw(env);
    }

    /// When there is something to do next
    pub fn wait(&self) -> Option<Instant> {
        [self.retry, self.resize, self.beat, self.hold, self.says]
            .into_iter()
            .flatten()
            .min()
    }

    /// Do what it is time for.
    pub fn tick(&mut self, now: Instant, env: &Env) {
        let is_due = |time: &mut Option<Instant>| time.take_if(|t| *t <= now).is_some();
        if is_due(&mut self.retry) {
            match self.is_here() {
                true => self.is_over = true,
                false => self.connect(env),
            }
        }
        if is_due(&mut self.resize) {
            match self.phase {
                Phase::New => self.connect(env),
                _ => self.wish_size(),
            }
        }
        if is_due(&mut self.hold)
            && let Line::Ours(line) = &self.line
        {
            line.hold();
            self.hold = (!self.held.is_empty()).then(|| now + Duration::from_millis(HOLDING));
        }
        if is_due(&mut self.says) && self.is_full {
            self.has_bar = false;
            self.draw(env);
        }
        if is_due(&mut self.beat) {
            if let Line::Ours(line) = &self.line {
                line.ping();
                self.beat = Some(now + BEAT);
            }
            self.draw(env);
        }
    }

    fn wish_size(&mut self) {
        let size = self.size();
        if self.mode != Mode::Match || !self.is_shown() || self.wished == Some(size) {
            return;
        }
        match &self.line {
            Line::Ours(line) if self.can_match() => {
                line.send(&ToHost::Resize(size));
            }
            Line::Vnc(line) if self.can_resize => {
                let side = |side: f64| (side * f64::from(self.scale)) as u32;
                line.client().resize(side(self.view.0), side(self.view.1));
            }
            _ => return,
        }
        self.wished = Some(size);
    }

    // -- What comes -----------------------------------------------------------

    pub fn news(&mut self, epoch: u32, news: News, env: &Env) {
        match news {
            News::Asks(question) => self.ask(question, env),
            _ if epoch != self.epoch => {}
            News::Ours(news) => self.ours(news, env),
            News::Vnc(news) => self.vnc(news, env),
        }
    }

    fn ours(&mut self, news: ours::News, env: &Env) {
        match news {
            ours::News::Open(line) => self.line = Line::Ours(*line),
            ours::News::Asking => self.state(State::Asking, env),
            ours::News::Control(control) => self.controls(control, env),
            ours::News::Screens(all, shown) => {
                (self.screens, self.screen) = (all, shown);
                self.draw(env);
            }
            ours::News::State(state) => self.state(state, env),
            ours::News::Shows(shows) => self.show_ours(&shows, env),
            ours::News::Pointer(pointer) => self.pointer(&pointer, env),
            ours::News::Clip(clip) => {
                if env.has_clipboard && self.can_act() {
                    let mut say = Say::new();
                    self.clips.heard(clip, &env.out, &mut say);
                    self.say(say);
                }
            }
            ours::News::Latency(time) => {
                self.latency = Some(time);
                self.heard = Some(Instant::now());
                self.draw(env);
            }
            ours::News::Older => self.older = self.older.map(|_| true),
            ours::News::OnlyPictures => {
                self.only_pictures = true;
                self.connect(env);
            }
            ours::News::Gone(why) => self.gone(why, env),
        }
    }

    fn state(&mut self, state: State, env: &Env) {
        let name = self.computer.title().to_owned();
        let (why, button) = match state {
            State::Starting => {
                self.phase = Phase::Waiting(tr!("Starting a session…").to_owned());
                return self.draw(env);
            }
            State::Asking => {
                self.phase = Phase::Waiting(tr!("Waiting for approval on “{name}”…", name));
                return self.draw(env);
            }
            State::Ready | State::ReadyToLook => {
                self.is_allowed = state == State::Ready;
                return match self.is_shown() {
                    true => self.change_control(env),
                    false => self.begin(env),
                };
            }
            // Whoever has shown it here has ended that.
            _ if self.is_here() => {
                self.is_over = true;
                return;
            }
            State::Denied => (tr!("“{name}” declined the request", name), tr!("Try Again")),
            State::NoDesktop => (
                tr!("Nobody is logged in to BYO/OS on “{name}”", name),
                tr!("Try Again"),
            ),
            State::Busy => (
                tr!(
                    "Someone else is already viewing the screen of “{name}”",
                    name
                ),
                tr!("Try Again"),
            ),
            State::Taken => (
                tr!("This session was opened on another computer").to_owned(),
                tr!("Connect"),
            ),
            State::Ended if self.computer.kind == Kind::Session => (
                tr!("The session has ended").to_owned(),
                tr!("Start New Session"),
            ),
            State::Ended => (
                tr!("“{name}” stopped sharing its screen", name),
                tr!("Try Again"),
            ),
            State::Broken => (
                tr!(
                    "The session on “{name}” couldn’t be started. For details, see \
                     ~/.local/share/byo-os/remote/session.log there.",
                    name
                ),
                tr!("Try Again"),
            ),
            State::Off => (
                tr!("Screen sharing is turned off on “{name}”", name),
                tr!("Try Again"),
            ),
        };
        self.stop(why, button, env);
    }

    /// There is a screen from now on.
    fn begin(&mut self, env: &Env) {
        self.phase = Phase::Shown;
        self.was_shown = true;
        self.since = Some(Instant::now());
        self.end_question(env);
        self.beat = Some(Instant::now());
        // The window may be larger now than when it was asked.
        self.wish_size();
        if self.has_focus {
            self.offer(env);
        }
        self.draw_pointer(env);
        self.draw(env);
        let (id, seat) = (self.id("screen"), self.seat.clone());
        self.page(env, |page| page.focus(&id, &seat));
        // On devices of others, people may be asked for that, so it has to be wanted.
        if matches!(self.way, Way::Linked { is_own: true, .. }) && !self.view_only {
            self.ask_control(false, env);
        }
    }

    /// The other side lets us do something now, or doesn't any more.
    fn change_control(&mut self, env: &Env) {
        if !self.is_allowed {
            self.held.clear();
            self.hold = None;
            if let Line::Ours(line) = &mut self.line {
                line.set_control(None);
            }
        } else if self.has_focus {
            self.offer(env);
        }
        self.draw_pointer(env);
        self.draw(env);
    }

    /// The answer to the question whether we may do something. If so, the other side says [`State::Ready`] as well.
    fn controls(&mut self, control: Result<Link, Error>, env: &Env) {
        let is_wanted = self.asks_control.take() == Some(true);
        match control {
            Ok(control) => match &mut self.line {
                Line::Ours(line) => line.set_control(Some(control)),
                _ => control.close(),
            },
            Err(e) => {
                tracing::info!("this screen can only be viewed: {e}");
                if is_wanted {
                    self.tell_why(&e, env);
                }
            }
        }
        self.draw(env);
    }

    fn tell_why(&mut self, why: &Error, env: &Env) {
        self.end_question(env);
        self.asked = Some(Asked::Note);
        let text = why.text(self.computer.title());
        let (id, window) = (self.id("ask"), self.id("w"));
        self.page(env, |page| {
            Alert::new(tr!("You can only view this screen"))
                .text(&text)
                .with("app-id", APP)
                .parent(&window)
                .put(&id, page);
        });
    }

    fn vnc(&mut self, news: vnc::News, env: &Env) {
        match news {
            vnc::News::There(client, errors) => {
                self.line = Line::Vnc(Box::new(Vnc::new(client, errors)));
                self.show_vnc(env);
                if self.has_focus {
                    self.offer(env);
                }
            }
            vnc::News::Failed(why) => self.gone(why, env),
            vnc::News::Said(event) => self.vnc_event(event, env),
        }
    }

    fn vnc_event(&mut self, event: Event, env: &Env) {
        match event {
            Event::NeedsPassword => {
                self.end_question(env);
                self.asked = Some(Asked::Vnc);
                self.page(env, |page| {
                    draw::ask(self.n, self.computer.title(), &Prompt::Password, page);
                });
            }
            Event::Connected { .. } => {
                self.is_allowed = true;
                self.begin(env);
                self.show_vnc(env);
            }
            Event::Size(..) | Event::Picture => self.show_vnc(env),
            Event::Cursor(cursor) => {
                let Line::Vnc(line) = &mut self.line else {
                    return;
                };
                let id = self.pointers.next();
                match line.pointer(&cursor, &id) {
                    Some((props, value)) => self.pointers.set(Some((id, props)), value),
                    None if cursor.is_hidden() => self.pointers.set(None, "none".to_owned()),
                    None => self.pointers.set(None, "default".to_owned()),
                }
                self.draw_pointer(env);
            }
            Event::CanResize => {
                self.can_resize = true;
                self.wish_size();
                self.draw(env);
            }
            Event::HasText(has_text) => self.text.is_there = has_text,
            Event::Text(text) => self.copy_text(text, env),
            Event::WantsText => self.ask_text(env),
            Event::Closed(problem) => {
                let why = match &self.line {
                    Line::Vnc(line) => line.why(problem),
                    _ => Why::Other,
                };
                self.gone(why, env);
            }
            Event::Name(_) | Event::IsRelative(_) | Event::Bell => {}
        }
    }

    // -- The picture ----------------------------------------------------------

    fn buffer(&self, number: u32) -> String {
        format!("pixels{}-{number}", self.n)
    }

    fn show_vnc(&mut self, env: &Env) {
        let Line::Vnc(line) = &mut self.line else {
            return;
        };
        if let Some(props) = line.show() {
            self.put_vnc(&props, env);
        }
    }

    fn put_vnc(&mut self, props: &[Prop], env: &Env) {
        let side = |name| number(props, name).unwrap_or(1.0) / f64::from(self.scale);
        let size = (side("width"), side("height"));
        // Each connection has memory and numbers of its own.
        self.show(self.epoch, size, props, env);
    }

    fn show_ours(&mut self, shows: &ours::Shows, env: &Env) {
        // Each connection counts from 1 again, but nothing may have the name of something that was there before.
        let number = self.epoch << 12 | shows.number;
        self.show(number, shows.size, &shows.props, env);
    }

    fn show(&mut self, number: u32, size: (f64, f64), props: &[Prop], env: &Env) {
        let new = Some((number, size));
        let old = std::mem::replace(&mut self.shown, new);
        let mut page = Page::new(());
        page.put("buffer", &self.buffer(number), props);
        if old != new {
            self.lay_out(&mut page);
            if let Some((old, _)) = old.filter(|(old, _)| *old != number) {
                page.remove("buffer", &self.buffer(old));
            }
        }
        page.send(&env.out);
    }

    /// Put the picture where it belongs now.
    fn lay_out(&mut self, page: &mut Page) {
        let Some((number, size)) = self.shown else {
            return;
        };
        self.place = fit::place(self.mode, self.view, size, self.at);
        let Place { x, y, scale, .. } = self.place;
        let props = [
            val("left", x.to_string()),
            val("top", y.to_string()),
            val("width", (size.0 * scale).to_string()),
            val("height", (size.1 * scale).to_string()),
            val("background-image", format!("$buf({})", self.buffer(number))),
        ];
        page.patch("view", &self.id("picture"), &props);
    }

    pub fn released(&mut self, number: u32, props: &[Prop], env: &Env) {
        match &mut self.line {
            Line::Ours(line) if number >> 12 == self.epoch => {
                line.released(number & 0xfff, props);
            }
            Line::Vnc(line) if number == self.epoch => {
                if let Some(props) = line.released(props) {
                    self.put_vnc(&props, env);
                }
            }
            _ => {}
        }
    }

    fn pointer(&mut self, pointer: &Pointer, env: &Env) {
        self.pointers.change(pointer);
        self.draw_pointer(env);
    }

    /// If one can only look, the pointer is ours.
    fn draw_pointer(&mut self, env: &Env) {
        let mut page = Page::new(());
        let value = self.pointers.put(self.can_act(), &mut page);
        page.patch("view", &self.id("screen"), &[val("cursor", value)]);
        page.send(&env.out);
    }

    // -- Questions ------------------------------------------------------------

    fn ask(&mut self, question: Question, env: &Env) {
        let is_over = matches!(self.phase, Phase::Stopped(..) | Phase::New);
        if is_over {
            // It is from a connection that nobody wants any more.
            return;
        }
        self.end_question(env);
        match ssh::prompt(&question.text, &question.hint) {
            Prompt::Say(text) => {
                self.phase = Phase::Waiting(text);
                self.draw(env);
            }
            prompt => {
                self.page(env, |page| {
                    draw::ask(self.n, self.computer.title(), &prompt, page);
                });
            }
        }
        self.asked = Some(Asked::Ssh(question));
    }

    fn end_question(&mut self, env: &Env) {
        if self.asked.take().is_some() {
            let id = self.id("ask");
            self.page(env, |page| page.remove("alert", &id));
        }
    }

    fn answered(&mut self, answer: Answer, env: &Env) {
        let Some(asked) = self.asked.take() else {
            return;
        };
        let id = self.id("ask");
        self.page(env, |page| page.remove("alert", &id));
        if answer.button == "cancel" {
            if !matches!(asked, Asked::End | Asked::Note) {
                self.stop(
                    tr!("The connection was canceled").to_owned(),
                    tr!("Connect"),
                    env,
                );
            }
            return;
        }
        match asked {
            // For passwords it is what was typed, and `yes` for the others.
            Asked::Ssh(question) => question.answer(match answer.button {
                "send" => answer.text,
                _ => "yes",
            }),
            Asked::Vnc => {
                if let Line::Vnc(line) = &self.line {
                    line.client().sign_in(answer.text);
                }
            }
            Asked::Note => {}
            Asked::End => {
                if let Line::Ours(line) = &self.line {
                    line.send(&ToHost::End);
                }
            }
        }
    }

    // -- The clipboard --------------------------------------------------------

    fn say(&self, clips: Say) {
        if let Line::Ours(line) = &self.line {
            line.send_clips(clips);
        }
    }

    /// Someone is about to do something there, so the other side has to know what can be pasted.
    fn offer(&mut self, env: &Env) {
        if !env.has_clipboard || !self.can_act() {
            return;
        }
        match &self.line {
            Line::Ours(_) => {
                let mut say = Say::new();
                self.clips.offer(&mut say);
                self.say(say);
            }
            Line::Vnc(line) if std::mem::take(&mut self.text.is_new) => {
                line.client().has_text(self.text.here.is_some());
            }
            _ => {}
        }
    }

    /// They go on here, and may want to paste what they have copied there.
    fn fetch(&mut self, env: &Env) {
        if !env.has_clipboard || !self.can_act() {
            return;
        }
        match &self.line {
            Line::Vnc(line) if std::mem::take(&mut self.text.is_there) => line.client().ask_text(),
            _ => self.clips.show(&env.out),
        }
    }

    fn copy_text(&mut self, text: String, env: &Env) {
        if !env.has_clipboard || text.is_empty() {
            return;
        }
        self.next += 1;
        let id = format!("text{}-{}", self.n, self.next);
        let old = self.text.copied.replace((id.clone(), text));
        self.page(env, |page| {
            page.put("clipboard", &id, &[val("types", TEXT)]);
            if let Some((old, _)) = old {
                page.remove("clipboard", &old);
            }
        });
    }

    fn ask_text(&mut self, env: &Env) {
        let Some(owner) = self.text.here.clone().filter(|_| env.has_clipboard) else {
            return;
        };
        self.next += 1;
        // Other questions about clipboards have numbers from `Clips`, which are below these.
        let seq = 1_u64 << 63 | u64::from(self.n) << 32 | u64::from(self.next);
        self.text.asked = Some(seq);
        let kind = [val("type", TEXT)];
        env.out.batch(|em| em.request("paste", seq, &owner, &kind));
    }

    /// What it has to hear of all commands. Returns whether it was for this.
    pub fn command(&mut self, command: &Command, env: &Env) -> bool {
        if self.computer.kind != Kind::Vnc {
            let mut say = Say::new();
            let is_ours = self.clips.command(command, &env.out, &mut say);
            if env.has_clipboard {
                self.say(say);
            }
            return is_ours;
        }
        match command {
            Command::Upsert { kind, id, props } if kind == "clipboard" => {
                let own = format!("{}:text{}-", env.client, self.n);
                let seat = get(props, "seat");
                let is_ours = seat.is_none_or(|s| s.ends_with(":seat")) && !has(props, "primary");
                if id.starts_with(&own) || !is_ours {
                    return true;
                }
                let types: Vec<&str> = get(props, "types")
                    .unwrap_or_default()
                    .split(',')
                    .map(str::trim)
                    .collect();
                let is_text = types.iter().any(|t| mime::is_same(t, TEXT));
                let is_secret = has(props, "secret") || mime::is_secret(&types);
                self.text.here = (is_text && !is_secret).then(|| id.to_string());
                self.text.is_new = true;
            }
            Command::Destroy { kind, id } if kind == "clipboard" => {
                if self.text.here.as_deref() == Some(&**id) {
                    self.text.here = None;
                    self.text.is_new = true;
                }
            }
            Command::Request {
                kind, seq, targets, ..
            } if kind.as_str() == "paste" => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let target = target.rsplit(':').next().unwrap_or_default();
                let Some((_, text)) = self.text.copied.as_ref().filter(|(id, _)| id == target)
                else {
                    return false;
                };
                let answer = [val("type", TEXT), val("text", text.as_str())];
                env.out.batch(|em| em.response("paste", *seq, &answer));
            }
            Command::Response {
                kind, seq, props, ..
            } if kind.as_str() == "paste" && self.text.asked == Some(*seq) => {
                self.text.asked = None;
                let text = match (get(props, "text"), get(props, "path")) {
                    (Some(text), _) => Some(text.to_owned()),
                    (_, Some(path)) => byo::memory::read(path, MOST_TEXT)
                        .ok()
                        .and_then(|data| String::from_utf8(data).ok()),
                    _ => None,
                };
                if let (Some(text), Line::Vnc(line)) = (text, &self.line) {
                    line.client().give_text(&text);
                }
            }
            _ => return false,
        }
        true
    }

    // -- What people do -------------------------------------------------------

    /// A linked device lets go of everything unless it hears again and again that it is still pressed.
    fn hold(&mut self, what: String, is_down: bool) {
        let has_control = matches!(&self.line, Line::Ours(line) if line.has_control());
        match is_down && has_control {
            true => self.held.insert(what),
            false => self.held.remove(&what),
        };
        if self.held.is_empty() {
            self.hold = None;
        } else if self.hold.is_none() {
            self.hold = Some(Instant::now() + Duration::from_millis(HOLDING));
        }
    }

    fn release(&mut self) {
        self.held.clear();
        self.hold = None;
        match &mut self.line {
            Line::Ours(line) => line.send(&ToHost::Release),
            Line::Vnc(line) => line.release(),
            Line::None => {}
        }
    }

    pub fn set_mode(&mut self, mode: Mode, env: &Env) {
        if mode == Mode::Match && !self.can_match() {
            return;
        }
        self.mode = mode;
        self.wish_size();
        let mut page = Page::new(());
        self.lay_out(&mut page);
        page.send(&env.out);
        self.draw(env);
    }

    /// Something from the menu or a button. Returns whether there was something to do.
    pub fn act(&mut self, name: &str, seat: &str, env: &Env) -> bool {
        let window = self.id("w");
        match name {
            "connect" => self.connect_now(env),
            "hide-note" => {
                self.older = None;
                self.draw(env);
            }
            "match" => self.set_mode(Mode::Match, env),
            "fit" => self.set_mode(Mode::Fit, env),
            "actual" => self.set_mode(Mode::Actual, env),
            "full" => {
                let is_full = self.is_full;
                self.page(env, |page| page.toggle_full(&window, is_full));
            }
            "control" | "view-only" if self.can_ask() => {
                self.view_only = false;
                self.ask_control(true, env);
            }
            "view-only" => {
                self.release();
                self.view_only = !self.view_only;
                self.draw_pointer(env);
                self.draw(env);
            }
            name if name.starts_with("screen-") => {
                let at = name["screen-".len()..].parse::<usize>().ok();
                let choice = at.and_then(|at| self.screens.get(at));
                if let (Some(choice), Line::Ours(line)) = (choice, &self.line) {
                    line.choose(&choice.id);
                }
            }
            "end-session" if self.is_shown() && self.computer.kind == Kind::Session => {
                self.end_question(env);
                self.asked = Some(Asked::End);
                self.page(env, |page| draw::end(self.n, self.computer.title(), page));
            }
            "toolbar" => {
                let props = (!seat.is_empty()).then(|| val("seat", seat));
                let bar = self.id("bar");
                self.page(env, |page| {
                    page.message("customize", &bar, props.as_slice())
                });
            }
            _ => return false,
        }
        true
    }

    /// `name` is the ID of what it is about, without our number. Returns whether it was handled.
    pub fn event(&mut self, kind: &str, name: &str, props: &[Prop], env: &Env) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        match (name, kind) {
            ("w", "configure") => {
                let is_full = get(props, "mode") == Some("fullscreen");
                if std::mem::replace(&mut self.is_full, is_full) != is_full {
                    self.has_bar = !is_full;
                    if is_full && self.is_here() {
                        // Whose screen it is has to be clear, and how to end it, also without a pointer.
                        self.has_bar = true;
                        self.says = Some(Instant::now() + SAYING);
                    }
                    self.draw(env);
                }
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    let id = self.id("w");
                    self.page(env, |page| page.patch("app-window", &id, &size));
                }
            }
            ("w", "activate") => {
                seat.clone_into(&mut self.seat);
                let id = self.id("screen");
                self.page(env, |page| page.focus(&id, seat));
            }
            ("ask", "press") => self.answered(Answer::of(props), env),
            ("screen", "resize") => self.resized(props, env),
            ("screen", "focus") => {
                seat.clone_into(&mut self.seat);
                self.has_focus = true;
                self.offer(env);
            }
            ("screen", "blur") => {
                self.has_focus = false;
                if self.can_act() {
                    self.release();
                    self.fetch(env);
                }
            }
            ("screen", "keydown") if self.is_here() && get(props, "key") == Some("Escape") => {
                if self.is_full {
                    let id = self.id("w");
                    self.page(env, |page| page.toggle_full(&id, true));
                }
            }
            ("screen", "keydown" | "keyup") => return self.key(kind == "keydown", props),
            ("screen", "textinput") => return self.typed(get(props, "text").unwrap_or_default()),
            ("screen", _) => return self.pointer_event(kind, props, env),
            _ => return false,
        }
        true
    }

    fn resized(&mut self, props: &[Prop], env: &Env) {
        let side = |name| number(props, name).unwrap_or(0.0);
        self.view = (side("width"), side("height"));
        let scale = number(props, "scale").unwrap_or(1.0) as f32;
        self.scale = if scale > 0.0 { scale } else { 1.0 };
        if self.phase == Phase::New {
            if self.is_here() && !self.is_full {
                self.resize = Some(Instant::now() + FILLING);
                return;
            }
            return self.connect(env);
        }
        self.resize = Some(Instant::now() + SETTLED);
        let mut page = Page::new(());
        self.lay_out(&mut page);
        page.send(&env.out);
    }

    fn key(&mut self, is_down: bool, props: &[Prop]) -> bool {
        if !self.can_act() {
            return false;
        }
        let text = |name| get(props, name).unwrap_or_default().to_owned();
        let (key, code) = (text("key"), text("code"));
        self.hold(code.clone(), is_down);
        match &self.line {
            Line::Ours(line) => {
                let held = held::NAMES.iter().filter(|(_, name)| has(props, name));
                line.send(&ToHost::Key {
                    is_down,
                    is_repeat: has(props, "repeat"),
                    held: held.fold(0_u8, |all, (bit, _)| all | *bit),
                    key,
                    code,
                    text: text("text"),
                });
            }
            Line::Vnc(line) if is_down => line.client().press(&key, &code),
            Line::Vnc(line) => line.client().release(&code),
            Line::None => return false,
        }
        true
    }

    /// Text that no key stands for, such as from an input method
    fn typed(&mut self, text: &str) -> bool {
        if !self.can_act() || text.is_empty() {
            return false;
        }
        match &self.line {
            Line::Ours(line) => line.send(&ToHost::Text(text.to_owned())),
            Line::Vnc(line) => line.client().type_text(text),
            Line::None => return false,
        }
        true
    }

    fn pointer_event(&mut self, kind: &str, props: &[Prop], env: &Env) -> bool {
        let at = number(props, "x").zip(number(props, "y"));
        if let (Some(at), "pointermove" | "pointerdown" | "pointerup") = (at, kind) {
            self.moved(at, env);
        }
        if !self.can_act() {
            return false;
        }
        let button = number(props, "button").unwrap_or(0.0) as u8;
        let there = at.map(|(x, y)| self.place.there(x, y));
        let held = held::NAMES.iter().filter(|(_, name)| has(props, name));
        let held = held.fold(0_u8, |all, (bit, _)| all | *bit);
        let by = |name| number(props, name).unwrap_or(0.0);
        match kind {
            "pointerdown" | "pointerup" => {
                self.hold(format!("button {button}"), kind == "pointerdown")
            }
            "pointercancel" => self.held.clear(),
            _ => {}
        }
        match &mut self.line {
            Line::Ours(line) => {
                if let Some((x, y)) = there.filter(|_| kind != "scroll") {
                    let (x, y) = (x as f32, y as f32);
                    line.send(&ToHost::Point { x, y });
                }
                let press = |is_down| ToHost::Button {
                    button,
                    is_down,
                    held,
                };
                match kind {
                    "pointerdown" => line.send(&press(true)),
                    "pointerup" => line.send(&press(false)),
                    // Those at the side of a mouse only make this.
                    "auxclick" if button > 2 => {
                        line.send(&press(true));
                        line.send(&press(false));
                    }
                    "pointercancel" => line.send(&ToHost::Release),
                    "scroll" => line.send(&ToHost::Scroll {
                        x: by("delta-x") as f32,
                        y: by("delta-y") as f32,
                        held,
                    }),
                    "pointermove" | "auxclick" => {}
                    _ => return false,
                }
            }
            Line::Vnc(line) => {
                let scale = f64::from(self.scale);
                if let Some((x, y)) = there.filter(|_| kind != "scroll") {
                    line.point((x * scale, y * scale));
                }
                match kind {
                    "pointerdown" => line.press(button, true),
                    "pointerup" => line.press(button, false),
                    "pointercancel" => line.release(),
                    "scroll" => line.scroll(by("delta-x"), by("delta-y")),
                    "pointermove" | "auxclick" => {}
                    _ => return false,
                }
            }
            Line::None => return false,
        }
        true
    }

    /// The pointer is somewhere else in the view.
    fn moved(&mut self, at: (f64, f64), env: &Env) {
        self.at = at;
        if self.mode == Mode::Actual {
            let old = self.place;
            let mut page = Page::new(());
            self.lay_out(&mut page);
            if self.place != old {
                page.send(&env.out);
            }
        }
        // At the upper edge of the full screen, there is the toolbar.
        let has_bar = match self.has_bar {
            true => at.1 < BAR,
            false => at.1 < 2.0,
        };
        if self.is_full && self.has_bar != has_bar {
            self.has_bar = has_bar;
            self.draw(env);
        }
    }
}
