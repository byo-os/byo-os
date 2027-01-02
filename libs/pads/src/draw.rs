//! What a controller on a screen looks like.

use byo_kit::out::val;
use byo_kit::page::{Page, Part};

use crate::hands::Hands;
use crate::layout::{Layout, Panel, Rect};
use crate::names::{Input, Lettering};
use crate::symbols;
use crate::wants::{Control, Shape, Wants};

/// How much larger what one touches is than what one sees
pub const AROUND: f64 = 10.0;

/// What a view needs in `events`, so that fingers on it are heard. Use [`touch_props`].
const EVENTS: &str = "pointerdown verbose, pointermove verbose, pointerup verbose, pointercancel verbose, lostpointercapture, scroll";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub lettering: Lettering,
    /// It is on top of a game, which one should still see.
    pub is_over: bool,
}

/// For a view that hears all fingers that are on it
pub fn touch_props(class: &str) -> [byo::Prop; 3] {
    [
        val("class", format!("{class} pointer-events-auto")),
        val("events", EVENTS),
        val("touch-action", "none"),
    ]
}

fn within(at: Rect) -> String {
    let Rect { x, y, w, h } = at;
    format!("absolute left-[{x:.1}px] top-[{y:.1}px] w-[{w:.1}px] h-[{h:.1}px]")
}

/// Where the fingers for a control can be
pub fn area(at: Rect) -> Rect {
    Rect {
        x: at.x - AROUND,
        y: at.y - AROUND,
        w: at.w + 2.0 * AROUND,
        h: at.h + 2.0 * AROUND,
    }
}

/// What is behind everything, in the docked ones and the floating one
pub fn panes(layout: &Layout) -> Vec<Part> {
    let panel = layout.panel;
    let one = |(i, at): (usize, &Rect)| {
        let loose = if panel.is_some() {
            "skin-keyboard-loose"
        } else {
            ""
        };
        let class = format!("{} skin-keyboard {loose}", within(*at));
        Part::new("view", format!("pane-{i}"), move |id, page| {
            page.put_with("view", id, &touch_props(&class), |page| {
                if let Some(panel) = panel {
                    grips(id, &panel, page);
                }
            });
        })
    };
    layout.panes.iter().enumerate().map(one).collect()
}

/// What shows that a panel can be moved, made larger and closed. The panel hears the fingers itself.
fn grips(id: &str, panel: &Panel, page: &mut Page) {
    let Rect { w, h, .. } = panel.at;
    let class = format!(
        "absolute left-[{:.0}px] top-[10px] w-[40px] h-[4px] rounded-full bg-fg-faint pointer-events-none",
        (w - 40.0) / 2.0
    );
    page.view(&format!("{id}-handle"), &class, |_| ());
    let close = panel.close();
    let at = Rect {
        x: close.x - panel.at.x,
        y: close.y - panel.at.y,
        ..close
    };
    let class = format!(
        "{} flex-row items-center justify-center pointer-events-none",
        within(at)
    );
    let symbol = |name: &str, size: &str| {
        [
            val("name", name),
            val("size", size),
            val("class", "text-fg-muted"),
        ]
    };
    page.view(&format!("{id}-close"), &class, |page| {
        let props = symbol("sf:xmark fd:window-close", "12");
        page.put("icon", &format!("{id}-close-icon"), &props);
    });
    let class = format!(
        "absolute left-[{:.0}px] top-[{:.0}px] w-[12px] h-[12px] border-b-2 border-r-2 rounded-br-[7px] \
         border-fg-faint pointer-events-none",
        w - 18.0,
        h - 18.0
    );
    page.view(&format!("{id}-corner"), &class, |_| ());
}

/// The text on a button, and how large that may be
fn label(control: &Control, look: &Look) -> String {
    let written = match control.on.first() {
        Some(Input::Button(button)) => look.lettering.label(*button),
        _ => "",
    };
    control.label.clone().unwrap_or_else(|| written.to_owned())
}

fn size_in(text: &str, width: f64, high: f64) -> f64 {
    // Letters such as those of Chinese, Japanese and Korean are as wide as high.
    let wide = |c: char| if c >= '\u{1100}' { 1.0 } else { 0.62 };
    let all: f64 = text.chars().map(wide).sum();
    ((width - 12.0) / all.max(0.62)).min(high).max(8.0)
}

