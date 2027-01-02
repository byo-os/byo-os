//! Flat ones that are well known from old systems

use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};

use tiny_skia::{PathBuilder, PixmapPaint, Transform};

use super::light::Light;
use super::look::{self, Look};
use super::options::{
    AMOUNT, COLOR, GREEN_COLOR, MATERIAL, SIZE, SPEED, Tint, choice, count, much, switch,
};
use super::{About, Ask, Group, Now, Saver};
use crate::draw::{
    Color, Ink, Sheet, add, curve, hex, hsv, mix, polygon, put, rounded, scale, smooth,
};
use crate::noise::{Chance, rough, soft};
use crate::solid::{Mesh, Place, View};
use crate::text::{self, Font};

const OBJECTS: [(&str, &str); 3] = [
    ("both", tr_later!("Letters and logos")),
    ("letters", tr_later!("Letters")),
    ("logos", tr_later!("Logos")),
];
/// Each with the color in the middle and that at the edges
const TABLES: [(&str, &str); 5] = [
    ("green", tr_later!("Green")),
    ("blue", tr_later!("Blue")),
    ("red", tr_later!("Red")),
    ("violet", tr_later!("Violet")),
    ("black", tr_later!("Black")),
];

pub const ALL: &[About] = &[
    About {
        id: "starfield",
        label: tr_later!("Starfield"),
        group: Group::Classic,
        note: tr_later!("Through space, with more and more speed."),
        themes: &["redmond-vintage", "redmond-classic", "redmond-blue"],
        lines: 1080,
        settings: &[
            SPEED,
            much("amount", tr_later!("Stars")),
            switch("warp", tr_later!("Bursts of speed"), true),
        ],
        make: |ask| Box::new(Starfield::new(ask)),
    },
    About {
        id: "tangle",
        label: tr_later!("Tangled Lines"),
        group: Group::Classic,
        note: tr_later!("Shapes of a few lines that leave echoes behind."),
        themes: &[
            "redmond-vintage",
            "redmond-classic",
            "redmond-blue",
            "redmond-glass",
        ],
        lines: 1080,
        settings: &[
            SPEED,
            COLOR,
            count("shapes", tr_later!("Shapes"), (1.0, 8.0), 2.0),
            count("corners", tr_later!("Corners"), (3.0, 12.0), 4.0),
            much("trail", tr_later!("Length of trails")),
        ],
        make: |ask| Box::new(Tangle::new(ask, false)),
    },
    About {
        id: "curves",
        label: tr_later!("Curves"),
        group: Group::Classic,
        note: tr_later!("The same with bends instead of corners."),
        themes: &["redmond-classic", "redmond-vintage"],
        lines: 1080,
        settings: &[
            SPEED,
            COLOR,
            count("shapes", tr_later!("Shapes"), (1.0, 8.0), 3.0),
            count("corners", tr_later!("Corners"), (3.0, 12.0), 6.0),
            much("trail", tr_later!("Length of trails")),
        ],
        make: |ask| Box::new(Tangle::new(ask, true)),
    },
    About {
        id: "flying-logos",
        label: tr_later!("Flying Logos"),
        group: Group::Classic,
        note: tr_later!("Our letters come out of the dark and fly past."),
        themes: &["redmond-vintage", "redmond-classic"],
        lines: 720,
        settings: &[
            SPEED,
            AMOUNT,
            choice("what", tr_later!("Objects"), &OBJECTS),
            MATERIAL,
        ],
        make: |ask| Box::new(Flying::new(ask)),
    },
    About {
        id: "soap-bubbles",
        label: tr_later!("Soap Bubbles"),
        group: Group::Classic,
        note: tr_later!("Bubbles float in front of your wallpaper."),
        themes: &["redmond-glass"],
        lines: 900,
        settings: &[SPEED, SIZE, AMOUNT],
        make: |ask| Box::new(Bubbles::new(ask)),
    },
    About {
        id: "flurry",
        // Translators: The name of a screen saver
        label: tr_later!("Flurry"),
        group: Group::Classic,
        note: tr_later!("Streams of light that turn around each other."),
        themes: &["cupertino-classic", "cupertino-pinstripe"],
        lines: 800,
        settings: &[
            SPEED,
            COLOR,
            count("streams", tr_later!("Streams"), (1.0, 12.0), 6.0),
        ],
        make: |ask| Box::new(Flurry::new(ask)),
    },
    About {
        id: "glyph-rain",
        label: tr_later!("Glyph Rain"),
        group: Group::Classic,
        note: tr_later!("Green characters fall. You know the movie."),
        themes: &["menlo-classic", "redwood-classic"],
        lines: 900,
        settings: &[SPEED, SIZE, GREEN_COLOR],
        make: |ask| Box::new(Rain::new(ask)),
    },
    About {
        id: "life",
        // Translators: The name of a screen saver: Conway’s Game of Life
        label: tr_later!("Life"),
        group: Group::Classic,
        note: tr_later!("Cells that are born and die, after three simple rules."),
        themes: &["cupertino-vintage", "redwood-classic"],
        lines: 1080,
        settings: &[SPEED, SIZE, COLOR],
        make: |ask| Box::new(Life::new(ask)),
    },
    About {
        id: "attractor",
        label: tr_later!("Strange Attractor"),
        group: Group::Classic,
        note: tr_later!("Chaos with a shape, made of millions of points."),
        themes: &["redwood-classic", "workstation-classic"],
        lines: 800,
        settings: &[SPEED, COLOR],
        make: |ask| Box::new(Attractor::new(ask)),
    },
    About {
        id: "fireworks",
        label: tr_later!("Fireworks"),
        group: Group::Classic,
        note: tr_later!("Above a lake, without the noise."),
        themes: &["cupertino-vintage", "redwood-classic"],
        lines: 720,
        settings: &[SPEED, COLOR, much("amount", tr_later!("Rockets"))],
        make: |ask| Box::new(Fireworks::new(ask)),
    },
    About {
        id: "card-cascade",
        // Translators: A screen saver with jumping cards, as at the end of a card game
        label: tr_later!("You Won"),
        group: Group::Classic,
        note: tr_later!("The best part of a card game, without having to play it."),
        themes: &["redmond-vintage", "redmond-classic", "cupertino-vintage"],
        lines: 900,
        settings: &[
            SPEED,
            SIZE,
            // Translators: The one that people play cards on, and its color
            choice("table", tr_later!("furniture", "Table"), &TABLES),
            switch("trail", tr_later!("Leave trails"), true),
        ],
        make: |ask| Box::new(Cards::new(ask)),
    },
];

// Stars

struct Starfield {
    stars: Vec<([f32; 3], Color)>,
    light: Light,
    chance: Chance,
    has_warp: bool,
}

impl Starfield {
    fn new(ask: &Ask) -> Self {
        let mut chance = Chance::new(ask.seed);
        let count = (1700.0 * ask.number("amount")) as usize;
        let stars = (0..count)
            .map(|_| {
                let at = [
                    chance.range(-1.0, 1.0),
                    chance.range(-1.0, 1.0),
                    chance.range(0.02, 1.0),
                ];
                let warm = chance.one();
                let color = mix(hex(0x9dbdff), hex(0xffe0b8), smooth(0.2, 0.9, warm));
                (at, mix(color, [1.0; 3], 0.45))
            })
            .collect();
        Self {
            stars,
            light: Light::new(ask.size),
            chance,
            has_warp: ask.is("warp"),
        }
    }
}

