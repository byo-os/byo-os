//! Those that aren't serious

use std::f32::consts::PI;

use tiny_skia::{Path, PathBuilder, Pixmap, Transform};

use super::{About, Ask, Group, Now, Saver};
use crate::draw::{Color, Ink, Sheet, add, hex, mix, polygon, put, rounded, scale, smooth};
use crate::noise::{Chance, at, rough, soft};
use crate::text::{self, Font};
use crate::walls::fun;

pub const ALL: &[About] = &[
    About {
        id: "winged-breakfast",
        label: tr_later!("Winged Breakfast"),
        group: Group::Fun,
        note: tr_later!("It is the most important meal of the day, and it is leaving."),
        themes: &["cupertino-vintage", "redmond-vintage"],
        lines: 1080,
        make: |ask| Box::new(Breakfast::new(ask)),
    },
    About {
        id: "counting-sheep",
        label: tr_later!("Counting Sheep"),
        group: Group::Fun,
        note: tr_later!("Your computer tries to fall asleep."),
        themes: &["paper", "mountain-view-classic"],
        lines: 1080,
        make: |ask| Box::new(Sheep::new(ask)),
    },
    About {
        id: "crash-screens",
        label: tr_later!("Museum of Crashes"),
        group: Group::Fun,
        note: tr_later!("How computers of all times said sorry. Nothing is broken, really."),
        themes: &["menlo-classic", "redmond-vintage", "cupertino-vintage"],
        lines: 1080,
        make: |ask| Box::new(Crashes(ask.seed)),
    },
    About {
        id: "sand-clock",
        label: tr_later!("Sand Clock"),
        group: Group::Fun,
        note: tr_later!("Sand falls, and becomes the time."),
        themes: &["menlo-classic"],
        lines: 1080,
        make: |ask| Box::new(Sand::new(ask)),
    },
    About {
        id: "black-hole",
        label: tr_later!("Black Hole"),
        group: Group::Fun,
        note: tr_later!("Bends light, and eats an office chair from time to time."),
        themes: &["redwood-classic"],
        lines: 540,
        make: |ask| Box::new(Hole(ask.seed as f32 % 50.0)),
    },
    About {
        id: "melting",
        label: tr_later!("Melting Screen"),
        group: Group::Fun,
        note: tr_later!("Your wallpaper gets too warm."),
        themes: &["workstation-classic", "redmond-classic"],
        lines: 720,
        make: |ask| Box::new(Melting::new(ask)),
    },
];

// Breakfast

struct Breakfast {
    /// X, Y, how large, how fast, what, and when it began to fly
    all: Vec<[f32; 6]>,
}

impl Breakfast {
    fn new(ask: &Ask) -> Self {
        let mut chance = Chance::new(ask.seed);
        let wide = ask.wide() / ask.high();
        let count = (wide * 13.0).ceil() as usize;
        let mut all: Vec<[f32; 6]> = (0..count)
            .map(|i| {
                [
                    (i as f32 + chance.range(0.1, 0.9)) / count as f32 * (wide + 1.4),
                    chance.range(0.0, 1.5),
                    chance.range(0.062, 0.125),
                    0.0,
                    chance.below(6) as f32,
                    chance.range(0.0, 9.0),
                ]
            })
            .collect();
        all.iter_mut().for_each(|one| one[3] = one[2] * 1.3);
        all.sort_by(|a, b| a[2].total_cmp(&b[2]));
        Self { all }
    }
}

fn of(f: impl Fn(&mut PathBuilder)) -> Option<Path> {
    let mut path = PathBuilder::new();
    f(&mut path);
    path.finish()
}

/// Draws shapes of something that is at most 1 in each direction
struct Pen<'a>(&'a mut Sheet, Transform);

impl Pen<'_> {
    fn fill(&mut self, path: Option<Path>, color: Color) {
        self.ink(path, &Ink::plain(color, 1.0));
    }

    fn ink(&mut self, path: Option<Path>, ink: &Ink) {
        if let Some(path) = path {
            self.0.place(&path, ink, self.1);
        }
    }

    fn line(&mut self, path: Option<Path>, color: Color, width: f32) {
        let size = self.1.get_scale().0;
        if let Some(path) = path.and_then(|p| p.transform(self.1)) {
            self.0.stroke(&path, &Ink::plain(color, 1.0), width * size);
        }
    }
}

/// A wing from its root at 0 to the upper right
fn wing(pen: &mut Pen, beat: f32, is_behind: bool) {
    let up = Transform::from_row(1.0, 0.0, -0.25 * beat, beat, 0.10, -0.12);
    let before = pen.1;
    pen.1 = pen.1.pre_concat(up);
    let white = if is_behind {
        hex(0xc9d3e6)
    } else {
        hex(0xf7f9ff)
    };
    for (i, (long, turn)) in [(1.15, 0.0), (1.02, 0.22), (0.86, 0.46), (0.66, 0.72)]
        .into_iter()
        .enumerate()
    {
        let feather = of(|p| {
            p.move_to(0.0, 0.0);
            p.quad_to(long * 0.35, -0.26, long, -0.06);
            p.quad_to(long * 0.55, 0.16, 0.0, 0.16);
            p.close();
        });
        let turned = feather.and_then(|f| f.transform(Transform::from_rotate(-62.0 + turn * 62.0)));
        pen.fill(turned.clone(), scale(white, 1.0 - i as f32 * 0.045));
        pen.line(turned, hex(0x8b9bbb), 0.018);
    }
    pen.1 = before;
}

