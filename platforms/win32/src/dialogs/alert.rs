//! What an alert has in it, and those without a field, which are a `TaskDialog`

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use byo_compositor::engine::{MenuItem, NodeId};
use windows::Win32::Foundation::{HWND, LPARAM, S_OK, WPARAM};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::{IDCANCEL, SendMessageW};
use windows::core::{BOOL, HRESULT, PCWSTR, s, w};

use super::{Answer, Asked, Link, Shown, attach, label};
use crate::theme::wide;
use crate::widgets::Props;

/// The numbers of buttons begin here, except for that of Cancel. Windows has its own below.
const FIRST: i32 = 100;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Alert {
    pub title: String,
    pub text: String,
    sign: Option<Sign>,
    pub field: Option<Field>,
    pub check: Option<String>,
    pub is_checked: bool,
    /// In the order of Windows, from the left
    pub buttons: Vec<Button>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Field {
    pub text: String,
    pub placeholder: String,
    pub is_password: bool,
    pub is_required: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Button {
    item: NodeId,
    pub label: String,
    pub is_default: bool,
    is_cancel: bool,
    /// What Windows calls it
    pub number: i32,
}

/// The pictures that Windows has for alerts. It also plays a sound for some.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sign {
    Warning,
    Error,
    Information,
}

impl Sign {
    /// That of an icon of ours, if it means the same. Windows warns of what destroys something.
    fn of(icon: &str, has_danger: bool) -> Option<Self> {
        let is = |names: &[&str]| names.iter().any(|name| icon.contains(name));
        if is(&["warning", "exclamationmark"]) {
            Some(Self::Warning)
        } else if is(&["error", "xmark.octagon"]) {
            Some(Self::Error)
        } else if is(&["information", "sf:info"]) {
            Some(Self::Information)
        } else {
            has_danger.then_some(Self::Warning)
        }
    }

    fn name(self) -> PCWSTR {
        match self {
            Self::Warning => TD_WARNING_ICON,
            Self::Error => TD_ERROR_ICON,
            Self::Information => TD_INFORMATION_ICON,
        }
    }
}

impl Alert {
    pub fn of(props: Props, items: &[MenuItem]) -> Self {
        let text = |name: &str| props.get(name).unwrap_or_default().to_owned();
        let mut buttons: Vec<Button> = items
            .iter()
            .map(|item| {
                let props = Props(&item.props);
                Button {
                    item: item.id,
                    label: props.label().to_owned(),
                    is_default: props.has("default"),
                    is_cancel: props.has("cancel"),
                    number: 0,
                }
            })
            .collect();
        // The one that is meant first, and the way out last. All others stay in the order of the app.
        buttons.sort_by_key(|button| match button {
            Button {
                is_cancel: true, ..
            } => 2,
            Button {
                is_default: true, ..
            } => 0,
            _ => 1,
        });
        for (button, number) in buttons.iter_mut().zip(FIRST..) {
            button.number = match button.is_cancel {
                true => IDCANCEL.0,
                false => number,
            };
        }
        let has_danger = items.iter().any(|item| Props(&item.props).has("danger"));
        Self {
            title: text("title"),
            text: text("text"),
            sign: Sign::of(&text("icon"), has_danger),
            field: props.get("field").map(|field| Field {
                text: field.to_owned(),
                placeholder: text("placeholder"),
                is_password: props.get("purpose") == Some("password"),
                is_required: props.has("required"),
            }),
            check: props
                .get("check")
                .filter(|check| !check.is_empty())
                .map(str::to_owned),
            is_checked: props.has("checked"),
            buttons,
        }
    }

    /// Whether only what is in its texts is different, or whether it is checked. Texts can't come or go.
    pub fn can_become(&self, new: &Self) -> bool {
        let is_same_kind = self.title.is_empty() == new.title.is_empty()
            && self.text.is_empty() == new.text.is_empty();
        let mut with_old = new.clone();
        with_old.title.clone_from(&self.title);
        with_old.text.clone_from(&self.text);
        with_old.is_checked = self.is_checked;
        if let (Some(field), Some(old)) = (&mut with_old.field, &self.field) {
            field.text.clone_from(&old.text);
        }
        is_same_kind && with_old == *self
    }

    /// The button for Enter
    pub fn default(&self) -> Option<&Button> {
        let all = &self.buttons;
        let said = all.iter().find(|button| button.is_default);
        said.or_else(|| all.iter().find(|button| button.is_cancel))
    }

    /// Whether this button needs something in the field
    pub fn needs_text(&self, button: &Button) -> bool {
        let is_required = self.field.as_ref().is_some_and(|field| field.is_required);
        is_required && button.is_default && !button.is_cancel
    }

    pub fn answer(&self, number: i32, text: Option<String>, is_checked: bool) -> Answer {
        let mut all = self.buttons.iter();
        match all.find(|button| button.number == number) {
            Some(button) => Answer::Press {
                item: button.item,
                text,
                is_checked: is_checked && self.check.is_some(),
            },
            None => Answer::Close,
        }
    }
}

type TaskDialog =
    unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> HRESULT;

/// It is only in version 6 of its library, which the manifest asks for. Programs without that, such as tests, couldn't even start
/// if they said that they need it.
fn task_dialog() -> Option<TaskDialog> {
    // SAFETY: the names stay, and this is how the function looks. The library stays loaded.
    unsafe {
        let library = LoadLibraryW(w!("comctl32.dll")).ok()?;
        let found = GetProcAddress(library, s!("TaskDialogIndirect"))?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            TaskDialog,
        >(found))
    }
}

