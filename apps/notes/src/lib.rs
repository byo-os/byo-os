//! Notes, in folders.
//!
//! Each is a file with Markdown, which other programs can read and change, too (`store.rs`). Here,
//! it is a rich `text-field`, which the text daemon takes care of (`markdown.rs` is in between).
//! It is saved shortly after someone has stopped typing, so there is nothing to press for that.

mod draw;
mod markdown;
mod names;
mod note;
mod search;
mod settings;
mod store;
mod widgets;
mod words;

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::drags::Drags;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::routes;
use byo_kit::settings::{Heard, Settings};
use byo_kit::tr;
use byo_kit::uri;
use byo_kit::watch::Watch;
use jiff::{Timestamp, Zoned};

use markdown::Rich;
use note::Content;
use search::Query;
use store::{DELETED, LARGEST, Saved, Store};

const APP: &str = "org.byo.Notes";

/// What others can go on with here: a note, by its route. Also in our `.desktop` file
const NOTE: &str = "org.byo.Notes.note";

/// Addresses with it lead to a place in here.
const SCHEME: &str = "byo-notes";

/// How long to wait until someone types on
const PAUSE: Duration = Duration::from_secs(1);

/// It is saved after that long even if they do.
const LONGEST: Duration = Duration::from_secs(10);

/// When to try again if it couldn't be saved
const RETRY: Duration = Duration::from_secs(30);

/// How often to look for notes that were deleted a month ago
const PURGE: Duration = Duration::from_secs(60 * 60);

/// Longer notes aren't kept for a crash with each letter, only every few seconds as files.
const MOST_KEPT: usize = 200_000;

const LIST: &str = "text/uri-list";

/// What is chosen at the left
#[derive(Debug, Clone, PartialEq)]
enum Place {
    All,
    /// Its name, which is empty for notes that aren't in any
    Folder(String),
    Deleted,
}

/// One at the left
#[derive(Debug, Clone, PartialEq)]
struct Row {
    place: Place,
    label: String,
    count: usize,
    /// How many folders it is in
    depth: usize,
}

/// What is shown if there isn't enough space for everything
#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Folders,
    List,
    Note,
}

/// The note at the right
struct Open {
    path: PathBuf,
    /// What is in the file, as far as we know
    base: String,
    content: Content,
    /// What the text field gets, which isn't what someone has typed since then
    first: Rich,
    /// Each has a text field of its own, so that undoing doesn't go back to another note.
    number: u64,
    /// The title that the file could have its name from
    title: String,
    /// When to save what someone has typed, and since when it isn't saved
    due: Option<Instant>,
    since: Option<Instant>,
    is_new: bool,
    /// It can only be looked at.
    is_locked: bool,
    is_strange: bool,
}

/// How what is selected in the note looks
#[derive(Debug, Clone, Default, PartialEq)]
struct Format {
    styles: Vec<String>,
    paragraph: String,
    link: String,
}

/// What can't be undone, so people are asked
enum Sure {
    One(PathBuf),
    All,
}

struct Notes {
    out: SharedOut,
    settings: Settings,
    client: String,
    store: Store,
    now: Zoned,
    is_open: bool,
    is_full: bool,
    width: f64,
    place: Place,
    step: Step,
    query: Query,
    /// Those in the list, as places in `store.notes`
    shown: Vec<usize>,
    sorts_by_title: bool,
    open: Option<Open>,
    format: Format,
    /// Counts text fields, things that are dragged, and requests
    next: u64,
    /// The number of the search field, which is a new one to empty it
    finder: u64,
    /// Which items the lists want
    folder_range: (usize, usize),
    note_range: (usize, usize),
    renaming: Option<String>,
    /// The folder with an open menu
    menu: Option<String>,
    is_linking: bool,
    link: String,
    sure: Option<Sure>,
    /// What was deleted, the last at the end
    deleted: Vec<Vec<PathBuf>>,
    /// The notes that are dragged
    drags: Drags<PathBuf>,
    /// Which folder something is dragged over
    over: Option<usize>,
    /// Files that were dropped: the drag, and the folder for them
    dropped: HashMap<u64, (String, String)>,
    /// What to do with something that is over us
    action: Option<&'static str>,
    exports_plain: bool,
    purged: Option<Instant>,
    drawn: draw::Drawn,
    /// What widgets show, as it was when they heard of it
    told: String,
}

/// Names of commands, and what they are for `.format`
const FORMATS: [(&str, &str, &str); 14] = [
    ("bold", "style", "bold"),
    ("italic", "style", "italic"),
    ("underline", "style", "underline"),
    ("strike", "style", "strike"),
    ("code", "style", "code"),
    ("title", "paragraph", "heading-1"),
    ("heading", "paragraph", "heading-2"),
    ("subheading", "paragraph", "heading-3"),
    ("body", "paragraph", "plain"),
    ("bullets", "paragraph", "bullet"),
    ("numbers", "paragraph", "number"),
    ("quote", "paragraph", "quote"),
    ("block", "paragraph", "code"),
    ("unlink", "link", ""),
];

/// The number in IDs such as `note-12-title`
fn index_of(id: &str, start: &str) -> Option<usize> {
    let id = id.rsplit(':').next()?.strip_prefix(start)?;
    id.split('-').next()?.parse().ok()
}

