use byo_kit::out::test_out;

use super::*;

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    now: u64,
}

const OFFICE: &str =
    "+reach-device reach:device-d1 device=d1 name=Office kind=desktop state=online control";

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let mut app = App::new(out);
        app.open();
        Self {
            app,
            take: Box::new(take),
            now: 0,
        }
    }

    /// Connected with the only device
    fn on() -> Self {
        let mut test = Self::new();
        test.send(OFFICE);
        test.send("!state 0 pad state=on");
        test
    }

    /// Returns what was said since the last time.
    fn send(&mut self, commands: &str) -> String {
        self.now += 10;
        let commands = byo::parser::parse(commands).unwrap();
        self.app.commands(commands, self.now);
        self.app.tick(self.now);
        (self.take)()
    }

    fn field(&self) -> String {
        self.app.field_id()
    }
}

fn has(text: &str, wanted: &str) {
    assert!(text.contains(wanted), "{wanted} isn't in {text}");
}

fn has_not(text: &str, wanted: &str) {
    assert!(!text.contains(wanted), "{wanted} is in {text}");
}

#[test]
fn which_device() {
    let mut t = Test::new();
    has(&t.send(""), "No Devices");
    let out = t.send(OFFICE);
    has(&out, "+remote-control pad device=d1");
    has(&out, "Connecting to “Office”…");
    // Only those that can be controlled, and nobody guesses which one is meant.
    t.send("+reach-device reach:device-d2 device=d2 name=Tablet state=offline control");
    let out = t.send("+reach-device reach:device-d3 device=d3 name=Radio state=online sound");
    has_not(&out, "Radio");
    let out = t.send("!change 0 device value=d2");
    has(&out, "+remote-control pad device=d2");
    has(&out, ".set set-device value=d2");
    has(&out, "Waiting for “Tablet”");
    let out = t.send("-reach-device reach:device-d2");
    has(&out, "+remote-control pad device=d1");
}

#[test]
fn why_it_does_not_work() {
    let mut t = Test::on();
    let says = [
        ("asking", "Waiting for Permission from “Office”", false),
        ("locked", "“Office” Is Locked", false),
        ("failed why=denied", "“Office” Doesn’t Allow This", true),
        (
            "ended why=busy",
            "Another Device Is Controlling “Office”",
            true,
        ),
        ("ended why=stopped", "Stopped on “Office”", true),
    ];
    for (state, title, can_retry) in says {
        let out = t.send(&format!("!state 1 pad state={state}"));
        has(&out, title);
        assert_eq!(out.contains("do-retry"), can_retry, "{out}");
    }
    has(&t.send("!press 0 do-retry"), ".retry pad");
    let out = t.send("!state 2 pad state=on");
    has(&out, "+view surface");
    // It is still there while the network is gone for a moment.
    let out = t.send("!state 3 pad state=lost");
    has(&out, "Reconnecting…");
    has_not(&out, "-view surface");
}

#[test]
fn fingers() {
    let mut t = Test::on();
    let out = t.send(
        "!pointerdown 0 surface pointer-type=touch pointer-id=5 client-x=100 client-y=100 button=0",
    );
    has(&out, "!ack pointerdown 0 handled=true capture=true");
    let out =
        t.send("!pointermove 0 surface pointer-type=touch pointer-id=5 client-x=110 client-y=100");
    has(&out, ".move pad dx=");
    t.send(
        "!pointerup 0 surface pointer-type=touch pointer-id=5 client-x=110 client-y=100 button=0",
    );
    // A mouse on a desktop
    let out = t.send("!pointerdown 1 surface client-x=1 client-y=1 button=2");
    has(&out, ".press pad button=right");
    let out = t.send("!pointerup 1 surface client-x=1 client-y=1 button=2");
    has(&out, ".release pad button=right");
    let out = t.send("!scroll 0 surface delta-x=0 delta-y=-20");
    has(&out, "dy=20.000");
}

