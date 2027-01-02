//! Controls that look like those of Windows. Each has a small file that says how large it is, what it is made of, and
//! what is where. What a pointer does with them is in `act.rs`.

mod act;
mod button;
mod checkbox;
mod list_item;
mod progress;
mod radio;
mod scroll_bar;
mod segmented;
mod select;
mod slider;
mod source_item;
mod stepper;
mod tabs;
mod text_frame;
mod tool;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use byo_compositor::engine::{Asking, Measured, NodeId, Rgba, Widget};
use windows::Win32::Graphics::Gdi::{
    COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETKEYBOARDCUES, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::BOOL;

pub use act::{Around, Said};
pub use source_item::can_close;
pub use tool::is_tool;

use crate::scene::is_dark;
use crate::theme::{Align, Class, Piece, Theme, What, system};

/// A part of a widget, and where it is in it, in pixels
pub struct Placed {
    pub piece: Piece,
    pub x: i32,
    pub y: i32,
    /// What it looked like before, and how far it is away from that, up to 1
    pub fade: Option<(Piece, f32)>,
}

#[derive(Clone, Copy)]
pub struct Props<'a>(pub &'a BTreeMap<String, String>);

impl<'a> Props<'a> {
    pub fn get(self, key: &str) -> Option<&'a str> {
        self.0.get(key).map(String::as_str)
    }

    pub fn has(self, key: &str) -> bool {
        self.get(key).is_some_and(|v| v != "false")
    }

    pub fn number(self, key: &str) -> Option<f64> {
        self.get(key)?.parse().ok().filter(|n: &f64| n.is_finite())
    }

    pub fn label(self) -> &'a str {
        self.get("label").unwrap_or_default()
    }

    /// What it is called for screen readers
    pub fn name(self) -> &'a str {
        self.get("aria-label").unwrap_or(self.label())
    }

    /// What a hint says about it
    pub fn hint(self) -> Option<&'a str> {
        let name = tool::is_unnamed(self).then(|| self.name());
        self.get("tooltip").or(name).filter(|text| !text.is_empty())
    }

    pub fn options(self) -> Vec<Choice<'a>> {
        let lines = self.get("options").unwrap_or_default().lines();
        lines
            .filter_map(|line| match line.split_once('=') {
                Some((value, label)) => Some(Choice::Option { value, label }),
                None => (line == "-").then_some(Choice::Separator),
            })
            .collect()
    }

    /// Only those that one can choose: value and label
    pub fn choices(self) -> Vec<(&'a str, &'a str)> {
        let all = self.options().into_iter();
        all.filter_map(|choice| match choice {
            Choice::Option { value, label } => Some((value, label)),
            Choice::Separator => None,
        })
        .collect()
    }

    pub fn range(self) -> (f64, f64) {
        let min = self.number("min").unwrap_or(0.0);
        (min, self.number("max").unwrap_or(1.0).max(min))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice<'a> {
    Option { value: &'a str, label: &'a str },
    Separator,
}

/// The states that nearly all parts have, with these numbers
pub const NORMAL: i32 = 1;
pub const HOT: i32 = 2;
pub const PRESSED: i32 = 3;
pub const DISABLED: i32 = 4;

/// Where our layout has space in a widget for what it draws, in pixels
#[derive(Clone, Copy, Debug, Default)]
pub struct Boxes {
    /// For its symbol. None if something else is there.
    pub start: Option<[i32; 4]>,
    pub label: Option<[i32; 4]>,
}

/// Where and how large one is drawn
pub struct Canvas<'a> {
    pub size: [i32; 2],
    pub scale: f32,
    pub behind: Rgba,
    pub theme: &'a Theme,
    pub boxes: Boxes,
}

/// What it takes to draw or measure one, and what it consists of afterwards. Everything is in pixels.
pub struct Drawing<'a> {
    pub props: Props<'a>,
    /// What it shows, which someone may have changed since the props came
    pub value: Option<&'a str>,
    pub size: [i32; 2],
    pub dpi: u32,
    pub theme: &'a Theme,
    is_dark: bool,
    hover: Option<usize>,
    pressed: Option<usize>,
    has_focus: bool,
    /// Its window is the one that someone uses.
    is_active: bool,
    boxes: Boxes,
    /// All of it is turned around, once it has been drawn from left to right.
    is_rtl: bool,
    /// For what moves by itself, in seconds
    pub time: f32,
    out: Vec<(Piece, i32, i32)>,
}

