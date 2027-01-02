//! Names and points on the map.
//!
//! They aren't in the pictures, or they would be cut off at the edges of tiles, and get larger and smaller with
//! them. They are chosen for all that can be seen, the most important ones first, and none covers another. While
//! the map moves, all of them are in one view that moves. What is shown stays for as long as it can, as nobody
//! can read names that come and go.

use std::cmp::Ordering;
use std::sync::Arc;

use byo::Prop;
use byo_kit::mirror;
use byo_kit::out::val;
use byo_kit::page::{Page, cut};

use crate::geo::{Camera, Point, SIDE};
use crate::ids::Ids;
use crate::shapes::{Label, Shapes, Spot};
use crate::style::{self, Ink, NAMES, Points, Shape, Theme};
use crate::tiles::{self, Tile};

type At = (f64, f64);

/// How many there are at once
const MOST: usize = 80;
/// How far around the map they are chosen, in px, so that not everything is new after a short way
const AROUND: f64 = 160.0;
/// After the map has moved so far, others are chosen.
const FAR: f64 = 120.0;
/// The same for zooming
const ZOOMED: f64 = 0.25;
/// The same for turning and for tilting, in degrees
const TURNED: f64 = 12.0;
const TILTED: f64 = 8.0;
/// On a tilted map, what is further away is smaller. If it is smaller than this, it is left out, and most of it is
/// as large as usual, so that one can read it.
const FARTHEST: f64 = 0.5;
const SMALLEST: f64 = 0.75;
/// How far the same name has to be away from itself
const APART: f64 = 260.0;
/// Numbers of roads are needed less often.
const SHIELDS_APART: f64 = 420.0;
/// How often a street has its name, if it is long
const EVERY: f64 = 420.0;
/// It is still the same one if it was moved by less than this.
const SAME: f64 = 60.0;
/// How large the dot of a point is, and the icon in it
const DOT: f64 = 20.0;
const ICON: &str = "13";
const LONGEST: usize = 32;
/// From this on, in degrees, the names of streets go down in scripts that can do that, and they still do until `LEVEL`, so that
/// they don't change all the time while the map is turned.
const STEEP: f64 = 55.0;
const LEVEL: f64 = 40.0;

/// What people want to see
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Wanted {
    pub theme: Theme,
    pub names: bool,
    pub points: Points,
    /// New ones appear at once.
    pub is_still: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Shown {
    id: u64,
    row: usize,
    text: String,
    rank: f32,
    at: Point,
    /// In degrees, on a flat map with the north at the top
    turn: f64,
    /// How large the text is
    size: f64,
    /// Written from top to bottom
    goes_down: bool,
}

/// Where something is on the screen, and how it is turned and scaled there
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pose {
    at: At,
    turn: f64,
    scale: f64,
}

/// So that nobody has to read it upside down
fn upright(turn: f64) -> f64 {
    match turn {
        t if t > 90.0 => t - 180.0,
        t if t <= -90.0 => t + 180.0,
        t => t,
    }
}

/// Mongolian and its relatives, which always go down if they can
fn is_mongolian(text: &str) -> bool {
    text.chars().any(|c| ('\u{1800}'..='\u{18af}').contains(&c)) && mirror::goes_down(text)
}

/// What they were chosen for
struct Chosen {
    camera: Camera,
    size: At,
    level: u8,
    wanted: Wanted,
}

struct Look {
    size: At,
    wanted: Wanted,
}

#[derive(Default)]
pub struct Labels {
    ids: Ids,
    shown: Vec<Shown>,
    chosen: Option<Chosen>,
    /// What they look like
    drawn: Option<Look>,
    /// Where they were put into their view
    placed: Option<Camera>,
    /// Where that view is
    moved: At,
    next: u64,
}

/// A point that was clicked
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub text: String,
    pub what: &'static str,
    pub at: Point,
}

/// About how wide a text is. Nobody tells us exactly, so it is a bit more than most fonts have.
fn width(text: &str, size: f64) -> f64 {
    let of = |c: char| match c {
        'i' | 'j' | 'l' | 'I' | 't' | 'f' | 'r' | ' ' | '.' | ',' | '\'' | '’' | '-' => 0.36,
        // Marks that only say how the letter before them looks
        '\u{180b}'..='\u{180f}' => 0.0,
        '\u{1800}'..='\u{18af}' => 0.6,
        'm' | 'w' | 'M' | 'W' => 0.9,
        '\u{1100}'.. => 1.0,
        c if c.is_uppercase() => 0.7,
        _ => 0.58,
    };
    text.chars().map(of).sum::<f64>() * size
}