fn food(pen: &mut Pen, what: usize, time: f32) {
    let dark = hex(0x4a2b16);
    match what {
        0 => {
            // A toaster, with something in it that is soon done
            let out = smooth(0.55, 0.95, (time * 0.7).sin()) * 0.34;
            let bread = of(|p| {
                let y = -0.48 - out;
                p.move_to(-0.34, y + 0.5);
                p.line_to(-0.34, y + 0.02);
                p.cubic_to(-0.48, y - 0.20, 0.48, y - 0.20, 0.34, y + 0.02);
                p.line_to(0.34, y + 0.5);
                p.close();
            });
            pen.fill(bread.clone(), hex(0xd99a4e));
            pen.line(bread, hex(0x8f5622), 0.05);
            let body = rounded(-0.72, -0.40, 1.44, 0.92, 0.24);
            let steel = [
                (0.0, hex(0xf4f8ff), 1.0),
                (0.35, hex(0xaebdd4), 1.0),
                (0.55, hex(0xe6eefb), 1.0),
                (1.0, hex(0x6d7c98), 1.0),
            ];
            pen.ink(
                body.clone(),
                &Ink::linear((0.0, -0.40), (0.0, 0.52), &steel),
            );
            pen.line(body, hex(0x3c4761), 0.03);
            pen.fill(rounded(-0.46, -0.37, 0.92, 0.07, 0.035), hex(0x2c3448));
            pen.fill(rounded(-0.62, 0.48, 0.30, 0.09, 0.03), hex(0x2c3448));
            pen.fill(rounded(0.32, 0.48, 0.30, 0.09, 0.03), hex(0x2c3448));
            pen.fill(
                rounded(0.64, -0.10 - out * 0.5, 0.20, 0.10, 0.03),
                hex(0x2c3448),
            );
        }
        1 => {
            let slice = of(|p| {
                p.move_to(-0.46, 0.52);
                p.line_to(-0.46, -0.06);
                p.cubic_to(-0.78, -0.30, -0.52, -0.60, -0.22, -0.55);
                p.quad_to(0.0, -0.62, 0.22, -0.55);
                p.cubic_to(0.52, -0.60, 0.78, -0.30, 0.46, -0.06);
                p.line_to(0.46, 0.52);
                p.close();
            });
            pen.fill(slice.clone(), hex(0xf0c884));
            pen.line(slice, hex(0x9a5b25), 0.10);
            // Butter
            let butter = rounded(-0.17, -0.17, 0.34, 0.30, 0.05);
            let butter = butter.and_then(|b| b.transform(Transform::from_rotate(12.0)));
            pen.fill(butter.clone(), hex(0xffe36a));
            pen.line(butter, hex(0xe0b93a), 0.02);
        }
        2 => {
            // An egg
            let white = of(|p| {
                p.move_to(-0.70, 0.02);
                p.cubic_to(-0.76, -0.42, -0.24, -0.34, -0.10, -0.50);
                p.cubic_to(0.14, -0.72, 0.36, -0.36, 0.56, -0.28);
                p.cubic_to(0.92, -0.10, 0.62, 0.22, 0.44, 0.34);
                p.cubic_to(0.20, 0.62, -0.10, 0.40, -0.30, 0.46);
                p.cubic_to(-0.62, 0.50, -0.68, 0.24, -0.70, 0.02);
                p.close();
            });
            pen.fill(white.clone(), hex(0xfffdf6));
            pen.line(white, hex(0xe2cfae), 0.035);
            let yolk = [
                (0.0, hex(0xffe27a), 1.0),
                (0.6, hex(0xffb81f), 1.0),
                (1.0, hex(0xf08a10), 1.0),
            ];
            pen.ink(
                PathBuilder::from_circle(0.0, -0.06, 0.25),
                &Ink::radial((-0.07, -0.15), 0.34, &yolk),
            );
            pen.fill(PathBuilder::from_circle(-0.09, -0.16, 0.05), [1.0; 3]);
        }
        3 => {
            // A croissant
            let parts: [(f32, f32, f32, f32); 7] = [
                (-0.66, 0.30, 0.17, 0.0),
                (0.66, 0.30, 0.17, 0.0),
                (-0.50, 0.06, 0.25, 0.1),
                (0.50, 0.06, 0.25, 0.1),
                (-0.26, -0.12, 0.31, 0.2),
                (0.26, -0.12, 0.31, 0.2),
                (0.0, -0.18, 0.36, 0.3),
            ];
            for (x, y, r, light) in parts {
                let color = mix(hex(0xb86a22), hex(0xe7a648), light / 0.3);
                let part = PathBuilder::from_circle(0.0, 0.0, r).and_then(|c| {
                    c.transform(
                        Transform::from_scale(0.72, 1.0)
                            .post_rotate(x * 58.0)
                            .post_translate(x, y),
                    )
                });
                let all = [
                    (0.0, mix(color, hex(0xffe0a0), 0.45), 1.0),
                    (1.0, scale(color, 0.82), 1.0),
                ];
                pen.ink(part.clone(), &Ink::linear((0.0, y - r), (0.0, y + r), &all));
                pen.line(part, hex(0x7c4313), 0.022);
            }
        }
        4 => {
            // Coffee, which should not be held like this
            pen.line(
                of(|p| {
                    p.move_to(0.44, -0.16);
                    p.cubic_to(0.86, -0.24, 0.82, 0.28, 0.36, 0.20);
                }),
                hex(0xf3f0ea),
                0.11,
            );
            let cup = of(|p| {
                p.move_to(-0.52, -0.32);
                p.line_to(0.52, -0.32);
                p.cubic_to(0.52, 0.20, 0.30, 0.52, 0.0, 0.52);
                p.cubic_to(-0.30, 0.52, -0.52, 0.20, -0.52, -0.32);
                p.close();
            });
            let china = [(0.0, hex(0xffffff), 1.0), (1.0, hex(0xb9c2d4), 1.0)];
            pen.ink(cup, &Ink::linear((-0.5, 0.0), (0.6, 0.2), &china));
            pen.fill(
                of(|p| {
                    p.push_oval(
                        tiny_skia::Rect::from_xywh(-0.52, -0.43, 1.04, 0.22)
                            .expect("it isn't empty"),
                    )
                }),
                hex(0xf6f4ef),
            );
            pen.fill(
                of(|p| {
                    p.push_oval(
                        tiny_skia::Rect::from_xywh(-0.45, -0.395, 0.90, 0.15)
                            .expect("it isn't empty"),
                    )
                }),
                dark,
            );
            for i in 0..3 {
                let x = -0.22 + 0.22 * i as f32;
                let t = time * 2.6 + i as f32;
                let steam = of(|p| {
                    p.move_to(x, -0.50);
                    p.cubic_to(
                        x + 0.10 * t.sin(),
                        -0.66,
                        x - 0.10 * t.sin(),
                        -0.78,
                        x + 0.05 * t.cos(),
                        -0.95,
                    );
                });
                pen.line(steam, hex(0x8f97ac), 0.035);
            }
        }
        _ => {
            // Pancakes
            for i in 0..3 {
                let y = 0.36 - 0.20 * i as f32;
                let cake = rounded(-0.64, y - 0.13, 1.28, 0.24, 0.12);
                let all = [(0.0, hex(0xe9b25c), 1.0), (1.0, hex(0xa9672a), 1.0)];
                pen.ink(
                    cake.clone(),
                    &Ink::linear((0.0, y - 0.12), (0.0, y + 0.10), &all),
                );
                pen.line(cake, hex(0x7f4818), 0.022);
            }
            let syrup = of(|p| {
                p.move_to(-0.50, -0.16);
                p.cubic_to(-0.40, -0.24, 0.40, -0.24, 0.50, -0.16);
                p.cubic_to(0.58, -0.06, 0.48, 0.28, 0.42, 0.16);
                p.cubic_to(0.36, -0.02, 0.24, -0.04, 0.16, 0.0);
                p.cubic_to(0.10, 0.04, 0.10, 0.42, 0.02, 0.36);
                p.cubic_to(-0.06, 0.30, 0.0, 0.0, -0.20, -0.02);
                p.cubic_to(-0.34, -0.02, -0.28, 0.14, -0.38, 0.12);
                p.cubic_to(-0.46, 0.10, -0.58, -0.08, -0.50, -0.16);
                p.close();
            });
            pen.fill(syrup, hex(0x8a3b0c));
            let butter = rounded(-0.15, -0.30, 0.30, 0.14, 0.03);
            pen.fill(butter.clone(), hex(0xffe98a));
            pen.line(butter, hex(0xe0b93a), 0.02);
        }
    }
}

