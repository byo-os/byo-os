//! Colors by what they are for, such as `bg-surface` and `text-fg`. What they look like depends
//! on the `appearance` object: dark or light, the accent color, and so on. See `THEME.md`.

use std::cell::Cell;
use std::sync::Arc;

use bevy::prelude::*;
use byo::{FromProps, Prop};
use byo_raster::Screen;

use super::breakpoint::Around;
use super::images::{Files, SkinImage};
use super::look::{Look, Palette, PaletteProps, SkinProps};
use super::palette::tailwind_color;
use super::skins;
use crate::font::FontStore;
use crate::props::layer::LayerProps;
use crate::props::text::TextProps;
use crate::props::tty::TtyProps;
use crate::props::types::ByoColor;
use crate::props::view::ViewProps;
use crate::props::window::WindowProps;
use crate::scale::Scale;
use crate::screens::Screens;
use crate::software::Software;

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub is_light: bool,
    accent: Color,
    /// Nobody has chosen an accent color. See [`Self::is_multicolor`].
    has_usual_accent: bool,
    pub has_contrast: bool,
    /// How much larger all text is
    pub text_scale: f32,
    pub has_reduced_motion: bool,
    /// Nothing fades, either, as on e-ink, where each step would be seen.
    pub is_still: bool,
    /// There are only black and white, or a few inks. Everything else would be dots.
    pub is_bare: bool,
    /// One of these inks is a gray, so there can be edges that look raised.
    pub has_gray: bool,
    /// There are too few colors for smooth edges, so letters are made of whole pixels.
    pub is_hard: bool,
    /// How everything is drawn
    pub drawn: Drawn,
    /// The same as [`Self::is_hard`] for text that is smaller than this, in pixels of the display, as someone wants that.
    smooth_from: f32,
    /// Whether smooth text uses the strips that the pixels of LCDs have
    has_strips: bool,
    /// How smooth text is drawn
    text_style: bevy::text::smooth::Style,
    /// How much contrast its edges get, see `letter_light` of `byo-raster`
    pub text_contrast: f32,
    /// Everything is for fingers, see `PHONES.md`. It is about the main screen, or about something that isn't on the same
    /// kind of device, see [`within`].
    pub is_phone: bool,
    /// The language is written from right to left. It counts for what has `dir-auto`.
    pub is_rtl: bool,
    /// The language is written from top to bottom, and then to the right. It counts for what has `flow-auto`.
    pub is_vertical: bool,
    /// The language that someone has chosen, which decides how characters look that Chinese, Japanese and Korean share
    pub language: Option<Arc<str>>,
    /// Toolbars have space for names below what is in them.
    has_tool_names: bool,
    /// How many pixels of the display one of ours has
    pub density: f32,
    /// Each pixel that is drawn is one of the display, or several whole ones, and nothing is made smaller or larger after that.
    is_exact: bool,
    pixel_fonts: PixelFonts,
    /// What someone's theme says, if there is one
    look: Option<Arc<Look>>,
    /// Views can have an accent color of their own.
    has_app_accents: bool,
    /// Which of those of the theme that is
    own_palette: Option<usize>,
}

/// What draws, and in which colors, for classes such as `mono:border-2`
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Drawn {
    /// There is no GPU, or it isn't used.
    pub is_software: bool,
    /// Nothing is blurred or mirrored behind glass.
    pub is_flat: bool,
    pub is_eink: bool,
    /// There are no colors, but only grays.
    pub is_gray: bool,
    /// There are only two colors.
    pub is_mono: bool,
}

impl Drawn {
    const USUAL: Self = Self {
        is_software: false,
        is_flat: false,
        is_eink: false,
        is_gray: false,
        is_mono: false,
    };

    fn new(software: &Software) -> Self {
        let is_gray = |color: u32| {
            let [b, g, r, _] = color.to_le_bytes();
            r == g && g == b
        };
        let is_gray = match software.paper {
            Some(Screen::Mono | Screen::Gray(_)) => true,
            Some(Screen::Inks(inks)) => inks.all().iter().all(|i| is_gray(i.color)),
            _ => false,
        };
        Self {
            is_software: true,
            is_flat: software.is_plain || software.is_direct,
            is_eink: software.is_eink,
            is_gray,
            is_mono: software.is_mono(),
        }
    }
}

/// When text has the `pixel-font` of a theme
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum PixelFonts {
    /// On displays that aren't sharp enough for smooth ones to look good
    #[default]
    Auto,
    /// On others, too, with larger pixels
    Always,
    Never,
}

/// blue-500
const ACCENT: Color = Color::srgb(0.231, 0.51, 0.965);

/// From how many pixels for a logical one on a display is sharp enough for letters to keep their exact shape
const SHARP: f32 = 1.5;

/// What someone has chosen, if it is a number
fn number(value: Option<f32>, most: f32) -> Option<f32> {
    value.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, most))
}

const DEFAULT: Theme = Theme {
    is_light: false,
    accent: ACCENT,
    has_usual_accent: true,
    has_contrast: false,
    text_scale: 1.0,
    has_reduced_motion: false,
    is_still: false,
    is_bare: false,
    has_gray: true,
    is_hard: false,
    drawn: Drawn::USUAL,
    smooth_from: 0.0,
    has_strips: false,
    text_style: bevy::text::smooth::Style {
        is_hinted: true,
        is_bgr: false,
        sharpness: 0.5,
    },
    text_contrast: 1.0,
    is_phone: false,
    is_rtl: false,
    is_vertical: false,
    language: None,
    has_tool_names: false,
    density: 1.0,
    is_exact: true,
    pixel_fonts: PixelFonts::Auto,
    look: None,
    has_app_accents: false,
    own_palette: None,
};

