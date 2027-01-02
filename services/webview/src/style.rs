//! The style sheet that makes buttons, fields and so on in pages look like ours.
//!
//! It is of the *user*: it counts more than what the engine has by itself, and less than anything that a page says.
//! Pages often style only a part of something, and that has to go on working:
//!
//! - `appearance` stays as it is, so the engine takes its own frame away as soon as a page has a background or a border.
//! - The lines inside of a frame are backgrounds, placed from the inside of the border. A border that is thinner than ours
//!   covers them, and `background` takes them away.
//! - Text never gets a color that is only readable on a background of ours that a page may replace.
//! - Checkboxes and radio buttons keep the shape that the engine draws, see `WEBVIEW.md`.
//!
//! Nearly all selectors have the same weight, so what comes later counts. The first rules take back everything that another
//! sheet of ours has said, as open pages can still have the one from when they were loaded.

use std::collections::HashMap;
use std::fmt::Write;

use byo::Prop;

/// What is said about the looks, by name
type Props = HashMap<String, String>;

/// All that the desktop says about how things look
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Theme {
    light: Props,
    dark: Props,
    /// The classes of each skin
    skins: Props,
    has_bars: bool,
    has_left_bars: bool,
    /// Pages stop at their ends.
    stops: bool,
    is_calm: bool,
}

/// Keep what an object says. `is_new` is for `+`, which has all that there is.
fn keep(all: &mut Props, props: &[Prop], is_new: bool) {
    if is_new {
        all.clear();
    }
    for prop in props {
        match prop {
            Prop::Value { key, value } => all.insert(key.to_string(), value.to_string()),
            Prop::Boolean { key } => all.insert(key.to_string(), String::new()),
            Prop::Remove { key } | Prop::Refer { key, .. } => all.remove(&**key),
        };
    }
}

impl Theme {
    /// From a `theme`, `skin` or `appearance`
    pub fn learn(&mut self, kind: &str, id: &str, props: &[Prop], is_new: bool) {
        match kind {
            // Changes don't say which one it is, but the name does.
            "theme" if id.ends_with("light") => keep(&mut self.light, props, is_new),
            "theme" => keep(&mut self.dark, props, is_new),
            "skin" => {
                let mut one = Props::new();
                keep(&mut one, props, true);
                let name = one.remove("name").or_else(|| Some(name_of(id)?.to_owned()));
                if let (Some(name), Some(class)) = (name, one.remove("class")) {
                    self.skins.insert(name, class);
                }
            }
            "appearance" => {
                let is = |name: &str, wanted: &str| match props.iter().find(|p| p.key() == name) {
                    Some(Prop::Value { value, .. }) => Some(&**value == wanted),
                    None if !is_new => None,
                    _ => Some(false),
                };
                self.has_bars = is("scroll-bars", "always").unwrap_or(self.has_bars);
                self.has_left_bars = is("scroll-bar-side", "left").unwrap_or(self.has_left_bars);
                // The engine can only bounce, or stop. A light isn't something that moves.
                let stops = is("overscroll", "off")
                    .zip(is("overscroll", "glow"))
                    .map(|(off, glow)| off || glow);
                self.stops = stops.unwrap_or(self.stops);
                let is_calm = match props.iter().find(|p| p.key() == "reduced-motion") {
                    Some(Prop::Boolean { .. } | Prop::Value { .. }) => Some(true),
                    None if !is_new => None,
                    _ => Some(false),
                };
                self.is_calm = is_calm.unwrap_or(self.is_calm);
            }
            _ => {}
        }
    }

    pub fn forget(&mut self, kind: &str, id: &str) {
        if kind == "skin"
            && let Some(name) = name_of(id)
        {
            self.skins.remove(name);
        }
    }

    /// Scroll bars are always there, not only while something moves.
    pub fn has_bars(&self) -> bool {
        self.has_bars
    }

    /// Those that go up and down are at the left.
    pub fn has_left_bars(&self) -> bool {
        self.has_left_bars
    }

    /// Nothing goes further than its ends, and springs back.
    pub fn has_hard_ends(&self) -> bool {
        self.stops || self.is_calm
    }

    /// Someone wants as little motion as possible.
    pub fn is_calm(&self) -> bool {
        self.is_calm
    }

    /// A color of the palette as `0xrrggbbaa`
    pub fn color(&self, name: &str, is_dark: bool) -> Option<u32> {
        let palette = if is_dark { &self.dark } else { &self.light };
        hex(palette.get(name)?)
    }

    fn ink(&self, name: &str) -> Option<Ink> {
        let (light, dark) = (self.color(name, false), self.color(name, true));
        Some(Ink {
            light: light.or(dark)?,
            dark: dark.or(light)?,
        })
    }

    pub fn prop(&self, name: &str) -> Option<&str> {
        let value = self.light.get(name).or_else(|| self.dark.get(name));
        value.map(String::as_str)
    }

    /// It has skins with hard edges, instead of our own look.
    fn has_edges(&self) -> bool {
        self.prop("effects") == Some("flat") && self.skins.contains_key("button")
    }