impl Saver for Breakfast {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        sheet.shade(|_, y| mix(hex(0x05060f), hex(0x141a33), y / h));
        let wide = w / h;
        let step = now.step.min(0.5);
        for [x, y, size, speed, what, shift] in &mut self.all {
            *x -= *speed * step;
            *y += *speed * step * 0.56;
            if *x < -0.2 || *y > 1.25 {
                // Again from the upper right corner
                let t = at((*shift * 999.0) as i32, now.time as i32, 3) * (wide + 0.9);
                (*x, *y) = (
                    t.min(wide + 0.2) + 0.2,
                    if t > wide { (t - wide) * 0.8 } else { -0.2 },
                );
                *what = ((*what as usize + 1) % 6) as f32;
            }
            let t = now.time * (1.3 + 0.09 / *size * 0.4) + *shift;
            let beat = (t * 5.2).sin();
            let to = put(
                *x * h,
                (*y + beat * -0.006) * h,
                0.06 * (t * 0.7).sin() - 0.10,
                *size * h,
            );
            let mut pen = Pen(sheet, to);
            wing(&mut pen, 0.35 + beat * 0.95, true);
            food(&mut pen, *what as usize, t);
            pen.1 = pen.1.pre_translate(-0.16, 0.02);
            wing(&mut pen, 0.30 + beat * 1.05, false);
        }
    }
}

// Sheep

struct Sheep {
    count: u32,
    /// How far the one that jumps is, from 0 to 1
    part: f32,
    size: f32,
    is_black: bool,
    chance: Chance,
}

impl Sheep {
    fn new(ask: &Ask) -> Self {
        Self {
            count: 0,
            part: 0.0,
            size: 1.0,
            is_black: false,
            chance: Chance::new(ask.seed),
        }
    }
}