/// Classes are resolved in many places. There is only one appearance for all of them.
#[cfg(not(test))]
mod shared {
    use super::{DEFAULT, Theme};
    use std::sync::RwLock;

    static CURRENT: RwLock<Theme> = RwLock::new(DEFAULT);

    pub fn current() -> Theme {
        CURRENT.read().expect("nobody panics with it").clone()
    }

    pub fn set(theme: Theme) {
        *CURRENT.write().expect("nobody panics with it") = theme;
    }
}

/// Tests run at the same time, but each does everything in its own thread.
#[cfg(test)]
mod shared {
    use super::{DEFAULT, Theme};
    use std::cell::RefCell;

    thread_local!(static CURRENT: RefCell<Theme> = const { RefCell::new(DEFAULT) });

    pub fn current() -> Theme {
        CURRENT.with_borrow(Theme::clone)
    }

    pub fn set(theme: Theme) {
        CURRENT.set(theme);
    }
}

#[cfg(test)]
pub use shared::set;

thread_local!(static AROUND: Cell<Around> = const { Cell::new(Around::NOTHING) });

/// The appearance of what is looked at just now, see [`within`]
pub fn current() -> Theme {
    let mut theme = shared::current();
    let around = AROUND.get();
    if let Some(is_phone) = around.is_phone {
        theme.is_phone = is_phone;
    }
    if let Some(accent) = around.accent {
        theme.give_accent(accent);
    }
    theme
}

/// Until this is dropped, [`current`] is about something with this around it: it can be on another kind of device than the
/// main screen, and have an accent color of its own.
pub struct Within(Around);

pub fn within(around: Around) -> Within {
    Within(AROUND.replace(around))
}

impl Drop for Within {
    fn drop(&mut self) {
        AROUND.set(self.0);
    }
}

/// Shades of zinc for dark, light, dark with high contrast, and light with that. 0 is white,
/// and 1000 black.
const GRAYS: [(&str, [u16; 4]); 17] = [
    // What is behind everything in a window
    ("surface", [900, 50, 1000, 0]),
    // What lies on it: cards, menus and side bars
    ("raised", [800, 0, 900, 0]),
    // Where one can write
    ("field", [900, 0, 1000, 0]),
    ("titlebar", [700, 200, 800, 100]),
    ("titlebar-inactive", [800, 100, 900, 0]),
    // Buttons and so on
    ("control", [700, 200, 700, 200]),
    ("control-hover", [600, 300, 600, 300]),
    ("control-pressed", [800, 400, 500, 400]),
    // Behind something without a background of its own, while the pointer is there
    ("hover", [800, 200, 700, 200]),
    ("line", [700, 300, 400, 600]),
    ("line-faint", [800, 200, 500, 500]),
    ("line-strong", [500, 400, 200, 800]),
    ("fg", [100, 900, 0, 1000]),
    ("fg-muted", [400, 500, 200, 800]),
    ("fg-faint", [500, 400, 300, 700]),
    // What shines through where something is selected in a window that isn't in front
    ("selected-inactive", [500, 400, 400, 500]),
    ("backdrop", [950, 300, 1000, 200]),
];

impl Theme {
    /// For text of this size
    pub fn smoothing(&self, size: f32) -> bevy::text::FontSmoothing {
        // A size that is as large as the limit is smooth, also if it was rounded on the way.
        match self.is_hard || size * self.density + 0.01 < self.smooth_from {
            true => bevy::text::FontSmoothing::None,
            false if self.has_strips => bevy::text::FontSmoothing::Strips,
            false => bevy::text::FontSmoothing::AntiAliased,
        }
    }

    fn palette(&self) -> Option<&Palette> {
        let look = self.look.as_deref()?;
        Some(match self.own_palette {
            Some(i) => look.accents.get(i)?.palette(self.is_light),
            None => look.palette(self.is_light),
        })
    }

    /// Have the accent color that an app wants. A theme with several has all that belongs to one of them, so the nearest of
    /// those is meant.
    fn give_accent(&mut self, accent: [u8; 3]) {
        if !self.has_app_accents {
            return;
        }
        let [r, g, b] = accent;
        let accent = Color::srgb_u8(r, g, b);
        match self.look.as_deref().map(|look| look.nearest(accent)) {
            Some(Some(i)) => self.own_palette = Some(i),
            // It has colors that would not fit to any other.
            Some(None) if self.says("accent") => {}
            _ => {
                self.accent = accent;
                self.has_usual_accent = false;
            }
        }
    }

    fn accent(&self) -> Color {
        let own = self.palette().and_then(|p| p.color("accent"));
        own.unwrap_or(self.accent)
    }

    /// What has its own colors keeps them, as neither someone nor their theme has chosen an accent
    /// color.
    pub fn is_multicolor(&self) -> bool {
        self.has_usual_accent && self.palette().and_then(|p| p.color("accent")).is_none()
    }

    /// The classes that `skin-…` stands for
    pub fn skin(&self, name: &str) -> &str {
        match &self.look {
            Some(look) => look.skin(name, self.own_palette),
            None => skins::usual(name),
        }
    }

    /// The image that a skin has instead of its background
    pub fn image(&self, name: &str) -> Option<&Arc<SkinImage>> {
        self.look.as_ref()?.image(name, self.own_palette)
    }

    /// Whether someone's theme has this color itself
    pub fn says(&self, name: &str) -> bool {
        self.palette().is_some_and(|p| p.color(name).is_some())
    }

    /// Round corners aren't, except with `rounded-always`.
    pub fn is_square(&self) -> bool {
        self.palette().is_some_and(|p| p.is_square)
    }

    /// There are no bubbles, reliefs, soft shadows and so on.
    pub fn is_flat(&self) -> bool {
        self.palette().is_some_and(|p| p.is_flat)
    }

