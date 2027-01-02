//! Slow ones, to have around

use std::f32::consts::TAU;

use tiny_skia::{Path, PathBuilder, Pixmap};

use super::options::{AMOUNT, COLOR, NATURAL_COLOR, SIZE, SPEED, Tint, choice, much, switch};
use super::street::Street;
use super::{About, Ask, Group, Now, Saver, Speech};
use crate::draw::{
    Color, Ink, Sheet, add, curve, hex, hsv, mix, polygon, put, ramp, rows, scale, smooth,
};
use crate::noise::{Chance, at, rough, soft};
use crate::pictures;
use crate::text::Font;
use crate::walls::{art, fun};

const SKIES: [(&str, &str); 5] = [
    ("sunset", tr_later!("colors", "Sunset")),
    ("night", tr_later!("colors", "Midnight")),
    ("mint", tr_later!("colors", "Mint")),
    ("ember", tr_later!("colors", "Embers")),
    ("gray", tr_later!("Gray")),
];

pub const ALL: &[About] = &[
    About {
        id: "aurora",
        // Translators: The northern lights, a screen saver
        label: tr_later!("Aurora"),
        group: Group::Calm,
        note: tr_later!("Northern lights above quiet mountains."),
        themes: &["redmond-glass", "cupertino-classic"],
        lines: 540,
        settings: &[SPEED, NATURAL_COLOR],
        make: |ask| Box::new(Aurora(ask.seed as f32 % 1000.0, ask.tint())),
    },
    About {
        id: "drift",
        label: tr_later!("Drift"),
        group: Group::Calm,
        note: tr_later!("Thousands of soft strokes that turn with a wind nobody feels."),
        themes: &["ceramic", "cupertino-classic"],
        lines: 900,
        settings: &[SPEED, SIZE, COLOR],
        make: |ask| Box::new(Drift::new(ask)),
    },
    About {
        id: "hello",
        // Translators: The name of a screen saver that writes this word
        label: tr_later!("Hello"),
        group: Group::Calm,
        note: tr_later!("A friendly word in many languages, written by hand."),
        themes: &["ceramic", "cupertino-classic", "cupertino-vintage"],
        lines: 1080,
        settings: &[SPEED, COLOR],
        make: |ask| {
            let (seed, tint, speech) = (ask.seed, ask.tint(), ask.speech());
            Box::new(Hello { seed, tint, speech })
        },
    },
    About {
        id: "aquarium",
        label: tr_later!("Aquarium"),
        group: Group::Calm,
        note: tr_later!("Fish that never need to be fed."),
        themes: &["redmond-blue", "cupertino-vintage"],
        lines: 900,
        settings: &[
            SPEED,
            SIZE,
            much("amount", tr_later!("animals", "Fish")),
            switch("guests", tr_later!("Other sea creatures"), true),
            switch("bubbles", tr_later!("Bubbles"), true),
        ],
        make: |ask| Box::new(Aquarium::new(ask)),
    },
    About {
        id: "lava-lamp",
        label: tr_later!("Lava Lamp"),
        group: Group::Calm,
        note: tr_later!("Warm wax that goes up and comes down again."),
        themes: &["cupertino-pinstripe"],
        lines: 540,
        settings: &[SPEED, SIZE, COLOR, AMOUNT],
        make: |ask| Box::new(Lava::new(ask)),
    },
    About {
        id: "city-night",
        label: tr_later!("City Night"),
        group: Group::Calm,
        note: tr_later!("Lights go on and off behind windows, and sometimes a star falls."),
        themes: &["cupertino-vintage", "cupertino-pinstripe"],
        lines: 900,
        settings: &[
            SPEED,
            much("lights", tr_later!("Lights in windows")),
            switch("stars", tr_later!("Shooting stars"), true),
        ],
        make: |ask| Box::new(City::new(ask)),
    },
    About {
        id: "sunset-drive",
        // Translators: Driving a car into the sunset
        label: tr_later!("Sunset Drive"),
        group: Group::Calm,
        note: tr_later!("A road that never ends, in a summer that never was."),
        themes: &["mountain-view-classic"],
        lines: 720,
        settings: &[SPEED, choice("colors", tr_later!("Colors"), &SKIES)],
        make: |ask| Box::new(Drive(ask.choice("colors"))),
    },
    About {
        id: "rainy-window",
        label: tr_later!("Rainy Window"),
        group: Group::Calm,
        note: tr_later!("Drops run down in front of your wallpaper."),
        themes: &["paper", "mountain-view-studio"],
        lines: 720,
        settings: &[
            choice(
                "style",
                tr_later!("Style"),
                &[
                    ("wallpaper", tr_later!("Your wallpaper")),
                    ("lights", tr_later!("City lights")),
                ],
            ),
            // Translators: How much it rains
            much("rain", tr_later!("weather", "Rain")),
            much("size", tr_later!("Size of drops")),
            much("fog", tr_later!("weather", "Fog")),
        ],
        make: |ask| match &*ask.choice("style") {
            "lights" => Box::new(Street::new(ask)),
            _ => Box::new(Window::new(ask)),
        },
    },
    About {
        id: "slime-mold",
        label: tr_later!("Slime Mold"),
        group: Group::Calm,
        note: tr_later!("Thousands of tiny ones that look for each other, and build roads."),
        themes: &["menlo-classic"],
        lines: 540,
        settings: &[SPEED, COLOR, AMOUNT],
        make: |ask| Box::new(Slime::new(ask)),
    },
];

struct Aurora(f32, Tint);

impl Saver for Aurora {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (_, h) = sheet.size();
        let time = now.time * 1.6 + self.0;
        let (green, violet) = match self.1 {
            Tint::All => (hex(0x3dffa2), hex(0x8a4dff)),
            tint => (tint.hsv(0.0, 0.65, 1.0), tint.hsv(0.5, 0.80, 0.9)),
        };
        let sky = |u: f32, v: f32| {
            let back = mix(hex(0x02040f), hex(0x0c2038), smooth(0.1, 0.85, v));
            let star = at((u * 430.0) as i32, (v * 430.0) as i32, 8);
            let blink = 0.6 + 0.4 * (time * 1.5 + star * 9000.0).sin();
            let back = add(back, [1.0; 3], smooth(0.9972, 1.0, star) * 0.9 * blink);
            add(back, art::curtains(u, v * 1.12, time, green, violet), 0.95)
        };
        sheet.shade(|x, y| {
            let (u, v) = (x / h, y / h);
            let shore = 0.835;
            let far = 0.745 - 0.10 * rough(u * 1.7 + 3.0, 1.0, 5, 31);
            let near = 0.815 - 0.085 * rough(u * 2.9 + 9.0, 4.0, 6, 32);
            if v > shore {
                // The lake
                let deep = (v - shore) / (1.0 - shore);
                let wave = (soft(u * 7.0, deep.sqrt() * 38.0 - time * 0.35, 33) - 0.5)
                    * 0.030
                    * (0.4 + deep);
                let up = shore - (v - shore) * 2.4 + wave;
                let high = if up > near {
                    hex(0x02060c)
                } else {
                    sky(u + wave, up)
                };
                return scale(high, 0.62 - 0.25 * deep);
            }
            let edge = 1.0 / h;
            let mut color = sky(u, v);
            // Snow on the mountains has some of the light.
            let snow = mix(
                hex(0x0c1c2e),
                hex(0x2a5a5c),
                smooth(0.07, 0.0, v - far) * rough(u * 30.0, v * 40.0, 3, 35),
            );
            color = mix(color, snow, smooth(far - edge, far + edge, v));
            mix(color, hex(0x030910), smooth(near - edge, near + edge, v))
        });
    }
}

// Drift

struct Drift {
    hue: f32,
    shift: f32,
    size: f32,
    tint: Tint,
}

impl Drift {
    fn new(ask: &Ask) -> Self {
        let mut chance = Chance::new(ask.seed);
        Self {
            hue: chance.one(),
            shift: chance.range(0.0, 400.0),
            size: ask.number("size"),
            tint: ask.tint(),
        }
    }
}

