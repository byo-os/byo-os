//! Screens: which ones there are, and where they are next to each other.
//!
//! The compositor makes a `screen` object for each. All of them show a part of one plane, whose
//! coordinates are those of events, of `?measure` and of what is at the top level. The main screen
//! begins at 0, so others can be at negative ones. See `SCREENS.md` of the compositor.

use crate::protocol::{Command, Prop};

/// A rectangle, in logical pixels
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// What is closer than this touches.
const CLOSE: f64 = 1.0;

/// Screens next to each other share at least so much of their edges, or the pointer can't get from
/// one to the other.
const SHARED: f64 = 40.0;

impl Place {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        (self.x..self.right()).contains(&x) && (self.y..self.bottom()).contains(&y)
    }

    /// How far a point is from it, squared
    pub fn distance(&self, x: f64, y: f64) -> f64 {
        let away = |at: f64, from: f64, to: f64| (from - at).max(at - to).max(0.0);
        let (x, y) = (
            away(x, self.x, self.right()),
            away(y, self.y, self.bottom()),
        );
        x * x + y * y
    }

    /// How wide and how high what both have in common is, or how far they are from each other if
    /// that is negative
    fn common(&self, other: &Self) -> (f64, f64) {
        (
            self.right().min(other.right()) - self.x.max(other.x),
            self.bottom().min(other.bottom()) - self.y.max(other.y),
        )
    }

    /// How much of the plane both have in common
    pub fn shared_area(&self, other: &Self) -> f64 {
        let (width, height) = self.common(other);
        width.max(0.0) * height.max(0.0)
    }

    fn overlaps(&self, other: &Self) -> bool {
        let (width, height) = self.common(other);
        width > CLOSE && height > CLOSE
    }

    fn touches(&self, other: &Self) -> bool {
        let (width, height) = self.common(other);
        (width.abs() <= CLOSE && height > CLOSE) || (height.abs() <= CLOSE && width > CLOSE)
    }

    /// The closest place to this one that is next to `other`, on each of its sides
    fn beside(&self, other: &Self) -> [Self; 4] {
        // Something that is smaller than that shares all of its edge.
        let along = |at: f64, size: f64, from: f64, length: f64| {
            let shared = SHARED.min(size).min(length);
            at.clamp(from - size + shared, from + length - shared)
        };
        let x = along(self.x, self.width, other.x, other.width);
        let y = along(self.y, self.height, other.y, other.height);
        let at = |x, y| Self { x, y, ..*self };
        [
            at(other.right(), y),
            at(other.x - self.width, y),
            at(x, other.bottom()),
            at(x, other.y - self.height),
        ]
    }
}

/// Move screens as little as possible, so that there are no gaps between them and none is on top of
/// another. The first one, which is the main one, stays, and those closer to it come first.
pub fn settle(places: &mut [Place]) {
    let Some(main) = places.first().copied() else {
        return;
    };
    let middle = |p: &Place| (p.x + p.width / 2.0, p.y + p.height / 2.0);
    let mut order: Vec<usize> = (1..places.len()).collect();
    let far = |i: &usize| {
        let (x, y) = middle(&places[*i]);
        main.distance(x, y)
    };
    order.sort_by(|a, b| far(a).total_cmp(&far(b)));
    let mut placed = vec![main];
    for i in order {
        let wish = places[i];
        let is_free = |p: &Place| !placed.iter().any(|other| p.overlaps(other));
        let is_good = is_free(&wish) && placed.iter().any(|other| wish.touches(other));
        if !is_good {
            let far = |p: &Place| (p.x - wish.x).powi(2) + (p.y - wish.y).powi(2);
            let near = placed.iter().flat_map(|other| wish.beside(other));
            // To the right of all others, there is always space.
            let new = near
                .filter(is_free)
                .min_by(|a, b| far(a).total_cmp(&far(b)));
            if let Some(new) = new {
                places[i] = new;
            }
        }
        placed.push(places[i]);
    }
}

/// What a `screen` object says
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Screen {
    /// The qualified ID, for the prop `screen`
    pub id: String,
    /// What people call it
    pub name: String,
    pub place: Place,
    /// Pixels of the screen for a logical one
    pub scale: f64,
    /// The same if everything had its normal size
    pub base: f64,
    /// How many pixels it has in each direction
    pub pixels: (f64, f64),
    pub is_main: bool,
    /// Nobody sees it here: the `virtual-screen` that it is for
    pub of: Option<String>,
    /// It is a window, which people can close
    pub is_window: bool,
}

impl Screen {
    /// The ID without the name of the compositor. Settings know it by this.
    pub fn key(&self) -> &str {
        self.id
            .split_once(':')
            .map_or(self.id.as_str(), |(_, id)| id)
    }

