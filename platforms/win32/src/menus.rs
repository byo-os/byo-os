//! Menus of Windows: those that open next to something, and the bars of windows.
//!
//! What is in one only changes where it is different, as it may be open. While one is, Windows has a loop of its own, so it
//! opens from a message (`OPEN`), when nothing is borrowed.

use std::cell::{Cell, RefCell};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashMap};

use byo_compositor::engine::{Input, Menu, MenuItem, NodeId};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CreateFontIndirectW, DC_BRUSH, DT_CENTER, DT_HIDEPREFIX, DT_SINGLELINE,
    DT_VCENTER, DeleteObject, DrawTextW, FillRect, GetStockObject, GetWindowDC, HBRUSH, HDC,
    OffsetRect, ReleaseDC, SelectObject, SetBkMode, SetDCBrushColor, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, ODS_DISABLED, ODS_GRAYED, ODS_HOTLIGHT, ODS_INACTIVE, ODS_NOACCEL, ODS_SELECTED,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCSTR, PWSTR, s, w};

use crate::gpu::is_wine;
use crate::host::Host;
use crate::input::{high, low};
use crate::theme::{menu_font, wide};
use crate::widgets::Props;

/// A menu has to open.
pub const OPEN: u32 = WM_APP + 1;

/// Windows has 16 bits for the number of an item, and uses the last ones itself.
const MOST: u32 = 0xefff;

#[derive(Default)]
pub struct Menus {
    known: RefCell<Known>,
    /// The window that Windows has the loop of a menu for
    looping: Cell<Option<NodeId>>,
    /// Which one is open, if it isn't in a bar
    open: Cell<Option<NodeId>>,
    /// They go from right to left.
    pub is_rtl: Cell<bool>,
    /// They are dark, which not every Windows can do.
    is_dark: Cell<bool>,
}

#[derive(Default)]
struct Known {
    all: BTreeMap<NodeId, One>,
    numbers: Numbers,
    /// The one that has to open
    next: Option<NodeId>,
    /// What isn't needed any more. It may still be open.
    old: Vec<HMENU>,
}

struct One {
    window: NodeId,
    is_bar: bool,
    at: [f32; 4],
    is_at_pointer: bool,
    list: List,
}

/// What Windows calls each item
#[derive(Default)]
struct Numbers {
    last: u32,
    known: HashMap<u32, NodeId>,
}

impl Numbers {
    /// One that hasn't been used for as long as possible. 0 if there are too many, which can't be chosen then.
    fn give(&mut self, id: NodeId) -> u32 {
        for _ in 0..MOST {
            self.last = self.last % MOST + 1;
            if !self.known.contains_key(&self.last) {
                self.known.insert(self.last, id);
                return self.last;
            }
        }
        0
    }
}

/// A menu, and what Windows has in it
struct List {
    handle: HMENU,
    rows: Vec<Row>,
    is_bar: bool,
    /// There is an empty item at the end, as Windows opens no menu without any.
    has_blank: bool,
}

struct Row {
    id: NodeId,
    number: u32,
    look: RowLook,
    inner: Option<List>,
}

#[derive(Clone, Debug, PartialEq)]
struct RowLook {
    text: String,
    kind: MENU_ITEM_TYPE,
    state: MENU_ITEM_STATE,
}

/// Its keys are at the right, after a tab.
fn text(props: Props) -> String {
    // A single `&` would underline the next letter.
    let clean = |text: &str| text.replace(['\t', '\r', '\n'], " ").replace('&', "&&");
    let label = clean(props.label());
    match props.get("shortcut").filter(|keys| !keys.is_empty()) {
        Some(keys) => format!("{label}\t{}", clean(keys)),
        None => label,
    }
}