impl Notes {
    fn new(out: SharedOut, client: String, store: Store, now: Zoned) -> Self {
        out.batch(|em| em.upsert("app", "main", &[val("app-id", APP)]));
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Notes"),
            &settings::CARDS,
        );
        settings.start(&out);
        byo_kit::formats::observe(&out);
        Self {
            out,
            settings,
            client,
            store,
            now,
            is_open: false,
            is_full: false,
            width: 0.0,
            place: Place::All,
            step: Step::List,
            query: Query::default(),
            shown: Vec::new(),
            sorts_by_title: false,
            open: None,
            format: Format::default(),
            next: 0,
            finder: 0,
            folder_range: (0, 0),
            note_range: (0, 0),
            renaming: None,
            menu: None,
            is_linking: false,
            link: String::new(),
            sure: None,
            deleted: Vec::new(),
            drags: Drags::default(),
            over: None,
            dropped: HashMap::new(),
            action: None,
            exports_plain: false,
            purged: None,
            drawn: draw::Drawn::default(),
            told: String::new(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Open the window, or show it if it is there.
    fn show(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.look();
        let first = self.shown.first().copied();
        self.load(first.map(|i| self.store.notes[i].path.clone()));
        self.draw();
    }

    fn draw(&mut self) {
        if self.is_open {
            let version = widgets::version(&self.store);
            if version != self.told {
                self.page(|page| {
                    widgets::KINDS
                        .iter()
                        .for_each(|k| byo_kit::widgets::changed(page, k, &version))
                });
                self.told = version;
            }
            let mut page = Page::new(());
            // It is only away while someone looks at the rest.
            let mut drawn = std::mem::take(&mut self.drawn);
            drawn.update(self, &mut page);
            self.drawn = drawn;
            page.send(&self.out);
        }
    }

    fn tell(&self, title: &str, body: &str) {
        let note = [
            val("app", tr!("Notes")),
            val("app-id", APP),
            val("summary", title),
            val("body", body),
        ];
        self.page(|page| page.put("notification", "trouble", &note));
    }

    // -- Folders and lists ------------------------------------------------------

    fn rows(&self) -> Vec<Row> {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for note in &self.store.notes {
            *counts.entry(&note.folder).or_default() += 1;
        }
        let count = |folder: &str| counts.get(folder).copied().unwrap_or(0);
        let deleted = Row {
            place: Place::Deleted,
            label: tr!("Recently Deleted").to_owned(),
            count: count(DELETED),
            depth: 0,
        };
        let mut rows = vec![Row {
            place: Place::All,
            label: tr!("All Notes").to_owned(),
            count: self.store.notes.len() - deleted.count,
            depth: 0,
        }];
        // Without folders, it would be the same again.
        if !self.store.folders.is_empty() {
            rows.push(Row {
                place: Place::Folder(String::new()),
                label: tr!("Notes").to_owned(),
                count: count(""),
                depth: 0,
            });
        }
        rows.extend(self.store.folders.iter().map(|folder| Row {
            place: Place::Folder(folder.clone()),
            label: folder.rsplit('/').next().unwrap_or(folder).to_owned(),
            count: count(folder),
            depth: folder.matches('/').count(),
        }));
        rows.push(deleted);
        rows
    }

    /// Where notes can be moved to, and what that is called
    fn targets(&self) -> Vec<(String, String)> {
        let top = (String::new(), tr!("Notes").to_owned());
        let folders = self.store.folders.iter();
        let folders = folders.map(|f| (f.clone(), f.replace('/', " › ")));
        std::iter::once(top).chain(folders).collect()
    }

    /// Look at the files, and which of them are in the list.
    fn look(&mut self) -> bool {
        let is_new = self.store.refresh();
        self.arrange();
        is_new
    }

    fn arrange(&mut self) {
        if let Place::Folder(folder) = &self.place
            && !folder.is_empty()
            && !self.store.folders.contains(folder)
        {
            self.place = Place::All;
        }
        let notes = &self.store.notes;
        let is_shown = |i: &usize| {
            let note = &notes[*i];
            match &self.place {
                Place::Deleted => note.is_deleted() && self.query.finds(&note.folded),
                // Whoever searches doesn't know where it is.
                _ if !self.query.is_empty() => !note.is_deleted() && self.query.finds(&note.folded),
                Place::All => !note.is_deleted(),
                Place::Folder(folder) => note.folder == *folder,
            }
        };
        let mut shown: Vec<usize> = (0..notes.len()).filter(is_shown).collect();
        let is_deleted = self.place == Place::Deleted;
        shown.sort_by(|a, b| {
            let (a, b) = (&notes[*a], &notes[*b]);
            if is_deleted {
                return b.deleted.cmp(&a.deleted).then(b.modified.cmp(&a.modified));
            }
            let order = match self.sorts_by_title {
                true => {
                    byo_kit::find::compare_names(&a.title.to_lowercase(), &b.title.to_lowercase())
                }
                false => b.modified.cmp(&a.modified),
            };
            b.is_pinned.cmp(&a.is_pinned).then(order)
        });
        self.shown = shown;
    }

    /// Which one in the list is open
    fn at(&self) -> Option<usize> {
        let path = &self.open.as_ref()?.path;
        let mut shown = self.shown.iter();
        shown.position(|i| self.store.notes[*i].path == *path)
    }

    fn path_at(&self, at: usize) -> Option<PathBuf> {
        let note = self.shown.get(at)?;
        Some(self.store.notes[*note].path.clone())
    }

    fn go(&mut self, place: Place) {
        self.renaming = None;
        self.place = place;
        self.step = Step::List;
        self.arrange();
        if self.at().is_none() && self.leave() {
            self.load(self.path_at(0));
        }
        self.draw();
    }

    /// Where someone is. It is the same however much space there is.
    fn route(&self) -> String {
        let open = self.open.as_ref().filter(|_| self.step == Step::Note);
        let note = open.and_then(|open| self.route_of(&open.path));
        note.unwrap_or_else(|| match &self.place {
            _ if self.step == Step::Folders => routes::of(["folders"]),
            Place::All => routes::of([] as [&str; 0]),
            Place::Deleted => routes::of(["deleted"]),
            Place::Folder(folder) => {
                let parts = folder.split('/').filter(|p| !p.is_empty());
                routes::of(std::iter::once("notes").chain(parts))
            }
        })
    }

    /// Where a note is in the folder with all of them, as what comes before that is different on other devices
    fn route_of(&self, path: &Path) -> Option<String> {
        let inside = path.strip_prefix(self.store.root()).ok()?.to_str()?;
        Some(routes::of(
            std::iter::once("notes").chain(inside.split('/')),
        ))
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let place = match parts[..] {
            [] | ["folders"] => Place::All,
            ["deleted"] => Place::Deleted,
            ["notes", ref inside @ ..] => {
                let inside = inside.join("/");
                // Only one that we know, wherever that leads
                let path = self.store.root().join(&inside);
                if let Some(note) = self.store.note(&path) {
                    let is_deleted = note.is_deleted();
                    self.make_room_for(&path, is_deleted);
                    return self.choose(path);
                }
                match self.store.folders.contains(&inside) {
                    true => Place::Folder(inside),
                    // There is nothing at the left for these if there are no folders.
                    false if inside.is_empty() && self.store.folders.is_empty() => Place::All,
                    false if inside.is_empty() => Place::Folder(inside),
                    false => return false,
                }
            }
            _ => return false,
        };
        self.end_search();
        self.go(place);
        if parts == ["folders"] {
            self.step = Step::Folders;
            self.draw();
        }
        true
    }

    /// Whether a route leads to a note
    fn leads_to_note(&self, route: &str) -> bool {
        let parts = routes::parts(route).unwrap_or_default();
        let Some(("notes", inside)) = parts.split_first().map(|(f, r)| (f.as_str(), r)) else {
            return false;
        };
        let path = self.store.root().join(inside.join("/"));
        self.store.note(&path).is_some()
    }

    /// Have a note in the list, which can be of another folder now.
    fn make_room_for(&mut self, path: &Path, is_deleted: bool) {
        let mut shown = self.shown.iter();
        if shown.any(|i| self.store.notes[*i].path == path) {
            return;
        }
        self.end_search();
        self.place = match is_deleted {
            true => Place::Deleted,
            false => Place::All,
        };
        self.arrange();
    }

    /// Look for something else, or for nothing.
    fn search(&mut self, text: &str) {
        self.query = Query::new(text);
        self.step = Step::List;
        self.arrange();
        self.draw();
    }

    fn end_search(&mut self) {
        if !self.query.is_empty() {
            self.query = Query::default();
            self.finder += 1;
        }
    }

    // -- The note that is open --------------------------------------------------

    /// Show what is in a file, instead of what was there, which has to be saved already.
    fn load(&mut self, path: Option<PathBuf>) {
        self.open = None;
        self.is_linking = false;
        self.format = Format::default();
        let Some(path) = path else { return };
        let Some(note) = self.store.note(&path) else {
            return;
        };
        let (is_strange, is_deleted) = (note.is_strange, note.is_deleted());
        let text = match is_strange {
            true => String::new(),
            false => match std::fs::read_to_string(&path) {
                Ok(text) => text,
                Err(e) => return self.tell(tr!("The note couldn’t be opened"), &e.to_string()),
            },
        };
        let content = Content::read(&text);
        self.open = Some(Open {
            path,
            title: note::title(&content.rich),
            first: content.rich.clone(),
            content,
            base: text,
            number: self.number(),
            due: None,
            since: None,
            is_new: false,
            is_locked: is_strange || is_deleted,
            is_strange,
        });
    }

    /// Open another one. Returns whether what was there could be saved.
    fn choose(&mut self, path: PathBuf) -> bool {
        self.renaming = None;
        if self.open.as_ref().is_none_or(|o| o.path != path) {
            if !self.leave() {
                return false;
            }
            self.load(Some(path));
        }
        self.step = Step::Note;
        self.draw();
        true
    }

    /// Someone has typed something.
    fn typed(&mut self, props: &[Prop]) {
        let Some(open) = self.open.as_mut().filter(|o| !o.is_locked) else {
            return;
        };
        let text = |name| get(props, name).unwrap_or_default();
        let rich = Rich::from_field(text("value"), text("spans"), text("paragraphs"));
        if rich == open.content.rich {
            return;
        }
        open.content.rich = rich;
        let now = Instant::now();
        let since = *open.since.get_or_insert(now);
        open.due = Some((now + PAUSE).min(since + LONGEST));
        if text("value").len() > MOST_KEPT {
            return self.page(|page| page.remove("state", "draft"));
        }
        // If this crashes, the next one gets it.
        let draft = [
            val("path", open.path.to_string_lossy()),
            val("base", store::hash(&open.base)),
            val("text", open.content.write()),
        ];
        self.page(|page| page.put("state", "draft", &draft));
    }

    /// Returns whether everything is saved now.
    fn save(&mut self) -> bool {
        let Some(open) = self.open.as_mut().filter(|o| o.due.is_some()) else {
            return true;
        };
        let text = open.content.write();
        match self.store.save(&open.path, &open.base, &text) {
            Ok(saved) => {
                open.base = text;
                open.due = None;
                open.since = None;
                self.page(|page| page.remove("state", "draft"));
                if let Saved::Beside(path) = saved {
                    self.open.as_mut().expect("it was saved").path = path;
                    self.tell_beside();
                }
                self.look();
                self.draw();
                true
            }
            Err(e) => {
                open.due = Some(Instant::now() + RETRY);
                self.tell(tr!("The note couldn’t be saved"), &e.to_string());
                false
            }
        }
    }

    fn tell_beside(&self) {
        self.tell(
            tr!("This note was also changed elsewhere"),
            tr!("Both versions were kept as separate notes."),
        );
    }

    /// Save the note, and be done with it. Returns whether that worked.
    fn leave(&mut self) -> bool {
        if !self.save() {
            return false;
        }
        let Some(open) = self.open.take() else {
            return true;
        };
        self.is_linking = false;
        if open.is_locked {
            return true;
        }
        let result = match open.is_new && open.content.rich.is_empty() {
            true => self.store.remove_empty(&open.path),
            false => {
                let title = note::title(&open.content.rich);
                let new = self.store.rename(&open.path, &open.title, &title);
                new.map(|_| ())
            }
        };
        if let Err(e) = result {
            tracing::warn!("can't rename {}: {e}", open.path.display());
        }
        self.look();
        true
    }

    /// Others have changed something, or we have.
    fn changed(&mut self) {
        if !self.look() {
            return;
        }
        if let Some(open) = &self.open {
            // What someone is typing goes on, and is saved next to it.
            let is_ours = open.due.is_some();
            let path = open.path.clone();
            match std::fs::read_to_string(&path) {
                Ok(text) if !is_ours && text != open.base => self.load(Some(path)),
                Err(e) if !is_ours && e.kind() == io::ErrorKind::NotFound => {
                    self.load(None);
                    self.step = Step::List;
                }
                _ => {}
            }
        }
        self.draw();
    }

    /// What was typed before a crash
    fn recover(&mut self, props: &[Prop]) {
        let text = |name| get(props, name).unwrap_or_default();
        let path = PathBuf::from(text("path"));
        let saved = self.store.recover(&path, text("base"), text("text"));
        let path = match saved {
            Ok(Saved::Done) => path,
            Ok(Saved::Beside(path)) => {
                self.tell_beside();
                path
            }
            Err(e) if e.kind() == io::ErrorKind::InvalidInput => {
                tracing::warn!("can't save {} again: {e}", path.display());
                return self.page(|page| page.remove("state", "draft"));
            }
            // Such as a disk that is full. It is tried again later, and the draft stays until then.
            Err(e) => {
                self.tell(tr!("The note couldn’t be saved"), &e.to_string());
                self.look();
                self.load(Some(path));
                if let Some(open) = &mut self.open {
                    if store::hash(&open.base) != text("base") {
                        // Others have changed it, so this goes beside it.
                        open.base.clear();
                    }
                    open.content = Content::read(text("text"));
                    open.first = open.content.rich.clone();
                    open.title = note::title(&open.first);
                    let now = Instant::now();
                    (open.due, open.since) = (Some(now + RETRY), Some(now));
                }
                return self.draw();
            }
        };
        self.page(|page| page.remove("state", "draft"));
        self.look();
        self.load(Some(path));
        self.draw();
    }

    // -- What one can do with notes ---------------------------------------------

    /// Look at the files again after something was done, and open one of them.
    fn done(&mut self, path: Option<PathBuf>) {
        self.look();
        self.load(path);
        self.draw();
    }

    fn add(&mut self, seat: &str) {
        if !self.leave() {
            return;
        }
        self.end_search();
        if self.place == Place::Deleted {
            self.place = Place::All;
        }
        match self.store.create(&self.folder(), "", "") {
            Ok(path) => {
                self.step = Step::Note;
                self.look();
                self.load(Some(path));
                if let Some(open) = &mut self.open {
                    open.is_new = true;
                    let style = format!("0 {}", self.settings.get("begin-with"));
                    open.first = Rich::from_field("", "", &style);
                    open.content.rich = open.first.clone();
                }
                self.draw();
                self.write_in(seat);
            }
            Err(e) => {
                self.tell(tr!("The note couldn’t be created"), &e.to_string());
                self.draw();
            }
        }
    }

    /// Where new notes go
    fn folder(&self) -> String {
        match &self.place {
            Place::Folder(folder) => folder.clone(),
            _ => {
                let usual = self.settings.get("folder");
                // It may be gone.
                let mut folders = self.store.folders.iter();
                folders.find(|f| *f == usual).cloned().unwrap_or_default()
            }
        }
    }

    fn show_settings(&mut self, seat: &str) {
        if !self.is_open {
            // Nobody has looked at the files yet.
            self.look();
        }
        let targets = self.targets();
        let folders = targets.iter().filter(|(folder, _)| !folder.is_empty());
        let folders = folders.map(|(folder, label)| (&**folder, &**label));
        self.settings.offer("folder", folders, &self.out);
        self.settings.show(seat, &self.out);
    }

    /// Give the focus to the text.
    fn write_in(&self, seat: &str) {
        if let Some(open) = self.open.as_ref().filter(|o| !o.is_locked) {
            let field = format!("text-{}", open.number);
            self.page(|page| page.focus(&field, seat));
        }
    }

    /// Do something with a note that then isn't where it was, and open the next one.
    fn take_out(&mut self, path: &Path, act: impl FnOnce(&Store, &Path) -> io::Result<()>) -> bool {
        // It may be another one, such as if it was dragged.
        let is_open = self.open.as_ref().is_some_and(|o| o.path == path);
        if !self.save() {
            return false;
        }
        let at = self.at();
        // If others have changed it, too, ours is in another file now.
        let open = self.open.as_ref().filter(|_| is_open);
        let path = open.map_or_else(|| path.to_owned(), |o| o.path.clone());
        if let Err(e) = act(&self.store, &path) {
            self.tell(tr!("The action couldn’t be completed"), &e.to_string());
            self.look();
            self.draw();
            return false;
        }
        self.look();
        if is_open {
            let last = self.shown.len().saturating_sub(1);
            self.load(at.and_then(|at| self.path_at(at.min(last))));
            if self.is_stepping() {
                self.step = Step::List;
            }
        }
        self.draw();
        true
    }

    fn delete(&mut self, path: &Path) {
        let is_deleted = self.store.note(path).is_some_and(|n| n.is_deleted());
        if is_deleted {
            self.sure = Some(Sure::One(path.to_owned()));
            return self.page(|page| draw::ask(tr!("Permanently delete this note?"), page));
        }
        let open = self.open.as_ref().filter(|o| o.path == path);
        if open.is_some_and(|o| o.is_new && o.content.rich.is_empty()) {
            // There is nothing that anyone could miss.
            self.take_out(path, |store, path| store.remove_empty(path));
            return;
        }
        let now = self.now.timestamp();
        let mut place = None;
        self.take_out(path, |store, path| {
            place = Some(store.delete(path, now)?);
            Ok(())
        });
        if let Some(place) = place {
            self.deleted.push(vec![place]);
            self.draw();
        }
    }

    /// The answer to whether something should be deleted for good
    fn answered(&mut self, is_sure: bool) {
        self.page(|page| page.remove("alert", "ask"));
        let Some(sure) = self.sure.take().filter(|_| is_sure) else {
            return;
        };
        match sure {
            Sure::One(path) => {
                self.take_out(&path, |store, path| store.remove(path));
            }
            Sure::All => {
                let notes = self.store.notes.iter().filter(|n| n.is_deleted());
                let failed = notes.filter_map(|n| self.store.remove(&n.path).err());
                if let Some(e) = failed.collect::<Vec<_>>().first() {
                    self.tell(tr!("Some notes couldn’t be deleted"), &e.to_string());
                }
                let is_gone = self.open.as_ref().is_some_and(|o| !o.path.exists());
                self.look();
                if is_gone {
                    self.load(self.path_at(0));
                }
                self.draw();
            }
        }
    }

    fn undo(&mut self) {
        let Some(paths) = self.deleted.pop() else {
            return;
        };
        if !self.leave() {
            return;
        }
        let mut last = None;
        for path in paths.iter().filter(|p| p.exists()) {
            match self.store.restore(path) {
                Ok(path) => last = Some(path),
                Err(e) => self.tell(tr!("A note couldn’t be put back"), &e.to_string()),
            }
        }
        self.end_search();
        self.look();
        if self.place == Place::Deleted {
            self.place = Place::All;
        }
        self.arrange();
        self.load(last.or_else(|| self.path_at(0)));
        if self.open.is_some() && self.at().is_none() {
            self.place = Place::All;
            self.arrange();
        }
        self.draw();
    }

    fn move_to(&mut self, path: &Path, folder: &str) {
        let mut place = None;
        let is_open = self.open.as_ref().is_some_and(|o| o.path == path);
        let is_moved = self.take_out(path, |store, path| {
            place = Some(store.move_to(path, folder)?);
            Ok(())
        });
        // Where all are shown, it is still there, and goes on being open.
        if is_moved && is_open && self.place == Place::All {
            self.load(place);
            self.draw();
        }
    }

    fn pin(&mut self) {
        if !self.save() {
            return;
        }
        let Some(open) = self.open.as_ref().filter(|o| !o.is_locked) else {
            return;
        };
        let (path, is_pinned) = (open.path.clone(), open.content.front.is_pinned());
        let result = self.store.set_pinned(&path, !is_pinned);
        let result = result.and_then(|()| std::fs::read_to_string(&path));
        match result {
            Ok(text) => {
                let new = Content::read(&text);
                if open.content.rich.value() != new.rich.value() {
                    // Others have changed it, too, and we haven't heard of that yet.
                    self.load(Some(path));
                } else if let Some(open) = &mut self.open {
                    // The text field stays as it is.
                    open.content.front = new.front;
                    open.base = text;
                }
            }
            Err(e) => self.tell(tr!("The action couldn’t be completed"), &e.to_string()),
        }
        self.look();
        self.draw();
    }

    fn duplicate(&mut self) {
        if !self.save() {
            return;
        }
        let Some(open) = self.open.as_ref().filter(|o| !o.is_locked) else {
            return;
        };
        match self.store.duplicate(&open.path) {
            Ok(path) if self.leave() => self.done(Some(path)),
            Ok(_) => {}
            Err(e) => self.tell(tr!("The action couldn’t be completed"), &e.to_string()),
        }
    }

    // -- Folders ----------------------------------------------------------------

    fn add_folder(&mut self, seat: &str) {
        match self.store.add_folder() {
            Ok(folder) => {
                self.look();
                self.rename_folder(folder, seat);
            }
            Err(e) => self.tell(tr!("The folder couldn’t be created"), &e.to_string()),
        }
    }

    /// Let someone write its name.
    fn rename_folder(&mut self, folder: String, seat: &str) {
        self.renaming = Some(folder);
        if self.is_stepping() {
            self.step = Step::Folders;
        }
        self.draw();
        let mut select = vec![val("by", "all")];
        select.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| {
            page.focus("folder-name", seat);
            page.message("select", "folder-name", &select);
        });
    }

    fn folder_named(&mut self, name: &str) {
        let Some(old) = self.renaming.take() else {
            return;
        };
        if self.save() {
            match self.store.rename_folder(&old, name) {
                Ok(new) => self.folder_moved(&old, &new),
                Err(e) => self.tell(tr!("The folder couldn’t be renamed"), &e.to_string()),
            }
        }
        self.look();
        self.draw();
    }

    /// What is open can be in that folder.
    fn folder_moved(&mut self, old: &str, new: &str) {
        let moved = |folder: &str| -> Option<String> {
            let rest = folder.strip_prefix(old)?;
            (rest.is_empty() || rest.starts_with('/')).then(|| format!("{new}{rest}"))
        };
        if let Place::Folder(folder) = &self.place
            && let Some(folder) = moved(folder)
        {
            self.place = Place::Folder(folder);
        }
        let root = self.store.root().to_owned();
        if let Some(open) = &mut self.open
            && let Ok(rest) = open.path.strip_prefix(root.join(old))
        {
            open.path = root.join(new).join(rest);
        }
    }

    fn delete_folder(&mut self, folder: &str) {
        if !self.leave() {
            return;
        }
        match self.store.delete_folder(folder, self.now.timestamp()) {
            Ok(notes) if notes.is_empty() => {}
            Ok(notes) => self.deleted.push(notes),
            Err(e) => self.tell(tr!("The folder couldn’t be deleted"), &e.to_string()),
        }
        self.look();
        self.load(self.path_at(0));
        self.draw();
    }

    // -- Files of others --------------------------------------------------------

    fn import(&mut self, paths: &[PathBuf], folder: &str) {
        if paths.is_empty() || !self.leave() {
            return;
        }
        let mut last = None;
        for path in paths {
            // It is one of ours.
            if self.store.note(path).is_some() {
                last = Some(path.clone());
                continue;
            }
            match self.import_one(path, folder) {
                Ok(path) => last = Some(path),
                Err(e) => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    self.tell(&tr!("“{name}” couldn’t be opened", name), &e.to_string());
                }
            }
        }
        self.end_search();
        self.look();
        if last.is_some() {
            self.step = Step::Note;
        }
        self.load(last.or_else(|| self.path_at(0)));
        if self.open.is_some() && self.at().is_none() {
            self.place = Place::All;
            self.arrange();
        }
        self.draw();
    }

