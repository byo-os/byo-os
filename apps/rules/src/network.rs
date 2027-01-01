//! The part about the network: what others may connect to, and what programs connect to. `byo-network-firewall` knows and changes
//! that. This only shows it.

use byo::Prop;
use byo_kit::alert::{Alert, Answer};
use byo_kit::component::Installer;
use byo_kit::find::{rank, simplify};
use byo_kit::out::{flag, val};
use byo_kit::props::{get, has, number};
use byo_kit::{tr, tr_later, tr_now};
use byo_network_firewall::{
    AppRule, Apps, Connection, FIREWALLD, Incoming, Kind, OPENSNITCH, State, is_port,
};

use super::{APP, App, Asked, Place};
use crate::fields::{self, Input};

/// Who knows all of it
const SERVICE: &str = "network-firewall:main";

/// The title of the sheet for that
pub const ALLOW: &str = tr_later!("Allow Service or Port");

/// How many names are suggested at once
const MOST: usize = 5;

/// The port that people connect to a computer with that they aren't in front of
const SSH: [&str; 3] = ["ssh", "22/tcp", "22"];

/// Something that is typed, to allow it
pub struct Add {
    pub zone: String,
    pub input: Input,
    pub mistake: Option<String>,
}

pub struct Network {
    pub state: State,
    /// Which state this is. There is none before the first answer.
    revision: Option<u64>,
    /// The request that waits for the next one
    poll: u64,
    /// The rules that IDs have numbers of, by their zone and name. They stay the same while the list changes.
    keys: Vec<(String, String)>,
    pub add: Option<Add>,
    pub range: (usize, usize),
    /// The number of a connection
    pub selected: Option<u64>,
    /// What a question is about: the props of the change
    question: Vec<Prop>,
    /// Something that couldn't be done, and why
    pub trouble: Option<String>,
    pub firewalld: Installer,
    pub opensnitch: Installer,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            state: State::default(),
            revision: None,
            poll: 0,
            keys: Vec::new(),
            add: None,
            range: (0, 0),
            selected: None,
            question: Vec::new(),
            trouble: None,
            firewalld: Installer::new(&FIREWALLD, APP),
            opensnitch: Installer::new(&OPENSNITCH, APP),
        }
    }
}

impl Network {
    /// Whether anything is known
    pub fn is_there(&self) -> bool {
        self.revision.is_some()
    }

    pub fn incoming(&self) -> Option<&Incoming> {
        self.state.incoming.as_ref()
    }

    pub fn apps(&self) -> Option<&Apps> {
        self.state.apps.as_ref()
    }

    /// The number that stands for a rule in IDs
    pub fn key(&self, zone: &str, what: &str) -> usize {
        let mut keys = self.keys.iter();
        let found = keys.position(|(z, w)| z == zone && w == what);
        found.unwrap_or(usize::MAX)
    }

    /// Have a number for everything that can be changed.
    fn learn(&mut self) {
        let zones = self.state.incoming.iter().flat_map(|i| &i.zones);
        let zones = zones.flat_map(|z| z.rules.iter().map(move |r| (&z.name, &r.what)));
        let none = String::new();
        let apps = self.state.apps.iter().flat_map(|a| &a.rules);
        let all = zones.chain(apps.map(|r| (&none, &r.name)));
        for (zone, what) in all {
            if !self.keys.iter().any(|(z, w)| z == zone && w == what) {
                self.keys.push((zone.clone(), what.clone()));
            }
        }
    }

    /// The connections with all words of `query` in them
    pub fn connections(&self, query: &str) -> Vec<&Connection> {
        let query = simplify(query);
        let finds = |c: &&Connection| {
            let all = simplify(&format!("{} {} {} {}", c.program, c.to, c.port, c.protocol));
            query.split_whitespace().all(|w| all.contains(w))
        };
        let all = self.apps().into_iter().flat_map(|a| &a.connections);
        all.filter(finds).collect()
    }

    pub fn app_rules(&self, query: &str) -> Vec<&AppRule> {
        let query = simplify(query);
        let finds = |r: &&AppRule| {
            let all = simplify(&format!("{} {} {}", r.program, r.more, r.name));
            query.split_whitespace().all(|w| all.contains(w))
        };
        let all = self.apps().into_iter().flat_map(|a| &a.rules);
        all.filter(finds).collect()
    }

    pub fn connection(&self) -> Option<&Connection> {
        let mut all = self.apps()?.connections.iter();
        all.find(|c| Some(c.number) == self.selected)
    }