    /// The font of text that doesn't say otherwise, as in `font-family`
    pub fn font(&self) -> Option<&str> {
        self.palette()?.font.as_deref()
    }

    /// The font of bold text that doesn't say otherwise
    pub fn bold_font(&self) -> Option<&str> {
        self.palette()?.bold_font.as_deref().or(self.font())
    }

    /// The font made of pixels, if it is the time for it
    pub fn pixel_font(&self) -> Option<&str> {
        let is_shown = match self.pixel_fonts {
            PixelFonts::Auto => self.density < 1.5,
            PixelFonts::Always => true,
            PixelFonts::Never => false,
        };
        self.palette()?
            .pixel_font
            .as_deref()
            .filter(|_| is_shown && self.is_exact)
    }

    pub fn monospace_font(&self) -> Option<&str> {
        self.palette()?.monospace_font.as_deref()
    }

    /// Of text that doesn't say one. Thin fonts are easier to read if it is a bit more than usual.
    pub fn font_weight(&self) -> u16 {
        let weight = self.length("font-weight").unwrap_or(400.0);
        weight.clamp(300.0, 500.0) as u16
    }

    fn length(&self, name: &str) -> Option<f32> {
        self.palette()?.length(name)
    }

    /// By how many degrees each text may be turned, in a theme that nobody used a ruler for
    pub fn text_tilt(&self) -> f32 {
        self.length("text-tilt").unwrap_or_default().min(5.0)
    }

    /// How large text with a class such as `text-sm` is. If a theme says how large that of controls
    /// is, the others go with it.
    pub fn text_size(&self, name: &str) -> Option<f32> {
        let usual = super::tailwind::text_size(name)?;
        let own = self.length("font-size").filter(|s| *s >= 1.0);
        let least = if self.is_phone { PHONE_TEXT } else { 0.0 };
        if own.is_none() && !self.is_phone {
            return Some(usual);
        }
        let size = own.unwrap_or(CONTROL_TEXT).max(least);
        let new = (usual * size / CONTROL_TEXT).round();
        Some(match name {
            "sm" => size,
            // It would be too small to read otherwise.
            "xs" => new.max(size - 1.0),
            _ => new,
        })
    }

    /// A color by its name. `None` if it isn't one of these.
    pub fn color(&self, name: &str) -> Option<Color> {
        if self.is_hard
            && let Some(color) = (self.palette()).and_then(|p| p.few_color(name, self.has_gray))
        {
            return Some(color);
        }
        // A theme that was made for these colors has them as it wants.
        let is_made_for_it = self.has_gray && self.palette().is_some_and(Palette::has_few);
        if self.is_bare && !is_made_for_it {
            let (paper, ink) = match self.is_light {
                true => (Color::WHITE, Color::BLACK),
                false => (Color::BLACK, Color::WHITE),
            };
            match name {
                // One dot in eight, so that text on it is still easy to read
                "hover" if self.is_light => return Some(Color::srgb_u8(0xf0, 0xf0, 0xf0)),
                "hover" => return Some(Color::srgb_u8(0x63, 0x63, 0x63)),
                "surface"
                | "raised"
                | "field"
                | "tooltip"
                | "titlebar"
                | "titlebar-end"
                | "titlebar-inactive"
                | "titlebar-inactive-end"
                | "control" => return Some(paper),
                "fg"
                | "fg-muted"
                | "fg-faint"
                | "on-field"
                | "on-tooltip"
                | "on-titlebar"
                | "on-titlebar-inactive"
                | "line"
                | "line-strong"
                | "control-line" => return Some(ink),
                _ => {}
            }
        }
        if let Some(color) = self.palette().and_then(|p| p.color(name)) {
            return Some(color);
        }
        // The outline of something that has another color
        if let Some(fill) = name.strip_suffix("-line") {
            let much = if self.has_contrast { 0.4 } else { 0.08 };
            return Some(self.color(fill)?.mix(&self.color("fg")?, much));
        }
        if let Some((_, shades)) = GRAYS.iter().find(|(n, _)| *n == name) {
            let at = usize::from(self.is_light) + 2 * usize::from(self.has_contrast);
            let color = match shades[at] {
                0 => Color::WHITE,
                1000 => Color::BLACK,
                shade => tailwind_color("zinc", shade)?,
            };
            return Some(match name {
                "selected-inactive" => color.with_alpha(0.3),
                _ => color,
            });
        }
        Some(match name {
            "accent" => self.accent(),
            "accent-hover" => self.accent().mix(&Color::WHITE, 0.2),
            "accent-pressed" => self.accent().mix(&Color::BLACK, 0.15),
            "accent-light" => self.accent().mix(&Color::WHITE, 0.4),
            "on-accent" => match self.accent().to_linear().luminance() > 0.45 {
                true => tailwind_color("zinc", 900)?,
                false => Color::WHITE,
            },
            "selected" => {
                let alpha = if self.is_light { 0.3 } else { 0.5 };
                self.accent().with_alpha(alpha)
            }
            // A row in a sidebar. Controls are as white as paper if there are no grays, but have an outline.
            "row-selected" if self.is_bare => self.color("hover")?,
            "row-selected" => self.color("control")?,
            // One sees through it, so what is on it keeps its color.
            "highlight" => match (self.is_multicolor(), self.has_contrast) {
                (true, true) => self.color("control-hover")?,
                (true, false) => self.color("control-hover")?.with_alpha(0.6),
                (false, true) => self.accent().with_alpha(0.6),
                (false, false) => self.accent().with_alpha(0.35),
            },
            "danger" => tailwind_color("red", 500)?,
            "danger-hover" => tailwind_color("red", 400)?,
            "danger-pressed" => tailwind_color("red", 600)?,
            "on-danger" => Color::WHITE,
            "success" => tailwind_color("green", if self.is_light { 600 } else { 500 })?,
            "warning" => tailwind_color("amber", if self.is_light { 600 } else { 400 })?,
            // A title bar can go from one color to another.
            "titlebar-end" => self.color("titlebar")?,
            "titlebar-inactive-end" => self.color("titlebar-inactive")?,
            "on-titlebar" => self.color("fg")?,
            "on-titlebar-inactive" => self.color("fg-faint")?,
            // A theme can have dark fields in light windows, for example.
            "on-field" | "on-tooltip" => self.color("fg")?,
            "tooltip" => self.color("raised")?,
            // Of hard edges, from the brightest to the darkest
            "edge-light" => self.color("control")?.mix(&Color::WHITE, 0.8),
            "edge-lighter" => self.color("control")?.mix(&Color::WHITE, 0.4),
            "edge-dark" => self.color("control")?.mix(&Color::BLACK, 0.35),
            "edge-darker" => self.color("control")?.mix(&Color::BLACK, 0.8),
            _ => return None,
        })
    }
}