impl RowLook {
    fn of(item: &MenuItem, is_rtl: bool) -> Self {
        let props = Props(&item.props);
        let mut state = MFS_ENABLED;
        if props.has("disabled") {
            state |= MFS_DISABLED;
        }
        if props.has("checked") {
            state |= MFS_CHECKED;
        }
        Self {
            text: text(props),
            kind: match props.get("type") {
                Some("separator") => MFT_SEPARATOR,
                // The bar begins at the right with that, and menus open to the left.
                kind => {
                    let order = if is_rtl { MFT_RIGHTORDER } else { MFT_STRING };
                    order
                        | if kind == Some("radio") {
                            MFT_RADIOCHECK
                        } else {
                            MFT_STRING
                        }
                }
            },
            state,
        }
    }

    /// `text` has to live as long as what comes back.
    fn info(&self, text: &mut [u16]) -> MENUITEMINFOW {
        let mut info = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_FTYPE | MIIM_STATE,
            fType: self.kind,
            fState: self.state,
            ..Default::default()
        };
        if self.kind != MFT_SEPARATOR {
            info.fMask |= MIIM_STRING;
            info.dwTypeData = PWSTR(text.as_mut_ptr());
        }
        info
    }
}

fn has_more(item: &MenuItem) -> bool {
    Props(&item.props).has("submenu")
}

impl List {
    fn new(is_bar: bool) -> Option<Self> {
        // SAFETY: only calls
        let made = unsafe {
            match is_bar {
                true => CreateMenu(),
                false => CreatePopupMenu(),
            }
        };
        let handle = match made {
            Ok(handle) => handle,
            Err(e) => {
                eprintln!("Windows can’t make a menu: {e}");
                return None;
            }
        };
        Some(Self {
            handle,
            rows: Vec::new(),
            is_bar,
            has_blank: false,
        })
    }

    /// Have exactly these items. Says whether any of this level is different.
    fn fill(
        &mut self,
        items: &[MenuItem],
        is_rtl: bool,
        numbers: &mut Numbers,
        old: &mut Vec<HMENU>,
    ) -> bool {
        let mut is_different = false;
        if items.is_empty() {
            self.set_blank(true);
        }
        // An item can't get or lose its menu, so it is another one then.
        let stays: HashMap<NodeId, bool> = items.iter().map(|i| (i.id, has_more(i))).collect();
        for at in (0..self.rows.len()).rev() {
            let row = &self.rows[at];
            if stays.get(&row.id) != Some(&row.inner.is_some()) {
                let row = self.take(at);
                row.forget_numbers(numbers);
                old.extend(row.inner.map(|inner| inner.handle));
                is_different = true;
            }
        }
        for (at, item) in items.iter().enumerate() {
            let look = RowLook::of(item, is_rtl);
            let rest = self.rows.get(at..).unwrap_or_default();
            match rest.iter().position(|row| row.id == item.id) {
                Some(0) => is_different |= self.change(at, look),
                Some(further) => {
                    let row = self.take(at + further);
                    self.insert(at, Row { look, ..row });
                    is_different = true;
                }
                None => {
                    let inner = match has_more(item) {
                        true => Self::new(false),
                        false => None,
                    };
                    let row = Row {
                        id: item.id,
                        number: numbers.give(item.id),
                        look,
                        inner,
                    };
                    self.insert(at, row);
                    is_different = true;
                }
            }
            if let Some(inner) = &mut self.rows[at].inner {
                inner.fill(&item.items, is_rtl, numbers, old);
            }
        }
        if !items.is_empty() {
            self.set_blank(false);
        }
        is_different
    }

    fn set_blank(&mut self, is_there: bool) {
        if self.is_bar || std::mem::replace(&mut self.has_blank, is_there) == is_there {
            return;
        }
        let at = self.rows.len() as u32;
        // SAFETY: the menu is ours, and the text stays.
        let _ = unsafe {
            match is_there {
                true => AppendMenuW(self.handle, MF_STRING | MF_GRAYED, 0, w!("")),
                false => RemoveMenu(self.handle, at, MF_BYPOSITION),
            }
        };
    }

