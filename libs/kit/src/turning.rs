//! Pages that are turned: bent like paper, moved to the side like a strip, or faded.
//!
//! What one sees at once is a [`Spread`], which is a page, or two next to each other as in a book that is open. While one is turned,
//! both the old and the new one are there, as they were when that began. So the text that the old one is from can be gone already,
//! such as that of the chapter before. The compositor does the moving. If a finger does it, we only say how far it is.
//!
//! [`Turner`] has all of it for a view with pages, also what fingers and wheels do there.

use std::time::{Duration, Instant};

use byo::Prop;

use crate::desk::Desk;
use crate::motion::{self, FIRM, Point, SOFT, Track};
use crate::out::val;
use crate::page::{Page, Part, Parts};
use crate::props::number;
use crate::scrolls::{Scroll, Wheel};
use crate::{slide, tr_later};

/// How long a page takes that nobody holds, in milliseconds
const CURL: u64 = 700;
const SLIDE: u64 = 600;
const FADE: u64 = 220;
/// How fast a page can be thrown, in pages per second
const FASTEST: f64 = 12.0;

/// After pages were moved up to their end with a wheel, it takes a moment until the next one comes.
const RESTS: Duration = Duration::from_millis(250);
/// How far a finger goes to the side for the next page
const SWIPE: f64 = 40.0;

/// How pages are turned, for settings and menus. See [`Look::named`].
pub const CHOICES: [(&str, &str); 4] = [
    // Translators: A page of a book bends like paper when it is turned
    ("curl", tr_later!("Page Curl")),
    // Translators: How pages of a book change: they move to the side
    ("slide", tr_later!("Slide")),
    ("fade", tr_later!("Fade")),
    ("none", tr_later!("None")),
];

/// How pages are turned
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Look {
    /// Like paper
    #[default]
    Curl,
    Slide,
    Fade,
    /// At once
    Still,
}

impl Look {
    pub fn named(name: &str) -> Self {
        match name {
            "slide" => Self::Slide,
            "fade" => Self::Fade,
            "none" => Self::Still,
            _ => Self::Curl,
        }
    }

    /// Whether a page goes along with a finger
    pub fn follows(self) -> bool {
        matches!(self, Self::Curl | Self::Slide)
    }
}

/// The pages that one sees at once, in the order in which they are read
pub type Spread = Vec<Part>;

/// How pages lie, which is the same for all of a text
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    /// There are two next to each other.
    pub is_double: bool,
    /// The first one is at the right.
    pub is_reversed: bool,
}

/// Which pages are next to each other, counted from 0
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Spreads {
    pub is_double: bool,
    /// The first of two is the cover or so, which has nothing next to it, as in a real book.
    pub is_first_alone: bool,
}

impl Spreads {
    /// How many places at the start are empty
    fn lead(self) -> usize {
        usize::from(self.is_double && self.is_first_alone)
    }

    fn size(self) -> usize {
        if self.is_double { 2 } else { 1 }
    }

    /// The first page that one sees together with another one
    pub fn start(self, page: usize) -> usize {
        let (size, lead) = (self.size(), self.lead());
        ((page + lead) / size * size).saturating_sub(lead)
    }

    /// The first page after those that one sees, if there are so many
    pub fn end(self, page: usize) -> usize {
        let (size, lead) = (self.size(), self.lead());
        ((page + lead) / size + 1) * size - lead
    }

    /// The first page after going so many spreads on from a page, or back
    pub fn step(self, page: usize, by: isize, count: usize) -> Option<usize> {
        let (size, lead) = (self.size(), self.lead());
        let to = ((page + lead) / size).checked_add_signed(by)?;
        let to = (to * size).saturating_sub(lead);
        (to < count).then_some(to)
    }

    /// Both places that one sees at once, or a single one. Only the one before the first page is `None`, and there can be none for the last number.
    pub fn places(self, page: usize) -> Vec<Option<usize>> {
        let first = (page + self.lead()) / self.size() * self.size();
        let places = first..first + self.size();
        places.map(|i| i.checked_sub(self.lead())).collect()
    }
}

