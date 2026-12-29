//! What others get as answers

mod common;

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use byo::parser::parse;
use byo::{Command, Prop};
use byo_kit::out::{SharedOut, test_out};
use byo_kit::props::{get, has};
use byo_peers::Error;
use byo_search::answering::Answering;
use byo_search::indexer::Order;
use byo_search::private::Private;
use byo_search::results::Hit;
use byo_search::service::{Input, Outside, Service};
use byo_search::usage::Usage;
use common::{Folder, Indexed};

type Asked = Arc<Mutex<Vec<(String, bool)>>>;

struct Desk {
    folder: Folder,
    service: Service,
    inputs: Receiver<Input>,
    orders: Receiver<Order>,
    out: Box<dyn Fn() -> String>,
    heard: Vec<Command>,
    now: Instant,
    changes: u64,
    asked: Asked,
}

const SETTINGS: [(&str, &str); 5] = [
    ("content", "true"),
    ("excluded", ""),
    ("pause", "false"),
    ("sources-off", ""),
    ("devices", "false"),
];

impl Desk {
    fn new() -> Self {
        let folder = Folder::new();
        folder.write("Documents/walnut report.txt", "all about trees");
        folder.write("trees.md", "a walnut is one of them");
        let indexed = Indexed::new(&folder);
        let answering = Answering::new(
            indexed.live.clone(),
            Usage::in_memory().unwrap(),
            Private::open(&folder.index()).unwrap(),
            folder.home(),
        );
        answering.settle();
        let (sender, inputs) = channel();
        let (orders, for_indexer) = channel();
        let asked = Asked::default();
        let ask = {
            let asked = asked.clone();
            move |props: &[Prop],
                  question: &byo_search::peers::Question,
                  device: &str,
                  name: &str| {
                if has(props, "error") {
                    return Err(Error::Denied);
                }
                asked
                    .lock()
                    .unwrap()
                    .push((question.text.clone(), question.snippets));
                Ok(vec![Hit {
                    title: "far away".into(),
                    device: device.into(),
                    label: name.into(),
                    ..Hit::default()
                }])
            }
        };
        let outside = Outside {
            ask: Arc::new(ask),
            orders,
            home: folder.home(),
        };
        let (out, take): (SharedOut, _) = test_out();
        let service = Service::new(out, sender, Arc::new(answering), outside);
        let mut desk = Self {
            folder,
            service,
            inputs,
            orders: for_indexer,
            out: Box::new(take),
            heard: Vec::new(),
            now: Instant::now(),
            changes: 0,
            asked,
        };
        desk.listen();
        desk
    }

    fn started() -> Self {
        let mut desk = Self::new();
        for (key, value) in SETTINGS {
            desk.set(key, value);
        }
        desk
    }

    fn set(&mut self, key: &str, value: &str) {
        self.changes += 1;
        self.say(&format!(
            "!change {} search:{key} value=\"{value}\"",
            self.changes
        ));
    }

    fn say(&mut self, text: &str) {
        self.service
            .hear(Input::Commands(parse(text).unwrap()), self.now);
        self.listen();
    }

    fn listen(&mut self) {
        let text = (self.out)();
        for part in text.split("\x1b_B").skip(1) {
            let part = part.split("\x1b\\").next().unwrap();
            self.heard.extend(parse(part).unwrap());
        }
    }

    /// Time goes by, without anyone waiting for it.
    fn wait(&mut self, time: Duration) {
        self.now += time;
        self.service.tick(self.now);
        self.listen();
    }

