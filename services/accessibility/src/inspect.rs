//! For `byo-accessibility-inspector`: what the screen reader has of a window, what it says about each thing there, and what is
//! wrong with it. The app only says which window it is about, and never sees the window itself.

use std::time::{Duration, Instant};

use byo::Prop;
use byo_access::rotor::{Element, Role};
use byo_kit::objects::{Object, is, owner, text};
use byo_kit::out::{flag, val};
use byo_kit::props::number;
use byo_kit::{plain, tr};
use serde_json::{Value, json};

use crate::draw::{Made, Mark, Overlay, RING};
use crate::hub::{Ask, Hub, POINTER, Place, Window, place_of, places_of};
use crate::outline;
use crate::reader;
use crate::say::{self, Say};

pub const KIND: &str = "accessibility-inspector";
/// What takes the pointer while someone chooses something on the screen, one for each of them
pub const COVER: &str = "inspect-cover";
/// Ends that
pub const ESCAPE: &str = "inspect-escape";

/// Windows can change all the time, and nobody reads that fast.
const PAUSE: Duration = Duration::from_millis(300);
/// How often a website is asked again, as it doesn't say that it has changed
const PAGES: Duration = Duration::from_secs(2);
/// Nobody goes through more than this.
const MOST: usize = 2000;
/// Props that say something about what it is
const PROPS: [&str; 5] = ["role", "events", "cursor", "input-purpose", "hidden"];

#[derive(Default)]
pub struct Inspector {
    /// The object of the app, while there is one
    by: Option<String>,
    window: String,
    shown: String,
    is_picking: bool,
    /// The frame around what is shown
    ring: Option<Place>,
    /// What the pointer is on while someone chooses
    below: Option<String>,
    /// Where it was pressed or is, if that still has to be asked
    at: Option<[f64; 2]>,
    is_down: bool,
    is_pressed: bool,
    draws_at: Option<Instant>,
    pages_at: Option<Instant>,
    sent: String,
}

/// Where the name is from: `label`, `text` in it, `beside` it, or nowhere
fn source(hub: &Hub, object: Option<&Object>, e: &Element) -> &'static str {
    let Some(object) = object else {
        return if e.name.is_empty() { "" } else { "page" };
    };
    if e.name.is_empty() {
        ""
    } else if !text(object, "aria-label").is_empty() {
        "label"
    } else if outline::has_words(&hub.tree, object) {
        "text"
    } else {
        "beside"
    }
}

/// What is wrong with it. The app has the words for these. `spoken` is its name as it is read, as the reader has words for signs such
/// as “⌫”.
fn problems(
    object: Option<&Object>,
    e: &Element,
    spoken: &str,
    last_level: &mut u8,
) -> Vec<&'static str> {
    let mut all = Vec::new();
    let needs_name = e.role.is_control() && e.role != Role::Cell;
    if e.name.trim().is_empty() {
        if e.role == Role::Image {
            all.push("no-description");
        } else if needs_name && !(e.role == Role::Item && !e.value.is_empty()) {
            all.push("no-name");
        }
    } else if needs_name && !spoken.chars().any(char::is_alphanumeric) {
        all.push("only-sign");
    }
    let named = object.map(|o| text(o, "role")).unwrap_or_default();
    if let Some(object) = object {
        if !named.is_empty() && Role::named(named).is_none() && !is_known(named) {
            all.push("unknown-role");
        } else if e.role.is_control()
            && e.role != Role::Password
            && Role::named(named).is_none_or(|r| matches!(r, Role::Group | Role::Text))
        {
            all.push("no-role");
        }
        let is_turned = matches!(e.role, Role::Switch | Role::Checkbox | Role::Radio);
        if is_turned && e.state("checked").is_none() && !is(object, "aria-selected") {
            all.push("no-state");
        }
        if e.role == Role::Slider && e.value.is_empty() {
            all.push("no-value");
        }
    }
    // What only looks like a heading has no level that its program has chosen.
    if e.role == Role::Heading && (object.is_none() || named == "heading") {
        if *last_level > 0 && e.level > *last_level + 1 {
            all.push("skipped-level");
        }
        *last_level = e.level;
    }
    all
}

/// Roles of ARIA that say that something is nothing special
fn is_known(role: &str) -> bool {
    matches!(
        role,
        "none"
            | "presentation"
            | "generic"
            | "separator"
            | "log"
            | "timer"
            | "tabpanel"
            | "tooltip"
            | "document"
            | "application"
            | "marquee"
            | "note"
            | "rowgroup"
    )
}

