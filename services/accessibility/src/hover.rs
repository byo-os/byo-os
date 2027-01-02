//! Large text next to the pointer: what is below it, which color that has, and what someone types.

use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::val;
use byo_kit::props::{get, has};
use byo_kit::{tr, trc};

use crate::draw::{Mark, Overlay};
use crate::hub::{Ask, Hub, Place};
use crate::outline;
use crate::say::states;

/// The pointer has to stay there for so long.
const STAYS: Duration = Duration::from_millis(250);
const COLORS: Duration = Duration::from_millis(100);
const TYPED: Duration = Duration::from_millis(60);
/// How long it shows what was typed
const SHOWN: Duration = Duration::from_secs(5);
const MOST: usize = 300;

#[derive(Default)]
pub struct Hover {
    at: (f64, f64),
    looks_at: Option<Instant>,
    color_at: Option<Instant>,
    text: String,
    color: Option<String>,
    typed: String,
    asks_at: Option<Instant>,
    hides_at: Option<Instant>,
}

impl Hover {
    /// What it needs to know is only asked for while it is on.
    pub fn needs_pointer(hub: &Hub) -> bool {
        hub.is("hover-text") || hub.is("hover-color")
    }

    pub fn moved(&mut self, hub: &Hub, x: f64, y: f64) {
        if self.at == (x, y) {
            return;
        }
        self.at = (x, y);
        self.text.clear();
        let now = Instant::now();
        self.looks_at = hub.is("hover-text").then(|| now + STAYS);
        if hub.is("hover-color") {
            self.color_at.get_or_insert(now + COLORS);
        }
    }

    pub fn typed(&mut self, hub: &Hub) {
        if hub.is("hover-typing") {
            self.asks_at = Some(Instant::now() + TYPED);
        }
    }

    pub fn next(&self) -> Option<Instant> {
        let all = [self.looks_at, self.color_at, self.asks_at, self.hides_at];
        all.into_iter().flatten().min()
    }

    pub fn wait(&mut self, hub: &mut Hub, now: Instant) {
        let is_over = |at: &mut Option<Instant>| at.take_if(|at| *at <= now).is_some();
        if is_over(&mut self.looks_at) {
            let at = [
                val("x", self.at.0.to_string()),
                val("y", self.at.1.to_string()),
            ];
            hub.ask("places", crate::hub::POINTER, &at, Ask::Hovered);
        }
        if is_over(&mut self.color_at) && !hub.is_asking(&Ask::Color) {
            hub.ask("pixels", "capture:capture", &[val("size", "1")], Ask::Color);
        }
        if is_over(&mut self.asks_at)
            && let Some(focus) = hub.focus.clone()
        {
            let props = [val("seat", "compositor:seat"), val("around", "60")];
            hub.ask("text-context", &focus, &props, Ask::HoverTyped);
        }
        if is_over(&mut self.hides_at) {
            self.typed.clear();
        }
    }

    pub fn places_came(&mut self, hub: &Hub, places: &[(String, Place)]) {
        if !hub.is("hover-text") {
            return;
        }
        let ours = format!("{}:", crate::say::own());
        let mut ids = places.iter().filter(|(id, _)| !id.starts_with(&ours));
        let found = ids.find_map(|(id, _)| outline::around(&hub.tree, id));
        self.text = match found {
            Some(Ok(e)) => {
                let mut parts = vec![byo_kit::page::cut(&e.text(), MOST)];
                parts.extend(states(&e).into_iter().map(str::to_owned));
                parts.retain(|p| !p.is_empty());
                parts.join(", ")
            }
            _ => String::new(),
        };
    }

    pub fn color_came(&mut self, hub: &Hub, props: &[Prop]) {
        let color = get(props, "pixels").filter(|_| hub.is("hover-color"));
        let color = color.and_then(|hex| Some((hex.get(..6)?, rgb(hex)?)));
        self.color = color.map(|(hex, rgb)| format!("{}  #{hex}", color_name(rgb)));
    }

    pub fn context_came(&mut self, props: &[Prop]) {
        if has(props, "error") {
            return;
        }
        let of = |name| get(props, name).unwrap_or_default();
        let before = of("before").lines().last().unwrap_or_default();
        let after = of("after").lines().next().unwrap_or_default();
        self.typed = format!("{before}{}│{after}", of("selected"));
        self.hides_at = Some(Instant::now() + SHOWN);
    }

