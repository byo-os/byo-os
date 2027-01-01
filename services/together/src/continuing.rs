//! Going on with something on another device. An app says what one does in it in an `activity`. Other devices only hear
//! which app that is, and get the rest once someone chooses it there. See `TOGETHER.md`.

use std::collections::{BTreeMap, VecDeque};

use byo::Prop;
use byo_kit::opening::asked_by;
use byo_kit::out::{flag, val};
use byo_kit::props::get;
use byo_kit::{tr, tr_later, tr_now};

use crate::cx::{Cx, Device, Feature, line};
use crate::notifications::icon;
use crate::objects::{Object, local, owner};

/// How long something is offered after someone has stopped doing it
const STAYS: u64 = 600_000;

/// How long the other device may take to say what it is
const PATIENCE: u64 = 5000;
/// And the app here to open it
const OPENING: u64 = 20_000;

/// As much as an app can say about where someone is in something
const LARGEST_STATE: usize = 3 * 1024;
const LONGEST_URL: usize = 8 * 1024;
const LONGEST_TITLE: usize = 200;

/// Nothing else is opened, as others could do harm with a `file:` or an address that an app reacts to.
const SCHEMES: [&str; 4] = ["http", "https", "geo", "mailto"];

const MOST: usize = 5;

/// What is done here, as others hear of it
#[derive(Debug)]
struct Own {
    /// Our object, without our name
    id: String,
    /// The `activity`
    of: String,
    /// When its window was the active one last
    at: u64,
    props: Vec<Prop>,
}

#[derive(Debug)]
struct Item {
    id: String,
    props: Vec<Prop>,
}

/// A way to open something, the best first
#[derive(Debug, Clone, PartialEq)]
enum Way {
    /// The object of an app here that knows the type
    App(String),
    Url,
    /// The app there, but in a window here, so that it changes the file itself and not a copy
    Document,
}

#[derive(Debug)]
struct Opening {
    device: Device,
    /// The seat, and what was pressed
    by: Vec<Prop>,
    ways: VecDeque<Way>,
    /// What it is, once the other device has said that
    what: Vec<Prop>,
    /// What the app is called on the other device
    program: String,
    asked: u64,
    until: u64,
    /// There was no connection for the last way.
    is_offline: bool,
}

#[derive(Debug, Default)]
pub struct Continuing {
    own: Option<Own>,
    items: BTreeMap<(Device, String), Item>,
    opening: Vec<Opening>,
    /// A message that something couldn't be opened, and until when it is shown
    problem: Option<(String, u64)>,
}

fn is_type(kind: &str) -> bool {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    (1..=128).contains(&kind.len()) && kind.chars().all(is_fine)
}

fn is_url(url: &str) -> bool {
    let scheme = url.split_once(':').map(|(s, _)| s.to_ascii_lowercase());
    let is_known = scheme.is_some_and(|s| SCHEMES.contains(&s.as_str()));
    let is_odd = |c: char| c.is_control() || c.is_whitespace();
    is_known && url.len() <= LONGEST_URL && !url.contains(is_odd)
}

fn is_document(path: &str) -> bool {
    path.starts_with('/')
        && path.len() <= 4096
        && !path.contains(char::is_control)
        && !path.split('/').any(|part| part == "..")
}

/// All that an `activity` says, if it makes sense
fn content(object: &Object) -> Vec<Prop> {
    let mut all = Vec::new();
    let mut add = |name: &str, is_fine: &dyn Fn(&str) -> bool| {
        let value = object.get(name).filter(|v| is_fine(v));
        all.extend(value.map(|v| val(name, v)));
    };
    add("type", &is_type);
    add("url", &is_url);
    add("state", &|s| s.len() <= LARGEST_STATE);
    add("document", &is_document);
    let title = line(object.text("title"), LONGEST_TITLE);
    if !title.is_empty() && !all.is_empty() {
        all.push(val("title", title));
    }
    all
}

impl Continuing {
    // -- What is done here ------------------------------------------------------

