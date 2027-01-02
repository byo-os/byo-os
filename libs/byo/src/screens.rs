//! Screens: which ones there are, and where they are next to each other.
//!
//! The compositor makes a `screen` object for each. All of them show a part of one plane, whose
//! coordinates are those of events, of `?measure` and of what is at the top level. The main screen
//! begins at 0, so others can be at negative ones. See `SCREENS.md` of the compositor.
//!
//! Each is also of a kind of device, such as a phone, see `DEVICES.md`.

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

/// How far a phone is from other screens on the plane, as it isn't next to anything
pub const GAP: f64 = 64.0;

/// What a `device` can be. A desktop has none.
const DEVICES: [&str; 4] = ["phone", "tablet", "car", "watch"];

/// The name of a device, or nothing if it is a desktop, or something that nobody knows
pub fn device(name: &str) -> Option<&'static str> {
    DEVICES.into_iter().find(|d| *d == name)
}

/// Whether that says what something is on, also if it is a desktop
pub fn is_device(name: &str) -> bool {
    name == "desktop" || device(name).is_some()
}

/// Whether that works like a phone: one window that fills the screen, for fingers. Those that nobody has done anything for
/// yet are like what comes closest to them.
pub fn is_phone(device: &str) -> bool {
    matches!(device, "phone" | "watch")
}

/// Whether it is a width and height in pixels, and how often there is a new picture, such as `1024x768@59.94` or `1024x768`
pub fn is_mode(text: &str) -> bool {
    let (size, rate) = text.split_once('@').unwrap_or((text, "60"));
    let is_side = |side: &str| side.parse::<u16>().is_ok_and(|s| s > 0);
    let is_size = size
        .split_once('x')
        .is_some_and(|(w, h)| is_side(w) && is_side(h));
    is_size && rate.parse::<f32>().is_ok_and(|r| r > 0.0 && r < 1000.0)
}

/// Whether that says when a screen shows things that are brighter than white
pub fn is_hdr(name: &str) -> bool {
    matches!(name, "auto" | "on" | "off")
}

/// How what is on a screen can be turned. The device was turned to that side, so that its other one is up.
const ORIENTATIONS: [&str; 5] = [
    "portrait",
    "landscape-left",
    "upside-down",
    "landscape-right",
    // Either of the two
    "landscape",
];

/// The name of an orientation, or nothing for something that nobody knows, and for `auto`
pub fn orientation(name: &str) -> Option<&'static str> {
    ORIENTATIONS.into_iter().find(|o| *o == name)
}

/// By how many quarters what is on a screen is turned to the right for an orientation, if it was built wide or high. `None`
/// for `landscape`, which can be one of two.
pub fn quarters(orientation: &str, is_wide: bool) -> Option<u8> {
    let at = ORIENTATIONS[..4].iter().position(|o| *o == orientation)?;
    Some((at as u8 + if is_wide { 3 } else { 0 }) % 4)
}

/// The other way round
pub fn orientation_of(quarters: u8, is_wide: bool) -> &'static str {
    ORIENTATIONS[(usize::from(quarters) + usize::from(is_wide)) % 4]
}

