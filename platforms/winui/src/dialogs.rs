//! Dialogs: questions and colors are a `ContentDialog` in their window, files and fonts those of Windows, which have a thread of their own in
//! `byo_host_win32::dialogs`.
//!
//! A `ContentDialog` needs a window that it fits into. Those of Windows take its place if there is none.

mod color;
mod panel;
mod question;
mod texts;

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use byo_compositor::engine::{Dialog, Input, NodeId};
use byo_host_win32::dialogs::{Answer, Asked, Link, start};
use windows::Win32::Foundation::HWND;

use self::color::ColorPanel;
use self::question::Question;
use crate::host::{Happened, Host, host};
use crate::widgets::Env;
use crate::window::Window;
use crate::xaml::OrSay;

/// Those that the platform shows
pub const TYPES: [&str; 4] = ["alert", "file-dialog", "color-dialog", "font-dialog"];

/// How large a window has to be for a question, and for choosing a color, in logical pixels
const SPACE: [[f32; 2]; 2] = [[368.0, 260.0], [368.0, 420.0]];

enum Shown {
    /// One of Windows
    Thread(Arc<Link>),
    Question(Box<Question>),
    Color(ColorPanel),
}

/// A dialog that is there, or still closes
struct Open {
    number: usize,
    id: NodeId,
    window: Option<NodeId>,
    asked: Asked,
    shown: Shown,
    /// The engine has closed it, and wants to hear nothing.
    is_over: bool,
}

#[derive(Default)]
pub struct Dialogs {
    open: RefCell<Vec<Open>>,
    /// Those that can only open later
    waiting: RefCell<Vec<Dialog>>,
    /// Windows that the engine has closed, but that a dialog of Windows still needs
    kept: RefCell<Vec<Window>>,
    last: Cell<usize>,
}

impl Open {
    fn close(&mut self) {
        if std::mem::replace(&mut self.is_over, true) {
            return;
        }
        match &self.shown {
            Shown::Thread(link) => link.close(),
            Shown::Question(question) => question.panel.hide(),
            Shown::Color(color) => color.panel.hide(),
        }
    }

    fn is_thread(&self) -> bool {
        matches!(self.shown, Shown::Thread(_))
    }

    /// Show something else, if it can.
    fn change(&mut self, dialog: &Dialog, asked: &Asked) -> bool {
        let is_changed = match (&self.shown, asked) {
            (Shown::Thread(_), _) if self.asked == *asked => true,
            (Shown::Thread(link), _) if self.asked.can_become(asked) => {
                link.change(asked.clone());
                true
            }
            (Shown::Question(question), Asked::Alert(alert)) if question.fits(dialog) => {
                question
                    .set(alert.clone(), dialog)
                    .or_say("change a question");
                true
            }
            (Shown::Color(color), Asked::Color(_)) => {
                color
                    .set(&dialog.props)
                    .or_say("change a dialog for colors");
                true
            }
            _ => false,
        };
        if is_changed {
            self.asked = asked.clone();
        }
        is_changed
    }

    fn answer(&self) -> Answer {
        let read = match &self.shown {
            Shown::Thread(link) => Ok(link.answer()),
            Shown::Question(question) => question.answer(),
            Shown::Color(color) => color.answer(),
        };
        read.or_say("read what was answered").unwrap_or_default()
    }
}

impl Dialogs {
    /// Whether something is in front of all that is in a window
    pub fn covers(&self, window: NodeId) -> bool {
        // Nobody asks in the middle of opening one, or doesn't have to know then.
        self.open.try_borrow().is_ok_and(|open| {
            open.iter()
                .any(|one| one.window == Some(window) && !one.is_thread())
        })
    }

    /// The windows that Windows lets nobody use until their dialogs are closed
    pub fn owners(&self) -> Vec<NodeId> {
        let open = self.open.borrow();
        open.iter()
            .filter(|one| one.is_thread() && one.asked.is_modal())
            .filter_map(|one| one.window)
            .collect()
    }

    fn close(&self, id: NodeId) {
        self.waiting.borrow_mut().retain(|dialog| dialog.id != id);
        let mut open = self.open.borrow_mut();
        open.iter_mut()
            .filter(|one| one.id == id)
            .for_each(Open::close);
    }

    /// The engine has closed a window. It comes back if it can go now. Otherwise, it stays hidden until its dialogs are closed, as Windows
    /// would take them away in the middle of something.
    pub fn window_closes(&self, id: NodeId, window: Window) -> Option<Window> {
        self.waiting
            .borrow_mut()
            .retain(|dialog| dialog.window != Some(id));
        let mut open = self.open.borrow_mut();
        let mut has_any = false;
        open.retain_mut(|one| {
            if one.window != Some(id) {
                return true;
            }
            one.close();
            has_any |= one.is_thread();
            // Nothing says any more when the others have closed.
            one.is_thread()
        });
        if !has_any {
            return Some(window);
        }
        window.hide();
        self.kept.borrow_mut().push(window);
        None
    }

    /// Whether it has to wait: for the same one to close, or for another one of the same window
    fn has_to_wait(&self, id: NodeId, window: Option<NodeId>, asked: &Asked) -> bool {
        let open = self.open.borrow();
        open.iter().any(|one| {
            let is_in_front = window.is_some() && one.window == window && one.asked.is_modal();
            one.id == id || is_in_front && asked.is_modal()
        })
    }
}

