use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

const DAY: i64 = 86400;
const START: i64 = 1000 * DAY;

struct Test {
    background: Background,
    take: Box<dyn Fn() -> String>,
    now: i64,
}

impl Test {
    /// Two apps that someone has used a while ago, and one that nobody has
    fn new() -> Self {
        let (out, take) = test_out();
        let background = Background::new(out, None, START);
        let mut test = Self {
            background,
            take: Box::new(take),
            now: START,
        };
        test.send(
            "+application apps:reader name=Reader app-id=org.byo.Reader icon=app:reader background=30 running
             +application apps:podcasts name=Podcasts background=60 running
             +application apps:other name=Other background=30
             +application apps:plain name=Plain running",
        );
        test.send("@application apps:reader ~running @application apps:podcasts ~running");
        test
    }

    fn send(&mut self, commands: &str) -> String {
        self.background.commands(parse(commands).unwrap(), self.now);
        self.background.tick(self.now);
        (self.take)()
    }

    fn wait(&mut self, minutes: i64) -> String {
        self.now += minutes * 60;
        self.background.tick(self.now);
        (self.take)()
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "{part} isn't in {out}");
}

#[test]
fn one_after_the_other() {
    let mut t = Test::new();
    assert_eq!(t.wait(29), "");
    has(&t.wait(1), "?wake 1 apps:reader seconds=120");
    // The other one waits until this is done.
    assert_eq!(t.wait(31), "");
    assert_eq!(t.send(".wake 1"), "");
    has(&t.wait(1), "?wake 2 apps:podcasts");
    t.send(".wake 2 error=crashed");
    has(&t.wait(30), "?wake 3 apps:reader");
    t.send(".wake 3");
    // That hasn't worked, so there is more time in between.
    has(&t.wait(30), "apps:reader");
    t.send(".wake 4");
    has(&t.wait(30), "apps:reader");
}

#[test]
fn when_it_is_better_not_to() {
    let mut t = Test::new();
    t.send("+network h:n kind=wifi state=connected metered");
    assert_eq!(t.wait(600), "");
    has(&t.send("@network h:n ~metered"), "?wake 1");
    t.send(".wake 1");

    let mut t = Test::new();
    t.send("!change 0 enabled value=false");
    assert_eq!(t.wait(600), "");
    let out = t.send("!change 1 enabled value=true !change 2 without value=reader");
    has(&out, "?wake 1 apps:podcasts");
    t.send(".wake 1");
    assert_eq!(t.wait(40), "");

    // Someone uses it.
    let mut t = Test::new();
    t.send("@application apps:podcasts running @application apps:reader running");
    assert_eq!(t.wait(600), "");
    t.send("@application apps:reader ~running");
    assert_eq!(t.wait(29), "");
    has(&t.wait(1), "apps:reader");
}

#[test]
fn what_apps_want_to_say() {
    let mut t = Test::new();
    let note = |client: &str| {
        format!(
            "+background-notification {client}:news-1 summary=Blog body=\"Hello\\nyou\" url=byo-reader:feed/1"
        )
    };
    // Nobody has woken it.
    assert_eq!(t.send(&note("app-reader")), "");
    t.wait(30);
    assert_eq!(t.send(&note("app-other")), "");
    let out = t.send(&note("app-reader"));
    has(
        &out,
        "+notification reader-news-1 app=Reader app-id=org.byo.Reader",
    );
    has(&out, "summary=Blog");
    // It is still there when the app has ended.
    let out = t.send("-background-notification app-reader:news-1 .wake 1");
    assert_eq!(out, "");
    let out = t.send("!activate 0 reader-news-1 seat=c:s");
    has(&out, "-notification reader-news-1");
    has(&out, "apps:reader");
    has(&out, "url=byo-reader:feed/1");
    has(&out, "!ack activate 0 handled=true");
}

#[test]
fn what_is_remembered() {
    let past = BTreeMap::from([
        (
            "a".to_owned(),
            Past {
                used: 5,
                woken: 7,
                failed: 1,
            },
        ),
        ("b".to_owned(), Past::default()),
    ]);
    assert_eq!(read(&write(&past)), past);
    assert_eq!(read("x 1\n\ny a b c\n"), BTreeMap::new());
}