/// Everything that one can touch. If it isn't in a pane, it hears of fingers itself: its views are called `area-` and the number of
/// the control.
pub fn controls(layout: &Layout, wants: &Wants, hands: &Hands, look: &Look) -> Vec<Part> {
    let all = layout.spots.iter().map(|spot| {
        let control = &wants.controls[spot.control];
        let (is_on, moved) = hands.look(spot.control, layout, wants);
        let (at, outer) = (spot.at, area(spot.at));
        Part::new("view", format!("area-{}", spot.control), |id, page| {
            let class = within(outer);
            let inner = Rect {
                x: AROUND,
                y: AROUND,
                ..at
            };
            let inside = |page: &mut Page| match control.shape {
                Shape::Button => button(id, control, inner, is_on, look, page),
                Shape::Dpad => cross(id, inner, moved, look, page),
                Shape::Buttons => four(id, control, inner, moved, look, page),
                Shape::Slider => slider(id, control, inner, moved, look, page),
                Shape::Stick | Shape::Ball => knob(id, control, inner, is_on, moved, look, page),
                Shape::Motion => {}
            };
            if look.is_over {
                let mut props = touch_props(&class).to_vec();
                if control.is_disabled {
                    props.push(val("opacity", "0.35"));
                }
                page.put_with("view", id, &props, inside);
            } else {
                let class = format!("{class} pointer-events-none");
                let mut props = vec![val("class", class)];
                if control.is_disabled {
                    props.push(val("opacity", "0.35"));
                }
                page.put_with("view", id, &props, inside);
            }
        })
    });
    all.collect()
}

/// The skin of a part, and what comes on top of it while it is pressed, or if all is on top of a game. Themes have their own.
fn skin(part: &str, is_on: bool, look: &Look) -> String {
    let mut all = format!("skin-controller-{part}");
    let mut more = |what: &str| all += &format!(" skin-controller-{part}-{what}");
    if is_on {
        more("pressed");
    }
    if look.is_over {
        more("over");
    }
    if is_on && look.is_over {
        more("over-pressed");
    }
    all
}

/// Round in all themes, as fingers and games count on that
const ROUND: &str = "rounded-full rounded-always";

fn text_color(look: &Look) -> &'static str {
    match look.is_over {
        true => "text-fg skin-controller-label-over",
        false => "text-fg",
    }
}

fn view(id: &str, at: Rect, class: &str, page: &mut Page, inside: impl FnOnce(&mut Page)) {
    let class = format!("{} pointer-events-none {class}", within(at));
    page.view(id, &class, inside);
}

fn button(id: &str, control: &Control, at: Rect, is_on: bool, look: &Look, page: &mut Page) {
    let class = format!(
        "{ROUND} items-center justify-center {}",
        skin("button", is_on, look)
    );
    let text = label(control, look);
    let of = match control.on.first() {
        Some(Input::Button(button)) => Some(*button),
        _ => None,
    };
    let own = control.label.is_none().then_some(of).flatten();
    let color = own.and_then(|b| look.lettering.color(b));
    // On a light one, these colors can't be read.
    let color = match color {
        Some(color) if look.is_over => format!("{color} skin-controller-label-over"),
        Some(color) => format!("text-fg dark:{color}"),
        None => text_color(look).to_owned(),
    };
    view(&format!("{id}-it"), at, &class, page, |page| {
        if let Some(icon) = &control.icon {
            let size = (at.w.min(at.h) * 0.52).round();
            let props = [
                val("name", &**icon),
                val("size", format!("{size}")),
                val("class", text_color(look)),
            ];
            page.put_with("icon", &format!("{id}-icon"), &props, |page| {
                text_in(id, &text, at, &color, page);
            });
        } else {
            text_in(id, &text, at, &color, page);
        }
    });
}

fn text_in(id: &str, text: &str, at: Rect, color: &str, page: &mut Page) {
    if text.is_empty() {
        return;
    }
    if symbols::is_symbol(text) {
        // As high as a capital letter, or a bit more
        let size = (at.w.min(at.h) * 0.45).min(30.0);
        return symbols::draw(&format!("{id}-text"), text, size, color, page);
    }
    // On a wide button, such as L next to ZL, all have the same size.
    let is_alone = text.chars().count() == 1 && at.w < at.h * 1.3;
    let high = if is_alone { 0.54 } else { 0.43 };
    let size = size_in(text, at.w, (at.h * high).min(36.0));
    let class = format!("text-[{size:.0}px] font-medium whitespace-nowrap select-none {color}");
    page.text(&format!("{id}-text"), text, &class);
}

