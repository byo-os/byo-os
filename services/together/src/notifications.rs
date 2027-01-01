//! Notifications of other devices. The device that they are from owns them: whatever is done with one here is done there,
//! and then all others hear of it. See `TOGETHER.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use byo::Prop;
use byo_kit::out::{clean, flag, val};
use byo_kit::props::get;
use byo_kit::tr;
use serde::{Deserialize, Serialize};

use crate::cx::{Cx, Device, Feature, Work, line};
use crate::objects::{Object, Objects, difference};
use crate::presence::Presence;

/// After a stream has opened, what comes was there before. It isn't new.
const SETTLING: u64 = 2000;

/// What was missed for that long doesn't pop up any more, but is only in the list.
const MISSED: u64 = 600_000;

/// How long what is from a device stays that isn't there
const AWAY: u64 = 86_400_000;

/// How long to remember that something was dismissed, in milliseconds of the clock
const REMEMBERED: i64 = 7 * 86_400_000;

const MOST: usize = 100;
const MOST_ACTIONS: usize = 6;
const MOST_REMEMBERED: usize = 1000;

/// One that is from another device
#[derive(Debug)]
struct Mirror {
    /// Ours, without our name
    id: String,
    /// What is in it. After it has changed, it is another one.
    hash: String,
    props: Vec<Prop>,
    /// The ones there, and what is on the buttons
    actions: Vec<(String, String)>,
    shown: u64,
    is_quiet: bool,
    /// Someone has dismissed it here, or its time is over.
    is_gone: bool,
    /// One of its buttons was pressed. That counts once.
    is_used: bool,
}

/// The device and the object there
type Key = (Device, String);

/// Something that was dismissed while the device wasn't there
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dismissed {
    device: Device,
    object: String,
    hash: String,
    until: i64,
}

