//! Questions and dialogs for files, colors and fonts, which are those of Windows.
//!
//! Its functions for them only come back with an answer. So each dialog has a thread of its own, and the loop of the host goes
//! on as always. Windows itself keeps the owner from being used, and lets go of it right before the dialog closes, so that it
//! gets the focus back. The host leaves such an owner alone until the thread is done (`ENDED`).

pub mod alert;
mod field;
mod files;
mod pickers;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use byo_compositor::engine::{Dialog, Input, NodeId};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use self::alert::Alert;
use self::files::Files;
use crate::host::Host;
use crate::widgets::Props;

/// The thread of a dialog is done. Its number comes along.
pub const ENDED: u32 = WM_APP + 2;

/// Those that the platform can show
pub fn types() -> Vec<String> {
    let alert = alert::is_there().then_some("alert");
    alert
        .into_iter()
        .chain(["file-dialog", "color-dialog", "no-alpha", "font-dialog"])
        .map(str::to_owned)
        .collect()
}

/// What a dialog has to show. It goes to the thread of that.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    Alert(Alert),
    Files(Files),
    Color(pickers::Color),
    Font(pickers::Font),
}

impl Asked {
    pub fn of(dialog: &Dialog) -> Self {
        let props = Props(&dialog.props);
        match dialog.kind.as_str() {
            "files" => Self::Files(Files::of(props)),
            "color" => Self::Color(pickers::Color::of(props)),
            "font" => Self::Font(pickers::Font::of(props)),
            _ => Self::Alert(Alert::of(props, &dialog.items)),
        }
    }

    pub fn is_modal(&self) -> bool {
        !matches!(self, Self::Files(files) if files.is_modeless)
    }

    /// Whether a dialog that is open can show this instead
    pub fn can_become(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Alert(now), Self::Alert(new)) => now.can_become(new),
            _ => false,
        }
    }
}

/// What someone has done with it
#[derive(Debug, Default, PartialEq)]
pub enum Answer {
    Press {
        item: NodeId,
        text: Option<String>,
        is_checked: bool,
    },
    Chosen {
        paths: Vec<String>,
        filter: Option<String>,
    },
    /// A color or a font, as props
    Picked(Vec<(&'static str, String)>),
    #[default]
    Close,
}

impl Answer {
    /// What the engine gets
    pub fn event(self, dialog: NodeId) -> (NodeId, &'static str, Vec<(String, String)>) {
        let mut props = Vec::new();
        let mut put = |name: &str, value: String| props.push((name.to_owned(), value));
        let (node, event) = match self {
            Self::Press {
                item,
                text,
                is_checked,
            } => {
                if let Some(text) = text {
                    put("text", text);
                }
                if is_checked {
                    put("checked", "true".to_owned());
                }
                (item, "press")
            }
            Self::Chosen { paths, filter } => {
                put("paths", paths.join("\n"));
                if let Some(filter) = filter {
                    put("filter", filter);
                }
                (dialog, "select")
            }
            Self::Picked(all) => {
                all.into_iter().for_each(|(name, value)| put(name, value));
                (dialog, "select")
            }
            Self::Close => (dialog, "close"),
        };
        (node, event, props)
    }
}

/// What the host and the thread of a dialog both have
#[derive(Default)]
pub struct Link(Mutex<Between>);

#[derive(Default)]
struct Between {
    /// The window of the dialog as a number, and the message for news, once it is there
    window: Option<(isize, u32)>,
    news: Option<Asked>,
    has_to_close: bool,
    answer: Option<Answer>,
}

impl Between {
    /// Have the dialog look what is new. If it isn't there yet, it does so by itself.
    fn tell(&self) {
        if let Some((window, message)) = self.window {
            let window = Some(HWND(window as _));
            // SAFETY: only a call
            let _ = unsafe { PostMessageW(window, message, WPARAM(0), LPARAM(0)) };
        }
    }
}

impl Link {
    fn lock(&self) -> MutexGuard<'_, Between> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn change(&self, to: Asked) {
        let mut between = self.lock();
        between.news = Some(to);
        between.tell();
    }

    pub fn close(&self) {
        let mut between = self.lock();
        between.has_to_close = true;
        between.tell();
    }

    /// What someone has done, once the thread is done
    pub fn answer(&self) -> Answer {
        self.lock().answer.take().unwrap_or_default()
    }
}

// What is in the thread of a dialog

/// A dialog that is open
trait Shown {
    /// It is almost the same as before, see `can_become`.
    fn change(&self, to: Asked);