    fn set(&mut self, props: &[Prop]) {
        for prop in props {
            let (key, value) = match prop {
                Prop::Value { key, value } => (key.as_ref(), Some(value.as_ref())),
                Prop::Boolean { key } => (key.as_ref(), Some("")),
                Prop::Remove { key } => (key.as_ref(), None),
            };
            let number = || {
                value
                    .and_then(|v| v.parse::<f64>().ok())
                    .filter(|v| v.is_finite())
            };
            let is_set = value.is_some_and(|v| v != "false");
            match key {
                "name" => self.name = value.unwrap_or_default().to_owned(),
                "x" => self.place.x = number().unwrap_or(0.0),
                "y" => self.place.y = number().unwrap_or(0.0),
                "width" => self.place.width = number().unwrap_or(0.0),
                "height" => self.place.height = number().unwrap_or(0.0),
                "scale" => self.scale = number().unwrap_or(1.0),
                "pixel-ratio" => self.base = number().unwrap_or(1.0),
                "pixels" => {
                    let sides = value.and_then(|v| v.split_once(' '));
                    let sides = sides.and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                    self.pixels = sides.unwrap_or_default();
                }
                "main" => self.is_main = is_set,
                "window" => self.is_window = is_set,
                "of" => self.of = value.map(str::to_owned),
                _ => {}
            }
        }
    }
}

/// What people have decided about a screen, as it is in the setting `screens` of the domain
/// `display`: `dp-1 x=0 y=0 scale=1.5 main`
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Wanted {
    /// The [`key`](Screen::key) of the screen
    pub name: String,
    /// In the plane at that time. Only where they are to each other matters.
    pub at: Option<(f64, f64)>,
    /// Instead of the one for all
    pub scale: Option<f64>,
    pub is_main: bool,
}

impl Wanted {
    pub fn parse(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        let name = words.next()?;
        let is_good = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) || !name.chars().all(is_good) {
            return None;
        }
        let words: Vec<&str> = words.collect();
        let number = |name: &str| {
            let mut found = words.iter().filter_map(|w| w.split_once('='));
            let number: f64 = found.find(|(key, _)| *key == name)?.1.parse().ok()?;
            number.is_finite().then_some(number)
        };
        Some(Self {
            name: name.to_owned(),
            at: number("x").zip(number("y")),
            scale: number("scale").filter(|s| *s > 0.0),
            is_main: words.contains(&"main"),
        })
    }

    /// All of a setting, which has one in each line
    pub fn parse_all(text: &str) -> Vec<Self> {
        text.lines().filter_map(Self::parse).collect()
    }
}

impl std::fmt::Display for Wanted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.name)?;
        if let Some((x, y)) = self.at {
            write!(f, " x={x} y={y}")?;
        }
        if let Some(scale) = self.scale {
            write!(f, " scale={scale}")?;
        }
        if self.is_main {
            write!(f, " main")?;
        }
        Ok(())
    }
}

/// All screens that there are, for those who have sent `#observe screen`
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Screens(Vec<Screen>);