impl Saver for Starfield {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        let step = now.step.min(0.25);
        // From time to time it gets really fast.
        let warp = match self.has_warp {
            true => smooth(0.80, 1.0, (now.time * 0.16 - 1.2).sin()),
            false => 0.0,
        };
        let speed = 0.13 + warp * 0.65;
        self.light.fade(0.0);
        let size = h.max(w * 0.6) * 0.55;
        let roll = (now.time * 0.05).sin() * 0.5;
        let (sin, cos) = roll.sin_cos();
        for (at, color) in &mut self.stars {
            let before = at[2] + 0.004 + speed * step * (1.0 + warp * 2.5);
            at[2] -= speed * step;
            if at[2] < 0.015 {
                *at = [
                    self.chance.range(-1.0, 1.0),
                    self.chance.range(-1.0, 1.0),
                    1.0,
                ];
                continue;
            }
            let (x, y) = (at[0] * cos - at[1] * sin, at[0] * sin + at[1] * cos);
            let on = |z: f32| (w / 2.0 + x / z * size, h / 2.0 + y / z * size);
            let (a, b) = (on(before), on(at[2]));
            let near = 1.0 - at[2];
            // They come out of the dark, so that none appears all at once.
            let much = (near * near * 5.0 + 0.35) * smooth(0.0, 0.12, near);
            self.light.line(a, b, scale(*color, much * 0.8));
            self.light.spot(
                b.0,
                b.1,
                h * (0.0019 + 0.0075 * near.powi(3)),
                scale(*color, much * 2.2),
            );
        }
        // Dust that is far behind all of them, and doesn't get closer
        let light = &self.light;
        sheet.shade(|x, y| {
            let (u, v) = ((x - w / 2.0) / h, (y - h / 2.0) / h);
            let (u, v) = (u * cos + v * sin, v * cos - u * sin);
            let dust = smooth(0.48, 0.95, rough(u * 1.6 + 7.0, v * 1.6 + 3.0, 4, 21));
            let other = smooth(0.50, 0.95, rough(u * 1.3 + 2.0, v * 1.3 + 9.0, 4, 22));
            let back = add(
                scale(hex(0x2c3f8c), dust * 0.55),
                hex(0x6a2c6e),
                other * 0.35,
            );
            let star =
                crate::noise::at((u * 480.0 + 2000.0) as i32, (v * 480.0 + 2000.0) as i32, 9);
            let back = add(back, [1.0; 3], smooth(0.9975, 1.0, star) * 0.35);
            add(back, Light::seen(light.at(x, y)), 1.0)
        });
    }
}

// Lines

struct Shape {
    points: Vec<[f32; 4]>,
    before: VecDeque<Vec<(f32, f32)>>,
    hue: f32,
}

struct Tangle {
    shapes: Vec<Shape>,
    is_round: bool,
    left: f32,
    tint: Tint,
    /// How many of each are seen
    trail: usize,
}

impl Tangle {
    fn new(ask: &Ask, is_round: bool) -> Self {
        let mut chance = Chance::new(ask.seed);
        let of = |id| ask.number(id) as usize;
        let usual = if is_round { 26.0 } else { 15.0 };
        let corners = of("corners");
        let shapes = (0..of("shapes"))
            .map(|i| Shape {
                points: (0..corners)
                    .map(|_| {
                        let mut way =
                            || chance.range(0.12, 0.34) * if chance.is(0.5) { 1.0 } else { -1.0 };
                        let (a, b) = (way(), way());
                        [chance.one(), chance.one(), a, b]
                    })
                    .collect(),
                before: VecDeque::new(),
                hue: i as f32 * 0.37 + 0.55,
            })
            .collect();
        Self {
            shapes,
            is_round,
            left: 0.5,
            tint: ask.tint(),
            trail: (usual * ask.number("trail")).max(3.0) as usize,
        }
    }
}

impl Saver for Tangle {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        self.left += now.step.min(0.5);
        sheet.clear([0.0; 3]);
        const STEP: f32 = 0.042;
        while self.left > STEP {
            self.left -= STEP;
            for shape in &mut self.shapes {
                for [x, y, dx, dy] in &mut shape.points {
                    for (at, way) in [(x, dx), (y, dy)] {
                        *at += *way * STEP;
                        if !(0.0..=1.0).contains(at) {
                            *way = -way.signum() * way.abs();
                            *at = at.clamp(0.0, 1.0);
                        }
                    }
                }
                let now = shape.points.iter().map(|p| (p[0], p[1])).collect();
                shape.before.push_back(now);
                if shape.before.len() > self.trail {
                    shape.before.pop_front();
                }
            }
        }
        // Between two steps, all of them move on a bit, so that it is smooth.
        let part = self.left / STEP;
        for shape in &self.shapes {
            let long = shape.before.len();
            for i in 1..long {
                let points: Vec<_> = (0..shape.points.len())
                    .map(|k| {
                        let (a, b) = (shape.before[i - 1][k], shape.before[i][k]);
                        (
                            (a.0 + (b.0 - a.0) * part) * w,
                            (a.1 + (b.1 - a.1) * part) * h,
                        )
                    })
                    .collect();
                let path = if self.is_round {
                    curve(&points, true)
                } else {
                    polygon(&points)
                };
                let t = (i as f32 - part + 1.0) / long as f32;
                let hue = shape.hue + now.time * 0.025 + t * 0.10;
                let color = self.tint.hsv(hue, 0.75, 1.0);
                let ink = Ink::plain(color, smooth(0.0, 1.0, t) * 0.95);
                if let Some(path) = path {
                    sheet.stroke(&path, &ink, h * 0.0022);
                }
            }
        }
    }
}

// Logos

struct Thing {
    at: [f32; 3],
    /// A letter, or 3 for all of them
    what: usize,
    /// How it turns
    turn: [f32; 3],
    shift: f32,
}

struct Flying {
    view: View,
    all: Vec<Thing>,
    letters: Vec<Mesh>,
    /// The same with fewer corners, for those far away
    simple: Vec<Mesh>,
    look: Look,
    chance: Chance,
}

/// How far away they come from
const FAR: f32 = 26.0;

fn a_place(chance: &mut Chance, far: f32) -> [f32; 3] {
    // Not right where one looks from
    let angle = chance.range(0.0, TAU);
    let side = chance.range(1.1, 7.5);
    [angle.cos() * side * 1.5, angle.sin() * side, -far]
}

impl Flying {
    fn new(ask: &Ask) -> Self {
        let mut chance = Chance::new(ask.seed);
        let what = ask.choice("what");
        let count = (34.0 * ask.number("amount")).ceil() as usize;
        let all = (0..count)
            .map(|i| Thing {
                at: a_place(&mut chance, FAR * (i as f32 + 0.5) / count as f32),
                what: match &*what {
                    "letters" => i % 3,
                    "logos" => 3,
                    _ => i % 4,
                },
                turn: [0.0; 3].map(|_: f32| chance.range(-0.7, 0.7)),
                shift: chance.range(0.0, 9.0),
            })
            .collect();
        let mut view = View::new(&ask.sheet(), 2);
        view.long = 1.5;
        view.look([0.0; 3], [0.0, 0.0, -1.0]);
        Self {
            view,
            all,
            letters: look::letters(3),
            simple: look::letters(1),
            look: Look::of(ask),
            chance,
        }
    }
}

