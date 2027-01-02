//! What all parts of this share: what is on the screen, the settings, and questions that still have to be answered.

use std::collections::{BTreeSet, HashMap};

use byo::Prop;
use byo::protocol::Command;
use byo::screens::Screens;
use byo::tree::ObjectTree;
use byo_access::rotor::Element;
use byo_kit::bar;
use byo_kit::keys::KeyStyle;
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, val};
use byo_kit::props::{get, has, number};

use crate::outline;

/// Left, top, width and height, in the plane of all screens
pub type Place = [f64; 4];

pub const DOMAIN: &str = "accessibility";
/// The mouse of whoever is here
pub const POINTER: &str = "compositor:pointer";
/// Our own keyboard, whose keys go to what has the focus of whoever is here
pub const KEYS: &str = "keys";

/// What is always known, as soon as anything is on
const WINDOWS: [&str; 10] = [
    "lock",
    "window-info",
    "space",
    "screen",
    "application",
    "menu",
    "menu-item",
    "commands",
    "command",
    "key-bindings",
];
/// What is in windows
const SHOWN: [&str; 3] = ["view", "text", "layer"];

/// What an answer is for
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// What is on a website
    Page(String),
    /// Something should be pressed: the button, and how often. The view if the answer is relative to that
    Press(Press),
    Around(Press, Place),
    /// Where the thing is that the reader is at, to show it
    Mark,
    /// Where the page is that this thing is on
    MarkedPage,
    /// What is below a finger, or below the pointer
    Touched,
    Hovered,
    Color,
    /// Everything, for numbers or to go through it
    Numbers,
    Scan,
    /// Of the text field that has the focus
    Typed,
    HoverTyped,
    Caret,
    CaretPlace,
    /// Where a picture is on the page of this view
    Picture(String),
    /// What is in a picture
    Description,
    /// Where something is that is shown in the inspector: on the page of this view, or on the screen, from there and with this size
    Inspected(String),
    InspectedPlace([f64; 2], Option<[f64; 2]>),
    /// What someone points at for the inspector
    Inspecting,
    /// Nobody needs to know.
    Nothing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Press {
    pub id: String,
    pub button: &'static str,
    pub times: u8,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Window {
    pub id: String,
    pub view: String,
    pub title: String,
    pub app: String,
    pub app_name: String,
    pub order: f64,
    pub is_active: bool,
    pub is_minimized: bool,
    pub is_dialog: bool,
}

pub struct Hub {
    pub out: SharedOut,
    pub settings: HashMap<String, String>,
    pub tree: ObjectTree,
    pub screens: Screens,
    observed: BTreeSet<&'static str>,
    asks: HashMap<(String, u64), Ask>,
    seqs: HashMap<&'static str, u64>,
    /// What was found on websites, by their views
    pub pages: HashMap<String, Vec<Element>>,
    asked_pages: BTreeSet<String>,
    /// What has the focus of whoever is here
    pub focus: Option<String>,
    /// The screen is locked, and nobody may hear what is behind that, or do something there. As for the compositor, only the prop
    /// `open` ends it, not that the object is gone.
    pub is_locked: bool,
    /// Something has changed in what one sees.
    pub is_new: bool,
    has_keys: bool,
    /// Knows what is in windows of Wayland and X11 apps
    #[cfg(target_os = "linux")]
    pub bridge: Option<crate::bus::Bridge>,
}

impl Hub {
    pub fn new(out: SharedOut) -> Self {
        Self {
            out,
            settings: HashMap::new(),
            tree: ObjectTree::new(),
            screens: Screens::default(),
            observed: BTreeSet::new(),
            asks: HashMap::new(),
            seqs: HashMap::new(),
            pages: HashMap::new(),
            asked_pages: BTreeSet::new(),
            focus: None,
            is_locked: false,
            is_new: false,
            has_keys: false,
            #[cfg(target_os = "linux")]
            bridge: None,
        }
    }

    // -- Settings ----------------------------------------------------------------

    pub fn get(&self, key: &str) -> &str {
        self.settings.get(key).map_or("", String::as_str)
    }

    pub fn is(&self, key: &str) -> bool {
        self.get(key) == "true"
    }

    pub fn number(&self, key: &str) -> f64 {
        let number = self.get(key).parse::<f64>().ok();
        number.filter(|n| n.is_finite()).unwrap_or(0.0)
    }

    /// Change a setting, also for the next time.
    pub fn set(&mut self, key: &str, value: &str) {
        let props = [val("value", value)];
        // Whoever changes one isn't told about it.
        self.out
            .batch(|em| em.message("set", &format!("set-{key}"), &props));
        self.settings.insert(key.to_owned(), value.to_owned());
    }

    /// How people are used to seeing keys
    pub fn key_style(&self) -> KeyStyle {
        let all = self.tree.objects_of_type("key-bindings");
        KeyStyle::from_name(all.first().map(|o| text(o, "style")))
    }

    // -- What is there -----------------------------------------------------------

    /// Hear of as much as is needed now. What people see is nobody's business as long as nothing here is on.
    pub fn observe(&mut self, needs_windows: bool, needs_shown: bool, extra: &[&'static str]) {
        let windows = WINDOWS.iter().filter(|_| needs_windows || needs_shown);
        let shown = SHOWN.iter().filter(|_| needs_shown);
        let wanted: BTreeSet<&'static str> = windows.chain(shown).chain(extra).copied().collect();
        if wanted == self.observed {
            return;
        }
        let new: Vec<&str> = wanted.difference(&self.observed).copied().collect();
        let old: Vec<&str> = self.observed.difference(&wanted).copied().collect();
        self.out.batch(|em| {
            if !old.is_empty() {
                em.unobserve_many(&old)?;
            }
            if !new.is_empty() {
                em.observe_many(&new)?;
            }
            Ok(())
        });
        if old.iter().any(|t| SHOWN.contains(t)) {
            self.out.batch(|em| em.untap_many(&["*!focus", "*!blur"]));
            self.focus = None;
            self.pages.clear();
        }
        if new.iter().any(|t| SHOWN.contains(t)) {
            self.out.batch(|em| em.tap_many(&["*!focus", "*!blur"]));
        }
        if old.contains(&"lock") {
            self.is_locked = false;
        }
        for kind in &old {
            let gone: Vec<String> = (self.tree.objects_of_type(kind))
                .iter()
                .map(|o| o.id.clone())
                .collect();
            gone.iter().for_each(|id| self.tree.destroy(id));
        }
        self.observed = wanted;
    }

    pub fn apply(&mut self, commands: &[Command]) {
        for command in commands {
            self.screens.apply(command);
            match command {
                Command::Upsert { kind, props, .. } if &**kind == "lock" => {
                    self.is_locked = !has(props, "open");
                }
                Command::Patch { kind, props, .. } if &**kind == "lock" && has(props, "open") => {
                    self.is_locked = false;
                }
                _ => {}
            }
        }
        if !self.observed.is_empty() && !commands.is_empty() {
            self.tree.apply(commands, str::to_owned, |_, _| ());
            self.is_new = true;
        }
    }

    /// Those in front are first. While the screen is locked, there is only the lock.
    pub fn windows(&self) -> Vec<Window> {
        if self.is_locked {
            let locks = self.tree.objects_of_type("lock");
            let of = |lock: &&Object| Window {
                view: lock.id.clone(),
                is_active: true,
                ..Window::default()
            };
            return locks.iter().map(of).collect();
        }
        let apps = self.tree.objects_of_type("application");
        let of = |info: &&Object| {
            let app = text(info, "app-id").to_owned();
            let name = apps.iter().find(|a| text(a, "app-id") == app);
            Window {
                id: text(info, "window").to_owned(),
                view: bar::whole(text(info, "view"), info),
                title: text(info, "title").to_owned(),
                app_name: name.map_or_else(String::new, |a| text(a, "name").to_owned()),
                app,
                order: text(info, "order").parse().unwrap_or(0.0),
                is_active: is(info, "active"),
                is_minimized: is(info, "minimized"),
                is_dialog: is(info, "parent"),
            }
        };
        let infos = self.tree.objects_of_type("window-info");
        let mut all: Vec<Window> = infos.iter().map(of).collect();
        all.sort_by(|a, b| b.order.total_cmp(&a.order));
        all
    }

    pub fn active(&self) -> Option<Window> {
        self.windows()
            .into_iter()
            .find(|w| w.is_active && !w.is_minimized)
    }

    /// The menu in front, if one is open
    pub fn popup(&self) -> Option<String> {
        if self.is_locked {
            return None;
        }
        let roots = self.tree.roots().into_iter();
        let all = roots.filter_map(|id| self.tree.get(id));
        let all = all.filter(|o| {
            byo_kit::objects::owner(&o.id) == "popups" && is(o, "for") && !o.children.is_empty()
        });
        let last = all.max_by_key(|o| text(o, "order").parse::<i64>().unwrap_or(0));
        last.map(|o| o.id.clone())
    }

    /// All that is in a view, with what is on websites
    pub fn elements(&mut self, view: &str) -> Vec<Element> {
        let mut websites = Vec::new();
        let all = outline::elements(&self.tree, view, &self.pages, &mut websites);
        for website in websites {
            self.ask_page(&website, false);
        }
        all
    }

    /// Ask what is on a website. What is known is still used until the answer.
    pub fn ask_page(&mut self, view: &str, is_again: bool) {
        if (is_again || !self.pages.contains_key(view)) && self.asked_pages.insert(view.to_owned())
        {
            self.ask("page-contents", view, &[], Ask::Page(view.to_owned()));
        }
    }

    /// Returns whether it is different from what was known.
    pub fn page_came(&mut self, view: &str, props: &[Prop]) -> bool {
        self.asked_pages.remove(view);
        let new = match get(props, "nodes") {
            Some(nodes) => outline::of_page(view, nodes),
            None => Vec::new(),
        };
        let is_new = self.pages.get(view) != Some(&new);
        self.pages.insert(view.to_owned(), new);
        is_new
    }

    // -- Asking ------------------------------------------------------------------

    pub fn next_seq(&mut self, kind: &'static str) -> u64 {
        let next = self.seqs.entry(kind).or_default();
        *next += 1;
        *next - 1
    }

    pub fn ask(&mut self, kind: &'static str, target: &str, props: &[Prop], what: Ask) {
        #[cfg(target_os = "linux")]
        if kind == "page-contents" && outline::is_foreign(target) {
            let pid = self.pid_of(target);
            if let Some((bridge, pid)) = self.bridge.as_ref().zip(pid) {
                bridge.ask(target, pid, get(props, "node"), what);
            }
            return;
        }
        let seq = self.next_seq(kind);
        self.asks.insert((kind.to_owned(), seq), what);
        self.out.batch(|em| em.request(kind, seq, target, props));
    }

    /// The process of the app whose window a view is in
    #[cfg(target_os = "linux")]
    fn pid_of(&self, view: &str) -> Option<u32> {
        let infos = self.tree.objects_of_type("window-info");
        let info = infos.iter().find(|info| {
            let window = bar::whole(text(info, "view"), info);
            outline::is_in(&self.tree, view, &window)
        });
        text(info?, "pid").parse().ok()
    }

    /// What an answer is for
    pub fn answered(&mut self, kind: &str, seq: u64) -> Option<Ask> {
        self.asks.remove(&(kind.to_owned(), seq))
    }

    pub fn is_asking(&self, what: &Ask) -> bool {
        self.asks.values().any(|a| a == what)
    }

    pub fn event(&mut self, kind: &'static str, target: &str, props: &[Prop]) {
        let seq = self.next_seq(kind);
        self.out.batch(|em| em.event(kind, seq, target, props));
    }

    // -- Doing something ---------------------------------------------------------

    pub fn message(&self, kind: &str, target: &str, props: &[Prop]) {
        self.out.batch(|em| em.message(kind, target, props));
    }

    /// Press something, after scrolling to it.
    pub fn press(&mut self, id: &str, button: &'static str, times: u8) {
        let press = Press {
            id: id.to_owned(),
            button,
            times,
        };
        if let Some((view, node)) = id.split_once('#') {
            let props = [val("node", node), byo_kit::out::flag("reveal")];
            return self.ask("page-contents", view, &props, Ask::Press(press));
        }
        self.message("reveal", id, &[]);
        self.ask("measure", id, &[], Ask::Press(press));
    }

    /// Where something is that should be pressed
    pub fn place_came(&mut self, press: Press, around: Option<Place>, props: &[Prop]) {
        let Some(mut place) = place_of(props) else {
            return;
        };
        match (press.id.split_once('#'), around) {
            (Some((view, _)), None) => {
                // That is a place on the page.
                let view = view.to_owned();
                return self.ask("measure", &view, &[], Ask::Around(press, place));
            }
            (Some(_), Some(on_page)) => {
                place = [
                    place[0] + on_page[0],
                    place[1] + on_page[1],
                    on_page[2],
                    on_page[3],
                ];
            }
            _ => {}
        }
        self.click(middle(place), press.button, press.times);
    }

    pub fn point(&self, (x, y): (f64, f64)) {
        let to = [val("x", format!("{x:.1}")), val("y", format!("{y:.1}"))];
        self.message("point", POINTER, &to);
    }

    pub fn click(&self, at: (f64, f64), button: &'static str, times: u8) {
        self.point(at);
        for _ in 0..times {
            self.message("press", POINTER, &[val("button", button)]);
            self.message("release", POINTER, &[val("button", button)]);
        }
    }

    pub fn scroll(&self, dx: f64, dy: f64) {
        let by = [val("dx", dx.to_string()), val("dy", dy.to_string())];
        self.message("scroll-by", "compositor:keyboard", &by);
    }

    /// Press a key, such as `Escape`, or `Ctrl+c`.
    pub fn key(&mut self, keys: &str) {
        if !std::mem::replace(&mut self.has_keys, true) {
            let seat = [val("seat", "compositor:seat")];
            self.out.batch(|em| em.upsert("keyboard", KEYS, &seat));
        }
        let mut parts: Vec<&str> = keys.split('+').filter(|p| !p.is_empty()).collect();
        let Some(key) = parts.pop() else {
            return;
        };
        let code = match key.chars().collect::<Vec<_>>()[..] {
            [c] if c.is_ascii_alphabetic() => format!("Key{}", c.to_ascii_uppercase()),
            [c] if c.is_ascii_digit() => format!("Digit{c}"),
            _ => key.to_owned(),
        };
        let (name, text) = match key {
            "Space" => (" ", Some(" ")),
            key if key.chars().count() == 1 && parts.is_empty() => (key, Some(key)),
            key => (key, None),
        };
        let mut props = vec![val("key", name), val("code", code)];
        for part in &parts {
            let flag = format!("mod-{}", part.to_ascii_lowercase());
            props.push(byo_kit::out::flag(&flag));
        }
        let up = props.clone();
        props.extend(text.map(|t| val("text", t)));
        self.message("keydown", KEYS, &props);
        self.message("keyup", KEYS, &up);
    }

    /// The same with the key that this desktop has for shortcuts
    pub fn shortcut(&mut self, key: &str) {
        let bindings = self.tree.objects_of_type("key-bindings");
        let is_mac = bindings.first().is_some_and(|k| text(k, "style") == "mac");
        let with = if is_mac { "Meta" } else { "Ctrl" };
        self.key(&format!("{with}+{key}"));
    }
}

pub fn middle(place: Place) -> (f64, f64) {
    (place[0] + place[2] / 2.0, place[1] + place[3] / 2.0)
}

/// Where something is, as in the answer to `?measure`. `None` if one can't see it.
pub fn place_of(props: &[Prop]) -> Option<Place> {
    if has(props, "error") || has(props, "hidden") {
        return None;
    }
    let of = |name| number(props, name);
    Some([of("x")?, of("y")?, of("width")?, of("height")?])
}

/// The answer to `?places`
pub fn places_of(props: &[Prop]) -> Vec<(String, Place)> {
    let lines = get(props, "all").unwrap_or_default().lines();
    let all = lines.filter_map(|line| {
        let mut parts = line.split(' ');
        let id = parts.next()?.to_owned();
        let mut side = || parts.next()?.parse::<f64>().ok();
        Some((id, [side()?, side()?, side()?, side()?]))
    });
    all.collect()
}