impl Screens {
    /// Returns whether it was about a screen.
    pub fn apply(&mut self, command: &Command) -> bool {
        match command {
            Command::Upsert { kind, id, props } if &**kind == "screen" => {
                let mut new = Screen {
                    id: id.to_string(),
                    scale: 1.0,
                    base: 1.0,
                    ..Screen::default()
                };
                new.set(props);
                match self.0.iter_mut().find(|s| s.id == new.id) {
                    Some(old) => *old = new,
                    None => self.0.push(new),
                }
                true
            }
            Command::Patch { kind, id, props } if &**kind == "screen" => {
                if let Some(screen) = self.0.iter_mut().find(|s| s.id == &**id) {
                    screen.set(props);
                }
                true
            }
            Command::Destroy { kind, id } if &**kind == "screen" => {
                self.0.retain(|s| s.id != &**id);
                true
            }
            _ => false,
        }
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Screen> {
        self.0.iter()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The one with the dock, and with what doesn't say where it wants to be
    pub fn main(&self) -> Option<&Screen> {
        self.0.iter().find(|s| s.is_main).or(self.0.first())
    }

    pub fn get(&self, id: &str) -> Option<&Screen> {
        self.0.iter().find(|s| s.id == id)
    }

    /// The one that shows a point, or the closest one
    pub fn at(&self, x: f64, y: f64) -> Option<&Screen> {
        let far = |s: &&Screen| s.place.distance(x, y);
        let inside = self.0.iter().find(|s| s.place.contains(x, y));
        inside.or_else(|| self.0.iter().min_by(|a, b| far(a).total_cmp(&far(b))))
    }

    /// The one that shows the most of something, or the closest one
    pub fn around(&self, place: &Place) -> Option<&Screen> {
        let most = self
            .0
            .iter()
            .map(|s| (s, s.place.shared_area(place)))
            .filter(|(_, area)| *area > 0.0)
            .max_by(|a, b| a.1.total_cmp(&b.1));
        most.map(|(screen, _)| screen).or_else(|| {
            let middle = (place.x + place.width / 2.0, place.y + place.height / 2.0);
            self.at(middle.0, middle.1)
        })
    }
}

impl<'a> IntoIterator for &'a Screens {
    type Item = &'a Screen;
    type IntoIter = std::slice::Iter<'a, Screen>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;

    fn at(places: &[Place]) -> Vec<(f64, f64)> {
        places.iter().map(|p| (p.x, p.y)).collect()
    }

    #[test]
    fn good_places_stay() {
        let mut places = [
            Place::new(0.0, 0.0, 1000.0, 600.0),
            Place::new(-800.0, 100.0, 800.0, 600.0),
            Place::new(200.0, 600.0, 500.0, 500.0),
        ];
        let old = places;
        settle(&mut places);
        assert_eq!(places, old);
        settle(&mut []);
    }

    #[test]
    fn screens_dont_cover_each_other() {
        let mut places = [
            Place::new(0.0, 0.0, 1000.0, 600.0),
            Place::new(900.0, 0.0, 800.0, 600.0),
            // Far away
            Place::new(5000.0, 50.0, 500.0, 500.0),
        ];
        settle(&mut places);
        assert_eq!(at(&places), [(0.0, 0.0), (1000.0, 0.0), (1800.0, 50.0)]);

        // Several that don't say anything
        let mut same = [Place::new(0.0, 0.0, 100.0, 100.0); 6];
        settle(&mut same);
        for (i, a) in same.iter().enumerate() {
            assert!(same.iter().skip(i + 1).all(|b| !a.overlaps(b)), "{same:?}");
            assert!(same.iter().any(|b| a.touches(b)), "{same:?}");
        }
    }

    #[test]
    fn corners_are_not_enough() {
        let mut places = [
            Place::new(0.0, 0.0, 1000.0, 600.0),
            Place::new(1000.0, 600.0, 800.0, 600.0),
        ];
        settle(&mut places);
        assert!(places[0].touches(&places[1]), "{places:?}");
        let (width, height) = places[0].common(&places[1]);
        assert!(width.max(height) >= SHARED);
    }

    #[test]
    fn objects() {
        let mut screens = Screens::default();
        let commands = parse(
            "+screen c:a name=\"Built-in\" x=0 y=0 width=1000 height=600 scale=2 main
             +screen c:b name=Other x=1000 y=0 width=800 height=600 scale=1
             +view v @screen c:b y=50 of=r:v1",
        )
        .unwrap();
        let known = commands.iter().filter(|c| screens.apply(c)).count();
        assert_eq!((known, screens.len()), (3, 2));
        assert_eq!(screens.main().unwrap().key(), "a");
        let id = |s: Option<&Screen>| s.unwrap().id.clone();
        assert_eq!(id(screens.at(999.0, 10.0)), "c:a");
        assert_eq!(id(screens.at(1000.0, 60.0)), "c:b");
        // Outside of all
        assert_eq!(id(screens.at(1700.0, -50.0)), "c:b");
        let window = Place::new(900.0, 100.0, 300.0, 300.0);
        assert_eq!(id(screens.around(&window)), "c:b");
        assert_eq!(screens.get("c:b").unwrap().of.as_deref(), Some("r:v1"));
        for command in parse("-screen c:a").unwrap() {
            assert!(screens.apply(&command));
        }
        assert_eq!(id(screens.main()), "c:b");
    }

    #[test]
    fn what_people_have_decided() {
        let line = "dp-1 x=0 y=-1080.5 scale=1.5 main";
        let wanted = Wanted::parse(line).unwrap();
        assert_eq!(wanted.at, Some((0.0, -1080.5)));
        assert_eq!((wanted.scale, wanted.is_main), (Some(1.5), true));
        assert_eq!(wanted.to_string(), line);
        let few = Wanted::parse("screen-2 x=3 scale=-1").unwrap();
        assert_eq!(few.to_string(), "screen-2");
        assert_eq!(
            Wanted::parse_all("a!\n\nb x=1 y=2\n"),
            [Wanted {
                name: "b".into(),
                at: Some((1.0, 2.0)),
                ..Wanted::default()
            }]
        );
    }
}