impl Saver for Flying {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        for one in &mut self.all {
            one.at[2] += now.step.min(0.25) * 2.6;
            if one.at[2] > 0.5 {
                one.at = a_place(&mut self.chance, FAR);
            }
        }
        // What is behind others needs no colors then.
        self.all.sort_by(|a, b| b.at[2].total_cmp(&a.at[2]));
        self.view.clear(|x, y| {
            let far = (x - 0.5).hypot(y - 0.5);
            mix(hex(0x12142c), hex(0x020207), smooth(0.0, 0.6, far))
        });
        let middles = look::middles();
        for Thing {
            at,
            what,
            turn,
            shift,
        } in &self.all
        {
            let t = now.time + shift * 7.0;
            let place = Place::at(*at)
                .turn(1, (t * 0.5).sin() * 0.6 + turn[1] * t * 0.5)
                .turn(0, (t * 0.37).sin() * 0.35)
                .turn(2, turn[2] * 0.5);
            // They come out of the dark.
            let seen = smooth(FAR, FAR * 0.55, -at[2]);
            let letters = match -at[2] < FAR * 0.3 {
                true => &self.letters,
                false => &self.simple,
            };
            for (i, letter) in letters.iter().enumerate() {
                if *what < 3 && i != *what {
                    continue;
                }
                let place = match what {
                    3 => place.all(1.15),
                    _ => place.then(Place::at([-middles[i], 0.0, 0.0])),
                };
                let look = &self.look;
                self.view.draw(&letter.clone().placed(&place), |hit| {
                    mix(hex(0x0b0d20), look.color(hit, i), seen)
                });
            }
        }
        self.view.onto(sheet);
    }
}

// Bubbles

struct Bubble {
    at: (f32, f32),
    way: (f32, f32),
    r: f32,
    hue: f32,
}

struct Bubbles {
    wall: tiny_skia::Pixmap,
    all: Vec<Bubble>,
}

impl Bubbles {
    fn new(ask: &Ask) -> Self {
        let mut chance = Chance::new(ask.seed);
        let (w, h) = (ask.wide(), ask.high());
        let count = (11.0 * ask.number("amount")).ceil() as usize;
        let large = h.min(w) * ask.number("size");
        let all = (0..count)
            .map(|_| {
                let r = large * chance.range(0.06, 0.155);
                let angle = chance.range(0.0, TAU);
                let speed = h * chance.range(0.05, 0.11);
                Bubble {
                    at: (
                        chance.range(r, (w - r).max(r + 1.0)),
                        chance.range(r, (h - r).max(r + 1.0)),
                    ),
                    way: (angle.cos() * speed, angle.sin() * speed),
                    r,
                    hue: chance.one(),
                }
            })
            .collect();
        Self {
            wall: ask.wall(),
            all,
        }
    }
}

impl Saver for Bubbles {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        let step = now.step.min(0.1);
        for i in 0..self.all.len() {
            let b = &mut self.all[i];
            (b.at.0, b.at.1) = (b.at.0 + b.way.0 * step, b.at.1 + b.way.1 * step);
            if b.at.0 < b.r || b.at.0 > w - b.r {
                b.way.0 = if b.at.0 < b.r {
                    b.way.0.abs()
                } else {
                    -b.way.0.abs()
                };
            }
            if b.at.1 < b.r || b.at.1 > h - b.r {
                b.way.1 = if b.at.1 < b.r {
                    b.way.1.abs()
                } else {
                    -b.way.1.abs()
                };
            }
            // Two that touch give each other what they have in that direction.
            for j in 0..i {
                let (left, right) = self.all.split_at_mut(i);
                let (a, b) = (&mut left[j], &mut right[0]);
                let (dx, dy) = (b.at.0 - a.at.0, b.at.1 - a.at.1);
                let far = dx.hypot(dy).max(0.01);
                let (nx, ny) = (dx / far, dy / far);
                let to = (b.way.0 - a.way.0) * nx + (b.way.1 - a.way.1) * ny;
                if far < a.r + b.r && to < 0.0 {
                    (a.way.0, a.way.1) = (a.way.0 + to * nx, a.way.1 + to * ny);
                    (b.way.0, b.way.1) = (b.way.0 - to * nx, b.way.1 - to * ny);
                }
            }
        }
        let data = self.wall.data();
        let (wide, high) = (self.wall.width() as usize, self.wall.height() as usize);
        let wall = |x: f32, y: f32| -> Color {
            let (x, y) = (
                (x.max(0.0) as usize).min(wide - 1),
                (y.max(0.0) as usize).min(high - 1),
            );
            let i = (y * wide + x) * 4;
            [0, 1, 2].map(|k| f32::from(data[i + k]) / 255.0)
        };
        let all = &self.all;
        sheet.shade(|x, y| {
            let mut color = scale(wall(x, y), 0.94);
            for b in all {
                let (dx, dy) = ((x - b.at.0) / b.r, (y - b.at.1) / b.r);
                let far = dx * dx + dy * dy;
                if far < 1.15 {
                    // A soft shadow below it
                    let sy = dy - 0.06;
                    color = scale(color, 1.0 - 0.12 * smooth(1.14, 0.9, dx * dx + sy * sy));
                }
                if far >= 1.0 {
                    continue;
                }
                let far = far.sqrt();
                let z = (1.0 - far * far).sqrt();
                // Only the rim bends what is behind.
                let bend = 1.0 - far.powi(6) * 0.45;
                let behind = wall(b.at.0 + dx * b.r * bend, b.at.1 + dy * b.r * bend);
                let rim = far.powi(5);
                let thick = b.hue
                    + z * 1.4
                    + dy * 0.35
                    + (now.time * 0.25 + dx * 2.2 + b.hue * 9.0).sin() * 0.14;
                let film = hsv(thick, 0.55, 1.0);
                let mut here = mix(behind, film, 0.10 + rim * 0.50);
                here = add(here, film, rim * 0.16 + 0.03);
                let shine = |x: f32, y: f32, size: f32| {
                    smooth(size, size * 0.3, (dx - x).hypot((dy - y) * 1.5))
                };
                here = add(
                    here,
                    [1.0; 3],
                    shine(-0.42, -0.50, 0.26) * 0.75 + shine(0.48, 0.55, 0.20) * 0.25,
                );
                color = mix(color, here, smooth(1.0, 1.0 - 2.5 / b.r, far));
            }
            color
        });
    }
}

// Flurry

struct Flurry {
    light: Light,
    /// X, Y and how they move, how old, and which stream
    sparks: Vec<([f32; 4], f32, usize)>,
    chance: Chance,
    shift: f32,
    left: f32,
    streams: usize,
    tint: Tint,
}

impl Flurry {
    fn new(ask: &Ask) -> Self {
        let mut chance = Chance::new(ask.seed);
        Self {
            light: Light::new(ask.size),
            sparks: Vec::new(),
            shift: chance.range(0.0, 1000.0),
            chance,
            left: 0.0,
            streams: ask.number("streams") as usize,
            tint: ask.tint(),
        }
    }
}