impl Saver for Drift {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        sheet.clear(hex(0x05060a));
        let gap = (h / 30.0 * self.size).max(1.0);
        let t = now.time * 0.10 + self.shift;
        let (columns, lines) = ((w / gap) as i32 + 2, (h / gap) as i32 + 2);
        let base = self.hue + now.time * 0.004;
        for j in 0..lines {
            for i in 0..columns {
                let x = (i as f32 + 0.5 * (j % 2) as f32) * gap;
                let y = j as f32 * gap;
                let (u, v) = (x / h, y / h);
                let one = soft(u * 1.5 + t, v * 1.5, 11);
                let two = soft(u * 1.5, v * 1.5 - t * 0.8, 12);
                let (dx, dy) = (one * 2.0 - 1.0, two * 2.0 - 1.0);
                let much = (dx.hypot(dy) * 1.5).min(1.0);
                let fine = soft(u * 4.0 + t * 2.0, v * 4.0 + 5.0, 13) * 2.0 - 1.0;
                let angle = dy.atan2(dx) + fine * 0.7;
                let long = gap * (0.25 + 2.9 * much * much);
                let (ex, ey) = (x + angle.cos() * long, y + angle.sin() * long);
                let hue = base + (one - 0.5) * 0.55 + two * 0.18;
                let color = self.tint.hsv(hue, 0.72 - 0.25 * much, 1.0);
                let all = [
                    (0.0, color, 0.0),
                    (0.55, color, 0.45 * much),
                    (1.0, mix(color, [1.0; 3], 0.35), 0.95 * much),
                ];
                let ink = Ink::linear((x, y), (ex, ey), &all);
                // It gets thicker to its end, like the stroke of a brush.
                let (nx, ny) = (-angle.sin() * gap * 0.10, angle.cos() * gap * 0.10);
                if let Some(path) = polygon(&[(x, y), (ex + nx, ey + ny), (ex - nx, ey - ny)]) {
                    sheet.fill(&path, &ink);
                }
                sheet.circle(
                    ex,
                    ey,
                    gap * 0.10,
                    &Ink::plain(mix(color, [1.0; 3], 0.35), 0.95 * much),
                );
            }
        }
    }
}

// Hello

struct Hello {
    seed: u64,
    tint: Tint,
    speech: Speech,
}

const WORDS: [&str; 32] = [
    "hello",
    "hola",
    "bonjour",
    "ciao",
    "hallo",
    "olá",
    "hej",
    "ahoj",
    "merhaba",
    "salut",
    "aloha",
    "cześć",
    "hei",
    "sveiki",
    "tere",
    "szia",
    "नमस्ते",
    "xin chào",
    "こんにちは",
    "habari",
    "dia duit",
    "saluton",
    "你好",
    "안녕",
    "مرحبا",
    "שלום",
    "สวัสดี",
    "привіт",
    "γεια",
    "سلام",
    "сайн уу",
    "halo",
];

impl Saver for Hello {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        const LONG: f32 = 6.5;
        let number = (now.time / LONG) as usize;
        let t = now.time % LONG;
        // That of whoever is here comes first, and then any other.
        let mut chance = Chance::new(self.seed ^ (number as u64 / WORDS.len() as u64));
        let mut order: Vec<usize> = (0..WORDS.len()).collect();
        chance.shuffle(&mut order);
        // Those that no font has are left out.
        let mut next = (0..WORDS.len())
            .map(|i| WORDS[order[(number + i) % WORDS.len()]])
            .filter_map(|w| self.speech.writing.lines(w, Font::Script, None));
        let line = match number {
            // Translators: What one says to somebody, as a word that is written by hand. In small letters
            0 => self
                .speech
                .say(tr_later!("greeting", "hello"), &[], Font::Script, None),
            _ => next.next().unwrap_or_default(),
        };
        let Some(line) = line.first() else {
            return;
        };
        let hue = at(number as i32, 1, self.seed as u32);
        let tint = self.tint;
        let (one, two) = (tint.hsv(hue, 0.55, 1.0), tint.hsv(hue + 0.22, 0.60, 1.0));
        let (a, b) = (
            tint.hsv(hue - 0.12, 0.72, 0.26),
            tint.hsv(hue - 0.28, 0.75, 0.08),
        );
        sheet.shade(|x, y| {
            let move_it = (now.time * 0.3).sin() * 0.1;
            mix(
                a,
                b,
                smooth(0.0, 0.9, (x / w - 0.5 - move_it).hypot(y / h - 0.45)),
            )
        });
        let fade = smooth(LONG, LONG - 0.9, t);
        let to_middle = tiny_skia::Transform::from_translate(-line.wide / 2.0, 0.35);
        let path = line.shape(usize::MAX);
        if let Some(path) = path.and_then(|p| p.transform(to_middle)) {
            let long = path.bounds().width().max(0.1);
            let size = (w * 0.70 / long).min(h * 0.62);
            let to = put(w / 2.0, h * 0.5, 0.0, size);
            // It appears in the direction in which one reads, as if someone wrote it.
            let half = long / 2.0 * size;
            let way = if line.is_rtl { -1.0 } else { 1.0 };
            let pen = w / 2.0 + way * half * (smooth(0.2, 3.0, t) * 2.6 - 1.3);
            let soft = half * 0.22 * way;
            let (left, right) = ((w / 2.0 - half, 0.0), (w / 2.0 + half, 0.0));
            // Gradients are moved with the shape, so make the shape larger itself.
            if let Some(path) = path.transform(to) {
                // The color of each letter stays the same while the pen moves on.
                let parts = 12;
                let stops: Vec<_> = (0..=parts)
                    .map(|i| {
                        let p = i as f32 / parts as f32;
                        let x = w / 2.0 - half + p * 2.0 * half;
                        (
                            p,
                            mix(one, two, p),
                            fade * smooth(pen + soft, pen - soft, x),
                        )
                    })
                    .collect();
                sheet.fill(&path, &Ink::linear(left, right, &stops));
            }
            if t > 0.2 && t < 2.9 {
                sheet.glow(
                    pen,
                    h * 0.5 + (t * 9.0).sin() * size * 0.08,
                    size * 0.16,
                    mix(one, [1.0; 3], 0.6),
                    0.30,
                );
            }
        }
    }
}

// Aquarium

#[derive(Clone)]
struct Fish {
    at: (f32, f32),
    speed: f32,
    size: f32,
    kind: usize,
    colors: [Color; 3],
    beat: f32,
    /// What it looks like, if there is a picture. It looks to the left.
    picture: Option<Pixmap>,
}

/// Others that come by from time to time
struct Guest {
    at: (f32, f32),
    speed: f32,
    /// Whether it floats and doesn't swim
    floats: bool,
    picture: Pixmap,
}

struct Aquarium {
    fish: Vec<Fish>,
    bubbles: Vec<[f32; 4]>,
    weeds: Vec<(f32, f32, Color, f32)>,
    stones: Vec<(f32, f32, Color)>,
    chance: Chance,
    /// All guests there are, how large they are, and the one that is there
    guests: Vec<(Pixmap, bool)>,
    guest: Option<Guest>,
    crab: Option<Pixmap>,
    has_bubbles: bool,
}

/// What is far away in the water gets its color.
fn in_water(map: &mut Pixmap, far: f32) {
    let water = hex(0x1879b0);
    pictures::change(map, |c| {
        let light = (c[0] + c[1] + c[2]) / 3.0;
        mix(c, scale(water, 0.55 + 0.75 * light), far)
    });
}

const COATS: [[u32; 3]; 8] = [
    [0xff8a1f, 0xffffff, 0x2a1a10],
    [0xffd22e, 0xfff3b0, 0x1e2a55],
    [0x3b7bff, 0xffe04a, 0x0d1c4f],
    [0xff5d7a, 0xffd0d8, 0x7a1f3a],
    [0x35d0b5, 0xd8fff4, 0x0e5a58],
    [0xb67bff, 0xf0dcff, 0x3f2170],
    [0xf2f4f8, 0xff6a3c, 0x40454f],
    [0xff7a45, 0x2d3cff, 0xfff0d0],
];

