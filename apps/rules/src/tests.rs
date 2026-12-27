use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;
use crate::model::tests::REPORT;

struct Test(App, Box<dyn Fn() -> String>);

impl Test {
    /// With the rules of the invented report
    fn new() -> Self {
        let (out, take) = test_out();
        let mut app = App::new(out);
        app.open();
        let mut t = Self(app, Box::new(take));
        t.send("!resize 0 body width=980 height=680");
        t.send(
            "+process orchestrator:app-notes +process orchestrator:panel
             +application apps:notes name=Notes app-id=org.example.Notes",
        );
        t.has_rules(REPORT);
        t
    }

    fn send(&mut self, text: &str) -> String {
        self.0.commands(parse(text).unwrap());
        (self.1)()
    }

    /// Answer the last request of a kind.
    fn answer(&mut self, asked: Asked, props: &[Prop]) -> String {
        let found = self.0.asked.iter().filter(|(_, a)| **a == asked);
        let seq = *found.map(|(seq, _)| seq).max().expect("it was asked");
        self.0.asked.remove(&seq);
        self.0.answer(seq, asked, props);
        (self.1)()
    }

    fn has_rules(&mut self, report: &str) -> String {
        self.answer(Asked::Rules, &[val("content", report)])
    }

    fn happened(&mut self, what: &str, last: u64) -> String {
        let props = [val("content", what), val("last", last.to_string())];
        let out = self.answer(Asked::Refused, &props);
        let list = self.0.list_id();
        out + &self.send(&format!("!range 0 {list} first=0 last=20"))
    }

    /// Choose something in the sidebar.
    fn choose(&mut self, place: &Place) -> String {
        let is_it = |r: &Row| *r == Row::Place(place.clone());
        let at = self.0.rows.iter().position(is_it).expect("it is there");
        self.send(&format!("!select 0 places selected={at}"))
    }

    fn notes(&mut self) -> String {
        self.choose(&Place::Program("app-notes".into()))
    }

    /// The number at the end of an ID, which something was drawn with last
    fn id(out: &str, start: &str) -> String {
        let is_number =
            |at: &usize| out[at + start.len()..].starts_with(|c: char| c.is_ascii_digit());
        let all = out.match_indices(start).map(|(at, _)| at).filter(is_number);
        let at = all.last().unwrap_or_else(|| panic!("{start}: {out}"));
        let end = out[at..]
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '-')
            .unwrap_or(out.len() - at);
        out[at..at + end].to_owned()
    }

    fn rules(&self) -> Vec<&str> {
        let rules = self.0.draft.rules().iter();
        rules.map(|r| r.rule.as_str()).collect()
    }
}

fn has_all(out: &str, parts: &[&str]) {
    for part in parts {
        assert!(out.contains(part), "{part}: {out}");
    }
}

const REFUSED: &str = "[[entry]]
number = 3
process = 'app-notes-2'
action = 'tap'
what = 'text'
part = 'keydown'
of = 'app-other'
count = 2
at = 1800000000
";

#[test]
fn programs_and_their_rules() {
    let mut t = Test::new();
    assert_eq!(
        t.0.rows[2..6],
        [
            Row::Heading("Running"),
            Row::Place(Place::Program("app-notes".into())),
            Row::Place(Place::Program("panel".into())),
            Row::Heading("Profiles"),
        ]
    );
    let out = t.notes();
    has_all(
        &out,
        &[
            "content=Notes",
            "/usr/bin/notes",
            "title=\"Your rules\"",
            "title=\"Profile “app”\"",
            "content=\"Read keydown events of view\"",
            "content=\"allow tap view!keydown\"",
            "content=\"For all programs named app-*\"",
            "+switch on-0",
        ],
    );
    // What counts more is above the others.
    let place = |text: &str| out.find(text).unwrap();
    assert!(place("deny make notification") < place("allow tap view!keydown"));
    assert!(place("allow tap view!keydown") < place("allow make *"));
    let out = t.send("!input 0 find value='keydown events'");
    assert!(!out.contains("+form-group group-2"), "{out}");
    has_all(
        &t.send("!input 0 find value=xyz"),
        &["No results for “xyz”"],
    );
    t.send("!input 0 find value=''");
    let out = t.choose(&Place::Profile("app".into()));
    has_all(
        &out,
        &["Used by Notes, panel", "Your rules for the profile “app”"],
    );
    t.send("!input 0 filter value=screen");
    assert_eq!(t.0.rows.len(), 2);
}

