//! Our own drawings of cards, for where those of Nudge aren't installed.
//!
//! They are SVG without any text, as that would need fonts. The figures of court cards are in `art`: the
//! upper half, which is there twice.

use std::fmt::Write as _;

use crate::cards::{Card, Suit};
use byo_kit::icons::Picture;
use byo_kit::pieces::{Files, Look};

/// How wide and high all drawings are
const SIZE: (f64, f64) = (284.0, 384.0);
const MIDDLE: (f64, f64) = (SIZE.0 / 2.0, SIZE.1 / 2.0);

/// Backs, for when there are no others. Those with a second picture move.
pub const BACKS: [&str; 7] = [
    "back-diamonds",
    "back-fish",
    "back-fish-2",
    "back-leaves",
    "back-night",
    "back-night-2",
    "back-waves",
];

/// The picture for a name, such as `hearts-10`, `slot-empty` or `back-waves`
pub fn draw(name: &str, _: Look) -> Option<String> {
    if let Some(card) = Card::all().find(|c| c.name() == name) {
        return Some(svg(&face(card)));
    }
    let inner = match name {
        "slot-empty" => slot(""),
        "slot-redeal" => slot(
            "<circle cx='142' cy='192' r='54' fill='none' stroke='#fff' stroke-opacity='.45' \
             stroke-width='16'/>",
        ),
        "slot-stop" => slot(
            "<path d='M100 150L184 234M184 150L100 234' stroke='#fff' stroke-opacity='.45' \
             stroke-width='18' stroke-linecap='round'/>",
        ),
        "back-diamonds" => diamonds(),
        "back-waves" => waves(),
        "back-leaves" => leaves(),
        "back-night" => night(false),
        "back-night-2" => night(true),
        "back-fish" => fish(false),
        "back-fish-2" => fish(true),
        _ => return None,
    };
    Some(svg(&inner))
}

/// A picture of Nudge in the dark: cards stay as they are, but places without any are darker, like the table.
pub fn dark(files: &Files, name: &str, height: u32) -> Option<Picture> {
    const PARTS: [f32; 3] = [0.4, 0.55, 0.56];
    let mut picture = files.read(name, height)?;
    if name.starts_with("slot-") {
        for pixel in picture.rgba.chunks_exact_mut(4) {
            for (color, part) in pixel.iter_mut().zip(PARTS) {
                *color = (f32::from(*color) * part).round() as u8;
            }
        }
    }
    Some(picture)
}

fn svg(inner: &str) -> String {
    let (width, height) = SIZE;
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='{width}' height='{height}'>{inner}</svg>"
    )
}

const PAPER: &str = "<rect x='1' y='1' width='282' height='382' rx='18' fill='#fff' stroke='#b9bac4' \
                     stroke-width='2'/>";

fn color(suit: Suit) -> &'static str {
    if suit.is_red() { "#d4242c" } else { "#27272a" }
}

/// In a square of 100
fn shape(suit: Suit) -> &'static str {
    match suit {
        Suit::Hearts => {
            "M50 90C20 66 6 50 6 32C6 18 17 8 29 8C39 8 46 14 50 22C54 14 61 8 71 8C83 8 94 18 94 32\
             C94 50 80 66 50 90Z"
        }
        Suit::Diamonds => {
            "M50 4C58 22 72 38 86 50C72 62 58 78 50 96C42 78 28 62 14 50C28 38 42 22 50 4Z"
        }
        Suit::Spades => {
            "M50 6C66 28 94 42 94 62C94 75 84 82 74 82C65 82 58 78 54 71C55 82 59 90 66 95H34\
             C41 90 45 82 46 71C42 78 35 82 26 82C16 82 6 75 6 62C6 42 34 28 50 6Z"
        }
        Suit::Clubs => {
            "M50 5A20 20 0 0 1 66 37A21 21 0 1 1 54 68C55 80 59 90 67 95H33C41 90 45 80 46 68\
             A21 21 0 1 1 34 37A20 20 0 0 1 50 5Z"
        }
    }
}