/// How round corners are, in pixels, for classes such as `rounded-control`
const CORNERS: [(&str, f32); 6] = [
    // Buttons, and where one can write
    ("control", 6.0),
    ("check", 4.0),
    // One of a list or a menu
    ("item", 6.0),
    ("menu", 12.0),
    ("card", 12.0),
    ("window", 12.0),
];

/// How large things are with text of the usual size, for classes such as `h-control`. Those of
/// controls are what small, regular, large and extra large ones have on a Mac.
const SIZES: [(&str, f32); 7] = [
    ("control", 24.0),
    ("control-sm", 20.0),
    ("control-lg", 28.0),
    ("control-xl", 36.0),
    ("check", 16.0),
    ("item", 28.0),
    // Of sliders and progress bars
    ("track", 8.0),
];

/// How high more things are, for classes such as `h-toolbar`. These stay as they are if text is larger.
const HEIGHTS: [(&str, f32); 10] = [
    // Of windows with a title and buttons, of simple ones, and of small ones
    ("toolbar", 52.0),
    ("toolbar-md", 48.0),
    ("toolbar-sm", 44.0),
    // What is in them: as high as it is wide, and the width of one in a group
    ("tool", 32.0),
    ("tool-wide", 40.0),
    // A field to type into there, which is as high as the others unless a palette says so
    ("tool-field", 32.0),
    // The bar with the tabs of documents, and one of them
    ("document-bar", 36.0),
    ("document-tab", 28.0),
    ("list-header", 28.0),
    // How wide carets are
    ("caret", 2.0),
];

/// How much higher toolbars are with the names of what is in them. That is `CAPTION` in the controls daemon.
const TOOL_NAMES: f32 = 14.0;

/// How far what is in something is from its edges, for classes such as `px-control`
const PADDINGS: [(&str, f32); 26] = [
    ("control", 12.0),
    ("field", 8.0),
    ("item", 8.0),
    ("menu", 6.0),
    // Between things that belong together, such as a box and its label
    ("group", 8.0),
    // Between the buttons of a dialog
    ("buttons", 8.0),
    ("control-sm", 8.0),
    ("control-lg", 16.0),
    ("control-xl", 20.0),
    // At the sides of a toolbar, and between the things in it
    ("toolbar", 12.0),
    ("tool", 8.0),
    // Around the list at the side of a window, and at the sides of what is in it
    ("sidebar", 8.0),
    ("side-item", 8.0),
    // Around what is in a list, and at the sides of a tab, a card and so on
    ("list", 6.0),
    ("tab", 12.0),
    ("card", 16.0),
    ("page", 20.0),
    ("dialog", 20.0),
    ("status", 16.0),
    // Between things below each other, such as a title and its card
    ("stack", 8.0),
    ("document-tab", 10.0),
    // Around the windows to go to, and in each of them
    ("switcher", 12.0),
    ("switcher-item", 8.0),
    // Between an item of a menu and its keys
    ("shortcut", 16.0),
    // Around what is behind a button in a group
    ("tool-back", 4.0),
    // What scroll bars take from what scrolls, if they have their own space
    ("scroll-bar", 16.0),
];

/// Of the text of controls, which is `text-sm`
const CONTROL_TEXT: f32 = 14.0;

/// How large that is at least on a phone. Other text grows with it.
const PHONE_TEXT: f32 = 16.0;

/// How large other things are at least on a phone, so that fingers can press them
const PHONE: [(&str, f32); 17] = [
    ("control-size", 34.0),
    ("control-sm-size", 28.0),
    ("control-lg-size", 40.0),
    ("control-xl-size", 50.0),
    ("check-size", 22.0),
    ("item-size", 44.0),
    ("toolbar-md-size", 52.0),
    ("toolbar-sm-size", 52.0),
    ("tool-size", 38.0),
    ("tool-wide-size", 44.0),
    ("document-bar-size", 44.0),
    ("document-tab-size", 34.0),
    ("control-padding", 14.0),
    ("item-padding", 12.0),
    ("sidebar-padding", 12.0),
    ("list-padding", 12.0),
    ("side-item-padding", 12.0),
];

impl Theme {
    /// One of the lengths above. A palette calls it `control-size` and so on.
    fn named(&self, all: &[(&str, f32)], name: &str, kind: &str) -> Option<f32> {
        let (_, usual) = all.iter().find(|(n, _)| *n == name)?;
        let name = format!("{name}-{kind}");
        let own = self.palette().and_then(|p| p.length(&name));
        let size = own.unwrap_or(*usual);
        let least = PHONE.iter().find(|(n, _)| self.is_phone && *n == name);
        Some(least.map_or(size, |(_, least)| size.max(*least)))
    }

