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
