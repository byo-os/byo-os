//! Single-threaded Win32 host. Views are layout nodes. Native controls belong
//! directly to the window so tab order and WM_COMMAND routing remain native.
#![cfg(windows)]
use byo::{
    Command,
    tree::{ObjectState as Node, PropValue},
};
use byo_runtime::{
    Action, Runtime, controls,
    layout::{self, Size},
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
use windows_sys::core::w;

mod files;
mod layers;
mod lists;
mod navigation;
mod widgets;
use widgets::*;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
fn kind(node: &Node) -> &str {
    node.kind.as_type().unwrap_or("")
}
fn prop<'a>(node: &'a Node, key: &str) -> &'a str {
    match node.props.get(key) {
        Some(PropValue::Str(s)) => s,
        Some(PropValue::Flag) => "true",
        _ => "",
    }
}
fn yes(n: &Node, key: &str) -> bool {
    !matches!(prop(n, key), "" | "false" | "0")
}
fn class(n: &Node, name: &str) -> bool {
    prop(n, "class").split_whitespace().any(|s| s == name)
}
fn number(n: &Node, key: &str) -> Option<f64> {
    prop(n, key).parse::<f64>().ok().filter(|x| x.is_finite())
}
fn caption(window: HWND) -> String {
    unsafe {
        let mut buf = vec![0; GetWindowTextLengthW(window) as usize + 1];
        let size = GetWindowTextW(window, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..size as usize])
    }
}