    pub fn padding(&self, name: &str) -> Option<f32> {
        self.named(&PADDINGS, name, "padding")
    }

    pub fn corner(&self, name: &str) -> Option<f32> {
        self.named(&CORNERS, name, "radius")
    }

    /// What has text in it has to be larger if text is.
    pub fn size(&self, name: &str) -> Option<f32> {
        let name = match name {
            "tool-field" if self.length("tool-field-size").is_none() => "tool",
            _ => name,
        };
        // It is in a field, which is as high as other controls with one line of them.
        if name == "token" {
            return Some(self.size("control")? - 6.0);
        }
        if let Some(height) = self.named(&HEIGHTS, name, "size") {
            let has_names = self.has_tool_names && !self.is_phone && name.starts_with("toolbar");
            return Some(height + if has_names { TOOL_NAMES } else { 0.0 });
        }
        let size = self.named(&SIZES, name, "size")?;
        Some((size * self.text_scale).round())
    }
}

/// The names of those that aren't in [`GRAYS`]
const OTHERS: [&str; 31] = [
    "accent",
    "accent-hover",
    "accent-pressed",
    "accent-light",
    "on-accent",
    "selected",
    "row-selected",
    "highlight",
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
    "titlebar-end",
    "titlebar-inactive-end",
    "on-titlebar",
    "on-titlebar-inactive",
    "edge-light",
    "edge-lighter",
    "edge-dark",
    "edge-darker",
    "on-field",
    "tooltip",
    "on-tooltip",
];

impl Theme {
    /// That of a `theme` object for the dark or the light
    fn with_scheme(&self, is_light: bool) -> Self {
        let only = self.look.as_ref().and_then(|look| look.is_light);
        Self {
            is_light: only.unwrap_or(is_light),
            ..self.clone()
        }
    }

    /// The props of a `theme` object
    fn props(&self, fonts: Option<&FontStore>) -> Vec<Prop> {
        let mut props = Vec::new();
        for name in GRAYS.iter().map(|(name, _)| name).chain(&OTHERS) {
            if let Some(color) = self.color(name) {
                props.push(Prop::val(*name, color.to_srgba().to_hex().to_lowercase()));
            }
        }
        for (name, _) in CORNERS {
            let radius = self.corner(name).filter(|_| !self.is_square());
            let radius = radius.unwrap_or_default().to_string();
            props.push(Prop::val(format!("{name}-radius"), radius));
        }
        for (name, _) in SIZES.into_iter().chain(HEIGHTS) {
            let size = self.size(name).unwrap_or_default();
            props.push(Prop::val(format!("{name}-size"), size.to_string()));
        }
        for (name, _) in PADDINGS {
            let padding = self.padding(name).unwrap_or_default();
            props.push(Prop::val(format!("{name}-padding"), padding.to_string()));
        }
        if let Some(fonts) = fonts {
            // What controls have. It doesn't have the `text-scale` in it.
            let size = self.text_size("sm").unwrap_or(CONTROL_TEXT);
            props.push(Prop::val("font-size", size.to_string()));
            for (key, own, usual) in [
                ("font", self.font(), &fonts.default_text_family),
                (
                    "monospace-font",
                    self.monospace_font(),
                    &fonts.default_tty_family,
                ),
            ] {
                let family = fonts.families(own, usual).swap_remove(0);
                props.push(Prop::val(key, fonts.name_of(&family)));
            }
        }
        if self.is_square() {
            props.push(Prop::val("corners", "square"));
        }
        if self.is_flat() {
            props.push(Prop::val("effects", "flat"));
        }
        props
    }
}

/// Tell programs that draw by themselves how everything looks: colors, corners, sizes, paddings
/// and fonts. There is a `theme` object for the dark and one for the light. The one that counts is
/// `current`.
pub fn tell_theme(
    mut told: Local<Option<(Theme, Option<[String; 2]>)>>,
    emitter: Option<Res<crate::io::StdoutEmitter>>,
    fonts: Option<Res<FontStore>>,
) {
    let theme = current();
    let families = fonts
        .as_ref()
        .map(|f| [&f.default_text_family, &f.default_tty_family].map(String::clone));
    let new = (theme, families);
    if told.as_ref() == Some(&new) {
        return;
    }
    let Some(emitter) = emitter else {
        return;
    };
    emitter.frame(|em| {
        for (scheme, is_light) in [("dark", false), ("light", true)] {
            let mut props = vec![Prop::val("color-scheme", scheme)];
            props.extend((new.0.is_light == is_light).then(|| Prop::flag("current")));
            props.extend(new.0.with_scheme(is_light).props(fonts.as_deref()));
            em.upsert("theme", &format!("theme-{scheme}"), &props)?;
        }
        Ok(())
    });
    *told = Some(new);
}

/// What an `appearance` object says.
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct AppearanceProps {
    pub color_scheme: Option<String>,
    pub accent: Option<ByoColor>,
    /// Apps have their own accent colors, as `accent` of their views says.
    pub app_accents: bool,
    pub contrast: Option<String>,
    pub text_scale: Option<f32>,
    /// `off`, or from how many pixels on it is smooth
    pub text_smoothing: Option<String>,
    /// How much more contrast the edges of smooth text get than light has, from 0 to 2
    pub text_contrast: Option<f32>,
    /// How sharp text is that uses the strips of pixels, from 0 to 1
    pub text_sharpness: Option<f32>,
    pub reduced_motion: bool,
    /// `rtl` if the language is written from right to left
    pub direction: Option<String>,
    pub language: Option<String>,
    pub pixel_fonts: Option<String>,
    /// How much larger the mouse pointer is
    pub pointer_size: Option<f32>,
    pub pointer_color: Option<ByoColor>,
    /// `system` is for those that the system has, instead of ours.
    pub pointer_theme: Option<String>,
    /// With `off`, it doesn't grow when someone shakes it.
    pub pointer_shake: Option<String>,
    /// What happens at the ends of what is scrolled: `on` (it bounces), `stretch`, `glow` or `off`
    pub overscroll: Option<String>,
    /// With `labels`, what is in toolbars has its name below it.
    pub toolbar_look: Option<String>,
    /// What someone can't look at, such as `spiders clowns`, see `access/phobias.rs`
    pub phobias: Option<String>,
    /// What the main screen is on, such as `phone`, or nothing if it is a desktop
    pub device: Option<String>,
}

