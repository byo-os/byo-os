//! The tabs of a window. Each has a `file-browser` of its own, which goes with it if it gets to
//! another window. So where one was before, what is selected and how files are shown stay with it.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};

use crate::{APP, Explorer, title_of};

/// How long files have to be dragged over a tab until it is shown
const SPRING: Duration = Duration::from_millis(700);

/// How many closed tabs can be opened again
const CLOSED: usize = 20;

/// Files that are dragged always have this.
const FILES: &str = "text/uri-list";

pub struct Tab {
    pub number: u64,
    pub path: PathBuf,
    pub title: String,
    /// Of the `file-browser`, as they were last said. It goes back to a folder if that changes.
    props: Vec<Prop>,
    /// How it shows files, if someone has changed that
    pub shown: BTreeMap<String, String>,
}

pub struct Window {
    pub number: u64,
    /// In the order in which one sees them. There is always one.
    pub tabs: Vec<Tab>,
    /// The number of one of them
    pub active: u64,
}

/// A tab that isn't there any more
pub struct Closed {
    window: u64,
    index: usize,
    path: PathBuf,
    shown: BTreeMap<String, String>,
}

impl Tab {
    pub fn files(&self) -> String {
        format!("files{}", self.number)
    }

    pub fn set(&mut self, name: &str, value: &str) {
        self.props.retain(|p| p.key() != name);
        self.props.push(val(name, value));
    }

    fn label(&self) -> [Prop; 2] {
        [
            val("label", self.title.as_str()),
            val("icon", "sf:folder fd:folder"),
        ]
    }

    /// The ID of a tab has the window in it, as it is another object in another window.
    fn draw(&self, window: u64, page: &mut Page) {
        let id = format!("tab{window}-{}", self.number);
        page.put_with("tab", &id, &self.label(), |page| {
            page.put("file-browser", &self.files(), &self.props);
        });
    }
}

impl Window {
    pub fn new(number: u64, tab: Tab) -> Self {
        Self {
            number,
            active: tab.number,
            tabs: vec![tab],
        }
    }

    /// The active one
    pub fn tab(&self) -> &Tab {
        let active = self.tabs.iter().find(|t| t.number == self.active);
        active.unwrap_or(&self.tabs[0])
    }

    fn id(&self) -> String {
        format!("tabs{}", self.number)
    }

    /// All that the control for the tabs has to know
    fn props(&self) -> [Prop; 6] {
        let class = "w-full h-full";
        let id = |tab: &Tab| format!("tab{}-{}", self.number, tab.number);
        let order: Vec<String> = self.tabs.iter().map(id).collect();
        [
            val("class", class),
            val("active", id(self.tab())),
            val("order", order.join(" ")),
            flag("new"),
            flag("overview"),
            flag("detachable"),
        ]
    }

    pub fn draw(&self, page: &mut Page) {
        page.put_with("tab-view", &self.id(), &self.props(), |page| {
            self.tabs.iter().for_each(|tab| tab.draw(self.number, page));
        });
    }

    /// Other tabs are there, or another one is shown.
    fn renew(&self, page: &mut Page) {
        page.patch("tab-view", &self.id(), &self.props());
        let title = [val("title", self.tab().title.as_str())];
        page.patch("app-window", &format!("w{}", self.number), &title);
    }
}

/// The tab of a window that something is dragged over. The object is one of the control for tabs,
/// which has the ID of the tab at the end.
fn tab_below(window: u64, target: &str) -> Option<u64> {
    let (_, part) = target.rsplit_once("-tv-")?;
    let (_, tab) = part.rsplit_once(&format!("tab{window}-"))?;
    tab.parse().ok()
}

impl Explorer {
    pub fn window(&self, number: u64) -> Option<&Window> {
        self.windows.iter().find(|w| w.number == number)
    }

    fn window_mut(&mut self, number: u64) -> Option<&mut Window> {
        self.windows.iter_mut().find(|w| w.number == number)
    }

    pub fn window_of(&self, tab: u64) -> Option<&Window> {
        let mut windows = self.windows.iter();
        windows.find(|w| w.tabs.iter().any(|t| t.number == tab))
    }

    pub fn tab_mut(&mut self, tab: u64) -> Option<&mut Tab> {
        let mut tabs = self.windows.iter_mut().flat_map(|w| &mut w.tabs);
        tabs.find(|t| t.number == tab)
    }

    /// A tab for a window, which isn't in it yet. It shows files as others do, or in its own way.
    pub fn new_tab(
        &mut self,
        window: u64,
        path: PathBuf,
        shown: Option<BTreeMap<String, String>>,
    ) -> Tab {
        self.next_tab += 1;
        let mut props = vec![
            val("path", path.to_string_lossy()),
            val("class", "w-full flex-1 min-h-0"),
            flag("multiple"),
            flag("editable"),
            flag("autofocus"),
            flag("tabs"),
            val("toolbar", APP),
            val("window", format!("w{window}")),
        ];
        let shown = shown.unwrap_or_default();
        let mut options = self.options.clone();
        options.extend(shown.clone());
        options.retain(|_, value| !value.is_empty());
        options.entry("view".into()).or_insert("grid".into());
        props.extend(options.iter().map(|(name, value)| val(name, &**value)));
        Tab {
            number: self.next_tab,
            title: title_of(&path),
            path,
            props,
            shown,
        }
    }

