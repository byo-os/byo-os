use std::cell::RefCell;
use std::rc::Rc;

use byo::parser::parse;
use byo_kit::out::test_out;
use byo_network_firewall::{Incoming, Zone};

use super::*;
use crate::proto::tests::rule;

#[derive(Default)]
struct Heard {
    jobs: Vec<String>,
    decided: Vec<(u32, Option<Rule>)>,
    wishes: Vec<(u64, Wish, String)>,
    is_deaf: bool,
}

struct Fake(Rc<RefCell<Heard>>);

impl Service for Fake {
    fn decide(&self, call: u32, rule: Option<&Rule>) {
        self.0.borrow_mut().decided.push((call, rule.cloned()));
    }

    fn wish(&self, id: u64, wish: Wish, rule: &Rule) -> bool {
        let mut heard = self.0.borrow_mut();
        heard.wishes.push((id, wish, rule.name.clone()));
        !heard.is_deaf
    }
}

struct Test {
    daemon: Daemon,
    heard: Rc<RefCell<Heard>>,
    take: Box<dyn Fn() -> String>,
    now: Instant,
}

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let heard = Rc::new(RefCell::new(Heard::default()));
        let jobs = {
            let heard = Rc::clone(&heard);
            move |job| {
                let text = match job {
                    Job::Look => "look".to_owned(),
                    Job::Change(seq, change) => format!("{seq} {change:?}"),
                };
                heard.borrow_mut().jobs.push(text);
            }
        };
        let service = Fake(Rc::clone(&heard));
        let mut daemon = Daemon::new(out, Box::new(jobs), Box::new(service));
        // On every system
        daemon.state.apps = Some(Apps::default());
        Self {
            daemon,
            heard,
            take: Box::new(take),
            now: Instant::now(),
        }
    }

    fn send(&mut self, text: &str) -> String {
        let commands = parse(text).unwrap();
        self.input(Input::Commands(commands))
    }

    fn input(&mut self, input: Input) -> String {
        self.daemon.input(input, self.now);
        self.daemon.draw(self.now);
        (self.take)()
    }

    fn news(&mut self, news: News) -> String {
        self.input(Input::Said(Said::News(news)))
    }

    fn connected(&mut self) {
        self.news(News::Here {
            rules: vec![rule("old", "deny", "/usr/bin/x")],
            default_action: "allow".into(),
        });
    }

    fn jobs(&self) -> Vec<String> {
        std::mem::take(&mut self.heard.borrow_mut().jobs)
    }
}

fn has_all(out: &str, parts: &[&str]) {
    for part in parts {
        assert!(out.contains(part), "{part}: {out}");
    }
}

fn curl() -> proto::Connection {
    proto::Connection {
        protocol: "tcp".into(),
        ip: "192.0.2.1".into(),
        host: "example.com".into(),
        port: 443,
        path: "/usr/bin/curl".into(),
        arguments: vec!["curl".into()],
    }
}

fn ufw() -> Incoming {
    Incoming {
        is_on: true,
        services: vec!["ssh".into(), "Nginx Full".into()],
        zone_names: vec!["public".into()],
        zones: vec![Zone {
            name: "public".into(),
            rules: vec![byo_network_firewall::Rule {
                what: "ssh".into(),
                label: "SSH".into(),
                allows: true,
            }],
            ..Zone::default()
        }],
        ..Incoming::default()
    }
}

#[test]
fn waiting_for_news() {
    let mut t = Test::new();
    let out = t.send("?status 1 network-firewall:main");
    has_all(&out, &[".status 1 revision=1", "content="]);
    // Nobody wanted to see that part.
    assert!(t.jobs().is_empty());
    let out = t.send("?status 2 network-firewall:main after=1 incoming");
    assert_eq!(out, "");
    assert_eq!(t.jobs(), ["look"]);
    let out = t.input(Input::Found(Found::Looked(ufw())));
    has_all(&out, &[".status 2 revision=2", "Nginx Full"]);
    // The same again is no news.
    t.send("?status 3 network-firewall:main after=2 incoming");
    assert_eq!(t.input(Input::Found(Found::Looked(ufw()))), "");
    // Someone looks, so it is read again.
    t.input(Input::Stale);
    assert_eq!(t.jobs(), ["look"]);
    // Whoever knows something else gets all of it.
    let out = t.send("?status 4 network-firewall:main after=99");
    has_all(&out, &[".status 4 revision=2"]);
    has_all(
        &t.send("?dance 5 network-firewall:main"),
        &["error=unhandled"],
    );
}

#[test]
fn changing_what_is_allowed() {
    let mut t = Test::new();
    t.input(Input::Found(Found::Looked(ufw())));
    let ask = "?change 1 network-firewall:main zone=public";
    assert_eq!(t.send(&format!("{ask} what=allow value=' 8080/TCP '")), "");
    assert_eq!(t.send(&format!("{ask} what=allow value='nginx full'")), "");
    assert_eq!(t.send(&format!("{ask} what=remove value=ssh")), "");
    let jobs = t.jobs();
    assert!(jobs[0].contains("what: \"8080/tcp\""), "{jobs:?}");
    assert!(jobs[1].contains("what: \"Nginx Full\""), "{jobs:?}");
    assert!(jobs[2].starts_with("1 Remove"), "{jobs:?}");
    for wrong in [
        "what=allow value='--force'",
        "what=remove value=http",
        "what=zone value=no",
        "what=rule value=no",
        "what=install value=bash",
        "what=x",
    ] {
        has_all(&t.send(&format!("{ask} {wrong}")), &[".change 1 error="]);
    }
    assert!(t.jobs().is_empty());
    let out = t.input(Input::Found(Found::Changed(1, Err("No".into()))));
    has_all(&out, &[".change 1 error=No"]);
}

