//! What Windows says to our windows

use std::collections::BTreeMap;

use byo_compositor::engine::{Input, NodeId};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmDefWindowProc;
use windows::Win32::Graphics::Gdi::{ClientToScreen, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::UiaRootObjectId;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::Ime::ISC_SHOWUICOMPOSITIONWINDOW;
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error, PCWSTR, Result, w};

use crate::access;
use crate::dialogs;
use crate::host::{Host, WAKE, host};
use crate::menus;
use crate::theme::wide;
use crate::widgets::{Choice, Props};
use crate::window::{self, CLASS, Frame, Shape};

const HUB: PCWSTR = w!("byo-hub");

pub fn register() -> Result<()> {
    // SAFETY: the structures are as large as they say, and the names stay.
    unsafe {
        let module = GetModuleHandleW(PCWSTR::null())?;
        let own = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_message),
            hInstance: module.into(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        let hub = WNDCLASSEXW {
            lpfnWndProc: Some(hub_message),
            lpszClassName: HUB,
            ..own
        };
        for class in [own, hub] {
            if RegisterClassExW(&class) == 0 {
                return Err(Error::from_thread());
            }
        }
    }
    Ok(())
}

/// A window that nobody sees, for messages from other threads and the timer
pub fn hub() -> Result<HWND> {
    let parent = Some(HWND_MESSAGE);
    // SAFETY: the names stay.
    unsafe {
        let none = WINDOW_EX_STYLE(0);
        CreateWindowExW(
            none,
            HUB,
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            parent,
            None,
            None,
            None,
        )
    }
}

unsafe extern "system" fn hub_message(hub: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if let Some(host) = host() {
        match message {
            WAKE => {
                host.woken();
                return LRESULT(0);
            }
            menus::OPEN => {
                host.open_menu();
                return LRESULT(0);
            }
            dialogs::ENDED => {
                host.dialog_ended(w.0);
                return LRESULT(0);
            }
            WM_TIMER => {
                host.tick();
                return LRESULT(0);
            }
            _ => {}
        }
    }
    // SAFETY: these are the values that came.
    unsafe { DefWindowProcW(hub, message, w, l) }
}

unsafe extern "system" fn window_message(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    let known = host().and_then(|host| {
        // Some calls send messages while we draw. Windows can answer these itself.
        if host.state.try_borrow_mut().is_err() {
            return None;
        }
        let id = host.window_at(window)?;
        Some((host, id))
    });
    let answer = known.and_then(|(host, id)| answer(host, id, window, message, w, l));
    // SAFETY: these are the values that came.
    answer.unwrap_or_else(|| unsafe { DefWindowProcW(window, message, w, l) })
}