/// The same thing on several devices, such as a mail that all of them get
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Same {
    key: String,
    /// Empty for this one
    device: Device,
    until: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Remembered {
    dismissed: Vec<Dismissed>,
    same: Vec<Same>,
}

#[derive(Debug, Default)]
pub struct Notifications {
    all: BTreeMap<Key, Mirror>,
    remembered: Remembered,
    opened: HashMap<Device, u64>,
    closed: HashMap<Device, u64>,
    /// Devices that are connected, but keep theirs for themselves
    silent: BTreeSet<Device>,
    is_watched: bool,
    /// The keys of ours that are shown now
    ours: HashMap<String, String>,
}

/// A name that says what a picture means. Pictures themselves aren't sent, and paths would be those of another computer.
pub fn icon(icon: &str) -> Option<String> {
    let is_fine = |name: &&str| {
        let Some((kind, name)) = name.split_once(':') else {
            return false;
        };
        let is_plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
        matches!(kind, "sf" | "fd" | "app") && !name.is_empty() && name.chars().all(is_plain)
    };
    let names: Vec<&str> = icon.split(' ').filter(is_fine).take(4).collect();
    (!names.is_empty()).then(|| names.join(" "))
}

fn hash(object: &Object) -> String {
    let mut hasher = blake3::Hasher::new();
    for name in ["summary", "body", "app-id", "category", "progress"] {
        hasher.update(object.text(name).as_bytes());
        hasher.update(&[0]);
    }
    hasher.finalize().to_hex()[..32].to_owned()
}

fn same_key(object: &Object) -> Option<&str> {
    let key = object.get("same")?;
    (1..=200).contains(&key.len()).then_some(key)
}

/// Whether it is only an image of one that belongs to a device that isn't this one
fn is_mirrored(id: &str, object: &Object) -> bool {
    object.has("from-device") || crate::objects::owner(id) == "together"
}

/// Whether someone has turned on there that we show its notifications. `None` if it hasn't said anything yet.
fn gives(device: &str, cx: &Cx) -> Option<bool> {
    let uses = cx.far(device, Feature::Notifications)?.of("device-use");
    (!uses.is_empty()).then(|| uses.iter().any(|(_, u)| u.has("gives")))
}

impl Notifications {
    pub fn new(remembered: Remembered) -> Self {
        Self {
            remembered,
            ..Self::default()
        }
    }

    // -- What there should be ---------------------------------------------------

    /// What is shown for one that is there
    fn props(&self, device: &str, object: &Object, is_quiet: bool, cx: &Cx) -> Vec<Prop> {
        let app = line(object.text("app"), 60);
        let mut props = vec![
            val("app", app.as_str()),
            val("from-device", cx.name(device)),
        ];
        let is_id = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
        let app_id = object.text("app-id");
        if (1..=128).contains(&app_id.len()) && app_id.chars().all(is_id) {
            props.push(val("app-id", app_id));
        }
        props.extend(icon(object.text("icon")).map(|i| val("icon", i)));
        let category = object.text("category");
        if object.has("sensitive") && self.is_watched {
            let is_message = ["email", "im", "call"]
                .iter()
                .any(|c| category.starts_with(c));
            let what = if is_message {
                tr!("New message")
            } else {
                tr!("New notification")
            };
            let app = if app.is_empty() { cx.name(device) } else { app };
            props.extend([val("summary", app), val("body", what)]);
        } else {
            props.push(val("summary", line(object.text("summary"), 200)));
            let body = clean(object.text("body"), 2000);
            props.extend((!body.is_empty()).then(|| val("body", body)));
            let progress = object
                .number("progress")
                .filter(|p| (0.0..=100.0).contains(p));
            props.extend(progress.map(|p| val("progress", format!("{p:.0}"))));
        }
        let urgency = object.text("urgency");
        let is_urgent = urgency == "critical";
        if ["low", "normal", "critical"].contains(&urgency) {
            props.push(val("urgency", urgency));
        }
        let timeout = object.number("timeout").filter(|t| (0.0..1e9).contains(t));
        props.extend(timeout.map(|t| val("timeout", format!("{t:.0}"))));
        if category.len() <= 64 && category.chars().all(is_id) && !category.is_empty() {
            props.push(val("category", category));
        }
        for name in ["sensitive", "default", "transient"] {
            props.extend(object.has(name).then(|| flag(name)));
        }
        props.extend(same_key(object).map(|key| val("same", key)));
        props.extend((is_quiet && !is_urgent).then(|| flag("quiet")));
        props
    }

    fn is_wanted(&self, device: &str, id: &str, object: &Object, cx: &Cx) -> bool {
        let is_off = |name: &str| {
            let name = name.to_lowercase();
            !name.is_empty() && cx.choices.quiet_apps.contains(&name)
        };
        if is_mirrored(id, object) || is_off(object.text("app")) || is_off(object.text("app-id")) {
            return false;
        }
        // The first one that has shown it goes on doing so.
        let same = same_key(object);
        let mut known = self.remembered.same.iter();
        let holder = same.and_then(|key| known.find(|s| s.key == key));
        holder.is_none_or(|s| s.device == device)
    }

    // -- Changes ----------------------------------------------------------------

    /// Ours have changed, or whether someone else can see the screen.
    pub fn here(&mut self, changed: &[String], presence: &Presence, cx: &mut Cx) {
        let mut is_new = false;
        for id in changed {
            let key = match cx.objects.get(id) {
                Some(o) if o.kind == "notification" && !is_mirrored(id, o) => same_key(o),
                _ => None,
            };
            match key.map(str::to_owned) {
                Some(key) => {
                    self.ours.insert(id.clone(), key.clone());
                    is_new |= self.hold(&key, "", cx);
                }
                None => {
                    // It was dismissed or read here, so nobody needs to see it anywhere else.
                    if let Some(key) = self.ours.remove(id) {
                        self.dismiss_same(&key, cx);
                    }
                }
            }
        }
        let is_watched = cx.is_watched();
        if is_new || self.is_watched != is_watched {
            self.is_watched = is_watched;
            self.refresh(presence, cx);
        }
    }

    /// Remember who shows it. Returns whether someone else did so before.
    fn hold(&mut self, key: &str, device: &str, cx: &mut Cx) -> bool {
        let until = cx.clock + REMEMBERED;
        let same = &mut self.remembered.same;
        let is_other = match same.iter_mut().find(|s| s.key == key) {
            Some(same) => {
                let is_other = same.device != device;
                // The one that is here can be shown without a connection.
                if device.is_empty() {
                    same.device.clear();
                }
                is_other
            }
            None => {
                same.push(Same {
                    key: key.to_owned(),
                    device: device.to_owned(),
                    until,
                });
                false
            }
        };
        self.save(cx);
        is_other
    }

    pub fn refresh(&mut self, presence: &Presence, cx: &mut Cx) {
        for device in cx.open(Feature::Notifications) {
            self.look(&device, presence, cx);
        }
        // Those that aren't there only change by what is chosen here.
        let is_off = |object: &Mirror| {
            let of = |name| get(&object.props, name).unwrap_or_default().to_lowercase();
            let apps = &cx.choices.quiet_apps;
            apps.contains(&of("app")) || apps.contains(&of("app-id"))
        };
        let gone: Vec<Key> = self
            .all
            .iter()
            .filter(|(_, m)| is_off(m))
            .map(|(k, _)| k.clone())
            .collect();
        for key in gone {
            self.remove(&key, cx);
        }
    }

    /// Compare what is there with what we show of it.
    pub fn look(&mut self, device: &str, presence: &Presence, cx: &mut Cx) {
        match gives(device, cx) {
            Some(true) => {
                if self.silent.remove(device) {
                    // What has been there for a while isn't new.
                    self.closed.remove(device);
                    self.opened(device, cx);
                }
            }
            // It comes with the first things that we hear.
            None if self.is_settling(device, cx.now) => return,
            _ => return self.be_silent(device, cx),
        }
        let Some(far) = cx.far(device, Feature::Notifications) else {
            return;
        };
        type Found = (String, Object, Vec<(String, String)>);
        let actions = |far: &Objects, id: &str| -> Vec<(String, String)> {
            let all = far
                .children(id)
                .into_iter()
                .filter(|(_, a)| a.kind == "action");
            all.map(|(id, a)| (id.clone(), line(a.text("label"), 40)))
                .filter(|(_, label)| !label.is_empty())
                .take(MOST_ACTIONS)
                .collect()
        };
        let there = far.of("notification");
        let found: Vec<Found> = there
            .iter()
            .rev()
            .filter(|(id, o)| self.is_wanted(device, id, o, cx))
            .take(MOST)
            .map(|(id, o)| ((*id).clone(), (*o).clone(), actions(far, id)))
            .collect();
        let ids: Vec<String> = there.iter().map(|(id, _)| (*id).clone()).collect();
        let is_settling = self.is_settling(device, cx.now);
        for (id, object, actions) in found.into_iter().rev() {
            if let Some(key) = same_key(&object).map(str::to_owned)
                && !self.remembered.same.iter().any(|s| s.key == key)
            {
                self.hold(&key, device, cx);
            }
            self.show(device, id, &object, actions, presence, cx);
        }
        // What isn't there any more isn't here either. Right after connecting, there may be more to come.
        let is_left = |(d, id): &Key| {
            let object = cx.far(d, Feature::Notifications).and_then(|f| f.get(id));
            object.is_none_or(|o| !self.is_wanted(d, id, o, cx))
        };
        let mine = self.all.keys().filter(|(d, _)| d == device);
        let gone: Vec<Key> = mine.filter(|key| is_left(key)).cloned().collect();
        for key in gone {
            if !is_settling || ids.contains(&key.1) {
                self.remove(&key, cx);
            }
        }
    }

    /// That device doesn't want its notifications here.
    fn be_silent(&mut self, device: &str, cx: &mut Cx) {
        self.silent.insert(device.to_owned());
        let mine = self.all.keys().filter(|(d, _)| d == device);
        let mine: Vec<Key> = mine.cloned().collect();
        for key in mine {
            self.remove(&key, cx);
        }
        // Others may show the same things now.
        let same = &mut self.remembered.same;
        let before = same.len();
        same.retain(|s| s.device != device);
        if same.len() != before {
            self.save(cx);
        }
    }

    fn is_settling(&self, device: &str, now: u64) -> bool {
        self.opened
            .get(device)
            .is_some_and(|at| now < at + SETTLING)
    }

    fn show(
        &mut self,
        device: &str,
        object_id: String,
        object: &Object,
        actions: Vec<(String, String)>,
        presence: &Presence,
        cx: &mut Cx,
    ) {
        let key = (device.to_owned(), object_id);
        let hash = hash(object);
        let is_it = |d: &Dismissed| d.device == key.0 && d.object == key.1;
        if let Some(at) = self.remembered.dismissed.iter().position(is_it) {
            // Someone has dismissed it while there was no connection.
            let old = self.remembered.dismissed.remove(at);
            self.save(cx);
            if old.hash == hash {
                self.close_there(&key, cx);
                // It can come again before the app there has heard of that.
                let mirror = Mirror {
                    id: format!("n{}", cx.number()),
                    hash,
                    props: Vec::new(),
                    actions,
                    shown: object.shown,
                    is_quiet: true,
                    is_gone: true,
                    is_used: false,
                };
                self.all.insert(key, mirror);
                return;
            }
        }
        let old = self.all.get(&key);
        let is_same = old.is_some_and(|m| m.hash == hash && m.actions == actions);
        let is_again = old.is_some_and(|m| m.shown != object.shown);
        // Only one that comes with `+` again is shown again, and not each change.
        if !is_again && old.is_some_and(|m| m.is_gone) {
            return;
        }
        // After a new connection, all come again. Those that we have aren't new.
        let is_settling = self.is_settling(device, cx.now);
        if is_same && is_settling && old.is_some_and(|m| m.is_gone) {
            if let Some(mirror) = self.all.get_mut(&key) {
                mirror.shown = object.shown;
            }
            return;
        }
        let missed = self.closed.get(device).map(|at| cx.now.saturating_sub(*at));
        let is_late = is_settling && missed.is_none_or(|m| m > MISSED);
        let is_new = old.is_none_or(|m| m.is_gone) || (is_again && !(is_same && is_settling));
        let is_quiet = match old {
            Some(old) if !is_new => old.is_quiet,
            _ => is_late || !presence.is_here(cx),
        };
        let props = self.props(device, object, is_quiet, cx);
        let id = match old {
            Some(old) => old.id.clone(),
            None => format!("n{}", cx.number()),
        };
        if let Some(old) = old
            && !is_new
            && old.actions == actions
        {
            let changed = difference(&old.props, &props);
            if !changed.is_empty() {
                cx.here.patch("notification", &id, &changed);
            }
        } else {
            if old.is_some_and(|o| o.actions != actions) {
                cx.here.remove("notification", &id);
            }
            cx.here.put_with("notification", &id, &props, |page| {
                for (i, (_, label)) in actions.iter().enumerate() {
                    page.put(
                        "action",
                        &format!("{id}-{i}"),
                        &[val("label", label.as_str())],
                    );
                }
            });
        }
        let mirror = Mirror {
            id,
            hash,
            props,
            actions,
            shown: object.shown,
            is_quiet,
            is_gone: false,
            is_used: old.is_some_and(|o| o.is_used) && is_same,
        };
        self.all.insert(key, mirror);
    }

    fn remove(&mut self, key: &Key, cx: &mut Cx) {
        if let Some(mirror) = self.all.remove(key)
            && !mirror.is_gone
        {
            cx.here.remove("notification", &mirror.id);
        }
    }

    // -- What people do ---------------------------------------------------------

    fn close_there(&self, key: &Key, cx: &mut Cx) -> bool {
        let reason = [val("reason", "dismissed")];
        cx.event_there(&key.0, Feature::Notifications, "close", &key.1, &reason)
    }

    /// Dismiss it everywhere, now or when the device is there again.
    fn dismiss(&mut self, key: &Key, cx: &mut Cx) {
        let Some(mirror) = self.all.get(key) else {
            return;
        };
        let same = get(&mirror.props, "same").map(str::to_owned);
        let hash = mirror.hash.clone();
        if !self.close_there(key, cx) {
            let dismissed = &mut self.remembered.dismissed;
            dismissed.retain(|d| (&d.device, &d.object) != (&key.0, &key.1));
            dismissed.push(Dismissed {
                device: key.0.clone(),
                object: key.1.clone(),
                hash,
                until: cx.clock + REMEMBERED,
            });
            let too_many = dismissed.len().saturating_sub(MOST_REMEMBERED);
            dismissed.drain(..too_many);
            self.save(cx);
        }
        // It is gone here at once, whatever happens there.
        if let Some(mirror) = self.all.get_mut(key) {
            mirror.is_gone = true;
            cx.here.remove("notification", &mirror.id);
        }
        if let Some(same) = same {
            self.dismiss_same(&same, cx);
        }
    }

    /// The same thing may be on other devices, too.
    fn dismiss_same(&mut self, same: &str, cx: &mut Cx) {
        for device in cx.open(Feature::Notifications) {
            if gives(&device, cx) != Some(true) {
                continue;
            }
            let far = cx.far(&device, Feature::Notifications);
            let all = far.map(|f| f.of("notification")).unwrap_or_default();
            let is_it = |id: &str, o: &Object| same_key(o) == Some(same) && !is_mirrored(id, o);
            let all = all.into_iter().filter(|(id, o)| is_it(id, o));
            let all: Vec<Key> = all.map(|(id, _)| (device.clone(), id.clone())).collect();
            for key in all {
                self.close_there(&key, cx);
            }
        }
    }

    /// Something was done with one of ours. `None` if it isn't one.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop], cx: &mut Cx) -> Option<bool> {
        let (id, action) = match id.split_once('-') {
            Some((id, action)) => (id, Some(action.parse::<usize>().ok()?)),
            None => (id, None),
        };
        let found = self.all.iter_mut().find(|(_, m)| m.id == id);
        let (key, mirror) = found?;
        let key = key.clone();
        match (kind, action) {
            ("close", None) if get(props, "reason") == Some("expired") => {
                // The device that it is from decides by itself how long it is there.
                mirror.is_gone = true;
                cx.here.remove("notification", id);
            }
            ("close", None) => self.dismiss(&key, cx),
            ("activate", action) => {
                let target = match action {
                    Some(action) => mirror.actions.get(action)?.0.clone(),
                    None => key.1.clone(),
                };
                if mirror.is_used {
                    return Some(true);
                }
                let feature = Feature::Notifications;
                // Nobody expects that a reply is sent hours later, so this isn't kept for then.
                if !cx.event_there(&key.0, feature, "activate", &target, &[]) {
                    return Some(false);
                }
                mirror.is_used = true;
            }
            _ => return None,
        }
        Some(true)
    }

    // -- Connections and time ---------------------------------------------------

    pub fn opened(&mut self, device: &str, cx: &mut Cx) {
        self.opened.insert(device.to_owned(), cx.now);
        cx.wake_at(cx.now + SETTLING);
    }

    pub fn closed(&mut self, device: &str, cx: &mut Cx) {
        self.opened.remove(device);
        self.silent.remove(device);
        self.closed.insert(device.to_owned(), cx.now);
    }

    pub fn tick(&mut self, presence: &Presence, cx: &mut Cx) {
        let now = cx.now;
        let settled = self.opened.iter().filter(|(_, at)| **at + SETTLING <= now);
        let settled: Vec<Device> = settled.map(|(device, _)| device.clone()).collect();
        for device in settled {
            self.look(&device, presence, cx);
            // From now on, everything is new.
            self.opened.remove(&device);
        }
        let closed = &self.closed;
        let is_over = |device: &Device| {
            // What isn't allowed any more is gone at once. If the device is only away, it stays for a while.
            let is_allowed = cx.devices.get(device).is_some_and(|d| {
                d.is_own && !d.is_shared && d.granted.contains(&Feature::Notifications)
            });
            let is_away = !cx.is_open(device, Feature::Notifications)
                && closed.get(device).is_none_or(|at| at + AWAY <= now);
            !is_allowed || is_away
        };
        let over: Vec<Key> = self.all.keys().filter(|k| is_over(&k.0)).cloned().collect();
        for key in over {
            self.remove(&key, cx);
        }
        let clock = cx.clock;
        let before = self.remembered.clone();
        // One that is far ahead is from a time when the clock was wrong.
        let is_kept = |until: i64| (clock..=clock + REMEMBERED).contains(&until);
        self.remembered.dismissed.retain(|d| is_kept(d.until));
        self.remembered.same.retain(|s| is_kept(s.until));
        let too_many = self.remembered.same.len().saturating_sub(MOST_REMEMBERED);
        self.remembered.same.drain(..too_many);
        if self.remembered != before {
            self.save(cx);
        }
    }

    fn save(&self, cx: &mut Cx) {
        if let Ok(text) = serde_json::to_string(&self.remembered) {
            cx.work.push(Work::Save("notifications.json", text));
        }
    }
}
