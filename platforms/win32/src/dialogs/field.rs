//! Alerts with a field, which a `TaskDialog` can't have: a dialog of Windows with its controls, laid out like those without one

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::SystemServices::{SS_EDITCONTROL, SS_NOPREFIX};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

use super::alert::Alert;
use super::{Answer, Asked, Link, Shown, attach, label};
use crate::theme::{message_font, wide};
use crate::window;

/// The numbers of the other controls. Those of buttons are in the alert.
const FIELD: i32 = 50;
const CHECK: i32 = 51;
const WORDS: i32 = 52;

// Sizes at 100%, in pixels
const WIDTH: i32 = 360;
const AROUND: i32 = 12;
const GAP: i32 = 8;
const BUTTON: [i32; 2] = [80, 24];

/// An empty dialog, for the function of Windows. It has no menu, no class of its own, and no title yet.
#[repr(C, align(4))]
struct Template {
    dialog: DLGTEMPLATE,
    menu: u16,
    class: u16,
    title: u16,
}

/// What the dialog gets when it begins
struct Given<'a> {
    alert: &'a Alert,
    owner: Option<HWND>,
    name: &'a str,
    link: &'a Arc<Link>,
}

thread_local! {
    static PAGE: RefCell<Option<Rc<Page>>> = const { RefCell::new(None) };
}

struct Page {
    window: HWND,
    /// What it shows now
    alert: RefCell<Alert>,
    title: Option<HWND>,
    text: Option<HWND>,
    field: Option<HWND>,
    check: Option<HWND>,
    /// In the order of those in the alert
    buttons: Vec<Option<HWND>>,
    fonts: RefCell<Fonts>,
    title_color: COLORREF,
    /// How high what is above the buttons is, in pixels
    split: Cell<i32>,
    answer: RefCell<Option<Answer>>,
}

struct Fonts {
    text: HFONT,
    title: HFONT,
}

