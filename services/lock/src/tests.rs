mod ways;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

type Check = fn(&Asker) -> Result<(), String>;

struct Test {
    screen: Screen,
    take: Box<dyn Fn() -> String>,
    says: Receiver<(u64, Say)>,
    /// What checks the answers, instead of PAM
    run: Rc<RefCell<Check>>,
}

fn password(asker: &Asker) -> Result<(), String> {
    match asker.ask("Password: ", true) {
        Some(text) if *text == "right" => Ok(()),
        _ => Err(String::new()),
    }
}

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let (sender, says) = channel();
        let run = Rc::new(RefCell::new(password as Check));
        let chosen = run.clone();
        let begin: Begin = Box::new(move |_, _, number| {
            let sender = sender.clone();
            Talk::start(*chosen.borrow(), move |say| {
                drop(sender.send((number, say)))
            })
        });
        let mut screen = Screen::new(out, Mode::Lock, begin);
        screen.people = vec![Person {
            user: "ada".into(),
            name: "Ada".into(),
            home: "/none".into(),
        }];
        Self {
            screen,
            take: Box::new(take),
            says,
            run,
        }
    }

    fn send(&mut self, text: &str) -> String {
        parse(text)
            .unwrap()
            .into_iter()
            .for_each(|c| self.screen.command(c));
        (self.take)()
    }

    /// Hear the next thing.
    fn hear(&mut self) -> String {
        let (number, say) = self.says.recv_timeout(Duration::from_secs(5)).unwrap();
        self.screen.heard(number, say);
        (self.take)()
    }

    fn answer(&mut self, text: &str) -> String {
        let id = self.screen.field;
        self.send(&format!("!change 0 answer-{id} value={text} entered"))
    }
}

#[test]
fn only_the_password_opens_it() {
    let mut t = Test::new();
    let out = t.send(".lock screen");
    assert!(
        out.contains("+lock screen-1 ")
            && out.contains("purpose=password")
            && out.contains("content=Ada"),
        "{out}"
    );
    t.hear();
    let old = t.screen.field;
    let out = t.answer("wrong");
    assert!(out.contains("disabled") && !out.contains("wrong"), "{out}");
    assert!(t.hear().contains("Incorrect password"));
    // The new field doesn't have the old answer, and what comes late from the old one doesn't count.
    assert_ne!(t.screen.field, old);
    t.send(&format!("!change 1 answer-{old} value=right entered"));
    assert!(!t.screen.is_busy);
    // It is typed before it is asked for.
    t.answer("right");
    t.hear();
    let out = t.hear();
    assert!(
        out.contains("@lock screen-1 open") && out.contains("-lock screen-1"),
        "{out}"
    );
    assert!(!t.screen.is_shown);
    assert!(t.send(".lock screen").contains("+lock screen-2 "));
}

#[test]
fn a_text_for_whoever_finds_it() {
    let mut t = Test::new();
    assert!(
        !t.send(".note screen text=\"Call 555 01 23\"")
            .contains("555")
    );
    let out = t.send(".lock screen");
    assert!(out.contains("Call 555 01 23"), "{out}");
    let long = "a\u{1b}b".repeat(600);
    let out = t.send(&format!(".note screen text=\"{long}\""));
    assert!(
        out.contains(&"ab".repeat(250)) && !out.contains(&"ab".repeat(251)),
        "{out}"
    );
    t.hear();
    t.answer("right");
    t.hear();
    assert!(!t.screen.is_shown && t.screen.note.is_empty());
}

#[test]
fn without_a_password_or_with_more_than_one() {
    let mut t = Test::new();
    *t.run.borrow_mut() = |_| Ok(());
    t.send("!activate 0 key");
    // Someone has to be there.
    assert!(t.hear().contains("label=Unlock") && t.screen.is_shown);
    let id = t.screen.field;
    assert!(t.send(&format!("!press 0 ready-{id}")).contains("-lock"));

    *t.run.borrow_mut() = |asker| {
        asker.tell("Touch the key", false);
        let code = asker.ask("Code:", false).ok_or("")?;
        let name = asker.ask("And?", true).ok_or("")?;
        if (&**code, &**name) == ("12", "b") {
            Ok(())
        } else {
            Err("No.".into())
        }
    };
    t.send(".lock screen");
    assert!(t.hear().contains("Touch the key"));
    assert!(t.hear().contains("placeholder=Code"));
    t.answer("12");
    assert!(t.hear().contains("placeholder=\"And?\""));
    t.answer("b");
    assert!(t.hear().contains("-lock"));

    // Nothing is asked, and it doesn't try again and again.
    *t.run.borrow_mut() = |_| Err("It is broken.".into());
    t.send(".lock screen");
    assert!(t.hear().contains("It is broken."));
    assert!(t.says.recv_timeout(Duration::from_millis(50)).is_err());
    t.answer("x");
    assert!(t.hear().contains("It is broken.") && t.screen.is_shown);
}