    /// The activity of the window that someone uses, and the app of that
    fn active(cx: &Cx) -> Option<(String, String)> {
        let windows = cx.objects.of("window-info");
        let (_, window) = windows.into_iter().find(|(_, w)| w.has("active"))?;
        let name = window.text("window");
        let is_it = |id: &str, a: &Object| {
            let of = a.text("window");
            // Its app says it without its own name.
            of == name || (owner(id) == owner(name) && of == local(name))
        };
        let mut activities = cx.objects.of("activity").into_iter().rev();
        let (id, _) = activities.find(|(id, a)| is_it(id, a))?;
        Some((id.clone(), window.text("app-id").to_owned()))
    }

    pub fn here(&mut self, cx: &mut Cx) {
        let is_on = cx.choices.has(Feature::Continue) && cx.first("lock").is_none();
        if let Some((of, app_id)) = Self::active(cx).filter(|_| is_on) {
            self.share(&of, &app_id, cx);
        }
        let is_gone = |own: &Own| cx.objects.get(&own.of).is_none();
        if self.own.as_ref().is_some_and(is_gone) {
            self.withdraw(cx);
        }
        self.look(cx);
    }

    fn share(&mut self, of: &str, app_id: &str, cx: &mut Cx) {
        let Some(activity) = cx.objects.get(of) else {
            return;
        };
        let content = content(activity);
        let has = |name| get(&content, name).is_some();
        // Without any of these, nobody could open it.
        if !has("type") && !has("url") && !has("document") {
            return self.withdraw(cx);
        }
        let apps = cx.objects.of("application");
        let app = apps.into_iter().find(|(_, a)| a.text("app-id") == app_id);
        let name = app.map(|(_, a)| line(a.text("name"), 60));
        let icon = app.and_then(|(_, a)| icon(a.text("icon")));
        let mut props = vec![val("app-id", app_id), val("app", name.unwrap_or_default())];
        props.extend(icon.map(|i| val("icon", i)));
        props.extend(app.map(|(id, _)| val("program", program(local(id), app_id))));
        props.extend(get(&content, "type").map(|t| val("type", t)));
        for (name, has_it) in [("has-url", has("url")), ("has-document", has("document"))] {
            props.extend(has_it.then(|| flag(name)));
        }
        if self.own.as_ref().is_none_or(|own| own.of != of) {
            self.withdraw(cx);
            self.own = Some(Own {
                id: format!("a{:x}-{}", cx.clock.max(0), cx.number()),
                of: of.to_owned(),
                at: cx.now,
                props: Vec::new(),
            });
        }
        if let Some(own) = &mut self.own {
            own.at = cx.now;
            if own.props != props {
                cx.here.put("shared-activity", &own.id, &props);
                own.props = props;
            }
            cx.wake_at(own.at + STAYS);
        }
    }

    fn withdraw(&mut self, cx: &mut Cx) {
        if let Some(own) = self.own.take() {
            cx.here.remove("shared-activity", &own.id);
        }
    }

    /// Another device goes on with it.
    pub fn request(&mut self, kind: &str, seq: u64, id: &str, cx: &mut Cx) -> bool {
        if kind != "continue" {
            return false;
        }
        let own = self.own.as_ref().filter(|own| own.id == id);
        let activity = own.and_then(|own| cx.objects.get(&own.of));
        let props = activity.map_or_else(|| vec![val("error", "gone")], content);
        cx.answer("continue", seq, &props);
        true
    }

    // -- What is done elsewhere -------------------------------------------------

    /// How this device could open it
    fn ways(object: &Object, device: &str, cx: &Cx) -> VecDeque<Way> {
        let kind = object.text("type");
        let knows = |app: &Object| app.text("continues").split(' ').any(|t| t == kind);
        let mut apps = cx.objects.of("application");
        apps.retain(|(_, app)| is_type(kind) && knows(app));
        // The same app, or else any other
        apps.sort_by_key(|(_, app)| app.text("app-id") != object.text("app-id"));
        let app = apps.first().map(|(id, _)| Way::App((*id).clone()));
        let url = object.has("has-url").then_some(Way::Url);
        let document = object.has("has-document")
            && is_type(object.text("program"))
            && place(device, "/", cx).is_some();
        let document = document.then_some(Way::Document);
        [app, url, document].into_iter().flatten().collect()
    }

