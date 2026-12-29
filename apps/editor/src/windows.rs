//! Windows, and the tabs in them. Each text is a tab, and all that is about it goes with it if it gets
//! to another window. So nothing is lost of what one could undo.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};

use crate::doc::Document;
use crate::{Ask, Editor, Tab, Then, draw, remove_draft};

pub const SIZE: (f64, f64) = (720.0, 560.0);

pub struct Window {
    /// In the order in which one sees them
    pub tabs: Vec<u64>,
    /// One of them
    pub active: u64,
    size: (f64, f64),
    pub is_full: bool,
    /// All tabs are shown at once, and a field to search them has the focus.
    has_overview: bool,
    pub shown: Shown,
}

/// What was sent
#[derive(Default)]
pub struct Shown {
    pub title: Vec<Prop>,
    pub doing: byo_kit::activity::Activity,
    pub menus: Parts,
}

/// What is closed once everyone has said what to do with what isn't saved
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Closing {
    Nothing,
    Window(u64),
    Everything,
}

impl Window {
    /// All that the control for the tabs has to know
    pub fn props(&self, w: u64) -> [Prop; 8] {
        let order: Vec<String> = self.tabs.iter().map(|n| format!("tab{w}-{n}")).collect();
        [
            val("class", "w-full flex-1 min-h-0"),
            val("active", format!("tab{w}-{}", self.active)),
            val("order", order.join(" ")),
            val("window", format!("w{w}")),
            val("variant", "bubble"),
            flag("new"),
            flag("overview"),
            flag("detachable"),
        ]
    }

    /// Without a tab, the one after it is the active one, or the last one.
    fn take(&mut self, n: u64) {
        let Some(at) = self.tabs.iter().position(|t| *t == n) else {
            return;
        };
        self.tabs.remove(at);
        if self.active == n
            && let Some(next) = self.tabs.get(at).or(self.tabs.last())
        {
            self.active = *next;
        }
    }
}

/// The number of the text in the ID of a tab. That of the window is before it, as it is another object in
/// another window.
fn text_of(tab: &str) -> Option<u64> {
    tab.rsplit_once('-')?.1.parse().ok()
}

impl Editor {
    // -- tabs in windows --------------------------------------------------------------------------

    fn add_window(&mut self, size: (f64, f64), at: Option<(f64, f64)>) -> u64 {
        let w = self.number();
        let window = Window {
            tabs: Vec::new(),
            active: 0,
            size,
            is_full: false,
            has_overview: false,
            shown: Shown::default(),
        };
        self.page(|page| draw::frame(w, &window, size, at, page));
        self.windows.insert(w, window);
        w
    }

    /// A tab for a document, in a window that is there, or else in a new one
    pub fn show(&mut self, document: Document, window: Option<u64>, seat: &str) -> u64 {
        let n = self.number();
        let draft = format!("{}-{n}.draft", std::process::id());
        let mut tab = Tab::new(document, self.drafts.join(draft));
        seat.clone_into(&mut tab.seat);
        self.tabs.insert(n, tab);
        let there = window.and_then(|w| Some((w, self.windows.get(&w)?)));
        // Next to the one from which it was made
        let place = there.map(|(w, window)| {
            let at = window.tabs.iter().position(|t| *t == window.active);
            (w, at.map_or(0, |at| at + 1), window.has_overview)
        });
        match place {
            Some((w, index, has_overview)) => {
                self.insert(n, w, index, true);
                self.focus(n);
                // One can't write there. The text gets the focus once that is closed.
                if has_overview {
                    let closed = [val("open", "false")];
                    self.page(|page| page.message("overview", &format!("tabs{w}"), &closed));
                }
            }
            None => {
                let w = self.add_window(SIZE, None);
                self.insert(n, w, 0, true);
            }
        }
        n
    }

    /// Put a tab into a window, and show it.
    fn insert(&mut self, n: u64, to: u64, index: usize, is_new: bool) {
        let (Some(window), Some(tab)) = (self.windows.get_mut(&to), self.tabs.get_mut(&n)) else {
            return;
        };
        window.tabs.insert(index.min(window.tabs.len()), n);
        window.active = n;
        tab.window = to;
        self.front = n;
        let mut page = Page::new(());
        draw::insert(n, tab, is_new, &mut page);
        page.send(&self.out);
        self.page(|page| self.renew(to, page));
        self.draw(n);
    }