// Never call app code from a reentrant Win32 callback. Only copy scalar
// notifications, and ignore notifications from our own SetWindowText etc.
#[derive(Clone, Copy)]
struct Notice(HWND, u32, usize, isize);
thread_local! {static QUEUE: RefCell<Option<Vec<Notice>>> = const {RefCell::new(None)};}
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_PAINT if layers::paint(hwnd) => 0,
        WM_TIMER if layers::tick(hwnd, wp) => 0,
        WM_NCDESTROY => unsafe {
            layers::remove(hwnd);
            DefWindowProcW(hwnd, msg, wp, lp)
        },
        WM_DRAWITEM if lp != 0 => unsafe {
            let item = &*(lp as *const DRAWITEMSTRUCT);
            if item.CtlType == ODT_LISTBOX {
                lists::draw(item);
                return 1;
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        },
        WM_DPICHANGED => unsafe {
            // Windows owns the suggested rectangle only during this callback.
            if lp != 0 {
                let r = *(lp as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            PostMessageW(hwnd, WM_APP + WM_SIZE, 0, 0);
            0
        },
        // Sent messages may arrive inside GetMessage or a system sizing loop.
        // A posted notification always reaches the outer dispatch loop.
        WM_SIZE | WM_CLOSE => unsafe {
            PostMessageW(hwnd, WM_APP + msg, 0, 0);
            0
        },
        WM_COMMAND | WM_HSCROLL => {
            QUEUE.with_borrow_mut(|q| {
                if let Some(queue) = q {
                    queue.push(Notice(hwnd, msg, wp, lp))
                }
            });
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

struct Host {
    runtime: Runtime,
    files: files::Files,
    windows: HashMap<String, HWND>,
    widgets: HashMap<(String, usize), Widget>,
    fonts: HashMap<(i32, bool), HFONT>,
    fullscreen: bool,
}

impl Host {
    fn new(fullscreen: bool) -> Self {
        Self {
            fullscreen,
            runtime: Runtime::default(),
            files: files::Files::default(),
            windows: HashMap::new(),
            widgets: HashMap::new(),
            fonts: HashMap::new(),
        }
    }

    fn window(&mut self, node: &Node) -> HWND {
        if let Some(&h) = self.windows.get(&node.id) {
            return h;
        }
        let owner = self
            .windows
            .get(prop(node, "parent"))
            .copied()
            .unwrap_or_default();
        let full = owner.is_null() && self.fullscreen;
        let style = if full {
            WS_POPUP
        } else if yes(node, "fixed") || !owner.is_null() {
            WS_CAPTION | WS_SYSMENU
        } else {
            WS_OVERLAPPEDWINDOW
        };
        unsafe {
            let dpi = if owner.is_null() {
                GetDpiForSystem()
            } else {
                GetDpiForWindow(owner)
            };
            let scale = dpi as f64 / 96.;
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: (number(node, "width").unwrap_or(400.) * scale) as i32,
                bottom: (number(node, "height").unwrap_or(400.) * scale) as i32,
            };
            AdjustWindowRectExForDpi(&mut rect, style, 0, 0, dpi);
            let mut area = RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            };
            if !owner.is_null() {
                GetWindowRect(owner, &mut area);
            }
            let (width, height) = if full {
                (area.right, area.bottom)
            } else {
                (rect.right - rect.left, rect.bottom - rect.top)
            };
            let hwnd = CreateWindowExW(
                0,
                w!("BYOHost"),
                wide(prop(node, "title")).as_ptr(),
                style | WS_CLIPCHILDREN,
                (area.left + area.right - width) / 2,
                (area.top + area.bottom - height) / 2,
                width,
                height,
                owner,
                null_mut(),
                GetModuleHandleW(null_mut()),
                null_mut(),
            );
            assert!(
                !hwnd.is_null(),
                "CreateWindowExW: {}",
                std::io::Error::last_os_error()
            );
            self.windows.insert(node.id.clone(), hwnd);
            hwnd
        }
    }

    fn render(&mut self) {
        let tree = self.runtime.tree();
        let mut roots: Vec<_> = tree
            .roots()
            .into_iter()
            .filter_map(|id| tree.get(id))
            .filter(|n| kind(n) == "app-window")
            .cloned()
            .collect();
        roots.sort_by_key(|n| yes(n, "parent"));
        let mut live = HashSet::new();
        let mut blocked = HashSet::new();
        for root in &roots {
            let hwnd = self.window(root);
            if yes(root, "modal") || yes(root, "sheet") {
                blocked.insert(prop(root, "parent"));
            }
            let mut rect = RECT::default();
            unsafe {
                GetClientRect(hwnd, &mut rect);
            }
            if rect.right == 0 || rect.bottom == 0 {
                live.extend(
                    self.widgets
                        .iter()
                        .filter(|(_, v)| v.owner == hwnd)
                        .map(|(k, _)| k.clone()),
                );
                continue;
            }
            let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.;
            let margin = if prop(root, "class")
                .split_whitespace()
                .any(|s| s.starts_with("p-"))
            {
                0.
            } else {
                14.
            };
            let size = Size {
                width: (rect.right as f32 / scale - 2. * margin).max(1.),
                height: (rect.bottom as f32 / scale - 2. * margin).max(1.),
            };
            let layout_tree = navigation::project(self.runtime.tree(), size.width);
            let tree = layout_tree.as_ref();
            let boxes = layout::compute(tree, &root.id, size, |node, _, _| {
                let key = (
                    (font_size(node) * scale).round() as i32,
                    class(node, "font-bold"),
                );
                let f = *self.fonts.entry(key).or_insert_with(|| font(key));
                measure(node, hwnd, f, scale)
            })
            .expect("valid window layout");
            let mut layers = Vec::new();
            let mut todo = vec![(tree.get(&root.id).unwrap(), margin, margin)];
            while let Some((node, x, y)) = todo.pop() {
                let b = &boxes[&node.id];
                let mut x = x + b.location.x;
                // A flexible toolbar space absorbs the unallocated row width.
                if let Some(parent) = node.parent.as_ref().and_then(|p| tree.get(p))
                    && kind(parent) == "toolbar"
                    && parent
                        .children
                        .iter()
                        .take_while(|id| *id != &node.id)
                        .any(|id| {
                            tree.get(id)
                                .is_some_and(|n| kind(n) == "toolbar-space" && yes(n, "flexible"))
                        })
                    && let Some(last) = parent.children.last()
                {
                    x += (boxes[&parent.id].size.width
                        - boxes[last].location.x
                        - boxes[last].size.width)
                        .max(0.);
                }
                let y = y + b.location.y;
                if kind(node) != "menu" {
                    todo.extend(
                        node.children
                            .iter()
                            .rev()
                            .filter_map(|id| tree.get(id))
                            .map(|c| (c, x, y)),
                    );
                }
                let px = |v: f32| (v * scale).round() as i32;
                if matches!(kind(node), "view" | "layer")
                    && let Some(layer) = layers::Layer::new(
                        node,
                        [px(x), px(y), px(b.size.width), px(b.size.height)],
                    )
                {
                    layers.push(layer);
                }
                let specs = parts(node, tree);
                let count = specs.len() as f32;
                for (i, spec) in specs.into_iter().enumerate() {
                    let key = (node.id.clone(), i);
                    live.insert(key.clone());
                    let start = x + b.size.width * i as f32 / count;
                    let end = x + b.size.width * (i + 1) as f32 / count;
                    let mut bounds = [
                        px(start),
                        px(y),
                        px(end) - px(start),
                        px(y + b.size.height) - px(y),
                    ];
                    if kind(node) == "navigation-view" {
                        bounds[2] = px(100.);
                        bounds[3] = px(32.);
                    }
                    let mut size = font_size(node);
                    if spec.class == "BUTTON" && end - start < 46. {
                        size = size.min(12.);
                    }
                    let font_key = (px(size), class(node, "font-bold"));
                    let font = *self.fonts.entry(font_key).or_insert_with(|| font(font_key));
                    if self.widgets.get(&key).is_some_and(|w| {
                        w.owner != hwnd || w.style != spec.style || w.class != spec.class
                    }) {
                        self.widgets.remove(&key);
                    }
                    let widget = self
                        .widgets
                        .entry(key)
                        .or_insert_with(|| Widget::new(hwnd, &spec));
                    widget.refresh(node, spec, bounds, font);
                    if kind(node) == "list-view" {
                        let source = self.runtime.tree();
                        lists::refresh(widget.handle, source, source.get(&node.id).unwrap(), scale);
                    }
                }
            }
            layers::update(hwnd, layers);
        }
        self.widgets.retain(|key, _| live.contains(key));
        unsafe {
            for root in &roots {
                let h = self.windows[&root.id];
                EnableWindow(h, (!blocked.contains(root.id.as_str())).into());
                if IsWindowVisible(h) == 0 {
                    ShowWindow(h, SW_SHOW);
                    let first = GetNextDlgTabItem(h, null_mut(), 0);
                    if !first.is_null() {
                        SetFocus(first);
                    }
                }
            }
            self.windows.retain(|id, h| {
                if roots.iter().any(|n| &n.id == id) {
                    return true;
                }
                let owner = GetWindow(*h, GW_OWNER);
                DestroyWindow(*h);
                if !owner.is_null() {
                    SetActiveWindow(owner);
                }
                false
            });
        }
    }

    fn handle(&mut self, notice: Notice, update: &mut impl FnMut(Command) -> Vec<Command>) -> bool {
        let Notice(window, msg, wp, lp) = notice;
        let Some((id, _)) = self.windows.iter().find(|(_, h)| **h == window) else {
            return true;
        };
        if msg == WM_SIZE {
            self.render();
            return true;
        }
        let (id, action) = if msg == WM_CLOSE {
            if unsafe { IsWindowEnabled(window) } == 0 {
                return true;
            }
            if unsafe { GetWindow(window, GW_OWNER) }.is_null() {
                return false;
            }
            (id.clone(), Action::Close)
        } else {
            let Some(((id, _), widget)) = self
                .widgets
                .iter()
                .find(|(_, w)| w.handle == lp as HWND && w.owner == window)
            else {
                return true;
            };
            let Some((target, action)) = widget.action(msg, (wp >> 16) as u32) else {
                return true;
            };
            (target.unwrap_or_else(|| id.clone()), action)
        };
        if let Some(event) = self.runtime.control(&id, action) {
            self.apply(update(event), update);
        }
        !self.windows.is_empty()
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.widgets.clear();
        unsafe {
            for &h in self.windows.values() {
                if IsWindow(h) != 0 {
                    DestroyWindow(h);
                }
            }
            for &f in self.fonts.values() {
                DeleteObject(f);
            }
        }
    }
}

fn register() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_WIN95_CLASSES,
        });
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(null_mut()),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
            lpszClassName: w!("BYOHost"),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            panic!("window registration failed");
        }
    }
}

