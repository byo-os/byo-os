//! The screen reader: a cursor that goes through what is in the window in front, with keys or fingers, and reads what it is at,
//! and what changes there.

use std::time::{Duration, Instant};

use byo::Prop;
use byo_access::rotor::{self, Element, Gesture, Kind, Role, Touches, Way};
use byo_access::speech::phonetic;
use byo_kit::find;
use byo_kit::floating::{CONTENT, Floating, KIND};
use byo_kit::keys::KeyStyle;
use byo_kit::objects::is;
use byo_kit::out::{flag, val};
use byo_kit::props::{get, has, number};
use byo_kit::{tr, trn};

use crate::draw::{Made, Mark, Overlay, RING};
use crate::hub::{Ask, Hub, Place};
use crate::outline;
use crate::say::{Say, role_name, states};

/// A page is asked again what is on it while it is in front.
const PAGES: Duration = Duration::from_secs(2);
/// Things change several times when something is opened.
const SETTLES: Duration = Duration::from_millis(60);
/// How much of what has changed is read
const MOST_NEWS: usize = 3;
const FIND: &str = "find";
const FIELD: &str = "find-text";
/// What says that it is on, and how to turn it off, as many turn it on by accident
const HELLO: &str = "reader-hello";
/// Around the button there that turns it off. A single tap is enough for that, unlike for everything else.
const OFF: &str = "reader-off-in";
/// Whoever has done so much with it wants it.
const KNOWS: u8 = 10;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Do {
    Step(bool),
    Kind(bool),
    /// Choose another kind
    Rotor(bool),
    Jump(Kind, bool),
    Level(u8, bool),
    Enter,
    Leave,
    Activate,
    Menu,
    ReadOn,
    Stop,
    First,
    Last,
    Find,
    FindNext(bool),
    Details,
    Title,
    Copy,
    Back,
    Scroll(f64, f64),
    Play,
    Help,
    /// Have a model say what is in an image
    Describe,
}

/// What a key does together with the modifier, or alone on a website
pub fn of_key(code: &str, shift: bool, is_quick: bool) -> Option<Do> {
    let letter = code.strip_prefix("Key").map(str::to_ascii_lowercase);
    if let Some(letter) = letter {
        if let Some(kind) = Kind::of_key(&letter) {
            return Some(Do::Jump(kind, shift));
        }
        return match letter.as_str() {
            _ if is_quick => None,
            "a" => Some(Do::ReadOn),
            "f" => Some(Do::Find),
            "n" => Some(Do::FindNext(shift)),
            "i" => Some(Do::Details),
            "w" => Some(Do::Title),
            "c" => Some(Do::Copy),
            "m" => Some(Do::Menu),
            "v" => Some(Do::Describe),
            _ => None,
        };
    }
    let digit = code.strip_prefix("Digit").and_then(|d| d.parse().ok());
    if let Some(level @ 1..=6) = digit {
        return Some(Do::Level(level, shift));
    }
    if is_quick {
        return None;
    }
    Some(match code {
        "ArrowRight" => Do::Step(false),
        "ArrowLeft" => Do::Step(true),
        "ArrowDown" if shift => Do::Enter,
        "ArrowUp" if shift => Do::Leave,
        "ArrowDown" => Do::Kind(false),
        "ArrowUp" => Do::Kind(true),
        "PageDown" => Do::Rotor(false),
        "PageUp" => Do::Rotor(true),
        "Space" | "Enter" | "NumpadEnter" => Do::Activate,
        "Home" => Do::First,
        "End" => Do::Last,
        "Escape" => Do::Back,
        "Slash" => Do::Help,
        _ => return None,
    })
}

/// The keys that do something alone on a website
const QUICK: &str = "h k b e d g l t p 1 2 3 4 5 6";

pub fn of_gesture(gesture: Gesture) -> Option<Do> {
    Some(match gesture {
        Gesture::Swipe(1, Way::Right) => Do::Step(false),
        Gesture::Swipe(1, Way::Left) => Do::Step(true),
        Gesture::Swipe(1, Way::Down) => Do::Kind(false),
        Gesture::Swipe(1, Way::Up) => Do::Kind(true),
        Gesture::Swipe(2, Way::Right) => Do::Enter,
        Gesture::Swipe(2, Way::Left) => Do::Leave,
        Gesture::Swipe(2, Way::Down) => Do::ReadOn,
        Gesture::Swipe(2, Way::Up) => Do::First,
        Gesture::Swipe(_, Way::Up) => Do::Scroll(0.0, 1.0),
        Gesture::Swipe(_, Way::Down) => Do::Scroll(0.0, -1.0),
        Gesture::Swipe(_, Way::Left) => Do::Scroll(1.0, 0.0),
        Gesture::Swipe(_, Way::Right) => Do::Scroll(-1.0, 0.0),
        Gesture::Turn(clockwise) => Do::Rotor(!clockwise),
        Gesture::Tap(1, 2) => Do::Activate,
        Gesture::Tap(1, 3) => Do::Menu,
        Gesture::Tap(2, 1) => Do::Stop,
        Gesture::Tap(2, 2) => Do::Play,
        Gesture::Tap(3, 1) => Do::Title,
        Gesture::Tap(3, 2) => Do::Details,
        Gesture::Tap(4, 1) => Do::First,
        Gesture::Tap(4, 2) => Do::Describe,
        Gesture::Scrub => Do::Back,
        _ => return None,
    })
}

pub struct Reader {
    is_on: bool,
    view: String,
    title: String,
    all: Vec<Element>,
    at: Option<usize>,
    /// Which characters of it were read last, if one goes through them
    part: Option<std::ops::Range<usize>>,
    kind: Kind,
    /// It goes on with the next one.
    reads_on: bool,
    /// What is chosen in a menu or list, and what alerts say
    current: String,
    alerts: Vec<String>,
    touches: Touches,
    touched: Option<String>,
    /// How much was done with it while [`HELLO`] is there
    hello: Option<u8>,
    begin: Instant,
    updates_at: Option<Instant>,
    pages_at: Option<Instant>,
    ring: Option<Place>,
    has_quick: bool,
    find: Option<String>,
    /// For the copied text
    pub clip: Option<String>,
}