/// A line for the name of a rank, 56 high, and how wide it is
fn rank(card: Card) -> (&'static str, f64) {
    match card.rank {
        1 => ("M4 52L20 4L36 52M10 37H30", 40.0),
        2 => ("M6 17A14 13 0 0 1 34 17C34 29 6 38 6 52H36", 40.0),
        3 => (
            "M7 4H33L19 22C30 22 35 30 35 37C35 47 28 52 20 52C12 52 7 48 5 42",
            40.0,
        ),
        4 => ("M28 52V4L4 38H37", 40.0),
        5 => (
            "M33 4H10L8 24C12 21 16 20 20 20C29 20 35 27 35 36C35 46 28 52 20 52C12 52 7 48 5 43",
            40.0,
        ),
        6 => (
            "M28 4C16 10 6 22 6 37A14 15 0 1 0 34 37A14 15 0 0 0 7 33",
            40.0,
        ),
        7 => ("M5 4H35L16 52", 40.0),
        8 => (
            "M20 4A12 11 0 1 0 20 26A12 11 0 1 0 20 4M20 26A15 13 0 1 0 20 52A15 13 0 1 0 20 26",
            40.0,
        ),
        9 => (
            "M12 52C24 46 34 34 34 19A14 15 0 1 0 6 19A14 15 0 0 0 33 23",
            40.0,
        ),
        10 => (
            "M4 12L12 4V52M38 4C30 4 25 14 25 28C25 42 30 52 38 52C46 52 51 42 51 28C51 14 46 4 38 4",
            55.0,
        ),
        11 => ("M28 4V38C28 47 22 52 15 52C8 52 4 47 4 41", 32.0),
        12 => (
            "M20 4C10 4 4 14 4 28C4 42 10 52 20 52C30 52 36 42 36 28C36 14 30 4 20 4M23 38L36 54",
            40.0,
        ),
        _ => ("M7 4V52M34 4L8 33M17 24L36 52", 40.0),
    }
}

/// The sign of a suit, with its center at a place
fn sign(suit: Suit, (x, y): (f64, f64), size: f64, is_turned: bool) -> String {
    let turn = if is_turned { " rotate(180)" } else { "" };
    format!(
        "<path transform='translate({x} {y}){turn} scale({}) translate(-50 -50)' d='{}' fill='{}'/>",
        size / 100.0,
        shape(suit),
        color(suit)
    )
}

/// Where the signs are on a card with a number
fn signs(count: u8) -> Vec<(f64, f64)> {
    let (left, right, top, bottom) = (88.0, 196.0, 72.0, 312.0);
    let column = |x: f64, count: usize| {
        let step = (bottom - top) / (count.max(2) - 1) as f64;
        (0..count).map(move |i| (x, top + step * i as f64))
    };
    let mut all: Vec<_> = match count {
        1 => vec![MIDDLE],
        2 | 3 => column(MIDDLE.0, count.into()).collect(),
        _ => {
            let rows = usize::from(count / 2).min(4);
            let rows = if count == 7 || count == 8 { 3 } else { rows };
            column(left, rows).chain(column(right, rows)).collect()
        }
    };
    // Those between the two columns
    all.extend(match count {
        5 | 9 => vec![MIDDLE],
        7 => vec![(MIDDLE.0, 132.0)],
        8 => vec![(MIDDLE.0, 132.0), (MIDDLE.0, 252.0)],
        10 => vec![(MIDDLE.0, 112.0), (MIDDLE.0, 272.0)],
        _ => Vec::new(),
    });
    all
}

/// The same thing again, upside down
fn twice(inner: &str) -> String {
    let (x, y) = MIDDLE;
    format!("{inner}<g transform='rotate(180 {x} {y})'>{inner}</g>")
}

fn face(card: Card) -> String {
    let suit = card.suit;
    let mut all = PAPER.to_owned();
    match card.rank {
        11..=13 => all += &court(card),
        1 => all += &sign(suit, MIDDLE, 130.0, false),
        count => {
            let signs = signs(count).into_iter();
            all.extend(signs.map(|at| sign(suit, at, 54.0, at.1 > MIDDLE.1)));
        }
    }
    let (line, width) = rank(card);
    let scale = if card.rank == 10 { 0.64 } else { 0.72 };
    let corner = format!(
        "<path transform='translate({} 18) scale({scale} .72)' d='{line}' fill='none' \
         stroke='{}' stroke-width='8.4' stroke-linecap='round' stroke-linejoin='round'/>{}",
        29.0 - width * scale / 2.0,
        color(suit),
        sign(suit, (29.0, 80.0), 30.0, false),
    );
    all + &twice(&corner)
}