#[test]
fn a_question() {
    let mut t = Test::new();
    t.connected();
    let out = t.news(News::Asks(5, Box::new(curl())));
    has_all(
        &out,
        &[
            "+view ask-1",
            "only-people",
            "Allow “curl” to connect to example.com?",
            "HTTPS (TCP port 443) · 192.0.2.1",
            "Allowed if you don’t answer",
            "disabled",
        ],
    );
    // Nobody has read it yet.
    t.send("!press 0 allow-1");
    assert!(t.heard.borrow().decided.is_empty());
    t.now += TIME_TO_READ;
    t.send("!change 0 only-1 checked=false");
    t.send("!change 0 lasts-1 value=restart");
    let out = t.send("!press 1 allow-1");
    has_all(&out, &["-view ask-1", "!ack press 1 handled=true"]);
    {
        let heard = t.heard.borrow();
        let (5, Some(rule)) = &heard.decided[0] else {
            panic!("{:?}", heard.decided);
        };
        assert_eq!((&*rule.action, &*rule.duration), ("allow", "until restart"));
        assert_eq!(
            in_words(&rule.operator),
            ("/usr/bin/curl".into(), String::new())
        );
    }
    // It is in the list now.
    let rules = &t.daemon.state.apps.as_ref().unwrap().rules;
    assert_eq!(rules.len(), 2);
    assert!(rules[1].is_temporary && rules[1].allows);
}

#[test]
fn questions_after_each_other() {
    let mut t = Test::new();
    t.connected();
    t.news(News::Asks(5, Box::new(curl())));
    let out = t.news(News::Asks(7, Box::new(curl())));
    has_all(&out, &["1 more request"]);
    // The service has given up on the first one. A click on that doesn't mean the second one.
    let out = t.news(News::Withdrawn(5));
    has_all(&out, &["-view ask-1", "+view ask-2"]);
    t.now += TIME_TO_READ;
    t.send("!press 0 deny-1");
    assert!(t.heard.borrow().decided.is_empty());
    has_all(&t.news(News::Gone), &["-view ask-2"]);
    assert!(t.daemon.rules.is_empty());
}

#[test]
fn rules_of_apps() {
    let mut t = Test::new();
    t.connected();
    let ask = "?change 1 network-firewall:main";
    let out = t.send(&format!("{ask} what=rule value=old on=false"));
    assert_eq!(out, "");
    assert_eq!(
        t.heard.borrow().wishes,
        [(1, Wish::TurnOff, "old".to_owned())]
    );
    assert!(t.daemon.rules[0].is_on);
    has_all(&t.news(News::Done(1, Ok(()))), &[".change 1"]);
    assert!(!t.daemon.rules[0].is_on);
    // It says why not.
    t.send(&format!("{ask} what=delete-rule value=old"));
    let out = t.news(News::Done(2, Err("read-only".into())));
    has_all(&out, &["error=read-only"]);
    assert_eq!(t.daemon.rules.len(), 1);
    t.send(&format!("{ask} what=delete-rule value=old"));
    t.news(News::Done(3, Ok(())));
    assert!(t.daemon.rules.is_empty());
    // Those who still wait are told if it ends.
    t.connected();
    t.send(&format!("{ask} what=delete-rule value=old"));
    has_all(
        &t.news(News::Gone),
        &["error=\"OpenSnitch isn’t running.\""],
    );
}

#[test]
fn what_has_happened() {
    let mut t = Test::new();
    t.connected();
    let event = proto::Event {
        connection: curl(),
        rule: Some(rule("a", "allow", "/usr/bin/curl")),
        nanoseconds: 1_800_000_000_000_000_000,
    };
    let mut other = event.clone();
    other.connection.port = 80;
    other.rule = None;
    t.news(News::Happened(vec![event.clone(), other, event]));
    let connections = t.daemon.state.apps.as_ref().unwrap().connections.clone();
    let all: Vec<_> = connections
        .iter()
        .map(|c| (c.port, c.count, &*c.rule))
        .collect();
    assert_eq!(all, [(443, 2, "a"), (80, 1, "")]);
    assert_eq!(connections[0].at, 1_800_000_000);
    assert!(connections[1].is_allowed);
    let number = connections[1].number;
    t.send(&format!(
        "?change 1 network-firewall:main what=decide value={number}"
    ));
    let heard = t.heard.borrow();
    let (_, Wish::Change, name) = &heard.wishes[0] else {
        panic!("{:?}", heard.wishes);
    };
    assert!(
        name.starts_with("byo-rule-usr-bin-curl-example-com"),
        "{name}"
    );
}

#[test]
fn only_so_many_are_kept() {
    let mut t = Test::new();
    t.connected();
    let events = (0..400).map(|port| proto::Event {
        connection: proto::Connection { port, ..curl() },
        ..proto::Event::default()
    });
    t.news(News::Happened(events.collect()));
    let kept = &t.daemon.state.apps.as_ref().unwrap().connections;
    assert_eq!((kept.len(), kept[0].port), (MOST, 399));
    assert_eq!(t.daemon.connections.len(), MOST);
}
