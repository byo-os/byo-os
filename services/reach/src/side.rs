//! Where devices are next to screens, and how the pointer gets from one to the other.

use std::collections::VecDeque;
use std::fmt;

use byo::screens::{Place, Screen, Screens};
use serde::{Deserialize, Serialize};

/// How far one has to push against an edge, and in which time
const PUSH: f64 = 40.0;
const WITHIN: u64 = 300;
/// Nothing happens this close to a corner, as there may be something else for that.
pub const CORNER: f64 = 32.0;
/// So far from the edge the pointer arrives
const INSIDE: f64 = 2.0;

/// The size of a device that hasn't said it yet
const USUAL: (f64, f64) = (1440.0, 900.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Top, Self::Bottom];

    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }

    pub fn of(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    /// Where one arrives on the other device
    pub fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
        }
    }

    pub fn is_upright(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    /// How long an edge on this side is
    pub fn length(self, (width, height): (f64, f64)) -> f64 {
        if self.is_upright() { height } else { width }
    }

    /// How far something moves out over this side
    fn outward(self, (x, y): (f64, f64)) -> f64 {
        match self {
            Self::Left => -x,
            Self::Right => x,
            Self::Top => -y,
            Self::Bottom => y,
        }
    }

    /// The point just inside of a screen at `along` from the start of this side
    pub fn inside(self, screen: &Place, along: f64) -> (f64, f64) {
        let along = along.clamp(
            INSIDE,
            (self.length((screen.width, screen.height)) - INSIDE).max(INSIDE),
        );
        match self {
            Self::Left => (screen.x + INSIDE, screen.y + along),
            Self::Right => (screen.right() - INSIDE, screen.y + along),
            Self::Top => (screen.x + along, screen.y + INSIDE),
            Self::Bottom => (screen.x + along, screen.bottom() - INSIDE),
        }
    }
}

/// Someone pushes against an edge. It has to be far enough within a moment, so nobody gets there by accident.
#[derive(Debug, Default)]
pub struct Push(VecDeque<(u64, f64)>);

impl Push {
    /// `by` is how far the pointer would have gone out. Returns whether that is enough.
    pub fn add(&mut self, by: f64, now: u64) -> bool {
        if by <= 0.0 || !by.is_finite() {
            // It has moved back in, or along.
            if by < 0.0 {
                self.0.clear();
            }
            return false;
        }
        self.0.push_back((now, by));
        while self
            .0
            .front()
            .is_some_and(|(then, _)| now.saturating_sub(*then) > WITHIN)
        {
            self.0.pop_front();
        }
        let is_enough = self.0.iter().map(|(_, by)| by).sum::<f64>() >= PUSH;
        if is_enough {
            self.0.clear();
        }
        is_enough
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// A device next to a screen, as in the list `arrangement` of the domain `devices`:
/// `<device> side=right of=dp-1 offset=120 size=1512x982`
#[derive(Debug, Clone, PartialEq)]
pub struct Neighbor {
    /// The ID of its `linked-device`
    pub device: String,
    pub side: Side,
    /// The key of the screen
    pub of: String,
    /// How much further down, or to the right, it begins than the screen
    pub offset: f64,
    /// That of its main screen, when it was connected last
    pub size: Option<(f64, f64)>,
}

/// Whether something can be the ID of a device
pub fn is_id(id: &str) -> bool {
    let is_good = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
    !id.is_empty() && id.len() <= 128 && id.bytes().all(is_good)
}

fn is_size(size: &(f64, f64)) -> bool {
    [size.0, size.1]
        .iter()
        .all(|s| (100.0..=20_000.0).contains(s))
}

impl Neighbor {
    pub fn parse(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        let device = words.next().filter(|d| is_id(d))?;
        let words: Vec<_> = words.filter_map(|w| w.split_once('=')).collect();
        let value = |name: &str| words.iter().find(|(key, _)| *key == name).map(|(_, v)| *v);
        let size = value("size").and_then(|s| s.split_once('x'));
        let size = size.and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
        let offset = value("offset").map_or(Some(0.0), |o| o.parse().ok())?;
        Some(Self {
            device: device.to_owned(),
            side: Side::of(value("side")?)?,
            of: value("of").filter(|o| is_id(o))?.to_owned(),
            offset: Some(offset).filter(|o: &f64| o.abs() <= 20_000.0)?,
            size: size.filter(is_size),
        })
    }

    /// Each device is only in one place.
    pub fn parse_all(text: &str) -> Vec<Self> {
        let mut all: Vec<Self> = Vec::new();
        for new in text.lines().filter_map(Self::parse).take(32) {
            if !all.iter().any(|n| n.device == new.device) {
                all.push(new);
            }
        }
        all
    }

    pub fn size(&self) -> (f64, f64) {
        self.size.unwrap_or(USUAL)
    }

    /// The part of the edge of the screen where the device is, without the corners. `None` if they only touch there.
    pub fn edge(&self, screen: &Place) -> Option<(f64, f64)> {
        let length = self.side.length((screen.width, screen.height));
        let from = self.offset.max(CORNER);
        let to = (self.offset + self.side.length(self.size())).min(length - CORNER);
        (to - from >= CORNER).then_some((from, to))
    }

    /// Move it so that it still shares enough of the edge to get there.
    pub fn settle(&mut self, screen: &Place) {
        const SHARED: f64 = 3.0 * CORNER;
        let length = self.side.length((screen.width, screen.height));
        let own = self.side.length(self.size());
        let (first, last) = (SHARED - own, length - SHARED);
        if first < last {
            self.offset = self.offset.clamp(first, last).round();
        }
    }
}

impl fmt::Display for Neighbor {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Self {
            device, of, offset, ..
        } = self;
        write!(
            f,
            "{device} side={} of={of} offset={offset}",
            self.side.name()
        )?;
        match self.size {
            Some((width, height)) => write!(f, " size={width}x{height}"),
            None => Ok(()),
        }
    }
}

/// The screens that one can get to: those that are next to each other, the main one first
pub fn reachable(all: &Screens) -> Vec<Place> {
    let is_real = |s: &&Screen| s.of.is_none() && s.place.width > 0.0 && s.place.height > 0.0;
    let main = all.main().filter(is_real);
    let is_phone = main.is_some_and(Screen::is_phone);
    let others = all.iter().filter(is_real);
    let others = others.filter(|s| Some(&s.id) != main.map(|m| &m.id));
    // A phone isn't next to anything.
    let others = others.filter(|s| !is_phone && !s.is_phone());
    main.into_iter().chain(others).map(Screen::whole).collect()
}

/// The pointer of someone else, who has come in over an edge and can go back there
#[derive(Debug)]
pub struct Track {
    screens: Vec<Place>,
    pub at: (f64, f64),
    side: Side,
    push: Push,
}

impl Track {
    /// `along` is where it comes in, from the start of the main screen, which is the first one.
    pub fn enter(screens: Vec<Place>, side: Side, along: f64) -> Option<Self> {
        let main = *screens.first()?;
        let start = if side.is_upright() { main.y } else { main.x };
        let along = if along.is_finite() { along } else { 0.0 };
        let along = along.clamp(0.0, side.length((main.width, main.height)));
        let mut at = side.inside(&main, along);
        // If there is another screen on that side, it comes in there.
        for _ in 0..screens.len() {
            let beyond = step(at, side, 2.0 * INSIDE);
            let Some(next) = screens.iter().find(|s| s.contains(beyond.0, beyond.1)) else {
                break;
            };
            let from = if side.is_upright() { next.y } else { next.x };
            at = side.inside(next, start + along - from);
        }
        Some(Self {
            screens,
            at,
            side,
            push: Push::default(),
        })
    }

