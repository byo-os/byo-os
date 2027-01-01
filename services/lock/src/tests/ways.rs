//! The other ways to unlock, without any devices

use std::sync::Mutex;

use super::*;
use crate::ways::{Key, Looks, TRIES};

type Log = Arc<Mutex<Vec<(u64, String)>>>;

/// What was started, and what was stopped
#[derive(Clone, Default)]
struct Readers {
    runs: Log,
}

impl Readers {
    fn running(&self) -> Vec<String> {
        let runs = self.runs.lock().unwrap();
        runs.iter().map(|r| r.1.clone()).collect()
    }

    /// The number of the one that does this
    fn of(&self, task: &str) -> u64 {
        let runs = self.runs.lock().unwrap();
        let run = runs.iter().find(|r| r.1.starts_with(task));
        run.unwrap_or_else(|| panic!("no {task} in {runs:?}")).0
    }
}

fn only(set: impl FnOnce(&mut Ways)) -> Ways {
    let mut ways = Ways::default();
    set(&mut ways);
    ways
}

fn all() -> Ways {
    only(|ways| {
        ways.pin = Some(Hash::of("2580"));
        ways.pattern = Some(Hash::of("01258"));
        ways.fingerprint = true;
        ways.keys.push(Key {
            name: "YubiKey".into(),
            id: vec![1],
            public: vec![2],
        });
        ways.face = Some(Looks {
            camera: "c".into(),
            prints: Vec::new(),
        });
    })
}

fn with(ways: Ways) -> (Test, Readers) {
    let mut t = Test::new();
    let readers = Readers::default();
    let runs = readers.runs.clone();
    t.screen.ways = ways;
    t.screen.read = Box::new(move |task, number| {
        runs.lock().unwrap().push((number, format!("{task:?}")));
        let runs = runs.clone();
        let stop = move || runs.lock().unwrap().retain(|r| r.0 != number);
        Some(Reader::new(stop))
    });
    (t.take)();
    (t, readers)
}

impl Test {
    fn read(&mut self, number: u64, read: Read) -> String {
        self.screen.input(Input::Read(number, read));
        (self.take)()
    }

    /// Nobody has asked PAM anything, which would count as a wrong password.
    fn nobody_was_asked(&self) {
        assert!(self.says.recv_timeout(Duration::from_millis(30)).is_err());
    }

    fn draw(&mut self, id: &str, dots: &[u32]) -> String {
        let (first, last) = (dots[0], dots[dots.len() - 1]);
        let at = |kind: &str, dot: u32| {
            let (x, y) = (41 + dot % 3 * 82, 41 + dot / 3 * 82);
            format!("!{kind} 0 {id} x={x} y={y} pointer-id=3 ")
        };
        let moves: String = dots.iter().map(|d| at("pointermove", *d)).collect();
        let (down, up) = (at("pointerdown", first), at("pointerup", last));
        self.send(&format!("{down}{moves}{up}"))
    }
}

/// The ID of an object in what was sent, by its start
fn id_of<'a>(out: &'a str, start: &str) -> &'a str {
    let at = out
        .rfind(start)
        .unwrap_or_else(|| panic!("no {start} in {out}"));
    out[at..].split_whitespace().next().unwrap()
}

#[test]
fn a_pin() {
    let (mut t, _) = with(only(|ways| ways.pin = Some(Hash::of("2580"))));
    let out = t.send(".lock screen");
    assert!(
        out.contains("placeholder=PIN") && out.contains("Use Password"),
        "{out}"
    );
    assert!(!out.contains("Use PIN"), "{out}");
    // A password by mistake doesn't count.
    assert!(t.answer("secret").contains("A PIN has only digits"));
    let out = t.answer("1111");
    assert!(
        out.contains("Incorrect PIN") && !out.contains("1111"),
        "{out}"
    );
    let out = t.answer("2580");
    assert!(out.contains("@lock screen-1 open"), "{out}");
    t.nobody_was_asked();
    assert_eq!(t.screen.ways.first(), Way::Pin);

    // The password still works, and only now it is asked for.
    t.send(".lock screen");
    let out = t.send("!press 0 use-password");
    assert!(out.contains("placeholder=Password"), "{out}");
    t.answer("wrong");
    t.hear();
    assert!(t.hear().contains("Incorrect password"));
    t.nobody_was_asked();
    t.answer("right");
    t.hear();
    assert!(t.hear().contains("@lock screen-2 open"));
    assert_eq!(t.screen.ways.first(), Way::Password);
}