impl<'a> Drawing<'a> {
    fn new(
        props: Props<'a>,
        value: Option<&'a str>,
        size: [i32; 2],
        dpi: u32,
        theme: &'a Theme,
    ) -> Self {
        Self {
            props,
            value,
            size,
            dpi,
            theme,
            is_dark: false,
            hover: None,
            pressed: None,
            has_focus: false,
            is_active: false,
            boxes: Boxes::default(),
            is_rtl: props.has("rtl"),
            time: 0.0,
            out: Vec::new(),
        }
    }

    /// From the pixels of a small screen to those of this one
    pub fn px(&self, value: f32) -> i32 {
        (value * self.dpi as f32 / 96.0).round() as i32
    }

    pub fn text_size(&self, text: &str) -> [i32; 2] {
        self.theme.measure(text, self.dpi)
    }

    /// The state of one of its parts
    pub fn state(&self, part: usize) -> i32 {
        if self.props.has("disabled") {
            DISABLED
        } else if self.pressed == Some(part) {
            PRESSED
        } else if self.hover == Some(part) && self.pressed.is_none() {
            HOT
        } else {
            NORMAL
        }
    }

    /// The color of text that is on nothing but the window
    pub fn ink(&self) -> [u8; 3] {
        match (self.props.has("disabled"), self.is_dark) {
            (true, _) => system(COLOR_GRAYTEXT),
            (_, true) => [255; 3],
            _ => system(COLOR_BTNTEXT),
        }
    }

    /// The color of text that is less important
    fn faint(&self) -> [u8; 3] {
        match self.is_dark {
            // That of `fg-muted` in `look.toml`, as Windows has no dark colors with names
            true => [0xc5; 3],
            false => system(COLOR_GRAYTEXT),
        }
    }

    /// The color of text that stands out. In the dark, white does.
    fn accent(&self) -> [u8; 3] {
        match self.is_dark {
            true => self.ink(),
            false => system(COLOR_HOTLIGHT),
        }
    }

    /// The color of text that is on a part
    pub fn ink_on(&self, class: Class, part: (i32, i32)) -> [u8; 3] {
        let known = self.theme.text_color(class, part, self.is_dark, self.dpi);
        known.unwrap_or_else(|| match self.props.has("disabled") {
            true => system(COLOR_GRAYTEXT),
            false => system(COLOR_BTNTEXT),
        })
    }

    pub fn part(&mut self, class: Class, (part, state): (i32, i32), at: [i32; 4]) {
        let is_dark = self.is_dark;
        self.put(
            What::Part {
                class,
                part,
                state,
                is_dark,
            },
            at,
        );
    }

    pub fn text(&mut self, text: &str, color: [u8; 3], align: Align, at: [i32; 4]) {
        if !text.is_empty() {
            let text = text.to_owned();
            self.put(What::Text { text, color, align }, at);
        }
    }

    /// The symbol that the font of Windows has for its `icon`
    fn sign_of_icon(&self) -> Option<char> {
        // One of ours is in it already, which only needs the space.
        if self.props.has("drawn-icon") {
            return Some(' ');
        }
        self.theme.sign(self.props.get("icon")?, self.dpi)
    }

    /// One of these symbols, in a square
    fn sign(&mut self, sign: char, color: [u8; 3], at: [i32; 4]) {
        let is_turned = self.props.has("mirrored-icon");
        self.put(
            What::Sign {
                sign,
                color,
                is_turned,
            },
            at,
        );
    }

    /// The dots of the focus, if it has it
    pub fn focus(&mut self, at: [i32; 4]) {
        if self.has_focus {
            let color = self.ink();
            self.put(What::Focus { color }, at);
        }
    }

    fn put(&mut self, what: What, [x, y, width, height]: [i32; 4]) {
        if width > 0 && height > 0 {
            let piece = Piece {
                what,
                width,
                height,
                dpi: self.dpi,
            };
            self.out.push((piece, x, y));
        }
    }

    /// Turn everything around if it goes from right to left.
    fn turn(&mut self) {
        if !self.is_rtl {
            return;
        }
        for (piece, x, _) in &mut self.out {
            *x = self.size[0] - *x - piece.width;
            if let What::Text { align, .. } = &mut piece.what {
                *align = match align {
                    Align::Start => Align::End,
                    Align::Center => Align::Center,
                    Align::End => Align::Start,
                };
            }
        }
    }