/// The left, top, right and bottom of something
type Rect = [f64; 4];

fn covers(a: &Rect, b: &Rect) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

impl Shown {
    fn view(&self, ids: &Ids) -> String {
        ids.of(&format!("label{}", self.id))
    }

    fn shape(&self) -> Shape {
        NAMES[self.row].shape
    }

    fn width(&self) -> f64 {
        width(&self.text, self.size)
    }

    fn pose(&self, camera: &Camera, size: At) -> Pose {
        let at = camera.to_screen_near(self.at, size);
        let scale = camera.nearness(self.at, size).clamp(SMALLEST, 1.0);
        let turn = match self.shape() {
            Shape::Along if !camera.is_flat() => {
                // A bit further along the street
                let (sin, cos) = self.turn.to_radians().sin_cos();
                let way = 10.0 / camera.scale();
                let next = Point {
                    x: self.at.x + cos * way,
                    y: self.at.y + sin * way,
                };
                let next = camera.to_screen_near(next, size);
                upright((next.1 - at.1).atan2(next.0 - at.0).to_degrees())
            }
            _ => self.turn,
        };
        Pose { at, turn, scale }
    }

    /// Whether its letters should be below each other if it is there, as on maps of Japan and China. What is turned by almost 90°
    /// is hard to read, and these scripts don't need that.
    fn should_go_down(&self, pose: Pose) -> bool {
        match self.shape() {
            Shape::Along if mirror::goes_down(&self.text) => {
                let least = if self.goes_down { LEVEL } else { STEEP };
                pose.turn.abs() > least
            }
            Shape::Dot(_) | Shape::Flat => is_mongolian(&self.text),
            Shape::Along | Shape::Shield => false,
        }
    }

    /// How far its view is turned, which is less for what goes down by itself
    fn view_turn(&self, turn: f64) -> f64 {
        match (self.shape(), self.goes_down) {
            (Shape::Along, true) if turn > 0.0 => turn - 90.0,
            (Shape::Along, true) => turn + 90.0,
            _ => turn,
        }
    }

    /// The space that it takes there. What is turned takes several small ones.
    fn rects(&self, Pose { at, turn, scale }: Pose) -> Vec<Rect> {
        let around = |at: At, wide: f64, high: f64| {
            [
                at.0 - wide / 2.0,
                at.1 - high / 2.0,
                at.0 + wide / 2.0,
                at.1 + high / 2.0,
            ]
        };
        let (wide, high) = (self.width() + 8.0, self.size * 1.3 + 4.0);
        let (wide, high, dot) = (wide * scale, high * scale, DOT * scale);
        // Along a street, it takes the same space either way.
        let (across, tall) = if self.goes_down {
            (high, wide)
        } else {
            (wide, high)
        };
        match self.shape() {
            Shape::Dot(_) => {
                let below = (at.0, at.1 + dot / 2.0 + tall / 2.0);
                vec![
                    around(at, dot + 6.0, dot + 6.0),
                    around(below, across, tall),
                ]
            }
            Shape::Along => {
                let count = (wide / high).ceil().max(1.0);
                let (sin, cos) = turn.to_radians().sin_cos();
                let part = |i: f64| {
                    let along = ((i + 0.5) / count - 0.5) * wide;
                    around((at.0 + along * cos, at.1 + along * sin), high, high)
                };
                (0..count as u32).map(|i| part(f64::from(i))).collect()
            }
            Shape::Flat | Shape::Shield => vec![around(at, across, tall)],
        }
    }

    /// How large its view is. The text is in the middle of that, so it doesn't matter if it is a bit wider or not.
    fn extent(&self) -> At {
        let high = self.size * 1.6 + 4.0;
        let dot = match self.shape() {
            Shape::Dot(_) => DOT,
            _ => 0.0,
        };
        let long = self.width() * 1.3 + 12.0;
        match self.goes_down {
            true => (high.max(dot), long + dot),
            false => (long, high + dot),
        }
    }

    /// Where its view has to be. It is turned and scaled around its middle.
    fn place(&self, Pose { at, turn, scale }: Pose) -> [Prop; 4] {
        let (wide, high) = self.extent();
        // From the place that it is about to the middle of its view
        let down = match self.shape() {
            Shape::Dot(_) => (high - DOT) / 2.0 * scale,
            _ => 0.0,
        };
        let [x, y] = place((at.0 - wide / 2.0, at.1 + down - high / 2.0));
        let turn = val("rotate", format!("{:.1}", self.view_turn(turn)));
        [x, y, turn, val("scale", format!("{scale:.3}"))]
    }