impl Reader {
    pub fn new() -> Self {
        Self {
            is_on: false,
            view: String::new(),
            title: String::new(),
            all: Vec::new(),
            at: None,
            part: None,
            kind: Kind::Headings,
            reads_on: false,
            current: String::new(),
            alerts: Vec::new(),
            touches: Touches::default(),
            touched: None,
            hello: None,
            begin: Instant::now(),
            updates_at: None,
            pages_at: None,
            ring: None,
            has_quick: false,
            find: None,
            clip: None,
        }
    }

    pub fn now(&self) -> Option<&Element> {
        self.all.get(self.at?)
    }

    /// Turn it on or off, and have what it needs of the compositor.
    pub fn objects(&mut self, hub: &mut Hub, say: &mut Say, made: &mut Made) {
        let is_on = hub.is("reader");
        if is_on != self.is_on {
            self.is_on = is_on;
            if is_on {
                let keys = hub.get("shortcut-reader");
                let text = match keys.is_empty() {
                    true => tr!("Screen Reader is on.").to_owned(),
                    false => {
                        tr!(
                            "Screen Reader is on. To turn it off, press {keys}.",
                            keys = spoken(hub, keys)
                        )
                    }
                };
                say.now(hub, &text);
                self.say_hello(hub);
                self.updates_at = Some(Instant::now());
            } else {
                say.end(hub);
                if self.find.take().is_some() {
                    hub.out.batch(|em| em.destroy(KIND, FIND));
                }
                self.end_hello(hub);
                let clip = self.clip.take();
                *self = Self::new();
                self.clip = clip;
            }
        }
        let keys = is_on.then(|| vec![val("modifier", hub.get("reader-modifier"))]);
        made.have("key-grab", "reader-keys", keys, &hub.out);
        let touch = is_on && hub.is("reader-touch");
        made.have("touch-grab", "reader-touch", touch.then(Vec::new), &hub.out);
        let is_page = self.now().is_some_and(|e| e.id.contains('#'));
        let is_typing = self.focused_field(hub);
        self.has_quick = is_on && is_page && !is_typing && hub.is("reader-quick-keys");
        let quick = self.has_quick.then(|| vec![val("keys", QUICK)]);
        made.have("key-grab", "reader-quick", quick, &hub.out);
    }

    pub fn is_on(&self) -> bool {
        self.is_on
    }

    /// A panel for those who see it. It takes no focus, and the reader doesn't go there by itself.
    fn say_hello(&mut self, hub: &Hub) {
        let floating = Floating {
            title: tr!("Screen Reader Is On"),
            width: 320.0,
            place: "top-right",
            ..Floating::default()
        };
        let keys = hub.key_style().show(hub.get("shortcut-reader"));
        hub.out.page(|page| {
            page.put_with(KIND, HELLO, &floating.props(), |page| {
                page.view("reader-hello-in", &format!("{CONTENT} p-4 gap-3"), |page| {
                    let text = tr!("It reads aloud what is on the screen. With a touchscreen, tap something to hear what it is, and double-tap to press it.");
                    page.text("reader-hello-text", text, "text-sm text-fg");
                    if !keys.is_empty() {
                        let text = tr!("To turn it off, press {keys}.", keys);
                        page.text("reader-hello-keys", &text, "text-sm text-fg-muted");
                    }
                    page.view("reader-hello-do", "flex-row justify-end gap-2", |page| {
                        page.put("button", "reader-keep", &[val("label", tr!("Keep On"))]);
                        page.view(OFF, "flex-row", |page| {
                            let props = [val("label", tr!("Turn Off")), val("variant", "primary")];
                            page.put("button", "reader-off", &props);
                        });
                    });
                });
            });
        });
        self.hello = Some(0);
    }

    fn end_hello(&mut self, hub: &Hub) {
        if self.hello.take().is_some() {
            hub.out.batch(|em| em.destroy(KIND, HELLO));
        }
    }

    /// Something was pressed there. Returns whether it was there.
    pub fn panel(&mut self, hub: &mut Hub, kind: &str, id: &str) -> bool {
        match (kind, id) {
            ("press", "reader-off") => hub.set("reader", "false"),
            ("press", "reader-keep") | ("close", HELLO) => self.end_hello(hub),
            _ => return false,
        }
        true
    }

    /// Whether someone is writing something
    fn focused_field(&self, hub: &Hub) -> bool {
        let focus = hub.focus.as_ref().and_then(|f| hub.tree.get(f));
        let is_field = focus.and_then(outline::role_of).is_some_and(Role::is_field);
        is_field
            || self
                .now()
                .is_some_and(|e| e.role.is_field() && e.is("focused"))
    }

    /// What was said last, and the most important keys, for those who try it out without listening
    fn captions(&self, hub: &Hub, say: &Say) -> Vec<Mark> {
        let is_there = self.is_on && hub.is("reader-captions");
        let Some(screen) = hub.screens.main().filter(|_| is_there) else {
            return Vec::new();
        };
        let (screen, wide) = (screen.whole(), 720.0);
        let width = f64::min(wide, screen.width - 32.0);
        let x = screen.x + (screen.width - width) / 2.0;
        let y = screen.y + screen.height - 220.0;
        let modifier = hub.get("reader-modifier").split_whitespace().next();
        let modifier = match modifier.unwrap_or_default() {
            "CapsLock" => tr!("Caps Lock"),
            other => other,
        };
        let keys = hub.key_style().show(hub.get("shortcut-reader"));
        let keys = tr!(
            "Hold {modifier}: → next, ← previous, Space press, / help. Turn off: {keys}",
            modifier,
            keys
        );
        let box_of = |y, height, class: &str, text: String, text_class| Mark {
            place: [x, y, width, height],
            class: format!("items-center justify-center px-4 bg-black/85 overflow-clip {class}"),
            text,
            text_class,
        };
        let said = byo_kit::plain::line(&say.last, 200);
        vec![
            box_of(
                y,
                72.0,
                "rounded-t-xl",
                said,
                "text-xl text-white text-center line-clamp-2",
            ),
            box_of(
                y + 72.0,
                32.0,
                "rounded-b-xl",
                keys,
                "text-xs text-white/75 truncate",
            ),
        ]
    }

