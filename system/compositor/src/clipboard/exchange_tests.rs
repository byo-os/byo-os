use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use byo::parser::parse;

use super::*;

/// Another system, of which tests can see and change the clipboard
#[derive(Default)]
struct Other {
    count: i64,
    types: Vec<String>,
    data: Vec<(String, Vec<u8>)>,
    reads: usize,
    writes: usize,
}

impl Other {
    /// Someone copies something there.
    fn copy(&mut self, forms: &[(&str, &str)]) {
        self.count += 1;
        self.types = forms.iter().map(|f| f.0.to_owned()).collect();
        let data = forms.iter().map(|f| (f.0.to_owned(), f.1.into()));
        self.data = data.collect();
    }

    fn text(&self) -> String {
        let text = self.data.iter().find(|(kind, _)| kind == TEXT);
        text.map_or(String::new(), |(_, t)| {
            String::from_utf8(t.clone()).unwrap()
        })
    }
}

struct FakeHost(Rc<RefCell<Other>>);

impl Host for FakeHost {
    const NAME: &'static str = "Elsewhere";

    fn count(&mut self) -> i64 {
        self.0.borrow().count
    }

    fn types(&mut self) -> Vec<String> {
        self.0.borrow().types.clone()
    }

    fn read(&mut self, kind: &str) -> Option<Vec<u8>> {
        let mut other = self.0.borrow_mut();
        other.reads += 1;
        let found = other.data.iter().find(|(k, _)| k == kind);
        found.map(|(_, data)| data.clone())
    }

    fn write(&mut self, forms: &[Form]) -> bool {
        let mut other = self.0.borrow_mut();
        other.count += 1;
        other.writes += 1;
        other.types = forms.iter().map(|f| f.kind.to_owned()).collect();
        let data = forms.iter().map(|f| (f.kind.to_owned(), f.data.clone()));
        other.data = data.collect();
        true
    }
}

struct Test {
    exchange: Exchange<FakeHost>,
    other: Rc<RefCell<Other>>,
    out: Arc<Mutex<Vec<u8>>>,
    now: Instant,
}

impl Test {
    /// It hasn't started yet.
    fn new() -> Self {
        let (emitter, out) = StdoutEmitter::to_buffer();
        let other = Rc::<RefCell<Other>>::default();
        let now = Instant::now();
        let exchange = Exchange::new(FakeHost(other.clone()), emitter, "c".into(), now);
        exchange.start();
        Self {
            exchange,
            other,
            out,
            now,
        }
    }

    fn running() -> Self {
        let mut t = Self::new();
        t.send("!change 0 share-clipboard value=true");
        t.focus(true);
        t
    }

    fn take(&mut self) -> String {
        self.exchange.tick(self.now);
        String::from_utf8(std::mem::take(&mut *self.out.lock().unwrap())).unwrap()
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            if concerns(&command) {
                self.exchange.input(Input::Command(command), self.now);
            }
        }
        self.take()
    }

    fn focus(&mut self, is_focused: bool) -> String {
        self.exchange.input(Input::Focus(is_focused), self.now);
        self.take()
    }

    fn pass(&mut self, time: Duration) -> String {
        self.now += time;
        self.take()
    }

    /// Someone copies a text here, and gives it when asked. Returns what was said before.
    fn copy(&mut self, id: &str, text: &str) -> String {
        let out = self.send(&format!("+clipboard {id} seat=c:seat types=\"{TEXT}\""));
        if let Some(seq) = seq(&out) {
            self.send(&format!(".paste {seq} type=\"{TEXT}\" text=\"{text}\""));
        }
        out
    }

    fn outside(&mut self, forms: &[(&str, &str)]) {
        self.other.borrow_mut().copy(forms);
    }

    fn writes(&self) -> usize {
        self.other.borrow().writes
    }
}