/// What to get to if someone turns a device by a quarter, to the left or right. `now` is as in the prop of a `screen`, and
/// `is_wide` says whether it is wider than high.
pub fn turned(now: Option<&str>, is_wide: bool, is_left: bool) -> &'static str {
    let usual = if is_wide { 1 } else { 0 };
    let now = now.and_then(|now| ORIENTATIONS[..4].iter().position(|o| *o == now));
    let by = if is_left { 1 } else { 3 };
    ORIENTATIONS[(now.unwrap_or(usual) + by) % 4]
}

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

    /// It from `x y width height`, with something between these numbers
    pub fn parse(text: &str, between: char) -> Option<Self> {
        let numbers = text.split(between).map(|n| n.trim().parse::<f64>().ok());
        let numbers: Vec<f64> = numbers.collect::<Option<_>>()?;
        let is_good = numbers.iter().all(|n| n.is_finite());
        match numbers[..] {
            [x, y, width, height] if is_good && width > 0.0 && height > 0.0 => {
                Some(Self::new(x, y, width, height))
            }
            _ => None,
        }
    }

    /// The same as a text, as in the prop `cutout`
    pub fn to_prop(&self) -> String {
        format!("{} {} {} {}", self.x, self.y, self.width, self.height)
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

/// The same if some are those of phones: they aren't next to anything, but have a place of their own to the right of the
/// others, with a [`GAP`]. If the main one is a phone, the others are to the right of that.
pub fn settle_apart(places: &mut [Place], is_phone: &[bool]) {
    let is_phone = |i: usize| is_phone.get(i).copied().unwrap_or_default();
    let (phones, others): (Vec<usize>, Vec<usize>) = (0..places.len()).partition(|i| is_phone(*i));
    let mut next: Vec<Place> = others.iter().map(|i| places[*i]).collect();
    settle(&mut next);
    for (i, place) in others.iter().zip(next) {
        places[*i] = place;
    }
    let mut groups: Vec<Vec<usize>> = phones.into_iter().map(|i| vec![i]).collect();
    if !others.is_empty() {
        groups.insert(0, others);
    }
    // The one with the main screen stays.
    if let Some(at) = groups.iter().position(|g| g.contains(&0)) {
        groups[..=at].rotate_right(1);
    }
    let right = |places: &[Place], group: &[usize]| {
        let all = group.iter().map(|i| places[*i].right());
        all.fold(f64::NEG_INFINITY, f64::max)
    };
    let mut groups = groups.into_iter();
    let Some(first) = groups.next() else {
        return;
    };
    let mut end = right(places, &first);
    let top = places[first[0]].y;
    for group in groups {
        let left = group.iter().map(|i| places[*i].x);
        let left = left.fold(f64::INFINITY, f64::min);
        let by = (end + GAP - left, top - places[group[0]].y);
        for i in &group {
            places[*i].x += by.0;
            places[*i].y += by.1;
        }
        end = right(places, &group);
    }
}

/// What a `screen` object says
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Screen {
    /// The qualified ID, for the prop `screen`
    pub id: String,
    /// What people call it
    pub name: String,
    /// Without what a keyboard that is always there takes of it, see [`whole`](Self::whole)
    pub place: Place,
    /// How much that is, at the bottom
    pub inset: f64,
    /// Pixels of the screen for a logical one
    pub scale: f64,
    /// The same if everything had its normal size
    pub base: f64,
    /// How many pixels it has in each direction
    pub pixels: (f64, f64),
    /// How many pixels of the display are one of these in each direction, if that is more than 1, or else 0
    pub pixel_size: f64,
    pub is_main: bool,
    /// Nobody sees it here: the `virtual-screen` that it is for
    pub of: Option<String>,
    /// It is a window, which people can close
    pub is_window: bool,
    /// It is e-ink or so: white without any light, and slow
    pub is_paper: bool,
    /// What it is on, such as `phone`. There is nothing for a desktop.
    pub device: Option<String>,
    /// Where a camera is, in logical pixels on this screen
    pub cutout: Option<Place>,
    /// How it is turned, if it isn't as it was built
    pub orientation: Option<String>,
    /// It can show things that are brighter than white, whether someone wants that or not.
    pub is_hdr_capable: bool,
    /// Such things are shown as they are. See `COLOR.md` of the compositor.
    pub is_hdr: bool,
    /// How many times as bright as white they can be, or 1 if they can't
    pub headroom: f64,
    /// The colors that it has: `display-p3` or `bt2020`. There is nothing if it is `srgb`, or if nobody knows.
    pub gamut: Option<String>,
    /// How many pixels it shows, and how often, such as `1024x768@60`, if that can be changed
    pub mode: Option<String>,
    /// All that it can show, and the best one first
    pub modes: Vec<String>,
    /// How many bits each pixel has, if that can be changed
    pub depth: Option<u32>,
    pub depths: Vec<u32>,
    /// What draws: `gpu`, `software`, `plain`, `direct` or `simple`. See `SOFTWARE.md` of the compositor.
    pub renderer: Option<String>,
    /// All that someone could choose now
    pub renderers: Vec<String>,
    /// The name of the colors that everything is drawn with, such as `256`, see [`Colors::parse`]
    pub colors: Option<String>,
}

/// How many colors there are, for those who want to draw something else with only a few
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    /// `u32::MAX` if it is all of them
    pub count: u32,
    /// There are only black, white and what is in between.
    pub is_gray: bool,
}

impl Default for Colors {
    fn default() -> Self {
        Self {
            count: u32::MAX,
            is_gray: false,
        }
    }
}