    pub fn draw(&self, hub: &Hub, say: &Say, overlay: &mut Overlay) {
        overlay.set("captions", self.captions(hub, say));
        let ring = self.ring.filter(|_| self.is_on && hub.is("reader-ring"));
        overlay.set(
            "reader",
            ring.map(|r| Mark::frame(r, RING)).into_iter().collect(),
        );
    }

    pub fn next(&self) -> Option<Instant> {
        let touches = self.touches.next().map(|at| {
            let at = Duration::from_secs_f64(at.max(0.0));
            self.begin + at
        });
        let all = [self.updates_at, self.pages_at, touches];
        all.into_iter().flatten().min().filter(|_| self.is_on)
    }

    pub fn wait(&mut self, hub: &mut Hub, say: &mut Say, now: Instant) {
        if !self.is_on {
            return;
        }
        if self.touches.next().is_some() {
            let gestures = self.touches.tick((now - self.begin).as_secs_f64());
            self.gestures(gestures, hub, say);
        }
        if self.pages_at.is_some_and(|at| at <= now) {
            self.pages_at = None;
            let first = self.all.iter().find_map(|e| e.id.split_once('#'));
            if let Some((view, _)) = first {
                let view = view.to_owned();
                hub.ask_page(&view, true);
                self.pages_at = Some(now + PAGES);
            }
        }
        if self.updates_at.is_some_and(|at| at <= now) {
            self.updates_at = None;
            self.update(hub, say);
        }
    }

    /// Something has changed.
    pub fn changed(&mut self) {
        if self.is_on {
            self.updates_at.get_or_insert(Instant::now() + SETTLES);
        }
    }

    // -- What is there -----------------------------------------------------------

    fn update(&mut self, hub: &mut Hub, say: &mut Say) {
        let window = hub.active();
        let popup = hub.popup();
        let view = popup
            .clone()
            .or_else(|| window.as_ref().map(|w| w.view.clone()));
        let view = view.unwrap_or_default();
        let all = hub.elements(&view);
        let before = self.now().cloned();
        let old = std::mem::replace(&mut self.all, all);
        if self.pages_at.is_none() && self.all.iter().any(|e| e.id.contains('#')) {
            self.pages_at = Some(Instant::now() + PAGES);
        }
        if view != self.view {
            return self.enter_view(hub, say, view, window.as_ref(), popup.is_some());
        }
        let title = window.map(|w| w.title).unwrap_or_default();
        if title != self.title && popup.is_none() {
            self.title = title;
        }
        // Where one was, even if other things came before it
        let was_at = self.at.unwrap_or(0);
        self.at = before
            .as_ref()
            .and_then(|b| rotor::find_again(&self.all, &b.id, was_at));
        if self.at.is_none() && !self.all.is_empty() && old.is_empty() {
            self.go_to_focus(hub);
            self.tell(hub, say, true);
            return;
        }
        if self.follow_current(hub, say) {
            return;
        }
        if let (Some(before), Some(now)) = (before, self.now().cloned())
            && before.id == now.id
            && before != now
        {
            self.tell_change(hub, say, &before, &now);
        }
        self.tell_alerts(hub, say);
    }

    fn enter_view(
        &mut self,
        hub: &mut Hub,
        say: &mut Say,
        view: String,
        window: Option<&crate::hub::Window>,
        is_popup: bool,
    ) {
        self.view = view;
        self.part = None;
        self.reads_on = false;
        self.current.clear();
        self.alerts = self.alerts_now();
        self.go_to_focus(hub);
        let mut text = match window {
            Some(window) if !is_popup => {
                self.title.clone_from(&window.title);
                match window.title.trim().is_empty() {
                    true => window.app_name.clone(),
                    false => window.title.clone(),
                }
            }
            None if !is_popup => tr!("Desktop").to_owned(),
            _ => String::new(),
        };
        // A question is read as a whole.
        if window.is_some_and(|w| w.is_dialog) && !is_popup {
            let title = text.clone();
            let said = self.all.iter().take_while(|e| !e.role.is_control());
            let said = said
                .take(4)
                .filter(|e| e.role == Role::Text && e.name != title);
            for e in said {
                text = format!("{text}\n{}", say.readable(hub, &e.name));
            }
        }
        let first = match self.now() {
            Some(e) if e.role == Role::Text && e.name == text => String::new(),
            _ => self.describe(hub, say),
        };
        say.now(hub, &join(&text, &first));
        self.show(hub);
        self.follow_current(hub, say);
    }

    fn go_to_focus(&mut self, hub: &Hub) {
        let focused = hub.focus.as_ref().and_then(|f| self.find_in(hub, f));
        let current = || self.all.iter().position(is_current);
        self.at = focused.or_else(current).or(match self.all.is_empty() {
            true => None,
            false => Some(0),
        });
    }

    /// Which element an object is, or is in
    fn find_in(&self, hub: &Hub, id: &str) -> Option<usize> {
        let mut at = Some(id.to_owned());
        while let Some(id) = at {
            if let Some(found) = self.all.iter().position(|e| e.id == id) {
                return Some(found);
            }
            at = hub.tree.get(&id).and_then(|o| o.parent.clone());
        }
        None
    }