    pub fn set_screens(&mut self, screens: Vec<Place>) {
        self.screens = screens;
        self.at = self.closest(self.at);
    }

    /// The closest point on any of the screens
    fn closest(&self, (x, y): (f64, f64)) -> (f64, f64) {
        if self.screens.iter().any(|s| s.contains(x, y)) {
            return (x, y);
        }
        let far = |s: &&Place| s.distance(x, y);
        let found = self.screens.iter().min_by(|a, b| far(a).total_cmp(&far(b)));
        found.map_or(self.at, |s| {
            let inside =
                |at: f64, start: f64, size: f64| at.clamp(start, start + (size - 1.0).max(0.0));
            (inside(x, s.x, s.width), inside(y, s.y, s.height))
        })
    }

    /// Move it. If someone pushes it out where it has come from, this returns where that was, from the start of the main
    /// screen. Not while a button is held, as that would drop what is dragged.
    pub fn go(&mut self, x: f64, y: f64, holds_button: bool, now: u64) -> Option<f64> {
        let wish = (self.at.0 + x, self.at.1 + y);
        self.at = self.closest(wish);
        let out = self.side.outward((wish.0 - self.at.0, wish.1 - self.at.1));
        if out <= 0.0 && self.side.outward((x, y)) < 0.0 || holds_button {
            self.push.clear();
        }
        let main = self.screens.first()?;
        let screen = self
            .screens
            .iter()
            .find(|s| s.contains(self.at.0, self.at.1))?;
        let (along, length) = match self.side.is_upright() {
            true => (self.at.1 - screen.y, screen.height),
            false => (self.at.0 - screen.x, screen.width),
        };
        let is_corner = along < CORNER || along > length - CORNER;
        if out <= 0.0 || holds_button || is_corner || !self.push.add(out, now) {
            return None;
        }
        Some(match self.side.is_upright() {
            true => self.at.1 - main.y,
            false => self.at.0 - main.x,
        })
    }
}

/// A bit further out
fn step((x, y): (f64, f64), side: Side, by: f64) -> (f64, f64) {
    match side {
        Side::Left => (x - by, y),
        Side::Right => (x + by, y),
        Side::Top => (x, y - by),
        Side::Bottom => (x, y + by),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;

    const SCREEN: Place = Place {
        x: 0.0,
        y: 0.0,
        width: 1512.0,
        height: 982.0,
    };

    #[test]
    fn neighbors_are_lines() {
        let line = "d1b2 side=right of=dp-1 offset=120 size=1512x982";
        let neighbor = Neighbor::parse(line).unwrap();
        assert_eq!(neighbor.to_string(), line);
        assert_eq!(neighbor.edge(&SCREEN), Some((120.0, 950.0)));
        let short = Neighbor::parse("d1 side=top of=dp-1").unwrap();
        assert_eq!(short.edge(&SCREEN), Some((32.0, 1440.0)));
        for bad in [
            "",
            "d1",
            "d1 side=middle of=a",
            "d1 side=left",
            "d1 side=left of=a offset=inf",
            "d1 side=left of=a offset=x",
            "d:1 side=left of=a",
        ] {
            assert_eq!(Neighbor::parse(bad), None, "{bad}");
        }
        let all = Neighbor::parse_all("a side=left of=s\nb x\na side=right of=s");
        assert_eq!(all.len(), 1);
    }

    #[test]
    fn neighbors_stay_in_reach() {
        let mut far = Neighbor::parse("d side=left of=s offset=5000 size=1000x800").unwrap();
        assert_eq!(far.edge(&SCREEN), None);
        far.settle(&SCREEN);
        assert_eq!(far.offset, 982.0 - 96.0);
        assert!(far.edge(&SCREEN).is_some());
        far.offset = -5000.0;
        far.settle(&SCREEN);
        assert!(far.edge(&SCREEN).is_some());
    }

    #[test]
    fn pushing_has_to_be_meant() {
        let mut push = Push::default();
        // Slowly along the edge
        assert!(!(0..100).any(|i| push.add(3.0, i * 100)));
        let mut push = Push::default();
        assert!(!push.add(30.0, 0) && push.add(15.0, 200));
        // It begins anew.
        assert!(!push.add(30.0, 210));
        assert!(!push.add(-1.0, 220) && !push.add(30.0, 230));
        assert!(!push.add(f64::NAN, 230) && push.add(f64::MAX, 230));
    }

    #[test]
    fn in_and_out() {
        let mut track = Track::enter(vec![SCREEN], Side::Left, 400.0).unwrap();
        assert_eq!(track.at, (2.0, 400.0));
        assert_eq!(track.go(100.0, 20.0, false, 0), None);
        assert_eq!(track.at, (102.0, 420.0));
        // To the edge, and no further
        assert_eq!(track.go(-110.0, 0.0, false, 10), None);
        assert_eq!(track.at, (0.0, 420.0));
        // It can't be dragged out.
        assert_eq!(track.go(-500.0, 0.0, true, 20), None);
        assert_eq!(track.go(-25.0, 0.0, false, 30), None);
        assert_eq!(track.go(-25.0, 0.0, false, 40), Some(420.0));
        // Not in a corner, and not on another side
        track.go(0.0, 5000.0, false, 50);
        assert_eq!(track.at.1, 981.0);
        assert_eq!(track.go(-500.0, 0.0, false, 60), None);
        track.go(5000.0, -400.0, false, 70);
        assert_eq!(track.go(5000.0, 0.0, false, 80), None);
        assert_eq!(track.at.0, 1511.0);
    }

    #[test]
    fn several_screens() {
        // One at the left of the main one, a bit higher
        let left = Place::new(-1000.0, -200.0, 1000.0, 800.0);
        let track = Track::enter(vec![SCREEN, left], Side::Left, 300.0).unwrap();
        assert_eq!(track.at, (-998.0, 300.0));
        // Where that ends, the main one is at the edge.
        let mut track = Track::enter(vec![SCREEN, left], Side::Left, 900.0).unwrap();
        assert_eq!(track.at, (2.0, 900.0));
        track.go(0.0, -500.0, false, 0);
        assert_eq!(track.go(-500.0, 0.0, false, 10), None);
        assert_eq!(track.at, (-498.0, 400.0));
        assert_eq!(track.go(-600.0, 0.0, false, 20), Some(400.0));
        track.set_screens(vec![SCREEN]);
        assert_eq!(track.at, (0.0, 400.0));
        assert!(Track::enter(Vec::new(), Side::Left, 0.0).is_none());
        let odd = Track::enter(vec![SCREEN], Side::Top, f64::NAN).unwrap();
        assert_eq!(odd.at, (2.0, 2.0));
    }

    #[test]
    fn phones_are_not_next_to_anything() {
        let mut screens = Screens::default();
        let all = "+screen c:p x=0 y=0 width=390 height=844 device=phone
            +screen c:v x=-500 y=0 width=500 height=500 of=x
            +screen c:m x=500 y=0 width=1000 height=800 main";
        for command in parse(all).unwrap() {
            screens.apply(&command);
        }
        assert_eq!(reachable(&screens), [Place::new(500.0, 0.0, 1000.0, 800.0)]);
        for command in parse("@screen c:p main @screen c:m ~main").unwrap() {
            screens.apply(&command);
        }
        assert_eq!(reachable(&screens), [Place::new(0.0, 0.0, 390.0, 844.0)]);
    }
}