    /// A color as a class has it, such as `edge-dark`, `[#aabbcc]` or `white/30`
    fn class_color(&self, text: &str) -> Option<Ink> {
        let (name, much) = match text.rsplit_once('/') {
            Some((name, percent)) => (name, percent.parse::<f64>().ok()? / 100.0),
            None => (text, 1.0),
        };
        let name = name.trim_start_matches('[').trim_end_matches(']');
        let same = |color| Ink {
            light: color,
            dark: color,
        };
        let ink = match name {
            "white" => same(0xffff_ffff),
            "black" => same(0x0000_00ff),
            "transparent" => same(0),
            name if name.starts_with('#') => same(hex(name)?),
            name => self.ink(name)?,
        };
        Some(ink.faded(much))
    }

    /// Lines around something, as in `edges`
    fn edges(&self, text: &str) -> Vec<(Ink, Ink)> {
        let line = |line: &str| {
            let mut inks = line
                .split_whitespace()
                .filter(|word| *word != "dotted")
                .map(|word| self.class_color(word));
            let first = inks.next()??;
            Some((first, inks.next().flatten().unwrap_or(first)))
        };
        text.split(',').filter_map(line).collect()
    }

    /// What several skins say together. The later ones count more.
    fn skin(&self, names: &[&str]) -> Skin {
        let mut skin = Skin::default();
        let (mut direction, mut stops) = (None, Vec::<Ink>::new());
        let classes = names.iter().filter_map(|name| self.skins.get(*name));
        for class in classes.flat_map(|classes| classes.split_whitespace()) {
            let is_variant = class
                .split('[')
                .next()
                .is_some_and(|start| start.contains(':'));
            if is_variant {
                continue;
            }
            if class == "border" || class == "border-2" {
                skin.has_border = true;
            } else if class == "edge-dotted" {
                skin.is_dotted = true;
            } else if let Some(edge) = class.strip_prefix("edge-") {
                let named = named_edges(edge).map(str::to_owned);
                let own = || edge.trim_matches(['[', ']']).replace('_', " ");
                skin.edges = self.edges(&named.unwrap_or_else(own));
            } else if let Some(color) = class.strip_prefix("border-") {
                skin.border = self.class_color(color).or(skin.border);
            } else if let Some(color) = class.strip_prefix("ring-") {
                skin.ring = self.class_color(color).or(skin.ring);
            } else if let Some(color) = class.strip_prefix("text-") {
                skin.text = self.class_color(color).or(skin.text);
            } else if let Some(to) = class.strip_prefix("bg-linear-to-") {
                direction = side(to);
            } else if let Some(stripes) = class
                .strip_prefix("bg-[repeating-linear-gradient(")
                .and_then(|rest| rest.strip_suffix(")]"))
            {
                skin.picture = self.stripes(stripes);
            } else if class == "bg-checks" {
                direction = Some("checks");
            } else if class == "bg-none" {
                (direction, skin.picture) = (None, None);
            } else if let Some(color) = class.strip_prefix("bg-") {
                skin.fill = self.class_color(color).or(skin.fill);
            } else if let Some(color) = ["from-", "via-", "to-"]
                .iter()
                .find_map(|start| class.strip_prefix(start))
            {
                stops.extend(self.class_color(color));
            }
        }
        match (direction, stops.as_slice()) {
            // Squares of a pixel look like the color between the two.
            (Some("checks"), [from, .., to]) => skin.fill = Some(from.mixed(*to)),
            (Some(direction), [_, _, ..]) => {
                let stops: Vec<String> = stops.iter().map(Ink::to_string).collect();
                skin.picture = Some(format!(
                    "linear-gradient(to {direction},{})",
                    stops.join(",")
                ));
            }
            _ => {}
        }
        skin
    }

    /// `to_right,accent_0px_8px,#0000_8px_10px`
    fn stripes(&self, text: &str) -> Option<String> {
        let mut parts = text.split(',');
        let direction = parts.next()?.strip_prefix("to_")?;
        if !matches!(direction, "right" | "left" | "top" | "bottom") {
            return None;
        }
        let stops = parts.map(|stop| {
            let mut words = stop.split('_');
            let color = self.class_color(words.next()?)?;
            let places: Vec<&str> = words.collect();
            let is_place = |place: &&str| {
                let number = place.trim_end_matches("px").trim_end_matches('%');
                number.parse::<f64>().is_ok()
            };
            let are_places = places.iter().all(is_place);
            are_places.then(|| format!("{color} {}", places.join(" ")))
        });
        let stops: Vec<String> = stops.collect::<Option<_>>()?;
        let stops = stops.join(",");
        Some(format!("repeating-linear-gradient(to {direction},{stops})"))
    }
}

fn name_of(id: &str) -> Option<&str> {
    byo_kit::objects::local(id).strip_prefix("skin-")
}

/// What a class such as `edge-raised` stands for, as in `system/compositor/src/style/edges.rs`
fn named_edges(name: &str) -> Option<&'static str> {
    Some(match name {
        "raised" => "edge-light edge-darker, edge-lighter edge-dark",
        "pressed" => "edge-darker edge-light, edge-dark edge-lighter",
        "sunken" => "edge-dark edge-light",
        "field" => "edge-dark edge-light, edge-darker edge-lighter",
        "etched" => "edge-dark edge-light, edge-light edge-dark",
        "none" => "",
        _ => return None,
    })
}