    fn draw(&self, ids: &Ids, pose: Pose, wanted: &Wanted, page: &mut Page) {
        let row = &NAMES[self.row];
        let (wide, high) = self.extent();
        let id = self.view(ids);
        let fades = match wanted.is_still {
            true => "",
            false => "transition-opacity duration-200",
        };
        let class = format!("absolute left-0 top-0 flex-col items-center justify-center {fades}");
        let mut props = vec![
            val("class", class),
            val("width", format!("{wide:.0}")),
            val("height", format!("{high:.0}")),
        ];
        props.extend(self.place(pose));
        if !wanted.is_still {
            props.extend([val("enter", "opacity-0"), val("exit", "opacity-0")]);
        }
        let theme = wanted.theme;
        page.put_with("view", &id, &props, |page| {
            if let Some(icon) = row.icon() {
                let dot = [
                    val(
                        "class",
                        "w-5 h-5 shrink-0 rounded-full items-center justify-center",
                    ),
                    val("background-color", theme.hex(Ink::Dot)),
                ];
                page.put_with("view", &format!("{id}-dot"), &dot, |page| {
                    let icon = format!("{icon} fd:mark-location");
                    let icon = [val("name", icon), val("size", ICON)];
                    page.put("icon", &format!("{id}-icon"), &icon);
                });
            }
            let text = |page: &mut Page| {
                let writing = match self.goes_down {
                    true if is_mongolian(&self.text) => "writing-vertical-lr",
                    true => "writing-vertical-rl",
                    false => "writing-horizontal",
                };
                let class = &row.class;
                let class = format!("shrink-0 whitespace-nowrap text-center {writing} {class}");
                let props = [
                    val("content", &*self.text),
                    val("class", class),
                    val("font-size", format!("{:.1}", self.size)),
                    val("color", theme.hex(row.ink)),
                ];
                page.put("text", &format!("{id}-text"), &props);
            };
            match row.shape {
                Shape::Shield => {
                    let shield = [
                        val("class", "px-1 shrink-0 rounded items-center justify-center"),
                        val("background-color", theme.hex(Ink::Shield)),
                    ];
                    page.put_with("view", &format!("{id}-shield"), &shield, text);
                }
                _ => text(page),
            }
        });
    }
}

fn place(at: At) -> [Prop; 2] {
    [
        val("translate-x", format!("{:.1}", at.0)),
        val("translate-y", format!("{:.1}", at.1)),
    ]
}

/// One that could be shown
struct Candidate {
    label: Shown,
    /// Whether it is there already
    was: bool,
    /// On the screen
    pose: Pose,
}

/// Where a name can be along the straight parts of a line, with how it is turned there
fn along(parts: &[(Point, Point)], wide: f64, scale: f64) -> Vec<(Point, f64)> {
    let of = |(from, to): &(Point, Point)| {
        let (x, y) = (to.x - from.x, to.y - from.y);
        let length = x.hypot(y) * scale;
        if length < wide {
            return Vec::new();
        }
        let turn = upright(y.atan2(x).to_degrees());
        let count = (length / EVERY).floor().clamp(1.0, 1000.0);
        let at = |i: u32| {
            let part = (f64::from(i) + 0.5) / count;
            let point = Point {
                x: from.x + x * part,
                y: from.y + y * part,
            };
            (point, turn)
        };
        (0..count as u32).map(at).collect()
    };
    parts.iter().flat_map(of).collect()
}

impl Labels {
    pub fn new(ids: Ids) -> Self {
        Self {
            ids,
            ..Self::default()
        }
    }

    /// The view that all of them are in, with those that are shown now. Around whatever is in it, there is a line in the
    /// color of the ground, so that one can read it on anything.
    pub fn window(&self, page: &mut Page) {
        let class = "absolute left-0 top-0 w-full h-full overflow-clip pointer-events-none";
        let mut props = vec![val("class", class)];
        let drawn = self.drawn.as_ref();
        props.extend(drawn.into_iter().flat_map(|c| Self::halo(c.wanted.theme)));
        page.put_with("view", &self.ids.of("labels"), &props, |page| {
            let mut props = vec![val("class", "absolute left-0 top-0 w-0 h-0")];
            if self.moved != (0.0, 0.0) {
                props.extend(place(self.moved));
            }
            page.put_with("view", &self.ids.of("labels-at"), &props, |page| {
                let Some((drawn, placed)) = self.drawn.as_ref().zip(self.placed) else {
                    return;
                };
                for label in &self.shown {
                    let pose = label.pose(&placed, drawn.size);
                    label.draw(&self.ids, pose, &drawn.wanted, page);
                }
            });
        });
    }