pub(super) fn is_there() -> bool {
    task_dialog().is_some()
}

/// What `called` needs to know
struct Given<'a> {
    alert: &'a Alert,
    link: &'a Arc<Link>,
}

/// Show one without a field, and wait for the answer.
pub(super) fn show(alert: &Alert, owner: Option<HWND>, name: &str, link: &Arc<Link>) -> Answer {
    let Some(task_dialog) = task_dialog() else {
        return Answer::Close;
    };
    let some = |text: &str| (!text.is_empty()).then(|| wide(text));
    let (name, title, text) = (wide(name), some(&alert.title), some(&alert.text));
    let check = alert.check.as_deref().map(|check| wide(&label(check)));
    // What isn't there has no address.
    let at = |text: &Option<Vec<u16>>| text.as_ref().map_or(PCWSTR::null(), |t| PCWSTR(t.as_ptr()));
    let labels: Vec<Vec<u16>> = alert
        .buttons
        .iter()
        .map(|button| wide(&label(&button.label)))
        .collect();
    let buttons: Vec<TASKDIALOG_BUTTON> = alert
        .buttons
        .iter()
        .zip(&labels)
        .map(|(button, label)| TASKDIALOG_BUTTON {
            nButtonID: button.number,
            pszButtonText: PCWSTR(label.as_ptr()),
        })
        .collect();
    // It can always be closed, also by us. Links aren't switched on, so all texts are plain.
    let mut flags = TDF_ALLOW_DIALOG_CANCELLATION;
    if owner.is_some() {
        flags |= TDF_POSITION_RELATIVE_TO_WINDOW;
    }
    if alert.is_checked && check.is_some() {
        flags |= TDF_VERIFICATION_FLAG_CHECKED;
    }
    let given = Given { alert, link };
    let to_given: *const Given = &given;
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner.unwrap_or_default(),
        dwFlags: flags,
        pszWindowTitle: PCWSTR(name.as_ptr()),
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: alert.sign.map_or(PCWSTR::null(), Sign::name),
        },
        pszMainInstruction: at(&title),
        pszContent: at(&text),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: alert.default().map_or(0, |button| button.number),
        pszVerificationText: at(&check),
        pfCallback: Some(called),
        lpCallbackData: to_given as isize,
        ..Default::default()
    };
    let (mut number, mut is_checked) = (0, BOOL(0));
    // SAFETY: the structure has the size that it says, and lives as long as the call, with all that it points to.
    let done = unsafe { task_dialog(&config, &mut number, std::ptr::null_mut(), &mut is_checked) };
    if done.is_err() {
        eprintln!("Windows can’t show an alert: {}", done.message());
        return Answer::Close;
    }
    alert.answer(number, None, is_checked.as_bool())
}

unsafe extern "system" fn called(
    window: HWND,
    what: TASKDIALOG_NOTIFICATIONS,
    _: WPARAM,
    _: LPARAM,
    given: isize,
) -> HRESULT {
    if what == TDN_CREATED {
        // SAFETY: that is what `show` gives, which waits for the dialog.
        let given = unsafe { &*(given as *const Given) };
        let page = Page {
            window,
            alert: RefCell::new(given.alert.clone()),
        };
        attach(given.link, window, Rc::new(page));
    }
    S_OK
}