impl Host {
    /// Take in what the engine says about them.
    pub fn take_dialogs(&self, new: Vec<Dialog>, gone: Vec<NodeId>) {
        for id in gone {
            self.dialogs.close(id);
        }
        for dialog in new {
            let asked = Asked::of(&dialog);
            let stays = {
                let mut open = self.dialogs.open.borrow_mut();
                let known = open
                    .iter_mut()
                    .find(|one| one.id == dialog.id && !one.is_over);
                known.is_some_and(|one| {
                    let is_same_window = dialog.window.is_none() || dialog.window == one.window;
                    let stays = is_same_window && one.change(&dialog, &asked);
                    if !stays {
                        one.close();
                    }
                    stays
                })
            };
            let mut waiting = self.dialogs.waiting.borrow_mut();
            waiting.retain(|other| other.id != dialog.id);
            if !stays {
                waiting.push(dialog);
            }
        }
    }

    /// Open those that don't have to wait any more.
    pub fn open_dialogs(&self) {
        let all = std::mem::take(&mut *self.dialogs.waiting.borrow_mut());
        for dialog in all {
            if !self.open_dialog(&dialog) {
                self.dialogs.waiting.borrow_mut().push(dialog);
            }
        }
    }

    /// Returns whether it is open now.
    fn open_dialog(&self, dialog: &Dialog) -> bool {
        let asked = Asked::of(dialog);
        let windows = self.windows.borrow();
        // If it is about a window that isn't known, that is the one that someone uses.
        let is_about_one = || dialog.props.contains_key("parent");
        let id = dialog
            .window
            .filter(|id| windows.contains_key(id))
            .or_else(|| self.active.get().filter(|_| is_about_one()));
        if self.dialogs.has_to_wait(dialog.id, id, &asked) {
            return false;
        }
        let window = id.and_then(|id| windows.get(&id));
        // The steps that come once it is shown, and once XAML is ready for it, look again.
        if window.is_some_and(|w| !w.is_shown || w.xaml_root().is_err()) {
            return false;
        }
        let number = self.dialogs.last.get() + 1;
        self.dialogs.last.set(number);
        let shown = window
            .zip(id)
            .and_then(|(window, id)| self.show_inside(dialog, &asked, window, id, number));
        let shown = shown.unwrap_or_else(|| {
            let name = name_for(dialog, window);
            let owner = window.map(|window| window.handle);
            Shown::Thread(self.show_outside(asked.clone(), owner, name, number))
        });
        self.dialogs.open.borrow_mut().push(Open {
            number,
            id: dialog.id,
            window: id,
            asked,
            shown,
            is_over: false,
        });
        true
    }

    /// Show a dialog of WinUI, if there is one, and the window has space for it.
    fn show_inside(
        &self,
        dialog: &Dialog,
        asked: &Asked,
        window: &Window,
        id: NodeId,
        number: usize,
    ) -> Option<Shown> {
        let size = window.logical();
        let has_space = |[width, height]: [f32; 2]| size[0] >= width && size[1] >= height;
        let is_dark = window.look.is_some_and(|(is_dark, _)| is_dark);
        let shown = match asked {
            Asked::Alert(alert) if has_space(SPACE[0]) => {
                let env = Env {
                    is_dark,
                    ..self.env.borrow().clone()
                };
                let question = Question::new(window, env, number, alert.clone(), dialog);
                let question = question.and_then(|q| q.panel.show().map(|()| q));
                Shown::Question(Box::new(question.or_say("ask a question in a window")?))
            }
            // That of Windows has no alpha, so this one comes for that in any case.
            Asked::Color(_) if has_space(SPACE[1]) || dialog.props.contains_key("alpha") => {
                let color = ColorPanel::new(window, is_dark, number, &dialog.props);
                let color = color.and_then(|c| c.panel.show().map(|()| c));
                Shown::Color(color.or_say("show colors in a window")?)
            }
            _ => return None,
        };
        self.leave_pointers(id);
        self.input(Input::Leave { window: id });
        Some(shown)
    }

    fn show_outside(
        &self,
        asked: Asked,
        owner: Option<HWND>,
        name: String,
        number: usize,
    ) -> Arc<Link> {
        let link = Arc::new(Link::default());
        let waker = self.waker.clone();
        start(asked, owner, name, link.clone(), move || {
            waker.call(move || {
                if let Some(host) = host() {
                    host.happened(Happened::DialogDone(number));
                }
            });
        });
        link
    }

    /// Someone has answered, or it was closed.
    pub fn dialog_done(&self, number: usize) {
        let (done, is_last) = {
            let mut open = self.dialogs.open.borrow_mut();
            let Some(at) = open.iter().position(|one| one.number == number) else {
                return;
            };
            let done = open.remove(at);
            let is_last = !open.iter().any(|one| one.window == done.window);
            (done, is_last)
        };
        if let Some(id) = done.window {
            self.look_for_pointer(id);
            if is_last {
                let kept = {
                    let mut kept = self.dialogs.kept.borrow_mut();
                    let at = kept.iter().position(|window| window.state.id == id);
                    at.map(|at| kept.remove(at))
                };
                if let Some(window) = kept {
                    window.close();
                }
            }
        }
        // It may also have to wait for a window of ours, which Windows knows nothing about.
        self.enable();
        if !done.is_over {
            let (node, event, props) = done.answer().event(done.id);
            crate::widgets::tell(node, event, props);
        }
    }
}

/// What is in the title bar of a question of Windows: the title of its window, as that is what belongs there
fn name_for(dialog: &Dialog, window: Option<&Window>) -> String {
    let of_window = window.map(|window| window.state.title.clone());
    of_window
        .filter(|title| !title.is_empty())
        .or_else(|| dialog.props.get("title").cloned())
        .unwrap_or_default()
}