impl Aquarium {
    fn new(ask: &Ask) -> Self {
        let mut chance = Chance::new(ask.seed);
        let wide = ask.wide() / ask.high();
        let count = (20.0 * ask.number("amount")).ceil() as usize;
        let large = ask.number("size");
        let high = ask.high();
        let emoji = |names: &[&str], size: f32| -> Vec<Pixmap> {
            let all = names.iter();
            all.filter_map(|c| ask.piece(&format!("emoji:{c}"), high * size * large))
                .collect()
        };
        let swarm = emoji(&["🐠", "🐟", "🐠", "🐟", "🐡"], 0.19);
        let fish = (0..count)
            .map(|_| {
                let size = chance.range(0.028, 0.068) * large;
                Fish {
                    at: (chance.range(0.0, wide), chance.range(0.12, 0.80)),
                    speed: chance.range(0.035, 0.11) * if chance.is(0.5) { 1.0 } else { -1.0 },
                    size,
                    kind: chance.below(4),
                    colors: chance.pick(&COATS).map(hex),
                    beat: chance.range(0.0, TAU),
                    picture: None,
                }
            })
            .collect::<Vec<_>>();
        let mut fish = fish;
        // Those far away are smaller, and behind.
        fish.sort_by(|a, b| a.size.total_cmp(&b.size));
        if !swarm.is_empty() {
            for (i, one) in fish.iter_mut().enumerate() {
                let which = chance.below(swarm.len());
                let mut picture = pictures::sized(&swarm[which], one.size * 2.6 * high);
                // Each has other colors, but for those that are known for theirs.
                let turn = match which {
                    0..4 => *chance.pick(&[0.0, 0.0, 0.12, 0.33, 0.5, 0.62, 0.78, 0.9]),
                    _ => 0.0,
                };
                let far = 1.0 - i as f32 / count as f32;
                pictures::change(&mut picture, |c| pictures::turned(c, turn));
                in_water(&mut picture, far * 0.55);
                one.picture = Some(picture);
            }
        }
        let guests = match ask.is("guests") {
            true => {
                let swim = emoji(&["🦈", "🐢", "🐬", "🐋"], 0.34).into_iter();
                let float = emoji(&["🐙", "🪼", "🦑"], 0.28).into_iter();
                let all = swim.map(|p| (p, false)).chain(float.map(|p| (p, true)));
                all.map(|(mut p, floats)| {
                    in_water(&mut p, 0.25);
                    (p, floats)
                })
                .collect()
            }
            false => Vec::new(),
        };
        let crab = emoji(&["🦀"], 0.10).pop().filter(|_| ask.is("guests"));
        let weeds = (0..(wide * 15.0) as usize)
            .map(|_| {
                let color = mix(hex(0x0f6a4a), hex(0x7cb342), chance.one());
                let color = if chance.is(0.15) {
                    hex(0xa83a5a)
                } else {
                    color
                };
                (
                    chance.range(-0.02, wide),
                    chance.range(0.12, 0.42),
                    color,
                    chance.range(0.0, TAU),
                )
            })
            .collect();
        let stones = (0..(wide * 9.0) as usize)
            .map(|_| {
                let color = mix(hex(0x6f7f88), hex(0xa79a86), chance.one());
                (chance.range(0.0, wide), chance.range(0.012, 0.045), color)
            })
            .collect();
        Self {
            fish,
            bubbles: Vec::new(),
            weeds,
            stones,
            chance,
            guests,
            guest: None,
            crab,
            has_bubbles: ask.is("bubbles"),
        }
    }
}

/// Draws one that swims, with its tail going to and fro
fn swimming(sheet: &mut Sheet, map: &Pixmap, at: (f32, f32), is_right: bool, beat: f32, much: f32) {
    let h = map.height() as f32 / map.width() as f32;
    pictures::bent(sheet, map, at, |u, v| {
        let u = if is_right { 1.0 - u } else { u };
        // The tail is on the right of the picture. Seen from the side, it gets shorter and longer.
        let tail = smooth(0.30, 1.0, u);
        let bend = (beat - u * 2.6).sin();
        (
            u - tail * tail * beat.sin() * 0.07 * much,
            v + tail * bend * 0.035 * much / h,
        )
    });
}

fn a_fish(sheet: &mut Sheet, fish: &Fish, h: f32, time: f32) {
    let side = fish.speed.signum();
    let size = fish.size * h;
    let beat = time * (4.0 + fish.speed.abs() * 50.0) + fish.beat;
    if let Some(picture) = &fish.picture {
        let at = (fish.at.0 * h, fish.at.1 * h);
        return swimming(sheet, picture, at, side > 0.0, beat, 1.0);
    }
    let beat = beat.sin();
    let to = put(fish.at.0 * h, fish.at.1 * h, 0.0, size).pre_scale(side, 1.0);
    let [body, second, dark] = fish.colors;
    let (long, high) = [(1.0, 0.58), (1.15, 0.38), (0.85, 0.85), (1.35, 0.30)][fish.kind];
    let of = |f: &dyn Fn(&mut PathBuilder)| {
        let mut path = PathBuilder::new();
        f(&mut path);
        path.finish()
    };
    let fill = |sheet: &mut Sheet, path: Option<Path>, ink: &Ink| {
        if let Some(path) = path {
            sheet.place(&path, ink, to);
        }
    };
    let wag = 1.0 + beat * 0.28;
    // The tail, which looks shorter when it points to us
    let tail = of(&|p| {
        p.move_to(-long * 0.80, 0.0);
        p.quad_to(
            -long * 1.15,
            -high * 0.35,
            -long * 0.9 - 0.62 * wag,
            -high * 0.95,
        );
        p.quad_to(
            -long * 0.9 - 0.36 * wag,
            0.0,
            -long * 0.9 - 0.62 * wag,
            high * 0.95,
        );
        p.quad_to(-long * 1.15, high * 0.35, -long * 0.80, 0.0);
        p.close();
    });
    fill(sheet, tail, &Ink::plain(mix(body, dark, 0.25), 1.0));
    let fins = of(&|p| {
        p.move_to(long * 0.35, -high * 0.75);
        p.quad_to(
            -long * 0.1,
            -high * (1.75 + beat * 0.05),
            -long * 0.75,
            -high * 1.25,
        );
        p.quad_to(-long * 0.45, -high * 0.8, -long * 0.5, -high * 0.5);
        p.close();
        p.move_to(long * 0.05, high * 0.75);
        p.quad_to(-long * 0.25, high * 1.55, -long * 0.60, high * 1.2);
        p.quad_to(-long * 0.40, high * 0.8, -long * 0.45, high * 0.5);
        p.close();
    });
    fill(sheet, fins, &Ink::plain(mix(body, dark, 0.35), 1.0));
    let shape = of(&|p| {
        p.move_to(long, 0.02);
        p.cubic_to(
            long * 0.8,
            -high * 0.75,
            long * 0.1,
            -high * 1.15,
            -long * 0.45,
            -high * 0.60,
        );
        p.quad_to(-long * 0.75, -high * 0.30, -long * 0.95, -high * 0.16);
        p.line_to(-long * 0.95, high * 0.16);
        p.quad_to(-long * 0.75, high * 0.30, -long * 0.45, high * 0.60);
        p.cubic_to(long * 0.1, high * 1.15, long * 0.8, high * 0.75, long, 0.02);
        p.close();
    });
    let lit = [
        (0.0, mix(body, [1.0; 3], 0.25), 1.0),
        (0.5, body, 1.0),
        (1.0, mix(body, dark, 0.45), 1.0),
    ];
    fill(
        sheet,
        shape.clone(),
        &Ink::linear((0.0, -high), (0.0, high), &lit),
    );
    // Stripes, which are as high as the fish is there
    let edge = |x: f32| high * (1.0 - ((x / long - 0.1) / 1.02).powi(2)).max(0.0).sqrt() * 0.86;
    let stripes: &[(f32, f32)] = match fish.kind {
        0 => &[(0.42, 0.20), (-0.14, 0.24), (-0.66, 0.12)],
        1 => &[],
        2 => &[(0.50, 0.12), (0.14, 0.12), (-0.22, 0.12)],
        _ => &[(0.0, 0.10)],
    };
    for (x, wide) in stripes {
        let (a, b) = (x * long - wide / 2.0, x * long + wide / 2.0);
        let stripe = of(&|p| {
            p.move_to(a, -edge(a));
            p.line_to(b, -edge(b));
            p.quad_to(b + 0.06, 0.0, b, edge(b));
            p.line_to(a, edge(a));
            p.quad_to(a + 0.06, 0.0, a, -edge(a));
            p.close();
        });
        fill(sheet, stripe, &Ink::plain(second, 0.92));
    }
    if fish.kind == 1 || fish.kind == 3 {
        let line = of(&|p| {
            p.move_to(long * 0.62, -high * 0.12);
            p.quad_to(0.0, -high * 0.5, -long * 0.9, -high * 0.06);
            p.quad_to(0.0, high * 0.02, long * 0.62, -high * 0.12);
            p.close();
        });
        fill(sheet, line, &Ink::plain(second, 0.9));
    }
    let fin = of(&|p| {
        p.move_to(long * 0.22, high * 0.10);
        p.quad_to(
            -long * 0.1,
            high * (0.15 + beat * 0.25),
            -long * 0.25,
            high * (0.62 + beat * 0.25),
        );
        p.quad_to(long * 0.1, high * 0.62, long * 0.22, high * 0.10);
        p.close();
    });
    fill(sheet, fin, &Ink::plain(mix(body, dark, 0.30), 0.95));
    for (r, color) in [(0.13, [1.0; 3]), (0.075, hex(0x10141c))] {
        fill(
            sheet,
            PathBuilder::from_circle(long * 0.64, -high * 0.20, r),
            &Ink::plain(color, 1.0),
        );
    }
}

