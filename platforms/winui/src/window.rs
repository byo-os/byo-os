//! A window of WinUI, with the size and frame that the engine wants
//!
//! Windows calls us back in the middle of some calls here. What listens only puts that on a list, see [`crate::host`].

use std::time::Instant;

use byo_compositor::engine::{Input, NodeId, WindowState};
use byo_host_win32::window::{self as win32, Frame, Shape, Told, free_area};
use byo_winui_bindings::*;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::WindowsAndMessaging::{
    GWLP_HWNDPARENT, GetClientRect, GetCursorPos, GetWindowRect, IsIconic, IsZoomed, SW_HIDE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, ShowWindow,
};
use windows_core::{EventRevoker, IInspectable, IUnknown, Interface, Ref, Result, interface_decl};

use crate::holder::{BAR, Holder};
use crate::host::{Happened, host};
use crate::plan::{self, Plan};
use crate::title;
use crate::view::View;
use crate::xaml::{OrSay, Xaml};

interface_decl! {
    unsafe trait IWindowNative(IWindowNative_Vtbl, IWindowNative_Impl): IUnknown = 0xEECDBF0E_BAE9_4CB6_A68E_9598E1CB57BB {
        unsafe fn window_handle(&self, handle: *mut HWND) -> Result<()>;
    }
}

/// People can still make the window larger at this much of its upper edge, in logical pixels.
const EDGE: f32 = 4.0;

pub struct Window {
    window: IWindow,
    pub handle: HWND,
    app_window: IAppWindow,
    presenter: OverlappedPresenter,
    pub view: View,
    pub holder: Holder,
    pub state: WindowState,
    pub plan: Plan,
    /// The size of the content, in pixels
    pub size: [i32; 2],
    pub scale: f32,
    pub told: Told,
    pub is_shown: bool,
    pub made: Instant,
    /// Height and width of the buttons on top of the content
    pub covered: [f32; 2],
    /// Where the pointer is for the content, although the title bar would be there
    open: Option<RectInt32>,
    /// Whether it is dark, and its color
    pub look: Option<(bool, [u8; 3])>,
    _events: Vec<EventRevoker>,
}

/// A menu bar is below the title bar, so a window with one doesn't have its content there.
fn frame_of(state: &WindowState, has_bar: bool) -> Frame {
    match state.decorations.as_deref() {
        Some("none") => Frame::None,
        Some("overlay") if !has_bar => Frame::Overlay,
        _ => Frame::System,
    }
}

/// How large a window is with all that is around its content, and the content itself
fn sizes(handle: HWND) -> Option<[[i32; 2]; 2]> {
    let (mut outer, mut inner) = (RECT::default(), RECT::default());
    // SAFETY: both structures are ours.
    unsafe {
        GetWindowRect(handle, &mut outer).ok()?;
        GetClientRect(handle, &mut inner).ok()?;
    }
    let outer = [outer.right - outer.left, outer.bottom - outer.top];
    Some([outer, [inner.right, inner.bottom]])
}

/// Where to put a window so that it is in the middle of another one, and on its screen
fn middle(owner: HWND, [width, height]: [i32; 2]) -> Option<POINT> {
    let mut rect = RECT::default();
    // SAFETY: the structure is ours.
    unsafe {
        // A minimized one is somewhere far away.
        if IsIconic(owner).as_bool() {
            return None;
        }
        GetWindowRect(owner, &mut rect).ok()?;
    }
    let mut x = (rect.left + rect.right - width) / 2;
    let mut y = ((rect.top + rect.bottom - height) / 2).max(rect.top);
    if let Some(free) = free_area(owner) {
        x = x.min(free.right - width).max(free.left);
        y = y.min(free.bottom - height).max(free.top);
    }
    Some(POINT { x, y })
}