    fn insert(&mut self, at: usize, row: Row) {
        let mut text = wide(&row.look.text);
        let mut info = row.look.info(&mut text);
        info.fMask |= MIIM_ID;
        info.wID = row.number;
        if let Some(inner) = &row.inner {
            info.fMask |= MIIM_SUBMENU;
            info.hSubMenu = inner.handle;
        }
        // SAFETY: the structure has the size that it says, and the text lives as long as the call.
        if let Err(e) = unsafe { InsertMenuItemW(self.handle, at as u32, true, &info) } {
            eprintln!("Windows can’t add an item to a menu: {e}");
        }
        self.rows.insert(at, row);
    }

    /// The menu of the item stays.
    fn take(&mut self, at: usize) -> Row {
        // SAFETY: only a call
        let _ = unsafe { RemoveMenu(self.handle, at as u32, MF_BYPOSITION) };
        self.rows.remove(at)
    }

    fn change(&mut self, at: usize, look: RowLook) -> bool {
        let row = &mut self.rows[at];
        if row.look == look {
            return false;
        }
        let mut text = wide(&look.text);
        let mut info = look.info(&mut text);
        let mut now = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_STATE,
            ..Default::default()
        };
        // SAFETY: both structures have the size that they say, and the text lives as long as the calls.
        let done = unsafe {
            // The pointer may be on it, which is a part of its state.
            if GetMenuItemInfoW(self.handle, at as u32, true, &mut now).is_ok() {
                info.fState |= now.fState & MFS_HILITE;
            }
            SetMenuItemInfoW(self.handle, at as u32, true, &info)
        };
        if let Err(e) = done {
            eprintln!("Windows can’t change an item of a menu: {e}");
        }
        row.look = look;
        true
    }

    fn forget_numbers(&self, numbers: &mut Numbers) {
        for row in &self.rows {
            row.forget_numbers(numbers);
        }
    }

    /// The item that this is the menu of
    fn holder(&self, menu: HMENU) -> Option<NodeId> {
        self.rows.iter().find_map(|row| {
            let inner = row.inner.as_ref()?;
            match inner.handle == menu {
                true => Some(row.id),
                false => inner.holder(menu),
            }
        })
    }
}

impl Row {
    fn forget_numbers(&self, numbers: &mut Numbers) {
        numbers.known.remove(&self.number);
        if let Some(inner) = &self.inner {
            inner.forget_numbers(numbers);
        }
    }
}

impl Menus {
    /// The bar that a window has to have. Without menus, it has none.
    pub fn bar(&self, window: NodeId) -> Option<HMENU> {
        let known = self.known.borrow();
        let is_it = |one: &&One| one.is_bar && one.window == window && !one.list.rows.is_empty();
        known.all.values().find(is_it).map(|one| one.list.handle)
    }

    /// A window goes, and its bar with it. Says whether Windows is in the loop of a menu for it, as nobody will hear any more
    /// when that ends.
    pub fn window_closes(&self, window: NodeId, bar: Option<HMENU>) -> bool {
        let has_open = self.looping.get() == Some(window);
        if has_open {
            self.looping.set(None);
        }
        let Some(bar) = bar else {
            return has_open;
        };
        let known = &mut *self.known.borrow_mut();
        known.old.retain(|menu| *menu != bar);
        let numbers = &mut known.numbers;
        known.all.retain(|_, one| {
            let is_it = one.list.handle == bar;
            if is_it {
                one.list.forget_numbers(numbers);
            }
            !is_it
        });
        has_open
    }

    fn destroy_old(&self) {
        let old = std::mem::take(&mut self.known.borrow_mut().old);
        for menu in old {
            // SAFETY: it is ours, in no window or other menu, and not open.
            let _ = unsafe { DestroyMenu(menu) };
        }
    }
}

pub fn end_menu() {
    // SAFETY: only a call. This is the thread that has the menu.
    let _ = unsafe { EndMenu() };
}

impl Host {
    pub fn has_open_menu(&self) -> bool {
        let menus = &self.menus;
        menus.open.get().is_some() || menus.looping.get().is_some() || self.menu.get().is_some()
    }