    fn close(&self);

    /// It has called `look_again`.
    fn looks_again(&self) {}
}

/// Hears what comes to the window of the dialog first
struct Ear {
    link: Arc<Link>,
    dialog: Rc<dyn Shown>,
    window: HWND,
    message: u32,
    /// What Windows had there before
    before: isize,
}

thread_local! {
    static EAR: RefCell<Option<Ear>> = const { RefCell::new(None) };
}

/// The window of the dialog is there, so it can have news.
fn attach(link: &Arc<Link>, window: HWND, dialog: Rc<dyn Shown>) {
    // SAFETY: the name stays, the window belongs to this thread, and the function is there for as long as the program.
    unsafe {
        // Not a number of our own, as Windows may use that in its dialogs.
        let message = RegisterWindowMessageW(w!("byo-dialog-news"));
        let ear = Ear {
            link: link.clone(),
            dialog,
            window,
            message,
            before: GetWindowLongPtrW(window, GWLP_WNDPROC),
        };
        EAR.set(Some(ear));
        SetWindowLongPtrW(window, GWLP_WNDPROC, hear as *const () as isize);
        let mut between = link.lock();
        between.window = Some((window.0 as isize, message));
        if between.has_to_close || between.news.is_some() {
            between.tell();
        }
    }
}

/// Have `looks_again` called once Windows is done with what it does now. Says whether that is possible.
fn look_again() -> bool {
    let to = EAR.with_borrow(|ear| ear.as_ref().map(|ear| (ear.window, ear.message)));
    // SAFETY: only a call
    to.is_some_and(|(window, message)| unsafe {
        PostMessageW(Some(window), message, WPARAM(0), LPARAM(0)).is_ok()
    })
}

unsafe extern "system" fn hear(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let known = EAR.with_borrow(|ear| {
        let ear = ear.as_ref()?;
        Some((ear.message, ear.before))
    });
    let Some((news, before)) = known else {
        // SAFETY: these are the values that came.
        return unsafe { DefWindowProcW(window, message, w, l) };
    };
    if message == news {
        hear_news();
        return LRESULT(0);
    }
    // SAFETY: that is what the window had there, and these are the values that came.
    unsafe {
        let before = std::mem::transmute::<isize, WNDPROC>(before);
        CallWindowProcW(before, window, message, w, l)
    }
}

fn hear_news() {
    let known = EAR.with_borrow(|ear| {
        let ear = ear.as_ref()?;
        Some((ear.link.clone(), ear.dialog.clone()))
    });
    let Some((link, dialog)) = known else {
        return;
    };
    let (news, has_to_close) = {
        let mut between = link.lock();
        (between.news.take(), between.has_to_close)
    };
    if has_to_close {
        return dialog.close();
    }
    if let Some(news) = news {
        dialog.change(news);
    }
    dialog.looks_again();
}

/// Tells the host that the thread is done, however that ends.
struct End(Option<Box<dyn FnOnce() + Send>>);

impl Drop for End {
    fn drop(&mut self) {
        if let Some(done) = self.0.take() {
            done();
        }
    }
}

/// Show a dialog, and wait for the answer.
fn show(asked: &Asked, owner: Option<HWND>, name: &str, link: &Arc<Link>) -> Answer {
    // SAFETY: this thread is only for the dialog, and all of its objects are gone when that ends.
    unsafe {
        let is_ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let answer = match asked {
            Asked::Alert(alert) if alert.field.is_some() => field::show(alert, owner, name, link),
            Asked::Alert(alert) => alert::show(alert, owner, name, link),
            Asked::Files(files) => files::show(files, owner, link),
            Asked::Color(color) => pickers::show_color(color, owner, link),
            Asked::Font(font) => pickers::show_font(font, owner, link),
        };
        drop(EAR.take());
        if is_ready {
            CoUninitialize();
        }
        answer
    }
}

/// Have a thread of its own show it. `name` is for the title bar. That thread calls `done` at its end.
pub fn start(
    asked: Asked,
    owner: Option<HWND>,
    name: String,
    link: Arc<Link>,
    done: impl FnOnce() + Send + 'static,
) {
    let end = End(Some(Box::new(done)));
    // A handle isn't `Send`, but windows can belong to those of other threads.
    let owner = owner.map(|owner| owner.0 as isize);
    let thread = std::thread::Builder::new().name("dialog".to_owned());
    let started = thread.spawn(move || {
        let owner = owner.map(|owner| HWND(owner as _));
        let answer = show(&asked, owner, &name, &link);
        link.lock().answer = Some(answer);
        drop(end);
    });
    if let Err(e) = started {
        eprintln!("can’t open a dialog: {e}");
    }
}

// What is in the host

#[derive(Default)]
pub struct Dialogs {
    open: RefCell<Vec<Open>>,
    /// Those that can only open once another one has closed
    waiting: RefCell<Vec<Dialog>>,
    last: Cell<usize>,
}

/// A dialog whose thread isn't done yet
struct Open {
    number: usize,
    id: NodeId,
    asked: Asked,
    owner: Option<HWND>,
    link: Arc<Link>,
    /// The engine has closed it, and wants to hear nothing.
    is_over: bool,
    /// The engine has closed its owner, which goes with it.
    takes_owner: bool,
}

impl Open {
    fn close(&mut self) {
        if !std::mem::replace(&mut self.is_over, true) {
            self.link.close();
        }
    }
}

impl Dialogs {
    /// The windows that Windows lets nobody use until their dialogs are closed
    pub fn owners(&self) -> Vec<HWND> {
        let open = self.open.borrow();
        let modal = open.iter().filter(|one| one.asked.is_modal());
        modal.filter_map(|one| one.owner).collect()
    }