struct Turn {
    old: Spread,
    new: Spread,
    /// It goes on, and not back.
    is_forward: bool,
    look: Look,
    binding: Binding,
    /// A finger has begun it, so it doesn't move by itself.
    was_held: bool,
    state: State,
    /// What the compositor has to do once the finger is gone
    last: Vec<Prop>,
    /// What it was told last
    told: Vec<Prop>,
}

enum State {
    /// Where the finger is, from 0 for the old one to 1
    Held(f64),
    /// It moves by itself, until then.
    Free { until: Instant, goes_on: bool },
}

/// Names of views, all of which begin with that of the text
struct Names<'a>(&'a str);

impl Names<'_> {
    fn of(&self, what: &str) -> String {
        format!("{}-{what}", self.0)
    }
}

impl Turn {
    /// Someone wants to see another one, and it turns by itself.
    fn new(
        (old, new): (Spread, Spread),
        is_forward: bool,
        look: Look,
        binding: Binding,
        now: Instant,
    ) -> Self {
        let time = match look {
            Look::Curl => CURL,
            Look::Slide => SLIDE,
            Look::Fade => FADE,
            Look::Still => 0,
        };
        Self {
            old,
            new,
            is_forward,
            look,
            binding,
            was_held: false,
            state: State::Free {
                until: now + Duration::from_millis(time),
                goes_on: true,
            },
            last: Vec::new(),
            told: Vec::new(),
        }
    }

    /// A finger begins to turn it.
    fn held(spreads: (Spread, Spread), is_forward: bool, look: Look, binding: Binding) -> Self {
        Self {
            was_held: true,
            state: State::Held(0.0),
            ..Self::new(spreads, is_forward, look, binding, Instant::now())
        }
    }

    fn is_held(&self) -> bool {
        matches!(self.state, State::Held(_))
    }

    /// The finger is here now.
    fn hold(&mut self, at: f64) {
        if self.is_held() {
            self.state = State::Held(at.clamp(0.0, 1.0));
        }
    }

    /// The finger is gone. The page goes on with the speed that it had, in pages per second, or back.
    fn release(&mut self, goes_on: bool, speed: f64, now: Instant) {
        if !self.is_held() {
            return;
        }
        let speed = speed.clamp(-FASTEST, FASTEST);
        let (name, to) = self.prop(if goes_on { 1.0 } else { 0.0 });
        let speed = speed * self.pace();
        let moves = format!("{name} {} velocity({speed:.3})", FIRM.name());
        self.last = vec![val(name, to), val("transition", moves)];
        self.state = State::Free {
            until: now + Duration::from_millis(slide::SETTLES),
            goes_on,
        };
    }

    /// When nothing moves any more
    fn due(&self) -> Option<Instant> {
        match self.state {
            State::Held(_) => None,
            State::Free { until, .. } => Some(until),
        }
    }

    /// What one sees once it is over
    fn into_goal(self) -> Spread {
        match self.state {
            State::Free { goes_on: false, .. } => self.old,
            _ => self.new,
        }
    }

    /// The side that pages go to, and the right one is what was there before
    fn goes_left(&self) -> bool {
        self.is_forward != self.binding.is_reversed
    }

    /// A single page is turned back from behind the spine, so it does the same as when it goes on, the other way around.
    fn goes_back(&self) -> bool {
        !self.is_forward && !self.binding.is_double
    }

    /// What changes while it is turned, and what that is at a part of the way
    fn prop(&self, at: f64) -> (&'static str, String) {
        match self.look {
            Look::Curl if self.goes_back() => ("curl", format!("{:.4}", 1.0 - at)),
            Look::Curl => ("curl", format!("{at:.4}")),
            Look::Slide => {
                let side = if self.goes_left() { -100.0 } else { 100.0 };
                ("translate-x", format!("{:.2}%", side * at))
            }
            _ => ("opacity", format!("{at:.4}")),
        }
    }

