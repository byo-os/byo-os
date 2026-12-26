use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test {
    colors: Colors,
    take: Box<dyn Fn() -> String>,
    goes_on: bool,
}

fn start() -> (Test, String) {
    let (out, take) = test_out();
    let mut colors = Colors::new(out, "me".into());
    colors.open();
    let out = take();
    let test = Test {
        colors,
        take: Box::new(take),
        goes_on: true,
    };
    (test, out)
}

impl Test {
    fn send(&mut self, payload: &str) -> String {
        for command in parse(payload).unwrap() {
            self.goes_on &= self.colors.update(command);
        }
        (self.take)()
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[test]
fn the_window() {
    let (mut t, out) = start();
    has(&out, "+app-window w title=\"Color Picker\"");
    has(&out, "+color-picker color value=\"#3366cc\" alpha");
    has(&out, "content=\"rgb(51 102 204)\"");
    has(&out, "+menu-item menu-hex label=Copy shortcut=Ctrl+C");
    has(&t.send("!ping 0 _"), "!ack ping 0 handled=true");
    assert!(t.goes_on);
    t.send("!close 0 w");
    assert!(!t.goes_on);
}

#[test]
fn another_color() {
    let (mut t, _) = start();
    let out = t.send("!input 0 color value=\"#ff0000\"");
    has(&out, "rgb(255 0 0)");
    assert!(!out.contains("+state"));
    has(
        &t.send("!change 0 color value=\"#ff0000\""),
        "+state last value=\"#ff0000\"",
    );
    let out = t.send("+state last value=\"#00ff00\"");
    has(&out, "@color-picker color value=\"#00ff00\"");
}

#[test]
fn copying() {
    let (mut t, _) = start();
    let out = t.send("!keydown 0 body key=c mod-ctrl seat=c:s");
    has(&out, "+clipboard copy1");
    has(&out, "label=Copied");
    let out = t.send("?paste 4 me:copy1 type=text/plain");
    has(&out, "text=\"#3366cc\"");
    let out = t.send("!press 0 copy-hsl seat=c:s");
    has(&out, "-clipboard copy1");
    has(
        &t.send("?paste 5 me:copy2 type=text/plain"),
        "hsl(220 60% 50%)",
    );
    // Our own object comes back, which changes nothing.
    t.send("+clipboard me:copy2 types=text/plain");
    has(&t.send("?paste 6 me:copy2 type=text/plain"), "hsl");
    let out = t.send("+clipboard other:x types=text/plain");
    has(&out, "-clipboard copy2");
}

#[test]
fn sharing() {
    let (mut t, _) = start();
    let out = t.send("!activate 0 menu-share seat=c:s");
    has(&out, "+share share parent=w text=\"#3366cc\" seat=c:s");
    has(&t.send("!done 0 share"), "-share share");
}