/// The icon of its app, as names for an `icon`
fn icon_of(hub: &Hub, window: &Window) -> String {
    let apps = hub.tree.objects_of_type("application");
    let app = apps.iter().find(|a| text(a, "app-id") == window.app);
    app.map_or_else(String::new, |a| text(a, "icon").to_owned())
}

fn role_name(e: &Element) -> &'static str {
    match e.role {
        Role::Text => tr!("text"),
        Role::Item => tr!("list item"),
        Role::MenuItem => tr!("menu item"),
        Role::Group => tr!("group"),
        Role::Window => tr!("window"),
        _ => say::role_name(e),
    }
}

/// What its program has written about it. Never what it contains, as that can be a password.
fn props_of(object: &Object) -> Vec<String> {
    let is_wanted = |name: &str| name.starts_with("aria-") || PROPS.contains(&name);
    let mut all: Vec<String> = object
        .props
        .iter()
        .filter(|(name, _)| is_wanted(name))
        // What it reacts to only matters if it doesn't say what it is.
        .filter(|(name, _)| *name != "events" || text(object, "role").is_empty())
        .map(|(name, _)| match text(object, name) {
            "" | "true" => name.to_string(),
            value => format!("{name}={}", plain::line(value, 200)),
        })
        .collect();
    all.sort();
    all
}

impl Inspector {
    pub fn is_on(&self) -> bool {
        self.by.is_some()
    }

    /// Whether an app has this open, also while the screen is locked. What is there has to be observed for as long.
    pub fn is_wanted(hub: &Hub) -> bool {
        !hub.tree.objects_of_type(KIND).is_empty()
    }

    /// What the app wants to know now
    pub fn update(&mut self, hub: &mut Hub) {
        let all = hub.tree.objects_of_type(KIND);
        let Some(object) = all.first().filter(|_| !hub.is_locked) else {
            *self = Self::default();
            return;
        };
        let (by, window) = (object.id.clone(), text(object, "window").to_owned());
        let shown = text(object, "shown").to_owned();
        let is_picking = is(object, "picking");
        if self.by.as_ref() != Some(&by) || self.window != window {
            self.sent.clear();
            self.draws_at = Some(Instant::now());
        }
        (self.by, self.window) = (Some(by), window);
        if self.is_picking != is_picking {
            (self.is_picking, self.below, self.at) = (is_picking, None, None);
            (self.is_down, self.is_pressed) = (false, false);
            self.ring = None;
            self.show(hub, false);
        }
        if self.shown != shown {
            (self.shown, self.ring) = (shown, None);
            self.show(hub, true);
        }
    }

    /// Something in the windows has changed.
    pub fn changed(&mut self) {
        if self.is_on() && self.draws_at.is_none() {
            self.draws_at = Some(Instant::now() + PAUSE);
        }
    }

    pub fn objects(&self, hub: &Hub, made: &mut Made) {
        let keys = self
            .is_picking
            .then(|| vec![val("keys", "Escape"), flag("always")]);
        made.have("shortcut", ESCAPE, keys, &hub.out);
    }

    pub fn next(&self) -> Option<Instant> {
        [self.draws_at, self.pages_at].into_iter().flatten().min()
    }

    pub fn wait(&mut self, hub: &mut Hub, say: &mut Say, now: Instant) {
        if self.pages_at.is_some_and(|at| at <= now) {
            self.pages_at = None;
            let websites: Vec<String> = hub.pages.keys().cloned().collect();
            for view in websites {
                hub.ask_page(&view, true);
            }
            self.changed();
        }
        if self.draws_at.is_some_and(|at| at <= now) {
            self.draws_at = None;
            self.tell(hub, say);
            self.show(hub, false);
        }
    }

    /// The windows that can be looked at. Not those of the app that looks.
    fn windows(&self, hub: &Hub) -> Vec<Window> {
        let by = self.by.as_deref().map(owner).unwrap_or_default();
        let mut all = hub.windows();
        all.retain(|w| owner(&w.id) != by && !w.id.is_empty());
        all
    }

    /// Say what is in the window, if that is something else than before.
    fn tell(&mut self, hub: &mut Hub, say: &mut Say) {
        let Some(by) = self.by.clone() else {
            return;
        };
        let windows = self.windows(hub);
        let window = windows.iter().find(|w| w.id == self.window);
        let nodes = window.map(|w| w.view.clone()).map(|view| {
            let mut all = hub.elements(&view);
            all.truncate(MOST);
            self.nodes(hub, say, &all)
        });
        let windows: Vec<Value> = windows
            .iter()
            .map(|w| json!({"id": w.id, "title": plain::line(&w.title, 200), "app": plain::line(&w.app_name, 100), "icon": icon_of(hub, w)}))
            .collect();
        let mut props = vec![
            val("window", &*self.window),
            val("windows", Value::from(windows).to_string()),
        ];
        props.extend(nodes.map(|n| val("nodes", n.to_string())));
        let sent = format!("{props:?}");
        if sent != self.sent {
            self.sent = sent;
            hub.event("outline", &by, &props);
        }
    }