    /// How much that changes for one page
    fn pace(&self) -> f64 {
        match self.look {
            Look::Curl if self.goes_back() => -1.0,
            Look::Slide if self.goes_left() => -100.0,
            Look::Slide => 100.0,
            _ => 1.0,
        }
    }

    /// The view that it changes of
    fn moving(&self) -> &'static str {
        match self.look {
            Look::Curl => "leaf",
            Look::Slide => "strip",
            _ => "base",
        }
    }

    /// Both spreads, for the view that pages are in. It is the same as long as it is turned.
    fn draw(&self, id: &str, paper: &str) -> Vec<Part> {
        let names = Names(id);
        // Where it comes from and where it goes, if nobody holds it
        let props = |class: &str, enter: &str, moves: String| {
            let (name, to) = self.prop(if self.was_held { 0.0 } else { 1.0 });
            let mut props = vec![val("class", class), val(name, to)];
            if !self.was_held {
                props.extend([val("enter", enter), val("transition", moves)]);
            }
            props
        };
        match self.look {
            Look::Curl => self.curled(&names, paper, props),
            Look::Slide => {
                // One strip with both, of which one sees as much as one spread
                let moves = format!("translate-x {}", SOFT.name());
                let strip = props("absolute inset-0", "translate-x-[0%]", moves);
                let next = if self.goes_left() { "100%" } else { "-100%" };
                vec![Part::new("view", names.of("strip"), |id, page| {
                    page.put_with("view", id, &strip, |page| {
                        place(&names.of("base"), &self.old, self.binding).draw(page);
                        let next = [
                            val("class", "absolute top-0 w-full h-full"),
                            val("left", next),
                        ];
                        page.put_with("view", &names.of("next"), &next, |page| {
                            place(&names.of("over"), &self.new, self.binding).draw(page);
                        });
                    });
                })]
            }
            _ => {
                let fade = props(
                    "absolute inset-0",
                    "opacity-0",
                    "opacity 200ms ease-out".into(),
                );
                vec![
                    place(&names.of("under"), &self.old, self.binding),
                    Part::new("view", names.of("base"), |id, page| {
                        page.put_with("view", id, &fade, |page| {
                            halves(id, &self.new, self.binding, page)
                        });
                    }),
                ]
            }
        }
    }

    fn curled(
        &self,
        names: &Names,
        paper: &str,
        props: impl Fn(&str, &str, String) -> Vec<Prop>,
    ) -> Vec<Part> {
        let Binding {
            is_double,
            is_reversed,
        } = self.binding;
        // The page is lifted at the right, unless it is the left one of two, or the book begins at the right.
        let from_right = match is_double {
            true => self.goes_left(),
            false => !is_reversed,
        };
        let [first, second] = match from_right {
            true => ["left-1/2", "left-0"],
            false => ["left-0", "left-1/2"],
        };
        let blank = || {
            Part::new("view", names.of("blank"), |id, page| {
                page.view(id, &format!("absolute inset-0 {paper}"), |page| {
                    page.view(
                        &format!("{id}-shade"),
                        "absolute inset-0 bg-black/5",
                        |_| (),
                    );
                });
            })
        };
        let nothing = Vec::new();
        // What lies there, and the two sides of the page
        let (base, front, back) = match (is_double, self.is_forward) {
            (true, true) => (
                vec![self.old.first().cloned(), self.new.get(1).cloned()],
                self.old.get(1).cloned(),
                self.new.first().cloned(),
            ),
            (true, false) => (
                vec![self.new.first().cloned(), self.old.get(1).cloned()],
                self.old.first().cloned(),
                self.new.get(1).cloned(),
            ),
            (false, true) => (nothing, self.old.first().cloned(), None),
            (false, false) => (nothing, self.new.first().cloned(), None),
        };
        let base = match (is_double, self.is_forward) {
            (true, _) => base.into_iter().flatten().collect(),
            (false, true) => self.new.clone(),
            (false, false) => self.old.clone(),
        };
        let enter = if self.goes_back() {
            "curl-100"
        } else {
            "curl-0"
        };
        let mut leaf = props(
            "absolute top-0 h-full",
            enter,
            "curl 700ms ease-in-out".into(),
        );
        leaf.push(val("curl-from", if from_right { "right" } else { "left" }));
        // The spine of a single page is at its edge, so the other half of it is outside.
        let (left, width) = match (is_double, is_reversed) {
            (true, _) => ("0%", "100%"),
            (false, false) => ("-100%", "200%"),
            (false, true) => ("0%", "200%"),
        };
        leaf.extend([val("left", left), val("width", width)]);
        vec![
            place(&names.of("base"), &base, self.binding),
            Part::new("view", names.of("leaf"), |id, page| {
                page.put_with("view", id, &leaf, |page| {
                    let side = |what: &str, at: &str, sheet: Option<Part>, page: &mut Page| {
                        let class = format!("absolute top-0 {at} w-1/2 h-full overflow-clip");
                        page.view(&format!("{id}-{what}"), &class, |page| {
                            sheet.unwrap_or_else(blank).draw(page);
                        });
                    };
                    side("front", first, front, page);
                    side("back", second, back, page);
                });
            }),
        ]
    }

    /// Tell the compositor where it is, if a finger has to do with it. `is_new` if the views have just been made.
    fn show(&mut self, id: &str, is_new: bool, page: &mut Page) {
        if !self.was_held {
            return;
        }
        let new = match self.state {
            State::Held(at) => {
                let (name, at) = self.prop(at);
                vec![val(name, at)]
            }
            State::Free { .. } => self.last.clone(),
        };
        if is_new || self.told != new {
            page.patch("view", &format!("{id}-{}", self.moving()), &new);
            self.told = new;
        }
    }
}

