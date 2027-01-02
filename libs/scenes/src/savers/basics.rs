//! Those that every system has

use std::sync::mpsc::{Receiver, channel};

use tiny_skia::{FilterQuality, IntSize, Pixmap, PixmapPaint, Transform};

use super::options::{COLOR, SIZE, SPEED, Tint, choice, count, switch};
use super::{About, Ask, Group, Now, Pictures, Saver, Speech};
use crate::draw::{Color, Ink, Sheet, hex, mix, put, smooth};
use crate::logo;
use crate::noise::Chance;
use crate::text::{Font, Part};
use crate::walls;

const FONTS: [(&str, &str); 4] = [
    ("round", tr_later!("font", "Rounded")),
    ("script", tr_later!("font", "Handwriting")),
    ("mono", tr_later!("font", "Typewriter")),
    ("pixel", tr_later!("font", "Pixels")),
];

pub const ALL: &[About] = &[
    About {
        id: "black",
        label: tr_later!("Black"),
        group: Group::Basic,
        note: tr_later!("Nothing at all. It uses the least energy."),
        themes: &[],
        lines: 16,
        settings: &[],
        make: |_| Box::new(Black),
    },
    About {
        id: "clock",
        label: tr_later!("Clock"),
        group: Group::Basic,
        note: tr_later!("The time and the day, which wander around slowly."),
        themes: &["ceramic", "cupertino-classic", "mountain-view-studio"],
        lines: 1440,
        settings: &[SIZE, COLOR, switch("date", tr_later!("Show date"), true)],
        make: |ask| {
            Box::new(Clock {
                shift: ask.seed as f32 % 97.0,
                size: ask.number("size"),
                tint: ask.tint(),
                has_date: ask.is("date"),
                speech: ask.speech(),
            })
        },
    },
    About {
        id: "message",
        // Translators: The text that a screen saver shows. A noun
        label: tr_later!("Message"),
        group: Group::Basic,
        note: tr_later!("Your own words, as letters that wave."),
        themes: &["redmond-classic", "redmond-vintage"],
        lines: 1080,
        settings: &[SPEED, COLOR, choice("font", tr_later!("Font"), &FONTS)],
        make: |ask| Box::new(Message::new(ask)),
    },
    About {
        id: "pictures",
        label: tr_later!("Pictures"),
        group: Group::Basic,
        note: tr_later!("The pictures of a folder, or our wallpapers."),
        themes: &["redmond-blue", "redmond-glass", "cupertino-classic"],
        lines: 1080,
        settings: &[
            count("seconds", tr_later!("Seconds per image"), (3.0, 60.0), 9.0),
            switch("motion", tr_later!("Slow zoom"), true),
        ],
        make: |ask| Box::new(Slides::new(ask)),
    },
    About {
        id: "logo",
        label: tr_later!("Into the Corner"),
        group: Group::Basic,
        note: tr_later!("Our logo goes from edge to edge. Will it hit the corner?"),
        themes: &["workstation-classic"],
        lines: 1080,
        settings: &[SPEED, SIZE],
        make: |ask| Box::new(Bouncing::new(ask)),
    },
];

struct Black;

impl Saver for Black {
    fn draw(&mut self, sheet: &mut Sheet, _: &Now) {
        sheet.clear([0.0; 3]);
    }
}

struct Clock {
    shift: f32,
    size: f32,
    tint: Tint,
    has_date: bool,
    speech: Speech,
}

