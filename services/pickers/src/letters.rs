//! Text as shapes, so that it looks the same on the screen, in pictures and in documents, whatever fonts there are.
//!
//! Each letter is put next to the last one. Scripts whose letters change with their neighbors, such as Arabic, need more
//! than that.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use ttf_parser::{Face, OutlineBuilder};

use crate::ink::Step;

const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter.ttf");

/// From one line to the next, for letters of one unit
const LINE: f64 = 1.3;

/// Where the letters stand in that
const BASE: f64 = 0.98;

/// Fonts that aren't larger are looked into for characters that Inter doesn't have.
const MOST: u64 = 64 * 1024 * 1024;
const MOST_FILES: usize = 4000;

/// Someone is waiting for the letter to appear.
const PATIENCE: Duration = Duration::from_millis(1200);

struct Glyph {
    steps: Vec<Step>,
    /// How far the next one is
    advance: f64,
}

/// Turns the outline of a letter into ours, with `y` going down and a size of 1.
struct Outline {
    steps: Vec<Step>,
    scale: f64,
    at: (f64, f64),
}

impl Outline {
    fn point(&self, x: f32, y: f32) -> (f64, f64) {
        (f64::from(x) * self.scale, -f64::from(y) * self.scale)
    }
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.at = self.point(x, y);
        self.steps.push(Step::Move(self.at));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.at = self.point(x, y);
        self.steps.push(Step::Line(self.at));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (from, middle, to) = (self.at, self.point(x1, y1), self.point(x, y));
        let part = |a: (f64, f64)| {
            (
                a.0 + (middle.0 - a.0) * 2.0 / 3.0,
                a.1 + (middle.1 - a.1) * 2.0 / 3.0,
            )
        };
        self.steps.push(Step::Curve(part(from), part(to), to));
        self.at = to;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.at = self.point(x, y);
        let step = Step::Curve(self.point(x1, y1), self.point(x2, y2), self.at);
        self.steps.push(step);
    }

    fn close(&mut self) {
        self.steps.push(Step::Close);
    }
}

fn glyph_in(data: &[u8], index: u32, c: char) -> Option<Glyph> {
    let face = Face::parse(data, index).ok()?;
    let id = face.glyph_index(c)?;
    let scale = 1.0 / f64::from(face.units_per_em().max(1));
    let mut outline = Outline {
        steps: Vec::new(),
        scale,
        at: (0.0, 0.0),
    };
    let has_shape = face.outline_glyph(id, &mut outline).is_some();
    // Fonts with pictures, such as for emoji, have no shapes.
    if !has_shape && !c.is_whitespace() {
        return None;
    }
    Some(Glyph {
        steps: outline.steps,
        advance: f64::from(face.glyph_hor_advance(id)?) * scale,
    })
}

/// All fonts of the system
fn files() -> &'static [PathBuf] {
    static FILES: LazyLock<Vec<PathBuf>> = LazyLock::new(|| {
        let home = byo_kit::folders::home();
        let mut folders = vec![
            "/System/Library/Fonts".into(),
            "/Library/Fonts".into(),
            home.join("Library/Fonts"),
        ];
        let data = byo_kit::types::data_folders().into_iter();
        folders.extend(data.map(|f| f.join("fonts")));
        let mut files = Vec::new();
        while let Some(folder) = folders.pop() {
            let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
            for path in entries.map(|e| e.path()) {
                let ending = path.extension().map(|e| e.to_ascii_lowercase());
                let is_font = ending.is_some_and(|e| e == "ttf" || e == "otf" || e == "ttc");
                match is_font {
                    true => files.push(path),
                    false if path.is_dir() && !path.is_symlink() => folders.push(path),
                    false => {}
                }
            }
            if files.len() > MOST_FILES {
                break;
            }
        }
        // Those that have many scripts come first.
        let is_large = |path: &PathBuf| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let known = ["CJK", "PingFang", "Hiragino", "Unicode", "DejaVu", "Noto"];
            known.iter().any(|k| name.contains(k))
        };
        files.sort_by_cached_key(|f| (!is_large(f), f.clone()));
        files
    });
    &FILES
}

/// A letter that Inter doesn't have, from the first font that does
fn other(c: char) -> Option<Glyph> {
    let start = Instant::now();
    let of = |path: &PathBuf| {
        if start.elapsed() > PATIENCE {
            return None;
        }
        let size = std::fs::metadata(path).ok()?.len();
        let data = (size <= MOST).then(|| std::fs::read(path).ok()).flatten()?;
        let count = ttf_parser::fonts_in_collection(&data).unwrap_or(1);
        (0..count.min(16)).find_map(|i| glyph_in(&data, i, c))
    };
    files().iter().find_map(of)
}