    fn import_one(&self, path: &Path, folder: &str) -> io::Result<PathBuf> {
        let data = byo::memory::read(&path.to_string_lossy(), LARGEST)?;
        let text = String::from_utf8(data)
            .map_err(|_| io::Error::other(tr!("This isn’t a text file.")))?;
        let end = path.extension().unwrap_or_default().to_string_lossy();
        let is_markdown = ["md", "markdown"]
            .iter()
            .any(|k| end.eq_ignore_ascii_case(k));
        let mut content = Content::read(if is_markdown { &text } else { "" });
        if !is_markdown {
            content.rich = Rich::plain(&text);
        }
        // Nobody here has deleted it.
        content.front.set_restored();
        let title = match note::title(&content.rich) {
            title if title.is_empty() => {
                let name = path.file_stem().unwrap_or_default();
                name.to_string_lossy().into_owned()
            }
            title => title,
        };
        self.store.create(folder, &title, &content.write())
    }

    /// Someone shares something with us, which is a new note. Returns whether there is one.
    fn receive(&mut self, props: &[Prop]) -> bool {
        self.show();
        let text = |name| get(props, name).unwrap_or_default().trim();
        let paths: Vec<_> = text("paths").lines().map(PathBuf::from).collect();
        self.import(&paths, &self.folder());
        let (title, body) = (text("title"), text("text"));
        // Many texts begin with their title.
        let title = if body.starts_with(title) { "" } else { title };
        let parts = [title, body, text("url")];
        let parts: Vec<_> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            return !paths.is_empty();
        }
        if !self.leave() {
            return false;
        }
        self.end_search();
        if self.place == Place::Deleted {
            self.place = Place::All;
        }
        let mut content = Content::read("");
        content.rich = Rich::plain(&parts.join("\n\n"));
        let title = note::title(&content.rich);
        match self.store.create(&self.folder(), &title, &content.write()) {
            Ok(path) => {
                self.step = Step::Note;
                self.done(Some(path));
                true
            }
            Err(e) => {
                self.tell(tr!("The note couldn’t be created"), &e.to_string());
                self.draw();
                false
            }
        }
    }

    fn share(&self, seat: &str) {
        let Some(open) = &self.open else { return };
        let mut props = vec![
            val("parent", "w"),
            val("title", note::title(&open.content.rich)),
            val("text", open.content.rich.to_plain()),
        ];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| page.put("share", "share", &props));
    }

    fn ask_export(&mut self, is_plain: bool) {
        let Some(open) = &self.open else { return };
        let end = if is_plain { "txt" } else { "md" };
        let name = names::of_title(&note::title(&open.content.rich));
        let props = [
            val("mode", "save"),
            val("title", tr!("Export Note")),
            val("name", format!("{name}.{end}")),
            val("parent", "w"),
            val("accept", tr!("Export")),
        ];
        self.exports_plain = is_plain;
        self.page(|page| page.put("file-dialog", "export", &props));
    }

    fn export(&self, path: &str) {
        let Some(open) = &self.open else { return };
        let text = match self.exports_plain {
            true => open.content.rich.to_plain(),
            false => {
                let mut content = open.content.clone();
                content.front.set_pinned(false);
                content.front.set_restored();
                content.write()
            }
        };
        if let Err(e) = byo_kit::files::write(Path::new(path), &text) {
            self.tell(tr!("The note couldn’t be exported"), &e.to_string());
        }
    }

    // -- Dragging ---------------------------------------------------------------

    fn start_drag(&mut self, at: usize, seat: &str) {
        let Some(path) = self.path_at(at) else { return };
        let is_open = self.open.as_ref().is_some_and(|o| o.path == path);
        if is_open && !self.save() {
            return;
        }
        // Saving may have changed where it is.
        let path = match &self.open {
            Some(open) if is_open => open.path.clone(),
            _ => path,
        };
        let title = self.store.note(&path).map(draw::title_of);
        let title = title.unwrap_or_default().to_owned();
        let id = format!("drag{}", self.number());
        self.page(|page| draw::dragged(&id, &title, seat, page));
        self.drags.add(id, path);
    }

    /// The note, if it is one that is dragged
    fn own_drag(&self, props: &[Prop]) -> Option<PathBuf> {
        self.drags.get(get(props, "drag")?, &self.client).cloned()
    }

    /// The row that something would be dropped on
    fn row_at(&self, props: &[Prop]) -> Option<(usize, Row)> {
        let at = index_of(get(props, "target")?, "folder-")?;
        Some((at, self.rows().into_iter().nth(at)?))
    }

    fn dragged_over(&mut self, props: &[Prop]) -> bool {
        let row = self.row_at(props);
        let own = self.own_drag(props);
        let types = get(props, "types").unwrap_or_default();
        let has_files = types.split(',').any(|t| t.trim() == LIST);
        let is_right = |row: &Row| match (&own, &row.place) {
            (Some(_), Place::All) => false,
            (Some(path), Place::Deleted) => self.store.note(path).is_some_and(|n| !n.is_deleted()),
            (Some(path), Place::Folder(folder)) => {
                self.store.note(path).is_some_and(|n| n.folder != *folder)
            }
            (None, place) => has_files && *place != Place::Deleted,
        };
        let over = row.filter(|(_, row)| is_right(row)).map(|(at, _)| at);
        self.action = over.map(|_| if own.is_some() { "move" } else { "copy" });
        if self.over != over {
            self.over = over;
            self.draw();
        }
        over.is_some()
    }

    fn drop(&mut self, props: &[Prop]) {
        let is_right = self.dragged_over(props);
        self.action = None;
        self.over = None;
        let row = self.row_at(props).filter(|_| is_right);
        let Some((_, row)) = row else {
            return self.draw();
        };
        let folder = match &row.place {
            Place::Folder(folder) => folder.clone(),
            _ => String::new(),
        };
        if let Some(path) = self.own_drag(props) {
            self.end_drag(get(props, "drag").unwrap_or_default());
            match row.place {
                Place::Deleted => self.delete(&path),
                _ => self.move_to(&path, &folder),
            }
        } else if let Some(drag) = get(props, "drag") {
            let seq = self.number();
            let wanted = [val("type", LIST)];
            self.out.batch(|em| em.request("paste", seq, drag, &wanted));
            self.dropped.insert(seq, (drag.to_owned(), folder));
        }
        self.draw();
    }

    fn end_drag(&mut self, id: &str) {
        if let Some((id, _)) = self.drags.remove(id, &self.client) {
            self.page(|page| page.remove("drag", &id));
        }
    }

    /// The files that someone has dropped here
    fn take_dropped(&mut self, seq: u64, props: &[Prop]) {
        let Some((drag, folder)) = self.dropped.remove(&seq) else {
            return;
        };
        let list = match (get(props, "text"), get(props, "path")) {
            (Some(text), _) => text.to_owned(),
            (_, Some(path)) => match byo::memory::read(path, LARGEST) {
                Ok(data) => String::from_utf8_lossy(&data).into_owned(),
                Err(e) => {
                    tracing::warn!("can't read what was dropped: {e}");
                    String::new()
                }
            },
            _ => String::new(),
        };
        let paths = byo_kit::uri::to_paths(&list);
        let done = (!paths.is_empty()).then(|| val("action", "copy"));
        self.page(|page| page.message("dropped", &drag, done.as_slice()));
        self.import(&paths, &folder);
    }

    /// What is in a note that is dragged to another program
    fn give(&self, target: &str, props: &[Prop]) -> Vec<Prop> {
        let own = self.drags.get(target, &self.client);
        let text = own.and_then(|path| std::fs::read_to_string(path).ok());
        let Some(text) = text else {
            return vec![val("error", "failed")];
        };
        let wanted = get(props, "type").unwrap_or("*/*");
        let Some(kind) = byo::mime::choose(&draw::TYPES, wanted) else {
            return vec![val("error", "no-such-type")];
        };
        let content = Content::read(&text);
        let text = match kind == draw::TYPES[0] {
            true => content.text(),
            false => content.rich.to_plain(),
        };
        vec![val("type", kind), val("text", text)]
    }

    // -- What people do ---------------------------------------------------------

    /// Something from the menu or the toolbar. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        let path = self.open.as_ref().map(|o| o.path.clone());
        if let Some((_, prop, value)) = FORMATS.iter().find(|(n, ..)| *n == name) {
            let is_done = self.format(prop, value, seat);
            if name == "unlink" && self.is_linking {
                self.end_link();
            }
            return is_done;
        }
        if let Some(to) = name.strip_prefix("to-") {
            let targets = self.targets();
            let to = to.parse().ok().and_then(|i: usize| targets.get(i));
            let (Some((folder, _)), Some(path)) = (to, path) else {
                return false;
            };
            self.move_to(&path, folder);
            return true;
        }
        match name {
            "new" => self.add(seat),
            "folder" => self.add_folder(seat),
            "import" => {
                let props = [
                    val("mode", "open"),
                    val("title", tr!("Import Notes")),
                    val(
                        "filters",
                        format!("{}:*.md *.markdown *.txt;{}:*", tr!("Text"), tr!("All")),
                    ),
                    val("parent", "w"),
                    flag("multiple"),
                ];
                self.page(|page| page.put("file-dialog", "import", &props));
            }
            "export-md" => self.ask_export(false),
            "export-txt" => self.ask_export(true),
            "share" => self.share(seat),
            "close" => return self.close(),
            "undo" => self.undo(),
            "duplicate" => self.duplicate(),
            "delete" => match path {
                Some(path) => self.delete(&path),
                None => return false,
            },
            "restore" => match path {
                Some(path) => {
                    self.take_out(&path, |store, path| store.restore(path).map(|_| ()));
                }
                None => return false,
            },
            "empty" => {
                self.sure = Some(Sure::All);
                self.page(|page| {
                    draw::ask(
                        tr!("Permanently delete all notes in “Recently Deleted”?"),
                        page,
                    )
                });
            }
            "find" => {
                if self.is_narrow() && self.step != Step::List {
                    // It is above the list there.
                    self.step = Step::List;
                    self.draw();
                }
                let field = format!("find-{}", self.finder);
                self.page(|page| page.focus(&field, seat));
            }
            "pin" => self.pin(),
            "styles" => self.page(|page| draw::styles_menu(&self.format, seat, page)),
            "link" => {
                if self.open.as_ref().is_none_or(|o| o.is_locked) {
                    return false;
                }
                self.is_linking = true;
                self.link.clone_from(&self.format.link);
                self.draw();
                self.page(|page| page.focus("link-field", seat));
            }
            "link-set" => return self.set_link(seat),
            "link-cancel" => self.end_link(),
            "sort-changed" | "sort-title" => {
                self.sorts_by_title = name == "sort-title";
                self.settings.set("sort", &name["sort-".len()..], &self.out);
                self.arrange();
                self.draw();
            }
            "settings" => self.show_settings(seat),
            "folders" => {
                self.step = Step::Folders;
                self.draw();
            }
            "folder-rename" => {
                let Some(folder) = self.menu.clone() else {
                    return false;
                };
                self.rename_folder(folder, seat);
            }
            "folder-delete" => {
                let Some(folder) = self.menu.clone() else {
                    return false;
                };
                self.delete_folder(&folder);
            }
            "toolbar" => {
                let props = [val("seat", seat)];
                self.page(|page| page.message("customize", "bar-top", &props));
            }
            "full" => {
                let is_full = self.is_full;
                self.page(|page| page.toggle_full("w", is_full));
            }
            _ => return false,
        }
        true
    }

    /// The text field does this with what is selected in it.
    fn format(&mut self, prop: &str, value: &str, seat: &str) -> bool {
        let Some(open) = self.open.as_ref().filter(|o| !o.is_locked) else {
            return false;
        };
        let mut props = vec![val(prop, value)];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        let field = format!("text-{}", open.number);
        self.page(|page| page.message("format", &field, &props));
        true
    }

    fn set_link(&mut self, seat: &str) -> bool {
        let link = self.link.trim();
        let is_bare = link.contains('.') && !link.contains([':', ' ']);
        let link = match is_bare && !link.starts_with(['/', '.', '#']) {
            true => format!("https://{link}"),
            false => link.to_owned(),
        };
        // The text still has the focus below that of the card.
        let is_done = self.format("link", &link, seat);
        self.end_link();
        is_done
    }

    fn end_link(&mut self) {
        self.is_linking = false;
        self.draw();
    }

    /// Returns whether it is closed, which it isn't if something would be lost.
    fn close(&mut self) -> bool {
        if !self.leave() {
            return false;
        }
        self.settings.close(&self.out);
        self.is_open = false;
        let mut doing = std::mem::take(&mut self.drawn.doing);
        self.page(|page| {
            doing.end(page);
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
        true
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let at = |name| number(props, name).unwrap_or(0.0).max(0.0) as usize;
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, .. } => {
                if key == "sort" {
                    self.sorts_by_title = self.settings.get("sort") == "title";
                    self.arrange();
                    self.draw();
                }
                return true;
            }
        }
        match (id, kind) {
            ("main", "activate") => self.show(),
            ("main", "open") => {
                self.show();
                let paths = get(props, "paths").unwrap_or_default().lines();
                let paths: Vec<_> = paths.map(PathBuf::from).collect();
                self.import(&paths, &self.folder());
                if let Some(url) = get(props, "url") {
                    return routes::in_url(url, SCHEME).is_some_and(|route| self.go_to(route));
                }
            }
            ("nav", "navigate") => return self.go_to(get(props, "route").unwrap_or_default()),
            ("main", "share") => return self.receive(props),
            ("main", "continue") => {
                // If the notes aren't the same here, there may be another way.
                let route = get(props, "state").unwrap_or_default();
                if !self.leads_to_note(route) {
                    return false;
                }
                self.show();
                return self.go_to(route);
            }
            ("main", "quit") => return self.close(),
            ("main", "action") if get(props, "name") == Some("settings") => {
                self.show_settings(seat);
            }
            ("trouble", "close") => self.page(|page| page.remove("notification", "trouble")),
            ("w", "close") => {
                self.close();
            }
            ("w", "configure") => {
                byo_kit::device::configured("w", props);
                self.is_full = get(props, "mode") == Some("fullscreen");
                self.page(|page| page.resize("w", props));
            }
            ("w", "activate") => match &self.open {
                // On a phone, that would bring up the keyboard.
                Some(open)
                    if !open.is_locked && self.shows_note() && !byo_kit::device::is_phone("w") =>
                {
                    self.write_in(seat);
                }
                _ => self.page(|page| page.focus("notes", seat)),
            },
            ("body", "keydown") => return self.key(props, seat),
            ("split", "back") => return self.act("folders", seat),
            ("body", "resize") => {
                let was_narrow = self.is_narrow();
                self.width = number(props, "width").unwrap_or(0.0);
                if was_narrow != self.is_narrow() && !self.query.is_empty() {
                    // There is another field for it now, which is empty.
                    self.end_search();
                    self.arrange();
                }
                self.draw();
            }
            ("nav", "back") => {
                self.step = Step::List;
                self.draw();
            }
            ("folders", "range") => {
                self.folder_range = (at("first"), at("last") + 1);
                self.draw();
            }
            ("notes", "range") => {
                self.note_range = (at("first"), at("last") + 1);
                self.draw();
            }
            ("folders", "select") => {
                let row = self.rows().into_iter().nth(at("selected"));
                match row.filter(|_| !value_is_empty(props, "selected")) {
                    Some(row) => self.go(row.place),
                    // There always is one.
                    None => self.reselect(),
                }
            }
            ("notes", "select") => {
                let path = get(props, "selected").and_then(|s| s.parse().ok());
                let path = path.and_then(|i| self.path_at(i));
                if path.is_none_or(|p| !self.choose(p)) {
                    self.reselect();
                }
            }
            ("notes", "open") => {
                self.step = Step::Note;
                self.draw();
                self.write_in(seat);
            }
            ("folders", "open") => self.page(|page| page.focus("notes", seat)),
            // Someone has swiped it.
            ("notes", "press") => match self.path_at(at("index")) {
                Some(path) if get(props, "action") == Some("delete") => self.delete(&path),
                _ => return false,
            },
            ("notes", "dragstart") => self.start_drag(at("index"), seat),
            ("folders-box", "dragover") => return self.dragged_over(props),
            ("folders-box", "dragleave") => {
                self.over = None;
                self.draw();
            }
            ("folders-box", "drop") => self.drop(props),
            ("folders-box", "pointerdown") => {
                if get(props, "button") != Some("2") {
                    return false;
                }
                let Some((_, row)) = self.row_at(props) else {
                    return false;
                };
                self.menu = match &row.place {
                    Place::Folder(folder) => Some(folder.clone()).filter(|f| !f.is_empty()),
                    _ => None,
                };
                self.page(|page| draw::folder_menu(&row, props, page));
            }
            ("notes-box", "pointerdown") => {
                let target = get(props, "target").unwrap_or_default();
                if get(props, "button") != Some("2") || index_of(target, "note-").is_none() {
                    return false;
                }
                let mut page = Page::new(());
                draw::note_menu(self, props, &mut page);
                page.send(&self.out);
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("ask", "press") => self.answered(Answer::of(props).button == "delete"),
            ("import" | "export", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                let paths = get(props, "paths").unwrap_or_default().lines();
                let paths: Vec<_> = paths.map(PathBuf::from).collect();
                match (id, paths.first()) {
                    (_, None) => {}
                    ("import", _) => self.import(&paths, &self.folder()),
                    (_, Some(path)) => self.export(&path.to_string_lossy()),
                }
            }
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("folder-name", "change") => self.folder_named(value),
            ("link-field", "input" | "change") => {
                value.clone_into(&mut self.link);
                if kind == "change" && has(props, "entered") {
                    return self.set_link(seat);
                }
            }
            (_, "dragend") if self.drags.get(id, &self.client).is_some() => {
                // Whoever has taken it says so later.
                if get(props, "action").is_none_or(str::is_empty) {
                    self.end_drag(id);
                }
            }
            _ if id.starts_with("find-") && kind == "input" => self.search(value),
            _ if id.starts_with("text-") => {
                let number = self.open.as_ref().map(|o| o.number);
                if index_of(id, "text-").map(|n| n as u64) != number {
                    return false;
                }
                match kind {
                    "input" => self.typed(props),
                    "format" => self.formatted(props),
                    _ => return false,
                }
            }
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "menu" | "pop", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                _ => return false,
            },
        }
        true
    }

    fn formatted(&mut self, props: &[Prop]) {
        let styles = FORMATS.iter().filter(|(_, prop, _)| *prop == "style");
        let styles = styles.filter(|(_, _, style)| has(props, style));
        let text = |name| get(props, name).unwrap_or_default().to_owned();
        let format = Format {
            styles: styles.map(|(name, ..)| (*name).to_owned()).collect(),
            paragraph: text("paragraph"),
            link: text("link"),
        };
        if self.format != format {
            self.format = format;
            self.draw();
        }
    }

    /// Say again what is selected, as the lists have something else now.
    fn reselect(&mut self) {
        let (rows, at) = (self.rows(), self.at());
        let row = rows.iter().position(|r| r.place == self.place);
        let show = |at: Option<usize>| [val("selected", at.map_or("".into(), |i| i.to_string()))];
        self.page(|page| {
            page.message("select", "folders", &show(row));
            page.message("select", "notes", &show(at));
        });
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let target = get(props, "target").unwrap_or_default();
        let target = target.rsplit(':').next().unwrap_or_default();
        let is_finding = target.starts_with("find-");
        let is_in_field = is_finding
            || target.starts_with("text-")
            || matches!(target, "folder-name" | "link-field");
        let key = get(props, "key").unwrap_or_default();
        if self.renaming.is_some() && matches!(key, "Escape" | "Enter") {
            // Without another name, the field doesn't say that someone is done.
            self.renaming = None;
            self.draw();
            return true;
        }
        if self.is_linking && matches!(key, "Escape" | "Enter") {
            match key {
                "Enter" => return self.set_link(seat),
                _ => self.end_link(),
            }
            return true;
        }
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            // In a field, these are about its text.
            let is_about_text = is_in_field && matches!(name, "delete" | "undo");
            return !is_about_text && self.act(name, seat);
        }
        match key {
            "Delete" | "Backspace" if !is_in_field => return self.act("delete", seat),
            "Enter" | "ArrowDown" if is_finding => self.page(|page| page.focus("notes", seat)),
            "Escape" if is_finding && !self.query.is_empty() => {
                self.end_search();
                self.arrange();
                self.draw();
                self.page(|page| page.focus("notes", seat));
            }
            "Escape" if self.is_narrow() && self.step == Step::Note => {
                self.step = Step::List;
                self.draw();
            }
            _ => return false,
        }
        true
    }

    /// There is only space for one of the three.
    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    /// There isn't space for the folders next to the rest.
    fn is_stepping(&self) -> bool {
        self.width > 0.0 && self.width < draw::WIDE
    }

    fn shows_note(&self) -> bool {
        !self.is_narrow() || self.step == Step::Note
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            Command::Upsert { kind, id, props } if kind == "state" && id == "draft" => {
                self.recover(&props);
            }
            Command::Response { seq, props, .. } => self.take_dropped(seq, &props),
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map_or("", |t| t.as_ref());
                let answer = match kind.as_str() {
                    "paste" => self.give(target, &props),
                    _ => vec![val("error", "unhandled")],
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "dropped" => {
                let path = self.drags.get(&target, &self.client).cloned();
                self.end_drag(&target);
                if let Some(path) = path.filter(|_| get(&props, "action") == Some("move")) {
                    self.delete(&path);
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", handled.to_string())];
                answer.extend(self.action.take().map(|a| val("action", a)));
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                return self.is_open || self.settings.is_open();
            }
            _ => {}
        }
        true
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: Vec<Command>) -> bool {
        if byo_kit::formats::is_new(&commands) {
            self.draw();
        }
        commands.into_iter().all(|c| self.command(c))
    }

    /// What has to be done by now. Returns when to come back.
    fn tick(&mut self, now: Instant) -> Duration {
        let is_due = |o: &Open| o.due.is_some_and(|due| due <= now);
        if self.open.as_ref().is_some_and(is_due) {
            self.save();
        }
        if self.purged.is_none_or(|p| now.duration_since(p) >= PURGE) {
            self.purged = Some(now);
            self.purge(self.now.timestamp());
        }
        let due = self.open.as_ref().and_then(|o| o.due);
        let wait = due.map(|d| d.saturating_duration_since(now));
        // The dates in the list change, too.
        let minute = Duration::from_secs(60);
        wait.map_or(minute, |w| w.min(minute))
    }

    fn purge(&mut self, now: Timestamp) {
        if self.store.purge(now) {
            self.changed();
        }
    }
}