impl Colors {
    /// Reads what is in `colors` of a `screen`. What isn't known is as if it were all of them.
    pub fn parse(name: &str) -> Self {
        let of = |count, is_gray| Self { count, is_gray };
        let number = |text: &str| text.parse::<u32>().ok();
        match name {
            "mono" => of(2, true),
            "cga" => of(4, false),
            "inks" => of(6, false),
            "332" => of(256, false),
            "444" => of(4096, false),
            "555" => of(32_768, false),
            "565" => of(65_536, false),
            "8" | "16" | "64" | "256" => of(number(name).unwrap_or(u32::MAX), false),
            _ => {
                if let Some(count) = name.strip_prefix("gray").and_then(number) {
                    return of(count, true);
                }
                if let Some(steps) = name.strip_prefix("color").and_then(number) {
                    return of(steps.saturating_pow(3), false);
                }
                let Some(inks) = name.strip_prefix("inks:") else {
                    return Self::default();
                };
                let mut all = inks.split(',').map(|ink| ink.trim_start_matches('#'));
                let is_gray = |ink: &str| {
                    let part = |at| ink.get(at..at + 2);
                    part(0) == part(2) && part(2) == part(4)
                };
                let count = all.clone().count() as u32;
                of(count, all.all(is_gray))
            }
        }
    }

    /// So few that there are no smooth edges, and most colors are a pattern of dots. That is what `few-colors:` is for.
    pub fn is_few(self) -> bool {
        self.count < if self.is_gray { 8 } else { 256 }
    }

    pub fn is_mono(self) -> bool {
        self.count <= 2
    }
}

impl Screen {
    /// The colors that everything on it is drawn with
    pub fn palette(&self) -> Colors {
        self.colors
            .as_deref()
            .map(Colors::parse)
            .unwrap_or_default()
    }

    /// Whether it is drawn without a GPU, so that large things that move are slow
    pub fn is_software(&self) -> bool {
        self.renderer.as_deref().is_some_and(|r| r != "gpu")
    }

    /// Nothing is blurred or mirrored behind glass.
    pub fn is_flat(&self) -> bool {
        matches!(
            self.renderer.as_deref(),
            Some("plain" | "direct" | "simple")
        )
    }

    /// The ID without the name of the compositor. Settings know it by this.
    pub fn key(&self) -> &str {
        self.id
            .split_once(':')
            .map_or(self.id.as_str(), |(_, id)| id)
    }

    /// All of it, also what a keyboard takes that is always there. It says how screens are next to each other, and what
    /// kind of device it is.
    pub fn whole(&self) -> Place {
        Place {
            height: self.place.height + self.inset,
            ..self.place
        }
    }

    pub fn is_phone(&self) -> bool {
        self.device.as_deref().is_some_and(is_phone)
    }

    /// It is wider than high now.
    pub fn is_wide(&self) -> bool {
        self.place.width > self.whole().height
    }

    fn set(&mut self, props: &[Prop]) {
        for prop in props {
            let (key, value) = match prop {
                Prop::Value { key, value } => (key.as_ref(), Some(value.as_ref())),
                Prop::Boolean { key } => (key.as_ref(), Some("")),
                Prop::Remove { key } | Prop::Refer { key, .. } => (key.as_ref(), None),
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
                "inset-bottom" => self.inset = number().unwrap_or(0.0),
                "scale" => self.scale = number().unwrap_or(1.0),
                "pixel-ratio" => self.base = number().unwrap_or(1.0),
                "pixels" => {
                    let sides = value.and_then(|v| v.split_once(' '));
                    let sides = sides.and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                    self.pixels = sides.unwrap_or_default();
                }
                "pixel-size" => self.pixel_size = number().unwrap_or(0.0),
                "main" => self.is_main = is_set,
                "window" => self.is_window = is_set,
                "paper" => self.is_paper = is_set,
                "of" => self.of = value.map(str::to_owned),
                "device" => self.device = value.and_then(device).map(str::to_owned),
                "cutout" => self.cutout = value.and_then(|v| Place::parse(v, ' ')),
                "orientation" => {
                    self.orientation = value.and_then(orientation).map(str::to_owned);
                }
                "hdr-capable" => self.is_hdr_capable = is_set,
                "hdr" => self.is_hdr = is_set,
                "mode" => self.mode = value.filter(|v| is_mode(v)).map(str::to_owned),
                "modes" => {
                    let all = value.unwrap_or_default().split_whitespace();
                    self.modes = all.filter(|m| is_mode(m)).map(str::to_owned).collect();
                }
                "depth" => self.depth = value.and_then(|v| v.parse().ok()),
                "depths" => {
                    let all = value.unwrap_or_default().split_whitespace();
                    self.depths = all.filter_map(|d| d.parse().ok()).collect();
                }
                "renderer" => self.renderer = value.map(str::to_owned),
                "renderers" => {
                    let all = value.unwrap_or_default().split_whitespace();
                    self.renderers = all.map(str::to_owned).collect();
                }
                "colors" => self.colors = value.map(str::to_owned),
                "headroom" => self.headroom = number().unwrap_or(1.0).max(1.0),
                "gamut" => {
                    let wide = value.filter(|v| matches!(*v, "display-p3" | "bt2020"));
                    self.gamut = wide.map(str::to_owned);
                }
                _ => {}
            }
        }
    }
}