impl Saver for Flurry {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        self.left = (self.left + now.step).min(0.12);
        const STEP: f32 = 1.0 / 60.0;
        let t = now.time + self.shift;
        let star = ((t * 0.31).sin() * 0.42, (t * 0.43 + 1.0).sin() * 0.26);
        while self.left > 0.0 {
            self.left -= STEP;
            self.light.fade(0.945);
            for stream in 0..self.streams {
                let phase = stream as f32 / self.streams as f32 * TAU;
                let angle = phase + t * 0.9 + (t * 0.37 + phase).sin() * 1.5;
                let far = 0.05 + 0.03 * (t * 1.3 + phase * 2.0).sin();
                for _ in 0..66 / self.streams.max(3) {
                    let c = &mut self.chance;
                    let out = angle + c.range(-0.14, 0.14);
                    let speed = c.range(0.35, 0.62);
                    let at = (star.0 + angle.cos() * far, star.1 + angle.sin() * far);
                    self.sparks.push((
                        [at.0, at.1, out.cos() * speed, out.sin() * speed],
                        0.0,
                        stream,
                    ));
                }
            }
            for ([x, y, dx, dy], age, stream) in &mut self.sparks {
                // Each stream pulls the sparks of others around it.
                let phase = *stream as f32 * 1.7;
                let pull = (
                    (t * 0.7 + phase).sin() * 0.5,
                    (t * 0.9 + phase).cos() * 0.33,
                );
                let (px, py) = (pull.0 - *x, pull.1 - *y);
                let near = 0.35 / (px * px + py * py + 0.07);
                let turn = soft(*x * 3.0 + phase, *y * 3.0 + t * 0.3, 9) * 2.0 - 1.0;
                *dx += (px * near - *dy * turn * 3.2) * STEP;
                *dy += (py * near + *dx * turn * 3.2) * STEP;
                (*dx, *dy) = (*dx * 0.992, *dy * 0.992);
                let from = (*x, *y);
                (*x, *y) = (*x + *dx * STEP, *y + *dy * STEP);
                *age += STEP;
                let hue = t * 0.022 + *stream as f32 * 0.055 + *age * 0.07;
                let color = scale(
                    self.tint.hsv(hue, 0.72, 1.0),
                    0.20 * (1.0 - *age / 2.3).max(0.0),
                );
                let to = |x: f32, y: f32| (w / 2.0 + x * h, h / 2.0 + y * h);
                self.light.line(to(from.0, from.1), to(*x, *y), color);
            }
            self.sparks.retain(|s| s.1 < 2.3);
            self.light.spot(
                w / 2.0 + star.0 * h,
                h / 2.0 + star.1 * h,
                h * 0.07,
                scale(self.tint.hsv(t * 0.022, 0.5, 1.0), 0.07),
            );
        }
        self.light.onto(sheet);
    }
}

// Rain

struct Drop {
    at: f32,
    speed: f32,
    long: f32,
    seed: u32,
}

struct Rain {
    /// How much of each pixel a character covers
    glyphs: Vec<Vec<f32>>,
    /// The same, but soft, for the light around them
    glows: Vec<Vec<f32>>,
    tint: Tint,
    is_rainbow: bool,
    wide: usize,
    high: usize,
    drops: Vec<Vec<Drop>>,
    chance: Chance,
}

impl Rain {
    fn new(ask: &Ask) -> Self {
        let mut chance = Chance::new(ask.seed);
        let high = (ask.size.1.min(ask.size.0 * 2) as f32 / 38.0 * ask.number("size")) as usize;
        let high = high.max(6);
        let wide = (high as f32 * 0.72).round() as usize;
        let glyphs: Vec<Vec<f32>> = "0123456789ABCDEFGHJKLMNPRSTUVXYZ:+*=<>$#%&?;/{}[]~"
            .chars()
            .map(|c| {
                let mut sheet = Sheet::new(wide as u32, high as u32);
                if let Some(path) = text::centered(&c.to_string(), Font::Mono, high as f32 * 0.88) {
                    // They are mirrored, so nobody tries to read them.
                    let to = Transform::from_row(
                        -1.0,
                        0.0,
                        0.0,
                        1.0,
                        wide as f32 / 2.0,
                        high as f32 / 2.0,
                    );
                    sheet.place(&path, &Ink::plain([1.0; 3], 1.0), to);
                }
                sheet
                    .map
                    .data()
                    .chunks(4)
                    .map(|p| f32::from(p[0]) / 255.0)
                    .collect()
            })
            .collect();
        let glows = glyphs.iter().map(|g| glow(g, wide, high)).collect();
        let columns = ask.size.0 as usize / wide + 1;
        let lines = ask.high() / high as f32;
        let drops = (0..columns)
            .map(|_| {
                (0..2)
                    .map(|_| drop_from(&mut chance, lines, true))
                    .collect()
            })
            .collect();
        Self {
            glyphs,
            glows,
            tint: ask.tint(),
            is_rainbow: ask.choice("color") == "changing",
            wide,
            high,
            drops,
            chance,
        }
    }
}

/// Light around a character. It ends where the next one begins, so it is none there.
fn glow(glyph: &[f32], wide: usize, high: usize) -> Vec<f32> {
    let r = (high as f32 * 0.16).max(1.0);
    let reach = (r * 2.0) as isize;
    let of = |x: usize, y: usize| {
        let (mut sum, mut all) = (0.0, 0.0);
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let share = (-((dx * dx + dy * dy) as f32) / (r * r)).exp();
                all += share;
                let (x, y) = (x as isize + dx, y as isize + dy);
                let is_in = (0..wide as isize).contains(&x) && (0..high as isize).contains(&y);
                if is_in {
                    sum += glyph[y as usize * wide + x as usize] * share;
                }
            }
        }
        sum / all
    };
    (0..wide * high).map(|i| of(i % wide, i / wide)).collect()
}

fn drop_from(chance: &mut Chance, lines: f32, is_first: bool) -> Drop {
    Drop {
        at: if is_first {
            chance.range(-lines * 1.2, lines)
        } else {
            chance.range(-lines * 0.9, 0.0)
        },
        speed: chance.range(6.0, 19.0),
        long: chance.range(9.0, 30.0),
        seed: chance.below(1 << 20) as u32,
    }
}