impl Saver for Aquarium {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        let wide = w / h;
        let (step, t) = (now.step.min(0.25), now.time);
        sheet.shade(|x, y| {
            let (u, v) = (x / h, y / h);
            let water = ramp(
                &[hex(0x3cc3dd), hex(0x1683b8), hex(0x0b4f86), hex(0x083a63)],
                v,
            );
            // Light from above, in rays
            let way = u + v * 0.32;
            let ray = soft(way * 5.0 + t * 0.12, t * 0.10, 4) * soft(way * 13.0 - t * 0.09, 3.0, 5);
            let mut color = add(water, hex(0xbff4ff), ray * (1.0 - v) * (1.0 - v) * 0.75);
            let sand = 0.90 + 0.018 * (u * 4.1).sin() + 0.008 * (u * 11.0 + 1.0).sin();
            if v > sand {
                let grain = at(x as i32, y as i32, 6) * 0.06;
                let base = mix(hex(0xd9c591), hex(0x9c8a63), smooth(sand, 1.0, v));
                // The light that waves bring together
                let (a, b) = (
                    soft(u * 16.0 + t * 0.5, v * 46.0, 7),
                    soft(u * 16.0 - t * 0.4, v * 46.0 + 9.0, 8),
                );
                let net = smooth(0.10, 0.0, (a - b).abs());
                color = add(
                    scale(mix(base, water, 0.40), 1.0 - grain),
                    [0.9, 1.0, 0.9],
                    net * 0.22,
                );
            }
            color
        });
        for (x, r, color) in &self.stones {
            let y = 0.925 + 0.5 * r;
            let ink = Ink::radial(
                ((x - r * 0.3) * h, (y - r * 0.5) * h),
                r * h * 1.6,
                &[
                    (0.0, mix(*color, [1.0; 3], 0.2), 1.0),
                    (1.0, mix(*color, hex(0x0b4f86), 0.65), 1.0),
                ],
            );
            if let Some(path) = PathBuilder::from_circle(0.0, 0.0, r * h) {
                let to = put(x * h, y * h, 0.0, 1.0).pre_scale(1.25, 0.8);
                if let Some(path) = path.transform(to) {
                    sheet.fill(&path, &ink);
                }
            }
        }
        let (weeds, fish) = (&self.weeds, &mut self.fish);
        let half = weeds.len() * 2 / 3;
        let weed = |sheet: &mut Sheet, (x, high, color, shift): &(f32, f32, Color, f32)| {
            let sway = |v: f32| {
                ((t * 0.8 + shift - v * 2.2).sin() * 0.03 + (t * 0.31 + shift).sin() * 0.02) * v
            };
            let count = 9;
            let (mut left, mut right) = (Vec::new(), Vec::new());
            for i in 0..=count {
                let v = i as f32 / count as f32;
                let (px, py) = (
                    x + sway(v) + (v * 9.0 + shift).sin() * 0.006,
                    0.955 - v * high,
                );
                let r = 0.0085 * (1.0 - v).powf(0.6);
                left.push(((px - r) * h, py * h));
                right.push(((px + r) * h, py * h));
            }
            left.extend(right.into_iter().rev());
            if let Some(path) = curve(&left, true) {
                let all = [(0.0, scale(*color, 0.5), 1.0), (1.0, *color, 1.0)];
                sheet.fill(
                    &path,
                    &Ink::linear((0.0, 0.955 * h), (0.0, (0.955 - high) * h), &all),
                );
            }
        };
        weeds[..half].iter().for_each(|w| weed(sheet, w));
        for one in fish.iter_mut() {
            one.at.0 += one.speed * step;
            one.at.1 += (t * 0.5 + one.beat).sin() * 0.008 * step;
            if one.at.0 > wide + 0.16 || one.at.0 < -0.16 {
                one.speed = -one.speed;
                one.at = (
                    one.at.0.clamp(-0.15, wide + 0.15),
                    self.chance.range(0.12, 0.80),
                );
            }
            if self.has_bubbles && self.chance.is(step * 0.10) {
                let at = (one.at.0 + one.size * one.speed.signum(), one.at.1);
                for _ in 0..1 + self.chance.below(4) {
                    let r = self.chance.range(0.002, 0.007);
                    self.bubbles.push([
                        at.0 + self.chance.range(-0.01, 0.01),
                        at.1,
                        r,
                        self.chance.one() * TAU,
                    ]);
                }
            }
            a_fish(sheet, one, h, t);
        }
        if let Some(crab) = &self.crab {
            // It walks to and fro, and waits in between.
            let way = (t * 0.06).sin() + 0.25 * (t * 0.23).sin();
            let moves = (t * 0.06).cos().abs();
            let x = wide * (0.5 + 0.30 * way);
            let y = 0.945 - (t * 9.0).sin().abs() * 0.004 * moves;
            let to = put(
                x * h,
                y * h,
                (t * 9.0).sin() * 0.05 * moves,
                crab.height() as f32,
            );
            pictures::place(sheet, crab, to);
        }
        match &mut self.guest {
            Some(guest) => {
                guest.at.0 += guest.speed * step;
                let (x, mut y) = guest.at;
                let half = guest.picture.width() as f32 / h / 2.0;
                let is_right = guest.speed > 0.0;
                if guest.floats {
                    // In pushes, as it lets water out
                    let push = (t * 1.7).sin();
                    y += (t * 0.6).sin() * 0.05 - push * 0.010;
                    pictures::bent(sheet, &guest.picture, (x * h, y * h), |u, v| {
                        let low = smooth(0.35, 1.0, v);
                        let thin = 1.0 + push * 0.10 * low;
                        let wave = (t * 2.2 - v * 5.0).sin() * 0.030 * low;
                        ((u - 0.5) * thin + 0.5 + wave, v + push * 0.05 * low)
                    });
                } else {
                    y += (t * 0.4).sin() * 0.02;
                    swimming(
                        sheet,
                        &guest.picture,
                        (x * h, y * h),
                        is_right,
                        t * 2.6,
                        0.6,
                    );
                }
                if x < -half - 0.05 || x > wide + half + 0.05 {
                    self.guest = None;
                }
            }
            None if !self.guests.is_empty() && self.chance.is((step * 0.14).min(1.0)) => {
                let (picture, floats) = self.chance.pick(&self.guests).clone();
                let half = picture.width() as f32 / h / 2.0;
                let is_right = self.chance.is(0.5);
                let speed = self.chance.range(0.07, 0.11) * if floats { 0.6 } else { 1.0 };
                self.guest = Some(Guest {
                    at: (
                        if is_right { -half } else { wide + half },
                        self.chance.range(0.28, 0.62),
                    ),
                    speed: if is_right { speed } else { -speed },
                    floats,
                    picture,
                });
            }
            None => (),
        }
        weeds[half..].iter().for_each(|w| weed(sheet, w));
        for b in &mut self.bubbles {
            b[1] -= (0.06 + b[2] * 9.0) * step;
            let x = b[0] + (t * 3.0 + b[3]).sin() * 0.004;
            sheet.circle(
                x * h,
                b[1] * h,
                b[2] * h,
                &Ink::plain([0.85, 0.97, 1.0], 0.28),
            );
            sheet.circle(
                (x - b[2] * 0.3) * h,
                (b[1] - b[2] * 0.3) * h,
                b[2] * h * 0.35,
                &Ink::plain([1.0; 3], 0.85),
            );
        }
        self.bubbles.retain(|b| b[1] > -0.02);
    }
}