impl Fonts {
    fn new(dpi: u32) -> Self {
        let text = message_font(dpi);
        let mut title = text;
        title.lfHeight = title.lfHeight * 4 / 3;
        // SAFETY: both structures live as long as the calls.
        unsafe {
            Self {
                text: CreateFontIndirectW(&text),
                title: CreateFontIndirectW(&title),
            }
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for font in [self.text, self.title] {
            // SAFETY: the controls have other ones now, or are gone.
            let _ = unsafe { DeleteObject(font.into()) };
        }
    }
}

/// Show one with a field, and wait for the answer.
pub(super) fn show(alert: &Alert, owner: Option<HWND>, name: &str, link: &Arc<Link>) -> Answer {
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    let template = Template {
        dialog: DLGTEMPLATE {
            style: style.0 | (DS_MODALFRAME | DS_SETFOREGROUND) as u32,
            ..Default::default()
        },
        menu: 0,
        class: 0,
        title: 0,
    };
    let given = Given {
        alert,
        owner,
        name,
        link,
    };
    let (template, given): (*const Template, *const Given) = (&template, &given);
    // SAFETY: what it gets lives as long as the call, and is laid out as Windows wants it.
    let done = unsafe {
        let given = LPARAM(given as isize);
        DialogBoxIndirectParamW(None, template.cast(), owner, Some(called), given)
    };
    if done <= 0 {
        let e = windows::core::Error::from_thread();
        eprintln!("Windows can’t show an alert with a field: {e}");
    }
    let page = PAGE.take();
    page.and_then(|page| page.answer.take()).unwrap_or_default()
}

unsafe extern "system" fn called(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> isize {
    if message == WM_INITDIALOG {
        // SAFETY: that is what `show` gives, which waits for the dialog.
        let given = unsafe { &*(l.0 as *const Given) };
        window::set_title(window, given.name);
        let page = Rc::new(Page::new(window, given.alert));
        PAGE.set(Some(page.clone()));
        page.lay_out();
        page.resize(given.owner);
        if given.owner.is_none() {
            window::center(window);
        }
        page.text_changed();
        page.focus();
        attach(given.link, window, page);
        // The focus is where it has to be.
        return 0;
    }
    let Some(page) = PAGE.with_borrow(Clone::clone) else {
        return 0;
    };
    match message {
        WM_COMMAND => {
            let (number, what) = ((w.0 & 0xffff) as i32, (w.0 >> 16 & 0xffff) as u32);
            match number {
                FIELD if what == EN_CHANGE => page.text_changed(),
                FIELD | CHECK | WORDS => return 0,
                _ if what == BN_CLICKED => page.press(number),
                _ => return 0,
            }
            1
        }
        WM_CLOSE => {
            page.press(IDCANCEL.0);
            1
        }
        WM_ERASEBKGND => {
            page.fill(HDC(w.0 as _));
            // SAFETY: only a call. This is where the answer of a dialog belongs.
            unsafe { SetWindowLongPtrW(window, WINDOW_LONG_PTR_INDEX(DWLP_MSGRESULT as i32), 1) };
            1
        }
        // Also for the checkbox
        WM_CTLCOLORSTATIC => page.color(HDC(w.0 as _), HWND(l.0 as _)),
        WM_DPICHANGED => {
            let dpi = (w.0 & 0xffff) as u32;
            // The controls have the old ones until they get these.
            let old = page.fonts.replace(Fonts::new(dpi.max(96)));
            page.lay_out();
            drop(old);
            page.resize(None);
            1
        }
        _ => 0,
    }
}

fn control(
    window: HWND,
    class: PCWSTR,
    text: &str,
    style: WINDOW_STYLE,
    more: WINDOW_EX_STYLE,
    number: i32,
) -> Option<HWND> {
    let text = wide(text);
    let style = style | WS_CHILD | WS_VISIBLE;
    // In a child, the place of the menu has its number.
    let number = Some(HMENU(number as isize as _));
    // SAFETY: the texts live as long as the call.
    let made = unsafe {
        let text = PCWSTR(text.as_ptr());
        let window = Some(window);
        CreateWindowExW(
            more, class, text, style, 0, 0, 0, 0, window, number, None, None,
        )
    };
    made.inspect_err(|e| eprintln!("Windows can’t make a control: {e}"))
        .ok()
}

/// The color of Windows for the largest text in a dialog
fn title_color(window: HWND) -> COLORREF {
    // SAFETY: only calls, and the theme is given back.
    unsafe {
        let theme = OpenThemeData(Some(window), VSCLASS_TEXTSTYLE);
        if !theme.is_invalid() {
            let color = GetThemeColor(theme, TEXT_MAININSTRUCTION.0, 0, TMT_TEXTCOLOR);
            let _ = CloseThemeData(theme);
            if let Ok(color) = color {
                return color;
            }
        }
        COLORREF(GetSysColor(COLOR_WINDOWTEXT))
    }
}

fn text_of(window: HWND) -> String {
    // SAFETY: there is space for the text, and for the zero at its end.
    unsafe {
        let length = usize::try_from(GetWindowTextLengthW(window)).unwrap_or(0);
        let mut text = vec![0u16; length + 1];
        let length = usize::try_from(GetWindowTextW(window, &mut text)).unwrap_or(0);
        String::from_utf16_lossy(&text[..length])
    }
}

fn send(window: HWND, message: u32, w: usize, l: isize) -> isize {
    // SAFETY: this is the thread of the window, and whatever `l` is the address of lives as long as the call.
    unsafe { SendMessageW(window, message, Some(WPARAM(w)), Some(LPARAM(l))).0 }
}

impl Page {
    fn new(window: HWND, alert: &Alert) -> Self {
        let none = WINDOW_EX_STYLE(0);
        let words = |text: &str| {
            let style = WINDOW_STYLE(SS_NOPREFIX.0 | SS_EDITCONTROL.0);
            let is_there = !text.is_empty();
            is_there.then(|| control(window, WC_STATICW, text, style, none, WORDS))?
        };
        let style = |more: i32| WS_TABSTOP | WINDOW_STYLE(more as u32);
        // In the order of Tab, and what the field is about is right before it, for screen readers.
        let (title, text) = (words(&alert.title), words(&alert.text));
        let field = alert.field.as_ref().and_then(|field| {
            let is_password = if field.is_password { ES_PASSWORD } else { 0 };
            let style = style(ES_AUTOHSCROLL | is_password) | WS_GROUP;
            let made = control(
                window,
                WC_EDITW,
                &field.text,
                style,
                WS_EX_CLIENTEDGE,
                FIELD,
            )?;
            if !field.placeholder.is_empty() {
                let placeholder = wide(&field.placeholder);
                // 1: also while it has the focus
                send(made, EM_SETCUEBANNER, 1, placeholder.as_ptr() as isize);
            }
            Some(made)
        });
        let check = alert.check.as_ref().and_then(|check| {
            let style = style(BS_AUTOCHECKBOX) | WS_GROUP;
            control(window, WC_BUTTONW, &label(check), style, none, CHECK)
        });
        let default = alert.default().map(|button| button.number);
        let buttons = alert.buttons.iter().enumerate().map(|(i, button)| {
            let kind = match Some(button.number) == default {
                true => BS_DEFPUSHBUTTON,
                false => BS_PUSHBUTTON,
            };
            // Arrows go through them.
            let group = if i == 0 { WS_GROUP } else { WINDOW_STYLE(0) };
            let text = label(&button.label);
            let style = style(kind) | group;
            control(window, WC_BUTTONW, &text, style, none, button.number)
        });
        let buttons = buttons.collect();
        if let Some(default) = default {
            send(window, DM_SETDEFID, default as usize, 0);
        }
        // SAFETY: only a call
        let dpi = unsafe { GetDpiForWindow(window) }.max(96);
        let page = Self {
            window,
            alert: RefCell::new(alert.clone()),
            title,
            text,
            field,
            check,
            buttons,
            fonts: RefCell::new(Fonts::new(dpi)),
            title_color: title_color(window),
            split: Cell::new(0),
            answer: RefCell::new(None),
        };
        page.set_checked(alert.is_checked);
        page
    }

    fn set_checked(&self, is_checked: bool) {
        if let Some(check) = self.check {
            send(check, BM_SETCHECK, usize::from(is_checked), 0);
        }
    }

    fn focus(&self) {
        if let Some(field) = self.field {
            // SAFETY: only a call
            let _ = unsafe { SetFocus(Some(field)) };
            send(field, EM_SETSEL, 0, -1);
        }
    }

    /// How large a text is, if its lines break at `width`
    fn measure(&self, font: HFONT, text: &str, width: i32) -> [i32; 2] {
        let mut rect = RECT {
            right: width,
            ..Default::default()
        };
        let mut letters: Vec<u16> = text.encode_utf16().collect();
        if letters.is_empty() {
            return [0; 2];
        }
        let format = DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL;
        // SAFETY: the font is taken out of the context before that is given back.
        unsafe {
            let context = GetDC(Some(self.window));
            let before = SelectObject(context, font.into());
            DrawTextW(context, &mut letters, &mut rect, format);
            SelectObject(context, before);
            ReleaseDC(Some(self.window), context);
        }
        [rect.right, rect.bottom]
    }

    /// Put everything where it belongs, and have it use the fonts for the screen that it is on.
    fn lay_out(&self) {
        let alert = self.alert.borrow();
        let fonts = self.fonts.borrow();
        // SAFETY: only a call
        let dpi = unsafe { GetDpiForWindow(self.window) }.max(96) as i32;
        let px = |value: i32| (value * dpi + 48) / 96;
        let (around, gap) = (px(AROUND), px(GAP));
        let widths: Vec<i32> = alert
            .buttons
            .iter()
            .map(|button| {
                let [width, _] = self.measure(fonts.text, &button.label, i32::MAX / 2);
                (width + 2 * px(12)).max(px(BUTTON[0]))
            })
            .collect();
        let gaps = gap * (widths.len() as i32 - 1).max(0);
        let row = widths.iter().sum::<i32>() + gaps;
        let width = px(WIDTH).max(row);
        let [_, line] = self.measure(fonts.text, "X", width);
        let mut y = around;
        let mut put = |control: Option<HWND>, font: HFONT, height: i32| {
            let Some(control) = control else {
                return;
            };
            if y > around {
                y += gap;
            }
            place(control, font, [around, y, width, height]);
            y += height;
        };
        let [_, height] = self.measure(fonts.title, &alert.title, width);
        put(self.title, fonts.title, height);
        let [_, height] = self.measure(fonts.text, &alert.text, width);
        put(self.text, fonts.text, height);
        put(self.field, fonts.text, line + px(8));
        put(self.check, fonts.text, line + px(4));
        let split = y + around;
        self.split.set(split);
        let mut x = around + width - row;
        for (button, width) in self.buttons.iter().zip(widths) {
            if let Some(button) = button {
                let at = [x, split + around, width, px(BUTTON[1])];
                place(*button, fonts.text, at);
            }
            x += width + gap;
        }
        // SAFETY: only a call
        let _ = unsafe { InvalidateRect(Some(self.window), None, true) };
    }

    /// Give the window the size that `lay_out` needs, and put it in the middle of its owner.
    fn resize(&self, owner: Option<HWND>) {
        let scale = window::scale_of(self.window);
        let mut all = RECT::default();
        let children = [self.title, self.text, self.field, self.check];
        for child in children.iter().chain(&self.buttons).flatten() {
            let mut rect = RECT::default();
            // SAFETY: the structure is ours. On the screen, it is as large as in the window.
            if unsafe { GetWindowRect(*child, &mut rect) }.is_ok() {
                all.right = all.right.max(rect.right);
                all.bottom = all.bottom.max(rect.bottom);
            }
        }
        let mut corner = Default::default();
        // SAFETY: the structure is ours.
        let _ = unsafe { ClientToScreen(self.window, &mut corner) };
        let around = (AROUND as f32 * scale).round() as i32;
        let size = [
            all.right - corner.x + around,
            all.bottom - corner.y + around,
        ];
        let shape = window::Shape {
            handle: self.window,
            frame: window::Frame::System,
            is_resizable: false,
            is_fullscreen: false,
            has_bar: false,
        };
        window::set_size(shape, size.map(|v| v as f32 / scale), owner);
    }

    /// The button for Enter may need something in the field.
    fn text_changed(&self) {
        let is_empty = self.field.is_none_or(|field| text_of(field).is_empty());
        let alert = self.alert.borrow();
        for (button, handle) in alert.buttons.iter().zip(&self.buttons) {
            if let Some(handle) = handle
                && alert.needs_text(button)
            {
                // SAFETY: only a call
                let _ = unsafe { EnableWindow(*handle, !is_empty) };
            }
        }
    }

    /// Someone has pressed a button, or closes the dialog in another way.
    fn press(&self, number: i32) {
        if self.answer.borrow().is_some() {
            return;
        }
        let alert = self.alert.borrow();
        let text = self.field.map(text_of);
        // Windows says this if it doesn't know which one is for Enter.
        let number = match alert.default() {
            Some(default) if number == IDOK.0 => default.number,
            _ => number,
        };
        let has_no_text = text.as_ref().is_none_or(String::is_empty);
        let mut all = alert.buttons.iter();
        if has_no_text && all.any(|b| b.number == number && alert.needs_text(b)) {
            return;
        }
        let is_checked = |check| send(check, BM_GETCHECK, 0, 0) == BST_CHECKED.0 as isize;
        let is_checked = self.check.is_some_and(is_checked);
        *self.answer.borrow_mut() = Some(alert.answer(number, text, is_checked));
        self.close();
    }

    /// White above, and gray around the buttons, or what these are in the theme
    fn fill(&self, context: HDC) {
        let mut whole = RECT::default();
        // SAFETY: the context is there during the message, and the brushes belong to Windows.
        unsafe {
            let _ = GetClientRect(self.window, &mut whole);
            let split = self.split.get();
            let part = |top, bottom| RECT {
                top,
                bottom,
                ..whole
            };
            FillRect(context, &part(0, split), GetSysColorBrush(COLOR_WINDOW));
            let rest = part(split, whole.bottom);
            FillRect(context, &rest, GetSysColorBrush(COLOR_BTNFACE));
            let line = part(split, split + 1);
            FillRect(context, &line, GetSysColorBrush(COLOR_3DLIGHT));
        }
    }

    /// The colors of a text, and the brush for what is behind it
    fn color(&self, context: HDC, control: HWND) -> isize {
        // SAFETY: the context is there during the message, and the brush belongs to Windows.
        unsafe {
            let color = match Some(control) == self.title {
                true => self.title_color,
                false => COLORREF(GetSysColor(COLOR_WINDOWTEXT)),
            };
            SetTextColor(context, color);
            SetBkColor(context, COLORREF(GetSysColor(COLOR_WINDOW)));
            GetSysColorBrush(COLOR_WINDOW).0 as isize
        }
    }
}

fn place(control: HWND, font: HFONT, [x, y, width, height]: [i32; 4]) {
    send(control, WM_SETFONT, font.0 as usize, 1);
    let flags = SWP_NOZORDER | SWP_NOACTIVATE;
    // SAFETY: only a call
    let _ = unsafe { SetWindowPos(control, None, x, y, width, height, flags) };
}

impl Shown for Page {
    fn change(&self, to: Asked) {
        let Asked::Alert(new) = to else {
            return;
        };
        let old = self.alert.replace(new.clone());
        let field = |alert: &Alert| alert.field.as_ref().map(|field| field.text.clone());
        let texts = [
            (self.title, Some(old.title.clone()), Some(new.title.clone())),
            (self.text, Some(old.text.clone()), Some(new.text.clone())),
            (self.field, field(&old), field(&new)),
        ];
        for (control, old, new) in texts {
            if let (Some(control), Some(new)) = (control, new)
                && old.as_ref() != Some(&new)
            {
                window::set_title(control, &new);
            }
        }
        if old.is_checked != new.is_checked {
            self.set_checked(new.is_checked);
        }
        self.lay_out();
        self.resize(None);
        self.text_changed();
        // A button that can't be used any more would keep the keyboard.
        // SAFETY: only a call
        if unsafe { GetFocus() }.is_invalid() {
            self.focus();
        }
    }

    fn close(&self) {
        // SAFETY: this is the thread of the dialog.
        let _ = unsafe { EndDialog(self.window, 1) };
    }
}