    /// Take in what the engine says about them. The windows whose bars are different come back, and whether they have to be
    /// drawn again.
    pub fn take_menus(&self, new: Vec<Menu>, gone: Vec<NodeId>) -> BTreeMap<NodeId, bool> {
        let mut windows = BTreeMap::new();
        if new.is_empty() && gone.is_empty() {
            return windows;
        }
        let mut has_to_end = false;
        {
            let Known {
                all,
                numbers,
                next,
                old,
            } = &mut *self.menus.known.borrow_mut();
            for id in gone {
                if *next == Some(id) {
                    *next = None;
                }
                let Some(one) = all.remove(&id) else {
                    continue;
                };
                one.list.forget_numbers(numbers);
                old.push(one.list.handle);
                has_to_end |= self.menus.open.get() == Some(id);
                if one.is_bar {
                    has_to_end |= self.menus.looping.get() == Some(one.window);
                    windows.entry(one.window).or_insert(false);
                }
            }
            for menu in new {
                let (is_new, one) = match all.entry(menu.id) {
                    Entry::Occupied(known) => (false, known.into_mut()),
                    Entry::Vacant(free) => {
                        let Some(list) = List::new(menu.is_bar) else {
                            continue;
                        };
                        let one = One {
                            window: menu.window,
                            is_bar: menu.is_bar,
                            at: menu.at,
                            is_at_pointer: false,
                            list,
                        };
                        (true, free.insert(one))
                    }
                };
                let is_different =
                    one.list
                        .fill(&menu.items, self.menus.is_rtl.get(), numbers, old);
                if one.is_bar {
                    windows.entry(one.window).or_insert(false);
                    *windows.entry(menu.window).or_insert(false) |= is_different;
                } else if is_new {
                    *next = Some(menu.id);
                    // Only one can be open.
                    has_to_end |= self.has_open_menu();
                }
                one.window = menu.window;
                one.at = menu.at;
                one.is_at_pointer = Props(&menu.props).has("at-pointer");
            }
        }
        if has_to_end {
            end_menu();
        }
        windows
    }

    /// Show what `take_menus` has found, now that the windows are there.
    pub fn show_menus(&self, bars: BTreeMap<NodeId, bool>, is_dark: Option<bool>) {
        for (window, is_different) in bars {
            self.fit_bar(window);
            if is_different {
                self.draw_bar(window);
            }
        }
        if let Some(is_dark) = is_dark {
            let is_dark = set_dark(is_dark);
            if self.menus.is_dark.replace(is_dark) != is_dark {
                let all: Vec<NodeId> = self.state.borrow().windows.keys().copied().collect();
                all.into_iter().for_each(|id| self.draw_bar(id));
            }
        }
        self.menus_ready();
    }

    fn draw_bar(&self, id: NodeId) {
        let handle = {
            let state = self.state.borrow();
            let window = state.windows.get(&id).filter(|w| w.bar.is_some());
            window.map(|w| w.handle)
        };
        if let Some(handle) = handle {
            // SAFETY: only a call
            let _ = unsafe { DrawMenuBar(handle) };
        }
    }

    /// If none is open, clean up, and have the next one open.
    pub fn menus_ready(&self) {
        if self.has_open_menu() {
            return;
        }
        self.menus.destroy_old();
        if self.menus.known.borrow().next.is_some() {
            // SAFETY: only a call
            let _ = unsafe { PostMessageW(Some(self.hub), OPEN, WPARAM(0), LPARAM(0)) };
        }
    }

    /// Windows begins or ends its loop for a menu of a window.
    pub fn menu_loops(&self, window: NodeId, is_on: bool) {
        self.menus.looping.set(is_on.then_some(window));
        if !is_on {
            self.menus_ready();
        }
    }