/// None if Windows has to do what it always does
fn answer(
    host: &Host,
    id: NodeId,
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> Option<LRESULT> {
    let done = Some(LRESULT(0));
    match message {
        WM_CLOSE => {
            host.input(Input::Close { window: id });
            done
        }
        WM_SIZE => {
            host.sized(id);
            // While someone pulls at the edge, each size has to be there before the next one.
            host.step();
            done
        }
        WM_DPICHANGED => {
            let to = l.0 as *const RECT;
            // SAFETY: Windows gives a rectangle with this message.
            unsafe {
                let RECT {
                    left,
                    top,
                    right,
                    bottom,
                } = *to;
                let flags = SWP_NOZORDER | SWP_NOACTIVATE;
                let _ = SetWindowPos(window, None, left, top, right - left, bottom - top, flags);
            }
            host.sized(id);
            host.step();
            done
        }
        WM_PAINT => {
            // SAFETY: only a call
            let _ = unsafe { ValidateRect(Some(window), None) };
            host.exposed(id);
            done
        }
        WM_ERASEBKGND => Some(LRESULT(1)),
        WM_GETMINMAXINFO => {
            let to = l.0 as *mut MINMAXINFO;
            let state = host.state.borrow();
            let known = state.windows.get(&id)?;
            if known.before.is_some() {
                return None;
            }
            // SAFETY: Windows gives this structure with the message, and nobody else has it now.
            window::limit(known.shape(), &known.state, unsafe { &mut *to });
            done
        }
        WM_NCCALCSIZE if w.0 != 0 => {
            let shape = shape(host, id).filter(|s| s.frame != Frame::System)?;
            let to = l.0 as *mut RECT;
            // SAFETY: the structure of this message begins with the rectangle of the window.
            window::content(shape, unsafe { &mut *to });
            done
        }
        WM_NCHITTEST | WM_NCMOUSELEAVE | WM_NCMOUSEMOVE | WM_NCLBUTTONDOWN | WM_NCLBUTTONUP => {
            let shape = shape(host, id).filter(|s| s.frame != Frame::System)?;
            if shape.frame == Frame::Overlay {
                let mut answer = LRESULT(0);
                // The DWM knows where its buttons are.
                // SAFETY: the answer is ours.
                if unsafe { DwmDefWindowProc(window, message, w, l, &mut answer) }.as_bool() {
                    return Some(answer);
                }
            }
            if message != WM_NCHITTEST {
                return None;
            }
            let (x, y) = (l.0 as i16, (l.0 >> 16) as i16);
            let part = window::hit(shape, i32::from(x), i32::from(y))?;
            Some(LRESULT(part as isize))
        }
        WM_SETCURSOR if l.0 as u32 & 0xffff == HTCLIENT => {
            show_cursor();
            Some(LRESULT(1))
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            let is_focused = message == WM_SETFOCUS;
            if !is_focused {
                host.forget_keys();
            }
            host.focused(id, is_focused);
            done
        }
        WM_ENTERSIZEMOVE | WM_ENTERMENULOOP | WM_EXITSIZEMOVE | WM_EXITMENULOOP => {
            let is_modal = matches!(message, WM_ENTERSIZEMOVE | WM_ENTERMENULOOP);
            host.is_modal.set(is_modal);
            match message {
                WM_ENTERMENULOOP => host.menu_loops(id, true),
                WM_EXITMENULOOP => {
                    host.release_keys(id);
                    host.pointer_back(id, window);
                    host.menu_loops(id, false);
                }
                _ => {}
            }
            host.soon();
            None
        }
        WM_INITMENUPOPUP => {
            host.menu_opens(HMENU(w.0 as _));
            None
        }
        // Only menus have no window there.
        WM_COMMAND if l.0 == 0 => {
            let number = (w.0 & 0xffff) as u32;
            host.menu_chosen(number).then_some(LRESULT(0))
        }
        menus::DRAW_BAR | menus::DRAW_BAR_ITEM => menus::draw_dark(host, window, message, l),
        WM_NCPAINT | WM_NCACTIVATE => menus::draw_frame(host, id, window, message, w, l),
        WM_THEMECHANGED | WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => {
            host.themed();
            None
        }
        WM_GETOBJECT if l.0 as i32 == UiaRootObjectId => access::provide(host, id, window, w, l),
        WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP => {
            host.touch(id, window, message, w).then_some(LRESULT(0))
        }
        WM_XBUTTONDOWN | WM_XBUTTONUP | WM_XBUTTONDBLCLK => {
            host.mouse(id, window, message, w, l);
            Some(LRESULT(1))
        }
        WM_MOUSEFIRST..=WM_MOUSELAST | WM_MOUSELEAVE | WM_CAPTURECHANGED => {
            host.mouse(id, window, message, w, l).then_some(LRESULT(0))
        }
        WM_IME_SETCONTEXT => {
            // Unfinished text is in the app.
            let l = LPARAM(l.0 & !(ISC_SHOWUICOMPOSITIONWINDOW as isize));
            // SAFETY: apart from this bit, these are the values that came.
            Some(unsafe { DefWindowProcW(window, message, w, l) })
        }
        WM_IME_STARTCOMPOSITION => {
            host.place_candidates(id, window);
            done
        }
        WM_IME_COMPOSITION => {
            host.composed(id, window, l);
            done
        }
        WM_IME_ENDCOMPOSITION => {
            host.compose_nothing();
            done
        }
        WM_KEYFIRST..=WM_KEYLAST => host.key(id, window, message, w, l).then_some(LRESULT(0)),
        _ => None,
    }
}

fn shape(host: &Host, id: NodeId) -> Option<Shape> {
    let state = host.state.borrow();
    state.windows.get(&id).map(window::Window::shape)
}

/// Show the pointer that the engine wants. Its names are those of CSS.
pub fn show_cursor() {
    let Some(host) = host() else {
        return;
    };
    let name = match host.state.try_borrow() {
        Ok(state) => state.cursor.clone(),
        Err(_) => return,
    };
    let cursor = match name.as_str() {
        "none" => None,
        "pointer" | "grab" | "grabbing" => Some(IDC_HAND),
        "text" | "vertical-text" => Some(IDC_IBEAM),
        "wait" => Some(IDC_WAIT),
        "progress" => Some(IDC_APPSTARTING),
        "crosshair" | "cell" => Some(IDC_CROSS),
        "help" => Some(IDC_HELP),
        "not-allowed" | "no-drop" => Some(IDC_NO),
        "move" | "all-scroll" => Some(IDC_SIZEALL),
        "ew-resize" | "col-resize" | "e-resize" | "w-resize" => Some(IDC_SIZEWE),
        "ns-resize" | "row-resize" | "n-resize" | "s-resize" => Some(IDC_SIZENS),
        "nwse-resize" | "nw-resize" | "se-resize" => Some(IDC_SIZENWSE),
        "nesw-resize" | "ne-resize" | "sw-resize" => Some(IDC_SIZENESW),
        _ => Some(IDC_ARROW),
    };
    // SAFETY: these cursors belong to Windows.
    unsafe {
        let cursor = cursor.and_then(|name| LoadCursorW(None, name).ok());
        SetCursor(cursor);
    }
}

/// Open the menu of a `select`, and wait for what someone chooses.
pub fn menu(host: &Host, node: NodeId) {
    let Some((window, props, value, at)) = place(host, node) else {
        return;
    };
    let options = Props(&props).options();
    // SAFETY: the menu is ours, and the texts live as long as the calls.
    let chosen = unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        for (i, option) in options.iter().enumerate() {
            let _ = match option {
                Choice::Separator => AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()),
                Choice::Option { label, .. } => {
                    // A single one would underline the next letter.
                    let label = wide(&label.replace('&', "&&"));
                    AppendMenuW(menu, MF_STRING, i + 1, PCWSTR(label.as_ptr()))
                }
            };
        }
        let is_chosen = |option: &Choice| match option {
            Choice::Option { value: own, .. } => Some(*own) == value.as_deref(),
            Choice::Separator => false,
        };
        if let Some(i) = options.iter().position(is_chosen) {
            let (i, all) = (i as u32 + 1, options.len() as u32);
            let _ = CheckMenuRadioItem(menu, 1, all, i, MF_BYCOMMAND.0);
        }
        let around = TPMPARAMS {
            cbSize: size_of::<TPMPARAMS>() as u32,
            rcExclude: at,
        };
        let mut flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_LEFTBUTTON | TPM_VERTICAL;
        let mut x = at.left;
        if Props(&props).has("rtl") {
            flags |= TPM_LAYOUTRTL | TPM_RIGHTALIGN;
            x = at.right;
        }
        // The menu gets the release of the button, so nothing may wait for it.
        let _ = ReleaseCapture();
        let was_modal = host.is_modal.replace(true);
        host.menu.set(Some(node));
        access::opened(host, node, true);
        let chosen = TrackPopupMenuEx(menu, flags.0, x, at.bottom, window, Some(&around)).0;
        host.is_modal.set(was_modal);
        host.menu.set(None);
        access::opened(host, node, false);
        let _ = DestroyMenu(menu);
        chosen
    };
    if let Some(id) = host.window_at(window) {
        host.release_keys(id);
    }
    host.menus_ready();
    let index = usize::try_from(chosen).ok().and_then(|i| i.checked_sub(1));
    let Some(Choice::Option { value: new, .. }) = index.and_then(|i| options.get(i)) else {
        return;
    };
    if Some(*new) != value.as_deref() {
        let new = (*new).to_owned();
        let said = host.with(|parts, _| parts.widgets.choose(node, new), Some(node));
        host.say(said.unwrap_or_default());
    }
}

type Opened = (HWND, BTreeMap<String, String>, Option<String>, RECT);

/// The window of a widget, what it has and shows, and where it is on the screen
fn place(host: &Host, node: NodeId) -> Option<Opened> {
    let state = host.state.try_borrow().ok()?;
    let widget = state.scene.widget(node)?;
    let place = state.scene.place(node)?;
    let known = state.windows.get(&place.window)?;
    let [x, y, w, h] = place.rect().map(|v| (v * known.scale).round() as i32);
    let mut corner = POINT { x, y };
    // SAFETY: the structure is ours.
    let _ = unsafe { ClientToScreen(known.handle, &mut corner) };
    let at = RECT {
        left: corner.x,
        top: corner.y,
        right: corner.x + w,
        bottom: corner.y + h,
    };
    let value = state.widgets.value(node, widget).map(str::to_owned);
    Some((known.handle, widget.props.clone(), value, at))
}