/// Fingers that go to the side over pages
#[derive(Default)]
struct Swipe {
    far: Point,
    track: Track,
    /// How many spreads it goes on, once that is clear, and its page moves with it
    by: Option<isize>,
    /// It has done what it does.
    is_over: bool,
    /// It moves pages that are larger than the window.
    pans: bool,
}

/// What follows from what someone did
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Nothing,
    Draw,
    /// Go so many spreads on, or back. They are turned with the next [`Turner::draw`].
    Turn(isize),
    /// The same, but the page is on its way already, as fingers have turned it.
    Turned(isize),
}

/// What is known about the pages that one sees
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub binding: Binding,
    /// How wide a spread is on the screen
    pub width: f64,
    /// Whether there is a spread before this one, and after it, that fingers can begin to turn to
    pub can_go: (bool, bool),
}

impl Place {
    fn can(&self, by: isize) -> bool {
        if by > 0 { self.can_go.1 } else { self.can_go.0 }
    }

    /// Where pages go to for the next one, or the one before: -1 for the left
    fn side(&self, by: isize) -> f64 {
        if (by > 0) != self.binding.is_reversed {
            -1.0
        } else {
            1.0
        }
    }
}

/// A view with pages that are turned
#[derive(Default)]
pub struct Turner {
    pub look: Look,
    /// The pages that one saw last, also if their text is gone
    shown: Spread,
    /// They are to be turned for what there is now, if it goes on or back.
    turns: Option<bool>,
    turn: Option<Turn>,
    /// How many were turned, as each has views of its own
    turned: u32,
    wheel: Wheel,
    swiped: Option<Swipe>,
    /// When larger pages were moved last with a wheel, and whether they go on by themselves after fingers
    panned: Option<Instant>,
    coasts: bool,
    sheets: Parts,
}

