use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test(App, Box<dyn Fn() -> String>, bool);

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let app = App::new(out, Style::default(), None, "calc".into());
        Self(app, Box::new(take), true)
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.2 &= self.0.update(command);
        }
        (self.1)()
    }

    /// Press keys of a keyboard, with spaces between them.
    fn type_in(&mut self, keys: &str) -> String {
        let events = keys.split(' ').map(|key| {
            format!("!keydown 0 body key=\"{key}\" code=x !keyup 0 body key=\"{key}\" code=x ")
        });
        let events: String = events.collect();
        self.send(&events)
    }
}

#[test]
fn a_window() {
    let mut t = Test::new();
    let out = t.send("");
    assert!(out.contains("#observe clipboard"), "{out}");
    assert!(out.contains("+app main app-id=org.byo.Calculator"), "{out}");
    assert!(out.contains("width=244 height=391"), "{out}");
    assert!(
        out.contains("+button key-7") && !out.contains("key-sin"),
        "{out}"
    );
    assert!(out.contains("+text result content=0"), "{out}");
    // Everything is only sent once.
    assert_eq!(
        t.send("!keyup 0 body key=a code=KeyA").matches('+').count(),
        0
    );
    t.send("!close 0 w");
    assert!(!t.2);
}

#[test]
fn pressing() {
    let mut t = Test::new();
    let out = t.send("!press 0 key-7 !press 1 key-multiply !press 2 key-6");
    assert!(
        out.contains("\"7 × 6\"") && out.contains("content=42"),
        "{out}"
    );
    let out = t.send("!press 3 key-equals");
    assert!(out.contains("\"7 × 6 =\""), "{out}");
    assert!(out.contains("+state draft text=42"), "{out}");
    let out = t.send("!press 4 key-clear");
    assert!(out.contains("-state draft"), "{out}");
}

#[test]
fn typing() {
    let mut t = Test::new();
    // The window that it begins with has this key, too.
    t.send("");
    let out = t.send("!keydown 0 body key=5 code=Digit5");
    assert!(out.contains("!ack keydown 0 handled=true"), "{out}");
    let five = out.lines().find(|l| l.contains("+button key-5")).unwrap();
    assert!(five.contains("pressed"), "{five}");
    let out = t.send("!keyup 0 body key=5 code=Digit5");
    let five = out.lines().find(|l| l.contains("+button key-5")).unwrap();
    assert!(!five.contains("pressed"), "{five}");
    let out = t.type_in("* ( 1 + 2 ) Enter");
    assert!(
        out.contains("\"5 × (1 + 2) =\"") && out.contains("content=15"),
        "{out}"
    );
    let out = t.send("!keydown 1 body key=ArrowLeft !keydown 2 body key=5 mod-ctrl");
    assert_eq!(out.matches("handled=false").count(), 2, "{out}");
}

#[test]
fn modes() {
    let mut t = Test::new();
    t.type_in("9 0");
    let out = t.send("!keydown 0 body key=2 mod-meta");
    assert!(out.contains("width=500 height=300"), "{out}");
    assert!(
        !out.contains("-view place-7") && out.contains("+button key-sin"),
        "{out}"
    );
    // One that was there already gets another place, and new ones fade in.
    let line = |out: &str, id: &str| {
        let mut lines = out.lines();
        lines
            .find(|l| l.contains(&format!("+view place-{id} ")))
            .unwrap()
            .to_owned()
    };
    let seven = line(&out, "7");
    assert!(
        seven.contains("left=60.0000%") && seven.contains("top=20.0000%"),
        "{seven}"
    );
    assert!(line(&out, "sin").contains("enter=opacity-0"), "{out}");
    let out = t.send("!press 0 key-sin");
    assert!(out.contains("sin(90)"), "{out}");
    let out = t.send("!change 0 mode value=programmer");
    assert!(
        out.contains("+view bits-3") && out.contains("+segmented word"),
        "{out}"
    );
    let a = out.lines().find(|l| l.contains("+button key-A")).unwrap();
    assert!(a.contains("disabled"), "{a}");
    let out = t.send("!pointerdown 0 base-hex button=0");
    let a = out.lines().find(|l| l.contains("+button key-A")).unwrap();
    assert!(!a.contains("disabled"), "{a}");
    let out = t.send("!pointerdown 1 bit-7 button=0");
    assert!(out.contains("+text result content=81"), "{out}");
    let out = t.send("!change 0 word value=8");
    assert!(out.contains("−127"), "{out}");
    let out = t.send("!change 0 sign checked=false");
    assert!(out.contains("content=129"), "{out}");
    let out = t.send("!action 0 main name=regular");
    assert!(out.contains("@view panel class=hidden"), "{out}");

    // If it fills the screen, it stays that large.
    t.send("!configure 0 w width=1000 height=800 mode=maximized");
    let out = t.send("!keydown 0 body key=2 mod-ctrl");
    assert!(out.contains("width=1000 height=800"), "{out}");
}

