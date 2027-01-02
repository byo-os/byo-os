//! What a backend has to draw: a tree of boxes, texts and widgets, each where it is in its parent. See `ENGINE.md`.
//!
//! All lengths are in logical pixels of the window, and all colors are sRGB with an alpha that isn't multiplied in.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Serialize;

pub use crate::events::seat::KeyLeft;

/// The same for as long as an object is there, and never that of another one
pub type NodeId = u64;
/// Another one if the picture changes
pub type ImageId = u64;
pub type FontId = u64;

/// Red, green, blue and alpha, each up to 1
pub type Rgba = [f32; 4];

/// What has changed since the last one
#[derive(Clone, Debug, Default, Serialize)]
pub struct Frame {
    pub windows: Vec<WindowState>,
    /// Those that are gone
    pub closed: Vec<NodeId>,
    /// What to do with windows, in this order
    pub asked: Vec<(NodeId, WindowAsk)>,
    /// Those that are new or different, each with all that it is. Parents come before what is in them.
    pub changed: Vec<Element>,
    pub removed: Vec<NodeId>,
    /// Those that something in `changed` uses for the first time
    pub images: Vec<(ImageId, Picture)>,
    pub fonts: Vec<(FontId, Font)>,
    /// Those that nothing uses any more
    pub unused: Vec<ImageId>,
    /// What the pointer looks like, in CSS, if that has changed
    pub cursor: Option<String>,
    /// Whether everything is light or dark, if that has changed. Widgets and title bars have to be as well.
    pub is_dark: Option<bool>,
    /// Whether the language goes from right to left, if that has changed. For menus, title bars and so on. Widgets have `rtl`.
    pub is_rtl: Option<bool>,
    /// Keys that nobody had a use for. A widget with the focus can use them, or the system.
    pub keys: Vec<KeyLeft>,
    /// Whether text can be typed now, if that has changed
    pub typing: Option<Typing>,
    /// Those that are new or different, each with all that is in it. See “Menus” in `platforms/WIDGETS.md`
    pub menus: Vec<Menu>,
    pub menus_gone: Vec<NodeId>,
    /// The same for questions and dialogs for files, see “Dialogs” there
    pub dialogs: Vec<Dialog>,
    pub dialogs_gone: Vec<NodeId>,
    /// What plays sound and videos, see “Players” there
    pub players: Vec<Player>,
    pub players_gone: Vec<NodeId>,
    /// What the app says about what it plays, in `media-player` objects, for the lock screen and so on
    pub playing: Vec<Player>,
    pub playing_gone: Vec<NodeId>,
    /// What the platform has to do and then tell about, such as making speech, see “Tasks” there
    pub tasks: Vec<Player>,
    pub tasks_gone: Vec<NodeId>,
    /// Something moves, so the next frame has to come soon.
    pub is_moving: bool,
}

impl Frame {
    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
            && self.closed.is_empty()
            && self.asked.is_empty()
            && self.changed.is_empty()
            && self.removed.is_empty()
            && self.cursor.is_none()
            && self.is_dark.is_none()
            && self.is_rtl.is_none()
            && self.keys.is_empty()
            && self.typing.is_none()
            && self.menus.is_empty()
            && self.menus_gone.is_empty()
            && self.dialogs.is_empty()
            && self.dialogs_gone.is_empty()
            && self.players.is_empty()
            && self.players_gone.is_empty()
            && self.playing.is_empty()
            && self.playing_gone.is_empty()
            && self.tasks.is_empty()
            && self.tasks_gone.is_empty()
    }
}

/// Something that the platform plays, shows as what plays, or does. What happens to it is an [`Input::Widget`](super::Input::Widget) with its ID.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Player {
    pub id: NodeId,
    /// How a `video` refers to it, in its prop `player`
    pub name: String,
    pub props: BTreeMap<String, String>,
}

/// A menu that the platform shows, or the menu bar of a window
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Menu {
    pub id: NodeId,
    /// The window that it is in, or that it is the bar of
    pub window: NodeId,
    pub is_bar: bool,
    /// What it opens next to, as `x y width height` in the window. It is below that, or a point.
    pub at: [f32; 4],
    pub props: BTreeMap<String, String>,
    pub items: Vec<MenuItem>,
}

/// A question, or a dialog for choosing files, a color or a font, that the platform shows
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Dialog {
    pub id: NodeId,
    /// The window that it is about, if there is one
    pub window: Option<NodeId>,
    /// `alert`, `files`, `color` or `font`
    pub kind: String,
    pub props: BTreeMap<String, String>,
    /// The buttons of an alert
    pub items: Vec<MenuItem>,
}

/// What happens to it is an [`Input::Widget`](super::Input::Widget) with its ID.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MenuItem {
    pub id: NodeId,
    pub props: BTreeMap<String, String>,
    /// What is in its submenu
    pub items: Vec<MenuItem>,
}

/// Something that takes text has the focus. That is when a keyboard on the screen is needed, and input methods.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Typing {
    pub is_on: bool,
    /// What has the focus. Input methods can show their words next to it.
    pub node: Option<NodeId>,
    /// Where the caret is in that, as `x y width height`, if it is drawn. Otherwise, all of it counts.
    pub caret: Option<[f32; 4]>,
    /// Such as `password`, `email`, `number` or `search`
    pub purpose: Option<String>,
}