impl Window {
    /// Make one, which isn't shown yet.
    pub fn new(state: WindowState, owner: Option<HWND>) -> Result<Self> {
        let id = state.id;
        let object = byo_winui_bindings::Window::new().part("make a window")?;
        let window: IWindow = object.cast()?;
        let mut handle = HWND::default();
        // SAFETY: the pointer is to a value of ours.
        let native = object
            .cast::<IWindowNative>()
            .and_then(|o| unsafe { o.window_handle(&mut handle) });
        native.part("get the handle of a window")?;
        let more: IWindow2 = object.cast()?;
        more.SetSystemBackdrop(&MicaBackdrop::new()?.cast::<SystemBackdrop>()?)
            .or_say("have Mica behind a window");
        let app_window: IAppWindow = more.AppWindow()?.cast()?;
        let presenter: OverlappedPresenter = app_window.Presenter()?.cast()?;
        let view = View::new().part("make the content of a window")?;
        let holder = Holder::new(&view.root, id).part("make what the content is in")?;
        window.SetContent(&holder.grid.element()?)?;
        let mut events = vec![
            window.Activated(move |_, args| {
                let Some(args) = args.as_ref() else {
                    return;
                };
                let state = args.cast::<IWindowActivatedEventArgs>();
                let state = state.and_then(|args| args.WindowActivationState());
                if let (Some(host), Some(state)) = (host(), state.or_say("see what is active")) {
                    host.activated(id, state != WindowActivationState::Deactivated);
                }
            })?,
            app_window.Closing(move |_, args| {
                // The app decides about it.
                if let Some(args) = args.as_ref() {
                    let args = args.cast::<IAppWindowClosingEventArgs>();
                    let kept = args.and_then(|args| args.SetCancel(true));
                    kept.or_say("keep a window open");
                }
                // Whoever has to answer something first can't close what that is about.
                if let Some(host) = host().filter(|host| !host.dialogs.covers(id)) {
                    host.input(Input::Close { window: id });
                }
            })?,
            app_window.Changed(move |_, _| {
                if let Some(host) = host() {
                    host.happened(Happened::Sized(id));
                }
            })?,
            view.root.framework()?.SizeChanged(move |_, _| {
                if let Some(host) = host() {
                    host.happened(Happened::Sized(id));
                }
            })?,
        ];
        // Someone may have pressed something above the content, which takes the focus away. The next step gives it back.
        let moved = move |_: Ref<IInspectable>, _: Ref<RoutedEventArgs>| {
            if let Some(host) = host() {
                host.happened(Happened::FocusMoved);
            }
        };
        let outer = holder.grid.ui()?;
        events.extend([outer.GotFocus(moved)?, outer.LostFocus(moved)?]);
        events.extend(crate::input::listen(&view.root, id).part("hear about pointers")?);
        events.extend(crate::keyboard::listen(&view.root, id).part("hear about keys")?);
        let new = Self {
            window,
            handle,
            app_window,
            presenter,
            view,
            holder,
            plan: Plan::default(),
            size: [0; 2],
            scale: win32::scale_of(handle),
            told: Told::default(),
            is_shown: false,
            made: Instant::now(),
            covered: [0.0; 2],
            open: None,
            look: None,
            state,
            _events: events,
        };
        new.set_title();
        if new.state.parent.is_none() {
            win32::set_icon(handle);
            let shown = new.holder.title.set_icon(new.scale);
            shown.or_say("show the icon of the app");
        }
        new.set_frame();
        new.show_above();
        new.set_owner(owner);
        new.set_size(owner);
        new.set_limits();
        Ok(new)
    }

    pub fn set_title(&self) {
        self.window
            .SetTitle(&self.state.title)
            .or_say("give a window its title");
        let shown = self.holder.title.set_text(&self.state.title);
        shown.or_say("show the title of a window");
    }

    fn frame(&self) -> Frame {
        frame_of(&self.state, self.holder.has_bar())
    }

    /// Whether there are a title and a menu bar above the content
    fn has_above(&self) -> [bool; 2] {
        let frame = self.frame();
        [frame == Frame::System, self.holder.has_bar()]
            .map(|has| has && frame != Frame::None && !self.told.is_fullscreen)
    }

    /// The height of what is above the content, in pixels
    pub fn above(&self) -> i32 {
        let heights = self.has_above().into_iter().zip([title::HEIGHT, BAR]);
        let height: f32 = heights.filter(|(has, _)| *has).map(|(_, h)| h).sum();
        (height * win32::scale_of(self.handle)).round() as i32
    }

    /// Give it a menu bar, or take that away. The window makes space for it, not the content.
    pub fn set_bar(&mut self, bar: Option<&MenuBar>) {
        let before = (self.frame(), self.holder.has_bar());
        self.holder.set_bar(bar).or_say("give a window its menus");
        self.show_above();
        if before == (self.frame(), self.holder.has_bar()) {
            return;
        }
        if before.0 != self.frame() {
            self.set_frame();
            self.look = None;
        }
        if !self.is_shown {
            self.set_size(None);
        } else if !self.told.is_fullscreen && !self.told.is_maximized && !self.told.is_minimized {
            self.set_pixels(self.size, None);
        }
        self.set_limits();
    }

