//! BYO/OS: text that goes from top to bottom.
//!
//! It is laid out in lines as any other, only that these are as long as the text is high. Then all of it is turned by 90°
//! clockwise, which is right for Mongolian, and for Latin letters in Chinese and Japanese. Characters that stand upright
//! are turned back, each in the middle of its line.

use core::ops::Range;

use bevy_math::{Rect, Vec2};
use bevy_reflect::{std_traits::ReflectDefault, Reflect};
use swash::{scale::ScaleContext, FontRef};

/// Where lines go, and where the next one is
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Reflect)]
#[reflect(Default, Clone, PartialEq, Hash)]
pub enum Writing {
    /// From left to right (or the other way), and then below
    #[default]
    Horizontal,
    /// From top to bottom, and then to the left: Japanese, Chinese
    VerticalRl,
    /// From top to bottom, and then to the right: Mongolian
    VerticalLr,
}

impl Writing {
    /// Whether lines go from top to bottom
    pub const fn is_vertical(self) -> bool {
        !matches!(self, Self::Horizontal)
    }

    /// A size with its sides exchanged if lines are vertical: from the page to the lines, or back
    pub fn exchanged(self, size: Vec2) -> Vec2 {
        if self.is_vertical() {
            Vec2::new(size.y, size.x)
        } else {
            size
        }
    }
}

/// What happens to a character when the line is turned
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    /// It lies on its side, or the line isn't turned at all.
    #[default]
    Turned,
    /// It stands upright, with the form that the font has for vertical lines.
    Upright,
    /// It is upright if the font has such a form, and turned otherwise, such as brackets.
    IfReplaced,
    /// Several stand next to each other in the space of one, such as two digits. The number tells them from the next.
    Together(u32),
}

/// A place for several characters that are [`Turn::Together`], in physical pixels
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Cell {
    pub number: u32,
    /// How wide they are
    pub width: f32,
    /// How much space there is after each in the line, so that all together are as long as one character
    pub spacing: f32,
}

/// What stands upright in vertical lines although it would lie on its side otherwise, in the space of one character
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Reflect)]
#[reflect(Default, Clone, PartialEq, Hash)]
pub enum Combine {
    /// As Unicode says
    #[default]
    Nothing,
    /// Numbers with one or two digits, unless they belong to a longer word
    Digits,
    /// Words of one or two digits or capital letters as well, such as OK and A4, and the keys of a shortcut, as in menus
    Short,
}

/// What Unicode says about a character (`Vertical_Orientation`, UAX #50). Ranges include what isn't assigned.
#[rustfmt::skip]
pub fn turn_of(char: char) -> Turn {
    match char as u32 {
        0..=0xa6 => Turn::Turned,
        // Tr
        0x2018..=0x2019 | 0x201c..=0x201d | 0x2329..=0x232a | 0x3008..=0x3011 | 0x3014..=0x301f | 0x3030 | 0x30a0
        | 0x30fc | 0xfe59..=0xfe5e | 0xff08..=0xff09 | 0xff1a..=0xff1b | 0xff3b | 0xff3d | 0xff3f | 0xff5b..=0xff60
        | 0xffe3 => Turn::IfReplaced,
        // U and Tu
        0xa7 | 0xa9 | 0xae | 0xb1 | 0xbc..=0xbe | 0xd7 | 0xf7 | 0x2ea..=0x2eb | 0x1100..=0x11ff | 0x1401..=0x167f
        | 0x18b0..=0x18f5 | 0x2016 | 0x2020..=0x2021 | 0x2030..=0x2031 | 0x203b..=0x203c | 0x2042 | 0x2047..=0x2049
        | 0x2051 | 0x20dd..=0x20e0 | 0x20e2..=0x20e4 | 0x2100..=0x2101 | 0x2103..=0x2109 | 0x210f | 0x2113..=0x2114
        | 0x2116..=0x2117 | 0x211e..=0x2123 | 0x2125 | 0x2127 | 0x2129 | 0x212e | 0x2135..=0x213f | 0x2145..=0x214a
        | 0x214c..=0x214d | 0x214f..=0x2189 | 0x221e | 0x2234..=0x2235 | 0x2300..=0x2307 | 0x230c..=0x231f
        | 0x2324..=0x2328 | 0x232b | 0x237d..=0x239a | 0x23be..=0x23cd | 0x23cf | 0x23d1..=0x23db | 0x23e2..=0x2422
        | 0x2424..=0x24ff | 0x25a0..=0x2619 | 0x2620..=0x2767 | 0x2776..=0x2793 | 0x2b12..=0x2b2f | 0x2b50..=0x2b59
        | 0x2b97 | 0x2bb8..=0x2bd1 | 0x2bd3..=0x2beb | 0x2bf0..=0x2bff | 0x2e50..=0x2e51 | 0x2e80..=0xa4c6
        | 0xa960..=0xa97c | 0xac00..=0xd7fb | 0xe000..=0xfad9 | 0xfe10..=0xfe19 | 0xfe30..=0xfe48 | 0xfe50..=0xfe57
        | 0xfe5f..=0xfe62 | 0xfe68..=0xfe6b | 0xff01..=0xff0c | 0xff0e..=0xff19 | 0xff1f..=0xff5a | 0xffe0..=0xffe6
        | 0xfffc..=0xfffd | 0x10980..=0x1099f | 0x11580..=0x115dd | 0x11a00..=0x11abf | 0x13000..=0x14646
        | 0x16fe0..=0x1b2fb | 0x1cec0..=0x1d1ea | 0x1d2e0..=0x1d378 | 0x1d800..=0x1daaf | 0x1f000..=0x1f7f0
        | 0x1f900..=0x1faf8 | 0x20000..=0x33479 | 0xf0000..=0x10fffd => Turn::Upright,
        _ => Turn::Turned,
    }
}