fn side(short: &str) -> Option<&'static str> {
    Some(match short {
        "t" => "top",
        "b" => "bottom",
        "l" => "left",
        "r" => "right",
        "br" => "bottom right",
        "bl" => "bottom left",
        "tr" => "top right",
        "tl" => "top left",
        _ => return None,
    })
}

/// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`, as `0xrrggbbaa`
fn hex(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#')?;
    let long: String = match digits.len() {
        3 | 4 => digits.chars().flat_map(|c| [c, c]).collect(),
        _ => digits.to_owned(),
    };
    let number = u32::from_str_radix(&long, 16).ok()?;
    match long.len() {
        6 => Some(number << 8 | 0xff),
        8 => Some(number),
        _ => None,
    }
}

/// A color in light pages and in dark ones. What a page is depends on its `color-scheme`, not on the desktop.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Ink {
    light: u32,
    dark: u32,
}

impl Ink {
    fn map(self, f: impl Fn(u32) -> u32) -> Self {
        Self {
            light: f(self.light),
            dark: f(self.dark),
        }
    }

    fn faded(self, much: f64) -> Self {
        self.map(|color| {
            let alpha = (f64::from(color & 0xff) * much.clamp(0.0, 1.0)).round();
            color & 0xffff_ff00 | alpha as u32
        })
    }

    /// The middle between two
    fn mixed(self, other: Self) -> Self {
        let middle = |a: u32, b: u32| {
            [0, 8, 16, 24]
                .map(|shift| (((a >> shift & 0xff) + (b >> shift & 0xff)) / 2) << shift)
                .iter()
                .sum::<u32>()
        };
        Self {
            light: middle(self.light, other.light),
            dark: middle(self.dark, other.dark),
        }
    }

    /// For borders. The engine doesn't draw a background below one that is opaque, but only draws a part of the border as
    /// long as it is its own, so there would be a gap.
    fn nearly(self) -> Self {
        self.map(|color| match color & 0xff {
            0xff => color - 1,
            _ => color,
        })
    }
}

impl std::fmt::Display for Ink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let one = |color: u32| match color & 0xff {
            0xff => format!("#{:06x}", color >> 8),
            _ => format!("#{color:08x}"),
        };
        match self.light == self.dark {
            true => f.write_str(&one(self.light)),
            false => write!(f, "light-dark({},{})", one(self.light), one(self.dark)),
        }
    }
}

/// What we understand of the classes of a skin
#[derive(Debug, Default)]
struct Skin {
    fill: Option<Ink>,
    picture: Option<String>,
    text: Option<Ink>,
    border: Option<Ink>,
    has_border: bool,
    ring: Option<Ink>,
    is_dotted: bool,
    /// From the outside in: top and left, and bottom and right
    edges: Vec<(Ink, Ink)>,
}

impl Skin {
    /// All lines around it, with the border
    fn lines(&self) -> Vec<(Ink, Ink)> {
        let border = self.border.filter(|_| self.has_border).map(|b| (b, b));
        border.into_iter().chain(self.edges.clone()).collect()
    }
}

/// Pictures behind something, the first one on top
#[derive(Default)]
struct Layers(Vec<(String, String, String)>);

impl Layers {
    /// Lines that begin `first` pixels inside of the padding, which can be outside of it
    fn ring(mut self, lines: &[(Ink, Ink)], first: i32) -> Self {
        for (at, (top_left, bottom_right)) in (first..).zip(lines) {
            let length = match -2 * at {
                0 => "100%".to_owned(),
                more if more > 0 => format!("calc(100% + {more}px)"),
                less => format!("calc(100% - {}px)", -less),
            };
            let place = |x: &str, y: &str| format!("{x} {at}px {y} {at}px");
            let (wide, high) = (format!("{length} 1px"), format!("1px {length}"));
            self.add(*bottom_right, place("left", "bottom"), wide.clone());
            self.add(*bottom_right, place("right", "top"), high.clone());
            self.add(*top_left, place("left", "top"), wide);
            self.add(*top_left, place("left", "top"), high);
        }
        self
    }

    /// A box at the right that is `width` wide, for the arrow of a menu
    fn arrow(mut self, skin: &Skin, width: i32) -> Self {
        for (at, (top_left, bottom_right)) in (0..).zip(skin.lines()) {
            let (inside, left) = (width - 2 * at, width - 1 - at);
            let wide = format!("{inside}px 1px");
            let high = match at {
                0 => "1px 100%".to_owned(),
                at => format!("1px calc(100% - {}px)", 2 * at),
            };
            let right = |x: i32, y: &str| format!("right {x}px {y} {at}px");
            self.add(bottom_right, right(at, "bottom"), wide.clone());
            self.add(bottom_right, right(at, "top"), high.clone());
            self.add(top_left, right(at, "top"), wide);
            self.add(top_left, right(left, "top"), high);
        }
        if let Some(fill) = skin.fill {
            self.add(fill, "right 0px top 0px".into(), format!("{width}px 100%"));
        }
        self
    }

