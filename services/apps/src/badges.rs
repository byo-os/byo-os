//! How much is new in apps, also while they are closed: what they say themselves, what services say for them, and what stays
//! after they end. People choose which of these are shown.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use byo::Prop;
use byo::tree::{ObjectState, PropValue};
use byo_kit::out::{SharedOut, val};
use byo_kit::props::{get, has};

use crate::Apps;
use crate::running::text;

/// Of services that know it for an app, see `byo_kit::apps::Badge`
pub const OF_SERVICES: &str = "app-badge";

const ALL: &str = "set-badges";
const WITHOUT: &str = "set-without-badge";

/// Only a number is shown, or that there is something, which is an empty text.
fn badge_of(object: &ObjectState, name: &str) -> Option<String> {
    let badge = match object.props.get(name)? {
        PropValue::Str(badge) => badge.trim(),
        _ => "",
    };
    let digits = badge.trim_start_matches('0');
    let is_number = !badge.is_empty() && badge.bytes().all(|b| b.is_ascii_digit());
    match (is_number, digits) {
        (true, "") => None,
        (true, digits) if digits.len() <= 3 => Some(digits.to_owned()),
        (true, _) => Some("999".to_owned()),
        (false, _) => Some(String::new()),
    }
}

/// What is remembered, by the IDs of the objects of apps: `None` if an app has had a badge, but none stays
type Kept = BTreeMap<String, Option<String>>;

/// A line for each, such as `byo-reader 3`, `byo-reader dot` or `byo-reader none`
fn read(content: &str) -> Kept {
    let lines = content.lines().filter_map(|l| l.split_once(' '));
    let all = lines.filter_map(|(app, badge)| {
        let badge = match badge {
            "none" => None,
            "dot" => Some(String::new()),
            _ => Some(badge.parse::<u16>().ok()?.to_string()),
        };
        Some((app.to_owned(), badge))
    });
    all.collect()
}

fn write(kept: &Kept) -> String {
    let word = |badge: &Option<String>| match badge.as_deref() {
        None => "none".to_owned(),
        Some("") => "dot".to_owned(),
        Some(number) => number.to_owned(),
    };
    let lines = kept.iter().map(|(app, b)| format!("{app} {}\n", word(b)));
    lines.collect()
}

pub struct Badges {
    kept: Kept,
    /// Where that is, unless nothing is to be written
    file: Option<PathBuf>,
    /// What people have chosen
    is_on: bool,
    without: BTreeSet<String>,
}

/// What there is to show
#[derive(Default)]
pub struct Shown {
    pub badges: HashMap<String, String>,
    /// Those that have one at times
    pub counts: BTreeSet<String>,
}

impl Default for Badges {
    fn default() -> Self {
        Self {
            kept: Kept::new(),
            file: None,
            is_on: true,
            without: BTreeSet::new(),
        }
    }
}

impl Badges {
    /// Go on with what stayed the last time.
    pub fn remember(&mut self, file: PathBuf) {
        self.kept = read(&std::fs::read_to_string(&file).unwrap_or_default());
        self.file = Some(file);
    }

    pub fn start(out: &SharedOut) {
        let settings = [(ALL, "badges", "true"), (WITHOUT, "without-badge", "")];
        out.batch(|em| {
            for (id, key, default) in settings {
                let props = [
                    val("domain", "apps"),
                    val("key", key),
                    val("default", default),
                ];
                em.upsert("setting", id, &props)?;
            }
            em.observe(OF_SERVICES)
        });
    }

    /// A setting has changed. Returns whether it was one of these.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let value = get(props, "value").unwrap_or_default();
        match (kind, id) {
            ("change", ALL) => self.is_on = value != "false",
            ("change", WITHOUT) => {
                let apps = value.lines().filter(|l| !l.is_empty());
                self.without = match has(props, "unset") {
                    true => BTreeSet::new(),
                    false => apps.map(str::to_owned).collect(),
                };
            }
            _ => return false,
        }
        true
    }

    fn store(&self) {
        let Some(file) = &self.file else { return };
        if let Err(e) = byo_kit::files::store(file, write(&self.kept)) {
            tracing::warn!("can't remember the badges of apps: {e}");
        }
    }
}

impl Apps {
    /// Work out what there is to show, and remember what stays.
    pub fn follow_badges(&mut self) -> Shown {
        let mut kept = self.badges.kept.clone();
        let mut own: HashMap<String, String> = HashMap::new();
        for object in self.tree.objects_of_type("app") {
            let (badge, stays) = (
                badge_of(object, "badge"),
                object.props.contains_key("badge-stays"),
            );
            if badge.is_none() && !stays {
                continue;
            }
            let Some(app) = self.app_of(object) else {
                continue;
            };
            kept.insert(app.clone(), badge.clone().filter(|_| stays));
            if let Some(badge) = badge {
                own.insert(app, badge);
            }
        }
        // Some aren't installed any more.
        if kept != self.badges.kept {
            kept.retain(|app, _| self.shown.contains_key(app));
        }
        if kept != self.badges.kept {
            self.badges.kept = kept;
            self.badges.store();
        }

        let mut shown = Shown::default();
        shown.counts.extend(self.badges.kept.keys().cloned());
        let stays = self.badges.kept.iter();
        let mut all: HashMap<String, String> = stays
            .filter_map(|(app, badge)| Some((app.clone(), badge.clone()?)))
            .collect();
        // If several know something, the largest counts.
        let number = |badge: &str| badge.parse::<u16>().unwrap_or(0);
        let mut of_services: HashMap<String, String> = HashMap::new();
        for object in self.tree.objects_of_type(OF_SERVICES) {
            let Some(app) = self.named(text(object, "for")) else {
                continue;
            };
            shown.counts.insert(app.clone());
            let Some(badge) = badge_of(object, "count") else {
                continue;
            };
            let old = of_services.get(&app);
            if old.is_none_or(|old| number(old) < number(&badge)) {
                of_services.insert(app, badge);
            }
        }
        all.extend(of_services);
        all.extend(own);
        all.retain(|app, _| self.badges.is_on && !self.badges.without.contains(app));
        shown.badges = all;
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_remembered() {
        let kept = read("a 3\nb dot\nc none\nd Pay-now\ne\n\nf 12 x\n");
        let wanted = [
            ("a", Some("3".to_owned())),
            ("b", Some(String::new())),
            ("c", None),
        ];
        assert_eq!(kept, wanted.map(|(app, b)| (app.to_owned(), b)).into());
        assert_eq!(read(&write(&kept)), kept);
    }
}
