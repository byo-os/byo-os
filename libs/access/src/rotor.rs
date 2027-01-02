//! What is in a window for someone who can't see it: a list of things in the order that they are read in, each with how deep
//! it is in others. The rotor is how one goes through it: from heading to heading, from link to link, and so on.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Text,
    Heading,
    Link,
    Button,
    /// Opens a menu or a list
    PopUp,
    Checkbox,
    Radio,
    Switch,
    Slider,
    Progress,
    Field,
    Password,
    Tab,
    Item,
    MenuItem,
    Image,
    List,
    Table,
    Cell,
    Toolbar,
    TabList,
    Menu,
    Dialog,
    Alert,
    Landmark,
    Group,
    Window,
}

impl Role {
    /// By the name that ARIA has for it, or a browser, or the bus for accessibility
    pub fn named(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        Some(match name.as_str() {
            "text" | "statictext" | "static" | "label" | "paragraph" | "p" => Self::Text,
            "heading" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Self::Heading,
            "link" => Self::Link,
            "button" | "clickable" | "push button" | "toggle button" => Self::Button,
            "combobox" | "combo box" | "popupbutton" | "select" => Self::PopUp,
            "checkbox" | "check box" => Self::Checkbox,
            "radio" | "radio button" => Self::Radio,
            "switch" => Self::Switch,
            "slider" | "spinbutton" | "spin button" | "scrollbar" => Self::Slider,
            "progressbar" | "progress bar" | "meter" | "level bar" => Self::Progress,
            "textbox" | "searchbox" | "text field" | "entry" | "textarea" => Self::Field,
            "password text" => Self::Password,
            "tab" | "page tab" => Self::Tab,
            "option" | "listitem" | "list item" | "treeitem" | "tree item" | "row"
            | "table row" => Self::Item,
            "menuitem" | "menu item" | "menuitemcheckbox" | "check menu item" | "menuitemradio"
            | "radio menu item" => Self::MenuItem,
            "img" | "image" | "icon" | "graphic" | "figure" => Self::Image,
            "list" | "listbox" | "list box" | "tree" | "grid" => Self::List,
            "table" | "treegrid" | "tree table" => Self::Table,
            "cell" | "gridcell" | "table cell" | "columnheader" | "rowheader" => Self::Cell,
            "toolbar" | "tool bar" => Self::Toolbar,
            "tablist" | "page tab list" => Self::TabList,
            "menu" | "menubar" | "menu bar" => Self::Menu,
            "dialog" | "alertdialog" => Self::Dialog,
            "alert" | "status" | "notification" => Self::Alert,
            "main" | "navigation" | "banner" | "contentinfo" | "complementary" | "search"
            | "region" | "form" | "landmark" => Self::Landmark,
            "group" | "radiogroup" | "article" | "panel" | "section" => Self::Group,
            "window" | "frame" => Self::Window,
            _ => return None,
        })
    }

    /// Whether one can do something with it
    pub fn is_control(self) -> bool {
        matches!(
            self,
            Self::Link
                | Self::Button
                | Self::PopUp
                | Self::Checkbox
                | Self::Radio
                | Self::Switch
                | Self::Slider
                | Self::Field
                | Self::Password
                | Self::Tab
                | Self::Item
                | Self::MenuItem
                | Self::Cell
        )
    }

    /// Whether what is in it is read on its own. What is in a button is its name.
    pub fn is_container(self) -> bool {
        matches!(
            self,
            Self::List
                | Self::Table
                | Self::Toolbar
                | Self::TabList
                | Self::Menu
                | Self::Dialog
                | Self::Landmark
                | Self::Group
                | Self::Window
        )
    }

    pub fn is_field(self) -> bool {
        matches!(self, Self::Field | Self::Password)
    }
}

/// Something in a window
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    /// The object, or a view, `#` and a number for something on a website
    pub id: String,
    pub role: Role,
    pub name: String,
    pub value: String,
    /// Such as `checked=true`, as ARIA has it
    pub state: Vec<(String, String)>,
    pub depth: usize,
    /// Of a heading, from 1, or 0
    pub level: u8,
}

impl Element {
    pub fn new(id: &str, role: Role, name: &str, depth: usize) -> Self {
        Self {
            id: id.to_owned(),
            role,
            name: name.to_owned(),
            value: String::new(),
            state: Vec::new(),
            depth,
            level: 0,
        }
    }