fn court(card: Card) -> String {
    let figure = match card.rank {
        11 => include_str!("art/jack.svg"),
        12 => include_str!("art/queen.svg"),
        _ => include_str!("art/king.svg"),
    };
    let [main, dark, petal, back] = match card.suit.is_red() {
        true => ["#d4242c", "#8f1620", "#fff1f1", "#fdf3e3"],
        false => ["#31509b", "#1d2f63", "#dbe6ff", "#eef2fb"],
    };
    let figure = figure
        .replace("@main", main)
        .replace("@dark", dark)
        .replace("@petal", petal);
    let frame =
        |look: &str| format!("<rect x='62' y='42' width='160' height='300' rx='10' {look}/>");
    let half = figure + &sign(card.suit, (83.0, 65.0), 30.0, false);
    frame(&format!("fill='{back}'"))
        + &twice(&half)
        + &frame("fill='none' stroke='#c9a24a' stroke-width='2.5'")
}

fn slot(mark: &str) -> String {
    format!(
        "<rect x='4' y='4' width='276' height='376' rx='17' fill='#000' fill-opacity='.12' \
         stroke='#fff' stroke-opacity='.3' stroke-width='4'/>{mark}"
    )
}

fn back(color: &str, inner: &str) -> String {
    format!(
        "{PAPER}<clipPath id='in'><rect x='12' y='12' width='260' height='360' rx='11'/></clipPath>\
         <g clip-path='url(#in)'><rect width='284' height='384' fill='{color}'/>{inner}</g>"
    )
}

/// Writing to a string doesn't fail.
macro_rules! add {
    ($all:expr, $($part:tt)*) => {
        write!($all, $($part)*).expect("there is memory")
    };
}

fn diamonds() -> String {
    let mut all = String::new();
    for (row, column) in (0..15).flat_map(|r| (0..11).map(move |c| (r, c))) {
        let shift = if row % 2 == 0 { 0.0 } else { 14.2 };
        let (x, y) = (
            f64::from(column) * 28.4 - 14.2 + shift,
            f64::from(row) * 28.0 - 22.0,
        );
        add!(
            all,
            "<path transform='translate({x} {y})' d='M0 -20L11 0L0 20L-11 0Z' fill='#4f7fd6'/>\
             <circle cx='{x}' cy='{y}' r='3.2' fill='#dbe6ff'/>"
        );
    }
    back("#2a4f9e", &all)
}

fn waves() -> String {
    let mut all = String::new();
    // Each row covers a part of the one above.
    for (row, column) in (0..17).flat_map(|r| (0..8).map(move |c| (r, c))) {
        let x = column * 48 - 24 - 24 * (row % 2);
        let y = row * 26 - 24;
        for (radius, color) in [(27, "#0f766e"), (19, "#2dd4bf"), (11, "#ccfbf1")] {
            add!(
                all,
                "<circle cx='{x}' cy='{y}' r='{radius}' fill='{color}'/>"
            );
        }
    }
    back("#0f766e", &all)
}

fn leaves() -> String {
    let mut all = String::new();
    for (row, column) in (0..7).flat_map(|r| (0..5).map(move |c| (r, c))) {
        let (x, y) = (28 + column * 57, 24 + row * 57);
        let turn = if (row + column) % 2 == 0 { -45 } else { 45 };
        add!(
            all,
            "<g transform='translate({x} {y}) rotate({turn})'>\
             <path d='M0 -25C15 -12 15 12 0 25C-15 12 -15 -12 0 -25Z' fill='#f6b26b'/>\
             <path d='M0 -18V25M0 -4L7 -10M0 -4L-7 -10M0 8L7 2M0 8L-7 2' stroke='#7f1d1d' \
             stroke-width='2.4' stroke-linecap='round' fill='none'/></g>"
        );
    }
    back("#9b2c2c", &all)
}

/// Some stars get brighter, and one falls.
fn night(is_second: bool) -> String {
    const STARS: [(f64, f64, f64); 11] = [
        (50.0, 60.0, 5.0),
        (110.0, 40.0, 3.0),
        (236.0, 50.0, 4.0),
        (78.0, 120.0, 5.0),
        (220.0, 130.0, 4.0),
        (140.0, 140.0, 4.0),
        (40.0, 180.0, 5.0),
        (100.0, 205.0, 3.0),
        (250.0, 190.0, 3.0),
        (182.0, 196.0, 5.0),
        (60.0, 250.0, 3.0),
    ];
    let mut all = "<circle cx='198' cy='84' r='34' fill='#fdf3c4'/>\
                   <circle cx='184' cy='76' r='30' fill='#1e2a5e'/>"
        .to_owned();
    for (i, (x, y, size)) in STARS.into_iter().enumerate() {
        let size = size * if is_second && i % 3 == 0 { 2.1 } else { 1.2 };
        add!(
            all,
            "<path transform='translate({x} {y}) scale({size})' \
             d='M0 -1L.28 -.28L1 0L.28 .28L0 1L-.28 .28L-1 0L-.28 -.28Z' fill='#fdf3c4'/>"
        );
    }
    if is_second {
        all += "<path d='M60 78L132 112' stroke='#fdf3c4' stroke-width='3' stroke-linecap='round'/>\
                <circle cx='134' cy='113' r='5' fill='#fff'/>";
    }
    all += "<path d='M0 330L60 262L104 306L170 236L230 300L284 262V384H0Z' fill='#35478c'/>\
            <path d='M0 384V344L70 306L140 350L214 304L284 340V384Z' fill='#16204a'/>\
            <path d='M128 356V330L144 316L160 330V356Z' fill='#0d1430'/>\
            <rect x='138' y='334' width='12' height='12' fill='#ffd666'/>";
    back("#1e2a5e", &all)
}

