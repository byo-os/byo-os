//! What apps put on a map: pins, lines, areas and views of their own.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::tr;
use byo_map::drawings::{self, Drawing};
use byo_map::geo::Place;

use crate::colors::{self, Palette};

/// How large the round part of a pin is, and one that is selected
const PIN: f64 = 28.0;
const LARGE: f64 = 36.0;
/// From there to the place
const TIP: f64 = 6.0;
/// How much there is around a pin that also counts, for fingers
const AROUND: f64 = 6.0;
/// The space that a label or views of an app can take around their place
const SPACE: f64 = 640.0;
const LABEL: f64 = 160.0;
/// How far from the window something may be before it is hidden
const FAR: f64 = 400.0;
/// More points than this in one line make everything slow.
const POINTS: usize = 20_000;

type At = (f64, f64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Pin,
    Line,
    Area,
    Item,
}

impl Kind {
    pub fn by_name(name: &str) -> Option<Self> {
        Some(match name {
            "map-pin" => Self::Pin,
            "map-line" => Self::Line,
            "map-area" => Self::Area,
            "map-item" => Self::Item,
            _ => return None,
        })
    }
}

pub struct Mark {
    pub number: u64,
    pub kind: Kind,
    /// The `map-view` that it is in
    pub map: String,
    pub props: Vec<Prop>,
    /// Where the app has said that it is. It only counts if that changes.
    given: Option<Place>,
    /// Where it is, as people can move it
    pub place: Option<Place>,
    /// What the app has said about this last, and how it is
    given_selected: bool,
    pub is_selected: bool,
    pub has_focus: bool,
    /// Where it was put last
    pub sent: Vec<Prop>,
}

/// `latitude` and `longitude`
pub fn place(props: &[Prop]) -> Option<Place> {
    Place::new(number(props, "latitude")?, number(props, "longitude")?)
}

/// `"38.71,-9.14 38.72,-9.15"`, also with other spaces or lines. What isn't a place is left out.
pub fn points(text: &str) -> Vec<Place> {
    let place = |pair: &str| {
        let (lat, lon) = pair.split_once(',')?;
        let number = |text: &str| text.parse::<f64>().ok();
        Place::new(number(lat)?, number(lon)?)
    };
    let all = text.split_whitespace().filter_map(place);
    all.take(POINTS).collect()
}

/// The props of an event about a place
pub fn said(place: Place) -> Vec<Prop> {
    vec![
        val("latitude", format!("{:.6}", place.lat)),
        val("longitude", format!("{:.6}", place.lon)),
    ]
}

impl Mark {
    pub fn new(number: u64, kind: Kind) -> Self {
        Self {
            number,
            kind,
            map: String::new(),
            props: Vec::new(),
            given: None,
            place: None,
            given_selected: false,
            is_selected: false,
            has_focus: false,
            sent: Vec::new(),
        }
    }

    /// What its app says about it now
    pub fn learn(&mut self, props: &[Prop]) {
        let given = place(props);
        if given != self.given {
            self.given = given;
            self.place = given;
        }
        let is_selected = has(props, "selected");
        if is_selected != self.given_selected {
            self.given_selected = is_selected;
            self.is_selected = is_selected;
        }
        get(props, "in")
            .unwrap_or_default()
            .clone_into(&mut self.map);
        self.props = props.to_vec();
    }

    pub fn id(&self, part: &str) -> String {
        format!("k{}-{part}", self.number)
    }

    pub fn is_disabled(&self) -> bool {
        has(&self.props, "disabled")
    }

    pub fn can_drag(&self) -> bool {
        self.kind == Kind::Pin && has(&self.props, "draggable") && !self.is_disabled()
    }

    /// All places that belong to it
    pub fn places(&self) -> Vec<Place> {
        match self.kind {
            Kind::Pin | Kind::Item => self.place.into_iter().collect(),
            Kind::Line | Kind::Area => {
                let points = points(get(&self.props, "points").unwrap_or_default());
                match (self.place, self.radius()) {
                    (Some(middle), Some(radius)) if points.is_empty() => {
                        let corners = drawings::circle(middle, radius);
                        corners.into_iter().map(|p| p.place()).collect()
                    }
                    _ => points,
                }
            }
        }
    }

    fn radius(&self) -> Option<f64> {
        number(&self.props, "radius").filter(|r| *r > 0.0 && r.is_finite())
    }

    /// A line or an area, as the map draws it
    pub fn drawing(&self, palette: &Palette) -> Option<Drawing> {
        let of = |name, usual: f64, most: f64| {
            let given = number(&self.props, name).filter(|n| n.is_finite());
            given.map_or(usual, |n| n.clamp(0.0, most))
        };
        let (fill, width) = match self.kind {
            Kind::Line => (None, of("width", 4.0, 64.0)),
            Kind::Area => (Some(of("opacity", 0.2, 1.0) as f32), of("width", 2.0, 64.0)),
            Kind::Pin | Kind::Item => return None,
        };
        let points = get(&self.props, "points").unwrap_or_default();
        let mut points = drawings::line(&self::points(points));
        if let (true, Some(middle), Some(radius)) = (points.is_empty(), self.place, self.radius()) {
            points = drawings::circle(middle, radius);
        }
        let least = if fill.is_some() { 3 } else { 2 };
        (points.len() >= least).then(|| Drawing {
            points,
            fill,
            color: palette.of(&self.props),
            width,
            is_dashed: has(&self.props, "dashed"),
        })
    }

    /// Whether something at `at` in the window is on this pin, which points to `tip`
    pub fn hits(&self, tip: At, at: At) -> bool {
        let side = self.side();
        let across = side / 2.0 + AROUND;
        (at.0 - tip.0).abs() <= across
            && (tip.1 - side - TIP - AROUND..=tip.1 + AROUND).contains(&at.1)
    }

