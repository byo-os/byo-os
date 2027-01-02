//! Themes: files that say what everything looks like. The compositor and the daemons get what is in them as
//! objects. What makes no sense is left out, so nobody ends up with a desktop that they can't use. See
//! `assets/themes/THEMES.md`.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

use byo::Prop;
use byo_kit::localized::second;
use byo_kit::out::{flag, val};
use byo_kit::tr;
use toml_edit::{ImDocument, Item, TableLike, Value};

use crate::colors::{self, Faces};
use crate::images;

/// Whether apps have accent colors of their own. It depends on more than the theme, see `settle_accents`.
pub const APP_ACCENTS: &str = "app-accents";

/// Larger files aren't themes.
const MOST: u64 = 256 * 1024;

/// How many lines can be wrong before nothing of a file counts
const MOST_MISTAKES: usize = 50;

/// Next to the files of themes: pictures of those that are ours, from `previews/make.sh`
const PREVIEWS: &str = "previews";

const SCHEMES: [&str; 2] = ["light", "dark"];

/// What is about how things are made, and its values. These are in the `appearance` object.
const STRUCTURE: [(&str, &[&str]); 45] = [
    (APP_ACCENTS, &["multicolor", "off"]),
    // Those that come with us. People can also choose others.
    ("icon-theme", &["Nudge", "NudgeFlat"]),
    // The last one is for the looks of platforms: what there is on macOS, iOS and Windows
    (
        "symbol-theme",
        &[
            "Nudge",
            "NudgeFlat",
            "NudgeMonochrome",
            "Material",
            "System",
        ],
    ),
    // The first one is without tiles behind them.
    ("app-icon-shape", &["none", "rounded", "squircle", "circle"]),
    ("app-icon-shading", &["on", "off"]),
    ("titlebars", &["auto", "always"]),
    // Whether the names of things in toolbars are below them
    ("toolbar-look", &["icons", "labels"]),
    ("titlebar-shape", &["bar", "wide", "tab", "bubble"]),
    (
        "window-buttons",
        &[
            "left",
            "right",
            "split",
            "split-minimize",
            "split-zoom",
            "menu",
            "menu-only",
        ],
    ),
    ("menu-bar", &["global", "window", "vertical"]),
    ("menu-bar-style", &["titles", "button", "auto"]),
    ("search-sign", &["none", "left", "right"]),
    ("panel-logo", &["light", "dark"]),
    ("panel-look", &["bar", "corner", "taskbar"]),
    ("scroll-bar-side", &["right", "left"]),
    ("dock-side", &["bottom", "left", "right"]),
    ("window-title", &["center", "left"]),
    (
        "window-signs",
        &[
            "dots", "squares", "flat", "boxes", "arrows", "blocks", "strip", "wedges", "beads",
        ],
    ),
    // Words on the buttons of windows, instead of signs
    ("window-words", &["none", "usual", "stern"]),
    ("window-frame-corners", &["plain", "notches", "arms"]),
    // Whether the frame says which app it is, and so on, below the window
    ("window-labels", &["none", "frame"]),
    ("sheet-look", &["sheet", "window", "box"]),
    ("sheet-backdrop", &["recede", "still"]),
    ("button-order", &["cancel-first", "confirm-first"]),
    ("dialog-buttons", &["row", "bar"]),
    (
        "window-animation",
        &[
            "zoom",
            "fade",
            "glass",
            "outlines",
            "minimize-outlines",
            "title",
            "none",
        ],
    ),
    ("window-drag", &["live", "outline", "frame"]),
    ("window-zoom", &["full", "fill", "fit"]),
    ("scroll-bars", &["overlay", "always"]),
    ("overscroll", &["on", "stretch", "glow", "off"]),
    ("menu-look", &["glass", "plain"]),
    ("menu-signs", &["always", "auto"]),
    ("group-look", &["card", "etched"]),
    (
        "switch-look",
        &["slide", "button", "radio", "segmented", "check"],
    ),
    ("tab-look", &["pill", "wide", "folder"]),
    ("stepper-look", &["sides", "stacked"]),
    ("dial-look", &["arc", "ticks"]),
    ("select-look", &["menu", "list"]),
    ("navigation-look", &["group", "round"]),
    // `true` is the same as `ends`.
    ("scroll-arrows", &["ends", "together", "thumb"]),
    ("pixel-fonts", &["auto", "always", "never"]),
    ("dock-look", &["dock", "taskbar", "icons"]),
    (
        "launcher-look",
        &["menu", "list", "two-columns", "full-screen"],
    ),
    ("start-look", &["label", "round", "logo"]),
    // Without a wallpaper: our picture, or only the color `backdrop`
    ("desktop-look", &["picture", "plain", "own"]),
];

/// Sizes that are about that, with the least and the most that they can be, in pixels. The window daemon also keeps
/// to these, as people can set them, too.
const FRAMES: [(&str, f64, f64); 16] = [
    ("file-icon-size", 32.0, 96.0),
    ("titlebar-height", 16.0, 48.0),
    ("titlebar-raise", 0.0, 10.0),
    ("menu-bar-height", 18.0, 40.0),
    ("window-button-width", 11.0, 48.0),
    ("window-close-width", 11.0, 64.0),
    ("window-button-gap", 0.0, 12.0),
    ("window-button-height", 11.0, 32.0),
    ("window-frame-width", 1.0, 40.0),
    ("window-frame-top", 1.0, 40.0),
    ("window-frame-bottom", 1.0, 40.0),
    ("window-box-width", 1.0, 40.0),
    ("taskbar-height", 28.0, 48.0),
    ("dock-tile", 48.0, 80.0),
    ("dock-gap", 0.0, 8.0),
    ("dock-margin", 0.0, 16.0),
];

/// Those of [`STRUCTURE`] that people have in the settings, too. The object of each theme has them, so that the settings
/// can ask what to do about them when someone chooses another theme.
const CHOICES: [&str; 22] = [
    APP_ACCENTS,
    "icon-theme",
    "symbol-theme",
    "app-icon-shape",
    "app-icon-shading",
    "window-buttons",
    "scroll-bars",
    "scroll-bar-side",
    "overscroll",
    "titlebars",
    "toolbar-look",
    "window-animation",
    "window-drag",
    "window-zoom",
    "sheet-look",
    "menu-bar",
    "menu-bar-style",
    "panel-look",
    "dock-look",
    "launcher-look",
    "dock-side",
    "desktop-look",
];

/// Whether a value in the domain `appearance` says that the theme decides, as if it wasn't there
pub fn is_up_to_theme(key: &str, value: &str) -> bool {
    let is_known = STRUCTURE.iter().any(|(name, _)| *name == key)
        || FRAMES.iter().any(|(name, ..)| *name == key);
    is_known && matches!(value, "" | "usual" | "theme")
}

pub const COLORS: [&str; 49] = [
    "surface",
    "raised",
    "field",
    "titlebar",
    "titlebar-end",
    "titlebar-inactive",
    "titlebar-inactive-end",
    "on-titlebar",
    "on-titlebar-inactive",
    "control",
    "control-hover",
    "control-pressed",
    "hover",
    "line",
    "line-faint",
    "line-strong",
    "fg",
    "fg-muted",
    "fg-faint",
    "selected",
    "selected-inactive",
    "highlight",
    "backdrop",
    "accent",
    "accent-hover",
    "accent-pressed",
    "accent-light",
    "on-accent",
    "danger",
    "danger-hover",
    "danger-pressed",
    "on-danger",
    "success",
    "warning",
    "control-line",
    "control-hover-line",
    "accent-line",
    "accent-hover-line",
    "danger-line",
    "danger-hover-line",
    "edge-light",
    "edge-lighter",
    "edge-dark",
    "edge-darker",
    "field-line",
    "surface-line",
    "on-field",
    "tooltip",
    "on-tooltip",
];

/// The compositor makes these from the accent color, so they go if there is another one that doesn't say them.
pub const OF_ACCENT: [&str; 6] = [
    "accent-hover",
    "accent-pressed",
    "accent-light",
    "on-accent",
    "selected",
    "highlight",
];

/// A theme can't have more accent colors to choose from.
const MOST_ACCENTS: usize = 24;

/// Nor more combinations of colors
const MOST_COLORS: usize = 64;

/// Those of a palette that are in the `appearance` object, too, as others calculate with them
const TOLD: [&str; 12] = [
    "backdrop",
    "control",
    "dialog-padding",
    "buttons-padding",
    "list-padding",
    "item-size",
    "progress-block",
    "toolbar-size",
    "toolbar-md-size",
    "toolbar-sm-size",
    "tool-size",
    "tool-icon-size",
];

/// The least and the most that they can be, in pixels
const SIZES: [(&str, f64, f64); 54] = [
    ("font-weight", 300.0, 500.0),
    ("control-radius", 0.0, 24.0),
    ("check-radius", 0.0, 12.0),
    ("item-radius", 0.0, 24.0),
    ("menu-radius", 0.0, 24.0),
    ("card-radius", 0.0, 24.0),
    ("window-radius", 0.0, 24.0),
    ("control-size", 18.0, 40.0),
    ("control-sm-size", 16.0, 32.0),
    ("control-lg-size", 22.0, 48.0),
    ("control-xl-size", 28.0, 56.0),
    ("check-size", 11.0, 28.0),
    ("caret-size", 1.0, 4.0),
    ("item-size", 16.0, 44.0),
    ("track-size", 2.0, 20.0),
    ("control-padding", 2.0, 24.0),
    ("field-padding", 2.0, 16.0),
    ("item-padding", 2.0, 24.0),
    ("menu-padding", 0.0, 16.0),
    ("group-padding", 2.0, 16.0),
    ("buttons-padding", 4.0, 20.0),
    ("progress-block", 4.0, 40.0),
    ("control-sm-padding", 2.0, 16.0),
    ("control-lg-padding", 4.0, 32.0),
    ("control-xl-padding", 4.0, 40.0),
    ("toolbar-padding", 0.0, 24.0),
    ("tool-padding", 0.0, 16.0),
    ("sidebar-padding", 0.0, 16.0),
    ("side-item-padding", 2.0, 16.0),
    ("list-padding", 0.0, 16.0),
    ("tab-padding", 4.0, 24.0),
    ("card-padding", 4.0, 32.0),
    ("page-padding", 4.0, 40.0),
    ("dialog-padding", 8.0, 40.0),
    ("status-padding", 0.0, 24.0),
    ("stack-padding", 2.0, 24.0),
    ("document-tab-padding", 2.0, 20.0),
    ("switcher-padding", 4.0, 24.0),
    ("switcher-item-padding", 2.0, 16.0),
    ("shortcut-padding", 8.0, 32.0),
    ("tool-back-padding", 0.0, 8.0),
    ("scroll-bar-padding", 8.0, 32.0),
    ("toolbar-size", 28.0, 72.0),
    ("toolbar-md-size", 28.0, 72.0),
    ("toolbar-sm-size", 28.0, 72.0),
    ("tool-size", 18.0, 44.0),
    ("tool-wide-size", 20.0, 56.0),
    ("tool-field-size", 18.0, 44.0),
    // Icons of buttons that are alone in a toolbar
    ("tool-icon-size", 16.0, 40.0),
    ("document-bar-size", 22.0, 48.0),
    ("document-tab-size", 18.0, 40.0),
    ("list-header-size", 16.0, 40.0),
    ("font-size", 11.0, 18.0),
    // In degrees
    ("text-tilt", 0.0, 5.0),
];

const WORDS: [(&str, &[&str]); 2] = [
    ("corners", &["round", "square"]),
    ("effects", &["full", "flat"]),
];

const FONTS: [&str; 4] = ["font", "bold-font", "pixel-font", "monospace-font"];

/// What has to be read, what it is on, and how much contrast there has to be, as WCAG counts it
pub const READABLE: [(&str, &str, f64); 14] = [
    ("fg", "surface", 4.5),
    ("fg", "raised", 4.5),
    ("on-field", "field", 4.5),
    ("on-tooltip", "tooltip", 4.5),
    ("fg", "control", 4.5),
    ("fg", "control-hover", 3.0),
    ("fg", "control-pressed", 3.0),
    ("fg-muted", "surface", 3.0),
    ("fg-muted", "raised", 3.0),
    ("on-accent", "accent", 3.0),
    ("on-danger", "danger", 3.0),
    ("on-titlebar", "titlebar", 3.0),
    ("on-titlebar", "titlebar-end", 3.0),
    ("on-titlebar-inactive", "titlebar-inactive", 2.0),
];

/// The least contrast between the text that a skin has inside, and its background
const INSIDE: f64 = 3.0;

/// What the compositor has for these without a theme, in the light and in the dark. The others belong
/// together: it finds one that fits if a theme only has one of them.
const OURS: [(&str, [&str; 2]); 8] = [
    ("surface", ["#fafafa", "#18181b"]),
    ("raised", ["#ffffff", "#27272a"]),
    ("field", ["#ffffff", "#18181b"]),
    ("control", ["#e4e4e7", "#3f3f46"]),
    ("control-hover", ["#d4d4d8", "#52525b"]),
    ("control-pressed", ["#a1a1aa", "#27272a"]),
    ("fg", ["#18181b", "#f4f4f5"]),
    ("fg-muted", ["#71717a", "#a1a1aa"]),
];