    /// Put a tab into a window, and show it.
    fn insert(&mut self, window: u64, index: usize, tab: Tab) {
        let Some(at) = self.windows.iter().position(|w| w.number == window) else {
            return;
        };
        self.page(|page| {
            page.patch_with("tab-view", &format!("tabs{window}"), |page| {
                tab.draw(window, page);
            });
        });
        let window = &mut self.windows[at];
        window.active = tab.number;
        window.tabs.insert(index.min(window.tabs.len()), tab);
        self.page(|page| self.windows[at].renew(page));
    }

    /// Another tab next to the active one, with the same folder if there is no other
    pub fn add_tab(&mut self, window: u64, path: Option<PathBuf>) {
        let Some(from) = self.window(window) else {
            return;
        };
        let at = from.tabs.iter().position(|t| t.number == from.active);
        let index = at.map_or(from.tabs.len(), |i| i + 1);
        let path = path.unwrap_or_else(|| from.tab().path.clone());
        let tab = self.new_tab(window, path, None);
        self.insert(window, index, tab);
    }

    /// Take a tab out of its window. The next one is shown then. If it was the last one, the window
    /// has none until it is closed.
    fn take(&mut self, tab: u64) -> Option<(Tab, u64, usize)> {
        let mut windows = self.windows.iter_mut();
        let (window, index) = windows.find_map(|w| {
            let index = w.tabs.iter().position(|t| t.number == tab)?;
            Some((w, index))
        })?;
        let taken = window.tabs.remove(index);
        if window.active == tab
            && let Some(next) = window.tabs.get(index).or(window.tabs.last())
        {
            window.active = next.number;
        }
        Some((taken, window.number, index))
    }

    /// A tab isn't in a window any more. Whatever is still in it goes, too.
    fn drop_tab(&mut self, window: u64, tab: u64) {
        if self.window(window).is_some_and(|w| w.tabs.is_empty()) {
            return self.close(window);
        }
        self.page(|page| {
            page.remove("tab", &format!("tab{window}-{tab}"));
            if let Some(window) = self.window(window) {
                window.renew(page);
            }
        });
    }

    pub fn close_tab(&mut self, tab: u64) {
        if let Some((taken, window, index)) = self.take(tab) {
            self.remember(taken, window, index);
            self.drop_tab(window, tab);
        }
    }

    pub fn close_active(&mut self, window: u64) {
        if let Some(tab) = self.window(window).map(|w| w.active) {
            self.close_tab(tab);
        }
    }

    pub fn remember(&mut self, tab: Tab, window: u64, index: usize) {
        self.closed.push(Closed {
            window,
            index,
            path: tab.path,
            shown: tab.shown,
        });
        let many = self.closed.len().saturating_sub(CLOSED);
        self.closed.drain(..many);
    }

    /// The tab that was closed last, in its window if that is still there
    pub fn reopen(&mut self) {
        let Some(old) = self.closed.pop() else {
            return;
        };
        if self.window(old.window).is_some() {
            let tab = self.new_tab(old.window, old.path, Some(old.shown));
            return self.insert(old.window, old.index, tab);
        }
        let new = self.next + 1;
        let tab = self.new_tab(new, old.path, Some(old.shown));
        self.open_window(tab, None);
        // The others that were in it come to the same one.
        let rest = self.closed.iter_mut().filter(|c| c.window == old.window);
        rest.for_each(|c| c.window = new);
    }

    /// A tab goes to another window, with all that is in it.
    pub fn move_tab(&mut self, tab: u64, to: u64, index: usize) {
        let from = self.window_of(tab).map(|w| w.number);
        if from.is_none() || from == Some(to) || self.window(to).is_none() {
            return;
        }
        if let Some((mut taken, from, _)) = self.take(tab) {
            taken.set("window", &format!("w{to}"));
            // It has to be somewhere else before the place where it was goes.
            self.insert(to, index, taken);
            self.drop_tab(from, tab);
        }
    }

    pub fn detach(&mut self, tab: u64, at: Option<(f64, f64)>) {
        // The only one has a window of its own already.
        if self.window_of(tab).is_none_or(|w| w.tabs.len() < 2) {
            return;
        }
        if let Some((mut taken, from, _)) = self.take(tab) {
            taken.set("window", &format!("w{}", self.next + 1));
            self.open_window(taken, at);
            self.drop_tab(from, tab);
        }
    }

    /// All tabs of all windows go into this one.
    pub fn merge(&mut self, window: u64) {
        let Some(active) = self.window(window).map(|w| w.active) else {
            return;
        };
        let others = self.windows.iter().filter(|w| w.number != window);
        let tabs = others.flat_map(|w| &w.tabs).map(|t| t.number);
        for tab in tabs.collect::<Vec<_>>() {
            self.move_tab(tab, window, usize::MAX);
        }
        self.show(active, "");
    }

