//! What others see of the service: its objects, tasks and notifications. All of it is worked out anew each time, and only what is
//! different is sent.

use std::collections::BTreeMap;

use byo::Prop;
use byo_kit::formats;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::flag_if;
use byo_kit::{tr, tr_now};

use super::{APP, MAIN, MOMENT, Outside, QUIET, Running, Service, text};
use crate::config::{Kind, Place};
use crate::plan::{self, Why};
use crate::what::RULES;
use crate::work::Doing;

/// What was sent last, by type and ID
#[derive(Default)]
pub struct Drawn {
    sent: BTreeMap<(&'static str, String), Vec<Prop>>,
    notes: Vec<String>,
}

type All = Vec<(&'static str, String, Vec<Prop>)>;

impl Drawn {
    fn update(&mut self, all: All, out: &SharedOut) {
        let mut new = BTreeMap::new();
        for (kind, id, props) in all {
            new.insert((kind, id), props);
        }
        if new == self.sent {
            return;
        }
        out.batch(|em| {
            for ((kind, id), props) in &new {
                if self.sent.get(&(*kind, id.clone())) != Some(props) {
                    em.upsert(kind, id, props)?;
                }
            }
            for (kind, id) in self.sent.keys().filter(|k| !new.contains_key(*k)) {
                em.destroy(kind, id)?;
            }
            Ok(())
        });
        self.sent = new;
    }

    pub fn notify(&mut self, place: &str, title: &str, body: &str, out: &SharedOut) {
        self.notes.retain(|n| n != place);
        self.notes.push(place.to_owned());
        let props = [
            val("summary", title),
            val("body", body),
            val("app", tr!("Backups")),
            val("app-id", APP),
            flag("default"),
        ];
        out.batch(|em| em.upsert("notification", &format!("n-{place}"), &props));
    }

    /// Take back what was said about a place, if anything was.
    pub fn withdraw(&mut self, place: &str, out: &SharedOut) {
        let count = self.notes.len();
        self.notes.retain(|n| n != place);
        if self.notes.len() < count {
            out.batch(|em| em.destroy("notification", &format!("n-{place}")));
        }
    }
}

fn number(name: &'static str, value: u64) -> Prop {
    val(name, value.to_string())
}

fn lines<T>(all: &[T], f: impl Fn(&T) -> String) -> String {
    all.iter().map(f).collect::<Vec<_>>().join("\n")
}

/// What is going on, for people
fn doing(running: &Running, name: &str) -> String {
    if running.stopped.is_some() {
        return tr!("Stopping…").to_owned();
    }
    if running.waiting.is_some() {
        return tr!("Waiting for “{name}”…", name);
    }
    let step = match running.doing {
        Doing::Preparing => tr!("Preparing…").to_owned(),
        Doing::Stage(at, count) => tr!(
            "Backing up (step {number} of {total})…",
            number = at,
            total = count
        ),
        Doing::Copying => tr!("Backing up…").to_owned(),
        Doing::Cleaning => tr!("Removing old backups…").to_owned(),
        Doing::Checking => tr!("Checking the backup…").to_owned(),
    };
    let left = running.progress.left.and_then(|l| formats::left(l as f64));
    match left {
        Some(left) => format!("{step} {left}"),
        None => step,
    }
}

impl<O: Outside> Service<O> {
    /// Why there is no backup to a place right now, or what went wrong
    pub fn why(&self, place: &Place) -> String {
        let memory = self.state.places.get(&place.id);
        let trouble = memory.map_or("", |m| &m.trouble);
        if self.tools.is_none() {
            return tr!("restic isn’t installed.").to_owned();
        }
        let name = &place.name;
        match self.can_start(place) {
            Ok(_) => trouble.to_owned(),
            Err(Why::Away) if place.kind == Kind::Device => tr!("Waiting for “{name}”", name),
            Err(Why::Away) => tr!("“{name}” isn’t connected.", name),
            Err(Why::NoNetwork) => tr!("Waiting for a network").to_owned(),
            Err(Why::Metered) => tr!("Waiting for a network that isn’t metered").to_owned(),
            Err(Why::Battery) => tr!("Waiting for the power adapter").to_owned(),
            Err(Why::Off) if trouble.is_empty() => tr!("Automatic backups are off.").to_owned(),
            Err(Why::Paused(_)) if trouble.is_empty() => tr!("Backups are paused.").to_owned(),
            Err(Why::Paused(_) | Why::Off | Why::NotDue(_) | Why::Failed(_)) => trouble.to_owned(),
        }
    }

    pub fn show(&mut self) {
        let mut all: All = vec![("backup", MAIN.to_owned(), self.main())];
        let places = self.config.places.iter();
        all.extend(places.map(|p| ("backup-place", format!("p-{}", p.id), self.show_place(p))));
        for offer in &self.config.offers {
            all.push((
                "backup-offer",
                format!("o-{}", offer.id),
                self.show_offer(offer),
            ));
        }
        all.extend(self.rules());
        all.extend(self.tasks());
        self.drawn.update(all, &self.out);
    }

    fn main(&self) -> Vec<Prop> {
        let mut props = Vec::new();
        match &self.tools {
            Some(tools) => {
                let version = tools.engine.version;
                props.push(val(
                    "version",
                    format!("{}.{}.{}", version.0, version.1, version.2),
                ));
                // Other devices can't be used with it.
                flag_if(&mut props, "old", !tools.engine.knows_sockets());
            }
            // Before the first look, nobody knows.
            None => flag_if(&mut props, "missing", self.looked.is_some()),
        }
        props.extend(
            self.state
                .paused_until
                .map(|until| number("paused-until", until)),
        );
        if let Some((inside, _)) = &self.sizes {
            props.extend([number("size", inside.bytes), number("files", inside.files)]);
        }
        flag_if(&mut props, "measuring", self.is_measuring);
        flag_if(&mut props, "running", self.running.is_some());
        flag_if(
            &mut props,
            "automatic",
            self.setting("automatic") != "false",
        );
        // Without that, nobody could open them from a new computer without the key.
        flag_if(&mut props, "sealed", self.sealed.is_some());
        props
    }

    fn show_place(&self, place: &Place) -> Vec<Prop> {
        let memory = self
            .state
            .places
            .get(&place.id)
            .cloned()
            .unwrap_or_default();
        let running = self.running.as_ref().filter(|r| r.id == place.id);
        let is_there = self.is_there(place);
        let state = match running {
            Some(_) => "running",
            None if place.read_only => "read-only",
            None if !memory.trouble.is_empty() => "failed",
            None if self.asked.contains_key(&place.id) => "waiting",
            None => match self.can_start(place) {
                Err(Why::Paused(_)) => "paused",
                Err(Why::Off) => "off",
                Err(Why::Away | Why::NoNetwork | Why::Metered | Why::Battery) => "waiting",
                _ => "ready",
            },
        };
        let kind = match place.kind {
            Kind::Disk => "disk",
            Kind::Folder => "folder",
            Kind::Device => "device",
        };
        let message = match running {
            Some(running) => doing(running, &place.name),
            None if place.read_only => memory.trouble.clone(),
            None => self.why(place),
        };
        let mut props = vec![
            val("place", &*place.id),
            val("name", &*place.name),
            val("kind", kind),
            val("state", state),
            val("message", message),
            number("count", memory.snapshots.len() as u64),
        ];
        // Someone can decide that it may go over such a network anyway.
        let is_metered = !place.read_only && self.can_start(place) == Err(Why::Metered);
        flag_if(&mut props, "metered", is_metered && running.is_none());
        for (name, value) in [("device", &place.device), ("person", &place.person)] {
            props.extend((!value.is_empty()).then(|| val(name, &**value)));
        }
        let first = memory.snapshots.values().min();
        props.extend(first.map(|t| number("first", t.max(&0).unsigned_abs())));
        // Of a backup from another computer, only its snapshots say when it was.
        let last = match place.read_only {
            true => memory
                .snapshots
                .values()
                .max()
                .map_or(0, |t| t.max(&0).unsigned_abs()),
            false => memory.past.last_good,
        };
        props.extend((last > 0).then(|| number("last", last)));
        if !place.read_only && memory.past.is_whole {
            props.push(number("next", plan::next_time(&memory.past, place.every())));
        }
        props.extend(self.newest(&place.id).map(|n| val("newest", n)));
        let home = match place.read_only {
            true => memory.home.clone(),
            false => byo_kit::folders::home().to_string_lossy().into_owned(),
        };
        props.push(val("home", home));
        let (_, space) = self.there.get(&place.id).copied().unwrap_or_default();
        if let Some((free, total)) = space {
            props.extend([number("free", free), number("total", total)]);
        }
        if let Some(running) = running.filter(|r| r.progress.total > 0) {
            let share = running.progress.done.saturating_mul(100) / running.progress.total;
            props.push(number("progress", share.min(100)));
        }
        for (name, value) in [
            ("size", memory.size),
            ("unread", memory.unread),
            ("lost", memory.lost),
        ] {
            props.extend((value > 0).then(|| number(name, value)));
        }
        flag_if(&mut props, "there", is_there);
        props
    }

    fn show_offer(&self, offer: &crate::config::Offer) -> Vec<Prop> {
        let mut props = vec![
            val("offer", &*offer.id),
            val("to", &*offer.to),
            val(
                "name",
                match offer.to == super::OWN {
                    true => tr_now!(super::OWN_NAME),
                    false => &offer.name,
                },
            ),
            number("quota", offer.bytes),
            val(
                "folder",
                self.outside.folder(offer).to_string_lossy().into_owned(),
            ),
        ];
        flag_if(&mut props, "away", self.away.contains(&offer.id));
        let Some(shelf) = self.shelves.get(&offer.id) else {
            return props;
        };
        let devices = &shelf.devices;
        let name = |id: &str| {
            let known = self.device(id).map(|d| text(d, "name").replace('\n', " "));
            let known = known.filter(|n| !n.is_empty());
            known
                .or_else(|| self.state.names.get(id).cloned())
                .unwrap_or_default()
        };
        props.extend([
            number("used", shelf.used),
            val("message", &*shelf.message),
            val("devices", lines(devices, |d| d.device.clone())),
            val("names", lines(devices, |d| name(&d.device))),
            val("sizes", lines(devices, |d| d.kept.to_string())),
            val("trash", lines(devices, |d| d.trash.to_string())),
            val("seen", lines(devices, |d| d.seen.to_string())),
            // Days on which something was deleted: device, day, time, files
            val("deleted", {
                let all = devices.iter().flat_map(|d| {
                    let days = d.days.iter();
                    days.map(|(day, time, files)| format!("{} {day} {time} {files}", d.device))
                });
                all.collect::<Vec<_>>().join("\n")
            }),
        ]);
        props
    }

    /// What is left out, with how much that is
    fn rules(&self) -> All {
        let choice = self.choice();
        let size = |id: &str| {
            let sizes = self.sizes.iter().flat_map(|(_, all)| all);
            sizes
                .clone()
                .find(|s| s.id == id)
                .cloned()
                .unwrap_or_default()
        };
        let mut all: All = Vec::new();
        for rule in &RULES {
            let size = size(rule.id);
            let mut props = vec![
                val("rule", rule.id),
                val("name", tr_now!(rule.name)),
                number("bytes", size.bytes),
                number("files", size.files),
            ];
            flag_if(&mut props, "choice", rule.is_choice);
            flag_if(
                &mut props,
                "included",
                rule.is_choice && choice.include.contains(rule.id),
            );
            all.push(("backup-rule", format!("r-{}", rule.id), props));
        }
        let own = size("own");
        let paths = |all: &[std::path::PathBuf]| lines(all, |p| p.to_string_lossy().into_owned());
        let more: Vec<_> = super::lines(self.setting("folders"))
            .map(Into::into)
            .collect();
        let props = vec![
            val("rule", "own"),
            val("name", tr!("Other Items")),
            number("bytes", own.bytes),
            number("files", own.files),
            val("paths", paths(&choice.exclude)),
            val("folders", paths(&more)),
        ];
        all.push(("backup-rule", "r-own".to_owned(), props));
        all
    }

    fn tasks(&self) -> All {
        let mut all: All = Vec::new();
        let common = [val("app-id", APP), flag("default")];
        let name = |id: &str| self.place(id).map(|p| p.name.clone()).unwrap_or_default();
        if let Some(running) = &self.running {
            let patience = match running.asked.is_now || running.is_first {
                true => MOMENT,
                false => QUIET,
            };
            if self.now >= running.since.saturating_add(patience) {
                let name = name(&running.id);
                let mut props = vec![
                    val("title", tr!("Backing up to “{name}”", name)),
                    val("status", doing(running, &name)),
                    val(
                        "state",
                        if running.waiting.is_some() {
                            "waiting"
                        } else {
                            "running"
                        },
                    ),
                    val("can", "pause cancel"),
                ];
                if running.progress.total > 0 {
                    props.extend([
                        number("done", running.progress.done),
                        number("total", running.progress.total),
                        val("unit", "bytes"),
                    ]);
                }
                props.extend(running.progress.left.map(|l| number("eta", l)));
                props.extend(common.clone());
                all.push(("task", "task".to_owned(), props));
            }
        }
        for (id, one) in &self.restoring {
            if self.now < one.since.saturating_add(MOMENT) {
                continue;
            }
            let mut props = vec![val("title", &*one.title), val("can", "cancel")];
            if one.progress.total > 0 {
                props.extend([
                    number("done", one.progress.done),
                    number("total", one.progress.total),
                    val("unit", "bytes"),
                ]);
            }
            props.extend(common.clone());
            all.push(("task", format!("restore-{id}"), props));
        }
        all
    }
}

#[cfg(test)]
impl Drawn {
    pub fn sent_for_tests(&self, kind: &'static str, id: &str) -> Vec<Prop> {
        self.sent
            .get(&(kind, id.to_owned()))
            .cloned()
            .unwrap_or_default()
    }
}
