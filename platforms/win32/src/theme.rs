//! Pictures of what Windows draws itself: controls in the current visual style, and text in the font of the system.
//!
//! GDI knows no transparency. So everything is drawn on black and on white, and the difference says how much one sees
//! through it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::rc::Rc;
use std::time::Duration;

use byo_compositor::engine::Rgba;
use byo_kit::windows_symbols;
use windows::Win32::Foundation::{COLORREF, RECT, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::{OpenThemeDataForDpi, SystemParametersInfoForDpi};
use windows::Win32::UI::WindowsAndMessaging::{NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS};
use windows::core::PCWSTR;

/// What Windows calls a kind of control
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Class {
    Button,
    Combobox,
    Trackbar,
    Spin,
    ScrollBar,
    Edit,
    Progress,
    Toolbar,
    Tab,
    TreeView,
}

impl Class {
    fn name(self, is_dark: bool) -> &'static str {
        match (self, is_dark) {
            (Self::Button, true) => "DarkMode_Explorer::Button",
            (Self::Combobox, true) => "DarkMode_CFD::Combobox",
            (Self::Spin, true) => "DarkMode_Explorer::Spin",
            (Self::ScrollBar, true) => "DarkMode_Explorer::ScrollBar",
            (Self::Edit, true) => "DarkMode_CFD::Edit",
            (Self::TreeView, true) => "DarkMode_Explorer::TreeView",
            (Self::Button, _) => "Button",
            (Self::Combobox, _) => "Combobox",
            (Self::Trackbar, _) => "Trackbar",
            (Self::Spin, _) => "Spin",
            (Self::ScrollBar, _) => "ScrollBar",
            (Self::Edit, _) => "Edit",
            (Self::Progress, _) => "Progress",
            (Self::Toolbar, _) => "Toolbar",
            (Self::Tab, _) => "Tab",
            (Self::TreeView, _) => "Explorer::TreeView",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Align {
    Start,
    Center,
    End,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum What {
    Part {
        class: Class,
        part: i32,
        state: i32,
        is_dark: bool,
    },
    Text {
        text: String,
        /// Red, green and blue
        color: [u8; 3],
        align: Align,
    },
    /// A symbol of `windows_symbols`, as high as the picture
    Sign {
        sign: char,
        color: [u8; 3],
        /// It points to the other side.
        is_turned: bool,
    },
    /// The dots around what has the focus
    Focus { color: [u8; 3] },
}

/// One picture, with its size in pixels
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Piece {
    pub what: What,
    pub width: i32,
    pub height: i32,
    pub dpi: u32,
}

/// Blue, green, red and alpha, which is multiplied in
#[derive(Clone, Debug, Default)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl Pixels {
    /// Left becomes right.
    fn turn(&mut self) {
        let (all, _) = self.data.as_chunks_mut::<4>();
        for row in all.chunks_mut(self.width.max(1) as usize) {
            row.reverse();
        }
    }

    pub fn size(&self) -> [u32; 2] {
        [self.width, self.height]
    }

    /// What is between two pictures of the same size
    pub fn mixed(&self, to: &Self, by: f32) -> Self {
        if self.size() != to.size() {
            return to.clone();
        }
        let part = (by.clamp(0.0, 1.0) * 256.0) as i32;
        let both = self.data.iter().zip(&to.data);
        let mix = |(a, b): (&u8, &u8)| {
            let (a, b) = (i32::from(*a), i32::from(*b));
            (a + (b - a) * part / 256) as u8
        };
        Self {
            data: both.map(mix).collect(),
            ..*self
        }
    }

    fn is_empty(&self) -> bool {
        self.data.iter().all(|v| *v == 0)
    }
}

type Key = (Class, bool, u32);

#[derive(Default)]
pub struct Theme {
    themes: RefCell<HashMap<Key, HTHEME>>,
    fonts: RefCell<HashMap<u32, HFONT>>,
    /// The font with symbols, by its size in pixels, if there is one
    sign_fonts: RefCell<HashMap<i32, Option<HFONT>>>,
    /// Whether it has a symbol
    known_signs: RefCell<HashMap<char, bool>>,
    pictures: RefCell<HashMap<Piece, Rc<Pixels>>>,
    /// How many pictures were ever asked for since the last time that all were thrown away
    count: Cell<usize>,
}

/// So many pictures are kept. The windows have their own copies of those that they show.
const MOST: usize = 600;

/// Those with symbols of Windows 11 and 10
const SIGN_FONTS: [&str; 2] = ["Segoe Fluent Icons", "Segoe MDL2 Assets"];

/// What GDI says instead of the number of a letter that a font doesn't have
const MISSING: u16 = 0xffff;

/// `TMT_TRANSITIONDURATIONS`, which this function wants as a number
const DURATIONS: i32 = 6000;

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A font, only if there is one of that name. Windows would take another one otherwise.
fn font_named(name: &str, size: i32) -> Option<HFONT> {
    let name = wide(name);
    let mut font = LOGFONTW {
        // Below zero, it is the size of the letters and not of the line.
        lfHeight: -size,
        lfCharSet: DEFAULT_CHARSET,
        lfQuality: ANTIALIASED_QUALITY,
        ..Default::default()
    };
    font.lfFaceName
        .get_mut(..name.len())?
        .copy_from_slice(&name);
    let mut found = [0u16; 32];
    // SAFETY: the structure lives as long as the call, and the font is taken out again before the context goes.
    let font = unsafe {
        let font = CreateFontIndirectW(&font);
        let context = CreateCompatibleDC(None);
        let before = SelectObject(context, font.into());
        GetTextFaceW(context, Some(&mut found));
        SelectObject(context, before);
        let _ = DeleteDC(context);
        font
    };
    if found.starts_with(&name) {
        return Some(font);
    }
    // SAFETY: nothing uses it.
    let _ = unsafe { DeleteObject(font.into()) };
    None
}

fn rgb(color: COLORREF) -> [u8; 3] {
    let [r, g, b, _] = color.0.to_le_bytes();
    [r, g, b]
}

pub fn system(color: SYS_COLOR_INDEX) -> [u8; 3] {
    // SAFETY: only a call
    rgb(COLORREF(unsafe { GetSysColor(color) }))
}

fn metrics(dpi: u32) -> NONCLIENTMETRICSW {
    let size = size_of::<NONCLIENTMETRICSW>() as u32;
    let mut all = NONCLIENTMETRICSW {
        cbSize: size,
        ..Default::default()
    };
    let to: *mut NONCLIENTMETRICSW = &mut all;
    let action = SPI_GETNONCLIENTMETRICS.0;
    // SAFETY: the structure is as large as it says.
    if let Err(e) = unsafe { SystemParametersInfoForDpi(action, size, Some(to.cast()), 0, dpi) } {
        eprintln!("Windows doesn’t say which fonts it has: {e}");
    }
    all
}

/// The font of messages and controls
pub fn message_font(dpi: u32) -> LOGFONTW {
    metrics(dpi).lfMessageFont
}

pub fn menu_font(dpi: u32) -> LOGFONTW {
    metrics(dpi).lfMenuFont
}

/// The name of that font, usually `Segoe UI`
pub fn font_family() -> Option<String> {
    let name = message_font(96).lfFaceName;
    let end = name
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(name.len());
    Some(String::from_utf16_lossy(&name[..end])).filter(|name| !name.is_empty())
}

/// How large it is at 100%, in pixels, usually 12. Windows says it as something below zero.
pub fn font_size() -> Option<i32> {
    Some(message_font(96).lfHeight.abs()).filter(|size| *size > 0)
}

impl Theme {
    /// The theme, the font or a color of the system has changed.
    pub fn forget(&self) {
        // SAFETY: nothing uses the handles any more.
        unsafe {
            for (_, theme) in self.themes.borrow_mut().drain() {
                if !theme.is_invalid() {
                    let _ = CloseThemeData(theme);
                }
            }
            for (_, font) in self.fonts.borrow_mut().drain() {
                let _ = DeleteObject(font.into());
            }
            for font in self.sign_fonts.borrow_mut().drain().filter_map(|(_, f)| f) {
                let _ = DeleteObject(font.into());
            }
        }
        self.known_signs.borrow_mut().clear();
        self.pictures.borrow_mut().clear();
        self.count.set(0);
    }

    pub fn window_color(&self) -> Rgba {
        let [r, g, b] = system(COLOR_BTNFACE).map(|c| f32::from(c) / 255.0);
        [r, g, b, 1.0]
    }

    /// The colors of a toolbar and of the line below it. As in Explorer, that is the color of the content.
    pub fn bar(is_dark: bool) -> (Rgba, Rgba) {
        let (color, line) = match is_dark {
            // Those of `look.toml`, as Windows has no dark colors with names
            true => ([0x20; 3], [0x4a; 3]),
            false => (system(COLOR_WINDOW), system(COLOR_3DLIGHT)),
        };
        let whole = |[r, g, b]: [u8; 3]| {
            let [r, g, b] = [r, g, b].map(|c| f32::from(c) / 255.0);
            [r, g, b, 1.0]
        };
        (whole(color), whole(line))
    }

    /// None if visual styles are off, or this one doesn't have such a control
    fn theme(&self, class: Class, is_dark: bool, dpi: u32) -> Option<HTHEME> {
        let mut themes = self.themes.borrow_mut();
        let theme = *themes.entry((class, is_dark, dpi)).or_insert_with(|| {
            let open = |is_dark| {
                let name = wide(class.name(is_dark));
                // SAFETY: the name ends with a zero, and lives as long as the call.
                unsafe { OpenThemeDataForDpi(None, PCWSTR(name.as_ptr()), dpi) }
            };
            match open(is_dark) {
                dark if is_dark && dark.is_invalid() => open(false),
                found => found,
            }
        });
        (!theme.is_invalid()).then_some(theme)
    }

    /// The size that a part has by itself, if the visual style says so
    pub fn part_size(&self, class: Class, part: i32, dpi: u32) -> Option<[i32; 2]> {
        let theme = self.theme(class, false, dpi)?;
        // SAFETY: the theme is open.
        let size = unsafe { GetThemePartSize(theme, None, part, 1, None, TS_TRUE) }.ok()?;
        (size.cx > 0 && size.cy > 0).then_some([size.cx, size.cy])
    }

    pub fn has_part(&self, class: Class, part: i32, dpi: u32) -> bool {
        // SAFETY: the theme is open.
        self.theme(class, false, dpi)
            .is_some_and(|theme| unsafe { IsThemePartDefined(theme, part, 0).as_bool() })
    }

    pub fn text_color(
        &self,
        class: Class,
        (part, state): (i32, i32),
        is_dark: bool,
        dpi: u32,
    ) -> Option<[u8; 3]> {
        let theme = self.theme(class, is_dark, dpi)?;
        // SAFETY: the theme is open.
        let color = unsafe { GetThemeColor(theme, part, state, TMT_TEXTCOLOR) };
        color.ok().map(rgb)
    }

    /// How long a part takes from one state to another
    pub fn transition(&self, from: &Piece, to: &Piece) -> Option<Duration> {
        let (
            What::Part {
                class,
                part,
                state,
                is_dark,
            },
            What::Part {
                class: other,
                part: other_part,
                state: next,
                ..
            },
        ) = (&from.what, &to.what)
        else {
            return None;
        };
        let is_same = (class, part) == (other, other_part)
            && (from.width, from.height, from.dpi) == (to.width, to.height, to.dpi);
        if !is_same || state == next {
            return None;
        }
        let theme = self.theme(*class, *is_dark, to.dpi)?;
        // SAFETY: the theme is open.
        let time = unsafe { GetThemeTransitionDuration(theme, *part, *state, *next, DURATIONS) };
        let time = time.ok().filter(|ms| *ms > 0)?;
        Some(Duration::from_millis(u64::from(time.min(2000))))
    }

    fn font(&self, dpi: u32) -> HFONT {
        *self.fonts.borrow_mut().entry(dpi).or_insert_with(|| {
            let mut font = message_font(dpi);
            // Colored edges can't be drawn on something else later.
            font.lfQuality = ANTIALIASED_QUALITY;
            // SAFETY: the structure lives as long as the call.
            unsafe { CreateFontIndirectW(&font) }
        })
    }

    fn sign_font(&self, size: i32) -> Option<HFONT> {
        let mut fonts = self.sign_fonts.borrow_mut();
        let find = || SIGN_FONTS.iter().find_map(|name| font_named(name, size));
        *fonts.entry(size).or_insert_with(find)
    }

    /// The symbol that stands for an icon, if there is a font that has one
    pub fn sign(&self, icon: &str, dpi: u32) -> Option<char> {
        windows_symbols::of(icon).find(|sign| self.has_sign(*sign, dpi))
    }

    fn has_sign(&self, sign: char, dpi: u32) -> bool {
        let look = || {
            // Any size has the same symbols.
            let Some(font) = self.sign_font((dpi / 6).max(1) as i32) else {
                return false;
            };
            let letters = wide(&sign.to_string());
            let mut glyph = MISSING;
            // SAFETY: there is room for the number of one letter, and the font is taken out again before the context goes.
            unsafe {
                let context = CreateCompatibleDC(None);
                let before = SelectObject(context, font.into());
                let text = PCWSTR(letters.as_ptr());
                GetGlyphIndicesW(context, text, 1, &mut glyph, GGI_MARK_NONEXISTING_GLYPHS);
                SelectObject(context, before);
                let _ = DeleteDC(context);
            }
            glyph != MISSING
        };
        *self
            .known_signs
            .borrow_mut()
            .entry(sign)
            .or_insert_with(look)
    }

    /// The width and height of a line, in pixels
    pub fn measure(&self, text: &str, dpi: u32) -> [i32; 2] {
        let letters: Vec<u16> = text.encode_utf16().collect();
        let mut size = SIZE::default();
        // SAFETY: the font is taken out again before the context goes.
        unsafe {
            let context = CreateCompatibleDC(None);
            let before = SelectObject(context, self.font(dpi).into());
            let known = GetTextExtentPoint32W(context, &letters, &mut size);
            if letters.is_empty() || !known.as_bool() {
                let _ = GetTextExtentPoint32W(context, &[u16::from(b'x')], &mut size);
                size.cx = 0;
            }
            SelectObject(context, before);
            let _ = DeleteDC(context);
        }
        [size.cx, size.cy]
    }

    pub fn pixels(&self, piece: &Piece) -> Rc<Pixels> {
        if let Some(known) = self.pictures.borrow().get(piece) {
            return known.clone();
        }
        let new = Rc::new(self.draw(piece));
        let mut pictures = self.pictures.borrow_mut();
        if self.count.get() >= MOST {
            pictures.clear();
            self.count.set(0);
        }
        self.count.set(self.count.get() + 1);
        pictures.insert(piece.clone(), new.clone());
        new
    }

    /// Whether Windows, or Wine, really draws something for it
    pub fn can_draw(&self, piece: &Piece) -> bool {
        !self.draw(piece).is_empty()
    }

    fn draw(&self, piece: &Piece) -> Pixels {
        let size = [piece.width, piece.height];
        match &piece.what {
            What::Focus { color } => dots(size, *color),
            What::Sign {
                sign,
                color,
                is_turned,
            } => match self.sign_font(piece.height) {
                Some(font) => {
                    let format = DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_NOCLIP;
                    let mut pixels = written(size, &sign.to_string(), *color, font, format);
                    if *is_turned {
                        pixels.turn();
                    }
                    pixels
                }
                None => Pixels::default(),
            },
            What::Text { text, color, align } => {
                let align = match align {
                    Align::Start => DT_LEFT,
                    Align::Center => DT_CENTER,
                    Align::End => DT_RIGHT,
                };
                let format = align | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;
                written(size, text, *color, self.font(piece.dpi), format)
            }
            What::Part {
                class,
                part,
                state,
                is_dark,
            } => {
                let theme = self
                    .theme(*class, *is_dark, piece.dpi)
                    .filter(|_| self.has_part(*class, *part, piece.dpi));
                see_through(size, &mut |context, rect| {
                    // SAFETY: the theme is open, and the context is there during the call.
                    let is_drawn = theme.is_some_and(|theme| unsafe {
                        DrawThemeBackgroundEx(theme, context, *part, *state, rect, None).is_ok()
                    });
                    if !is_drawn {
                        classic(context, rect, *class, *part, *state);
                    }
                })
            }
        }
    }
}

fn written(
    size: [i32; 2],
    text: &str,
    color: [u8; 3],
    font: HFONT,
    format: DRAW_TEXT_FORMAT,
) -> Pixels {
    let [r, g, b] = color.map(u32::from);
    let mut letters: Vec<u16> = text.encode_utf16().collect();
    see_through(size, &mut |context, rect| {
        // SAFETY: the font is taken out again before the context goes.
        unsafe {
            let before = SelectObject(context, font.into());
            SetBkMode(context, TRANSPARENT);
            SetTextColor(context, COLORREF(r | g << 8 | b << 16));
            DrawTextW(context, &mut letters, rect, format);
            SelectObject(context, before);
        }
    })
}

/// Every other pixel at the edge
fn dots([width, height]: [i32; 2], [r, g, b]: [u8; 3]) -> Pixels {
    let mut data = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let is_edge = x == 0 || y == 0 || x == width - 1 || y == height - 1;
            let is_dot = is_edge && (x + y) % 2 == 0;
            data.extend(if is_dot { [b, g, r, 255] } else { [0; 4] });
        }
    }
    Pixels {
        width: width.max(0) as u32,
        height: height.max(0) as u32,
        data,
    }
}

/// Draw something twice, to find out how much one sees through it.
fn see_through([width, height]: [i32; 2], draw: &mut dyn FnMut(HDC, *mut RECT)) -> Pixels {
    if width <= 0 || height <= 0 || width > 8192 || height > 8192 {
        return Pixels::default();
    }
    let length = width as usize * height as usize * 4;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // The first line is the one at the top.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: the memory belongs to the bitmap, has `length` bytes, and is only read before it is deleted, and after
    // GDI is done with it.
    unsafe {
        let context = CreateCompatibleDC(None);
        let mut memory: *mut c_void = std::ptr::null_mut();
        let made = CreateDIBSection(Some(context), &info, DIB_RGB_COLORS, &mut memory, None, 0);
        let Ok(bitmap) = made else {
            let _ = DeleteDC(context);
            return Pixels::default();
        };
        let before = SelectObject(context, bitmap.into());
        let mut on = |color: ROP_CODE| {
            let _ = PatBlt(context, 0, 0, width, height, color);
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            };
            draw(context, &mut rect);
            let _ = GdiFlush();
            std::slice::from_raw_parts(memory.cast::<u8>(), length).to_vec()
        };
        let mut data = on(BLACKNESS);
        let white = on(WHITENESS);
        SelectObject(context, before);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(context);
        for (black, white) in data.chunks_exact_mut(4).zip(white.chunks_exact(4)) {
            // The color that changes least says most.
            let free = (0..3).map(|i| white[i].saturating_sub(black[i])).min();
            let alpha = 255 - free.unwrap_or(0);
            for color in &mut black[..3] {
                *color = (*color).min(alpha);
            }
            black[3] = alpha;
        }
        Pixels {
            width: width as u32,
            height: height as u32,
            data,
        }
    }
}