    /// The engine has closed a window. Says whether that has to stay until its dialogs are closed, as Windows would take them away
    /// in the middle of something.
    pub fn window_closes(&self, id: NodeId, window: HWND) -> bool {
        self.waiting
            .borrow_mut()
            .retain(|dialog| dialog.window != Some(id));
        let mut open = self.open.borrow_mut();
        let mut has_any = false;
        for one in open.iter_mut().filter(|one| one.owner == Some(window)) {
            one.close();
            one.takes_owner = true;
            has_any = true;
        }
        has_any
    }

    fn close(&self, id: NodeId) {
        self.waiting.borrow_mut().retain(|dialog| dialog.id != id);
        let mut open = self.open.borrow_mut();
        open.iter_mut()
            .filter(|one| one.id == id)
            .for_each(Open::close);
    }

    /// If it is open, have it show what is new, or close it, if it can't. Says whether it stays. `window` is the one that it is
    /// about, if that is known.
    fn change(&self, id: NodeId, window: Option<HWND>, asked: &Asked) -> bool {
        let mut open = self.open.borrow_mut();
        let Some(one) = open.iter_mut().find(|one| one.id == id && !one.is_over) else {
            return false;
        };
        let is_same_owner = window.is_none() || window == one.owner;
        if is_same_owner && one.asked == *asked {
            return true;
        }
        if is_same_owner && one.asked.can_become(asked) {
            one.link.change(asked.clone());
            one.asked = asked.clone();
            return true;
        }
        one.close();
        false
    }

    /// Whether it has to wait: for the same one to close, or for another one of the same window
    fn has_to_wait(&self, id: NodeId, owner: Option<HWND>, asked: &Asked) -> bool {
        let open = self.open.borrow();
        open.iter().any(|one| {
            let is_in_front = owner.is_some() && one.owner == owner && one.asked.is_modal();
            one.id == id || is_in_front && asked.is_modal()
        })
    }
}

impl Host {
    /// Take in what the engine says about them, when the windows are there.
    pub fn take_dialogs(&self, new: Vec<Dialog>, gone: Vec<NodeId>) {
        if new.is_empty() && gone.is_empty() {
            return;
        }
        for id in gone {
            self.dialogs.close(id);
        }
        for dialog in new {
            let window = dialog.window.and_then(|id| self.handle(id));
            let asked = Asked::of(&dialog);
            let stays = self.dialogs.change(dialog.id, window, &asked);
            let mut waiting = self.dialogs.waiting.borrow_mut();
            waiting.retain(|other| other.id != dialog.id);
            if !stays {
                waiting.push(dialog);
            }
        }
        self.open_dialogs();
    }