    /// How high it is by its `size`, with the usual one in the middle
    pub fn height(&self) -> i32 {
        self.px(match self.props.get("size") {
            Some("sm") => 21.0,
            Some("lg") => 28.0,
            Some("xl") => 34.0,
            _ => 23.0,
        })
        .max(self.text_size("")[1] + self.px(6.0))
    }
}

/// How one kind works. `hit` says which of its parts is at a point.
struct Kind {
    size: fn(&Drawing) -> [i32; 2],
    draw: fn(&mut Drawing),
    hit: fn(&Drawing, i32, i32) -> Option<usize>,
}

fn kind(name: &str) -> Option<Kind> {
    macro_rules! kind {
        ($file:ident) => {
            Some(Kind {
                size: $file::size,
                draw: $file::draw,
                hit: $file::hit,
            })
        };
    }
    match name {
        "button" => kind!(button),
        "checkbox" => kind!(checkbox),
        "list-item" => kind!(list_item),
        "progress-bar" => kind!(progress),
        "radio-group" => kind!(radio),
        "scroll-bar" => kind!(scroll_bar),
        "segmented" => kind!(segmented),
        "select" => kind!(select),
        "slider" => kind!(slider),
        "source-item" => kind!(source_item),
        "stepper" => kind!(stepper),
        "tabs" => kind!(tabs),
        "text-frame" => kind!(text_frame),
        _ => None,
    }
}

/// Whether the app can have anything in it. Pointers go to the engine then, as if we had drawn it.
pub fn is_container(name: &str) -> bool {
    matches!(
        name,
        "toolbar" | "button-group" | "source-item" | "list-item" | "text-frame"
    )
}

/// Rows of lists, which can look different while a pointer is on anything in them
pub fn is_row(name: &str) -> bool {
    matches!(name, "source-item" | "list-item")
}

/// For those with only one part
fn whole(d: &Drawing, x: i32, y: i32) -> Option<usize> {
    (x >= 0 && y >= 0 && x < d.size[0] && y < d.size[1]).then_some(0)
}

/// Parts that a widget needs to be drawn: class, part and state
type Needed = [(Class, i32, i32)];

const NEEDED: &[(&str, &Needed)] = &[
    ("button", &[(Class::Button, 1, 1)]),
    ("checkbox", &[(Class::Button, 3, 1), (Class::Button, 3, 9)]),
    ("radio-group", &[(Class::Button, 2, 5)]),
    ("segmented", &[(Class::Toolbar, 1, 5)]),
    ("tabs", &[(Class::Tab, 1, 1), (Class::Tab, 1, 3)]),
    ("select", &[(Class::Combobox, 6, 1)]),
    (
        "slider",
        &[(Class::Trackbar, 1, 1), (Class::Trackbar, 3, 1)],
    ),
    ("stepper", &[(Class::Spin, 1, 1), (Class::Spin, 2, 1)]),
    (
        "scroll-bar",
        &[(Class::ScrollBar, 1, 1), (Class::ScrollBar, 3, 1)],
    ),
    (
        "progress-bar",
        &[(Class::Progress, 1, 1), (Class::Progress, 5, 1)],
    ),
    // Nothing of these two is from the visual style, but of the buttons in them.
    ("toolbar", &[(Class::Toolbar, 1, 2)]),
    ("button-group", &[(Class::Toolbar, 1, 2)]),
    (
        "source-item",
        &[(Class::TreeView, 1, 3), (Class::TreeView, 2, 2)],
    ),
    ("list-item", &[(Class::TreeView, 1, 3)]),
    ("text-frame", &[(Class::Edit, 6, 1)]),
];

/// The names of those that Windows can draw here
pub fn types(theme: &Theme) -> Vec<String> {
    let can = |(class, part, state): &(Class, i32, i32)| {
        let what = What::Part {
            class: *class,
            part: *part,
            state: *state,
            is_dark: false,
        };
        theme.can_draw(&Piece {
            what,
            width: 24,
            height: 24,
            dpi: 96,
        })
    };
    let drawn = NEEDED.iter().filter(|(_, parts)| parts.iter().all(can));
    drawn.map(|(name, _)| (*name).to_owned()).collect()
}

/// Tells the engine how large they want to be
pub struct Sizes {
    pub theme: Rc<Theme>,
}