    /// Let threads finish until `find` has something.
    fn until<T>(&mut self, mut find: impl FnMut(&Self) -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            self.listen();
            if let Some(found) = find(self) {
                return found;
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "nothing came: {:?}",
                self.heard
            );
            if let Ok(input) = self.inputs.recv_timeout(Duration::from_millis(20)) {
                self.service.hear(input, self.now);
            }
        }
    }

    fn answer(&self, kind: &str, seq: u64) -> Option<Vec<Prop>> {
        self.heard.iter().find_map(|c| match c {
            Command::Response {
                kind: k,
                seq: s,
                props,
                ..
            } if k.as_str() == kind && *s == seq => Some(props.clone()),
            _ => None,
        })
    }

    fn wait_for(&mut self, kind: &str, seq: u64) -> Vec<Prop> {
        self.until(|desk| desk.answer(kind, seq))
    }

    /// The last request of this kind: its number, whom it asks, and with what
    fn request(&self, wanted: &str) -> Option<(u64, String, Vec<Prop>)> {
        self.heard.iter().rev().find_map(|c| match c {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } if kind.as_str() == wanted => Some((*seq, targets[0].to_string(), props.clone())),
            _ => None,
        })
    }

    fn index(&self) -> BTreeMap<String, String> {
        let last = self.heard.iter().rev().find_map(|c| match c {
            Command::Upsert { kind, props, .. } if *kind == "search-index" => Some(props),
            _ => None,
        });
        let pairs = last.unwrap().iter().filter_map(|p| match p {
            Prop::Value { key, value } => Some((key.to_string(), value.to_string())),
            _ => None,
        });
        pairs.collect()
    }
}

fn hits(props: &[Prop]) -> Vec<Hit> {
    let lines = get(props, "results").unwrap().lines();
    lines.map(|l| serde_json::from_str(l).unwrap()).collect()
}

fn titles(props: &[Prop]) -> Vec<String> {
    hits(props).into_iter().map(|h| h.title).collect()
}

const MAIL: &str = r#"items='{"key":"1","kind":"mail","title":"Walnut order","people":"Ana","text":"two bags","uri":"mail:1"}' next=a"#;

#[test]
fn files_as_before() {
    let mut desk = Desk::started();
    desk.say("?search 4 search:files text=walnut limit=8 for=launcher");
    let props = desk.wait_for("search", 4);
    let home = desk.folder.home();
    let expected = [
        home.join("Documents/walnut report.txt"),
        home.join("trees.md"),
    ];
    let expected = expected.map(|p| p.display().to_string()).join("\n");
    assert_eq!(get(&props, "paths"), Some(expected.as_str()));
    let snippets: Vec<&str> = get(&props, "snippets").unwrap().split('\n').collect();
    assert_eq!(snippets.len(), 2);
    assert!(snippets[1].contains("one of them"));
    assert!(!has(&props, "uris"));
    // In a folder, and right now
    let documents = home.join("Documents");
    desk.folder.write("Documents/walnut new.txt", "");
    desk.say(&format!(
        "?search 5 search:files text=walnut in=\"{}\" fresh",
        documents.display()
    ));
    let props = desk.wait_for("search", 5);
    assert_eq!(get(&props, "paths").unwrap().lines().count(), 2);
    desk.say("?search 6 search:files text=\"\" ?dance 7 search:files !click 3 files");
    assert_eq!(get(&desk.wait_for("search", 6), "paths"), Some(""));
    assert_eq!(get(&desk.wait_for("dance", 7), "error"), Some("unhandled"));
}

#[test]
fn nobody_waits_in_vain() {
    let mut desk = Desk::started();
    for seq in 0..30 {
        desk.say(&format!(
            "?search {seq} search:everything text=wal for=launcher"
        ));
        desk.say(&format!(
            "?search {} search:files text=wal for=files",
            seq + 100
        ));
    }
    for seq in 0..30 {
        desk.wait_for("search", seq);
        desk.wait_for("search", seq + 100);
    }
    let last = desk.answer("search", 29).unwrap();
    assert_eq!(hits(&last).len(), 2);
}