/// What a control looks like without visual styles, or if they don't have it
fn classic(context: HDC, rect: *mut RECT, class: Class, part: i32, state: i32) {
    let pushed = |is_pushed: bool| {
        if is_pushed {
            DFCS_PUSHED
        } else {
            DFCS_STATE(0)
        }
    };
    // SAFETY: the rectangle and the context are there during the call.
    unsafe {
        let frame = |kind: DFC_TYPE, state: DFCS_STATE| {
            let _ = DrawFrameControl(context, rect, kind, state);
        };
        let fill = |color: SYS_COLOR_INDEX| {
            FillRect(context, rect, GetSysColorBrush(color));
        };
        let edge = |kind: DRAWEDGE_FLAGS| {
            let _ = DrawEdge(context, rect, kind, BF_RECT);
        };
        match (class, part) {
            (Class::Button, 2 | 3) => {
                let shape = if part == 2 {
                    DFCS_BUTTONRADIO
                } else {
                    DFCS_BUTTONCHECK
                };
                let (kind, state) = ((state - 1) / 4, (state - 1) % 4 + 1);
                let shape = match kind {
                    0 => shape,
                    1 => shape | DFCS_CHECKED,
                    _ => DFCS_BUTTON3STATE | DFCS_CHECKED,
                };
                let off = if state == 4 {
                    DFCS_INACTIVE
                } else {
                    DFCS_STATE(0)
                };
                frame(DFC_BUTTON, shape | pushed(state == 3) | off);
            }
            (Class::Button, _) => frame(DFC_BUTTON, DFCS_BUTTONPUSH | pushed(state == 3)),
            (Class::Combobox, 6) => frame(DFC_SCROLL, DFCS_SCROLLCOMBOBOX | pushed(state == 3)),
            (Class::Spin, _) => {
                let way = if part == 1 {
                    DFCS_SCROLLUP
                } else {
                    DFCS_SCROLLDOWN
                };
                frame(DFC_SCROLL, way | pushed(state == 3));
            }
            (Class::ScrollBar, 1) => {
                let (way, state) = match state {
                    17.. => (state - 17, 1),
                    _ => ((state - 1) / 4, (state - 1) % 4 + 1),
                };
                let way = match way {
                    0 => DFCS_SCROLLUP,
                    1 => DFCS_SCROLLDOWN,
                    2 => DFCS_SCROLLLEFT,
                    _ => DFCS_SCROLLRIGHT,
                };
                let off = if state == 4 {
                    DFCS_INACTIVE
                } else {
                    DFCS_STATE(0)
                };
                frame(DFC_SCROLL, way | pushed(state == 3) | off);
            }
            (Class::ScrollBar, 2 | 3) => {
                fill(COLOR_BTNFACE);
                edge(EDGE_RAISED);
            }
            (Class::ScrollBar, _) => fill(COLOR_SCROLLBAR),
            (Class::Combobox | Class::Edit, _) => {
                fill(COLOR_WINDOW);
                edge(EDGE_SUNKEN);
            }
            (Class::Trackbar, 1) | (Class::Progress, 1 | 11) => edge(EDGE_SUNKEN),
            (Class::Trackbar, 9) => fill(COLOR_BTNTEXT),
            (Class::Trackbar, _) => {
                fill(COLOR_BTNFACE);
                edge(EDGE_RAISED);
            }
            (Class::Progress, _) => fill(COLOR_HIGHLIGHT),
            (Class::TreeView, 1) => match state {
                3 | 6 => fill(COLOR_HIGHLIGHT),
                5 => fill(COLOR_BTNFACE),
                _ => {}
            },
            (Class::TreeView, _) => {
                let way = if state == 2 {
                    DFCS_SCROLLDOWN
                } else {
                    DFCS_SCROLLRIGHT
                };
                frame(DFC_SCROLL, way | DFCS_FLAT);
            }
            (Class::Tab, _) => {
                fill(COLOR_BTNFACE);
                // It goes on in the page below.
                let _ = DrawEdge(context, rect, EDGE_RAISED, BF_LEFT | BF_TOP | BF_RIGHT);
            }
            (Class::Toolbar, _) => match state {
                2 => edge(EDGE_ETCHED),
                3 | 5 | 6 => edge(EDGE_SUNKEN),
                _ => {}
            },
        }
    }
}