impl Saver for Sheep {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        // It gets more tired with each of them, until it starts again.
        let tired = smooth(0.0, 40.0, (self.count % 60) as f32);
        let before = self.part;
        self.part += now.step.min(0.5) * (0.27 - 0.13 * tired);
        if before < 0.5 && self.part >= 0.5 {
            self.count += 1;
        }
        if self.part > 1.0 {
            self.part = 0.0;
            self.size = self.chance.range(0.82, 1.12);
            self.is_black = self.chance.is(0.1);
        }
        sheet.shade(|x, y| {
            let v = y / h;
            let color = mix(hex(0x0b1030), hex(0x3a3468), smooth(0.0, 0.8, v));
            let star = at((x / h * 330.0) as i32, (y / h * 330.0) as i32, 4);
            let blink = 0.5 + 0.5 * (now.time + star * 4000.0).sin();
            add(
                color,
                [1.0; 3],
                if star > 0.9965 && v < 0.6 {
                    blink * 0.8
                } else {
                    0.0
                },
            )
        });
        let (mx, my, r) = (w * 0.83, h * 0.19, h * 0.085);
        sheet.glow(mx, my, r * 4.0, hex(0xffeebb), 0.22);
        sheet.circle(mx, my, r, &Ink::plain(hex(0xfff3cf), 1.0));
        sheet.circle(
            mx - r * 0.42,
            my - r * 0.20,
            r * 0.94,
            &Ink::plain(hex(0x171a40), 1.0),
        );
        for (x, y, size, speed) in [
            (0.2, 0.17, 0.07, 0.006),
            (0.55, 0.28, 0.05, 0.009),
            (0.8, 0.10, 0.04, 0.004),
        ] {
            let x = (x + now.time * speed).rem_euclid(1.3) - 0.15;
            fun::puff(
                sheet,
                x * w,
                y * h,
                size * h,
                hex(0x6a69a0),
                hex(0x4b4880),
                0.55,
            );
        }
        for (k, (top, a, b)) in [(0.70, 0x27406a, 0x1c2c55), (0.80, 0x2b5a4a, 0x142c34)]
            .into_iter()
            .enumerate()
        {
            let k = k as f32;
            let points: Vec<_> = (0..=8)
                .map(|i| {
                    let x = (i as f32 / 8.0 * 1.2 - 0.1) * w;
                    (x, h * (top + 0.028 * (i as f32 * 1.1 + k * 2.0).sin()))
                })
                .collect();
            if let Some(path) = crate::draw::below(&points, h * 1.1) {
                let all = [(0.0, hex(a), 1.0), (1.0, hex(b), 1.0)];
                sheet.fill(&path, &Ink::linear((0.0, top * h), (0.0, h), &all));
            }
        }
        // The fence
        let (fx, ground) = (w * 0.5, h * 0.885);
        let wood = Ink::plain(hex(0xb78a5c), 1.0);
        for i in -2..=2 {
            let x = fx + i as f32 * h * 0.060;
            let post = [
                (-0.011, 0.0),
                (-0.011, -0.125),
                (0.0, -0.145),
                (0.011, -0.125),
                (0.011, 0.0),
            ];
            let lean = i as f32 * 0.006;
            if let Some(path) =
                polygon(&post.map(|(a, b)| (x + (a - lean * b * 9.0) * h, ground + b * h)))
            {
                sheet.fill(&path, &wood);
            }
        }
        for y in [0.045, 0.095] {
            let (a, b) = (
                (fx - h * 0.15, ground - y * h),
                (fx + h * 0.15, ground - (y + 0.004) * h),
            );
            sheet.line(a, b, h * 0.013, &Ink::plain(hex(0x9a7046), 1.0));
        }
        // Those that wait and those that are done
        let wool = hex(0xe9e6f2);
        for i in 0..4 {
            let bob = ((now.time * 2.0 + i as f32).sin()).max(0.0) * 0.003;
            let x =
                w * 0.5 - h * (0.52 + i as f32 * 0.19) + smooth(0.85, 1.0, self.part) * h * 0.19;
            fun::sheep(sheet, x, ground - h * (0.052 + bob), h * 0.05, wool, false);
        }
        let t = self.part;
        let x = w * 0.5 + h * (-0.33 + t * 1.0) + smooth(0.75, 1.0, t) * (w * 0.5);
        let jump = (((t - 0.14) / 0.42).clamp(0.0, 1.0) * PI).sin();
        let hop = (t * 60.0).sin().abs() * 0.008 * if jump > 0.0 { 0.0 } else { 1.0 };
        let own = if self.is_black { hex(0x4a4658) } else { wool };
        fun::sheep(
            sheet,
            x,
            ground - h * (0.052 + 0.20 * jump + hop),
            h * 0.05 * self.size,
            own,
            false,
        );
        // How many there were
        if self.count > 0 {
            let pop = 1.0 + 0.25 * smooth(0.66, 0.5, t) * smooth(0.49, 0.52, t);
            let number = self.count.to_string();
            if let Some(path) = text::centered(&number, Font::Round, h * 0.19) {
                let ink = Ink::plain(hex(0xfff3cf), 0.92);
                sheet.place(&path, &ink, put(w * 0.5, h * 0.36, 0.0, pop));
            }
            let word = match self.count % 60 {
                0..8 => "sheep",
                8..20 => "sheeep",
                20..32 => "sheeeeep…",
                32..46 => "zzsheezz",
                _ => "zzzzzzz",
            };
            let word = if self.count == 1 {
                "sheep, so far"
            } else {
                word
            };
            if let Some(path) = text::centered(word, Font::Round, h * 0.040) {
                sheet.place(
                    &path,
                    &Ink::plain(hex(0xb9b4e0), 0.9),
                    put(w * 0.5, h * 0.485, 0.0, 1.0),
                );
            }
        }
    }
}

// Crashes

struct Crashes(u64);

struct Page {
    back: u32,
    ink: u32,
    font: Font,
    /// How many lines there are from top to bottom
    lines: f32,
    /// In the middle, or from the upper left corner
    is_middle: bool,
    text: &'static str,
}

