//! The sheet of a calendar for a day, such as `calendar:17+JUL`. Our sets have one for each day of a month, with nothing in its
//! red bar. That is where the month goes, in the same kind of letters as on the calendar that always is 17 July.

use std::fmt::Write;

use byo_kit::icons::{self, Picture};
use ttf_parser::{Face, OutlineBuilder, Tag};

const FONT: &[u8] = include_bytes!("../../../assets/fonts/Nunito.ttf");

/// How much of the bar the letters take
const HIGH: f32 = 0.54;
/// And how much of its width, if there are many
const WIDE: f32 = 0.8;

/// Something longer isn't a month.
const MOST_LETTERS: usize = 12;

/// Where the red bar is, which is seen a bit from the side in some themes
#[derive(Debug, Clone, Copy, PartialEq)]
struct Bar {
    left: f32,
    right: f32,
    /// At its left edge
    top: f32,
    bottom: f32,
    /// How much lower it is for each pixel to the right
    slope: f32,
}

impl Bar {
    fn of(sheet: &Picture) -> Option<Self> {
        let (width, height) = (sheet.width as usize, sheet.height as usize);
        let is_red = |x: usize, y: usize| {
            let i = (y * width + x) * 4;
            matches!(sheet.rgba.get(i..i + 4), Some([r, g, b, a]) if *a > 200 && *r > 180 && *g < 130 && *b < 130)
        };
        // Some numbers are red in other sets, but not as wide as a bar.
        let row =
            (0..height / 2).find(|y| (0..width).filter(|x| is_red(*x, *y)).count() > width / 2)?;
        let left = (0..width).find(|x| is_red(*x, row))?;
        let right = (0..width).rfind(|x| is_red(*x, row))? + 1;
        // Its edges next to the sides, as the rings are in front of it elsewhere
        let edges = |share: f32| {
            let x = left as f32 + (right - left) as f32 * share;
            let mut column = (0..height).filter(|y| is_red(x as usize, *y));
            let first = column.next()?;
            Some((x, first as f32, column.next_back()? as f32 + 1.0))
        };
        let (from, to) = (edges(0.12)?, edges(0.88)?);
        let slope = ((to.1 - from.1) + (to.2 - from.2)) / 2.0 / (to.0 - from.0);
        let back = (from.0 - left as f32) * slope;
        Some(Self {
            left: left as f32,
            right: right as f32,
            top: from.1 - back,
            bottom: from.2 - back,
            slope,
        })
    }
}

/// Letters next to each other as an SVG path, and how wide they are. Each begins where the one before it ends.
fn letters(text: &str) -> Option<(String, f32, f32)> {
    let mut face = Face::parse(FONT, 0).ok()?;
    face.set_variation(Tag::from_bytes(b"wght"), 900.0)?;
    let mut line = Line::default();
    for letter in text.chars() {
        let glyph = face.glyph_index(letter)?;
        face.outline_glyph(glyph, &mut line);
        line.x += f32::from(face.glyph_hor_advance(glyph)?);
    }
    Some((line.path, line.x, f32::from(face.capital_height()?)))
}

#[derive(Default)]
struct Line {
    path: String,
    x: f32,
}

impl Line {
    fn add(&mut self, what: char, points: &[(f32, f32)]) {
        self.path.push(what);
        for (x, y) in points {
            let _ = write!(self.path, "{} {} ", x + self.x, -y);
        }
    }
}

impl OutlineBuilder for Line {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add('M', &[(x, y)]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.add('L', &[(x, y)]);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.add('Q', &[(x1, y1), (x, y)]);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.add('C', &[(x1, y1), (x2, y2), (x, y)]);
    }

    fn close(&mut self) {
        self.path.push('Z');
    }
}

