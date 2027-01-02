//! The buttons of a window, and the bar at the bottom for fingers.
//!
//! The buttons are three dots, until someone points at them. Then they grow into a cross, a
//! triangle and a circle on a tray: bad, elsewhere and good, in the colors of our logo. The
//! triangle points to where a window goes, which is the dock. The circle has a dot in it while someone holds Alt, as that button does the
//! opposite then. Only windows in the full screen have the bar at the bottom, see `swipe.rs`.

use std::io::{self, Write};

use byo::emitter::Emitter;
use byo::protocol::Prop;

use byo_kit::objects::{Object, is, text};
use byo_kit::{tr, trc};

use crate::signs::{Reach, STRIP_ASIDE, Signs};
use crate::window::{BAR, Decorations, Mode, Window};
use crate::zoom::Zoom;

/// One of the buttons in the tray
const CELL: f64 = 22.0;
/// The space at both ends of the tray, so that the outer ones fit into its corners
const END: f64 = 1.0;
/// How far the dots are from each other
const DOTS: f64 = 15.0;
/// How much of the window the bar at the bottom covers
const HANDLE: f64 = 20.0;
/// Windows that are narrower don't have it.
const HANDLE_FITS: f64 = 260.0;
/// How far the buttons in a title bar are from the side at most
const MOST_ASIDE: f64 = 8.0;
/// How far around a small button one can hit it, if there is space
const REACH: f64 = 6.0;

/// The color of a shape: that of our logo in the dark, and a deeper one that one can see on a
/// light tray
#[derive(Debug, Clone, Copy)]
struct Ink {
    dark: &'static str,
    light: &'static str,
}

const PINK: Ink = Ink {
    dark: "[#ff3366]",
    light: "[#f0144d]",
};
const YELLOW: Ink = Ink {
    dark: "[#ffcc00]",
    light: "[#e09600]",
};
const GREEN: Ink = Ink {
    dark: "[#00e600]",
    light: "[#00a82d]",
};

impl Ink {
    /// Classes for something in this color, such as `bg`, and how opaque it is in percent
    fn class(self, what: &str, opacity: u32) -> String {
        let Self { dark, light } = self;
        format!("dark:{what}-{dark}/{opacity} light:{what}-{light}/{opacity}")
    }
}

/// The tray is a bubble, like the buttons in toolbars, but one sees less of what is below it.
const TRAY_LOOK: &str = "skin-window-tray";
const NO_TRAY: &str = "bg-control/0 bubble-0 film-60 mirror-0";

/// Where the dock is, so where the triangle points
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    Left,
    Top,
    Right,
    #[default]
    Bottom,
}

/// How the tray opens: a bit too far, and back
const TRAY_MOVES: &str = "all spring(420,27), background-color 120ms";

/// How a shape appears: how far it is turned before, how large it is, and its spring. Each does it
/// in its own time.
fn entrance(action: &str) -> (i32, f64, &'static str) {
    match action {
        "close" => (-100, 0.4, "all spring(380,22)"),
        "minimize" => (-55, 0.4, "all spring(240,15) 50ms"),
        // One can't see it turn.
        _ => (0, 0.1, "all spring(460,17) 110ms"),
    }
}

fn tray_width(buttons: usize) -> f64 {
    buttons as f64 * CELL + 2.0 * END
}

impl Side {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "left" => Self::Left,
            "top" => Self::Top,
            "right" => Self::Right,
            "bottom" => Self::Bottom,
            _ => return None,
        })
    }

    /// The one that something takes the most space at: left, top, right or bottom
    pub fn of(reserved: [f64; 4]) -> Self {
        let sides = [Self::Left, Self::Top, Self::Right, Self::Bottom];
        let mut found = Self::Bottom;
        let mut most = 0.0;
        for (side, space) in sides.into_iter().zip(reserved) {
            if space > most {
                (found, most) = (side, space);
            }
        }
        found
    }

    /// How far to turn what points down, in degrees
    fn angle(self) -> i32 {
        match self {
            Self::Bottom => 0,
            Self::Left => 90,
            Self::Top => 180,
            Self::Right => -90,
        }
    }
}

/// Where the buttons at the top are
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Buttons {
    #[default]
    Left,
    Right,
    /// The one that closes the window is on the left, and the others on the right.
    Split,
    /// The one on the left opens the menu of the window, and closes it with a double click. The others are on the right.
    Menu,
    /// There is only that one.
    MenuOnly,
    /// The one that minimizes the window is on the left, and the one that closes it on the right. There are no others.
    SplitMinimize,
    /// The one that closes the window is on the left, and the one for its size on the right. There are no others.
    SplitZoom,
}

/// What a title bar looks like from far away
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BarShape {
    #[default]
    Bar,
    /// It is only as wide as what is in it, and stands on the window. See `tab.rs`.
    Tab,
    /// The title is in something that is higher than the bar, and sticks out of it.
    Bubble,
    /// It goes across the frame, up to the edge of the window. The frame only begins below it.
    Wide,
}

/// Where the menus of an app are shown
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Menus {
    /// Someone else does it, such as the panel.
    #[default]
    Elsewhere,
    /// Next to each other, below the title bar
    Rows,
    /// Behind a button in the title bar, or the toolbar of the app
    Button,
    /// Like one or the other, depending on the window, see [`Window::menus`]
    Auto,
}

/// What there is at the corners of the frame
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Corners {
    #[default]
    Plain,
    /// Lines across it, where the corners end
    Notches,
    /// Two bars at each, one along each side
    Arms,
}

/// What dialogs about a single window look like, which apps want as a `sheet`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sheets {
    /// They hang below the toolbar of that window.
    #[default]
    Sheet,
    /// Ordinary windows with a title bar, in front of that window
    Window,
    /// Boxes without a title bar, always at the same place of the screen
    Box,
}