    /// Other tabs are there, or another one is shown.
    fn renew(&self, w: u64, page: &mut Page) {
        if let Some(window) = self.windows.get(&w) {
            page.patch("tab-view", &format!("tabs{w}"), &window.props(w));
        }
    }

    /// Whether it is the active one of its window
    pub fn is_shown(&self, n: u64) -> bool {
        let window = self.tabs.get(&n).and_then(|t| self.windows.get(&t.window));
        window.is_some_and(|w| w.active == n)
    }

    pub fn choose(&mut self, n: u64) {
        let Some(w) = self.tabs.get(&n).map(|t| t.window) else {
            return;
        };
        if let Some(window) = self.windows.get_mut(&w) {
            window.active = n;
        }
        self.front = n;
        self.page(|page| self.renew(w, page));
        self.draw(n);
        self.focus(n);
    }

    pub fn focus(&self, n: u64) {
        let Some(tab) = self.tabs.get(&n).filter(|t| t.ask.is_none()) else {
            return;
        };
        let has_overview = self
            .windows
            .get(&tab.window)
            .is_some_and(|w| w.has_overview);
        if self.is_shown(n) && !has_overview {
            let (_, id) = tab.stage(n);
            self.page(|page| page.focus(&id, &tab.seat));
        }
    }

    /// Take a tab out of a window, which still has the object. Returns the one that is shown now, if there
    /// is any.
    fn take_out(&mut self, n: u64, from: u64) -> Option<u64> {
        let window = self.windows.get_mut(&from)?;
        window.take(n);
        let next = Some(window.active).filter(|_| !window.tabs.is_empty())?;
        // The items in the menus are those of the text, and are in one menu at a time.
        self.draw(next);
        Some(next)
    }

    /// What was in a tab is gone, or somewhere else. A window without tabs goes, too.
    fn clear(&mut self, n: u64, from: u64, is_empty: bool) {
        let mut doing = byo_kit::activity::Activity::default();
        if is_empty {
            let gone = self.windows.remove(&from);
            doing = gone.map(|w| w.shown.doing).unwrap_or_default();
            if self.windows.is_empty() {
                self.preferences.close(&self.out);
            }
        }
        self.page(|page| match is_empty {
            true => {
                doing.end(page);
                page.remove("menu", &format!("menu{from}"));
                page.remove("app-window", &format!("w{from}"));
            }
            false => {
                page.remove("tab", &format!("tab{from}-{n}"));
                self.renew(from, page);
            }
        });
    }

    fn move_tab(&mut self, n: u64, to: u64, index: usize) {
        // What is asked hangs below the window where it is.
        let Some(tab) = self.tabs.get(&n).filter(|t| t.ask.is_none()) else {
            return;
        };
        let from = tab.window;
        if from == to || !self.windows.contains_key(&to) {
            return;
        }
        let next = self.take_out(n, from);
        // It has to be somewhere else before the place where it was goes.
        self.insert(n, to, index, false);
        self.clear(n, from, next.is_none());
        self.focus(n);
    }

    fn detach(&mut self, n: u64, at: Option<(f64, f64)>) {
        let Some(tab) = self.tabs.get(&n).filter(|t| t.ask.is_none()) else {
            return;
        };
        // The only one has a window of its own already.
        let window = self.windows.get(&tab.window);
        if let Some(size) = window.filter(|w| w.tabs.len() > 1).map(|w| w.size) {
            let w = self.add_window(size, at);
            self.move_tab(n, w, 0);
        }
    }

    // -- closing ----------------------------------------------------------------------------------

    /// Without asking
    pub fn drop_tab(&mut self, n: u64) {
        let Some(mut tab) = self.tabs.remove(&n) else {
            return;
        };
        remove_draft(&mut tab);
        if tab.ask.is_some() {
            let sheet = format!("ask{n}-{}", tab.asked);
            self.page(|page| page.remove("alert", &sheet));
        }
        if tab.has_fonts {
            self.page(|page| page.remove("font-dialog", &format!("fonts{n}")));
        }
        let next = self.take_out(n, tab.window);
        self.clear(n, tab.window, next.is_none());
        if self.front == n {
            let last = self.windows.values().next_back().map(|w| w.active);
            self.front = next.or(last).unwrap_or(0);
        }
        if let Some(next) = next {
            self.focus(next);
        }
    }

    /// Ask first if something isn't saved.
    pub fn close(&mut self, n: u64) {
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        if !tab.is_done() {
            tab.then = Then::Close;
            // It closes by itself once it is saved.
            if !tab.is_saving {
                self.ask(n, Ask::Unsaved);
            }
            return;
        }
        let is_one_of_them = match self.closing {
            Closing::Nothing => false,
            Closing::Window(w) => tab.window == w,
            Closing::Everything => true,
        };
        match is_one_of_them {
            true => self.close_next(),
            false => self.drop_tab(n),
        }
    }