#[test]
fn it_locks_by_itself() {
    let mut t = Test::new();
    assert!((t.take)().contains("?idle 1 compositor:seat after=600000"));
    assert!(
        t.send("!change 0 after value=1")
            .contains("?idle 2 compositor:seat after=60000")
    );
    assert_eq!(t.send(".idle 1"), "");
    assert!(t.send(".idle 2").contains("+lock screen-1"));
    t.hear();
    // It gets dark, and is there again when someone comes back.
    let out = t.send(".idle 3");
    assert!(
        out.contains("bg-black") && out.contains("?active 4"),
        "{out}"
    );
    assert!(t.send(".active 4").contains("+text-field answer-"));
    // The compositor isn't there yet.
    let mut t = Test::new();
    (t.take)();
    t.send(".idle 1 error=unhandled");
    assert!(t.screen.tick(Instant::now()) <= Duration::from_secs(2));
    assert_eq!((t.take)(), "");
    t.screen.tick(Instant::now() + Duration::from_secs(3));
    assert!((t.take)().contains("?idle 2"));
    // Never
    let mut t = Test::new();
    (t.take)();
    assert!(!t.send("!change 0 after value=0").contains("?idle"));
    assert_eq!(t.send(".idle 1"), "");
    // Nobody could open it.
    t.screen.is_broken = true;
    assert!(t.send(".lock screen").contains("+notification") && !t.screen.is_shown);
}

#[test]
fn a_screen_saver_goes_on() {
    let mut t = Test::new();
    t.send("!change 0 after value=10");
    t.send("+screensaver screensaver:now buffer=pixels-3 width=160 height=100");
    let seq = t.screen.idle;
    let out = t.send(&format!(".idle {seq}"));
    // One would only see the password for a moment otherwise.
    assert!(
        out.contains("+lock screen-1") && out.contains("?active"),
        "{out}"
    );
    assert!(out.contains("$buf(screensaver:pixels-3)"), "{out}");
    // The display is turned off.
    let out = t.send("-screensaver screensaver:now");
    assert!(
        out.contains("bg-black") || out.contains("-view dark-1-saver"),
        "{out}"
    );
    let seq = t.screen.idle;
    assert!(t.send(&format!(".active {seq}")).contains("-view dark-1"));
}

#[test]
fn it_is_locked_before_the_computer_sleeps() {
    let mut t = Test::new();
    let (sender, mut told) = tokio::sync::mpsc::unbounded_channel();
    t.screen.bus = Some(sender);
    t.screen.bus(&Event::Sleep);
    assert!(matches!(told.try_recv(), Ok(Tell::IsLocked(true))) && told.try_recv().is_err());
    let out = (t.take)();
    let seq = out
        .split("?frame ")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap()
        .to_owned();
    t.send(&format!(".frame {seq} time=1"));
    assert!(matches!(told.try_recv(), Ok(Tell::MaySleep)));
}

#[test]
fn logging_in_as_someone() {
    let mut t = Test::new();
    t.screen.mode = Mode::Greeter;
    let ben = Person {
        user: "ben".into(),
        name: "Ben".into(),
        home: "/none".into(),
    };
    t.screen.people.push(ben);
    (t.take)();
    t.screen.show();
    let out = (t.take)();
    assert!(
        out.contains("+view screen-1") && out.contains("content=Ben") && !out.contains("+lock"),
        "{out}"
    );
    assert!(
        t.send("!pointerdown 0 one-1")
            .contains("+text-field answer-")
    );
    assert!(
        t.send("!keydown 0 screen-1 key=Escape")
            .contains("+view one-0")
    );
    assert!(t.send("!press 0 other").contains("+text-field who"));
    t.send("!change 0 who value=eve entered");
    assert_eq!(t.screen.person.as_ref().unwrap().user, "eve");
}