// Lava

struct Lava {
    blobs: Vec<[f32; 5]>,
    hue: f32,
    tint: Tint,
}

impl Lava {
    fn new(ask: &Ask) -> Self {
        let mut chance = Chance::new(ask.seed);
        let wide = ask.wide() / ask.high();
        let count = (13.0 * ask.number("amount")).ceil() as usize;
        let size = ask.number("size");
        let blobs = (0..count)
            .map(|i| {
                let x = (i as f32 + chance.range(0.2, 0.8)) / count as f32 * wide;
                [
                    x,
                    chance.range(0.055, 0.125) * size,
                    chance.range(0.05, 0.12),
                    chance.range(0.0, TAU),
                    chance.range(0.3, 0.9),
                ]
            })
            .collect();
        Self {
            blobs,
            hue: chance.one(),
            tint: ask.tint(),
        }
    }
}

impl Saver for Lava {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (_, h) = sheet.size();
        let t = now.time;
        let all: Vec<(f32, f32, f32)> = self
            .blobs
            .iter()
            .map(|[x, r, speed, shift, sway]| {
                // They wait at the top and at the bottom for a while.
                let up = (t * speed * 1.9 + shift).sin();
                let y = 0.5 - 0.60 * up.signum() * up.abs().powf(0.75);
                (
                    x + (t * 0.13 * sway + shift).sin() * 0.09,
                    y,
                    r * (1.0 + 0.10 * (t * 0.4 + shift).sin()),
                )
            })
            .collect();
        let hue = self.hue + t * 0.0035;
        let tint = self.tint;
        let (back, glow) = match tint {
            Tint::All => (hsv(hue + 0.62, 0.75, 0.16), hsv(hue + 0.92, 0.85, 0.50)),
            tint => (tint.hsv(0.5, 0.80, 0.12), tint.hsv(0.5, 0.85, 0.42)),
        };
        let (wax, hot) = (tint.hsv(hue, 0.88, 0.95), tint.hsv(hue + 0.11, 0.80, 1.0));
        sheet.shade(|x, y| {
            let (u, v) = (x / h, y / h);
            // The pools at both ends
            let wave = 0.02 * (u * 4.0 + t * 0.3).sin() + 0.012 * (u * 9.0 - t * 0.21).sin();
            let pool = |d: f32| (-(d.max(0.0)) * 15.0).exp();
            let (mut sum, mut down) = (pool(0.97 - v + wave) + pool(v - 0.03 + wave), 0.0);
            down += pool(v - 0.03 + wave) - pool(0.97 - v + wave);
            for (bx, by, r) in &all {
                let (dx, dy) = (u - bx, (v - by) * 0.86);
                let far = (dx * dx + dy * dy) / (r * r);
                let here = (-far * 0.75).exp() * 1.15;
                sum += here;
                down += here * dy / r * 0.8;
            }
            let down = down / sum.max(0.01);
            let inside = smooth(0.50, 0.50 + 9.0 / h, sum);
            let behind = mix(
                back,
                glow,
                smooth(0.1, 1.0, v) * 0.55 + smooth(0.10, 0.50, sum) * 0.30,
            );
            // The lamp is below, so they are brighter there.
            let warm = mix(
                wax,
                hot,
                smooth(-0.3, 1.0, down) * 0.75 + smooth(0.3, 1.0, v) * 0.25,
            );
            let rim = smooth(0.90, 0.50, sum);
            let color = scale(warm, 0.72 + 0.28 * v - rim * 0.18);
            let shine = smooth(0.70, 0.95, sum) * smooth(-0.15, -0.55, down) * 0.16;
            mix(behind, add(color, [1.0; 3], shine), inside)
        });
    }
}

// City

struct Pane {
    at: (i32, i32),
    color: Color,
    on: f32,
    goal: f32,
}

struct House {
    x: i32,
    top: i32,
    wide: i32,
    layer: usize,
    /// What is on the roof
    roof: usize,
    has_mast: bool,
}

struct City {
    houses: Vec<House>,
    panes: Vec<Pane>,
    chance: Chance,
    dot: f32,
    /// Where the river begins, in dots
    shore: i32,
    star: Option<(f32, f32, f32)>,
    lights: f32,
    has_stars: bool,
}

impl City {
    fn new(ask: &Ask) -> Self {
        let mut chance = Chance::new(ask.seed);
        let lights = (0.34 * ask.number("lights")).min(0.95);
        let dot = (ask.high() / 270.0).max(1.0);
        let (wide, high) = ((ask.wide() / dot) as i32 + 1, (ask.high() / dot) as i32);
        let shore = high * 84 / 100;
        let (mut houses, mut panes) = (Vec::new(), Vec::new());
        for layer in 0..3 {
            let mut x = -(chance.below(16) as i32);
            while x < wide {
                let w = 15 + chance.below(24) as i32;
                // Towers stand together in some places.
                let middle = soft(x as f32 / 70.0, layer as f32 * 5.0, 77);
                let tall = [0.74, 0.50, 0.26][layer] * shore as f32;
                let tall =
                    tall * (0.35 + 0.65 * smooth(0.25, 0.75, middle)) * chance.range(0.7, 1.0);
                let top = shore - tall as i32;
                houses.push(House {
                    x,
                    top,
                    wide: w,
                    layer,
                    roof: chance.below(5),
                    has_mast: chance.is([0.35, 0.2, 0.0][layer]),
                });
                let (gap_x, gap_y) = (3 + chance.below(2) as i32, 4 + chance.below(2) as i32);
                // Later houses hide the windows behind them.
                panes.retain(|p: &Pane| !(p.at.0 >= x - 1 && p.at.0 <= x + w && p.at.1 >= top - 1));
                // Offices are cold and full of light, and homes warm.
                let is_office = chance.is(0.4);
                let first = (w - 2) % gap_x / 2 + 2;
                let mut y = top + 4;
                while y < shore - 3 {
                    // In offices, whole floors are on.
                    let floor = is_office && chance.is(lights * 0.7);
                    let mut px = x + first;
                    while px < x + w - 2 {
                        let is_on = if is_office {
                            floor || chance.is(lights * 0.25)
                        } else {
                            chance.is(lights)
                        };
                        let warm = mix(hex(0xffb84d), hex(0xffe9b8), chance.one());
                        let cold = mix(hex(0xbfe0ff), hex(0xfff7e0), chance.one());
                        let color = if is_office { cold } else { warm };
                        let much = f32::from(u8::from(is_on));
                        let dim = [0.42, 0.72, 1.0][layer] * chance.range(0.7, 1.0);
                        panes.push(Pane {
                            at: (px, y),
                            color: scale(color, dim),
                            on: much,
                            goal: much,
                        });
                        px += gap_x;
                    }
                    y += gap_y;
                }
                x += w + chance.below(7) as i32 - 1;
            }
        }
        Self {
            houses,
            panes,
            chance,
            dot,
            shore,
            star: None,
            lights,
            has_stars: ask.is("stars"),
        }
    }