/// How windows come and go, if they aren't opened from an icon
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Opening {
    /// At once, as nobody has said yet what someone wants. What has an icon still comes out of that.
    #[default]
    None,
    /// Nothing moves at all.
    Still,
    Fade,
    /// They also get a little larger or smaller.
    Zoom,
    /// Outlines fly between icons and windows.
    Outlines,
    /// The same, but only for windows that are minimized, and come back from that
    MinimizeOutlines,
    /// A title bar flies between windows and the taskbar, or to where a window is maximized.
    Title,
    /// They fade while they come a bit closer, and go down to the taskbar.
    Glass,
}

/// What follows the pointer while someone moves or resizes a window
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Moving {
    /// The window
    #[default]
    Live,
    /// Only a thin line around it
    Outline,
    /// One that is as wide as its frame
    Frame,
}

/// What is written on the buttons of windows, instead of signs
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Words {
    #[default]
    None,
    /// What they are called everywhere
    Usual,
    /// As the computer of a film would say it
    Stern,
}

/// How wide a letter on a button is at most, and the space around a word
const LETTER: f64 = 6.5;
const AROUND_WORD: f64 = 12.0;

impl Words {
    pub fn on(self, button: &str) -> Option<&'static str> {
        let text = match (self, button) {
            (Self::None, _) | (_, "menu") => return None,
            (Self::Stern, "close") => trc!("window", "Terminate"),
            (Self::Stern, "maximize") => trc!("window", "Maximize"),
            _ => spoken(button),
        };
        Some(text)
    }

    /// How wide a button with one of them is. Chinese characters and so on are twice as wide as letters.
    fn width(self, button: &str) -> Option<f64> {
        let wide = |c: char| {
            if c >= '\u{1100}' {
                2.0 * LETTER
            } else {
                LETTER
            }
        };
        let width: f64 = self.on(button)?.chars().map(wide).sum();
        Some((width + AROUND_WORD).round().min(110.0))
    }
}

/// What is the same for the controls of all windows
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Look {
    pub buttons: Buttons,
    pub signs: Signs,
    pub words: Words,
    pub corners: Corners,
    pub sheets: Sheets,
    /// On a phone, a page stays as large as it is behind a sheet. Otherwise, it goes back a bit, as if it was a card below it.
    pub stays_behind_sheets: bool,
    pub opening: Opening,
    pub moving: Moving,
    pub zoom: Zoom,
    /// The title is on the left, after the icon of the app.
    pub title_left: bool,
    /// The frame says something about the window below it.
    pub has_labels: bool,
    /// People read from right to left, so all in a title bar is at the other side: its parts are `dir-auto`, and left and right
    /// are where lines begin and end here.
    pub is_mirrored: bool,
    pub shape: BarShape,
    pub menus: Menus,
    /// Also windows with our buttons on top of their content have a title bar instead.
    pub has_titlebars: bool,
    pub sizes: Sizes,
    pub toolbars: Toolbars,
    /// The same without the names of what is in them
    pub plain_toolbars: Toolbars,
    /// There is a bar at the bottom in the full screen.
    pub has_handle: bool,
    pub dock: Side,
    /// Windows say that they are on a desktop, as the main screen is a phone.
    pub says_device: bool,
}

/// How high the toolbars of apps are, in whole pixels
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Toolbars([u16; 3]);

/// What apps call these in `bar-height`. Themes add `-size`.
const TOOLBARS: [&str; 3] = ["toolbar", "toolbar-md", "toolbar-sm"];

impl Default for Toolbars {
    fn default() -> Self {
        // The same as in the compositor
        Self([52, 48, 44])
    }
}

impl Toolbars {
    /// Which one an app means
    pub fn kind(name: &str) -> Option<usize> {
        TOOLBARS.iter().position(|n| *n == name)
    }

    pub fn height(self, kind: usize) -> f64 {
        self.0[kind].into()
    }

    fn read(size: impl Fn(&str) -> Option<f64>) -> Self {
        let mut all = Self::default();
        for (height, name) in all.0.iter_mut().zip(TOOLBARS) {
            if let Some(size) = size(&format!("{name}-size")) {
                *height = size.clamp(24.0, 200.0).round() as u16;
            }
        }
        all
    }

    /// The same with the names of what is in them. The compositor has that as `TOOL_NAMES`.
    fn with_names(self) -> Self {
        Self(self.0.map(|height| height + 14))
    }
}

/// How large what there is around the content is, in whole pixels
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sizes {
    bar: u16,
    /// Width and height of a button that isn't a dot
    button: (u16, u16),
    /// The width of the one that closes the window, if it has another one
    close: Option<u16>,
    /// The space between two buttons, if it isn't the usual one
    gap: Option<u16>,
    /// The frame around windows with such buttons, and how much of it is above the title bar and below the window
    frame: u16,
    frame_top: u16,
    frame_bottom: u16,
    /// The one around dialogs without a title bar
    frame_box: u16,
    /// How much higher than the title bar a bubble in it is
    raise: u16,
    /// How high the menus in a window are
    menus: u16,
}

/// How high the button is that opens all menus, and how far it is from what is before it
pub const MENUS_BUTTON: f64 = 24.0;
const MENUS_GAP: f64 = 4.0;

impl Default for Sizes {
    fn default() -> Self {
        Self::usual(Signs::Dots)
    }
}

impl Sizes {
    fn usual(signs: Signs) -> Self {
        let (bar, button) = match signs {
            Signs::Dots => (BAR as u16, (CELL as u16, 24)),
            Signs::Squares | Signs::Wedges => (26, (20, 18)),
            Signs::Flat => (40, (32, 32)),
            Signs::Boxes => (26, (16, 16)),
            Signs::Beads => (22, (14, 14)),
            Signs::Arrows | Signs::Blocks => (26, (22, 24)),
            Signs::Strip => (22, (28, 18)),
        };
        Self {
            bar,
            button,
            close: None,
            gap: None,
            frame: 4,
            frame_top: 4,
            frame_bottom: 4,
            frame_box: 4,
            raise: 5,
            menus: 24,
        }
    }

