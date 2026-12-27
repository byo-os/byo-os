//! Our own drawings of tiles, faces and digits, for where those of Nudge aren't installed.
//!
//! They are SVG without any text, as that would need fonts.

use byo_kit::pieces::Look;

/// The colors of the numbers from 1 to 8, which can be seen on dark and light
const NUMBERS: [&str; 8] = [
    "#3b82f6", "#16a34a", "#ef4444", "#6366f1", "#b45309", "#0d9488", "#71717a", "#a1a1aa",
];

const RED: &str = "#ef4444";

/// Lines for the numbers, 56 high, and how wide they are
const DIGITS: [(&str, f64); 8] = [
    ("M11 14L22 4V52", 36.0),
    ("M6 17A14 13 0 0 1 34 17C34 29 6 38 6 52H36", 40.0),
    (
        "M7 4H33L19 22C30 22 35 30 35 37C35 47 28 52 20 52C12 52 7 48 5 42",
        40.0,
    ),
    ("M28 52V4L4 38H37", 40.0),
    (
        "M33 4H10L8 24C12 21 16 20 20 20C29 20 35 27 35 36C35 46 28 52 20 52C12 52 7 48 5 43",
        40.0,
    ),
    (
        "M28 4C16 10 6 22 6 37A14 15 0 1 0 34 37A14 15 0 0 0 7 33",
        40.0,
    ),
    ("M5 4H35L16 52", 40.0),
    (
        "M20 4A12 11 0 1 0 20 26A12 11 0 1 0 20 4M20 26A15 13 0 1 0 20 52A15 13 0 1 0 20 26",
        40.0,
    ),
];

/// The picture for a name, such as `tile-3`, `face-oh` or `led-minus`
pub fn draw(name: &str, look: Look) -> Option<String> {
    let (kind, rest) = name.split_once('-').unwrap_or((name, ""));
    let (inner, (width, height)) = match kind {
        "tile" => (tile(rest, look.is_dark)?, (64, 64)),
        "face" => (face(rest)?, (64, 64)),
        "led" => (led(rest)?, (52, 92)),
        _ => return None,
    };
    Some(format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='{width}' height='{height}'>{inner}</svg>"
    ))
}

fn tile(name: &str, is_dark: bool) -> Option<String> {
    let [face, light, shadow, line, floor, ink, blue] = match is_dark {
        true => [
            "#4b4d59", "#646776", "#34353e", "#2b2c33", "#232329", "#d4d4d8", "#93c5fd",
        ],
        false => [
            "#d6d9e2", "#f1f3f8", "#aeb3c2", "#c3c7d2", "#f3f4f7", "#27272a", "#2563eb",
        ],
    };
    let closed = format!(
        "<rect x='2' y='2' width='60' height='60' rx='9' fill='{shadow}'/>\
         <rect x='2' y='2' width='60' height='57' rx='9' fill='{light}'/>\
         <rect x='2' y='4' width='60' height='55' rx='8' fill='{face}'/>"
    );
    let open = format!(
        "<rect x='1' y='1' width='62' height='62' rx='6' fill='{floor}' stroke='{line}' \
         stroke-width='1.6'/>"
    );
    let question = format!(
        "<path d='M22 22C22 10 43 10 43 23C43 32 32 31 32 40' fill='none' stroke='{blue}' \
         stroke-width='7' stroke-linecap='round' stroke-linejoin='round'/>\
         <circle cx='32' cy='51' r='4.4' fill='{blue}'/>"
    );
    let mine = |ink: &str, light: &str| {
        format!(
            "<path d='M32 9V55M9 32H55M16 16L48 48M48 16L16 48' stroke='{ink}' stroke-width='5' \
             stroke-linecap='round'/><circle cx='32' cy='32' r='15' fill='{ink}'/>\
             <circle cx='26.5' cy='26.5' r='4' fill='{light}'/>"
        )
    };
    Some(match name {
        "" => closed,
        "open" => open,
        "question" => closed + &question,
        "question-open" => open + &question,
        "flag" => {
            closed
                + &format!(
                    "<path d='M20 52H44' stroke='{ink}' stroke-width='6' stroke-linecap='round'/>\
                     <path d='M35 50V12' stroke='{ink}' stroke-width='5' stroke-linecap='round'/>\
                     <path d='M35 10L14 21L35 32Z' fill='{RED}' stroke='{RED}' stroke-width='3' \
                     stroke-linejoin='round'/>"
                )
        }
        "mine" => open + &mine(ink, floor),
        "mine-hit" => {
            format!("<rect x='1' y='1' width='62' height='62' rx='6' fill='{RED}'/>")
                + &mine("#27272a", "#ffffff")
        }
        "mine-wrong" => {
            open + &mine(ink, floor)
                + &format!(
                    "<path d='M11 11L53 53M53 11L11 53' stroke='{RED}' stroke-width='6' \
                     stroke-linecap='round'/>"
                )
        }
        number => {
            let i = number.parse::<usize>().ok()?.checked_sub(1)?;
            let ((line, width), color) = (DIGITS.get(i)?, NUMBERS.get(i)?);
            let x = 32.0 - width * 0.4;
            open + &format!(
                "<path transform='translate({x} 9.5) scale(.8)' d='{line}' fill='none' \
                 stroke='{color}' stroke-width='9.5' stroke-linecap='round' stroke-linejoin='round'/>"
            )
        }
    })
}

