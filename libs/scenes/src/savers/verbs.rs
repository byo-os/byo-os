//! What the three letters of our logo stand for. They open into words, and the first one is always another.

use tiny_skia::{FillRule, Mask, Path, PathBuilder, Rect, Transform};

use super::options::SPEED;
use super::{About, Ask, Group, Now, Saver};
use crate::draw::{Color, Ink, Sheet, add, hex, mix, smooth};
use crate::logo;
use crate::noise::soft;

pub const ALL: &[About] = &[About {
    id: "build-your-own",
    // Translators: The name of a screen saver, and what BYO stands for. The screen saver itself is always in English
    label: tr_later!("Build Your Own"),
    group: Group::Fun,
    note: tr_later!("Or bring, bake, brew or boot it. What our name can stand for."),
    themes: &["paper"],
    lines: 1440,
    settings: &[SPEED],
    make: |ask| Box::new(Verbs::new(ask)),
}];

/// All of them begin with B, so only the rest of the word moves. These are the same as on our website, and stay in English.
const VERBS: [&str; 13] = [
    "uild", "ring", "ake", "lend", "rew", "ootstrap", "undle", "ack Up", "oot", "roadcast", "ench",
    "oost", "e",
];
/// Only the letters are there at first, and at the end.
const CLOSED: f32 = 3.0;
const OPENING: f32 = 1.3;
/// The first verb stays longer.
const FIRST: f32 = 2.6;
const EACH: f32 = 1.5;
/// How long a word moves
const MOVING: f32 = 0.62;
/// Between lines, with the height of a large letter as 1
const LINE: f32 = 1.33;

/// Letters with the height of a large one as 1, and how wide each is
struct Letters(Vec<(char, f32, Option<Path>)>);

impl Letters {
    fn new() -> Self {
        let mut lines = include_str!("verbs.txt").lines();
        let high: f32 = lines.next().and_then(|l| l.parse().ok()).unwrap_or(1.0);
        let read = |line: &str| {
            let mut parts = line.splitn(3, '|');
            let c = parts.next()?.chars().next()?;
            let wide: f32 = parts.next()?.parse().ok()?;
            Some((c, wide / high, outline(parts.next()?, 1.0 / high)))
        };
        Self(lines.filter_map(read).collect())
    }

    /// A word that begins at 0 and stands on 0, and how wide it is
    fn word(&self, text: &str) -> (Option<Path>, f32) {
        let (mut path, mut x) = (PathBuilder::new(), 0.0);
        for c in text.chars() {
            let Some((_, wide, shape)) = self.0.iter().find(|l| l.0 == c) else {
                continue;
            };
            let shape = shape.clone();
            if let Some(shape) = shape.and_then(|s| s.transform(Transform::from_translate(x, 0.0)))
            {
                path.push_path(&shape);
            }
            x += wide - 0.035;
        }
        (path.finish(), x)
    }
}

/// Reads the path of an SVG with the commands that are in `verbs.txt`.
fn outline(text: &str, scale: f32) -> Option<Path> {
    let mut path = PathBuilder::new();
    let (mut x, mut y) = (0.0, 0.0);
    let mut rest = text;
    while let Some(command) = rest.chars().next() {
        rest = &rest[command.len_utf8()..];
        let end = rest.find(|c: char| c.is_ascii_uppercase());
        let (numbers, after) = rest.split_at(end.unwrap_or(rest.len()));
        rest = after;
        let spaced = numbers.replace('-', " -").replace(',', " ");
        let n: Vec<f32> = spaced
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect();
        let (s, flip) = (scale, -scale);
        match command {
            'M' | 'L' => {
                for (i, p) in n.as_chunks::<2>().0.iter().enumerate() {
                    (x, y) = (p[0], p[1]);
                    match command == 'M' && i == 0 {
                        true => path.move_to(x * s, y * flip),
                        false => path.line_to(x * s, y * flip),
                    }
                }
            }
            'H' => n.iter().for_each(|to| {
                x = *to;
                path.line_to(x * s, y * flip);
            }),
            'V' => n.iter().for_each(|to| {
                y = *to;
                path.line_to(x * s, y * flip);
            }),
            'Q' => {
                for p in n.as_chunks::<4>().0 {
                    path.quad_to(p[0] * s, p[1] * flip, p[2] * s, p[3] * flip);
                    (x, y) = (p[2], p[3]);
                }
            }
            _ => path.close(),
        }
    }
    path.finish()
}