    pub fn state(&self, name: &str) -> Option<&str> {
        self.state
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn is(&self, name: &str) -> bool {
        self.state(name).is_some_and(|v| v != "false")
    }

    /// All that is written in it
    pub fn text(&self) -> String {
        match (self.name.is_empty(), self.value.is_empty()) {
            (false, false) if self.name != self.value => format!("{} {}", self.name, self.value),
            (true, _) => self.value.clone(),
            _ => self.name.clone(),
        }
    }
}

/// What the rotor is set to
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Everything, one after the other
    Elements,
    Headings,
    Links,
    Controls,
    Fields,
    Landmarks,
    Images,
    Lists,
    Tables,
    Text,
    // What is in the element
    Lines,
    Words,
    Characters,
    // These change something.
    Rate,
    /// How much is said
    Detail,
    Punctuation,
}

impl Kind {
    pub const ALL: [Self; 16] = [
        Self::Elements,
        Self::Headings,
        Self::Links,
        Self::Controls,
        Self::Fields,
        Self::Landmarks,
        Self::Images,
        Self::Lists,
        Self::Tables,
        Self::Text,
        Self::Lines,
        Self::Words,
        Self::Characters,
        Self::Rate,
        Self::Detail,
        Self::Punctuation,
    ];

    /// Its name in the settings
    pub fn id(self) -> &'static str {
        match self {
            Self::Elements => "elements",
            Self::Headings => "headings",
            Self::Links => "links",
            Self::Controls => "controls",
            Self::Fields => "fields",
            Self::Landmarks => "landmarks",
            Self::Images => "images",
            Self::Lists => "lists",
            Self::Tables => "tables",
            Self::Text => "text",
            Self::Lines => "lines",
            Self::Words => "words",
            Self::Characters => "characters",
            Self::Rate => "rate",
            Self::Detail => "detail",
            Self::Punctuation => "punctuation",
        }
    }

    pub fn named(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    /// The key for going to the next one, as in other screen readers. With Shift, it is the previous one.
    pub fn of_key(key: &str) -> Option<Self> {
        Some(match key {
            "h" => Self::Headings,
            "k" => Self::Links,
            "b" => Self::Controls,
            "e" => Self::Fields,
            "d" => Self::Landmarks,
            "g" => Self::Images,
            "l" => Self::Lists,
            "t" => Self::Tables,
            "p" => Self::Text,
            _ => return None,
        })
    }

    pub fn is_within(self) -> bool {
        matches!(self, Self::Lines | Self::Words | Self::Characters)
    }

    pub fn is_setting(self) -> bool {
        matches!(self, Self::Rate | Self::Detail | Self::Punctuation)
    }

    pub fn has(self, element: &Element) -> bool {
        let role = element.role;
        match self {
            Self::Elements => true,
            Self::Headings => role == Role::Heading,
            Self::Links => role == Role::Link,
            Self::Controls => role.is_control() && role != Role::Link && role != Role::Item,
            Self::Fields => role.is_field(),
            Self::Landmarks => matches!(role, Role::Landmark | Role::Dialog | Role::Toolbar),
            Self::Images => role == Role::Image,
            Self::Lists => role == Role::List,
            Self::Tables => role == Role::Table,
            Self::Text => role == Role::Text && element.name.chars().count() >= 40,
            _ => false,
        }
    }
}

/// What the rotor offers for what is there: only kinds that there are some of
pub fn offered(chosen: &[Kind], all: &[Element]) -> Vec<Kind> {
    let is_there = |k: &Kind| k.is_within() || k.is_setting() || all.iter().any(|e| k.has(e));
    chosen.iter().copied().filter(is_there).collect()
}

/// The next one of a kind after `at`, or the previous one. `None` if there is none, so that one hears that it ends.
pub fn step(all: &[Element], at: Option<usize>, kind: Kind, back: bool) -> Option<usize> {
    let is_it = |i: &usize| kind.has(&all[*i]);
    match (at, back) {
        (None, false) => (0..all.len()).find(is_it),
        (None, true) => (0..all.len()).rev().find(is_it),
        (Some(at), false) => (at + 1..all.len()).find(is_it),
        (Some(at), true) => (0..at.min(all.len())).rev().find(is_it),
    }
}