    /// Open the menu that waits for it, and wait for what someone chooses.
    pub fn open_menu(&self) {
        if self.has_open_menu() {
            // There is another message when that one has closed.
            return;
        }
        let Some(id) = self.menus.known.borrow_mut().next.take() else {
            return;
        };
        let place = self.menu_place(id);
        let chosen = place.map_or(0, |(menu, window, at)| {
            let is_point = at.left == at.right && at.top == at.bottom;
            let around = TPMPARAMS {
                cbSize: size_of::<TPMPARAMS>() as u32,
                rcExclude: at,
            };
            let exclude: *const TPMPARAMS = &around;
            // Either button chooses something in a menu that the right one has opened.
            let how = match is_point {
                true => TPM_RIGHTBUTTON,
                false => TPM_VERTICAL,
            };
            let (side, x) = match self.menus.is_rtl.get() {
                true => (TPM_LAYOUTRTL | TPM_RIGHTALIGN, at.right),
                false => (TPM_LEFTALIGN, at.left),
            };
            let flags = (TPM_RETURNCMD | how | side).0;
            let exclude = (!is_point).then_some(exclude);
            let was_modal = self.is_modal.replace(true);
            self.menus.open.set(Some(id));
            // SAFETY: nothing is borrowed, the menu isn't destroyed while it is open, and the structure lives as long as the call.
            let chosen = unsafe {
                // The menu gets the release of the button, so the engine has to hear now that it is up.
                let _ = ReleaseCapture();
                TrackPopupMenuEx(menu, flags, x, at.bottom, window, exclude).0
            };
            self.menus.open.set(None);
            self.is_modal.set(was_modal);
            chosen
        });
        let (owner, item) = {
            let known = self.menus.known.borrow();
            let number = u32::try_from(chosen).unwrap_or(0);
            let owner = known.all.get(&id).map(|one| one.window);
            (owner, known.numbers.known.get(&number).copied())
        };
        // Otherwise, the engine has closed it, and wants to hear nothing.
        if let Some(owner) = owner {
            let mut props = Vec::new();
            if let Some(item) = item {
                self.menu_event(item, "press", Vec::new());
            } else if let Some((_, window, _)) = place
                && let Some(l) = pressed_outside(window)
            {
                let (x, y) = self.logical(owner, low(l.0), high(l.0));
                props.push(("client-x".to_owned(), x.to_string()));
                props.push(("client-y".to_owned(), y.to_string()));
            }
            self.menu_event(id, "close", props);
        }
        self.menus_ready();
    }

    fn menu_event(&self, node: NodeId, event: &str, props: Vec<(String, String)>) {
        self.input(Input::Widget {
            node,
            event: event.to_owned(),
            props,
        });
    }

    /// A menu, its window, and what it opens next to on the screen
    fn menu_place(&self, id: NodeId) -> Option<(HMENU, HWND, RECT)> {
        let known = self.menus.known.borrow();
        let one = known.all.get(&id)?;
        let state = self.state.borrow();
        let window = state.windows.get(&one.window)?;
        let [x, y, width, height] = one.at.map(|v| (v * window.scale).round() as i32);
        let (mut corner, mut width, mut height) = (POINT { x, y }, width.max(0), height.max(0));
        // SAFETY: the structure is ours.
        unsafe {
            if one.is_at_pointer {
                (width, height) = (0, 0);
                let _ = GetCursorPos(&mut corner);
            } else {
                let _ = ClientToScreen(window.handle, &mut corner);
            }
        }
        let at = RECT {
            left: corner.x,
            top: corner.y,
            right: corner.x + width,
            bottom: corner.y + height,
        };
        Some((one.list.handle, window.handle, at))
    }

    /// Someone has chosen something in a menu bar. Says whether it is one of ours.
    pub fn menu_chosen(&self, number: u32) -> bool {
        let item = {
            let known = self.menus.known.borrow();
            known.numbers.known.get(&number).copied()
        };
        if let Some(item) = item {
            self.menu_event(item, "press", Vec::new());
        }
        item.is_some()
    }

    /// Windows is about to show a menu.
    pub fn menu_opens(&self, menu: HMENU) {
        let item = {
            let known = self.menus.known.borrow();
            known.all.values().find_map(|one| one.list.holder(menu))
        };
        if let Some(item) = item {
            self.menu_event(item, "open-menu", Vec::new());
        }
    }
}