/// Run on the UI thread. Each callback receives a validated BYO event.
pub fn run(
    initial: Vec<Command>,
    mut update: impl FnMut(Command) -> Vec<Command>,
    fullscreen: bool,
) {
    register();
    unsafe {
        let mut host = Host::new(fullscreen);
        host.apply(initial, &mut update);
        let mut message = MSG::default();
        while !host.windows.is_empty() && GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            if message.message == lists::RANGE {
                if let Some(((id, _), _)) = host
                    .widgets
                    .iter()
                    .find(|(_, w)| w.handle == message.hwnd && w.class == "LISTBOX")
                    && let Some(action) = lists::range(message.hwnd)
                    && let Some(event) = host.runtime.control(id, action)
                {
                    host.apply(update(event), &mut update);
                }
                continue;
            }
            if message.message == WM_APP + WM_SIZE || message.message == WM_APP + WM_CLOSE {
                if !host.handle(
                    Notice(message.hwnd, message.message - WM_APP, 0, 0),
                    &mut update,
                ) {
                    return;
                }
                continue;
            }
            QUEUE.set(Some(Vec::new()));
            let active = GetActiveWindow();
            let key = message.wParam as u16;
            let focused = host.widgets.values().find(|w| w.handle == message.hwnd);
            let combo = focused.is_some_and(|w| {
                w.class == "COMBOBOX" && SendMessageW(w.handle, CB_GETDROPPEDSTATE, 0, 0) != 0
            });
            if message.message == WM_SYSKEYDOWN
                && key == VK_LEFT
                && let Some(back) = host
                    .widgets
                    .values()
                    .find(|w| w.owner == active && w.is_back())
            {
                SendMessageW(back.handle, BM_CLICK, 0, 0);
                message.message = WM_NULL;
            }
            let enter = message.message == WM_KEYDOWN && key == VK_RETURN;
            if enter && focused.is_some_and(|w| w.class == "LISTBOX") {
                SendMessageW(
                    active,
                    WM_COMMAND,
                    (LBN_DBLCLK as usize) << 16,
                    message.hwnd as isize,
                );
            } else if enter && focused.is_some_and(|w| w.class == "EDIT") {
                SendMessageW(active, WM_COMMAND, 0, message.hwnd as isize);
            } else if enter && focused.is_some_and(|w| w.class == "BUTTON") {
                SendMessageW(message.hwnd, BM_CLICK, 0, 0);
            } else if message.message == WM_KEYDOWN
                && key == VK_ESCAPE
                && !combo
                && (!GetWindow(active, GW_OWNER).is_null() || fullscreen)
            {
                SendMessageW(active, WM_CLOSE, 0, 0);
            } else if active.is_null() || IsDialogMessageW(active, &message) == 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            for notice in QUEUE.take().unwrap_or_default() {
                if !host.handle(notice, &mut update) {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../examples/gallery/mod.rs"]
mod gallery;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod lines;
#[cfg(test)]
#[path = "../../../examples/trails/mod.rs"]
mod trails;