    /// `number` has what a theme or someone wants. That can be anything, so it only counts as far as one
    /// can still use the window.
    fn read(signs: Signs, number: impl Fn(&'static str) -> Option<f64>) -> Self {
        let usual = Self::usual(signs);
        let size = |name, usual, least: f64, most: f64| {
            number(name).map_or(usual, |n| n.clamp(least, most).round() as u16)
        };
        // The title has to fit, also with larger text, and so does the tray.
        let scale = number("text-scale").unwrap_or(1.0).clamp(1.0, 3.0);
        let tray: f64 = if signs == Signs::Dots { 28.0 } else { 0.0 };
        let bar = size(
            "titlebar-height",
            usual.bar,
            tray.max((16.0 * scale).ceil()),
            48.0,
        );
        let width = size("window-button-width", usual.button.0, 11.0, 48.0);
        let height = size("window-button-height", usual.button.1, 11.0, 32.0);
        let frame = size("window-frame-width", usual.frame, 1.0, 40.0);
        // Some of them are as high as the title bar.
        let space = if signs.is_flush() { 0 } else { 2 };
        Self {
            bar,
            button: (width, height.min(bar - space)),
            gap: number("window-button-gap").map(|n| n.clamp(0.0, 12.0).round() as u16),
            close: number("window-close-width").map(|n| n.clamp(11.0, 64.0).round() as u16),
            frame,
            frame_top: size("window-frame-top", frame, 1.0, 40.0),
            frame_bottom: size("window-frame-bottom", frame, 1.0, 40.0),
            frame_box: size("window-box-width", frame, 1.0, 40.0),
            raise: size("titlebar-raise", usual.raise, 0.0, 10.0),
            menus: size(
                "menu-bar-height",
                (24.0 * scale).ceil() as u16,
                (18.0 * scale).ceil(),
                60.0,
            ),
        }
    }
}

impl Look {
    /// The same on a phone, where windows have nothing around them that a theme could change
    pub fn on_phone(self) -> Self {
        // They have no names there.
        Self {
            menus: Menus::Button,
            opening: Opening::Zoom,
            toolbars: self.plain_toolbars,
            plain_toolbars: self.plain_toolbars,
            ..Self::default()
        }
    }

    /// The same for small panels, which have less around them than windows
    pub fn small(self) -> Self {
        let old = self.sizes;
        let less = |size: u16, least: f64| {
            let size = f64::from(size);
            (size * 0.88).round().max(least).min(size) as u16
        };
        let is_bead = self.signs == Signs::Beads;
        let sizes = Sizes {
            // Panels had much smaller ones there.
            bar: if is_bead {
                16.min(old.bar)
            } else {
                less(old.bar, 16.0)
            },
            button: match is_bead {
                true => (11, 11),
                false => (less(old.button.0, 11.0), less(old.button.1, 11.0)),
            },
            close: old.close.map(|width| less(width, 11.0)),
            frame_bottom: old.frame,
            raise: 0,
            ..old
        };
        Self {
            shape: BarShape::Bar,
            corners: Corners::Plain,
            // There is no space for them.
            words: Words::None,
            menus: Menus::Elsewhere,
            sizes,
            ..self
        }
    }

    /// What the `appearance` object says. It doesn't say anything about it without a theme, and then
    /// the setting counts.
    pub fn read(appearance: Option<&Object>, is_right: bool) -> Self {
        let value = |name| appearance.map_or("", |a| text(a, name));
        let plain_toolbars = Toolbars::read(|name| {
            let size = text(appearance?, name).parse::<f64>().ok();
            size.filter(|n| n.is_finite())
        });
        // Someone wants less motion.
        let is_calm = appearance.is_some_and(|a| is(a, "reduced-motion"));
        let signs = match value("window-signs") {
            "squares" => Signs::Squares,
            "flat" => Signs::Flat,
            "boxes" => Signs::Boxes,
            "arrows" => Signs::Arrows,
            "strip" => Signs::Strip,
            "beads" => Signs::Beads,
            "wedges" => Signs::Wedges,
            "blocks" => Signs::Blocks,
            _ => Signs::Dots,
        };
        let buttons = match (value("window-buttons"), signs) {
            ("left", _) => Buttons::Left,
            ("right", _) => Buttons::Right,
            ("split", _) => Buttons::Split,
            ("menu", _) => Buttons::Menu,
            ("menu-only", _) => Buttons::MenuOnly,
            ("split-minimize", _) => Buttons::SplitMinimize,
            ("split-zoom", _) => Buttons::SplitZoom,
            (_, Signs::Squares | Signs::Flat | Signs::Strip | Signs::Wedges) => Buttons::Right,
            (_, Signs::Boxes) => Buttons::Split,
            (_, Signs::Arrows | Signs::Blocks) => Buttons::Menu,
            _ if is_right => Buttons::Right,
            _ => Buttons::Left,
        };
        let number = |name| value(name).parse().ok().filter(|n: &f64| n.is_finite());
        let menus = match (value("menu-bar"), value("menu-bar-style")) {
            ("window", "button") => Menus::Button,
            ("window", "auto") => Menus::Auto,
            ("window", _) => Menus::Rows,
            _ => Menus::Elsewhere,
        };
        Self {
            buttons,
            signs,
            shape: match value("titlebar-shape") {
                "tab" if signs.has_frame() => BarShape::Tab,
                "bubble" if signs.has_frame() => BarShape::Bubble,
                "wide" if signs.has_frame() => BarShape::Wide,
                _ => BarShape::Bar,
            },
            menus,
            corners: match value("window-frame-corners") {
                "notches" => Corners::Notches,
                "arms" => Corners::Arms,
                _ => Corners::Plain,
            },
            words: match value("window-words") {
                _ if signs == Signs::Dots => Words::None,
                "usual" => Words::Usual,
                "stern" => Words::Stern,
                _ => Words::None,
            },
            sheets: match value("sheet-look") {
                "window" => Sheets::Window,
                "box" => Sheets::Box,
                _ => Sheets::Sheet,
            },
            stays_behind_sheets: value("sheet-backdrop") == "still",
            // Until it is known what someone wants, nothing moves.
            opening: match value("window-animation") {
                _ if appearance.is_none() => Opening::None,
                "none" => Opening::Still,
                "fade" => Opening::Fade,
                "glass" if is_calm => Opening::Fade,
                "glass" => Opening::Glass,
                "outlines" | "minimize-outlines" | "title" if is_calm => Opening::Still,
                "outlines" => Opening::Outlines,
                "minimize-outlines" => Opening::MinimizeOutlines,
                "title" => Opening::Title,
                _ => Opening::Zoom,
            },
            moving: match value("window-drag") {
                "outline" => Moving::Outline,
                "frame" => Moving::Frame,
                _ => Moving::Live,
            },
            zoom: match value("window-zoom") {
                "fit" => Zoom::Fit,
                "fill" => Zoom::Fill,
                _ => Zoom::Full,
            },
            sizes: Sizes::read(signs, number),
            toolbars: match value("toolbar-look") {
                "labels" => plain_toolbars.with_names(),
                _ => plain_toolbars,
            },
            plain_toolbars,
            title_left: value("window-title") == "left",
            has_labels: value("window-labels") == "frame",
            is_mirrored: byo_kit::localized::is_mirrored(),
            // Menus are below one.
            has_titlebars: value("titlebars") == "always" || menus == Menus::Rows,
            ..Self::default()
        }
    }