    fn halo(theme: Theme) -> [Prop; 2] {
        let color = theme.hex(Ink::Ground);
        [
            val("drop-shadow", format!("0 0 2px {color}")),
            val("outline", format!("1.5px {color}")),
        ]
    }

    /// There is other data.
    pub fn refresh(&mut self) {
        self.chosen = None;
    }

    /// Without any, as for a map that has them in its pictures
    pub fn clear(&mut self, page: &mut Page) {
        for label in self.shown.drain(..) {
            page.remove("view", &label.view(&self.ids));
        }
        *self = Self {
            ids: std::mem::take(&mut self.ids),
            next: self.next,
            ..Self::default()
        };
    }

    pub fn draw(
        &mut self,
        camera: &Camera,
        size: At,
        most: u8,
        wanted: Wanted,
        data: impl Fn(Tile) -> Option<Arc<Shapes>>,
        page: &mut Page,
    ) {
        let level = tiles::level(camera.zoom, most);
        if self.is_enough(camera, size, level, wanted) {
            return self.place(camera, size, page);
        }
        // Where they are also depends on how large the map is, as its middle is what stays.
        let same =
            |c: &Chosen| (c.level, c.size) == (level, size) && c.wanted.theme == wanted.theme;
        let is_same = self.chosen.as_ref().is_some_and(same) && self.placed.is_some();
        let new = self.choose(camera, size, most, wanted, data);
        let old = std::mem::take(&mut self.shown);
        for gone in old.iter().filter(|o| new.iter().all(|n| n.id != o.id)) {
            page.remove("view", &gone.view(&self.ids));
        }
        // They are put where they are for the camera that the others were put for.
        let base = match self.placed {
            Some(placed) if is_same => placed,
            _ => *camera,
        };
        let theme = self.chosen.as_ref().map(|c| c.wanted.theme);
        if theme != Some(wanted.theme) {
            page.patch("view", &self.ids.of("labels"), &Self::halo(wanted.theme));
        }
        let changed = new.iter().filter(|n| !is_same || !old.contains(n));
        let changed: Vec<&Shown> = changed.collect();
        if !changed.is_empty() {
            page.patch_with("view", &self.ids.of("labels-at"), |page| {
                for label in changed {
                    label.draw(&self.ids, label.pose(&base, size), &wanted, page);
                }
            });
        }
        self.shown = new;
        self.placed = Some(base);
        self.drawn = Some(Look { size, wanted });
        self.chosen = Some(Chosen {
            camera: *camera,
            size,
            level,
            wanted,
        });
        self.place(camera, size, page);
    }

    fn is_enough(&self, camera: &Camera, size: At, level: u8, wanted: Wanted) -> bool {
        self.chosen.as_ref().is_some_and(|chosen| {
            let middle = Point {
                x: chosen.camera.x,
                y: chosen.camera.y,
            };
            let at = camera.to_screen(middle, size);
            let far = (at.0 - size.0 / 2.0).hypot(at.1 - size.1 / 2.0);
            (chosen.size, chosen.level, chosen.wanted) == (size, level, wanted)
                && far < FAR
                && (chosen.camera.zoom - camera.zoom).abs() < ZOOMED
                && (chosen.camera.pitch - camera.pitch).abs() < TILTED
                && (chosen.camera.bearing - camera.bearing).abs() < TURNED
        })
    }

    /// Move those that there are to where they belong now.
    fn place(&mut self, camera: &Camera, size: At, page: &mut Page) {
        let Some(placed) = self.placed else {
            return;
        };
        let corner = placed.to_world((0.0, 0.0), size);
        let mut moved = camera.to_screen(corner, size);
        // Only then can all of them be moved together. A tilted map changes everywhere in another way.
        let is_same = (placed.zoom, placed.bearing) == (camera.zoom, camera.bearing)
            && (placed.pitch, camera.pitch) == (0.0, 0.0);
        // Numbers lose precision if they are large.
        let is_far = moved.0.abs() > 5000.0 || moved.1.abs() > 5000.0;
        if placed != *camera && (!is_same || is_far) {
            for label in &self.shown {
                let to = label.place(label.pose(camera, size));
                page.patch("view", &label.view(&self.ids), &to);
            }
            self.placed = Some(*camera);
            moved = (0.0, 0.0);
        }
        // Text between pixels is blurred.
        let moved = (moved.0.round(), moved.1.round());
        if moved != self.moved {
            self.moved = moved;
            page.patch("view", &self.ids.of("labels-at"), &place(moved));
        }
    }