    /// The cursor goes along with what arrows choose in menus and lists. Returns whether something was said.
    fn follow_current(&mut self, hub: &mut Hub, say: &mut Say) -> bool {
        let is_popup = self.view.starts_with("popups:");
        let focus = hub.focus.clone().unwrap_or_default();
        let is_in =
            |e: &Element| is_popup || !focus.is_empty() && outline::is_in(&hub.tree, &e.id, &focus);
        let mut all = self.all.iter().enumerate();
        let Some((at, e)) = all.find(|(_, e)| is_current(e) && is_in(e)) else {
            self.current.clear();
            return false;
        };
        if e.id == self.current {
            return false;
        }
        let is_first = self.current.is_empty() && !is_popup;
        e.id.clone_into(&mut self.current);
        if is_first || self.at == Some(at) {
            return false;
        }
        self.at = Some(at);
        self.part = None;
        self.tell(hub, say, true);
        true
    }

    fn tell_change(&mut self, hub: &Hub, say: &mut Say, before: &Element, now: &Element) {
        // What someone types is read letter by letter instead.
        if now.role.is_field() {
            return;
        }
        let (old, new) = (states(before), states(now));
        let mut parts = Vec::new();
        if before.name != now.name {
            parts.push(say.readable(hub, &now.name));
        }
        if before.value != now.value {
            parts.push(say.readable(hub, &now.value));
        }
        parts.extend(
            new.iter()
                .filter(|s| !old.contains(s))
                .map(|s| (*s).to_owned()),
        );
        if parts.is_empty() && old.len() > new.len() && old.contains(&tr!("selected")) {
            parts.push(tr!("not selected").to_owned());
        }
        parts.retain(|p| !p.is_empty());
        if !parts.is_empty() && !self.reads_on {
            say.now(hub, &parts.join(", "));
        }
    }

    fn alerts_now(&self) -> Vec<String> {
        let all = self.all.iter().enumerate();
        let alerts = all.filter(|(_, e)| e.role == Role::Alert).map(|(i, e)| {
            let inside = self.all[rotor::inside(&self.all, i)].iter();
            let words = std::iter::once(e).chain(inside).map(Element::text);
            let words: Vec<String> = words.filter(|w| !w.is_empty()).collect();
            words.join(", ")
        });
        alerts.filter(|a| !a.is_empty()).collect()
    }

    /// What programs want people to hear as soon as it is there
    fn tell_alerts(&mut self, hub: &Hub, say: &mut Say) {
        let now = self.alerts_now();
        let new = now.iter().filter(|a| !self.alerts.contains(a));
        for alert in new.take(MOST_NEWS) {
            let text = say.readable(hub, alert);
            say.then(hub, &text);
        }
        self.alerts = now;
    }

    /// Something has the focus now.
    pub fn focused(&mut self, hub: &mut Hub, say: &mut Say, id: &str) {
        if !self.is_on || self.find.is_some() {
            return;
        }
        // A new window says that itself.
        if let Some(at) = self.find_in(hub, id).filter(|_| self.updates_at.is_none()) {
            if self.at != Some(at) {
                (self.at, self.part, self.reads_on) = (Some(at), None, false);
                self.tell(hub, say, true);
            }
        } else {
            self.all.clear();
            self.at = None;
            self.changed();
        }
    }

    pub fn notified(&mut self, hub: &Hub, say: &mut Say, props: &[Prop]) {
        if self.is_on && !hub.is_locked && hub.is("reader-notifications") {
            let of = |name| get(props, name).unwrap_or_default();
            let text = [of("app"), of("summary"), of("body")];
            let text: Vec<&str> = text.into_iter().filter(|t| !t.is_empty()).collect();
            let text = say.readable(hub, &text.join("\n"));
            say.then(hub, &text);
        }
    }

    // -- Saying it ---------------------------------------------------------------

    fn describe(&self, hub: &Hub, say: &mut Say) -> String {
        match self.at {
            Some(at) => said(hub, say, &self.all, at),
            None => String::new(),
        }
    }

    fn tell(&mut self, hub: &mut Hub, say: &mut Say, is_now: bool) {
        let text = self.describe(hub, say);
        match is_now {
            true => say.now(hub, &text),
            false => say.then(hub, &text),
        }
        self.show(hub);
    }

    /// Scroll to it, and find out where it is, for the frame around it.
    fn show(&mut self, hub: &mut Hub) {
        let Some(id) = self.now().map(|e| e.id.clone()) else {
            self.ring = None;
            return;
        };
        match id.split_once('#') {
            Some((view, node)) => {
                let props = [val("node", node), flag("reveal")];
                hub.ask("page-contents", view, &props, Ask::Mark);
            }
            None => {
                hub.message("reveal", &id, &[]);
                hub.ask("measure", &id, &[], Ask::Mark);
            }
        }
    }

    pub fn place_came(&mut self, hub: &mut Hub, kind: &str, props: &[Prop]) {
        let place = crate::hub::place_of(props);
        let page = self.now().and_then(|e| e.id.split_once('#'));
        let Some((view, _)) = page.filter(|_| kind == "page-contents") else {
            self.ring = place;
            return;
        };
        // Those of pages are only where it is on them.
        let view = hub.tree.get(&view.to_owned()).map(|o| o.id.clone());
        if let (Some(view), Some(place)) = (view, place) {
            self.ring = Some(place);
            hub.ask("measure", &view, &[], Ask::MarkedPage);
        }
    }

    /// Where the page is that something is on
    pub fn page_place_came(&mut self, props: &[Prop]) {
        if let (Some(page), Some(ring)) = (crate::hub::place_of(props), &mut self.ring) {
            (ring[0], ring[1]) = (ring[0] + page[0], ring[1] + page[1]);
        }
    }

    /// It has read what it should, so it can go on.
    pub fn was_read(&mut self, hub: &mut Hub, say: &mut Say) {
        if !self.reads_on {
            return;
        }
        match rotor::step(&self.all, self.at, Kind::Elements, false) {
            Some(next) => {
                (self.at, self.part) = (Some(next), None);
                self.tell(hub, say, true);
            }
            None => self.reads_on = false,
        }
    }

    // -- Doing something ---------------------------------------------------------

