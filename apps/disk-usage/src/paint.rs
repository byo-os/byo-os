//! Drawing the map: each file is a soft cushion in the color of its kind, lit from the top left.

use crate::kinds::{Color, Kind};
use crate::layout::{Look, Map, Rect, Tile};

/// Where the light is. It is one long.
const LIGHT: (f32, f32, f32) = (-0.30, -0.42, 0.857);
/// How bright everything is without it, and how much it adds
const AMBIENT: f32 = 0.60;
const DIRECT: f32 = 0.47;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    pub is_dark: bool,
    /// Only files of this kind have a color.
    pub only: Option<Kind>,
}

/// How many threads draw
const MOST: usize = 6;

/// Pixels that are blue, green, red and alpha, with the colors multiplied by that. Where there is nothing, one
/// sees through.
pub fn paint(map: &Map, style: Style, (width, height): (usize, usize), pixels: &mut [u8]) {
    if width == 0 || height == 0 {
        return;
    }
    let count = std::thread::available_parallelism().map_or(1, |n| n.get().min(MOST));
    let rows = height.div_ceil(count);
    std::thread::scope(|scope| {
        for (i, band) in pixels[..width * height * 4]
            .chunks_mut(rows * width * 4)
            .enumerate()
        {
            scope.spawn(move || paint_band(map, style, width, i * rows, band));
        }
    });
}

/// Only the rows from `first`
fn paint_band(map: &Map, style: Style, width: usize, first: usize, pixels: &mut [u8]) {
    pixels.fill(0);
    let area = (width, first, first + pixels.len() / (width * 4));
    let mut at = 0;
    while let Some(tile) = map.tiles.get(at) {
        // What is in it isn't here either.
        let is_here = tile.rect.bottom >= area.1 as f32 && tile.rect.top <= area.2 as f32;
        match tile.look {
            _ if !is_here => {
                at = tile.end as usize;
                continue;
            }
            Look::Folder => {}
            Look::Frame => frame(&tile.rect, area, pixels),
            Look::File | Look::Rest => cushion(tile, style, area, pixels),
        }
        at += 1;
    }
}

/// Which whole pixels a rectangle has, as far as they are in the rows of the band: left, right, top, bottom
fn inside(
    rect: &Rect,
    (width, first, last): (usize, usize, usize),
) -> (usize, usize, usize, usize) {
    // Negative ones are 0.
    let round = |n: f32| n.round() as usize;
    (
        round(rect.left).min(width),
        round(rect.right).min(width),
        round(rect.top).clamp(first, last),
        round(rect.bottom).clamp(first, last),
    )
}

/// A gray that fits on light and dark
fn frame(rect: &Rect, area: (usize, usize, usize), pixels: &mut [u8]) {
    const ALPHA: u8 = 56;
    const GRAY: u8 = 28;
    let (left, right, top, bottom) = inside(rect, area);
    if left >= right {
        return;
    }
    for y in top..bottom {
        let row = (y - area.1) * area.0;
        for pixel in pixels[(row + left) * 4..(row + right) * 4].chunks_exact_mut(4) {
            pixel.copy_from_slice(&[GRAY, GRAY, GRAY, ALPHA]);
        }
    }
}

pub fn color(kind: Kind, style: Style) -> [f32; 3] {
    let shown: Color = match style.only {
        Some(only) if only != kind => {
            let gray = if style.is_dark { 62 } else { 214 };
            [gray, gray, gray]
        }
        _ => kind.color().0,
    };
    // As bright as in the light, they would glare.
    let share = if style.is_dark { 0.88 } else { 1.0 };
    shown.map(|c| f32::from(c) * share)
}

fn cushion(tile: &Tile, style: Style, area: (usize, usize, usize), pixels: &mut [u8]) {
    let (left, right, top, bottom) = inside(&tile.rect, area);
    if left >= right {
        return;
    }
    let [red, green, blue] = color(tile.kind, style);
    let (x, y) = (tile.cushion.x, tile.cushion.y);
    for row in top..bottom {
        let slope = y.0 * (row as f32 + 0.5) + y.1;
        // What is the same for all of the row
        let light = LIGHT.2 - slope * LIGHT.1;
        let length = slope * slope + 1.0;
        let start = (row - area.1) * area.0;
        let row = pixels[(start + left) * 4..(start + right) * 4].chunks_exact_mut(4);
        for (i, pixel) in row.enumerate() {
            let slope = x.0 * ((left + i) as f32 + 0.5) + x.1;
            let cosine = (light - slope * LIGHT.0) / (slope * slope + length).sqrt();
            let bright = AMBIENT + DIRECT * cosine.max(0.0);
            // Numbers that are too large end at 255.
            pixel[0] = (blue * bright) as u8;
            pixel[1] = (green * bright) as u8;
            pixel[2] = (red * bright) as u8;
            pixel[3] = 255;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Wish;
    use crate::tree::tests::{add, file};
    use crate::tree::{Entry, Measure, ROOT, Tree};

    fn draw(tree: &Tree, style: Style) -> impl Fn(usize, usize) -> [u8; 4] {
        let wish = Wish {
            folder: ROOT,
            width: 200.0,
            height: 100.0,
            scale: 1.0,
            measure: Measure::Allocated,
        };
        let mut pixels = vec![9; 200 * 100 * 4];
        paint(&Map::new(tree, wish), style, (200, 100), &mut pixels);
        move |x, y| {
            let at = (y * 200 + x) * 4;
            pixels[at..at + 4].try_into().unwrap()
        }
    }

    #[test]
    fn cushions() {
        let mut tree = Tree::new("/x".into());
        add(&mut tree, ROOT, &[("a.png", file(Kind::Images, 100))]);
        let at = draw(&tree, Style::default());
        let bright = |x, y| {
            let [b, g, r, a] = at(x, y);
            assert_eq!(a, 255);
            assert!(r > g && g > b, "it is amber");
            u32::from(r) + u32::from(g) + u32::from(b)
        };
        // The light comes from the top left, and no pixel is left out.
        bright(0, 0);
        assert!(bright(20, 10) > bright(180, 90));
        assert!(bright(100, 50) > bright(199, 99));
        let dark = draw(
            &tree,
            Style {
                is_dark: true,
                only: None,
            },
        );
        assert!(dark(100, 50)[2] < at(100, 50)[2]);
        let only = Style {
            is_dark: false,
            only: Some(Kind::Audio),
        };
        let [b, g, r, _] = draw(&tree, only)(100, 50);
        assert!(r == g && g == b, "it isn't one of those");
    }

    #[test]
    fn frames() {
        let mut tree = Tree::new("/x".into());
        let folders = add(&mut tree, ROOT, &[("a", Entry::folder())]);
        add(&mut tree, folders[0], &[("b", file(Kind::Code, 100))]);
        let at = draw(&tree, Style::default());
        assert_eq!(at(100, 8), [28, 28, 28, 56]);
        assert_eq!(at(100, 50)[3], 255);
        assert_eq!(at(1, 50), [28, 28, 28, 56]);
    }

    #[test]
    fn nothing_to_draw() {
        paint(&Map::default(), Style::default(), (0, 10), &mut []);
        let mut pixels = [7; 16];
        paint(&Map::default(), Style::default(), (2, 2), &mut pixels);
        assert_eq!(pixels, [0; 16]);
    }
}