/// Where in a window someone has pressed to close a menu. Windows leaves that for the window, but nobody else should get it: it
/// would press a button again that has opened the menu.
fn pressed_outside(window: HWND) -> Option<LPARAM> {
    let mut message = MSG::default();
    let all = [
        WM_LBUTTONDOWN,
        WM_RBUTTONDOWN,
        WM_MBUTTONDOWN,
        WM_XBUTTONDOWN,
    ];
    all.into_iter().find_map(|kind| {
        // SAFETY: the structure is ours.
        let is_there =
            unsafe { PeekMessageW(&mut message, Some(window), kind, kind, PM_REMOVE) }.as_bool();
        is_there.then_some(message.lParam)
    })
}

// Dark menus. Windows has them, but no official way to ask for them: the functions have no names, only numbers, and neither have
// the messages and structures for bars. They are the same since 2019, and many programs count on that.

/// The first version where function 135 does what we want
const DARK_SINCE: u32 = 18362;

/// What function 135 takes
const FORCE_DARK: i32 = 2;
const FORCE_LIGHT: i32 = 3;

/// A bar has to be drawn, without what is in it.
pub const DRAW_BAR: u32 = 0x91;
pub const DRAW_BAR_ITEM: u32 = 0x92;

/// What comes with `DRAW_BAR`
#[repr(C)]
struct Bar {
    menu: HMENU,
    context: HDC,
    _flags: u32,
}

/// The start of what comes with `DRAW_BAR_ITEM`
#[repr(C)]
struct BarItem {
    item: DRAWITEMSTRUCT,
    bar: Bar,
    at: i32,
}

/// Those of `look.toml`, as Windows has no dark colors with names
const DARK: u8 = 0x20;
const DARK_HOVER: u8 = 0x4d;
const DARK_TEXT: u8 = 0xff;
const DARK_TEXT_MUTED: u8 = 0xc5;
const DARK_TEXT_FAINT: u8 = 0x8f;

fn gray(value: u8) -> COLORREF {
    COLORREF(u32::from_le_bytes([value, value, value, 0]))
}

/// Number 22621, for example, or 0 if it isn't known
fn windows_build() -> u32 {
    type Version = unsafe extern "system" fn(*mut u32, *mut u32, *mut u32);
    let (mut major, mut minor, mut build) = (0, 0, 0);
    // SAFETY: ntdll is always there, this is how its function looks, and all three numbers are ours.
    unsafe {
        let found = GetModuleHandleW(w!("ntdll.dll"))
            .ok()
            .and_then(|ntdll| GetProcAddress(ntdll, s!("RtlGetNtVersionNumbers")));
        if let Some(found) = found {
            let version =
                std::mem::transmute::<unsafe extern "system" fn() -> isize, Version>(found);
            version(&mut major, &mut minor, &mut build);
        }
    }
    // The bits above say which kind of build it is.
    build & 0xffff
}

/// Have all menus be dark or light. Says whether they are dark now.
fn set_dark(is_dark: bool) -> bool {
    type Prefer = unsafe extern "system" fn(i32) -> i32;
    type Flush = unsafe extern "system" fn();
    if is_wine() || windows_build() < DARK_SINCE {
        return false;
    }
    // SAFETY: the module stays loaded, as we draw with it, and in these versions, this is how both functions look.
    unsafe {
        let Ok(module) = GetModuleHandleW(w!("uxtheme.dll")) else {
            return false;
        };
        let find = |number: usize| {
            // A number instead of the address of a name
            GetProcAddress(module, PCSTR(std::ptr::without_provenance(number)))
        };
        let (Some(prefer), Some(flush)) = (find(135), find(136)) else {
            return false;
        };
        let prefer = std::mem::transmute::<unsafe extern "system" fn() -> isize, Prefer>(prefer);
        let flush = std::mem::transmute::<unsafe extern "system" fn() -> isize, Flush>(flush);
        prefer(if is_dark { FORCE_DARK } else { FORCE_LIGHT });
        flush();
    }
    is_dark
}

fn fill(context: HDC, rect: &RECT, color: u8) {
    // SAFETY: the context is there during the call, and the brush belongs to Windows.
    unsafe {
        SetDCBrushColor(context, gray(color));
        FillRect(context, rect, HBRUSH(GetStockObject(DC_BRUSH).0));
    }
}