#[test]
fn adding_and_applying() {
    let mut t = Test::new();
    t.notes();
    let out = t.send("!press 0 tb-new");
    has_all(
        &out,
        &[
            "+app-window sheet",
            "For “Notes”",
            "Only applies to /usr/bin/notes",
        ],
    );
    let what = Test::id(&out, "rule-what-");
    t.send("!change 0 rule-action value=observe");
    let out = t.send(&format!("!input 0 {what} value=vie"));
    has_all(
        &out,
        &[
            "+button rule-pick-0 label=view",
            "value=\"allow observe vie\"",
        ],
    );
    let out = t.send("!press 0 rule-pick-0");
    has_all(
        &out,
        &["Allows seeing what’s on your screen.", ".focus rule-what-"],
    );
    let out = t.send("!press 0 do-ok");
    has_all(&out, &["-app-window sheet", "+state draft"]);
    let own = t.0.draft.rules().last().unwrap().clone();
    assert_eq!(
        (&*own.process, &*own.rule),
        ("app-notes", "allow observe view")
    );
    assert_eq!(own.program, "/usr/bin/notes");
    // Nothing counts before it is applied, and allowed.
    let out = t.send("!press 0 tb-apply");
    has_all(
        &out,
        &[
            "?change-rules",
            "revision=4",
            "allow observe view",
            "Waiting for",
        ],
    );
    assert!(!t.0.can("new") && !t.0.can("undo"));
    let out = t.answer(Asked::Change, &[val("error", "not-allowed")]);
    has_all(&out, &["The changes weren’t allowed"]);
    assert!(t.0.draft.is_changed());
    t.has_rules(REPORT);
    t.send("!press 0 tb-apply");
    let out = t.answer(Asked::Change, &[val("revision", "5")]);
    has_all(&out, &["-state draft"]);
    assert!(!t.0.draft.is_changed());
    assert_eq!(t.0.report.as_ref().unwrap().revision, 5);
}

#[test]
fn mistakes_arent_taken_over() {
    let mut t = Test::new();
    t.notes();
    let out = t.send("!press 0 tb-new");
    let text = Test::id(&out, "rule-text-");
    t.send(&format!("!input 0 {text} value='allow dance'"));
    has_all(&t.send("!press 0 do-ok"), &["This rule isn’t valid"]);
    // What nobody can give away
    t.send(&format!("!input 0 {text} value='allow ask session?decide'"));
    has_all(&t.send("!press 0 do-ok"), &["This rule isn’t valid"]);
    assert_eq!(t.rules().len(), 4);
    let out = t.send(&format!("!change 0 {text} value='allow all' entered"));
    has_all(&out, &["Allows everything"]);
    assert_eq!(t.rules().last(), Some(&"allow all"));
}

#[test]
fn the_menu_of_a_rule() {
    let mut t = Test::new();
    t.notes();
    let out = t.send("!press 0 more-0");
    has_all(
        &out,
        &[
            "+popup popup at=more-0",
            "+menu-item pop-down label=\"Move Down\" disabled",
        ],
    );
    t.send("!activate 0 pop-up");
    assert_eq!(
        t.rules()[..2],
        ["deny make notification", "allow tap view!keydown"]
    );
    t.send("!press 0 tb-undo");
    assert_eq!(t.rules()[0], "allow tap view!keydown");
    t.send("!press 0 more-0 !activate 0 pop-delete");
    assert_eq!(t.rules().len(), 3);
    t.send("!press 0 tb-undo !change 0 on-0 checked=false");
    assert!(t.0.draft.rules()[0].off);
    t.send("!press 0 more-0 !activate 0 pop-copy");
    assert_eq!(t.rules().len(), 5);
    let out = t.send("!press 0 more-0 !activate 0 pop-edit");
    has_all(
        &out,
        &["title=\"Edit Rule\"", "value=\"allow tap view!keydown\""],
    );
    t.send("!close 0 sheet !activate 0 menu-revert");
    assert!(!t.0.draft.is_changed());
}