    /// All that could be shown, the best first
    fn candidates(
        &self,
        camera: &Camera,
        size: At,
        most: u8,
        wanted: Wanted,
        data: impl Fn(Tile) -> Option<Arc<Shapes>>,
    ) -> Vec<Candidate> {
        let level = tiles::level(camera.zoom, most);
        let scale = SIDE * f64::from(level).exp2();
        let text_size = |row: usize| f64::from(style::at(NAMES[row].size, f32::from(level)));
        let is_there = |row: usize, rank: f32| {
            let name = &NAMES[row];
            let is_wanted = wanted.points.has(row)
                && (wanted.names || name.icon().is_some())
                && !wanted.theme.hides(name.layer());
            let has_level = (name.from..=name.until).contains(&level);
            is_wanted && has_level && rank <= style::at(name.rank, f32::from(level))
        };
        let is_near = |at: At| {
            let is_in = |at: f64, size: f64| at > -AROUND && at < size + AROUND;
            is_in(at.0, size.0) && is_in(at.1, size.1)
        };
        let is_same_level = self.chosen.as_ref().is_some_and(|c| c.level == level);
        let old = |row: usize, text: &str, at: At| {
            let of = self.shown.iter().filter(|s| s.row == row && s.text == text);
            of.map(|s| (s, distance(camera.to_screen_near(s.at, size), at)))
                .filter(|(_, far)| *far < SAME)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(s, _)| s)
        };
        let mut all = Vec::new();
        let mut add = |label: &Label, text: &str, at: Point, turn: f64| {
            let screen = camera.to_screen_near(at, size);
            if !is_near(screen) || camera.nearness(at, size) < FARTHEST {
                return;
            }
            let old = old(label.row, text, screen);
            let kept = old.filter(|_| is_same_level);
            let mut new = Shown {
                id: old.map_or(u64::MAX, |s| s.id),
                row: label.row,
                text: text.to_owned(),
                rank: label.rank,
                at: kept.map_or(at, |s| s.at),
                turn: kept.map_or(turn, |s| s.turn),
                size: text_size(label.row),
                goes_down: old.is_some_and(|s| s.goes_down),
            };
            let pose = new.pose(camera, size);
            new.goes_down = new.should_go_down(pose);
            all.push(Candidate {
                was: old.is_some(),
                pose,
                label: new,
            });
        };
        let mut sources: Vec<Tile> = tiles::seen(camera, size, AROUND, most)
            .into_iter()
            .map(|t| t.wrapped().source())
            .collect();
        sources.sort();
        sources.dedup();
        let mut missing = Vec::new();
        for source in sources {
            let Some(shapes) = data(source) else {
                missing.push(source);
                continue;
            };
            for label in shapes.labels.iter().filter(|l| is_there(l.row, l.rank)) {
                let text = cut(&label.text, LONGEST);
                match &label.spot {
                    Spot::At(at) => add(label, &text, *at, 0.0),
                    Spot::Along(parts) => {
                        let wide = width(&text, text_size(label.row)) + 12.0;
                        for (at, turn) in along(parts, wide, scale) {
                            add(label, &text, at, turn);
                        }
                    }
                }
            }
        }
        // Until the data is there, nothing has to go.
        for label in self.shown.iter().filter(|s| is_there(s.row, s.rank)) {
            if missing.iter().any(|t| t.has(label.at)) {
                let label = Shown {
                    size: text_size(label.row),
                    ..label.clone()
                };
                all.push(Candidate {
                    was: true,
                    pose: label.pose(camera, size),
                    label,
                });
            }
        }
        let first = |c: &Candidate| (is_same_level && c.was, c.label.row, c.was);
        all.sort_by(|a, b| {
            let (one, other) = (first(a), first(b));
            let order = other.0.cmp(&one.0).then(one.1.cmp(&other.1));
            let order = order.then(a.label.rank.total_cmp(&b.label.rank));
            order.then(other.2.cmp(&one.2)).then_with(|| by_place(a, b))
        });
        all
    }

    fn choose(
        &mut self,
        camera: &Camera,
        size: At,
        most: u8,
        wanted: Wanted,
        data: impl Fn(Tile) -> Option<Arc<Shapes>>,
    ) -> Vec<Shown> {
        let mut chosen: Vec<(Shown, At)> = Vec::new();
        let mut taken: Vec<Rect> = Vec::new();
        for Candidate {
            mut label, pose, ..
        } in self.candidates(camera, size, most, wanted, data)
        {
            if chosen.len() >= MOST {
                break;
            }
            let apart = match label.shape() {
                Shape::Shield => SHIELDS_APART,
                Shape::Along | Shape::Flat => APART,
                Shape::Dot(_) => 2.0 * DOT,
            };
            let is_twice = chosen.iter().any(|(other, at)| {
                other.id == label.id && label.id != u64::MAX
                    || other.text == label.text
                        && other.shape() == label.shape()
                        && distance(*at, pose.at) < apart
            });
            let rects = label.rects(pose);
            if is_twice || rects.iter().any(|r| taken.iter().any(|t| covers(r, t))) {
                continue;
            }
            taken.extend(rects);
            if label.id == u64::MAX {
                label.id = self.next;
                self.next += 1;
            }
            chosen.push((label, pose.at));
        }
        chosen.into_iter().map(|(label, _)| label).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    /// The point that is there, or has its name there
    pub fn hit(&self, at: At, camera: &Camera, size: At) -> Option<Hit> {
        let is_hit = |label: &&Shown| {
            let [x, y] = [at.0, at.1];
            let rects = label.rects(label.pose(camera, size));
            let is_in = |r: &Rect| (r[0]..r[2]).contains(&x) && (r[1]..r[3]).contains(&y);
            matches!(label.shape(), Shape::Dot(_)) && rects.iter().any(is_in)
        };
        let label = self.shown.iter().find(is_hit)?;
        Some(Hit {
            text: label.text.clone(),
            what: NAMES[label.row].what,
            at: label.at,
        })
    }
}