    /// Title bars have the icon of the app before the title. That of a file is there in any case.
    pub fn has_icons(&self) -> bool {
        self.title_left && self.signs != Signs::Boxes
    }

    /// A small sign after the title opens the menu of the window. Others have a button for it, or none.
    pub fn has_title_sign(&self) -> bool {
        self.signs == Signs::Flat && self.title_left && !self.has_menu_button()
    }

    /// Height of the title bars
    pub fn bar(&self) -> f64 {
        self.sizes.bar.into()
    }

    /// Width and height of one of the buttons
    pub fn button(&self) -> (f64, f64) {
        let (width, height) = self.sizes.button;
        (width.into(), height.into())
    }

    /// The one that closes the window can be wider than the others.
    pub fn button_width(&self, button: &str) -> f64 {
        if let Some(width) = self.words.width(button) {
            return width;
        }
        let own = self.sizes.close.filter(|_| button == "close");
        own.unwrap_or(self.sizes.button.0).into()
    }

    /// How wide the frame around windows is, and how high the part of it above the title bar
    pub fn frame(&self) -> (f64, f64) {
        (self.sizes.frame.into(), self.sizes.frame_top.into())
    }

    /// How high the part of the frame below windows is
    pub fn frame_bottom(&self) -> f64 {
        self.sizes.frame_bottom.into()
    }

    /// The width of the frame around a dialog without a title bar
    pub fn frame_box(&self) -> f64 {
        self.sizes.frame_box.into()
    }

    /// How far a bubble sticks out of the title bar
    pub fn raise(&self) -> f64 {
        self.sizes.raise.into()
    }

    /// How high the menus in a window are
    pub fn menus_height(&self) -> f64 {
        self.sizes.menus.into()
    }

    /// Windows have a frame around them, instead of a shadow and lines.
    pub fn has_frame(&self) -> bool {
        self.signs.has_frame()
    }

    /// The sides of the frame are there to move the window, like its title bar. It is resized at the
    /// corners.
    pub fn frame_moves(&self) -> bool {
        self.signs == Signs::Boxes
    }

    /// A button opens the menu of the window. Dots have no such shape.
    pub fn has_menu_button(&self) -> bool {
        matches!(self.buttons, Buttons::Menu | Buttons::MenuOnly) && self.signs != Signs::Dots
    }

