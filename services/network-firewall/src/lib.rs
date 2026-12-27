//! What `byo-network-firewall` knows, as others get it, and what can be installed for it. The app `byo-rules` reads
//! it with the same types. See `NETWORK-FIREWALL.md`.

use std::sync::LazyLock;

use byo_kit::component::{Component, list};
use serde::{Deserialize, Serialize};

/// The type of the only object, and its ID
pub const KIND: &str = "network-firewall";
pub const ID: &str = "main";

/// All there is to know at once
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// What others may connect to on this computer. Nobody has looked yet if there is nothing.
    pub incoming: Option<Incoming>,
    /// What programs on this computer connect to, if that can be controlled on this system
    pub apps: Option<Apps>,
    /// The name of something that is being installed
    pub installs: Option<String>,
    /// Why the last installation didn't work
    pub trouble: String,
}

/// Who decides about connections from outside
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    /// There is nothing that we know.
    #[default]
    None,
    Firewalld,
    Ufw,
    Mac,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Incoming {
    pub kind: Kind,
    pub is_on: bool,
    /// Why it couldn't be read, or nothing
    pub trouble: String,
    /// What is allowed or not, for each network zone. It is one without a name if there are no zones.
    pub zones: Vec<Zone>,
    /// Those that there are, and the one for networks that aren't in another one
    pub zone_names: Vec<String>,
    pub default_zone: String,
    /// Reading the rules needs a password, and nobody has entered it yet.
    pub is_locked: bool,
    /// What happens to everything that no rule is about: `allow`, `deny` or `reject`
    pub otherwise: String,
    /// Names that can be allowed, such as `ssh`
    pub services: Vec<String>,
    /// Only on a Mac: everything is blocked, or this computer doesn't answer to strangers.
    pub blocks_all: bool,
    pub is_stealthy: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Zone {
    pub name: String,
    /// The networks that are in it, such as `wlan0`
    pub interfaces: Vec<String>,
    pub rules: Vec<Rule>,
}

/// A service, a port or a program
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    /// What it is for the firewall: `ssh`, `8080/tcp`, the rule itself for ufw, or a path
    pub what: String,
    pub label: String,
    pub allows: bool,
}

/// How far the service for connections of apps is
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Status {
    /// It isn't installed.
    #[default]
    Missing,
    /// It is installed, but hasn't connected to us.
    Waits,
    /// Another window has it.
    Taken,
    /// It is for a window on another computer.
    Elsewhere,
    Connected,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Apps {
    pub status: Status,
    /// Whether connections are allowed if nobody answers a question
    pub allows_unanswered: bool,
    pub rules: Vec<AppRule>,
    /// The last one first
    pub connections: Vec<Connection>,
}

/// A rule for connections of a program
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AppRule {
    pub name: String,
    pub allows: bool,
    pub is_on: bool,
    /// It is gone after a restart.
    pub is_temporary: bool,
    /// Whom it is about: a path, or nothing for all programs
    pub program: String,
    /// The rest of it, in words
    pub more: String,
}

/// Connections that are the same for people
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Connection {
    pub number: u64,
    /// The path of the program. It is empty if nobody knows it.
    pub program: String,
    /// The name of the other computer, or its address
    pub to: String,
    pub port: u32,
    pub protocol: String,
    pub is_allowed: bool,
    /// The rule that has decided, if there is one
    pub rule: String,
    pub count: u64,
    /// In seconds since 1970
    pub at: i64,
}

impl Connection {
    pub fn is_same(&self, other: &Self) -> bool {
        self.program == other.program
            && self.to == other.to
            && self.port == other.port
            && self.protocol == other.protocol
            && self.is_allowed == other.is_allowed
            && self.rule == other.rule
    }
}

/// What a path is called where there is little space
pub fn file_name(path: &str) -> &str {
    let name = path.trim_end_matches('/').rsplit('/').next();
    name.filter(|n| !n.is_empty()).unwrap_or(path)
}

/// Whether something can be allowed as a port: one or a range, with or without `/tcp` or `/udp`
pub fn is_port(text: &str) -> bool {
    let (ports, protocol) = match text.split_once('/') {
        Some((ports, protocol)) => (ports, Some(protocol)),
        None => (text, None),
    };
    let number = |t: &str| {
        let is_number = !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
        is_number.then(|| t.parse::<u16>().ok()).flatten()
    };
    let is_there = match ports.split_once('-') {
        Some((from, to)) => match (number(from), number(to)) {
            (Some(from), Some(to)) => 0 < from && from < to,
            _ => false,
        },
        None => number(ports).is_some_and(|n| n > 0),
    };
    is_there && protocol.is_none_or(|p| matches!(p, "tcp" | "udp"))
}

/// What can be installed here
pub static FIREWALLD: LazyLock<&Component> = LazyLock::new(|| list::component("firewalld"));
pub static OPENSNITCH: LazyLock<&Component> = LazyLock::new(|| list::component("opensnitch"));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports() {
        for good in ["22", "22/tcp", "5353/udp", "60000-61000/udp"] {
            assert!(is_port(good), "{good}");
        }
        for bad in [
            "",
            "0",
            "ssh",
            "70000",
            "22/",
            "22/sctp",
            "+22",
            "9-8",
            "9-",
            "1/tcp/udp",
            "2 2",
        ] {
            assert!(!is_port(bad), "{bad}");
        }
    }

    #[test]
    fn names_of_files() {
        assert_eq!(file_name("/usr/bin/curl"), "curl");
        assert_eq!(file_name("/Applications/A b.app/"), "A b.app");
        assert_eq!(file_name(""), "");
    }

    #[test]
    fn there_and_back() {
        let state = State {
            incoming: Some(Incoming {
                kind: Kind::Ufw,
                ..Incoming::default()
            }),
            apps: Some(Apps::default()),
            ..State::default()
        };
        let text = serde_json::to_string(&state).unwrap();
        assert_eq!(serde_json::from_str::<State>(&text).unwrap(), state);
    }
}