/// The fish swim a bit, and the plants sway.
fn fish(is_second: bool) -> String {
    let moved = if is_second { 16 } else { 0 };
    let mut all = "<path d='M0 0H284V90C200 120 90 70 0 104Z' fill='#5cc3ea'/>".to_owned();
    for (x, y, size, side, color, stripes) in [
        (110 + moved, 130, 1.15, 1.15, "#ff8a3d", "#ffffff"),
        (184 - moved, 206, 0.8, -0.8, "#ffd23f", "#e07b00"),
        (84 + moved, 268, 0.7, 0.7, "#ff6b8a", "#c2334f"),
    ] {
        add!(
            all,
            "<g transform='translate({x} {y}) scale({side} {size})'>\
             <path d='M-26 0L-48 -16C-44 -5 -44 5 -48 16Z' fill='{stripes}'/>\
             <path d='M-32 0C-18 -22 16 -22 34 0C16 22 -18 22 -32 0Z' fill='{color}'/>\
             <path d='M2 -16C-4 -6 -4 6 2 16L-8 15C-13 5 -13 -5 -8 -15Z' fill='{stripes}'/>\
             <circle cx='20' cy='-4' r='4' fill='#fff'/><circle cx='21' cy='-4' r='2.2' \
             fill='#1f2937'/></g>"
        );
    }
    for (x, y, size) in [
        (170, 110, 5),
        (180, 88, 7),
        (172, 64, 4),
        (120, 220, 4),
        (112, 198, 6),
    ] {
        let y = y - moved;
        add!(
            all,
            "<circle cx='{x}' cy='{y}' r='{size}' fill='none' stroke='#e6f7ff' stroke-width='2.4'/>"
        );
    }
    all +=
        "<path d='M0 384V340C60 322 120 352 180 338C220 328 260 336 284 344V384Z' fill='#f0d090'/>";
    let side = if is_second { -1 } else { 1 };
    for x in [40, 60, 226, 248] {
        add!(
            all,
            "<path transform='translate({x} 0) scale({side} 1)' d='M0 352C-14 326 14 306 0 280\
             C-10 266 0 256 6 246' fill='none' stroke='#1f8a5b' stroke-width='8' \
             stroke-linecap='round'/>"
        );
    }
    back("#2e9fd3", &all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::icons::decode;

    #[test]
    fn all_can_be_drawn() {
        let cards: Vec<_> = Card::all().map(Card::name).collect();
        let slots = ["slot-empty", "slot-redeal", "slot-stop"];
        let names = cards.iter().map(String::as_str).chain(BACKS).chain(slots);
        let mut seen = Vec::new();
        for name in names {
            let svg = draw(name, Look::default()).unwrap();
            assert!(!svg.contains('@'), "{name}");
            let picture = decode(svg.as_bytes(), 96).expect(name);
            assert_eq!((picture.width, picture.height), (71, 96));
            assert!(!seen.contains(&picture), "{name} looks like another");
            seen.push(picture);
        }
        assert_eq!(draw("back-none", Look::default()), None);
    }

    #[test]
    fn as_many_signs_as_the_number() {
        for count in 1..=10 {
            let all = signs(count);
            assert_eq!(all.len(), usize::from(count));
            // They look the same upside down, but for seven.
            let is_there = |x: f64, y: f64| {
                all.iter()
                    .any(|(a, b)| (a - x).abs() < 0.1 && (b - y).abs() < 0.1)
            };
            let same = all.iter().all(|(x, y)| is_there(SIZE.0 - x, SIZE.1 - y));
            assert_eq!(same, count != 7);
        }
    }
}