impl byo_compositor::engine::Widgets for Sizes {
    fn measure(&mut self, widget: &Asking) -> Measured {
        let Some(kind) = kind(widget.name) else {
            return Measured::default();
        };
        let scale = widget.scale;
        let props = Props(&widget.props.0);
        let d = Drawing::new(props, props.get("value"), [0; 2], dpi(scale), &self.theme);
        let [width, height] = (kind.size)(&d).map(|v| v as f32 / scale);
        // What isn't in a toolbar any more because of its width is up to the daemon.
        let can_shrink = match widget.name {
            "button" => !is_tool(props),
            name => matches!(name, "select" | "slider" | "progress-bar"),
        };
        Measured {
            width,
            height,
            min_width: can_shrink.then_some(width.min(40.0)),
            ..Default::default()
        }
    }
}

/// What the daemon has to know if there is no symbol for the icon of one, so that it puts one of ours there
pub fn missing_icon(node: NodeId, widget: &Widget, theme: &Theme) -> Option<Said> {
    let props = Props(&widget.props);
    let needs_it = widget.name == "source-item" || widget.name == "button" && is_tool(props);
    let icon = props.get("icon").filter(|i| needs_it && !i.is_empty())?;
    if props.has("drawn-icon") || theme.sign(icon, 96).is_some() {
        return None;
    }
    let all = [("icon", icon.to_owned()), ("size", "16".to_owned())];
    Some(Said::Event {
        node,
        event: "no-icon",
        props: all.map(|(k, v)| (k.to_owned(), v)).into(),
    })
}

pub fn dpi(scale: f32) -> u32 {
    (scale * 96.0).round().max(1.0) as u32
}

/// How a part gets from one look to the next
struct Fade {
    now: Piece,
    before: Option<(Piece, Instant, Duration)>,
}

/// All that someone does with them now
pub struct Widgets {
    /// Whether they are dark, if the engine has said so. Otherwise, what is behind each says it.
    pub is_dark: Option<bool>,
    /// Windows only shows where the focus is once someone uses the keyboard for that.
    has_cues: bool,
    /// Which widget is below the pointer, and which part of it
    hover: Option<(NodeId, Option<usize>)>,
    /// The row that the pointer is in, also if it is on something in that
    row: Option<NodeId>,
    held: Option<act::Held>,
    /// The window that someone uses
    active: Option<NodeId>,
    /// That is the one that is drawn now.
    is_active: bool,
    /// What someone has chosen, until the engine says what counts
    shown: HashMap<NodeId, String>,
    fades: HashMap<(NodeId, usize), Fade>,
    /// Those that look different in the next frame, although nothing changes
    moving: HashSet<NodeId>,
    /// Those that have to be drawn again
    dirty: Vec<NodeId>,
    began: Instant,
}

impl Default for Widgets {
    fn default() -> Self {
        Self {
            is_dark: None,
            has_cues: always_has_cues(),
            hover: None,
            row: None,
            held: None,
            active: None,
            is_active: false,
            shown: HashMap::new(),
            fades: HashMap::new(),
            moving: HashSet::new(),
            dirty: Vec::new(),
            began: Instant::now(),
        }
    }
}

/// People can have them all the time.
fn always_has_cues() -> bool {
    let mut has = BOOL(0);
    let to: *mut BOOL = &mut has;
    let no_change = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
    // SAFETY: this answers with one `BOOL`.
    let known =
        unsafe { SystemParametersInfoW(SPI_GETKEYBOARDCUES, 0, Some(to.cast()), no_change) };
    known.is_ok() && has.as_bool()
}

impl Widgets {
    /// Show where the focus is from now on.
    pub fn show_cues(&mut self, focused: Option<NodeId>) {
        if !self.has_cues {
            self.has_cues = true;
            self.dirty.extend(focused);
        }
    }

    /// Someone uses this window now, or not any more.
    pub fn focused(&mut self, window: NodeId, is_focused: bool) {
        if is_focused {
            self.active = Some(window);
        } else if self.active == Some(window) {
            self.active = None;
        }
    }

    /// What is drawn from now on is in this window.
    pub fn begin(&mut self, window: NodeId) {
        self.is_active = self.active == Some(window);
    }

    /// Its props count again.
    pub fn changed(&mut self, id: NodeId) {
        let is_dragged = |held: &act::Held| held.id == id && held.is_dragging;
        if !self.held.as_ref().is_some_and(is_dragged) {
            self.shown.remove(&id);
        }
    }

