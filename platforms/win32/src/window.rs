//! A window of Windows, and what it needs to have the size and frame that the engine wants.
//!
//! Nearly all calls here send messages to the window before they return. So nothing of the host may be borrowed then.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

use byo_compositor::engine::{NodeId, WindowAsk, WindowState};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi,
};
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, Result, w};

use crate::gpu::{Surface, is_wine};
use crate::menus;
use crate::theme::wide;

pub const CLASS: PCWSTR = w!("byo-window");

/// Who draws what is around the content
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    /// All of it is from Windows.
    System,
    /// There is none.
    None,
    /// The content is also where the title bar would be, with the buttons on top of it.
    Overlay,
}

impl Frame {
    /// Windows only has a place for a menu bar below a title bar of its own, so a window with one can't have the content there.
    pub fn of(state: &WindowState, has_bar: bool) -> Self {
        match state.decorations.as_deref() {
            Some("none") => Self::None,
            Some("overlay") if !has_bar && can_overlay() => Self::Overlay,
            _ => Self::System,
        }
    }
}

/// The buttons in the content are drawn by the DWM. Wine has none.
fn can_overlay() -> bool {
    // SAFETY: only a call
    !is_wine() && unsafe { DwmIsCompositionEnabled() }.is_ok_and(BOOL::as_bool)
}

/// What the engine was told about a window
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Told {
    pub is_fullscreen: bool,
    pub is_maximized: bool,
    pub is_minimized: bool,
}

pub struct Window {
    pub handle: HWND,
    pub state: WindowState,
    pub frame: Frame,
    /// The menu bar that it has now. In the full screen, and without a frame, there is none.
    pub bar: Option<HMENU>,
    /// The size of the content, in pixels
    pub size: [u32; 2],
    pub scale: f32,
    pub surface: Option<Surface>,
    /// The size that the surface has
    pub drawn: [u32; 2],
    pub is_shown: bool,
    pub made: Instant,
    /// Where it was, and with which style, before it filled the screen
    pub before: Option<(WINDOWPLACEMENT, isize)>,
    pub told: Told,
    /// What covers the content at the top, and how wide that is
    pub covered: [f32; 2],
    /// Whether the title bar is dark, and its color
    pub title: Option<(bool, u32)>,
}

/// What it takes to work out sizes, without the window itself
#[derive(Clone, Copy)]
pub struct Shape {
    pub handle: HWND,
    pub frame: Frame,
    pub is_resizable: bool,
    pub is_fullscreen: bool,
    pub has_bar: bool,
}

impl Window {
    pub fn shape(&self) -> Shape {
        Shape {
            handle: self.handle,
            frame: self.frame,
            is_resizable: self.state.is_resizable,
            is_fullscreen: self.before.is_some(),
            has_bar: self.bar.is_some(),
        }
    }
}

fn style(state: &WindowState) -> WINDOW_STYLE {
    let mut style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
    if state.is_resizable {
        style |= WS_THICKFRAME;
    }
    // Dialogs go away with their owner, and are never as large as the screen.
    let is_dialog = state.parent.is_some();
    if state.can_minimize && !is_dialog {
        style |= WS_MINIMIZEBOX;
    }
    if state.is_resizable && !is_dialog {
        style |= WS_MAXIMIZEBOX;
    }
    style
}

/// Dialogs have no icon in their title bar, and no menu bar. Those next to a window that can still be used are panels, whose title bar
/// is smaller.
fn more_style(state: &WindowState) -> WINDOW_EX_STYLE {
    if state.parent.is_none() || Frame::of(state, false) != Frame::System {
        return WINDOW_EX_STYLE(0);
    }
    match state.is_modal {
        true => WS_EX_DLGMODALFRAME,
        false => WS_EX_TOOLWINDOW,
    }
}

