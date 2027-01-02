//! What is on the screens: windows, apps, and all that one sees. It is only followed while an agent may see something, and
//! without what the firewall keeps from us, such as what is in the windows of Passwords.

use std::collections::BTreeSet;

use byo::Command;
use byo::tree::{ObjectState, ObjectTree, PropValue};
use byo_kit::out::SharedOut;

/// What is needed to know which windows and apps there are
pub const WINDOWS: &[&str] = &[
    "window-info",
    "space",
    "screen",
    "application",
    "key-bindings",
];
/// What is in windows
pub const SHOWN: &[&str] = &["view", "text", "layer"];
pub const SETTINGS: &[&str] = &["settings-domain"];

/// Apps that agents never see or use, whatever someone has allowed: what has passwords, and what says what agents
/// may do, or has all settings. The firewall has a rule for the same ones.
const NEVER: [&str; 5] = [
    "org.byo.Passwords",
    "org.byo.Agents",
    "org.byo.Rules",
    "org.byo.ConfigEditor",
    // It shows what is in all other windows.
    "org.byo.AccessibilityInspector",
];
/// The same for programs that make windows without being an app
const NEVER_BY: [&str; 12] = [
    "app-byo-keyring",
    "app-byo-agents",
    "app-byo-rules",
    "app-byo-config-editor",
    "app-byo-accessibility-inspector",
    "assistant",
    "passwords",
    "permissions",
    "lock",
    "rules",
    "elevation",
    "network-firewall",
];

pub type Object = ObjectState<String, ()>;

#[derive(Default)]
pub struct Desk {
    pub tree: ObjectTree,
    observed: BTreeSet<&'static str>,
}

/// A window of an app
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Window {
    /// The `app-window`, which gets messages
    pub id: String,
    /// The view that it is drawn in
    pub view: String,
    pub title: String,
    /// What agents and people know the app by, and its name
    pub app: String,
    pub app_name: String,
    pub mode: String,
    pub space: String,
    pub screen: String,
    pub order: f64,
    pub is_active: bool,
    pub is_minimized: bool,
    /// Never for agents
    pub is_secret: bool,
}

/// An app that is installed or has windows
#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    /// What takes `?launch`
    pub object: Option<String>,
    pub is_running: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub id: String,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub is_main: bool,
}

pub fn text<'a>(object: &'a Object, name: &str) -> &'a str {
    match object.props.get(name) {
        Some(PropValue::Str(text)) => text,
        _ => "",
    }
}

pub fn has(object: &Object, name: &str) -> bool {
    object.props.contains_key(name)
}

fn number(object: &Object, name: &str) -> f64 {
    text(object, name).parse().unwrap_or(0.0)
}

/// The program that has made something
pub fn owner(id: &str) -> &str {
    id.split_once(':').map_or("", |(owner, _)| owner)
}

/// Whether that is what someone calls an app
pub fn is_named(app: &App, name: &str) -> bool {
    let is_it = |word: &str| word.to_lowercase() == name.to_lowercase();
    // Without an `application` object, its ID is all that there is.
    is_it(&app.id) || is_it(&app.name) || app.id.rsplit('.').next().is_some_and(is_it)
}

/// Whether agents may never see or use it. Programs that are started more than once have a number at the end.
pub fn is_never(app: &str, owner: &str, blocked: &[String]) -> bool {
    let is_ours = |name: &&str| {
        let rest = owner.strip_prefix(*name);
        rest.is_some_and(|r| r.is_empty() || r.starts_with(['-', '.']))
    };
    NEVER.contains(&app)
        || NEVER_BY.iter().any(is_ours)
        || blocked.iter().any(|b| b == app || b == owner)
}

