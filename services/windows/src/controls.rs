//! The buttons of a window, and the bar at the bottom for fingers.
//!
//! The buttons are three dots, until someone points at them. Then they grow into a cross, a
//! triangle and a circle on a tray: bad, elsewhere and good, in the colors of our logo. The
//! triangle points to where a window goes, which is the dock. Only windows in the full screen have the
//! bar at the bottom, see `swipe.rs`.

use std::io::{self, Write};

use byo::emitter::Emitter;
use byo::protocol::Prop;

use byo_kit::objects::{Object, text};

use crate::signs::{Reach, Signs};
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
    /// At once
    #[default]
    None,
    Fade,
    /// They also get a little larger or smaller.
    Zoom,
}

/// What is the same for the controls of all windows
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Look {
    pub buttons: Buttons,
    pub signs: Signs,
    pub sheets: Sheets,
    pub opening: Opening,
    pub zoom: Zoom,
    /// The title is on the left, after the icon of the app.
    pub title_left: bool,
    /// Also windows with our buttons on top of their content have a title bar instead.
    pub has_titlebars: bool,
    pub sizes: Sizes,
    pub toolbars: Toolbars,
    /// There is a bar at the bottom in the full screen.
    pub has_handle: bool,
    pub dock: Side,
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
}

/// How large what there is around the content is, in whole pixels
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sizes {
    bar: u16,
    /// Width and height of a button that isn't a dot
    button: (u16, u16),
    /// The frame around windows with such buttons, and how much of it is above the title bar
    frame: u16,
    frame_top: u16,
}

impl Default for Sizes {
    fn default() -> Self {
        Self::usual(Signs::Dots)
    }
}

impl Sizes {
    fn usual(signs: Signs) -> Self {
        let (bar, button) = match signs {
            Signs::Dots => (BAR as u16, (CELL as u16, 24)),
            Signs::Squares => (26, (20, 18)),
            Signs::Boxes => (26, (16, 16)),
        };
        Self {
            bar,
            button,
            frame: 4,
            frame_top: 4,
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
        let width = size("window-button-width", usual.button.0, 11.0, 24.0);
        let height = size("window-button-height", usual.button.1, 11.0, 24.0);
        // There are two lines in it.
        let frame = size("window-frame-width", usual.frame, 2.0, 8.0);
        Self {
            bar,
            button: (width, height.min(bar - 2)),
            frame,
            frame_top: size("window-frame-top", frame, 2.0, 8.0),
        }
    }
}

impl Look {
    /// What the `appearance` object says. It doesn't say anything about it without a theme, and then
    /// the setting counts.
    pub fn read(appearance: Option<&Object>, is_right: bool) -> Self {
        let value = |name| appearance.map_or("", |a| text(a, name));
        let signs = match value("window-signs") {
            "squares" => Signs::Squares,
            "boxes" => Signs::Boxes,
            _ => Signs::Dots,
        };
        let buttons = match (value("window-buttons"), signs) {
            ("left", _) => Buttons::Left,
            ("right", _) => Buttons::Right,
            ("split", _) => Buttons::Split,
            (_, Signs::Squares) => Buttons::Right,
            (_, Signs::Boxes) => Buttons::Split,
            _ if is_right => Buttons::Right,
            _ => Buttons::Left,
        };
        let number = |name| value(name).parse().ok().filter(|n: &f64| n.is_finite());
        Self {
            buttons,
            signs,
            sheets: match value("sheet-look") {
                "window" => Sheets::Window,
                "box" => Sheets::Box,
                _ => Sheets::Sheet,
            },
            // Until it is known what someone wants, nothing moves.
            opening: match value("window-animation") {
                _ if appearance.is_none() => Opening::None,
                "none" => Opening::None,
                "fade" => Opening::Fade,
                _ => Opening::Zoom,
            },
            zoom: match value("window-zoom") {
                "fill" => Zoom::Fill,
                _ => Zoom::Fit,
            },
            sizes: Sizes::read(signs, number),
            toolbars: Toolbars::read(|name| {
                let size = text(appearance?, name).parse::<f64>().ok();
                size.filter(|n| n.is_finite())
            }),
            title_left: value("window-title") == "left",
            has_titlebars: value("titlebars") == "always",
            ..Self::default()
        }
    }