const PAGES: [Page; 9] = [
    Page {
        back: 0x0000a8,
        ink: 0xffffff,
        font: Font::Mono,
        lines: 21.0,
        is_middle: true,
        text: "BYO/OS\n\nA screen saver has occurred at 0028:C0FFEE00. The current\napplication will not be terminated.\n\n*  Press any key to go back to what you were doing.\n*  Press CTRL+ALT+DEL to feel something.\n\nPress any key to continue _",
    },
    Page {
        back: 0x0078d7,
        ink: 0xffffff,
        font: Font::Round,
        lines: 22.0,
        is_middle: false,
        text: "\n\n :(\n\n Your PC ran into a problem that it couldn’t handle,\n and now it needs a hug.\n\n %% complete\n\n If you want to know more, you can search online later\n for this error: NOT_ACTUALLY_AN_ERROR",
    },
    Page {
        back: 0x000000,
        ink: 0xff2020,
        font: Font::Mono,
        lines: 26.0,
        is_middle: false,
        text: "\n#\n       Software Failure.    Press left mouse button to continue.\n\n                 Meditation #00000004.0000CAFE\n#",
    },
    Page {
        back: 0x000000,
        ink: 0xd8d8d8,
        font: Font::Mono,
        lines: 38.0,
        is_middle: false,
        text: "[    0.000000] Linux version 2.6.byo (root@localhost) #1 SMP\n[    0.131072] BUG: unable to handle kernel boredom at 0000000000000042\n[    0.131080] IP: [<ffffffff810c0de5>] look_out_of_window+0x2a/0x1f0\n[    0.131093] Oops: 0002 [#1] PREEMPT SMP\n[    0.131101] CPU: 0 PID: 1 Comm: init Not tainted, just tired\n[    0.131117] Call Trace:\n[    0.131121]  [<ffffffff8107beef>] ? count_sheep+0x80/0x80\n[    0.131126]  [<ffffffff810face0>] make_tea+0x1e/0x30\n[    0.131131]  [<ffffffff8100b1e5>] wait_for_human+0xff/0x100\n[    0.131140] Code: 48 65 6c 6c 6f 20 74 68 65 72 65 21\n[    0.131152] ---[ end trace 7e57ab1e0ff1ce ]---\n[    0.131160] Kernel panic - not syncing: Attempted to take a nap!",
    },
    Page {
        back: 0x3a3a3c,
        ink: 0xffffff,
        font: Font::Round,
        lines: 24.0,
        is_middle: true,
        text: "You need to restart your afternoon.\nHold down the power nap for several minutes,\nor press the snooze button.\n\nVeuillez redémarrer votre après-midi.\n\nSie müssen Ihren Nachmittag neu starten.\n\nDebe reiniciar la tarde.",
    },
    Page {
        back: 0x000000,
        ink: 0xc8c8c8,
        font: Font::Mono,
        lines: 30.0,
        is_middle: false,
        text: "Starting BYO-DOS...\n\nC:\\>dir *.fun\n\n Volume in drive C is COFFEE\n Directory of C:\\\n\nFile not found\n\nC:\\>work\nNot ready reading drive A\nAbort, Retry, Fail? r\n\nNot ready reading drive A\nAbort, Retry, Fail? r\n\nNot ready reading human\nAbort, Retry, Coffee? _",
    },
    Page {
        back: 0x1d2b53,
        ink: 0x9fb4ff,
        font: Font::Mono,
        lines: 25.0,
        is_middle: false,
        text: "\n     **** BYO 64 BASIC V2 ****\n\n  64K RAM SYSTEM  38911 BASIC BYTES FREE\n\n READY.\n 10 PRINT \"GO OUTSIDE \";\n 20 GOTO 10\n RUN\n GO OUTSIDE GO OUTSIDE GO OUTSIDE\n GO OUTSIDE GO OUTSIDE GO OUTSIDE\n GO OUTSIDE GO OUTSI\n BREAK IN 10\n READY.\n _",
    },
    Page {
        back: 0x003c3c,
        ink: 0x7dffb0,
        font: Font::Mono,
        lines: 30.0,
        is_middle: false,
        text: "\n PANIC: cpu 0: nobody at keyboard, and it’s quiet\n\n syncing thoughts... 12 7 3 1 done\n dumping to dev 1b, offset 1337\n dump succeeded, whatever that means\n\n >> boot -flags dream\n\n rebooting... rebooting... maybe later\n\n ok _",
    },
    Page {
        back: 0xffffff,
        ink: 0x000000,
        font: Font::Pixel,
        lines: 26.0,
        is_middle: true,
        text: "Sorry, a system smile occurred.\n\n“Finder’s Keepers”\nerror type 1 (nobody is here)\n\n[ Restart ]      [ Resume ]",
    },
];