#[test]
fn what_was_blocked() {
    let mut t = Test::new();
    let out = t.happened(REFUSED, 3);
    has_all(
        &out,
        &[
            "?refused",
            "after=3",
            "content=Notes",
            "Read keydown events of text in app-other",
            "content=Blocked",
        ],
    );
    let list = t.0.list_id();
    let out = t.send(&format!("!select 0 {list} selected=0"));
    has_all(&out, &["Rule: allow tap text!keydown", "label=Allow…"]);
    let out = t.send("!press 0 do-answer");
    has_all(&out, &["+app-window sheet", "Allows reading or simulating"]);
    t.send("!press 0 do-ok");
    let own = t.0.draft.rules().last().unwrap();
    assert_eq!(
        (&*own.process, &*own.rule),
        ("app-notes", "allow tap text!keydown")
    );
    assert_eq!(t.0.place, Place::Program("app-notes".into()));
    // The same again is only counted.
    t.choose(&Place::Activity);
    t.happened(&REFUSED.replace("number = 3", "number = 9"), 9);
    assert_eq!((t.0.entries.len(), t.0.last), (1, 9));
    // One request that hears of everything is enough.
    let out = t.send("!change 0 with-allowed checked=true");
    has_all(&out, &["?refused", " allowed"]);
    t.send("!change 0 with-allowed checked=false");
    assert!(
        !t.send("!change 0 with-allowed checked=true")
            .contains("?refused")
    );
}

#[test]
fn trying_something_out() {
    let mut t = Test::new();
    let out = t.choose(&Place::Test);
    assert!(!t.0.can("test"));
    let what = Test::id(&out, "try-what-");
    t.send(&format!("!input 0 {what} value=view"));
    let out = t.send("!press 0 do-test");
    has_all(
        &out,
        &[
            "?try-rule",
            "process=app-notes-2",
            "action=observe",
            "what=view",
        ],
    );
    assert!(!out.contains("rules="));
    let props = [
        val("allowed", "false"),
        val("by", "profile"),
        val("rule", "deny observe view"),
        val("profile", "app"),
    ];
    let out = t.answer(Asked::Try, &props);
    has_all(
        &out,
        &["Not allowed", "“deny observe view” in the profile “app”"],
    );
    // What was changed but not applied counts here.
    t.0.change(|rules| rules.clear());
    has_all(&t.send("!press 0 do-test"), &["rules="]);
}

#[test]
fn closing_with_changes() {
    let mut t = Test::new();
    t.0.change(|rules| drop(rules.pop()));
    has_all(
        &t.send("!close 0 w"),
        &["+alert question", "danger=discard"],
    );
    t.send("!press 0 question button=cancel");
    assert!(t.0.is_open);
    let out = t.send("!close 0 w !press 0 question button=apply");
    has_all(&out, &["?change-rules"]);
    let out = t.answer(Asked::Change, &[val("revision", "5")]);
    has_all(&out, &["-app-window w"]);
    assert!(!t.0.is_open);
}

#[test]
fn after_a_crash() {
    let (out, take) = test_out();
    let mut t = Test(App::new(out), Box::new(take));
    t.0.open();
    t.send("+state draft rules=\"[[rule]]\\nprocess = 'panel'\\nrule = 'deny all'\\n\"");
    t.has_rules(REPORT);
    assert_eq!(t.rules(), ["deny all"]);
    assert!(t.0.draft.is_changed());
}

#[test]
fn what_people_should_know() {
    let mut t = Test::new();
    let report = REPORT.replacen(
        "revision = 4",
        "revision = 4\nlog-only = true\nis-safe = true",
        1,
    );
    t.0.ask_rules();
    let out = t.has_rules(&report);
    has_all(&out, &["Nothing is blocked", "Your rules are turned off"]);
    let out = t.choose(&Place::Program("panel".into()));
    has_all(&out, &["can’t deny it anything"]);
    t.0.ask_rules();
    let out = t.answer(Asked::Rules, &[val("error", "not-allowed")]);
    has_all(&out, &["The rules couldn’t be loaded", "terminal"]);
}
