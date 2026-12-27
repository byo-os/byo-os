//! A client of the orchestrator that passes on what is on a screen, and does what the other computer does there.

use std::collections::HashMap;
use std::io;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::screens::Screens;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::icons;
use byo_kit::out::{Image, SharedOut, clean, flag, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_remote_frames::clipboard::{Clips, Say};
use byo_remote_frames::link::Link;
use byo_remote_frames::messages::{Clip, Kind, Message as _, Size, State, ToHost, ToViewer};

use crate::places;
use crate::screen::{self, Hands};
use crate::stream::{self, Step};

const APP: &str = "org.byo.RemoteDesktop";
const NAME: &str = "Remote Desktop";

/// Nobody is there to answer.
const ANSWERING: Duration = Duration::from_secs(60);

/// More at once can only be a mistake.
const MOST_WAITING: usize = 8;

enum Input {
    Commands(Vec<Command>),
    /// Someone has connected.
    New(UnixStream),
    /// One of those says something.
    Said(u64, ToHost),
    Gone(u64),
    /// The orchestrator has ended.
    End,
}

/// Who looks
struct Viewer {
    number: u64,
    link: Link,
    name: String,
    /// Whether they may do something, or only look
    has_hands: bool,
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
    stream: Sender<Step>,
    clips: Clips,
    hands: Hands,
    screens: Screens,
    /// The screen that is shared now
    copied: Option<String>,
    size: Size,
    /// Nobody has said yet what they want.
    new: HashMap<u64, Link>,
    asking: Option<Asking>,
    viewer: Option<Viewer>,
    next: u64,
    /// The desktop can't be shared at all.
    is_off: bool,
    has_menu: bool,
    icon: Option<Image>,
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
    let commands = sender.clone();
    std::thread::spawn(move || {
        byo_kit::input::read(|c| drop(commands.send(Input::Commands(c))));
        let _ = commands.send(Input::End);
    });
    let mut agent = Agent::new(kind, SharedOut::new(io::stdout()), sender);
    while !agent.is_over {
        let wait = match &agent.asking {
            Some(asking) => asking.until.saturating_duration_since(Instant::now()),
            None => Duration::from_secs(3600),
        };
        match inputs.recv_timeout(wait) {
            Ok(input) => agent.input(input),
            Err(RecvTimeoutError::Timeout) => agent.give_up(),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = std::fs::remove_file(places::socket(&folder, kind));
    Ok(())
}

impl Agent {
    fn new(kind: Kind, out: SharedOut, inputs: Sender<Input>) -> Self {
        let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "remote-screen".into());
        let size = Size {
            width: 1280,
            height: 800,
            scale: 1.0,
        };
        let agent = Self {
            kind,
            stream: stream::start(out.clone()),
            clips: Clips::new(&client, None),
            hands: Hands::default(),
            out,
            inputs,
            screens: Screens::default(),
            copied: None,
            size,
            new: HashMap::new(),
            asking: None,
            viewer: None,
            next: 0,
            is_off: false,
            has_menu: false,
            icon: None,
            is_over: false,
        };
        agent
            .out
            .batch(|em| em.observe_many(&["screen", "clipboard"]));
        match kind {
            Kind::Session => agent.page(|page| screen::make(size, page)),
            Kind::Share => {
                let allow = [
                    val("domain", "remote-desktop"),
                    val("key", "share"),
                    val("default", "ask"),
                ];
                agent.page(|page| page.put("setting", "share", &allow));
            }
        }
        agent
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn step(&self, step: Step) {
        if self.stream.send(step).is_err() {
            tracing::error!("the thread for pictures has ended");
        }
    }

    fn input(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => commands.iter().for_each(|c| self.command(c)),
            Input::New(stream) => {
                if let Err(e) = self.connected(stream) {
                    tracing::warn!("can't talk to who has connected: {e}");
                }
            }
            Input::Said(number, message) => self.said(number, message),
            Input::Gone(number) => self.gone(number),
            Input::End => self.is_over = true,
        }
    }

    // -- Who is connected -----------------------------------------------------

    fn connected(&mut self, stream: UnixStream) -> io::Result<()> {
        if self.new.len() >= MOST_WAITING {
            return Err(io::Error::other("too many at once"));
        }
        self.next += 1;
        let number = self.next;
        let (mut reader, end) = (stream.try_clone()?, stream.try_clone()?);
        // Once nothing can be written, reading ends as well.
        let link = Link::new(stream, move || drop(end.shutdown(Shutdown::Both)));
        self.new.insert(number, link);
        let inputs = self.inputs.clone();
        std::thread::spawn(move || {
            loop {
                match ToHost::receive(&mut reader) {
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
        Ok(())
    }

    fn gone(&mut self, number: u64) {
        if let Some(link) = self.new.remove(&number) {
            link.close();
        }
        if self.asking.as_ref().is_some_and(|a| a.number == number) {
            self.answered(false, false);
        }
        if self.viewer.as_ref().is_some_and(|v| v.number == number) {
            self.leave(None);
        }
    }

    fn said(&mut self, number: u64, message: ToHost) {
        if let Some(link) = self.new.remove(&number) {
            return self.start(number, link, message);
        }
        let Some(viewer) = self.viewer.as_ref().filter(|v| v.number == number) else {
            return;
        };
        let (link, has_hands) = (viewer.link.clone(), viewer.has_hands);
        match message {
            ToHost::Ping(number) => link.send(&ToViewer::Pong(number)),
            ToHost::Shown(frame) => self.step(Step::Shown(frame)),
            ToHost::Resize(size) => self.resize(size),
            ToHost::Clip(clip) if has_hands => {
                let mut say = Say::new();
                let is_offer = matches!(clip, Clip::Offer { .. });
                self.clips.heard(clip, &self.out, &mut say);
                if is_offer {
                    self.clips.show(&self.out);
                }
                self.say(say);
            }
            // Someone who may only look can't end it, either. They can just leave.
            ToHost::End if self.kind == Kind::Session => {
                self.leave(Some(State::Ended));
                let nothing: [Prop; 0] = [];
                self.out
                    .batch(|em| em.request("end", 0, "orchestrator:session", &nothing));
            }
            message if has_hands => {
                let mut page = Page::new(());
                self.hands.act(&message, &mut page);
                page.send(&self.out);
            }
            _ => {}
        }
    }

    /// The first message of someone
    fn start(&mut self, number: u64, link: Link, message: ToHost) {
        let ToHost::Start {
            kind, name, size, ..
        } = message
        else {
            return link.close();
        };
        let refuse = |state: State| {
            link.send(&ToViewer::State(state));
            link.close();
        };
        if kind != self.kind {
            return refuse(State::NoDesktop);
        }
        let name = match clean(&name.replace('\n', " "), 60).trim() {
            "" => "Another computer".to_owned(),
            name => name.to_owned(),
        };
        if kind == Kind::Session {
            // Whoever comes later has it, as with a session that someone has left open elsewhere.
            if self.viewer.is_some() {
                self.leave(Some(State::Taken));
            }
            self.resize(size);
            return self.begin(number, link, name, true);
        }
        if self.is_off {
            return refuse(State::Off);
        }
        if self.viewer.is_some() || self.asking.is_some() {
            return refuse(State::Busy);
        }
        link.send(&ToViewer::State(State::Asking));
        self.page(|page| ask(&name, page));
        self.asking = Some(Asking {
            number,
            link,
            name,
            until: Instant::now() + ANSWERING,
        });
    }

    fn give_up(&mut self) {
        let is_late = |a: &Asking| a.until <= Instant::now();
        if self.asking.as_ref().is_some_and(is_late) {
            self.answered(false, false);
        }
    }

    fn answered(&mut self, is_yes: bool, has_hands: bool) {
        let Some(asking) = self.asking.take() else {
            return;
        };
        self.page(|page| page.remove("alert", "ask"));
        if is_yes {
            return self.begin(asking.number, asking.link, asking.name, has_hands);
        }
        asking.link.send(&ToViewer::State(State::Denied));
        asking.link.close();
    }

    fn begin(&mut self, number: u64, link: Link, name: String, has_hands: bool) {
        let state = match has_hands {
            true => State::Ready,
            false => State::ReadyToLook,
        };
        link.send(&ToViewer::State(state));
        self.step(Step::Viewer(Some(link.clone())));
        self.viewer = Some(Viewer {
            number,
            link,
            name,
            has_hands,
        });
        if has_hands {
            self.page(|page| self.hands.start(page));
            self.clips.start_over(&self.out);
            self.offer();
        }
        if self.kind == Kind::Share {
            self.copy();
            self.show_sign();
        }
        self.tell_pointer(None);
    }

    /// Nobody looks any more. They hear why, unless they are gone already.
    fn leave(&mut self, why: Option<State>) {
        let Some(viewer) = self.viewer.take() else {
            return;
        };
        if let Some(why) = why {
            viewer.link.send(&ToViewer::State(why));
        }
        viewer.link.close();
        self.step(Step::Viewer(None));
        if viewer.has_hands {
            let mut page = Page::new(());
            self.hands.stop(&mut page);
            page.send(&self.out);
            self.clips.start_over(&self.out);
        }
        if self.kind == Kind::Share {
            self.page(|page| {
                screen::end_copy(page);
                page.remove("tray-item", "sign");
                page.remove("notification", "note");
            });
            self.has_menu = false;
            self.copied = None;
            self.step(Step::Clear);
        }
    }

    /// Have pictures of the main screen, which can be another one later.
    fn copy(&mut self) {
        let of = self.screens.main().map(|s| s.id.clone());
        let is_shared = self.kind == Kind::Share && self.viewer.is_some();
        if is_shared && of.is_some() && of != self.copied {
            self.page(|page| screen::copy(of.as_deref().unwrap_or_default(), page));
            self.copied = of;
        }
    }

    fn resize(&mut self, size: Size) {
        if self.kind == Kind::Session && self.size != size {
            self.size = size;
            self.page(|page| screen::resize(size, page));
        }
    }

    // -- The clipboard --------------------------------------------------------

    fn say(&self, clips: Say) {
        if let Some(viewer) = &self.viewer {
            for clip in clips {
                match &clip {
                    Clip::Data { .. } => viewer.link.send_later(&ToViewer::Clip(clip)),
                    _ => viewer.link.send(&ToViewer::Clip(clip)),
                }
            }
        }
    }

    fn offer(&mut self) {
        if self.viewer.as_ref().is_some_and(|v| v.has_hands) {
            let mut say = Say::new();
            self.clips.offer(&mut say);
            self.say(say);
        }
    }

    // -- What people here see -------------------------------------------------

    /// As long as someone looks, everyone here can see that, and stop it. In the full screen, `byo-capture` has a dot for it, as for
    /// everything that sees the screen.
    fn show_sign(&mut self) {
        let Some(viewer) = &self.viewer else {
            return;
        };
        if self.icon.is_none()
            && let Some(picture) = icons::by_name("sf:rectangle.on.rectangle", 40)
        {
            self.icon = Some(self.out.lock().upload(&picture));
        }
        let what = what_they_do(viewer);
        let mut sign = vec![
            val("app-id", APP),
            val("title", "Screen Sharing"),
            val("status", "attention"),
            val("tooltip", what.as_str()),
            flag("has-menu"),
            flag("menu-only"),
        ];
        sign.extend(self.icon.as_ref().map(|i| i.prop("icon")));
        let note = [
            val("app", NAME),
            val("app-id", APP),
            val("summary", "Screen sharing started"),
            val("body", what),
            flag("transient"),
        ];
        self.page(|page| {
            page.put("tray-item", "sign", &sign);
            page.put_with("notification", "note", &note, |page| {
                page.put("action", "stop-now", &[val("label", "Stop Sharing")]);
            });
        });
    }

    fn open_menu(&mut self) {
        let Some(viewer) = self.viewer.as_ref().filter(|_| !self.has_menu) else {
            return;
        };
        let what = [val("label", what_they_do(viewer)), flag("disabled")];
        self.has_menu = true;
        self.page(|page| {
            page.patch_with("tray-item", "sign", |page| {
                page.put_with("menu", "sign-menu", &[], |page| {
                    page.put("menu-item", "sign-what", &what);
                    page.put("menu-item", "sign-line", &[val("type", "separator")]);
                    page.put("menu-item", "stop", &[val("label", "Stop Sharing")]);
                });
            });
        });
    }

    fn close_menu(&mut self) {
        if std::mem::take(&mut self.has_menu) {
            self.page(|page| page.remove("menu", "sign-menu"));
        }
    }

    // -- Commands -------------------------------------------------------------

    fn command(&mut self, command: &Command) {
        let mut say = Say::new();
        if self.clips.command(command, &self.out, &mut say) {
            self.say(say);
            return self.offer();
        }
        if self.screens.apply(command) {
            return self.scale();
        }
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let kind = kind.as_str();
                if (kind, screen::is_ours(id)) == ("frame", true) {
                    // The thread that reads it answers.
                    return self.step(Step::Picture(*seq, props.clone()));
                }
                let is_handled = self.event(kind, id, props);
                let answer = [val("handled", is_handled.to_string())];
                self.out.batch(|em| em.ack(kind, *seq, &answer));
            }
            Command::Request { kind, seq, .. } => {
                let answer = [val("error", "unhandled")];
                self.out
                    .batch(|em| em.response(kind.as_str(), *seq, &answer));
            }
            _ => {}
        }
    }

    /// How many pixels there are for a logical one on what is sent
    fn scale(&mut self) {
        let screen = match self.kind {
            Kind::Session => self.screens.iter().find(|s| s.of.is_some()),
            Kind::Share => self.screens.main(),
        };
        if let Some(screen) = screen {
            let scale = screen.scale as f32;
            self.hands.on(screen);
            self.step(Step::Scale(scale));
        }
        self.copy();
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
                    self.leave(Some(State::Ended));
                }
            }
            ("sign", "activate" | "open-menu") => self.open_menu(),
            ("sign", "close-menu") => self.close_menu(),
            ("sign-menu", "close") => self.close_menu(),
            ("stop" | "stop-now", "activate") => {
                self.close_menu();
                self.leave(Some(State::Ended));
            }
            ("note", "close") => self.page(|page| page.remove("notification", "note")),
            (id, _) if screen::is_ours(id) => match screen::event(kind, props) {
                screen::Heard::Pointer(pointer) => self.tell_pointer(Some(pointer)),
                screen::Heard::Gone => self.leave(Some(State::Ended)),
                screen::Heard::Nothing => return false,
            },
            _ => return false,
        }
        true
    }

    /// What the pointer looks like. Without anything new, this is for someone who doesn't know it yet.
    fn tell_pointer(&mut self, new: Option<byo_remote_frames::messages::Pointer>) {
        if let Some(new) = new {
            self.hands.pointer = new;
        }
        if let Some(viewer) = &self.viewer {
            let pointer = ToViewer::Pointer(self.hands.pointer.clone());
            viewer.link.send(&pointer);
        }
    }
}

fn what_they_do(viewer: &Viewer) -> String {
    match viewer.has_hands {
        true => format!("“{}” can view and control this screen", viewer.name),
        false => format!("“{}” can view this screen", viewer.name),
    }
}

/// Only people can answer this, and Enter means no.
fn ask(name: &str, page: &mut Page) {
    let text = "Everything on this screen will be visible to the other computer. With control, it can also use all \
                of your apps and files. You can stop sharing in the menu bar at any time.";
    Alert::new(&format!("Allow “{name}” to control this screen?"))
        .text(text)
        .button("allow", "Allow")
        .button("look", "View Only")
        .button("cancel", "Don’t Allow")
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
    use std::io::Write as _;

    struct Test<F: Fn() -> String> {
        agent: Agent,
        inputs: mpsc::Receiver<Input>,
        take: F,
    }

    fn test(kind: Kind) -> Test<impl Fn() -> String> {
        let (out, take) = test_out();
        let (sender, inputs) = mpsc::channel();
        let agent = Agent::new(kind, out, sender);
        Test {
            agent,
            inputs,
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
            let (mut own, other) = UnixStream::pair().unwrap();
            own.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            self.agent.input(Input::New(other));
            let start = ToHost::Start {
                kind,
                name: name.into(),
                size: Size {
                    width: 1000,
                    height: 700,
                    scale: 2.0,
                },
                may_start: true,
            };
            own.write_all(&start.to_bytes()).unwrap();
            own
        }
    }

    fn state(stream: &mut UnixStream) -> Option<State> {
        loop {
            match ToViewer::receive(stream).unwrap()? {
                ToViewer::State(state) => return Some(state),
                _ => continue,
            }
        }
    }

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
}