fn distance(a: At, b: At) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// So that it is always the same, whatever came first
fn by_place(a: &Candidate, b: &Candidate) -> Ordering {
    let (a, b) = (&a.label, &b.label);
    let text = a.text.cmp(&b.text);
    text.then(a.at.x.total_cmp(&b.at.x))
        .then(a.at.y.total_cmp(&b.at.y))
}

#[cfg(test)]
mod tests {
    use byo_kit::out::test_out;

    use super::*;
    use crate::geo::Place;
    use crate::shapes::tests as village;

    const SIZE: At = (800.0, 600.0);
    const WANTED: Wanted = Wanted {
        theme: Theme::new(false, false),
        names: true,
        points: Points::Few,
        is_still: false,
    };

    struct Test {
        labels: Labels,
        shapes: Arc<Shapes>,
    }

    impl Test {
        fn new() -> Self {
            Self {
                labels: Labels::default(),
                shapes: village::shapes().into(),
            }
        }

        fn draw(&mut self, camera: &Camera, wanted: Wanted) -> String {
            self.draw_in(camera, SIZE, wanted)
        }

        fn draw_in(&mut self, camera: &Camera, size: At, wanted: Wanted) -> String {
            let (out, take) = test_out();
            let mut page = Page::new(());
            let data = |tile| match tile == village::TILE {
                true => Some(self.shapes.clone()),
                false => Some(Arc::default()),
            };
            self.labels.draw(camera, size, 20, wanted, data, &mut page);
            page.send(&out);
            take()
        }

        fn texts(&self) -> Vec<&str> {
            self.labels.shown.iter().map(|l| &*l.text).collect()
        }
    }

    fn camera(zoom: f64) -> Camera {
        Camera::at(Place::new(63.419, -19.005).unwrap(), zoom)
    }