impl Saver for Clock {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        let short = w.min(h);
        sheet.clear([0.0; 3]);
        let t = now.time + self.shift * 11.0;
        let long = self.speech.writing.line(&now.clock, Font::Round).wide;
        let size = (short * 0.34 * self.size).min(0.72 * w / long.max(0.1));
        // Nothing stays in one place, which old screens would remember. All of it can be seen.
        let room = |all: f32, own: f32, much: f32| (all * 0.47 - own / 2.0).clamp(0.0, all * much);
        let x = w / 2.0 + (t * 0.021).sin() * room(w, size * long, 0.16);
        let y = h / 2.0 + (t * 0.033).cos() * room(h, size * 1.6, 0.20);
        let hue = t * 0.004 + self.shift;
        let (a, b) = (
            self.tint.hsv(hue, 0.55, 1.0),
            self.tint.hsv(hue + 0.14, 0.60, 1.0),
        );
        sheet.glow(x, y, short * 0.75, mix(a, b, 0.5), 0.16);
        let writing = &mut self.speech.writing;
        if let Some(path) = writing.centered(&now.clock, Font::Round, size) {
            let ink = Ink::linear(
                (-size, -size * 0.4),
                (size, size * 0.4),
                &[(0.0, a, 1.0), (1.0, b, 1.0)],
            );
            sheet.place(&path, &ink, put(x, y, 0.0, 1.0));
        }
        if !self.has_date {
            return;
        }
        if let Some(path) = writing.centered(&now.date, Font::Round, size * 0.19) {
            let ink = Ink::plain(mix(a, [1.0; 3], 0.5), 0.75);
            sheet.place(&path, &ink, put(x, y + size * 0.58, 0.0, 1.0));
        }
    }
}

struct Message {
    /// What moves together, from left to right
    letters: Vec<Part>,
    long: f32,
    is_rtl: bool,
    at: (f32, f32),
    way: (f32, f32),
    tint: Tint,
}

impl Message {
    fn new(ask: &Ask) -> Self {
        let mut chance = Chance::new(ask.seed);
        let font = match &*ask.choice("font") {
            "script" => Font::Script,
            "mono" => Font::Mono,
            "pixel" => Font::Pixel,
            _ => Font::Round,
        };
        let mut speech = ask.speech();
        let line = match ask.text.trim() {
            // Translators: What the screen of someone says who is away for a moment
            "" => speech
                .say(tr_later!("Back in a minute"), &[], font, None)
                .first()
                .cloned(),
            text => {
                let text: String = text.chars().take(120).collect();
                Some(speech.writing.line(&text, font))
            }
        };
        let line = match line {
            Some(line) if line.is_joined => line.in_words(),
            line => line.unwrap_or_default(),
        };
        Self {
            long: line.wide.max(0.5),
            is_rtl: line.is_rtl,
            letters: line.parts,
            at: (chance.range(0.3, 0.7), chance.range(0.3, 0.7)),
            way: (0.055, 0.041),
            tint: ask.tint(),
        }
    }
}

/// Goes on, and turns around at 0 and 1. Returns whether it did.
fn bounce(at: &mut f32, way: &mut f32, step: f32) -> bool {
    *at += *way * step;
    let is_out = *at < 0.0 || *at > 1.0;
    if is_out {
        *way = if *at < 0.0 { way.abs() } else { -way.abs() };
        *at = at.clamp(0.0, 1.0);
    }
    is_out
}

impl Saver for Message {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        sheet.clear([0.0; 3]);
        let size = (w * 0.80 / self.long).min(h * 0.24);
        // Long ones go through, so that one can read them.
        let is_long = size < h * 0.07;
        let size = size.max(h * 0.07);
        let (wide, high) = (self.long * size, size * 1.5);
        bounce(&mut self.at.0, &mut self.way.0, now.step);
        bounce(&mut self.at.1, &mut self.way.1, now.step);
        let x = match is_long {
            true if self.is_rtl => (now.time * h * 0.16) % (wide + w) - wide,
            true => w - (now.time * h * 0.16) % (wide + w),
            // Some space at both sides, as the letters swing
            false => size * 0.15 + self.at.0 * (w - wide - size * 0.3).max(0.0),
        };
        let y = high * 0.5 + self.at.1 * (h - high).max(0.0);
        for (
            i,
            Part {
                x: along,
                wide,
                shape,
            },
        ) in self.letters.iter().enumerate()
        {
            let t = now.time * 2.1 - i as f32 * 0.42;
            let here = x + (along + wide / 2.0) * size;
            let Some(path) = shape else { continue };
            if here + wide * size < -size || here - wide * size > w + size {
                continue;
            }
            let color = self.tint.hsv(now.time * 0.03 + i as f32 * 0.022, 0.62, 1.0);
            let lift = t.sin() * size * 0.13;
            let to = put(here, y + size * 0.35 + lift, (t + 0.9).sin() * 0.09, size)
                .pre_translate(-wide / 2.0, 0.0);
            let shadow = to.post_translate(size * 0.035, size * 0.045);
            sheet.place(path, &Ink::plain(mix(color, [0.0; 3], 0.72), 1.0), shadow);
            sheet.place(path, &Ink::plain(color, 1.0), to);
        }
    }
}