    /// Returns whether it was one of our keys.
    pub fn key(&mut self, hub: &mut Hub, say: &mut Say, grab: &str, props: &[Prop]) {
        let code = get(props, "code").unwrap_or_default();
        if let Some(what) = of_key(code, has(props, "mod-shift"), grab == "reader-quick") {
            self.act(hub, say, what);
        }
    }

    pub fn act(&mut self, hub: &mut Hub, say: &mut Say, what: Do) {
        if !self.is_on {
            return;
        }
        self.hello = self.hello.map(|n| n + 1);
        if self.hello >= Some(KNOWS) {
            self.end_hello(hub);
        }
        self.reads_on = false;
        match what {
            Do::Step(back) => {
                let to = match (self.at, hub.get("reader-navigation")) {
                    (Some(at), "groups") => rotor::step_beside(&self.all, at, back),
                    (at, _) => rotor::step(&self.all, at, Kind::Elements, back),
                };
                self.go(hub, say, to);
            }
            Do::Kind(back) => self.step_kind(hub, say, back),
            Do::Rotor(back) => {
                let all = self.offered(hub);
                let at = all.iter().position(|k| *k == self.kind);
                let next = at.map_or(0, |at| {
                    (at + if back { all.len() - 1 } else { 1 }) % all.len().max(1)
                });
                if let Some(kind) = all.get(next) {
                    self.kind = *kind;
                    self.part = None;
                    say.now(hub, kind_name(*kind));
                }
            }
            Do::Jump(kind, back) => {
                let to = rotor::step(&self.all, self.at, kind, back);
                self.go(hub, say, to);
            }
            Do::Level(level, back) => {
                let mut to = self.at;
                loop {
                    to = rotor::step(&self.all, to, Kind::Headings, back);
                    if to.is_none_or(|to| self.all[to].level == level) {
                        break;
                    }
                }
                self.go(hub, say, to);
            }
            Do::Enter => {
                let to = self.at.and_then(|at| rotor::enter(&self.all, at));
                self.go(hub, say, to);
            }
            Do::Leave => {
                let to = self.at.and_then(|at| rotor::leave(&self.all, at));
                self.go(hub, say, to);
            }
            Do::First => {
                let to = (!self.all.is_empty()).then_some(0);
                self.go(hub, say, to);
            }
            Do::Last => {
                let to = self.all.len().checked_sub(1);
                self.go(hub, say, to);
            }
            Do::Activate => self.press(hub, "left"),
            Do::Menu => self.press(hub, "right"),
            Do::ReadOn => {
                self.reads_on = true;
                self.tell(hub, say, true);
            }
            Do::Stop => say.stop(hub),
            Do::Back => hub.key("Escape"),
            Do::Play => hub.key("MediaPlayPause"),
            Do::Scroll(x, y) => {
                let (x, y) = (x * 400.0, y * 400.0);
                if let Some(ring) = self.ring {
                    hub.point(crate::hub::middle(ring));
                }
                let by = [val("dx", x.to_string()), val("dy", y.to_string())];
                hub.message("scroll", crate::hub::POINTER, &by);
            }
            Do::Title => {
                let window = hub.active();
                let text = window.map_or_else(
                    || tr!("Desktop").to_owned(),
                    |w| match w.app_name.is_empty() || w.title.contains(&w.app_name) {
                        true => w.title,
                        false => format!("{}, {}", w.title, w.app_name),
                    },
                );
                let count = self.all.iter().filter(|e| e.role == Role::Heading).count();
                let count = trn!("{count} heading", "{count} headings", count).to_string();
                say.now(hub, &join(&text, &count));
            }
            Do::Details => self.details(hub, say),
            Do::Copy => {
                if let Some(text) = self.now().map(Element::text) {
                    self.clip = Some(text);
                    say.now(hub, tr!("Copied"));
                }
            }
            Do::Find => self.open_find(hub),
            Do::FindNext(back) => self.find_next(hub, say, back),
            Do::Help => say.now(hub, &help()),
            Do::Describe => self.ask_description(hub, say),
        }
    }

    /// Go there, or say that there is nothing more.
    fn go(&mut self, hub: &mut Hub, say: &mut Say, to: Option<usize>) {
        let Some(to) = to else {
            say.now(hub, tr!("Nothing more"));
            return;
        };
        (self.at, self.part) = (Some(to), None);
        self.tell(hub, say, true);
    }

    fn offered(&self, hub: &Hub) -> Vec<Kind> {
        let chosen = hub.get("reader-rotor").split_whitespace();
        let chosen: Vec<Kind> = chosen.filter_map(Kind::named).collect();
        let mut all = rotor::offered(&chosen, &self.all);
        if all.is_empty() {
            all.push(Kind::Elements);
        }
        all
    }

    fn step_kind(&mut self, hub: &mut Hub, say: &mut Say, back: bool) {
        // Arrows change a slider, as nothing else would.
        if let Some(e) = self.now().filter(|e| e.role == Role::Slider) {
            let id = e.id.clone();
            hub.message("focus", &id, &[val("seat", "compositor:seat")]);
            return hub.key(if back { "ArrowUp" } else { "ArrowDown" });
        }
        let kind = self.kind;
        if kind.is_setting() {
            return self.step_setting(hub, say, back);
        }
        if !kind.is_within() {
            let to = rotor::step(&self.all, self.at, kind, back);
            return self.go(hub, say, to);
        }
        let Some(text) = self.now().map(Element::text) else {
            return;
        };
        let Some(part) = rotor::part(&text, self.part.clone(), kind, back) else {
            return say.now(hub, tr!("Nothing more"));
        };
        let said: String = text.chars().skip(part.start).take(part.len()).collect();
        let said = match said.chars().collect::<Vec<_>>()[..] {
            [c] => say.character(c),
            _ => say.readable(hub, &said),
        };
        say.now(hub, &said);
        self.part = Some(part);
    }

