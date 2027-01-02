use crate::data::{Group, Item, Program};
use crate::holders;
use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
}

fn shipped() -> Box<Catalog> {
    let mit = texts::standard("MIT").unwrap();
    let item = |name: &str, license: &str, group: Group, text: usize| Item {
        name: name.into(),
        version: "1.0".into(),
        license: license.into(),
        group,
        homepage: format!("https://example.org/{name}"),
        texts: vec![("Text".into(), text)],
        ..Item::default()
    };
    let mut two = item("two", "MIT OR Apache-2.0", Group::Code, 0);
    two.texts.push(("Another".into(), 1));
    let all = Shipped {
        items: vec![
            item("one", "MIT", Group::Code, 0),
            two,
            item("font", "OFL-1.1", Group::Art, 2),
        ],
        programs: vec![
            Program {
                name: "byo-viewer".into(),
                label: "Viewer".into(),
                app_id: "org.byo.Viewer".into(),
                version: "0.3.0".into(),
                items: vec![0],
            },
            Program {
                name: "byo-compositor".into(),
                label: "Compositor".into(),
                items: vec![0, 1, 2],
                ..Program::default()
            },
        ],
        texts: vec![
            format!("Copyright 2020 Ana Lima\n\n{mit}"),
            "Copyright 2021 Bo Ek\n\nAnother text.\n".into(),
            "Copyright 2022 Ana Lima\n\nFor fonts.\n".into(),
        ],
        ..Shipped::default()
    };
    let mut catalog = Catalog::default();
    catalog.add_shipped(all, |_| None);
    Box::new(catalog)
}

fn installed() -> Vec<Package> {
    let mut bash = Package::new(Source::Debian, "bash");
    bash.version = "5.2".into();
    bash.set_license("GPL-3.0-or-later", false);
    bash.set_holders(vec!["Free Software Foundation, Inc.".into()]);
    bash.add_usual_texts();
    vec![bash, Package::new(Source::Debian, "strange")]
}

impl Test {
    /// Nothing of the computer that this runs on is read.
    fn new() -> Self {
        let (out, take) = test_out();
        let (sender, _) = mpsc::channel();
        let mut app = App::new(out, sender);
        app.own = Own::Reading;
        app.is_looking = true;
        Self {
            app,
            take: Box::new(take),
        }
    }

    fn with_all() -> Self {
        let mut t = Self::new();
        t.app.open("");
        t.message(Message::Shipped(Some(shipped())));
        t.message(Message::Installed(installed()));
        t.message(Message::Looked);
        t.send("!resize 0 body width=1120 height=700");
        t.send("!range 0 rows first=0 last=60 !range 0 list first=0 last=40");
        t
    }

    fn message(&mut self, message: Message) -> String {
        assert!(self.app.message(message));
        (self.take)()
    }

    fn send(&mut self, text: &str) -> String {
        self.message(Message::Commands(parse(text).unwrap()))
    }

    fn shown(&self) -> Vec<&str> {
        let shown = self.app.shown.iter();
        let shown = shown.filter_map(|at| self.app.catalog.get(*at));
        shown.map(|p| p.name.as_str()).collect()
    }

    /// Choose something at the side by what it says.
    #[track_caller]
    fn row(&mut self, label: &str) -> String {
        let at = self.app.rows.iter().position(|r| r.label == label);
        let at = at.expect(label);
        self.send(&format!("!select 0 rows selected=\"0 {at}\" current={at}"))
    }

    #[track_caller]
    fn select(&mut self, name: &str) -> String {
        let at = self.shown().iter().position(|n| *n == name).expect(name);
        self.send(&format!("!select 0 list selected={at} current={at}"))
    }
}

#[track_caller]
fn has_all(out: &str, parts: &[&str]) {
    for part in parts {
        assert!(out.contains(part), "{part} isn't in {out}");
    }
}

#[test]
fn everything_is_there() {
    let mut t = Test::with_all();
    assert_eq!(t.shown(), ["bash", "font", "one", "strange", "two"]);
    let out = t.select("two");
    has_all(
        &out,
        &[
            "+text-field text-1",
            "+segmented which",
            "MIT OR Apache-2.0",
            "2 packages use this text.",
            "Used in Compositor",
            "label=\"Ana Lima\"",
        ],
    );
    let out = t.send("!change 0 which value=1");
    has_all(
        &out,
        &["+text-field text-2", "-text-field text-1", "Another text."],
    );
    let out = t.select("strange");
    has_all(
        &out,
        &[
            "License unknown",
            "This package doesn’t include a license text.",
        ],
    );
}