impl Desk {
    /// Returns whether there is something new to wait for.
    pub fn observe(&mut self, types: &'static [&'static str], out: &SharedOut) -> bool {
        let new: Vec<&str> = types
            .iter()
            .copied()
            .filter(|t| !self.observed.contains(t))
            .collect();
        if new.is_empty() {
            return false;
        }
        out.batch(|em| em.observe_many(&new));
        self.observed.extend(new);
        true
    }

    pub fn forget(&mut self, out: &SharedOut) {
        let all: Vec<&str> = std::mem::take(&mut self.observed).into_iter().collect();
        if !all.is_empty() {
            out.batch(|em| em.unobserve_many(&all));
            self.tree = ObjectTree::new();
        }
    }

    /// From now on, only hear about these, as long as more was known than that.
    pub fn only(&mut self, types: &'static [&'static str], out: &SharedOut) {
        if self.observed.iter().any(|t| !types.contains(t)) {
            self.forget(out);
            self.observe(types, out);
        }
    }

    /// Whether there is a window that only people may press something in, such as a question about what a program may do
    pub fn asks_people(&self) -> bool {
        let all = self.tree.objects_of_type("window-info").into_iter();
        all.into_iter()
            .any(|w| has(w, "only-people") && !has(w, "minimized"))
    }

    pub fn apply(&mut self, commands: &[Command]) {
        if !self.observed.is_empty() {
            self.tree.apply(commands, str::to_owned, |_, _| ());
        }
    }

    pub fn screens(&self) -> Vec<Screen> {
        let all = self.tree.objects_of_type("screen").into_iter();
        all.map(|s| Screen {
            id: s.id.clone(),
            name: text(s, "name").to_owned(),
            x: number(s, "x"),
            y: number(s, "y"),
            width: number(s, "width"),
            height: number(s, "height"),
            is_main: has(s, "main"),
        })
        .collect()
    }

    /// Those in front are first.
    pub fn windows(&self, blocked: &[String]) -> Vec<Window> {
        let apps = self.apps();
        let infos = self.tree.objects_of_type("window-info");
        let parent = |info: &Object| {
            let id = text(info, "parent");
            infos
                .iter()
                .find(|i| !id.is_empty() && text(i, "window") == id)
        };
        let of = |info: &Object| {
            let id = text(info, "window");
            match text(info, "app-id") {
                "" => owner(id).to_owned(),
                app => app.to_owned(),
            }
        };
        let window = |info: &&Object| {
            let id = text(info, "window").to_owned();
            let is_secret =
                |info: &Object| is_never(&of(info), owner(text(info, "window")), blocked);
            // A dialog belongs to the app that it is for, whoever has made it. They could be in a circle.
            let mut is_hidden = is_secret(info);
            let mut top = *info;
            for _ in 0..8 {
                let Some(next) = parent(top) else {
                    break;
                };
                top = next;
                is_hidden |= is_secret(top);
            }
            let app = of(top);
            let found = apps.iter().find(|a| a.id == app);
            Window {
                view: match text(info, "view") {
                    // It is one of whoever says so.
                    view if !view.is_empty() && !view.contains(':') => {
                        format!("{}:{view}", owner(&info.id))
                    }
                    view => view.to_owned(),
                },
                title: text(info, "title").to_owned(),
                app_name: found.map_or_else(|| app.clone(), |a| a.name.clone()),
                app,
                mode: text(info, "mode").to_owned(),
                space: text(info, "space").to_owned(),
                screen: text(info, "screen").to_owned(),
                order: number(info, "order"),
                is_active: has(info, "active"),
                is_minimized: has(info, "minimized"),
                is_secret: is_hidden,
                id,
            }
        };
        let mut all: Vec<Window> = infos.iter().map(window).collect();
        all.sort_by(|a, b| b.order.total_cmp(&a.order));
        all
    }

    /// Whether another window could be in front of one that is on the screen now
    pub fn is_behind(&self, window: &Window, all: &[Window]) -> bool {
        let spaces = self.tree.objects_of_type("space");
        // With one screen, only `current` says so.
        let is_there = |s: &&Object| has(s, "shown") || has(s, "current");
        let mut shown = spaces.iter().filter(|s| is_there(s));
        let is_shown = spaces.is_empty() || shown.any(|s| text(s, "number") == window.space);
        let is_above = |w: &Window| {
            !w.is_minimized
                && w.order > window.order
                && (&w.space, &w.screen) == (&window.space, &window.screen)
        };
        is_shown && !window.is_minimized && all.iter().any(is_above)
    }

    /// Those that are installed
    pub fn apps(&self) -> Vec<App> {
        let all = self.tree.objects_of_type("application").into_iter();
        let all = all.filter(|a| !has(a, "hidden"));
        let app = |a: &Object| App {
            id: match text(a, "app-id") {
                "" => a.id.rsplit(':').next().unwrap_or_default().to_owned(),
                id => id.to_owned(),
            },
            name: text(a, "name").to_owned(),
            object: Some(a.id.clone()),
            is_running: has(a, "running"),
        };
        all.map(app).collect()
    }

    /// The same, and those that only have windows
    pub fn all_apps(&self, blocked: &[String]) -> Vec<App> {
        let mut all = self.apps();
        all.retain(|a| !is_never(&a.id, "", blocked));
        for window in self.windows(blocked).into_iter().filter(|w| !w.is_secret) {
            match all.iter_mut().find(|a| a.id == window.app) {
                Some(app) => app.is_running = true,
                None => all.push(App {
                    id: window.app,
                    name: window.app_name,
                    object: None,
                    is_running: true,
                }),
            }
        }
        all
    }

    /// The views of menus and the like, and what each is for
    pub fn popups(&self) -> impl Iterator<Item = (&Object, Vec<&str>)> {
        let all = self
            .tree
            .roots()
            .into_iter()
            .filter_map(|id| self.tree.get(id));
        let all = all.filter(|o| owner(&o.id) == "popups" && has(o, "for"));
        all.map(|o| (o, text(o, "for").split_whitespace().collect()))
    }

    /// Whether something belongs to a window: it is that, or what its program has made, or in its view
    pub fn is_of(&self, id: &str, window: &Window) -> bool {
        let mut at = Some(id);
        while let Some(id) = at {
            if id == window.view || id == window.id {
                return true;
            }
            at = self
                .tree
                .get(&id.to_owned())
                .and_then(|o| o.parent.as_deref());
        }
        // What is for a program is for its windows, but there are some that make windows for others.
        let maker = owner(&window.id);
        maker == owner(id) && !matches!(maker, "" | "wayland" | "files" | "controls")
    }

    /// The menus that belong to one of these windows
    pub fn popups_of(&self, windows: &[&Window]) -> Vec<String> {
        let is_its = |ids: &[&str]| {
            ids.iter()
                .any(|id| windows.iter().any(|w| self.is_of(id, w)))
        };
        let all = self.popups().filter(|(_, ids)| is_its(ids));
        let mut all: Vec<String> = all.map(|(popup, _)| popup.id.clone()).collect();
        // Always in the same order, so that nothing has to be told again
        all.sort();
        all
    }
}

impl Desk {
    /// How many pixels the sharpest screen has for a logical one
    pub fn density(&self) -> f64 {
        let all = self.tree.objects_of_type("screen").into_iter();
        let scales = all.map(|s| number(s, "scale"));
        scales.fold(1.0, f64::max).min(3.0)
    }
}