impl Turner {
    /// What is drawn next comes after what one sees, or before it, so that is turned.
    pub fn turn_in(&mut self, is_forward: bool) {
        self.turns = Some(is_forward);
    }

    /// No page is turned any more, and they will be others.
    pub fn lay_down(&mut self) {
        self.shown.clear();
        self.turns = None;
        self.turn = None;
    }

    /// Something else is there next, which isn't turned to. What is on its way still gets there, without the fingers.
    pub fn leap(&mut self) {
        self.turns = None;
        self.swiped = None;
        if self.turn.as_ref().is_some_and(Turn::is_held) {
            self.turn = None;
        }
    }

    /// The view that it was in is gone.
    pub fn forget(&mut self) {
        self.sheets.clear();
        self.lay_down();
    }

    /// Whatever fingers do now isn't about turning pages.
    pub fn drop_swipe(&mut self) {
        self.swiped = None;
        self.coasts = false;
        self.turn.take_if(|t| t.is_held());
    }

    /// What was asked for with [`Self::turn_in`] has been done by fingers already, see [`Wish::Turned`].
    pub fn was_turned(&mut self) {
        self.turns = None;
    }

    /// Nothing moves any more.
    pub fn finish(&mut self) {
        self.turn = None;
    }

    /// When it has to be drawn again although nothing has happened
    pub fn due(&self) -> Option<Instant> {
        self.turn.as_ref()?.due()
    }

    /// Something of a wheel or fingers over the pages, as `!scroll` says it. Where there is more to see on the `desk`, that is moved first.
    pub fn scroll(
        &mut self,
        props: &[Prop],
        place: &Place,
        mut desk: Option<&mut Desk>,
        now: Instant,
    ) -> Wish {
        let mut pan = |by: (f64, f64)| desk.as_mut().is_some_and(|d| d.pan(by));
        let by = match Scroll::of(props) {
            Scroll::Turn(by) => {
                if pan((by.x, by.y)) {
                    self.panned = Some(now);
                    return Wish::Draw;
                }
                let rests = |last: Instant| now.saturating_duration_since(last) < RESTS;
                if self.panned.is_some_and(rests) {
                    self.panned = Some(now);
                    return Wish::Nothing;
                }
                return match self.wheel.turn(by, now) {
                    0 => Wish::Nothing,
                    by => Wish::Turn(by),
                };
            }
            Scroll::Move(by) => by,
            Scroll::End => return self.let_go(place, now),
            Scroll::Momentum => {
                let of = |name| number(props, name).unwrap_or(0.0);
                return match self.coasts && pan((of("delta-x"), of("delta-y"))) {
                    true => Wish::Draw,
                    false => Wish::Nothing,
                };
            }
        };
        let mut swipe = self.swiped.take().unwrap_or_default();
        swipe.far.x += by.x;
        swipe.far.y += by.y;
        swipe.track.add(now, swipe.far);
        let far = swipe.far;
        let is_sideways = far.x.abs() >= far.y.abs();
        // To the left is the next page, unless they go from right to left.
        let way = if (far.x < 0.0) != place.binding.is_reversed {
            1
        } else {
            -1
        };
        let mut wish = Wish::Nothing;
        // That is decided once for all that the fingers do.
        let is_new = swipe.by.is_none() && !swipe.is_over;
        let moved = if is_sideways {
            (by.x, 0.0)
        } else {
            (0.0, by.y)
        };
        if swipe.pans || (is_new && pan(moved)) {
            if swipe.pans {
                pan((by.x, by.y));
            }
            swipe.pans = true;
            wish = Wish::Draw;
        } else if let (Some(by), Some(turn)) = (swipe.by, &mut self.turn) {
            turn.hold(far.x * place.side(by) / place.width.max(1.0));
            wish = Wish::Draw;
        } else if swipe.is_over {
        } else if is_sideways && self.look.follows() && place.can(way) {
            if far.x.abs() >= motion::STARTS {
                // It begins to move from where the finger is now.
                swipe.far = Point::default();
                swipe.by = Some(way);
                self.turn = None;
                wish = Wish::Draw;
            }
        } else if far.x.abs().max(far.y.abs()) >= SWIPE {
            // One page for each swipe
            swipe.is_over = true;
            let on = if far.y < 0.0 { 1 } else { -1 };
            wish = Wish::Turn(if is_sideways { way } else { on });
        }
        self.swiped = Some(swipe);
        wish
    }

