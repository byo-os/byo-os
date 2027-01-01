//! A box of sixty crayons, which get shorter the more they are used.

use std::path::PathBuf;
use std::sync::LazyLock;

use byo_kit::icons::{self, Picture};
use byo_kit::tr_later;

use crate::color::Color;

pub const IN_ROW: usize = 10;

/// How far apart they are, and how far a row is in front of the one behind it. Every other row is
/// half of one to the right, so its tips are between those behind it.
pub const APART: f64 = 22.0;
const BEHIND: f64 = 28.0;

/// How high the picture of one is
pub const HEIGHT: f64 = 88.0;

/// How much of the first row can be seen. The rest is in the box.
const SEEN: f64 = 50.0;

/// How far one comes out of the box that is chosen
pub const LIFT: f64 = 8.0;

/// After how many uses there is less of one. Each piece takes longer than the last one.
const WEAR: [u32; 9] = [2, 5, 9, 15, 23, 34, 48, 66, 90];

/// How many pictures there are, from a new one to a stub
pub const STAGES: usize = WEAR.len() + 1;

/// The names, row by row, from the back to the front
pub const ALL: [(&str, u32); 60] = [
    (tr_later!("Fire engine"), 0xd91e18),
    // Translators: The name of a color, as of a crayon
    (tr_later!("Paprika"), 0xc2401c),
    (tr_later!("Campfire"), 0xf26b1d),
    (tr_later!("Apricot jam"), 0xf9a03f),
    // Translators: The name of a color, as of a crayon
    (tr_later!("Marigold"), 0xf7b500),
    (tr_later!("Taxi"), 0xffd400),
    (tr_later!("Lemon peel"), 0xffee58),
    (tr_later!("Pear skin"), 0xc6d93b),
    (tr_later!("Granny’s apple"), 0x8bc53f),
    (tr_later!("Tennis court"), 0x3f8f3a),
    (tr_later!("Rose hip"), 0xb51235),
    // Translators: The name of a color, a strong pink like the berry
    (tr_later!("Raspberry"), 0xe02a5f),
    (tr_later!("Flamingo"), 0xfc7a93),
    (tr_later!("Salmon run"), 0xff8c78),
    (tr_later!("Peach fuzz"), 0xffc3a0),
    (tr_later!("Custard"), 0xffe9a8),
    (tr_later!("Lime soda"), 0xd2f56b),
    (tr_later!("Spring leaf"), 0x9fe07a),
    (tr_later!("Mint tea"), 0x98e3bd),
    (tr_later!("Pine needle"), 0x1f5c3f),
    (tr_later!("Beetroot"), 0x7a1244),
    (tr_later!("Fuchsia hedge"), 0xd62598),
    (tr_later!("Bubble gum"), 0xff9ccd),
    // Translators: The name of a color, as of a crayon
    (tr_later!("Orchid"), 0xd87fd9),
    (tr_later!("Wisteria"), 0xc8b8f2),
    (tr_later!("Lavender field"), 0xa99be0),
    (tr_later!("Violet hour"), 0x5b45c4),
    (tr_later!("Grape soda"), 0x8e3bb8),
    (tr_later!("Eggplant"), 0x471f56),
    (tr_later!("Plum cake"), 0x683a5e),
    (tr_later!("Midnight train"), 0x151f45),
    (tr_later!("School uniform"), 0x233a78),
    (tr_later!("Blueprint"), 0x1d4fb8),
    (tr_later!("Cornflower"), 0x5c86ea),
    (tr_later!("Swimming pool"), 0x35a7e0),
    (tr_later!("Clear sky"), 0x8fceff),
    // Translators: The name of a color, as of a crayon
    (tr_later!("Glacier"), 0xcdecf7),
    (tr_later!("Harbor fog"), 0x8fa8b3),
    (tr_later!("Lagoon"), 0x12b5b0),
    // Translators: The name of a color, as of a crayon
    (tr_later!("Peacock"), 0x0b6e78),
    (tr_later!("Toffee"), 0xb06f2e),
    (tr_later!("Terracotta"), 0xc46a48),
    (tr_later!("Cinnamon stick"), 0x8c4a25),
    (tr_later!("Cocoa powder"), 0x5a3421),
    (tr_later!("Coffee bean"), 0x38231a),
    (tr_later!("Biscuit"), 0xe3bd86),
    // Translators: The name of a color, light yellow like sand
    (tr_later!("Sandcastle"), 0xe6d3a5),
    (tr_later!("Straw hat"), 0xf0dc9a),
    (tr_later!("Khaki tent"), 0x9a8f5a),
    (tr_later!("Olive jar"), 0x6b6a26),
    (tr_later!("Blackboard"), 0x252b2a),
    (tr_later!("Coal cellar"), 0x0a0a0a),
    (tr_later!("Wet slate"), 0x464c54),
    (tr_later!("Pencil lead"), 0x6e6e73),
    (tr_later!("Rain cloud"), 0x95979c),
    (tr_later!("Tin can"), 0xb8babd),
    // Translators: The name of a color, as of a crayon
    (tr_later!("Pebble"), 0xd3d1cb),
    (tr_later!("Porcelain"), 0xeeeeea),
    (tr_later!("Fresh snow"), 0xffffff),
    (tr_later!("Candle wax"), 0xfbf5df),
];

