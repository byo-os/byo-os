use std::sync::mpsc::Receiver;

use byo::parser::parse;
use byo_kit::component::Way;
use byo_kit::out::test_out;

use super::*;
use crate::model::File;

const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    wished: Receiver<Wish>,
}

impl Test {
    /// Transmission runs, and has nothing yet.
    fn new() -> Self {
        let (out, take) = test_out();
        let (wishes, wished) = mpsc::channel();
        let mut app = App::new(out, wishes, Box::new(|_| ()));
        app.wait(Instant::now() + UNKNOWN * 2);
        app.open();
        let mut t = Self {
            app,
            take: Box::new(take),
            wished,
        };
        t.said(Said::Started);
        t.said(Said::List(Vec::new()));
        t.send("!resize 0 body width=960 height=600");
        t.send("!range 0 list first=0 last=20 !range 1 files first=0 last=20");
        t.wishes();
        t
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.app.command(command);
        }
        (self.take)()
    }

    fn said(&mut self, said: Said) -> String {
        self.app.said(said);
        (self.take)()
    }

    fn wishes(&self) -> Vec<Wish> {
        self.wished.try_iter().collect()
    }

    fn with(&mut self, torrent: Torrent) -> String {
        self.said(Said::List(vec![torrent]))
    }
}

fn torrent() -> Torrent {
    Torrent {
        hash: HASH.into(),
        name: "a book".into(),
        state: State::Downloading,
        metadata: 1.0,
        size: 1000,
        left: 600,
        total: 1000,
        folder: "/nowhere/at all".into(),
        ..Torrent::default()
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[track_caller]
fn lacks(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} is in {out}");
}

#[test]
fn links_ask_first() {
    let mut t = Test::new();
    let url = format!("magnet:?xt=urn:btih:{HASH}&dn=a+book&tr=udp%3A%2F%2Ft.example%3A1");
    let out = t.send(&format!("!open 0 main url=\"{url}\""));
    has(&out, "+app-window sheet");
    has(&out, "content=\"a book\"");
    has(&out, "Trackers: t.example");
    assert_eq!(t.wishes(), []);
    // No
    let out = t.send("!press 0 sheet-cancel");
    has(&out, "-app-window sheet");
    assert_eq!(t.wishes(), []);
    // Yes, but somewhere else
    t.send(&format!("!open 1 main url=\"{url}\""));
    has(
        &t.send("!press 1 sheet-place"),
        "+file-dialog place mode=folder",
    );
    has(&t.send("!select 0 place paths=/data"), "content=\"/data\"");
    t.send("!change 0 option-starts checked=false");
    has(&t.send("!press 2 sheet-yes"), "-app-window sheet");
    let wishes = t.wishes();
    let [
        Wish::Add {
            new,
            folder,
            starts,
            ..
        },
    ] = &wishes[..]
    else {
        panic!("{wishes:?}");
    };
    assert_eq!((&*new.name, folder), ("a book", &PathBuf::from("/data")));
    assert!(!starts);
    has(
        &t.send("!open 2 main url=\"https://example.com\""),
        "This isn’t a magnet link",
    );
}

#[test]
fn choosing_files_before() {
    let mut t = Test::new();
    let new = source::from_file(source::tests::example()).unwrap();
    t.app.add(new.clone());
    t.app.add(new);
    let out = t.send("!range 2 ask-files first=0 last=5");
    has(&out, "+checkbox askwant-1 checked=true");
    has(&out, "content=t/b/c");
    has(
        &t.send("!change 0 askwant-1 checked=false"),
        "1 of 2 files, 3 bytes",
    );
    has(&t.send("!press 0 sheet-none"), "disabled");
    has(&t.send("!press 1 sheet-all"), "2 of 2 files, 8 bytes");
    t.send("!change 1 askwant-0 checked=false");
    // The next one comes at once.
    let out = t.send("!press 2 sheet-yes");
    has(&out, "+app-window sheet");
    let wishes = t.wishes();
    assert!(matches!(&wishes[..], [Wish::Add { unwanted, .. }] if unwanted == &[0]));
    has(
        &t.send("!keydown 0 sheet-body key=Escape"),
        "-app-window sheet",
    );
    assert_eq!(t.wishes(), []);
}

#[test]
fn a_download() {
    let mut t = Test::new();
    let mut one = torrent();
    let out = t.with(one.clone());
    has(&out, "a book");
    has(&out, "400 bytes of 1.0 KB");
    has(&out, &format!("+task task-{HASH}"));
    has(
        &out,
        "done=400 total=1000 unit=bytes state=running can=pause",
    );
    // Nothing is sent if nothing is new.
    assert_eq!(t.with(one.clone()), "");
    t.send(&format!("!pause 0 task-{HASH}"));
    assert_eq!(t.wishes(), [Wish::Stop(vec![HASH.into()])]);
    one.state = State::Paused;
    has(&t.with(one.clone()), "state=paused");
    t.send(&format!("!resume 0 task-{HASH}"));
    assert_eq!(t.wishes(), [Wish::Start(vec![HASH.into()])]);
    one.state = State::Seeding;
    one.left = 0;
    let out = t.with(one.clone());
    has(&out, &format!("-task task-{HASH}"));
    has(&out, &format!("+notification done-{HASH}"));
    lacks(&t.with(one), "+notification");
    let out = t.send(&format!("!activate 0 show-{HASH}"));
    has(
        &out,
        "?launch 1 apps:byo-explorer paths=\"/nowhere/at all\"",
    );
    has(&out, &format!("-notification done-{HASH}"));
}

#[test]
fn details_of_one() {
    let mut t = Test::new();
    t.with(torrent());
    t.send("!select 0 list selected=0");
    assert_eq!(t.wishes(), [Wish::Look(Some(HASH.into()))]);
    let file = |name: &str| File {
        name: name.into(),
        size: 10,
        have: 5,
        is_wanted: true,
    };
    let details = Details {
        hash: HASH.into(),
        files: vec![file("a book/1"), file("a book/\u{202e}2")],
        comment: "from\nsomeone".into(),
        link: "magnet:?x".into(),
        ..Details::default()
    };
    has(&t.said(Said::Details(Box::new(details))), "Comment");
    let out = t.send("!change 0 tab value=files");
    has(&out, "+list-view files count=2");
    has(&out, "+checkbox want-0 checked=true");
    has(&out, "content=\"50% of 10 bytes\"");
    // Nothing that changes the direction of text
    lacks(&out, "\u{202e}");
    has(&t.send("!change 1 want-1 checked=false"), "1 of 2 files");
    let wish = Wish::Files {
        hash: HASH.into(),
        files: vec![1],
        is_wanted: false,
    };
    assert_eq!(t.wishes(), [wish]);
    has(&t.send("!change 2 tab value=general"), "-list-view files");
    has(
        &t.send("!activate 0 menu-copy-link seat=c:s"),
        "+clipboard copy1",
    );
    has(
        &t.send("?paste 4 torrents:copy1 type=text/plain"),
        "text=\"magnet:?x\"",
    );
    let out = t.send("!press 0 do-share seat=c:s");
    has(&out, "+share share parent=w url=\"magnet:?x\"");
    has(&t.send("!done 0 share"), "-share share");
}

#[test]
fn sharing_before_all_is_known() {
    let mut t = Test::new();
    t.with(torrent());
    lacks(&t.send("!press 0 do-share"), "+share");
    t.send("!select 0 list selected=0");
    let press = "client-x=5 client-y=6";
    lacks(
        &t.send(&format!(
            "!pointerdown 0 list-box button=2 target=list {press}"
        )),
        "+popup",
    );
    let out = t.send(&format!(
        "!pointerdown 1 list-box button=2 target=item-{HASH} {press}"
    ));
    has(&out, "+popup popup x=5 y=6");
    has(&out, "+menu-item pop-share label=Share…");
    let out = t.send("!activate 1 pop-share !close 0 popup");
    has(&out, &format!("magnet:?xt=urn:btih:{HASH}&dn=a%20book"));
    has(&out, "-popup popup");
}

#[test]
fn removing() {
    let mut t = Test::new();
    t.with(torrent());
    t.send("!select 0 list selected=0");
    t.wishes();
    has(
        &t.send("!keydown 0 body key=Delete target=list"),
        "Remove “a book”?",
    );
    assert_eq!(t.wishes(), []);
    let out = t.send("!press 0 remove button=remove checked");
    has(&out, "-alert remove");
    let wish = Wish::Remove {
        hash: HASH.into(),
        with_files: true,
    };
    assert_eq!(t.wishes(), [wish]);
}

#[test]
fn without_transmission() {
    let mut t = Test::new();
    t.app.installer.way = Way::Type(&engine::COMPONENT.packages[0]);
    let out = t.said(Said::Missing);
    has(&out, "Install Transmission to download torrents");
    has(
        &t.send("!press 0 do-component-info"),
        "+button do-copy-command",
    );
    has(&t.send("!press 0 do-copy-command"), "+clipboard copy1");
    has(&t.send("!press 0 do-again"), "Starting Transmission…");
    assert_eq!(t.wishes(), [Wish::Again]);
    has(&t.said(Said::Failed("no <port>".into())), "no <port>");
}

#[test]
fn installing_transmission() {
    let mut t = Test::new();
    let brew = &engine::COMPONENT.packages[5];
    assert_eq!(brew.command(), "brew install transmission-cli");
    t.app.installer.way = Way::Brew("/opt/homebrew/bin/brew".into(), brew);
    has(&t.said(Said::Missing), "+button do-get-component");
    let out = t.send("!press 0 do-get-component");
    has(&out, "+task component-task");
    has(&out, "+button do-stop-component");
    // It goes on without a window.
    t.send("!close 0 w");
    assert!(!t.app.is_ending);
    t.app.open();
    t.wishes();
    let what = component::What::Ended(Ok(()));
    t.app.heard(component::News { run: 1, what });
    has(&(t.take)(), "-task component-task");
    assert_eq!(t.wishes(), [Wish::Again]);
    // It is there now, but something else is wrong.
    has(&t.said(Said::Failed("no port".into())), "no port");
}

#[test]
fn going_on_without_a_window() {
    let mut t = Test::new();
    t.with(torrent());
    let out = t.send("!close 0 w");
    has(&out, "-app-window w");
    assert!(!t.app.is_ending);
    assert_eq!(t.wishes(), [Wish::Look(None)]);
    let done = Torrent {
        left: 0,
        state: State::Seeding,
        ..torrent()
    };
    t.with(done);
    // Someone still has to see that.
    assert!(!t.app.is_ending);
    t.send(&format!("!close 0 done-{HASH}"));
    assert!(t.app.is_ending);
    assert_eq!(t.wishes(), [Wish::End]);
    t.said(Said::Ended);
    assert!(t.app.has_ended);
}

#[test]
fn settings() {
    let mut t = Test::new();
    has(
        &t.send("!action 0 main name=settings"),
        "title=\"Torrents Settings\"",
    );
    has(
        &t.send("!change 0 preference-in-down value=500"),
        ".set preference-down value=500",
    );
    assert!(matches!(&t.wishes()[..], [Wish::Set(o)] if o.down == 500));
    has(
        &t.send("!change 1 preference-in-notify checked=false"),
        ".set preference-notify value=false",
    );
    // Transmission doesn't have to know that.
    assert_eq!(t.wishes(), []);
    has(&t.send("!change 2 preference-ratio value=1.5"), "1.5=1.5");
    assert!(matches!(&t.wishes()[..], [Wish::Set(o)] if o.ratio == 1.5));
}