    fn show_above(&self) {
        let [has_title, has_bar] = self.has_above();
        let shown = self.holder.show(has_title, has_bar, self.state.is_waiting);
        shown.or_say("show the title and the menus of a window");
    }

    /// Where the pointer is in the content, also if that is outside
    pub fn pointer(&self) -> Option<[f32; 2]> {
        let mut at = POINT::default();
        // SAFETY: the structure is ours.
        let is_known = unsafe {
            GetCursorPos(&mut at).is_ok() && ScreenToClient(self.handle, &mut at).as_bool()
        };
        is_known.then(|| [at.x, at.y - self.above()].map(|v| v as f32 / self.scale))
    }

    pub fn contains(&self, at: [f32; 2]) -> bool {
        let size = self.logical();
        (0..2).all(|i| (0.0..size[i]).contains(&at[i]))
    }

    /// Dialogs need it. It isn't there before XAML is ready with the window.
    pub fn xaml_root(&self) -> Result<XamlRoot> {
        self.view.root.ui()?.XamlRoot()
    }

    /// Nobody sees it any more, but something of Windows still needs it.
    pub fn hide(&self) {
        // SAFETY: only a call
        let _ = unsafe { ShowWindow(self.handle, SW_HIDE) };
    }

    /// Nobody can minimize dialogs, as they go away with their owner.
    fn presenter(&self) -> Result<IOverlappedPresenter> {
        let presenter: IOverlappedPresenter = self.presenter.cast()?;
        let is_dialog = self.state.parent.is_some();
        presenter.SetIsResizable(self.state.is_resizable)?;
        presenter.SetIsMaximizable(self.state.is_resizable && !is_dialog)?;
        presenter.SetIsMinimizable(self.state.can_minimize && !is_dialog)?;
        Ok(presenter)
    }

    /// Change what is around the content.
    pub fn set_frame(&self) {
        let frame = self.frame();
        let set = || {
            let has_title = frame != Frame::None;
            self.presenter()?.SetBorderAndTitleBar(true, has_title)?;
            let bar = self.app_window.TitleBar()?.cast::<IAppWindowTitleBar>()?;
            bar.SetExtendsContentIntoTitleBar(has_title)?;
            if has_title {
                let height = match frame {
                    Frame::Overlay => TitleBarHeightOption::Tall,
                    _ => TitleBarHeightOption::Standard,
                };
                bar.cast::<IAppWindowTitleBar2>()?
                    .SetPreferredHeightOption(height)?;
                let none = Some(Color::default());
                bar.SetButtonBackgroundColor(none)?;
                bar.SetButtonInactiveBackgroundColor(none)?;
            }
            Ok::<(), windows_core::Error>(())
        };
        set().or_say("give a window its frame");
    }

    /// It is always above its owner, and goes away with it.
    pub fn set_owner(&self, owner: Option<HWND>) {
        let owner = owner.unwrap_or_default().0 as isize;
        // SAFETY: only a call
        unsafe { SetWindowLongPtrW(self.handle, GWLP_HWNDPARENT, owner) };
    }

    /// Give the content the size that the engine wants. New dialogs are in the middle of their owner.
    pub fn set_size(&self, center_on: Option<HWND>) {
        let scale = win32::scale_of(self.handle);
        let wanted = self.state.size.map(|v| (v * scale).round().max(1.0) as i32);
        self.set_pixels(wanted, center_on);
    }

    fn set_pixels(&self, [width, height]: [i32; 2], center_on: Option<HWND>) {
        let mut wanted = [width, height + self.above()];
        // What is around the content can be different after the first time, as Windows asks for it then.
        for _ in 0..2 {
            let Some([outer, inner]) = sizes(self.handle) else {
                return;
            };
            let around = [0, 1].map(|i| (outer[i] - inner[i]).max(0));
            // One that is larger than the screen would have its edges where nobody gets to them.
            if let Some(free) = free_area(center_on.unwrap_or(self.handle)) {
                let most = [free.right - free.left, free.bottom - free.top];
                wanted = [0, 1].map(|i| wanted[i].min(most[i] - around[i]).max(1));
            }
            let size = [0, 1].map(|i| wanted[i] + around[i]);
            let at = center_on.and_then(|owner| middle(owner, size));
            // Where Windows has put a new one depends on the size that it had then.
            let at = at.or_else(|| win32::moved_in(self.handle, size).filter(|_| !self.is_shown));
            if inner == wanted && at.is_none() {
                return;
            }
            let mut flags = SWP_NOZORDER | SWP_NOACTIVATE;
            if at.is_none() {
                flags |= SWP_NOMOVE;
            }
            let POINT { x, y } = at.unwrap_or_default();
            // SAFETY: only a call
            let done = unsafe { SetWindowPos(self.handle, None, x, y, size[0], size[1], flags) };
            if let Err(e) = done {
                eprintln!("can’t resize a window: {e}");
            }
        }
    }