#[test]
fn too_many_wrong_ones() {
    let (mut t, readers) = with(all());
    t.send(".lock screen");
    for _ in 1..TRIES {
        assert!(t.answer("1111").contains("Incorrect PIN"));
    }
    let out = t.answer("1111");
    assert!(
        out.contains("Too many attempts. Enter your password."),
        "{out}"
    );
    assert!(
        out.contains("placeholder=Password") && out.contains("-button use-password"),
        "{out}"
    );
    // Nothing else is left, also not for what comes late.
    assert!(readers.running().is_empty());
    for way in ["pin", "pattern", "face"] {
        t.send(&format!("!press 0 use-{way}"));
    }
    assert_eq!(t.screen.way, Way::Password);
    assert!(readers.running().is_empty());
    assert!(t.answer("2580").contains("disabled"));
    t.hear();
    assert!(t.hear().contains("Incorrect password") && t.screen.is_shown);
    t.answer("right");
    t.hear();
    assert!(t.hear().contains("open"));
    assert!(t.screen.allows(Way::Pin));
}

#[test]
fn a_pattern() {
    let (mut t, _) = with(only(|ways| ways.pattern = Some(Hash::of("01258"))));
    let out = t.send(".lock screen");
    assert!(
        out.contains("+view pattern-1 ") && !out.contains("text-field"),
        "{out}"
    );
    let out = t.draw("pattern-1", &[0, 1, 2]);
    assert!(!out.contains("Incorrect"), "{out}");
    assert!(
        out.contains(".capture pattern-1 pointer-id=3")
            && t.screen.is_shown
            && t.screen.allows(Way::Pattern)
    );
    let out = t.draw("pattern-1", &[2, 1, 0, 3, 6]);
    assert!(out.contains("Incorrect pattern"), "{out}");
    let out = t.draw("pattern-1", &[0, 1, 2, 5, 8]);
    assert!(out.contains("@lock screen-1 open"), "{out}");
}

#[test]
fn fingers_and_keys() {
    let (mut t, readers) = with(all());
    t.send(".lock screen");
    assert_eq!(
        readers.running(),
        ["Verify Fingerprint", "Verify Key"],
        "the camera is off"
    );
    let (finger, key) = (readers.of("Verify F"), readers.of("Verify K"));
    let out = t.read(finger, Read::Waits);
    assert!(out.contains("Touch the fingerprint reader"), "{out}");
    let out = t.read(key, Read::Waits);
    assert!(out.contains("or your security key"), "{out}");
    let out = t.read(finger, Read::Wrong);
    assert!(out.contains("Fingerprint not recognized"), "{out}");

    // Nobody is there, so nothing waits, and what comes late doesn't count.
    let idle = t.screen.idle;
    t.send(&format!(".idle {idle}"));
    assert!(t.screen.is_dark && readers.running().is_empty());
    t.read(finger, Read::Right);
    assert!(t.screen.is_shown);
    let idle = t.screen.idle;
    t.send(&format!(".active {idle}"));
    assert_eq!(readers.running().len(), 3);

    for _ in 1..TRIES {
        t.read(readers.of("Verify F"), Read::Wrong);
    }
    let out = (t.take)();
    assert!(out.is_empty(), "{out}");
    assert!(!readers.running().contains(&"Verify Fingerprint".into()));
    assert_eq!(
        t.screen.message.0, "Too many attempts. Enter your PIN.",
        "a stranger's fingers don't shut out the PIN"
    );
    let key = readers.of("Verify K");
    let out = t.read(key, Read::Right);
    assert!(out.contains("@lock screen-1 open"), "{out}");
    assert!(readers.running().is_empty());
    t.nobody_was_asked();
}

