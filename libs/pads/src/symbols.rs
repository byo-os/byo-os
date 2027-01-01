//! Arrows and the symbols on buttons, drawn from bars. Those of fonts are all of different sizes, and rarely in the middle.

use byo_kit::out::val;
use byo_kit::page::Page;

/// Two ends of a bar. The symbol reaches from -1 to 1, and y goes down.
type Bar = [(f64, f64); 2];

#[derive(Debug, Clone, PartialEq)]
enum Symbol {
    Bars(Vec<Bar>),
    Circle,
    Square,
}

fn arrow((x, y): (f64, f64)) -> Symbol {
    let wing = |side: f64| {
        let back = 0.72;
        [
            (x, y),
            (x - back * (x + side * y), y - back * (y + side * x)),
        ]
    };
    Symbol::Bars(vec![[(-x, -y), (x, y)], wing(1.0), wing(-1.0)])
}

fn of(text: &str) -> Option<Symbol> {
    Some(match text {
        "↑" => arrow((0.0, -1.0)),
        "↓" => arrow((0.0, 1.0)),
        "←" => arrow((-1.0, 0.0)),
        "→" => arrow((1.0, 0.0)),
        "✕" => Symbol::Bars(vec![[(-0.9, -0.9), (0.9, 0.9)], [(-0.9, 0.9), (0.9, -0.9)]]),
        "+" => Symbol::Bars(vec![[(-0.9, 0.0), (0.9, 0.0)], [(0.0, -0.9), (0.0, 0.9)]]),
        "−" => Symbol::Bars(vec![[(-0.9, 0.0), (0.9, 0.0)]]),
        "△" => {
            // Its middle is between that of its height and that of its area, as it looks too low otherwise.
            let (top, left, right) = ((0.0, -1.1), (-1.1, 0.8), (1.1, 0.8));
            Symbol::Bars(vec![[top, left], [left, right], [right, top]])
        }
        "○" => Symbol::Circle,
        "□" => Symbol::Square,
        _ => return None,
    })
}

pub fn is_symbol(text: &str) -> bool {
    of(text).is_some()
}

/// How thick the lines are
fn line(size: f64) -> f64 {
    (size * 0.125 * 2.0).round().max(3.0) / 2.0
}

/// Draw a symbol that is about as high and wide as `size`. `color` has classes for text.
pub fn draw(id: &str, text: &str, size: f64, color: &str, page: &mut Page) {
    let Some(symbol) = of(text) else {
        return;
    };
    let size = size.round();
    let thick = line(size);
    let class = format!("relative shrink-0 w-[{size}px] h-[{size}px]");
    let props = [
        val("class", class),
        val("role", "img"),
        val("aria-label", text),
    ];
    page.put_with("view", id, &props, |page| {
        let outline = |part: f64, corners: &str| {
            let wide = size * part;
            let edge = (size - wide) / 2.0;
            let color = color.replace("text-", "border-");
            format!(
                "absolute left-[{edge:.2}px] top-[{edge:.2}px] w-[{wide:.2}px] h-[{wide:.2}px] border-[{thick}px] {corners} \
                 rounded-always {color}"
            )
        };
        match symbol {
            Symbol::Circle => page.view(&format!("{id}-0"), &outline(1.06, "rounded-full"), |_| ()),
            Symbol::Square => page.view(&format!("{id}-0"), &outline(0.94, "rounded-[1.5px]"), |_| ()),
            Symbol::Bars(bars) => {
                let color = color.replace("text-", "bg-");
                let half = (size - thick) / 2.0;
                for (i, [from, to]) in bars.into_iter().enumerate() {
                    let (dx, dy) = ((to.0 - from.0) * half, (to.1 - from.1) * half);
                    let long = dx.hypot(dy) + thick;
                    let middle = |a: f64, b: f64| size / 2.0 + (a + b) / 2.0 * half;
                    let (left, top) = (
                        middle(from.0, to.0) - long / 2.0,
                        middle(from.1, to.1) - thick / 2.0,
                    );
                    let props = [
                        val(
                            "class",
                            format!(
                                "absolute left-[{left:.2}px] top-[{top:.2}px] w-[{long:.2}px] h-[{thick}px] rounded-full \
                                 rounded-always {color}"
                            ),
                        ),
                        val("rotate", format!("{:.2}", dy.atan2(dx).to_degrees())),
                    ];
                    page.put("view", &format!("{id}-{i}"), &props);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::{Button, Lettering};

    #[test]
    fn symbols_are_in_the_middle() {
        for text in ["↑", "↓", "←", "→", "✕", "+", "−"] {
            let Some(Symbol::Bars(bars)) = of(text) else {
                panic!("{text}");
            };
            let all = || bars.iter().flatten();
            for at in [|p: &(f64, f64)| p.0, |p: &(f64, f64)| p.1] {
                let least = all().map(at).fold(f64::MAX, f64::min);
                let most = all().map(at).fold(f64::MIN, f64::max);
                assert!((least + most).abs() < 1e-9 && most <= 1.0, "{text}");
            }
        }
    }

    #[test]
    fn no_font_draws_the_symbols_of_a_playstation() {
        for button in [
            Button::South,
            Button::East,
            Button::North,
            Button::West,
            Button::DPadUp,
        ] {
            assert!(is_symbol(Lettering::Tokyo.label(button)));
        }
        assert!(!is_symbol(Lettering::Redmond.label(Button::South)));
    }
}