    /// The fingers are gone. The page goes on if they were far or fast enough.
    fn let_go(&mut self, place: &Place, now: Instant) -> Wish {
        let Some(swipe) = self.swiped.take() else {
            return Wish::Nothing;
        };
        self.coasts = swipe.pans;
        let (Some(by), Some(turn)) = (swipe.by, &mut self.turn) else {
            return Wish::Nothing;
        };
        let (wide, side) = (place.width.max(1.0), place.side(by));
        let (far, speed) = (swipe.far.x * side, swipe.track.speed(now).x * side);
        let lands = motion::lands(far, speed);
        let goes_on = lands > 0.0 && motion::is_far(lands, wide);
        turn.release(goes_on, speed / wide, now);
        if goes_on {
            Wish::Turned(by)
        } else {
            Wish::Draw
        }
    }

    /// The pages that one sees now, in the view `{id}-sheets`. They are turned if they are to be. `next` makes those that are so many spreads
    /// further, for fingers that begin to turn them.
    /// Returns whether there are others than before.
    pub fn draw(
        &mut self,
        id: &str,
        paper: &str,
        binding: Binding,
        current: Spread,
        next: impl FnOnce(isize) -> Option<Spread>,
        page: &mut Page,
    ) -> bool {
        let now = Instant::now();
        self.turn.take_if(|t| t.due().is_some_and(|due| due <= now));
        let swiped = self.swiped.as_ref().and_then(|s| s.by);
        if let Some(is_forward) = self.turns.take() {
            let old = std::mem::take(&mut self.shown);
            // Someone can be faster than the last one.
            let old = self.turn.take().map_or(old, Turn::into_goal);
            // Nothing can be there twice.
            let is_other = old.iter().all(|o| current.iter().all(|c| c.id() != o.id()));
            if self.look != Look::Still && old.len() == current.len() && is_other {
                let both = (old, current.clone());
                self.turned += 1;
                self.turn = Some(Turn::new(both, is_forward, self.look, binding, now));
            }
        } else if let (None, Some(by)) = (&self.turn, swiped)
            && let Some(next) = next(by)
        {
            let both = (current.clone(), next);
            self.turned += 1;
            self.turn = Some(Turn::held(both, by > 0, self.look, binding));
        }
        self.shown = current;
        let name = format!("{id}-t{}", self.turned);
        let all = match &self.turn {
            Some(turn) => turn.draw(&name, paper),
            None => vec![place(&format!("{id}-still"), &self.shown, binding)],
        };
        let before = page.commands.len();
        self.sheets.update(&format!("{id}-sheets"), all, page);
        let is_new = page.commands.len() != before;
        if let Some(turn) = &mut self.turn {
            turn.show(&name, is_new, page);
        }
        is_new
    }

    /// Whether a page is there now, by its ID. While one is turned, there are those from before and after that.
    pub fn holds(&self, id: &str) -> bool {
        let turned = self.turn.iter().flat_map(|t| t.old.iter().chain(&t.new));
        self.shown.iter().chain(turned).any(|part| part.id() == id)
    }
}

/// A spread that lies there
fn place(id: &str, spread: &[Part], binding: Binding) -> Part {
    Part::new("view", id, |id, page| {
        page.view(id, "absolute inset-0", |page| {
            halves(id, spread, binding, page)
        });
    })
}

