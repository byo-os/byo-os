//! The window with the versions of a file, or with what isn't committed in a folder. There is one, which shows whatever
//! was asked for last.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use byo::Prop;
use byo_kit::alert::{Alert, Answer};
use byo_kit::component::{Heard, Installer, News, list};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::tr;
use jiff::Zoned;

use crate::copies;
use crate::draw;
use crate::look::{Item, Loaded, Look, load, look, restore, restore_copy};
use crate::repo::Version;
use crate::tools::{Tool, Trouble};
use crate::{Done, Job};

/// Narrower windows have either the list or what is in one.
const NARROW: f64 = 620.0;

/// What there is to show
#[derive(Debug, Clone, PartialEq)]
pub enum Stage {
    Loading,
    Ready(Arc<Loaded>),
    Trouble(Trouble),
}

#[derive(Default)]
pub struct Drawn {
    pub bar: Parts,
    pub side: Parts,
    pub items: Parts,
    pub stage: Parts,
}

pub struct Window {
    /// Where copies are put to look at them
    folder: PathBuf,
    pub is_open: bool,
    pub path: PathBuf,
    /// The folder that someone came from
    pub from: Option<PathBuf>,
    pub stage: Stage,
    pub chosen: Option<usize>,
    pub look: Option<Look>,
    /// Whether it should show what has changed instead of the whole file, if someone has said that
    wants_diff: Option<bool>,
    /// What happened last
    pub note: Option<Result<String, String>>,
    is_asking: bool,
    width: f64,
    pub range: (usize, usize),
    /// Answers to older questions don't count, for the list and for what is chosen in it.
    number: u64,
    looks: u64,
    pub installer: Option<(Tool, Installer)>,
    /// Who gets the news of installing something
    tell: Arc<dyn Fn(News) + Send + Sync>,
    pub now: Zoned,
    pub drawn: Drawn,
}

impl Window {
    pub fn new(folder: PathBuf, tell: impl Fn(News) + Send + Sync + 'static) -> Self {
        Self {
            folder,
            is_open: false,
            path: PathBuf::new(),
            from: None,
            stage: Stage::Loading,
            chosen: None,
            look: None,
            wants_diff: None,
            note: None,
            is_asking: false,
            width: 0.0,
            range: (0, 0),
            number: 0,
            looks: 0,
            installer: None,
            tell: Arc::new(tell),
            now: Zoned::now(),
            drawn: Drawn::default(),
        }
    }

