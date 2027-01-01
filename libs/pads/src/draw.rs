//! What a controller on a screen looks like.

use byo_kit::out::val;
use byo_kit::page::{Page, Part};

use crate::hands::Hands;
use crate::layout::{Layout, Rect};
use crate::names::{Brand, Input};
use crate::wants::{Control, Shape, Wants};

/// How much larger what one touches is than what one sees
pub const AROUND: f64 = 10.0;

/// What a view needs in `events`, so that fingers on it are heard. Use [`touch_props`].
const EVENTS: &str = "pointerdown verbose, pointermove verbose, pointerup verbose, pointercancel verbose, lostpointercapture, scroll";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub brand: Brand,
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

/// What is behind everything, in the docked ones
pub fn panes(layout: &Layout) -> Vec<Part> {
    let one = |(i, at): (usize, &Rect)| {
        let class = format!("{} skin-keyboard", within(*at));
        Part::new("view", format!("pane-{i}"), move |id, page| {
            page.put("view", id, &touch_props(&class));
        })
    };
    layout.panes.iter().enumerate().map(one).collect()
}

/// The text on a button, and how large that may be
fn label(control: &Control, look: &Look) -> String {
    let written = match control.on.first() {
        Some(Input::Button(button)) => look.brand.label(*button),
        _ => "",
    };
    control.label.clone().unwrap_or_else(|| written.to_owned())
}

fn size_in(text: &str, width: f64, high: f64) -> f64 {
    let count = text.chars().count().max(1) as f64;
    ((width - 14.0) / (count * 0.62)).min(high).max(8.0)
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
                Shape::Dpad => cross(id, inner, is_on, moved, look, page),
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

/// What something that can be pressed is made of
fn material(is_on: bool, look: &Look) -> &'static str {
    match (look.is_over, is_on) {
        (true, false) => "bubble mirror-50 bg-black/30 border border-white/25",
        (true, true) => "bubble mirror-50 bg-white/50 border border-white/60 scale-95",
        (false, false) => "bubble bg-control",
        (false, true) => "bubble bg-control-pressed scale-95",
    }
}

/// What something lies in that can be moved
fn well(look: &Look) -> &'static str {
    match look.is_over {
        true => "bg-black/20 border border-white/25",
        false => "bg-black/10 dark:bg-black/30 border border-line-faint",
    }
}

fn text_color(look: &Look) -> &'static str {
    if look.is_over {
        "text-white"
    } else {
        "text-fg"
    }
}

fn view(id: &str, at: Rect, class: &str, page: &mut Page, inside: impl FnOnce(&mut Page)) {
    let class = format!("{} pointer-events-none {class}", within(at));
    page.view(id, &class, inside);
}

fn button(id: &str, control: &Control, at: Rect, is_on: bool, look: &Look, page: &mut Page) {
    let class = format!(
        "rounded-full items-center justify-center {}",
        material(is_on, look)
    );
    let text = label(control, look);
    let of = match control.on.first() {
        Some(Input::Button(button)) => Some(*button),
        _ => None,
    };
    let own = control.label.is_none().then_some(of).flatten();
    let color = own.and_then(|b| look.brand.color(b));
    // On a light one, these colors can't be read.
    let color = match color {
        Some(color) if look.is_over => color.to_owned(),
        Some(color) => format!("text-fg dark:{color}"),
        None => text_color(look).to_owned(),
    };
    view(&format!("{id}-it"), at, &class, page, |page| {
        if let Some(icon) = &control.icon {
            let size = (at.w.min(at.h) * 0.46).round();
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
    let high = if text.chars().count() == 1 {
        0.44
    } else {
        0.38
    };
    let size = size_in(text, at.w, (at.h * high).min(30.0));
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
    let class = format!("rounded-full {}", well(look));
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
            "{} pointer-events-none rounded-full overflow-clip items-center justify-center {}",
            within(place),
            material(is_on, look).replace(" scale-95", "")
        );
        let props = [
            val("class", class),
            val("translate-x", format!("{:.1}", x * far)),
            val("translate-y", format!("{:.1}", y * far)),
        ];
        page.put_with("view", &format!("{id}-knob"), &props, |page| {
            if is_ball {
                return dots(id, inner, (x, y), look, page);
            }
            text_in(id, &text, place, text_color(look), page);
        });
    });
}

/// One sees by them how a ball rolls.
fn dots(id: &str, size: f64, (x, y): (f64, f64), look: &Look, page: &mut Page) {
    let step = size / 2.0;
    let color = if look.is_over {
        "bg-white/35"
    } else {
        "bg-fg-faint"
    };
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
        let class = format!("rounded-full {color}");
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

fn cross(id: &str, at: Rect, is_on: bool, moved: (f64, f64), look: &Look, page: &mut Page) {
    let size = at.w;
    let class = format!("rounded-full {}", well(look));
    view(&format!("{id}-it"), at, &class, page, |page| {
        let (wide, long) = (size * 0.3, size * 0.86);
        let (edge, side) = ((size - long) / 2.0, (size - wide) / 2.0);
        let color = match (look.is_over, is_on) {
            (true, _) => "bg-white/25",
            (false, _) => "bg-control",
        };
        let bar = |x, y, w, h| Rect { x, y, w, h };
        let arm = (long - wide) / 2.0;
        // Three pieces, so that nothing is on top of itself, as one sees through it.
        let class = format!("rounded-[8px] {color}");
        view(
            &format!("{id}-row"),
            bar(edge, side, long, wide),
            &class,
            page,
            |_| (),
        );
        let up = format!("rounded-t-[8px] {color}");
        view(
            &format!("{id}-up"),
            bar(side, edge, wide, arm),
            &up,
            page,
            |_| (),
        );
        let down = format!("rounded-b-[8px] {color}");
        let y = side + wide;
        view(
            &format!("{id}-down"),
            bar(side, y, wide, arm),
            &down,
            page,
            |_| (),
        );
        for (i, way) in WAYS.into_iter().enumerate() {
            let far = (long - wide) / 2.0;
            let place = bar(side + way.1 * far, side + way.2 * far, wide, wide);
            let color = match is_way(moved, way) {
                true => "text-accent",
                false if look.is_over => "text-white/80",
                false => "text-fg-muted",
            };
            let class = "items-center justify-center";
            view(&format!("{id}-way{i}"), place, class, page, |page| {
                let class = format!("text-[{:.0}px] select-none {color}", wide * 0.6);
                page.text(&format!("{id}-arrow{i}"), way.0, &class);
            });
        }
    });
}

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
                "rounded-full items-center justify-center {}",
                material(is_way(moved, way), look)
            );
            view(&format!("{id}-way{i}"), place, &class, page, |page| {
                let class = format!(
                    "text-[{:.0}px] select-none {}",
                    size * 0.5,
                    text_color(look)
                );
                page.text(&format!("{id}-arrow{i}"), way.0, &class);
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
    let class = format!("rounded-full {}", well(look));
    view(&format!("{id}-it"), at, &class, page, |page| {
        let size = at.w.min(at.h);
        let (x, y) = match at.w > at.h {
            true => ((moved.0 + 1.0) / 2.0 * (at.w - size), 0.0),
            false => (0.0, (moved.1 + 1.0) / 2.0 * (at.h - size)),
        };
        let class = format!(
            "{} pointer-events-none rounded-full items-center justify-center {}",
            within(Rect {
                x: 3.0,
                y: 3.0,
                w: size - 6.0,
                h: size - 6.0,
            }),
            material(false, look)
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
