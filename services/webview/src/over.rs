//! What is drawn on top of a page, as the engine can't look like everything else there: the scroll bars of the page itself,
//! and the grips, the magnifying glass and the bar while fingers select something.
//!
//! - `sight.js` says where all of this is, and does what someone wants with it, see [`sight`](crate::sight).
//! - Pages without that, such as documents that aren't trusted, have the bars of the engine, and fingers do what
//!   [`fingers`](crate::fingers) can do with a mouse.
//! - What fingers mean is the same as in a `text-field`, see `touch.rs` of the text daemon. But a page can do something by
//!   itself when it is tapped, so the first two taps are always clicks.

use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::floating::Rect;
use byo_kit::grips::{self, At, Item, Piece, px, union};
use byo_kit::mirror::Writing;
use byo_kit::out::{flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::tr;
use serde_json::{Value, json};

use crate::fingers::{Fingers, Step, press, right};
use crate::sight::{Mark, Marks, Scroll, Sight};
use crate::theme::Look;
use crate::wire;

/// How far a finger moves by accident, on a page and on a grip
const STILL: f64 = 8.0;
const STILL_ON_GRIP: f64 = 3.0;

/// Taps belong together if there is less time and space between them, as in the text daemon.
const AGAIN: Duration = Duration::from_millis(400);
const CLOSE: f64 = 24.0;

/// How long the bar waits, as there may be another tap, or as what is selected still moves, in milliseconds
const WAITS: u32 = 300;

/// How long the caret has to be held for the word there, in milliseconds, as in the compositor for everything else
const HOLDS: u32 = 500;

/// How wide scroll bars are that take space, if the theme doesn't say so
const USUAL_BAR: f64 = 16.0;

/// How often a page may need its bar and then not, for the same size, before it keeps it. What fits without one could be
/// too long with one.
const FLIPS: u32 = 4;

/// What someone wants who has done something with this
#[derive(Debug, Clone, PartialEq)]
pub enum Want {
    /// Something for `sight.js`, and through which port
    Tell(u64, Value),
    /// What a mouse would do
    Steps(Vec<Step>),
    /// One of the things in the menu Edit
    Edit(&'static str),
    /// There is another size for the page.
    Fit,
    /// Nothing can be selected there, so the menu that the page wanted is shown.
    Menu,
}

/// One of the objects here, by the name that they have in their ID
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Anchor,
    Head,
    Bar,
    Item(&'static str),
    Timer,
    /// The timer for a finger on the caret
    Hold,
    Across,
    Down,
}

/// What is in the bar
const ITEMS: [&str; 6] = ["cut", "copy", "paste", "select-all", "deselect", "more"];

/// What is only in the menu if the screen is too narrow for all of it: the first one first
const LESS: [&str; 3] = ["select-all", "deselect", "paste"];

fn label(name: &str) -> &'static str {
    match name {
        "cut" => tr!("Cut"),
        "copy" => tr!("Copy"),
        "paste" => tr!("Paste"),
        "select-all" => tr!("Select All"),
        "deselect" => tr!("Deselect"),
        _ => tr!("More"),
    }
}

/// Which page an object of this is for, and what it is
pub fn part(id: &str) -> Option<(u64, Part)> {
    let (n, name) = id.strip_prefix("top-")?.split_once('-')?;
    let part = match name {
        "anchor" => Part::Anchor,
        "head" => Part::Head,
        "bar" => Part::Bar,
        "timer" => Part::Timer,
        "hold" => Part::Hold,
        "across" => Part::Across,
        "down" => Part::Down,
        _ => {
            let name = name.strip_prefix("bar-")?;
            Part::Item(ITEMS.into_iter().find(|item| *item == name)?)
        }
    };
    Some((n.parse().ok()?, part))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Does {
    /// It moves one end of what is selected, or the caret. This is how far it is from there.
    Moves(usize, (f64, f64)),
    /// It selects words, beginning with the one that it was on.
    Words,
    /// It was only put there.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Held {
    does: Does,
    start: (f64, f64),
    at: (f64, f64),
    has_moved: bool,
    /// There was a bar when it was put down, so a tap takes that away.
    had_bar: bool,
    /// It was put on the caret, so it can still be meant for the page below.
    is_on_caret: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Tap {
    at: (f64, f64),
    when: Instant,
    count: u8,
}

/// Why the bar may come in a moment
#[derive(Debug, Clone, Copy, PartialEq)]
enum Later {
    /// The page was tapped there, and the caret was there before, if there was one.
    Tap((f64, f64), Option<Mark>),
    /// What is selected has moved, such as because the page was scrolled.
    Again,
}

/// What one sees of a page, for the magnifying glass
pub struct Picture {
    pub image: String,
    /// In pixels of the screen
    pub size: (i32, i32),
    pub ratio: f64,
}

#[derive(Debug, Default)]
pub struct Over {
    /// The page that `sight.js` runs next to
    port: Option<u64>,
    /// How much larger the page is than usual
    times: f64,
    space: (f64, f64),
    /// Where the page is on the screen, which events of fingers say
    origin: (f64, f64),
    seat: String,
    /// The engine draws the bars.
    is_plain: bool,
    /// How wide bars are that take space
    takes: Option<f64>,
    is_left: bool,
    scroll: Option<Scroll>,
    /// Whether there are bars, across and down, and how often that was different for the same size
    bars: (bool, bool),
    flips: u32,
    /// Another document is on its way, and where that should be scrolled to
    is_coming: bool,
    goes: Option<Value>,
    told: [Option<[i64; 3]>; 2],
    marks: Option<Marks>,
    /// Fingers were used last, so there are grips.
    is_shown: bool,
    held: Option<Held>,
    tap: Option<Tap>,
    /// The number of the last question, whether there is no answer yet, and where the finger has gone since
    asked: u64,
    is_asking: bool,
    late: Option<(f64, f64)>,
    /// The one that was whether there is a text below a finger that is held
    unsure: Option<u64>,
    has_bar: bool,
    bar_size: Option<(f64, f64)>,
    /// So many of [`LESS`] don't fit into it.
    left_out: usize,
    /// The next menu is that of the bar, and not because a finger was held.
    wants_menu: bool,
    later: Option<Later>,
    /// What has to be said about the timer
    timer: Option<bool>,
    /// The same for that of a finger on the caret
    hold: Option<bool>,
    inside: Vec<Piece>,
    outside: Vec<Piece>,
}

fn place(props: &[Prop], names: [&str; 2]) -> Option<(f64, f64)> {
    number(props, names[0]).zip(number(props, names[1]))
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn answer(captures: bool) -> Vec<Prop> {
    let mut answer = vec![val("handled", "true")];
    answer.extend(captures.then(|| flag("capture")));
    answer
}

impl Over {
    /// The page isn't as large any more, or as enlarged, or another one is to be seen.
    pub fn fit(&mut self, space: (f64, f64), times: f64) {
        if self.space != space {
            self.flips = 0;
        }
        (self.space, self.times) = (space, times);
    }

    /// Only the page is enlarged differently.
    pub fn grow(&mut self, times: f64) {
        self.times = times;
    }

    fn times(&self) -> f64 {
        if self.times > 0.1 { self.times } else { 1.0 }
    }

    /// How the desktop looks now
    pub fn wear(&mut self, look: &Look) -> Vec<Want> {
        let before = self.taken();
        self.is_plain = look.is_plain;
        self.is_left = look.theme.has_left_bars();
        let width = look.theme.prop("scroll-bar").and_then(|v| v.parse().ok());
        // At the left, they would move the page, so they are on top of it there.
        let is_fixed = look.theme.has_bars() && !self.is_left;
        self.takes = is_fixed.then(|| width.unwrap_or(USUAL_BAR));
        (self.taken() != before)
            .then_some(Want::Fit)
            .into_iter()
            .collect()
    }

    /// How far the page is scrolled, if the bars for that are ours
    fn drawn(&self) -> Option<Scroll> {
        self.scroll.filter(|s| s.is_bare && !self.is_plain)
    }

    /// How much of the space for the page its bars take, across and down
    pub fn taken(&self) -> (f64, f64) {
        let width = self.takes.filter(|_| self.drawn().is_some());
        let by = |is: bool| if is { width.unwrap_or(0.0) } else { 0.0 };
        (by(self.bars.1), by(self.bars.0))
    }

    /// The page is gone, with its engine.
    pub fn leave(&mut self) {
        let (inside, outside) = (
            std::mem::take(&mut self.inside),
            std::mem::take(&mut self.outside),
        );
        *self = Self {
            times: self.times,
            space: self.space,
            is_plain: self.is_plain,
            takes: self.takes,
            is_left: self.is_left,
            goes: self.goes.take(),
            timer: self.later.is_some().then_some(false),
            inside,
            outside,
            ..Self::default()
        };
    }

    /// Whether grips and so on are possible
    pub fn is_there(&self) -> bool {
        self.port.is_some()
    }

    fn tell(&self, message: Value) -> Option<Want> {
        Some(Want::Tell(self.port?, message))
    }

    fn ask(&mut self, mut message: Value) -> Option<Want> {
        self.asked += 1;
        self.is_asking = true;
        message["n"] = self.asked.into();
        self.tell(message)
    }

    /// From a place in the view to one in the page
    fn of_page(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (x / self.times(), y / self.times())
    }

    fn of_view(&self, mark: Mark) -> Mark {
        let times = self.times();
        Mark {
            x: mark.x * times,
            y: mark.y * times,
            height: mark.height * times,
            ..mark
        }
    }

    /// The line at an end, on the screen
    fn on_screen(&self, mark: Mark) -> Rect {
        let mark = self.of_view(mark);
        Rect {
            x: self.origin.0 + mark.x,
            y: self.origin.1 + mark.y,
            width: 0.0,
            height: mark.height,
        }
    }

    /// The page, on the screen
    fn seen(&self) -> Rect {
        Rect {
            x: self.origin.0,
            y: self.origin.1,
            width: self.space.0,
            height: self.space.1,
        }
    }

    /// The app has given it another document.
    pub fn begin_page(&mut self) {
        (self.is_coming, self.goes) = (true, None);
    }

    /// Scroll to a place in the view, or to an element of the page.
    pub fn scroll_to(&mut self, to: [Option<f64>; 2], element: &str) -> Option<Want> {
        let [x, y] = to.map(|to| to.map(|to| to / self.times()));
        let message = match element {
            "" => json!({ "kind": "go", "x": x, "y": y }),
            id => json!({ "kind": "go", "to": id }),
        };
        if self.is_coming || self.port.is_none() {
            self.goes = Some(message);
            return None;
        }
        self.tell(message)
    }

    /// The same as a view that scrolls says
    pub fn scrolled(&self) -> Option<Vec<Prop>> {
        let scroll = self.scroll.filter(|_| !self.is_coming)?;
        let times = self.times();
        let all = [
            ("scroll-x", scroll.at.0),
            ("scroll-y", scroll.at.1),
            ("width", scroll.view.0),
            ("height", scroll.view.1),
            ("content-width", scroll.content.0),
            ("content-height", scroll.content.1),
        ];
        Some(all.map(|(name, n)| px(name, n * times)).to_vec())
    }

    // -- what the page says ---------------------------------------------------------

    pub fn hear(&mut self, port: u64, what: Sight) -> Vec<Want> {
        let is_news = matches!(what, Sight::Opened | Sight::Scroll(_)) && self.port != Some(port);
        let mut wants = Vec::new();
        if is_news {
            // It is another page, or one that is there again.
            self.port = Some(port);
            self.end_touch();
            self.marks = None;
            self.is_asking = false;
            self.flips = 0;
            self.is_coming = false;
            let goes = self.goes.take();
            wants.extend(goes.and_then(|goes| self.tell(goes)));
        }
        if self.port != Some(port) {
            return wants;
        }
        match what {
            Sight::Opened => {}
            Sight::Closed => {
                let taken = self.taken();
                self.end_touch();
                self.port = None;
                self.marks = None;
                // If they take space, the next page most likely has them, too.
                if self.takes.is_none() {
                    self.scroll = None;
                }
                wants.extend((self.taken() != taken).then_some(Want::Fit));
            }
            Sight::Scroll(scroll) => {
                let taken = self.taken();
                self.scroll = Some(scroll);
                let mut bars = scroll.is_longer();
                if self.takes.is_some() && self.flips >= FLIPS {
                    bars = (bars.0 || self.bars.0, bars.1 || self.bars.1);
                }
                if bars != self.bars {
                    self.bars = bars;
                    self.flips += 1;
                }
                wants.extend((self.taken() != taken).then_some(Want::Fit));
            }
            Sight::Marks(n, marks) => {
                let is_own = n != 0;
                let has_moved = self.marks != marks;
                self.marks = marks;
                if self.unsure.take_if(|unsure| *unsure == n).is_some()
                    && !self.marks.is_some_and(|m| m.is_held)
                {
                    let held = self.held;
                    wants.extend(self.end());
                    wants.push(Want::Menu);
                    self.wants_menu = true;
                    self.is_asking = false;
                    // It does nothing else.
                    self.held = held.map(|held| Held {
                        does: Does::Nothing,
                        ..held
                    });
                    return wants;
                }
                if n == self.asked {
                    self.is_asking = false;
                    if let Some(at) = self.late.take().filter(|_| self.held.is_some()) {
                        wants.extend(self.go_to(at));
                    }
                }
                if has_moved && !is_own && self.held.is_none() && self.has_bar {
                    self.has_bar = false;
                    self.wait(Later::Again);
                }
            }
        }
        wants
    }

    fn wait(&mut self, why: Later) {
        self.later = Some(why);
        self.timer = Some(true);
    }

    // -- what fingers do ------------------------------------------------------------

    /// Something else than a finger is used, or nobody is there any more.
    pub fn end(&mut self) -> Vec<Want> {
        if !self.is_shown {
            return Vec::new();
        }
        self.end_touch();
        self.tell(json!({ "kind": "watch", "on": false }))
            .into_iter()
            .collect()
    }

    fn end_touch(&mut self) {
        self.is_shown = false;
        self.has_bar = false;
        self.held = None;
        self.late = None;
        self.unsure = None;
        self.wants_menu = false;
        if self.later.take().is_some() {
            self.timer = Some(false);
        }
    }

    fn begin(&mut self, props: &[Prop]) -> Option<Want> {
        if let (Some(at), Some(on)) = (
            place(props, ["x", "y"]),
            place(props, ["client-x", "client-y"]),
        ) {
            self.origin = (on.0 - at.0, on.1 - at.1);
        }
        get(props, "seat")
            .unwrap_or_default()
            .clone_into(&mut self.seat);
        let was_shown = std::mem::replace(&mut self.is_shown, true);
        let watch = json!({ "kind": "watch", "on": true });
        (!was_shown).then(|| self.tell(watch)).flatten()
    }

    /// Have what the finger has go to a place in the view.
    fn go_to(&mut self, at: (f64, f64)) -> Option<Want> {
        if self.is_asking {
            self.late = Some(at);
            return None;
        }
        self.late = None;
        let (x, y) = self.of_page(at);
        self.ask(json!({ "kind": "move", "x": x, "y": y }))
    }

    /// Select so much at a place, and go on with words from there: 1 is a word, 2 a sentence, 3 a paragraph, 4 all.
    fn select(&mut self, at: (f64, f64), size: u8) -> Option<Want> {
        let (x, y) = self.of_page(at);
        self.has_bar = false;
        self.held = Some(Held {
            does: Does::Words,
            start: at,
            at,
            has_moved: false,
            had_bar: false,
            is_on_caret: false,
        });
        self.ask(json!({ "kind": "unit", "x": x, "y": y, "size": size }))
    }

    fn follow_held(&mut self, kind: &str, props: &[Prop], at: (f64, f64)) -> Option<Vec<Want>> {
        let mut held = self.held?;
        let mut wants = Vec::new();
        let is_right = number(props, "button") == Some(2.0);
        match kind {
            "pointermove" => {
                held.at = at;
                let least = match held.does {
                    Does::Moves(..) if !held.is_on_caret => STILL_ON_GRIP,
                    _ => STILL,
                };
                held.has_moved |= distance(held.start, at) > least;
                self.held = Some(held);
                if held.has_moved {
                    let to = match held.does {
                        Does::Moves(_, (x, y)) => Some((at.0 - x, at.1 - y)),
                        Does::Words => Some(at),
                        Does::Nothing => None,
                    };
                    wants.extend(to.and_then(|to| self.go_to(to)));
                }
            }
            "pointerup" | "pointercancel" if !is_right => {
                // The last place counts, even if there was no answer yet.
                if let Some(at) = self.late.take() {
                    self.is_asking = false;
                    wants.extend(self.go_to(at));
                }
                wants.extend(self.ask(json!({ "kind": "rest" })));
                self.held = None;
                if held.is_on_caret {
                    self.hold = Some(false);
                }
                if held.is_on_caret && !held.has_moved {
                    if kind == "pointerup" {
                        let caret = self.marks.map(|m| m.ends[1]).filter(|_| !held.had_bar);
                        wants.push(Want::Steps(press(&self.mouse_at(held.start))));
                        self.wait(Later::Tap(held.start, caret));
                    }
                    return Some(wants);
                }
                if held.does != Does::Nothing && (held.has_moved || !held.had_bar) {
                    self.has_bar = true;
                }
            }
            // The right button comes at once after a finger was held, and is released at once.
            "pointerdown" | "pointerup" => {}
            _ => return None,
        }
        Some(wants)
    }

    /// How many taps this is in a row
    fn count(&mut self, at: (f64, f64)) -> u8 {
        let now = Instant::now();
        let is_again = |t: &Tap| now - t.when < AGAIN && distance(t.at, at) < CLOSE;
        let count = self.tap.filter(is_again).map_or(1, |t| t.count.min(4) + 1);
        self.tap = Some(Tap {
            at,
            when: now,
            count,
        });
        count
    }

    /// What a mouse would say at a place in the view
    fn mouse_at(&self, at: (f64, f64)) -> [Prop; 3] {
        [
            px("x", at.0),
            px("y", at.1),
            val("seat", self.seat.as_str()),
        ]
    }

    /// What an event of a pointer on the page means. Without an answer, it is an ordinary one of a mouse. Whether a menu that
    /// had to wait is shown now is only for pages without any of this.
    pub fn follow(
        &mut self,
        fingers: &mut Fingers,
        kind: &str,
        props: &[Prop],
    ) -> (Vec<Want>, Option<(Vec<Prop>, bool)>) {
        let at = place(props, ["x", "y"]).unwrap_or_default();
        if self.is_there()
            && let Some(wants) = self.follow_held(kind, props, at)
        {
            return (wants, Some((answer(true), false)));
        }
        let was_down = fingers.start();
        let Some(outcome) = fingers.follow(kind, props) else {
            // A mouse that only passes isn't used yet.
            let is_used = kind == "pointerdown";
            return (if is_used { self.end() } else { Vec::new() }, None);
        };
        let steps = Want::Steps(outcome.steps);
        if !self.is_there() {
            return (
                vec![steps],
                Some((answer(outcome.captures), outcome.shows_menu)),
            );
        }
        let is_primary = number(props, "button").unwrap_or(0.0) == 0.0;
        let mut wants = Vec::new();
        match kind {
            "pointerdown" if is_primary => {
                wants.extend(self.begin(props));
                let count = self.count(at);
                // A page may count taps for something else, such as in a game.
                if count > 2 && self.marks.is_some_and(|m| m.has_some) {
                    fingers.forget();
                    self.later = None;
                    wants.extend(self.select(at, count - 1));
                    return (wants, Some((answer(true), false)));
                }
                wants.push(steps);
            }
            // It was tapped.
            "pointerup"
                if is_primary
                    && was_down.is_some()
                    && !matches!(&steps, Want::Steps(s) if s.is_empty()) =>
            {
                let at = was_down.unwrap_or(at);
                let is_first = self.tap.is_none_or(|t| t.count < 2);
                let on = self.of_page(at);
                if is_first && self.marks.is_some_and(|m| m.has(on)) {
                    self.has_bar = !self.has_bar;
                    return (wants, Some((answer(false), false)));
                }
                let caret = self.marks.filter(|m| !m.has_some).map(|m| m.ends[1]);
                // One that was there takes the bar away, and the next tap has it come.
                let caret = caret.filter(|_| !self.has_bar);
                self.has_bar = false;
                wants.push(steps);
                self.wait(Later::Tap(at, caret));
            }
            _ => wants.push(steps),
        }
        (wants, Some((answer(outcome.captures), outcome.shows_menu)))
    }

    /// The page wants a menu, which is what comes of a finger that is held. If it isn't about a link or so, a text there gets
    /// grips instead. Only the page knows whether there is one, see [`Want::Menu`].
    pub fn takes_menu(
        &mut self,
        fingers: &mut Fingers,
        request: &wire::Value,
    ) -> Option<Vec<Want>> {
        if std::mem::take(&mut self.wants_menu) || !self.is_there() {
            return None;
        }
        let (at, is_down) = fingers.held()?;
        let has = |name: &str| request.get(name).exists();
        let is_thing = ["link_navigation", "navigation", "media"]
            .into_iter()
            .any(has);
        if is_thing {
            return None;
        }
        fingers.forget();
        // That was no tap.
        self.tap = None;
        let mut wants: Vec<Want> = self.select(at, 1).into_iter().collect();
        self.unsure = Some(self.asked);
        if !is_down {
            self.held = None;
            self.has_bar = true;
            wants.extend(self.ask(json!({ "kind": "rest" })));
        }
        Some(wants)
    }

    /// Something has happened to one of our objects. Returns whether that is known.
    pub fn event(&mut self, part: Part, kind: &str, props: &[Prop]) -> (Vec<Want>, Vec<Prop>) {
        let none = || vec![val("handled", "false")];
        match (part, kind) {
            (Part::Anchor | Part::Head, _) => self.grip_event(part, kind, props),
            (Part::Bar, "resize") => {
                self.bar_size = place(props, ["width", "height"]).filter(|s| s.0 > 0.0);
                let is_too_wide =
                    (self.bar_size).is_some_and(|size| grips::is_too_wide(size.0, &self.seen()));
                if is_too_wide && self.left_out < LESS.len() {
                    self.left_out += 1;
                    self.bar_size = None;
                }
                (Vec::new(), answer(false))
            }
            (Part::Item(name), "click") => {
                let is_own = get(props, "seat").is_none_or(|s| s == self.seat);
                match is_own && !has(props, "tap") {
                    true => (self.choose(name), answer(false)),
                    false => (Vec::new(), none()),
                }
            }
            (Part::Hold, "fire") => {
                let held = self.held.filter(|h| h.is_on_caret && !h.has_moved);
                self.tap = None;
                let want = held.and_then(|held| self.select(held.start, 1));
                (want.into_iter().collect(), answer(false))
            }
            (Part::Timer, "fire") => {
                self.fire();
                (Vec::new(), answer(false))
            }
            (Part::Across | Part::Down, "scroll") => {
                let to = number(props, "position").map(|p| p / self.times());
                let axis = if part == Part::Down { "y" } else { "x" };
                let want = to.and_then(|to| self.tell(json!({ "kind": "go", axis: to })));
                (want.into_iter().collect(), answer(false))
            }
            _ => (Vec::new(), none()),
        }
    }

    fn grip_event(&mut self, part: Part, kind: &str, props: &[Prop]) -> (Vec<Want>, Vec<Prop>) {
        let refused = (Vec::new(), vec![val("handled", "false")]);
        let on = place(props, ["client-x", "client-y"]);
        let (Some(marks), Some(on)) = (self.marks, on) else {
            return refused;
        };
        if get(props, "seat").is_some_and(|seat| seat != self.seat) {
            return refused;
        }
        let at = (on.0 - self.origin.0, on.1 - self.origin.1);
        if let Some(wants) = self.follow_held(kind, props, at) {
            return (wants, answer(true));
        }
        if kind != "pointerdown" || number(props, "button").unwrap_or(0.0) != 0.0 {
            return refused;
        }
        let end = usize::from(part == Part::Head);
        // The window may have moved since.
        let piece = self
            .inside
            .iter()
            .find(|p| crate::over::part(&p.id).map(|p| p.1) == Some(part));
        let corner = piece.and_then(|p| place(&p.props, ["left", "top"]));
        if let Some((corner, inner)) = corner.zip(place(props, ["x", "y"])) {
            self.origin = (on.0 - inner.0 - corner.0, on.1 - inner.1 - corner.1);
        }
        let at = (on.0 - self.origin.0, on.1 - self.origin.1);
        if self.later.take().is_some() {
            self.timer = Some(false);
        }
        // It is where someone has just tapped, and goes on tapping.
        let count = self.count(at);
        if count > 1 {
            return (
                self.select(at, count - 1).into_iter().collect(),
                answer(true),
            );
        }
        if marks.has_some {
            self.tap = None;
        }
        let mark = self.of_view(marks.ends[end]);
        self.held = Some(Held {
            does: Does::Moves(end, (at.0 - mark.x, at.1 - mark.y - mark.height / 2.0)),
            start: at,
            at,
            has_moved: false,
            had_bar: std::mem::take(&mut self.has_bar),
            is_on_caret: !marks.has_some,
        });
        self.hold = (!marks.has_some).then_some(true);
        let name = match (marks.has_some, part) {
            (false, _) => "caret",
            (_, Part::Anchor) => "anchor",
            _ => "head",
        };
        let want = self.ask(json!({ "kind": "take", "end": name }));
        (want.into_iter().collect(), answer(true))
    }

    /// Something in the bar was chosen.
    fn choose(&mut self, name: &'static str) -> Vec<Want> {
        self.has_bar = name == "select-all";
        if name == "deselect" {
            return self.deselect().into_iter().collect();
        }
        if name != "more" {
            return vec![Want::Edit(name)];
        }
        // The menu is about what is selected now, so the page has to be asked for it there.
        let Some(marks) = self.marks else {
            return Vec::new();
        };
        let [first, last] = marks.in_order().map(|mark| self.of_view(mark));
        let (mark, by) = match first.is_seen || !last.is_seen {
            true => (first, if first.is_rtl { -2.0 } else { 2.0 }),
            false => (last, if last.is_rtl { 2.0 } else { -2.0 }),
        };
        let by = if marks.has_some { by } else { 0.0 };
        self.wants_menu = true;
        let at = (mark.x + by, mark.y + mark.height / 2.0);
        vec![Want::Steps(right(&self.mouse_at(at)))]
    }

    /// Whether something is selected, as far as that is known: only while there are grips
    pub fn has_some(&self) -> bool {
        self.is_shown && self.marks.is_some_and(|m| m.has_some)
    }

    /// Nothing is selected any more, and the caret is where that was moved to.
    pub fn deselect(&mut self) -> Option<Want> {
        self.has_bar = false;
        self.ask(json!({ "kind": "deselect" }))
    }

    fn fire(&mut self) {
        let Some(later) = self.later.take() else {
            return;
        };
        let Some(marks) = self.marks.filter(|_| self.held.is_none() && self.is_shown) else {
            return;
        };
        self.has_bar = match later {
            Later::Again => marks.has_some,
            Later::Tap(..) if marks.has_some => true,
            // It was on the caret.
            Later::Tap(at, before) => {
                let caret = self.of_view(marks.ends[1]);
                let line = (caret.x, at.1.clamp(caret.y, caret.y + caret.height));
                marks.can_edit && before == Some(marks.ends[1]) && distance(line, at) < CLOSE
            }
        };
    }

    // -- what one sees --------------------------------------------------------------

    fn bars(&self, n: u64) -> Vec<Piece> {
        let (across, down) = match self.drawn().is_some() {
            true => self.bars,
            false => (false, false),
        };
        let bar = |name: &str, direction: &'static str| {
            let mut props = vec![val("direction", direction), flag("covered")];
            props.extend((across && down).then(|| flag("corner")));
            props.extend(self.is_left.then(|| val("style", "modern")));
            let bar = Piece::new("scrollbar", format!("top-{n}-{name}"), props, Vec::new());
            // The pointer there isn't that of the page.
            let around = [
                val("class", "absolute inset-0 pointer-events-none"),
                val("cursor", "default"),
            ];
            Piece::new(
                "view",
                format!("top-{n}-{name}-place"),
                around.into(),
                vec![bar],
            )
        };
        let down = down.then(|| bar("down", "vertical"));
        let across = across.then(|| bar("across", "horizontal"));
        down.into_iter().chain(across).collect()
    }

    fn grips(&self, n: u64) -> Vec<Piece> {
        let Some(marks) = self.marks.filter(|_| self.is_shown && self.is_there()) else {
            return Vec::new();
        };
        let ends = marks.ends.map(|mark| self.of_view(mark));
        let holds =
            |end| matches!(self.held, Some(Held { does: Does::Moves(e, _), .. }) if e == end);
        let grip = |end: usize, is_start| {
            let mark = ends[end];
            let name = ["anchor", "head"][end];
            let at = At::Line(mark.x, mark.y, mark.height);
            // What a finger has must not go.
            (mark.is_seen || holds(end))
                .then(|| grips::grip(format!("top-{n}-{name}"), at, is_start, Writing::Horizontal))
        };
        if !marks.has_some {
            return match marks.can_edit {
                true => grip(1, None).into_iter().collect(),
                false => Vec::new(),
            };
        }
        [0, 1]
            .into_iter()
            .filter_map(|end| grip(end, Some((end == 0) != marks.is_back)))
            .collect()
    }

    fn bar(&self, n: u64) -> Option<Piece> {
        let marks = self
            .marks
            .filter(|_| self.has_bar && self.is_shown && self.held.is_none())?;
        let can = |name: &str| match name {
            "cut" => marks.can_edit && marks.has_some && !marks.is_secret,
            "copy" => marks.has_some && !marks.is_secret,
            "paste" => marks.can_edit,
            "select-all" => !marks.is_all,
            "deselect" => marks.has_some,
            _ => true,
        };
        let left_out = &LESS[..self.left_out];
        let items = ITEMS
            .into_iter()
            .filter(|name| can(name) && !left_out.contains(name));
        let items = items.map(|name| Item {
            name,
            label: label(name),
            is_more: name == "more",
        });
        let seen = self.seen();
        let ends = marks.ends.iter().filter(|mark| mark.is_seen);
        let around = ends.map(|mark| self.on_screen(*mark));
        let around = around.reduce(|a, b| union(&a, &b));
        let [first, last] = marks.in_order().map(|mark| self.of_view(mark));
        // All of it was scrolled away, not only its ends.
        if around.is_none() && !(first.y < 0.0 && last.y > self.space.1) {
            return None;
        }
        let around = around.unwrap_or(Rect {
            height: 0.0,
            ..seen
        });
        let place = self.bar_size.map(|size| {
            let (x, y) = grips::bar_place(&around, &seen, size, marks.has_some);
            [px("left", x), px("top", y)]
        });
        let place = place.as_ref().map(|p| p.as_slice());
        Some(grips::bar(
            format!("top-{n}-bar"),
            items,
            place,
            Some("resize"),
        ))
    }

    fn loupe(&self, n: u64, picture: Option<&Picture>) -> Option<Piece> {
        let held = self
            .held
            .filter(|h| self.is_shown && h.does != Does::Nothing)?;
        let end = match held.does {
            Does::Moves(end, _) if held.has_moved => end,
            Does::Words => 1,
            _ => return None,
        };
        let (marks, picture) = self.marks.zip(picture)?;
        let id = format!("top-{n}-loupe");
        let caret = self.of_view(marks.ends[end]);
        let at = (caret.x, caret.y + caret.height / 2.0);
        // What is around the caret, as far as there is something
        let size = grips::loupe_size(Writing::Horizontal);
        let (width, height) = (size.0 * picture.ratio, size.1 * picture.ratio);
        let all = (f64::from(picture.size.0), f64::from(picture.size.1));
        if width > all.0 || height > all.1 {
            return None;
        }
        let from = (
            (at.0 * picture.ratio - width / 2.0).clamp(0.0, all.0 - width),
            (at.1 * picture.ratio - height / 2.0).clamp(0.0, all.1 - height),
        );
        let source = format!("{:.1} {:.1} {width:.1} {height:.1}", from.0, from.1);
        let page = vec![
            // Other than the text of a field, it has a background.
            val("class", "absolute left-0 top-0 rounded-xl"),
            px("width", size.0),
            px("height", size.1),
            val("background-image", picture.image.as_str()),
            val("background-image-source", source),
        ];
        let page = Piece::new("view", format!("{id}-page"), page, Vec::new());
        let finger = (self.origin.0 + held.at.0, self.origin.1 + held.at.1);
        let caret = self.on_screen(marks.ends[end]);
        Some(grips::loupe(id, Writing::Horizontal, &caret, finger, page))
    }

    /// The parts that are in the page, for when that is made again
    pub fn make(&mut self, n: u64, page: &mut Page) {
        self.inside = self.bars(n).into_iter().chain(self.grips(n)).collect();
        self.told = [None; 2];
        page.write(|em| self.inside.iter().try_for_each(|piece| piece.make(em)));
    }

    /// Have all be as it should be now. `n` is the number of the page, which is called `page-<n>`.
    pub fn draw(&mut self, n: u64, picture: Option<&Picture>, page: &mut Page) {
        let timers = [
            (self.timer.take(), "timer", WAITS),
            (self.hold.take(), "hold", HOLDS),
        ];
        for (is_there, name, delay) in timers {
            let id = format!("top-{n}-{name}");
            match is_there {
                Some(true) => page.put("timer", &id, &[val("delay", delay.to_string())]),
                Some(false) => page.remove("timer", &id),
                None => {}
            }
        }
        let inside: Vec<Piece> = self.bars(n).into_iter().chain(self.grips(n)).collect();
        if inside != self.inside {
            let old = std::mem::replace(&mut self.inside, inside);
            let none: [Prop; 0] = [];
            page.write(|em| {
                em.patch_with("view", &format!("page-{n}"), &none, |em| {
                    grips::replace(&old, &self.inside, em)
                })
            });
        }
        let outside: Vec<Piece> = [self.bar(n), self.loupe(n, picture)]
            .into_iter()
            .flatten()
            .collect();
        if outside != self.outside {
            let old = std::mem::replace(&mut self.outside, outside);
            page.write(|em| grips::replace(&old, &self.outside, em));
        }
        let bar = format!("top-{n}-bar");
        if !self.outside.iter().any(|piece| piece.id == bar) {
            self.bar_size = None;
            self.left_out = 0;
        }
        self.tell_bars(n, page);
    }

    /// What the scroll bars have to know, if that is something new. They are only made again for what is in their props.
    fn tell_bars(&mut self, n: u64, page: &mut Page) {
        let times = self.times();
        let Some(scroll) = self.drawn() else {
            self.told = [None; 2];
            return;
        };
        let bars = [
            (
                "across",
                self.bars.0,
                [scroll.at.0, scroll.content.0, scroll.view.0],
            ),
            (
                "down",
                self.bars.1,
                [scroll.at.1, scroll.content.1, scroll.view.1],
            ),
        ];
        for ((name, is_there, sides), told) in bars.into_iter().zip(&mut self.told) {
            let now = is_there.then(|| sides.map(|side| (side * times * 10.0).round() as i64));
            if *told == now {
                continue;
            }
            *told = now;
            let Some(sides) = now else {
                continue;
            };
            let [position, content, viewport] = sides.map(|side| (side as f64 / 10.0).to_string());
            let props = [
                val("position", position),
                val("content", content),
                val("viewport", viewport),
            ];
            page.message("scrolled", &format!("top-{n}-{name}"), &props);
        }
    }

    /// What is in the page is gone with it, and what is at the top level has to go, too.
    pub fn remove(&mut self, page: &mut Page) {
        for piece in std::mem::take(&mut self.outside) {
            page.remove(piece.kind, &piece.id);
        }
        self.inside.clear();
        self.told = [None; 2];
    }
}