#[test]
fn nothing_before_the_settings() {
    let mut desk = Desk::new();
    desk.say("+search-source mail:all version=1 label=Mail app-id=byo-mailbox");
    for (key, value) in &SETTINGS[..4] {
        desk.set(key, value);
    }
    desk.wait(Duration::from_secs(60));
    assert!(desk.request("changes").is_none());
    assert!(
        !desk
            .orders
            .try_iter()
            .any(|o| matches!(o, Order::Choice(_)))
    );
    desk.set("devices", "false");
    assert!(
        desk.orders
            .try_iter()
            .any(|o| matches!(o, Order::Choice(_)))
    );
    desk.wait(Duration::from_secs(6));
    let (_, target, props) = desk.request("changes").unwrap();
    assert_eq!(
        (target.as_str(), get(&props, "since")),
        ("mail:all", Some(""))
    );
}

#[test]
fn what_apps_have() {
    let mut desk = Desk::started();
    desk.say("+search-source mail:all version=1 label=Mail app-id=byo-mailbox");
    desk.wait(Duration::from_secs(6));
    let (seq, ..) = desk.request("changes").unwrap();
    desk.say(&format!(".changes {seq} {MAIL}"));
    let start = Instant::now();
    let mut number = 10;
    let mail = loop {
        assert!(start.elapsed() < Duration::from_secs(20));
        desk.say(&format!("?search {number} search:everything text=walnut"));
        let all = hits(&desk.wait_for("search", number));
        if let Some(mail) = all.into_iter().find(|h| h.kind == "mail") {
            break mail;
        }
        number += 1;
    };
    assert_eq!(
        (mail.title.as_str(), mail.app.as_str()),
        ("Walnut order", "byo-mailbox")
    );
    assert_eq!(
        (mail.uri.as_str(), mail.source.as_str()),
        ("mail:1", "mail:all")
    );
    // Whoever only asks for files gets nothing of it.
    desk.say("?search 3 search:files text=walnut");
    assert!(
        !get(&desk.wait_for("search", 3), "paths")
            .unwrap()
            .contains("order")
    );
    // It is gone as soon as nobody wants it.
    desk.set("sources-off", "mail:all");
    desk.say("?search 1000 search:everything text=walnut");
    assert!(
        hits(&desk.wait_for("search", 1000))
            .iter()
            .all(|h| h.kind != "mail")
    );
}

#[test]
fn live_ones_get_a_moment() {
    let mut desk = Desk::started();
    desk.say("+search-source settings:pages label=Settings live app-id=byo-preferences");
    desk.say("?search 1 search:everything text=walnut for=launcher");
    let (find, ..) = desk.request("find").unwrap();
    // Even if all else is there, it is waited for.
    while desk
        .inputs
        .recv_timeout(Duration::from_millis(500))
        .map(|i| desk.service.hear(i, desk.now))
        .is_ok()
    {}
    desk.listen();
    assert!(desk.answer("search", 1).is_none());
    desk.wait(Duration::from_millis(160));
    let props = desk.answer("search", 1).unwrap();
    let token = get(&props, "more").unwrap().to_owned();
    assert_eq!(titles(&props).len(), 2);
    // What comes later is told to whoever waits for it.
    desk.say(&format!("?more 1 search:everything token={token}"));
    assert!(desk.answer("more", 1).is_none());
    desk.say(&format!(
        r#".find {find} items='{{"key":"w","kind":"setting","title":"Walnut","uri":"settings:w"}}'"#
    ));
    let props = desk.answer("more", 1).unwrap();
    assert_eq!(titles(&props), ["Walnut"]);
    assert!(!has(&props, "more"));
    // One that never answers
    desk.say("?search 2 search:everything text=walnut");
    while desk
        .inputs
        .recv_timeout(Duration::from_millis(500))
        .map(|i| desk.service.hear(i, desk.now))
        .is_ok()
    {}
    desk.wait(Duration::from_millis(160));
    let token = get(&desk.wait_for("search", 2), "more").unwrap().to_owned();
    desk.say(&format!("?more 2 search:everything token={token}"));
    desk.wait(Duration::from_secs(1));
    assert_eq!(get(&desk.answer("more", 2).unwrap(), "results"), Some(""));
    desk.say("?more 3 search:everything token=77");
    assert_eq!(get(&desk.answer("more", 3).unwrap(), "results"), Some(""));
}