    /// Services that could be meant with what was typed
    pub fn suggestions(&self) -> Vec<&str> {
        let (Some(add), Some(incoming)) = (&self.add, self.incoming()) else {
            return Vec::new();
        };
        let typed = add.input.text.trim();
        let services = incoming.services.iter().map(String::as_str);
        if typed.is_empty() || is_port(typed) || incoming.services.iter().any(|s| s == typed) {
            return Vec::new();
        }
        let mut found: Vec<(u32, &str)> = services
            .filter_map(|s| Some((rank(&[s], typed)?, s)))
            .collect();
        found.sort_by_key(|f| std::cmp::Reverse(f.0));
        found.truncate(MOST);
        found.into_iter().map(|(_, name)| name).collect()
    }
}

impl App {
    /// Whether someone may have to enter a password now
    pub fn is_changing(&self) -> bool {
        self.is_asking(Asked::NetworkChange)
    }

    fn ask_network(&mut self, kind: &str, props: &[Prop], asked: Asked) -> u64 {
        self.next += 1;
        let seq = self.next;
        self.asked.insert(seq, asked);
        self.out.batch(|em| em.request(kind, seq, SERVICE, props));
        seq
    }

    /// Hear of the next state. What others may connect to can need a password, so it is only read if someone looks at it.
    pub fn watch_network(&mut self, again: bool) {
        if self.objects.get(&SERVICE.to_owned()).is_none() {
            return;
        }
        let mut props = Vec::new();
        props.extend(self.network.revision.map(|r| val("after", r.to_string())));
        props.extend((self.place == Place::Incoming).then(|| flag("incoming")));
        props.extend(again.then(|| flag("again")));
        self.network.poll = self.ask_network("status", &props, Asked::Network);
    }

    /// The service has begun, or is gone.
    pub fn network_changed(&mut self) {
        let is_there = self.objects.get(&SERVICE.to_owned()).is_some();
        if is_there == (self.network.poll != 0) {
            return;
        }
        self.network.poll = 0;
        self.network.revision = None;
        self.network.state = State::default();
        self.watch_network(false);
    }

    pub fn network_answer(&mut self, seq: u64, asked: Asked, props: &[Prop]) {
        let error = get(props, "error");
        if asked == Asked::NetworkChange {
            let words = |error| match error {
                "unhandled" => tr!("The network firewall service isn’t running."),
                "not-allowed" => {
                    tr!("Open Firewall from the launcher or the dock, then try again.")
                }
                other => other,
            };
            self.network.trouble = error.map(|e| words(e).to_owned());
            return;
        }
        let content = get(props, "content").unwrap_or_default();
        match (error, serde_json::from_str::<State>(content)) {
            (None, Ok(state)) => {
                self.network.revision = number(props, "revision").map(|r| r as u64);
                self.network.state = state;
                self.network.learn();
            }
            // It is asked again once the service is back.
            (Some(_), _) => return,
            (None, Err(e)) => {
                tracing::error!("the state of the network makes no sense: {e}");
                return;
            }
        }
        if self.network.poll == seq {
            self.watch_network(false);
        }
    }

    fn change_network(&mut self, props: &[Prop]) {
        self.network.trouble = None;
        self.ask_network("change", props, Asked::NetworkChange);
        self.draw();
    }

    fn change_what(&mut self, what: &str, value: &str) {
        self.change_network(&[val("what", what), val("value", value)]);
    }

    // Allowing something

    pub fn can_add(&self) -> bool {
        let can = |i: &Incoming| {
            i.trouble.is_empty() && (i.kind == Kind::Ufw || (i.kind == Kind::Firewalld && i.is_on))
        };
        self.network.incoming().is_some_and(can) && !self.is_changing()
    }

    pub fn show_add(&mut self, zone: Option<usize>) {
        let incoming = self.network.incoming().filter(|_| self.can_add());
        let zones = incoming.map(|i| &i.zones);
        let Some(zone) = zones.and_then(|z| z.get(zone.unwrap_or(0))) else {
            return;
        };
        let zone = zone.name.clone();
        self.close_sheet();
        self.next += 1;
        let input = Input::new(self.next);
        let focus = input.id("net", "what");
        self.network.add = Some(Add {
            zone,
            input,
            mistake: None,
        });
        self.page(|page| fields::window(tr_now!(ALLOW), page));
        self.draw();
        self.page(|page| page.focus(&focus, ""));
    }

