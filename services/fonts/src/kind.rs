//! What a font is like, and which languages it is for. Most fonts say what they are like, in
//! one of several ways, and for others one has to look at their letters.

use ttf_parser::{Face, GlyphId, OutlineBuilder};

use crate::face::{long, short};

/// What is known without the outlines
pub struct Facts<'a> {
    pub family: &'a str,
    pub os2: &'a [u8],
    pub post: &'a [u8],
    pub has: &'a dyn Fn(char) -> bool,
}

/// Scripts, with some characters that all fonts for them have
const SCRIPTS: [(&str, &str); 32] = [
    ("Latn", "AEgz"),
    ("Grek", "αβγΩ"),
    ("Cyrl", "абвЖ"),
    ("Armn", "աբգ"),
    ("Hebr", "אבש"),
    ("Arab", "ابج"),
    ("Syrc", "ܐܒ"),
    ("Thaa", "ހށ"),
    ("Deva", "अकह"),
    ("Beng", "অকহ"),
    ("Guru", "ਅਕਹ"),
    ("Gujr", "અકહ"),
    ("Orya", "ଅକହ"),
    ("Taml", "அகஹ"),
    ("Telu", "అకహ"),
    ("Knda", "ಅಕಹ"),
    ("Mlym", "അകഹ"),
    ("Sinh", "අකහ"),
    ("Thai", "กขฮ"),
    ("Laoo", "ກຂຮ"),
    ("Tibt", "ཀཁ"),
    ("Mymr", "ကခအ"),
    ("Geor", "აბგ"),
    ("Ethi", "ሀለአ"),
    ("Cher", "ᎠᎡ"),
    ("Khmr", "កខអ"),
    ("Mong", "ᠠᠡ"),
    ("Jpan", "あア働込峠"),
    ("Kore", "가한글"),
    ("Hans", "们这说"),
    ("Hant", "們這說體"),
    ("Yiii", "ꀀꀁ"),
];

/// Some letters of a script
pub fn letters(script: &str) -> &'static str {
    let known = SCRIPTS.iter().find(|(name, _)| *name == script);
    known.map_or("", |(_, letters)| *letters)
}

/// The bit for code pages in the table `OS/2`, for scripts that share characters
fn code_page(script: &str) -> Option<u32> {
    match script {
        "Jpan" => Some(1 << 17),
        "Hans" => Some(1 << 18),
        "Kore" => Some(1 << 19),
        "Hant" => Some(1 << 20),
        _ => None,
    }
}

/// Some old fonts, such as D050000L, have signs where the letters should be. They only have the numbers of one byte, also
/// those that aren't for any characters, and nothing that is typed with others.
fn has_signs_for_letters(facts: &Facts) -> bool {
    let mut unused = '\u{80}'..='\u{8d}';
    let mut others = ['‘', '—', '€', 'Œ', '✁'].into_iter();
    unused.all(facts.has) && !others.any(facts.has)
}

pub fn scripts(facts: &Facts) -> Vec<&'static str> {
    if has_signs_for_letters(facts) {
        return Vec::new();
    }
    let version = short(facts.os2, 0).unwrap_or(0);
    let pages = long(facts.os2, 78).filter(|_| version > 0).unwrap_or(0);
    let says_which = pages & (0b1111 << 17) != 0;
    let is_there = |(script, sample): &(&'static str, &str)| {
        let is_meant = code_page(script).is_none_or(|bit| !says_which || pages & bit != 0);
        (is_meant && sample.chars().all(facts.has)).then_some(*script)
    };
    SCRIPTS.iter().filter_map(is_there).collect()
}

/// What it says about itself: `sans-serif`, `serif`, `monospace`, `handwriting`, `display`,
/// `symbols` or `emoji`. `None` if it doesn't.
pub fn category(facts: &Facts, scripts: &[&str]) -> Option<&'static str> {
    let words = || facts.family.split([' ', '-', '_']);
    let is_called =
        |names: &[&str]| words().any(|w| names.iter().any(|n| w.eq_ignore_ascii_case(n)));
    let has = |c| (facts.has)(c);
    if is_called(&["Emoji"]) || (has('😀') && !has('A')) {
        return Some("emoji");
    }
    if is_called(&[
        "Symbols",
        "Symbol",
        "Icons",
        "Math",
        "Dingbats",
        "Webdings",
        "Wingdings",
    ]) {
        return Some("symbols");
    }
    let is_symbol = |c: &char| matches!(c, '\u{2190}'..='\u{27bf}' | '\u{e000}'..='\u{f8ff}');
    if has_signs_for_letters(facts) {
        return Some("symbols");
    }
    if scripts.is_empty() && ('\u{2190}'..='\u{f8ff}').filter(is_symbol).any(has) {
        return Some("symbols");
    }
    let class = facts.os2.get(30).copied().unwrap_or(0);
    let panose = facts.os2.get(32..42).unwrap_or(&[0; 10]);
    let is_fixed = long(facts.post, 12).is_some_and(|f| f != 0) || (panose[0], panose[3]) == (2, 9);
    if is_fixed {
        return Some("monospace");
    }
    match (panose[0], panose[1]) {
        (3, _) => return Some("handwriting"),
        (4, _) => return Some("display"),
        (2, 2..=10) => return Some("serif"),
        (2, 11..=15) => return Some("sans-serif"),
        _ => {}
    }
    match class {
        1..=5 | 7 => Some("serif"),
        8 => Some("sans-serif"),
        9 => Some("display"),
        10 => Some("handwriting"),
        12 => Some("symbols"),
        _ if is_called(&["Script", "Hand", "Handwriting", "Brush"]) => Some("handwriting"),
        _ => None,
    }
}

