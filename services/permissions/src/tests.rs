use byo::parser::parse;

use super::*;

struct Test {
    asker: Asker,
    take: Box<dyn Fn() -> String>,
    now: Instant,
}

const CALENDARS: &str = "+permission-question orchestrator:question0 app=app-org_a_Notes
    program='/usr/bin/notes' permission=calendars question='use your calendars' note='All of them.'
    icon='sf:calendar'";

impl Test {
    fn new() -> Self {
        let (out, take) = byo_kit::out::test_out();
        let mut test = Self {
            asker: Asker::new(out),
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
    has(&out, "“Notes” would like to use your calendars.");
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
    has(&out, "label=\"Only once\"");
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
    has(&out, "There is one more question.");
    has_not(&out, "passwords");
    let out = t.send("!press 0 deny-1");
    has(&out, "answer=deny");
    // There is no “Allow” for what is asked each time, and without an app, it is the name of the file.
    has(&out, "“b” would like to read your passwords.");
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
