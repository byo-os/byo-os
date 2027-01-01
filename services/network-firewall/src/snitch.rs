//! What the window of OpenSnitch does: its service connects to us, says what happens, and asks what isn't decided by a rule yet.
//! This only knows what is said, not where it comes from.

use crate::http2::{Broken, Event as Said, Http, Status};
use crate::proto::{Client, Connection, Event, Operator, Ping, Rule, Wish, read_reply, wish};
use byo_kit::tr;

/// Programs that run others. What people allow should only count for the same command.
const INTERPRETERS: [&str; 14] = [
    "python", "perl", "ruby", "node", "bash", "sh", "dash", "zsh", "java", "php", "lua", "deno",
    "bun", "wine",
];

/// How long a rule holds
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lasts {
    Once,
    UntilRestart,
    Always,
}

impl Lasts {
    pub fn name(self) -> &'static str {
        match self {
            Self::Once => "once",
            Self::UntilRestart => "until restart",
            Self::Always => "always",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum News {
    /// It has said who it is.
    Here {
        rules: Vec<Rule>,
        default_action: String,
    },
    /// A program waits for the answer to this.
    Asks(u32, Box<Connection>),
    /// It doesn't wait any more.
    Withdrawn(u32),
    Happened(Vec<Event>),
    /// Something was done, or not.
    Done(u64, Result<(), String>),
    Gone,
}

pub struct Snitch {
    http: Http,
    /// The call that wishes are sent in
    wishes: Option<u32>,
}

impl Snitch {
    pub fn new() -> Self {
        Self {
            http: Http::new(),
            wishes: None,
        }
    }

    /// What has to be sent now
    pub fn output(&mut self) -> Vec<u8> {
        self.http.output()
    }

    pub fn receive(&mut self, data: &[u8]) -> Result<Vec<News>, Broken> {
        let said = self.http.receive(data)?;
        Ok(said.into_iter().filter_map(|s| self.hear(s)).collect())
    }

    fn hear(&mut self, said: Said) -> Option<News> {
        let (call, path, data) = match said {
            Said::Message { call, path, data } => (call, path, data),
            Said::Canceled(call) => {
                self.wishes = self.wishes.filter(|w| *w != call);
                return Some(News::Withdrawn(call));
            }
        };
        let method = path.strip_prefix("/protocol.UI/").unwrap_or_default();
        let odd = || tracing::warn!("OpenSnitch has said something odd: {method}");
        match method {
            "Ping" => {
                let ping = Ping::read(&data).or_else(|| {
                    odd();
                    None
                });
                let Some(ping) = ping else {
                    self.http.end(call, Status::Unknown);
                    return None;
                };
                self.answer(call, &ping.answer());
                (!ping.events.is_empty()).then_some(News::Happened(ping.events))
            }
            "Subscribe" => {
                let Some(client) = Client::read(&data) else {
                    odd();
                    self.http.end(call, Status::Unknown);
                    return None;
                };
                self.answer(call, &client.write());
                Some(News::Here {
                    default_action: client.default_action(),
                    rules: client.rules,
                })
            }
            "AskRule" => match Connection::read(&data) {
                Some(connection) => Some(News::Asks(call, Box::new(connection))),
                None => {
                    odd();
                    self.http.end(call, Status::Unknown);
                    None
                }
            },
            "Notifications" => {
                self.wishes = Some(call);
                // The first one only says that it listens.
                let (id, result) = read_reply(&data)?;
                (id != 0).then_some(News::Done(id, result))
            }
            // Errors and warnings of the service, which are in its log
            "PostAlert" => {
                self.answer(call, &[]);
                None
            }
            _ => {
                self.http.end(call, Status::Unimplemented);
                None
            }
        }
    }

    fn answer(&mut self, call: u32, message: &[u8]) {
        self.http.send(call, message);
        self.http.end(call, Status::Ok);
    }

    /// Decide about a connection. Without a rule, the service does what it does if nobody is there.
    pub fn decide(&mut self, call: u32, rule: Option<&Rule>) {
        match rule {
            Some(rule) => self.answer(call, &rule.write()),
            None => self.http.end(call, Status::Unknown),
        }
    }

    /// Returns whether anyone listens.
    pub fn wish(&mut self, id: u64, what: Wish, rule: &Rule) -> bool {
        let Some(call) = self.wishes else {
            return false;
        };
        self.http.send(call, &wish(id, what, rule));
        true
    }
}

/// Whether a program runs what someone else has written
pub fn is_interpreter(path: &str) -> bool {
    let name = byo_network_firewall::file_name(path);
    // Such as `python3.12`
    let name = name.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-'));
    INTERPRETERS.contains(&name)
}

/// A rule for a program, and only for one other computer if `to` isn't empty
pub fn rule_for(connection: &Connection, is_only_there: bool, allows: bool, lasts: Lasts) -> Rule {
    let command = connection.arguments.join(" ");
    let program = match is_interpreter(&connection.path) && !command.is_empty() {
        true => Operator::simple("process.command", &command),
        false => Operator::simple("process.path", &connection.path),
    };
    let mut parts = vec![program];
    if is_only_there {
        parts.push(match connection.host.as_str() {
            "" => Operator::simple("dest.ip", &connection.ip),
            host => Operator::simple("dest.host", host),
        });
    }
    // Two lists of the same things have the same name, so there is only one rule for them. Whether it allows them isn't in
    // it, as one that denies something would win over a new one that allows it.
    let mut name = "rule".to_owned();
    for part in &parts {
        name.push('-');
        name.push_str(&part.data);
    }
    let operator = match parts.len() {
        1 => parts.remove(0),
        _ => Operator {
            kind: "list".to_owned(),
            operand: "list".to_owned(),
            list: parts,
            ..Operator::default()
        },
    };
    Rule {
        name: name_of(&name),
        is_on: true,
        action: if allows { "allow" } else { "deny" }.to_owned(),
        duration: lasts.name().to_owned(),
        operator,
        ..Rule::default()
    }
}

/// The service, which is root, writes a file with this name, so there is nothing in it but letters, digits and dashes. What is
/// left out or too long is in a number at the end.
fn name_of(text: &str) -> String {
    let mut name = String::from("byo-");
    for c in text.chars() {
        match c.is_ascii_alphanumeric() {
            true => name.push(c.to_ascii_lowercase()),
            false if !name.ends_with('-') => name.push('-'),
            false => {}
        }
    }
    name.truncate(80);
    // FNV-1a, as it has to be the same in every version
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{}-{hash:016x}", name.trim_end_matches('-'))
}

/// The program that a rule is about, and the rest of it in words
pub fn in_words(operator: &Operator) -> (String, String) {
    let parts = match operator.kind.as_str() {
        "list" => operator.list.as_slice(),
        _ => std::slice::from_ref(operator),
    };
    let is_program = |o: &&Operator| o.kind == "simple" && o.operand == "process.path";
    let program = parts.iter().find(is_program).map(|o| o.data.clone());
    let is_other = |o: &&Operator| !is_program(o) && o.operand != "true";
    let more: Vec<String> = parts.iter().filter(is_other).map(part_in_words).collect();
    (program.unwrap_or_default(), more.join(", "))
}

fn part_in_words(part: &Operator) -> String {
    let data = &part.data;
    // Translators: these follow the name of an app in a rule for its connections, such as “curl to example.org, on port 443”
    match (part.kind.as_str(), part.operand.as_str()) {
        ("simple", "dest.host" | "dest.ip") => tr!("to {data}", data),
        ("network", _) => tr!("to the network {data}", data),
        ("simple", "dest.port") => tr!("on port {data}", data),
        ("simple", "protocol") => tr!("with {protocol}", protocol = data.to_uppercase()),
        ("simple", "process.command") => tr!("for the command “{data}”", data),
        ("simple", "user.id") => tr!("for the user {data}", data),
        ("simple", "iface.out") => tr!("over {data}", data),
        ("regexp", "dest.host") => tr!("to hosts that match {data}", data),
        ("lists", _) => tr!("on the list {data}", data),
        (kind, operand) => format!("{operand} ({kind}) {data}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http2::client;
    use crate::proto::tests::rule;

    fn curl() -> Connection {
        Connection {
            protocol: "tcp".into(),
            ip: "192.0.2.1".into(),
            host: "example.com".into(),
            port: 443,
            path: "/usr/bin/curl".into(),
            arguments: vec!["curl".into(), "https://example.com".into()],
        }
    }

    fn started() -> Snitch {
        let mut snitch = Snitch::new();
        snitch.receive(&client::hello()).unwrap();
        let service = Client {
            config: r#"{"DefaultAction":"allow"}"#.into(),
            rules: vec![rule("a", "deny", "/x")],
            ..Client::default()
        };
        let call = client::call(1, "/protocol.UI/Subscribe", &service.write_all(), true);
        let news = snitch.receive(&call).unwrap();
        assert_eq!(
            news,
            [News::Here {
                rules: service.rules.clone(),
                default_action: "allow".into()
            }]
        );
        let answer = client::messages(&snitch.output(), 1);
        assert_eq!(Client::read(&answer[0]).unwrap().config, service.config);
        let call = client::call(3, "/protocol.UI/Notifications", &[], false);
        assert_eq!(snitch.receive(&call), Ok(Vec::new()));
        snitch.output();
        snitch
    }

    #[test]
    fn asking() {
        let mut snitch = started();
        let call = client::call(5, "/protocol.UI/AskRule", &curl().write(), true);
        let news = snitch.receive(&call).unwrap();
        assert_eq!(news, [News::Asks(5, Box::new(curl()))]);
        let rule = rule_for(&curl(), false, true, Lasts::Once);
        snitch.decide(5, Some(&rule));
        let answer = client::messages(&snitch.output(), 5);
        assert_eq!(Rule::read(&answer[0]), Some(rule));
        // Nobody waits for ever.
        let call = client::call(7, "/protocol.UI/AskRule", &curl().write(), true);
        snitch.receive(&call).unwrap();
        let news = snitch.receive(&client::cancel(7)).unwrap();
        assert_eq!(news, [News::Withdrawn(7)]);
        snitch.output();
        snitch.decide(7, None);
        assert!(snitch.output().is_empty());
    }

    #[test]
    fn pings_and_what_happens() {
        let mut snitch = started();
        let mut ping = Ping {
            id: 9,
            events: Vec::new(),
        };
        let call = client::call(5, "/protocol.UI/Ping", &ping.write(), true);
        assert_eq!(snitch.receive(&call), Ok(Vec::new()));
        assert_eq!(client::messages(&snitch.output(), 5), [ping.answer()]);
        ping.events.push(Event {
            connection: curl(),
            ..Event::default()
        });
        let call = client::call(7, "/protocol.UI/Ping", &ping.write(), true);
        assert_eq!(snitch.receive(&call), Ok(vec![News::Happened(ping.events)]));
        let call = client::call(9, "/protocol.UI/Dance", &[], true);
        assert_eq!(snitch.receive(&call), Ok(Vec::new()));
        assert!(!snitch.output().is_empty());
    }

    #[test]
    fn wishes_and_their_answers() {
        let mut snitch = started();
        assert!(snitch.wish(4, Wish::Delete, &rule("a", "deny", "/x")));
        assert_eq!(client::messages(&snitch.output(), 3).len(), 1);
        let reply = client::say(3, &[8, 4], false);
        assert_eq!(snitch.receive(&reply), Ok(vec![News::Done(4, Ok(()))]));
        snitch.receive(&client::cancel(3)).unwrap();
        assert!(!snitch.wish(5, Wish::Delete, &Rule::default()));
    }

    #[test]
    fn rules_for_programs() {
        let rule = rule_for(&curl(), false, false, Lasts::Always);
        assert_eq!(
            rule.operator,
            Operator::simple("process.path", "/usr/bin/curl")
        );
        assert_eq!((&*rule.action, &*rule.duration), ("deny", "always"));
        let rule = rule_for(&curl(), true, true, Lasts::UntilRestart);
        assert_eq!(
            in_words(&rule.operator),
            ("/usr/bin/curl".into(), "to example.com".into())
        );
        assert!(
            rule.name.starts_with("byo-rule-usr-bin-curl-example-com-"),
            "{}",
            rule.name
        );
        let mut python = curl();
        python.path = "/usr/bin/python3.12".into();
        python.arguments = vec!["python3".into(), "x.py".into()];
        python.host.clear();
        let rule = rule_for(&python, true, true, Lasts::Always);
        let (program, more) = in_words(&rule.operator);
        assert_eq!(program, "");
        assert_eq!(more, "for the command “python3 x.py”, to 192.0.2.1");
        assert!(!is_interpreter("/usr/bin/pythonista") && !is_interpreter(""));
    }

    #[test]
    fn names_are_safe_and_different() {
        let names = [
            "../../etc/passwd",
            "../../etc_passwd",
            "é",
            "",
            &"x".repeat(500),
        ]
        .map(name_of);
        for name in &names {
            let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
            assert!(name.chars().all(is_plain) && name.len() < 120, "{name}");
        }
        assert_ne!(names[0], names[1]);
        assert_eq!(name_of("a"), name_of("a"));
    }

    #[test]
    fn rules_of_others_in_words() {
        let all = Operator::simple("true", "");
        assert_eq!(in_words(&all), (String::new(), String::new()));
        let network = Operator {
            kind: "network".into(),
            ..Operator::simple("dest.network", "10.0.0.0/8")
        };
        assert_eq!(in_words(&network).1, "to the network 10.0.0.0/8");
    }
}
