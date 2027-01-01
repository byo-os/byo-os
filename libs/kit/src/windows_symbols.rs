//! Which of the symbols of Windows stand for the names of our icons. They are letters of `Segoe Fluent Icons` and
//! `Segoe MDL2 Assets`, with the same numbers in both. The second has fewer, so whoever draws one asks the font first.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::LazyLock;

use byo_symbols::letter;

/// An icon says with these only which of several drawings is meant.
const KINDS: [&str; 2] = [".fill", "-symbolic"];

/// The symbols for an icon with several names, the best one first
pub fn of(icon: &str) -> impl Iterator<Item = char> + '_ {
    icon.split_whitespace().filter_map(|name| {
        let plain = KINDS.iter().find_map(|kind| name.strip_suffix(kind));
        letter(name).or_else(|| letter(plain?))
    })
}

/// The names of the files with these letters, in Windows 11 and 10
const FONTS: [&str; 2] = ["SegoeIcons.ttf", "segmdl2.ttf"];

/// What one of them has for an icon, as an SVG. Only its shape counts.
pub fn draw(icon: &str) -> Option<String> {
    static FONT: LazyLock<Option<Vec<u8>>> = LazyLock::new(|| {
        let folder = PathBuf::from(std::env::var_os("SystemRoot")?).join("Fonts");
        FONTS
            .iter()
            .find_map(|f| std::fs::read(folder.join(f)).ok())
    });
    let face = ttf_parser::Face::parse(FONT.as_ref()?, 0).ok()?;
    of(icon).find_map(|sign| shape(&face, sign))
}

/// A letter in the square that all of them have
fn shape(face: &ttf_parser::Face, letter: char) -> Option<String> {
    let glyph = face.glyph_index(letter)?;
    let mut path = Path::default();
    face.outline_glyph(glyph, &mut path)?;
    let (side, top) = (face.units_per_em(), face.ascender());
    let path = path.0;
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {side} {side}\">\
         <path transform=\"matrix(1 0 0 -1 0 {top})\" d=\"{path}\"/></svg>"
    ))
}

/// In the words of SVG
#[derive(Default)]
struct Path(String);

impl Path {
    fn add(&mut self, what: char, numbers: &[f32]) {
        self.0.push(what);
        for number in numbers {
            let _ = write!(self.0, "{number} ");
        }
    }
}

impl ttf_parser::OutlineBuilder for Path {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add('M', &[x, y]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.add('L', &[x, y]);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.add('Q', &[x1, y1, x, y]);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.add('C', &[x1, y1, x2, y2, x, y]);
    }

    fn close(&mut self) {
        self.add('Z', &[]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_known_name_counts() {
        let first = |icon| of(icon).next();
        assert_eq!(first("sf:there.is.none fd:list-add"), Some('\u{e710}'));
        assert_eq!(first("fluent:GlobalNavButton"), Some('\u{e700}'));
        assert_eq!(first("sf:star.fill fd:non-starred"), Some('\u{e735}'));
        assert_eq!(first("sf:trash.fill"), Some('\u{e74d}'));
        assert_eq!(first("fd:edit-copy-symbolic"), Some('\u{e8c8}'));
        assert_eq!(first("app:org.byo.Notes"), None);
    }
}