    pub fn close_all(&mut self, what: Closing) {
        self.closing = what;
        self.close_next();
    }

    /// Ask for one after the other what to do with it. All are there until that is known, so that nothing is
    /// closed if someone changes their mind.
    fn close_next(&mut self) {
        let all: Vec<u64> = match self.closing {
            Closing::Nothing => return,
            Closing::Window(w) => self.windows.get(&w).map_or(Vec::new(), |w| w.tabs.clone()),
            Closing::Everything => self.tabs.keys().copied().collect(),
        };
        let mut left = all.iter().filter_map(|n| Some((*n, self.tabs.get(n)?)));
        let next = left.find(|(_, t)| !t.is_done());
        match next.map(|(n, t)| (n, t.window)) {
            Some((n, w)) => {
                self.page(|page| page.message("activate", &format!("w{w}"), &[]));
                self.close(n);
            }
            None => {
                if matches!(self.closing, Closing::Everything) {
                    self.preferences.close(&self.out);
                }
                self.closing = Closing::Nothing;
                all.into_iter().for_each(|n| self.drop_tab(n));
            }
        }
    }

    // -- what people do ---------------------------------------------------------------------------

    /// Something about a tab. Returns whether it was handled.
    pub fn tab_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let Some((n, w)) = text_of(id).and_then(|n| Some((n, self.tabs.get(&n)?.window))) else {
            return false;
        };
        self.took_part(n, props);
        match kind {
            "select" => {
                self.choose(n);
                self.check(n);
            }
            "close" => self.close(n),
            "move" => {
                let index = get(props, "index").and_then(|i| i.parse::<usize>().ok());
                let (Some(index), Some(window)) = (index, self.windows.get_mut(&w)) else {
                    return false;
                };
                window.tabs.retain(|t| *t != n);
                window.tabs.insert(index.min(window.tabs.len()), n);
                self.page(|page| self.renew(w, page));
            }
            "detach" => {
                let at = number(props, "x").zip(number(props, "y"));
                // The pointer is on the bar of the new window then.
                self.detach(n, at.map(|(x, y)| (x - 100.0, y - 20.0)));
            }
            _ => return false,
        }
        true
    }

    /// Whoever does something with a text gets the focus there.
    pub fn took_part(&mut self, n: u64, props: &[Prop]) {
        if let (Some(tab), Some(seat)) = (self.tabs.get_mut(&n), get(props, "seat")) {
            seat.clone_into(&mut tab.seat);
        }
    }

    /// Something about a window. `part` is what its ID begins with. Returns whether it was handled.
    pub fn window_event(&mut self, part: &str, kind: &str, w: u64, props: &[Prop]) -> bool {
        let Some(window) = self.windows.get_mut(&w) else {
            return false;
        };
        let n = window.active;
        match (part, kind) {
            ("w", "configure") => {
                window.is_full = get(props, "mode") == Some("fullscreen");
                let size = number(props, "width").zip(number(props, "height"));
                // Another window that is made from this one shouldn't fill the screen.
                if let Some(size) = size.filter(|_| !window.is_full) {
                    window.size = size;
                }
                self.take_size(&format!("w{w}"), props);
            }
            ("tabs", "overview") => window.has_overview = has(props, "open"),
            _ => {}
        }
        self.took_part(n, props);
        match (part, kind) {
            ("w", "configure") => {}
            ("w", "close") => self.close_all(Closing::Window(w)),
            ("w", "activate") => {
                self.front = n;
                self.focus(n);
                self.check(n);
            }
            // The field to search in had it, if they aren't shown any more.
            ("tabs", "overview") => self.focus(n),
            ("tabs", "new") => {
                let seat = get(props, "seat").unwrap_or_default();
                let document = self.unnamed(false);
                self.show(document, Some(w), seat);
            }
            ("tabs", "attach") => {
                let index = get(props, "index").and_then(|i| i.parse().ok());
                if let Some(n) = get(props, "tab").and_then(text_of) {
                    self.move_tab(n, w, index.unwrap_or(usize::MAX));
                }
            }
            // The focus is somewhere around the text.
            ("frame", "keydown") => {
                return self.key(n, props, get(props, "seat").unwrap_or_default());
            }
            _ => return false,
        }
        true
    }
}