/// Draw a menu bar in the dark, which Windows only does in the light. None if it has to do it itself.
pub fn draw_dark(host: &Host, window: HWND, message: u32, l: LPARAM) -> Option<LRESULT> {
    if !host.menus.is_dark.get() || l.0 == 0 {
        return None;
    }
    let known = host.menus.known.try_borrow().ok()?;
    let list = |menu: HMENU| {
        let mut all = known.all.values().filter(|one| one.is_bar);
        all.find(|one| one.list.handle == menu).map(|one| &one.list)
    };
    if message == DRAW_BAR {
        // SAFETY: Windows gives this structure with the message.
        let bar = unsafe { &*(l.0 as *const Bar) };
        list(bar.menu)?;
        let mut info = MENUBARINFO {
            cbSize: size_of::<MENUBARINFO>() as u32,
            ..Default::default()
        };
        let mut whole = RECT::default();
        // SAFETY: the structures are ours, and have the size that they say.
        unsafe {
            GetMenuBarInfo(window, OBJID_MENU, 0, &mut info).ok()?;
            GetWindowRect(window, &mut whole).ok()?;
            let _ = OffsetRect(&mut info.rcBar, -whole.left, -whole.top);
        }
        // There is a line above it, too.
        info.rcBar.top -= 1;
        fill(bar.context, &info.rcBar, DARK);
        return Some(LRESULT(0));
    }
    // SAFETY: Windows gives a structure with this message that begins like ours.
    let BarItem { item, bar, at } = unsafe { &*(l.0 as *const BarItem) };
    let row = list(bar.menu)?.rows.get(usize::try_from(*at).ok()?)?;
    let is = |flags: u32| item.itemState.0 & flags != 0;
    let is_hovered = is(ODS_HOTLIGHT.0 | ODS_SELECTED.0);
    let color = match is(ODS_GRAYED.0 | ODS_DISABLED.0) {
        true => DARK_TEXT_FAINT,
        false if is(ODS_INACTIVE.0) => DARK_TEXT_MUTED,
        false => DARK_TEXT,
    };
    let mut rect = item.rcItem;
    fill(
        bar.context,
        &rect,
        if is_hovered { DARK_HOVER } else { DARK },
    );
    let mut format = DT_CENTER | DT_SINGLELINE | DT_VCENTER;
    if is(ODS_NOACCEL.0) {
        format |= DT_HIDEPREFIX;
    }
    let mut letters: Vec<u16> = row.look.text.encode_utf16().collect();
    // SAFETY: the context is there during the calls, and the font is taken out of it before it goes.
    unsafe {
        let font = CreateFontIndirectW(&menu_font(GetDpiForWindow(window).max(96)));
        let before = SelectObject(bar.context, font.into());
        SetBkMode(bar.context, TRANSPARENT);
        SetTextColor(bar.context, gray(color));
        DrawTextW(bar.context, &mut letters, &mut rect, format);
        SelectObject(bar.context, before);
        let _ = DeleteObject(font.into());
    }
    Some(LRESULT(0))
}