    fn nodes(&mut self, hub: &Hub, say: &mut Say, all: &[Element]) -> Value {
        if self.pages_at.is_none() && all.iter().any(|e| e.id.contains('#')) {
            self.pages_at = Some(Instant::now() + PAGES);
        }
        let mut level = 0;
        let nodes = all.iter().enumerate().map(|(i, e)| {
            let object = hub.tree.get(&e.id);
            let spoken = say.readable(hub, &e.name);
            json!({
                "id": e.id,
                "depth": e.depth,
                "role": format!("{:?}", e.role).to_lowercase(),
                "kind": role_name(e),
                "name": e.name,
                "value": e.value,
                "state": say::states(e),
                "said": reader::said(hub, say, all, i),
                "from": source(hub, object, e),
                "problems": problems(object, e, &spoken, &mut level),
                "props": object.map(props_of).unwrap_or_default(),
            })
        });
        nodes.collect()
    }

    /// Find out where the frame has to be. `is_new` if it is about another thing, which one has to see.
    fn show(&mut self, hub: &mut Hub, is_new: bool) {
        if self.is_picking {
            // The frame is around what the pointer is on.
            return;
        }
        if self.shown.is_empty() || !self.is_on() {
            self.ring = None;
            return;
        }
        // Only what is in the window, as it is scrolled there.
        let (view, node) = match self.shown.split_once('#') {
            Some((view, node)) => (view.to_owned(), Some(node.to_owned())),
            None => (self.shown.clone(), None),
        };
        let windows = self.windows(hub);
        let window = windows.iter().find(|w| w.id == self.window);
        if !window.is_some_and(|w| outline::is_in(&hub.tree, &view, &w.view)) {
            self.ring = None;
            return;
        }
        match node {
            Some(node) => {
                let mut props = vec![val("node", node)];
                props.extend(is_new.then(|| flag("reveal")));
                hub.ask("page-contents", &view, &props, Ask::Inspected(view.clone()));
            }
            None => {
                if is_new {
                    hub.message("reveal", &view, &[]);
                }
                hub.ask("measure", &view, &[], Ask::InspectedPlace([0.0; 2], None));
            }
        }
    }

    /// Where it is on its page
    pub fn page_place_came(&mut self, hub: &mut Hub, view: &str, props: &[Prop]) {
        match place_of(props) {
            Some([x, y, w, h]) => {
                hub.ask(
                    "measure",
                    view,
                    &[],
                    Ask::InspectedPlace([x, y], Some([w, h])),
                );
            }
            None => self.ring = None,
        }
    }

    pub fn place_came(&mut self, [x, y]: [f64; 2], size: Option<[f64; 2]>, props: &[Prop]) {
        self.ring = place_of(props)
            .filter(|_| !self.shown.is_empty() && !self.is_picking)
            .map(|p| {
                let [w, h] = size.unwrap_or([p[2], p[3]]);
                [p[0] + x, p[1] + y, w, h]
            });
    }

    // -- Choosing something on the screen ------------------------------------------

    /// The pointer on what covers the screen
    pub fn pointed(&mut self, hub: &mut Hub, kind: &str, id: &str, props: &[Prop]) {
        let at = id
            .rsplit('-')
            .next()
            .and_then(|at| at.parse::<usize>().ok());
        let screen = at.and_then(|at| hub.screens.iter().filter(|s| s.of.is_none()).nth(at));
        let Some(screen) = screen.map(|s| s.whole()).filter(|_| self.is_picking) else {
            return;
        };
        let (Some(x), Some(y)) = (number(props, "x"), number(props, "y")) else {
            return;
        };
        self.at = Some([x + screen.x, y + screen.y]);
        // Only once it is released, or the app below would get that.
        self.is_pressed |= kind == "pointerup" && self.is_down;
        self.is_down = kind == "pointerdown" || self.is_down && kind != "pointerup";
        self.look(hub);
    }

    fn look(&mut self, hub: &mut Hub) {
        if hub.is_asking(&Ask::Inspecting) {
            return;
        }
        if let Some([x, y]) = self.at.take() {
            let at = [val("x", x.to_string()), val("y", y.to_string())];
            hub.ask("places", POINTER, &at, Ask::Inspecting);
        }
    }