    pub fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < NARROW
    }

    pub fn loaded(&self) -> Option<&Arc<Loaded>> {
        match &self.stage {
            Stage::Ready(loaded) => Some(loaded),
            _ => None,
        }
    }

    pub fn item(&self) -> Option<&Item> {
        self.loaded()?.items.get(self.chosen?)
    }

    /// Whether what has changed is shown. In a folder, that is what people are looking for, if it is text.
    pub fn is_diff(&self) -> bool {
        let diff = self.look.as_ref().and_then(|l| l.diff.as_ref());
        let has_changes = diff.is_some_and(|d| !d.hunks.is_empty());
        let is_change = matches!(self.item(), Some(Item::Change(_)));
        self.wants_diff.unwrap_or(is_change && has_changes)
    }

    fn version(&self) -> Option<&Version> {
        match self.item() {
            Some(Item::Version(version)) => Some(version),
            _ => None,
        }
    }

    /// Whether what is chosen can be brought back
    pub fn can_restore(&self) -> bool {
        self.version().is_some_and(|v| !v.is_gone) && !self.is_current()
    }

    /// Whether the file is as it was with what is chosen
    fn is_current(&self) -> bool {
        self.chosen == Some(0) && self.loaded().is_some_and(|l| l.is_there)
    }

    // -- What it shows ----------------------------------------------------------

    pub fn show(&mut self, path: &Path, out: &SharedOut, jobs: &mut Vec<Job>) {
        path.clone_into(&mut self.path);
        self.from = None;
        self.wants_diff = None;
        let title = draw::title(path);
        let mut page = Page::new(());
        if self.is_open {
            page.patch("app-window", "w", &draw::window_props(path, &title));
            page.message("activate", "w", &[]);
        } else {
            self.is_open = true;
            draw::window(path, &title, &mut page);
        }
        page.send(out);
        self.reload(true, out, jobs);
    }

    /// Go to one of the files in the folder, or back.
    fn go(&mut self, path: PathBuf, from: Option<PathBuf>, out: &SharedOut, jobs: &mut Vec<Job>) {
        self.show(&path, out, jobs);
        self.from = from;
        self.draw(out);
    }

    /// Look again. What is shown stays until then, unless it is for something else.
    pub fn reload(&mut self, is_new: bool, out: &SharedOut, jobs: &mut Vec<Job>) {
        if !self.is_open {
            return;
        }
        self.number += 1;
        if is_new {
            self.stage = Stage::Loading;
            (self.chosen, self.look, self.note) = (None, None, None);
            self.close_question(out);
        }
        let (number, path) = (self.number, self.path.clone());
        jobs.push(Box::new(move |run| Done::Loaded(number, load(run, &path))));
        self.draw(out);
    }

    /// Something in a repository has changed.
    pub fn repository_changed(&mut self, root: &Path, out: &SharedOut, jobs: &mut Vec<Job>) {
        if self.loaded().is_some_and(|l| l.repo.root == root) {
            self.reload(false, out, jobs);
        }
    }

    pub fn loaded_now(
        &mut self,
        number: u64,
        result: Result<Loaded, Trouble>,
        out: &SharedOut,
        jobs: &mut Vec<Job>,
    ) {
        if number != self.number || !self.is_open {
            return;
        }
        // The same one stays chosen, wherever it is now.
        let old = self.item().cloned();
        match result {
            Ok(loaded) => {
                let same = old.and_then(|old| loaded.items.iter().position(|i| is_same(i, &old)));
                let is_empty = loaded.items.is_empty();
                self.stage = Stage::Ready(Arc::new(loaded));
                self.installer = None;
                if same.is_none() {
                    self.look = None;
                }
                self.chosen = same.or((!is_empty && !self.is_narrow()).then_some(0));
                self.look_at(jobs);
            }
            Err(trouble) => {
                self.offer(&trouble);
                self.stage = Stage::Trouble(trouble);
                (self.chosen, self.look) = (None, None);
            }
        }
        self.draw(out);
    }

    fn offer(&mut self, trouble: &Trouble) {
        let Trouble::Missing(tool) = trouble else {
            self.installer = None;
            return;
        };
        if self.installer.as_ref().is_none_or(|(t, _)| t != tool) {
            let mut installer = Installer::new(list::component(tool.component()), draw::APP);
            let tell = self.tell.clone();
            installer.tell(move |news| tell(news));
            self.installer = Some((*tool, installer));
        }
    }

    fn look_at(&mut self, jobs: &mut Vec<Job>) {
        self.looks += 1;
        let (Some(loaded), Some(index)) = (self.loaded().cloned(), self.chosen) else {
            self.look = None;
            return;
        };
        let (number, folder) = (self.looks, self.folder.clone());
        jobs.push(Box::new(move |run| {
            Done::Looked(number, look(run, &loaded, index, &folder))
        }));
    }

    pub fn looked(&mut self, number: u64, look: Look, out: &SharedOut) {
        if number == self.looks && self.is_open {
            self.look = Some(look);
            self.draw(out);
        }
    }

    fn choose(&mut self, index: Option<usize>, out: &SharedOut, jobs: &mut Vec<Job>) {
        if index != self.chosen {
            (self.chosen, self.look, self.note) = (index, None, None);
            self.look_at(jobs);
        }
        self.draw(out);
    }

    pub fn draw(&mut self, out: &SharedOut) {
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(out);
        }
    }

    fn close(&mut self, out: &SharedOut) {
        self.close_question(out);
        self.is_open = false;
        self.number += 1;
        self.looks += 1;
        (self.chosen, self.look) = (None, None);
        self.stage = Stage::Loading;
        self.drawn = Drawn::default();
        out.batch(|em| em.destroy("app-window", "w"));
    }

    // -- Bringing it back -------------------------------------------------------

    fn ask_to_replace(&mut self, out: &SharedOut, jobs: &mut Vec<Job>) {
        let (Some(loaded), Some(version)) = (self.loaded(), self.version()) else {
            return;
        };
        if !self.can_restore() {
            return;
        }
        // Nothing is lost if it isn't there.
        if !loaded.is_there {
            return self.replace(jobs);
        }
        let name = draw::title(&loaded.path);
        let day = byo_kit::dates::moment(version.time, &self.now);
        let title = tr!("Replace “{name}” with an earlier version?", name);
        let ask = match loaded.items.first() {
            Some(Item::Current) => {
                let text = tr!(
                    "The version by {author} from {day} will replace the current one, whose uncommitted changes will be \
                     lost. You can’t undo this action.",
                    author = draw::author(version),
                    day
                );
                Alert::new(&title)
                    .text(&text)
                    .danger("replace", tr!("Replace"))
            }
            _ => {
                let text = tr!(
                    "The version by {author} from {day} will replace the current one, which stays in the version \
                     history.",
                    author = draw::author(version),
                    day
                );
                Alert::new(&title)
                    .text(&text)
                    .button("replace", tr!("Replace"))
            }
        };
        let mut page = Page::new(());
        ask.cancel().parent("w").put("sure", &mut page);
        page.send(out);
        self.is_asking = true;
    }

    fn close_question(&mut self, out: &SharedOut) {
        if std::mem::take(&mut self.is_asking) {
            out.batch(|em| em.destroy("alert", "sure"));
        }
    }

    fn replace(&self, jobs: &mut Vec<Job>) {
        let (Some(loaded), Some(version)) = (self.loaded().cloned(), self.version().cloned())
        else {
            return;
        };
        jobs.push(Box::new(move |run| {
            let done = restore(run, &loaded, &version);
            // Translators: The file is as it was in an older version
            Done::Restored(done.map(|()| tr!("Restored").to_owned()))
        }));
    }

    fn save_copy(&self, jobs: &mut Vec<Job>) {
        let (Some(loaded), Some(version)) = (self.loaded().cloned(), self.version().cloned())
        else {
            return;
        };
        let day = copies::day(version.time, self.now.time_zone());
        jobs.push(Box::new(move |run| {
            let done = restore_copy(run, &loaded, &version, &day);
            Done::Restored(done.map(|path| tr!("Saved as “{name}”", name = draw::title(&path))))
        }));
    }

    pub fn restored(&mut self, done: Result<String, String>, out: &SharedOut, jobs: &mut Vec<Job>) {
        if !self.is_open {
            return;
        }
        self.note = Some(done);
        // Also if it didn't work, as the file may be another one than what is shown.
        self.reload(false, out, jobs);
    }

    // -- Installing -------------------------------------------------------------

    pub fn hear(&mut self, news: News, out: &SharedOut, jobs: &mut Vec<Job>) {
        let Some((_, installer)) = &mut self.installer else {
            return;
        };
        match installer.hear(news, out) {
            Heard::Nothing => {}
            Heard::Changed => self.draw(out),
            Heard::Installed => self.reload(true, out, jobs),
        }
    }

    // -- What people do ---------------------------------------------------------

    fn act(&mut self, name: &str, out: &SharedOut, jobs: &mut Vec<Job>) -> bool {
        if let Some((_, installer)) = &mut self.installer
            && installer.act(name, out)
        {
            self.draw(out);
            return true;
        }
        match name {
            "again" => self.reload(true, out, jobs),
            "restore" => self.ask_to_replace(out, jobs),
            "copy" if self.can_restore() => self.save_copy(jobs),
            "versions" => {
                let Some(Item::Change(change)) = self.item() else {
                    return false;
                };
                let Some(loaded) = self.loaded() else {
                    return false;
                };
                let path = loaded.repo.root.join(&change.path);
                self.go(path, Some(self.path.clone()), out, jobs);
            }
            "back" if self.is_narrow() && self.chosen.is_some() => self.choose(None, out, jobs),
            "back" => match self.from.take() {
                Some(folder) => self.go(folder, None, out, jobs),
                None => return false,
            },
            _ => return false,
        }
        true
    }

    /// Returns whether it was handled.
    pub fn event(
        &mut self,
        kind: &str,
        id: &str,
        props: &[Prop],
        out: &SharedOut,
        jobs: &mut Vec<Job>,
    ) -> bool {
        if let Some((_, installer)) = &mut self.installer
            && installer.event(kind, id, out)
        {
            self.draw(out);
            return true;
        }
        let seat = get(props, "seat").unwrap_or_default();
        match (id, kind) {
            ("w", "close") => self.close(out),
            ("w", "configure") => {
                let (width, height) = (get(props, "width"), get(props, "height"));
                if let (Some(width), Some(height)) = (width, height) {
                    let size = [val("width", width), val("height", height)];
                    out.batch(|em| em.patch("app-window", "w", &size));
                }
            }
            ("w", "activate") => {
                let mut page = Page::new(());
                page.focus("list", seat);
                page.send(out);
            }
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw(out);
            }
            ("body", "keydown") => return self.key(props, out, jobs),
            ("split", "back") => return self.act("back", out, jobs),
            ("sure", "press") => {
                self.close_question(out);
                if Answer::of(props).button == "replace" {
                    self.replace(jobs);
                }
            }
            ("list", "range") => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                self.range = (at("first"), at("last") + 1);
                self.draw(out);
            }
            ("list", "select") => {
                let index = get(props, "selected").and_then(|s| s.parse().ok());
                self.choose(index, out, jobs);
            }
            ("list", "open") => return self.act("versions", out, jobs),
            ("mode", "change") => {
                self.wants_diff = Some(get(props, "value") == Some("changes"));
                self.draw(out);
            }
            (id, "press") => match id.strip_prefix("do-") {
                Some(name) => return self.act(name, out, jobs),
                None => return false,
            },
            _ => return false,
        }
        true
    }

    fn key(&mut self, props: &[Prop], out: &SharedOut, jobs: &mut Vec<Job>) -> bool {
        let ctrl = has(props, "mod-ctrl") || has(props, "mod-meta");
        match get(props, "key").unwrap_or_default() {
            "w" if ctrl => self.close(out),
            "Escape" | "Backspace" => return self.act("back", out, jobs),
            "[" if ctrl => return self.act("back", out, jobs),
            _ => return false,
        }
        true
    }
}

fn is_same(a: &Item, b: &Item) -> bool {
    match (a, b) {
        (Item::Current, Item::Current) => true,
        (Item::Version(a), Item::Version(b)) => a.id == b.id,
        (Item::Change(a), Item::Change(b)) => a.path == b.path,
        _ => false,
    }
}