fn halves(id: &str, spread: &[Part], binding: Binding, page: &mut Page) {
    for (i, sheet) in spread.iter().enumerate() {
        let class = match (binding.is_double, (i == 0) == binding.is_reversed) {
            (false, _) => "absolute inset-0 overflow-clip",
            (true, false) => "absolute top-0 left-0 w-1/2 h-full overflow-clip",
            (true, true) => "absolute top-0 left-1/2 w-1/2 h-full overflow-clip",
        };
        page.view(&format!("{id}-{i}"), class, |page| sheet.clone().draw(page));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Binding = Binding {
        is_double: false,
        is_reversed: false,
    };

    fn sheet(n: usize) -> Spread {
        vec![Part::new("view", format!("sheet{n}"), |id, page| {
            page.view(id, "", |_| ())
        })]
    }

    fn draw(turner: &mut Turner, n: usize) -> String {
        let mut page = Page::new(());
        let next = |by: isize| Some(sheet(n.checked_add_signed(by)?));
        turner.draw("x", "bg-white", ONE, sheet(n), next, &mut page);
        String::from_utf8(page.commands).unwrap()
    }

    #[test]
    fn a_finger_turns_a_page() {
        let mut turner = Turner::default();
        let place = Place {
            binding: ONE,
            width: 400.0,
            can_go: (false, true),
        };
        assert!(draw(&mut turner, 0).contains("sheet0"));
        let start = Instant::now();
        let scroll = |turner: &mut Turner, x: &'static str, phase: &'static str, ms: u64| {
            let props = [val("delta-x", x), val("phase", phase)];
            turner.scroll(&props, &place, None, start + Duration::from_millis(ms))
        };
        assert_eq!(scroll(&mut turner, "-20", "move", 0), Wish::Draw);
        let out = draw(&mut turner, 0);
        assert!(out.contains("sheet1") && out.contains("curl="), "{out}");
        assert_eq!(scroll(&mut turner, "-200", "move", 100), Wish::Draw);
        assert!(draw(&mut turner, 0).contains("curl=0.5000"));
        assert_eq!(scroll(&mut turner, "-100", "move", 200), Wish::Draw);
        assert_eq!(scroll(&mut turner, "0", "end", 210), Wish::Turned(1));
        assert!(turner.due().is_some());
        // There is nothing before the first one.
        turner.lay_down();
        assert_eq!(scroll(&mut turner, "20", "move", 900), Wish::Nothing);
        assert_eq!(scroll(&mut turner, "30", "move", 910), Wish::Turn(-1));
        assert_eq!(scroll(&mut turner, "30", "move", 920), Wish::Nothing);
    }

    #[test]
    fn the_first_page_is_alone() {
        let all = Spreads {
            is_double: true,
            is_first_alone: true,
        };
        assert_eq!(all.places(0), [None, Some(0)]);
        assert_eq!((all.start(0), all.end(0)), (0, 1));
        assert_eq!((all.step(0, -1, 6), all.step(0, 1, 6)), (None, Some(1)));
        for page in [3, 4] {
            assert_eq!(all.places(page), [Some(3), Some(4)]);
            assert_eq!((all.start(page), all.end(page)), (3, 5));
            assert_eq!(all.step(page, -1, 6), Some(1));
            assert_eq!(
                (all.step(page, 1, 6), all.step(page, 1, 5)),
                (Some(5), None)
            );
        }
        let pairs = Spreads {
            is_first_alone: false,
            ..all
        };
        assert_eq!(pairs.places(1), [Some(0), Some(1)]);
        assert_eq!((pairs.end(1), pairs.step(1, 1, 3)), (2, Some(2)));
        let single = Spreads {
            is_double: false,
            ..all
        };
        assert_eq!(single.places(3), [Some(3)]);
        assert_eq!((single.start(3), single.step(3, 1, 6)), (3, Some(4)));
    }

    #[test]
    fn names() {
        for (name, _) in CHOICES {
            let look = Look::named(name);
            assert_eq!(look.follows(), matches!(name, "curl" | "slide"));
        }
    }
}