#[test]
fn a_face() {
    let (mut t, readers) = with(only(|ways| ways.face = all().face));
    let out = t.send(".lock screen");
    assert!(readers.running().is_empty());
    assert!(out.contains("after=3000 only-input"), "{out}");
    let left = t.screen.left;
    let out = t.send(&format!(".idle {left}"));
    let back = t.screen.back;
    assert!(
        out.contains(&format!("?active {back} ")) && readers.running().is_empty(),
        "{out}"
    );
    let out = t.send(&format!(".active {back}"));
    assert!(out.contains("Looking for your face"), "{out}");
    let face = readers.of("Verify Face");
    let out = t.read(face, Read::Camera("Front".into()));
    assert!(out.contains("+camera-use camera camera=Front"), "{out}");
    // Nobody is there, so it waits for the next one.
    let out = t.read(face, Read::Nobody);
    assert!(
        out.contains("-camera-use camera") && out.contains("only-input"),
        "{out}"
    );
    assert!(out.contains("Use Face"), "{out}");
    let out = t.send("!press 0 use-face");
    assert!(!out.contains("Use Face"), "{out}");
    let face = readers.of("Verify Face");
    t.read(face, Read::Camera("Front".into()));
    let out = t.read(face, Read::Wrong);
    assert!(
        out.contains("Face not recognized") && out.contains("-camera-use camera"),
        "{out}"
    );
    // Enter in an empty field
    t.answer("\"\"");
    let face = readers.of("Verify Face");
    t.read(face, Read::Camera("Front".into()));
    let out = t.read(face, Read::Right);
    assert!(
        out.contains("-camera-use camera") && out.contains("open"),
        "{out}"
    );
}

#[test]
fn a_lost_device_wants_the_password() {
    let (mut t, readers) = with(all());
    t.send(".lock screen");
    assert_eq!(readers.running().len(), 2);
    let out = t.send(".note screen text=\"Call me\"");
    assert!(
        readers.running().is_empty() && out.contains("placeholder=Password"),
        "{out}"
    );
    t.send("!press 0 use-pin");
    assert_eq!(t.screen.way, Way::Password);
    t.send(".note screen");
    assert_eq!(readers.running().len(), 2);
    // It is there before it is locked.
    let (mut t, readers) = with(all());
    t.send(".note screen text=\"Call me\" .lock screen");
    assert!(readers.running().is_empty());
    assert_eq!(t.screen.way, Way::Password);
}

#[test]
fn a_password_that_is_checked_while_something_else_opens_it() {
    let (mut t, readers) = with(all());
    t.send(".lock screen !press 0 use-password");
    t.answer("right");
    assert!(t.screen.is_busy);
    t.read(readers.of("Verify K"), Read::Right);
    assert!(!t.screen.is_shown);
    let out = t.send(".lock screen");
    assert!(!out.contains("disabled"), "{out}");
    while let Ok((number, say)) = t.says.recv_timeout(Duration::from_millis(30)) {
        t.screen.heard(number, say);
    }
    assert!(t.screen.is_shown, "that was for the last one");
}

#[test]
fn a_pin_on_a_phone() {
    let (mut t, readers) = with(all());
    t.send("+appearance s:look device=phone .lock screen");
    // The reader works while only the clock is there.
    assert_eq!(readers.running().len(), 2);
    let keys = t.send("!keydown 0 screen-1 key=a");
    assert!(
        keys.contains("content=7 ") && !keys.contains("content=ABC"),
        "{keys}"
    );
    for digit in ["2", "5", "8", "0"] {
        press(&mut t, digit, &keys);
    }
    let out = t.send("!pointerdown 0 enter button=0");
    assert!(out.contains("@lock screen-1 open"), "{out}");

    t.send(".lock screen");
    let out = t.send("!keydown 0 screen-2 key=a !press 0 use-pattern");
    assert!(
        out.contains("+view pattern-2 ") && out.contains("-view keys-2"),
        "{out}"
    );
    let out = t.send("!press 0 use-password");
    assert!(
        out.contains("content=q ") && out.contains("Password"),
        "{out}"
    );
    assert!(t.draw("pattern-2", &[0, 1, 2, 5, 8]).contains("!ack"));
    assert!(t.screen.is_shown, "that isn't there any more");
}