    pub fn places_came(&mut self, hub: &mut Hub, props: &[Prop]) {
        if !self.is_picking {
            return;
        }
        if self.at.is_some() {
            // It has moved on since.
            return self.look(hub);
        }
        let ours = format!("{}:", say::own());
        let places = places_of(props);
        let mut ids = places.iter().filter(|(id, _)| !id.starts_with(&ours));
        let found = ids.find_map(|(id, _)| outline::around(&hub.tree, id));
        let found = found.map(|f| f.map_or_else(|page| page, |e| e.id));
        let is_pressed = std::mem::take(&mut self.is_pressed);
        let windows = self.windows(hub);
        let of = |id: &str| {
            let window = windows
                .iter()
                .find(|w| outline::is_in(&hub.tree, id, &w.view));
            window.map(|w| w.id.clone())
        };
        let found = found.and_then(|id| of(&id).map(|window| (window, id)));
        self.ring = found.as_ref().and_then(|(_, id)| {
            let place = places.iter().find(|(other, _)| other == id);
            place.map(|(_, place)| *place)
        });
        let Some(by) = self.by.clone() else {
            return;
        };
        match found {
            Some((window, id)) if is_pressed || self.below.as_ref() != Some(&id) => {
                let mut props = vec![val("window", window), val("id", &*id)];
                props.extend(is_pressed.then(|| flag("final")));
                self.below = Some(id);
                hub.event("pick", &by, &props);
            }
            // There is nothing, such as on the wallpaper.
            None if is_pressed => hub.event("pick", &by, &[flag("final")]),
            _ => {}
        }
    }

    /// Someone has pressed Escape.
    pub fn end_picking(&mut self, hub: &mut Hub) {
        if let Some(by) = self.by.clone().filter(|_| self.is_picking) {
            hub.event("pick", &by, &[flag("final")]);
        }
    }

    pub fn draw(&self, overlay: &mut Overlay) {
        let ring = self.ring.filter(|_| self.is_on());
        overlay.set(
            "inspect",
            ring.map(|r| Mark::frame(r, RING)).into_iter().collect(),
        );
        overlay.cover = self.is_picking.then_some(COVER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo_kit::out::test_out;

    #[test]
    fn what_is_wrong() {
        let (out, _) = test_out();
        let mut hub = Hub::new(out);
        hub.observe(true, true, &[]);
        let window = "+view a:w {
            +view a:ok role=button events=click { +text a:ok-t content=Save }
            +view a:close role=button events=click { +text a:close-t content='❖' }
            +view a:del role=button events=click { +text a:del-t content='⌫' }
            +view a:bare events=click cursor=pointer { +text a:bare-t content=More }
            +view a:icon role=button events=click
            +view a:cat role=img
            +view a:odd role=knob events=click aria-label=Volume
            +view a:on role=switch aria-label=Wi-Fi
            +view a:many role=slider aria-label=Size
            +view a:row { +text a:label content=Sound +view a:off role=switch aria-checked=false }
            +view a:pass role=textbox input-purpose=password aria-label=Password { +text a:p content=hunter2 } }";
        hub.apply(&parse(window).unwrap());
        let all = hub.elements("a:w");
        let nodes = Inspector::default().nodes(&hub, &mut Say::default(), &all);
        assert!(!nodes.to_string().contains("hunter"));
        let of = |id: &str| {
            let all = nodes.as_array().unwrap();
            all.iter().find(|n| n["id"] == id).unwrap()
        };
        let problems = |id| of(id)["problems"].to_string();
        assert_eq!(problems("a:ok"), "[]");
        assert_eq!(problems("a:close"), r#"["only-sign"]"#);
        assert_eq!(problems("a:del"), "[]");
        assert_eq!(problems("a:bare"), r#"["no-role"]"#);
        assert_eq!(problems("a:icon"), r#"["no-name"]"#);
        assert_eq!(problems("a:cat"), r#"["no-description"]"#);
        assert_eq!(problems("a:odd"), r#"["unknown-role"]"#);
        assert_eq!(problems("a:on"), r#"["no-state"]"#);
        assert_eq!(problems("a:many"), r#"["no-value"]"#);
        assert_eq!(problems("a:off"), "[]");
        assert_eq!(problems("a:pass"), "[]");
        assert_eq!(of("a:off")["from"], "beside");
        assert_eq!(of("a:ok")["from"], "text");
        assert_eq!(of("a:on")["from"], "label");
        assert_eq!(of("a:ok")["said"], "Save, button");
    }

    #[test]
    fn levels_of_headings() {
        let of = |level| {
            let mut e = Element::new("v#1", Role::Heading, "News", 0);
            e.level = level;
            e
        };
        let mut last = 0;
        let mut go = |level| !problems(None, &of(level), "News", &mut last).is_empty();
        assert_eq!([2, 3, 2, 4].map(&mut go), [false, false, false, true]);
    }
}