/// A stick or a ball: a well, and what is moved in it
fn knob(
    id: &str,
    control: &Control,
    at: Rect,
    is_on: bool,
    (x, y): (f64, f64),
    look: &Look,
    page: &mut Page,
) {
    let size = at.w;
    let is_ball = control.shape == Shape::Ball;
    let class = format!("{ROUND} {}", skin("well", false, look));
    let text = label(control, look);
    view(&format!("{id}-it"), at, &class, page, |page| {
        let inner = if is_ball { size * 0.86 } else { size * 0.5 };
        let far = if is_ball { 0.0 } else { size * 0.25 };
        let middle = (size - inner) / 2.0;
        let place = Rect {
            x: middle,
            y: middle,
            w: inner,
            h: inner,
        };
        let class = format!(
            "{} pointer-events-none {ROUND} overflow-clip items-center justify-center {} scale-100",
            within(place),
            skin("button", is_on, look)
        );
        let props = [
            val("class", class),
            val("translate-x", format!("{:.1}", x * far)),
            val("translate-y", format!("{:.1}", y * far)),
        ];
        page.put_with("view", &format!("{id}-knob"), &props, |page| {
            if is_ball {
                return dots(id, inner, (x, y), page);
            }
            text_in(id, &text, place, text_color(look), page);
        });
    });
}

/// One sees by them how a ball rolls.
fn dots(id: &str, size: f64, (x, y): (f64, f64), page: &mut Page) {
    let step = size / 2.0;
    for (i, (column, row)) in [
        (0, 0),
        (1, 0),
        (2, 0),
        (0, 1),
        (1, 1),
        (2, 1),
        (0, 2),
        (1, 2),
        (2, 2),
    ]
    .into_iter()
    .enumerate()
    {
        let along = |part: f64, n: i32| (f64::from(n) + part - 1.0) * step;
        let (dx, dy) = (along(x, column), along(y, row));
        // What is at the edge of a ball is seen from the side.
        let far = dx.hypot(dy) / step;
        if far > 0.98 {
            continue;
        }
        let high = (1.0 - far * far).sqrt();
        let dot = 9.0 * (0.4 + 0.6 * high);
        let place = Rect {
            x: step + dx - dot / 2.0,
            y: step + dy - dot / 2.0,
            w: dot,
            h: dot,
        };
        let class = format!("{ROUND} bg-fg-faint");
        view(&format!("{id}-dot{i}"), place, &class, page, |_| ());
    }
}

const WAYS: [(&str, f64, f64); 4] = [
    ("↑", 0.0, -1.0),
    ("↓", 0.0, 1.0),
    ("←", -1.0, 0.0),
    ("→", 1.0, 0.0),
];

/// Which of four directions are pressed
fn is_way((x, y): (f64, f64), (_, dx, dy): (&str, f64, f64)) -> bool {
    dx * x > 0.3 || dy * y > 0.3
}

/// The cross is one bubble, with four arms and a middle in it, of which one sees nothing unless they are pressed. In themes
/// without bubbles, they are all that one sees.
fn cross(id: &str, at: Rect, moved: (f64, f64), look: &Look, page: &mut Page) {
    let size = at.w;
    let bar = |x, y, w, h| Rect { x, y, w, h };
    // In whole pixels, so that there are no gaps between the arms
    let arm = (size * CROSS * (1.0 - ARM) / 2.0).round();
    let wide = (size * CROSS * ARM).round();
    let long = 2.0 * arm + wide;
    let edge = ((size - long) / 2.0).round();
    let corner = (wide * 0.3).round();
    let class = format!("{ROUND} {}", skin("well", false, look));
    let inside = |page: &mut Page| {
        let far = arm + wide;
        let arms = [
            (bar(arm, 0.0, wide, arm), "rounded-t"),
            (bar(arm, far, wide, arm), "rounded-b"),
            (bar(0.0, arm, arm, wide), "rounded-l"),
            (bar(far, arm, arm, wide), "rounded-r"),
        ];
        let class = skin("middle", false, look);
        view(
            &format!("{id}-middle"),
            bar(arm, arm, wide, wide),
            &class,
            page,
            |_| (),
        );
        for (i, (way, (place, ends))) in WAYS.into_iter().zip(arms).enumerate() {
            let class = format!(
                "{ends}-[{corner}px] items-center justify-center {}",
                skin("arm", is_way(moved, way), look)
            );
            view(&format!("{id}-way{i}"), place, &class, page, |page| {
                let arrow = format!("{id}-arrow{i}");
                symbols::draw(&arrow, way.0, wide * 0.5, text_color(look), page);
            });
        }
    };
    view(&format!("{id}-it"), at, &class, page, |page| {
        let class = format!(
            "rounded-[{corner}px] cross-{:.2} {}",
            wide / long * 100.0,
            skin("cross", false, look)
        );
        let all = bar(edge, edge, long, long);
        view(&format!("{id}-cross"), all, &class, page, inside);
    });
}