    /// Title bars have the icon of the app, or of a file, before the title.
    pub fn has_icons(&self) -> bool {
        self.title_left || self.signs == Signs::Boxes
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

    /// How wide the frame around windows is, and how high the part of it above the title bar
    pub fn frame(&self) -> (f64, f64) {
        (self.sizes.frame.into(), self.sizes.frame_top.into())
    }

    /// Windows have a frame around them, instead of a shadow and lines.
    pub fn has_frame(&self) -> bool {
        self.signs != Signs::Dots
    }

    /// The sides of the frame are there to move the window, like its title bar. It is resized at the
    /// corners.
    pub fn frame_moves(&self) -> bool {
        self.signs == Signs::Boxes
    }

    /// Whether the frames of windows have the same parts. Then only props of these change.
    pub fn is_built_like(&self, other: &Self) -> bool {
        let parts = |look: &Self| {
            let is_split = look.buttons == Buttons::Split;
            (
                look.signs,
                look.sheets,
                look.title_left,
                look.has_titlebars,
                is_split,
                look.sizes,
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
    is_right: bool,
    /// From left to right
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
                    Signs::Squares => ["minimize", "maximize"],
                    _ => ["maximize", "minimize"],
                };
                let mut groups = vec![
                    group("buttons", "tray", false, &["close"]),
                    group("buttons2", "tray2", true, &others),
                ];
                groups.retain(|group| !group.buttons.is_empty());
                groups
            }
            // As far from the edge as they are dangerous
            Buttons::Right | Buttons::Split => {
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
        (self.resizable || button != "maximize")
            && (!self.is_wrapped() || button == "close")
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
        match self.decorations == Decorations::Overlay && self.mode != Mode::Fullscreen {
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

    /// In the full screen, it has a title bar for as long as the menu bar is shown, right below that.
    pub fn has_full_bar(&self) -> bool {
        self.below > 0.0 && self.mode == Mode::Fullscreen && !self.is_sheet()
    }

    /// The height of what the buttons are in, or 0 if they aren't shown
    pub fn around_buttons(&self) -> f64 {
        match self.has_full_bar() {
            true => self.look.bar(),
            false => self.bar().max(self.strip()),
        }
    }

    /// How far the buttons are from the edge above them
    fn inset(&self) -> f64 {
        let height = self.around_buttons();
        let (_, button) = self.look.button();
        ((height - button) / 2.0).floor().max(0.0)
    }

    /// With boxes, the title bar goes on in the frame above it and at its sides, up to the line at the
    /// outside, and ends above the line around the content. This is how much further left its buttons
    /// are for that, and how much further up all of it.
    pub fn moved(&self) -> (f64, f64) {
        if self.look.signs != Signs::Boxes || self.bar() <= 0.0 || self.mode != Mode::Floating {
            return (0.0, 0.0);
        }
        let (width, top) = self.look.frame();
        (width, ((top + 1.0) / 2.0).floor())
    }

    /// How far they are from the edge at the side
    fn side_inset(&self) -> f64 {
        match self.bar() > 0.0 || self.has_full_bar() {
            true if self.look.signs == Signs::Boxes => 4.0,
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
                _ => self.look.signs.gap(before, button),
            })
            .collect()
    }

    fn width_of(&self, group: &Group) -> f64 {
        match self.look.signs {
            Signs::Dots => tray_width(group.buttons.len()),
            _ => {
                let (button, _) = self.look.button();
                group.buttons.len() as f64 * button + self.gaps(group).iter().sum::<f64>()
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
        let groups = self.groups();
        let width = |is_right: bool| {
            let group = groups.iter().find(|g| g.is_right == is_right);
            let aside = 2.0 * self.side_inset() - self.moved().0;
            group.map_or(0.0, |g| self.width_of(g) + aside)
        };
        (width(false), width(true))
    }

    pub fn covered(&self) -> Covered {
        let top = self.strip();
        let (left, right) = match top > 0.0 {
            true => self.corners_with_buttons(),
            false => (0.0, 0.0),
        };
        Covered {
            top,
            bottom: if self.has_handle() { HANDLE } else { 0.0 },
            left,
            right,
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
        self.draw_badge(em)
    }

    fn draw_group<W: Write>(&self, em: &mut Emitter<W>, group: &Group) -> io::Result<()> {
        let width = self.width_of(group);
        let (left, up) = self.moved();
        // How much space there is around them
        let (inset, aside) = (self.inset(), self.side_inset());
        let (_, height) = self.look.button();
        let side = if group.is_right { "right" } else { "left" };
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
        // An app only leaves space for the buttons themselves.
        let (ends, reach) = match self.look.signs {
            Signs::Dots => ("px-px", 0.0),
            _ if place.is_some() => ("", 0.0),
            _ => ("", inset.min(aside).min(REACH)),
        };
        let props = [
            Prop::val("class", format!("absolute flex-row {ends} {hidden}")),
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
                self.draw_sign(em, button, reach)?;
            }
            Ok(())
        })
    }

    fn draw_dots<W: Write>(&self, em: &mut Emitter<W>, group: &Group) -> io::Result<()> {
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
            Prop::val(if group.is_right { "right" } else { "left" }, "0"),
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
                Prop::val("translate-x", shift.to_string()),
            ];
            em.upsert("view", &part("dot"), &dot)?;
            let turned = match action {
                "minimize" => self.look.dock.angle(),
                _ => 0,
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
                Prop::val("translate-x", shift.to_string()),
                Prop::val("rotate", format!("{turned}deg")),
            ];
            em.upsert_with("view", &part("shape"), &shape, |em| {
                for (id, props) in lines(action, color, opacity) {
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

/// The parts of a shape that is 12 by 12 pixels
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
            vec![class(
                "a",
                &format!(
                    "absolute left-[-0.5px] top-[-0.5px] w-[13px] h-[13px] rounded-full border-2 {border} {fades}"
                ),
            )]
        }
    }
}