    /// Open those that don't have to wait any more.
    fn open_dialogs(&self) {
        let all = std::mem::take(&mut *self.dialogs.waiting.borrow_mut());
        for dialog in all {
            let asked = Asked::of(&dialog);
            let owner = self.owner_of(&dialog);
            if self.dialogs.has_to_wait(dialog.id, owner, &asked) {
                self.dialogs.waiting.borrow_mut().push(dialog);
                continue;
            }
            let name = self.name_for(&dialog, owner);
            let number = self.dialogs.last.get() + 1;
            self.dialogs.last.set(number);
            let link = Arc::new(Link::default());
            let open = Open {
                number,
                id: dialog.id,
                asked: asked.clone(),
                owner,
                link: link.clone(),
                is_over: false,
                takes_owner: false,
            };
            self.dialogs.open.borrow_mut().push(open);
            let hub = self.hub.0 as isize;
            start(asked, owner, name, link, move || {
                let hub = Some(HWND(hub as _));
                // SAFETY: only a call
                let _ = unsafe { PostMessageW(hub, ENDED, WPARAM(number), LPARAM(0)) };
            });
        }
    }

    /// The window that it is about, or the active one if it is about one that isn't known
    fn owner_of(&self, dialog: &Dialog) -> Option<HWND> {
        let known = dialog.window.and_then(|id| self.handle(id));
        known.or_else(|| {
            dialog.props.get("parent")?;
            // SAFETY: only a call
            let active = unsafe { GetActiveWindow() };
            self.window_at(active).map(|_| active)
        })
    }

    /// What is in the title bar of an alert: the title of its window, as that is what belongs there in Windows
    fn name_for(&self, dialog: &Dialog, owner: Option<HWND>) -> String {
        let of_window = {
            let state = self.state.borrow();
            let mut all = state.windows.values();
            all.find(|window| Some(window.handle) == owner)
                .map(|window| window.state.title.clone())
        };
        of_window
            .filter(|title| !title.is_empty())
            .or_else(|| dialog.props.get("title").cloned())
            .unwrap_or_default()
    }

    /// The thread of a dialog is done, and its window is gone.
    pub fn dialog_ended(&self, number: usize) {
        let (ended, is_last) = {
            let mut open = self.dialogs.open.borrow_mut();
            let Some(at) = open.iter().position(|one| one.number == number) else {
                return;
            };
            let ended = open.remove(at);
            let is_last = !open.iter().any(|one| one.owner == ended.owner);
            (ended, is_last)
        };
        if let Some(owner) = ended.owner {
            if ended.takes_owner {
                if is_last {
                    // SAFETY: only a call
                    let _ = unsafe { DestroyWindow(owner) };
                }
            } else if let Some(id) = self.window_at(owner) {
                self.pointer_back(id, owner);
            }
        }
        // It may also have to wait for a window of ours, which Windows knows nothing about.
        self.enable();
        if !ended.is_over {
            let (node, event, props) = ended.link.answer().event(ended.id);
            self.input(Input::Widget {
                node,
                event: event.to_owned(),
                props,
            });
        }
        self.open_dialogs();
    }
}

/// A label for what underlines the letter after a `&`
fn label(text: &str) -> String {
    text.replace(['\t', '\r', '\n'], " ").replace('&', "&&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events() {
        let press = |text: Option<&str>, is_checked| Answer::Press {
            item: 7,
            text: text.map(str::to_owned),
            is_checked,
        };
        assert_eq!(press(None, false).event(1), (7, "press", vec![]));
        let props = |all: &[(&str, &str)]| -> Vec<(String, String)> {
            let all = all.iter();
            all.map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect()
        };
        let all = props(&[("text", ""), ("checked", "true")]);
        assert_eq!(press(Some(""), true).event(1), (7, "press", all));
        let chosen = Answer::Chosen {
            paths: vec![r"C:\a.md".to_owned(), r"C:\b.md".to_owned()],
            filter: Some("Notes".to_owned()),
        };
        let all = props(&[("paths", "C:\\a.md\nC:\\b.md"), ("filter", "Notes")]);
        assert_eq!(chosen.event(1), (1, "select", all));
        assert_eq!(Answer::Close.event(1), (1, "close", vec![]));
    }

    #[test]
    fn a_letter_is_never_underlined() {
        assert_eq!(label("Save & Quit\n"), "Save && Quit ");
    }
}