fn value_is_empty(props: &[Prop], name: &str) -> bool {
    get(props, name).is_none_or(str::is_empty)
}

enum Input {
    Commands(Vec<Command>),
    /// Something is different on the disk.
    Changed,
    End,
}

fn watch(root: &Path, sender: Sender<Input>) -> Option<Watch> {
    let mut watch = Watch::new(move |_| drop(sender.send(Input::Changed)))?;
    watch.tree(root);
    Some(watch)
}

/// Until its last window is closed
pub fn run(io: Io, args: Vec<String>) -> i32 {
    if args.first().is_some_and(|a| a == "--widgets") {
        return byo_kit::widgets::run(io, "notes", widgets::Widgets::default());
    }
    let (sender, inputs) = mpsc::channel();
    let store = Store::new(Store::folder());
    let _watcher = watch(store.root(), sender.clone());
    let mut notes = Notes::new(SharedOut::new(io.output), io.client, store, Zoned::now());
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)));
        });
        let _ = sender.send(Input::End);
    });
    let (wants, items): (Vec<_>, Vec<_>) = args.into_iter().partition(|a| a == "--settings");
    let (routes, files): (Vec<_>, Vec<_>) =
        (items.into_iter()).partition(|a| routes::in_url(a, SCHEME).is_some());
    match wants.is_empty() {
        true => notes.show(),
        false => notes.show_settings(""),
    }
    // Whoever starts us can write both paths and addresses.
    let files = files
        .iter()
        .flat_map(|file| match file.starts_with("file://") {
            true => uri::to_paths(file),
            false => std::path::absolute(file).into_iter().collect(),
        });
    notes.import(&files.collect::<Vec<_>>(), "");
    if let Some(route) = routes.iter().find_map(|a| routes::in_url(a, SCHEME)) {
        notes.go_to(route);
    }
    loop {
        let wait = notes.tick(Instant::now());
        let mut input = inputs.recv_timeout(wait);
        notes.now = Zoned::now();
        let mut has_changed = false;
        let mut is_over = false;
        while !is_over {
            match input {
                Ok(Input::Commands(commands)) => is_over = !notes.commands(commands),
                Ok(Input::Changed) => {
                    // Whoever synchronizes changes many at once.
                    if !std::mem::replace(&mut has_changed, true) {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
                Ok(Input::End) => is_over = true,
                Err(RecvTimeoutError::Timeout) => {
                    notes.draw();
                    break;
                }
                Err(RecvTimeoutError::Disconnected) => is_over = true,
            }
            input = match inputs.try_recv() {
                Ok(input) => Ok(input),
                Err(_) => break,
            };
        }
        if is_over {
            break;
        }
        if has_changed {
            notes.changed();
        }
    }
    // Whoever ends us doesn't always say so before.
    notes.save();
    0
}

#[cfg(test)]
mod tests;