#[test]
fn the_login_screen_only_takes_passwords() {
    let (mut t, readers) = with(all());
    t.screen.mode = Mode::Greeter;
    t.screen.show();
    let out = (t.take)();
    assert!(
        !out.contains("PIN") && !out.contains("label=\"Use"),
        "{out}"
    );
    assert!(readers.running().is_empty());
}

// Setting them up

fn around() -> Around {
    Around {
        fingers: fingers::There::Reader(vec!["right-thumb".into()]),
        has_tokens: true,
        has_camera: true,
        has_models: true,
    }
}

/// Opens the sheet, and enters the password.
fn set_up(way: &str, around: Around) -> (Test, Readers, String) {
    let (mut t, readers) = with(Ways::default());
    t.screen.look = Arc::new(move || around.clone());
    let out = t.send(&format!(
        ".set-up screen way={way} parent=preferences:window"
    ));
    assert!(
        out.contains("parent=preferences:window") && out.contains("only-people"),
        "{out}"
    );
    t.enter(&out, "right");
    t.hear();
    let out = t.hear();
    (t, readers, out)
}

impl Test {
    /// Types into the field of the sheet.
    fn enter(&mut self, out: &str, text: &str) -> String {
        let field = id_of(out, "setup-field-").to_owned();
        self.send(&format!("!input 0 {field} value={text} !press 0 setup-yes"))
    }
}

#[test]
fn nothing_is_set_up_without_the_password() {
    let (mut t, _) = with(Ways::default());
    let out = t.send(".set-up screen way=pin parent=p:w");
    t.nobody_was_asked();
    t.enter(&out, "wrong");
    t.hear();
    let out = t.hear();
    assert!(
        out.contains("Incorrect password") && !out.contains("New PIN"),
        "{out}"
    );
    t.enter(&out, "right");
    t.hear();
    assert!(t.hear().contains("New PIN"));
    // Someone else may come back to it.
    let out = t.send(".lock screen");
    assert!(
        out.find("-app-window setup") < out.find("+lock screen-1"),
        "{out}"
    );
    assert!(t.screen.setup.is_none());
    assert_eq!(t.send(".set-up screen way=pin parent=p:w"), "");
    // An account without a password
    let (mut t, _) = with(Ways::default());
    *t.run.borrow_mut() = |_| Ok(());
    let out = t.send(".set-up screen way=pin parent=p:w");
    t.enter(&out, "a");
    assert!(t.hear().contains("no password"));
    assert!(t.send("!press 0 setup-yes").contains("-app-window setup"));
}

#[test]
fn setting_up_a_pin() {
    let (mut t, _, out) = set_up("pin", around());
    let out = t.enter(&out, "1234");
    assert!(out.contains("too easy to guess"), "{out}");
    let out = t.enter(&out, "2580");
    assert!(out.contains("Enter the PIN again"), "{out}");
    let out = t.enter(&out, "2581");
    assert!(
        out.contains("don’t match") && out.contains("Choose a PIN"),
        "{out}"
    );
    let out = t.enter(&out, "2580");
    let out = t.enter(&out, "2580");
    assert!(
        out.contains("-app-window setup") && out.contains("pin=set"),
        "{out}"
    );
    assert!(t.send(".lock screen").contains("placeholder=PIN"));
    assert!(t.answer("2580").contains("open"));
    let out = t.send(".forget screen way=pin");
    assert!(out.contains("pin=none"), "{out}");
    assert!(!t.screen.ways.has_others());
}

#[test]
fn setting_up_a_pattern() {
    let (mut t, _, out) = set_up("pattern", around());
    assert!(out.contains("+view setup-pattern "), "{out}");
    let out = t.draw("setup-pattern", &[0, 1, 2]);
    assert!(out.contains("Connect at least 4 dots."), "{out}");
    let out = t.draw("setup-pattern", &[0, 1, 2, 5]);
    assert!(out.contains("Draw the pattern again."), "{out}");
    let out = t.draw("setup-pattern", &[0, 1, 2, 5, 8]);
    assert!(out.contains("don’t match"), "{out}");
    t.draw("setup-pattern", &[0, 1, 2, 5]);
    let out = t.draw("setup-pattern", &[0, 1, 2, 5]);
    assert!(out.contains("pattern=set"), "{out}");
}

