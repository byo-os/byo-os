use std::cell::Cell;
use std::sync::mpsc::Receiver;

use byo::parser::parse;
use byo_kit::out::test_out;
use byo_remote_frames::messages::{Clip, Pointer, State};

use super::*;
use crate::ours::{self, Shows};
use crate::ssh::Why;
use crate::viewer::Phase;

struct Test<F: Fn() -> String> {
    app: App,
    take: F,
    folder: PathBuf,
    /// So that others can send
    _inputs: Receiver<Input>,
}

thread_local! {
    static COUNT: Cell<u32> = const { Cell::new(0) };
}

/// Nothing here starts `ssh`: windows don't know how large they are before the compositor says so.
fn test() -> Test<impl Fn() -> String> {
    let (out, take) = test_out();
    let (sender, inputs) = mpsc::channel();
    COUNT.set(COUNT.get() + 1);
    let thread = format!("{:?}", std::thread::current().id());
    let thread: String = thread.chars().filter(char::is_ascii_digit).collect();
    let name = format!("byo-rd-app-{}-{thread}-{}", std::process::id(), COUNT.get());
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&folder).unwrap();
    let env = Env {
        asker: byo_remote::peers::asker(out.clone()),
        out,
        sender,
        folder: folder.clone(),
        client: "app-remote".into(),
        name: "ana on laptop".into(),
        has_clipboard: true,
    };
    let mut app = App::new(env, folder.clone());
    app.open();
    Test {
        app,
        take,
        folder,
        _inputs: inputs,
    }
}

impl<F: Fn() -> String> Drop for Test<F> {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl<F: Fn() -> String> Test<F> {
    fn hears(&mut self, text: &str) -> String {
        (self.take)();
        parse(text)
            .unwrap()
            .iter()
            .for_each(|c| self.app.command(c));
        (self.take)()
    }

    fn adds(&mut self, address: &str) -> String {
        self.hears("!press 0 do-add");
        self.hears(&format!("!input 0 in-address value='{address}'"));
        self.hears("!press 0 sheet-save")
    }

    /// What a connection says that isn't there
    fn news(&mut self, news: ours::News) -> String {
        (self.take)();
        self.app.news(1, 0, News::Ours(news));
        (self.take)()
    }

