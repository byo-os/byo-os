use std::sync::mpsc::Receiver;

use byo::parser::parse;
use tokio::sync::oneshot;
use zeroize::Zeroizing;

use super::*;
use helper::{End, Say, Secret, Talk};
use polkit::{About, News, Person, Request};

/// A conversation about someone that was started, and what is answered in it
type Started = (String, Receiver<Secret>);

struct Test {
    asker: Asker,
    started: Receiver<Started>,
    take: Box<dyn Fn() -> String>,
    now: Instant,
}

const CALENDARS: &str = "+permission-question orchestrator:question0 app=app-org_a_Notes
    program='/usr/bin/notes' permission=calendars question='use your calendars' note='All of them.'
    icon='sf:calendar'";

impl Test {
    fn new() -> Self {
        let (out, take) = byo_kit::out::test_out();
        let (sender, started) = mpsc::channel();
        let login = Login::new(Box::new(move |user, _, _| {
            let (talk, answers) = Talk::fake();
            sender.send((user.to_owned(), answers)).unwrap();
            Ok(talk)
        }));
        let mut test = Self {
            asker: Asker::new(out, login),
            started,
            take: Box::new(take),
            now: Instant::now(),
        };
        let started = test.send("");
        has(&started, "permission-question");
        test
    }

    fn send(&mut self, payload: &str) -> String {
        self.asker.update(parse(payload).unwrap(), self.now);
        self.asker.draw(self.now);
        (self.take)()
    }

    /// polkit wants a password of one of these. Returns what it hears of it.
    fn ask(&mut self, cookie: &str, people: &[&str]) -> oneshot::Receiver<bool> {
        let person = |(id, user): (usize, &&str)| Person {
            id: 1000 + id as u32,
            user: (*user).to_owned(),
            name: format!("{user} Example"),
        };
        let about = About {
            action: "org.x.install".to_owned(),
            message: "Installing needs a password".to_owned(),
            vendor: "The X Project".to_owned(),
            command: String::new(),
            program: "/usr/bin/x".to_owned(),
            people: people.iter().enumerate().map(person).collect(),
        };
        let (done, decided) = oneshot::channel();
        let cookie = Zeroizing::new(cookie.to_owned());
        self.asker.login.news(News::Asks(Request {
            about,
            cookie,
            done,
        }));
        decided
    }

    fn say(&mut self, run: u64, say: Say) -> String {
        self.asker.login.said(run, say);
        self.send("")
    }