/// The next one with the same parent, if one only goes through those of a level
pub fn step_beside(all: &[Element], at: usize, back: bool) -> Option<usize> {
    let depth = all.get(at)?.depth;
    let is_end = |i: &usize| all[*i].depth < depth;
    let is_it = |i: &usize| all[*i].depth == depth;
    match back {
        false => (at + 1..all.len()).take_while(|i| !is_end(i)).find(is_it),
        true => (0..at).rev().take_while(|i| !is_end(i)).find(is_it),
    }
}

/// The first one in it
pub fn enter(all: &[Element], at: usize) -> Option<usize> {
    let depth = all.get(at)?.depth;
    all.get(at + 1).filter(|e| e.depth > depth).map(|_| at + 1)
}

/// The one that it is in. Nothing is in a button.
pub fn leave(all: &[Element], at: usize) -> Option<usize> {
    let depth = all.get(at)?.depth;
    (0..at)
        .rev()
        .find(|i| all[*i].depth < depth && all[*i].role != Role::Button)
}

/// All that is in it, without itself
pub fn inside(all: &[Element], at: usize) -> Range<usize> {
    let Some(depth) = all.get(at).map(|e| e.depth) else {
        return 0..0;
    };
    let end = (at + 1..all.len())
        .find(|i| all[*i].depth <= depth)
        .unwrap_or(all.len());
    at + 1..end
}

/// Which one it is of those next to it, from 1, and how many there are, if it is one of several of the same kind
pub fn position(all: &[Element], at: usize) -> Option<(usize, usize)> {
    let element = all.get(at)?;
    if !matches!(
        element.role,
        Role::Item | Role::MenuItem | Role::Tab | Role::Radio
    ) {
        return None;
    }
    let count = |back: bool| {
        let next = |i: &usize| step_beside(all, *i, back);
        let others = std::iter::successors(next(&at), next);
        others.take_while(|i| all[*i].role == element.role).count()
    };
    let (before, after) = (count(true), count(false));
    (before + after > 0).then_some((before + 1, before + after + 1))
}

/// Where the same thing is after the list has changed: itself, or else what is at its place now
pub fn find_again(all: &[Element], id: &str, was_at: usize) -> Option<usize> {
    let found = all.iter().position(|e| e.id == id);
    found.or_else(|| (!all.is_empty()).then(|| was_at.min(all.len() - 1)))
}

/// Find a text, after `at` and then from the beginning. Accents don't matter if `simplify` takes them away.
pub fn search(
    all: &[Element],
    at: Option<usize>,
    text: &str,
    simplify: &dyn Fn(&str) -> String,
) -> Option<usize> {
    let wanted = simplify(text);
    if wanted.trim().is_empty() {
        return None;
    }
    let start = at.map_or(0, |at| at + 1);
    let order = (start..all.len()).chain(0..start.min(all.len()));
    order
        .into_iter()
        .find(|i| simplify(&all[*i].text()).contains(&wanted))
}

/// The part of a text before or after a place, all in characters. `None` if it ends there.
pub fn part(
    text: &str,
    from: Option<Range<usize>>,
    kind: Kind,
    back: bool,
) -> Option<Range<usize>> {
    let parts: Vec<(usize, &str)> = match kind {
        Kind::Characters => text.grapheme_indices(true).collect(),
        Kind::Words => text
            .split_word_bound_indices()
            .filter(|(_, w)| !w.trim().is_empty())
            .collect(),
        _ => {
            let mut at = 0;
            let lines = text.split_inclusive('\n').map(|line| {
                let start = at;
                at += line.len();
                (start, line)
            });
            lines.filter(|(_, l)| !l.trim().is_empty()).collect()
        }
    };
    let chars = |bytes: usize| text[..bytes].chars().count();
    let mut all = parts.iter().map(|(at, part)| {
        let start = chars(*at);
        start..start + part.chars().count()
    });
    match (from, back) {
        (None, false) => all.next(),
        (None, true) => all.next_back(),
        (Some(from), false) => all.find(|p| p.start >= from.end.max(from.start + 1)),
        (Some(from), true) => all.rfind(|p| p.end <= from.start),
    }
}

