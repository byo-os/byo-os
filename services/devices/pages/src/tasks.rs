//! What an administrator can do with other devices, without seeing their screens, and what was done like that on this one.
//! What it means is in `services/devices/CONNECTED.md`, under “Help and management”.

use serde_json::Value;

use crate::model::clean;
use byo_kit::tr_later;

#[derive(Debug, PartialEq)]
pub struct Task {
    pub name: &'static str,
    pub label: &'static str,
    /// What the sheet with the answers is called
    pub title: &'static str,
    /// Whoever uses the device would notice, so it is asked first, with what happens.
    pub warning: Option<&'static str>,
}

pub static TASKS: [Task; 6] = [
    Task {
        name: "status",
        label: tr_later!("Show Status"),
        title: tr_later!("Status"),
        warning: None,
    },
    Task {
        name: "logs",
        label: tr_later!("Show Logs"),
        title: tr_later!("Logs"),
        warning: None,
    },
    Task {
        name: "updates",
        label: tr_later!("Install Updates"),
        title: tr_later!("Install Updates"),
        warning: Some(tr_later!(
            "Apps may close, and the device may have to be restarted afterward."
        )),
    },
    Task {
        name: "install",
        label: tr_later!("Install App…"),
        title: tr_later!("Install App"),
        warning: None,
    },
    Task {
        name: "lock",
        label: tr_later!("button", "Lock Screen"),
        title: tr_later!("button", "Lock Screen"),
        warning: None,
    },
    Task {
        name: "restart",
        label: tr_later!("computer", "Restart"),
        title: tr_later!("computer", "Restart"),
        warning: Some(tr_later!(
            "Whoever uses the device can lose what isn’t saved."
        )),
    },
];

/// Longer texts are nothing that anyone reads in a sheet.
pub const LONGEST: usize = 8000;
/// How much of the log is shown
const MOST: usize = 100;

pub fn find(name: &str) -> Option<&'static Task> {
    TASKS.iter().find(|t| t.name == name)
}

/// What one device has answered, or `None` as long as it hasn't
#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub device: String,
    pub name: String,
    pub result: Option<Result<String, String>>,
}

/// A session of an administrator on this device
#[derive(Debug, PartialEq)]
pub struct Entry {
    pub who: String,
    pub time: i64,
    /// Tasks and commands, in the order in which they were done
    pub did: Vec<String>,
}

/// The newest ones first. `None` if it isn't a log.
pub fn read_log(json: &str) -> Option<Vec<Entry>> {
    let Value::Array(all) = serde_json::from_str(json).ok()? else {
        return None;
    };
    let entry = |value: &Value| {
        let did = value.get("did").and_then(Value::as_array);
        let did = did.into_iter().flatten().filter_map(Value::as_str);
        Some(Entry {
            who: clean(value.get("who")?.as_str()?),
            time: value.get("time")?.as_i64()?,
            did: did.map(clean).filter(|d| !d.is_empty()).take(20).collect(),
        })
    };
    let mut all: Vec<_> = all.iter().filter_map(entry).collect();
    all.sort_by_key(|e| std::cmp::Reverse(e.time));
    all.truncate(MOST);
    Some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log() {
        let json = r#"[{"who":"Sam","time":5,"did":["Restarted",7]},{"who":"Eve"},{"who":"Bo\n","time":9}]"#;
        let all = read_log(json).unwrap();
        assert_eq!((&*all[0].who, all[0].time, all[0].did.len()), ("Bo", 9, 0));
        assert_eq!(
            (&*all[1].who, &all[1].did[..]),
            ("Sam", &["Restarted".to_owned()][..])
        );
        assert_eq!(all.len(), 2);
        assert!(read_log("{}").is_none() && read_log("x").is_none());
    }
}