/// Windows draws a light line between the bar and the content with the frame, so a dark one has to come after that.
pub fn draw_frame(
    host: &Host,
    id: NodeId,
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> Option<LRESULT> {
    let has_bar = {
        let state = host.state.borrow();
        state.windows.get(&id).is_some_and(|w| w.bar.is_some())
    };
    if !has_bar || !host.menus.is_dark.get() {
        return None;
    }
    // SAFETY: these are the values that came, the structures are ours, and the context is given back.
    unsafe {
        let answer = DefWindowProcW(window, message, w, l);
        let (mut whole, mut inner) = (RECT::default(), RECT::default());
        let mut corner = POINT::default();
        let is_known = GetWindowRect(window, &mut whole).is_ok()
            && GetClientRect(window, &mut inner).is_ok()
            && ClientToScreen(window, &mut corner).as_bool();
        let context = GetWindowDC(Some(window));
        if is_known && !context.is_invalid() {
            let (left, top) = (corner.x - whole.left, corner.y - whole.top);
            let line = RECT {
                left,
                top: top - 1,
                right: left + inner.right,
                bottom: top,
            };
            fill(context, &line, DARK);
        }
        ReleaseDC(Some(window), context);
        Some(answer)
    }
}

/// How much higher the bar of a window is than one with a single line, as its menus don't fit into that
pub fn more_lines(window: HWND, line: i32) -> i32 {
    let mut info = MENUBARINFO {
        cbSize: size_of::<MENUBARINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure has the size that it says.
    let is_known = unsafe { GetMenuBarInfo(window, OBJID_MENU, 0, &mut info) }.is_ok();
    // The line below the bar belongs to `line`.
    let height = info.rcBar.bottom - info.rcBar.top + 1;
    if is_known { (height - line).max(0) } else { 0 }
}

/// Whether the window with the focus has a menu bar
pub fn has_bar(window: HWND) -> bool {
    // SAFETY: only a call
    !unsafe { GetMenu(window) }.is_invalid()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: NodeId, props: &[(&str, &str)], items: Vec<MenuItem>) -> MenuItem {
        let props = props
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()));
        MenuItem {
            id,
            props: props.collect(),
            items,
        }
    }

    fn numbers_in(menu: HMENU) -> Vec<u32> {
        // SAFETY: only calls
        unsafe {
            let count = GetMenuItemCount(Some(menu));
            (0..count)
                .map(|at| {
                    let mut info = MENUITEMINFOW {
                        cbSize: size_of::<MENUITEMINFOW>() as u32,
                        fMask: MIIM_ID,
                        ..Default::default()
                    };
                    GetMenuItemInfoW(menu, at as u32, true, &mut info).unwrap();
                    info.wID
                })
                .collect()
        }
    }

    #[test]
    fn labels() {
        let new = item(
            1,
            &[("label", "Cut & Paste"), ("shortcut", "Ctrl+X")],
            vec![],
        );
        assert_eq!(text(Props(&new.props)), "Cut && Paste\tCtrl+X");
        let radio = item(1, &[("type", "radio"), ("disabled", "true")], vec![]);
        let look = RowLook::of(&radio, false);
        assert_eq!((look.kind, look.state), (MFT_RADIOCHECK, MFS_DISABLED));
    }

    #[test]
    fn only_what_is_different_changes() {
        let (mut numbers, mut old) = (Numbers::default(), Vec::new());
        let mut list = List::new(false).unwrap();
        list.fill(&[], false, &mut numbers, &mut old);
        assert_eq!(numbers_in(list.handle), [0]);
        let plain = |id| item(id, &[("label", "A")], vec![]);
        let more = |items| item(3, &[("label", "More"), ("submenu", "")], items);
        list.fill(
            &[plain(1), plain(2), more(vec![])],
            false,
            &mut numbers,
            &mut old,
        );
        assert_eq!(numbers_in(list.handle), [1, 2, 3]);
        let inner = list.rows[2].inner.as_ref().unwrap().handle;
        assert_eq!(list.holder(inner), Some(3));
        let next = [more(vec![plain(4)]), plain(5), plain(1)];
        assert!(list.fill(&next, false, &mut numbers, &mut old));
        // The same items keep their numbers (4 is in the menu of the first one), and the menu in one of them stays.
        assert_eq!(numbers_in(list.handle), [3, 5, 1]);
        assert_eq!(list.rows[0].inner.as_ref().unwrap().handle, inner);
        assert_eq!(numbers_in(inner).len(), 1);
        assert!(!list.fill(&next, false, &mut numbers, &mut old));
        assert!(old.is_empty());
        list.fill(&[plain(3)], false, &mut numbers, &mut old);
        assert_eq!(old, [inner]);
        assert_eq!(numbers.known.len(), 1);
        old.push(list.handle);
        for menu in old {
            // SAFETY: nothing else has it.
            unsafe { DestroyMenu(menu) }.unwrap();
        }
    }
}