/// The parts of a text that are turned in the same way, in bytes
pub(crate) fn parts(text: &str, combine: Combine) -> Vec<(Range<usize>, Turn)> {
    let mut parts: Vec<(Range<usize>, Turn)> = Vec::new();
    let mut chars = text.char_indices().peekable();
    let mut is_in_word = false;
    // After ⌘ and so on, which are only in shortcuts
    let mut is_after_key = false;
    let mut number = 0;
    while let Some((start, char)) = chars.next() {
        let mut end = start + char.len_utf8();
        let mut turn = turn_of(char);
        // What changes the character before belongs to it: accents, and which one of its forms it has.
        if matches!(char as u32, 0x300..=0x36f | 0x200d | 0xfe00..=0xfe0f | 0x1f3fb..=0x1f3ff | 0xe0100..=0xe01ef)
            && let Some((last, _)) = parts.last_mut()
        {
            last.end = end;
            continue;
        }
        if combine == Combine::Short {
            let is_key = matches!(char, '⌃' | '⌥' | '⇧' | '⌘');
            // Return, Tab and Caps Lock
            let is_sign = matches!(char, '↩' | '↪' | '↵' | '⇤' | '⇥' | '⇪');
            // An arrow that is a key, and not one between two words, which goes along with them
            if is_key || is_sign || (is_after_key && matches!(char, '←'..='↙' | '⇞' | '⇟')) {
                turn = Turn::Upright;
            }
            let can_be = |c: char| c.is_ascii_digit() || c.is_ascii_uppercase();
            if (can_be(char) && !is_in_word) || (is_after_key && char.is_ascii_graphic()) {
                let mut ahead = chars.clone();
                let next = ahead.next_if(|(_, c)| can_be(*c));
                if ahead.peek().is_none_or(|(_, c)| !c.is_ascii_graphic()) {
                    if let Some((at, next)) = next {
                        end = at + next.len_utf8();
                        chars.next();
                    }
                    number += 1;
                    turn = Turn::Together(number);
                }
            }
            is_in_word = char.is_ascii_graphic();
            is_after_key = is_key;
        } else if combine == Combine::Digits && char.is_ascii_digit() && !is_in_word {
            let mut count = 1;
            while let Some((at, next)) = chars.next_if(|(_, c)| c.is_ascii_digit()) {
                end = at + next.len_utf8();
                count += 1;
            }
            // As in `1.5`, `12%` and `3D`
            let goes_on = chars.peek().is_some_and(|(_, c)| c.is_ascii_graphic());
            if count <= 2 && !goes_on {
                number += 1;
                turn = Turn::Together(number);
            }
            is_in_word = goes_on;
        } else {
            is_in_word = char.is_ascii_graphic();
        }
        match parts.last_mut() {
            Some((last, same)) if *same == turn => last.end = end,
            _ => parts.push((start..end, turn)),
        }
    }
    parts
}

/// Whether the font had another form of a character that is [`Turn::IfReplaced`]: then it isn't the one that it has for it
/// without that.
pub(crate) fn is_replaced(font: &FontRef, glyph: u16) -> bool {
    const ALL: [Range<u32>; 16] = [
        0x2018..0x201a,
        0x201c..0x201e,
        0x2329..0x232b,
        0x3008..0x3012,
        0x3014..0x3020,
        0x3030..0x3031,
        0x30a0..0x30a1,
        0x30fc..0x30fd,
        0xfe59..0xfe5f,
        0xff08..0xff0a,
        0xff1a..0xff1c,
        0xff3b..0xff3c,
        0xff3d..0xff3e,
        0xff3f..0xff40,
        0xff5b..0xff61,
        0xffe3..0xffe4,
    ];
    let map = font.charmap();
    !ALL.into_iter().flatten().any(|c| map.map(c) == glyph)
}