const MIX: f32 = 2.0;

struct Slides {
    pictures: Pictures,
    size: (u32, u32),
    next: Option<Receiver<Option<Pixmap>>>,
    shown: Vec<(Pixmap, f32, u32)>,
    count: u32,
    /// How long each is shown
    stay: f32,
    moves: bool,
}

impl Slides {
    fn new(ask: &Ask) -> Self {
        let seed = ask.seed as usize;
        let pictures = ask.pictures.clone().unwrap_or_else(|| {
            let all: Vec<_> = walls::all()
                .filter(|w| w.group != walls::Group::Pattern)
                .collect();
            let mut chance = Chance::new(seed as u64);
            let mut order = all;
            chance.shuffle(&mut order);
            std::sync::Arc::new(move |i, size| Some(order[i % order.len()].draw(size, true)))
        });
        let mut slides = Self {
            pictures,
            // They are shown a bit larger.
            size: (ask.size.0 * 11 / 10 + 1, ask.size.1 * 11 / 10 + 1),
            next: None,
            shown: Vec::new(),
            count: 0,
            stay: ask.number("seconds"),
            moves: ask.is("motion"),
        };
        slides.get();
        slides
    }

    /// Gets the next one while others are shown
    fn get(&mut self) {
        let (send, next) = channel();
        let (pictures, size, count) = (self.pictures.clone(), self.size, self.count as usize);
        self.count += 1;
        self.next = Some(next);
        std::thread::spawn(move || {
            let data = pictures(count, size);
            let size = IntSize::from_wh(size.0, size.1);
            let made = data
                .zip(size)
                .and_then(|(data, size)| Pixmap::from_vec(data, size));
            let _ = send.send(made);
        });
    }
}

impl Saver for Slides {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let is_due = self.shown.last().is_none_or(|s| now.time - s.1 > self.stay);
        if is_due {
            // The first one is worth waiting for a moment.
            let wait =
                std::time::Duration::from_millis(if self.shown.is_empty() { 1500 } else { 0 });
            match self.next.as_ref().map(|n| n.recv_timeout(wait)) {
                Some(Ok(made)) => {
                    if let Some(made) = made {
                        self.shown.push((made, now.time, self.count));
                    }
                    self.get();
                }
                Some(Err(std::sync::mpsc::RecvTimeoutError::Timeout)) => (),
                _ => self.get(),
            }
        }
        if self.shown.len() > 1 && self.shown.last().is_some_and(|s| now.time - s.1 > MIX) {
            self.shown.remove(0);
        }
        if self.shown.len() > 2 {
            self.shown.remove(0);
        }
        sheet.clear([0.0; 3]);
        let (w, h) = sheet.size();
        for (i, (map, since, count)) in self.shown.iter().enumerate() {
            let t = match self.moves {
                true => (now.time - since) / (self.stay + MIX),
                false => 0.5,
            };
            // Each goes another way.
            let t = if count % 2 == 0 { 1.0 - t } else { t };
            let size = 0.915 + 0.085 * t.clamp(0.0, 1.0);
            let (mw, mh) = (map.width() as f32 * size, map.height() as f32 * size);
            let side = if count % 3 == 0 { t } else { 0.5 };
            let to = Transform::from_row(
                size,
                0.0,
                0.0,
                size,
                (w - mw) * side.clamp(0.0, 1.0),
                (h - mh) * 0.5,
            );
            let paint = PixmapPaint {
                opacity: if i == 0 {
                    1.0
                } else {
                    smooth(0.0, MIX, now.time - since)
                },
                quality: FilterQuality::Bilinear,
                ..PixmapPaint::default()
            };
            sheet.map.draw_pixmap(0, 0, map.as_ref(), &paint, to, None);
        }
        opaque(sheet);
    }
}