#[test]
fn filters_and_chips() {
    let mut t = Test::with_all();
    let out = t.row("Permissive");
    assert_eq!(t.shown(), ["one", "two"]);
    has_all(
        &out,
        &[
            "+button chip-license label=\"Permissive  ×\"",
            "label=Apache-2.0",
        ],
    );
    t.row("Apache-2.0");
    assert_eq!(t.shown(), ["two"]);
    let out = t.row("BYO/OS");
    has_all(
        &out,
        &[
            "+button chip-place",
            "+button chip-license",
            "+button do-clear",
        ],
    );
    let out = t.send("!press 0 chip-license");
    assert_eq!(t.shown(), ["font", "one", "two"]);
    has_all(&out, &["-button chip-license"]);
    t.row("Bo Ek");
    assert_eq!(t.shown(), ["two"]);
    t.row("Bo Ek");
    assert_eq!(t.shown().len(), 3, "it is let go");
    t.row("Ana Lima");
    let out = t.send("!press 1 do-clear");
    assert_eq!(t.shown().len(), 5);
    has_all(&out, &["-view chips"]);
    t.send("!input 0 find-0 value=lima");
    assert_eq!(t.shown(), ["font", "one", "two"]);
    let out = t.send("!keydown 0 body key=Escape");
    assert_eq!(t.shown().len(), 5);
    has_all(&out, &["+text-field find-1"]);
}

#[test]
fn titles_cant_be_chosen() {
    let mut t = Test::with_all();
    let before = t.app.filter.clone();
    // The list hears again what is selected.
    let out = t.row("Licenses");
    has_all(&out, &["selected=\"0 \""]);
    let out = t.row("Licenses");
    has_all(&out, &["selected=0"]);
    assert_eq!(t.app.filter, before);
}

#[test]
fn the_overview_filters_as_well() {
    let mut t = Test::with_all();
    let out = t.send("!keydown 0 body key=i mod-meta");
    assert!(
        out.is_empty() || !out.contains("+view overview"),
        "it is there already"
    );
    t.select("one");
    let out = t.send("!keydown 1 body key=i mod-meta");
    has_all(
        &out,
        &[
            "+share-bar over-bar",
            "permissive=2 blue",
            "+view kind-copyleft",
        ],
    );
    let out = t.send("!change 0 over-bar value=permissive");
    assert_eq!(t.shown(), ["one", "two"]);
    // The others are still there, to choose them instead.
    has_all(&out, &["copyleft=", "value=permissive"]);
    t.send("!pointerdown 1 kind-copyleft");
    assert_eq!(t.shown(), ["bash"]);
    t.send("!pointerdown 2 kind-copyleft");
    assert_eq!(t.shown().len(), 5);
    // The first has the most.
    t.send("!pointerdown 3 top-0");
    assert_eq!(t.app.filter.holder, Some(holders::key("Ana Lima")));
    assert_eq!(t.shown(), ["font", "one", "two"]);
}

#[test]
fn what_is_shown_goes_if_it_doesnt_fit() {
    let mut t = Test::with_all();
    t.select("bash");
    t.row("BYO/OS");
    assert!(t.app.chosen.is_none() && t.app.body.is_none());
    t.select("one");
    t.message(Message::Installed(vec![Package::new(
        Source::Debian,
        "aaa",
    )]));
    assert_eq!(t.app.package().map(|p| p.name.as_str()), Some("one"));
}

#[test]
fn texts_cant_be_changed_but_copied() {
    let mut t = Test::with_all();
    has_all(&t.select("one"), &["read-only"]);
    has_all(
        &t.send("!keydown 0 body key=c mod-meta seat=c:s"),
        &[".copy text-1 seat=c:s"],
    );
    let out = t.send("!pointerdown 0 text-area button=2 client-x=5 client-y=6 seat=c:s");
    has_all(&out, &["+popup popup x=5 y=6", "+menu-item pop-copy-text"]);
    let out = t.send("!activate 0 pop-copy-text seat=c:s");
    has_all(&out, &["+clipboard copied-1 seat=c:s"]);
    let out = t.send("?paste 0 copied-1 type=text/plain");
    // As it was in the file, with its line breaks
    has_all(
        &out,
        &[
            ".paste 0",
            "Permission is hereby granted, free of charge, to any person obtaining a copy\\n",
        ],
    );
    let out = t.send("+clipboard other:c seat=c:s types=text/plain");
    has_all(&out, &["-clipboard copied-1"]);
}