    /// The smallest and largest sizes that people can give it
    pub fn set_limits(&self) {
        let Some([outer, inner]) = sizes(self.handle) else {
            return;
        };
        let scale = win32::scale_of(self.handle);
        let px = |i: usize, v: f32| {
            let above = if i == 1 { self.above() } else { 0 };
            (v * scale).round() as i32 + above + (outer[i] - inner[i]).max(0)
        };
        // If everything is large, an app can want more than the screen has.
        let free = free_area(self.handle).map(|f| [f.right - f.left, f.bottom - f.top]);
        let free = free.unwrap_or([i32::MAX; 2]);
        let least = |i: usize| px(i, self.state.min[i]).min(free[i]);
        let most = |i: usize| self.state.max[i].map(|v| px(i, v));
        let set = || {
            let sizes: IOverlappedPresenter3 = self.presenter.cast()?;
            sizes.SetPreferredMinimumWidth(Some(least(0)))?;
            sizes.SetPreferredMinimumHeight(Some(least(1)))?;
            sizes.SetPreferredMaximumWidth(most(0))?;
            sizes.SetPreferredMaximumHeight(most(1))
        };
        set().or_say("limit the size of a window");
    }

    /// Take in what the engine says now. Returns whether its size may be another one.
    pub fn change(&mut self, now: WindowState, owner: Option<HWND>) {
        let before = std::mem::replace(&mut self.state, now);
        let now = &self.state;
        if before.title != now.title {
            self.set_title();
        }
        let has_other_frame = before.decorations != now.decorations;
        if has_other_frame {
            self.set_frame();
            self.show_above();
            self.look = None;
        } else if before.is_waiting != now.is_waiting {
            self.show_above();
        } else if before.is_resizable != now.is_resizable
            || before.can_minimize != now.can_minimize
            || before.parent != now.parent
        {
            self.presenter().or_say("change what a window can do");
        }
        if before.parent != now.parent {
            self.set_owner(owner);
        }
        if now.is_new_size && !self.told.is_fullscreen {
            // Nobody has seen it yet, so it is still put in the middle.
            self.set_size(owner.filter(|_| !self.is_shown));
        }
        if has_other_frame || before.min != now.min || before.max != now.max {
            self.set_limits();
        }
    }

    pub fn fill_screen(&self, is_on: bool) {
        let done = match is_on {
            true => self
                .app_window
                .SetPresenterByKind(AppWindowPresenterKind::FullScreen),
            false => self
                .presenter
                .cast::<AppWindowPresenter>()
                .and_then(|known| self.app_window.SetPresenter(&known)),
        };
        done.or_say("fill the screen with a window");
    }

    /// What Windows has done with it
    pub fn now(&self) -> Told {
        let kind = self
            .app_window
            .Presenter()
            .and_then(|presenter| presenter.cast::<IAppWindowPresenter>()?.Kind());
        // SAFETY: only calls
        let (is_maximized, is_minimized) = unsafe {
            (
                IsZoomed(self.handle).as_bool(),
                IsIconic(self.handle).as_bool(),
            )
        };
        let is_fullscreen = kind.is_ok_and(|kind| kind == AppWindowPresenterKind::FullScreen);
        Told {
            is_fullscreen,
            is_maximized: is_maximized && !is_fullscreen,
            is_minimized,
        }
    }

    /// What the engine has to hear about its size and state
    pub fn sized(&mut self) -> Vec<Input> {
        let id = self.state.id;
        let mut inputs = Vec::new();
        let told = self.now();
        if told != self.told {
            self.told = told;
            self.show_above();
            inputs.push(Input::State {
                window: id,
                fullscreen: told.is_fullscreen,
                maximized: told.is_maximized,
                minimized: told.is_minimized,
            });
        }
        let scale = win32::scale_of(self.handle);
        let Some([_, size]) = sizes(self.handle).filter(|_| !told.is_minimized) else {
            return inputs;
        };
        let is_other_scale = scale != self.scale;
        self.scale = scale;
        let size = [size[0].max(1), (size[1] - self.above()).max(1)];
        if size != self.size || is_other_scale {
            self.size = size;
            if is_other_scale {
                self.set_limits();
            }
            let [width, height] = self.logical();
            inputs.push(Input::Resize {
                window: id,
                width,
                height,
                scale,
            });
        }
        inputs
    }