    pub fn draw(&self, hub: &Hub, overlay: &mut Overlay) {
        let size = hub.number("hover-size").clamp(14.0, 128.0);
        let screen = hub.screens.iter().find(|s| {
            let s = s.whole();
            (s.x..s.x + s.width).contains(&self.at.0) && (s.y..s.y + s.height).contains(&self.at.1)
        });
        let Some(screen) = screen.or(hub.screens.main()).map(|s| s.whole()) else {
            return;
        };
        let class = "rounded-xl bg-surface border border-line shadow-lg px-4 py-2";
        let mut text = self.text.clone();
        if hub.is("hover-color")
            && let Some(color) = &self.color
        {
            text = if text.is_empty() {
                color.clone()
            } else {
                format!("{text}\n{color}")
            };
        }
        let mut marks = Vec::new();
        if !text.is_empty() && Self::needs_pointer(hub) {
            let count = text.chars().count() as f64;
            let width = (count * size * 0.6 + 40.0).clamp(80.0, screen.width * 0.6);
            let lines =
                (count * size * 0.6 / (width - 32.0)).ceil() + text.matches('\n').count() as f64;
            let height = lines * size * 1.3 + 20.0;
            let x = (self.at.0 + 24.0)
                .min(screen.x + screen.width - width - 8.0)
                .max(screen.x);
            // Above it if there is no space below
            let below = self.at.1 + 28.0;
            let y = match below + height > screen.y + screen.height {
                true => (self.at.1 - 20.0 - height).max(screen.y),
                false => below,
            };
            marks.push(Mark {
                place: [x, y, width, height],
                class: class.to_owned(),
                text,
                text_class: size_class(size),
            });
        }
        overlay.set("hover", marks);
        let typed = (!self.typed.is_empty() && hub.is("hover-typing")).then(|| {
            let height = size * 1.3 + 20.0;
            Mark {
                place: [
                    screen.x + 40.0,
                    screen.y + 48.0,
                    screen.width - 80.0,
                    height,
                ],
                class: format!("{class} flex-row justify-center"),
                text: self.typed.clone(),
                text_class: size_class(size),
            }
        });
        overlay.set("typing", typed.into_iter().collect());
    }
}

/// The next of a few sizes
fn size_class(size: f64) -> &'static str {
    match size {
        s if s < 20.0 => "text-fg text-base",
        s if s < 28.0 => "text-fg text-2xl",
        s if s < 34.0 => "text-fg text-3xl",
        s if s < 42.0 => "text-fg text-4xl",
        s if s < 54.0 => "text-fg text-5xl",
        s if s < 68.0 => "text-fg text-6xl",
        _ => "text-fg text-7xl",
    }
}

fn rgb(hex: &str) -> Option<[f64; 3]> {
    let of = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
    Some([of(0)?, of(2)?, of(4)?].map(|c| f64::from(c) / 255.0))
}

/// What people call a color
pub fn color_name([r, g, b]: [f64; 3]) -> String {
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let light = (most + least) / 2.0;
    let range = most - least;
    let strength = match range {
        r if r < 1e-6 => 0.0,
        r => r / (1.0 - (2.0 * light - 1.0).abs()).max(1e-6),
    };
    if light > 0.96 {
        return trc!("color", "white").to_owned();
    }
    if light < 0.05 {
        return trc!("color", "black").to_owned();
    }
    let hue = match range {
        r if r < 1e-6 => 0.0,
        d if most == r => ((g - b) / d).rem_euclid(6.0),
        d if most == g => (b - r) / d + 2.0,
        d => (r - g) / d + 4.0,
    } * 60.0;
    let name = match hue {
        _ if strength < 0.1 || range < 0.05 => trc!("color", "gray"),
        h if (10.0..45.0).contains(&h) && light < 0.4 => trc!("color", "brown"),
        h if !(15.0..345.0).contains(&h) && light > 0.7 => trc!("color", "pink"),
        h if !(12.0..345.0).contains(&h) => trc!("color", "red"),
        h if h < 45.0 => trc!("color", "orange"),
        h if h < 68.0 => trc!("color", "yellow"),
        h if h < 165.0 => trc!("color", "green"),
        h if h < 195.0 => trc!("color", "turquoise"),
        h if h < 255.0 => trc!("color", "blue"),
        h if h < 290.0 => trc!("color", "purple"),
        _ => trc!("color", "pink"),
    };
    match light {
        l if l < 0.3 => tr!("dark {color}", color = name).to_string(),
        l if l > 0.75 => tr!("light {color}", color = name).to_string(),
        _ => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_have_names() {
        let name = |hex: &str| color_name(rgb(hex).unwrap());
        assert_eq!(name("ffffff"), "white");
        assert_eq!(name("808080"), "gray");
        assert_eq!(name("ff0000"), "red");
        assert_eq!(name("8b4513"), "brown");
        assert_eq!(name("1d4ed8"), "blue");
        assert_eq!(name("ffc0cb"), "light pink");
        assert_eq!(name("004000"), "dark green");
    }
}