    /// Whether the frames of windows have the same parts. Then only props of these change.
    pub fn is_built_like(&self, other: &Self) -> bool {
        let parts = |look: &Self| {
            let split = match look.buttons {
                Buttons::Split => 1,
                Buttons::SplitMinimize => 2,
                Buttons::SplitZoom => 3,
                Buttons::MenuOnly => 4,
                _ => 0,
            };
            (
                look.signs,
                look.sheets,
                (look.corners, look.words),
                (look.title_left, look.is_mirrored, look.has_labels),
                look.has_titlebars,
                (split, look.has_menu_button(), look.shape, look.menus),
                (look.sizes, look.says_device),
            )
        };
        parts(self) == parts(other)
    }
}

/// Buttons that are next to each other
pub struct Group {
    /// The part that they are in, and the one for their tray
    pub name: &'static str,
    tray: &'static str,
    pub is_right: bool,
    /// From left to right, or from right to left if [`Look::is_mirrored`]
    pub buttons: Vec<&'static str>,
}

/// What someone does with the controls of a window
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Use {
    /// The buttons are shown instead of the dots.
    pub is_open: bool,
    /// They were opened with a finger, which doesn't point at anything once it is gone.
    pub by_touch: bool,
    /// The one that the pointer is at
    pub at: Option<&'static str>,
    /// The finger that opened them doesn't press anything.
    pub skips_click: bool,
    /// The button that the pointer is at is pressed.
    pub is_down: bool,
    /// Someone holds Alt, so the button for the size does the opposite.
    pub has_alt: bool,
    /// Someone has clicked where the content does nothing with it.
    pub was_clicked: bool,
    /// Another window was active when something in this one was pressed.
    pub was_behind: bool,
}

/// How much of the edges and corners is covered
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Covered {
    pub top: f64,
    pub bottom: f64,
    /// How wide it is in the corners at the top
    pub left: f64,
    pub right: f64,
}

impl Covered {
    /// The corners are where they are on the screen, as the content isn't always turned around.
    pub fn props(&self) -> [Prop; 2] {
        let Self {
            top,
            bottom,
            left,
            right,
        } = self;
        [
            Prop::val("safe-area", format!("{top} 0 {bottom} 0")),
            Prop::val("safe-corners", format!("{left} {right} 0 0")),
        ]
    }
}

fn class(id: &str, class: &str) -> (String, Vec<Prop>) {
    (id.to_owned(), vec![Prop::val("class", class)])
}

impl Window {
    /// The buttons at the top
    pub fn groups(&self) -> Vec<Group> {
        let group = |name, tray, is_right, buttons: &[&'static str]| Group {
            name,
            tray,
            is_right,
            buttons: buttons.iter().copied().filter(|b| self.shows(b)).collect(),
        };
        match self.look.buttons {
            // An app only leaves a single place for them, which is at the right then.
            Buttons::Split if !self.has_place() => {
                let others = match self.look.signs {
                    Signs::Squares | Signs::Flat | Signs::Strip | Signs::Wedges => {
                        ["minimize", "maximize"]
                    }
                    _ => ["maximize", "minimize"],
                };
                let mut groups = vec![
                    group("buttons", "tray", false, &["close"]),
                    group("buttons2", "tray2", true, &others),
                ];
                groups.retain(|group| !group.buttons.is_empty());
                groups
            }
            // Dialogs have no menu, so theirs only closes them.
            Buttons::Menu | Buttons::MenuOnly
                if self.look.has_menu_button() && !self.has_place() =>
            {
                let first = if self.is_wrapped() { "close" } else { "menu" };
                let others: &[&str] = match self.look.buttons {
                    Buttons::Menu => &["minimize", "maximize"],
                    _ => &[],
                };
                let mut groups = vec![
                    group("buttons", "tray", false, &[first]),
                    group("buttons2", "tray2", true, others),
                ];
                groups.retain(|group| !group.buttons.is_empty());
                groups
            }
            Buttons::SplitMinimize | Buttons::SplitZoom if !self.has_place() => {
                let (left, right) = match self.look.buttons {
                    Buttons::SplitMinimize => ("minimize", "close"),
                    _ => ("close", "maximize"),
                };
                let mut groups = vec![
                    group("buttons", "tray", false, &[left]),
                    group("buttons2", "tray2", true, &[right]),
                ];
                groups.retain(|group| !group.buttons.is_empty());
                groups
            }
            // As far from the edge as they are dangerous
            Buttons::Right
            | Buttons::Split
            | Buttons::Menu
            | Buttons::MenuOnly
            | Buttons::SplitMinimize
            | Buttons::SplitZoom => {
                let buttons = ["minimize", "maximize", "close"];
                vec![group("buttons", "tray", true, &buttons)]
            }
            Buttons::Left => {
                let buttons = ["close", "minimize", "maximize"];
                vec![group("buttons", "tray", false, &buttons)]
            }
        }
    }

    fn shows(&self, button: &str) -> bool {
        if button == "menu" {
            // An app that wants no buttons at all doesn't want this one.
            return self.buttons.as_ref().is_none_or(|names| !names.is_empty());
        }
        (self.resizable || button != "maximize")
            && (!(self.is_wrapped() || self.is_tool) || button == "close")
            && (self.buttons.as_ref()).is_none_or(|names| names.iter().any(|n| n == button))
    }

    /// The app draws the title bar, and has left a place in it for our buttons.
    pub fn has_place(&self) -> bool {
        let is_drawn = self.is_undecorated() || self.is_sheet() || self.is_box();
        is_drawn && self.place.is_some() && !self.has_full_bar()
    }

    /// The height of the part at the top of the content where our buttons usually are. Sheets hang
    /// below it.
    pub fn toolbar(&self) -> f64 {
        let has_buttons = self.mode != Mode::Fullscreen || self.has_room();
        match self.decorations == Decorations::Overlay && has_buttons {
            true => self.bar_height(),
            false => 0.0,
        }
    }

    /// How much of that our buttons cover, which is nothing if they are in a title bar
    fn strip(&self) -> f64 {
        if self.bar() > 0.0 {
            0.0
        } else {
            self.toolbar()
        }
    }

    pub fn has_handle(&self) -> bool {
        self.look.has_handle
            && self.decorations == Decorations::Overlay
            && self.mode == Mode::Fullscreen
            && self.size.w >= HANDLE_FITS
    }

    /// In the full screen, it has a title bar for as long as the menu bar is shown, right below that, or while the pointer is
    /// at the top. What has a toolbar instead is pushed down by the menu bar, see `pushed.rs`.
    pub fn has_full_bar(&self) -> bool {
        self.below.is_some()
            && self.mode == Mode::Fullscreen
            && !self.is_sheet()
            && !self.is_pushed()
    }

    /// The height of what a button for the menus can be in
    pub fn around_buttons_without_menus(&self) -> f64 {
        self.title_bar().max(self.strip())
    }

    /// The height of what the buttons are in, or 0 if they aren't shown
    pub fn around_buttons(&self) -> f64 {
        match self.has_full_bar() {
            true => self.look.bar(),
            false if self.has_tab() => self.tab_height(),
            false => self.title_bar().max(self.strip()),
        }
    }

    /// How far the buttons are from the edge above them
    fn inset(&self) -> f64 {
        if self.look.signs == Signs::Strip {
            return 0.0;
        }
        let height = self.around_buttons();
        let (_, button) = self.look.button();
        ((height - button) / 2.0).floor().max(0.0)
    }

    /// With boxes, the title bar goes on in the frame above it and at its sides, up to the line at the
    /// outside, and ends above the line around the content. This is how much further left its buttons
    /// are for that, and how much further up all of it.
    pub fn moved(&self) -> (f64, f64) {
        if self.look.signs == Signs::Strip && self.mode == Mode::Floating && !self.has_place() {
            // It begins right below the line around the window.
            let (width, top) = self.look.frame();
            return (width - STRIP_ASIDE, top - 1.0);
        }
        let is_apart = self.look.signs != Signs::Boxes || self.look.shape == BarShape::Tab;
        if is_apart || self.bar() <= 0.0 || self.mode != Mode::Floating {
            return (0.0, 0.0);
        }
        let (width, top) = self.look.frame();
        (width, ((top + 1.0) / 2.0).floor())
    }