const LAPTOP: &str = "+linked-device devices:laptop name=Laptop own state=online way=relayed services=\"find files\"";

#[test]
fn other_devices() {
    let mut desk = Desk::started();
    desk.say(LAPTOP);
    desk.say("+linked-device devices:friend name=Friend state=online services=find");
    desk.say("?search 1 search:everything text=walnut for=a");
    desk.wait(Duration::from_millis(400));
    assert!(desk.request("pass").is_none(), "nobody has allowed it");
    desk.wait_for("search", 1);
    desk.set("devices", "true");
    // Not while someone types, and not for one letter
    desk.say("?search 2 search:everything text=w for=a");
    desk.wait(Duration::from_millis(400));
    desk.say("?search 3 search:everything text=waln for=a");
    desk.wait(Duration::from_millis(100));
    desk.say("?search 4 search:everything text=walnut for=a");
    assert!(desk.request("pass").is_none());
    desk.wait(Duration::from_millis(310));
    let (seq, target, props) = desk.request("pass").unwrap();
    assert_eq!(
        (target.as_str(), get(&props, "device")),
        ("devices:link", Some("laptop"))
    );
    let token = get(&desk.wait_for("search", 4), "more").unwrap().to_owned();
    desk.say(&format!("?more 1 search:everything token={token}"));
    desk.say(&format!(".pass {seq} socket=/x token=y"));
    let found = hits(&desk.wait_for("more", 1));
    assert_eq!(
        (found[0].device.as_str(), found[0].label.as_str()),
        ("laptop", "Laptop")
    );
    // It isn't in the same network, so no snippets.
    assert_eq!(*desk.asked.lock().unwrap(), [("walnut".to_owned(), false)]);
    // One that refuses isn't asked again soon.
    desk.say("?search 5 search:everything text=walnut for=a");
    desk.wait(Duration::from_millis(310));
    let (seq, ..) = desk.request("pass").unwrap();
    desk.say(&format!(".pass {seq} error=denied"));
    desk.wait_for("search", 5);
    desk.until(|d| {
        d.service
            .next(d.now)
            .is_none_or(|at| at > d.now + Duration::from_secs(3))
            .then_some(())
    });
    desk.say("?search 6 search:everything text=walnuts for=a");
    desk.wait(Duration::from_millis(310));
    assert_eq!(desk.request("pass").unwrap().0, seq);
}

#[test]
fn how_it_is_with_the_index() {
    use byo_search::db::Counts;
    use byo_search::indexer::Status;
    let mut desk = Desk::started();
    let status = Status {
        counts: Counts {
            files: 9,
            waiting: 4,
            failed: 1,
        },
        bytes: 77,
        ..Status::default()
    };
    desk.service.hear(Input::Status(status), desk.now);
    desk.listen();
    let index = desk.index();
    assert_eq!(
        (
            index["state"].as_str(),
            index["waiting"].as_str(),
            index["size"].as_str()
        ),
        ("indexing", "4", "77")
    );
    desk.orders.try_iter().count();
    desk.say(".pause search:index .rebuild search:index");
    let orders: Vec<Order> = desk.orders.try_iter().collect();
    assert!(matches!(orders[..], [Order::World(world), Order::Rebuild] if world.is_paused));
    desk.say("+battery hardware:battery level=12 state=discharging +power-profile hardware:power chosen=power-saver");
    let world = desk.orders.try_iter().last();
    assert!(
        matches!(world, Some(Order::World(w)) if w.is_on_battery && w.level == 12.0 && w.saves_power && w.is_paused)
    );
}