/// The number of the first `?paste`
fn seq(out: &str) -> Option<&str> {
    out.split("?paste ").nth(1)?.split(' ').next()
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
fn from_outside() {
    let mut t = Test::running();
    t.outside(&[("text/html", "<b>hi"), (TEXT, "hi"), ("com.other", "x")]);
    let out = t.pass(POLL);
    has(&out, "+clipboard outside1 seat=c:seat");
    has(&out, "text/html,text/plain;charset=utf-8");
    has(&out, "from=Elsewhere");
    lacks(&out, "com.other");
    // Nothing is read until someone wants it, and then only once.
    assert_eq!(t.other.borrow().reads, 0);
    for _ in 0..2 {
        let out = t.send("?paste 7 c:outside1 type=\"image/*,text/plain\"");
        has(&out, ".paste 7 type=");
        has(&out, "text=hi");
    }
    assert_eq!(t.other.borrow().reads, 1);
    has(
        &t.send("?paste 8 c:outside1 type=image/png"),
        "error=no-such-type",
    );
    assert_eq!(t.pass(POLL), "");

    // Something newer, which the one before isn't asked for any more
    t.outside(&[(TEXT, "new")]);
    let out = t.send("?paste 9 c:outside1 type=text/plain");
    has(&out, "+clipboard outside2");
    has(&out, "-clipboard outside1");
    has(&out, ".paste 9 error=no-such-type");
}

#[test]
fn to_the_outside_and_not_back() {
    let mut t = Test::running();
    t.outside(&[(TEXT, "theirs")]);
    has(&t.pass(POLL), "+clipboard outside1");
    has(&t.copy("text:copied1", "ours"), "-clipboard outside1");
    assert_eq!(t.other.borrow().text(), "ours");
    // It isn't new, neither now nor when someone comes back.
    assert_eq!(t.pass(POLL), "");
    t.focus(false);
    assert_eq!(t.focus(true), "");
    // An app has ended, and `byo-clipboard` offers the same thing.
    t.copy("clipboard:kept1", "ours");
    assert_eq!((t.writes(), t.pass(POLL)), (1, String::new()));
    t.copy("text:copied2", "more");
    assert_eq!((t.writes(), t.other.borrow().text()), (2, "more".into()));
}

#[test]
fn the_newest_one_wins() {
    let mut t = Test::running();
    t.copy("text:copied1", "ours");
    // Someone goes elsewhere and copies something there, and an app ends meanwhile.
    t.focus(false);
    t.outside(&[(TEXT, "theirs")]);
    t.copy("clipboard:kept1", "ours");
    t.copy("text:copied2", "from the background");
    assert_eq!(t.other.borrow().text(), "theirs");
    has(&t.focus(true), "+clipboard outside");
    // Whoever copies something here has seen what was copied there before.
    t.outside(&[(TEXT, "theirs again")]);
    lacks(&t.copy("text:copied3", "ours"), "+clipboard");
    assert_eq!(t.other.borrow().text(), "ours");
}

#[test]
fn switching_away_before_it_is_there() {
    let mut t = Test::running();
    let out = t.send("+clipboard a:b seat=c:seat types=text/plain");
    t.focus(false);
    let seq = seq(&out).unwrap();
    t.send(&format!(".paste {seq} type=text/plain text=late"));
    assert_eq!(t.other.borrow().text(), "late");
}

#[test]
fn what_nobody_should_see() {
    let mut t = Test::running();
    for mark in [
        "org.nspasteboard.ConcealedType",
        "org.nspasteboard.TransientType",
        "x-kde-passwordManagerHint",
    ] {
        t.outside(&[(TEXT, "hello")]);
        has(&t.pass(POLL), "+clipboard outside");
        t.outside(&[(TEXT, "secret"), (mark, "")]);
        let out = t.pass(POLL);
        has(&out, "-clipboard outside");
        lacks(&out, "+clipboard");
    }
    for props in [
        "types=text/plain secret",
        "types=\"text/plain,x-kde-passwordManagerHint\"",
        "types=text/plain primary",
        "types=application/x-own",
    ] {
        let out = t.send(&format!("+clipboard a:b seat=c:seat {props}"));
        lacks(&out, "?paste");
    }
    lacks(
        &t.send("+clipboard a:b seat=other:seat types=text/plain"),
        "?paste",
    );
    assert_eq!(t.writes(), 0);
}

#[test]
fn several_types() {
    let types = |types: &str| -> Vec<&'static str> {
        let types: Vec<_> = types.split(',').collect();
        wanted(&types).into_iter().map(|(kind, _)| kind).collect()
    };
    assert_eq!(types("image/png,text/uri-list"), [URIS]);
    assert_eq!(types("image/jpeg,image/x-png,UTF8_STRING"), [TEXT, PNG]);
    assert_eq!(types("image/jpg"), [JPEG]);

    let mut t = Test::running();
    let out = t.send("+clipboard a:b seat=c:seat types=\"image/x-png,text/html\"");
    has(&out, "type=image/x-png");
    has(&out, "type=text/html");
    let numbers: Vec<_> = out.split("?paste ").skip(1).collect();
    let numbers = numbers.iter().map(|p| p.split(' ').next().unwrap());
    for (seq, data) in numbers.zip(["text=\"<b>\"", "data=\"AAEC\""]) {
        assert_eq!(t.writes(), 0);
        t.send(&format!(".paste {seq} {data}"));
    }
    let other = t.other.borrow();
    assert_eq!(other.types, [HTML, PNG]);
    assert_eq!(other.data[1].1, [0, 1, 2]);
}