    /// How far they are from the edge at the side
    fn side_inset(&self) -> f64 {
        match self.bar() > 0.0 || self.has_full_bar() {
            true if self.look.signs == Signs::Boxes => 4.0,
            // Twice as far from the side as from the top. Those of 2002 were 9 pixels wide of it, and those of 2003 8.
            true if self.look.signs == Signs::Beads => (self.inset() * 2.0).max(6.0),
            // Small buttons in a high title bar would leave no space for the title otherwise.
            true => self.inset().min(MOST_ASIDE),
            false => self.inset(),
        }
    }

    fn gaps(&self, group: &Group) -> Vec<f64> {
        let before = [""].into_iter().chain(group.buttons.iter().copied());
        let pairs = before.zip(&group.buttons).enumerate();
        pairs
            .map(|(i, (before, button))| match i {
                0 => 0.0,
                // What is in one piece has none.
                _ if self.look.signs == Signs::Strip => 0.0,
                _ => (self.look.sizes.gap)
                    .map_or_else(|| self.look.signs.gap(before, button), f64::from),
            })
            .collect()
    }

    fn width_of(&self, group: &Group) -> f64 {
        match self.look.signs {
            Signs::Dots => tray_width(group.buttons.len()),
            _ => {
                let buttons = group.buttons.iter().map(|b| self.look.button_width(b));
                buttons.chain(self.gaps(group)).sum()
            }
        }
    }

    /// How wide the corners with the buttons are, at the left and at the right, with the badge there
    pub fn corners_with_buttons(&self) -> (f64, f64) {
        let (left, right) = self.corners();
        (left, right + self.badge_width())
    }

    /// The right one without the badge, which is next to it
    pub fn right_corner(&self) -> f64 {
        match self.has_place() || self.controls_in().is_none() {
            true => 0.0,
            false => self.corners().1,
        }
    }

    fn corners(&self) -> (f64, f64) {
        let (left, right) = self.corners_of_groups();
        // The button for the menus comes after them.
        match self.has_menus_button() {
            true => (left.max(MENUS_GAP) + MENUS_BUTTON + MENUS_GAP, right),
            false => (left, right),
        }
    }

    fn corners_of_groups(&self) -> (f64, f64) {
        let groups = self.groups();
        let width = |is_right: bool| {
            let group = groups.iter().find(|g| g.is_right == is_right);
            let aside = 2.0 * self.side_inset() - self.moved().0;
            group.map_or(0.0, |g| self.width_of(g) + aside)
        };
        (width(false), width(true))
    }

    pub fn covered(&self) -> Covered {
        self.covered_with(self.part_of_room())
    }

    /// The same once the toolbar has made all of its room for the buttons, or has it back
    pub fn covered_then(&self) -> Covered {
        match self.has_room() && !self.is_pushed() {
            true => self.covered_with(0.0),
            false => self.covered_with(1.0),
        }
    }

    /// `part` is how much of the space for the buttons there is.
    fn covered_with(&self, part: f64) -> Covered {
        if self.native.is_some() {
            // No button of ours is there.
            return Covered::default();
        }
        let top = self.strip();
        let (left, right) = match top > 0.0 {
            true => self.corners_with_buttons(),
            false => (0.0, 0.0),
        };
        let shown = |size: f64| match part < 1.0 {
            true => (size * part).round(),
            false => size,
        };
        let (left, right) = match self.look.is_mirrored {
            true => (right, left),
            false => (left, right),
        };
        Covered {
            top: shown(top),
            bottom: if self.has_handle() { HANDLE } else { 0.0 },
            left: shown(left),
            right: shown(right),
        }
    }

    /// The part that the buttons are in
    pub fn controls_in(&self) -> Option<&'static str> {
        match self.decorations {
            _ if self.has_full_bar() => Some("fullbar"),
            _ if self.bar() > 0.0 => Some("bar"),
            Decorations::Overlay => Some("root"),
            _ if self.has_place() => Some("root"),
            _ => None,
        }
    }