/// What fingers do on a screen while the reader has all of it
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Gesture {
    /// One finger is on it for longer, or moves slowly: read what is below it
    Explore,
    /// So many fingers, so many times
    Tap(u8, u8),
    /// So many fingers: left, right, up or down
    Swipe(u8, Way),
    /// Two fingers that turn around each other, clockwise or not
    Turn(bool),
    /// Two fingers that go from side to side: go back
    Scrub,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Way {
    Left,
    Right,
    Up,
    Down,
}

/// Seconds, and logical pixels
const TAP_TIME: f64 = 0.25;
const NEXT_TAP: f64 = 0.3;
const SWIPE_TIME: f64 = 0.35;
const SWIPE: f64 = 48.0;
const STILL: f64 = 14.0;
const TURN: f64 = 0.45;

#[derive(Debug, Clone, Copy)]
struct Finger {
    id: u64,
    from: [f64; 2],
    now: [f64; 2],
    /// How often it went the other way horizontally, and since where
    turns: u8,
    way: f64,
    turned_at: f64,
}

/// Makes gestures from fingers. All times are in seconds, from any point.
#[derive(Debug, Default)]
pub struct Touches {
    fingers: Vec<Finger>,
    /// Those that are up already, but belong to the same gesture
    ended: Vec<Finger>,
    began: f64,
    most: u8,
    is_exploring: bool,
    /// The angle between two fingers when the last step of the rotor was
    angle: Option<f64>,
    has_turned: bool,
    /// Taps so far, with how many fingers, and until when there can be another one
    taps: Option<(u8, u8, f64)>,
}

impl Touches {
    fn finger(&mut self, id: u64) -> Option<&mut Finger> {
        self.fingers.iter_mut().find(|f| f.id == id)
    }

    /// Where one is exploring now
    pub fn exploring(&self) -> Option<[f64; 2]> {
        self.fingers
            .first()
            .filter(|_| self.is_exploring)
            .map(|f| f.now)
    }

    pub fn down(&mut self, id: u64, at: [f64; 2], now: f64) -> Vec<Gesture> {
        if self.fingers.is_empty() {
            self.ended.clear();
            self.began = now;
            self.most = 0;
            self.is_exploring = false;
            self.has_turned = false;
        }
        self.fingers.retain(|f| f.id != id);
        self.fingers.push(Finger {
            id,
            from: at,
            now: at,
            turns: 0,
            way: 0.0,
            turned_at: at[0],
        });
        self.most = self.most.max(self.fingers.len() as u8);
        // A second finger that taps while the first one explores presses what is below that.
        if self.is_exploring && self.fingers.len() == 2 {
            return Vec::new();
        }
        self.angle = self.turned();
        Vec::new()
    }

    fn turned(&self) -> Option<f64> {
        let [a, b] = self.fingers.as_slice() else {
            return None;
        };
        Some((b.now[1] - a.now[1]).atan2(b.now[0] - a.now[0]))
    }

    pub fn moved(&mut self, id: u64, at: [f64; 2], now: f64) -> Vec<Gesture> {
        let Some(finger) = self.finger(id) else {
            return Vec::new();
        };
        let by = at[0] - finger.turned_at;
        if finger.way == 0.0 && by.abs() > SWIPE / 2.0 {
            finger.way = by.signum();
        }
        if by * finger.way > 0.0 {
            finger.turned_at = at[0];
        } else if by.abs() > SWIPE / 2.0 && finger.way != 0.0 {
            finger.turns += 1;
            finger.way = -finger.way;
            finger.turned_at = at[0];
        }
        finger.now = at;
        if self.is_exploring {
            return vec![Gesture::Explore];
        }
        if let (Some(before), Some(after)) = (self.angle, self.turned()) {
            let full = std::f64::consts::TAU;
            let by = (after - before + full * 1.5).rem_euclid(full) - full / 2.0;
            if by.abs() >= TURN {
                self.angle = Some(after);
                self.has_turned = true;
                return vec![Gesture::Turn(by > 0.0)];
            }
        }
        self.tick(now)
    }

    /// Something can also happen because time goes by.
    pub fn tick(&mut self, now: f64) -> Vec<Gesture> {
        if let [_] = self.fingers.as_slice()
            && self.most == 1
            && !self.is_exploring
            && now - self.began > SWIPE_TIME
        {
            self.is_exploring = true;
            self.taps = None;
            return vec![Gesture::Explore];
        }
        if self.fingers.is_empty()
            && let Some((fingers, times, until)) = self.taps
            && now >= until
        {
            self.taps = None;
            return vec![Gesture::Tap(fingers, times)];
        }
        Vec::new()
    }

    /// When to call [`Self::tick`]
    pub fn next(&self) -> Option<f64> {
        let waits = self.fingers.len() == 1 && self.most == 1 && !self.is_exploring;
        let explores = waits.then_some(self.began + SWIPE_TIME + 0.001);
        let taps = self
            .taps
            .filter(|_| self.fingers.is_empty())
            .map(|(.., until)| until);
        explores.or(taps)
    }

    pub fn up(&mut self, id: u64, now: f64) -> Vec<Gesture> {
        let Some(i) = self.fingers.iter().position(|f| f.id == id) else {
            return Vec::new();
        };
        let finger = self.fingers.remove(i);
        if self.is_exploring {
            let is_tap = self.most == 2 && !self.fingers.is_empty() && i > 0;
            self.most = self.fingers.len() as u8;
            return if is_tap {
                vec![Gesture::Tap(1, 2)]
            } else {
                Vec::new()
            };
        }
        self.ended.push(finger);
        if !self.fingers.is_empty() {
            return Vec::new();
        }
        let took = now - self.began;
        let all = std::mem::take(&mut self.ended);
        let count = all.len() as f64;
        let by: [f64; 2] =
            std::array::from_fn(|i| all.iter().map(|f| f.now[i] - f.from[i]).sum::<f64>() / count);
        if self.most == 2 && all.iter().any(|f| f.turns >= 2) {
            self.taps = None;
            return vec![Gesture::Scrub];
        }
        if self.has_turned {
            return Vec::new();
        }
        let far = by[0].hypot(by[1]);
        if far >= SWIPE && took <= SWIPE_TIME * 2.0 {
            self.taps = None;
            let way = match by[0].abs() > by[1].abs() {
                true if by[0] > 0.0 => Way::Right,
                true => Way::Left,
                false if by[1] > 0.0 => Way::Down,
                false => Way::Up,
            };
            return vec![Gesture::Swipe(self.most, way)];
        }
        if far > STILL || took > TAP_TIME * 1.5 {
            return Vec::new();
        }
        let times = match self.taps {
            Some((fingers, times, until)) if fingers == self.most && now <= until + TAP_TIME => {
                times + 1
            }
            _ => 1,
        };
        // Nothing has more than three.
        if times >= 3 {
            self.taps = None;
            return vec![Gesture::Tap(self.most, times)];
        }
        self.taps = Some((self.most, times, now + NEXT_TAP));
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Vec<Element> {
        let one = |id, role, name, depth| Element::new(id, role, name, depth);
        vec![
            one("w", Role::Window, "Notes", 0),
            one("h1", Role::Heading, "Todo", 1),
            one("l", Role::List, "", 1),
            one("i1", Role::Item, "Milk", 2),
            one("i2", Role::Item, "Café", 2),
            one("i3", Role::Item, "Bread", 2),
            one("h2", Role::Heading, "Done", 1),
            one("b", Role::Button, "Save", 1),
        ]
    }

    #[test]
    fn going_through() {
        let all = page();
        assert_eq!(step(&all, None, Kind::Headings, false), Some(1));
        assert_eq!(step(&all, Some(1), Kind::Headings, false), Some(6));
        assert_eq!(step(&all, Some(6), Kind::Headings, false), None);
        assert_eq!(step(&all, Some(6), Kind::Headings, true), Some(1));
        assert_eq!(step_beside(&all, 2, false), Some(6));
        assert_eq!(step_beside(&all, 5, false), None);
        assert_eq!(
            (enter(&all, 2), leave(&all, 4), enter(&all, 7)),
            (Some(3), Some(2), None)
        );
        assert_eq!(inside(&all, 2), 3..6);
        assert_eq!(position(&all, 4), Some((2, 3)));
        assert_eq!(position(&all, 7), None);
    }

    #[test]
    fn it_only_offers_what_there_is() {
        let all = page();
        let offers = offered(&Kind::ALL, &all);
        assert!(offers.contains(&Kind::Headings) && offers.contains(&Kind::Words));
        assert!(!offers.contains(&Kind::Links) && !offers.contains(&Kind::Tables));
        assert!(Kind::ALL.iter().all(|k| Kind::named(k.id()) == Some(*k)));
    }

    #[test]
    fn finding() {
        let all = page();
        let simplify = |t: &str| t.to_lowercase().replace('é', "e");
        assert_eq!(search(&all, Some(5), "cafe", &simplify), Some(4));
        assert_eq!(search(&all, None, "x", &simplify), None);
        assert_eq!(find_again(&all, "gone", 20), Some(7));
        assert_eq!(find_again(&[], "gone", 20), None);
    }

    #[test]
    fn parts_of_text() {
        let text = "Grüß dich, Ana.\nBye";
        let word = |from, back| part(text, from, Kind::Words, back);
        assert_eq!(word(None, false), Some(0..4));
        assert_eq!(word(Some(0..4), false), Some(5..9));
        assert_eq!(word(Some(5..9), true), Some(0..4));
        assert_eq!(word(Some(0..4), true), None);
        assert_eq!(part(text, Some(0..1), Kind::Characters, false), Some(1..2));
        assert_eq!(part(text, Some(0..1), Kind::Lines, false), Some(16..19));
    }

    #[test]
    fn swipes_and_taps() {
        let mut t = Touches::default();
        t.down(1, [100.0, 100.0], 0.0);
        t.moved(1, [180.0, 105.0], 0.1);
        assert_eq!(t.up(1, 0.15), [Gesture::Swipe(1, Way::Right)]);
        t.down(1, [100.0, 100.0], 1.0);
        assert!(t.up(1, 1.05).is_empty());
        t.down(1, [101.0, 100.0], 1.2);
        assert!(t.up(1, 1.25).is_empty());
        assert!(t.tick(1.3).is_empty());
        assert_eq!(t.tick(1.6), [Gesture::Tap(1, 2)]);
        for id in 0..3 {
            t.down(id, [100.0 * id as f64, 100.0], 3.0);
        }
        for id in 0..3 {
            t.moved(id, [100.0 * id as f64, 20.0], 3.1);
        }
        assert!(t.up(0, 3.2).is_empty() && t.up(1, 3.2).is_empty());
        assert_eq!(t.up(2, 3.2), [Gesture::Swipe(3, Way::Up)]);
    }

    #[test]
    fn exploring_and_a_tap_with_another_finger() {
        let mut t = Touches::default();
        t.down(1, [100.0, 100.0], 0.0);
        let at = t.next().unwrap();
        assert_eq!(t.tick(at), [Gesture::Explore]);
        assert_eq!(t.moved(1, [300.0, 100.0], 0.6), [Gesture::Explore]);
        assert_eq!(t.exploring(), Some([300.0, 100.0]));
        t.down(2, [500.0, 300.0], 0.7);
        assert_eq!(t.up(2, 0.8), [Gesture::Tap(1, 2)]);
        assert!(t.up(1, 0.9).is_empty());
        assert!(t.next().is_none());
    }

    #[test]
    fn turning_and_scrubbing() {
        let mut t = Touches::default();
        t.down(1, [100.0, 100.0], 0.0);
        t.down(2, [200.0, 100.0], 0.0);
        assert_eq!(t.moved(2, [170.0, 170.0], 0.3), [Gesture::Turn(true)]);
        assert_eq!(t.moved(2, [200.0, 100.0], 0.5), [Gesture::Turn(false)]);
        t.up(1, 0.6);
        assert!(t.up(2, 0.6).is_empty());
        for (id, x) in [(1, 100.0), (2, 200.0)] {
            t.down(id, [x, 100.0], 2.0);
        }
        for (by, now) in [(60.0, 2.1), (0.0, 2.2), (60.0, 2.3)] {
            t.moved(1, [100.0 + by, 100.0], now);
            t.moved(2, [200.0 + by, 100.0], now);
        }
        t.up(1, 2.4);
        assert_eq!(t.up(2, 2.4), [Gesture::Scrub]);
    }
}
