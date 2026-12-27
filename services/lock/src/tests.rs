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