    /// Draw the buttons and the bar as they are now.
    pub fn draw_controls<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        if self.phone.is_some() {
            return self.draw_row_button(em);
        }
        if self.native.is_some() {
            return Ok(());
        }
        let part = |name: &str| format!("{}-{name}", self.prefix);
        let none: [Prop; 0] = [];
        if let Some(around) = self.controls_in() {
            em.patch_with("view", &part(around), &none, |em| self.draw_buttons(em))?;
        }
        match self.decorations {
            Decorations::Overlay => {
                em.patch_with("view", &part("root"), &none, |em| self.draw_handle(em))
            }
            _ => Ok(()),
        }
    }

    pub fn draw_buttons<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        let groups = self.groups();
        groups.iter().try_for_each(|g| self.draw_group(em, g))?;
        if self.has_menus_button() {
            let left = self.corners_of_groups().0.max(MENUS_GAP);
            // As high as the title, which can go beyond the title bar
            let raise = match self.title_bar() > 0.0 {
                true => self.title_raise() / 2.0 + self.moved().1,
                false => 0.0,
            };
            let top = ((self.around_buttons() - MENUS_BUTTON) / 2.0 - raise).round();
            self.draw_menus_button(em, left, top)?;
        }
        self.draw_badge(em)
    }

    fn draw_group<W: Write>(&self, em: &mut Emitter<W>, group: &Group) -> io::Result<()> {
        let width = self.width_of(group);
        let (left, up) = self.moved();
        // How much space there is around them
        let (inset, aside) = (self.inset(), self.side_inset());
        let (_, height) = self.look.button();
        let side = if group.is_right { "end" } else { "start" };
        let place = self.place.filter(|_| self.has_place());
        let (x, y) = match place {
            Some([x, y, w, h]) => (
                (x + (w - width) / 2.0).round(),
                (y + (h - height) / 2.0).round(),
            ),
            None => (aside - left, inset - up),
        };
        let hidden = match place.is_some() || self.around_buttons() > 0.0 {
            true => "",
            false => "hidden",
        };
        let fades = self.push_buttons_class();
        // An app only leaves space for the buttons themselves.
        let (ends, reach) = match self.look.signs {
            Signs::Dots => ("px-px", 0.0),
            _ if place.is_some() => ("", 0.0),
            _ => ("", inset.min(aside).min(REACH)),
        };
        let props = [
            Prop::val(
                "class",
                format!("absolute dir-auto flex-row {ends} {hidden}{fades}"),
            ),
            Prop::val("events", "pointerenter,pointerleave"),
            Prop::val("top", (y - reach).to_string()),
            Prop::val(
                if place.is_some() { "left" } else { side },
                (x - reach).to_string(),
            ),
            Prop::val("width", (width + 2.0 * reach).to_string()),
            Prop::val("height", (height + 2.0 * reach).to_string()),
        ];
        let id = format!("{}-{}", self.prefix, group.name);
        em.upsert_with("view", &id, &props, |em| {
            if self.look.signs == Signs::Dots {
                return self.draw_dots(em, group);
            }
            // What is between two of them belongs to both.
            let gaps = self.gaps(group);
            for (i, button) in group.buttons.iter().enumerate() {
                let half = |i: usize| gaps.get(i).map_or(reach, |gap| gap / 2.0);
                let reach = Reach {
                    left: if i == 0 { reach } else { half(i) },
                    right: half(i + 1),
                    along: reach,
                };
                let place = (i == 0, i + 1 == group.buttons.len());
                self.draw_sign(em, button, reach, place)?;
            }
            if self.look.signs == Signs::Strip {
                self.draw_strip(em, group)?;
            }
            Ok(())
        })
    }

    /// The lines of a strip: around it, and between its buttons
    fn draw_strip<W: Write>(&self, em: &mut Emitter<W>, group: &Group) -> io::Result<()> {
        let part = |name: String| format!("{}-{}-{name}", self.prefix, group.name);
        let (_, height) = self.look.button();
        let state = if self.looks_active() { "" } else { "-inactive" };
        let line = |name: &str| match state {
            "" => format!("absolute pointer-events-none skin-window-strip{name}"),
            _ => format!(
                "absolute pointer-events-none skin-window-strip{name} skin-window-strip{name}{state}"
            ),
        };
        let mut x = 0.0;
        for (i, button) in group.buttons.iter().enumerate() {
            if i > 0 {
                let props = [
                    Prop::val("class", line("-line")),
                    Prop::val("start", x.to_string()),
                    Prop::val("top", "0"),
                    Prop::val("width", "1"),
                    Prop::val("height", (height - 1.0).to_string()),
                ];
                em.upsert("view", &part(format!("line{i}")), &props)?;
            }
            x += self.look.button_width(button);
        }
        let around = format!(
            "{} left-0 top-0 w-full h-full rounded-b-[4px] border border-t-0",
            line("")
        );
        em.upsert(
            "view",
            &part("around".into()),
            &[Prop::val("class", around)],
        )
    }

    pub fn draw_dots<W: Write>(&self, em: &mut Emitter<W>, group: &Group) -> io::Result<()> {
        let buttons = &group.buttons;
        let is_open = self.usage.is_open;
        // It slides out from behind the dots.
        let (color, open_width) = match is_open {
            true => (TRAY_LOOK, tray_width(buttons.len())),
            false => (
                NO_TRAY,
                (buttons.len() as f64 - 1.0) * DOTS + CELL + 2.0 * END,
            ),
        };
        let tray = [
            Prop::val(
                "class",
                format!("absolute top-0 h-full rounded-full {color} pointer-events-none"),
            ),
            Prop::val(if group.is_right { "end" } else { "start" }, "0"),
            Prop::val("width", open_width.to_string()),
            Prop::val("transition", TRAY_MOVES),
        ];
        em.upsert("view", &format!("{}-{}", self.prefix, group.tray), &tray)?;
        for (i, button) in buttons.iter().enumerate() {
            // The dots are close to each other, and as far at the side as they get.
            let steps = match group.is_right {
                true => (buttons.len() - 1 - i) as f64,
                false => -(i as f64),
            };
            let shift = if is_open { 0.0 } else { steps * (CELL - DOTS) };
            self.draw_button(em, button, shift)?;
        }
        Ok(())
    }

    /// A dot that becomes a shape
    fn draw_button<W: Write>(
        &self,
        em: &mut Emitter<W>,
        action: &str,
        shift: f64,
    ) -> io::Result<()> {
        let part = |rest: &str| format!("{}-{action}{rest}", self.prefix);
        let is_open = self.usage.is_open;
        let is_at = self.usage.at == Some(action) && is_open;
        // The one that the pointer is at gets a bubble in its color, which gets stronger when it is pressed.
        let color = match action {
            "close" => PINK,
            "minimize" => YELLOW,
            _ => GREEN,
        };
        let back = match (is_at, self.usage.is_down) {
            (true, false) => format!("{} bubble", color.class("bg", 20)),
            (true, true) => format!("{} bubble", color.class("bg", 40)),
            _ => format!("{} bubble-0", color.class("bg", 0)),
        };
        let opacity = if is_open { 100 } else { 0 };
        let cell = [
            Prop::val(
                "class",
                "relative w-[22px] h-full shrink-0 items-center justify-center",
            ),
            Prop::val(
                "events",
                "pointerdown,pointerup,click,pointerenter,pointerleave",
            ),
            Prop::val("role", "button"),
            Prop::val("aria-label", spoken(action)),
        ];
        let moves = "transition-all duration-200 ease-out pointer-events-none";
        em.upsert_with("view", &part(""), &cell, |em| {
            let class = format!(
                "absolute left-px top-[2px] w-5 h-5 rounded-full {back} transition-all duration-100 \
                 pointer-events-none"
            );
            em.upsert("view", &part("back"), &[Prop::val("class", class)])?;
            let look = match self.active {
                _ if is_open => "scale-0 bg-fg-muted/0",
                true => "skin-window-dot skin-window-dot-active",
                false => "skin-window-dot",
            };
            let dot = [
                Prop::val(
                    "class",
                    format!("absolute left-[7px] top-2 w-2 h-2 rounded-full {look} {moves}"),
                ),
                Prop::val("translate-start", shift.to_string()),
            ];
            em.upsert("view", &part("dot"), &dot)?;
            let turned = match action {
                "minimize" => self.look.dock.angle(),
                _ => 0,
            };
            // In the full screen, it always leaves that.
            let is_other = self.usage.has_alt && is_open && self.mode != Mode::Fullscreen;
            let sign = match action {
                "maximize" if is_other => "maximize-other",
                _ => action,
            };
            let (turn, small, spring) = entrance(action);
            // The shapes are drawn larger than they are shown, with thicker lines. They go at once,
            // all together.
            let (turned, scale, moves) = match is_open {
                true if is_at => (turned, 0.88, "all spring(500,20)"),
                true => (turned, 0.76, spring),
                false => (turned + turn, small, "all 140ms ease-out"),
            };
            let shape = [
                Prop::val("class", "relative w-3 h-3 shrink-0 pointer-events-none"),
                Prop::val("scale", scale.to_string()),
                Prop::val("transition", moves),
                Prop::val("translate-start", shift.to_string()),
                Prop::val("rotate", format!("{turned}deg")),
            ];
            em.upsert_with("view", &part("shape"), &shape, |em| {
                for (id, props) in lines(sign, color, opacity) {
                    em.upsert("view", &part(&id), &props)?;
                }
                Ok(())
            })
        })
    }

    pub fn draw_handle<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        let part = |name: &str| format!("{}-{name}", self.prefix);
        let is_shown = self.has_handle();
        let hidden = if is_shown { "" } else { "hidden" };
        let around = [Prop::val(
            "class",
            format!(
                "absolute left-0 bottom-0 w-full h-14 flex-row justify-center items-end pointer-events-none {hidden}"
            ),
        )];
        em.upsert_with("view", &part("swipe"), &around, |em| {
            // Fingers need more than what one sees.
            let handle = [
                Prop::val(
                    "class",
                    "flex-row items-end justify-center pointer-events-auto w-44 h-6 pb-[7px]",
                ),
                Prop::val(
                    "events",
                    "pointerdown,pointerenter,pointermove,pointerup,lostpointercapture",
                ),
            ];
            em.upsert_with("view", &part("handle"), &handle, |em| {
                // It can be seen on anything, but doesn't have to be all the time.
                let look = match self.rests {
                    true => "skin-window-handle skin-window-handle-resting",
                    false => "skin-window-handle",
                };
                let line = if self.rests { "0.12" } else { "0.4" };
                let pill = [
                    Prop::val(
                        "class",
                        format!(
                            "w-32 h-[5px] rounded-full transition-all duration-200 ease-out {look}"
                        ),
                    ),
                    Prop::val("outline", format!("hairline rgba(0,0,0,{line})")),
                ];
                em.upsert("view", &part("pill"), &pill)
            })
        })
    }
}