#[test]
fn other_screens_are_locked_too() {
    let mut t = Test::new();
    t.send(
        "+screen c:dp-1 x=0 y=0 width=1000 height=800 scale=1 main
         +screen c:dp-2 x=1000 y=0 width=600 height=500 scale=1",
    );
    let out = t.send(".lock screen");
    let main = out.find("+lock screen-1 ").unwrap();
    assert!(main < out.find("+lock side-dp-2 ").unwrap(), "{out}");
    let out = t.send("+screen c:dp-3 x=1600 y=0 width=600 height=500 scale=1");
    assert!(
        out.contains("+lock side-dp-3 ") && !out.contains("side-dp-2"),
        "{out}"
    );
    // Nothing is opened because one is gone.
    let out = t.send("-screen c:dp-3");
    assert!(
        out.contains("-lock side-dp-3") && !out.contains("open"),
        "{out}"
    );
    assert!(t.screen.is_shown);
    t.hear();
    t.answer("right");
    let out = t.hear();
    assert!(out.contains("-lock side-dp-2"), "{out}");
}

/// Presses one of our keys, by what is on it
fn press(t: &mut Test, label: &str, out: &str) -> String {
    let text = format!("content={label} ");
    let at = out
        .rfind(&text)
        .unwrap_or_else(|| panic!("no {label} in {out}"));
    let id = out[..at].rsplit("+text ").next().unwrap();
    let id = id.trim().trim_end_matches("-text");
    t.send(&format!("!pointerdown 0 {id} button=0"))
}

#[test]
fn a_phone_has_its_own_keys() {
    let mut t = Test::new();
    t.send("+appearance s:look device=phone");
    let out = t.send(".lock screen");
    assert!(out.contains("Swipe up to unlock"), "{out}");
    assert!(
        !out.contains("text-field") && !out.contains("+view keys-"),
        "{out}"
    );
    t.hear();
    t.send("!resize 0 screen-1 width=390 height=844 scale=1");
    // Not far enough
    t.send("!pointerdown 0 lift-1 client-y=700");
    let out = t.send("!pointermove 0 lift-1 client-y=680");
    assert!(out.contains("@view clock-1 translate-y=-20"), "{out}");
    let out = t.send("!pointerup 0 lift-1 client-y=680");
    assert!(out.contains("translate-y=0") && !t.screen.is_up, "{out}");
    t.send("!pointerdown 1 lift-1 client-y=700");
    let keys = t.send("!pointerup 1 lift-1 client-y=500");
    assert!(
        keys.contains("+view keys-1 ") && keys.contains("content=Ada"),
        "{keys}"
    );
    assert!(!keys.contains("text-field"), "{keys}");

    for c in ["r", "i", "g", "h", "t"] {
        let out = press(&mut t, c, &keys);
        assert!(out.contains('•'), "{out}");
    }
    assert_eq!(*t.screen.keys.typed, "right");
    let out = press(&mut t, "↩", &keys);
    assert!(!out.contains("right"), "{out}");
    let out = t.hear();
    assert!(out.contains("@lock screen-1 open"), "{out}");
}

/// A phone next to a monitor, either of them the main one
#[test]
fn letters_without_a_key_when_held() {
    let mut t = Test::new();
    t.send("+appearance s:look device=phone");
    t.send("!change 0 layouts value=de");
    t.send(".lock screen");
    t.hear();
    t.send("!resize 0 screen-1 width=390 height=844 scale=1");
    let keys = t.send("!keydown 0 screen-1 key=Shift");
    let id = |label: &str, out: &str| {
        let at = out.rfind(&format!("content={label} ")).unwrap();
        let id = out[..at].rsplit("+text ").next().unwrap();
        id.trim().trim_end_matches("-text").to_owned()
    };
    let s = id("s", &keys);
    let wait = |t: &mut Test, millis| {
        let wait = t
            .screen
            .tick(Instant::now() + Duration::from_millis(millis));
        ((t.take)(), wait)
    };
    let out = t.send(&format!("!pointerdown 0 {s} button=0"));
    assert!(
        out.contains("!ack pointerdown 0 handled=true capture"),
        "{out}"
    );
    assert_eq!(*t.screen.keys.typed, "s");
    let (out, next) = wait(&mut t, 0);
    assert!(!out.contains("others") && next <= Duration::from_millis(400));
    let (out, _) = wait(&mut t, 500);
    assert!(out.contains("+view others"), "{out}");
    // They stay without the finger, until one is chosen.
    t.send(&format!("!pointerup 0 {s}"));
    let sharp = id("ß", &out);
    let out = t.send(&format!("!pointerdown 1 {sharp} button=0"));
    assert_eq!(*t.screen.keys.typed, "ß");
    assert!(!out.contains('ß'), "{out}");

    // A short press is only the letter, and so is another key after it.
    t.send(&format!("!pointerdown 2 {s} button=0 !pointerup 1 {s}"));
    assert!(!wait(&mut t, 500).0.contains("others"));
    t.send(&format!("!pointerdown 3 {s} button=0"));
    assert!(wait(&mut t, 500).0.contains("others"));
    press(&mut t, "x", &keys);
    assert_eq!(*t.screen.keys.typed, "ßssx");
    assert_eq!(t.screen.keys.find("key-other-0"), None);
}