impl Saver for Crashes {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        const LONG: f32 = 12.0;
        let (w, h) = sheet.size();
        let number = (now.time / LONG) as usize;
        let t = now.time % LONG;
        let mut chance = Chance::new(self.0 ^ (number / PAGES.len()) as u64);
        let mut order: Vec<_> = (0..PAGES.len()).collect();
        chance.shuffle(&mut order);
        let page = &PAGES[order[number % PAGES.len()]];
        let (back, ink) = (hex(page.back), hex(page.ink));
        sheet.clear(back);
        if t < 0.35 {
            return sheet.clear([0.0; 3]);
        }
        let is_slow = !page.is_middle && page.font == Font::Mono;
        let percent = ((t - 0.5) * 11.0).clamp(0.0, 100.0) as u32;
        let text = page.text.replace("%%", &format!("{percent}%"));
        let line = (h / page.lines).min(w / 44.0);
        // Typed a few characters after the other, where that fits
        let count = if is_slow {
            ((t - 0.4) * 190.0) as usize
        } else {
            usize::MAX
        };
        let all: Vec<&str> = text.lines().collect();
        let long = all
            .iter()
            .map(|l| text::line(l, page.font).1)
            .fold(0.0, f32::max);
        let size = (line * 0.84).min(w * 0.92 / long.max(1.0));
        let line = size / 0.84;
        let high = all.len() as f32 * line;
        let (left, top) = match page.is_middle {
            true => ((w - long * size) / 2.0, (h - high) / 2.0),
            false => (w * 0.03, h * 0.045),
        };
        let mut done = 0;
        for (i, words) in all.iter().enumerate() {
            if done >= count {
                break;
            }
            let part: String = words.chars().take(count - done).collect();
            done += words.chars().count() + 6;
            let y = top + (i as f32 + 0.8) * line;
            let is_face = words.trim() == ":(";
            let (part, size) = if is_face {
                (part, size * 4.0)
            } else {
                (part, size)
            };
            let is_blink = (now.time * 1.6).fract() < 0.5;
            let part = if is_blink {
                part.replace('_', " ")
            } else {
                part
            };
            let (path, wide) = text::line(&part, page.font);
            // The name on top is in a box.
            let is_head = i == 0 && page.back == 0x0000a8;
            let x = if is_head {
                (w - wide * size) / 2.0
            } else {
                left
            };
            let color = if is_head { back } else { ink };
            if is_head {
                sheet.rect(
                    x - size * 0.5,
                    y - size,
                    wide * size + size,
                    size * 1.3,
                    &Ink::plain(hex(0xaaaaaa), 1.0),
                );
            }
            if let Some(path) = path {
                let lift = if is_face { size * 0.15 } else { 0.0 };
                sheet.place(&path, &Ink::plain(color, 1.0), put(x, y + lift, 0.0, size));
            }
        }
        if page.back == 0 && page.ink == 0xff2020 && (now.time * 1.1).fract() < 0.6 {
            // The red frame
            let thick = line * 0.35;
            let (x, y, high) = (w * 0.02, h * 0.03, line * 7.0);
            for (x, y, w, h) in [
                (x, y, w * 0.96, thick),
                (x, y + high - thick, w * 0.96, thick),
                (x, y, thick, high),
                (w * 0.98 - thick, y, thick, high),
            ] {
                sheet.rect(x, y, w, h, &Ink::plain(ink, 1.0));
            }
        }
        if page.text.starts_with("\n#") {
            // What marks where that frame is isn't for people.
            sheet.rect(
                w * 0.03 - 1.0,
                h * 0.045 + line,
                size * 0.7,
                line,
                &Ink::plain(back, 1.0),
            );
            sheet.rect(
                w * 0.03 - 1.0,
                h * 0.045 + line * 5.0,
                size * 0.7,
                line,
                &Ink::plain(back, 1.0),
            );
        }
        if page.back == 0xffffff {
            // A box around it, and a bomb that was never lit
            let (bw, bh) = (long * size + line * 5.0, high + line * 3.0);
            let (x, y) = ((w - bw) / 2.0, (h - bh) / 2.0);
            let ink = Ink::plain([0.0; 3], 1.0).sharp();
            let thin = (h / 400.0).max(1.0).round();
            for inset in [0.0, thin * 3.0] {
                let much = if inset == 0.0 { thin } else { thin * 2.0 };
                let (x, y, bw, bh) = (x + inset, y + inset, bw - inset * 2.0, bh - inset * 2.0);
                for (x, y, w, h) in [
                    (x, y, bw, much),
                    (x, y + bh - much, bw, much),
                    (x, y, much, bh),
                    (x + bw - much, y, much, bh),
                ] {
                    sheet.rect(x, y, w, h, &ink);
                }
            }
            let (bx, by, r) = (x + line * 1.6, y + line * 2.4, line * 0.62);
            sheet.circle(bx, by, r, &Ink::plain([0.0; 3], 1.0));
            sheet.circle(
                bx - r * 0.35,
                by - r * 0.35,
                r * 0.18,
                &Ink::plain([1.0; 3], 1.0),
            );
            sheet.line(
                (bx + r * 0.5, by - r * 0.7),
                (bx + r * 1.0, by - r * 1.4),
                thin * 1.6,
                &Ink::plain([0.0; 3], 1.0),
            );
            // It wears a smile.
            let mut smile = PathBuilder::new();
            smile.move_to(bx - r * 0.35, by + r * 0.2);
            smile.quad_to(bx, by + r * 0.65, bx + r * 0.35, by + r * 0.2);
            if let Some(smile) = smile.finish() {
                sheet.stroke(&smile, &Ink::plain([1.0; 3], 1.0), thin * 1.2);
            }
        }
    }
}

// Sand

struct Sand {
    wide: usize,
    high: usize,
    size: f32,
    /// 0 is nothing, and everything else a color
    grains: Vec<u8>,
    /// Where it should be for the time
    form: Vec<bool>,
    shown: String,
    left: f32,
    /// How long everything still falls down
    opens: f32,
    chance: Chance,
    tone: u8,
}

impl Sand {
    fn new(ask: &Ask) -> Self {
        let high = 150.min(ask.size.1 as usize).max(1);
        let size = ask.high() / high as f32;
        let wide = ((ask.wide() / size).ceil() as usize).max(1);
        Self {
            wide,
            high,
            size,
            grains: vec![0; wide * high],
            form: vec![false; wide * high],
            shown: String::new(),
            left: 0.0,
            opens: 0.0,
            chance: Chance::new(ask.seed),
            tone: 0,
        }
    }

    /// Cells that the time covers hold the sand that gets there.
    fn shape(&mut self, clock: &str) {
        let (w, h) = (self.wide as u32, self.high as u32);
        let mut sheet = Sheet::new(w, h);
        let (_, long) = text::line(clock, Font::Round);
        let size = (w as f32 * 0.86 / long.max(0.5)).min(h as f32 * 0.72);
        if let Some(path) = text::centered(clock, Font::Round, size) {
            sheet.place(
                &path,
                &Ink::plain([1.0; 3], 1.0),
                put(w as f32 / 2.0, h as f32 * 0.52, 0.0, 1.0),
            );
        }
        self.form = sheet.map.data().chunks(4).map(|p| p[0] > 120).collect();
        clock.clone_into(&mut self.shown);
    }