    fn add(&mut self, ink: Ink, place: String, size: String) {
        let picture = format!("linear-gradient({ink},{ink})");
        self.0.push((picture, place, size));
    }

    fn rules(self) -> Rules {
        if self.0.is_empty() {
            return vec![("background-image", "none".into())];
        }
        let part = |f: fn(&(String, String, String)) -> &str| {
            self.0.iter().map(f).collect::<Vec<_>>().join(",")
        };
        vec![
            ("background-image", part(|l| &l.0)),
            ("background-position", part(|l| &l.1)),
            ("background-size", part(|l| &l.2)),
            ("background-repeat", "no-repeat".into()),
        ]
    }
}

type Rules = Vec<(&'static str, String)>;

const BUTTONS: &str =
    "button,input[type=submit i],input[type=reset i],input[type=button i],input[type=color i]";
const LIST: &str = "select:is([multiple],[size]:not([size=\"0\"],[size=\"1\"]))";
const MENU: &str = "select:not([multiple],[size]:not([size=\"0\"],[size=\"1\"]))";
const INPUT: &str = "input:not([type=submit i],[type=reset i],[type=button i],[type=color i],\
[type=image i],[type=checkbox i],[type=radio i],[type=file i],[type=range i],[type=hidden i])";
const RANGE: &str = "input[type=range i]";

/// Everything that any of our sheets says about controls. `everything_is_taken_back` checks it.
const PROPS: [&str; 17] = [
    "background-color",
    "background-image",
    "background-position",
    "background-size",
    "background-repeat",
    "border-color",
    "border-style",
    "border-width",
    "border-radius",
    "color",
    "padding",
    "box-sizing",
    "font-family",
    "opacity",
    "filter",
    "block-size",
    "margin-block-start",
];

/// Parts of controls that have rules of their own
const PARTS: [&str; 7] = [
    ":where(input)::file-selector-button",
    // States of a part weigh more than the part, so they are taken back on their own.
    ":where(input)::file-selector-button:hover",
    ":where(input)::file-selector-button:active:hover",
    ":where(input,textarea)::placeholder",
    ":where(input,progress,meter)::slider-track",
    ":where(input,progress,meter)::slider-fill",
    ":where(input)::slider-thumb",
];

/// The parts that a page sees as native have round corners if they have none, so square ones aren't quite 0.
const SQUARE: &str = "0.02px";

/// What the engine fills sliders with, as a hue. Nothing but a filter can change that, and only as long as it is there.
const FILL_HUE: f64 = 200.6;

struct Sheet<'a> {
    theme: &'a Theme,
    text: String,
}