fn docked(is_phone_main: bool) -> Test {
    let mut t = Test::new();
    let (phone, monitor, device) = match is_phone_main {
        true => ("main", "", "device=phone"),
        false => ("", "main", ""),
    };
    t.send(&format!(
        "+appearance s:look {device}
         +screen c:p x=0 y=0 width=390 height=844 scale=1 device=phone {phone}
         +screen c:d x=500 y=0 width=1000 height=800 scale=1 {monitor}"
    ));
    t
}

#[test]
fn each_device_is_locked_in_its_own_way() {
    let mut t = docked(false);
    let out = t.send(".lock screen");
    assert!(out.contains("+text-field answer-"), "{out}");
    assert!(out.contains("+lock side-p "), "{out}");
    t.hear();
    t.send("!resize 0 screen-1 width=1000 height=800 scale=1");
    // Whoever swipes up on the phone gets the keys there.
    t.send("!pointerdown 0 side-p client-y=700");
    let out = t.send("!pointerup 0 side-p client-y=400");
    assert!(out.contains("@lock screen-1 screen=c:p"), "{out}");
    assert!(
        out.contains("+view keys-1 ") && !out.contains("+text-field"),
        "{out}"
    );
    assert!(
        out.contains("-lock side-p") && out.contains("+lock side-d "),
        "{out}"
    );
    // And back
    let out = t.send("!pointerdown 1 side-d");
    assert!(out.contains("@lock screen-1 screen=c:d"), "{out}");
    assert!(out.contains("+text-field answer-"), "{out}");
    t.answer("right");
    let out = t.hear();
    assert!(
        out.contains("-lock screen-1") && out.contains("-lock side-p"),
        "{out}"
    );
}

#[test]
fn one_logs_in_where_one_was() {
    let mut t = docked(true);
    // Nobody says which one is used, so it is the main one.
    let out = t.send(".lock screen");
    assert!(
        out.contains("Swipe up to unlock") && !out.contains("+text-field"),
        "{out}"
    );
    t.hear();
    // If that is gone, the other one has the field.
    let out = t.send("-screen c:p @screen c:d main +appearance s:look");
    assert!(out.contains("+text-field answer-"), "{out}");

    let mut t = docked(true);
    t.send("+window-manager w:manager screen=c:d");
    let out = t.send(".lock screen");
    assert!(
        out.contains("screen=c:d") && out.contains("+text-field answer-"),
        "{out}"
    );
}

#[test]
fn a_phone_forgets_what_was_typed() {
    let mut t = Test::new();
    t.send("+appearance s:look device=phone");
    t.send(".lock screen");
    t.hear();
    let seq = t.screen.idle;
    // Real keys work, too.
    let out = t.send("!keydown 0 screen-1 key=a");
    assert!(out.contains("+view keys-1 "), "{out}");
    let field = t.screen.field;
    t.send(&format!("!textinput 0 typed-{field} text=wrong"));
    t.send(&format!("!keydown 1 typed-{field} key=Backspace"));
    assert_eq!(*t.screen.keys.typed, "wron");
    t.send(&format!(".idle {seq}"));
    assert!(t.screen.keys.typed.is_empty() && !t.screen.is_up);
    t.send(&format!(".active {}", t.screen.idle));
    let keys = t.send("!keydown 2 screen-1 key=a");
    // The digits are there the next time.
    let out = press(&mut t, "123", &keys);
    assert!(out.contains(".set keys value=digits"), "{out}");
    assert!(out.contains("content=Unlock"), "{out}");
    let field = t.screen.field;
    t.send(&format!("!textinput 1 typed-{field} text=1"));
    t.send("!pointerdown 0 enter button=0");
    assert!(t.hear().contains("Incorrect password"));
    assert_eq!(t.screen.keys.board, Board::Digits);
}

#[test]
fn a_desktop_can_have_keys_on_the_screen() {
    let mut t = Test::new();
    let out = t.send(".lock screen");
    assert!(out.contains("Show Keyboard"), "{out}");
    let out = t.send("!press 0 screen-keys");
    assert!(
        out.contains("+view keys-1 ") && out.contains("Hide Keyboard"),
        "{out}"
    );
    let out = t.send("!press 1 screen-keys");
    assert!(out.contains("+text-field answer-"), "{out}");
}