/// Those of ours are easier to see if someone wants more contrast.
const LESS_CONTRAST: [&str; 5] = ["fg-muted", "fg-faint", "line", "line-faint", "line-strong"];

/// What the settings draw a small window with
const PREVIEW: [&str; 14] = [
    "backdrop",
    "surface",
    "titlebar",
    "titlebar-end",
    "control",
    "field",
    "fg",
    "line",
    "line-strong",
    "accent",
    "edge-light",
    "edge-dark",
    "window-radius",
    "control-radius",
];

pub type Palette = BTreeMap<String, String>;
pub type Rgba = [u8; 4];

/// A line of the file, and what is wrong with it
type Mistake = (usize, String);

/// One of the accent colors that a theme has
#[derive(Debug, Default, Clone, PartialEq)]
struct Accent {
    id: String,
    name: String,
    /// The color of the palette that people see when they choose it, if it isn't `accent`
    shown: Option<String>,
    /// All that the palettes of the theme are with it
    palettes: [Option<Palette>; 2],
    /// Only what is different, for each scheme
    own: [Palette; 2],
}

/// One of the combinations of colors that people can choose, see `colors.rs`
#[derive(Debug, Clone, PartialEq)]
struct Combination {
    id: String,
    name: String,
    own: Palette,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Theme {
    pub name: String,
    structure: Vec<Prop>,
    /// For light and dark. There is at least one.
    palettes: [Option<Palette>; 2],
    skins: Vec<(String, String)>,
    /// Those that are different with other colors than the first ones
    colored: Vec<(String, String)>,
    /// The first one counts if nobody has chosen any.
    accents: Vec<Accent>,
    /// The first one counts, too.
    colors: Vec<Combination>,
    /// Someone has chosen one of these, or their own.
    is_colored: bool,
    pub mistakes: Vec<Mistake>,
    images: Vec<images::Image>,
    /// One of the pictures that are drawn by code, for the desktop
    drawn: Option<String>,
    /// Where these are, and the picture for the desktop
    folder: Option<PathBuf>,
    /// What is wrong with their files now
    wrong_images: Vec<Mistake>,
    /// The file that shows what the theme looks like, if it names one, and where in the file of the theme that is
    preview: Option<(String, usize)>,
    /// What those who let people choose a theme get to know about it
    preview_props: Vec<Prop>,
}

/// An object: its type, ID and props
pub type Object = ((&'static str, String), Vec<Prop>);

// -- Reading -------------------------------------------------------------------------------------

struct Reader {
    /// Where each line begins
    lines: Vec<usize>,
    mistakes: Vec<Mistake>,
}

impl Reader {
    fn line(&self, at: usize) -> usize {
        self.lines.partition_point(|start| *start <= at).max(1)
    }

    fn mistake(&mut self, span: Option<Range<usize>>, what: String) {
        let line = span.map_or(1, |s| self.line(s.start));
        self.mistakes.push((line, what));
    }
}

/// Whether it could be the code of a language, such as `ja` or `pt-BR`
fn is_language(code: &str) -> bool {
    let is_fine =
        |p: &str| (2..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric());
    code.split('-').all(is_fine)
}

/// Whether it is the name of a picture that is drawn by code, which can't be the path of a file
fn is_drawn(path: &str) -> bool {
    path.strip_prefix("drawn:").is_some_and(|id| {
        let is_fine = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        (1..=40).contains(&id.len()) && id.chars().all(is_fine)
    })
}

/// The values of a table. A theme has texts, numbers and booleans.
fn values(table: Option<&dyn TableLike>) -> Vec<(String, String, Option<Range<usize>>)> {
    let all = table.into_iter().flat_map(|t| t.iter());
    let all = all.filter_map(|(key, item)| {
        let text = match item.as_value()? {
            Value::String(text) => text.value().clone(),
            Value::Integer(number) => number.value().to_string(),
            Value::Float(number) => number.value().to_string(),
            Value::Boolean(is_on) => is_on.value().to_string(),
            Value::InlineTable(_) => return None,
            _ => String::new(),
        };
        Some((key.to_owned(), text, item.span()))
    });
    all.collect()
}

/// Lines that can't be read are left out, one after the other, until the rest can be.
fn parse(text: &str) -> (Option<ImDocument<String>>, Vec<Mistake>) {
    let mut lines: Vec<&str> = text.split('\n').collect();
    let mut mistakes = Vec::new();
    while mistakes.len() < MOST_MISTAKES {
        let text = lines.join("\n");
        let error = match ImDocument::parse(text.clone()) {
            Ok(document) => return (Some(document), mistakes),
            Err(error) => error,
        };
        let at = error.span().map_or(0, |s| s.start.min(text.len()));
        let line = text.as_bytes()[..at]
            .iter()
            .filter(|b| **b == b'\n')
            .count();
        let before = lines[..=line].iter();
        let Some(line) = before.clone().rposition(|l| !l.trim().is_empty()) else {
            break;
        };
        mistakes.push((line + 1, error.message().trim().replace('\n', ", ")));
        lines[line] = "";
    }
    (None, mistakes)
}

pub fn color(text: &str) -> Option<Rgba> {
    let hex = text.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let part = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    match hex.len() {
        3 => {
            let twice = |i: usize| u8::from_str_radix(&hex[i..=i], 16).ok().map(|n| n * 17);
            Some([twice(0)?, twice(1)?, twice(2)?, 255])
        }
        6 => Some([part(0)?, part(2)?, part(4)?, 255]),
        8 => Some([part(0)?, part(2)?, part(4)?, part(6)?]),
        _ => None,
    }
}

/// How much one can tell two colors apart, from 1 to 21
pub fn contrast(a: Rgba, b: Rgba) -> f64 {
    let luminance = |color: [u8; 4]| {
        let linear = |part: u8| {
            let part = f64::from(part) / 255.0;
            match part <= 0.04045 {
                true => part / 12.92,
                false => ((part + 0.055) / 1.055).powf(2.4),
            }
        };
        0.2126 * linear(color[0]) + 0.7152 * linear(color[1]) + 0.0722 * linear(color[2])
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// What is wrong with a value of a palette
fn check(key: &str, value: &str) -> Result<(), String> {
    if COLORS.contains(&key) {
        let color = color(value).ok_or("must be a color such as #c0c0c0")?;
        let has_text = READABLE.iter().any(|(a, b, _)| *a == key || *b == key);
        return match color[3] < 255 && has_text {
            true => Err("must be opaque, as text is shown on it".into()),
            false => Ok(()),
        };
    }
    if let Some(result) = is_size(&SIZES, key, value) {
        return result;
    }
    if FONTS.contains(&key) {
        let is_fine = !value.is_empty() && value.len() <= 300 && !value.contains(char::is_control);
        // Those are files of someone else.
        return match is_fine && !value.contains('$') {
            true => Ok(()),
            false => Err("must be a list of fonts".into()),
        };
    }
    is_one_of(&WORDS, key, value)
}

/// `None` if it isn't any of these sizes
fn is_size(all: &[(&str, f64, f64)], key: &str, value: &str) -> Option<Result<(), String>> {
    let (_, least, most) = all.iter().find(|(name, ..)| *name == key)?;
    let is_fine = value
        .parse()
        .is_ok_and(|n: f64| (*least..=*most).contains(&n));
    Some(match is_fine {
        true => Ok(()),
        false => Err(format!("must be a number from {least} to {most}")),
    })
}

fn is_one_of(all: &[(&str, &[&str])], key: &str, value: &str) -> Result<(), String> {
    match all.iter().find(|(name, _)| *name == key) {
        Some((_, values)) if values.contains(&value) => Ok(()),
        Some((_, values)) => Err(format!("must be one of {}", values.join(", "))),
        None => Err("unknown key".into()),
    }
}

fn read_palette(table: Option<&dyn TableLike>, reader: &mut Reader) -> Palette {
    let mut palette = Palette::new();
    for (key, value, span) in values(table) {
        match check(&key, &value) {
            Ok(()) => drop(palette.insert(key, value)),
            Err(what) => reader.mistake(span, format!("{key}: {what}")),
        }
    }
    palette
}

/// Tables in a palette for screens with few colors, and what the names of their colors begin with outside of the file. The first
/// one is if there is a gray, such as with 16 colors, and the other one if there is none.
const FEW: [(&str, &str); 2] = [("few-colors", "few-colors-"), ("no-grays", "no-grays-")];

/// The name of a color without what says that it is one of [`FEW`]
fn without_few(key: &str) -> &str {
    let found = FEW.iter().find_map(|(_, before)| key.strip_prefix(before));
    found.unwrap_or(key)
}

/// Forget what a theme is like with few colors, as its colors are others now.
fn forget_few(palette: &mut Palette) {
    palette.retain(|key, _| without_few(key) == key);
}

/// Add what is different with few colors. If one couldn't read something with that, there is nothing.
fn read_few(
    palette: &mut Palette,
    tables: &[Option<&dyn TableLike>],
    scheme: usize,
    reader: &mut Reader,
) {
    for (name, before) in FEW {
        let mut own = Palette::new();
        let mut span = None;
        for item in tables.iter().filter_map(|t| t.as_ref()?.get(name)) {
            span = item.span();
            own.extend(read_colors(item.as_table_like(), reader));
        }
        let mut all = palette.clone();
        forget_few(&mut all);
        all.extend(own.clone());
        let wrong = make_readable(&mut all, scheme);
        if wrong.is_empty() {
            palette.extend(own.into_iter().map(|(k, v)| (format!("{before}{k}"), v)));
        }
        for what in wrong {
            reader.mistake(span.clone(), format!("{}, {name}: {what}", SCHEMES[scheme]));
        }
    }
}

/// What is different with an accent color, which can only be other colors
fn read_colors(table: Option<&dyn TableLike>, reader: &mut Reader) -> Palette {
    let mut palette = Palette::new();
    for (key, value, span) in values(table)
        .into_iter()
        .filter(|(k, ..)| k != "name" && k != "shown")
    {
        let result = match COLORS.contains(&&*key) {
            true => check(&key, &value),
            false => Err("unknown color".into()),
        };
        match result {
            Ok(()) => drop(palette.insert(key, value)),
            Err(what) => reader.mistake(span, format!("{key}: {what}")),
        }
    }
    palette
}

/// A color as a palette says it, or as it is without that. Text in fields and tooltips is `fg` if nobody says
/// something else.
pub fn known(palette: &Palette, name: &str, scheme: usize) -> Option<Rgba> {
    let ours = |name: &str| Some(OURS.iter().find(|(n, _)| *n == name)?.1[scheme]);
    let own = |name: &str| palette.get(name).map(String::as_str);
    color(own(name).or_else(|| ours(name)).or_else(|| {
        matches!(name, "on-field" | "on-tooltip").then(|| own("fg").or_else(|| ours("fg")))?
    })?)
}

/// Take out what makes text hard to read. Returns what that was.
fn make_readable(palette: &mut Palette, scheme: usize) -> Vec<String> {
    let mut wrong = Vec::new();
    // Each time, at least one color less is there.
    while let Some((text, back, least)) = readable(palette).find(|(text, back, least)| {
        let is_from_theme = palette.contains_key(*text) || palette.contains_key(*back);
        let colors = known(palette, text, scheme).zip(known(palette, back, scheme));
        is_from_theme && colors.is_some_and(|(a, b)| contrast(a, b) < *least)
    }) {
        palette.remove(text);
        palette.remove(back);
        wrong.push(format!(
            "{text} isn’t readable on {back}: the contrast must be at least {least}"
        ));
    }
    wrong
}

/// [`READABLE`] with the names that count: text in fields is `fg` if there is nothing else.
fn readable(palette: &Palette) -> impl Iterator<Item = (&'static str, &'static str, f64)> + use<> {
    let has = ["on-field", "on-tooltip"].map(|name| palette.contains_key(name));
    READABLE
        .into_iter()
        .map(move |(text, back, least)| match text {
            "on-field" if !has[0] => ("fg", back, least),
            "on-tooltip" if !has[1] => ("fg", back, least),
            text => (text, back, least),
        })
}

/// Names of accent colors and so on
fn is_id(id: &str) -> bool {
    let is_good = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    !id.is_empty() && id.chars().all(is_good)
}

/// What people see. It is in one line.
fn clean_name(name: &str) -> String {
    byo_kit::out::clean(name.trim(), 40).replace('\n', " ")
}

impl Theme {
    pub fn read(text: &str) -> Self {
        let (document, mistakes) = parse(text);
        let Some(document) = document else {
            return Self {
                mistakes,
                ..Self::default()
            };
        };
        // Not of `text`, as lines that were left out are shorter here.
        let starts = document.raw().match_indices('\n').map(|(at, _)| at + 1);
        let mut reader = Reader {
            lines: std::iter::once(0).chain(starts).collect(),
            mistakes,
        };
        let table = |name: &str| document.get(name).and_then(Item::as_table_like);
        let name = document.get("name").and_then(Item::as_str);
        let name = name.unwrap_or_default().trim();
        let mut theme = Self {
            name: byo_kit::out::clean(name, 40).replace('\n', " "),
            ..Self::default()
        };
        if let Some(item) = document.get("preview") {
            match item.as_str().filter(|name| !name.trim().is_empty()) {
                Some(name) => {
                    let line = item.span().map_or(1, |s| reader.line(s.start));
                    theme.preview = Some((name.trim().to_owned(), line));
                }
                None => reader.mistake(item.span(), "preview must be the name of a file".into()),
            }
        }
        theme.read_structure(table("appearance"), &mut reader);
        theme.read_palettes(table("palette"), &mut reader);
        theme.skins = theme.read_skins(table("skins"), &mut reader);
        theme.colored = theme.read_skins(table("colored"), &mut reader);
        theme.read_images(table("images"), &mut reader);
        theme.read_accents(table("accents"), &mut reader);
        theme.read_colors(table("colors"), &mut reader);
        reader.mistakes.sort();
        theme.mistakes = reader.mistakes;
        theme
    }

    fn read_structure(&mut self, table: Option<&dyn TableLike>, reader: &mut Reader) {
        for (key, value, span) in values(table) {
            match (key.as_str(), value.as_str()) {
                ("second-language", value) => match is_language(value) {
                    true => self.structure.push(val("second-language", value)),
                    false => reader.mistake(span, format!("{key}: must be a language such as ja")),
                },
                ("second-language-for", value) => match second::is_choice(value) {
                    true => self.structure.push(val("second-language-for", value)),
                    false => {
                        reader.mistake(span, format!("{key}: must be such as title=lg menu=none"))
                    }
                },
                ("desktop-picture", value) => match is_drawn(value) {
                    true => self.drawn = Some(value.to_owned()),
                    false => reader.mistake(
                        span,
                        format!("{key}: only a picture such as drawn:bloom can be here"),
                    ),
                },
                ("scroll-arrows", "true") => self.structure.push(flag("scroll-arrows")),
                ("scroll-arrows", "false") => {}
                (name, value) => {
                    let result = is_size(&FRAMES, name, value);
                    match result.unwrap_or_else(|| is_one_of(&STRUCTURE, name, value)) {
                        Ok(()) => self.structure.push(val(name, value)),
                        Err(what) => reader.mistake(span, format!("{key}: {what}")),
                    }
                }
            }
        }
    }

    /// `[palette]` is for both schemes. If only one of them has a table of its own, there is only that one.
    fn read_palettes(&mut self, table: Option<&dyn TableLike>, reader: &mut Reader) {
        let own = |scheme: &str| table?.get(scheme)?.as_table_like();
        let both = read_palette(table, reader);
        let has_any = SCHEMES.iter().any(|s| own(s).is_some());
        for (i, scheme) in SCHEMES.into_iter().enumerate() {
            let own = own(scheme);
            if has_any && own.is_none() {
                continue;
            }
            let mut palette = both.clone();
            palette.extend(read_palette(own, reader));
            let span = own
                .and(table)
                .and_then(|t| t.get(scheme))
                .or_else(|| table?.iter().next().map(|(_, item)| item))
                .and_then(Item::span);
            for what in make_readable(&mut palette, i) {
                reader.mistake(span.clone(), format!("{scheme}: {what}"));
            }
            read_few(&mut palette, &[table, own], i, reader);
            self.palettes[i] = Some(palette);
        }
    }

    fn read_skins(
        &self,
        table: Option<&dyn TableLike>,
        reader: &mut Reader,
    ) -> Vec<(String, String)> {
        let mut all = Vec::new();
        for (key, value, span) in values(table) {
            let is_name = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
            if key.is_empty() || !key.chars().all(is_name) {
                reader.mistake(span, format!("“{key}” isn’t a valid name for a skin"));
                continue;
            }
            let (fine, wrong): (Vec<&str>, Vec<&str>) =
                value.split_whitespace().partition(|c| is_fine(&key, c));
            if !wrong.is_empty() {
                let wrong = wrong.join(" ");
                reader.mistake(span.clone(), format!("{key}: skins can’t contain {wrong}"));
            }
            if let Some((text, back)) = self.unreadable(&fine) {
                // Without it, ours counts.
                let what = "the contrast must be at least";
                reader.mistake(
                    span,
                    format!("{key}: {text} isn’t readable on {back}: {what} {INSIDE}"),
                );
                continue;
            }
            all.push((key, fine.join(" ")));
        }
        all
    }

    /// Images, and colors in skins that aren't of the palette, don't follow what someone has chosen. So there can be
    /// images for a combination or an accent color, in a folder with its ID, and skins for all but the first ones.
    pub fn choose(&mut self, colors: &str, accent: &str) {
        let of_accent = self.accents.iter().skip(1).find(|a| a.id == accent);
        let of_colors = self.colors.iter().skip(1).find(|c| c.id == colors);
        let id = of_accent.map(|a| &a.id).or(of_colors.map(|c| &c.id));
        if id.is_none() && !self.is_colored {
            return;
        }
        let own = self.folder.as_ref().zip(id).map(|(f, id)| f.join(id));
        for (name, classes) in std::mem::take(&mut self.colored) {
            match self.skins.iter_mut().find(|(n, _)| *n == name) {
                Some((_, old)) => *old = classes,
                None => self.skins.push((name, classes)),
            }
        }
        // Without files, there are no images.
        self.find_images(&own.unwrap_or_default());
    }

    /// The picture that the theme has for the desktop, if it wants one
    fn picture(&self) -> Option<String> {
        if byo_kit::props::get(&self.structure, "desktop-look") != Some("own") {
            return None;
        }
        if self.drawn.is_some() {
            return self.drawn.clone();
        }
        let folder = self.folder.as_ref()?.canonicalize().ok()?;
        let path = folder.join("wallpaper.jpg").canonicalize().ok()?;
        // A link could lead to something private.
        let is_fine = path.starts_with(&folder) && path.is_file();
        path.to_str().filter(|_| is_fine).map(str::to_owned)
    }

    /// Which skins have images. Those have to have classes, too, for as long as the images aren't there.
    fn read_images(&mut self, table: Option<&dyn TableLike>, reader: &mut Reader) {
        let Some(table) = table else {
            return;
        };
        let mut wrong = Vec::new();
        let line = |item: &Item| item.span().map_or(1, |s| reader.line(s.start));
        let mut all = images::read(table, line, |item, what| wrong.push((item.span(), what)));
        all.retain(|image| {
            let has_skin = self.skins.iter().any(|(name, _)| *name == image.skin);
            // That of a window is drawn before all that is in the window, so nothing is hidden.
            let is_frame = image.skin.starts_with("window-frame");
            let what = match has_skin {
                true if is_hollow(&image.skin) && !is_frame => {
                    "can’t have an image, as it is around something"
                }
                true => return true,
                false => "needs classes in [skins], too",
            };
            let span = table.get(&image.skin).and_then(Item::span);
            wrong.push((span, format!("{}: {what}", image.skin)));
            false
        });
        for (span, what) in wrong {
            reader.mistake(span, what);
        }
        self.images = all;
    }

    /// Look which files of images there are in the folder of the theme.
    fn find_images(&mut self, folder: &Path) {
        self.wrong_images.clear();
        for image in &mut self.images {
            if let Err(what) = image.find(folder) {
                let mistake = (image.line, format!("{}: {what}", image.skin));
                tracing::warn!("{}: {}", folder.display(), mistake.1);
                self.wrong_images.push(mistake);
            }
        }
    }

    /// Look for the picture that shows what the theme looks like: the one that it names, which is in its own folder,
    /// or that of one of ours in `previews`, next to all themes. Call it after [`Self::find_images`].
    fn find_preview(&mut self, id: &str, previews: &Path) {
        self.preview_props.clear();
        let found = match &self.preview {
            Some((name, line)) => {
                let found = match &self.folder {
                    Some(folder) => images::picture(folder, name),
                    None => Ok(None),
                };
                let found = found.and_then(|f| f.ok_or(format!("there is no {name}")));
                found.map(Some).map_err(|what| (*line, what))
            }
            None => images::picture(previews, &format!("{id}.png")).map_err(|what| (0, what)),
        };
        match found {
            Ok(Some((path, version))) => {
                self.preview_props = vec![
                    val("preview", path),
                    val("preview-version", version.to_string()),
                ];
            }
            Ok(None) => {}
            Err((line, what)) => {
                tracing::warn!("the preview of {id}: {what}");
                // Without a line, it isn't about the file of the theme.
                if line > 0 {
                    self.wrong_images.push((line, format!("preview: {what}")));
                }
            }
        }
    }

    /// One with which something can't be read is left out.
    fn read_accents(&mut self, table: Option<&dyn TableLike>, reader: &mut Reader) {
        let all = table.into_iter().flat_map(|t| t.iter());
        for (id, item) in all.take(MOST_ACCENTS) {
            let own = item.as_table_like();
            let Some(own) = own.filter(|_| is_id(id)) else {
                let what = "must look like this: berry = { accent = \"#c04060\" }";
                reader.mistake(item.span(), format!("{id}: {what}"));
                continue;
            };
            let name = own.get("name").and_then(Item::as_str).unwrap_or(id);
            let mut accent = Accent {
                id: id.to_owned(),
                name: clean_name(name),
                shown: own.get("shown").and_then(Item::as_str).map(str::to_owned),
                ..Accent::default()
            };
            let both = read_colors(Some(own), reader);
            let mut wrong = Vec::new();
            for (i, scheme) in SCHEMES.into_iter().enumerate() {
                let Some(usual) = &self.palettes[i] else {
                    continue;
                };
                let mut palette = usual.clone();
                let of_scheme = own.get(scheme).and_then(Item::as_table_like);
                let mut new = both.clone();
                new.extend(read_colors(of_scheme, reader));
                if new.contains_key("accent") {
                    palette.retain(|key, _| !OF_ACCENT.contains(&without_few(key)));
                }
                accent.own[i] = new.clone();
                palette.extend(new);
                wrong.extend(make_readable(&mut palette, i));
                if !palette.contains_key("accent") {
                    wrong.push("missing `accent`".into());
                }
                accent.palettes[i] = Some(palette);
            }
            let look = Self {
                palettes: accent.palettes.clone(),
                ..Self::default()
            };
            for (skin, classes) in &self.skins {
                let classes: Vec<&str> = classes.split_whitespace().collect();
                let found = look.unreadable(&classes);
                wrong.extend(found.map(|(a, b)| format!("{a} isn’t readable on {b} in {skin}")));
            }
            if wrong.is_empty() {
                self.accents.push(accent);
            }
            for what in wrong {
                reader.mistake(item.span(), format!("{id}: {what}"));
            }
        }
    }

    /// What can't be read with one of these is made readable when it is chosen.
    fn read_colors(&mut self, table: Option<&dyn TableLike>, reader: &mut Reader) {
        let mut all = table.into_iter().flat_map(|t| t.iter()).peekable();
        if let Some((_, item)) = all.peek()
            && self.only_scheme().is_none()
        {
            let what = "colors: only for themes with one of palette.light and palette.dark";
            return reader.mistake(item.span(), what.into());
        }
        for (id, item) in all.take(MOST_COLORS) {
            let Some(table) = item.as_table_like().filter(|_| is_id(id)) else {
                let what = "must look like this: sand = { face = \"#d5ccbb\" }";
                reader.mistake(item.span(), format!("{id}: {what}"));
                continue;
            };
            let name = table.get("name").and_then(Item::as_str).unwrap_or(id);
            let mut own = Palette::new();
            for (key, value, span) in values(Some(table)) {
                match colors::check(&key, &value) {
                    _ if key == "name" => {}
                    Ok(()) => drop(own.insert(key, value)),
                    Err(what) => reader.mistake(span, format!("{key}: {what}")),
                }
            }
            self.colors.push(Combination {
                id: id.to_owned(),
                name: clean_name(name),
                own,
            });
        }
    }

    /// The color of a class such as `bg-accent`, if it is a plain one that is known here
    fn color_of(&self, name: &str, scheme: usize) -> Option<[u8; 4]> {
        let inner = name.strip_prefix('[').and_then(|n| n.strip_suffix(']'));
        let found = match (name, inner) {
            (_, Some(inner)) => color(inner),
            ("white", _) => color("#ffffff"),
            ("black", _) => color("#000000"),
            _ => {
                let none = Palette::new();
                let own = self.palettes[scheme].as_ref();
                known(own.unwrap_or(&none), name, scheme)
            }
        };
        found.filter(|c| c[3] == 255)
    }

    /// The text and the background of a skin that says both, if one can't tell them apart
    fn unreadable<'a>(&self, classes: &[&'a str]) -> Option<(&'a str, &'a str)> {
        (0..SCHEMES.len()).find_map(|scheme| {
            let (mut text, mut back) = (None, None);
            // Those that come last count.
            for class in classes {
                let class = match class.split_once(':') {
                    None => *class,
                    Some((variant, rest)) if variant == SCHEMES[scheme] => rest,
                    Some(_) => continue,
                };
                if let Some(name) = class.strip_prefix("inside-fg-") {
                    text = Some(match name {
                        "normal" => "fg",
                        name => name,
                    });
                } else if let Some(name) = class.strip_prefix("bg-") {
                    back = Some(name);
                }
            }
            let (text, back) = (text?, back?);
            let of = |name| self.color_of(name, scheme);
            let is_bad = self.has(scheme) && contrast(of(text)?, of(back)?) < INSIDE;
            is_bad.then_some((text, back))
        })
    }

    // -- Combinations of colors ------------------------------------------------------------------

    /// The place of the only palette, if there is one
    fn only_scheme(&self) -> Option<usize> {
        match &self.palettes {
            [Some(_), None] => Some(0),
            [None, Some(_)] => Some(1),
            _ => None,
        }
    }

    /// The name and the colors of what someone has chosen: the ID of a combination, or the colors themselves.
    /// `None` if that is what the theme has anyway.
    fn chosen(&self, value: &str) -> Option<(String, Palette)> {
        let ready = self.colors.iter().find(|c| c.id == value);
        let (name, own) = match (ready, colors::parse(value)) {
            (Some(ready), _) => (ready.name.clone(), ready.own.clone()),
            (None, own) if own.is_empty() => {
                let first = self.colors.first()?;
                (first.name.clone(), first.own.clone())
            }
            (None, own) => (tr!("Custom").into(), own),
        };
        (!own.is_empty()).then_some((name, own))
    }

    /// The only palette with other colors, what followed from them, and whether it is for the light or the dark now
    fn colored(&self, own: &Palette) -> Option<(Palette, Faces, usize)> {
        let scheme = self.only_scheme()?;
        let base = self.palettes[scheme].as_ref()?;
        let (mut palette, faces) = colors::derive(base, own, scheme);
        // It can also be what the theme has anyway.
        if palette != *base {
            forget_few(&mut palette);
        }
        let [text, face] = ["fg", "surface"].map(|name| known(&palette, name, scheme));
        let black = [0, 0, 0, 255];
        let is_dark = contrast(text?, black) > contrast(face?, black);
        Some((palette, faces, usize::from(is_dark)))
    }

    /// The whole theme with the colors that someone has chosen. `None` if it stays as it is.
    pub fn with_colors(&self, value: &str) -> Option<Self> {
        let (name, own) = self.chosen(value).filter(|_| !self.colors.is_empty())?;
        let (derived, faces, scheme) = self.colored(&own)?;
        let old = self.only_scheme()?;
        let base = self.palettes[old].as_ref()?;
        let place = |mut palette: Palette| {
            colors::settle(&mut palette, base, scheme);
            let mut all = [None, None];
            all[scheme] = Some(palette);
            all
        };
        let mut new = Self {
            palettes: place(derived.clone()),
            is_colored: true,
            ..self.clone()
        };
        for accent in &mut new.accents {
            let own = &accent.own[old];
            let mut palette = derived.clone();
            if own.contains_key("accent") {
                colors::forget_accent(&mut palette);
            }
            palette.extend(own.clone());
            if own.is_empty() {
                accent.name.clone_from(&name);
            }
            accent.palettes = place(palette);
        }
        // Until someone chooses one, it is the color of the combination.
        if self.accents.first().is_some_and(|a| !a.own[old].is_empty()) {
            let first = Accent {
                id: "combination".into(),
                name,
                palettes: new.palettes.clone(),
                ..Accent::default()
            };
            new.accents.insert(0, first);
        }
        let palette = new.palettes[scheme].clone()?;
        for i in 0..new.skins.len() {
            let mut classes = colors::skin(&new.skins[i].1, &faces, &palette);
            let parts: Vec<&str> = classes.iter().map(String::as_str).collect();
            let back = new.unreadable(&parts).map(|(_, back)| back);
            if let Some(back) = back.and_then(|back| new.color_of(back, scheme)) {
                let ink = match colors::black_or_white(back)[0] {
                    0 => "black",
                    _ => "white",
                };
                classes.retain(|c| !c.starts_with("inside-fg-"));
                classes.push(format!("inside-fg-{ink}"));
            }
            new.skins[i].1 = classes.join(" ");
        }
        Some(new)
    }

    /// The object that says what there is to choose, see `SETTINGS.md`. `chosen` is what someone has chosen, and
    /// `saved` has a line for each combination of their own.
    pub fn listed_with(&self, id: &str, accent: &str, chosen: &str, saved: &str) -> Object {
        let colored = self.with_colors(chosen);
        let (object, mut props) = colored.as_ref().unwrap_or(self).listed(id, accent);
        if self.colors.is_empty() {
            return (object, props);
        }
        let line = |id: &str, own: &Palette, name: &str| {
            let (mut palette, _, scheme) = self.colored(own)?;
            let base = self.palettes[self.only_scheme()?].as_ref()?;
            colors::settle(&mut palette, base, scheme);
            Some(format!("{id} {} {name}", colors::shown(&palette, scheme)))
        };
        let ready = self.colors.iter();
        let mut lines: Vec<String> = ready.filter_map(|c| line(&c.id, &c.own, &c.name)).collect();
        let mut now = self.colors.iter().find(|c| c.id == chosen);
        let mut own_now = None;
        for (i, text) in saved.lines().enumerate() {
            let Some((name, text)) = text.rsplit_once(": ") else {
                continue;
            };
            let own = colors::parse(text);
            let id = format!("saved:{i}");
            lines.extend(line(&id, &own, &clean_name(name)));
            if text == chosen {
                own_now = Some(id);
            }
        }
        if now.is_none() && own_now.is_none() {
            match colors::parse(chosen).is_empty() {
                true => now = self.colors.first(),
                false => own_now = Some("custom".into()),
            }
        }
        let now = own_now.or(now.map(|c| c.id.clone()));
        props.push(val("colors", lines.join("\n")));
        props.push(val("colors-now", now.unwrap_or_default()));
        let own = self.chosen(chosen).map(|(_, own)| own).unwrap_or_default();
        if let Some(shown) = line("now", &own, "") {
            let shown = shown.trim().trim_start_matches("now ");
            props.push(val("colors-shown", shown));
        }
        if !saved.is_empty() {
            props.push(val("saved-colors", saved));
        }
        (object, props)
    }

    // -- What others get -------------------------------------------------------------------------

    fn has(&self, scheme: usize) -> bool {
        // A file without anything that counts changes nothing.
        self.palettes[scheme].is_some() || self.palettes.iter().all(Option::is_none)
    }

    /// What counts with an accent color. If there is none with that ID, it is the first one.
    fn palettes(&self, accent: &str) -> &[Option<Palette>; 2] {
        let chosen = self.accents.iter().find(|a| a.id == accent);
        let chosen = chosen.or(self.accents.first());
        chosen.map_or(&self.palettes, |a| &a.palettes)
    }

    /// Which schemes there are, such as `light dark`
    fn schemes(&self) -> String {
        let all = SCHEMES.iter().enumerate().filter(|(i, _)| self.has(*i));
        all.map(|(_, s)| *s).collect::<Vec<_>>().join(" ")
    }

    /// Change the props of `appearance`. What people have chosen themselves (`own`) counts more than how things
    /// are made here. Text size, contrast and so on are only theirs.
    pub fn apply(&self, props: &mut Vec<Prop>, own: &[String]) {
        for prop in self.structure.iter().filter(|p| p.key() != APP_ACCENTS) {
            if !own.iter().any(|key| key == prop.key()) {
                // Something can be built in.
                props.retain(|p| p.key() != prop.key());
                props.push(prop.clone());
            }
        }
        // Someone can want something else on the desktop.
        if byo_kit::props::get(props, "desktop-look") == Some("own") {
            props.extend(self.picture().map(|path| val("desktop-picture", path)));
        }
        let is_dark = byo_kit::props::get(props, "color-scheme") != Some("light");
        let mut scheme = usize::from(is_dark);
        if !self.has(scheme) {
            scheme = 1 - scheme;
        }
        let chosen = byo_kit::props::get(props, "theme-accent").unwrap_or_default();
        let palette = self.palettes(chosen)[scheme].as_ref();
        let told = TOLD.into_iter();
        let told = told.filter_map(|key| Some(val(key, &**palette?.get(key)?)));
        props.extend(told);
        let accent = palette.and_then(|p| p.get("accent")).map(String::as_str);
        for (key, value) in [("color-scheme", Some(SCHEMES[scheme])), ("accent", accent)] {
            let Some(value) = value else {
                continue;
            };
            let new = val(key, value);
            match props.iter_mut().find(|p| p.key() == key) {
                Some(old) => *old = new,
                None => props.push(new),
            }
        }
    }

    /// `skin` and `palette` objects. `accent` is the ID of the one that is chosen.
    pub fn objects(&self, accent: &str, has_contrast: bool) -> Vec<Object> {
        let skins = self.skin_objects();
        let palettes = self.palette_objects(self.palettes(accent), has_contrast);
        skins.chain(palettes).collect()
    }

    fn skin_objects(&self) -> impl Iterator<Item = Object> {
        self.skins.iter().map(|(name, class)| {
            let mut props = vec![val("name", &**name), val("class", &**class)];
            let image = self.images.iter().find(|i| i.skin == *name);
            props.extend(image.into_iter().flat_map(|i| i.props.iter().cloned()));
            (("skin", format!("skin-{name}")), props)
        })
    }

    fn palette_objects(&self, palettes: &[Option<Palette>; 2], has_contrast: bool) -> Vec<Object> {
        let palettes = SCHEMES.into_iter().zip(palettes);
        let palettes = palettes.filter_map(|(scheme, palette)| {
            let mut props = vec![val("color-scheme", scheme)];
            let palette = palette.as_ref()?;
            let is_strong = |key: &str| has_contrast && LESS_CONTRAST.contains(&key);
            for (key, value) in palette {
                // Ours may not fit to the colors that someone has chosen.
                let value = match (is_strong(key), self.is_colored) {
                    (false, _) => Some(value),
                    (true, true) => palette.get("fg"),
                    (true, false) => None,
                };
                props.extend(value.map(|value| val(key, &**value)));
            }
            Some((("palette", format!("palette-{scheme}")), props))
        });
        palettes.collect()
    }

    /// Whether everyone has the accent color that someone has chosen, and not just the first one of the theme, or
    /// `None` if it has no color for that
    pub fn has_chosen_accent(&self, accent: &str) -> Option<bool> {
        if !self.accents.is_empty() {
            return Some(self.accents.iter().any(|a| a.id == accent));
        }
        let has_own = self
            .palettes
            .iter()
            .flatten()
            .any(|p| p.contains_key("accent"));
        has_own.then_some(true)
    }

    /// Whether apps have the same accent color as everything else, unless people want something else. So it is without
    /// a theme, and with those that don't say.
    pub fn has_one_accent(&self) -> bool {
        byo_kit::props::get(&self.structure, APP_ACCENTS) != Some("multicolor")
    }

    /// What is different with each of the accents, for apps that have one of their own: the palettes, and also skins and
    /// images. `shown` is the same theme as it is now, after [`Self::choose`].
    pub fn accent_objects(&self, shown: &Self, has_contrast: bool) -> Vec<Object> {
        let usual: Vec<_> = shown.skin_objects().collect();
        let mut all = Vec::new();
        for accent in &self.accents {
            let Some(color) = accent
                .palettes
                .iter()
                .flatten()
                .find_map(|p| p.get("accent"))
            else {
                continue;
            };
            let mut own = self.clone();
            own.choose("", &accent.id);
            let mut skins: Vec<_> = own.skin_objects().collect();
            skins.retain(|skin| !usual.contains(skin));
            let palettes = self.palette_objects(&accent.palettes, has_contrast);
            for ((kind, id), mut props) in palettes.into_iter().chain(skins) {
                props.push(val("for-accent", &**color));
                all.push(((kind, format!("{id}-{}", accent.id)), props));
            }
        }
        all
    }

    /// For those who let people choose one, and its accent color
    pub fn listed(&self, id: &str, accent: &str) -> Object {
        let name = if self.name.is_empty() { id } else { &self.name };
        let mut props = vec![
            val("theme", id),
            val("name", name),
            val("schemes", self.schemes()),
        ];
        if let Some(palette) = self.palettes(accent).iter().flatten().next() {
            let shown = PREVIEW.iter().filter_map(|k| Some((*k, palette.get(*k)?)));
            props.extend(shown.map(|(key, value)| val(key, &**value)));
        }
        props.extend(self.preview_props.iter().cloned());
        // For pictures of what it does, also where it isn't what counts
        props.extend(self.picture().map(|path| val("wallpaper", path)));
        let structure = self.structure.iter();
        props.extend(structure.filter(|p| CHOICES.contains(&p.key())).cloned());
        let accents = self.accents.iter().filter_map(|a| {
            let palette = a.palettes.iter().flatten().next()?;
            let shown = a.shown.as_ref().and_then(|name| palette.get(name));
            let color = shown.or_else(|| palette.get("accent"))?;
            Some(format!("{} {color} {}", a.id, a.name))
        });
        let accents: Vec<_> = accents.collect();
        if !accents.is_empty() {
            props.push(val("accents", accents.join("\n")));
        }
        if !self.mistakes.is_empty() || !self.wrong_images.is_empty() {
            let line = |(line, what): &Mistake| format!("Line {line}: {what}");
            let all = self.mistakes.iter().chain(&self.wrong_images);
            let all: Vec<_> = all.map(line).collect();
            props.push(val("mistakes", all.join("\n")));
        }
        (("desktop-theme", format!("theme-{id}")), props)
    }
}

// -- What skins can have -------------------------------------------------------------------------

/// What a class can depend on
const VARIANTS: [&str; 12] = [
    "light",
    "dark",
    "multicolor",
    "contrast-more",
    "few-colors",
    "no-grays",
    "mono",
    "gray",
    "motion-reduce",
    "motion-safe",
    "ltr",
    "rtl",
];

/// Only looks: whatever comes after them, nothing is hidden or somewhere else.
const LOOKS: [&str; 28] = [
    "pulldown-sign",
    "bg-",
    "rounded-",
    "edge-",
    "matter-",
    "bloom-",
    "shadow-",
    "inset-shadow-",
    "from-",
    "via-",
    "to-",
    "font-",
    "bubble-",
    "relief-",
    "mirror-",
    "film-",
    "bevel-",
    "refraction-",
    "ripple-",
    "splash-",
    "glass",
    "emerge-",
    "backdrop-blur",
    "backdrop-saturate-",
    "transition-",
    "duration-",
    "ease-",
    "outline-",
];

const WORDS_ALONE: [&str; 16] = [
    "rounded",
    "shadow",
    "border",
    "ring",
    "bubble",
    "ripple",
    "splash",
    "transition",
    "underline",
    "no-underline",
    "italic",
    "not-italic",
    "text-shadow",
    "text-left",
    "text-center",
    "-translate-y-px",
];

/// Those that have only a little in them that someone could miss, so they can be small
const SMALL: [&str; 30] = [
    "dial-",
    "spinner-",
    "status-light",
    "pulldown-sign",
    "form-separator",
    "scroll-",
    "slider-",
    "progress-",
    "dock-dot",
    "titlebar-menu-sign",
    "switch",
    "checkbox",
    "radio",
    "window-button",
    "window-menu-sign",
    "separator",
    "menu-separator",
    "select-sign",
    "select-button",
    "row-sign",
    "menu-arrow",
    "tab-left",
    "tab-right",
    "stepper",
    "segmented-line",
    "caret",
    "toolbar-separator",
    "handle",
    "resize",
    "dot",
];

/// Heights that have a name
const HEIGHTS: [&str; 7] = [
    "control",
    "control-sm",
    "control-lg",
    "control-xl",
    "item",
    "check",
    "track",
];

/// Something in these could be cut off if they had a size.
const AROUND: [&str; 15] = [
    "window",
    "sheet",
    "alert",
    "card",
    "group",
    "list",
    "menu",
    "tooltip",
    "launcher",
    "dock",
    "taskbar",
    "start-button",
    "permission",
    "lock",
    "tab-view",
];

/// These are around something, and on top of it. A background would hide that, and so would a shadow, which
/// is drawn below all of the frame.
const HOLLOW: [&str; 2] = ["window-frame", "overview-ring"];

/// Whether a skin is on top of what it is around. What is behind a window that fills something isn't, and the marks at
/// the corners are only small.
fn is_hollow(skin: &str) -> bool {
    let is_other = skin == "window-frame-filled" || skin.starts_with("window-frame-mark");
    !is_other && HOLLOW.iter().any(|h| skin.starts_with(h))
}

/// What is only at the edge of something
const AT_THE_EDGE: [&str; 9] = [
    "border",
    "edge-",
    "ring",
    "rounded",
    "opacity-",
    "transition",
    "duration-",
    "ease-",
    "outline-",
];

/// The frame of a window can also have these. It is drawn before all that is in the window, so they are only behind
/// that.
const OF_GLASS: [&str; 4] = ["matter-", "glass", "backdrop-blur", "backdrop-saturate-"];

/// The pixels of `4`, `px` or `[4px]`
fn pixels(value: &str) -> Option<f64> {
    if value == "px" {
        return Some(1.0);
    }
    let inner = value.strip_prefix('[').and_then(|v| v.strip_suffix(']'));
    let pixels = match inner {
        Some(inner) => inner.strip_suffix("px").unwrap_or(inner).parse().ok()?,
        None => value.parse::<f64>().ok()? * 4.0,
    };
    Some(pixels).filter(|p: &f64| p.is_finite())
}

/// Whether text with this color can be seen, wherever that is
fn is_text_color(value: &str) -> bool {
    let (name, alpha) = value.split_once('/').unwrap_or((value, "100"));
    if !alpha
        .parse()
        .is_ok_and(|a: f64| (40.0..=100.0).contains(&a))
    {
        return false;
    }
    match name.strip_prefix('[').and_then(|n| n.strip_suffix(']')) {
        Some(inner) => color(inner).is_some_and(|c| c[3] >= 102),
        None => name.starts_with(|c: char| c.is_ascii_alphabetic()) && name != "transparent",
    }
}

/// Whether the shadow of a text or a sign is next to it: `none`, a color, or one such as `[1px_1px_0_white]`. Far
/// away, or large, it could look as if something else was there.
fn is_shade(value: &str) -> bool {
    let Some(inner) = value.strip_prefix('[') else {
        return value.starts_with(|c: char| c.is_ascii_alphabetic());
    };
    let Some(inner) = inner.strip_suffix(']') else {
        return false;
    };
    let mut lengths = 0;
    let mut colors = 0;
    for word in inner.split('_') {
        let number = word.strip_suffix("px").unwrap_or(word).parse::<f64>();
        match number {
            Ok(length) if length.abs() <= 4.0 => lengths += 1,
            Ok(_) => return false,
            Err(_) if word.starts_with('#') => {
                if color(word).is_none() {
                    return false;
                }
                colors += 1;
            }
            Err(_) if word.starts_with(|c: char| c.is_ascii_alphabetic()) && word != "inset" => {
                colors += 1;
            }
            Err(_) => return false,
        }
    }
    (2..=3).contains(&lengths) && colors <= 1
}

/// Whether a skin can have a class. Themes are only about how something looks: they can't hide it, put it somewhere
/// else, or make it so small that nobody sees it. What permission prompts ask has to stay what they ask.
fn is_fine(skin: &str, class: &str) -> bool {
    // What is in it knows about that, so nothing is lost.
    if skin == "sidebar" && class == "pt-safe" {
        return true;
    }
    // Arrows point to the other side then.
    if class == "rtl:rotate-180" {
        return SMALL.iter().any(|s| skin.starts_with(s));
    }
    let mut class = class;
    // Values in brackets have no colon.
    while let Some((variant, rest)) = class.split_once(':') {
        if !VARIANTS.contains(&variant) {
            return false;
        }
        class = rest;
    }
    if class.contains("url(") || class.contains('$') {
        return false;
    }
    let is_glass =
        skin.starts_with("window-frame") && OF_GLASS.iter().any(|g| class.starts_with(g));
    if is_hollow(skin) && !is_glass && !AT_THE_EDGE.iter().any(|e| class.starts_with(e)) {
        return false;
    }
    if let Some(value) = class.strip_prefix("inside-fg-") {
        return matches!(value, "normal" | "inherit") || is_text_color(value);
    }
    if WORDS_ALONE.contains(&class) || LOOKS.iter().any(|l| class.starts_with(l)) {
        return true;
    }
    if let Some(value) = class.strip_prefix("text-shadow-") {
        return is_shade(value);
    }
    if let Some(value) = class.strip_prefix("drop-shadow-") {
        // Nothing would be left of `inset` ones and so on, so only those in brackets have to be right.
        return value == "none" || value.starts_with('[') && is_shade(value);
    }
    if let Some(value) = class.strip_prefix("text-") {
        let is_size = matches!(value, "xs" | "sm" | "base" | "lg" | "xl");
        return is_size || is_text_color(value);
    }
    if let Some(value) = class.strip_prefix("opacity-") {
        return value
            .parse()
            .is_ok_and(|o: f64| (40.0..=100.0).contains(&o));
    }
    if let Some(value) = class.strip_prefix("translate-x-") {
        return matches!(value, "px" | "[1px]" | "0");
    }
    if let Some(value) = class.strip_prefix("translate-y-") {
        return matches!(value, "px" | "[1px]" | "0");
    }
    let is_small = SMALL.iter().any(|s| skin.starts_with(s));
    // Signs are made of lines that are turned, and the knob of a slider is around its line. The button in a
    // `select` can be as high as that.
    let turns = [
        "rotate-45",
        "-rotate-45",
        "rotate-0",
        "h-auto",
        "self-stretch",
    ];
    if is_small && turns.contains(&class) {
        return true;
    }
    if is_small && let Some(rest) = class.strip_prefix("-m") {
        let value = rest.split_once('-').map(|(_, value)| value);
        return value
            .and_then(pixels)
            .is_some_and(|p| (0.0..=16.0).contains(&p));
    }
    if let Some(value) = class
        .strip_prefix("border-")
        .or_else(|| class.strip_prefix("ring-"))
    {
        let width = match value.split_once('-') {
            Some(("t" | "r" | "b" | "l" | "s" | "e" | "x" | "y", width)) => width,
            _ => value,
        };
        // Other values are colors, or `t` alone.
        let width = match width.strip_prefix("[#") {
            Some(_) => None,
            // These are in pixels, not in steps of 4.
            None => pixels(width).map(|p| if width.starts_with('[') { p } else { p / 4.0 }),
        };
        return width.is_none_or(|w| (0.0..=4.0).contains(&w));
    }
    is_fine_size(skin, class)
}

/// Paddings, margins, heights and so on
fn is_fine_size(skin: &str, class: &str) -> bool {
    let (root, value) = match class.strip_prefix("min-").or(class.strip_prefix("gap-")) {
        Some(rest) if class.starts_with("gap-") => {
            let value = rest.strip_prefix("x-").or(rest.strip_prefix("y-"));
            ("gap", value.unwrap_or(rest))
        }
        Some(rest) => rest.split_once('-').unwrap_or_default(),
        None => class.split_once('-').unwrap_or_default(),
    };
    let is_small = SMALL.iter().any(|s| skin.starts_with(s));
    let is_around = AROUND.iter().any(|s| skin.starts_with(s)) && !is_small;
    match root {
        "p" | "px" | "py" | "pt" | "pr" | "pb" | "pl" | "ps" | "pe" | "gap" | "m" | "mx" | "my"
        | "mt" | "mr" | "mb" | "ml" | "ms" | "me" => match pixels(value) {
            // There can be more next to a title, which takes less if there is no space.
            Some(pixels) if skin.starts_with("titlebar-bubble") => (0.0..=64.0).contains(&pixels),
            Some(pixels) => (0.0..=16.0).contains(&pixels),
            None => matches!(value, "control" | "field" | "item" | "menu" | "group"),
        },
        "h" | "w" | "size" if is_around => false,
        "h" | "w" | "size" => match pixels(value) {
            Some(pixels) if is_small => (1.0..=48.0).contains(&pixels),
            Some(pixels) => root == "h" && (16.0..=48.0).contains(&pixels),
            None if value == "full" => is_small,
            None => (is_small || root == "h") && HEIGHTS.contains(&value),
        },
        _ => false,
    }
}

// -- Files ---------------------------------------------------------------------------------------

/// Where the look of the platform is in a folder with data. `byo-native` puts it there.
const PLATFORM: &str = "byo-os/looks/platform.toml";

/// All themes that there are, by their IDs: the names of their files
#[derive(Default)]
pub struct Themes {
    /// Those of the person are in the first one.
    folders: Vec<PathBuf>,
    /// Folders with images of themes that are somewhere else
    pictures: Vec<PathBuf>,
    all: BTreeMap<String, (String, Theme)>,
    /// What there is to say about our own look, which isn't in a file: only what it looks like
    standard: Vec<Prop>,
    /// The look of the platform that an app runs on without our desktop. Nobody chooses that one.
    platform: Option<Theme>,
}

impl Themes {
    pub fn new(folders: Vec<PathBuf>) -> Self {
        let mut themes = Self {
            folders,
            pictures: Self::folders_of_pictures(),
            all: BTreeMap::new(),
            standard: Vec::new(),
            platform: None,
        };
        themes.read();
        themes.platform = byo_kit::types::data_folders()
            .into_iter()
            .rev()
            .find_map(|f| read_theme(&f.join(PLATFORM), None))
            .map(|(_, theme)| theme);
        themes
    }

    /// Where images are that aren't next to their themes, as they are fetched: those of `assets/nudge/fetch.sh`
    fn folders_of_pictures() -> Vec<PathBuf> {
        let data = byo_kit::types::data_folders().into_iter().rev();
        let all = data.map(|f| f.join("byo-os/theme-images"));
        all.filter(|f| f.is_dir()).collect()
    }

    pub fn usual_folders() -> Vec<PathBuf> {
        let program = std::env::current_exe().and_then(|p| p.canonicalize());
        let program = program.unwrap_or_default();
        // Where this was built
        let built = program.ancestors().map(|f| f.join("assets/themes"));
        let data = byo_kit::types::data_folders().into_iter().rev();
        let mut all: Vec<PathBuf> = data.map(|f| f.join("byo-os/themes")).collect();
        for folder in built {
            if folder.is_dir() && !all.contains(&folder) {
                all.push(folder);
            }
        }
        all
    }

    pub fn folders(&self) -> &[PathBuf] {
        &self.folders
    }

    /// Look again which there are, and what is in them.
    pub fn read(&mut self) {
        let mut old = std::mem::take(&mut self.all);
        for folder in &self.folders {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = entry.path();
                let is_theme = path.extension().is_some_and(|e| e == "toml");
                let id = path.file_stem().and_then(|n| n.to_str());
                let is_id = |id: &&str| {
                    let is_good = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
                    !id.is_empty() && id.len() <= 64 && id.chars().all(is_good)
                };
                let Some(id) = id.filter(is_id).filter(|_| is_theme) else {
                    continue;
                };
                if self.all.contains_key(id) {
                    continue;
                }
                let Some((text, mut theme)) = read_theme(&path, old.remove(id)) else {
                    continue;
                };
                let near = folder.join(id);
                theme.folder = match near.is_dir() {
                    true => Some(near),
                    false => self
                        .pictures
                        .iter()
                        .map(|f| f.join(id))
                        .find(|f| f.is_dir()),
                };
                let from = theme.folder.clone().unwrap_or_default();
                theme.find_images(&from);
                theme.find_preview(id, &folder.join(PREVIEWS));
                self.all.insert(id.to_owned(), (text, theme));
            }
        }
        let mut folders = self.folders.iter().map(|f| f.join(PREVIEWS));
        let standard = folders.find_map(|f| previews_of_ours(&f));
        self.standard = standard.unwrap_or_default();
    }

    /// The object about our own look, if there are pictures of it
    pub fn standard(&self) -> Option<Object> {
        let object = ("desktop-theme", "standard".to_owned());
        (!self.standard.is_empty()).then(|| (object, self.standard.clone()))
    }

    /// The look of the platform, with what it says itself about how it is now, in the props of `native-widgets`
    pub fn platform(&self, around: &[Prop]) -> Option<Theme> {
        let mut theme = self.platform.clone()?;
        // Any that is installed there, for both
        let icons = byo_kit::props::get(around, "icon-theme");
        if let Some(icons) =
            icons.filter(|i| !i.is_empty() && !i.contains('/') && !i.starts_with('.'))
        {
            let all = ["icon-theme", "symbol-theme"];
            theme.structure.retain(|p| !all.contains(&p.key()));
            theme.structure.extend(all.map(|key| val(key, icons)));
        }
        let scheme = byo_kit::props::get(around, "color-scheme");
        for (name, palette) in SCHEMES.into_iter().zip(&mut theme.palettes) {
            let Some(palette) = palette else {
                continue;
            };
            for prop in around {
                // Its colors are only those of the scheme that it has now.
                let is_of_both = !COLORS.contains(&prop.key());
                // Most only say it in `appearance`, where people could have chosen it.
                let has_accent = palette.contains_key("accent");
                if let Prop::Value { key, value } = prop
                    && (**key != *"accent" || has_accent)
                    && (is_of_both || scheme == Some(name))
                    && check(key, value).is_ok()
                {
                    palette.insert(key.to_string(), value.to_string());
                }
            }
        }
        Some(theme)
    }

    pub fn get(&self, id: &str) -> Option<&Theme> {
        self.all.get(id).map(|(_, theme)| theme)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Theme)> {
        self.all.iter().map(|(id, (_, theme))| (id.as_str(), theme))
    }
}

/// A theme from a file, with the text there. `old` is what it was before, and stays if the text is the same.
fn read_theme(path: &Path, old: Option<(String, Theme)>) -> Option<(String, Theme)> {
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= MOST) {
        return None;
    }
    let text = std::fs::read_to_string(path);
    let text = text.inspect_err(|e| tracing::warn!("{}: {e}", path.display()));
    let text = text.ok()?;
    let known = old.filter(|(old, _)| *old == text);
    Some(known.unwrap_or_else(|| {
        let theme = Theme::read(&text);
        for (line, what) in &theme.mistakes {
            tracing::warn!("{}:{line}: {what}", path.display());
        }
        (text, theme)
    }))
}

/// Pictures of our own look, in light and dark
fn previews_of_ours(folder: &Path) -> Option<Vec<Prop>> {
    let of = |scheme: &str| images::picture(folder, &format!("default-{scheme}.png")).ok()?;
    let (light, version) = of("light")?;
    let mut props = vec![flag("standard"), val("preview", light)];
    let mut newest = version;
    if let Some((dark, version)) = of("dark") {
        props.push(val("preview-dark", dark));
        newest = newest.max(version);
    }
    props.push(val("preview-version", newest.to_string()));
    Some(props)
}

/// What a theme is called now, for those who chose it when it had another name
pub fn renamed(id: &str) -> Option<&'static str> {
    match id {
        "ninety-eight" => Some("redmond-classic"),
        "platinum" => Some("cupertino-classic"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_of_platforms() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../platforms");
        let all = std::fs::read_dir(folder).unwrap().flatten();
        let all = all.filter(|e| e.path().join("look.toml").is_file());
        let names: Vec<String> = all.map(|e| e.file_name().into_string().unwrap()).collect();
        assert!(names.len() >= 7, "{names:?}");
        for name in names {
            let path = format!("{folder}/{name}/look.toml");
            let (_, theme) = read_theme(Path::new(&path), None).unwrap();
            assert!(theme.mistakes.is_empty(), "{name}: {:?}", theme.mistakes);
            let themes = Themes {
                platform: Some(theme),
                ..Themes::default()
            };
            let around = [
                val("color-scheme", "dark"),
                val("theme", "platform"),
                val("surface", "#123456"),
                val("accent", "#654321"),
                val("font", "Cantarell"),
                val("types", "button"),
                val("icon-theme", "Papirus"),
            ];
            let shown = themes.platform(&around).unwrap();
            let mut props = vec![val("icon-theme", "Nudge"), val("symbol-theme", "Nudge")];
            shown.apply(&mut props, &["icon-theme".to_owned()]);
            let get = |key: &str| byo_kit::props::get(&props, key);
            assert_eq!(get("icon-theme"), Some("Nudge"), "someone has chosen that");
            assert_eq!(get("symbol-theme"), Some("Papirus"));
            let [light, dark] = shown.palettes.map(Option::unwrap);
            assert_eq!(dark["surface"], "#123456");
            assert_ne!(light["surface"], "#123456");
            // That of the theme counts more than the one in `appearance`, so it can't stay as it was.
            assert!(dark.get("accent").is_none_or(|a| a == "#654321"), "{name}");
            assert_eq!(
                (&*light["font"], &*dark["font"]),
                ("Cantarell", "Cantarell")
            );
            assert!(!dark.contains_key("types") && !dark.contains_key("theme"));
        }
    }

    const OURS: [(&str, &str); 32] = [
        (
            "redmond-classic",
            include_str!("../../../assets/themes/redmond-classic.toml"),
        ),
        (
            "cupertino-classic",
            include_str!("../../../assets/themes/cupertino-classic.toml"),
        ),
        (
            "redmond-glass",
            include_str!("../../../assets/themes/redmond-glass.toml"),
        ),
        (
            "redmond-blue",
            include_str!("../../../assets/themes/redmond-blue.toml"),
        ),
        (
            "redmond-vintage",
            include_str!("../../../assets/themes/redmond-vintage.toml"),
        ),
        (
            "cupertino-vintage",
            include_str!("../../../assets/themes/cupertino-vintage.toml"),
        ),
        (
            "cupertino-pinstripe",
            include_str!("../../../assets/themes/cupertino-pinstripe.toml"),
        ),
        (
            "mountain-view-classic",
            include_str!("../../../assets/themes/mountain-view-classic.toml"),
        ),
        (
            "mountain-view-studio",
            include_str!("../../../assets/themes/mountain-view-studio.toml"),
        ),
        (
            "workstation-classic",
            include_str!("../../../assets/themes/workstation-classic.toml"),
        ),
        (
            "redwood-classic",
            include_str!("../../../assets/themes/redwood-classic.toml"),
        ),
        (
            "menlo-classic",
            include_str!("../../../assets/themes/menlo-classic.toml"),
        ),
        (
            "ceramic",
            include_str!("../../../assets/themes/ceramic.toml"),
        ),
        ("paper", include_str!("../../../assets/themes/paper.toml")),
        (
            "code-amber",
            include_str!("../../../assets/themes/code-amber.toml"),
        ),
        (
            "illuminated",
            include_str!("../../../assets/themes/illuminated.toml"),
        ),
        (
            "ea-nasir",
            include_str!("../../../assets/themes/ea-nasir.toml"),
        ),
        (
            "santa-clara",
            include_str!("../../../assets/themes/santa-clara.toml"),
        ),
        (
            "palo-alto",
            include_str!("../../../assets/themes/palo-alto.toml"),
        ),
        (
            "cupertino-pocket",
            include_str!("../../../assets/themes/cupertino-pocket.toml"),
        ),
        (
            "text-mode",
            include_str!("../../../assets/themes/text-mode.toml"),
        ),
        (
            "phosphor",
            include_str!("../../../assets/themes/phosphor.toml"),
        ),
        (
            "light-grid",
            include_str!("../../../assets/themes/light-grid.toml"),
        ),
        (
            "hologram",
            include_str!("../../../assets/themes/hologram.toml"),
        ),
        (
            "rack-unit",
            include_str!("../../../assets/themes/rack-unit.toml"),
        ),
        (
            "candy-shell",
            include_str!("../../../assets/themes/candy-shell.toml"),
        ),
        (
            "captains-desk",
            include_str!("../../../assets/themes/captains-desk.toml"),
        ),
        (
            "save-point",
            include_str!("../../../assets/themes/save-point.toml"),
        ),
        (
            "pocket-quest",
            include_str!("../../../assets/themes/pocket-quest.toml"),
        ),
        (
            "gingerbread",
            include_str!("../../../assets/themes/gingerbread.toml"),
        ),
        (
            "blueprint",
            include_str!("../../../assets/themes/blueprint.toml"),
        ),
        (
            "sketchbook",
            include_str!("../../../assets/themes/sketchbook.toml"),
        ),
    ];

    #[test]
    fn those_that_we_make() {
        // The table says which skins there are.
        let doc = include_str!("../../../assets/themes/THEMES.md");
        let table = doc.split("## Names of skins").nth(1).unwrap();
        let known: Vec<&str> = table.split('`').skip(1).step_by(2).collect();
        for (id, text) in OURS {
            let theme = Theme::read(text);
            assert!(theme.mistakes.is_empty(), "{id}: {:?}", theme.mistakes);
            assert!(
                !theme.name.is_empty() && theme.palettes.iter().any(Option::is_some),
                "{id}"
            );
            assert!(theme.accents.len() > 5, "{id}");
            // The first one is what the palette has.
            assert_eq!(theme.accents[0].palettes, theme.palettes, "{id}");
            for (skin, _) in &theme.skins {
                assert!(known.contains(&skin.as_str()), "{id}: {skin}");
            }
            for name in [
                "button",
                "field",
                "window",
                "menu-item-active",
                "scroll-thumb",
            ] {
                assert!(
                    theme.skins.iter().any(|(skin, _)| skin == name),
                    "{id}: {name}"
                );
            }
        }
    }

    #[test]
    fn skins_with_images() {
        let mut theme = Theme::read(
            "[skins]\nbutton = \"bg-control\"\nwindow-frame = \"border-4\"\noverview-ring = \"ring-2\"\n\
             [images]\nbutton = 4\nwindow-frame = 4\noverview-ring = 4\nmenu = 4\nbutton-hover = \"x\"\n",
        );
        let lines: Vec<usize> = theme.mistakes.iter().map(|(line, _)| *line).collect();
        assert_eq!(lines, [8, 9, 10], "{:?}", theme.mistakes);
        // Without files, the classes count.
        theme.find_images(Path::new("/nowhere"));
        assert_eq!(theme.objects("", false)[0].1.len(), 2);
        theme.images[0].props = vec![val("image", "/a/button.png")];
        let button = &theme.objects("", false)[0].1;
        assert_eq!(button.last(), Some(&val("image", "/a/button.png")));
    }

    #[test]
    fn other_colors_have_their_own_images_and_skins() {
        let name = format!("byo-colored-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let picture = |path: &str| {
            let path = folder.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            // Only the start is looked at.
            let size = [0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0, 9, 0, 0, 0, 9];
            std::fs::write(path, [b"\x89PNG\r\n\x1a\n", &size[..]].concat()).unwrap();
        };
        picture("button.png");
        picture("sand/button.png");
        let mut theme = Theme::read(
            "[palette.light]\nsurface = \"#c0c0c0\"\nfg = \"#000000\"\nfg-muted = \"#404040\"\naccent = \"#000080\"\n\
             [skins]\nbutton = \"bg-control\"\n[colored]\nbutton = \"bg-accent\"\n[images]\nbutton = 4\n\
             [colors]\nusual = { name = \"A\" }\nsand = { name = \"B\", face = \"#d5ccbb\" }\n\
             night = { name = \"C\", face = \"#404040\" }\n",
        );
        assert_eq!(theme.mistakes, []);
        theme.folder = Some(folder.clone());
        theme.find_images(&folder);
        let shown = |colors: &str| {
            let mut theme = theme.with_colors(colors).unwrap_or(theme.clone());
            theme.choose(colors, "");
            let props = theme.objects("", false)[0].1.clone();
            let of = |name: &str| byo_kit::props::get(&props, name).map(str::to_owned);
            (of("class").unwrap(), of("image").unwrap_or_default())
        };
        let (class, image) = shown("");
        assert!(class == "bg-control" && !image.contains("sand"), "{image}");
        let (class, image) = shown("sand");
        assert!(class == "bg-accent" && image.ends_with("sand/button.png"));
        assert_eq!(shown("night"), ("bg-accent".into(), String::new()));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn accents_of_apps_have_their_own_skins() {
        let theme = Theme::read(
            "[palette.light]\naccent = \"#000080\"\n\
             [accents]\nblue = { name = \"Blue\" }\nred = { name = \"Red\", accent = \"#800000\" }\n\
             [skins]\nbutton = \"bg-blue-500\"\nmenu = \"bg-raised\"\n[colored]\nbutton = \"bg-accent\"\n",
        );
        assert_eq!(theme.mistakes, []);
        let all = theme.accent_objects(&theme, false);
        let ids: Vec<_> = all.iter().map(|((_, id), _)| &**id).collect();
        assert_eq!(
            ids,
            ["palette-light-blue", "palette-light-red", "skin-button-red"]
        );
        let expected = [
            ("name", "button"),
            ("class", "bg-accent"),
            ("for-accent", "#800000"),
        ];
        assert_eq!(all[2].1, expected.map(|(k, v)| val(k, v)));
    }

    #[test]
    fn pictures_of_themes() {
        let folder = std::env::temp_dir().join(format!("byo-previews-{}", std::process::id()));
        let write = |name: &str, bytes: &[u8]| {
            let path = folder.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        let png = |side: u32| {
            let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
            bytes.extend([side.to_be_bytes(), side.to_be_bytes()].concat());
            bytes
        };
        write("ours.toml", b"");
        write("own.toml", b"name = \"Own\"\npreview = \"look.png\"\n");
        write("own/look.png", &png(480));
        write("outside.toml", b"preview = \"../secret.png\"\n");
        write("outside/a.png", &png(480));
        write("secret.png", &png(480));
        write("large.toml", b"preview = \"look.png\"\n");
        write("large/look.png", &png(4000));
        write("none.toml", b"\npreview = \"look.png\"\n");
        write("wrong.toml", b"preview = 3\n");
        let mut themes = Themes::new(vec![folder.clone()]);
        assert_eq!(themes.standard(), None);
        write("previews/ours.png", &png(480));
        write("previews/default-light.png", &png(480));
        write("previews/default-dark.png", &png(480));
        themes.read();
        let get = |id: &str, name: &str| {
            let (_, props) = themes.get(id).unwrap().listed(id, "");
            let value = byo_kit::props::get(&props, name);
            value.unwrap_or_default().to_owned()
        };
        assert!(get("ours", "preview").ends_with("/previews/ours.png"));
        assert!(get("own", "preview").ends_with("/own/look.png"));
        assert!(!get("own", "preview-version").is_empty());
        for (id, line) in [("outside", 1), ("large", 1), ("none", 2), ("wrong", 1)] {
            assert_eq!(get(id, "preview"), "", "{id}");
            let mistakes = get(id, "mistakes");
            let start = format!("Line {line}: preview");
            assert!(mistakes.starts_with(&start), "{id}: {mistakes}");
        }
        let (_, standard) = themes.standard().unwrap();
        let has = |name: &str| standard.iter().any(|p| p.key() == name);
        assert!(has("standard") && has("preview") && has("preview-dark"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn few_colors() {
        let text = |few: &str| {
            format!(
                "[palette.light]\nsurface = \"#c0c0c0\"\nfg = \"#000000\"\nfg-muted = \"#404040\"\nfg-faint = \"#404040\"\n\
                 [palette.light.few-colors]\n{few}\n\
                 [palette.light.no-grays]\ntitlebar = \"#000000\"\non-titlebar = \"#ffffff\"\n\
                 [accents]\nred = {{ accent = \"#800000\" }}\n[colors]\nusual = {{ name = \"Usual\" }}\n\
                 sand = {{ face = \"#d5ccbb\" }}\n"
            )
        };
        let palette = |theme: &Theme| theme.palettes("")[0].clone().unwrap();
        let theme = Theme::read(&text("line = \"#808080\"\nhighlight = \"#c0c0c0\""));
        assert!(theme.mistakes.is_empty(), "{:?}", theme.mistakes);
        let own = palette(&theme);
        assert_eq!(own["no-grays-titlebar"], "#000000");
        assert_eq!(own["few-colors-line"], "#808080");
        // That one belongs to the usual accent color.
        assert!(!own.contains_key("few-colors-highlight"));
        // With other colors, it would be a mix of both.
        let sand = palette(&theme.with_colors("sand").unwrap());
        assert!(sand.keys().all(|key| without_few(key) == key));
        // Nobody could read this.
        let theme = Theme::read(&text("fg = \"#c0c0c0\""));
        assert_eq!(theme.mistakes.len(), 1, "{:?}", theme.mistakes);
        assert!(!palette(&theme).contains_key("few-colors-fg"));
    }

    #[test]
    fn mistakes_have_a_line() {
        let theme = Theme::read(
            "name = \"X\"\n[appearance]\ntitlebars = \"often\"\nwindow-title = \"left\"\n\
             [palette.light]\nsurface = #fff\nline = \"red\"\ncontrol-size = 400\ncontrol-radius = 3\n\
             [skins]\nbutton = \"bg-control hidden\"\nmenu = \"edge-raised\"\n",
        );
        let lines: Vec<usize> = theme.mistakes.iter().map(|(line, _)| *line).collect();
        assert_eq!(lines, [3, 6, 7, 8, 11], "{:?}", theme.mistakes);
        assert_eq!(theme.name, "X");
        assert_eq!(theme.structure, [val("window-title", "left")]);
        let palette = theme.palettes[0].as_ref().unwrap();
        assert_eq!(palette.len(), 1);
        assert_eq!(palette["control-radius"], "3");
        assert_eq!(theme.skins[0].1, "bg-control");
        assert_eq!(theme.skins[1].1, "edge-raised");
        assert!(theme.palettes[1].is_none());
        // Nothing of this makes any sense.
        Theme::read(&"= \n".repeat(200));
        Theme::read("a = \"\"\"");
    }

    #[test]
    fn scroll_arrows_have_a_place() {
        for (value, expected) in [
            ("true", Some(flag("scroll-arrows"))),
            ("\"ends\"", Some(val("scroll-arrows", "ends"))),
            ("\"together\"", Some(val("scroll-arrows", "together"))),
            ("false", None),
        ] {
            let theme = Theme::read(&format!("[appearance]\nscroll-arrows = {value}\n"));
            assert!(theme.mistakes.is_empty(), "{:?}", theme.mistakes);
            assert_eq!(theme.structure, Vec::from_iter(expected), "{value}");
        }
        let theme = Theme::read("[appearance]\nscroll-arrows = \"what\"\n");
        assert_eq!(theme.mistakes.len(), 1);
    }

    #[test]
    fn icons_are_only_what_a_theme_recommends() {
        let theme = Theme::read("[appearance]\nicon-theme = \"NudgeFlat\"\n");
        assert!(theme.mistakes.is_empty(), "{:?}", theme.mistakes);
        let shown = |own: &[String]| {
            let mut props = vec![val("icon-theme", "Nudge")];
            theme.apply(&mut props, own);
            let mut all = props.into_iter().filter(|p| p.key() == "icon-theme");
            (all.next(), all.next())
        };
        assert_eq!(shown(&[]), (Some(val("icon-theme", "NudgeFlat")), None));
        let own = ["icon-theme".to_owned()];
        assert_eq!(shown(&own), (Some(val("icon-theme", "Nudge")), None));
        let (_, listed) = theme.listed("a", "");
        assert!(listed.contains(&val("icon-theme", "NudgeFlat")));
        assert_eq!(
            Theme::read("[appearance]\nicon-theme = \"../x\"\n")
                .mistakes
                .len(),
            1
        );
    }

    #[test]
    fn frames_have_sizes() {
        let theme = Theme::read(
            "[appearance]\ntitlebar-height = 18\nwindow-button-width = \"16\"\nwindow-button-height = 0\n\
             window-frame-width = 1000000\nwindow-frame-top = nan\n",
        );
        let expected = [
            val("titlebar-height", "18"),
            val("window-button-width", "16"),
        ];
        assert_eq!(theme.structure, expected);
        let lines: Vec<usize> = theme.mistakes.iter().map(|(line, _)| *line).collect();
        assert_eq!(lines, [4, 5, 6]);
    }

    #[test]
    fn text_can_be_read() {
        let theme = Theme::read(
            "[palette.light]\nfg = \"#c0c0c0\"\nsurface = \"#ffffff\"\nhover = \"#eeeeee\"\n\
             [palette.dark]\nsurface = \"#ffffff\"\non-accent = \"#fff\"\naccent = \"#ffff00\"\n",
        );
        let light = theme.palettes[0].as_ref().unwrap();
        assert_eq!(light.keys().collect::<Vec<_>>(), ["hover"]);
        assert!(theme.palettes[1].as_ref().unwrap().is_empty());
        assert_eq!(theme.mistakes.len(), 3, "{:?}", theme.mistakes);
        let black = contrast([0, 0, 0, 255], [255; 4]);
        assert!((black - 21.0).abs() < 0.01);
    }

    #[test]
    fn skins_are_only_looks() {
        for (skin, class) in [
            ("button", "bg-control"),
            ("button", "dark:bg-[#123456]"),
            (
                "button",
                "bg-[repeating-linear-gradient(45deg,#fff_0px,#ccc_2px)]",
            ),
            ("button", "h-control"),
            ("button", "splash"),
            ("list-item", "splash-accent/20"),
            ("button", "ring-1"),
            ("button", "border-0"),
            ("button", "border-b-[2px]"),
            ("button", "border-[#262626]"),
            ("button-label", "text-fg-muted"),
            ("button-label-pressed", "translate-x-px"),
            ("menu", "p-[3px]"),
            ("scroll-track", "w-4"),
            ("separator", "h-[2px]"),
            ("menu-separator", "h-[2px]"),
            ("checkbox-sign", "rotate-45"),
            ("slider-knob", "-mt-[8px]"),
            ("window-frame", "border-4"),
            ("window-frame", "backdrop-blur-lg"),
            ("window-frame-active", "glass-tint-titlebar/50"),
            ("window-frame-filled", "bg-titlebar"),
            ("window-frame-active", "edge-[black,edge-light_edge-dark]"),
            ("list-selected", "inside-fg-white"),
            ("button", "inside-fg-normal"),
            ("button-ghost", "inside-fg-inherit"),
            ("button-focus", "edge-dotted"),
            ("scroll-track", "bg-checks"),
            ("form-group", "px-[10px]"),
            ("form-row", "min-h-[23px]"),
            ("form-separator", "h-px"),
            ("switch-led", "w-[8px]"),
            ("select-button", "self-stretch"),
            ("tab-left", "w-[9px]"),
            (
                "scroll-sign-up",
                "bg-[conic-gradient(from_135deg_at_50%_0%,fg_0%_25%,transparent_25%_100%)]",
            ),
            ("button-label-disabled", "text-shadow-[1px_1px_0_white]"),
            ("button-label-disabled", "text-shadow-[1px_1px_0px_#ffffff]"),
            ("button-label-disabled", "text-shadow-edge-light"),
            ("button-label", "text-shadow-none"),
            ("button-sign-disabled", "drop-shadow-[1px_1px_0_white]"),
            ("status-field", "h-[18px]"),
            ("side-item-selected", "inside-fg-white"),
        ] {
            assert!(is_fine(skin, class), "{skin}: {class}");
        }
        for (skin, class) in [
            ("button", "hidden"),
            ("button", "opacity-0"),
            ("button", "w-px"),
            ("button", "h-0"),
            ("button", "absolute"),
            ("button", "-mt-40"),
            ("button", "p-40"),
            ("button", "border-[90px]"),
            ("button", "md:bg-control"),
            ("button", "skin-field"),
            ("button", "pointer-events-none"),
            ("button-label", "text-transparent"),
            ("button-label", "text-fg/5"),
            ("button-label", "text-[1px]"),
            ("button-label", "text-[#00000000]"),
            ("alert", "h-5"),
            ("window-frame", "bg-surface"),
            ("form-row", "h-1"),
            ("form-group", "p-[40px]"),
            ("window-frame-active", "light:bg-[#c0c0c0]"),
            ("window-frame", "shadow-[1px_1px_0px_black]"),
            ("window-frame-active", "bg-white"),
            ("list-selected", "inside-fg-transparent"),
            ("list-selected", "inside-fg-white/10"),
            ("menu", "bg-[url(https://example.com)]"),
            ("select", "self-stretch"),
            ("button-label", "text-shadow-[90px_1px_0_white]"),
            ("button-label", "text-shadow-[1px]"),
            ("button-label", "text-shadow-[1px_1px_0_#xyz]"),
            ("menu", "drop-shadow-[0_40px_0_black]"),
            ("menu", "drop-shadow-[inset_1px_1px_0_black]"),
        ] {
            assert!(!is_fine(skin, class), "{skin}: {class}");
        }
    }

    #[test]
    fn text_inside_can_be_read() {
        let theme = Theme::read(
            "[palette.light]\naccent = \"#000080\"\n[skins]\n\
             a = \"bg-accent inside-fg-white\"\nb = \"bg-accent inside-fg-black\"\n\
             c = \"bg-accent inside-fg-normal\"\nd = \"bg-accent/20 inside-fg-black\"\n\
             e = \"dark:bg-black light:bg-white inside-fg-normal\"\n\
             f = \"bg-white bg-black inside-fg-black\"\n",
        );
        let skins: Vec<&str> = theme.skins.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(skins, ["a", "d", "e"], "{:?}", theme.mistakes);
        let lines: Vec<usize> = theme.mistakes.iter().map(|(line, _)| *line).collect();
        assert_eq!(lines, [5, 6, 9]);
    }

    #[test]
    fn accents() {
        let theme = Theme::read(
            "[palette.light]\ndialog-padding = 12\naccent = \"#000080\"\nselected = \"#ccccff\"\nline = \"#808080\"\n\
             [skins]\na = \"bg-accent inside-fg-white\"\n[accents]\nblue = { name = \"Deep blue\" }\n\
             red = { shown = \"titlebar\", accent = \"#800000\", light = { titlebar = \"#ffcccc\" } }\n\
             pale = { accent = \"#ffffcc\" }\nodd = { accent = \"#400000\", font = \"X\" }\nno = 3\n",
        );
        let ids: Vec<&str> = theme.accents.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["blue", "red", "odd"], "{:?}", theme.mistakes);
        let mut lines: Vec<usize> = theme.mistakes.iter().map(|(line, _)| *line).collect();
        lines.dedup();
        assert_eq!(lines, [11, 12, 13], "{:?}", theme.mistakes);
        let (_, listed) = theme.listed("x", "red");
        assert!(listed.contains(&val(
            "accents",
            "blue #000080 Deep blue\nred #ffcccc red\nodd #400000 odd"
        )));
        assert!(listed.contains(&val("titlebar", "#ffcccc")));
        // What belongs to the accent color goes with it, and all else stays.
        let palette = |accent: &str| theme.palettes(accent)[0].clone().unwrap();
        assert!(!palette("red").contains_key("selected") && palette("red")["line"] == "#808080");
        assert_eq!(palette("what"), palette("blue"));
        assert_eq!(palette("blue")["selected"], "#ccccff");
        let mut props = vec![val("accent", "multicolor"), val("theme-accent", "red")];
        theme.apply(&mut props, &[]);
        assert_eq!(props[0], val("accent", "#800000"));
        assert!(props.contains(&val("dialog-padding", "12")));
        // Until someone chooses one, apps have their own.
        assert_eq!(theme.has_chosen_accent(""), Some(false));
        assert_eq!(theme.has_chosen_accent("red"), Some(true));
        let all = theme.accent_objects(&theme, false);
        let ids: Vec<_> = all.iter().map(|((_, id), _)| &**id).collect();
        assert!(ids.contains(&"palette-light-blue") && ids.contains(&"palette-light-red"));
        let red = &all
            .iter()
            .find(|((_, id), _)| id == "palette-light-red")
            .unwrap()
            .1;
        assert!(
            red.contains(&val("for-accent", "#800000")) && red.contains(&val("line", "#808080"))
        );
    }

    #[test]
    fn one_accent_for_all_apps() {
        let read = |value: &str| Theme::read(&format!("[appearance]\napp-accents = \"{value}\"\n"));
        let theme = read("off");
        assert!(theme.has_one_accent() && !read("multicolor").has_one_accent());
        assert!(Theme::read("").has_one_accent());
        // The settings hear about it. What counts has been decided by then.
        assert!(theme.listed("x", "").1.contains(&val(APP_ACCENTS, "off")));
        let mut props = vec![flag(APP_ACCENTS)];
        theme.apply(&mut props, &[]);
        assert!(props.contains(&flag(APP_ACCENTS)) && !props.contains(&val(APP_ACCENTS, "off")));
        assert_eq!(read("on").mistakes.len(), 1);
    }

    #[test]
    fn what_others_get() {
        let theme = Theme::read(
            "[appearance]\nwindow-buttons = \"right\"\nscroll-arrows = true\ntitlebars = \"always\"\n\
             [palette.light]\naccent = \"#000080\"\nline = \"#808080\"\n",
        );
        assert!(theme.mistakes.is_empty(), "{:?}", theme.mistakes);
        let mut props = vec![val("accent", "multicolor"), val("color-scheme", "dark")];
        theme.apply(&mut props, &["titlebars".into()]);
        let expected = [
            val("accent", "#000080"),
            val("color-scheme", "light"),
            val("window-buttons", "right"),
            flag("scroll-arrows"),
        ];
        assert_eq!(props, expected);
        let objects = theme.objects("", false);
        assert_eq!(objects.len(), 1);
        assert_eq!(objects[0].0, ("palette", "palette-light".to_owned()));
        assert!(objects[0].1.contains(&val("line", "#808080")));
        assert!(
            !theme.objects("", true)[0]
                .1
                .contains(&val("line", "#808080"))
        );
        let (_, listed) = theme.listed("x", "");
        assert!(listed.contains(&val("titlebars", "always")));
        assert!(!listed.contains(&flag("scroll-arrows")));
        assert!(listed.contains(&val("schemes", "light")) && listed.contains(&val("name", "x")));
    }

    /// Skins of these are materials or drawings in colors of their own, which wouldn't follow others. They have accent
    /// colors instead.
    const WITHOUT_COMBINATIONS: [&str; 18] = [
        "code-amber",
        "illuminated",
        "ea-nasir",
        "santa-clara",
        "palo-alto",
        "cupertino-pocket",
        "text-mode",
        "phosphor",
        "light-grid",
        "hologram",
        "rack-unit",
        "candy-shell",
        "captains-desk",
        "save-point",
        "pocket-quest",
        "gingerbread",
        "blueprint",
        "sketchbook",
    ];

    /// What people have now stays exactly as it is if they choose the colors that it has.
    #[test]
    fn combinations_of_ours() {
        for (id, text) in OURS {
            let theme = Theme::read(text);
            if theme.only_scheme().is_none() {
                // Its accents are combinations already.
                assert!(id == "paper" && theme.colors.is_empty(), "{id}");
                continue;
            }
            if WITHOUT_COMBINATIONS.contains(&id) {
                assert!(theme.colors.is_empty(), "{id}");
                continue;
            }
            assert!(theme.colors.len() > 2, "{id}");
            assert!(theme.colors[0].own.is_empty(), "{id}");
            assert!(theme.with_colors("").is_none());
            assert!(theme.with_colors(&theme.colors[0].id).is_none());
            let base = theme.palettes[0].as_ref().unwrap();
            let roles = colors::ROLES.iter();
            let same = roles.filter_map(|(r, n)| Some(format!("{r}={}", base.get(*n)?)));
            let same = theme.with_colors(&same.collect::<Vec<_>>().join(" "));
            let same = same.unwrap();
            assert_eq!(same.palettes, theme.palettes, "{id}");
            assert_eq!(same.skins, theme.skins, "{id}");
            for combination in &theme.colors[1..] {
                let id = &combination.id;
                let new = theme.with_colors(id).unwrap();
                let scheme = new.only_scheme().unwrap();
                let palettes = new.accents.iter().map(|a| &a.palettes);
                for palettes in palettes.chain([&new.palettes]) {
                    let mut palette = palettes[scheme].clone().unwrap();
                    let wrong = make_readable(&mut palette, scheme);
                    assert!(wrong.is_empty(), "{id}: {wrong:?}");
                }
                for (skin, classes) in &new.skins {
                    let classes: Vec<&str> = classes.split_whitespace().collect();
                    assert_eq!(new.unreadable(&classes), None, "{id}: {skin}");
                    let wrong = classes.iter().find(|c| !is_fine(skin, c));
                    assert_eq!(wrong, None, "{id}: {skin}");
                }
            }
        }
    }

    #[test]
    fn second_languages_and_drawn_pictures() {
        let read = |lines: &str| Theme::read(&format!("[appearance]\n{lines}\n"));
        let all = "second-language = \"ja\"\nsecond-language-for = \"title=lg large-button=sm menu=none\"\n\
                   window-words = \"stern\"\nwindow-labels = \"frame\"\nwindow-frame-width = 40\n\
                   desktop-look = \"own\"\ndesktop-picture = \"drawn:ziggurat\"";
        let theme = read(all);
        assert!(theme.mistakes.is_empty(), "{:?}", theme.mistakes);
        assert_eq!(theme.drawn.as_deref(), Some("drawn:ziggurat"));
        assert!(theme.structure.contains(&val("second-language", "ja")));
        for wrong in [
            "second-language-for = \"title=huge\"",
            "second-language-for = \"knob=lg\"",
            "window-words = \"loud\"",
            "window-frame-width = 41",
            "desktop-picture = \"/home/ana/a.png\"",
        ] {
            assert_eq!(read(wrong).mistakes.len(), 1, "{wrong}");
        }
    }

    #[test]
    fn combinations() {
        let theme = Theme::read(
            "[palette.light]\nsurface = \"#c0c0c0\"\nfg = \"#000000\"\nfg-muted = \"#404040\"\naccent = \"#000080\"\nline = \"#808080\"\n\
             [skins]\na = \"bg-accent inside-fg-white\"\n[accents]\nblue = { name = \"Blue\" }\n\
             red = { accent = \"#800000\" }\n[colors]\nusual = { name = \"Standard\" }\n\
             night = { name = \"Night\", face = \"#000000\", window = \"#000000\", selection = \"#ffff00\", odd = 3 }\nno = 3\n",
        );
        let lines: Vec<usize> = theme.mistakes.iter().map(|(line, _)| *line).collect();
        assert_eq!(lines, [14, 15], "{:?}", theme.mistakes);
        let night = theme.with_colors("night").unwrap();
        assert_eq!(night.schemes(), "dark");
        assert_eq!(night.skins[0].1, "bg-accent inside-fg-black");
        assert_eq!(night.accents[0].name, "Night");
        let accent = |name: &str| night.palettes(name)[1].as_ref().unwrap()["accent"].clone();
        assert_eq!(
            (accent(""), accent("red")),
            ("#ffff00".into(), "#800000".into())
        );
        let mut props = vec![val("color-scheme", "light")];
        night.apply(&mut props, &[]);
        assert_eq!(props[0], val("color-scheme", "dark"));
        // With more contrast, lines are as clear as text.
        let palette = &night.objects("", true)[1].1;
        assert!(palette.contains(&val("line", "#ffffff")), "{palette:?}");

        let get = |props: &[Prop], name: &str| {
            byo_kit::props::get(props, name)
                .unwrap_or_default()
                .to_owned()
        };
        let saved = "My: own: face=#d0c0b0";
        let (_, listed) = theme.listed_with("x", "", "face=#d0c0b0", saved);
        assert_eq!(get(&listed, "colors-now"), "saved:0");
        assert!(get(&listed, "colors-shown").starts_with("#d0c0b0 #000000 "));
        assert_eq!(get(&listed, "saved-colors"), saved);
        let colors = get(&listed, "colors");
        let lines: Vec<&str> = colors.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[1].starts_with("night #000000 #ffffff "));
        assert!(lines[2].starts_with("saved:0 #d0c0b0 ") && lines[2].ends_with(" My: own"));
        let now = |chosen: &str| get(&theme.listed_with("x", "", chosen, "").1, "colors-now");
        assert_eq!(now(""), "usual");
        assert_eq!(now("night"), "night");
        assert_eq!(now("face=#ffffff"), "custom");

        let both =
            Theme::read("[palette]\nline = \"#808080\"\n[colors]\na = { face = \"#ffffff\" }\n");
        assert_eq!(both.mistakes.len(), 1);
        assert!(both.with_colors("a").is_none());
    }
}