#[test]
fn setting_up_a_finger() {
    let (mut t, readers, out) = set_up("fingerprint", around());
    assert!(
        out.contains("Right Thumb") && out.contains("Use Known Fingers"),
        "{out}"
    );
    t.send("!change 0 setup-finger value=left-thumb");
    let out = t.send("!press 0 setup-yes");
    assert!(out.contains("with your left thumb"), "{out}");
    let number = readers.of("AddFinger left-thumb");
    let out = t.read(number, Read::Step(40));
    assert!(out.contains("value=40"), "{out}");
    let out = t.read(number, Read::Fingers);
    assert!(
        out.contains("fingerprint=set") && out.contains("Add Another Finger"),
        "{out}"
    );
    assert!(readers.running().is_empty());
    assert!(t.send("!press 0 setup-yes").contains("-app-window setup"));

    // They are known from somewhere else, such as for sudo.
    let (mut t, _, _) = set_up("fingerprint", around());
    let out = t.send("!press 0 setup-known");
    assert!(out.contains("fingerprint=set"), "{out}");

    let (_, _, out) = set_up("fingerprint", Around::default());
    assert!(out.contains("No fingerprint reader was found."), "{out}");
    let nothing = Around {
        fingers: fingers::There::NoService,
        ..around()
    };
    let (_, _, out) = set_up("fingerprint", nothing);
    assert!(out.contains("do-"), "{out}");
}

#[test]
fn setting_up_a_key() {
    let (mut t, readers, out) = set_up("key", around());
    assert!(out.contains("Connect your security key"), "{out}");
    let out = t.read(readers.of("AddKey 0 false"), Read::NeedsPin(false));
    assert!(
        out.contains("PIN of your security key") && readers.running().is_empty(),
        "{out}"
    );
    t.enter(&out, "123456");
    let out = t.read(readers.of("AddKey 0 true"), Read::NeedsPin(true));
    assert!(out.contains("Incorrect PIN"), "{out}");
    t.enter(&out, "654321");
    let key = Key {
        name: "YubiKey".into(),
        id: vec![1, 255],
        public: vec![2],
    };
    let out = t.read(readers.of("AddKey 0 true"), Read::Key(key));
    assert!(
        out.contains("key=set") && out.contains("keys=\"01ff=YubiKey\""),
        "{out}"
    );
    t.send("!press 0 setup-more");
    readers.of("AddKey 1 false");
    let out = t.send("!close 0 setup");
    assert!(
        out.contains("-app-window setup") && readers.running().is_empty(),
        "{out}"
    );
    t.send(".forget screen way=key key=00");
    assert!(t.screen.ways.has(Way::Key));
    t.send(".forget screen way=key key=01ff");
    assert!(!t.screen.ways.has(Way::Key));
}

#[test]
fn setting_up_a_face() {
    let (mut t, readers, out) = set_up("face", around());
    assert!(
        out.contains("No pictures are kept") && readers.running().is_empty(),
        "{out}"
    );
    t.send("!press 0 setup-yes");
    let number = readers.of("LearnFace");
    let out = t.read(number, Read::Camera("Front".into()));
    assert!(out.contains("+camera-use camera"), "{out}");
    // It is off as soon as the sheet is gone.
    let out = t.send("!press 0 setup-no");
    assert!(out.contains("-camera-use camera"), "{out}");

    let (mut t, readers, _) = set_up("face", around());
    t.send("!press 0 setup-yes");
    let looks = all().face.unwrap();
    let out = t.read(readers.of("LearnFace"), Read::Face(looks));
    assert!(
        out.contains("-camera-use camera") && out.contains("face=set"),
        "{out}"
    );
    let missing = Around {
        has_models: false,
        ..around()
    };
    let (_, _, out) = set_up("face", missing);
    assert!(out.contains("do-"), "{out}");
}