    /// The window of the first computer, as if it was connecting
    fn opens(&mut self) {
        self.adds("ana@office");
        let out = self.hears("!press 0 do-open");
        assert!(
            out.contains("+app-window w1") && out.contains("+view screen1"),
            "{out}"
        );
        let viewer = self.app.windows.get_mut(&1).unwrap();
        viewer.phase = Phase::Waiting("Connecting…".into());
    }
}

fn picture() -> ours::News {
    ours::News::Shows(Shows {
        number: 1,
        size: (640.0, 400.0),
        props: vec![val("path", "/x"), val("frame", "1")],
    })
}

#[test]
fn computers_are_added_changed_and_removed() {
    let mut t = test();
    assert!((t.take)().contains("No Computers"));
    let out = t.adds("a b");
    assert!(out.contains("The address can’t contain spaces"), "{out}");
    t.hears("!input 0 in-address value='ana@office' !input 1 in-port value=x");
    let out = t.hears("!press 1 sheet-save");
    assert!(out.contains("The port must be"), "{out}");
    t.hears("!input 0 in-port value=2222");
    let out = t.hears("!press 2 sheet-save");
    assert!(
        out.contains("-app-window sheet") && out.contains("-view empty"),
        "{out}"
    );
    let saved = Computers::load(t.folder.join("computers.toml"));
    assert_eq!(
        (&*saved.all[0].address, saved.all[0].port),
        ("ana@office", Some(2222))
    );

    let out = t.hears("!range 0 grid first=0 last=0");
    assert!(out.contains("+list-item item-c1"), "{out}");
    t.hears("!press 3 do-edit !input 0 in-name value=Office !press 0 sheet-save");
    assert_eq!(t.app.computers.all[0].title(), "Office");
    let out = t.hears("!activate 0 menu-remove");
    assert!(out.contains("Remove “Office”?"), "{out}");
    t.hears("!press 4 remove button=cancel");
    assert_eq!(t.app.computers.all.len(), 1);
    t.hears("!activate 1 menu-remove !press 5 remove button=remove");
    assert!(t.app.computers.all.is_empty());
}

#[test]
fn a_screen_is_shown() {
    let mut t = test();
    t.opens();
    let out = t.news(ours::News::State(State::Asking));
    assert!(
        out.contains("Waiting for approval on “ana@office”…"),
        "{out}"
    );
    let out = t.news(ours::News::State(State::Ready));
    assert!(
        out.contains("-view card1") && out.contains(".focus screen1"),
        "{out}"
    );
    let out = t.news(picture());
    assert!(out.contains("+buffer pixels1-1"), "{out}");
    assert!(out.contains("background-image=$buf(pixels1-1)"), "{out}");
    let out = t.news(ours::News::Latency(Duration::from_millis(12)));
    assert!(out.contains("12 ms"), "{out}");
    // Something for a connection that is over
    t.app
        .news(1, 7, News::Ours(ours::News::State(State::Ended)));
    assert!(t.app.windows[&1].is_shown());

    let out = t.news(ours::News::State(State::Ended));
    assert!(
        out.contains("The session has ended") && out.contains("Start New Session"),
        "{out}"
    );
    t.hears("!press 0 card1-close");
    assert!(t.app.windows.is_empty() && !t.app.is_over);
    t.hears("!close 0 w");
    assert!(t.app.is_over);
}

#[test]
fn it_connects_again_only_if_that_can_help() {
    let mut t = test();
    t.opens();
    let out = t.news(ours::News::Gone(Why::Silent));
    assert!(
        out.contains("isn’t responding") && out.contains("Try Again"),
        "{out}"
    );
    assert!(t.app.windows[&1].wait().is_none());

    let mut t = test();
    t.opens();
    t.news(ours::News::State(State::Ready));
    let out = t.news(ours::News::Gone(Why::Other));
    assert!(out.contains("Reconnecting…"), "{out}");
    assert!(t.app.windows[&1].wait().is_some());
}

#[test]
fn pointers_and_the_clipboard() {
    let mut t = test();
    t.opens();
    t.news(ours::News::State(State::Ready));
    let out = t.news(ours::News::Pointer(Pointer::Name("text".into())));
    assert!(out.contains("cursor=text"), "{out}");
    let offer = Clip::Offer {
        id: 4,
        types: vec!["text/plain;charset=utf-8".into()],
    };
    assert!(!t.news(ours::News::Clip(offer)).contains("+clipboard"));
    // Once someone goes on here
    let out = t.hears("!blur 0 screen1");
    assert!(out.contains("+clipboard copied1-4"), "{out}");
    // Someone who only looks has the usual pointer.
    let out = t.hears("!activate 0 menu1-view-only");
    assert!(
        out.contains("cursor=default") && out.contains("View only"),
        "{out}"
    );
    let out = t.hears("!keydown 0 screen1 key=a code=KeyA text=a");
    assert!(out.contains("handled=false"), "{out}");
}

#[test]
fn names_with_numbers() {
    assert_eq!(split("screen12"), Some(("screen", 12, "")));
    assert_eq!(split("do3-end-session"), Some(("do", 3, "end-session")));
    assert_eq!(split("do-add"), None);
}

const DEVICES: &str =
    "+linked-device devices:tv name=TV own state=online services=\"screen display shell\"
    +linked-device devices:ben name=Ben state=online services=screen may=screen
    +remote-computer remote:c-tv device=tv state=off
    +screen-host remote-host:host mirrored=\"\" extended=\"\"";

impl<F: Fn() -> String> Test<F> {
    /// The window with the screen of a device, as if it was connecting
    fn views(&mut self, index: usize) {
        self.hears(DEVICES);
        self.hears(&format!("!select 0 grid selected={index}"));
        let out = self.hears("!press 0 do-open");
        assert!(out.contains("+app-window w1"), "{out}");
        let viewer = self.app.windows.get_mut(&1).unwrap();
        viewer.phase = Phase::Waiting("Connecting…".into());
    }
}

#[test]
fn devices_are_in_the_list() {
    let mut t = test();
    t.hears(DEVICES);
    let out = t.hears("!range 0 grid first=0 last=1");
    assert!(
        out.contains("item-device-tv") && out.contains("item-device-ben"),
        "{out}"
    );
    assert!(out.contains("Linked device"), "{out}");
    // Nobody has added them, so nobody can change them.
    t.hears("!select 0 grid selected=0");
    let out = t.hears("!press 0 do-edit !activate 0 menu-remove");
    assert!(
        !out.contains("+app-window") && !out.contains("+alert"),
        "{out}"
    );
    let out = t.hears("!activate 1 menu-mirror");
    assert!(
        out.contains("?show 1 remote-host:host to=tv mode=mirror"),
        "{out}"
    );
    let out = t.hears(".show 1 error=no-device");
    assert!(out.contains("can’t be shown on “TV”"), "{out}");
    t.hears("@screen-host remote-host:host extended=tv");
    let out = t.hears("!activate 2 menu-extend");
    assert!(out.contains("?hide 2 remote-host:host to=tv"), "{out}");
    assert!(!out.contains("mode="), "{out}");
}

#[test]
fn opened_for_a_device() {
    let mut t = test();
    t.hears("!close 0 w");
    t.app.is_over = false;
    // It has only just allowed it.
    let out = t.hears("!open 0 main url=byo-device:ben");
    assert!(!out.contains("+app-window"), "{out}");
    let out = t.hears(DEVICES);
    assert!(out.contains("+app-window w1"), "{out}");
    assert!(!t.app.is_open && t.app.wanted.is_none());
    // Its window is there already.
    let out = t.hears("!open 1 main url=byo-device:ben");
    assert!(
        out.contains(".activate w1") && !out.contains("+app-window"),
        "{out}"
    );

    t.hears("+linked-device devices:nas name=NAS own state=online services=display");
    t.hears("!open 2 main url=byo-device:nas");
    t.app.wanted.as_mut().unwrap().1 = Instant::now();
    t.app.tick();
    let out = (t.take)();
    assert!(
        out.contains("“NAS” doesn’t let you see its screen."),
        "{out}"
    );
    assert!(out.contains("+app-window w "), "{out}");
}

#[test]
fn a_device_that_has_to_confirm_this_one() {
    let mut t = test();
    t.views(0);
    let why = Why::Linked(byo_peers::Error::Unconfirmed);
    let out = t.news(ours::News::Gone(why));
    assert!(out.contains("“TV” hasn’t confirmed this device."), "{out}");
    assert!(out.contains("Try Again"), "{out}");
    // People aren't asked again and again.
    assert!(t.app.windows[&1].wait().is_none());
}

#[test]
fn control_is_asked_for() {
    let mut t = test();
    t.views(1);
    // At someone else's, it has to be wanted.
    let out = t.news(ours::News::State(State::ReadyToLook));
    assert!(
        out.contains("View only") && !out.contains("Requesting"),
        "{out}"
    );
    let out = t.hears("!activate 0 menu1-control");
    assert!(out.contains("Requesting control…"), "{out}");
    let out = t.news(ours::News::Control(Err(byo_peers::Error::Denied)));
    assert!(out.contains("You can only view this screen"), "{out}");
    assert!(out.contains("doesn’t allow this"), "{out}");
    t.hears("!press 0 ask1 button=ok");
    assert!(t.app.windows[&1].is_shown());
    t.news(ours::News::State(State::Ready));
    assert!(t.app.windows[&1].can_act());
    t.news(ours::News::State(State::ReadyToLook));
    assert!(!t.app.windows[&1].can_act() && t.app.windows[&1].is_shown());

    let all = ["One", "Two"].map(|name| byo_remote::screens::Choice {
        id: name.to_lowercase(),
        name: name.into(),
    });
    let out = t.news(ours::News::Screens(all.into(), "two".into()));
    assert!(
        out.contains("+menu-item menu1-screen-1 label=Two type=radio checked"),
        "{out}"
    );
}

#[test]
fn a_session_on_a_device() {
    let mut t = test();
    t.hears(DEVICES);
    t.hears("!select 0 grid selected=0 !activate 0 menu-session");
    let out = t.hears("!resize 0 screen1 width=800 height=600 scale=1");
    assert!(
        out.contains("?reach ") && out.contains(" remote:c-tv"),
        "{out}"
    );
    let out = t.hears("@remote-computer remote:c-tv note=\"Waiting for confirmation…\"");
    assert!(out.contains("Waiting for confirmation…"), "{out}");
    let viewer = t.app.windows.get_mut(&1).unwrap();
    let props = [val("error", "failed"), val("message", "It is locked")];
    assert!(!viewer.reached(7, &props, &t.app.env));
    let seq = 1_u64 << 32 | 1;
    let out = t.hears(&format!(
        ".reach {seq} error=failed message=\"It is locked\""
    ));
    assert!(
        out.contains("It is locked") && out.contains("Try Again"),
        "{out}"
    );
}

#[test]
fn a_screen_from_another_device() {
    let mut t = test();
    t.hears("!close 0 w");
    t.app.is_over = false;
    let screen =
        "+incoming-screen remote-host:in-1 name=TV device=tv mode=mirror path=\"/nowhere/in-1\"";
    let out = t.hears(screen);
    assert!(
        out.contains("+app-window w1") && out.contains(".fullscreen w1"),
        "{out}"
    );
    assert!(
        out.contains("+button do1-close name=close label=Stop"),
        "{out}"
    );
    t.hears("!configure 0 w1 mode=fullscreen width=800 height=600");
    let viewer = t.app.windows.get_mut(&1).unwrap();
    viewer.phase = Phase::Waiting("Connecting…".into());
    let out = t.news(ours::News::State(State::ReadyToLook));
    assert!(out.contains("Shows its screen here"), "{out}");
    let out = t.hears("!keydown 0 screen1 key=Escape code=Escape");
    assert!(out.contains(".unfullscreen w1"), "{out}");
    // It is lost, and comes again in the same window.
    let out = t.news(ours::News::Gone(Why::Linked(byo_peers::Error::Lost)));
    assert!(out.contains("Waiting for it to reconnect…"), "{out}");
    assert!(!out.contains("Reconnect Now"), "{out}");
    let out = t.hears(&screen.replace("in-1", "in-2"));
    assert!(!out.contains("+app-window"), "{out}");
    assert_eq!(t.app.windows.len(), 1);
    // Whoever shows it has had enough.
    let viewer = t.app.windows.get_mut(&1).unwrap();
    viewer.is_over = true;
    t.app.tick();
    assert!(t.app.windows.is_empty() && t.app.is_over);
}

#[test]
fn addresses_are_suggested() {
    let mut t = test();
    t.adds("ana@office");
    t.hears(
        "+remote-computer remote:c-nas name=\"Our NAS\" address=nas +remote-computer remote:c-o address=ana@office \
         +remote-computer remote:c-d device=d1",
    );
    let out = t.hears("!press 0 do-add");
    assert!(out.contains("+combo-box in-address"), "{out}");
    assert!(out.contains("options=\"ana@office\\nnas\""), "{out}");
    assert!(out.contains("Our NAS"), "{out}");
    t.hears("!change 0 in-address value=nas");
    let out = t.hears("!press 1 sheet-save");
    assert!(out.contains("-app-window sheet"), "{out}");
}