    fn go(&mut self) {
        let (w, h) = (self.wide, self.high);
        self.opens = (self.opens - 1.0 / 90.0).max(0.0);
        for x in 0..w {
            // The lowest place that still needs sand. It fills up from below.
            let goal = match self.opens > 0.0 {
                true => None,
                false => (0..h)
                    .rev()
                    .find(|y| self.form[y * w + x] && self.grains[y * w + x] == 0),
            };
            let open = (0..h).filter(|y| self.form[y * w + x] && self.grains[y * w + x] == 0);
            let (needed, mut falling) = (open.count(), 0);
            for y in (0..h).rev() {
                let i = y * w + x;
                let is_still = self.opens == 0.0 && self.form[i] && goal.is_none_or(|g| y > g);
                if self.grains[i] == 0 || is_still {
                    continue;
                }
                falling += 1;
                if y + 1 == h {
                    self.grains[i] = 0;
                } else if self.grains[i + w] == 0 && self.chance.is(0.93) {
                    self.grains.swap(i, i + w);
                }
            }
            if goal.is_some() && falling < needed && self.grains[x] == 0 && self.chance.is(0.30) {
                self.grains[x] = 1 + (self.tone + self.chance.below(4) as u8) % 60;
            }
        }
    }
}

impl Saver for Sand {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        if self.shown != now.clock {
            self.shape(&now.clock);
            // All of it falls down, and the new time begins.
            self.opens = 1.3;
            self.tone = (self.tone + 4) % 60;
        }
        self.left = (self.left + now.step).min(0.1);
        while self.left > 0.0 {
            self.left -= 1.0 / 90.0;
            self.go();
        }
        let (size, wide, high, grains) = (self.size, self.wide, self.high, &self.grains);
        let inks = [
            0xffcf7a, 0xff9e5e, 0xf0697a, 0xb765c9, 0x6f7bf0, 0x4fb3f2, 0x4fd6b0, 0xa5d65e,
            0xe8d45a,
        ];
        sheet.shade(|x, y| {
            let (cx, cy) = (
                ((x / size) as usize).min(wide - 1),
                ((y / size) as usize).min(high - 1),
            );
            let grain = grains[cy * wide + cx];
            let back = mix(hex(0x0b0a12), hex(0x1a1522), y / (high as f32 * size));
            if grain == 0 {
                return back;
            }
            let t = f32::from(grain - 1) / 60.0 * inks.len() as f32;
            let (a, b) = (
                inks[t as usize % inks.len()],
                inks[(t as usize + 1) % inks.len()],
            );
            let color = mix(hex(a), hex(b), t.fract());
            let light = 0.80 + 0.28 * at(cx as i32, cy as i32, 3);
            let (dx, dy) = ((x / size).fract(), (y / size).fract());
            let edge = if size > 3.0 && (dx < 0.14 || dy < 0.14) {
                0.80
            } else {
                1.0
            };
            scale(color, light * edge)
        });
    }
}

// The hole

struct Hole(f32);

impl Saver for Hole {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        let t = now.time + self.0;
        let (cx, cy) = (
            w * (0.5 + 0.06 * (t * 0.07).sin()),
            h * (0.5 + 0.04 * (t * 0.09).cos()),
        );
        let size = h.min(w) * 0.115;
        let tilt = 0.20 + 0.07 * (t * 0.06).sin();
        let roll = 0.18 * (t * 0.05).sin() - 0.22;
        let (sin, cos) = roll.sin_cos();
        // The disk turns faster inside.
        let disk = |r: f32, angle: f32, toward: f32| -> Color {
            if !(1.55..5.2).contains(&r) {
                return [0.0; 3];
            }
            let turn = angle + t * 1.7 / r.powf(1.5) * 2.2;
            let (a, b) = (turn.cos() * r, turn.sin() * r);
            let gas = rough(a * 0.9 + r * 1.5, b * 0.9 - r * 1.1, 4, 5);
            let rings = 0.55 + 0.45 * (soft(r * 7.0, 1.0, 6) * 2.0 - 0.6);
            let much = smooth(1.55, 1.9, r) * smooth(5.2, 2.4, r) * (gas * 1.5 * rings + 0.12);
            let heat = smooth(4.6, 1.6, r);
            let color = mix(
                mix(hex(0xb5260a), hex(0xff8a2a), heat),
                hex(0xfff0d0),
                smooth(0.45, 1.0, heat),
            );
            // What comes to us is brighter.
            scale(color, much * (1.0 + toward * 0.75) * 1.5)
        };
        let fall = (t * 0.045).fract();
        sheet.shade(|x, y| {
            let (dx, dy) = ((x - cx) / size, (y - cy) / size);
            let (u, v) = (dx * cos + dy * sin, -dx * sin + dy * cos);
            let r = u.hypot(v).max(0.001);
            // Light that comes close goes around it.
            let bend = 1.0 - (1.75 / r).powi(2);
            let (sx, sy) = (dx * bend * size / h, dy * bend * size / h);
            let star = at(
                (sx * 520.0 + 9000.0) as i32,
                (sy * 520.0 + 9000.0) as i32,
                8,
            );
            let dust = rough(sx * 2.4 + 9.0, sy * 2.4 + 5.0, 5, 9);
            let mut color = mix(hex(0x020208), hex(0x2a1640), smooth(0.45, 0.85, dust));
            color = mix(
                color,
                hex(0x123a5a),
                smooth(0.55, 0.9, rough(sx * 1.9, sy * 1.9 + 7.0, 4, 10)) * 0.6,
            );
            if star > 0.9964 {
                color = add(color, [1.0; 3], (star - 0.9964) * 260.0);
            }
            if r < 1.5 {
                color = [0.0; 3];
            }
            // The back of the disk is seen above and below the hole.
            let up = r - 1.5;
            if up > 0.0 {
                let far = 1.55 + up * 2.9;
                let arch = disk(far, u.atan2(v.abs()) * 1.4, -u / r);
                let side = smooth(0.0, 0.25, v.abs() / r) * if v < 0.0 { 0.85 } else { 0.38 };
                color = add(color, arch, side * smooth(1.35, 0.5, up));
                // A thin ring where light turns around it again and again
                color = add(
                    color,
                    hex(0xffd9a0),
                    (-(up - 0.04).powi(2) * 900.0).exp() * 0.85,
                );
            }
            let flat = v / tilt;
            let far = u.hypot(flat);
            let is_front = v > 0.0 || r > 1.5;
            if is_front {
                let front = disk(far, flat.atan2(u), -u / far.max(0.1));
                let much = (front[0] * 0.9).min(1.0);
                color = add(scale(color, 1.0 - much * 0.75), front, 1.0);
            }
            color.map(|c| 1.0 - (-c * 1.45).exp())
        });
        // The chair goes around, gets long and is gone.
        if fall < 0.62 {
            let p = fall / 0.62;
            let far = 7.5 * (1.0 - p).powf(0.55) + 1.2;
            let angle = 2.2 + p * p * 9.5;
            let (a, b) = (angle.cos() * far, angle.sin() * far * 0.55);
            let (x, y) = (
                cx + (a * cos - b * sin) * size,
                cy + (a * sin + b * cos) * size,
            );
            let long = 1.0 + p.powi(5) * 2.6;
            let inward = (cy - y).atan2(cx - x);
            let to = put(x, y, inward, size * 0.30 * (1.0 - p * 0.72)).pre_scale(long, 1.0 / long);
            let mut pen = Pen(
                sheet,
                to.pre_concat(Transform::from_rotate(
                    (t * 50.0 - inward.to_degrees()) % 360.0,
                )),
            );
            let color = mix(hex(0x6f8fc0), hex(0xff7a30), smooth(0.5, 1.0, p));
            let dark = scale(color, 0.45);
            pen.fill(rounded(-0.45, -1.0, 0.9, 0.85, 0.22), color);
            pen.fill(rounded(-0.55, 0.0, 1.1, 0.22, 0.1), color);
            pen.fill(rounded(-0.06, 0.2, 0.12, 0.5, 0.02), dark);
            pen.fill(rounded(-0.5, 0.66, 1.0, 0.1, 0.05), dark);
            for x in [-0.45, 0.0, 0.45] {
                pen.fill(PathBuilder::from_circle(x, 0.84, 0.10), dark);
            }
        }
    }
}