/// The parts of a shape that is 12 by 12 pixels. `maximize-other` is `maximize` while someone holds Alt.
fn lines(action: &str, color: Ink, opacity: u32) -> Vec<(String, Vec<Prop>)> {
    let fades = "transition-colors duration-150";
    let (fill, border) = (color.class("bg", opacity), color.class("border", opacity));
    // Of a line that is `length` long, turned around its middle at `x` and `y`
    let line = |id: &str, length: f64, (x, y): (f64, f64), turn: i32| {
        // Edges are only smooth within a view, so there is a transparent border around it.
        let (thick, around) = (2.0, 1.0);
        let look = format!("absolute rounded-full border border-transparent {fill} {fades}");
        let (id, mut props) = class(id, &look);
        // Layout rounds to whole pixels, which would make some of them thicker than others, so it
        // gets whole numbers, and the rest is only moved.
        let left = 6.0 + x - length / 2.0 - around;
        let top = 6.0 + y - thick / 2.0 - around;
        for (name, value) in [
            ("left", left.floor()),
            ("top", top.floor()),
            ("width", length + 2.0 * around),
            ("height", thick + 2.0 * around),
            ("translate-x", left - left.floor()),
            ("translate-y", top - top.floor()),
        ] {
            props.push(Prop::val(name, format!("{value:.2}")));
        }
        props.push(Prop::val("rotate", format!("{turn}deg")));
        (id, props)
    };
    match action {
        "close" => {
            vec![
                line("a", 14.0, (0.0, 0.0), 45),
                line("b", 14.0, (0.0, 0.0), -45),
            ]
        }
        "minimize" => {
            // Each side is a third of the height from the center, which is a bit further up.
            let (far, up) = (4.0, -1.0);
            let (x, y) = (far * 0.866, far * 0.5);
            vec![
                line("a", 16.0, (0.0, up - far), 0),
                line("b", 16.0, (x, up + y), -60),
                line("c", 16.0, (-x, up + y), 60),
            ]
        }
        _ => {
            let ring = format!(
                "absolute left-[-0.5px] top-[-0.5px] w-[13px] h-[13px] rounded-full border-2 {border} {fades}"
            );
            // It gets a dot while the button does the opposite.
            let size = if action == "maximize-other" {
                "scale-100"
            } else {
                "scale-0"
            };
            let dot = format!(
                "absolute left-[3.5px] top-[3.5px] w-[5px] h-[5px] rounded-full {fill} {size} \
                 transition-all duration-150 ease-out"
            );
            vec![class("a", &ring), class("b", &dot)]
        }
    }
}

/// What a button is called for those who don't see it
fn spoken(action: &str) -> &'static str {
    match action {
        "close" => tr!("Close"),
        "minimize" => tr!("Minimize"),
        "maximize" => trc!("window", "Zoom"),
        _ => "",
    }
}