impl Saver for Rain {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let lines = sheet.height() / self.high as f32;
        for column in &mut self.drops {
            for one in column {
                one.at += one.speed * now.step.min(0.5);
                if one.at - one.long > lines {
                    *one = drop_from(&mut self.chance, lines, false);
                }
            }
        }
        let (glyphs, glows) = (&self.glyphs, &self.glows);
        let (drops, wide, high) = (&self.drops, self.wide, self.high);
        let (tint, is_rainbow) = (self.tint, self.is_rainbow);
        let time = now.time;
        sheet.shade(|x, y| {
            let (x, y) = (x as usize, y as usize);
            let (column, line) = (x / wide, y / high);
            let (mut much, mut head) = (0.0f32, 0.0f32);
            let mut which = 0;
            for one in &drops[column.min(drops.len() - 1)] {
                let behind = one.at.floor() - line as f32;
                if behind >= 0.0 && behind < one.long {
                    let here = 1.0 - behind / one.long;
                    if here > much {
                        much = here;
                        // Some of them change all the time.
                        let quick = crate::noise::at(column as i32, line as i32, 77) * 3.0;
                        let change = (time * quick + quick * 9.0) as i32;
                        let pick = crate::noise::at(line as i32, change, one.seed);
                        which = (pick * glyphs.len() as f32) as usize;
                    }
                    head = head.max(smooth(1.5, 0.0, behind));
                }
            }
            if much == 0.0 {
                return [0.0; 3];
            }
            let which = which.min(glyphs.len() - 1);
            let i = (y % high) * wide + x % wide;
            let (ink, glow) = (glyphs[which][i], glows[which][i]);
            let hue = match is_rainbow {
                true => column as f32 * 0.013 + time * 0.02,
                false => 0.0,
            };
            let bright = tint.hsv(hue, 0.84, 1.0);
            let much = much.powf(1.3);
            let color = mix(
                scale(bright, 0.10 + 0.90 * much),
                mix(bright, [1.0; 3], 0.85),
                head,
            );
            add(scale(color, ink), bright, glow * (much * 0.55 + head * 1.1))
        });
    }
}

// Life

struct Life {
    wide: usize,
    high: usize,
    size: f32,
    /// How old each one is, or 0
    cells: Vec<u16>,
    /// How much is left of each one to see
    seen: Vec<f32>,
    left: f32,
    /// How many there were, to find out when nothing happens anymore
    counts: VecDeque<usize>,
    round: u32,
    chance: Chance,
    tint: Tint,
}

impl Life {
    fn new(ask: &Ask) -> Self {
        let high = (64.0 / ask.number("size")) as usize;
        let high = high.min(ask.size.1 as usize / 3).max(4);
        let size = ask.high() / high as f32;
        let wide = ((ask.wide() / size).ceil() as usize).max(4);
        let mut life = Self {
            wide,
            high,
            size,
            cells: vec![0; wide * high],
            seen: vec![0.0; wide * high],
            left: 0.0,
            counts: VecDeque::new(),
            round: 0,
            chance: Chance::new(ask.seed),
            tint: ask.tint(),
        };
        life.seed();
        life
    }

    fn seed(&mut self) {
        self.round += 1;
        self.counts.clear();
        let c = &mut self.chance;
        let shift = c.range(0.0, 99.0);
        for (i, cell) in self.cells.iter_mut().enumerate() {
            // Only in some places, so that there is room to grow
            let (x, y) = ((i % self.wide) as f32, (i / self.wide) as f32);
            let much = smooth(0.45, 0.75, soft(x / 11.0 + shift, y / 11.0, 4)) * 0.62;
            *cell = u16::from(c.is(much));
        }
    }

    fn go(&mut self) {
        let (w, h) = (self.wide, self.high);
        let old = self.cells.clone();
        for y in 0..h {
            for x in 0..w {
                let mut around = 0;
                for dy in [h - 1, 0, 1] {
                    for dx in [w - 1, 0, 1] {
                        let is_self = dx == 0 && dy == 0;
                        let there = old[(y + dy) % h * w + (x + dx) % w];
                        around += u8::from(!is_self && there > 0);
                    }
                }
                let cell = &mut self.cells[y * w + x];
                *cell = match (*cell > 0, around) {
                    (true, 2 | 3) => cell.saturating_add(1),
                    (false, 3) => 1,
                    _ => 0,
                };
            }
        }
        let count = self.cells.iter().filter(|c| **c > 0).count();
        self.counts.push_back(count);
        if self.counts.len() > 90 {
            self.counts.pop_front();
            let (min, max) = (self.counts.iter().min(), self.counts.iter().max());
            let is_still = max.zip(min).is_some_and(|(a, b)| a - b <= 6);
            if is_still || count < w * h / 400 {
                self.seed();
            }
        }
    }
}

impl Saver for Life {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        self.left = (self.left + now.step).min(0.5);
        while self.left > 0.085 {
            self.left -= 0.085;
            self.go();
        }
        let gone = (-now.step * 3.2).exp();
        for (seen, cell) in self.seen.iter_mut().zip(&self.cells) {
            *seen = if *cell > 0 {
                (*seen + now.step * 9.0).min(1.0)
            } else {
                *seen * gone
            };
        }
        let (size, wide, high) = (self.size, self.wide, self.high);
        let (cells, seen, hue) = (&self.cells, &self.seen, self.round as f32 * 0.21 + 0.42);
        let tint = self.tint;
        sheet.shade(|x, y| {
            let (cx, cy) = (
                ((x / size) as usize).min(wide - 1),
                ((y / size) as usize).min(high - 1),
            );
            let i = cy * wide + cx;
            let (dx, dy) = (
                (x / size - cx as f32 - 0.5).abs(),
                (y / size - cy as f32 - 0.5).abs(),
            );
            // Squares with round corners
            let corner = (dx - 0.24).max(0.0).hypot((dy - 0.24).max(0.0));
            let inside = smooth(0.22, 0.22 - 1.3 / size, corner);
            let back = hex(0x0a0b14);
            let dark = mix(back, hex(0x151726), inside);
            let age = (f32::from(cells[i]) / 40.0).min(1.0);
            let young = tint.hsv(hue, 0.55, 1.0);
            let old = tint.hsv(hue + 0.28, 0.80, 0.80);
            let color = match cells[i] > 0 {
                true => mix(young, old, age.sqrt()),
                false => tint.hsv(hue + 0.34, 0.85, 0.55),
            };
            mix(dark, color, inside * seen[i])
        });
    }
}

// The attractor

struct Attractor {
    light: Light,
    /// From one shape to another
    from: [f32; 4],
    to: [f32; 4],
    part: f32,
    hue: f32,
    chance: Chance,
    tint: Tint,
}

/// Those that look good
const FORMS: [[f32; 4]; 8] = [
    [-1.4, 1.6, 1.0, 0.7],
    [1.7, 1.7, 0.6, 1.2],
    [-1.7, 1.3, -0.1, -1.2],
    [-1.7, 1.8, -1.9, -0.4],
    [1.5, -1.8, 1.6, 0.9],
    [-1.8, -2.0, -0.5, -0.9],
    [1.1, -1.32, -1.03, 1.54],
    [-1.25, -1.25, -1.82, -1.91],
];

fn part_of(from: &[f32; 4], to: &[f32; 4], t: f32) -> [f32; 4] {
    [0, 1, 2, 3].map(|i| from[i] + (to[i] - from[i]) * t)
}

fn jump([a, b, c, d]: [f32; 4], (x, y): (f32, f32)) -> (f32, f32) {
    (
        (a * y).sin() + c * (a * x).cos(),
        (b * x).sin() + d * (b * y).cos(),
    )
}

/// In some forms, all points end in the same few places, and there is nothing to see.
fn is_wild(form: [f32; 4]) -> bool {
    let mut at = (0.1, 0.1);
    let mut seen = [false; 32 * 32];
    for i in 0..1500 {
        at = jump(form, at);
        if i > 300 {
            let of = |v: f32| (((v + 3.0) / 6.0 * 32.0) as usize).min(31);
            seen[of(at.1) * 32 + of(at.0)] = true;
        }
    }
    seen.iter().filter(|s| **s).count() > 110
}