/// What people have decided about a screen, as it is in the setting `screens` of the domain
/// `display`: `dp-1 x=0 y=0 scale=1.5 main`, or `dsi-1 device=phone cutout=130,0,130,40`
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Wanted {
    /// The [`key`](Screen::key) of the screen
    pub name: String,
    /// In the plane at that time. Only where they are to each other matters.
    pub at: Option<(f64, f64)>,
    /// Instead of the one for all
    pub scale: Option<f64>,
    pub is_main: bool,
    /// What it should be used as: `desktop`, or one of the others. Without it, that depends on its size.
    pub device: Option<String>,
    /// If nothing is turned
    pub cutout: Option<Place>,
    /// One that stays, whatever the device is turned to
    pub orientation: Option<String>,
    /// Instead of the one for all: `auto`, `on` or `off`
    pub hdr: Option<String>,
    /// Instead of the best one, such as `1024x768@60`
    pub mode: Option<String>,
    /// How many bits each pixel should have
    pub depth: Option<u32>,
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
        let value = |name: &str| {
            let mut found = words.iter().filter_map(|w| w.split_once('='));
            Some(found.find(|(key, _)| *key == name)?.1)
        };
        let number = |name: &str| {
            let number: f64 = value(name)?.parse().ok()?;
            number.is_finite().then_some(number)
        };
        Some(Self {
            name: name.to_owned(),
            at: number("x").zip(number("y")),
            scale: number("scale").filter(|s| *s > 0.0),
            is_main: words.contains(&"main"),
            device: value("device").filter(|d| is_device(d)).map(str::to_owned),
            // There can be no spaces in it here.
            cutout: value("cutout").and_then(|v| Place::parse(v, ',')),
            orientation: value("orientation")
                .and_then(orientation)
                .map(str::to_owned),
            hdr: value("hdr").filter(|h| is_hdr(h)).map(str::to_owned),
            mode: value("mode").filter(|m| is_mode(m)).map(str::to_owned),
            depth: value("depth")
                .and_then(|d| d.parse().ok())
                .filter(|d| (1..=32).contains(d)),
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
        if let Some(device) = &self.device {
            write!(f, " device={device}")?;
        }
        if let Some(cutout) = &self.cutout {
            write!(f, " cutout={}", cutout.to_prop().replace(' ', ","))?;
        }
        if let Some(orientation) = &self.orientation {
            write!(f, " orientation={orientation}")?;
        }
        if let Some(hdr) = &self.hdr {
            write!(f, " hdr={hdr}")?;
        }
        if let Some(mode) = &self.mode {
            write!(f, " mode={mode}")?;
        }
        if let Some(depth) = self.depth {
            write!(f, " depth={depth}")?;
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
                    headroom: 1.0,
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
                if let Some(screen) = self.0.iter_mut().find(|s| s.id == **id) {
                    screen.set(props);
                }
                true
            }
            Command::Destroy { kind, id } if &**kind == "screen" => {
                self.0.retain(|s| s.id != **id);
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

    /// Whether the screen of that ID is that of a phone. Without one, or if it is gone, it is about the main one.
    pub fn is_phone(&self, id: Option<&str>) -> bool {
        let screen = id.and_then(|id| self.get(id)).or_else(|| self.main());
        screen.is_some_and(Screen::is_phone)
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
    fn how_many_colors() {
        for (name, count, is_gray, is_few) in [
            ("all", u32::MAX, false, false),
            ("mono", 2, true, true),
            ("gray4", 4, true, true),
            ("gray16", 16, true, false),
            ("color16", 4096, false, false),
            ("16", 16, false, true),
            ("256", 256, false, false),
            ("565", 65_536, false, false),
            ("inks:#000000,#ffffff,#ff8000", 3, false, true),
            ("inks:#000000,#ffffff", 2, true, true),
            ("something", u32::MAX, false, false),
        ] {
            let colors = Colors::parse(name);
            assert_eq!(colors, Colors { count, is_gray }, "{name}");
            assert_eq!(colors.is_few(), is_few, "{name}");
        }
        let mut screens = Screens::default();
        let commands = "+screen c:a colors=mono renderer=plain renderers='gpu software plain'";
        for command in crate::parser::parse(commands).unwrap() {
            screens.apply(&command);
        }
        let screen = screens.iter().next().unwrap();
        assert!(screen.palette().is_mono() && screen.is_software() && screen.is_flat());
        assert_eq!(screen.renderers.len(), 3);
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
    fn a_keyboard_takes_a_part_of_a_screen() {
        let mut screens = Screens::default();
        let text = "+screen s x=0 y=0 width=600 height=400 inset-bottom=300 main";
        for command in parse(text).unwrap() {
            screens.apply(&command);
        }
        let screen = screens.main().unwrap();
        assert_eq!(screen.place, Place::new(0.0, 0.0, 600.0, 400.0));
        assert_eq!(screen.whole(), Place::new(0.0, 0.0, 600.0, 700.0));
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
    fn phones_are_next_to_nothing() {
        let phone = Place::new(0.0, 0.0, 400.0, 800.0);
        let monitor = Place::new(0.0, 0.0, 1000.0, 600.0);
        let left = Place::new(-800.0, 100.0, 800.0, 600.0);
        let mut places = [monitor, left, phone, phone];
        settle_apart(&mut places, &[false, false, true, true]);
        let right = [(1064.0, 0.0), (1528.0, 0.0)];
        assert_eq!(at(&places)[..2], [(0.0, 0.0), (-800.0, 100.0)]);
        assert_eq!(at(&places)[2..], right);
        // The main one stays where it is, and the others keep their places next to each other.
        let mut places = [phone, monitor, left];
        settle_apart(&mut places, &[true, false, false]);
        assert_eq!(at(&places), [(0.0, 0.0), (1264.0, 0.0), (464.0, 100.0)]);
        // As if there were no phones
        let mut places = [monitor, monitor];
        let mut same = places;
        settle_apart(&mut places, &[false, false]);
        settle(&mut same);
        assert_eq!(places, same);
        settle_apart(&mut [], &[]);
    }

    #[test]
    fn orientations() {
        let mut screens = Screens::default();
        let commands = "+screen c:a width=844 height=390 device=phone orientation=landscape-left
             +screen c:b width=390 height=844 orientation=sideways";
        for command in parse(commands).unwrap() {
            assert!(screens.apply(&command));
        }
        let (a, b) = (screens.get("c:a").unwrap(), screens.get("c:b").unwrap());
        assert_eq!(a.orientation.as_deref(), Some("landscape-left"));
        assert!(a.is_wide() && !b.is_wide() && b.orientation.is_none());
        let line = "dsi-1 device=phone orientation=landscape-right";
        assert_eq!(Wanted::parse(line).unwrap().to_string(), line);
        assert_eq!(
            Wanted::parse("a orientation=auto").unwrap().orientation,
            None
        );

        // Once around, and back
        let mut now = None;
        for wanted in [
            "landscape-left",
            "upside-down",
            "landscape-right",
            "portrait",
        ] {
            let new = turned(now, false, true);
            assert_eq!(new, wanted);
            assert_eq!(turned(Some(new), false, false), now.unwrap_or("portrait"));
            now = Some(new);
        }
        // One that was built wide
        assert_eq!(turned(None, true, false), "portrait");
        assert_eq!(quarters("landscape-left", false), Some(1));
        assert_eq!(quarters("landscape-left", true), Some(0));
        assert_eq!(quarters("portrait", true), Some(3));
        assert_eq!(quarters("landscape", false), None);
        for (n, is_wide) in (0..4).flat_map(|n| [(n, false), (n, true)]) {
            assert_eq!(quarters(orientation_of(n, is_wide), is_wide), Some(n));
        }
    }

    #[test]
    fn devices() {
        let mut screens = Screens::default();
        let commands = "+screen c:a width=390 height=844 main device=phone cutout=\"130 0 130 40\"
             +screen c:b width=1000 height=600 +screen c:c device=toaster +screen c:d device=watch";
        for command in parse(commands).unwrap() {
            assert!(screens.apply(&command));
        }
        let is_phone = ["c:a", "c:b", "c:c", "c:d", "c:e"].map(|id| screens.is_phone(Some(id)));
        assert_eq!(is_phone, [true, false, false, true, true]);
        assert!(screens.is_phone(None));
        let cutout = screens.get("c:a").unwrap().cutout.unwrap();
        assert_eq!(cutout, Place::new(130.0, 0.0, 130.0, 40.0));
        assert_eq!(cutout.to_prop(), "130 0 130 40");
        assert_eq!(screens.get("c:c").unwrap().device, None);
        for command in parse("@screen c:a ~device ~cutout").unwrap() {
            assert!(screens.apply(&command));
        }
        assert!(!screens.is_phone(None) && screens.get("c:a").unwrap().cutout.is_none());
        assert_eq!(
            ["tablet", "car", "desktop"].map(super::is_phone),
            [false; 3]
        );
        assert_eq!(
            ["car", "desktop", "auto"].map(is_device),
            [true, true, false]
        );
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
    fn brighter_than_white() {
        let mut screens = Screens::default();
        let commands = "+screen c:a hdr-capable hdr headroom=4.5 gamut=display-p3
             +screen c:b headroom=0 gamut=srgb";
        for command in parse(commands).unwrap() {
            assert!(screens.apply(&command));
        }
        let (a, b) = (screens.get("c:a").unwrap(), screens.get("c:b").unwrap());
        assert!(a.is_hdr_capable && a.is_hdr && !b.is_hdr_capable && !b.is_hdr);
        assert_eq!((a.headroom, b.headroom), (4.5, 1.0));
        assert_eq!((a.gamut.as_deref(), &b.gamut), (Some("display-p3"), &None));
        let line = "dp-1 scale=2 hdr=auto";
        assert_eq!(Wanted::parse(line).unwrap().to_string(), line);
        assert_eq!(Wanted::parse("dp-1 hdr=bright").unwrap().hdr, None);
    }

    #[test]
    fn sizes_and_colors() {
        let mut screens = Screens::default();
        let commands = "+screen c:a mode=1024x768@60 modes=\"1024x768@60 640x480@59.94 wrong\" depth=16 depths=\"32 16 8\"";
        for command in parse(commands).unwrap() {
            assert!(screens.apply(&command));
        }
        let a = screens.get("c:a").unwrap();
        assert_eq!(a.mode.as_deref(), Some("1024x768@60"));
        assert_eq!(a.modes, ["1024x768@60", "640x480@59.94"]);
        assert_eq!((a.depth, &*a.depths), (Some(16), &[32, 16, 8][..]));
        let line = "vga-1 mode=640x480@59.94 depth=8";
        assert_eq!(Wanted::parse(line).unwrap().to_string(), line);
        let wrong = Wanted::parse("vga-1 mode=large depth=0").unwrap();
        assert_eq!((wrong.mode, wrong.depth), (None, None));
    }

    #[test]
    fn what_people_have_decided() {
        let line = "dp-1 x=0 y=-1080.5 scale=1.5 main";
        let wanted = Wanted::parse(line).unwrap();
        assert_eq!(wanted.at, Some((0.0, -1080.5)));
        assert_eq!((wanted.scale, wanted.is_main), (Some(1.5), true));
        assert_eq!(wanted.to_string(), line);
        let line = "dsi-1 main device=phone cutout=130,0,130,40";
        let phone = Wanted::parse(line).unwrap();
        assert_eq!(phone.device.as_deref(), Some("phone"));
        assert_eq!(phone.cutout, Some(Place::new(130.0, 0.0, 130.0, 40.0)));
        assert_eq!(phone.to_string(), line);
        let odd = Wanted::parse("a device=auto cutout=1,2,0,4").unwrap();
        assert_eq!(odd.to_string(), "a");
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
