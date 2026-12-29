//! The switch for showing our notifications on other devices. What another device may see is a grant of `byo-devices`,
//! which only people change, in the app Devices. So whoever turns this on is led there, if a device may not see them yet.

use std::collections::BTreeSet;

use byo::Prop;
use byo_kit::out::val;
use byo_kit::props::get;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cx::{Cx, Device, Feature, Peer, Work};

const MOST: usize = 5;

/// What is on the disk
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Told {
    /// Devices that someone was led to already. Once for each is enough.
    devices: BTreeSet<Device>,
}

#[derive(Debug, Default)]
pub struct Giving {
    told: Told,
    /// What was chosen is known. At the start, nobody has just chosen it.
    is_known: bool,
    /// Questions about what each device may do
    asked: BTreeSet<(u64, Device)>,
    /// Those that may not see them without a question
    missing: Vec<Device>,
    /// Someone has just turned it on, so a page may open at once.
    is_direct: bool,
    is_shown: bool,
}

/// Whether the answer to `?grants` says that notifications are always allowed. Anything unclear counts as no.
fn is_allowed(props: &[Prop]) -> bool {
    let grants = get(props, "grants").and_then(|g| serde_json::from_str::<Value>(g).ok());
    let is_it =
        |g: &Value| g["feature"] == Feature::Notifications.name() && g["answer"] == "always";
    grants
        .as_ref()
        .and_then(Value::as_array)
        .is_some_and(|all| all.iter().any(is_it))
}

impl Giving {
    pub fn new(told: Told) -> Self {
        Self {
            told,
            ..Self::default()
        }
    }

    /// It was chosen, or is known now.
    pub fn chosen(&mut self, was_on: bool, cx: &mut Cx) {
        let is_on = cx.choices.has(Feature::Notifications);
        let is_first = !std::mem::replace(&mut self.is_known, true);
        if !is_on {
            self.asked.clear();
            self.missing.clear();
            self.is_direct = false;
            return self.hide(cx);
        }
        if was_on || is_first {
            return;
        }
        self.is_direct = true;
        self.look(|_| true, cx);
    }

    /// Devices that were linked while it is on
    pub fn tick(&mut self, cx: &mut Cx) {
        if self.is_known && self.asked.is_empty() && cx.choices.has(Feature::Notifications) {
            let told = self.told.devices.clone();
            self.look(|device| !told.contains(device), cx);
        }
    }

    /// Ask what some of our devices may do.
    fn look(&mut self, is_meant: impl Fn(&Device) -> bool, cx: &mut Cx) {
        let is_ready = |d: &Peer| d.is_own && !d.is_shared && !d.is_lost && !d.is_unconfirmed;
        let own = cx
            .devices
            .iter()
            .filter(|(id, d)| is_ready(d) && is_meant(id));
        let own: Vec<Device> = own.map(|(id, _)| id.clone()).take(MOST).collect();
        if own.is_empty() {
            return;
        }
        self.told.devices.extend(own.iter().cloned());
        if let Ok(text) = serde_json::to_string(&self.told) {
            cx.work.push(Work::Save("giving.json", text));
        }
        for device in own {
            let to = [val("to", format!("device:{device}"))];
            let seq = cx.ask("grants", byo_peers::LINK, &to);
            self.asked.insert((seq, device));
        }
    }

    pub fn answer(&mut self, seq: u64, props: &[Prop], cx: &mut Cx) -> bool {
        let Some(asked) = self.asked.iter().find(|(s, _)| *s == seq).cloned() else {
            return false;
        };
        self.asked.remove(&asked);
        if !is_allowed(props) && !self.missing.contains(&asked.1) {
            self.missing.push(asked.1);
        }
        if self.asked.is_empty() {
            let is_direct = std::mem::take(&mut self.is_direct);
            match self.missing.as_slice() {
                [] => {}
                [_] if is_direct => {
                    let device = self.missing.remove(0);
                    open(&device, cx);
                }
                _ => self.show(cx),
            }
        }
        true
    }

    /// Several windows at once would be too much, and nobody expects one after linking a device. So there is a button for each.
    fn show(&mut self, cx: &mut Cx) {
        let props = [
            val("app", "Devices"),
            val("icon", "sf:bell fd:preferences-system-notifications"),
            val("summary", "Choose which devices show your notifications"),
            val("body", "Allow it for each device in Devices."),
            val("timeout", "0"),
        ];
        let labels: Vec<String> = self
            .missing
            .iter()
            .map(|d| format!("Open “{}”", cx.name(d)))
            .collect();
        cx.here.put_with("notification", "give", &props, |page| {
            for (i, label) in labels.iter().enumerate() {
                page.put(
                    "action",
                    &format!("give-{i}"),
                    &[val("label", label.as_str())],
                );
            }
        });
        self.is_shown = true;
    }

    fn hide(&mut self, cx: &mut Cx) {
        if std::mem::take(&mut self.is_shown) {
            cx.here.remove("notification", "give");
        }
    }

    /// `None` if it isn't about our notification.
    pub fn event(&mut self, kind: &str, id: &str, cx: &mut Cx) -> Option<bool> {
        let choice = id.strip_prefix("give")?;
        match (kind, choice.strip_prefix('-')) {
            ("close", None) => {
                self.missing.clear();
                self.hide(cx);
            }
            ("activate", Some(number)) => {
                open(self.missing.get(number.parse::<usize>().ok()?)?, cx);
                // It stays for the others.
                if self.missing.len() == 1 {
                    self.missing.clear();
                    self.hide(cx);
                }
            }
            _ => return Some(false),
        }
        Some(true)
    }
}

/// The page of a device in the app Devices
fn open(device: &str, cx: &mut Cx) {
    cx.ask(
        "open",
        "apps:opener",
        &[val("url", format!("byo-devices:{device}"))],
    );
}
