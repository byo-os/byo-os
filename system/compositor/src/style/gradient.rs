//! Gradients: `background-gradient`, written as in CSS, and classes such as `bg-linear-to-b from-black/40`.

use std::f32::consts::{SQRT_2, TAU};

use bevy::prelude::*;
use bevy::ui::{
    AngularColorStop, ColorStop, ConicGradient, Gradient, InterpolationColorSpace, LinearGradient,
    RadialGradient, RadialGradientShape,
};

use super::shadow::{split_respecting_parens, tokenize_shadow};
use super::tailwind::any_color;
use crate::props::types::{parse_angle, parse_f32, parse_val};

/// More than anyone needs. Each costs something for every frame.
const MOST: usize = 8;
const MOST_STOPS: usize = 64;

/// Of one that repeats. The same as in `edges.wgsl`.
pub const MOST_LINES: usize = 16;

/// What classes say about it
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// The angle, clockwise from the top
    Linear(f32),
    Radial,
    Conic(f32),
    /// Isn't a gradient, but a [`Pattern`]
    Checks,
}

/// What `render/edges.rs` draws behind something
#[derive(Debug, Clone, PartialEq)]
pub enum Pattern {
    /// `repeating-linear-gradient`: its angle, and which colors are where, in logical pixels.
    Lines {
        angle: f32,
        stops: Vec<(Color, f32)>,
    },
    /// Squares of two colors, each as large as a logical pixel
    Checks(Color, Color),
}