struct Page {
    window: HWND,
    /// What it shows now
    alert: RefCell<Alert>,
}

impl Page {
    fn say(&self, message: TASKDIALOG_MESSAGES, w: usize, l: isize) {
        // SAFETY: this is the thread of the window, and if there is a text, that lives as long as the call.
        unsafe {
            SendMessageW(
                self.window,
                message.0 as u32,
                Some(WPARAM(w)),
                Some(LPARAM(l)),
            )
        };
    }
}

impl Shown for Page {
    fn change(&self, to: Asked) {
        let Asked::Alert(new) = to else {
            return;
        };
        let old = self.alert.replace(new.clone());
        let texts = [
            (TDE_MAIN_INSTRUCTION, &old.title, &new.title),
            (TDE_CONTENT, &old.text, &new.text),
        ];
        for (element, _, text) in texts.into_iter().filter(|(_, old, new)| old != new) {
            let text = wide(text);
            let at = text.as_ptr() as isize;
            self.say(TDM_SET_ELEMENT_TEXT, element.0 as usize, at);
        }
        if old.is_checked != new.is_checked && new.check.is_some() {
            self.say(TDM_CLICK_VERIFICATION, usize::from(new.is_checked), 0);
        }
    }

    fn close(&self) {
        self.say(TDM_CLICK_BUTTON, IDCANCEL.0 as usize, 0);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn map(props: &[(&str, &str)]) -> BTreeMap<String, String> {
        let props = props.iter();
        props
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn alert(props: &[(&str, &str)], buttons: &[&[&str]]) -> Alert {
        let items = buttons.iter().zip(1..).map(|(flags, id)| MenuItem {
            id,
            props: map(&flags.iter().map(|flag| (*flag, "")).collect::<Vec<_>>()),
            items: Vec::new(),
        });
        Alert::of(Props(&map(props)), &items.collect::<Vec<_>>())
    }

    #[test]
    fn order() {
        let save = alert(&[], &[&["danger"], &["cancel"], &["default"]]);
        let order: Vec<_> = save.buttons.iter().map(|b| (b.item, b.number)).collect();
        assert_eq!(order, [(3, 100), (1, 101), (2, 2)]);
        assert_eq!(save.default().map(|b| b.item), Some(3));
        // If Cancel is for Enter, it is still the last one.
        let delete = alert(&[], &[&["cancel", "default"], &["danger"]]);
        let order: Vec<_> = delete.buttons.iter().map(|b| b.item).collect();
        assert_eq!(order, [2, 1]);
        assert_eq!(delete.default().map(|b| b.number), Some(IDCANCEL.0));
        assert_eq!(delete.sign, Some(Sign::Warning));
    }

    #[test]
    fn answers() {
        let both = alert(
            &[("check", "Always"), ("icon", "sf:trash")],
            &[&["default"], &["cancel"]],
        );
        let press = |item, is_checked| Answer::Press {
            item,
            text: None,
            is_checked,
        };
        assert_eq!(both.sign, None);
        assert_eq!(both.answer(100, None, true), press(1, true));
        assert_eq!(both.answer(IDCANCEL.0, None, false), press(2, false));
        // There is no Cancel, and no checkbox.
        let one = alert(&[], &[&["default"]]);
        assert_eq!(one.answer(IDCANCEL.0, None, false), Answer::Close);
        assert_eq!(one.answer(100, None, true), press(1, false));
    }

    #[test]
    fn what_can_change_in_place() {
        let buttons: &[&[&str]] = &[&["default"], &["cancel"]];
        let old = alert(&[("title", "A"), ("field", "a")], buttons);
        let can = |props: &[(&str, &str)], buttons| old.can_become(&alert(props, buttons));
        assert!(can(&[("title", "B"), ("field", "b")], buttons));
        assert!(!can(
            &[("title", "A"), ("field", "a"), ("text", "B")],
            buttons
        ));
        assert!(!can(&[("title", "A")], buttons));
        assert!(!can(&[("title", "A"), ("field", "a")], &[&["default"]]));
    }

    #[test]
    fn what_needs_text() {
        let alert = alert(
            &[("field", ""), ("required", "")],
            &[&["default"], &["cancel"]],
        );
        let needs: Vec<_> = alert.buttons.iter().map(|b| alert.needs_text(b)).collect();
        assert_eq!(needs, [true, false]);
    }
}
