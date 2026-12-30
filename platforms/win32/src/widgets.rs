use super::*;
use byo::tree::ObjectTree;
use windows_sys::Win32::System::SystemServices::{
    SS_CENTER, SS_CENTERIMAGE, SS_ENDELLIPSIS, SS_LEFT, SS_NOPREFIX, SS_RIGHT,
};

pub(super) fn font_size(n: &Node) -> f32 {
    if let Some(size) = number(n, "font-size") {
        return size.clamp(8., 180.) as f32;
    }
    for (token, size) in [
        ("text-xs", 12.),
        ("text-xl", 21.),
        ("text-3xl", 29.),
        ("text-8xl", 86.),
    ] {
        if class(n, token) {
            return size;
        }
    }
    15.
}
pub(super) fn font((size, bold): (i32, bool)) -> HFONT {
    unsafe {
        CreateFontW(
            -size,
            0,
            0,
            0,
            if bold { 700 } else { 400 },
            0,
            0,
            0,
            DEFAULT_CHARSET.into(),
            0,
            0,
            CLEARTYPE_QUALITY.into(),
            0,
            w!("Segoe UI"),
        )
    }
}
pub(super) fn measure(n: &Node, owner: HWND, font: HFONT, scale: f32) -> Size<f32> {
    let width_of = |s: &str| unsafe {
        let text = wide(s);
        let dc = GetDC(owner);
        let previous = SelectObject(dc, font);
        let mut size = SIZE::default();
        GetTextExtentPoint32W(dc, text.as_ptr(), (text.len() - 1) as i32, &mut size);
        SelectObject(dc, previous);
        ReleaseDC(owner, dc);
        size.cx as f32 / scale
    };
    let text = prop(n, "content");
    let label = prop(n, "label");
    let (width, height) = match kind(n) {
        "text" if class(n, "wrap") => (0., font_size(n) * 4.6),
        "text" => (width_of(text) + 4., font_size(n) * 1.45),
        "menu-item" => (54., 34.),
        "button" if class(n, "flex-1") => (26., 32.),
        "button" => (44f32.max(width_of(label) + 32.), 34.),
        "checkbox" | "switch" => (width_of(label) + 34., 28.),
        "progress-bar" => (80., 14.),
        "radio-group" => (120., 28.),
        "select" | "stepper" | "segmented" | "text-field" | "slider" => (60., 32.),
        _ => (0., 0.),
    };
    Size { width, height }
}
enum Binding {
    Passive,
    Back,
    Rows,
    Press,
    Edit,
    Check,
    Choose(String),
    Step(Option<f64>),
    List(Vec<(String, String)>),
    Menu(Vec<(String, String)>),
    Range(f64, f64, f64),
}
pub(super) struct Spec {
    pub class: &'static str,
    pub style: u32,
    text: String,
    binding: Binding,
    checked: bool,
}
fn spec(class: &'static str, style: u32, text: &str, binding: Binding) -> Spec {
    Spec {
        class,
        style,
        text: text.into(),
        binding,
        checked: false,
    }
}
fn button(text: &str, style: i32, binding: Binding, checked: bool) -> Spec {
    Spec {
        checked,
        ..spec(
            "BUTTON",
            style as u32 | WS_TABSTOP,
            &text.replace('&', "&&"),
            binding,
        )
    }
}
pub(super) fn parts(n: &Node, tree: &ObjectTree) -> Vec<Spec> {
    let label = prop(n, "label");
    let value = prop(n, "value");
    let single = match kind(n) {
        "list-view" => spec(
            "LISTBOX",
            WS_TABSTOP
                | WS_VSCROLL
                | WS_BORDER
                | (LBS_NODATA | LBS_OWNERDRAWFIXED | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32,
            "",
            Binding::Rows,
        ),
        "navigation-view" if yes(n, "win-back") => button("← Back", 0, Binding::Back, false),
        "text" => {
            let alignment = if class(n, "text-right") {
                SS_RIGHT
            } else if class(n, "text-left") {
                SS_LEFT
            } else {
                SS_CENTER
            };
            spec(
                "STATIC",
                alignment
                    | SS_NOPREFIX
                    | if class(n, "wrap") {
                        0
                    } else {
                        SS_CENTERIMAGE | SS_ENDELLIPSIS
                    },
                prop(n, "content"),
                Binding::Passive,
            )
        }
        "text-field" => spec(
            "EDIT",
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
            value,
            Binding::Edit,
        ),
        "button" => button(
            if label == "⌫" { "←" } else { label },
            if yes(n, "primary") {
                BS_DEFPUSHBUTTON
            } else if n.props.contains_key("selected") {
                BS_CHECKBOX | BS_PUSHLIKE
            } else {
                BS_PUSHBUTTON
            },
            Binding::Press,
            yes(n, "selected"),
        ),
        "switch" | "checkbox" => button(label, BS_CHECKBOX, Binding::Check, yes(n, "checked")),
        "radio-group" | "segmented" => {
            let options = controls::options(prop(n, "options"));
            let selected = controls::chosen(kind(n), &options, value);
            return options
                .into_iter()
                .enumerate()
                .map(|(i, (id, name))| {
                    let style = if kind(n) == "segmented" {
                        BS_RADIOBUTTON | BS_PUSHLIKE
                    } else {
                        BS_RADIOBUTTON
                    };
                    let mut item =
                        button(name, style, Binding::Choose(id.into()), selected == Some(i));
                    if i == 0 {
                        item.style |= WS_GROUP
                    }
                    item
                })
                .collect();
        }
        "stepper" => {
            let step = |dir| {
                controls::stepped(
                    number(n, "value").unwrap_or_default(),
                    dir,
                    number(n, "min"),
                    number(n, "max"),
                    number(n, "step"),
                )
            };
            return vec![
                button("−", 0, Binding::Step(step(-1.)), false),
                spec(
                    "STATIC",
                    SS_CENTER | SS_CENTERIMAGE,
                    value,
                    Binding::Passive,
                ),
                button("+", 0, Binding::Step(step(1.)), false),
            ];
        }
        "menu" => button(
            &format!("{label}   ▼"),
            0,
            Binding::Menu(
                n.children
                    .iter()
                    .filter_map(|id| tree.get(id))
                    .map(|c| (c.id.clone(), prop(c, "label").to_owned()))
                    .collect(),
            ),
            false,
        ),
        "select" => spec(
            "COMBOBOX",
            WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
            value,
            Binding::List(
                controls::options(prop(n, "options"))
                    .into_iter()
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect(),
            ),
        ),
        "slider" => spec(
            "msctls_trackbar32",
            WS_TABSTOP | TBS_NOTICKS,
            "",
            Binding::Range(
                number(n, "min").unwrap_or(0.),
                number(n, "step").filter(|s| *s > 0.).unwrap_or(1.),
                number(n, "value").unwrap_or_default(),
            ),
        ),
        "progress-bar" => spec("msctls_progress32", 0, "", Binding::Passive),
        _ => return vec![],
    };
    vec![single]
}
pub(super) struct Widget {
    pub handle: HWND,
    pub owner: HWND,
    pub class: &'static str,
    pub style: u32,
    binding: Binding,
}
impl Drop for Widget {
    fn drop(&mut self) {
        unsafe {
            if self.class == "LISTBOX" {
                lists::remove(self.handle);
            }
            DestroyWindow(self.handle);
        }
    }
}
impl Widget {
    pub fn is_back(&self) -> bool {
        matches!(self.binding, Binding::Back)
    }
    pub fn new(owner: HWND, s: &Spec) -> Self {
        let handle = unsafe {
            CreateWindowExW(
                0,
                wide(s.class).as_ptr(),
                null_mut(),
                WS_CHILD | s.style,
                0,
                0,
                0,
                0,
                owner,
                null_mut(),
                GetModuleHandleW(null_mut()),
                null_mut(),
            )
        };
        assert!(
            !handle.is_null(),
            "{}: {}",
            s.class,
            std::io::Error::last_os_error()
        );
        Self {
            handle,
            owner,
            class: s.class,
            style: s.style,
            binding: Binding::Passive,
        }
    }
    pub fn refresh(&mut self, n: &Node, s: Spec, [x, y, width, height]: [i32; 4], font: HFONT) {
        let h = self.handle;
        unsafe {
            let send = |msg, w, l| SendMessageW(h, msg, w, l);
            send(WM_SETFONT, font as usize, 1);
            match &s.binding {
                Binding::Rows => {}
                Binding::List(items) => {
                    if !matches!(&self.binding,Binding::List(old) if old==items) {
                        send(CB_RESETCONTENT, 0, 0);
                        for (_, label) in items {
                            send(CB_ADDSTRING, 0, wide(label).as_ptr() as isize);
                        }
                    }
                    let index = items.iter().position(|(id, _)| s.text == *id);
                    send(CB_SETCURSEL, index.unwrap_or(usize::MAX), 0);
                    send(CB_SETITEMHEIGHT, usize::MAX, (height - 6).max(10) as isize);
                }
                Binding::Range(min, step, value) => {
                    let units = |v: f64| ((v - min) / step).round().max(0.) as i32 as isize;
                    send(TBM_SETRANGEMAX, 0, units(number(n, "max").unwrap_or(100.)));
                    // Apps may use the value without echoing it. Keep a dragged thumb
                    // in place through layout and unrelated updates.
                    if !matches!(self.binding, Binding::Range(a,b,c) if (a,b,c)==(*min,*step,*value))
                    {
                        send(TBM_SETPOS, 1, units(*value));
                    }
                }
                _ if self.class == "msctls_progress32" => {
                    send(PBM_SETRANGE32, 0, number(n, "max").unwrap_or(1.) as isize);
                    send(
                        PBM_SETPOS,
                        number(n, "value").unwrap_or_default() as usize,
                        0,
                    );
                }
                _ => {
                    if caption(h) != s.text {
                        SetWindowTextW(h, wide(&s.text).as_ptr());
                    }
                    if self.class == "BUTTON" {
                        send(BM_SETCHECK, s.checked as usize, 0);
                    }
                    if self.class == "EDIT" {
                        send(
                            EM_SETCUEBANNER,
                            0,
                            wide(prop(n, "placeholder")).as_ptr() as isize,
                        );
                    }
                }
            }
            EnableWindow(
                h,
                (!yes(n, "disabled") && !matches!(s.binding, Binding::Step(None))).into(),
            );
            let visible = width > 0 && height > 0 && !yes(n, "hidden");
            let flags = if visible {
                SWP_SHOWWINDOW
            } else {
                SWP_HIDEWINDOW
            };
            SetWindowPos(
                h,
                null_mut(),
                x,
                y,
                width,
                height + if self.class == "COMBOBOX" { 200 } else { 0 },
                SWP_NOACTIVATE | SWP_NOZORDER | flags,
            );
            self.binding = s.binding;
        }
    }
    pub fn action(&self, msg: u32, code: u32) -> Option<(Option<String>, Action)> {
        let h = self.handle;
        let action = match &self.binding {
            Binding::Rows if matches!(code, LBN_SELCHANGE | LBN_DBLCLK) => {
                let i = usize::try_from(unsafe { SendMessageW(h, LB_GETCURSEL, 0, 0) }).ok()?;
                if code == LBN_DBLCLK {
                    Action::Open(i)
                } else {
                    Action::Select(i)
                }
            }
            Binding::Edit if code == EN_CHANGE => Action::Input(caption(h)),
            Binding::Edit if code == 0 => Action::Enter(caption(h)),
            Binding::List(items) if code == CBN_SELCHANGE => {
                let index = unsafe { SendMessageW(h, CB_GETCURSEL, 0, 0) };
                let key = items.get(index as usize)?.0.clone();
                Action::Change(key)
            }
            Binding::Range(min, step, _) if msg == WM_HSCROLL => {
                // TBM_GETPOS is defined as WM_USER in commctrl.h.
                let pos = unsafe { SendMessageW(h, WM_USER, 0, 0) };
                Action::Change((min + pos as f64 * step).to_string())
            }
            _ if code != BN_CLICKED => return None,
            Binding::Menu(items) => unsafe {
                let popup = CreatePopupMenu();
                if popup.is_null() {
                    return None;
                }
                for (index, (_, label)) in items.iter().enumerate() {
                    AppendMenuW(
                        popup,
                        MF_STRING,
                        index + 1,
                        wide(&label.replace('&', "&&")).as_ptr(),
                    );
                }
                let mut anchor = RECT::default();
                GetWindowRect(h, &mut anchor);
                let chosen = TrackPopupMenu(
                    popup,
                    TPM_RETURNCMD | TPM_NONOTIFY,
                    anchor.left,
                    anchor.bottom,
                    0,
                    self.owner,
                    null_mut(),
                );
                DestroyMenu(popup);
                let (id, _) = items.get((chosen as usize).checked_sub(1)?)?;
                return Some((Some(id.clone()), Action::Press));
            },
            Binding::Back => Action::Back,
            Binding::Press => Action::Press,
            Binding::Check => {
                Action::Change((unsafe { SendMessageW(h, BM_GETCHECK, 0, 0) } == 0).to_string())
            }
            Binding::Choose(id) => Action::Change(id.clone()),
            Binding::Step(Some(v)) => Action::Change(v.to_string()),
            _ => return None,
        };
        Some((None, action))
    }
}