pub fn color(crayon: usize) -> Color {
    let code = ALL.get(crayon).map_or(0, |c| c.1);
    let [_, r, g, b] = code.to_be_bytes();
    Color::from_bytes([r, g, b, 255])
}

/// The one with this color. Each has another one.
pub fn of(color: Color) -> Option<usize> {
    let hex = color.with_alpha(1.0).hex();
    (0..ALL.len()).find(|c| self::color(*c).hex() == hex)
}

/// Which picture shows one that was used so often
pub fn stage(uses: u32) -> usize {
    WEAR.iter().take_while(|w| uses >= **w).count()
}

/// Where the left and the top of the space of a crayon are. Its picture is as high as all are.
pub fn place(crayon: usize) -> (f64, f64) {
    let (row, column) = (crayon / IN_ROW, crayon % IN_ROW);
    let aside = (row % 2) as f64 * APART / 2.0;
    (column as f64 * APART + aside, LIFT + row as f64 * BEHIND)
}

/// How much space all of them take
pub fn size() -> (f64, f64) {
    let rows = ALL.len().div_ceil(IN_ROW);
    (
        (IN_ROW as f64 + 0.5) * APART,
        LIFT + (rows - 1) as f64 * BEHIND + SEEN,
    )
}

/// The one that is seen at a point, or else the nearest one in the row that is there. `uses` says how short each is.
pub fn at(x: f64, y: f64, uses: impl Fn(usize) -> u32) -> Option<usize> {
    let (width, height) = size();
    if !(0.0..width).contains(&x) || !(0.0..height).contains(&y) {
        return None;
    }
    let rows = ALL.len().div_ceil(IN_ROW);
    let in_row = |row: usize| {
        let (left, _) = place(row * IN_ROW);
        let column = ((x - left) / APART).max(0.0) as usize;
        row * IN_ROW + column.min(IN_ROW - 1)
    };
    let is_seen = |crayon: &usize| {
        let (left, top) = place(*crayon);
        pictures().get(stage(uses(*crayon))).is_some_and(|picture| {
            let scale = f64::from(picture.height) / HEIGHT;
            let middle = f64::from(picture.width) / 2.0;
            let x = middle + (x - left - APART / 2.0) * scale;
            let y = (y - top) * scale;
            let is_in = (0.0..f64::from(picture.width)).contains(&x)
                && (0.0..f64::from(picture.height)).contains(&y);
            let pixel = (y as usize * picture.width as usize + x as usize) * 4 + 3;
            is_in && picture.rgba[pixel] > 128
        })
    };
    // Those in front hide the others.
    let seen = (0..rows).rev().map(in_row).find(is_seen);
    let row = ((y - LIFT) / BEHIND).max(0.0) as usize;
    Some(seen.unwrap_or_else(|| in_row(row.min(rows - 1))))
}

/// The next one in some direction, for the arrow keys
pub fn step(crayon: usize, key: &str) -> Option<usize> {
    let next = match key {
        "ArrowLeft" => crayon.checked_sub(1)?,
        "ArrowRight" => crayon + 1,
        "ArrowUp" => crayon.checked_sub(IN_ROW)?,
        "ArrowDown" => crayon + IN_ROW,
        _ => return None,
    };
    (next < ALL.len()).then_some(next)
}