/// One of `from-`, `via-` and `to-`
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Stop {
    pub color: Option<Color>,
    /// In percent
    pub at: Option<f32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Classes {
    pub shape: Option<Shape>,
    pub from: Stop,
    pub via: Stop,
    pub to: Stop,
}

/// The angle of `to-b` and so on
fn side(name: &str) -> Option<f32> {
    let eighth = ["t", "tr", "r", "br", "b", "bl", "l", "tl"]
        .iter()
        .position(|s| *s == name)?;
    Some(eighth as f32 * TAU / 8.0)
}

impl Classes {
    /// What follows `bg-`, if it is about a gradient
    pub fn shape(&mut self, name: &str) -> bool {
        let angle = |degrees: &str| parse_f32(degrees).map(f32::to_radians);
        let shape = match name {
            "none" => {
                self.shape = None;
                return true;
            }
            "radial" => Some(Shape::Radial),
            "checks" => Some(Shape::Checks),
            "conic" => Some(Shape::Conic(0.0)),
            _ => {
                let linear = name
                    .strip_prefix("linear-")
                    .or_else(|| name.strip_prefix("gradient-"));
                if let Some(rest) = linear {
                    let to = rest.strip_prefix("to-").and_then(side);
                    to.or_else(|| angle(rest)).map(Shape::Linear)
                } else {
                    let rest = name.strip_prefix("conic-");
                    rest.and_then(angle).map(Shape::Conic)
                }
            }
        };
        self.shape = shape.or(self.shape);
        shape.is_some()
    }

    /// `bg-checks from-white to-black`
    pub fn pattern(&self) -> Option<Pattern> {
        let color = |stop: Stop| stop.color.unwrap_or(Color::NONE);
        let is_checked = self.shape == Some(Shape::Checks);
        is_checked.then(|| Pattern::Checks(color(self.from), color(self.to)))
    }

    pub fn build(&self) -> Option<Gradient> {
        let shape = self.shape.filter(|s| *s != Shape::Checks)?;
        // One end alone fades out.
        let end = |stop: Stop, at: f32| Raw {
            color: stop.color.unwrap_or(Color::NONE),
            at: Some(Val::Percent(stop.at.unwrap_or(at))),
        };
        let via = self.via.color.map(|color| Raw {
            color,
            at: self.via.at.map(Val::Percent),
        });
        let stops = std::iter::once(end(self.from, 0.0));
        let stops = stops.chain(via).chain([end(self.to, 100.0)]);
        let stops = finish(stops.collect());
        let space = InterpolationColorSpace::Oklaba;
        Some(match shape {
            Shape::Linear(angle) => LinearGradient::new(angle, stops)
                .in_color_space(space)
                .into(),
            Shape::Radial => {
                let shape = corner(50.0, 50.0);
                let gradient = RadialGradient::new(UiPosition::CENTER, shape, stops);
                gradient.in_color_space(space).into()
            }
            Shape::Checks => return None,
            Shape::Conic(start) => ConicGradient::new(UiPosition::CENTER, angular(&stops))
                .with_start(start)
                .in_color_space(space)
                .into(),
        })
    }
}

#[derive(Debug, Clone, Copy)]
struct Raw {
    color: Color,
    at: Option<Val>,
}

/// Say where each stop is, and what color those have that one can't see: `transparent` is black without any
/// alpha, but red that fades out has to stay red.
fn finish(mut raw: Vec<Raw>) -> Vec<ColorStop> {
    raw.truncate(MOST_STOPS);
    if let Some(first) = raw.first_mut() {
        first.at.get_or_insert(Val::Percent(0.0));
    }
    if let Some(last) = raw.last_mut() {
        last.at.get_or_insert(Val::Percent(100.0));
    }
    let mut i = 0;
    while i < raw.len() {
        let next = (i + 1..raw.len()).find(|n| raw[*n].at.is_some());
        let Some(next) = next else { break };
        if let (Some(Val::Percent(a)), Some(Val::Percent(b))) = (raw[i].at, raw[next].at) {
            for (n, stop) in raw[i + 1..next].iter_mut().enumerate() {
                let part = (n + 1) as f32 / (next - i) as f32;
                stop.at = Some(Val::Percent(a + (b - a) * part));
            }
        }
        i = next;
    }
    let is_seen = |stop: &&Raw| stop.color.alpha() > 0.0;
    let mut stops = Vec::new();
    for (i, stop) in raw.iter().enumerate() {
        let point = stop.at.unwrap_or(Val::Auto);
        if is_seen(&stop) {
            stops.push(ColorStop::new(stop.color, point));
            continue;
        }
        let before = i.checked_sub(1).map(|i| &raw[i]).filter(is_seen);
        let after = raw.get(i + 1).filter(is_seen);
        let clear = |near: &Raw| ColorStop::new(near.color.with_alpha(0.0), point);
        let count = stops.len();
        stops.extend(before.map(clear));
        // It can only be there twice where we know the place.
        if stops.len() == count || point != Val::Auto {
            stops.extend(after.map(clear));
        }
        if stops.len() == count {
            stops.push(ColorStop::new(stop.color, point));
        }
    }
    stops
}

fn angular(stops: &[ColorStop]) -> Vec<AngularColorStop> {
    let stop = |stop: &ColorStop| match stop.point {
        Val::Percent(at) => AngularColorStop::new(stop.color, at / 100.0 * TAU),
        _ => AngularColorStop::auto(stop.color),
    };
    stops.iter().map(stop).collect()
}

/// The ellipse through the farthest corner from a place, in percent. Bevy's own only goes to the edges.
fn corner(x: f32, y: f32) -> RadialGradientShape {
    let far = |at: f32| Val::Percent(at.abs().max((100.0 - at).abs()) * SQRT_2);
    RadialGradientShape::Ellipse(far(x), far(y))
}

/// Parse gradients as in CSS, such as `linear-gradient(to bottom, red, #0000 50%)`. The first is on top.
pub fn parse(value: &str) -> Vec<Gradient> {
    let parts = split_respecting_parens(value).into_iter().take(MOST);
    let mut all: Vec<_> = parts.filter_map(|part| parse_one(part.trim())).collect();
    // Bevy draws the last one on top.
    all.reverse();
    all
}

fn parse_one(value: &str) -> Option<Gradient> {
    let (name, rest) = value.split_once('(')?;
    let mut parts = split_respecting_parens(rest.strip_suffix(')')?).into_iter();
    let mut parts = parts.by_ref().map(str::trim).peekable();
    let head = parts.next_if(|part| !has_color(part)).unwrap_or_default();
    let words: Vec<&str> = head.split_whitespace().collect();
    let after = |word: &str| after(&words, word);
    let space = match after("in").and_then(|w| w.first()) {
        Some(&"oklab") => InterpolationColorSpace::Oklaba,
        Some(&"oklch") => InterpolationColorSpace::Oklcha,
        Some(&"hsl") => InterpolationColorSpace::Hsla,
        Some(&"srgb-linear") => InterpolationColorSpace::LinearRgba,
        _ => InterpolationColorSpace::Srgba,
    };
    let is_conic = name == "conic-gradient";
    let mut raw = Vec::new();
    for part in parts {
        let mut color = None;
        let mut places = Vec::new();
        for token in tokenize_shadow(part) {
            if let Some(c) = any_color(token) {
                color = Some(c);
            } else if let Some(at) = parse_val(token).filter(|v| *v != Val::Auto) {
                places.push(at);
            } else if let Some(angle) = parse_angle(token).filter(|_| is_conic) {
                places.push(Val::Percent(angle / TAU * 100.0));
            }
        }
        let color = color?;
        let at = places.first().copied();
        raw.push(Raw { color, at });
        // With two places, it has this color from one to the other.
        if let Some(at) = places.get(1) {
            raw.push(Raw {
                color,
                at: Some(*at),
            });
        }
    }
    if raw.len() < 2 {
        return None;
    }
    let stops = finish(raw);
    let (x, y) = after("at").map_or((50.0, 50.0), place);
    let position = UiPosition::TOP_LEFT.at(Val::Percent(x), Val::Percent(y));
    match name {
        "linear-gradient" => {
            let gradient = LinearGradient::new(linear_angle(&words)?, stops);
            Some(gradient.in_color_space(space).into())
        }
        "radial-gradient" => {
            let end = words.iter().position(|w| *w == "at" || *w == "in");
            let words = &words[..end.unwrap_or(words.len())];
            let lengths: Vec<Val> = words.iter().filter_map(|w| parse_val(w)).collect();
            let shape = match lengths[..] {
                [radius] => RadialGradientShape::Circle(radius),
                [w, h, ..] => RadialGradientShape::Ellipse(w, h),
                _ if words.contains(&"closest-side") => RadialGradientShape::ClosestSide,
                // Its corners depend on the size, which isn't known here.
                _ if words.contains(&"circle") => RadialGradientShape::FarthestSide,
                _ => corner(x, y),
            };
            let gradient = RadialGradient::new(position, shape, stops);
            Some(gradient.in_color_space(space).into())
        }
        "conic-gradient" => {
            let from = after("from").and_then(|w| parse_angle(w.first()?));
            let gradient = ConicGradient::new(position, angular(&stops));
            let gradient = gradient.with_start(from.unwrap_or(0.0));
            Some(gradient.in_color_space(space).into())
        }
        _ => None,
    }
}

/// Whether something isn't what is in front of the first color, which says what it all looks like
fn has_color(part: &str) -> bool {
    let tokens = tokenize_shadow(part);
    tokens.iter().any(|t| any_color(t).is_some())
}

fn after<'a>(words: &'a [&'a str], word: &str) -> Option<&'a [&'a str]> {
    let at = words.iter().position(|w| *w == word)?;
    Some(&words[at + 1..])
}

/// `to right` or `45deg`. Without either, it goes down.
fn linear_angle(words: &[&str]) -> Option<f32> {
    match after(words, "to") {
        Some(sides) => towards(sides),
        None => Some((words.iter().find_map(|w| parse_angle(w))).unwrap_or(TAU / 2.0)),
    }
}

/// The first `repeating-linear-gradient` of those in a `background-gradient`. As it is drawn in whole
/// pixels, the places in it can only be in `px`.
pub fn parse_pattern(value: &str) -> Option<Pattern> {
    let mut parts = split_respecting_parens(value).into_iter().take(MOST);
    parts.find_map(|part| parse_lines(part.trim()))
}

fn parse_lines(value: &str) -> Option<Pattern> {
    let inside = value.strip_prefix("repeating-linear-gradient(")?;
    let inside = inside.strip_suffix(')')?;
    let mut parts = split_respecting_parens(inside).into_iter().peekable();
    let head = parts.next_if(|part| !has_color(part)).unwrap_or_default();
    let words: Vec<&str> = head.split_whitespace().collect();
    let mut raw: Vec<(Color, Option<f32>)> = Vec::new();
    for part in parts {
        let mut color = None;
        let mut places = Vec::new();
        for token in tokenize_shadow(part.trim()) {
            match (any_color(token), parse_val(token)) {
                (Some(c), _) => color = Some(c),
                (_, Some(Val::Px(at))) => places.push(at.clamp(0.0, 1000.0)),
                _ => return None,
            }
        }
        raw.push((color?, places.first().copied()));
        // With two places, it has this color from one to the other.
        raw.extend(places.get(1).map(|at| (raw[raw.len() - 1].0, Some(*at))));
    }
    if raw.len() < 2 || raw.len() > MOST_LINES {
        return None;
    }
    raw[0].1.get_or_insert(0.0);
    // How far it is until it repeats has to be known.
    raw.last()?.1?;
    let mut stops: Vec<(Color, f32)> = Vec::new();
    for (i, (color, at)) in raw.iter().enumerate() {
        let before = stops.last().map_or(0.0, |s| s.1);
        let at = at.unwrap_or_else(|| {
            // Evenly between those that say where they are
            let next = raw[i..].iter().enumerate();
            let next = next.filter_map(|(n, (_, at))| Some((n, (*at)?))).next();
            let (n, next) = next.unwrap_or((0, before));
            before + (next - before) / (n + 1) as f32
        });
        stops.push((*color, at.max(before)));
    }
    let angle = linear_angle(&words)?;
    let period = stops[stops.len() - 1].1 - stops[0].1;
    (period > 0.0).then_some(Pattern::Lines { angle, stops })
}

/// The angle of `to top right`
fn towards(sides: &[&str]) -> Option<f32> {
    let short = |w: &&str| matches!(*w, "top" | "bottom" | "left" | "right");
    let mut sides: Vec<&str> = sides.iter().copied().take_while(short).collect();
    sides.sort_by_key(|s| matches!(*s, "left" | "right"));
    side(&sides.iter().map(|s| &s[..1]).collect::<String>())
}

/// `at 20% 30%` or `at top left`, in percent
fn place(words: &[&str]) -> (f32, f32) {
    let (mut x, mut y) = (50.0, 50.0);
    let mut has_x = false;
    for word in words.iter().take(2) {
        match *word {
            "left" => x = 0.0,
            "right" => x = 100.0,
            "top" => y = 0.0,
            "bottom" => y = 100.0,
            "center" => has_x = true,
            _ => {
                let at = match parse_val(word) {
                    Some(Val::Percent(at)) => at,
                    Some(Val::Px(0.0)) => 0.0,
                    _ => break,
                };
                *(if has_x { &mut y } else { &mut x }) = at;
                has_x = true;
            }
        }
        has_x |= matches!(*word, "left" | "right");
    }
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linear(value: &str) -> LinearGradient {
        match &parse(value)[..] {
            [Gradient::Linear(linear)] => linear.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn as_in_css() {
        let g = linear("linear-gradient(red, rgb(0, 0, 255) 40%, blue 50% 60%, lime)");
        assert_eq!(g.angle, LinearGradient::TO_BOTTOM);
        let places: Vec<_> = g.stops.iter().map(|s| s.point).collect();
        assert_eq!(places, [0.0, 40.0, 50.0, 60.0, 100.0].map(Val::Percent));
        let angle = |css: &str| linear(&format!("linear-gradient({css}, red, blue)")).angle;
        assert_eq!(angle("to right"), LinearGradient::TO_RIGHT);
        assert_eq!(angle("to left top"), LinearGradient::TO_TOP_LEFT);
        assert_eq!(angle("45deg"), 45_f32.to_radians());
        let g = linear("linear-gradient(red, blue, lime, white)");
        let Val::Percent(at) = g.stops[1].point else {
            panic!("{g:?}")
        };
        assert!((at - 100.0 / 3.0).abs() < 0.01);
    }

    #[test]
    fn what_fades_keeps_its_color() {
        let g = linear("linear-gradient(red, transparent, blue)");
        let stops: Vec<_> = g.stops.iter().map(|s| s.color.to_srgba()).collect();
        assert_eq!(stops.len(), 4);
        assert_eq!((stops[1].red, stops[1].alpha), (1.0, 0.0));
        assert_eq!((stops[2].blue, stops[2].alpha), (1.0, 0.0));
        assert_eq!(g.stops[1].point, g.stops[2].point);
    }

    #[test]
    fn others() {
        let all = parse(
            "radial-gradient(circle at top left, red, blue), conic-gradient(from 90deg, red, blue 180deg, red)",
        );
        let [Gradient::Conic(conic), Gradient::Radial(radial)] = &all[..] else {
            panic!("{all:?}")
        };
        assert_eq!(conic.start, TAU / 4.0);
        assert_eq!(conic.stops[1].angle, Some(TAU / 2.0));
        assert_eq!(radial.shape, RadialGradientShape::FarthestSide);
        let top_left = UiPosition::TOP_LEFT.at(Val::Percent(0.0), Val::Percent(0.0));
        assert_eq!(radial.position, top_left);
    }

    #[test]
    fn those_that_repeat() {
        let places = |css: &str| -> Vec<f32> {
            let Some(Pattern::Lines { stops, .. }) = parse_pattern(css) else {
                return Vec::new();
            };
            stops.iter().map(|s| s.1).collect()
        };
        let lines = "repeating-linear-gradient(to right, edge-light 0 1px, #0000 1px 3px)";
        let Some(Pattern::Lines { angle, stops }) = parse_pattern(lines) else {
            panic!("{lines}")
        };
        assert_eq!(angle, LinearGradient::TO_RIGHT);
        assert_eq!(Some(stops[0].0), any_color("edge-light"));
        assert_eq!(places(lines), [0.0, 1.0, 1.0, 3.0]);
        let mixed =
            "linear-gradient(red, blue), repeating-linear-gradient(red, blue, lime, red 6px)";
        assert_eq!(places(mixed), [0.0, 2.0, 4.0, 6.0]);
        assert_eq!(parse(mixed).len(), 1, "that is only the other one");
        for nothing in [
            "",
            "linear-gradient(red, blue)",
            "repeating-linear-gradient(red, blue)",
            "repeating-linear-gradient(red, blue 50%)",
            "repeating-linear-gradient(red 2px, blue 2px)",
            "repeating-linear-gradient(red 2px)",
            "repeating-linear-gradient(red, what 2px)",
        ] {
            assert_eq!(parse_pattern(nothing), None, "{nothing}");
        }
    }

    #[test]
    fn checks_are_no_gradient() {
        let mut classes = Classes::default();
        assert!(classes.shape("checks"));
        classes.from.color = Some(Color::WHITE);
        assert_eq!(classes.build(), None);
        let checks = Pattern::Checks(Color::WHITE, Color::NONE);
        assert_eq!(classes.pattern(), Some(checks));
        classes.shape("none");
        assert_eq!(classes.pattern(), None);
    }

    #[test]
    fn nonsense() {
        for value in [
            "",
            "none",
            "red",
            "linear-gradient(",
            "linear-gradient()",
            "linear-gradient(red)",
            "linear-gradient(to ü, red, blue)",
            "linear-gradient(red, what, blue)",
            "linear-gradient(NaNdeg)",
            ")(",
        ] {
            assert!(parse(value).is_empty(), "{value}");
        }
        let many = "linear-gradient(red, blue),".repeat(100);
        assert_eq!(parse(&many).len(), MOST);
    }
}