/// Fast at first, and soft at the end, like `cubic-bezier(.2, .9, .25, 1)`
fn spring(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powf(4.2)
}

struct Verbs {
    /// The three letters of our logo with their left edge at 0, standing on 0, and how wide each is
    large: [(Path, f32); 3],
    verbs: Vec<(Option<Path>, f32)>,
    our: (Option<Path>, f32),
    own: (Option<Path>, f32),
    /// The longest word, which has to fit as well
    wide: f32,
    seed: f32,
}

/// What is there at some time
struct Scene {
    /// From 0, only the letters, to 1, all words
    open: f32,
    verb: usize,
    /// The one before, while it leaves, and how far that is
    change: Option<(usize, f32)>,
    round: usize,
    /// Seconds in this round
    since: f32,
}

fn scene(time: f32) -> Scene {
    let words = FIRST + EACH * (VERBS.len() - 1) as f32 + FIRST;
    let whole = CLOSED + OPENING + words + OPENING;
    let round = (time / whole) as usize;
    let at = time.rem_euclid(whole) - CLOSED;
    let last = at - OPENING - words;
    let ease = |t: f32| smooth(0.0, 1.0, t);
    let open = ease(at / OPENING) * (1.0 - ease(last / OPENING));
    let shown = at - OPENING;
    // At the end, it is the first one again.
    let count = match shown < FIRST {
        true => 0,
        false => (((shown - FIRST) / EACH) as usize + 1).min(VERBS.len()),
    };
    let began = match count {
        0 => f32::MIN,
        n => FIRST + EACH * (n - 1) as f32,
    };
    let t = (shown - began) / MOVING;
    Scene {
        open,
        verb: count % VERBS.len(),
        change: (count > 0 && t < 1.0).then(|| (count - 1, t)),
        round,
        since: at + CLOSED,
    }
}

impl Verbs {
    fn new(ask: &Ask) -> Self {
        let letters = Letters::new();
        let large = logo::letters().map(|path| {
            let bounds = path.bounds();
            let to = Transform::from_translate(-bounds.left(), -1.0);
            let wide = bounds.width();
            (path.clone().transform(to).unwrap_or(path), wide)
        });
        let verbs: Vec<_> = VERBS.iter().map(|v| letters.word(v)).collect();
        let longest = verbs.iter().map(|v| v.1).fold(0.0, f32::max);
        Self {
            wide: large[0].1 + longest + 0.1,
            large,
            verbs,
            our: letters.word("our"),
            own: letters.word("wn"),
            seed: ask.seed as f32 % 100.0,
        }
    }
}

impl Saver for Verbs {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        let Scene {
            open,
            verb,
            change,
            round,
            since,
        } = scene(now.time);
        // Each round has another color behind it, which one hardly sees.
        const BEHIND: [Color; 4] = [hex(0x12121a), hex(0x101a2c), hex(0x1d1226), hex(0x0e1f1c)];
        let (old, new) = (BEHIND[(round + 3) % 4], BEHIND[round % 4]);
        let behind = mix(old, new, smooth(0.0, CLOSED, since));
        let light = now.time * 0.05 + self.seed;
        sheet.shade(|x, y| {
            let (x, y) = (x / h, y / h);
            let much = soft(x * 0.9 + light, y * 0.9 - light * 0.6, 3);
            add(mix(behind, [0.0; 3], 0.45), behind, much * 0.9)
        });

        let your = self.large[1].1 + self.our.1;
        let second = your + 0.36 + self.large[2].1 + self.own.1;
        let size = (w * 0.84 / self.wide.max(second)).min(h * 0.25);
        // It wanders a bit, so nothing is burned into the screen.
        let drift = [
            (now.time * 0.071 + self.seed).sin() * h * 0.035,
            (now.time * 0.053).cos() * h * 0.035,
        ];
        let gap = 0.085;
        let row = self.large.iter().map(|l| l.1).sum::<f32>() + 2.0 * gap;
        // Where each letter is in the logo, and in the words
        let mut x = -row / 2.0;
        let closed = [0, 1, 2].map(|i| {
            let at = (x, 0.5);
            x += self.large[i].1 + gap;
            at
        });
        let left = -second / 2.0;
        let first = 0.5 - LINE / 2.0;
        let opened = [
            (left, first),
            (left, first + LINE),
            (left + your + 0.36, first + LINE),
        ];
        // The logo is larger than the letters in the words.
        let scale = size * (1.25 - 0.25 * open);
        let spots = [0, 1, 2].map(|i| {
            let mix = |a: f32, b: f32| a + (b - a) * open;
            let x = mix(closed[i].0, opened[i].0) * scale + w / 2.0 + drift[0];
            let y = mix(closed[i].1, opened[i].1) * scale + h / 2.0 + drift[1];
            (x, y)
        });