// Melting

struct Melting {
    wall: Pixmap,
    drops: Vec<f32>,
    speeds: Vec<f32>,
    wait: f32,
    chance: Chance,
    /// Which color is behind it
    hue: f32,
}

impl Melting {
    fn new(ask: &Ask) -> Self {
        let mut melting = Self {
            wall: ask.wall(),
            drops: Vec::new(),
            speeds: Vec::new(),
            wait: 0.0,
            chance: Chance::new(ask.seed),
            hue: 0.0,
        };
        melting.again();
        melting
    }

    fn again(&mut self) {
        let count = self.wall.width() as usize;
        let size = self.wall.height() as f32;
        let seed = self.chance.below(1 << 20) as u32;
        self.hue = self.chance.one();
        self.wait = 2.5;
        // Neighbors go down at almost the same time.
        self.drops = (0..count)
            .map(|x| {
                let u = x as f32 / size;
                -(soft(u * 9.0, 1.0, seed) * 0.5 + soft(u * 34.0, 2.0, seed) * 0.25) * size * 0.9
            })
            .collect();
        self.speeds = (0..count)
            .map(|x| 0.7 + 0.6 * soft(x as f32 / size * 21.0, 3.0, seed))
            .collect();
    }
}

impl Saver for Melting {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (_, h) = sheet.size();
        let step = now.step.min(0.25);
        self.wait -= step;
        if self.wait < 0.0 {
            for (drop, speed) in self.drops.iter_mut().zip(&self.speeds) {
                // Slow at first, as thick things are
                let down = drop.max(0.0) / h;
                *drop += step * h * (0.08 + down * 0.9) * speed;
            }
        }
        if self.drops.iter().all(|d| *d > h * 1.02) {
            self.again();
        }
        let (data, wide, high) = (
            self.wall.data(),
            self.wall.width() as usize,
            self.wall.height() as usize,
        );
        let (drops, hue) = (&self.drops, self.hue);
        sheet.shade(|x, y| {
            let px = (x as usize).min(wide - 1);
            let drop = drops[px].max(0.0);
            let up = y - drop;
            if up < 0.0 {
                let glow = smooth(-h * 0.10, 0.0, up) * 0.25;
                let back = crate::draw::hsv(hue, 0.55, 0.10 + 0.05 * y / h);
                return add(back, crate::draw::hsv(hue + 0.05, 0.6, 1.0), glow * 0.4);
            }
            // It gets longer, so some lines are there several times.
            let pull = drop / h;
            let from = (up * (1.0 - pull * 0.35)).max(0.0) as usize;
            let i = (from.min(high - 1) * wide + px) * 4;
            let color = [0, 1, 2].map(|k| f32::from(data[i + k]) / 255.0);
            if drop == 0.0 {
                return color;
            }
            // The edge is thick and shines.
            let side = (drops[(px + 2).min(wide - 1)] - drops[px.saturating_sub(2)]) / 4.0;
            let rim = (1.0 - up / (h * 0.022)).max(0.0);
            let light = 1.0 - side.clamp(-1.0, 1.0) * 0.18 * rim.min(1.0) - rim * rim * 0.20;
            let shine = smooth(0.25, 0.5, rim) * smooth(0.8, 0.5, rim) * 0.35;
            add(scale(color, light), [1.0; 3], shine)
        });
    }
}