    /// Show what others do, as far as it could be opened here.
    pub fn look(&mut self, cx: &mut Cx) {
        let mut wanted = BTreeMap::new();
        for device in cx.open(Feature::Continue) {
            let far = cx.far(&device, Feature::Continue);
            // There is only one. If not, the newest counts.
            let last = far.and_then(|f| f.of("shared-activity").pop());
            let Some((id, object)) = last else {
                continue;
            };
            if Self::ways(object, &device, cx).is_empty() || wanted.len() >= MOST {
                continue;
            }
            let kind = cx.devices.get(&device).map_or("", |d| d.kind.as_str());
            let mut props = vec![
                val("from-device", cx.name(&device)),
                val("from-kind", kind),
                val("app", line(object.text("app"), 60)),
            ];
            if is_type(object.text("app-id")) {
                props.push(val("app-id", object.text("app-id")));
            }
            props.extend(icon(object.text("icon")).map(|i| val("icon", i)));
            wanted.insert((device, id.clone()), props);
        }
        self.items.retain(|key, item| {
            let is_kept = wanted.contains_key(key);
            if !is_kept {
                cx.here.remove("continue-item", &item.id);
            }
            is_kept
        });
        for (key, props) in wanted {
            match self.items.get_mut(&key) {
                Some(item) if item.props == props => {}
                Some(item) => {
                    cx.here.put("continue-item", &item.id, &props);
                    item.props = props;
                }
                None => {
                    let id = format!("h{}", cx.number());
                    cx.here.put("continue-item", &id, &props);
                    self.items.insert(key, Item { id, props });
                }
            }
        }
    }

    /// Someone wants to go on here. `None` if it isn't about one of ours.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop], cx: &mut Cx) -> Option<bool> {
        if self.problem.as_ref().is_some_and(|(p, _)| p == id) {
            self.clear_problem(cx);
            return Some(true);
        }
        let ((device, there), _) = self.items.iter().find(|(_, o)| o.id == id)?;
        if kind != "activate" {
            return Some(false);
        }
        let (device, there) = (device.clone(), there.clone());
        let far = cx.far(&device, Feature::Continue);
        let object = far.and_then(|f| f.get(&there));
        let ways = object.map(|o| Self::ways(o, &device, cx));
        let program = object.map_or("", |o| o.text("program")).to_owned();
        let asked = cx.ask_there(&device, Feature::Continue, "continue", &there, &[]);
        let (Some(ways), Some(asked)) = (ways, asked) else {
            self.failed(&device, tr_now!(GONE), cx);
            return Some(true);
        };
        self.opening.push(Opening {
            device,
            by: asked_by(props),
            ways,
            what: Vec::new(),
            program,
            asked,
            until: cx.now + PATIENCE,
            is_offline: false,
        });
        cx.wake_at(cx.now + PATIENCE);
        Some(true)
    }

    pub fn answer(&mut self, seq: u64, props: &[Prop], cx: &mut Cx) -> bool {
        let Some(at) = self.opening.iter().position(|o| o.asked == seq) else {
            return false;
        };
        let mut opening = self.opening.remove(at);
        let is_wrong = get(props, "error").is_some();
        if opening.what.is_empty() {
            let object = Object {
                kind: String::new(),
                parent: None,
                props: props.to_vec(),
                shown: 0,
                order: 0,
            };
            opening.what = content(&object);
            if is_wrong || opening.what.is_empty() {
                self.failed(&opening.device, tr_now!(GONE), cx);
                return true;
            }
        } else if !is_wrong {
            return true;
        }
        opening.is_offline = get(props, "error") == Some("offline");
        self.open(opening, cx);
        true
    }

    /// Try the next way.
    fn open(&mut self, mut opening: Opening, cx: &mut Cx) {
        while let Some(way) = opening.ways.pop_front() {
            let what = &opening.what;
            let of = |name| get(what, name);
            let document = of("document").and_then(|p| place(&opening.device, p, cx));
            let mut props = opening.by.clone();
            let (kind, target) = match way {
                Way::App(app) if of("type").is_some() => {
                    // It couldn't open a file that is somewhere else.
                    let rest = what.iter().filter(|p| p.key() != "document");
                    props.extend(rest.cloned());
                    ("continue", app)
                }
                Way::Url if of("url").is_some() => {
                    props.extend(of("url").map(|url| val("url", url)));
                    ("open", "apps:opener".to_owned())
                }
                Way::Document => {
                    let Some((computer, place)) = document else {
                        continue;
                    };
                    props.extend([val("app", opening.program.as_str()), val("paths", place)]);
                    ("launch", computer)
                }
                _ => continue,
            };
            opening.asked = cx.ask(kind, &target, &props);
            opening.until = cx.now + OPENING;
            self.opening.push(opening);
            return;
        }
        let title = get(&opening.what, "title").filter(|t| !t.is_empty());
        let why = match title {
            _ if opening.is_offline => tr!("Its files can’t be reached.").to_owned(),
            Some(title) => tr!(
                "“{title}” can’t be opened on this device.",
                title = line(title, 60)
            ),
            None => tr!("It can’t be opened on this device.").to_owned(),
        };
        self.failed(&opening.device, &why, cx);
    }

    fn failed(&mut self, device: &str, why: &str, cx: &mut Cx) {
        self.clear_problem(cx);
        let id = format!("p{}", cx.number());
        let props = [
            val("app", tr!("Devices")),
            val("icon", "sf:laptopcomputer.and.iphone fd:computer"),
            val(
                "summary",
                tr!("Can’t continue from “{device}”", device = cx.name(device)),
            ),
            val("body", why),
            flag("transient"),
        ];
        cx.here.put("notification", &id, &props);
        self.problem = Some((id, cx.now + 60_000));
        cx.wake_at(cx.now + 60_000);
    }

    fn clear_problem(&mut self, cx: &mut Cx) {
        if let Some((id, _)) = self.problem.take() {
            cx.here.remove("notification", &id);
        }
    }

    pub fn tick(&mut self, cx: &mut Cx) {
        self.here(cx);
        let now = cx.now;
        let is_on = cx.choices.has(Feature::Continue);
        let is_over = |own: &Own| !is_on || own.at + STAYS <= now;
        if self.own.as_ref().is_some_and(is_over) {
            self.withdraw(cx);
        }
        let late: Vec<Opening> = self.opening.extract_if(.., |o| o.until <= now).collect();
        for opening in late {
            // An app that is slow with answering may still open it.
            if opening.what.is_empty() {
                self.failed(&opening.device, tr_now!(GONE), cx);
            }
        }
        if self.problem.as_ref().is_some_and(|(_, u)| *u <= now) {
            self.clear_problem(cx);
        }
    }
}