/// Which of several objects was made last. That one counts.
#[derive(Component)]
pub struct Made(pub u64);

impl Theme {
    fn new(props: &AppearanceProps, density: f32, look: Option<Arc<Look>>) -> Self {
        let is_light = props.color_scheme.as_deref() == Some("light");
        let only = look.as_ref().and_then(|look| look.is_light);
        Self {
            is_light: only.unwrap_or(is_light),
            accent: props
                .accent
                .as_ref()
                .map_or(ACCENT, |c| c.0.with_alpha(1.0)),
            // `multicolor` isn't a color.
            has_usual_accent: props.accent.is_none(),
            has_contrast: props.contrast.as_deref() == Some("high"),
            text_scale: props.text_scale.unwrap_or(1.0).clamp(0.5, 3.0),
            has_reduced_motion: props.reduced_motion,
            is_still: false,
            is_bare: false,
            has_gray: true,
            is_hard: false,
            drawn: Drawn::USUAL,
            smooth_from: match props.text_smoothing.as_deref() {
                Some("off") => f32::INFINITY,
                Some(size) => size.parse().unwrap_or(0.0),
                None => 0.0,
            },
            has_strips: matches!(
                props.text_smoothing.as_deref(),
                Some("subpixel" | "subpixel-bgr")
            ),
            text_style: bevy::text::smooth::Style {
                is_hinted: density < SHARP,
                is_bgr: props.text_smoothing.as_deref() == Some("subpixel-bgr"),
                sharpness: number(props.text_sharpness, 1.0).unwrap_or(0.5),
            },
            text_contrast: number(props.text_contrast, 2.0).unwrap_or(1.0),
            is_phone: props.device.as_deref().is_some_and(byo::screens::is_phone),
            is_rtl: props.direction.as_deref() == Some("rtl"),
            is_vertical: props.direction.as_deref() == Some("vertical"),
            language: props.language.as_deref().map(Into::into),
            has_tool_names: props.toolbar_look.as_deref() == Some("labels"),
            density,
            has_app_accents: props.app_accents,
            own_palette: None,
            is_exact: true,
            pixel_fonts: match props.pixel_fonts.as_deref() {
                Some("always") => PixelFonts::Always,
                Some("never") => PixelFonts::Never,
                _ => PixelFonts::Auto,
            },
            look,
        }
    }
}

/// In the order in which they were made
fn sorted<'a, T: 'a>(
    objects: impl Iterator<Item = (&'a T, &'a Made)>,
) -> impl Iterator<Item = &'a T> {
    let mut objects: Vec<_> = objects.collect();
    objects.sort_by_key(|(_, made)| made.0);
    objects.into_iter().map(|(props, _)| props)
}

/// Have everything look like the current appearance, and the current theme.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update_theme(
    appearances: Query<(&AppearanceProps, &Made)>,
    palettes: Query<(&PaletteProps, &Made)>,
    skins: Query<(&SkinProps, &Made)>,
    changed: Query<(), Or<(Changed<PaletteProps>, Changed<SkinProps>)>>,
    (scale, screens, software, device): (
        Res<Scale>,
        Option<Res<Screens>>,
        Option<Res<Software>>,
        Option<Res<crate::gpu::RenderDevice>>,
    ),
    mut gone: (
        RemovedComponents<PaletteProps>,
        RemovedComponents<SkinProps>,
    ),
    mut views: Query<&mut ViewProps>,
    mut texts: Query<&mut TextProps>,
    mut ttys: Query<&mut TtyProps>,
    mut layers: Query<&mut LayerProps>,
    mut windows: Query<&mut WindowProps>,
    mut look: Local<Option<Arc<Look>>>,
    mut shown: Local<Option<Theme>>,
    clear_color: Option<ResMut<ClearColor>>,
    mut pictures: (Option<ResMut<Assets<Image>>>, Local<Files>),
) {
    if gone.0.read().count() + gone.1.read().count() > 0 || !changed.is_empty() {
        let has_any = !palettes.is_empty() || !skins.is_empty();
        let mut new = Look::new(sorted(palettes.iter()), sorted(skins.iter()));
        if let Some(images) = &mut pictures.0 {
            new.add_images(pictures.1.read(sorted(skins.iter()), images));
        }
        *look = has_any.then(|| Arc::new(new));
    }
    let density = scale.drawn;
    let last = sorted(appearances.iter()).last();
    let mut theme = match last {
        Some(props) => Theme::new(props, density, look.clone()),
        None => Theme::new(&AppearanceProps::default(), density, look.clone()),
    };
    // The appearance only says what is there for everyone. Without a screen, nobody else knows.
    if let Some(main) = screens.as_ref().and_then(|s| s.main()) {
        theme.is_phone = main.is_phone();
    }
    // Strips only help if each pixel that is drawn is one of a display, and that is upright.
    let is_upright = |s: &crate::screens::Screen| s.turn == 0 && s.zoom <= 1.0;
    let mut all = screens.iter().flat_map(|screens| screens.iter());
    theme.is_exact = scale.drawn == scale.shown && all.all(|s| s.shown == scale.drawn);
    theme.has_strips &= theme.is_exact
        && (screens.iter()).all(|screens| screens.iter().all(is_upright))
        && match &software {
            Some(software) => software.paper.is_none(),
            None => device.is_none_or(|device| crate::gpu::can_be_atop(&device)),
        };
    if let Some(software) = software {
        theme.has_reduced_motion |= software.is_simple;
        theme.is_still = software.is_simple;
        // Faint lines and gray text would only be a few dots.
        let is_rough = software.paper.is_some_and(|p| !p.is_smooth());
        theme.has_contrast |= software.is_eink || is_rough;
        // Paper is white. `byo-settings` knows that, too, so this is only for as long as there is nobody who says it.
        theme.is_light |= software.is_eink && last.is_none();
        theme.is_bare = matches!(software.paper, Some(Screen::Mono | Screen::Inks(_)));
        theme.has_gray = match &software.paper {
            Some(Screen::Mono) => false,
            Some(Screen::Inks(inks)) => inks.all().iter().any(|ink| {
                let [b, g, r, _] = ink.color.to_le_bytes();
                r == g && g == b && !matches!(r, 0 | 255)
            }),
            _ => true,
        };
        theme.is_hard = is_rough;
        if is_rough {
            theme.text_contrast = 0.0;
        }
        theme.drawn = Drawn::new(&software);
    }
    if theme == *shown.get_or_insert(DEFAULT) {
        return;
    }
    *shown = Some(theme.clone());
    if let (Some(mut clear_color), Some(color)) = (clear_color, theme.color("backdrop")) {
        clear_color.0 = color;
    }
    shared::set(theme);
    views.iter_mut().for_each(|mut p| p.set_changed());
    texts.iter_mut().for_each(|mut p| p.set_changed());
    ttys.iter_mut().for_each(|mut p| p.set_changed());
    layers.iter_mut().for_each(|mut p| p.set_changed());
    windows.iter_mut().for_each(|mut p| p.set_changed());
}