/// Edges of pictures can be a bit transparent.
fn opaque(sheet: &mut Sheet) {
    sheet
        .map
        .data_mut()
        .iter_mut()
        .skip(3)
        .step_by(4)
        .for_each(|a| *a = 255);
}

struct Bouncing {
    at: (f32, f32),
    way: (f32, f32),
    color: usize,
    /// Since the last corner
    party: f32,
    chance: Chance,
    paper: Vec<[f32; 6]>,
    size: f32,
}

const INKS: [Color; 6] = [
    logo::GREEN,
    logo::PINK,
    logo::YELLOW,
    hex(0x35a7ff),
    hex(0xff8a3c),
    hex(0xb06cff),
];

impl Bouncing {
    fn new(ask: &Ask) -> Self {
        let mut chance = Chance::new(ask.seed);
        Self {
            at: (chance.range(0.1, 0.9), chance.range(0.1, 0.9)),
            way: (0.115, 0.15),
            color: chance.below(INKS.len()),
            party: 1e9,
            chance,
            paper: Vec::new(),
            size: ask.number("size"),
        }
    }
}

impl Saver for Bouncing {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        sheet.clear([0.0; 3]);
        let size = w.min(h) * 0.15 * self.size;
        let wide = size * logo::WIDTH;
        let (room_x, room_y) = ((w - wide).max(1.0), (h - size).max(1.0));
        // The same speed in both directions, whatever shape the screen has
        let scale = room_y / room_x;
        let x = bounce(
            &mut self.at.0,
            &mut self.way.0,
            now.step.min(1.0) * scale * 1.30,
        );
        let y = bounce(&mut self.at.1, &mut self.way.1, now.step.min(1.0));
        if x || y {
            self.color = (self.color + 1 + self.chance.below(INKS.len() - 1)) % INKS.len();
        }
        let (px, py) = (self.at.0 * room_x, self.at.1 * room_y);
        let near = |a: f32, room: f32| a.min(1.0 - a) * room;
        if (x || y) && near(self.at.0, room_x).max(near(self.at.1, room_y)) < h * 0.012 {
            self.party = 0.0;
            let from = (
                if self.at.0 > 0.5 { w } else { 0.0 },
                if self.at.1 > 0.5 { h } else { 0.0 },
            );
            for _ in 0..220 {
                let (sx, sy) = (
                    if from.0 > 0.0 { -1.0 } else { 1.0 },
                    if from.1 > 0.0 { -1.3 } else { 0.5 },
                );
                let c = &mut self.chance;
                let way = (sx * c.range(0.05, 1.3) * h, sy * c.range(0.1, 1.1) * h);
                self.paper
                    .push([from.0, from.1, way.0, way.1, c.one() * 6.0, c.one() * 6.0]);
            }
        }
        self.party += now.step;
        let color = INKS[self.color];
        sheet.glow(px + wide / 2.0, py + size / 2.0, wide * 0.9, color, 0.10);
        for letter in logo::letters() {
            sheet.place(&letter, &Ink::plain(color, 1.0), put(px, py, 0.0, size));
        }
        for p in &mut self.paper {
            p[3] += h * 0.9 * now.step;
            p[2] *= (1.0 - now.step * 1.1).max(0.0);
            p[3] *= (1.0 - now.step * 1.3).max(0.0);
            (p[0], p[1]) = (p[0] + p[2] * now.step, p[1] + p[3] * now.step);
            let turn = now.time * 4.0 + p[4];
            if let Some(path) = crate::draw::rounded(-0.5, -0.3, 1.0, 0.6, 0.05) {
                let to = put(p[0], p[1], turn, h * 0.016).pre_scale(1.0, (turn * 1.7).cos());
                sheet.place(
                    &path,
                    &Ink::plain(INKS[p[5] as usize % INKS.len()], 1.0),
                    to,
                );
            }
        }
        self.paper.retain(|p| p[1] < h * 1.1);
    }
}