#[test]
fn links_are_opened_by_others() {
    let mut t = Test::with_all();
    t.send("+opener apps:opener");
    t.select("one");
    let out = t.send("!press 0 tb-website");
    has_all(&out, &["?open 1 apps:opener url=https://example.org/one"]);
    let mut odd = Package::new(Source::Debian, "odd");
    odd.homepage = "file:///etc/passwd".into();
    t.message(Message::Installed(vec![odd]));
    t.select("odd");
    assert!(!t.send("!press 1 tb-website").contains("?open"));
}

#[test]
fn a_window_about_an_app() {
    let mut t = Test::new();
    assert!(t.app.open_url("about:org.byo.Viewer", ""));
    let out = (t.take)();
    has_all(
        &out,
        &[
            "+app-window about",
            "content=Viewer",
            "+button about-credits",
        ],
    );
    assert!(
        !out.contains("+app-window w ") && !out.contains("Version"),
        "{out}"
    );
    let out = t.send(
        "+application apps:byo-viewer name=\"The Viewer\" comment=\"Look at pictures\" app-id=org.byo.Viewer",
    );
    has_all(&out, &["app:byo-viewer", "The Viewer", "Look at pictures"]);
    let out = t.message(Message::Shipped(Some(shipped())));
    has_all(&out, &["Version 0.3.0"]);
    // Nobody has decided about that.
    assert!(!out.contains("opyright"), "{out}");
    has_all(&t.send("+opener apps:opener"), &["+hyperlink about-source"]);
    let out = t.send("!press 3 about-source");
    has_all(&out, &["apps:opener url=https://github.com/byo-os/byo-os"]);

    let out = t.send("!press 0 about-credits");
    has_all(&out, &["+app-window w "]);
    assert_eq!(t.shown(), ["one"]);
    t.send("!close 0 about");
    assert!(t.app.about.is_none());
    let commands = parse("!close 1 w").unwrap();
    assert!(
        !t.app.message(Message::Commands(commands)),
        "nothing is open any more"
    );
}

#[test]
fn credits_wait_for_the_list() {
    let mut t = Test::new();
    t.send("!open 0 main url=about:org.byo.Viewer");
    t.send("!press 0 about-credits");
    assert!(t.app.is_open && t.app.waiting.is_some());
    t.message(Message::Shipped(Some(shipped())));
    assert_eq!(t.shown(), ["one"]);
}

#[test]
fn addresses() {
    assert_eq!(about("about:org.byo.Viewer"), Some("org.byo.Viewer"));
    for other in ["about:blank", "about:", "org.byo.Viewer", "about:a.b c", ""] {
        assert_eq!(about(other), None, "{other}");
    }
    assert_eq!(words("org.byo.TaskManager"), "Task Manager");
}

#[test]
fn there_may_be_no_list() {
    let mut t = Test::new();
    t.app.open("");
    let out = t.message(Message::Shipped(None));
    has_all(&out, &["The list of BYO/OS components is missing."]);
    let out = t.message(Message::Made(Err("cargo has failed".into())));
    has_all(&out, &["-task making", "cargo has failed"]);
}

#[test]
fn there_is_space_for_some_of_it() {
    let mut t = Test::with_all();
    let seen = |t: &Test| [Pane::Side, Pane::List, Pane::Details].map(|pane| t.app.is_seen(pane));
    assert_eq!(seen(&t), [true; 3]);
    t.send("!resize 1 body width=800 height=500");
    assert_eq!(seen(&t), [true, true, false]);
    t.select("one");
    assert_eq!(seen(&t), [true, false, true]);
    let out = t.send("!resize 2 body width=400 height=500");
    has_all(&out, &["+button do-results"]);
    assert_eq!(seen(&t), [false, false, true]);
    t.send("!press 0 tb-back");
    assert_eq!(seen(&t), [false, true, false]);
    t.send("!press 1 tb-back");
    assert_eq!(seen(&t), [true, false, false]);
    t.row("BYO/OS");
    assert_eq!(seen(&t), [true, false, false], "one can choose more");
    t.send("!press 2 do-results");
    assert_eq!(seen(&t), [false, true, false]);
    t.send("!press 3 tb-overview");
    assert_eq!(seen(&t), [false, false, true]);
}
