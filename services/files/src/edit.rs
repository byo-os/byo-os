//! What a view does with files besides showing them: renaming, menus, and what is dropped on it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use byo::Prop;
use byo_kit::alert::{Alert, Answer};
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::out::{flag, val};
use byo_kit::page::shorten;
use byo_kit::props::{get, has};
use byo_kit::{tr, tr_later, tr_now, trn};

use crate::folder::{About, Entry, Folders, Sort};
use crate::groups::Grouping;
use crate::ops::{self, Job};
use crate::page::{Files as _, Page};
use crate::place;
use crate::sources::{Question, Sources, Wants, Who};
use crate::transfer::{TAR, ZIP};
use crate::view::{Act, Mode, Row, Status, Told, View};
use crate::work::folder_of;

/// Pairs of these are what menus have.
type Item = (&'static str, &'static str, &'static str);

/// How long after doing something someone still waits for what comes of it
const SOON: Duration = Duration::from_secs(5);

/// Files that are selected. Those that begin with a star are there with Alt, for the one before them.
const FILES: [Item; 22] = [
    ("open", tr_later!("Open"), "Enter"),
    ("tab", tr_later!("Open in New Tab"), "Ctrl+Enter"),
    ("with", tr_later!("Open With"), ""),
    ("contents", tr_later!("Show Contents"), ""),
    ("extract", tr_later!("Extract Here"), ""),
    ("extract-to", tr_later!("Extract To…"), ""),
    ("", "", ""),
    ("cut", tr_later!("Cut"), "Ctrl+X"),
    ("copy", tr_later!("Copy"), "Ctrl+C"),
    ("*copy-path", tr_later!("Copy as Path"), "Ctrl+Alt+C"),
    ("duplicate", tr_later!("Duplicate"), "Ctrl+D"),
    ("compress", tr_later!("Compress"), ""),
    ("*compress-tar", tr_later!("Compress as tar.gz"), ""),
    ("share", tr_later!("Share…"), ""),
    ("send", tr_later!("Send To"), ""),
    ("", "", ""),
    ("rename", tr_later!("Rename"), "F2"),
    ("trash", tr_later!("Move to Trash"), "Delete"),
    ("*delete", tr_later!("Delete Immediately"), "Shift+Delete"),
    ("info", tr_later!("Show Info"), "Ctrl+I"),
    ("versions", tr_later!("Browse Versions"), ""),
    ("favor", tr_later!("Add to Sidebar"), ""),
];

const FOLDER: [Item; 11] = [
    ("folder", tr_later!("New Folder"), "Ctrl+Shift+N"),
    ("paste", tr_later!("Paste"), "Ctrl+V"),
    ("*move-here", tr_later!("Move Item Here"), "Ctrl+Alt+V"),
    ("", "", ""),
    // Translators: Shows files of the same kind as one pile
    ("stacks", tr_later!("Stacks"), ""),
    ("sort", tr_later!("Sort By"), ""),
    ("size", tr_later!("Icon Size"), ""),
    ("column", tr_later!("Show Columns"), ""),
    ("hidden", tr_later!("Show Hidden Files"), "Ctrl+H"),
    ("info", tr_later!("Show Info"), "Ctrl+I"),
    ("changes", tr_later!("Show Changes"), ""),
];

/// Files that a source shows, such as those in an archive
const PLACED: [Item; 13] = [
    ("open", tr_later!("Open"), "Enter"),
    ("tab", tr_later!("Open in New Tab"), "Ctrl+Enter"),
    ("extract-to", tr_later!("Copy To…"), ""),
    ("", "", ""),
    ("cut", tr_later!("Cut"), "Ctrl+X"),
    ("copy", tr_later!("Copy"), "Ctrl+C"),
    ("*copy-path", tr_later!("Copy as Path"), "Ctrl+Alt+C"),
    ("duplicate", tr_later!("Duplicate"), "Ctrl+D"),
    ("", "", ""),
    ("rename", tr_later!("Rename"), "F2"),
    ("delete", tr_later!("Delete Immediately"), "Delete"),
    ("", "", ""),
    ("info", tr_later!("Show Info"), "Ctrl+I"),
];

const TRASHED: [Item; 4] = [
    ("restore", tr_later!("Put Back"), ""),
    ("copy", tr_later!("Copy"), "Ctrl+C"),
    ("", "", ""),
    ("delete", tr_later!("Delete Immediately"), "Delete"),
];

const TRASH: [Item; 1] = [("empty", tr_later!("Empty Trash"), "")];

/// What an app can also have done, without keys for it
pub const ARCHIVES: [&str; 5] = [
    "contents",
    "extract",
    "extract-to",
    "compress",
    "compress-tar",
];

/// The keys for what an app can have done, for its own menus
pub fn keys_of(name: &str) -> Option<(&'static str, &'static [&'static str])> {
    const CTRL: &[&str] = &["mod-ctrl"];
    const ALT: &[&str] = &["mod-ctrl", "mod-alt"];
    const BOTH: &[&str] = &["mod-ctrl", "mod-shift"];
    Some(match name {
        "cut" => ("x", CTRL),
        "copy" => ("c", CTRL),
        "copy-path" => ("c", ALT),
        "move-here" => ("v", ALT),
        "delete" => ("Delete", &["mod-shift"]),
        "paste" => ("v", CTRL),
        "duplicate" => ("d", CTRL),
        "undo" => ("z", CTRL),
        "redo" => ("z", BOTH),
        "folder" => ("n", BOTH),
        "tab" => ("Enter", CTRL),
        "rename" => ("F2", &[]),
        "trash" => ("Delete", &[]),
        "hidden" => ("h", CTRL),
        "peek" => (" ", &[]),
        "icons" => ("1", CTRL),
        "list" => ("2", CTRL),
        "tree" => ("3", CTRL),
        "columns" => ("4", CTRL),
        "info" => ("i", CTRL),
        "find" => ("f", CTRL),
        "larger" => ("+", CTRL),
        "smaller" => ("-", CTRL),
        "usual-size" => ("0", CTRL),
        _ => return None,
    })
}

pub(crate) const SORTS: [(Sort, &str); 4] = [
    (Sort::Name, tr_later!("Name")),
    (Sort::Size, tr_later!("Size")),
    (Sort::Modified, tr_later!("Date Modified")),
    (Sort::Kind, tr_later!("Kind")),
];

impl Status {
    /// What someone has to type, and what it is called
    fn fields(&self) -> &'static [(&'static str, &'static str)] {
        match self {
            Status::Question(q) => match q.wants {
                Wants::Yes => &[],
                Wants::Password => &[("password", tr_later!("Password"))],
                Wants::NameAndPassword => &[
                    ("name", tr_later!("Name")),
                    ("password", tr_later!("Password")),
                ],
            },
            _ => &[],
        }
    }
}

impl View {
    pub(crate) fn is_renaming(&self, entry: &Entry) -> bool {
        self.renaming
            .as_ref()
            .is_some_and(|(p, _)| *p == entry.path)
    }

    pub(crate) fn draw_field(&self, id: &str, class: &str, page: &mut Page) {
        let Some((_, name)) = &self.renaming else {
            return;
        };
        let props = [
            val("value", &**name),
            val("events", "input,change"),
            val("variant", "inline"),
            val("class", class),
        ];
        page.put("text-field", id, &props);
    }

    pub(crate) fn pane_with(&self, path: &Path) -> Option<usize> {
        let has_it = |r: &crate::view::Row| r.entry.path == path;
        self.panes.iter().position(|p| p.rows.iter().any(has_it))
    }

    /// The row with a file, if it can be seen: which it is, and its ID.
    fn row_of(&self, path: &Path) -> Option<(usize, usize, String)> {
        let pane = self.pane_with(path)?;
        let rows = &self.panes[pane].rows;
        let row = rows.iter().position(|r| r.entry.path == path)?;
        if self.is_desk() {
            return Some((pane, row, self.tile_id(path)?));
        }
        let shown = &self.panes[pane];
        let item = shown.item(row);
        let id = format!("{}-r{item}", self.pane_id(shown));
        let is_there = shown.made.contains(&item);
        is_there.then_some((pane, row, id))
    }

    /// The ID of the icon of a file, if there is one now
    pub(crate) fn icon_of(&self, path: &Path) -> Option<String> {
        self.row_of(path).map(|(.., id)| format!("{id}-i"))
    }

    /// What will be there soon is to be selected, and gets a name if a seat wants that.
    pub fn expect(&mut self, coming: Vec<PathBuf>, naming: Option<String>) {
        self.coming = coming;
        self.naming = naming;
    }

    /// Give the file that is selected another name.
    pub(crate) fn rename(&mut self, seat: &str, page: &mut Page) {
        let Some(entry) = self.single() else {
            return;
        };
        let sources = &page.icons.sources;
        if !sources.can(&entry.path, "move") && !sources.can(&entry.path, "remove") {
            let text = tr!("This location is read-only").to_owned();
            return self.say(Some(Status::Error(text)), page);
        }
        let (path, name, is_folder) = (entry.path.clone(), entry.name.clone(), entry.is_folder);
        let Some((pane, row, id)) = self.row_of(&path) else {
            return;
        };
        // What comes after the dot mostly stays.
        let end = name.rfind('.').filter(|d| *d > 0 && !is_folder);
        let rest = end.map_or(0, |d| name[d..].chars().count());
        self.renaming = Some((path, name));
        if !self.is_desk() {
            page.remove("text", &format!("{id}-n"));
        }
        self.redraw_row(pane, row, page);
        let field = format!("{id}-e");
        page.focus(&field, seat);
        let seat = (!seat.is_empty()).then(|| val("seat", seat));
        let mut send = |kind: &str, props: &[Prop]| {
            let props: Vec<_> = props.iter().chain(&seat).cloned().collect();
            page.message(kind, &field, &props);
        };
        send("select", &[val("by", "all")]);
        if rest <= 8 {
            let back = [
                val("by", "character"),
                val("to", "backward"),
                flag("extend"),
            ];
            (0..rest).for_each(|_| send("move", &back));
        }
    }

    fn redraw_row(&mut self, pane: usize, row: usize, page: &mut Page) {
        if self.is_desk() {
            return self.show_desk(page);
        }
        let pane = &self.panes[pane];
        page.patch_with(self.list_kind(), &self.pane_id(pane), |page| {
            self.draw_row(pane, row, page);
        });
    }

    /// Put the name in the place of the field. Returns what has to be done for the new one.
    pub(crate) fn finish_renaming(&mut self, is_wanted: bool, page: &mut Page) -> Option<Told> {
        let (path, name) = self.renaming.take()?;
        if let Some((pane, row, id)) = self.row_of(&path) {
            if !self.is_desk() {
                page.remove("text-field", &format!("{id}-e"));
            }
            self.redraw_row(pane, row, page);
        }
        let name = name.trim();
        if !is_wanted || name.is_empty() || path.file_name().is_some_and(|n| n == name) {
            return None;
        }
        if let Some(problem) = byo_kit::files::problem_with(name) {
            self.say(Some(Status::Error(problem.to_owned())), page);
            return None;
        }
        let to = path.with_file_name(name);
        self.coming = vec![to.clone()];
        Some(Told::Run(Job::Rename(vec![(path, to)])))
    }

    // -- What is below ----------------------------------------------------------

    pub fn say(&mut self, status: Option<Status>, page: &mut Page) {
        // Someone waits for the answer, and nothing goes on without it.
        if matches!(self.status, Some(Status::Question(_)))
            && !matches!(status, Some(Status::Question(_)))
        {
            return;
        }
        self.set_status(status, page);
    }

    /// Show the first of these questions that it can, unless there is one already.
    pub fn ask(&mut self, id: &str, questions: &[Question], page: &mut Page) {
        if matches!(self.status, Some(Status::Question(_))) {
            return;
        }
        let is_for_us = |q: &&Question| match &q.who {
            Who::View(view) => view == id,
            Who::Viewers => self.lists(&q.place),
            Who::Nobody => false,
        };
        if let Some(question) = questions.iter().find(is_for_us) {
            self.say(Some(Status::Question(question.clone())), page);
            // Whoever has just opened it can type at once, but someone who does something else by
            // now shouldn't be interrupted.
            let status = Status::Question(question.clone());
            let Some((field, _)) = status.fields().first() else {
                return;
            };
            if let Some((seat, _)) = self.last.as_ref().filter(|l| l.1.elapsed() < SOON) {
                page.focus(&format!("{}-say-{field}", self.prefix), seat);
            }
        }
    }

    /// A question has an answer, maybe from another view.
    pub fn answered(&mut self, number: u64, page: &mut Page) {
        if let Some(Status::Question(q)) = &self.status
            && q.number == number
        {
            let had_fields = q.wants != Wants::Yes;
            self.login = Default::default();
            self.set_status(None, page);
            // It was in the field.
            if let Some((seat, _)) = self
                .last
                .clone()
                .filter(|l| had_fields && l.1.elapsed() < SOON)
            {
                self.focus(&seat, page);
            }
        }
    }

    pub(crate) fn set_status(&mut self, status: Option<Status>, page: &mut Page) {
        if self.status == status {
            return;
        }
        match &self.status {
            None => {}
            Some(Status::Ask(..)) => page.remove("alert", &format!("{}-sure", self.prefix)),
            Some(status) if status.fields().is_empty() => {
                page.remove("view", &format!("{}-status", self.prefix));
            }
            Some(_) => page.remove("app-window", &format!("{}-say", self.prefix)),
        }
        self.status = status;
        self.draw_login(page);
        self.draw_ask(page);
        let root = format!("{}-root", self.prefix);
        page.patch_with("view", &root, |page| {
            self.draw_status(page);
            // It is below this, so before it.
            page.patch("view", &format!("{}-mid", self.prefix), &[]);
        });
    }

    /// A sheet of the window that asks for a password. Without a window, it is one itself.
    fn draw_login(&self, page: &mut Page) {
        let Some(Status::Question(question)) = &self.status else {
            return;
        };
        let fields = self.status.as_ref().map_or(&[][..], Status::fields);
        if fields.is_empty() {
            return;
        }
        let id = |part: &str| format!("{}-say{part}", self.prefix);
        let root = place::root_of(&question.place).unwrap_or(question.place.clone());
        let name = shorten(&crate::view::name_of(&root), 40);
        let title = tr!("Unlock “{name}”", name);
        let mut window = vec![
            val("title", &*title),
            flag("sheet"),
            flag("modal"),
            flag("unlisted"),
            val("width", "408"),
            flag("fit-height"),
        ];
        let parent = self.settings.window.as_deref();
        // Without one, it is a window of its own, and only a fixed one is as high as what is in it.
        byo_kit::page::flag_if(&mut window, "fixed", parent.is_none());
        window.extend(parent.map(|p| val("parent", p)));
        let body = [
            val(
                "class",
                "w-full h-full flex-row gap-4 p-dialog skin-window-content dir-auto skin-dialog rounded-concentric overflow-clip",
            ),
            val("events", "keydown"),
        ];
        page.put_with("app-window", &id(""), &window, |page| {
            page.put_with("view", &id("-body"), &body, |page| {
                let icon = page.icons.of_mount(&root);
                page.named(&id("-icon"), &icon, 48, "");
                let actions = Actions::new()
                    .cancel(&id("-no"), tr!("Cancel"))
                    .confirm(&id("-yes"), tr!("Unlock"));
                // The title is next to the icon.
                let dialog_id = id("-dialog");
                let dialog = Dialog::new(&dialog_id, "", actions).fills().question();
                let inside = |page: &mut Page| {
                    // What has the focus isn't cut off.
                    let outside = "flex-1 min-h-0 -mx-1 -my-1";
                    let inside = "flex-col gap-2 px-1 py-1";
                    page.scroll_fit(&id("-all"), outside, inside, |page| {
                        let class = "w-full text-base font-semibold text-fg break-words";
                        page.text(&id("-title"), &title, class);
                        let class = "w-full text-sm text-fg-muted break-words";
                        page.text(&id("-text"), &question.text, class);
                        for (i, (name, label)) in fields.iter().enumerate() {
                            let mut props = vec![
                                val("placeholder", tr_now!(label)),
                                val("events", "input,change"),
                                val("spelling", "off"),
                                val("class", "w-full shrink-0"),
                            ];
                            byo_kit::page::flag_if(&mut props, "autofocus", i == 0);
                            props.extend((*name == "password").then(|| val("purpose", "password")));
                            page.put("text-field", &id(&format!("-{name}")), &props);
                        }
                    });
                };
                let class = "flex-1 min-w-0 flex-col gap-2";
                page.view(&id("-form"), class, |page| dialog.draw(page, inside));
            });
        });
    }

    /// What can't be undone is asked in front of the window, so nobody misses it.
    fn draw_ask(&self, page: &mut Page) {
        let Some(Status::Ask(title, _)) = &self.status else {
            return;
        };
        let alert = Alert::new(title)
            .text(tr!("You can’t undo this action."))
            .danger("yes", tr!("Delete"))
            .cancel();
        let alert = match self.settings.window.as_deref() {
            Some(window) => alert.parent(window),
            None => alert,
        };
        alert.put(&format!("{}-sure", self.prefix), page);
    }

    /// Something happened to the window that asks for a password.
    pub(crate) fn login_event(
        &mut self,
        kind: &str,
        props: &[Prop],
        seat: &str,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        let id = format!("{}-say", self.prefix);
        match kind {
            "configure" => {
                let size = |name| Some(val(name, get(props, name)?));
                let size: Vec<_> = ["width", "height"].into_iter().filter_map(size).collect();
                page.patch("app-window", &id, &size);
            }
            "activate" => {
                let fields = self.status.as_ref().map_or(&[][..], Status::fields);
                if let Some((name, _)) = fields.first() {
                    page.focus(&format!("{id}-{name}"), seat);
                }
            }
            "close" => self.dismiss(seat, page, told),
            "keydown" if get(props, "key") == Some("Escape") => self.dismiss(seat, page, told),
            _ => return false,
        }
        true
    }

    pub(crate) fn draw_status(&self, page: &mut Page) {
        let id = |part: &str| format!("{}-{part}", self.prefix);
        let (text, buttons): (_, &[_]) = match &self.status {
            None => return,
            Some(Status::Busy(text)) => (text, &[("stop", tr!("Stop"), "default")]),
            Some(Status::Error(text)) => (text, &[("no", tr!("OK"), "default")]),
            Some(Status::Ask(..)) => return,
            Some(status) if !status.fields().is_empty() => return,
            Some(Status::Question(Question { text, .. })) => (
                text,
                &[
                    ("no", tr!("Cancel"), "default"),
                    ("yes", tr!("Continue"), "primary"),
                ],
            ),
        };
        let class = "flex-row items-center gap-2 px-3 h-11 shrink-0 border-t border-line";
        page.view(&id("status"), class, |page| {
            page.view(
                &id("status-space"),
                "flex-1 min-w-0 overflow-clip",
                |page| {
                    page.text(
                        &id("status-text"),
                        text,
                        "text-sm text-fg whitespace-nowrap",
                    );
                },
            );
            for (name, label, variant) in buttons {
                let props = [
                    val("label", *label),
                    val("variant", *variant),
                    val("size", "sm"),
                ];
                page.put("button", &id(&format!("say-{name}")), &props);
            }
        });
    }

    /// Whether that question is there
    pub fn asks_to_delete(&self) -> bool {
        matches!(self.status, Some(Status::Ask(..)))
    }

    pub(crate) fn ask_to_delete(&mut self, paths: Vec<PathBuf>, page: &mut Page) {
        let title = match &paths[..] {
            [] => return,
            [path] => tr!(
                "Delete “{name}”?",
                name = shorten(&place::name_of(path), 60)
            ),
            all => trn!("Delete {count} item?", "Delete {count} items?", all.len()),
        };
        self.say(Some(Status::Ask(title, Job::Delete(paths))), page);
    }

    // -- What is dropped --------------------------------------------------------

    /// Which file an object of ours is for, or the pane that it is in.
    fn at(&self, target: &str) -> Option<(usize, Option<usize>)> {
        let id = target.split_once(':').map_or(target, |(_, id)| id);
        let mut parts = id.strip_prefix(&*self.prefix)?.split('-').skip(1);
        let number: u64 = parts.next()?.strip_prefix('p')?.parse().ok()?;
        let pane = self.panes.iter().position(|p| p.number == number)?;
        let part = parts.next();
        let row = match self.is_desk() {
            true => part.and_then(|t| self.row_at(t.strip_prefix('f')?.parse().ok()?)),
            false => part.and_then(|r| {
                let item = r.strip_prefix('r')?.parse().ok()?;
                self.panes[pane].row_with(item)
            }),
        };
        let row = row.filter(|r| *r < self.panes[pane].rows.len());
        Some((pane, row))
    }

    /// What can be opened in tabs of what is selected
    fn folders_chosen(&self) -> Vec<PathBuf> {
        // There can be thousands of both.
        let files = self.panes.iter().flat_map(|p| &p.rows).flat_map(Row::files);
        let mut entries: HashMap<&Path, &Rc<Entry>> = HashMap::new();
        for file in files {
            entries.entry(file.path.as_path()).or_insert(file);
        }
        let chosen = self
            .selected
            .iter()
            .filter_map(|p| entries.get(p.as_path()));
        let folders = chosen.filter_map(|e| self.leads_to(e));
        folders.collect()
    }

    /// The folder that something would get into there, and the object that is for it.
    pub fn drop_at(&self, target: &str) -> Option<(PathBuf, (&'static str, String))> {
        let id = target.split_once(':').map_or(target, |(_, id)| id);
        // Next to the places, it becomes one.
        if id == format!("{}-places", self.prefix) {
            return Some((PathBuf::new(), ("view", id.to_owned())));
        }
        if let Some(rest) = id.strip_prefix(&format!("{}-place", self.prefix)) {
            let number = rest.split('-').next()?.parse::<usize>().ok()?;
            let place = self.places.get(number)?;
            // A heading isn't a place, and nothing next to the others either.
            if place.about == About::Heading {
                return None;
            }
            let path = place.path.clone();
            let item = format!("{}-place{number}", self.prefix);
            return Some((path, ("source-item", item)));
        }
        let (pane, row) = self.at(target)?;
        let pane = &self.panes[pane];
        let id = self.pane_id(pane);
        let folder = row
            .map(|r| (r, &pane.rows[r].entry))
            .and_then(|(r, e)| Some((r, self.leads_to(e)?)));
        Some(match folder {
            Some((row, path)) if self.is_desk() => {
                let tile = self.tile_id(&pane.rows[row].entry.path)?;
                (path, ("view", tile))
            }
            Some((row, path)) => {
                let item = pane.item(row);
                (path, ("list-item", format!("{id}-r{item}")))
            }
            None => (pane.folder.clone(), ("view", format!("{id}-pane"))),
        })
    }

    /// Show where something would get to.
    pub fn show_over(&mut self, place: Option<(&str, String)>, page: &mut Page) {
        let id = place.as_ref().map(|(_, id)| id.clone());
        if self.over == id {
            return;
        }
        let mark = format!("{}-over", self.prefix);
        if self.over.is_some() {
            page.remove("view", &mark);
        }
        self.over = id;
        if let Some((kind, id)) = place {
            page.patch_with(kind, &id, |page| {
                let class = "absolute left-0 top-0 w-full h-full rounded-md border-2 \
                             border-accent bg-accent/15 pointer-events-none";
                page.view(&mark, class, |_| ());
            });
        }
    }

    // -- Events -----------------------------------------------------------------

    /// `None` if it isn't about changing files.
    #[expect(clippy::too_many_arguments, reason = "all are needed for some event")]
    pub(crate) fn edit_event(
        &mut self,
        kind: &str,
        part: &str,
        props: &[Prop],
        seat: &str,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> Option<bool> {
        let act = |act| Told::Act(act, seat.to_owned());
        match (kind, part) {
            ("close", "menu") => told.push(act(Act::CloseMenu)),
            ("press", "say-stop") => told.push(act(Act::Stop)),
            ("press", "say-no") => self.dismiss(seat, page, told),
            ("press", "say-yes") => {
                if let Some(Status::Question(q)) = &self.status {
                    told.push(act(Act::Reply(q.number, true)));
                }
            }
            ("press", "sure") => {
                let Some(Status::Ask(_, job)) = self.status.clone() else {
                    return Some(false);
                };
                self.say(None, page);
                self.focus(seat, page);
                if Answer::of(props).button == "yes" {
                    told.push(Told::Run(job));
                }
            }
            ("input" | "change", "say-name" | "say-password") => {
                let value = get(props, "value").unwrap_or_default();
                match part {
                    "say-name" => value.clone_into(&mut self.login.0),
                    _ => value.clone_into(&mut self.login.1),
                }
                if has(props, "entered")
                    && let Some(Status::Question(q)) = &self.status
                {
                    told.push(act(Act::Reply(q.number, true)));
                }
            }
            ("press", "extract-all") => {
                let root = place::root_of(self.here())?;
                told.push(act(Act::ExtractTo(vec![root])));
            }
            ("input", _) if part.ends_with("-e") => {
                if let Some((_, name)) = &mut self.renaming {
                    get(props, "value").unwrap_or_default().clone_into(name);
                }
            }
            ("change", _) if part.ends_with("-e") => {
                if let Some((_, name)) = &mut self.renaming {
                    get(props, "value").unwrap_or_default().clone_into(name);
                }
                told.extend(self.finish_renaming(true, page));
                if has(props, "entered") {
                    self.focus(seat, page);
                }
            }
            ("change", "info-locked" | "info-runs") => {
                let is_on = get(props, "checked") == Some("true");
                self.set_right(&part["info-".len()..], is_on, page);
            }
            ("pointerdown", part)
                if get(props, "button") == Some("2") && part.starts_with("place") =>
            {
                // Next to them, it is only about all of them.
                let index = part["place".len()..].split('-').next();
                let index = index.and_then(|i| i.parse().ok());
                told.push(self.place_menu(index, props, seat));
            }
            // The folder that is shown can be dragged by its name.
            ("pointerdown", "trail0") => self.holds_name = true,
            ("pointerup" | "lostpointercapture", "trail0") => self.holds_name = false,
            ("pointermove", "trail0") => {
                if get(props, "buttons") == Some("1") && std::mem::take(&mut self.holds_name) {
                    told.push(act(Act::DragFolder));
                }
            }
            ("activate", _) => {
                let name = part.strip_prefix("do-")?;
                if let Some(index) = name.strip_prefix("app") {
                    told.push(act(Act::With(index.parse().ok()?)));
                    return Some(true);
                }
                self.choose_item(name, seat, folders, page, told);
            }
            ("pointerdown", "root") if get(props, "button") == Some("1") => {
                let at = get(props, "target").and_then(|t| self.at(t));
                let row = at.and_then(|(pane, row)| self.panes[pane].rows.get(row?));
                let folder = row.filter(|r| r.stack.is_none());
                let folder = folder.and_then(|r| self.leads_to(&r.entry));
                let Some(folder) = folder.filter(|_| self.settings.has_tabs) else {
                    return Some(false);
                };
                told.push(Told::Tab(folder));
            }
            ("pointerdown", "root") => {
                let is_second = get(props, "button") == Some("2");
                let at = self.at(get(props, "target")?).filter(|_| is_second);
                let Some((pane, row)) = at else {
                    return Some(false);
                };
                let row = row.map(|r| &self.panes[pane].rows[r]);
                let is_for_files = row.is_some_and(|row| {
                    let mut files = row.files().iter();
                    // An open stack stands for its files if it is selected.
                    self.in_hand() == Some(&*row.entry.path)
                        || !row.files().is_empty() && files.all(|f| self.selected.contains(&f.path))
                });
                self.active = pane;
                let place = [("x", "client-x"), ("y", "client-y")];
                let place = place.map(|(n, from)| val(n, get(props, from).unwrap_or("0")));
                told.push(act(Act::Menu(place.into(), is_for_files)));
            }
            _ => return None,
        }
        Some(true)
    }

    /// Nobody wants what the line below the files asks or says.
    fn dismiss(&mut self, seat: &str, page: &mut Page, told: &mut Vec<Told>) {
        match &self.status {
            Some(Status::Question(q)) => {
                told.push(Told::Act(Act::Reply(q.number, false), seat.to_owned()));
            }
            _ => self.say(None, page),
        }
    }

    /// What is in an archive has to be copied out of it first.
    pub(crate) fn can_share(&self) -> bool {
        !self.selected.is_empty() && self.selected.iter().all(|p| crate::place::is_local(p))
    }

    pub(crate) fn choose_item(
        &mut self,
        name: &str,
        seat: &str,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) {
        let act = |act| Told::Act(act, seat.to_owned());
        let selected = self.selected.clone();
        match name {
            "open" => match self.single().and_then(|e| self.leads_to(e)) {
                Some(path) if !self.settings.is_desktop => {
                    told.extend(self.change(seat, folders, page, |v| v.navigate(path)));
                }
                _ => told.extend(selected.into_iter().map(Told::Open)),
            },
            "tab" if self.settings.has_tabs => {
                told.extend(self.folders_chosen().into_iter().map(Told::Tab));
            }
            "contents" => {
                if let Some(path) = self.single().and_then(|e| e.mount.clone()) {
                    told.extend(self.change(seat, folders, page, |v| v.navigate(path)));
                }
            }
            "extract" => told.push(Told::Run(Job::Extract(selected, None))),
            "share" if self.can_share() => told.push(act(Act::Share(selected))),
            _ if name.starts_with("send-") => {
                if let Some(device) = name.strip_prefix("send-").filter(|_| self.can_share()) {
                    told.push(act(Act::Send(device.to_owned(), selected)));
                }
            }
            "extract-to" => told.push(act(Act::ExtractTo(selected))),
            "versions" if selected.len() == 1 => {
                told.extend(selected.into_iter().map(|p| act(Act::Versions(p))));
            }
            "changes" => told.push(act(Act::Versions(self.here().to_owned()))),
            "compress" | "compress-tar" if !selected.is_empty() => {
                let kind = if name == "compress" { ZIP } else { TAR };
                let next_to = folder_of(&selected).unwrap_or_else(|| self.here().to_owned());
                told.push(Told::Run(Job::Compress(selected, next_to, kind)));
            }
            "cut" => told.push(act(Act::Cut)),
            "copy" => told.push(act(Act::Copy)),
            "paste" => told.push(act(Act::Paste)),
            "copy-path" => told.push(act(Act::CopyPath)),
            "move-here" => told.push(act(Act::MoveHere)),
            "duplicate" => told.push(act(Act::Duplicate)),
            "folder" => told.push(act(Act::NewFolder)),
            "restore" => told.push(act(Act::Restore)),
            "rename" => self.rename(seat, page),
            "trash" if !selected.is_empty() => told.push(Told::Run(Job::Trash(selected))),
            "delete" => self.ask_to_delete(selected, page),
            "empty" => {
                let files = ops::trash_files().and_then(|trash| std::fs::read_dir(trash).ok());
                let files = files.into_iter().flatten().flatten().map(|e| e.path());
                self.ask_to_delete(files.collect(), page);
            }
            "hidden" => {
                self.show_hidden = !self.show_hidden;
                self.reload_all(folders, page);
                if self.forget_unseen() {
                    told.push(Told::Selected);
                }
            }
            "info" => self.toggle_panel(page, told),
            "favor" => told.push(act(Act::Favor(selected, true))),
            "restore-places" => told.push(act(Act::RestorePlaces)),
            "by-hand" => {
                self.set_by_hand(true);
                self.reload_all(folders, page);
            }
            _ => {
                let number = |start| name.strip_prefix(start)?.parse::<usize>().ok();
                let place = |n: usize| {
                    let place = self.places.get(n).filter(|p| p.opens());
                    place.map(|p| p.path.clone())
                };
                if let Some(path) = number("at").and_then(place) {
                    told.extend(self.change(seat, folders, page, |v| v.navigate(path)));
                } else if let Some(path) = number("unfavor").and_then(place) {
                    told.push(act(Act::Favor(vec![path], false)));
                } else if let Some((what, index)) =
                    name.strip_prefix("use-").and_then(|n| n.rsplit_once('-'))
                {
                    let place = index.parse().ok().and_then(|n: usize| self.places.get(n));
                    let what = crate::devices::Use::find(what).zip(place);
                    told.extend(what.map(|(u, p)| act(Act::Use(u, p.path.clone()))));
                } else if let Some(size) = number("size") {
                    told.extend(self.change(seat, folders, page, |v| v.set_size(size as u32)));
                } else if let Some(name) = name.strip_prefix("own-") {
                    told.push(Told::Own(name.to_owned(), seat.to_owned()));
                } else if let Some(name) = name.strip_prefix("stack-") {
                    let shown = self.here().to_owned();
                    self.group(Grouping::parse(name));
                    self.reload_all(folders, page);
                    // Columns with stacks are gone.
                    if selected != self.selected {
                        told.push(Told::Selected);
                    }
                    if shown != self.here() {
                        told.push(Told::Moved);
                    }
                } else if let Some(name) = name.strip_prefix("column-") {
                    let sort = Sort::parse(name);
                    told.extend(self.change(seat, folders, page, |v| v.toggle_column(sort)));
                }
                let sort = SORTS
                    .iter()
                    .find(|(s, _)| name == format!("by-{}", s.name()));
                if let Some((sort, _)) = sort {
                    self.sort_by(*sort, folders, page);
                }
            }
        }
    }

    pub(crate) fn edit_key(
        &mut self,
        key: &str,
        props: &[Prop],
        seat: &str,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> Option<bool> {
        let act = |act| Told::Act(act, seat.to_owned());
        if self.renaming.is_some() {
            // What the field has no use for
            if matches!(key, "Enter" | "Escape") {
                told.extend(self.finish_renaming(key == "Enter", page));
                self.focus(seat, page);
            }
            return Some(matches!(key, "Enter" | "Escape"));
        }
        let ctrl = has(props, "mod-ctrl") || has(props, "mod-meta");
        let (shift, alt) = (has(props, "mod-shift"), has(props, "mod-alt"));
        let is_trash = ops::is_in_trash(self.here());
        let selected = self.selected.clone();
        let is_some = !selected.is_empty();
        let lower = key.to_lowercase();
        match &*lower {
            "backspace" if ctrl && is_trash => self.ask_to_delete(selected, page),
            "backspace" if ctrl && is_some => told.push(Told::Run(Job::Trash(selected))),
            "backspace" if ctrl => {}
            "c" if ctrl && alt && is_some => told.push(act(Act::CopyPath)),
            "v" if ctrl && alt && !is_trash => told.push(act(Act::MoveHere)),
            _ if alt => return None,
            "escape"
                if matches!(
                    self.status,
                    Some(Status::Ask(..) | Status::Error(_) | Status::Question(_))
                ) =>
            {
                self.dismiss(seat, page, told);
            }
            "f2" if !is_trash => self.rename(seat, page),
            "delete" if shift || is_trash => self.ask_to_delete(selected, page),
            "delete" if is_some => told.push(Told::Run(Job::Trash(selected))),
            "contextmenu" | "f10" if shift || lower == "contextmenu" => {
                let first = selected.first().and_then(|p| self.row_of(p));
                let at = first.map_or_else(
                    || format!("{}-root", self.prefix),
                    |(.., id)| format!("{id}-i"),
                );
                told.push(act(Act::Menu(vec![val("at", at)], is_some)));
            }
            "c" if ctrl && is_some => told.push(act(Act::Copy)),
            "x" if ctrl && is_some && !is_trash => told.push(act(Act::Cut)),
            "v" if ctrl && !is_trash => told.push(act(Act::Paste)),
            "d" if ctrl && is_some && !is_trash => told.push(act(Act::Duplicate)),
            "n" if ctrl && shift && !is_trash => told.push(act(Act::NewFolder)),
            "z" if ctrl => told.push(act(if shift { Act::Redo } else { Act::Undo })),
            _ => return None,
        }
        Some(true)
    }

    /// What the standard Edit menu can do here for whoever has the keyboard in it: the seat, and each
    /// with whether it can be done now. See `DESKTOP.md`.
    pub(crate) fn standards(
        &self,
        sources: &Sources,
    ) -> Option<(&str, bool, [(&'static str, bool); 5])> {
        // Nobody says it if a list that had the keyboard is gone.
        let is_there = |number: u64| self.panes.iter().any(|p| p.number == number);
        let mut seats = self.seats.iter().rev();
        let (seat, is_over, _) = seats.find(|(.., number)| is_there(*number))?;
        if !self.settings.is_editable {
            return None;
        }
        let is_trash = ops::is_in_trash(self.here());
        let can = |what| sources.can(self.here(), what);
        let is_some = !self.selected.is_empty();
        let is_desk = self.is_desk() && self.settings.is_multiple;
        let all = [
            (
                "cut",
                is_some && !is_trash && (can("move") || can("remove")),
            ),
            ("copy", is_some),
            ("paste", !is_trash && can("write")),
            ("delete", is_some && can("remove")),
            // Lists do that themselves.
            ("select-all", is_desk),
        ];
        Some((seat.as_str(), *is_over, all))
    }

    /// Do one of them, as if someone had used the keys for it.
    pub(crate) fn standard(
        &mut self,
        name: &str,
        seat: &str,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        const CTRL: &[&str] = &["mod-ctrl"];
        let (key, mods) = match name {
            "undo" | "redo" | "cut" | "copy" | "paste" => match keys_of(name) {
                Some(keys) => keys,
                None => return false,
            },
            "delete" => ("Backspace", CTRL),
            "select-all" => ("a", CTRL),
            _ => return false,
        };
        let mut all = vec![val("key", key)];
        all.extend(mods.iter().map(|m| flag(m)));
        match name {
            "select-all" if self.is_desk() => self.desk_key(&all, folders, page, told),
            _ => self.key(&all, seat, folders, page, told),
        }
    }

    fn has_versions(&self, page: &Page) -> bool {
        let file = self.single().filter(|e| !e.is_folder);
        file.is_some_and(|e| page.icons.versions.has_versions(&e.path))
    }

    /// What can be done, as a menu. Apps for "Open With" come later.
    pub fn draw_menu(&self, at: &[Prop], for_files: bool, can_paste: bool, page: &mut Page) {
        let is_trash = ops::is_in_trash(self.here());
        let is_placed = !place::is_local(self.here());
        let items: &[Item] = match (is_trash, for_files) {
            (false, true) if is_placed => &PLACED,
            (false, true) => &FILES,
            (false, false) => &FOLDER,
            (true, true) => &TRASHED,
            (true, false) => &TRASH,
        };
        let is_single = self.selected.len() == 1;
        let is_folder = self.single().is_some_and(|e| e.is_folder);
        let is_file = self.single().is_some_and(|e| !e.is_folder);
        let mut chosen = self.selected.iter().map(|p| self.entry_of(p));
        let are_archives = chosen.all(|e| e.is_some_and(|e| e.mount.is_some()));
        let sources = page.icons.sources.clone();
        let can = |what| sources.can(self.here(), what);
        page.put_with("popup", &format!("{}-menu", self.prefix), at, |page| {
            for (i, (name, label, shortcut)) in items.iter().enumerate() {
                if name.is_empty() {
                    let id = format!("{}-line-{i}", self.prefix);
                    page.put("menu-item", &id, &[val("type", "separator")]);
                    continue;
                }
                let is_on = match *name {
                    "with" if !is_file => continue,
                    "send" if page.icons.devices.others().is_empty() || !self.can_share() => {
                        continue;
                    }
                    "tab" if !self.settings.has_tabs || self.folders_chosen().is_empty() => {
                        continue;
                    }
                    "favor" if !self.settings.is_browser || !is_folder => continue,
                    "versions" if !(is_file && self.has_versions(page)) => continue,
                    "changes" if !page.icons.versions.is_in_repository(self.here()) => continue,
                    "size" if self.mode != Mode::Grid => continue,
                    "column" if !matches!(self.mode, Mode::List | Mode::Tree) => continue,
                    // There is no place for it on the desktop.
                    "info" if self.settings.is_desktop => continue,
                    // There is no window for what is in it.
                    "contents" if self.settings.is_desktop || !is_single => continue,
                    "contents" | "extract" if !are_archives => continue,
                    "extract-to" if !are_archives && !is_placed => continue,
                    "compress" if !sources.makes(ZIP) => continue,
                    "*compress-tar" if !sources.makes(TAR) => continue,
                    "rename" => is_single && (can("move") || can("remove")),
                    "cut" => can("move") || can("remove"),
                    "delete" => can("remove"),
                    "duplicate" => can("write"),
                    "folder" => can("make"),
                    "paste" | "*move-here" => can_paste && can("write"),
                    _ => true,
                };
                let mut props = vec![val("label", tr_now!(label)), val("shortcut", *shortcut)];
                byo_kit::page::flag_if(&mut props, "disabled", !is_on);
                byo_kit::page::flag_if(&mut props, "alternate", name.starts_with('*'));
                let name = &name.trim_start_matches('*');
                byo_kit::page::flag_if(&mut props, "danger", *name == "delete");
                if matches!(*name, "hidden" | "info") {
                    let is_shown = match *name {
                        "info" => self.panel.is_some(),
                        _ => self.show_hidden,
                    };
                    props.push(val("type", "checkbox"));
                    byo_kit::page::flag_if(&mut props, "checked", is_shown);
                }
                let id = format!("{}-do-{name}", self.prefix);
                match *name {
                    "size" | "column" | "stacks" => {
                        page.put_with("menu-item", &id, &props, |page| self.note_items(name, page));
                    }
                    "sort" => page.put_with("menu-item", &id, &props, |page| {
                        // Where people have put files on the desktop isn't lost by sorting.
                        let is_by_hand = self.is_by_hand();
                        if self.can_arrange() && (is_by_hand || self.has_spots()) {
                            let id = format!("{}-do-by-hand", self.prefix);
                            // Translators: Files are sorted by hand
                            let mut props = vec![val("label", tr!("Manual")), val("type", "radio")];
                            byo_kit::page::flag_if(&mut props, "checked", is_by_hand);
                            page.put("menu-item", &id, &props);
                        }
                        for (sort, label) in SORTS {
                            let id = format!("{}-do-by-{}", self.prefix, sort.name());
                            let mut props =
                                vec![val("label", tr_now!(label)), val("type", "radio")];
                            byo_kit::page::flag_if(
                                &mut props,
                                "checked",
                                self.sort.0 == sort && !is_by_hand,
                            );
                            page.put("menu-item", &id, &props);
                        }
                    }),
                    "with" => page.put_with("menu-item", &id, &props, |page| {
                        let id = format!("{}-do-none", self.prefix);
                        let props = [val("label", tr!("No Apps Available")), flag("disabled")];
                        page.put("menu-item", &id, &props);
                    }),
                    "send" => {
                        let others = page.icons.devices.others();
                        page.put_with("menu-item", &id, &props, |page| {
                            for (device, name) in others {
                                let id = format!("{}-do-send-{device}", self.prefix);
                                page.put("menu-item", &id, &[val("label", name)]);
                            }
                        });
                    }
                    _ => page.put("menu-item", &id, &props),
                }
            }
            let own = &self.settings.own_items;
            if for_files || is_trash || own.is_empty() {
                return;
            }
            let line = [val("type", "separator")];
            page.put("menu-item", &format!("{}-own-line", self.prefix), &line);
            for (name, label) in own {
                let id = format!("{}-do-own-{name}", self.prefix);
                page.put("menu-item", &id, &[val("label", &**label)]);
            }
        });
    }
}