/// A picture of a crayon in its color. Where the original is red, there is the color, with the light and the shade
/// that it has. White and black stay what they are.
pub fn tint(red: &Picture, color: Color) -> Picture {
    let color = [color.r, color.g, color.b];
    let pixels = red.rgba.as_chunks::<4>().0.iter();
    let rgba = pixels.flat_map(|[r, g, _, a]| {
        let (high, low) = (f64::from(*r), f64::from(*g));
        let [r, g, b] = color.map(|c| (low + (high - low) * c).round() as u8);
        [r, g, b, *a]
    });
    Picture {
        width: red.width,
        height: red.height,
        rgba: rgba.collect(),
    }
}

/// Without what is empty at the left and right, but with the crayon still in the middle
fn trim(picture: Picture) -> Picture {
    let (width, height) = (picture.width as usize, picture.height as usize);
    let pixels = picture.rgba.as_chunks::<4>().0;
    let used = (0..width).filter(|x| (0..height).any(|y| pixels[y * width + x][3] > 0));
    let from_edge = used.map(|x| x.min(width - 1 - x)).min();
    let Some(cut) = from_edge.filter(|c| *c > 0) else {
        return picture;
    };
    let rows = pixels.chunks(width).flat_map(|row| &row[cut..width - cut]);
    Picture {
        width: (width - 2 * cut) as u32,
        height: picture.height,
        rgba: rows.flatten().copied().collect(),
    }
}

/// Where the tip begins, in rows of pixels
fn tip(picture: &Picture) -> usize {
    let mut rows = picture.rgba.chunks(picture.width as usize * 4);
    let is_used = |row: &[u8]| row.as_chunks::<4>().0.iter().any(|p| p[3] > 128);
    rows.position(is_used).unwrap_or(0)
}

/// The same crayon, further up, so that its tip is where the one of a new crayon is. The box hides how long they are,
/// except at its sides, so there is more of the plain paper instead of a gap below the foot.
fn raise(picture: Picture, to: usize) -> Picture {
    let up = tip(&picture).saturating_sub(to);
    let wide = picture.width as usize * 4;
    let paper = picture.height as usize * 4 / 5;
    if up == 0 || up >= paper {
        return picture;
    }
    let (above, below) = picture.rgba.split_at(paper * wide);
    let mut rgba = above[up * wide..].to_vec();
    rgba.extend(below[..wide].repeat(up));
    rgba.extend(below);
    Picture { rgba, ..picture }
}

/// The red pictures of all stages, twice as large as they are shown
pub fn pictures() -> &'static [Picture] {
    static ALL: LazyLock<Vec<Picture>> = LazyLock::new(|| {
        let size = HEIGHT as u32 * 2;
        let of = |stage: usize| {
            let read = files(stage).find_map(|f| std::fs::read(f).ok());
            let picture = read.and_then(|data| icons::decode(&data, size));
            trim(picture.unwrap_or_else(|| drawn(stage, size)))
        };
        let all: Vec<_> = (0..STAGES).map(of).collect();
        let top = all.first().map_or(0, tip);
        all.into_iter().map(|p| raise(p, top)).collect()
    });
    &ALL
}

/// Where a picture can be. The size that is the next larger one is the best.
fn files(stage: usize) -> impl Iterator<Item = PathBuf> {
    let data = byo_kit::types::data_folders();
    let folders = data.into_iter().rev().map(|f| f.join("byo-os/crayons"));
    folders.flat_map(move |folder| {
        ["256", "512", "1024", "128"]
            .map(|size| folder.join(size).join(format!("crayon-{stage}.png")))
    })
}