fn face(name: &str) -> Option<String> {
    const EYES: &str = "<circle cx='22' cy='26' r='4' fill='#4a3208'/>\
                        <circle cx='42' cy='26' r='4' fill='#4a3208'/>";
    let line = |path: &str| {
        format!(
            "<path d='{path}' fill='none' stroke='#4a3208' stroke-width='4' stroke-linecap='round'/>"
        )
    };
    let smile = || EYES.to_owned() + &line("M18 39C24 49 40 49 46 39");
    let look = match name {
        "smile" | "pressed" => smile(),
        "oh" => EYES.to_owned() + "<circle cx='32' cy='44' r='6.5' fill='#4a3208'/>",
        "cool" => {
            "<path d='M8 20H56L54 25C53 36 37 37 34 25H30C27 37 11 36 10 25Z' fill='#27272a'/>"
                .to_owned()
                + &line("M20 42C26 49 38 49 44 42")
        }
        "dead" => line("M17 20L27 30M27 20L17 30M37 20L47 30M47 20L37 30M20 48C25 40 39 40 44 48"),
        _ => return None,
    };
    let [edge, skin] = match name {
        "pressed" => ["#b97f08", "#f0bd22"],
        _ => ["#d99a12", "#ffd23f"],
    };
    let head = format!(
        "<circle cx='32' cy='32' r='29' fill='{edge}'/><circle cx='32' cy='31' r='27.5' fill='{skin}'/>"
    );
    Some(match name {
        "pressed" => format!("<g transform='translate(2 2) scale(.9375)'>{head}{look}</g>"),
        _ => head + &look,
    })
}

/// The seven parts of a digit, clockwise from the top, and the middle one
const PARTS: [(char, &str); 7] = [
    ('a', "M12 8H40"),
    ('b', "M43 11V43"),
    ('c', "M43 49V81"),
    ('d', "M12 84H40"),
    ('e', "M9 49V81"),
    ('f', "M9 11V43"),
    ('g', "M12 46H40"),
];

fn led(name: &str) -> Option<String> {
    let lit = match name {
        "0" => "abcdef",
        "1" => "bc",
        "2" => "abged",
        "3" => "abgcd",
        "4" => "fgbc",
        "5" => "afgcd",
        "6" => "afgedc",
        "7" => "abc",
        "8" => "abcdefg",
        "9" => "abcdfg",
        "minus" => "g",
        "blank" => "",
        _ => return None,
    };
    let parts = PARTS.map(|(part, path)| {
        let color = if lit.contains(part) {
            "#ff4433"
        } else {
            "#3a1a1e"
        };
        format!("<path d='{path}' stroke='{color}' stroke-width='6.4' stroke-linecap='round'/>")
    });
    Some("<rect width='52' height='92' fill='#1b0f12'/>".to_owned() + &parts.concat())
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::icons::decode;

    const TILES: [&str; 8] = [
        "tile",
        "tile-open",
        "tile-flag",
        "tile-question",
        "tile-question-open",
        "tile-mine",
        "tile-mine-hit",
        "tile-mine-wrong",
    ];

    #[test]
    fn all_can_be_drawn() {
        let numbers = (1..=8).map(|n| format!("tile-{n}"));
        let digits = (0..=9).map(|n| format!("led-{n}"));
        let faces = ["smile", "oh", "cool", "dead", "pressed"].map(|n| format!("face-{n}"));
        let others = ["led-minus", "led-blank"].map(str::to_owned);
        let all = TILES.map(str::to_owned).into_iter().chain(numbers);
        let all: Vec<_> = all.chain(faces).chain(digits).chain(others).collect();
        for is_dark in [false, true] {
            let look = Look {
                is_dark,
                ..Look::default()
            };
            let mut seen = Vec::new();
            for name in &all {
                let svg = draw(name, look).expect(name);
                let picture = decode(svg.as_bytes(), 46).expect(name);
                let width = if name.starts_with("led") { 26 } else { 46 };
                assert_eq!((picture.width, picture.height), (width, 46));
                assert!(!seen.contains(&picture), "{name} looks like another");
                seen.push(picture);
            }
        }
        for name in ["tile-0", "tile-9", "face", "led-x", "well"] {
            assert_eq!(draw(name, Look::default()), None);
        }
    }
}