        let white = hex(0xf6f5f2);
        let shown = smooth(0.35, 1.0, open);
        // Words come out from behind the letters, so they are only seen to the right of them.
        let word = |path: &Option<Path>, i: usize, up: f32, alpha: f32, sheet: &mut Sheet| {
            let (Some(path), true) = (path, alpha > 0.004) else {
                return;
            };
            let (x, y) = (spots[i].0 + (self.large[i].1 + 0.055) * scale, spots[i].1);
            let slide = (1.0 - open) * -0.9 * scale;
            let to = Transform::from_row(scale, 0.0, 0.0, scale, x + slide, y + up * scale);
            let (top, high) = (y - 1.12 * scale, 1.44 * scale);
            let cut = (open < 1.0 || up != 0.0).then(|| {
                let mut mask = Mask::new(sheet.map.width(), sheet.map.height())?;
                let part = Rect::from_xywh(x - 0.03 * scale, top, w * 2.0, high)?;
                let part = PathBuilder::from_rect(part);
                mask.fill_path(&part, FillRule::Winding, true, Transform::identity());
                Some(mask)
            });
            let cut = cut.flatten();
            let ink = Ink::plain(white, alpha);
            let rule = FillRule::Winding;
            sheet.map.fill_path(path, &ink.0, rule, to, cut.as_ref());
        };
        match change {
            Some((old, t)) => {
                let (far, seen) = (spring(t), smooth(0.0, 1.0, t * MOVING / 0.4));
                word(
                    &self.verbs[old].0,
                    0,
                    -1.3 * far,
                    shown * (1.0 - seen),
                    sheet,
                );
                word(
                    &self.verbs[verb].0,
                    0,
                    1.3 * (1.0 - far),
                    shown * seen,
                    sheet,
                );
            }
            None => word(&self.verbs[verb].0, 0, 0.0, shown, sheet),
        }
        word(&self.our.0, 1, 0.0, shown, sheet);
        word(&self.own.0, 2, 0.0, shown, sheet);
        for (i, (path, _)) in self.large.iter().enumerate() {
            let to = Transform::from_row(scale, 0.0, 0.0, scale, spots[i].0, spots[i].1);
            sheet.place(path, &Ink::plain(logo::COLORS[i], 1.0), to);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_letters_are_there() {
        let letters = Letters::new();
        for word in VERBS.iter().chain(&["our", "wn"]) {
            for c in word.chars() {
                let found = letters.0.iter().find(|l| l.0 == c);
                let (_, wide, path) = found.unwrap_or_else(|| panic!("{c} of {word}"));
                assert!(*wide > 0.1 && (path.is_some() || c == ' '), "{c}");
            }
        }
        let (path, wide) = letters.word("uild");
        let bounds = path.unwrap().bounds();
        // It stands on the line, and is about as high as a large letter.
        assert!(bounds.bottom() < 0.05 && bounds.top() > -1.1 && bounds.top() < -0.9);
        assert!(bounds.right() <= wide + 0.05);
    }

    #[test]
    fn every_word_has_its_turn() {
        let all: Vec<_> = (0..4000).map(|i| scene(i as f32 * 0.01)).collect();
        assert_eq!((all[0].open, all[0].round), (0.0, 0));
        let seen = all.iter().filter(|s| s.round == 0 && s.open == 1.0);
        let mut verbs: Vec<_> = seen.map(|s| s.verb).collect();
        verbs.dedup();
        let expected: Vec<_> = (0..VERBS.len()).chain([0]).collect();
        assert_eq!(verbs, expected);
        assert!(all.iter().any(|s| s.round == 1 && s.open == 0.0));
    }
}