    #[test]
    fn a_village() {
        let mut t = Test::new();
        let out = t.draw(&camera(16.0), WANTED);
        assert!(out.contains("Vík"), "{out}");
        assert!(
            out.contains("@view labels drop-shadow=\"0 0 2px #f7f4ee\""),
            "{out}"
        );
        assert!(out.contains("rotate="), "{out}");
        assert!(!t.texts().is_empty() && t.labels.shown.len() < MOST);
        // None covers another.
        let place = |l: &Shown| l.rects(l.pose(&camera(16.0), SIZE));
        let rects: Vec<_> = t.labels.shown.iter().map(place).collect();
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                assert!(!a.iter().any(|a| b.iter().any(|b| covers(a, b))));
            }
        }
        let same = t.draw(&camera(16.0), WANTED);
        assert_eq!(same, "", "nothing has changed");
    }

    #[test]
    fn a_map_that_gets_smaller() {
        let mut t = Test::new();
        let camera = camera(16.0);
        t.draw(&camera, WANTED);
        let old = t.labels.shown.clone();
        let small = (SIZE.0 * 0.6, SIZE.1 * 0.8);
        let out = t.draw_in(&camera, small, WANTED);
        let kept: Vec<_> = t.labels.shown.iter().filter(|l| old.contains(l)).collect();
        assert!(!kept.is_empty());
        for label in kept {
            let [x, ..] = label.place(label.pose(&camera, small));
            let Prop::Value { value, .. } = x else {
                panic!()
            };
            assert!(
                out.contains(&format!("translate-x={value}")),
                "{label:?}: {out}"
            );
        }
    }

    #[test]
    fn moving_is_one_change() {
        let mut t = Test::new();
        t.draw(&camera(16.0), WANTED);
        let old = t.labels.shown.clone();
        let near = camera(16.0).moved((40.0, 10.0));
        let out = t.draw(&near, WANTED);
        assert_eq!(out.matches("@view").count(), 1, "{out}");
        assert!(
            out.contains("@view labels-at translate-x=40.0 translate-y=10.0"),
            "{out}"
        );
        // Further on, others come, but those that there are stay as they are.
        let far = camera(16.0).moved((200.0, 0.0));
        t.draw(&far, WANTED);
        let seen = |l: &&Shown| {
            let at = far.to_screen_near(l.at, SIZE);
            (0.0..SIZE.0).contains(&at.0) && (0.0..SIZE.1).contains(&at.1)
        };
        for label in old.iter().filter(seen) {
            assert!(t.labels.shown.contains(label), "{label:?}");
        }
        // While zooming, each one has another place.
        let mut zoomed = far;
        zoomed.zoom += 0.1;
        let out = t.draw(&zoomed, WANTED);
        assert!(!out.contains("+view"), "{out}");
        assert!(out.matches("@view label").count() > 2, "{out}");
    }

    #[test]
    fn a_tilted_map() {
        let mut t = Test::new();
        t.draw(&camera(16.0), WANTED);
        let tilted = Camera {
            bearing: 90.0,
            pitch: 60.0,
            ..camera(16.0)
        };
        let out = t.draw(&tilted, WANTED);
        assert!(!t.labels.shown.is_empty(), "{out}");
        for label in &t.labels.shown {
            let pose = label.pose(&tilted, SIZE);
            assert!((-90.0..=90.0).contains(&pose.turn), "one can read it");
            assert!((SMALLEST..=1.0).contains(&pose.scale));
            if !matches!(label.shape(), Shape::Along) {
                assert_eq!(pose.turn, 0.0);
            }
        }
        // They all move, each in another way.
        let near = tilted.moved((20.0, 0.0));
        let out = t.draw(&near, WANTED);
        assert!(
            out.contains("@view label") && !out.contains("@view labels-at"),
            "{out}"
        );
        assert_eq!(t.draw(&near, WANTED), "");
        // A street to the east goes up now.
        let mut street = t.labels.shown[0].clone();
        street.row = NAMES.iter().position(|n| n.shape == Shape::Along).unwrap();
        street.at = Point {
            x: tilted.x,
            y: tilted.y,
        };
        street.turn = 0.0;
        assert!(street.pose(&tilted, SIZE).turn.abs() > 89.0);
    }

    #[test]
    fn what_people_want() {
        let mut t = Test::new();
        let has_dot = |t: &Test| t.labels.shown.iter().any(|l| NAMES[l.row].icon().is_some());
        t.draw(&camera(17.0), WANTED);
        let few = t.labels.shown.len();
        assert!(has_dot(&t));
        let wanted = Wanted {
            points: Points::None,
            ..WANTED
        };
        t.draw(&camera(17.0), wanted);
        assert!(!has_dot(&t) && !t.labels.shown.is_empty());
        let wanted = Wanted {
            points: Points::All,
            ..WANTED
        };
        t.draw(&camera(17.0), wanted);
        assert!(t.labels.shown.len() >= few);
        let point = t
            .labels
            .shown
            .iter()
            .find(|l| NAMES[l.row].icon().is_some());
        let point = point.unwrap().clone();
        let at = camera(17.0).to_screen_near(point.at, SIZE);
        let hit = t.labels.hit(at, &camera(17.0), SIZE).unwrap();
        assert_eq!((hit.text, hit.at), (point.text, point.at));
        assert_eq!(t.labels.hit((-900.0, 0.0), &camera(17.0), SIZE), None);
        let wanted = Wanted {
            names: false,
            points: Points::None,
            ..WANTED
        };
        let out = t.draw(&camera(17.0), wanted);
        assert!(
            t.labels.shown.is_empty() && out.contains("-view label"),
            "{out}"
        );
    }

    #[test]
    fn names_that_go_down() {
        let row = |shape: fn(&Shape) -> bool| NAMES.iter().position(|n| shape(&n.shape)).unwrap();
        let along = row(|s| *s == Shape::Along);
        let camera = camera(16.0);
        let of = |text: &str, row: usize, turn: f64, goes_down: bool| {
            let mut label = Shown {
                id: 1,
                row,
                text: text.to_owned(),
                rank: 1.0,
                at: Point {
                    x: camera.x,
                    y: camera.y,
                },
                turn,
                size: 12.0,
                goes_down,
            };
            label.goes_down = label.should_go_down(label.pose(&camera, SIZE));
            label
        };
        let is_down = |text: &str, turn: f64, was: bool| of(text, along, turn, was).goes_down;
        assert!(is_down("明治通り", 80.0, false) && is_down("明治通り", -80.0, false));
        assert!(!is_down("明治通り", 30.0, true));
        assert!(
            !is_down("明治通り", 48.0, false) && is_down("明治通り", 48.0, true),
            "it stays as it is for a bit"
        );
        assert!(!is_down("Hauptstraße", 85.0, false) && !is_down("Broadway 中", 85.0, false));
        assert!(is_down("세종대로", 85.0, false));
        // The view is only turned by what is missing, and the letters go along the street.
        let turned = |turn: f64| {
            let label = of("明治通り", along, turn, false);
            label.view_turn(label.pose(&camera, SIZE).turn)
        };
        assert_eq!((turned(80.0), turned(-80.0)), (-10.0, 10.0));
        assert_eq!((turned(90.0), turned(30.0)), (0.0, 30.0));

        // Names of places go down in Mongolian only, below their dot.
        let dot = row(|s| matches!(s, Shape::Dot(_)));
        let town = of("ᠬᠥᠬᠡᠬᠣᠲᠠ", dot, 0.0, false);
        assert!(town.goes_down && !of("東京", dot, 0.0, false).goes_down);
        let (wide, high) = town.extent();
        assert!(wide < high);
        let rects = town.rects(town.pose(&camera, SIZE));
        assert!(rects[1][3] - rects[1][1] > rects[1][2] - rects[1][0]);
        assert!(rects[1][1] >= rects[0][1] + DOT, "it is below");
        let mut page = Page::new(());
        town.draw(
            &Ids::default(),
            town.pose(&camera, SIZE),
            &WANTED,
            &mut page,
        );
        let (out, take) = test_out();
        page.send(&out);
        let said = take();
        assert!(said.contains("writing-vertical-lr"), "{said}");
    }

    #[test]
    fn until_there_is_data() {
        let mut t = Test::new();
        t.draw(&camera(15.0), WANTED);
        assert!(t.texts().contains(&"Vík í Mýrdal"));
        let mut page = Page::new(());
        t.labels.refresh();
        t.labels
            .draw(&camera(15.6), SIZE, 20, WANTED, |_| None, &mut page);
        assert!(
            t.texts().contains(&"Vík í Mýrdal"),
            "it stays until something better is there"
        );
        t.labels.clear(&mut page);
        assert!(t.texts().is_empty());
    }

    #[test]
    fn along_streets() {
        let point = |x, y| Point { x, y };
        let line = [(point(0.0, 0.0), point(0.5, 0.0))];
        assert!(along(&line, 60.0, 100.0).is_empty(), "it is too short");
        let all = along(&line, 60.0, 2000.0);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0], (point(0.125, 0.0), 0.0));
        // From the right to the left, and up
        let line = [(point(0.5, 0.0), point(0.0, 0.5))];
        let turn = along(&line, 60.0, 200.0)[0].1;
        assert!((turn + 45.0).abs() < 1e-9, "{turn}");
    }
}