type Point = (f32, f32);

/// The lines around a letter
#[derive(Default)]
struct Outline {
    lines: Vec<(Point, Point)>,
    start: Point,
    at: Point,
}

/// How many lines a curve becomes
const STEPS: u8 = 8;

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = (x, y);
        self.at = (x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.lines.push((self.at, (x, y)));
        self.at = (x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        // The same curve with two points between
        let third = |a: f32, b: f32| a + (b - a) * 2.0 / 3.0;
        let (x0, y0) = self.at;
        self.curve_to(
            third(x0, x1),
            third(y0, y1),
            third(x, x1),
            third(y, y1),
            x,
            y,
        );
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (x0, y0) = self.at;
        for step in 1..=STEPS {
            let t = f32::from(step) / f32::from(STEPS);
            let u = 1.0 - t;
            let at = |a: f32, b: f32, c: f32, d: f32| {
                u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
            };
            self.line_to(at(x0, x1, x2, x), at(y0, y1, y2, y));
        }
    }

    fn close(&mut self) {
        self.line_to(self.start.0, self.start.1);
    }
}

impl Outline {
    /// How far left and right it goes at a height
    fn edges(&self, y: f32) -> Option<Point> {
        let crossing = |((x0, y0), (x1, y1)): &(Point, Point)| {
            ((*y0 <= y) != (*y1 <= y)).then(|| x0 + (y - y0) * (x1 - x0) / (y1 - y0))
        };
        let all = self.lines.iter().filter_map(crossing);
        all.fold(None, |edges, x| {
            let (a, b) = edges.unwrap_or((x, x));
            Some((a.min(x), b.max(x)))
        })
    }
}

/// What an `H` looks like
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    /// How much wider it is at its feet
    pub feet: f32,
    /// How far it leans to a side, compared to its height
    pub slant: f32,
}

pub fn shape(face: &Face, letter: GlyphId) -> Option<Shape> {
    let mut outline = Outline::default();
    face.outline_glyph(letter, &mut outline)?;
    let heights = outline.lines.iter().map(|l| l.1.1);
    let bottom = heights.clone().fold(f32::INFINITY, f32::min);
    let height = heights.fold(f32::NEG_INFINITY, f32::max) - bottom;
    let at = |share: f32| outline.edges(bottom + height * share);
    let width = |(a, b): Point| b - a;
    let middle = |(a, b): Point| f32::midpoint(a, b);
    let shape = Shape {
        feet: width(at(0.03)?) / width(at(0.5)?),
        slant: (middle(at(0.7)?) - middle(at(0.3)?)) / (height * 0.4),
    };
    (shape.feet.is_finite() && shape.slant.is_finite()).then_some(shape)
}

/// What it is by its letters, if nothing else says it
pub fn of_shape(shape: Option<Shape>, is_italic: bool) -> &'static str {
    match shape {
        // It would say that it is italic if it were only that.
        Some(shape) if !is_italic && shape.slant.abs() > 0.1 => "handwriting",
        Some(shape) if shape.feet > 1.15 => "serif",
        _ => "sans-serif",
    }
}

#[cfg(test)]
#[test]
fn signs_where_letters_should_be() {
    let facts = |has| Facts {
        family: "D050000L",
        os2: &[],
        post: &[],
        has,
    };
    let old = |c: char| u32::from(c) < 256;
    let facts_of_old = facts(&old);
    let scripts = scripts(&facts_of_old);
    assert!(scripts.is_empty());
    assert_eq!(category(&facts_of_old, &scripts), Some("symbols"));
    // Letters, with something for what isn't used
    let latin = |c: char| u32::from(c) < 0x3000;
    assert!(!has_signs_for_letters(&facts(&latin)));
}