/// How a window has to be. Its size only counts if it has changed: people can have made it another one since.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WindowState {
    /// That of the node with all that is in it
    pub id: NodeId,
    /// The ID of its object
    pub name: String,
    pub title: String,
    pub size: [f32; 2],
    pub min: [f32; 2],
    /// Without a limit, there is none.
    pub max: [Option<f32>; 2],
    pub is_resizable: bool,
    pub can_minimize: bool,
    pub app_id: Option<String>,
    pub parent: Option<NodeId>,
    pub is_modal: bool,
    /// `overlay`: what is in it goes below the title bar. `none`: there is none.
    pub decorations: Option<String>,
    /// There is a button with the menus of the app next to those of the window, if the platform has `menu-button`. Pressing it
    /// is an [`Input::Menu`](super::Input::Menu).
    pub has_menu_button: bool,
    /// A dialog in it has to be answered first, so what the platform has around the content is darker, and can't be used.
    pub is_waiting: bool,
    /// It was made after all others, or its size has changed.
    pub is_new_size: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum WindowAsk {
    Minimize,
    Maximize,
    Restore,
    Fullscreen,
    Raise,
    /// The pointer that is down drags it from now on.
    Move,
    /// The same with an edge, such as `bottom-right`
    Resize(&'static str),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Element {
    pub id: NodeId,
    /// The ID of its object, if it has one
    pub name: Option<String>,
    /// What it is in a widget, such as `content`. See `platforms/WIDGETS.md`
    pub slot: Option<String>,
    /// `None` for that of a window
    pub parent: Option<NodeId>,
    /// From the back to the front, which is also the order for Tab and screen readers unless something has a `z`
    pub children: Vec<NodeId>,
    /// `x y width height` in the parent, without `transform`
    pub rect: [f32; 4],
    /// Turned, scaled and so on around its center: `a b c d` as in CSS. Moving is in `rect`.
    pub transform: Option<[f32; 4]>,
    pub opacity: f32,
    /// What is in it is cut off at its edge: left and right, and above and below
    pub clips: [bool; 2],
    /// Also where its corners are round
    pub clips_corners: bool,
    /// Top left, top right, bottom right, bottom left
    pub radii: [f32; 4],
    /// Neither pointers nor screen readers see it
    pub is_inert: bool,
    /// `role` and what else begins with `aria-`, for screen readers
    pub aria: BTreeMap<String, String>,
    pub look: Look,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Look {
    /// It only has others in it.
    Nothing,
    Box(Box<BoxLook>),
    Text(Arc<Text>),
    Widget(Arc<Widget>),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct BoxLook {
    /// From the front to the back
    pub shadows: Vec<Shadow>,
    pub background: Rgba,
    /// On top of that, from the back to the front
    pub gradients: Vec<Gradient>,
    pub image: Option<ImageLook>,
    /// Top, right, bottom, left
    pub border: [f32; 4],
    pub border_colors: [Rgba; 4],
    /// Hard lines from the outside in, each a pixel wide: the color of the top and left, that of the bottom and right,
    /// and whether it is dotted. They are above the background.
    pub rings: Vec<(Rgba, Rgba, bool)>,
    /// Lines around it and in it, which take no space
    pub outlines: Vec<OutlineLook>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shadow {
    pub color: Rgba,
    pub x: f32,
    pub y: f32,
    /// As in CSS: twice the standard deviation
    pub blur: f32,
    pub spread: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OutlineLook {
    pub color: Rgba,
    pub width: f32,
    pub is_inside: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Gradient {
    pub shape: GradientShape,
    /// Where each color is, from 0 to 1 along the shape. They only go up.
    pub stops: Vec<(f32, Rgba)>,
    /// It begins again after the last one.
    pub repeats: bool,
}

/// In the box, from its top left corner
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum GradientShape {
    Linear { from: [f32; 2], to: [f32; 2] },
    Radial { center: [f32; 2], radius: [f32; 2] },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ImageLook {
    pub id: ImageId,
    /// All its pixels are multiplied with it.
    pub tint: Rgba,
    /// What of it goes where: `x y width height` in pixels of the picture, and in the box
    pub parts: Vec<([f32; 4], [f32; 4])>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Text {
    /// All that one can read, for screen readers
    pub content: String,
    /// Behind the letters
    pub below: Vec<Mark>,
    pub runs: Vec<GlyphRun>,
    /// Letters that are pictures, such as emoji: which one, which part of it, and where
    pub pictures: Vec<(ImageId, [f32; 4], [f32; 4])>,
    /// Over the letters, such as lines and carets
    pub above: Vec<Mark>,
    /// `x y` and the color of a shadow of all letters
    pub shadow: Option<([f32; 2], Rgba)>,
}

/// Letters of one font with one color
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GlyphRun {
    pub font: FontId,
    pub size: f32,
    pub color: Rgba,
    /// Which of the font, and where it stands on its baseline
    pub glyphs: Vec<(u16, f32, f32)>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Mark {
    pub rect: [f32; 4],
    pub color: Rgba,
    pub radius: f32,
}

/// See `platforms/WIDGETS.md`
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Widget {
    pub name: String,
    /// All that it has to know. Flags are `true`.
    pub props: std::collections::BTreeMap<String, String>,
    pub has_focus: bool,
}

/// 8 bits for each of red, green, blue and alpha, which isn't multiplied in
#[derive(Clone, Serialize)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    #[serde(skip)]
    pub pixels: Arc<Vec<u8>>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}×{})", self.width, self.height)
    }
}

/// A font as it is in its file
#[derive(Clone, Serialize)]
pub struct Font {
    #[serde(skip)]
    pub data: Arc<dyn AsRef<[u8]> + Send + Sync>,
    /// Which one, if there are several in the file
    pub index: u32,
    /// The name of its family, for those who can't open files of fonts
    pub family: String,
    /// Where it is on its axes, if it has some, such as `wght` at 600
    pub axes: Vec<(String, f32)>,
}

impl std::fmt::Debug for Font {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Font({} {:?})", self.family, self.axes)
    }
}