/// A simple one, for as long as there is no picture
fn drawn(stage: usize, size: u32) -> Picture {
    // It stands on the floor, and gets shorter at the tip. The paper is torn off after it.
    let top = 6.0 + 7.5 * stage as f64;
    let paper = (top + 21.0).min(88.0);
    // The more it was used, the blunter it is.
    let blunt = 2.0 + 0.7 * stage as f64;
    let (left, right) = (38.0, 62.0);
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='100'>\
         <defs><linearGradient id='g'>\
         <stop offset='0' stop-color='#a00000'/><stop offset='0.3' stop-color='#ff4040'/>\
         <stop offset='0.55' stop-color='#f00000'/><stop offset='1' stop-color='#800000'/>\
         </linearGradient></defs>\
         <path d='M{} {top} L{} {top} L58.5 {} L58.5 99 L41.5 99 L41.5 {} Z' fill='url(#g)'/>\
         <rect x='{left}' y='{paper}' width='24' height='{}' rx='1.5' fill='url(#g)'/>\
         <path d='M{left} {} H{right} M{left} 93 H{right}' stroke='#300000' stroke-width='1.6'/>\
         </svg>",
        50.0 - blunt,
        50.0 + blunt,
        top + 15.0,
        top + 15.0,
        98.5 - paper,
        paper + 5.0,
    );
    icons::decode(svg.as_bytes(), size).unwrap_or(Picture {
        width: 1,
        height: 1,
        rgba: vec![0; 4],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_get_shorter() {
        assert_eq!((stage(0), stage(1), stage(2)), (0, 0, 1));
        assert_eq!((stage(89), stage(90), stage(u32::MAX)), (8, 9, 9));
        assert!((0..100).map(stage).is_sorted());
        let heights: Vec<usize> = (0..STAGES)
            .map(|s| {
                let picture = drawn(s, 100);
                let pixels = picture.rgba.as_chunks::<4>().0;
                pixels
                    .chunks(100)
                    .filter(|row| row.iter().any(|p| p[3] > 128))
                    .count()
            })
            .collect();
        assert!(heights.is_sorted_by(|a, b| a > b), "{heights:?}");
        assert!(heights[STAGES - 1] > 10);
    }

    #[test]
    fn each_has_a_name_of_its_own() {
        let mut names: Vec<_> = ALL.iter().map(|c| c.0).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), ALL.len());
        let mut colors: Vec<_> = ALL.iter().map(|c| c.1).collect();
        colors.sort_unstable();
        colors.dedup();
        assert_eq!(colors.len(), ALL.len());
        assert_eq!(color(5).hex(), "#ffd400");
        assert_eq!(of(color(5).with_alpha(0.5)), Some(5));
        assert_eq!(of(Color::new(0.1, 0.2, 0.3)), None);
    }

    #[test]
    fn where_they_are() {
        // The middle of the paper, just above the tips in front of it
        for crayon in 0..ALL.len() {
            let (x, y) = place(crayon);
            assert_eq!(at(x + APART / 2.0, y + 26.0, |_| 0), Some(crayon));
        }
        // Also when they are worn
        let (x, y) = place(IN_ROW);
        let middle = at(x + APART / 2.0, y + 11.0, |_| 1000);
        assert_eq!(middle, Some(IN_ROW));
        let (width, height) = size();
        assert_eq!(at(width - 5.0, height - 1.0, |_| 0), Some(59));
        assert_eq!(at(width, 5.0, |_| 0), None);
        assert_eq!(at(-1.0, 5.0, |_| 0), None);
        assert_eq!(step(0, "ArrowLeft"), None);
        assert_eq!(step(12, "ArrowDown"), Some(22));
        assert_eq!(step(55, "ArrowDown"), None);
    }

    #[test]
    fn colors_instead_of_red() {
        let red = Picture {
            width: 4,
            height: 1,
            rgba: vec![
                255, 255, 255, 255, 0, 0, 0, 255, 255, 0, 0, 128, 128, 0, 0, 255,
            ],
        };
        let blue = tint(&red, Color::new(0.0, 0.2, 1.0));
        assert_eq!(blue.rgba[..4], [255; 4]);
        assert_eq!(blue.rgba[4..8], [0, 0, 0, 255]);
        assert_eq!(blue.rgba[8..12], [0, 51, 255, 128]);
        assert_eq!(blue.rgba[12..], [0, 26, 128, 255]);
    }

    #[test]
    fn all_tips_are_at_the_same_height() {
        let new = drawn(0, 200);
        for stage in 0..STAGES {
            let picture = drawn(stage, 200);
            let size = picture.rgba.len();
            let raised = raise(picture, tip(&new));
            assert_eq!((tip(&raised), raised.rgba.len()), (tip(&new), size));
        }
        let tips: Vec<_> = pictures().iter().map(tip).collect();
        assert!(tips.iter().all(|t| *t == tips[0]), "{tips:?}");
    }

    #[test]
    fn nothing_at_the_sides() {
        let mut rgba = vec![0; 6 * 4];
        rgba[2 * 4 + 3] = 9;
        let picture = trim(Picture {
            width: 6,
            height: 1,
            rgba,
        });
        assert_eq!((picture.width, picture.rgba[3]), (2, 9));
    }
}