    fn step_setting(&mut self, hub: &mut Hub, say: &mut Say, back: bool) {
        let (key, all): (_, &[&str]) = match self.kind {
            Kind::Rate => {
                let step = if back { 0.25 } else { -0.25 };
                let rate = (hub.number("reader-rate") + step).clamp(0.5, 6.0);
                hub.set("reader-rate", &rate.to_string());
                let percent = (rate * 100.0).round().to_string();
                return say.now(hub, &tr!("{percent} percent", percent));
            }
            Kind::Detail => ("reader-detail", &["low", "normal", "high"]),
            _ => ("reader-punctuation", &["none", "some", "all"]),
        };
        let at = all.iter().position(|a| *a == hub.get(key)).unwrap_or(1);
        let to = if back { at + 1 } else { at.saturating_sub(1) };
        let to = to.min(all.len() - 1);
        hub.set(key, all[to]);
        let said = match all[to] {
            "low" => tr!("little"),
            "normal" => tr!("normal"),
            "high" | "all" => tr!("everything"),
            "none" => tr!("none"),
            _ => tr!("some"),
        };
        say.now(hub, said);
    }

    fn press(&mut self, hub: &mut Hub, button: &'static str) {
        if let Some(id) = self.now().map(|e| e.id.clone()) {
            hub.press(&id, button, 1);
            self.changed();
            self.pages_at = self
                .pages_at
                .map(|_| Instant::now() + Duration::from_millis(400));
        }
    }

    /// Whether there is someone who could say what is in an image
    fn can_describe(hub: &Hub) -> bool {
        let all = hub.tree.objects_of_type("writing-tools");
        all.iter().any(|o| is(o, "available"))
    }

    /// The picture is taken by `byo-assistant`, which asks first who may get it, so there is never one here.
    fn ask_description(&mut self, hub: &mut Hub, say: &mut Say) {
        let Some(e) = self.now() else {
            return;
        };
        if hub.is_locked || e.role == Role::Password {
            return say.now(hub, tr!("This can’t be described."));
        }
        if !Self::can_describe(hub) {
            return say.now(
                hub,
                tr!("To have images described, choose who does it in Settings, Writing Tools."),
            );
        }
        let id = e.id.clone();
        match id.split_once('#') {
            Some((view, node)) => {
                let props = [val("node", node), flag("reveal")];
                hub.ask("page-contents", view, &props, Ask::Picture(view.to_owned()));
            }
            None => self.send_picture(hub, say, &id, None),
        }
    }

    /// Where it is on a page
    pub fn picture_came(&mut self, hub: &mut Hub, say: &mut Say, view: &str, props: &[Prop]) {
        match crate::hub::place_of(props) {
            Some(place) => self.send_picture(hub, say, view, Some(place)),
            None => say.now(hub, tr!("This can’t be described.")),
        }
    }

    fn send_picture(&mut self, hub: &mut Hub, say: &mut Say, view: &str, area: Option<Place>) {
        let window = hub.active();
        let window = window.as_ref();
        let mut props = vec![
            val("view", view),
            val("window", window.map_or("", |w| w.id.as_str())),
            val("app", window.map_or("", |w| w.app.as_str())),
            val("seat", crate::service::SEAT),
            val("language", byo_kit::localized::code()),
        ];
        props.extend(area.map(|[x, y, w, h]| val("area", format!("{x:.1} {y:.1} {w:.1} {h:.1}"))));
        hub.ask("describe", "assistant:writing", &props, Ask::Description);
        say.now(hub, tr!("Describing…"));
    }

    pub fn description_came(&mut self, hub: &Hub, say: &mut Say, props: &[Prop]) {
        if !self.is_on || hub.is_locked {
            return;
        }
        let text = match (get(props, "text"), get(props, "error")) {
            (Some(text), _) => {
                let text = say.readable(hub, &byo_kit::plain::lines(text, 4000));
                // It can be wrong, so nobody should take it for what the author of the image has written.
                tr!("Generated description: {text}", text)
            }
            (_, Some("cancelled")) => return,
            (_, Some("off" | "empty" | "secret" | "no-picture" | "unhandled") | None) => {
                tr!("This can’t be described.").to_owned()
            }
            (_, Some(why)) => byo_kit::plain::line(why, 300),
        };
        // What is read now can be the window that had the question.
        say.then(hub, &text);
    }

    /// Everything about it, with letters that are hard to hear
    fn details(&mut self, hub: &Hub, say: &mut Say) {
        let Some(e) = self.now().cloned() else {
            return;
        };
        let mut parts = vec![self.describe(hub, say)];
        let text = e.text();
        if (2..=24).contains(&text.chars().count()) {
            let spelled = text.chars().map(|c| match phonetic(c) {
                Some(word) => word.to_owned(),
                None => say.character(c),
            });
            parts.push(spelled.collect::<Vec<_>>().join(", "));
        }
        let at = self.at.unwrap_or(0);
        let around = std::iter::successors(rotor::leave(&self.all, at), |at| {
            rotor::leave(&self.all, *at)
        });
        for i in around.take(4) {
            let e = &self.all[i];
            let what = role_name(e);
            parts.push(tr!("in {place}", place = join(&e.name, what)).to_string());
        }
        say.now(hub, &parts.join("\n"));
    }

    // -- Finding -----------------------------------------------------------------

    fn open_find(&mut self, hub: &mut Hub) {
        let text = self.find.clone().unwrap_or_default();
        let floating = Floating {
            title: tr!("Find on Screen"),
            width: 320.0,
            place: "middle",
            is_transient: true,
            ..Floating::default()
        };
        let field = [
            val("value", text.as_str()),
            val("aria-label", tr!("Find on Screen")),
            val("class", "w-full"),
            flag("autofocus"),
        ];
        hub.out.page(|page| {
            let inside = [
                val("class", format!("{CONTENT} p-4")),
                val("events", "keydown capture"),
            ];
            page.put_with(KIND, FIND, &floating.props(), |page| {
                page.put_with("view", "find-in", &inside, |page| {
                    page.put("text-field", FIELD, &field);
                });
            });
        });
        self.find = Some(text);
    }