/// PostUpdate system: have letters drawn as the theme says.
pub fn draw_letters(
    mut scale_cx: ResMut<bevy::text::ScaleCx>,
    mut atlases: ResMut<bevy::text::FontAtlasSet>,
    mut texts: Query<&mut bevy::text::TextFont>,
    #[cfg(feature = "gpu")] letters: Option<ResMut<bevy::ui_render::Letters>>,
) {
    let theme = current();
    if scale_cx.2.style != theme.text_style {
        scale_cx.2.style = theme.text_style;
        let is_hard = bevy::text::FontSmoothing::None;
        atlases.retain(|key, _| key.font_smoothing == is_hard);
        // Their font is the same, so nothing else would have them made again.
        for mut text in &mut texts {
            if text.font_smoothing != is_hard {
                text.set_changed();
            }
        }
    }
    #[cfg(feature = "gpu")]
    if let Some(mut letters) = letters {
        letters.set_if_neq(bevy::ui_render::Letters {
            contrast: theme.text_contrast,
            has_strips: theme.has_strips,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phones() {
        let props = AppearanceProps {
            device: Some("phone".into()),
            ..AppearanceProps::default()
        };
        let phone = Theme::new(&props, 1.0, None);
        assert_eq!(phone.size("control"), Some(34.0));
        assert_eq!(phone.size("item"), Some(44.0));
        assert_eq!(phone.size("track"), Some(8.0));
        assert_eq!(phone.text_size("sm"), Some(16.0));
        // A theme can only make them larger.
        let mut small = PaletteProps::default();
        small.apply_props(&[
            Prop::val("control-size", "23"),
            Prop::val("item-size", "60"),
            Prop::val("font-size", "11"),
        ]);
        let look = Look::new([&small].into_iter(), [].into_iter());
        let phone = Theme::new(&props, 1.0, Some(Arc::new(look)));
        assert_eq!(phone.size("control"), Some(34.0));
        assert_eq!(phone.size("item"), Some(60.0));
        assert_eq!(phone.text_size("sm"), Some(16.0));
    }

    #[test]
    fn small_text_of_whole_pixels() {
        use bevy::text::FontSmoothing::{AntiAliased, None as Whole};
        let with = |smoothing: &str, density| {
            let props = AppearanceProps {
                text_smoothing: Some(smoothing.into()),
                ..AppearanceProps::default()
            };
            Theme::new(&props, density, None)
        };
        for (value, density, size, is) in [
            ("18", 1.0, 17.0, Whole),
            ("18", 1.0, 18.0, AntiAliased),
            ("18", 2.0, 13.0, AntiAliased),
            ("off", 1.0, 900.0, Whole),
            ("on", 1.0, 9.0, AntiAliased),
            ("much", 1.0, 9.0, AntiAliased),
        ] {
            assert_eq!(with(value, density).smoothing(size), is, "{value}, {size}");
        }
        // With few colors, there is no choice.
        let few = Theme {
            is_hard: true,
            ..with("on", 1.0)
        };
        assert_eq!(few.smoothing(40.0), Whole);
    }

    #[test]
    fn names_in_toolbars() {
        let mut props = AppearanceProps {
            toolbar_look: Some("labels".into()),
            ..AppearanceProps::default()
        };
        let theme = Theme::new(&props, 1.0, None);
        assert_eq!(theme.size("toolbar"), Some(66.0));
        assert_eq!(theme.size("tool"), Some(32.0));
        props.device = Some("phone".into());
        assert_eq!(Theme::new(&props, 1.0, None).size("toolbar"), Some(52.0));
    }

    #[test]
    fn dark_and_light() {
        let light = Theme {
            is_light: true,
            ..DEFAULT
        };
        let luminance = |t: &Theme, name| t.color(name).unwrap().to_linear().luminance();
        for theme in [DEFAULT, light.clone()] {
            for (name, _) in GRAYS {
                assert!(theme.color(name).is_some(), "{name}");
            }
            // Text can be read on what it is on.
            for back in ["surface", "raised", "field", "titlebar", "control"] {
                let (a, b) = (luminance(&theme, "fg"), luminance(&theme, back));
                let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(contrast > 7.0, "{contrast} for {back}");
            }
        }
        assert!(luminance(&light, "surface") > luminance(&DEFAULT, "surface"));
        assert_eq!(DEFAULT.color("nothing"), None);
        assert_eq!(DEFAULT.color("nothing-line"), None);
        for name in OTHERS {
            assert!(DEFAULT.color(name).is_some(), "{name}");
        }
        // An outline is always a bit nearer to the text.
        assert!(luminance(&DEFAULT, "control-line") > luminance(&DEFAULT, "control"));
        assert!(luminance(&light, "control-line") < luminance(&light, "control"));
    }

    #[test]
    fn text_on_the_accent() {
        let on = |accent| {
            let theme = Theme { accent, ..DEFAULT };
            theme.color("on-accent").unwrap()
        };
        assert_eq!(on(ACCENT), Color::WHITE);
        assert_ne!(on(Color::srgb(1.0, 0.9, 0.2)), Color::WHITE);
    }

    #[test]
    fn pixels_only_where_they_look_good() {
        let props = [
            Prop::val("font", "A"),
            Prop::val("pixel-font", "P"),
            Prop::val("bold-font", "B"),
        ];
        let palette = PaletteProps::from_props(&props);
        let look = Arc::new(Look::new([&palette].into_iter(), [].into_iter()));
        let theme = |fonts: &str, density| {
            let props = AppearanceProps {
                pixel_fonts: Some(fonts.to_owned()),
                ..Default::default()
            };
            Theme::new(&props, density, Some(look.clone()))
        };
        assert_eq!(theme("auto", 1.0).pixel_font(), Some("P"));
        assert_eq!(theme("auto", 2.0).pixel_font(), None);
        assert_eq!(theme("always", 2.0).pixel_font(), Some("P"));
        assert_eq!(theme("never", 1.0).pixel_font(), None);
        assert_eq!(theme("auto", 1.0).bold_font(), Some("B"));
        assert_eq!(DEFAULT.pixel_font(), None);
    }

    #[test]
    fn without_a_color_it_is_multicolor() {
        for (accent, is_multicolor) in
            [("multicolor", true), ("#ec4899", false), ("#3b82f6", false)]
        {
            // Something else was chosen before.
            let mut props = AppearanceProps::from_props(&[Prop::val("accent", "#ff0000")]);
            props.apply_props(&[Prop::val("accent", accent)]);
            let theme = Theme::new(&props, 1.0, None);
            assert_eq!(theme.is_multicolor(), is_multicolor, "{accent}");
            let gray = theme.color("control-hover").unwrap().with_alpha(0.6);
            assert_eq!(theme.color("highlight") == Some(gray), is_multicolor);
            assert_eq!(theme.accent == ACCENT, accent == "multicolor", "{accent}");
        }
    }

    #[test]
    fn a_palette_counts_more() {
        let palette = [
            ("color-scheme", "light"),
            ("control", "#c0c0c0"),
            ("accent", "#000080"),
            ("edge-dark", "#808080"),
            ("control-size", "23"),
            ("control-radius", "1"),
            ("control-padding", "9"),
            ("font-size", "11"),
            ("effects", "flat"),
        ];
        let palette = palette.map(|(key, value)| Prop::val(key, value));
        let palette = PaletteProps::from_props(&palette);
        let look = Look::new([&palette].into_iter(), std::iter::empty());
        // It has only one scheme, so everything has that.
        let dark = AppearanceProps::default();
        let theme = Theme::new(&dark, 1.0, Some(Arc::new(look)));
        assert!(theme.is_light && theme.is_flat() && !theme.is_square());
        let color = |name| {
            theme
                .color(name)
                .unwrap()
                .to_srgba()
                .to_hex()
                .to_lowercase()
        };
        assert_eq!(color("control"), "#c0c0c0");
        assert_eq!(color("accent"), "#000080");
        assert_eq!(color("edge-dark"), "#808080");
        assert_eq!(theme.color("on-accent"), Some(Color::WHITE));
        assert!(!theme.is_multicolor());
        assert_ne!(theme.color("control-line"), DEFAULT.color("control-line"));
        assert_eq!(theme.size("control"), Some(23.0));
        assert_eq!(theme.size("control-lg"), Some(28.0), "it stays");
        assert_eq!(theme.corner("control"), Some(1.0));
        assert_eq!(theme.padding("control"), Some(9.0));
        let sizes = ["xs", "sm", "base", "2xl"].map(|name| theme.text_size(name).unwrap());
        assert_eq!(sizes, [10.0, 11.0, 13.0, 19.0]);
        assert_eq!(theme.with_scheme(false).props(None), theme.props(None));
    }

    /// Nobody can tell that there can be themes.
    #[test]
    fn without_a_palette_everything_is_as_usual() {
        assert_eq!(Theme::new(&AppearanceProps::default(), 1.0, None), DEFAULT);
        let empty = Theme {
            look: Some(Arc::new(Look::default())),
            ..DEFAULT
        };
        assert_eq!(empty.props(None), DEFAULT.props(None));
        assert_eq!(DEFAULT.text_size("xs"), Some(12.0));
        assert_eq!(DEFAULT.color("titlebar-end"), DEFAULT.color("titlebar"));
        assert_eq!(DEFAULT.color("on-titlebar"), DEFAULT.color("fg"));
        for theme in [&DEFAULT, &empty] {
            assert!(!theme.is_square() && !theme.is_flat());
        }
    }
}