    fn draw_house(&self, sheet: &mut Sheet, house: &House, t: f32) {
        let dot = self.dot;
        let of = |x: i32| x as f32 * dot;
        // Those far away are in the haze above the streets.
        let wall = [hex(0x23224e), hex(0x151638), hex(0x0a0b20)][house.layer];
        let haze = [hex(0x5b3c68), hex(0x35254e), hex(0x15142e)][house.layer];
        let (x, y, wide) = (of(house.x), of(house.top), of(house.wide));
        let bottom = of(self.shore);
        let all = [(0.0, wall, 1.0), (0.45, wall, 1.0), (1.0, haze, 1.0)];
        let ink = Ink::linear((0.0, y), (0.0, bottom), &all);
        sheet.rect(x, y, wide, bottom - y, &ink);
        // The moon shines on one side and on the edge of the roof.
        let lit = mix(wall, hex(0x8f93d8), [0.30, 0.26, 0.20][house.layer]);
        sheet.rect(x + wide - dot, y, dot, bottom - y, &Ink::plain(lit, 0.55));
        sheet.rect(x, y, wide, dot, &Ink::plain(lit, 0.9));
        let plain = Ink::plain(wall, 1.0);
        let middle = house.x + house.wide / 2;
        match house.roof {
            // A smaller part on top
            0 => {
                let (left, w) = (of(house.x + 4), wide - 8.0 * dot);
                sheet.rect(left, y - 6.0 * dot, w, 6.0 * dot, &plain);
                sheet.rect(left, y - 6.0 * dot, w, dot, &Ink::plain(lit, 0.9));
            }
            // A tank for water
            1 => {
                sheet.rect(of(middle - 4), y - 8.0 * dot, 6.0 * dot, 5.0 * dot, &plain);
                sheet.rect(of(middle - 3), y - 9.0 * dot, 4.0 * dot, dot, &plain);
                for leg in [-4, 1] {
                    sheet.rect(of(middle + leg), y - 3.0 * dot, dot, 3.0 * dot, &plain);
                }
            }
            // What keeps it cool
            2 => {
                for at in [3, 8] {
                    sheet.rect(
                        of(house.x + at),
                        y - 2.0 * dot,
                        4.0 * dot,
                        2.0 * dot,
                        &plain,
                    );
                }
            }
            _ => {}
        }
        if house.has_mast {
            let (mx, base) = (of(middle), if house.roof == 0 { 6.0 } else { 0.0 });
            let high = 14.0 * dot;
            let y = y - base * dot;
            sheet.rect(mx, y - high, dot, high, &plain);
            let blink = smooth(0.5, 0.9, (t * 1.6 + house.x as f32).sin());
            let red = hex(0xff3030);
            sheet.glow(mx + dot / 2.0, y - high, dot * 6.0, red, blink * 0.8);
            let ink = Ink::plain(hex(0xff5040), 0.3 + blink * 0.7);
            sheet.rect(mx, y - high - dot, dot, dot, &ink);
        }
    }
}

impl Saver for City {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        let (dot, t) = (self.dot, now.time);
        let (mx, my) = (w * 0.78, h * 0.20);
        let end = self.shore as f32 * dot;
        sheet.shade(|x, y| {
            let (px, py) = ((x / dot) as i32, (y / dot) as i32);
            let v = y / end;
            let mut color = ramp(
                &[
                    hex(0x04061a),
                    hex(0x0c1238),
                    hex(0x2a2358),
                    hex(0x6d3d68),
                    hex(0xb8605c),
                ],
                v.min(1.0),
            );
            let star = at(px, py, 3);
            let blink = 0.55 + 0.45 * (t * 1.3 + star * 5000.0).sin();
            let much = if star > 0.9962 {
                blink * (1.0 - v).max(0.0)
            } else {
                0.0
            };
            color = add(color, [1.0; 3], much);
            let far = (x - mx).hypot(y - my) / h;
            color = add(color, hex(0xffeec0), (-far * 9.0).exp() * 0.28);
            // Thin clouds, which the city shines on
            let cloud = rough(x / h * 1.6 + t * 0.004, y / h * 7.0, 5, 41);
            let cloud = smooth(0.52, 0.85, cloud) * smooth(0.05, 0.5, v);
            color = mix(color, hex(0x8a5a86), cloud * 0.35);
            let moon = smooth(0.052, 0.052 - 1.5 / h, far);
            let crater = rough(x / h * 30.0, y / h * 30.0, 3, 5) * 0.25;
            mix(color, scale(hex(0xfff6dc), 1.0 - crater), moon)
        });
        match &mut self.star {
            Some((x, y, age)) => {
                *age += now.step;
                let long = smooth(0.0, 0.3, *age) * 0.20;
                let (hx, hy) = (*x + *age * 0.85, *y + *age * 0.34);
                let (a, b) = ((hx * h, hy * h), ((hx - long) * h, (hy - long * 0.4) * h));
                let much = smooth(0.9, 0.4, *age);
                let all = [(0.0, [1.0; 3], much), (1.0, hex(0x9fc9ff), 0.0)];
                sheet.line(a, b, h * 0.0026, &Ink::linear(a, b, &all));
                if *age > 0.9 {
                    self.star = None;
                }
            }
            None if self.has_stars && self.chance.is((now.step * 0.10).min(0.5)) => {
                self.star = Some((
                    self.chance.range(0.0, w / h * 0.8),
                    self.chance.range(0.02, 0.25),
                    0.0,
                ));
            }
            None => (),
        }
        for house in &self.houses {
            self.draw_house(sheet, house, t);
        }
        let count = self.panes.len().max(1);
        // Somebody comes home, and somebody goes to bed.
        for _ in 0..(now.step.min(1.0) * count as f32 * 0.012).ceil() as usize {
            let i = self.chance.below(count);
            let is_on = self.chance.is(self.lights);
            if let Some(pane) = self.panes.get_mut(i) {
                pane.goal = if is_on { 1.0 } else { 0.0 };
            }
        }
        for pane in &mut self.panes {
            pane.on += (pane.goal - pane.on).clamp(-now.step * 3.0, now.step * 3.0);
            let (x, y) = (pane.at.0 as f32 * dot, pane.at.1 as f32 * dot);
            let dark = Ink::plain([0.0, 0.0, 0.03], 0.28);
            let ink = match pane.on > 0.02 {
                true => Ink::plain(pane.color, pane.on),
                false => dark,
            };
            sheet.rect(x, y, dot * 1.8, dot * 2.3, &ink);
        }
        // The river has all of it again, in pieces.
        let (wide, high) = (w as usize, h as usize);
        let first = (end as usize).min(high);
        let (above, river) = sheet.map.data_mut().split_at_mut(first * wide * 4);
        rows(river, wide * 4, |i, row| {
            let deep = i as f32 / (h - end).max(1.0);
            let line = (i as f32 / dot).floor();
            let up = (end - 1.0 - i as f32 * (1.0 + deep * 1.3)).max(0.0) as usize;
            for x in 0..wide {
                let px = (x as f32 / dot).floor();
                let wave = soft(px * 0.05 + 3.0, line * 0.55 / (0.25 + deep) - t * 0.9, 51) - 0.5;
                let from = x as f32 + wave * dot * (4.0 + 22.0 * deep);
                let from = (from.max(0.0) as usize).min(wide - 1);
                let blur = (wave.abs() * 10.0 * dot * (0.3 + deep)) as usize;
                let from = (up.saturating_sub(blur) * wide + from) * 4;
                let crest = smooth(0.20, 0.42, wave) * 0.10;
                let keep = 0.62 - 0.25 * deep;
                for (k, tone) in [6.0, 8.0, 26.0].into_iter().enumerate() {
                    let seen = above.get(from + k).map_or(0.0, |c| f32::from(*c));
                    let color = seen * keep + tone + crest * 130.0;
                    row[x * 4 + k] = color.min(255.0) as u8;
                }
                row[x * 4 + 3] = 255;
            }
        });
        // The quay, with a lamp from time to time
        sheet.rect(
            0.0,
            end - dot,
            w,
            dot * 2.0,
            &Ink::plain(hex(0x05060f), 1.0),
        );
        let gap = 34.0 * dot;
        for i in 0..(w / gap) as usize + 1 {
            let x = (i as f32 + 0.4) * gap;
            let ink = Ink::plain(hex(0x05060f), 1.0);
            sheet.rect(x, end - 7.0 * dot, dot, 7.0 * dot, &ink);
            sheet.glow(
                x + dot * 0.5,
                end - 7.0 * dot,
                dot * 9.0,
                hex(0xffb45a),
                0.55,
            );
            sheet.glow(
                x + dot * 0.5,
                end + 6.0 * dot,
                dot * 5.0,
                hex(0xffb45a),
                0.25,
            );
            let lamp = Ink::plain(hex(0xfff0c8), 1.0);
            sheet.rect(x - dot * 0.5, end - 8.0 * dot, dot * 2.0, dot * 1.5, &lamp);
        }
    }
}