#[test]
fn the_tape() {
    let mut t = Test::new();
    t.type_in("1 + 2 = 4 * 5 =");
    let out = t.send("!keydown 0 body key=b mod-ctrl");
    assert!(out.contains("width=464 height=391"), "{out}");
    let out = t.send("!range 0 tape first=0 last=5");
    assert!(out.contains("+list-item item-2 index=0"), "{out}");
    assert!(out.contains("+list-item item-1 index=1"), "{out}");
    let out = t.send("!select 0 tape selected=1 current=1 !press 0 do-use-result");
    assert!(out.contains("content=3 "), "{out}");
    let out = t.send("!press 0 do-copy-result seat=c:s ?paste 0 copy1 type=text/plain");
    assert!(
        out.contains("+clipboard copy1") && out.contains("text=3"),
        "{out}"
    );
    let out = t.send("!open 0 tape index=0");
    assert!(out.contains("content=20 "), "{out}");
    let out = t.send("!press 0 do-clear-tape");
    assert!(
        out.contains("-list-item item-1") && out.contains("count=0"),
        "{out}"
    );
}

#[test]
fn the_clipboard() {
    let mut t = Test::new();
    t.type_in("1 / 8 =");
    let out = t.send("!keydown 0 body key=c mod-ctrl seat=c:s ?paste 0 calc:copy1 type=text/plain");
    assert!(out.contains("text=0.125"), "{out}");
    let out = t.send("!keydown 1 body key=C mod-ctrl mod-shift seat=c:s ?paste 1 copy2 type=*/*");
    assert!(
        out.contains("\"1 ÷ 8 = 0.125\"") && out.contains("-clipboard copy1"),
        "{out}"
    );
    // Our own comes back, too.
    let out = t.send("+clipboard calc:copy2 seat=c:s types=text/plain");
    assert!(!out.contains("-clipboard"), "{out}");
    let out = t.send("+clipboard other:c1 seat=c:s types=text/plain");
    assert!(out.contains("-clipboard copy2"), "{out}");
    let out = t.send("!keydown 2 body key=v mod-ctrl seat=c:s");
    assert!(out.contains("?paste 1 other:c1"), "{out}");
    let out = t.send(".paste 1 type=text/plain text=\"2 * (3 + 4)\"");
    assert!(
        out.contains("\"2 × (3 + 4)\"") && out.contains("content=14"),
        "{out}"
    );
    t.send("!keydown 3 body key=v mod-ctrl seat=c:s");
    let out = t.send(".paste 2 type=text/plain text=\"hello there\"");
    assert!(out.contains("Can’t paste"), "{out}");
    assert!(!t.type_in("Escape").contains("Can’t"));
}

#[test]
fn after_a_crash() {
    let mut t = Test::new();
    let out = t.send("+state draft text=\"12 × (3 + 4\"");
    assert!(
        out.contains("\"12 × (3 + 4\"") && out.contains("content=84"),
        "{out}"
    );
}

#[test]
fn sharing() {
    let mut t = Test::new();
    t.type_in("1 / 8 =");
    let out = t.send("!activate 0 menu-share seat=c:s");
    let share = "+share share parent=w text=\"1 ÷ 8 = 0.125\" seat=c:s";
    assert!(out.contains(share), "{out}");
    assert!(t.send("!done 0 share").contains("-share share"));
    t.send("!keydown 0 body key=b mod-ctrl !range 0 tape first=0 last=5");
    let id = t.0.calculator.history[0].id;
    let at = "button=2 client-x=5 client-y=6";
    let out = t.send(&format!("!pointerdown 0 tape-box target=item-9999 {at}"));
    assert!(!out.contains("+popup"), "{out}");
    let out = t.send(&format!("!pointerdown 1 tape-box target=item-{id} {at}"));
    assert!(out.contains("+menu-item pop-share-result"), "{out}");
    let out = t.send("!activate 1 pop-share-result !close 0 popup");
    assert!(
        out.contains("+share share parent=w text=0.125") && out.contains("-popup popup"),
        "{out}"
    );
}

#[test]
fn a_phone() {
    let mut t = Test::new();
    let out = t.send("!configure 0 w width=390 height=844 mode=maximized device=phone");
    // The keys are nearly as high as they are wide, and the number has the rest.
    assert!(out.contains("h-[468px]"), "{out}");
    t.send("!press 0 key-7 !press 1 key-add !press 2 key-1 !press 3 key-equals");
    let out = t.send("!press 0 do-tape");
    assert!(out.contains("@view front class=hidden"), "{out}");
    let out = t.send("!open 0 tape index=0");
    assert!(out.contains("@view side class=hidden"), "{out}");
    assert!(!t.0.has_tape);
}