/// How far above the base line the middle of what a font draws is, as a part of its size. All fonts in a line have that at
/// the same place if it is vertical.
pub(crate) fn middle(font: &FontRef, scale_cx: &mut ScaleContext) -> f32 {
    // The line that joins Mongolian letters is where U+180A is, which is only a piece of it.
    let stem = font.charmap().map('\u{180a}');
    if stem != 0 {
        const SIZE: f32 = 100.0;
        let mut scaler = scale_cx.builder(*font).size(SIZE).build();
        if let Some(outline) = scaler.scale_outline(stem) {
            let bounds = outline.bounds();
            return (bounds.min.y + bounds.max.y) / 2.0 / SIZE;
        }
    }
    // For Chinese and Japanese, these are the box of a character, other than the values for lines.
    let typo = |table: &[u8]| {
        let at = |i: usize| {
            Some(f32::from(i16::from_be_bytes(
                table.get(i..i + 2)?.try_into().ok()?,
            )))
        };
        Some((at(68)?, at(70)?))
    };
    let units = f32::from(font.metrics(&[]).units_per_em.max(1));
    let typo = font.table(u32::from_be_bytes(*b"OS/2")).and_then(typo);
    typo.map_or(0.38, |(up, down)| (up + down) / 2.0 / units)
}

/// From lines to the page
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Place {
    /// Where lines go
    pub writing: Writing,
    /// How wide the page is, as the first line is at its right in [`Writing::VerticalRl`]
    pub width: f32,
}

impl Place {
    /// Where something in a line is. `line` says from where to where that goes in the block.
    pub fn to_page(self, line: (f32, f32), rect: Rect) -> Rect {
        let x = |y: f32| match self.writing {
            Writing::VerticalRl => self.width - y,
            // What is above in a line is at the right here, too, but the line after it isn't at its left.
            _ => line.0 + line.1 - y,
        };
        match self.writing {
            Writing::Horizontal => rect,
            _ => Rect::new(x(rect.max.y), rect.min.x, x(rect.min.y), rect.max.x),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(text: &str, combine: Combine) -> Vec<(&str, Turn)> {
        let parts = parts(text, combine).into_iter();
        parts.map(|(r, t)| (&text[r], t)).collect()
    }

    #[test]
    fn what_stands_upright() {
        use Turn::{IfReplaced, Together, Turned, Upright};
        assert_eq!(
            texts("第3章、「Rust」ー", Combine::Nothing),
            [
                ("第", Upright),
                ("3", Turned),
                ("章、", Upright),
                ("「", IfReplaced),
                ("Rust", Turned),
                ("」ー", IfReplaced),
            ]
        );
        assert_eq!(texts("ᠮᠣᠩᠭᠣᠯ 12", Combine::Nothing), [("ᠮᠣᠩᠭᠣᠯ 12", Turned)]);
        assert_eq!(
            texts("12月3日", Combine::Digits),
            [
                ("12", Together(1)),
                ("月", Upright),
                ("3", Together(2)),
                ("日", Upright),
            ]
        );
        for longer in ["2027", "1.5", "B5", "3D", "12%"] {
            assert_eq!(texts(longer, Combine::Digits), [(longer, Turned)]);
        }
        let short = |text| texts(text, Combine::Short);
        for upright in ["OK", "A4", "12", "B"] {
            assert_eq!(short(upright), [(upright, Together(1))]);
        }
        for longer in ["USB", "Ok", "2027", "1.5", "A-4", "I'm"] {
            assert_eq!(short(longer), [(longer, Turned)]);
        }
        assert_eq!(short("⇧⌘S"), [("⇧⌘", Upright), ("S", Together(1))]);
        assert_eq!(short("⌘→"), [("⌘→", Upright)]);
        assert_eq!(short("⌘,"), [("⌘", Upright), (",", Together(1))]);
        assert_eq!(short("↵"), [("↵", Upright)]);
        assert_eq!(short("a → b"), [("a → b", Turned)]);
        // The accent isn't on its own.
        assert_eq!(texts("か\u{301}", Combine::Nothing), [("か\u{301}", Upright)]);
    }

    #[test]
    fn where_lines_are() {
        let rect = Rect::new(10.0, 22.0, 15.0, 26.0);
        let at = |writing| {
            Place {
                writing,
                width: 100.0,
            }
            .to_page((20.0, 40.0), rect)
        };
        assert_eq!(at(Writing::Horizontal), rect);
        // Close to the top of its line, so close to its right
        assert_eq!(at(Writing::VerticalRl), Rect::new(74.0, 10.0, 78.0, 15.0));
        assert_eq!(at(Writing::VerticalLr), Rect::new(34.0, 10.0, 38.0, 15.0));
    }
}