/// Why nothing is opened if the other device doesn't say what it is
const GONE: &str = tr_later!("The device didn’t respond, or it isn’t open there any more.");

/// The object of the other device in `byo-remote`, and the place of a file there
fn place(device: &str, path: &str, cx: &Cx) -> Option<(String, String)> {
    // If there is no connection, `?launch` makes one.
    let is_it = |c: &Object| local(c.text("device")) == device;
    let computers = cx.objects.of("remote-computer");
    let (id, computer) = computers.into_iter().find(|(_, c)| is_it(c))?;
    let name = computer.get("computer")?;
    is_document(path).then(|| (id.clone(), format!("remote://{name}{path}")))
}

/// What the app is called there, for `byo-remote`. The object of an app has other signs instead of dots.
fn program<'a>(object: &'a str, app_id: &'a str) -> &'a str {
    match app_id.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "_") == object {
        true => app_id,
        false => object,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_opened() {
        for url in ["https://byo.org/a?b#c", "geo:41.1,-8.6", "mailto:a@b.c"] {
            assert!(is_url(url), "{url}");
        }
        let bad = [
            "file:///etc/passwd",
            "javascript:x",
            "https://a b",
            "a",
            "",
            "https:x\ny",
        ];
        for url in bad {
            assert!(!is_url(url), "{url}");
        }
        assert!(is_document("/home/ana/a b.txt"));
        assert!(!is_document("a") && !is_document("/a/../b") && !is_document("/a\nb"));
        assert!(is_type("org.byo.maps.route") && !is_type("") && !is_type("a b"));
        assert_eq!(
            program("org_gnome_Maps", "org.gnome.Maps"),
            "org.gnome.Maps"
        );
        assert_eq!(program("byo-notes", "org.byo.Notes"), "byo-notes");
    }
}