#[test]
fn nothing_stays_pressed() {
    let mut t = Test::on();
    let down =
        "!pointerdown 0 surface pointer-type=touch pointer-id=5 client-x=1 client-y=1 button=0";
    let up = "!pointerup 0 surface pointer-type=touch pointer-id=5 client-x=1 client-y=1 button=0";
    t.send(down);
    has(&t.send(up), ".press pad button=left");
    let out = t.send("!press 0 mod-shift");
    has(&out, ".down pad code=ShiftLeft key=Shift");
    // Nobody sees the window any more.
    let out = t.send("!configure 0 w minimized");
    has(&out, ".release pad button=left");
    has(&out, ".up pad code=ShiftLeft");
    has(&out, "-remote-control pad");
    assert!(out.find(".up pad").unwrap() < out.find("-remote-control pad").unwrap());
    has(
        &t.send("!configure 1 w width=400 height=500"),
        "+remote-control pad device=d1",
    );
}

#[test]
fn text_and_keys() {
    let mut t = Test::on();
    let out = t.send("!press 0 do-keyboard");
    has(&out, &format!("+text-field {} ", t.field()));
    let field = t.field();
    t.send(&format!("!input 0 {field} value=\"Hello 🙂\""));
    let out = t.send(&format!("!change 0 {field} value=\"Hello 🙂\" entered"));
    has(&out, ".type pad text=\"Hello 🙂\"");
    // It is empty now, so this is the key.
    assert_ne!(t.field(), field);
    has(
        &t.send("!press 1 do-send"),
        ".down pad code=Enter key=Enter",
    );
    // What the old one still says doesn't count.
    let out = t.send(&format!("!change 1 {field} value=again entered"));
    has_not(&out, ".type");

    t.send("!press 2 mod-command");
    let field = t.field();
    let out = t.send(&format!("!input 1 {field} value=v"));
    has(&out, ".down pad code=KeyV key=v mod-meta");
    has(&out, ".up pad code=MetaLeft");
    has_not(&out, ".type");
    has(
        &t.send("!press 3 key-louder"),
        ".down pad code=AudioVolumeUp key=AudioVolumeUp",
    );
    has(
        &t.send("!press 4 key-nothing"),
        "!ack press 4 handled=false",
    );

    // Long text goes in pieces.
    let field = t.field();
    let long = "ä".repeat(2500);
    let out = t.send(&format!("!change 2 {field} value={long} entered"));
    assert_eq!(out.matches(".type pad").count(), 3);
}

#[test]
fn settings() {
    let mut t = Test::on();
    let out = t.send("!activate 0 menu-keys");
    has(&out, ".set set-keys value=false");
    has(&out, "-view keys");
    t.send("!change 0 set-pace value=fast");
    assert_eq!(t.app.gestures.pace, 1.6);
    t.send("!change 1 set-pace value=nonsense");
    assert_eq!(t.app.gestures.pace, 1.0);
    t.send("!activate 1 menu-keys");
    has(&t.send("+key-bindings s:k style=mac"), "label=⌘");
    has(&t.send("!ping 0 _"), "!ack ping 0 handled=true");
    let commands = byo::parser::parse("!close 0 w").unwrap();
    assert!(!t.app.commands(commands, 9999));
}

#[test]
fn a_controller_for_a_game() {
    let mut test = Test::new();
    test.send("+reach-device r:d name=Office device=d2 state=online control");
    test.send("!change 0 set-device value=d2 !state 0 pad state=on");
    let said = test.send("!press 0 do-controller");
    assert!(
        said.contains("+remote-control pad device=d2 kind=controller"),
        "{said}"
    );
    test.send("!state 1 pad state=on");
    test.send("!game 0 pad wants=\"custom\njump\ton=south\tkind=button\tlabel=Jump\"");
    let said = test.send("!resize 0 controller width=400 height=600");
    assert!(said.contains("Jump"), "{said}");
    let at = test.app.pad.spot();
    let at = format!("pointer-id=3 pointer-type=touch x={} y={}", at.0, at.1);
    let said = test.send(&format!("!pointerdown 0 controller {at}"));
    assert!(said.contains(".hold pad state=\"south=1"), "{said}");
    let said = test.send(&format!("!pointerup 0 controller {at}"));
    assert!(said.contains(".hold pad state="), "{said}");
    // It is a trackpad again, and nothing is held.
    let said = test.send("!press 1 do-trackpad");
    assert!(said.contains("+remote-control pad device=d2"), "{said}");
    assert!(!said.contains("kind=controller"), "{said}");
}