    /// The size of the content
    pub fn logical(&self) -> [f32; 2] {
        self.size.map(|v| v as f32 / self.scale)
    }

    pub fn show(&mut self) {
        self.is_shown = true;
        self.window.Activate().or_say("show a window");
        let [width, height] = self.size;
        eprintln!("a window of {width} × {height} pixels is shown");
    }

    /// Make it dark or light, as what is in it.
    pub fn set_look(&self, is_dark: bool, [r, g, b]: [u8; 3]) {
        let (theme, bar) = match is_dark {
            true => (ElementTheme::Dark, TitleBarTheme::Dark),
            false => (ElementTheme::Light, TitleBarTheme::Light),
        };
        let set = || {
            self.holder.grid.framework()?.SetRequestedTheme(theme)?;
            self.app_window
                .TitleBar()?
                .cast::<IAppWindowTitleBar3>()?
                .SetPreferredTheme(bar)
        };
        set().or_say("make a window dark or light");
        let shape = Shape {
            handle: self.handle,
            // Only the title bar of the system has a color of its own.
            frame: Frame::System,
            is_resizable: self.state.is_resizable,
            is_fullscreen: self.told.is_fullscreen,
            has_bar: false,
        };
        win32::set_look(shape, is_dark, u32::from_le_bytes([r, g, b, 0]));
    }

    /// Height and width of the buttons on top of the content
    fn buttons(&self) -> Option<[f32; 2]> {
        if self.frame() != Frame::Overlay || self.told.is_fullscreen {
            return None;
        }
        let read = || {
            let bar = self.app_window.TitleBar()?.cast::<IAppWindowTitleBar>()?;
            Ok::<_, windows_core::Error>([bar.Height()?, bar.RightInset()?])
        };
        let found = read().or_say("see where the buttons of a window are")?;
        found
            .iter()
            .all(|v| *v > 0)
            .then(|| found.map(|v| v as f32 / self.scale))
    }

    /// Look what covers the content. Returns what the engine has to hear about it.
    pub fn cover(&mut self) -> Option<Input> {
        let buttons = self.buttons();
        self.open_title(buttons);
        let covered = buttons.unwrap_or_default();
        if covered == self.covered {
            return None;
        }
        self.covered = covered;
        Some(byo_host_win32::host::cover(self.state.id, covered))
    }

    /// The pointer is for the content where the title bar would be, apart from the buttons. What is there moves the window if it wants.
    fn open_title(&mut self, buttons: Option<[f32; 2]>) {
        let open = buttons.map(|[height, width]| {
            let can_pull = self.state.is_resizable && !self.told.is_maximized;
            let px = |v: f32| (v * self.scale).round() as i32;
            let top = if can_pull { px(EDGE) } else { 0 };
            RectInt32 {
                x: 0,
                y: top,
                width: (self.size[0] - px(width)).max(0),
                height: (px(height) - top).max(0),
            }
        });
        if open == self.open {
            return;
        }
        let set = || {
            let id = self.app_window.Id()?;
            let areas = InputNonClientPointerSource::GetForWindowId(id)?;
            let areas: IInputNonClientPointerSource = areas.cast()?;
            match open {
                Some(open) => areas.SetRegionRects(NonClientRegionKind::Passthrough, &[open]),
                None => areas.ClearRegionRects(NonClientRegionKind::Passthrough),
            }
        };
        set().or_say("open the title bar for what is in it");
        self.open = open;
    }

    /// Whether a point is on the buttons of Windows
    pub fn is_on_buttons(&self, x: f32, y: f32) -> bool {
        let [height, width] = self.covered;
        y < height && x >= self.logical()[0] - width
    }

    pub fn split(&self, nodes: &std::collections::HashMap<NodeId, plan::Node>) -> Plan {
        plan::plan(nodes, self.state.id, self.logical())
    }

    /// It is gone for the app.
    pub fn close(self) {
        // Nobody is asked about it.
        drop(self._events);
        self.window.Close().or_say("close a window");
    }
}