/// How much of its well a cross is, and how much of that an arm is wide
const CROSS: f64 = 0.86;
const ARM: f64 = 0.35;

/// A button for each direction
fn four(id: &str, control: &Control, at: Rect, moved: (f64, f64), look: &Look, page: &mut Page) {
    let size = at.w * 0.36;
    let far = (at.w - size) / 2.0;
    view(&format!("{id}-it"), at, "", page, |page| {
        for (i, way) in WAYS.into_iter().enumerate() {
            let place = Rect {
                x: far + way.1 * far,
                y: far + way.2 * far,
                w: size,
                h: size,
            };
            let class = format!(
                "{ROUND} items-center justify-center {}",
                skin("button", is_way(moved, way), look)
            );
            view(&format!("{id}-way{i}"), place, &class, page, |page| {
                let arrow = format!("{id}-arrow{i}");
                symbols::draw(&arrow, way.0, size * 0.44, text_color(look), page);
            });
        }
        let middle = Rect {
            x: far,
            y: far,
            w: size,
            h: size,
        };
        view(
            &format!("{id}-name"),
            middle,
            "items-center justify-center",
            page,
            |page| text_in(id, &label(control, look), middle, text_color(look), page),
        );
    });
}

fn slider(id: &str, control: &Control, at: Rect, moved: (f64, f64), look: &Look, page: &mut Page) {
    let class = format!("{ROUND} {}", skin("well", false, look));
    view(&format!("{id}-it"), at, &class, page, |page| {
        let size = at.w.min(at.h);
        let (x, y) = match at.w > at.h {
            true => ((moved.0 + 1.0) / 2.0 * (at.w - size), 0.0),
            false => (0.0, (moved.1 + 1.0) / 2.0 * (at.h - size)),
        };
        let class = format!(
            "{} pointer-events-none {ROUND} items-center justify-center {}",
            within(Rect {
                x: 3.0,
                y: 3.0,
                w: size - 6.0,
                h: size - 6.0,
            }),
            skin("button", false, look)
        );
        let props = [
            val("class", class),
            val("translate-x", format!("{x:.1}")),
            val("translate-y", format!("{y:.1}")),
        ];
        page.put_with("view", &format!("{id}-knob"), &props, |page| {
            text_in(id, &label(control, look), at, text_color(look), page);
        });
    });
}

/// What a game is told about where everything is, a line for each: `jump circle 300 420 54 54`
pub fn geometry(layout: &Layout, wants: &Wants, (x, y): (f64, f64)) -> String {
    let lines = layout.spots.iter().map(|spot| {
        let control = &wants.controls[spot.control];
        let id = &control.id;
        let Rect {
            x: left,
            y: top,
            w,
            h,
        } = spot.at;
        let (left, top) = (left - x, top - y);
        let shape = match control.shape {
            Shape::Dpad => "cross",
            _ if (w - h).abs() < 0.5 => "circle",
            _ => "pill",
        };
        format!("{id} {shape} {left:.0} {top:.0} {w:.0} {h:.0}")
    });
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_fit_in_all_languages() {
        assert_eq!(size_in("A", 54.0, 29.0), 29.0);
        let (latin, korean) = (size_in("Jump", 54.0, 29.0), size_in("점프하기", 54.0, 29.0));
        assert!(korean < latin && korean * 4.0 <= 54.0, "{latin} {korean}");
    }
}