    pub fn accept_add(&mut self) {
        let services = self.network.incoming().map(|i| i.services.clone());
        let Some(add) = &mut self.network.add else {
            return;
        };
        let typed = add.input.text.trim().to_owned();
        let small = typed.to_lowercase();
        let is_service = services.iter().flatten().any(|s| s.to_lowercase() == small);
        if !is_port(&small) && !is_service {
            add.mistake =
                Some(tr!("Enter the name of a service, or a port such as 8080/tcp.").into());
            return self.draw();
        }
        let props = [
            val("what", "allow"),
            val("zone", add.zone.as_str()),
            val("value", typed),
        ];
        self.close_sheet();
        self.change_network(&props);
    }

    // What someone does

    /// Take a rule away. Those who aren't in front of the computer could lock themselves out.
    fn remove_rule(&mut self, zone: &str, what: &str) {
        let props = vec![val("what", "remove"), val("zone", zone), val("value", what)];
        let words = what.to_lowercase();
        let mut words = words.split_whitespace();
        if !words.any(|w| SSH.contains(&w) || w == "openssh") {
            return self.change_network(&props);
        }
        self.network.question = props;
        let alert = Alert::new(tr!("Remove the rule for SSH?"))
            .text(tr!(
                "You may no longer be able to connect to this computer from another one."
            ))
            .danger("remove", tr!("Remove"))
            .cancel()
            .parent("w");
        self.page(|page| alert.put("net-question", page));
    }

    fn delete_app_rule(&mut self, name: &str) {
        let mut rules = self.network.app_rules("").into_iter();
        let Some(rule) = rules.find(|r| r.name == name) else {
            return;
        };
        let title = match rule.program.as_str() {
            "" => tr!("Delete “{name}”?", name = rule.name),
            path => {
                let program = byo_network_firewall::file_name(path);
                tr!("Delete the rule for “{program}”?", program)
            }
        };
        let alert = Alert::new(&title)
            .text(tr!("You’re asked again the next time it matters."))
            .danger("remove", tr!("Delete"))
            .cancel()
            .parent("w");
        self.network.question = vec![val("what", "delete-rule"), val("value", name)];
        self.page(|page| alert.put("net-question", page));
    }