    pub fn removed(&mut self, id: NodeId) {
        self.shown.remove(&id);
        self.moving.remove(&id);
        self.fades.retain(|(of, _), _| *of != id);
        if self.held.as_ref().is_some_and(|held| held.id == id) {
            self.held = None;
        }
        if self.hover.is_some_and(|(of, _)| of == id) {
            self.hover = None;
        }
        if self.row == Some(id) {
            self.row = None;
        }
        if self.active == Some(id) {
            self.active = None;
        }
    }

    /// Those that have to be drawn again now
    pub fn dirty(&mut self) -> Vec<NodeId> {
        let mut all = std::mem::take(&mut self.dirty);
        all.extend(&self.moving);
        all
    }

    pub fn is_moving(&self) -> bool {
        !self.moving.is_empty()
    }

    /// What it shows now
    pub fn value<'a>(&'a self, id: NodeId, widget: &'a Widget) -> Option<&'a str> {
        let shown = self.shown.get(&id).map(String::as_str);
        let props = Props(&widget.props);
        shown.or_else(|| match widget.name.as_str() {
            "checkbox" if props.has("mixed") => Some("mixed"),
            "checkbox" if props.has("checked") => Some("true"),
            "checkbox" => Some("false"),
            _ => props.get("value"),
        })
    }

    fn drawing<'a>(
        &'a self,
        id: NodeId,
        widget: &'a Widget,
        size: [i32; 2],
        scale: f32,
        theme: &'a Theme,
    ) -> Drawing<'a> {
        let value = self.value(id, widget);
        let mut d = Drawing::new(Props(&widget.props), value, size, dpi(scale), theme);
        let hover = self.hover.filter(|(of, _)| *of == id);
        let row = self.row.filter(|row| *row == id).map(|_| 0);
        d.hover = hover.and_then(|(_, part)| part).or(row);
        let held = self.held.as_ref().filter(|held| held.id == id);
        d.pressed = held.filter(|held| held.is_inside).map(|held| held.part);
        d.has_focus = d.props.has("focused") || self.has_cues && widget.has_focus;
        d.is_active = self.is_active;
        d.time = self.began.elapsed().as_secs_f32();
        // Where its thumb is doesn't depend on that.
        d.is_rtl &= widget.name != "scroll-bar";
        d
    }

    /// What a widget consists of now
    pub fn draw(&mut self, id: NodeId, widget: &Widget, on: &Canvas) -> Vec<Placed> {
        let theme = on.theme;
        let Some(kind) = kind(&widget.name) else {
            return Vec::new();
        };
        let mut d = self.drawing(id, widget, on.size, on.scale, theme);
        d.is_dark = self.is_dark.unwrap_or_else(|| is_dark(on.behind));
        // Our layout has turned these around already, but the widget draws from left to right.
        let turned = |at: [i32; 4]| match d.is_rtl {
            true => [on.size[0] - at[0] - at[2], at[1], at[2], at[3]],
            false => at,
        };
        d.boxes = Boxes {
            start: on.boxes.start.map(turned),
            label: on.boxes.label.map(turned),
        };
        (kind.draw)(&mut d);
        d.turn();
        let parts = d.out;
        let now = Instant::now();
        let props = Props(&widget.props);
        let is_stopped = matches!(props.get("state"), Some("paused" | "error"));
        let is_unknown = widget.name == "progress-bar" && props.get("value").is_none();
        let mut is_moving = is_unknown && !is_stopped;
        let mut placed = Vec::new();
        for (i, (piece, x, y)) in parts.into_iter().enumerate() {
            let fade = self.fades.entry((id, i)).or_insert_with(|| Fade {
                now: piece.clone(),
                before: None,
            });
            if fade.now != piece {
                let time = theme.transition(&fade.now, &piece);
                let before = std::mem::replace(&mut fade.now, piece.clone());
                fade.before = time.map(|time| (before, now, time));
            }
            let mut part = None;
            if let Some((before, since, time)) = &fade.before {
                let by = (now - *since).as_secs_f32() / time.as_secs_f32();
                if by < 1.0 {
                    part = Some((before.clone(), by));
                    is_moving = true;
                }
            }
            if part.is_none() {
                fade.before = None;
            }
            placed.push(Placed {
                piece,
                x,
                y,
                fade: part,
            });
        }
        if is_moving {
            self.moving.insert(id);
        } else {
            self.moving.remove(&id);
        }
        placed
    }
}