struct Drive(String);

impl Saver for Drive {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        let colors = match &*self.0 {
            "night" => [0x02040f, 0x2b3fae, 0xdfe8ff, 0x6d8cff],
            "mint" => [0x03201f, 0x1fb59a, 0xeaffb0, 0x9dffdf],
            "ember" => [0x140302, 0xd8330e, 0xffc23a, 0xff8a2a],
            "gray" => [0x08080a, 0x6b6d75, 0xf2f2f4, 0xc9ccd6],
            _ => [0x150425, 0xff3d8b, 0xffc53d, 0x35e0ff],
        };
        let colors = colors.map(hex);
        let sun = (
            w * 0.5 + (now.time * 0.05).sin() * h * 0.05,
            h * 0.47,
            h * 0.265,
        );
        let horizon = h * 0.60;
        sheet.shade(|x, y| {
            if y < horizon * 0.72 {
                let star = at((x / h * 400.0) as i32, (y / h * 400.0) as i32, 5);
                let blink = 0.5 + 0.5 * (now.time * 2.0 + star * 7000.0).sin();
                let color = fun::sunset(x, y, (w, h), sun, horizon, now.time * 0.9, colors);
                let is_free = (x - sun.0).hypot(y - sun.1) > sun.2 * 1.05;
                return add(
                    color,
                    [1.0; 3],
                    if star > 0.9972 && is_free {
                        blink * 0.8
                    } else {
                        0.0
                    },
                );
            }
            fun::sunset(x, y, (w, h), sun, horizon, now.time * 0.9, colors)
        });
    }
}

// The window

struct Window {
    wall: Vec<Color>,
    wide: usize,
    /// How thick the water is at each pixel
    water: Vec<f32>,
    drops: Vec<[f32; 4]>,
    left: f32,
    chance: Chance,
    /// How many drops come in a step, as a part of what is usual, and how large they are
    much: f32,
    size: f32,
    due: f32,
}

/// Something very soft, from a small version
pub(super) fn blur(all: &[Color], wide: usize, r: usize) -> Vec<Color> {
    let high = all.len() / wide;
    let mut out = all.to_vec();
    for _ in 0..2 {
        let from = out.clone();
        rows(&mut out, wide, |y, row| {
            let line = &from[y * wide..][..wide];
            let get = |x: isize| line[x.clamp(0, wide as isize - 1) as usize];
            let mut sum = [0.0; 3];
            let r = r as isize;
            (-r..=r).for_each(|x| sum = add(sum, get(x), 1.0));
            for (x, pixel) in row.iter_mut().enumerate() {
                *pixel = scale(sum, 1.0 / (2 * r + 1) as f32);
                let x = x as isize;
                sum = add(add(sum, get(x + r + 1), 1.0), get(x - r), -1.0);
            }
        });
        let from = out.clone();
        rows(&mut out, wide, |y, row| {
            let (a, b) = (y.saturating_sub(r), (y + r).min(high - 1));
            // Some lines are enough, as it is soft already.
            let step = (r / 6).max(1);
            let lines: Vec<_> = (a..=b).step_by(step).collect();
            for (x, pixel) in row.iter_mut().enumerate() {
                let sum = lines
                    .iter()
                    .fold([0.0; 3], |sum, y| add(sum, from[y * wide + x], 1.0));
                *pixel = scale(sum, 1.0 / lines.len() as f32);
            }
        });
    }
    out
}

impl Window {
    fn new(ask: &Ask) -> Self {
        let wall = ask.wall();
        let all: Vec<Color> = wall
            .data()
            .chunks(4)
            .map(|p| [0, 1, 2].map(|i| f32::from(p[i]) / 255.0))
            .collect();
        let wide = ask.size.0 as usize;
        // Outside, it is a dull day.
        let fog = ask.number("fog");
        let soft = blur(&all, wide, (ask.high() / 46.0 * fog) as usize + 1);
        let wall = soft
            .into_iter()
            .map(|c| {
                let gray = (c[0] + c[1] + c[2]) / 3.0;
                let dull = (0.30 * fog).min(0.9);
                scale(mix(c, [gray * 0.92, gray, gray * 1.06], dull), 0.66)
            })
            .collect();
        let mut window = Self {
            wall,
            wide,
            water: vec![0.0; all.len()],
            drops: Vec::new(),
            left: 0.0,
            chance: Chance::new(ask.seed),
            much: ask.number("rain"),
            size: ask.number("size"),
            due: 0.0,
        };
        for _ in 0..(900.0 * window.much) as usize {
            window.rain(ask.high());
        }
        window
    }

    fn rain(&mut self, h: f32) {
        let c = &mut self.chance;
        let high = self.water.len() / self.wide;
        let r = h * self.size * (0.0018 + 0.0075 * c.one().powi(3));
        let (x, y) = (c.one() * self.wide as f32, c.one() * high as f32);
        self.spot(x, y, r);
        if is_heavy(r, h * self.size) && self.drops.len() < (26.0 * self.much) as usize {
            self.drops.push([x, y, r, 0.0]);
        }
    }

    fn spot(&mut self, x: f32, y: f32, r: f32) {
        let high = self.water.len() / self.wide;
        let r = r.max(1.0);
        let (left, right) = (
            (x - r).max(0.0) as usize,
            ((x + r + 1.0).max(0.0) as usize).min(self.wide),
        );
        let (top, bottom) = (
            (y - r).max(0.0) as usize,
            ((y + r + 1.0).max(0.0) as usize).min(high),
        );
        for py in top..bottom {
            for px in left..right {
                let far = ((px as f32 + 0.5 - x) / r).hypot((py as f32 + 0.5 - y) / r);
                let thick = (1.0 - far * far).max(0.0).sqrt() * r;
                let pixel = &mut self.water[py * self.wide + px];
                *pixel = pixel.max(thick);
            }
        }
    }
}

fn is_heavy(r: f32, h: f32) -> bool {
    r > h * 0.0062
}