    fn side(&self) -> f64 {
        if self.is_selected { LARGE } else { PIN }
    }

    /// Where it is now, or that it can't be seen
    pub fn position(&self, at: Option<At>, size: At) -> Vec<Prop> {
        let is_near =
            |at: &At| (-FAR..size.0 + FAR).contains(&at.0) && (-FAR..size.1 + FAR).contains(&at.1);
        match at.filter(is_near) {
            Some((x, y)) => vec![
                val("left", format!("{x:.1}")),
                val("top", format!("{y:.1}")),
                Prop::remove("hidden"),
            ],
            None => vec![flag("hidden")],
        }
    }

    /// The views for it. `position` is as above.
    pub fn draw(&self, position: Vec<Prop>, palette: &Palette, page: &mut Page) {
        let position = position
            .into_iter()
            .filter(|p| !matches!(p, Prop::Remove { .. }));
        match self.kind {
            Kind::Pin => self.draw_pin(position.collect(), palette, page),
            Kind::Item => self.draw_item(position.collect(), page),
            Kind::Line | Kind::Area => {}
        }
    }

    fn draw_pin(&self, position: Vec<Prop>, palette: &Palette, page: &mut Page) {
        let label = get(&self.props, "label").unwrap_or_default();
        let color = palette.of(&self.props);
        let side = self.side();
        let mut props = vec![val("class", "absolute w-0 h-0")];
        props.extend(position);
        page.put_with("view", &self.id("root"), &props, |page| {
            let class = format!(
                "absolute flex-col items-center {}",
                // Its tip stays where it is while it grows.
                if self.is_disabled() { "pointer-events-none" } else { "" }
            );
            let name = if label.is_empty() { tr!("Pin") } else { label };
            let mut props = vec![
                val("class", class),
                val("left", format!("{}", -side / 2.0)),
                val("top", format!("{}", -side - TIP)),
                val("width", side.to_string()),
                val("height", (side + TIP).to_string()),
                val("aria-label", name),
            ];
            if !self.is_disabled() {
                props.extend([
                    val("role", "button"),
                    val("aria-pressed", self.is_selected.to_string()),
                    val("events", "click,keydown,focus,blur"),
                    val("focusable", "controls"),
                    val("cursor", if self.can_drag() { "grab" } else { "pointer" }),
                ]);
            }
            if self.can_drag() {
                props.push(val("touch-action", "none"));
            }
            page.put_with("view", &self.id("pin"), &props, |page| {
                let class = format!(
                    "w-full shrink-0 flex-row items-center justify-center rounded-full border-2 border-white shadow-md {} {} {}",
                    colors::class("bg", color),
                    colors::on(color),
                    if self.has_focus { "skin-focus-ring" } else { "" },
                );
                let props = [val("class", class), val("height", side.to_string())];
                page.put_with("view", &self.id("head"), &props, |page| {
                    let id = self.id("icon");
                    match get(&self.props, "icon") {
                        Some(icon) => page.any_icon(&id, icon, side * 0.55, colors::on(color)),
                        None => page.view(&id, "w-2 h-2 shrink-0 rounded-full bg-white", |_| ()),
                    }
                });
                let class = format!("w-1 shrink-0 rounded-b-full {}", colors::class("bg", color));
                let props = [val("class", class), val("height", TIP.to_string())];
                page.put("view", &self.id("tip"), &props);
            });
            if label.is_empty() {
                return;
            }
            let props = [
                val(
                    "class",
                    "absolute flex-row justify-center pointer-events-none",
                ),
                val("left", (-LABEL / 2.0).to_string()),
                val("top", "2"),
                val("width", LABEL.to_string()),
            ];
            page.put_with("view", &self.id("below"), &props, |page| {
                let class = "min-w-0 px-1.5 py-0.5 flex-row rounded-md bg-raised/80";
                page.view(&self.id("label"), class, |page| {
                    let class = "text-xs font-semibold text-fg truncate";
                    page.text(&self.id("name"), label, class);
                });
            });
        });
    }

    /// Nobody knows how large the views of an app are, so they are at the edge, or in the middle, of a larger one that
    /// nobody sees.
    fn draw_item(&self, position: Vec<Prop>, page: &mut Page) {
        let anchor = get(&self.props, "anchor").unwrap_or("center");
        let has = |side: &str| anchor.split(['-', ' ']).any(|a| a == side);
        // What is at the place is the end of the larger one, its start, or its middle.
        let (left, across) = match (has("left"), has("right")) {
            (true, _) => (0.0, "justify-start"),
            (_, true) => (-SPACE, "justify-end"),
            _ => (-SPACE / 2.0, "justify-center"),
        };
        let (top, down) = match (has("top"), has("bottom")) {
            (true, _) => (0.0, "items-start"),
            (_, true) => (-SPACE, "items-end"),
            _ => (-SPACE / 2.0, "items-center"),
        };
        let mut props = vec![val("class", "absolute w-0 h-0")];
        props.extend(position);
        page.put_with("view", &self.id("root"), &props, |page| {
            let class = format!("absolute flex-row pointer-events-none {across} {down}");
            let props = [
                val("class", class),
                val("left", left.to_string()),
                val("top", top.to_string()),
                val("width", SPACE.to_string()),
                val("height", SPACE.to_string()),
            ];
            page.put_with("view", &self.id("space"), &props, |page| {
                let class = "shrink-0 flex-col dir-auto pointer-events-auto";
                // The map isn't dragged with it.
                let props = [val("class", class), val("events", "pointerdown")];
                page.put_with("view", &self.id("item"), &props, |page| {
                    page.slot("_", |_| ());
                });
            });
        });
    }
}