/// Use a letter, which is only looked for once.
fn with_glyph<T>(c: char, f: impl FnOnce(&Glyph) -> T) -> T {
    static KNOWN: LazyLock<Mutex<HashMap<char, Glyph>>> = LazyLock::new(Mutex::default);
    let mut known = KNOWN.lock().expect("nobody panics with it");
    let glyph = known.entry(c).or_insert_with(|| {
        let found = glyph_in(INTER, 0, c).or_else(|| other(c));
        let box_with_nothing = || glyph_in(INTER, 0, '□');
        found.or_else(box_with_nothing).unwrap_or(Glyph {
            steps: Vec::new(),
            advance: 0.5,
        })
    });
    f(glyph)
}

fn advance(c: char) -> f64 {
    match c {
        '\t' => with_glyph(' ', |g| g.advance) * 4.0,
        c => with_glyph(c, |g| g.advance),
    }
}

fn length(text: &str) -> f64 {
    text.chars().map(advance).sum()
}

/// The lines of a text for letters of one unit, which are broken between words if they are too long
fn lines(text: &str, most: Option<f64>) -> Vec<String> {
    let mut all = Vec::new();
    for paragraph in text.split('\n') {
        let Some(most) = most else {
            all.push(paragraph.to_owned());
            continue;
        };
        let mut line = String::new();
        for word in paragraph.split_inclusive(' ') {
            if !line.is_empty() && length(&line) + length(word.trim_end()) > most {
                all.push(std::mem::take(&mut line));
            }
            for c in word.chars() {
                // A word that is longer than a line has to be broken, too.
                if !line.is_empty() && c != ' ' && length(&line) + advance(c) > most {
                    all.push(std::mem::take(&mut line));
                }
                line.push(c);
            }
        }
        all.push(line);
    }
    all
}

/// How wide and high a text is
pub fn size(text: &str, size: f64, most: Option<f64>) -> (f64, f64) {
    let lines = lines(text, most.map(|m| m / size));
    let longest = lines
        .iter()
        .map(|l| length(l.trim_end()))
        .fold(0.0, f64::max);
    (longest * size, lines.len() as f64 * LINE * size)
}

/// The shapes of all letters, with the left and the top of the first line at a point
pub fn shapes(text: &str, size: f64, most: Option<f64>, (x, y): (f64, f64)) -> Vec<Step> {
    let mut steps = Vec::new();
    for (i, line) in lines(text, most.map(|m| m / size)).iter().enumerate() {
        let base = y + (i as f64 * LINE + BASE) * size;
        let mut at = x;
        for c in line.chars() {
            if !c.is_whitespace() && !c.is_control() {
                let place = |(px, py): (f64, f64)| (at + px * size, base + py * size);
                with_glyph(c, |g| steps.extend(g.steps.iter().map(|s| s.map(place))));
            }
            at += advance(c) * size;
        }
    }
    steps
}

/// The same with its middle at a point, for a single line
pub fn centered(text: &str, letters: f64, (x, y): (f64, f64)) -> Vec<Step> {
    let (width, _) = size(text, letters, None);
    // The middle of a digit is a bit above that of the line.
    let top = y - (BASE - 0.36) * letters;
    shapes(text, letters, None, (x - width / 2.0, top))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        let (width, height) = size("Hello", 10.0, None);
        assert!((20.0..30.0).contains(&width), "{width}");
        assert!((height - 13.0).abs() < 1e-9);
        assert_eq!(size("a\nb", 10.0, None).1, 26.0);
        assert!(size("iii", 10.0, None).0 < size("mmm", 10.0, None).0);
    }

    #[test]
    fn long_lines_are_broken() {
        let all = lines("one two three", Some(length("one two") + 0.01));
        assert_eq!(all, ["one two ", "three"]);
        let long = lines("mmmmmmmm", Some(length("mmm") + 0.01));
        assert_eq!(long, ["mmm", "mmm", "mm"]);
        assert_eq!(lines("", Some(5.0)), [""]);
    }

    #[test]
    fn letters_are_where_they_should_be() {
        let steps = shapes("H", 100.0, None, (10.0, 20.0));
        let points = steps.iter().filter_map(|s| s.end());
        let (mut left, mut top, mut bottom) = (f64::MAX, f64::MAX, f64::MIN);
        for (x, y) in points {
            (left, top, bottom) = (left.min(x), top.min(y), bottom.max(y));
        }
        assert!((10.0..30.0).contains(&left));
        assert!((40.0..50.0).contains(&top), "{top}");
        assert!((bottom - 118.0).abs() < 1.0, "{bottom}");
        assert!(shapes(" \t", 10.0, None, (0.0, 0.0)).is_empty());
    }
}