#[test]
fn slow_ones() {
    let mut t = Test::running();
    let out = t.send("+clipboard a:b seat=c:seat types=\"text/html,text/plain\"");
    let first = seq(&out).unwrap();
    t.send(&format!(".paste {first} text=\"<b>\""));
    assert_eq!(t.writes(), 0);
    t.pass(SLOW);
    assert_eq!(t.other.borrow().types, [HTML]);
    // Someone who doesn't say anything doesn't clear the other one.
    t.send("+clipboard a:c seat=c:seat types=text/plain");
    t.pass(SLOW);
    assert_eq!(t.writes(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn large_ones_are_files() {
    let mut t = Test::running();
    let long = "x".repeat(SMALL + 1);
    t.outside(&[(TEXT, long.as_str())]);
    t.pass(POLL);
    let out = t.send("?paste 0 c:outside1 type=text/plain");
    let path = out.split("path=").nth(1).unwrap();
    let path = path.split_whitespace().next().unwrap().trim_matches('"');
    assert_eq!(memory::read(path, MOST).unwrap(), long.as_bytes());
    has(
        &t.send("?paste 1 c:outside1 type=text/plain inline"),
        "text=xx",
    );
    t.pass(LENT);
    assert!(t.exchange.lent.is_empty());

    // The other way
    let mut stash = Stash::new().unwrap();
    stash.write_all(long.as_bytes()).unwrap();
    let file = stash.into_file().unwrap();
    let out = t.send("+clipboard a:b seat=c:seat types=text/plain");
    let (first, path) = (seq(&out).unwrap(), memory::path_of(&file));
    t.send(&format!(".paste {first} path=\"{path}\""));
    assert_eq!(t.other.borrow().text(), long);
    // Someone on another machine is asked again.
    let out = t.send("+clipboard a:c seat=c:seat types=text/plain");
    let first = seq(&out).unwrap();
    let out = t.send(&format!(".paste {first} path=\"/proc/none\""));
    has(&out, " a:c type=text/plain inline");
}

#[test]
fn before_it_starts_and_without_it() {
    let mut t = Test::new();
    has(&t.take(), "+setting share-clipboard domain=clipboard");
    t.outside(&[(TEXT, "theirs")]);
    t.focus(true);
    // What is there from before a crash doesn't replace anything outside.
    lacks(&t.copy("clipboard:kept0", "old"), "?paste");
    assert_eq!(t.pass(UNKNOWN / 2), "");
    let out = t.send("!change 4 share-clipboard value=false");
    has(&out, "!ack change 4");
    lacks(&out, "+clipboard");
    t.outside(&[(TEXT, "more")]);
    assert_eq!(t.pass(UNKNOWN), "");
    lacks(&t.copy("a:b", "ours"), "?paste");
    let out = t.send("!change 5 share-clipboard value=true");
    has(&out, "+clipboard outside1");
    let out = t.send("!change 6 share-clipboard value=false");
    has(&out, "-clipboard outside1");
    assert_eq!(t.writes(), 0);

    // Nobody has the settings.
    let mut t = Test::new();
    t.outside(&[(TEXT, "theirs")]);
    has(&t.pass(UNKNOWN), "+clipboard outside1");
}

#[test]
fn what_other_devices_copied_stays_here() {
    let mut t = Test::running();
    let out = t.send("+clipboard together:c1 seat=c:seat types=text/plain remote from=Phone");
    lacks(&out, "?paste");
    assert_eq!(t.writes(), 0);
}