    /// What was typed there, or that it was closed.
    pub fn find_event(&mut self, hub: &mut Hub, say: &mut Say, kind: &str, props: &[Prop]) {
        match kind {
            "input" => self.find = get(props, "value").map(str::to_owned),
            "submit" | "close" => {
                hub.out.batch(|em| em.destroy(KIND, FIND));
                let text = get(props, "value").map(str::to_owned);
                self.find = text.or(self.find.take());
                if kind == "submit" {
                    self.find_next(hub, say, false);
                }
            }
            _ => {}
        }
    }

    fn find_next(&mut self, hub: &mut Hub, say: &mut Say, back: bool) {
        let Some(text) = self.find.clone() else {
            return self.open_find(hub);
        };
        let simplify = |t: &str| find::simplify(t);
        let to = match back {
            false => rotor::search(&self.all, self.at, &text, &simplify),
            true => {
                let wanted = simplify(&text);
                let end = self.at.unwrap_or(self.all.len());
                let mut all = (0..end).rev();
                all.find(|i| simplify(&self.all[*i].text()).contains(&wanted))
            }
        };
        match to {
            Some(_) => self.go(hub, say, to),
            None => say.now(hub, tr!("Not found")),
        }
    }

    // -- Fingers -----------------------------------------------------------------

    pub fn finger(&mut self, hub: &mut Hub, say: &mut Say, props: &[Prop]) {
        let id = number(props, "finger").unwrap_or(0.0) as u64;
        let at = [
            number(props, "x").unwrap_or(0.0),
            number(props, "y").unwrap_or(0.0),
        ];
        let now = self.begin.elapsed().as_secs_f64();
        let gestures = match get(props, "type") {
            Some("start") => self.touches.down(id, at, now),
            Some("move") => self.touches.moved(id, at, now),
            _ => self.touches.up(id, now),
        };
        if get(props, "type") == Some("start") {
            // What is below a tap is read as well.
            self.look_at(hub, at);
        }
        self.gestures(gestures, hub, say);
    }

    fn look_at(&mut self, hub: &mut Hub, [x, y]: [f64; 2]) {
        if !hub.is_asking(&Ask::Touched) {
            let at = [val("x", x.to_string()), val("y", y.to_string())];
            hub.ask("places", crate::hub::POINTER, &at, Ask::Touched);
        }
    }

    fn gestures(&mut self, gestures: Vec<Gesture>, hub: &mut Hub, say: &mut Say) {
        for gesture in gestures {
            match gesture {
                Gesture::Explore => {
                    if let Some(at) = self.touches.exploring() {
                        self.look_at(hub, at);
                    }
                }
                Gesture::Tap(1, 1) => match self.touched.take() {
                    Some(id) if id == OFF => hub.set("reader", "false"),
                    Some(id) => self.go_to(hub, say, &id),
                    None => {}
                },
                gesture => {
                    if let Some(what) = of_gesture(gesture) {
                        self.act(hub, say, what);
                    }
                }
            }
        }
    }

    /// What is below a finger
    pub fn touched_came(&mut self, hub: &mut Hub, say: &mut Say, props: &[Prop]) {
        let places = crate::hub::places_of(props);
        let ours = format!("{}:", crate::say::own());
        let off = format!("{ours}{OFF}");
        let is_off = |(id, _): &(String, Place)| outline::is_in(&hub.tree, id, &off);
        if places.first().is_some_and(is_off) && self.touches.exploring().is_none() {
            self.touched = Some(OFF.to_owned());
            return;
        }
        let mut ids = places.iter().filter(|(id, _)| !id.starts_with(&ours));
        let found = ids.find_map(|(id, _)| outline::around(&hub.tree, id));
        let id = match found {
            Some(Ok(e)) => e.id,
            Some(Err(page)) => page,
            None => return,
        };
        match self.touches.exploring() {
            Some(_) if self.now().is_some_and(|e| e.id == id) => {}
            Some(_) => self.go_to(hub, say, &id),
            None => self.touched = Some(id),
        }
    }

    fn go_to(&mut self, hub: &mut Hub, say: &mut Say, id: &str) {
        let is_it = |e: &Element| e.id == id || e.id.starts_with(&format!("{id}#"));
        if let Some(at) = self.all.iter().position(is_it) {
            return self.go(hub, say, Some(at));
        }
        // It is in another window or the panel: that is where one is then.
        let mut top = id.to_owned();
        while let Some(parent) = hub.tree.get(&top).and_then(|o| o.parent.clone()) {
            top = parent;
        }
        self.all = hub.elements(&top);
        let at = self.all.iter().position(is_it);
        self.go(hub, say, at);
    }
}

/// What is said about one of these things
pub fn said(hub: &Hub, say: &mut Say, all: &[Element], at: usize) -> String {
    let text = say.element(hub, &all[at], rotor::position(all, at));
    let e = &all[at];
    if e.role == Role::Image && e.name.is_empty() {
        return match Reader::can_describe(hub) && hub.get("reader-detail") != "low" {
            true => {
                tr!("image without a description. To have it described, press V with Caps Lock.")
                    .to_owned()
            }
            false => tr!("image without a description").to_owned(),
        };
    }
    match text.is_empty() {
        true => tr!("unnamed").to_owned(),
        false => text,
    }
}

fn is_current(e: &Element) -> bool {
    e.is("current") || e.is("selected") && matches!(e.role, Role::Item | Role::MenuItem)
}

fn join(a: &str, b: &str) -> String {
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b.to_owned(),
        (_, true) => a.to_owned(),
        _ => format!("{a}, {b}"),
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Elements => tr!("Everything"),
        Kind::Headings => tr!("Headings"),
        Kind::Links => tr!("Links"),
        Kind::Controls => tr!("Controls"),
        Kind::Fields => tr!("Fields"),
        Kind::Landmarks => tr!("Sections"),
        Kind::Images => tr!("Images"),
        Kind::Lists => tr!("Lists"),
        Kind::Tables => tr!("Tables"),
        Kind::Text => tr!("Paragraphs"),
        Kind::Lines => tr!("Lines"),
        Kind::Words => tr!("Words"),
        Kind::Characters => tr!("Characters"),
        Kind::Rate => tr!("Speaking Rate"),
        Kind::Detail => tr!("Detail"),
        Kind::Punctuation => tr!("Punctuation"),
    }
}