/// Write something into the bar.
fn write(sheet: &mut Picture, text: &str) -> Option<()> {
    let bar = Bar::of(sheet)?;
    let (path, wide, high) = letters(text)?;
    let across = (bar.bottom - bar.top) * HIGH / high;
    let scale = across.min((bar.right - bar.left) * WIDE / wide);
    let middle = (bar.left + bar.right) / 2.0;
    // The rings reach into the upper part, so it is a bit below the middle.
    let center = (bar.top + bar.bottom) / 2.0 + (bar.bottom - bar.top) * 0.05;
    let y = center + (middle - bar.left) * bar.slope + high * scale / 2.0;
    let (x, lower) = (wide * scale / 2.0, bar.slope * scale);
    let y = y - x * bar.slope;
    let x = middle - x;
    let (width, height) = (sheet.width, sheet.height);
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {width} {height}' width='{width}' height='{height}'>\
         <path fill='#fff' transform='matrix({scale} {lower} 0 {scale} {x} {y})' d='{path}'/></svg>"
    );
    let text = icons::drawing(&svg, width.max(height))?;
    if (text.width, text.height) != (width, height) {
        return None;
    }
    let pixels = sheet.rgba.as_chunks_mut::<4>().0.iter_mut();
    for (pixel, over) in pixels.zip(text.rgba.as_chunks::<4>().0) {
        let share = f32::from(over[3]) / 255.0;
        for (color, over) in pixel.iter_mut().zip(&over[..3]) {
            *color = (f32::from(*color) * (1.0 - share) + f32::from(*over) * share).round() as u8;
        }
    }
    Some(())
}

/// The sheet for `17+JUL`, or only for `17`. Without our sets, there is none.
pub fn sheet(text: &str, size: u32) -> Option<Picture> {
    let (day, month) = text.split_once('+').unwrap_or((text, ""));
    let day: u8 = day.parse().ok().filter(|d| (1..=31).contains(d))?;
    let mut sheet = icons::by_name(&format!("sf:{day}.calendar"), size)?;
    if !month.is_empty()
        && month.chars().count() <= MOST_LETTERS
        && write(&mut sheet, month).is_none()
    {
        tracing::debug!("{month} can't be written on this calendar");
    }
    Some(sheet)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A white sheet whose bar is lower at the right
    fn slanted() -> Picture {
        let color = |x: u32, y: u32| match (x, y) {
            (10..90, _) if y >= 10 + x / 20 && y < 35 + x / 20 => [255, 75, 55, 255],
            (10..90, 35..90) => [240, 240, 250, 255],
            _ => [0; 4],
        };
        let all = (0..100 * 100).flat_map(|i| color(i % 100, i / 100));
        Picture {
            width: 100,
            height: 100,
            rgba: all.collect(),
        }
    }

    #[test]
    fn the_month_is_in_the_bar() {
        let mut sheet = slanted();
        let bar = Bar::of(&sheet).unwrap();
        assert!((bar.slope - 0.05).abs() < 0.02, "{bar:?}");
        assert!(
            (bar.top - 10.0).abs() < 2.0 && (bar.bottom - 35.0).abs() < 2.0,
            "{bar:?}"
        );
        let old = sheet.clone();
        for month in ["JAN", "SEPTEMBER"] {
            sheet = old.clone();
            write(&mut sheet, month).unwrap();
            let pixels = sheet.rgba.as_chunks::<4>().0.iter();
            let new = pixels.zip(old.rgba.as_chunks::<4>().0).enumerate();
            let new: Vec<_> = new
                .filter(|(_, (a, b))| a != b)
                .map(|(i, _)| (i % 100, i / 100))
                .collect();
            assert!(new.len() > 50, "{month}");
            assert!(
                new.iter()
                    .all(|(x, y)| (12..88).contains(x) && (12..40).contains(y)),
                "{month} {new:?}"
            );
        }
    }

    #[test]
    fn what_isnt_a_day_has_no_sheet() {
        for wrong in ["0+JAN", "32+JAN", "x", "", "../1"] {
            assert!(sheet(wrong, 64).is_none(), "{wrong}");
        }
        assert!(
            Bar::of(&Picture {
                width: 2,
                height: 2,
                rgba: vec![255; 16]
            })
            .is_none()
        );
    }
}