    pub fn focus(&self, window: u64, seat: &str) {
        if let Some(window) = self.window(window) {
            self.page(|page| page.focus(&window.tab().files(), seat));
        }
    }

    fn show(&mut self, tab: u64, seat: &str) {
        let Some(number) = self.window_of(tab).map(|w| w.number) else {
            return;
        };
        if let Some(window) = self.window_mut(number) {
            window.active = tab;
        }
        if let Some(window) = self.window(number) {
            self.page(|page| window.renew(page));
        }
        if !seat.is_empty() {
            self.focus(number, seat);
        }
    }

    pub fn step(&mut self, window: u64, by: isize, seat: &str) {
        let Some(window) = self.window(window) else {
            return;
        };
        let at = window.tabs.iter().position(|t| t.number == window.active);
        let to = at.unwrap_or(0) as isize + by;
        let to = to.rem_euclid(window.tabs.len() as isize) as usize;
        self.show(window.tabs[to].number, seat);
    }

    /// It shows another folder now.
    pub fn moved(&mut self, tab: u64, path: PathBuf, title: String) {
        let Some(window) = self.window_of(tab).map(|w| w.number) else {
            return;
        };
        if let Some(tab) = self.tab_mut(tab) {
            tab.path = path;
            tab.title = title;
        }
        let Some(window) = self.window(window) else {
            return;
        };
        self.page(|page| {
            if let Some(tab) = window.tabs.iter().find(|t| t.number == tab) {
                let id = format!("tab{}-{}", window.number, tab.number);
                page.patch("tab", &id, &tab.label());
            }
            let title = [val("title", window.tab().title.as_str())];
            page.patch("app-window", &format!("w{}", window.number), &title);
        });
    }

    /// Returns whether it was handled.
    pub fn tab_event(&mut self, kind: &str, tab: u64, props: &[Prop]) -> bool {
        match kind {
            "select" => self.show(tab, get(props, "seat").unwrap_or_default()),
            "close" => self.close_tab(tab),
            "move" => {
                let index = get(props, "index").and_then(|i| i.parse::<usize>().ok());
                let window = self.window_of(tab).map(|w| w.number);
                let (Some(index), Some(window)) = (index, window) else {
                    return false;
                };
                if let Some(window) = self.window_mut(window)
                    && let Some(at) = window.tabs.iter().position(|t| t.number == tab)
                {
                    let tab = window.tabs.remove(at);
                    window.tabs.insert(index.min(window.tabs.len()), tab);
                }
                if let Some(window) = self.window(window) {
                    self.page(|page| window.renew(page));
                }
            }
            "detach" => {
                let at = number(props, "x").zip(number(props, "y"));
                // The pointer is on the bar of the new window then.
                self.detach(tab, at.map(|(x, y)| (x - 100.0, y - 20.0)));
            }
            _ => return false,
        }
        true
    }

    // -- Files that are dragged over tabs ---------------------------------------

    /// Returns what to answer. All that isn't above a tab is up to the `file-browser`.
    pub fn dragged_over(&mut self, window: u64, props: &[Prop]) -> Vec<Prop> {
        let target = get(props, "target").unwrap_or_default();
        let types = get(props, "types").unwrap_or_default();
        let are_files = types.split(',').any(|t| t.trim() == FILES);
        let tab = tab_below(window, target).filter(|_| are_files);
        let Some(tab) = tab.filter(|t| self.window_of(*t).is_some()) else {
            self.over = None;
            return vec![val("handled", "false")];
        };
        // This comes again and again while they are held there.
        match self.over {
            Some((over, since)) if over == tab => {
                let is_shown = self.window(window).is_some_and(|w| w.active == tab);
                if !is_shown && since.elapsed() >= SPRING {
                    self.show(tab, "");
                }
            }
            _ => self.over = Some((tab, Instant::now())),
        }
        let is_ours = get(props, "drag").is_some_and(|d| d.starts_with("files:"));
        let action = match get(props, "action").filter(|_| has(props, "chosen")) {
            Some(action) if action != "link" => action,
            _ if is_ours => "move",
            _ => "copy",
        };
        vec![val("handled", "true"), val("action", action)]
    }

    /// The files daemon gets them, and knows what to do with them.
    pub fn dropped(&mut self, window: u64, props: &[Prop]) {
        self.over = None;
        let tab = tab_below(window, get(props, "target").unwrap_or_default());
        let Some(tab) = tab.filter(|t| self.window_of(*t).is_some()) else {
            return;
        };
        let known = ["drag", "action", "chosen", "seat"];
        let props: Vec<Prop> = props
            .iter()
            .filter(|p| known.contains(&p.key()))
            .cloned()
            .collect();
        self.page(|page| page.message("drop", &format!("files{tab}"), &props));
    }
}