/// What keys such as `Meta+F5` are called
fn spoken(hub: &Hub, keys: &str) -> String {
    let is_mac = hub.key_style() == KeyStyle::Mac;
    let name = |key: &str| match key {
        "Meta" if is_mac => crate::say::sign_name("Command").to_owned(),
        "Alt" if is_mac => crate::say::sign_name("Option").to_owned(),
        "Ctrl" | "Control" => crate::say::sign_name("Control").to_owned(),
        "Shift" => crate::say::sign_name("Shift").to_owned(),
        other => other.to_owned(),
    };
    keys.split('+').map(name).collect::<Vec<_>>().join(" ")
}

fn help() -> String {
    tr!("Hold Caps Lock or Insert. Left and Right go through everything. Up and Down go to the next of a kind, and Page Up and Page Down choose the kind. Space activates. A reads on. F finds. Control stops.")
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo_kit::out::test_out;

    const DESK: &str = "+window-info windows:i window=a:win view=root title=Mail active order=10
        +view windows:root {
          +text a:h content=Inbox class='text-2xl'
          +view a:new role=button events=click { +text a:new-t content='New Message' }
          +view a:mute role=switch aria-checked=false events=click aria-label=Mute
          +text a:t content='Hello there'
        }";

    struct Test<F: Fn() -> String>(Hub, Say, Reader, F);

    fn start(text: &str) -> Test<impl Fn() -> String> {
        let (out, take) = test_out();
        let mut hub = Hub::new(out);
        for (key, value) in crate::settings::ALL {
            hub.settings.insert(key.to_owned(), value.to_owned());
        }
        hub.settings.insert("reader".into(), "true".into());
        hub.observe(true, true, &[]);
        hub.apply(&parse(text).unwrap());
        let (mut say, mut reader) = (Say::default(), Reader::new());
        reader.objects(&mut hub, &mut say, &mut Made::default());
        reader.update(&mut hub, &mut say);
        Test(hub, say, reader, take)
    }

    impl<F: Fn() -> String> Test<F> {
        fn act(&mut self, what: Do) -> &str {
            self.2.act(&mut self.0, &mut self.1, what);
            &self.1.last
        }

        fn send(&mut self, text: &str) -> &str {
            self.1.last.clear();
            self.0.apply(&parse(text).unwrap());
            self.2.update(&mut self.0, &mut self.1);
            &self.1.last
        }
    }

    #[test]
    fn through_a_window() {
        let mut t = start(DESK);
        assert_eq!(t.1.last, "Mail, Inbox, heading 1");
        assert_eq!(t.act(Do::Step(false)), "New Message, button");
        assert_eq!(t.act(Do::Step(false)), "Mute, switch, off");
        assert_eq!(t.act(Do::Jump(Kind::Headings, true)), "Inbox, heading 1");
        assert_eq!(t.act(Do::Jump(Kind::Links, false)), "Nothing more");
        assert_eq!(t.act(Do::Last), "Hello there");
        t.2.kind = Kind::Words;
        assert_eq!(t.act(Do::Kind(false)), "Hello");
        assert_eq!(t.act(Do::Kind(false)), "there");
        t.2.find = Some("messa".into());
        assert_eq!(t.act(Do::FindNext(false)), "New Message, button");
        (t.3)();
        t.act(Do::Activate);
        let out = (t.3)();
        assert!(
            out.contains(".reveal a:new") && out.contains("?measure"),
            "{out}"
        );
    }

    #[test]
    fn what_changes() {
        let mut t = start(DESK);
        t.act(Do::Jump(Kind::Controls, false));
        t.act(Do::Step(false));
        assert_eq!(t.send("@view a:mute aria-checked=true"), "on");
        // Something before it doesn't move the cursor.
        assert_eq!(
            t.send("@view windows:root { +text a:x content=New @text a:h }"),
            ""
        );
        assert_eq!(t.2.now().unwrap().id, "a:mute");
        let alert =
            "@view windows:root { +view a:al role=alert { +text a:al-t content='No network' } }";
        t.1.ended(&t.0);
        t.1.ended(&t.0);
        for _ in 0..9 {
            t.1.ended(&t.0);
        }
        assert_eq!(t.send(alert), "No network");
    }

    #[test]
    fn menus_are_followed() {
        let mut t = start(DESK);
        let item = |id, more| {
            format!("+view popups:{id} role=menuitem {more} {{ +text popups:{id}-t content={id} }}")
        };
        let menu = |a, b| {
            format!(
                "+view popups:p for=a:m order=5 {{ +view popups:l role=menu {{ {} {} }} }}",
                item("Cut", a),
                item("Copy", b)
            )
        };
        t.send(&menu("", ""));
        assert_eq!(t.2.view, "popups:p");
        assert_eq!(t.send(&menu("", "aria-current=true")), "Copy, 2 of 2");
        assert_eq!(t.send(&menu("aria-current=true", "")), "Cut, 1 of 2");
        assert_eq!(t.send("-view popups:p"), "Mail, Inbox, heading 1");
    }

    #[test]
    fn keys_and_fingers() {
        assert_eq!(
            of_key("KeyH", true, true),
            Some(Do::Jump(Kind::Headings, true))
        );
        assert_eq!(of_key("Digit2", false, true), Some(Do::Level(2, false)));
        assert_eq!(of_key("KeyA", false, true), None);
        assert_eq!(of_key("KeyA", false, false), Some(Do::ReadOn));
        assert_eq!(of_gesture(Gesture::Tap(1, 2)), Some(Do::Activate));
    }
}