    /// Returns whether it was handled, or nothing if it isn't about the network.
    pub fn network_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Option<bool> {
        if self.place.is_network() && kind == "press" && self.page_act(id) {
            return Some(true);
        }
        let name = id.strip_prefix("net-")?;
        let value = get(props, "value").unwrap_or_default();
        let is_on = get(props, "checked") == Some("true");
        // While someone enters a password, nothing else can be changed.
        let is_free = !self.is_changing();
        let (start, at) = name.rsplit_once('-').unwrap_or((name, ""));
        let key = at.parse::<usize>().ok();
        let rule = key.and_then(|k| self.network.keys.get(k)).cloned();
        match (start, kind, rule) {
            ("question", "press", _) => {
                self.page(|page| page.remove("alert", "net-question"));
                let change = std::mem::take(&mut self.network.question);
                if Answer::of(props).button == "remove" && is_free {
                    self.change_network(&change);
                }
            }
            ("list", "range", _) => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                self.network.range = (at("first"), at("last") + 1);
                self.draw();
            }
            ("list", "select", _) => {
                let at = get(props, "selected").and_then(|s| s.parse::<usize>().ok());
                let shown = self.network.connections(&self.query);
                let selected = at.and_then(|i| shown.get(i)).map(|c| c.number);
                self.network.selected = selected;
                self.draw();
            }
            // One that was there before
            ("list", ..) => {}
            ("show", "press", _) if at == "rules" => {
                self.go(Place::AppRules);
                self.refresh();
            }
            ("what", "input" | "change", _) => {
                if let Some(add) = &mut self.network.add
                    && add.input.typed(at, value)
                {
                    add.mistake = None;
                    self.draw();
                    if has(props, "entered") {
                        self.accept_add();
                    }
                }
            }
            ("pick", "press", _) => {
                let picked = key.and_then(|k| self.network.suggestions().get(k).copied());
                let picked = picked.map(str::to_owned);
                if let (Some(name), Some(add)) = (picked, &mut self.network.add) {
                    add.input.set(&name, &mut self.next);
                    let focus = add.input.id("net", "what");
                    self.draw();
                    self.page(|page| page.focus(&focus, ""));
                }
            }
            (_, "press" | "change", _) if !is_free => {}
            ("power", "change", _) => {
                self.change_what("power", if is_on { "on" } else { "off" });
            }
            ("zone", "change", _) => self.change_what("zone", value),
            ("unlock" | "settings", "press", _) => self.change_what(start, ""),
            ("start", "press", _) if at == "apps" => self.change_what("start-apps", ""),
            ("again", "press", _) => self.watch_network(true),
            ("decide", "press", _) => {
                if let Some(number) = self.network.selected {
                    self.change_what("decide", &number.to_string());
                }
            }
            ("add", "press", _) => self.show_add(key),
            ("remove", "press", Some((zone, what))) => self.remove_rule(&zone, &what),
            ("delete", "press", Some((_, name))) => self.delete_app_rule(&name),
            ("rule", "change", Some((_, name))) => self.change_network(&[
                val("what", "rule"),
                val("value", name),
                val("on", is_on.to_string()),
            ]),
            _ => return Some(false),
        }
        Some(true)
    }

    /// The buttons that have the same names in both parts of the app. Components are installed by the service, as this app is in
    /// a sandbox.
    fn page_act(&mut self, id: &str) -> bool {
        let (installer, name) = match self.place {
            Place::Incoming => (&mut self.network.firewalld, FIREWALLD.name),
            _ => (&mut self.network.opensnitch, OPENSNITCH.name),
        };
        match id {
            "do-dismiss" => {
                self.network.trouble = None;
                self.draw();
            }
            "do-get-component" => self.change_what("install", name),
            "do-component-info" => {
                installer.act("component-info", &self.out);
                self.draw();
            }
            "do-show-components" => drop(installer.act("show-components", &self.out)),
            "do-again" => {
                installer.look_again();
                self.watch_network(true);
                self.draw();
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// What a computer with firewalld and OpenSnitch could say
    pub const STATE: &str = r#"{
        "incoming": {
            "kind": "Firewalld",
            "is_on": true,
            "default_zone": "public",
            "zone_names": ["home", "public"],
            "services": ["http", "https", "ssh"],
            "zones": [
                {"name": "public", "interfaces": ["wlan0"], "rules": [
                    {"what": "ssh", "label": "SSH", "allows": true},
                    {"what": "8080/tcp", "label": "8080/tcp", "allows": true}
                ]},
                {"name": "home", "interfaces": ["eth0"], "rules": []}
            ]
        },
        "apps": {
            "status": "Connected",
            "allows_unanswered": true,
            "rules": [
                {"name": "a", "allows": false, "is_on": true, "is_temporary": false,
                 "program": "/usr/bin/curl", "more": "to example.com"}
            ],
            "connections": [
                {"number": 7, "program": "/usr/bin/curl", "to": "example.com", "port": 443, "protocol": "tcp",
                 "is_allowed": false, "rule": "a", "count": 3, "at": 1800000000},
                {"number": 6, "program": "/usr/bin/ping", "to": "192.0.2.1", "port": 0, "protocol": "icmp",
                 "is_allowed": true, "rule": "", "count": 1, "at": 1800000000}
            ]
        },
        "installs": null,
        "trouble": ""
    }"#;

    fn network() -> Network {
        let mut network = Network {
            state: serde_json::from_str(STATE).unwrap(),
            ..Network::default()
        };
        network.learn();
        network
    }

    #[test]
    fn rules_keep_their_numbers() {
        let mut network = network();
        assert_eq!(network.key("public", "8080/tcp"), 1);
        assert_eq!(network.key("", "a"), 2);
        let zones = &mut network.state.incoming.as_mut().unwrap().zones;
        zones[0].rules.remove(0);
        network.learn();
        assert_eq!(network.key("public", "8080/tcp"), 1);
        assert_eq!(network.key("public", "x"), usize::MAX);
    }

    #[test]
    fn searching() {
        let network = network();
        assert_eq!(network.connections("").len(), 2);
        assert_eq!(network.connections("CURL 443")[0].number, 7);
        assert_eq!(network.app_rules("example").len(), 1);
        assert!(network.app_rules("firefox").is_empty());
    }

    #[test]
    fn suggesting_services() {
        let mut network = network();
        let mut suggest = |text: &str| {
            let mut input = Input::new(1);
            input.typed("1", text);
            network.add = Some(Add {
                zone: "public".into(),
                input,
                mistake: None,
            });
            network.suggestions().join(" ")
        };
        assert_eq!(suggest(""), "");
        assert!(suggest("htt").contains("http"));
        // There is nothing to suggest for these.
        assert_eq!(suggest("ssh"), "");
        assert_eq!(suggest("80/tcp"), "");
    }
}