/// A form that one can get to without that happening on the way
fn next_form(chance: &mut Chance, from: &[f32; 4]) -> [f32; 4] {
    for _ in 0..40 {
        let near = *chance.pick(&FORMS);
        let to = near.map(|v| v + chance.range(-0.25, 0.25));
        if to != *from && (1..=10).all(|i| is_wild(part_of(from, &to, i as f32 / 10.0))) {
            return to;
        }
    }
    from.map(|v| v + chance.range(-0.03, 0.03))
}

impl Attractor {
    fn new(ask: &Ask) -> Self {
        let mut chance = Chance::new(ask.seed);
        let from = *chance.pick(&FORMS);
        Self {
            light: Light::new(ask.size),
            from,
            to: next_form(&mut chance, &from),
            part: 0.0,
            hue: chance.one(),
            chance,
            tint: ask.tint(),
        }
    }
}

impl Saver for Attractor {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        let step = now.step.min(0.25);
        self.part += step / 22.0;
        if self.part > 1.0 {
            (self.from, self.part) = (self.to, 0.0);
            self.to = next_form(&mut self.chance, &self.from);
        }
        let t = smooth(0.15, 1.0, self.part);
        let form = part_of(&self.from, &self.to, t);
        self.light.fade((-step * 3.0).exp());
        let size = h.min(w) * 0.205;
        let spin = now.time * 0.03;
        let (sin, cos) = spin.sin_cos();
        // As much light on a small picture as on a large one
        let much = (h * w / 1.0e6) * 0.055;
        let count = 90_000;
        let (mut x, mut y) = (self.chance.range(-0.5, 0.5), self.chance.range(-0.5, 0.5));
        let base = self.hue + now.time * 0.006;
        let inks = [0, 1, 2, 3, 4, 5, 6, 7].map(|i| {
            let color = self.tint.hsv(base + i as f32 * 0.055, 0.62, 1.0);
            scale(color, much * (step * 60.0).min(4.0))
        });
        for i in 0..count {
            let before = (x, y);
            (x, y) = jump(form, (x, y));
            if i < 20 {
                continue;
            }
            let far = ((x - before.0).hypot(y - before.1) * 2.2) as usize;
            let (px, py) = (x * cos - y * sin, x * sin + y * cos);
            self.light.dot(
                w / 2.0 + px * size * 1.15,
                h / 2.0 + py * size,
                inks[far.min(7)],
            );
        }
        self.light.onto(sheet);
    }
}

// Fireworks

struct Rocket {
    at: (f32, f32),
    way: (f32, f32),
    fuse: f32,
}

struct Spark {
    at: (f32, f32),
    way: (f32, f32),
    color: Color,
    age: f32,
    life: f32,
    twinkles: bool,
}

struct Fireworks {
    light: Light,
    rockets: Vec<Rocket>,
    sparks: Vec<Spark>,
    wait: f32,
    chance: Chance,
    /// Where it was bright a moment ago
    flash: ((f32, f32), Color, f32),
    often: f32,
    tint: Tint,
}

impl Fireworks {
    fn new(ask: &Ask) -> Self {
        Self {
            light: Light::new(ask.size),
            rockets: Vec::new(),
            sparks: Vec::new(),
            wait: 0.0,
            chance: Chance::new(ask.seed),
            flash: ((0.0, 0.0), [0.0; 3], 0.0),
            often: ask.number("amount"),
            tint: ask.tint(),
        }
    }

    fn burst(&mut self, at: (f32, f32)) {
        let tint = self.tint;
        let c = &mut self.chance;
        let hue = c.one();
        let one = tint.hsv(hue, 0.80, 1.0);
        let two = tint.hsv(hue + c.range(0.15, 0.5), 0.75, 1.0);
        let gold = match tint {
            Tint::All => hex(0xffb950),
            _ => one,
        };
        // A ball, one in another, a willow, one that crackles, a ring around a ball, a palm, a heart
        let kind = [0, 0, 1, 1, 2, 2, 3, 4, 4, 5, 6][c.below(11)];
        let count = match kind {
            5 => 190,
            6 => 130,
            _ => 300,
        };
        let size = c.range(0.36, 0.62);
        let (tilt, turn) = (c.range(0.2, 0.5), c.range(-0.6, 0.6));
        let (sin, cos) = turn.sin_cos();
        let arms: [f32; 9] = [0.0; 9].map(|_: f32| c.range(-0.12, 0.12));
        for i in 0..count {
            // Spread evenly over a ball, which is why there are more at its edge
            let up = 1.0 - 2.0 * (i as f32 + 0.5) / count as f32;
            let angle = i as f32 * 2.399_963;
            let flat = (1.0 - up * up).sqrt();
            let uneven = c.range(0.94, 1.03);
            let mut way = (angle.cos() * flat * uneven, up * uneven);
            let (mut color, mut life) = (one, c.range(1.9, 2.7));
            match kind {
                1 if i % 3 == 0 => {
                    way = (way.0 * 0.48, way.1 * 0.48);
                    color = two;
                }
                2 => (color, life) = (gold, c.range(2.8, 4.0)),
                4 if i % 3 == 0 => {
                    // The ring
                    let angle = i as f32 / count as f32 * TAU;
                    let (x, y) = (angle.cos() * 1.25, angle.sin() * 1.25 * tilt);
                    way = (x * cos - y * sin, x * sin + y * cos);
                    color = two;
                }
                4 => way = (way.0 * 0.6, way.1 * 0.6),
                5 => {
                    // A few thick arms
                    let arm = i % 9;
                    let angle = arm as f32 / 9.0 * TAU + arms[arm] + c.range(-0.05, 0.05);
                    let far = c.range(0.55, 1.1);
                    way = (angle.cos() * far, angle.sin() * far);
                    (color, life) = (gold, c.range(2.0, 3.0));
                }
                6 => {
                    let angle = i as f32 / count as f32 * TAU;
                    let (s, k) = angle.sin_cos();
                    let y = 13.0 * k
                        - 5.0 * (2.0 * angle).cos()
                        - 2.0 * (3.0 * angle).cos()
                        - (4.0 * angle).cos();
                    way = (16.0 * s.powi(3) / 17.0, -y / 17.0);
                }
                _ => {}
            }
            self.sparks.push(Spark {
                at,
                way: (way.0 * size, way.1 * size),
                color,
                age: 0.0,
                life,
                twinkles: kind == 3,
            });
        }
        self.flash = (at, mix(one, [1.0; 3], 0.3), 1.0);
    }
}