impl Sheet<'_> {
    fn rule(&mut self, selector: &str, rules: Rules) {
        let _ = write!(self.text, "{selector}{{");
        for (name, value) in rules {
            let _ = write!(self.text, "{name}:{value};");
        }
        self.text.push_str("}\n");
    }

    /// For some of those that a state is true for, such as `:hover`
    fn state(&mut self, of: &str, state: &str, rules: Rules) {
        self.rule(&format!(":where(:is({of}){state})"), rules);
    }

    /// For buttons, and those of fields for files
    fn buttons(&mut self, state: &str, rules: Rules) {
        // What is pressed is the button in the field, but what is disabled is the field.
        let file = match state {
            ":disabled" => ":where(input:disabled)::file-selector-button".to_owned(),
            ":default" => String::new(),
            state => format!(":where(input:enabled)::file-selector-button{state}"),
        };
        if !file.is_empty() {
            self.rule(&file, rules.clone());
        }
        self.state(BUTTONS, state, rules);
    }

    /// The colors of a palette. Those that it doesn't have are left as they are.
    fn colors(&self, all: &[(&'static str, &str, f64)]) -> Rules {
        let one = |(prop, name, much): &(&'static str, &str, f64)| {
            let ink = self.theme.ink(name)?.faded(*much);
            let ink = match *prop {
                "border-color" => ink.nearly(),
                _ => ink,
            };
            Some((*prop, ink.to_string()))
        };
        all.iter().filter_map(one).collect()
    }

    fn take_back(&mut self) {
        let back = |props: &[&'static str]| -> Rules {
            props.iter().map(|prop| (*prop, "revert".into())).collect()
        };
        self.rule(":where(:root)", back(&["accent-color", "scrollbar-color"]));
        self.rule(
            ":where(button,input,textarea,select,progress,meter)",
            back(&PROPS),
        );
        for part in PARTS {
            self.rule(part, back(&PROPS));
        }
        let outline = ["outline-color", "outline-style", "outline-width"];
        self.rule(":where(:focus-visible)", back(&outline));
        self.rule(":where(:focus-visible)", back(&["outline-offset"]));
        self.rule("::selection", back(&["background-color"]));
    }

    /// What is the same in all themes
    fn everywhere(&mut self) {
        self.rule(
            ":where(:root)",
            self.colors(&[("accent-color", "accent", 1.0)]),
        );
        self.rule(
            "::selection",
            self.colors(&[("background-color", "highlight", 1.0)]),
        );
        self.rule(
            ":where(input,textarea)::placeholder",
            self.colors(&[("color", "fg-faint", 1.0)]),
        );
        let fill = self.colors(&[("background-color", "accent", 1.0)]);
        self.rule(":where(progress)::slider-fill", fill);
        for (state, color) in [
            (":optimal-value", "success"),
            (":suboptimal-value", "warning"),
            (":even-less-good-value", "danger"),
        ] {
            let fill = self.colors(&[("background-color", color, 1.0)]);
            self.rule(&format!(":where(meter{state})::slider-fill"), fill);
        }
        let thumb = self.colors(&[("background-color", "accent", 1.0)]);
        self.rule(&format!(":where({RANGE}:enabled)::slider-thumb"), thumb);
    }

    /// Our own look
    fn plain(&mut self) {
        let radius = self.theme.prop("control-radius");
        let radius = radius.and_then(|r| r.parse::<f64>().ok());
        let round = |mut rules: Rules| {
            let radius = match radius {
                Some(radius) if radius > 0.0 => format!("{radius}px"),
                _ => SQUARE.to_owned(),
            };
            rules.push(("border-radius", radius));
            rules
        };
        let button = round(self.colors(&[
            ("background-color", "control", 1.0),
            ("border-color", "control-line", 1.0),
            ("color", "fg", 1.0),
        ]));
        self.buttons("", button.clone());
        self.state(MENU, "", button);
        let hover = self.colors(&[
            ("background-color", "control-hover", 1.0),
            ("border-color", "control-hover-line", 1.0),
        ]);
        self.buttons(":hover", hover.clone());
        self.state(MENU, ":hover", hover);
        let pressed = self.colors(&[("background-color", "control-pressed", 1.0)]);
        self.buttons(":active:hover", pressed);
        let disabled = self.colors(&[
            ("background-color", "control", 0.5),
            ("border-color", "control-line", 0.5),
            ("color", "fg", 0.4),
        ]);
        self.buttons(":disabled", disabled.clone());
        self.state(MENU, ":disabled", disabled);

        let fields = format!("textarea,{LIST},{INPUT}");
        let text = match self.theme.ink("on-field") {
            Some(_) => "on-field",
            None => "fg",
        };
        let field = round(self.colors(&[
            ("background-color", "field", 1.0),
            ("border-color", "line", 1.0),
            ("color", text, 1.0),
        ]));
        self.state(&fields, "", field);
        let focus = self.colors(&[("border-color", "accent", 1.0)]);
        self.state(&fields, ":focus", focus);
        let disabled = self.colors(&[("background-color", "field", 0.5), ("color", "fg", 0.4)]);
        self.state(&fields, ":disabled", disabled);

        let turn = self.theme.color("accent", false).and_then(hue);
        if let Some(turn) = turn.map(|hue| (hue - FILL_HUE).round()) {
            let fill = vec![("filter", format!("hue-rotate({turn}deg)"))];
            self.rule(&format!(":where({RANGE}:enabled)::slider-fill"), fill);
        }
        self.outline(self.theme.ink("accent").map(|ink| ink.faded(0.7)));
    }

    /// A ring around what has the focus
    fn outline(&mut self, ink: Option<Ink>) {
        let color = ink.map(|ink| ("outline-color", ink.to_string()));
        let mut rules: Rules = color.into_iter().collect();
        rules.push(("outline-style", "solid".into()));
        rules.push(("outline-width", "2px".into()));
        rules.push(("outline-offset", "1px".into()));
        self.rule(FOCUSED, rules);
    }

    /// Themes with hard lines, from their skins
    fn edged(&mut self) {
        let font = self.theme.prop("font").unwrap_or_default();
        let font: String = font
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
            .collect();
        if !font.is_empty() {
            let family = || vec![("font-family", format!("\"{font}\",system-ui"))];
            self.state(&format!("{BUTTONS},{MENU},{LIST},{INPUT}"), "", family());
            self.rule(":where(input)::file-selector-button", family());
        }
        let is_square = self.theme.prop("corners") == Some("square");
        let radius = self.theme.prop("control-radius");
        let radius = radius.and_then(|r| r.parse::<f64>().ok());
        let radius = match radius.filter(|r| *r > 0.0 && !is_square) {
            Some(radius) => format!("{radius}px"),
            None => SQUARE.to_owned(),
        };

        let button = ["button", "button-pressed", "button-disabled"];
        let first = ["button-primary", "button-primary-pressed"];
        let states: [(&str, &[&str], &[&str]); 5] = [
            ("", &button[..1], &["button-label"]),
            (":default", &[button[0], first[0]], &[]),
            (":active:hover", &button[..2], &["button-label"]),
            (
                ":default:active:hover",
                &[button[0], first[0], first[1]],
                &[],
            ),
            (
                ":disabled",
                &[button[0], button[2]],
                &["button-label", "button-label-disabled"],
            ),
        ];
        for (state, skins, labels) in states {
            let mut skin = self.theme.skin(skins);
            skin.text = self.theme.skin(labels).text;
            let mut rules = framed(&skin, 2);
            if state.is_empty() {
                rules.push(("border-radius", radius.clone()));
            }
            self.buttons(state, rules);
            // Those of the engine have less space in them.
            if state.is_empty() {
                let swatch = vec![("padding", "0 1px".into())];
                self.state("input[type=color i]", "", swatch);
            }
        }

        let field = self.theme.skin(&["field"]);
        let is_off = self.theme.skin(&["field", "field-disabled"]);
        let mut rules = framed(&field, 2);
        rules.push(("border-radius", SQUARE.into()));
        self.state(&format!("textarea,{LIST},{INPUT}"), "", rules.clone());
        // As large as before, though the frame is thicker.
        self.state("textarea", "", vec![("padding", "1px".into())]);
        self.state(LIST, "", vec![("padding", "0".into())]);
        let text = self.theme.skin(&["button-label", "button-label-disabled"]);
        let mut off = self.fill(&is_off);
        off.extend(text.text.map(|ink| ("color", ink.to_string())));
        self.state(
            &format!("textarea,{LIST},{INPUT}"),
            ":disabled",
            off.clone(),
        );

        let menu = self.theme.skin(&["select"]);
        let mut rules = framed(&menu, 2);
        rules.push(("border-radius", radius.clone()));
        rules.push(("padding", "1px 7px".into()));
        self.state(MENU, "", rules);
        let arrow = self.theme.skin(&["select-button"]);
        if !arrow.edges.is_empty() {
            let inner = menu.lines().split_off(menu.lines().len().min(1));
            let layers = Layers::default().ring(&inner, -1).arrow(&arrow, 17);
            self.state(MENU, ":dir(ltr)", layers.rules());
        }
        self.state(MENU, ":disabled", off);

        let track = self.theme.skin(&["slider-track"]);
        let mut rules = self.fill(&track);
        rules.extend(Layers::default().ring(&track.lines(), 0).rules());
        self.rule(&format!(":where({RANGE})::slider-track"), rules);
        self.rule(
            &format!(":where({RANGE})::slider-fill"),
            vec![("opacity", "0".into())],
        );
        let knob = self.theme.skin(&["slider-knob"]);
        let mut rules = self.fill(&knob);
        rules.extend(Layers::default().ring(&knob.lines(), 0).rules());
        rules.push(("border-radius", SQUARE.into()));
        self.rule(&format!(":where({RANGE})::slider-thumb"), rules);

        let track = self.theme.skin(&["progress-track"]);
        let mut rules = self.fill(&track);
        rules.extend(Layers::default().ring(&track.lines(), 0).rules());
        rules.push(("border-radius", SQUARE.into()));
        rules.push(("block-size", "100%".into()));
        rules.push(("margin-block-start", "0".into()));
        // What is done is inside of the lines.
        rules.push(("padding", format!("{}px", track.lines().len())));
        rules.push(("box-sizing", "border-box".into()));
        self.rule(":where(progress,meter)::slider-track", rules);
        let done = self.theme.skin(&["progress-fill"]);
        if let Some(picture) = done.picture {
            let rules = vec![
                ("background-color", "transparent".into()),
                ("background-image", picture),
            ];
            self.rule(":where(progress)::slider-fill", rules);
        }

        let focus = self.theme.skin(&["focus-ring"]);
        if focus.is_dotted {
            let mut rules = self.colors(&[("outline-color", "fg", 1.0)]);
            rules.push(("outline-style", "dotted".into()));
            rules.push(("outline-width", "1px".into()));
            self.rule(FOCUSED, rules);
            let inside = vec![("outline-offset", "-4px".into())];
            self.state(BUTTONS, ":focus-visible", inside);
            // Those have a caret, as in our own fields.
            let none = vec![("outline-style", "none".into())];
            self.state(&format!("textarea,{INPUT}"), ":focus-visible", none);
        } else {
            self.outline(focus.ring.or_else(|| self.theme.ink("accent")));
        }

        let thumb = self.theme.skin(&["scroll-thumb"]).fill;
        let track = self.theme.skin(&["scroll-track"]).fill;
        if let (Some(thumb), Some(track)) = (thumb, track) {
            let colors = vec![("scrollbar-color", format!("{thumb} {track}"))];
            self.rule(":where(:root)", colors);
        }
    }

    fn fill(&self, skin: &Skin) -> Rules {
        let fill = skin.fill.map(|ink| ("background-color", ink.to_string()));
        fill.into_iter().collect()
    }
}

const FOCUSED: &str = ":where(:focus-visible:not(html,body))";

/// Something with a border of `width`, of which the engine draws the outermost pixel, and with the other lines behind it
fn framed(skin: &Skin, width: i32) -> Rules {
    let lines = skin.lines();
    let mut rules: Rules = Vec::new();
    rules.extend(skin.fill.map(|ink| ("background-color", ink.to_string())));
    rules.extend(skin.text.map(|ink| ("color", ink.to_string())));
    let (first, others) = match lines.split_first() {
        Some((first, others)) => (Some(*first), others),
        None => (None, &[][..]),
    };
    if let Some((top_left, bottom_right)) = first {
        let (a, b) = (top_left.nearly(), bottom_right.nearly());
        rules.push(("border-color", format!("{a} {b} {b} {a}")));
        rules.push(("border-style", "solid".into()));
        rules.push(("border-width", format!("{width}px")));
    }
    rules.extend(Layers::default().ring(others, 1 - width).rules());
    rules
}

/// The hue of `0xrrggbbaa` in degrees, unless it is gray
fn hue(color: u32) -> Option<f64> {
    let [red, green, blue] = [24, 16, 8].map(|shift| f64::from(color >> shift & 0xff));
    let most = red.max(green).max(blue);
    let range = most - red.min(green).min(blue);
    if range < 8.0 {
        return None;
    }
    let part = if most == red {
        ((green - blue) / range).rem_euclid(6.0)
    } else if most == green {
        (blue - red) / range + 2.0
    } else {
        (red - green) / range + 4.0
    };
    Some(part * 60.0)
}

/// The whole sheet. Without colors, or if people don't want it, it only takes back what another one has said.
pub fn sheet(theme: &Theme, is_wanted: bool) -> String {
    let mut sheet = Sheet {
        theme,
        text: String::new(),
    };
    sheet.take_back();
    if is_wanted && theme.ink("fg").is_some() {
        sheet.everywhere();
        match theme.has_edges() {
            true => sheet.edged(),
            false => sheet.plain(),
        }
    }
    sheet.text
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::Command;
    use byo::parser::parse;

    const COLORS: &str = "surface=\"#eeeeee\" fg=\"#111111\" fg-faint=\"#777777\" control=\"#dddddd\" \
        control-hover=\"#cccccc\" control-pressed=\"#bbbbbb\" control-line=\"#999999\" control-hover-line=\"#888888\" \
        field=\"#ffffff\" line=\"#aaaaaa\" accent=\"#ff0000\" highlight=\"#ff000040\" success=\"#00aa00\" \
        warning=\"#aaaa00\" danger=\"#aa0000\" edge-light=\"#ffffff\" edge-lighter=\"#dfdfdf\" \
        edge-dark=\"#808080\" edge-darker=\"#000000\" control-radius=6";

    fn theme(text: &str) -> Theme {
        let mut theme = Theme::default();
        for command in parse(text).unwrap() {
            match command {
                Command::Upsert { kind, id, props } => theme.learn(&kind, &id, &props, true),
                Command::Patch { kind, id, props } => theme.learn(&kind, &id, &props, false),
                Command::Destroy { kind, id } => theme.forget(&kind, &id),
                _ => {}
            }
        }
        theme
    }

    fn standard() -> String {
        format!(
            "+theme compositor:theme-light {COLORS} +theme compositor:theme-dark {COLORS} \
             @theme compositor:theme-dark fg=\"#fafafa\""
        )
    }

    fn classic() -> String {
        format!(
            "{} @theme compositor:theme-light effects=flat corners=square control-radius=0 font=W95FA \
             +skin settings:skin-button name=button class=\"bg-control edge-raised\" \
             +skin settings:skin-button-pressed name=button-pressed class=\"edge-pressed\" \
             +skin settings:skin-button-primary name=button-primary \
               class=\"edge-[edge-darker,edge-light_edge-darker,edge-lighter_edge-dark]\" \
             +skin settings:skin-field name=field class=\"bg-field edge-field\" \
             +skin settings:skin-select name=select class=\"bg-field edge-field\" \
             +skin settings:skin-select-button name=select-button class=\"bg-control edge-raised\" \
             +skin settings:skin-focus-ring name=focus-ring class=\"edge-dotted\" \
             +skin settings:skin-scroll-track name=scroll-track class=\"bg-checks from-white to-surface\" \
             +skin settings:skin-scroll-thumb name=scroll-thumb class=\"bg-control\" \
             +skin settings:skin-progress-fill name=progress-fill \
               class=\"bg-[repeating-linear-gradient(to_right,accent_0px_8px,#0000_8px_10px)]\"",
            standard()
        )
    }

    /// What a sheet says for a selector, all together
    fn rules<'a>(sheet: &'a str, selector: &str) -> Vec<&'a str> {
        let of = |line: &'a str| line.split_once('{').filter(|(s, _)| *s == selector);
        sheet
            .lines()
            .filter_map(of)
            .map(|(_, rules)| rules)
            .collect()
    }

    fn button(state: &str) -> String {
        format!(":where(:is({BUTTONS}){state})")
    }

    #[test]
    fn colors_follow_the_page() {
        let sheet = sheet(&theme(&standard()), true);
        let base = rules(&sheet, &button(""));
        assert!(base[0].contains("background-color:#dddddd;"), "{base:?}");
        assert!(base[0].contains("color:light-dark(#111111,#fafafa);"));
        assert!(base[0].contains("border-color:#999999fe;"));
        assert!(base[0].contains("border-radius:6px;"));
        // Nothing that could move a page
        for prop in ["padding:", "font", "border-width", "border-style"] {
            assert!(!base[0].contains(prop), "{prop}");
        }
        assert!(sheet.contains("hue-rotate(-201deg)"), "{sheet}");
        assert!(sheet.len() < 12_000, "{}", sheet.len());
    }

    #[test]
    fn edges_are_lines() {
        let sheet = sheet(&theme(&classic()), true);
        let base = rules(&sheet, &button(""));
        let base = base.iter().find(|r| r.contains("border-color")).unwrap();
        assert!(base.contains("border-color:#fffffffe #000000fe #000000fe #fffffffe;"));
        assert!(base.contains("linear-gradient(#808080,#808080)"), "{base}");
        assert!(base.contains("background-position:left -1px bottom -1px,"));
        assert!(base.contains("calc(100% + 2px) 1px"));
        assert!(base.contains("border-radius:0.02px;"));
        assert!(sheet.contains("font-family:\"W95FA\",system-ui;"));
        assert!(
            sheet.contains("scrollbar-color:#dddddd #f6f6f6;"),
            "{sheet}"
        );
        let stripes = "repeating-linear-gradient(to right,#ff0000 0px 8px,#00000000 8px 10px)";
        assert!(sheet.contains(stripes));
        assert!(sheet.contains("outline-style:dotted;"));
        assert_eq!(sheet.matches('{').count(), sheet.matches('}').count());
        assert!(sheet.len() < 30_000, "{}", sheet.len());
    }

    #[test]
    fn everything_is_taken_back() {
        let nothing = sheet(&Theme::default(), true);
        assert_eq!(nothing, sheet(&theme(&standard()), false));
        assert!(nothing.lines().all(|line| line.contains(":revert;")));
        for all in [standard(), classic()] {
            let sheet = sheet(&theme(&all), true);
            assert!(!sheet.contains("!important"));
            for line in sheet[nothing.len()..].lines() {
                let (selector, rules) = line.trim_end_matches('}').split_once('{').unwrap();
                for rule in rules.split_terminator(';') {
                    let (name, _) = rule.split_once(':').unwrap();
                    let is_other = matches!(name, "accent-color" | "scrollbar-color")
                        && selector == ":where(:root)"
                        || name.starts_with("outline-") && selector.contains(":focus-visible")
                        || name == "background-color" && selector == "::selection";
                    assert!(PROPS.contains(&name) || is_other, "{selector} {name}");
                }
                let part = selector.split_once("::").map(|(_, part)| part);
                let part = part.map(|part| part.split(':').next().unwrap());
                let is_known = |part: &str| PARTS.iter().any(|p| p.ends_with(part));
                assert!(
                    part.is_none_or(|p| p == "selection" || is_known(p)),
                    "{selector}"
                );
                // All have the same weight.
                assert!(selector.starts_with(":where(") || selector.starts_with("::"));
            }
        }
    }

    #[test]
    fn a_theme_can_go_away() {
        let mut all = classic();
        all += " @theme compositor:theme-light ~effects ~corners control-radius=6 -skin settings:skin-button \
                 +appearance settings:look scroll-bars=always overscroll=off";
        let there = theme(&all);
        assert!(there.has_bars() && there.has_hard_ends() && !there.has_edges());
        assert!(theme(&(all.clone() + " @appearance settings:look accent=red")).has_hard_ends());
        let gone =
            theme(&(all + " @appearance settings:look accent=red +appearance settings:look"));
        assert!(!gone.has_bars() && !gone.has_hard_ends());
        let with = |props: &str| theme(&format!("+appearance settings:look {props}"));
        assert!(with("overscroll=glow").has_hard_ends());
        assert!(!with("overscroll=stretch").has_hard_ends());
        assert!(with("overscroll=on reduced-motion").has_hard_ends());
        assert_eq!(gone.color("accent", false), Some(0xff00_00ff));
    }

    #[test]
    fn what_a_skin_can_say() {
        let theme = theme(
            "+theme compositor:theme-light fg=\"#123\" \
             +skin s:skin-a name=a class=\"dark:bg-white border border-black bg-linear-to-br from-white to-[#888888] \
              edge-[#dddddd_#777777,nonsense,fg] text-[#777777]\" \
             +skin s:skin-b name=b class=\"bg-none bg-white/50 edge-none\" \
             +skin s:skin-c name=c class=\"bg-[repeating-linear-gradient(to_right,fg_0px_}x{)]\"",
        );
        let a = theme.skin(&["a"]);
        assert_eq!(
            a.picture.as_deref(),
            Some("linear-gradient(to bottom right,#ffffff,#888888)")
        );
        assert_eq!((a.fill, a.lines().len()), (None, 3));
        assert_eq!(a.lines()[2].0.to_string(), "#112233");
        let b = theme.skin(&["a", "b"]);
        assert_eq!(
            b.fill.map(|ink| ink.to_string()).as_deref(),
            Some("#ffffff80")
        );
        assert_eq!(b.lines().len(), 1);
        assert_eq!(theme.skin(&["c"]).picture, None);
        assert_eq!(hex("#1"), None);
        assert_eq!(hex("red"), None);
    }

    #[test]
    fn hues() {
        assert_eq!(hue(0x3dae_e9ff).map(f64::round), Some(201.0));
        assert_eq!(hue(0x8080_80ff), None);
    }
}