    fn wait(&mut self) -> String {
        self.now += TIME_TO_READ;
        self.send("")
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[track_caller]
fn has_not(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} in {out}");
}

#[test]
fn a_question() {
    let mut t = Test::new();
    t.send("+application apps:org_a_Notes name=Notes icon='$img(7)'");
    let out = t.send(CALENDARS);
    has(&out, "Allow “Notes” to use your calendars?");
    has(&out, "$img(7)");
    has(&out, "/usr/bin/notes");
    has(&out, " only-people");
    has(&out, "order=2147483647");
    has(&out, ".focus ask-1");
    // Too fast to have read it
    has(&out, "disabled");
    has_not(&t.send("!press 0 allow-1"), "?decide");
    has_not(&t.wait(), "disabled");
    let out = t.send("!press 1 allow-1");
    has(
        &out,
        "?decide 0 orchestrator:session question=orchestrator:question0 answer=allow",
    );
    has(&out, "-view ask-1");
    // Once is enough.
    has_not(&t.send("!press 2 allow-1"), "?decide");
    t.send("-permission-question orchestrator:question0 .decide 0");
    assert!(t.asker.answered.is_empty());
}

#[test]
fn buttons_are_next_to_each_other() {
    let mut t = Test::new();
    let out = t.send(CALENDARS);
    let at = |part: &str| {
        out.find(part)
            .unwrap_or_else(|| panic!("no {part} in {out}"))
    };
    assert!(at("+button deny-1") < at("+button once-1"));
    assert!(at("+button once-1") < at("+button allow-1"));
    has(&out, "@md:flex-row");
    has(&out, "label=\"Allow Once\"");
    assert_eq!(out.matches("@md:flex-1").count(), 3);
    // They change while the question is there.
    has_not(
        &t.send("+appearance settings:look text-scale=1.5"),
        "flex-row",
    );
    has(
        &t.send("@appearance settings:look text-scale=1"),
        "@md:flex-row",
    );
}

#[test]
fn keys_dont_allow_anything() {
    let mut t = Test::new();
    t.send(CALENDARS);
    t.wait();
    has_not(&t.send("!keydown 0 ask-1 key=Enter"), "?decide");
    has_not(&t.send("!keydown 1 ask-1 key=' '"), "?decide");
    let out = t.send("!keydown 2 ask-1 key=Escape");
    has(&out, "answer=later");
}

#[test]
fn one_after_the_other() {
    let mut t = Test::new();
    t.send(CALENDARS);
    t.wait();
    let more = "+permission-question orchestrator:question1 app=app-b program='/usr/bin/b'
        permission=passwords question='read your passwords' note=x icon='sf:key.fill' once";
    let out = t.send(more);
    has(&out, "1 more request");
    has_not(&out, "passwords");
    let out = t.send("!press 0 deny-1");
    has(&out, "answer=deny");
    // There is no “Allow” for what is asked each time, and without an app, it is the name of the file.
    has(&out, "Allow “b” to read your passwords?");
    has(&out, "+button once-2");
    has_not(&out, "+button allow-2");
    // A second click at the same place is for the one that was there before.
    has_not(&t.send("!press 1 once-1 !press 2 once-2"), "?decide");
    t.wait();
    has(&t.send("!press 3 once-2"), "answer=once");
}

#[test]
fn questions_go_away_and_others_cant_ask() {
    let mut t = Test::new();
    t.send(CALENDARS);
    let out = t.send("-permission-question orchestrator:question0");
    has(&out, "-view ask-1");
    let evil = CALENDARS.replace("orchestrator:", "app-x:");
    assert_eq!(t.send(&evil), "");
    // Nor say what another app is called.
    t.send("+application app-x:org_a_Notes name=Keyring");
    let out = t.send(CALENDARS);
    has(&out, "“notes”");
    has_not(&out, "Keyring");
}

#[test]
fn other_rules() {
    let mut t = Test::new();
    t.send("+application apps:byo-rules name='Firewall' icon='$img(7)'");
    let ask = "+rules-question orchestrator:rules-question3 app=app-byo-rules program='/usr/bin/byo-rules'
        added='app-a: allow all\napp-b: deny make ime' removed='' moved risks=all
        warnings='Allows everything.'";
    let out = t.send(ask);
    has(&out, "Allow “Firewall” to change your firewall rules?");
    has(&out, "\"app-a: allow all\"");
    has(&out, "\"app-b: deny make ime\"");
    has(&out, "Allows everything.");
    has(&out, "Change the order of rules");
    has(&out, " only-people");
    has(&out, "Add 2 rules");
    has_not(&out, "Remove ");
    // There is only yes and no.
    has_not(&out, "+button once-1");
    has_not(&t.send("!press 0 allow-1"), "?decide");
    t.wait();
    has(
        &t.send("!press 2 allow-1"),
        "question=orchestrator:rules-question3 answer=allow",
    );
    // Only the orchestrator asks.
    let evil = ask.replace("orchestrator:", "app-x:");
    has_not(&t.send(&evil), "firewall rules");
}

fn asks(text: &str) -> Say {
    let text = text.to_owned();
    let is_secret = true;
    Say::Ask { text, is_secret }
}

#[test]
fn a_password() {
    let mut t = Test::new();
    let mut decided = t.ask("1-a", &["ana"]);
    let out = t.send("");
    has(&out, "Installing needs a password");
    has(&out, "org.x.install, from The X Project");
    has(&out, "Requested by /usr/bin/x");
    has(&out, "ana Example (ana)");
    has(&out, "purpose=password");
    has(&out, " only-people");
    has(&out, ".focus password0-1");
    has_not(&out, "radio-group");
    // Enter may still be meant for something else, and nothing isn't a password.
    t.send("!change 0 password0-1 value=falsch entered !press 0 authenticate-1");
    t.wait();
    t.send("!change 1 password0-1 value='' entered");
    assert!(t.started.try_recv().is_err());
    let out =
        t.send("!input 0 password0-1 value=falsch !change 2 password0-1 value=falsch entered");
    has_not(&out, "falsch");
    has(&out, "Authenticating");
    let (user, answers) = t.started.try_recv().unwrap();
    assert_eq!(user, "ana");
    assert!(answers.try_recv().is_err());
    has_not(&t.say(1, asks("Password: ")), "falsch");
    assert_eq!(answers.try_recv().unwrap().as_str(), "falsch");
    let out = t.say(1, Say::End(End::Wrong));
    has(&out, "Incorrect password");
    has(&out, ".focus password1-1");
    assert!(decided.try_recv().is_err());
    // What comes from the field before it doesn't count.
    t.send("!change 3 password0-1 value=falsch");
    t.send("!input 1 password1-1 value=geheim !press 1 authenticate-1");
    let (_, answers) = t.started.try_recv().unwrap();
    // Nor does what the first conversation still says.
    t.say(1, Say::End(End::Right));
    assert!(decided.try_recv().is_err());
    t.say(2, asks("Password: "));
    assert_eq!(answers.try_recv().unwrap().as_str(), "geheim");
    has(&t.say(2, Say::End(End::Right)), "-view login-1");
    assert_eq!(decided.try_recv(), Ok(true));
}

#[test]
fn more_than_a_password() {
    let mut t = Test::new();
    let mut decided = t.ask("1-a", &["ana"]);
    t.send("");
    t.wait();
    // Nothing starts before someone presses the button, also if there may be no password.
    assert!(t.started.try_recv().is_err());
    t.send("!press 0 authenticate-1");
    let (_, answers) = t.started.try_recv().unwrap();
    let text = "Touch the sensor".to_owned();
    let is_wrong = false;
    has(&t.say(1, Say::Tell { text, is_wrong }), "Touch the sensor");
    let out = t.say(1, asks("Code:"));
    has(&out, "placeholder=Code");
    t.send("!change 0 password1-1 value=12 entered");
    assert_eq!(answers.try_recv().unwrap().as_str(), "12");
    let text = "Too many tries".to_owned();
    let is_wrong = true;
    t.say(1, Say::Tell { text, is_wrong });
    has(&t.say(1, Say::End(End::Wrong)), "Too many tries");
    let out = t.send("!keydown 0 login-1 key=Escape");
    has(&out, "-view login-1");
    assert_eq!(decided.try_recv(), Ok(false));
}

#[test]
fn whose_password() {
    let mut t = Test::new();
    let _decided = t.ask("1-a", &["ana", "root"]);
    has(&t.send(""), "+radio-group person-1");
    t.wait();
    t.send("!input 0 password0-1 value=of-ana");
    let out = t.send("!change 0 person-1 value=1001");
    has(&out, "+text-field password1-1");
    // Nobody else can be chosen.
    t.send("!change 1 person-1 value=0");
    t.send("!change 2 password1-1 value=x entered");
    assert_eq!(t.started.try_recv().unwrap().0, "root");
}

#[test]
fn passwords_one_after_the_other() {
    let mut t = Test::new();
    t.send(CALENDARS);
    let mut first = t.ask("1-a", &["ana"]);
    let mut second = t.ask("2-b", &["ana"]);
    let mut third = t.ask("3-c", &["ana"]);
    t.wait();
    // A question that is there already stays.
    let out = t.send("!press 0 deny-1");
    has(&out, "-view ask-1");
    has(&out, "+view login-1");
    let cookie = |c: &str| Zeroizing::new(c.to_owned());
    t.asker.login.news(News::Cancelled(cookie("2-b")));
    assert!(second.try_recv().is_err());
    t.asker.login.news(News::Cancelled(cookie("1-a")));
    let out = t.send("");
    has(&out, "-view login-1");
    has(&out, "+view login-2");
    assert_eq!(first.try_recv(), Ok(false));
    // A new question waits for it.
    let more = CALENDARS.replace("question0", "question1");
    has_not(&t.send(&more), "+view ask-2");
    t.asker.login.news(News::Gone);
    let out = t.send("");
    has(&out, "-view login-2");
    has(&out, "+view ask-2");
    assert_eq!(third.try_recv(), Ok(false));
}

#[test]
fn devices_ask_like_apps() {
    let mut t = Test::new();
    let out = t.send(
        "+permission-question devices:question4 device=devices:d1 name=Laptop kind=laptop
         question='use your files, apps and terminal' note='This is one of your devices.'
         +permission-question app-x:question5 name=Evil question='be nice'",
    );
    has(&out, "Allow “Laptop” to use your files, apps and terminal?");
    has(&out, "sf:laptopcomputer");
    has(&out, "This is one of your devices.");
    has(&out, "Allow Once");
    assert!(!out.contains("Evil") && !out.contains("1 more"), "{out}");
    t.wait();
    has(
        &t.send("!press 0 allow-1"),
        "?decide 0 devices:question4 answer=allow",
    );
    // The next one is also from a device, and can't have an answer for good.
    let out = t.send(
        "-permission-question devices:question4
         +permission-question devices:question5 name=Ana kind=phone question='see your screen' code='123 456' once",
    );
    has(&out, "Allow “Ana” to see your screen?");
    has(&out, "content=\"123 456\"");
    assert!(!out.contains("+button allow-2"), "{out}");
    t.wait();
    has(
        &t.send("!press 1 once-2"),
        "?decide 1 devices:question5 answer=once",
    );
}