impl Saver for Fireworks {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        let wide = w / h;
        let shore = 0.80;
        let mut more = now.step.min(0.2);
        while more > 0.0 {
            let step = more.min(1.0 / 60.0);
            more -= 1.0 / 60.0;
            self.light.fade((-step * 2.1).exp());
            self.wait -= step;
            if self.wait < 0.0 {
                let c = &mut self.chance;
                self.wait = if c.is(0.35) { 0.10 } else { c.range(0.5, 1.5) } / self.often;
                self.rockets.push(Rocket {
                    at: (c.range(0.15, 0.85) * wide, shore),
                    way: (c.range(-0.07, 0.07), -c.range(0.70, 0.95)),
                    fuse: c.range(0.85, 1.15),
                });
            }
            let mut bursts = Vec::new();
            for rocket in &mut self.rockets {
                rocket.fuse -= step;
                rocket.way.1 += step * 0.45;
                let from = rocket.at;
                rocket.at = (from.0 + rocket.way.0 * step, from.1 + rocket.way.1 * step);
                let gold = scale(hex(0xffd59a), 0.5);
                self.light.line(
                    (from.0 * h, from.1 * h),
                    (rocket.at.0 * h, rocket.at.1 * h),
                    gold,
                );
                if rocket.fuse < 0.0 {
                    bursts.push(rocket.at);
                }
            }
            self.rockets.retain(|r| r.fuse >= 0.0);
            bursts.into_iter().for_each(|at| self.burst(at));
            for spark in &mut self.sparks {
                spark.age += step;
                let slow = (-step * 1.35).exp();
                spark.way = (spark.way.0 * slow, spark.way.1 * slow + step * 0.12);
                let from = spark.at;
                spark.at = (from.0 + spark.way.0 * step, from.1 + spark.way.1 * step);
                let old = (spark.age / spark.life).min(1.0);
                let mut much = (1.0 - old * old) * 0.85;
                if spark.twinkles && spark.age > spark.life * 0.4 {
                    much *= if self.chance.is(0.25) { 4.0 } else { 0.1 };
                }
                let color = mix([1.0; 3], spark.color, smooth(0.0, 0.25, spark.age));
                self.light.line(
                    (from.0 * h, from.1 * h),
                    (spark.at.0 * h, spark.at.1 * h),
                    scale(color, much),
                );
                // Each is a small ball of light, and not only a line.
                let r = h * 0.0030 * (1.0 - old * 0.5);
                let (x, y) = (spark.at.0 * h, spark.at.1 * h);
                self.light.spot(x, y, r, scale(color, much * 0.55));
            }
            self.sparks.retain(|s| s.age < s.life);
            self.flash.2 *= (-step * 3.0).exp();
        }
        let light = &self.light;
        let (at, color, much) = self.flash;
        let flash = scale(color, much * 0.05);
        let time = now.time;
        sheet.shade(|x, y| {
            let v = y / h;
            let u = x / h;
            let land =
                shore - 0.018 - 0.045 * soft(u * 2.6, 3.0, 5) - 0.014 * soft(u * 17.0, 1.0, 6);
            let sky = mix(hex(0x03040d), hex(0x121a38), smooth(0.0, shore, v));
            if v < land {
                let star = crate::noise::at((x / h * 520.0) as i32, (v * 520.0) as i32, 3);
                let sky = add(sky, [1.0; 3], smooth(0.9982, 1.0, star) * 0.5 * (1.0 - v));
                // The smoke and the air around it
                let near = (-((u - at.0).powi(2) + (v - at.1).powi(2)) * 22.0).exp();
                let sky = add(sky, color, near * much * 0.30);
                return add(add(sky, flash, 1.0), Light::seen(light.at(x, y)), 1.0);
            }
            if v < shore {
                // Some windows on the other side
                let lamp = crate::noise::at((u * 190.0) as i32, (v * 190.0) as i32, 12);
                let is_on = lamp > 0.975 && v > land + 0.008;
                return add(
                    add(hex(0x020309), flash, 0.5),
                    hex(0xffc46b),
                    if is_on { 0.6 } else { 0.0 },
                );
            }
            // The water has all of it again, upside down and broken.
            let deep = (v - shore) / (1.0 - shore);
            let wave = soft(u * 5.0, deep.sqrt() * 42.0 - time * 1.1, 21) - 0.5;
            let up = (shore - (v - shore) * 2.6) * h;
            let seen =
                Light::seen(light.at(x + wave * h * 0.035 * (0.3 + deep), up + wave * h * 0.03));
            let water = mix(hex(0x0d1430), hex(0x02030a), deep);
            add(add(water, flash, 0.8), seen, 0.95 - deep * 0.45)
        });
    }
}

// Cards

struct Card {
    at: (f32, f32),
    way: (f32, f32),
    which: usize,
}

struct Cards {
    /// Each card once, drawn in advance
    faces: Vec<tiny_skia::Pixmap>,
    flying: Vec<Card>,
    order: Vec<usize>,
    wait: f32,
    chance: Chance,
    is_new: bool,
    left: f32,
    table: (Color, Color),
    /// What is below all cards, if they leave nothing behind
    clean: Option<tiny_skia::Pixmap>,
}

/// In the middle, and 1 high
fn suit(which: usize) -> Option<tiny_skia::Path> {
    let mut path = PathBuilder::new();
    match which {
        0 => {
            path.move_to(0.0, 0.5);
            path.cubic_to(-0.15, 0.25, -0.5, 0.05, -0.5, -0.2);
            path.cubic_to(-0.5, -0.5, -0.08, -0.55, 0.0, -0.22);
            path.cubic_to(0.08, -0.55, 0.5, -0.5, 0.5, -0.2);
            path.cubic_to(0.5, 0.05, 0.15, 0.25, 0.0, 0.5);
        }
        1 => {
            path.move_to(0.0, -0.55);
            path.quad_to(0.14, -0.2, 0.40, 0.0);
            path.quad_to(0.14, 0.2, 0.0, 0.55);
            path.quad_to(-0.14, 0.2, -0.40, 0.0);
            path.quad_to(-0.14, -0.2, 0.0, -0.55);
        }
        2 => {
            path.move_to(0.0, -0.5);
            path.cubic_to(0.12, -0.25, 0.48, -0.05, 0.48, 0.17);
            path.cubic_to(0.48, 0.42, 0.10, 0.42, 0.05, 0.18);
            path.quad_to(0.06, 0.42, 0.18, 0.5);
            path.line_to(-0.18, 0.5);
            path.quad_to(-0.06, 0.42, -0.05, 0.18);
            path.cubic_to(-0.10, 0.42, -0.48, 0.42, -0.48, 0.17);
            path.cubic_to(-0.48, -0.05, -0.12, -0.25, 0.0, -0.5);
        }
        _ => {
            for (x, y) in [(0.0, -0.26), (-0.25, 0.10), (0.25, 0.10)] {
                path.push_circle(x, y, 0.23);
            }
            path.move_to(0.0, -0.1);
            path.quad_to(0.05, 0.40, 0.18, 0.5);
            path.line_to(-0.18, 0.5);
            path.quad_to(-0.05, 0.40, 0.0, -0.1);
        }
    }
    path.close();
    path.finish()
}