impl Saver for Window {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (_, h) = sheet.size();
        self.left = (self.left + now.step).min(0.1);
        const STEP: f32 = 1.0 / 60.0;
        while self.left > 0.0 {
            self.left -= STEP;
            self.due += 3.0 * self.much;
            while self.due >= 1.0 {
                self.due -= 1.0;
                self.rain(h);
            }
            // Small ones dry up.
            let wide = self.wide;
            rows(&mut self.water, wide, |_, row| {
                row.iter_mut()
                    .for_each(|w| *w = (*w - h * 0.0000030).max(0.0));
            });
            let mut drops = std::mem::take(&mut self.drops);
            for [x, y, r, speed] in &mut drops {
                // They wait, run, and wait again.
                let goal = if self.chance.is(0.015) {
                    self.chance.range(-0.25, 0.6).max(0.0) * h
                } else {
                    *speed
                };
                *speed += (goal - *speed) * 0.6;
                if *speed < h * 0.02 {
                    continue;
                }
                let before = *y;
                *y += *speed * STEP;
                *x += (soft(*y / h * 24.0, *x, 7) - 0.5) * h * 0.0024;
                // What it runs over gets dry, except for a few small drops.
                let high = self.water.len() / wide;
                let side = |v: f32, max: usize| (v.max(0.0) as usize).min(max);
                for py in side(before - *r * 1.4, high)..side(*y, high) {
                    let line = &mut self.water[py * wide..][..wide];
                    line[side(*x - *r * 1.1, wide)..side(*x + *r * 1.1, wide)].fill(0.0);
                }
                if self.chance.is(0.045) {
                    let small = *r * self.chance.range(0.16, 0.42);
                    let at = *x + self.chance.range(-0.3, 0.3) * *r;
                    self.spot(at, before - *r * 1.9, small);
                }
                self.spot(*x, *y, *r);
                self.spot(*x, *y - *r * 0.55, *r * 0.72);
            }
            drops.retain(|d| d[1] < h * 1.05);
            self.drops = drops;
        }
        let (water, wall, wide) = (&self.water, &self.wall, self.wide);
        let high = water.len() / wide;
        let fine = h / 720.0;
        sheet.shade(|x, y| {
            let (px, py) = (x as usize, y as usize);
            let i = py * wide + px;
            let fog = wall[i];
            let thick = water[i];
            if thick <= 0.0 {
                return fog;
            }
            let get = |x: usize, y: usize| water[y.min(high - 1) * wide + x.min(wide - 1)];
            let slope_x = get(px + 1, py) - get(px.saturating_sub(1), py);
            let slope_y = get(px, py + 1) - get(px, py.saturating_sub(1));
            let (sx, sy) = (
                (slope_x * 0.5).clamp(-1.0, 1.0),
                (slope_y * 0.5).clamp(-1.0, 1.0),
            );
            // A drop shows everything upside down.
            let from_x = (x + sx * 95.0 * fine).clamp(0.0, wide as f32 - 1.0) as usize;
            let from_y = (y + sy * 120.0 * fine).clamp(0.0, high as f32 - 1.0) as usize;
            let inside = wall[from_y * wide + from_x];
            let light = 1.28 + sy * 0.45 - sx * 0.08;
            let shine = smooth(0.35, 0.8, -sy) * smooth(0.5, 0.0, (sx + 0.25).abs()) * 0.45;
            let color = add(scale(inside, light), [1.0; 3], shine);
            mix(fog, color, smooth(0.0, 1.1 * fine, thick))
        });
    }
}

// Slime

struct Slime {
    wide: usize,
    trail: Vec<f32>,
    /// X, Y and where each one goes
    all: Vec<[f32; 3]>,
    hue: f32,
    left: f32,
    chance: Chance,
    age: f32,
    tint: Tint,
}

impl Slime {
    fn new(ask: &Ask) -> Self {
        let mut chance = Chance::new(ask.seed);
        let (w, h) = (ask.wide(), ask.high());
        let count = ((w * h * 0.13) as usize).min(110_000) as f32 * ask.number("amount");
        let count = (count as usize).min(200_000);
        let all = (0..count)
            .map(|_| {
                // Some begin in the middle, and the others anywhere.
                let angle = chance.range(0.0, TAU);
                let far = h * 0.30 * chance.one().sqrt();
                match chance.is(0.5) {
                    true => {
                        let at = [w / 2.0 + angle.cos() * far, h / 2.0 + angle.sin() * far];
                        [at[0].clamp(0.0, w - 1.0), at[1].clamp(0.0, h - 1.0), angle]
                    }
                    false => [chance.one() * w, chance.one() * h, angle],
                }
            })
            .collect();
        Self {
            wide: ask.size.0 as usize,
            trail: vec![0.0; (ask.size.0 * ask.size.1) as usize],
            all,
            hue: chance.range(0.10, 0.95),
            left: 0.0,
            chance,
            age: 0.0,
            tint: ask.tint(),
        }
    }

    fn go(&mut self) {
        self.age += 1.0 / 60.0;
        let (wide, high) = (self.wide, self.trail.len() / self.wide);
        let (w, h) = (wide as f32, high as f32);
        let size = h / 540.0;
        let (trail, seed) = (&self.trail, self.chance.below(1 << 30) as u32);
        // What they like changes slowly, so the roads never stay as they are.
        let angle = 0.42 + 0.34 * (self.age * 0.11).sin();
        let far = (6.5 + 3.5 * (self.age * 0.073).sin()) * size;
        rows(&mut self.all, 1024, |k, part| {
            go_on(part, k, trail, (w, h), (angle, far, size), seed)
        });
        let rest = self.all.len() / 1024 * 1024;
        go_on(
            &mut self.all[rest..],
            9999,
            trail,
            (w, h),
            (angle, far, size),
            seed,
        );
        // A few begin somewhere else, so new roads come up.
        for _ in 0..self.all.len() / 900 {
            let i = self.chance.below(self.all.len());
            self.all[i] = [
                self.chance.one() * w,
                self.chance.one() * h,
                self.chance.range(0.0, TAU),
            ];
        }
        for [x, y, _] in &self.all {
            let i = (*y as usize).min(high - 1) * wide + (*x as usize).min(wide - 1);
            self.trail[i] = (self.trail[i] + 0.16).min(3.0);
        }
        let old = self.trail.clone();
        rows(&mut self.trail, wide, |y, row| {
            let (up, down) = (
                if y == 0 { high - 1 } else { y - 1 },
                if y + 1 == high { 0 } else { y + 1 },
            );
            for (x, pixel) in row.iter_mut().enumerate() {
                let (left, right) = (
                    if x == 0 { wide - 1 } else { x - 1 },
                    if x + 1 == wide { 0 } else { x + 1 },
                );
                let of = |x: usize, y: usize| old[y * wide + x];
                let around = of(left, y) + of(right, y) + of(x, up) + of(x, down);
                *pixel = (of(x, y) * 0.46 + around * 0.135) * 0.935;
            }
        });
    }
}

fn go_on(
    part: &mut [[f32; 3]],
    number: usize,
    trail: &[f32],
    (w, h): (f32, f32),
    (angle, far, size): (f32, f32, f32),
    seed: u32,
) {
    let wide = w as usize;
    for (i, [x, y, way]) in part.iter_mut().enumerate() {
        let smell = |turn: f32| {
            let (sin, cos) = (*way + turn).sin_cos();
            let (px, py) = (
                (*x + cos * far).rem_euclid(w),
                (*y + sin * far).rem_euclid(h),
            );
            trail[((py as usize).min(h as usize - 1) * wide + (px as usize).min(wide - 1))
                .min(trail.len() - 1)]
        };
        let (left, front, right) = (smell(-angle), smell(0.0), smell(angle));
        let luck = at(i as i32, number as i32, seed);
        *way += match () {
            _ if front >= left && front >= right => (luck - 0.5) * 0.10,
            _ if left > right => -0.38 * (0.5 + luck),
            _ => 0.38 * (0.5 + luck),
        };
        let (sin, cos) = way.sin_cos();
        (*x, *y) = (
            (*x + cos * 1.25 * size).rem_euclid(w),
            (*y + sin * 1.25 * size).rem_euclid(h),
        );
    }
}

impl Saver for Slime {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        self.left = (self.left + now.step).min(0.05);
        while self.left > 0.0 {
            self.left -= 1.0 / 60.0;
            self.go();
        }
        let (hue, tint) = (self.hue + now.time * 0.003, self.tint);
        let colors = [
            hex(0x04050b),
            tint.hsv(hue + 0.55, 0.85, 0.28),
            tint.hsv(hue + 0.15, 0.85, 0.75),
            tint.hsv(hue, 0.70, 1.0),
            mix(tint.hsv(hue, 0.4, 1.0), [1.0; 3], 0.5),
        ];
        let (trail, wide) = (&self.trail, self.wide);
        sheet.shade(|x, y| {
            let much = trail[y as usize * wide + x as usize];
            ramp(&colors, 1.0 - (-much * 1.15).exp())
        });
    }
}