/// How thick the edge is that people can pull at
pub fn edge(dpi: u32) -> i32 {
    // SAFETY: only calls
    unsafe {
        GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

pub fn scale_of(window: HWND) -> f32 {
    // SAFETY: only a call
    let dpi = unsafe { GetDpiForWindow(window) };
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}

/// How much larger a window is than its content, as left, top, right and bottom
fn around(shape: Shape, dpi: u32) -> [i32; 4] {
    if shape.frame == Frame::None || shape.is_fullscreen {
        return [0; 4];
    }
    let mut rect = RECT::default();
    // SAFETY: the rectangle is ours.
    unsafe {
        let style = WINDOW_STYLE(GetWindowLongPtrW(shape.handle, GWL_STYLE) as u32);
        let more = WINDOW_EX_STYLE(GetWindowLongPtrW(shape.handle, GWL_EXSTYLE) as u32);
        let _ = AdjustWindowRectExForDpi(&mut rect, style, shape.has_bar, more, dpi);
        if shape.has_bar {
            // That only counts one line.
            rect.top -= menus::more_lines(shape.handle, GetSystemMetricsForDpi(SM_CYMENU, dpi));
        }
    }
    let top = if shape.frame == Frame::Overlay {
        0
    } else {
        -rect.top
    };
    [-rect.left, top, rect.right, rect.bottom]
}

/// Where `byo-native` puts the icon of the app, next to the assets
pub fn icon_file() -> Option<PathBuf> {
    let assets = std::env::var_os("BYO_ASSETS")?;
    Some(Path::new(&assets).parent()?.join("app.ico"))
}

/// The icon of the app, in a size that the system says
fn icon(width: SYSTEM_METRICS_INDEX, dpi: u32) -> Option<isize> {
    let file = wide(icon_file()?.to_str()?);
    // SAFETY: the text lives as long as the call.
    let icon = unsafe {
        let side = GetSystemMetricsForDpi(width, dpi);
        let file = PCWSTR(file.as_ptr());
        LoadImageW(None, file, IMAGE_ICON, side, side, LR_LOADFROMFILE)
    };
    icon.ok().map(|icon| icon.0 as isize)
}

/// Show the icon of the app in the title bar and the taskbar, instead of that for programs without one.
pub fn set_icon(window: HWND) {
    static ICONS: OnceLock<[Option<isize>; 2]> = OnceLock::new();
    let icons = ICONS.get_or_init(|| {
        // SAFETY: only a call
        let dpi = unsafe { GetDpiForWindow(window) }.max(96);
        [SM_CXSMICON, SM_CXICON].map(|width| icon(width, dpi))
    });
    for (kind, icon) in [ICON_SMALL, ICON_BIG].into_iter().zip(icons) {
        let Some(icon) = icon else {
            continue;
        };
        let (kind, icon) = (WPARAM(kind as usize), LPARAM(*icon));
        // SAFETY: the icon is never destroyed.
        unsafe { SendMessageW(window, WM_SETICON, Some(kind), Some(icon)) };
    }
}

/// Make a window, which isn't shown yet.
pub fn make(state: &WindowState, owner: Option<HWND>) -> Result<HWND> {
    let title = wide(&state.title);
    // SAFETY: the texts live as long as the call.
    let window = unsafe {
        CreateWindowExW(
            more_style(state),
            CLASS,
            PCWSTR(title.as_ptr()),
            style(state),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            owner,
            None,
            None,
            None,
        )?
    };
    if state.parent.is_none() {
        set_icon(window);
    }
    Ok(window)
}

/// Take in what is around the content, now that the host knows the window.
pub fn set_frame(shape: Shape) {
    // SAFETY: only calls with values that live long enough
    unsafe {
        let dpi = GetDpiForWindow(shape.handle).max(96);
        let top = match shape.frame {
            // It may have been another one before.
            Frame::System => 0,
            // One line is enough for the DWM to draw a shadow.
            Frame::None => 1,
            Frame::Overlay => edge(dpi) + GetSystemMetricsForDpi(SM_CYCAPTION, dpi),
        };
        let margins = MARGINS {
            cyTopHeight: top,
            ..Default::default()
        };
        let _ = DwmExtendFrameIntoClientArea(shape.handle, &margins);
        if shape.frame == Frame::System {
            let from: *const u32 = &DWMWA_COLOR_DEFAULT;
            let _ = DwmSetWindowAttribute(shape.handle, DWMWA_CAPTION_COLOR, from.cast(), 4);
        }
        let flags = SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = SetWindowPos(shape.handle, None, 0, 0, 0, 0, flags);
    }
}

/// The screen that a window is on, without the taskbar
pub fn free_area(window: HWND) -> Option<RECT> {
    let mut screen = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure has the size that it says.
    let is_known = unsafe {
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut screen).as_bool()
    };
    is_known.then_some(screen.rcWork)
}

/// Where a window with this size would be if it doesn't stick out of its screen
pub fn moved_in(window: HWND, [width, height]: [i32; 2]) -> Option<POINT> {
    let mut rect = RECT::default();
    // SAFETY: the structure is ours.
    unsafe { GetWindowRect(window, &mut rect) }.ok()?;
    let free = free_area(window)?;
    Some(POINT {
        x: rect.left.min(free.right - width).max(free.left),
        y: rect.top.min(free.bottom - height).max(free.top),
    })
}

/// Give the content a size, in logical pixels, or as much of it as the screen has space for. New dialogs are in the middle
/// of their owner.
pub fn set_size(shape: Shape, size: [f32; 2], center_on: Option<HWND>) {
    // SAFETY: only calls with values that live long enough
    unsafe {
        let dpi = GetDpiForWindow(shape.handle).max(96);
        let [left, top, right, bottom] = around(shape, dpi);
        let mut px = size.map(|v| (v * dpi as f32 / 96.0).round().max(1.0) as i32);
        let free = free_area(center_on.unwrap_or(shape.handle));
        if let Some(free) = free {
            px[0] = px[0].min(free.right - free.left - left - right).max(1);
            px[1] = px[1].min(free.bottom - free.top - top - bottom).max(1);
        }
        let (width, height) = (px[0] + left + right, px[1] + top + bottom);
        let mut flags = SWP_NOZORDER | SWP_NOACTIVATE;
        let mut at = POINT::default();
        let mut rect = RECT::default();
        match center_on {
            // A minimized one is somewhere far away.
            Some(owner)
                if !IsIconic(owner).as_bool() && GetWindowRect(owner, &mut rect).is_ok() =>
            {
                at.x = (rect.left + rect.right - width) / 2;
                at.y = ((rect.top + rect.bottom - height) / 2).max(rect.top);
                if let Some(free) = free {
                    at.x = at.x.min(free.right - width).max(free.left);
                    at.y = at.y.min(free.bottom - height).max(free.top);
                }
            }
            _ => match moved_in(shape.handle, [width, height]) {
                // Nobody has seen it yet.
                Some(to) if !IsWindowVisible(shape.handle).as_bool() => at = to,
                _ => flags |= SWP_NOMOVE,
            },
        }
        let _ = SetWindowPos(shape.handle, None, at.x, at.y, width, height, flags);
        let mut inner = RECT::default();
        // How many lines a menu bar needs is only known now.
        if shape.has_bar
            && GetClientRect(shape.handle, &mut inner).is_ok()
            && inner.right == px[0]
            && inner.bottom != px[1]
        {
            let height = height + px[1] - inner.bottom;
            let flags = flags | SWP_NOMOVE;
            let _ = SetWindowPos(shape.handle, None, 0, 0, width, height, flags);
        }
    }
}

/// Put a window without an owner into the middle of its screen.
pub fn center(window: HWND) {
    let mut rect = RECT::default();
    // SAFETY: the structure is ours.
    let is_known = unsafe { GetWindowRect(window, &mut rect) }.is_ok();
    if let Some(free) = free_area(window).filter(|_| is_known) {
        let x = (free.left + free.right - (rect.right - rect.left)) / 2;
        let y = (free.top + free.bottom - (rect.bottom - rect.top)) / 2;
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: only a call
        let _ = unsafe { SetWindowPos(window, None, x, y.max(free.top), 0, 0, flags) };
    }
}

/// Whether it has a size of its own, and not that of the screen or none
pub fn is_restored(window: HWND) -> bool {
    // SAFETY: only calls
    unsafe { !IsZoomed(window).as_bool() && !IsIconic(window).as_bool() }
}

/// The content gets smaller or larger by that.
pub fn set_bar(window: HWND, bar: Option<HMENU>) {
    // SAFETY: the menu is ours, and stays for as long as the window has it.
    if let Err(e) = unsafe { SetMenu(window, bar) } {
        eprintln!("Windows can’t give a window its menus: {e}");
    }
}

pub fn set_title(window: HWND, title: &str) {
    let title = wide(title);
    // SAFETY: the text lives as long as the call.
    let _ = unsafe { SetWindowTextW(window, PCWSTR(title.as_ptr())) };
}

/// It can or can't be resized any more, or belongs to another one.
pub fn set_style(window: HWND, state: &WindowState, owner: Option<HWND>) {
    // SAFETY: only calls
    unsafe {
        let now = WINDOW_STYLE(GetWindowLongPtrW(window, GWL_STYLE) as u32);
        // What it does now stays.
        let does = WS_VISIBLE | WS_MAXIMIZE | WS_MINIMIZE | WS_DISABLED | WS_CLIPSIBLINGS;
        let next = style(state) | now & does;
        SetWindowLongPtrW(window, GWL_STYLE, next.0 as isize);
        // Windows has others there, such as whether it is above all windows.
        let now = WINDOW_EX_STYLE(GetWindowLongPtrW(window, GWL_EXSTYLE) as u32);
        let next = now & !(WS_EX_DLGMODALFRAME | WS_EX_TOOLWINDOW) | more_style(state);
        SetWindowLongPtrW(window, GWL_EXSTYLE, next.0 as isize);
        SetWindowLongPtrW(
            window,
            GWLP_HWNDPARENT,
            owner.unwrap_or_default().0 as isize,
        );
        let flags = SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = SetWindowPos(window, None, 0, 0, 0, 0, flags);
    }
}

/// The smallest and largest sizes that people can give it
pub fn limit(shape: Shape, state: &WindowState, info: &mut MINMAXINFO) {
    // SAFETY: only a call
    let dpi = unsafe { GetDpiForWindow(shape.handle) }.max(96);
    let [left, top, right, bottom] = around(shape, dpi);
    let px = |v: f32| (v * dpi as f32 / 96.0).round() as i32;
    // If everything is large, an app can want more than the screen has.
    let free = free_area(shape.handle).map(|f| [f.right - f.left, f.bottom - f.top]);
    let [width, height] = free.unwrap_or([i32::MAX; 2]);
    let least = &mut info.ptMinTrackSize;
    least.x = least.x.max((px(state.min[0]) + left + right).min(width));
    least.y = least.y.max((px(state.min[1]) + top + bottom).min(height));
    let most = &mut info.ptMaxTrackSize;
    if let Some(width) = state.max[0] {
        most.x = px(width) + left + right;
    }
    if let Some(height) = state.max[1] {
        most.y = px(height) + top + bottom;
    }
}

/// Where the content is in the window. `rect` is that of the window, and becomes that of the content.
pub fn content(shape: Shape, rect: &mut RECT) {
    if shape.is_fullscreen {
        return;
    }
    // SAFETY: only calls
    let (dpi, is_maximized) = unsafe {
        let dpi = GetDpiForWindow(shape.handle).max(96);
        (dpi, IsZoomed(shape.handle).as_bool())
    };
    let edge = edge(dpi);
    // A maximized window is larger than its screen by its edges.
    if is_maximized {
        rect.top += edge;
    }
    if is_maximized || shape.frame == Frame::Overlay {
        rect.left += edge;
        rect.right -= edge;
        rect.bottom -= edge;
    }
}

/// What is at a point of a window without a frame of its own. None if Windows knows.
pub fn hit(shape: Shape, x: i32, y: i32) -> Option<u32> {
    let mut at = POINT { x, y };
    let mut rect = RECT::default();
    // SAFETY: both structures are ours.
    let (dpi, is_maximized) = unsafe {
        let _ = ScreenToClient(shape.handle, &mut at);
        GetClientRect(shape.handle, &mut rect).ok()?;
        (
            GetDpiForWindow(shape.handle).max(96),
            IsZoomed(shape.handle).as_bool(),
        )
    };
    let is_inside = at.x >= 0 && at.y >= 0 && at.x < rect.right && at.y < rect.bottom;
    let can_pull = shape.is_resizable && !is_maximized && !shape.is_fullscreen;
    if can_pull {
        let edge = (edge(dpi) * 3 / 4).max(4);
        let top = at.y < edge;
        let is_whole = shape.frame == Frame::None;
        let bottom = is_whole && at.y >= rect.bottom - edge;
        let left = is_whole && at.x < edge;
        let right = is_whole && at.x >= rect.right - edge;
        if is_whole || is_inside {
            match (top, bottom, left, right) {
                (true, _, true, _) => return Some(HTTOPLEFT),
                (true, _, _, true) => return Some(HTTOPRIGHT),
                (true, ..) => return Some(HTTOP),
                (_, true, true, _) => return Some(HTBOTTOMLEFT),
                (_, true, _, true) => return Some(HTBOTTOMRIGHT),
                (_, true, ..) => return Some(HTBOTTOM),
                (_, _, true, _) => return Some(HTLEFT),
                (_, _, _, true) => return Some(HTRIGHT),
                _ => {}
            }
        }
    }
    (is_inside || shape.frame == Frame::None).then_some(HTCLIENT)
}

/// The buttons on top of the content, in pixels of it: left, top, width and height
pub fn buttons(shape: Shape) -> Option<[f32; 4]> {
    if shape.frame != Frame::Overlay || shape.is_fullscreen {
        return None;
    }
    let mut at = RECT::default();
    let to: *mut RECT = &mut at;
    // SAFETY: the structure has the size that is given.
    unsafe {
        let size = size_of::<RECT>() as u32;
        DwmGetWindowAttribute(shape.handle, DWMWA_CAPTION_BUTTON_BOUNDS, to.cast(), size).ok()?;
        // It is said from the corner of the window, not from that of the content.
        let mut whole = RECT::default();
        GetWindowRect(shape.handle, &mut whole).ok()?;
        let mut corner = POINT {
            x: whole.left,
            y: whole.top,
        };
        let _ = ScreenToClient(shape.handle, &mut corner);
        let (left, right) = (at.left + corner.x, at.right + corner.x);
        let bottom = at.bottom + corner.y;
        let is_there = right > left && bottom > 0;
        is_there.then_some([left as f32, 0.0, (right - left) as f32, bottom as f32])
    }
}

/// Make the title bar dark or light, and where the DWM draws into the content, give it its color.
pub fn set_look(shape: Shape, is_dark: bool, color: u32) {
    // SAFETY: the values live as long as the calls, and have the size that is given.
    unsafe {
        let dark = BOOL::from(is_dark);
        let from: *const BOOL = &dark;
        let attribute = DWMWA_USE_IMMERSIVE_DARK_MODE;
        let _ = DwmSetWindowAttribute(shape.handle, attribute, from.cast(), 4);
        if shape.frame == Frame::Overlay {
            let from: *const u32 = &color;
            let _ = DwmSetWindowAttribute(shape.handle, DWMWA_CAPTION_COLOR, from.cast(), 4);
        }
    }
}

/// Fill the screen with it. Returns what to go back to.
pub fn fill_screen(window: HWND) -> Option<(WINDOWPLACEMENT, isize)> {
    let mut place = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure has the size that it says.
    unsafe {
        GetWindowPlacement(window, &mut place).ok()?;
        Some((place, GetWindowLongPtrW(window, GWL_STYLE)))
    }
}

/// The second half, once the host knows that it fills the screen
pub fn cover_screen(window: HWND, style: isize) {
    let mut screen = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure has the size that it says.
    unsafe {
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(monitor, &mut screen).as_bool() {
            return;
        }
        let frame = WS_CAPTION | WS_THICKFRAME;
        SetWindowLongPtrW(window, GWL_STYLE, style & !(frame.0 as isize));
        let at = screen.rcMonitor;
        let (width, height) = (at.right - at.left, at.bottom - at.top);
        let flags = SWP_FRAMECHANGED | SWP_NOOWNERZORDER;
        let _ = SetWindowPos(
            window,
            Some(HWND_TOP),
            at.left,
            at.top,
            width,
            height,
            flags,
        );
    }
}

pub fn leave_screen(window: HWND, (place, style): &(WINDOWPLACEMENT, isize)) {
    // SAFETY: the structure is from `GetWindowPlacement`.
    unsafe {
        SetWindowLongPtrW(window, GWL_STYLE, *style);
        let _ = SetWindowPlacement(window, place);
        let flags = SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER;
        let _ = SetWindowPos(window, None, 0, 0, 0, 0, flags);
    }
}

/// Do what the app or someone in the content asks for, apart from filling the screen.
pub fn ask(window: HWND, ask: WindowAsk) {
    let show = |how: SHOW_WINDOW_CMD| {
        // SAFETY: only a call
        let _ = unsafe { ShowWindow(window, how) };
    };
    match ask {
        WindowAsk::Minimize => show(SW_MINIMIZE),
        WindowAsk::Maximize => show(SW_MAXIMIZE),
        WindowAsk::Restore => show(SW_RESTORE),
        WindowAsk::Raise => {
            // SAFETY: only calls
            unsafe {
                if IsIconic(window).as_bool() {
                    show(SW_RESTORE);
                }
                let _ = SetForegroundWindow(window);
            }
        }
        WindowAsk::Move => pull(window, HTCAPTION),
        WindowAsk::Resize(edge) => pull(
            window,
            match edge {
                "top" => HTTOP,
                "top-right" => HTTOPRIGHT,
                "right" => HTRIGHT,
                "bottom-right" => HTBOTTOMRIGHT,
                "bottom" => HTBOTTOM,
                "bottom-left" => HTBOTTOMLEFT,
                "left" => HTLEFT,
                _ => HTTOPLEFT,
            },
        ),
        WindowAsk::Fullscreen => {}
    }
}

/// Windows goes on as if the pointer had pressed that part of the frame.
fn pull(window: HWND, part: u32) {
    let mut at = POINT::default();
    // SAFETY: only calls with values that live long enough
    unsafe {
        let _ = ReleaseCapture();
        let _ = GetCursorPos(&mut at);
        let at = LPARAM(((at.y & 0xffff) << 16 | at.x & 0xffff) as isize);
        // Not sent, as it only comes back when the pointer is released.
        let _ = PostMessageW(Some(window), WM_NCLBUTTONDOWN, WPARAM(part as usize), at);
    }
}

/// Which windows nobody can use now, as a dialog has to be answered first. Those that aren't modal are only above their owner,
/// which Windows does by itself.
pub fn blocked<'a>(all: impl Iterator<Item = &'a WindowState>) -> Vec<NodeId> {
    all.filter(|state| state.is_modal)
        .filter_map(|state| state.parent)
        .collect()
}