fn face(which: usize, wide: f32) -> tiny_skia::Pixmap {
    let high = wide * 1.42;
    let mut sheet = Sheet::new(wide.ceil() as u32 + 1, high.ceil() as u32 + 1);
    sheet.map.fill(tiny_skia::Color::TRANSPARENT);
    let (kind, number) = (which / 13, which % 13);
    let color = if kind < 2 {
        hex(0xd02030)
    } else {
        hex(0x1b1d22)
    };
    if let Some(path) = rounded(0.5, 0.5, wide - 1.0, high - 1.0, wide * 0.07) {
        sheet.fill(&path, &Ink::plain(hex(0xfdfdfb), 1.0));
        sheet.stroke(
            &path,
            &Ink::plain(hex(0x30343c), 1.0),
            (wide * 0.012).max(1.0),
        );
    }
    let name = [
        "A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K",
    ][number];
    let ink = Ink::plain(color, 1.0);
    for turn in [0.0, PI] {
        let (x, y) = (wide / 2.0, high / 2.0);
        let to = put(x, y, turn, 1.0);
        if let Some(path) = text::centered(name, Font::Round, wide * 0.25) {
            sheet.place(&path, &ink, to.pre_translate(-wide * 0.35, -high * 0.385));
        }
        if let Some(path) = suit(kind) {
            sheet.place(
                &path,
                &ink,
                to.pre_translate(-wide * 0.35, -high * 0.245)
                    .pre_scale(wide * 0.15, wide * 0.15),
            );
        }
    }
    if let Some(path) = suit(kind) {
        let size = if number > 9 { 0.34 } else { 0.50 };
        sheet.place(&path, &ink, put(wide / 2.0, high / 2.0, 0.0, wide * size));
    }
    if number > 9 {
        let (x, y, w, h) = (wide * 0.24, high * 0.15, wide * 0.52, high * 0.70);
        if let Some(path) = rounded(x, y, w, h, wide * 0.03) {
            sheet.stroke(&path, &Ink::plain(color, 0.8), (wide * 0.012).max(1.0));
        }
        // A crown, as there is not much space for a face
        let (cx, cy, s) = (wide / 2.0, high * 0.27, wide * 0.15);
        let crown = [
            (-1.0, 0.6),
            (-1.0, -0.4),
            (-0.5, 0.1),
            (0.0, -0.7),
            (0.5, 0.1),
            (1.0, -0.4),
            (1.0, 0.6),
        ];
        for side in [1.0, -1.0] {
            let to =
                |(x, y): (f32, f32)| (cx + x * s, high / 2.0 + side * (cy + y * s - high / 2.0));
            if let Some(path) = polygon(&crown.map(to)) {
                sheet.fill(&path, &Ink::plain(hex(0xe8b422), 1.0));
                sheet.stroke(&path, &ink, (wide * 0.01).max(0.8));
            }
        }
    }
    sheet.map
}

impl Cards {
    fn new(ask: &Ask) -> Self {
        let size = ask.number("size");
        let wide = (ask.high() * 0.165 * size).min(ask.wide() * 0.2).max(4.0);
        // Those of the game, or our simple ones
        let high = (wide * 384.0 / 284.0).round();
        let of = |i: usize| {
            let suit = ["hearts", "diamonds", "spades", "clubs"][i / 13];
            let rank = [
                "a", "2", "3", "4", "5", "6", "7", "8", "9", "10", "j", "q", "k",
            ][i % 13];
            let own = ask.piece(&format!("card:{suit}-{rank}"), high);
            own.unwrap_or_else(|| face(i, wide))
        };
        let table = match &*ask.choice("table") {
            "blue" => (0x1f66b8, 0x0b2c5e),
            "red" => (0xa8243a, 0x4f0c1c),
            "violet" => (0x6a3fb0, 0x2c1656),
            "black" => (0x34363d, 0x0d0e12),
            _ => (0x0c8a4a, 0x045a2e),
        };
        Self {
            table: (hex(table.0), hex(table.1)),
            clean: (!ask.is("trail")).then(|| ask.sheet().map),
            faces: (0..52).map(of).collect(),
            flying: Vec::new(),
            order: Vec::new(),
            wait: 0.0,
            chance: Chance::new(ask.seed),
            is_new: true,
            left: 0.0,
        }
    }

    fn pile(&self, kind: usize, w: f32) -> (f32, f32) {
        let wide = self.faces[0].width() as f32;
        (w - (4 - kind) as f32 * wide * 1.18, wide * 0.2)
    }

    fn put(&self, sheet: &mut Sheet, which: usize, at: (f32, f32)) {
        let to = Transform::from_translate(at.0.round(), at.1.round());
        let paint = PixmapPaint::default();
        sheet
            .map
            .draw_pixmap(0, 0, self.faces[which].as_ref(), &paint, to, None);
    }
}

impl Saver for Cards {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        if self.is_new || (self.order.is_empty() && self.flying.is_empty()) {
            self.is_new = false;
            let table = self.table;
            sheet.shade(|x, y| {
                let far = (x / w - 0.5).hypot(y / h - 0.5);
                let felt = crate::noise::at(x as i32, y as i32, 2) * 0.03;
                scale(mix(table.0, table.1, far * 1.2), 1.0 - felt)
            });
            // Kings are on top, so they go first.
            self.order = (0..13)
                .flat_map(|n| (0..4).map(move |k| k * 13 + n))
                .collect();
            for which in self.order.clone() {
                self.put(sheet, which, self.pile(which / 13, w));
            }
            self.wait = 1.2;
            if let Some(clean) = &mut self.clean {
                clean.data_mut().copy_from_slice(sheet.map.data());
            }
        }
        if let Some(clean) = &self.clean {
            sheet.map.data_mut().copy_from_slice(clean.data());
        }
        self.left = (self.left + now.step).min(0.2);
        const STEP: f32 = 1.0 / 60.0;
        let (wide, high) = (self.faces[0].width() as f32, self.faces[0].height() as f32);
        while self.left > 0.0 {
            self.left -= STEP;
            self.wait -= STEP;
            if self.wait < 0.0
                && self.flying.len() < 2
                && let Some(which) = self.order.pop()
            {
                self.wait = 0.55;
                // What is below it on the pile
                let at = self.pile(which / 13, w);
                if which % 13 > 0 {
                    self.put(sheet, which - 1, at);
                }
                if let Some(mut clean) = self.clean.take() {
                    let below = self.faces[which - usize::from(which % 13 > 0)].as_ref();
                    let to = Transform::from_translate(at.0.round(), at.1.round());
                    let paint = PixmapPaint::default();
                    if which % 13 > 0 {
                        clean.draw_pixmap(0, 0, below, &paint, to, None);
                    } else if let Some(hole) = rounded(0.0, 0.0, wide, high, wide * 0.07) {
                        // An empty place
                        let ink = Ink::plain(mix(self.table.1, [0.0; 3], 0.35), 1.0);
                        let whole = tiny_skia::FillRule::Winding;
                        clean.fill_path(&hole, &ink.0, whole, to, None);
                    }
                    self.clean = Some(clean);
                }
                let c = &mut self.chance;
                let side = if c.is(0.8) { -1.0 } else { 1.0 };
                self.flying.push(Card {
                    at,
                    way: (side * c.range(0.12, 0.62) * h, -c.range(0.0, 0.5) * h),
                    which,
                });
            }
            let mut flying = std::mem::take(&mut self.flying);
            for card in &mut flying {
                card.way.1 += h * 1.9 * STEP;
                card.at = (card.at.0 + card.way.0 * STEP, card.at.1 + card.way.1 * STEP);
                if card.at.1 > h - high {
                    card.at.1 = h - high;
                    card.way.1 *= -0.84;
                }
            }
            flying.retain(|c| c.at.0 > -wide && c.at.0 < w);
            if self.clean.is_none() {
                for card in &flying {
                    self.put(sheet, card.which, card.at);
                }
            }
            self.flying = flying;
        }
        if self.clean.is_some() {
            for card in &self.flying {
                self.put(sheet, card.which, card.at);
            }
        }
    }
}
