//! Opens, changes and saves text, plain or with styles.
//!
//! The text daemon has the field: the caret, the selection, undoing and how styles look. This is about what
//! is around it: files (`doc.rs`), how they are written (`text.rs`, `rtf.rs`), and finding something
//! (`find.rs`). Each document has a window of its own.
//!
//! The text daemon can have what someone typed after it has crashed itself, but not after this app has. So
//! what isn't saved is also in drafts, which are opened again the next time.

mod doc;
mod draw;
mod find;
mod pages;
mod rtf;
mod styles;
mod text;

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::uri;
use doc::{Document, Kind, Problem, Stamp};
use styles::{BLOCKS, Block, Content, STYLES};
use text::{Counts, Encoding, Format};

const APP: &str = "org.byo.Editor";

/// The domain of its settings
const DOMAIN: &str = "editor";

const FILTERS: &str = "Text:*.txt *.md *.rtf *.log *.csv *.json *.toml *.yaml *.yml *.xml *.ini *.conf;\
                       Rich text:*.rtf;All:*";

/// How often it looks at the files and writes drafts
const TICK: Duration = Duration::from_secs(1);

/// How many files it remembers
const RECENT: usize = 10;

/// How many of the places that were found are marked at once
const MARKED: usize = 1000;

/// In pixels
const SIZES: std::ops::RangeInclusive<i64> = 8..=48;
const SIZE: i64 = 14;

/// A list with one thing per file
const LIST: &str = "text/uri-list";

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
const MENUS: [(&str, &[Item]); 4] = [
    (
        "File",
        &[
            ("new", "New text", "Ctrl+N"),
            ("rich", "New rich text", "Ctrl+Shift+N"),
            ("open", "Open…", "Ctrl+O"),
            ("recent", "Open recent", ""),
            LINE,
            ("close", "Close", "Ctrl+W"),
            ("save", "Save", "Ctrl+S"),
            ("save-as", "Save as…", "Ctrl+Shift+S"),
            ("duplicate", "Duplicate", "Ctrl+Shift+D"),
            ("revert", "Load what is in the file…", "Ctrl+Alt+R"),
            LINE,
            ("share", "Share…", ""),
        ],
    ),
    (
        "Edit",
        &[
            // What can be done with the text is what the field says, see `DESKTOP.md`.
            ("find", "Find…", "Ctrl+F"),
            ("replace", "Find and replace…", "Ctrl+Alt+F"),
            ("find-next", "Find next", "Ctrl+G"),
            ("find-previous", "Find previous", "Ctrl+Shift+G"),
            ("line", "Go to line…", "Ctrl+L"),
        ],
    ),
    (
        "Format",
        &[
            ("bold", "Bold", "Ctrl+B"),
            ("italic", "Italic", "Ctrl+I"),
            ("underline", "Underline", "Ctrl+U"),
            ("strike", "Strikethrough", "Ctrl+Shift+X"),
            ("code", "Code", "Ctrl+E"),
            ("link", "Link…", "Ctrl+K"),
            LINE,
            ("plain", "Body", "Ctrl+Alt+0"),
            ("heading-1", "Heading 1", "Ctrl+Alt+1"),
            ("heading-2", "Heading 2", "Ctrl+Alt+2"),
            ("heading-3", "Heading 3", "Ctrl+Alt+3"),
            ("bullet", "Bulleted list", "Ctrl+Shift+8"),
            ("number", "Numbered list", "Ctrl+Shift+7"),
            ("quote", "Quote", "Ctrl+Shift+9"),
            ("code-block", "Code block", ""),
            LINE,
            ("convert", "Make rich text", "Ctrl+Shift+T"),
        ],
    ),
    (
        "View",
        &[
            ("wrap", "Wrap lines", "Ctrl+Alt+W"),
            ("mono", "Monospaced font", "Ctrl+Alt+M"),
            LINE,
            ("larger", "Larger", "Ctrl++"),
            ("smaller", "Smaller", "Ctrl+-"),
            ("usual", "Usual size", "Ctrl+0"),
            LINE,
            ("toolbar", "Customize toolbar…", ""),
            ("full", "Full screen", "F11"),
        ],
    ),
];

/// How plain text looks
#[derive(Debug, Clone, Copy, PartialEq)]
struct Settings {
    wraps: bool,
    is_mono: bool,
    size: i64,
}

/// What a window wants to know from someone
#[derive(Debug, Clone, PartialEq)]
enum Ask {
    /// It is about to be closed.
    Unsaved,
    /// The file is like this now.
    Changed(Stamp),
    /// The same, but it was only noticed when saving.
    Conflict,
    /// Something in the file would be gone.
    Loses,
    /// This character can't be written in the encoding of the file.
    Encoding(char),
    /// It will have no styles.
    Plain,
    Revert,
    Link,
    Line,
    /// What didn't work, and why
    Error(String, String),
}

/// What happens after saving
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Then {
    #[default]
    Nothing,
    Close,
}

#[derive(Default)]
struct Find {
    is_open: bool,
    is_replacing: bool,
    has_case: bool,
    text: String,
    with: String,
    /// What the fields began with
    first: (String, String),
    /// Where it began
    from: usize,
    all: Vec<(usize, usize)>,
    /// The one that is selected
    at: Option<usize>,
    /// The next one comes as soon as the text has changed.
    goes_on: bool,
    /// What the field was last told to mark
    marked: String,
}

/// How what is selected looks
#[derive(Default)]
struct Look {
    styles: u8,
    block: Block,
    link: String,
}

struct Window {
    document: Document,
    /// Counts the fields that it had. Another text gets another one, which can't undo what was before.
    round: u64,
    seat: String,
    /// In characters
    selection: (usize, usize),
    /// Line and column
    place: (usize, usize),
    counts: Counts,
    look: Look,
    find: Find,
    ask: Option<Ask>,
    /// Counts what was asked.
    asked: u64,
    /// What was typed there
    typed: String,
    then: Then,
    is_saving: bool,
    /// Where to save it, if someone has chosen another place
    target: Option<PathBuf>,
    /// What someone has agreed to
    may_lose: bool,
    may_replace: bool,
    draft: PathBuf,
    has_draft: bool,
    /// The draft has all that there is.
    is_drafted: bool,
    is_full: bool,
    /// The lines that the list wants
    range: (usize, usize),
    shown: Shown,
}

/// What was sent
#[derive(Default)]
struct Shown {
    title: Vec<Prop>,
    /// The field or list, and what can change about it
    stage: Option<(&'static str, String)>,
    look: Vec<Prop>,
    lines: Parts,
    menus: Parts,
    top: Parts,
    over: Parts,
    foot: Parts,
}

impl Window {
    fn new(document: Document, draft: PathBuf) -> Self {
        let mut window = Self {
            document,
            round: 0,
            seat: String::new(),
            selection: (0, 0),
            place: (1, 1),
            counts: Counts::default(),
            look: Look::default(),
            find: Find::default(),
            ask: None,
            asked: 0,
            typed: String::new(),
            then: Then::Nothing,
            is_saving: false,
            target: None,
            may_lose: false,
            may_replace: false,
            draft,
            has_draft: false,
            is_drafted: false,
            is_full: false,
            range: (0, 0),
            shown: Shown::default(),
        };
        window.count();
        window
    }

    fn count(&mut self) {
        self.counts = text::counts(&self.document.content.text);
    }

    /// Whether it is about this file, whichever way that is written
    fn is_of(&self, path: &Path) -> bool {
        let own = self.document.path.as_deref();
        let whole = |path: &Path| std::fs::canonicalize(path).ok();
        own.is_some_and(|own| own == path || (whole(own).is_some() && whole(own) == whole(path)))
    }

    fn stage(&self, n: u64) -> (&'static str, String) {
        match self.document.is_large() {
            true => ("list-view", format!("lines{n}-{}", self.round)),
            false => ("text-field", format!("text{n}-{}", self.round)),
        }
    }

    fn search(&mut self) {
        let text = &self.document.content.text;
        self.find.all = find::all(text, &self.find.text, self.find.has_case);
        self.find.at = self.found();
    }

    /// Whether what is selected is one of those that were found, and which
    fn found(&self) -> Option<usize> {
        self.find.all.binary_search(&self.selection).ok()
    }
}

/// Something that takes a while
struct Work {
    title: String,
    since: Instant,
    /// There is a `task` for it.
    is_shown: bool,
}

enum Done {
    Opened(PathBuf, Result<Document, String>),
    Reloaded(u64, Result<Document, String>),
    Saved(u64, PathBuf, Content, Result<Stamp, Problem>),
}

enum Input {
    Commands(Vec<Command>),
    Done(u64, Box<Done>),
    /// Nobody is there any more.
    End,
}

struct Editor {
    out: SharedOut,
    sender: Sender<Input>,
    /// The folder for drafts
    drafts: PathBuf,
    windows: BTreeMap<u64, Window>,
    /// Counts windows, work and requests.
    next: u64,
    /// The window that was used last
    front: u64,
    /// How many documents had no name yet
    unnamed: u64,
    settings: Settings,
    recent: Vec<String>,
    works: BTreeMap<u64, Work>,
    /// The `drag` that each `?paste` is for
    pasting: HashMap<u64, String>,
    is_quitting: bool,
}

fn with_seat(mut props: Vec<Prop>, seat: &str) -> Vec<Prop> {
    props.extend((!seat.is_empty()).then(|| val("seat", seat)));
    props
}

impl Editor {
    fn new(out: SharedOut, sender: Sender<Input>, drafts: PathBuf) -> Self {
        let settings = Settings {
            wraps: true,
            is_mono: true,
            size: SIZE,
        };
        out.batch(|em| {
            em.upsert("app", "main", &[val("app-id", APP)])?;
            let size = SIZE.to_string();
            let all = [
                ("wrap", "true"),
                ("monospace", "true"),
                ("font-size", &*size),
                ("recent", ""),
            ];
            for (key, default) in all {
                let props = [
                    val("domain", DOMAIN),
                    val("key", key),
                    val("default", default),
                ];
                em.upsert("setting", &format!("set-{key}"), &props)?;
            }
            Ok(())
        });
        Self {
            out,
            sender,
            drafts,
            windows: BTreeMap::new(),
            next: 0,
            front: 0,
            unnamed: 0,
            settings,
            recent: Vec::new(),
            works: BTreeMap::new(),
            pasting: HashMap::new(),
            is_quitting: false,
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn draw(&mut self, n: u64) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        let mut page = Page::new(());
        draw::window(n, window, self.settings, &self.recent, &mut page);
        page.send(&self.out);
    }

    fn draw_all(&mut self) {
        let all: Vec<u64> = self.windows.keys().copied().collect();
        all.into_iter().for_each(|n| self.draw(n));
    }

    /// Do something in a thread, as disks can be far away.
    fn work(&mut self, title: String, f: impl FnOnce() -> Done + Send + 'static) {
        let id = self.number();
        let work = Work {
            title,
            since: Instant::now(),
            is_shown: false,
        };
        self.works.insert(id, work);
        let sender = self.sender.clone();
        // Nobody listens any more if the app is about to end.
        std::thread::spawn(move || drop(sender.send(Input::Done(id, Box::new(f())))));
    }

    // -- windows ----------------------------------------------------------------------------------

    /// What was left over from the last time
    fn restore(&mut self) {
        for (path, document) in doc::read_drafts(&self.drafts.clone()) {
            let n = self.show(document);
            if let Some(window) = self.windows.get_mut(&n) {
                window.draft = path;
                window.has_draft = true;
                window.is_drafted = true;
            }
        }
    }

    fn create(&mut self, is_rich: bool) -> u64 {
        self.unnamed += 1;
        let name = match self.unnamed {
            1 => "Untitled".to_owned(),
            count => format!("Untitled {count}"),
        };
        self.show(Document::new(name, is_rich))
    }

    fn show(&mut self, document: Document) -> u64 {
        let n = self.number();
        let draft = format!("{}-{n}.draft", std::process::id());
        let window = Window::new(document, self.drafts.join(draft));
        self.windows.insert(n, window);
        self.front = n;
        self.page(|page| draw::frame(n, page));
        self.draw(n);
        n
    }

    /// Another text in the same window
    fn replace(&mut self, n: u64, document: Document) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        window.document = document;
        window.round += 1;
        window.selection = (0, 0);
        window.place = (1, 1);
        window.range = (0, 0);
        window.look = Look::default();
        window.is_drafted = false;
        window.find.marked.clear();
        window.count();
        window.search();
        self.draw(n);
        self.mark(n);
        self.focus(n);
        self.write_draft(n);
    }

    fn focus(&self, n: u64) {
        if let Some(window) = self.windows.get(&n).filter(|w| w.ask.is_none()) {
            let (_, id) = window.stage(n);
            self.page(|page| page.focus(&id, &window.seat));
        }
    }

    fn open(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            let there = self.windows.iter().find(|(_, w)| w.is_of(&path));
            if let Some((n, _)) = there {
                let id = format!("w{n}");
                self.page(|page| page.message("activate", &id, &[]));
                continue;
            }
            let title = format!("Opening “{}”", doc::name_of(&path));
            self.work(title, move || {
                let document = Document::open(&path);
                Done::Opened(path, document)
            });
        }
    }

    /// Show it in a window.
    fn put(&mut self, document: Document) {
        // An empty window that nobody has used isn't of any use then.
        let is_free = |w: &Window| w.document.is_untouched() && w.ask.is_none() && !w.is_saving;
        let free = self.windows.iter().find(|(_, w)| is_free(w));
        match free.map(|(n, _)| *n) {
            Some(n) => self.replace(n, document),
            None => {
                self.show(document);
            }
        }
    }

    /// Someone shares something with us. A text is a new one that isn't saved yet.
    fn receive(&mut self, props: &[Prop]) -> bool {
        let of = |name| get(props, name).unwrap_or_default();
        self.open(of("paths").lines().map(PathBuf::from).collect());
        let parts = [of("text"), of("url")];
        let parts: Vec<_> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            return !of("paths").is_empty();
        }
        let name = match of("title").trim() {
            "" => "Shared text".to_owned(),
            title => byo_kit::page::cut(&title.replace(['/', '\n'], " "), 80),
        };
        match Document::of_text(name, &parts.join("\n")) {
            Ok(document) => self.put(document),
            Err(_) => return false,
        }
        true
    }

    /// A file that has all of it is shared as it is, and otherwise only the text.
    fn share(&self, n: u64, seat: &str) {
        let Some(window) = self.windows.get(&n) else {
            return;
        };
        let document = &window.document;
        let mut props = vec![val("parent", format!("w{n}"))];
        match &document.path {
            Some(path) if !document.is_changed() && !document.is_gone => {
                props.push(val("paths", path.to_string_lossy()));
            }
            _ => props.extend([
                val("title", document.name.as_str()),
                val("text", document.content.text.as_str()),
            ]),
        }
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| page.put("share", &format!("share{n}"), &props));
    }

    fn opened(&mut self, path: PathBuf, result: Result<Document, String>) {
        match result {
            Ok(document) => {
                if self.windows.values().any(|w| w.is_of(&path)) {
                    return;
                }
                self.remember(&path);
                self.put(document);
            }
            Err(why) => {
                let title = format!("“{}” can’t be opened", doc::name_of(&path));
                let n = match self.windows.contains_key(&self.front) {
                    true => self.front,
                    false => self.create(false),
                };
                self.ask(n, Ask::Error(title, why));
            }
        }
    }

    /// Without asking
    fn drop_window(&mut self, n: u64) {
        let Some(mut window) = self.windows.remove(&n) else {
            return;
        };
        remove_draft(&mut window);
        let (menu, frame) = (format!("menu{n}"), format!("w{n}"));
        let sheet = window.ask.map(|_| format!("ask{n}-{}", window.asked));
        self.page(|page| {
            page.remove("menu", &menu);
            if let Some(sheet) = &sheet {
                page.remove("app-window", sheet);
            }
            page.remove("app-window", &frame);
        });
        if self.front == n {
            self.front = self.windows.keys().next_back().copied().unwrap_or(0);
        }
        if self.is_quitting {
            self.quit();
        }
    }

    fn close(&mut self, n: u64) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        if window.document.is_changed() || window.is_saving {
            window.then = Then::Close;
            // It closes by itself once it is saved.
            if !window.is_saving {
                self.ask(n, Ask::Unsaved);
            }
            return;
        }
        self.drop_window(n);
    }

    /// Close one window after the other. Those with something to save ask first.
    fn quit(&mut self) {
        self.is_quitting = true;
        let is_done = |w: &Window| !w.document.is_changed() && !w.is_saving;
        let done = self.windows.iter().find(|(_, w)| is_done(w));
        if let Some(n) = done.map(|(n, _)| *n) {
            return self.drop_window(n);
        }
        if let Some(n) = self.windows.keys().next().copied() {
            self.page(|page| page.message("activate", &format!("w{n}"), &[]));
            self.close(n);
        }
    }

    // -- asking -----------------------------------------------------------------------------------

    fn ask(&mut self, n: u64, ask: Ask) {
        self.end_ask(n);
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        window.typed = match ask {
            Ask::Link => window.look.link.clone(),
            Ask::Line => window.place.0.to_string(),
            _ => String::new(),
        };
        window.asked += 1;
        let mut page = Page::new(());
        draw::ask(n, window, &ask, &mut page);
        window.ask = Some(ask);
        page.send(&self.out);
    }

    /// Returns what was asked.
    fn end_ask(&mut self, n: u64) -> Option<Ask> {
        let window = self.windows.get_mut(&n)?;
        let ask = window.ask.take()?;
        let id = format!("ask{n}-{}", window.asked);
        self.page(|page| page.remove("app-window", &id));
        Some(ask)
    }

    fn answer(&mut self, n: u64, answer: &str, seat: &str) {
        let Some(ask) = self.end_ask(n) else {
            return;
        };
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        let typed = std::mem::take(&mut window.typed);
        self.focus(n);
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        match (ask, answer) {
            (Ask::Unsaved, "save") => self.save(n),
            (Ask::Unsaved, "discard") => self.drop_window(n),
            (Ask::Loses, "yes") => {
                window.may_lose = true;
                self.save(n);
            }
            (Ask::Loses, "other") => self.save_as(n),
            (Ask::Conflict, "yes") => {
                window.may_replace = true;
                self.save(n);
            }
            (Ask::Encoding(_), "yes") => {
                window.document.kind = match &window.document.kind {
                    Kind::Plain(format) => Kind::Plain(Format {
                        encoding: Encoding::Utf8,
                        has_mark: false,
                        ..*format
                    }),
                    kind => kind.clone(),
                };
                self.save(n);
            }
            (Ask::Changed(_) | Ask::Conflict | Ask::Revert, "load") => {
                self.stay(n);
                self.reload(n);
            }
            (Ask::Changed(stamp), _) => {
                // It isn't what is in the file any more, but the next change of that is another one.
                window.document.stamp = Some(stamp);
                window.document.saved = None;
                window.is_drafted = false;
                self.draw(n);
            }
            (Ask::Plain, "yes") => self.convert(n),
            (Ask::Link, "yes" | "remove") => {
                let link = match answer {
                    "yes" => whole_address(&typed),
                    _ => String::new(),
                };
                self.format(n, val("link", link), seat);
            }
            (Ask::Line, "yes") => {
                if let Ok(line) = typed.trim().parse::<usize>() {
                    let text = &window.document.content.text;
                    let (from, to) = text::line(text, line);
                    self.select(n, from, to, seat);
                }
            }
            _ => self.stay(n),
        }
    }

    /// Nobody wants to close or save anything any more.
    fn stay(&mut self, n: u64) {
        self.is_quitting = false;
        if let Some(window) = self.windows.get_mut(&n) {
            window.then = Then::Nothing;
            window.target = None;
            window.may_lose = false;
            window.may_replace = false;
        }
    }

    // -- files ------------------------------------------------------------------------------------

    fn save(&mut self, n: u64) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        let document = &window.document;
        if window.is_saving || document.is_large() {
            return;
        }
        let Some(path) = window.target.clone().or(document.path.clone()) else {
            return self.save_as(n);
        };
        let is_other = window.target.is_some();
        if !is_other && !document.is_changed() {
            return self.saved(n);
        }
        if !is_other && !document.loses.is_empty() && !window.may_lose {
            return self.ask(n, Ask::Loses);
        }
        let bytes = match document.bytes() {
            Ok(bytes) => bytes,
            Err(c) => return self.ask(n, Ask::Encoding(c)),
        };
        let expected = document.stamp.filter(|_| !is_other && !window.may_replace);
        let content = document.content.clone();
        window.is_saving = true;
        let title = format!("Saving “{}”", doc::name_of(&path));
        self.work(title, move || {
            let result = doc::save(&path, &bytes, expected);
            Done::Saved(n, path, content, result)
        });
    }

    fn written(&mut self, n: u64, path: PathBuf, content: Content, result: Result<Stamp, Problem>) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        window.is_saving = false;
        window.may_replace = false;
        match result {
            Ok(stamp) => {
                window.may_lose = false;
                window.target = None;
                let document = &mut window.document;
                document.name = doc::name_of(&path);
                document.folder = path.parent().map(Path::to_owned);
                document.path = Some(path.clone());
                document.saved = Some(content);
                document.stamp = Some(stamp);
                document.is_gone = false;
                document.loses.clear();
                self.remember(&path);
                self.write_draft(n);
                self.draw(n);
                self.saved(n);
            }
            Err(Problem::Changed) => self.ask(n, Ask::Conflict),
            Err(Problem::Other(why)) => {
                self.stay(n);
                let title = format!("“{}” can’t be saved", doc::name_of(&path));
                self.ask(n, Ask::Error(title, why));
            }
        }
    }

    /// Go on with what should happen then.
    fn saved(&mut self, n: u64) {
        let window = self.windows.get_mut(&n);
        if window.is_some_and(|w| std::mem::take(&mut w.then) == Then::Close) {
            // Someone may have typed since.
            self.close(n);
        }
    }

    fn save_as(&mut self, n: u64) {
        let Some(window) = self.windows.get(&n).filter(|w| !w.document.is_large()) else {
            return;
        };
        let document = &window.document;
        let mut props = vec![
            val("parent", format!("w{n}")),
            val("mode", "save"),
            val("title", "Save as"),
            val("accept", "Save"),
            val("name", document.suggestion()),
        ];
        let folder = document.folder.as_ref();
        props.extend(folder.map(|f| val("folder", f.to_string_lossy())));
        self.page(|page| page.put("file-dialog", &format!("to{n}"), &props));
    }

    fn reload(&mut self, n: u64) {
        let path = self.windows.get(&n).and_then(|w| w.document.path.clone());
        let Some(path) = path else {
            return;
        };
        let title = format!("Opening “{}”", doc::name_of(&path));
        self.work(title, move || Done::Reloaded(n, Document::open(&path)));
    }

    /// Whether others have changed a file
    fn check(&mut self, n: u64) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        let document = &mut window.document;
        // Large ones are often written to all the time, and nothing can be lost.
        if window.is_saving || window.ask.is_some() || document.is_large() {
            return;
        }
        let (Some(path), Some(known)) = (&document.path, document.stamp) else {
            return;
        };
        let Ok(stamp) = Stamp::of(path) else {
            return;
        };
        let was_gone = document.is_gone;
        document.is_gone = stamp.is_none();
        let is_new = stamp.filter(|s| *s != known);
        if document.is_gone != was_gone {
            window.is_drafted = false;
            self.draw(n);
        }
        if let Some(stamp) = is_new {
            self.ask(n, Ask::Changed(stamp));
        }
    }

    /// Bring the draft up to date, or remove it if there is nothing to lose.
    fn write_draft(&mut self, n: u64) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        if !window.document.is_changed() {
            return remove_draft(window);
        }
        if window.is_drafted {
            return;
        }
        // It is tried again after the next change.
        window.is_drafted = true;
        match doc::write_draft(&window.draft, &window.document) {
            Ok(()) => window.has_draft = true,
            Err(e) => tracing::error!("can't write a draft: {e}"),
        }
    }

    fn write_drafts(&mut self) {
        let all: Vec<u64> = self.windows.keys().copied().collect();
        all.into_iter().for_each(|n| self.write_draft(n));
    }

    fn tick(&mut self, now: Instant) {
        self.write_drafts();
        let all: Vec<u64> = self.windows.keys().copied().collect();
        all.into_iter().for_each(|n| self.check(n));
        let mut page = Page::new(());
        for (id, work) in &mut self.works {
            if !work.is_shown && now.duration_since(work.since) >= TICK {
                work.is_shown = true;
                let props = [val("title", &*work.title), val("app-id", APP)];
                page.put("task", &format!("task{id}"), &props);
            }
        }
        page.send(&self.out);
    }

    /// Put a file at the start of those that were used last.
    fn remember(&mut self, path: &Path) {
        let path = path.to_string_lossy().into_owned();
        if self.recent.first() == Some(&path) || path.contains('\n') {
            return;
        }
        self.recent.retain(|r| *r != path);
        self.recent.insert(0, path);
        self.recent.truncate(RECENT);
        self.set("recent", &self.recent.join("\n"), "list");
        self.draw_all();
    }

    fn set(&self, key: &str, value: &str, kind: &str) {
        let props = [val("value", value), val("type", kind)];
        self.page(|page| page.message("set", &format!("set-{key}"), &props));
    }

    // -- the text ---------------------------------------------------------------------------------

    /// Tell the field to do something.
    fn tell(&self, n: u64, verb: &str, props: Vec<Prop>, seat: &str) {
        if let Some(window) = self.windows.get(&n).filter(|w| !w.document.is_large()) {
            let seat = match seat.is_empty() {
                true => &*window.seat,
                false => seat,
            };
            let (_, id) = window.stage(n);
            self.page(|page| page.message(verb, &id, &with_seat(props, seat)));
        }
    }

    fn format(&self, n: u64, what: Prop, seat: &str) {
        if self.windows.get(&n).is_some_and(|w| w.document.is_rich()) {
            self.tell(n, "format", vec![what], seat);
        }
    }

    fn select(&mut self, n: u64, from: usize, to: usize, seat: &str) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        window.selection = (from, to);
        if window.document.is_large() {
            let (line, _) = text::place(&window.document.content.text, from);
            window.place = (line, 1);
            let line = [val("selected", (line - 1).to_string())];
            let (_, id) = window.stage(n);
            return self.page(|page| page.message("select", &id, &line));
        }
        let place = [val("from", from.to_string()), val("to", to.to_string())];
        self.tell(n, "select", place.to_vec(), seat);
    }

    fn convert(&mut self, n: u64) {
        if let Some(window) = self.windows.get(&n) {
            let mut document = window.document.clone();
            document.convert();
            self.replace(n, document);
        }
    }

    // -- finding ----------------------------------------------------------------------------------

    fn open_find(&mut self, n: u64, is_replacing: bool, seat: &str) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        let is_large = window.document.is_large();
        let (from, to) = window.selection;
        let text = &window.document.content.text;
        // What is selected is often what someone wants to find.
        let selected = match to - from {
            1..=200 if !is_large => text::slice(text, from, to),
            _ => "",
        };
        let find = &mut window.find;
        let was_open = find.is_open;
        if !was_open {
            if !selected.is_empty() && !selected.contains('\n') {
                find.text = selected.to_owned();
            }
            find.first = (find.text.clone(), find.with.clone());
            find.from = from;
        }
        find.is_open = true;
        find.is_replacing = is_replacing && !is_large;
        window.search();
        self.draw(n);
        self.mark(n);
        self.page(|page| {
            let id = format!("find{n}");
            page.focus(&id, seat);
            page.message("select", &id, &with_seat(Vec::new(), seat));
        });
    }

    fn close_find(&mut self, n: u64) {
        if let Some(window) = self.windows.get_mut(&n) {
            window.find.is_open = false;
            window.find.goes_on = false;
            self.draw(n);
            self.mark(n);
            self.focus(n);
        }
    }

    /// Show where it was found. What is marked is only sent if it is something else.
    fn mark(&mut self, n: u64) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        let find = &mut window.find;
        let marked = match find.is_open && !window.document.is_large() {
            true => find::ranges(&find.all, find.at.unwrap_or(0), MARKED),
            false => String::new(),
        };
        if marked != find.marked {
            find.marked.clone_from(&marked);
            self.tell(n, "mark", vec![val("ranges", marked)], "");
        }
    }

    /// The text or what is looked for has changed.
    fn find(&mut self, n: u64, goes_there: bool, seat: &str) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        window.search();
        if goes_there {
            let at = find::next(&window.find.all, window.find.from);
            self.go_to(n, at, seat);
        }
        self.draw(n);
        self.mark(n);
    }

    fn go_to(&mut self, n: u64, at: Option<usize>, seat: &str) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        window.find.at = at;
        if let Some((from, to)) = at.and_then(|at| window.find.all.get(at).copied()) {
            self.select(n, from, to, seat);
        }
    }

    fn step(&mut self, n: u64, is_forward: bool, seat: &str) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        if window.find.text.is_empty() {
            return self.open_find(n, false, seat);
        }
        if !window.find.is_open {
            window.search();
        }
        let (from, to) = window.selection;
        let at = match is_forward {
            // Not the same again
            true if window.found().is_some() => find::next(&window.find.all, to),
            true => find::next(&window.find.all, from),
            false => find::previous(&window.find.all, from),
        };
        self.go_to(n, at, seat);
        if let Some(window) = self.windows.get_mut(&n) {
            window.find.from = window.selection.0;
        }
        self.draw(n);
        self.mark(n);
    }

    fn replace_one(&mut self, n: u64, seat: &str) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        let (from, to) = window.selection;
        let is_same = text::slice(&window.document.content.text, from, to) == window.find.with;
        if window.found().is_none() || is_same {
            return self.step(n, true, seat);
        }
        window.find.from = from + window.find.with.chars().count();
        window.find.goes_on = true;
        let props = vec![
            val("ranges", format!("{from}-{to}")),
            val("text", &*window.find.with),
        ];
        self.tell(n, "replace", props, seat);
    }

    fn replace_all(&mut self, n: u64, seat: &str) {
        let Some(window) = self.windows.get(&n).filter(|w| !w.find.all.is_empty()) else {
            return;
        };
        let all = &window.find.all;
        let props = vec![
            val("ranges", find::ranges(all, 0, all.len())),
            val("text", &*window.find.with),
        ];
        self.tell(n, "replace", props, seat);
    }

    // -- what people do ---------------------------------------------------------------------------

    /// Something from the menu, the toolbar or a key. Returns whether there is such a thing.
    fn act(&mut self, n: u64, name: &str, seat: &str) -> bool {
        let Some(window) = self.windows.get(&n) else {
            return false;
        };
        let is_rich = window.document.is_rich();
        let is_large = window.document.is_large();
        if STYLES.contains(&name) {
            self.format(n, val("style", name), seat);
            return is_rich;
        }
        let block = if name == "code-block" { "code" } else { name };
        if BLOCKS.iter().any(|(b, ..)| *b == block) {
            self.format(n, val("paragraph", block), seat);
            return is_rich;
        }
        if let Some(at) = name.strip_prefix("recent-") {
            let path = at.parse().ok().and_then(|at: usize| self.recent.get(at));
            let path = path.map(PathBuf::from);
            self.open(path.into_iter().collect());
            return true;
        }
        match name {
            "new" => {
                self.create(false);
            }
            "rich" => {
                self.create(true);
            }
            "open" => {
                let mut props = vec![
                    val("parent", format!("w{n}")),
                    val("mode", "open"),
                    flag("multiple"),
                    val("filters", FILTERS),
                ];
                let folder = window.document.folder.as_ref();
                props.extend(folder.map(|f| val("folder", f.to_string_lossy())));
                self.page(|page| page.put("file-dialog", &format!("from{n}"), &props));
            }
            "forget" => {
                self.recent.clear();
                self.set("recent", "", "list");
                self.draw_all();
            }
            "close" => self.close(n),
            "save" => self.save(n),
            "save-as" => self.save_as(n),
            "share" => self.share(n, seat),
            "duplicate" if !is_large => {
                let mut document = window.document.clone();
                document.name = copy_name(&document.name);
                document.path = None;
                document.stamp = None;
                document.saved = None;
                document.is_gone = false;
                self.show(document);
            }
            "revert" if window.document.path.is_some() => {
                match window.document.is_changed() {
                    true => self.ask(n, Ask::Revert),
                    false => self.reload(n),
                };
            }
            "undo" | "redo" => self.tell(n, name, Vec::new(), seat),
            "find" => self.open_find(n, false, seat),
            "replace" => self.open_find(n, true, seat),
            "find-next" => self.step(n, true, seat),
            "find-previous" => self.step(n, false, seat),
            "find-end" => self.close_find(n),
            "replace-one" => self.replace_one(n, seat),
            "replace-all" => self.replace_all(n, seat),
            "line" => self.ask(n, Ask::Line),
            "link" if is_rich => self.ask(n, Ask::Link),
            "convert" if !is_large => match window.document.content.has_styles() {
                true => self.ask(n, Ask::Plain),
                false => self.convert(n),
            },
            "wrap" => {
                self.settings.wraps = !self.settings.wraps;
                self.set("wrap", &self.settings.wraps.to_string(), "bool");
                self.draw_all();
            }
            "mono" => {
                self.settings.is_mono = !self.settings.is_mono;
                self.set("monospace", &self.settings.is_mono.to_string(), "bool");
                self.draw_all();
            }
            "larger" => self.resize(self.settings.size + 1),
            "smaller" => self.resize(self.settings.size - 1),
            "usual" => self.resize(SIZE),
            "toolbar" if is_rich => {
                let seat = with_seat(Vec::new(), seat);
                self.page(|page| page.message("customize", &format!("bar{n}"), &seat));
            }
            "full" => {
                let message = match window.is_full {
                    true => "unfullscreen",
                    false => "fullscreen",
                };
                self.page(|page| page.message(message, &format!("w{n}"), &[]));
            }
            _ => return false,
        }
        true
    }

    fn resize(&mut self, size: i64) {
        self.settings.size = size.clamp(*SIZES.start(), *SIZES.end());
        self.set("font-size", &self.settings.size.to_string(), "number");
        self.draw_all();
    }

    /// Returns whether to go on.
    fn take(&mut self, input: Input) -> bool {
        match input {
            Input::End => return false,
            Input::Commands(commands) => {
                for command in commands {
                    self.command(command);
                }
            }
            Input::Done(id, done) => {
                if self.works.remove(&id).is_some_and(|w| w.is_shown) {
                    self.page(|page| page.remove("task", &format!("task{id}")));
                }
                match *done {
                    Done::Opened(path, result) => self.opened(path, result),
                    Done::Reloaded(n, Ok(document)) => self.replace(n, document),
                    Done::Reloaded(n, Err(why)) => {
                        let title = "The file can’t be opened".to_owned();
                        self.ask(n, Ask::Error(title, why));
                    }
                    Done::Saved(n, path, content, result) => {
                        self.written(n, path, content, result);
                    }
                }
            }
        }
        !(self.windows.is_empty() && self.works.is_empty())
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Response { seq, props, .. } => self.dropped(seq, &props),
            Command::Request { kind, seq, .. } => {
                let error = [val("error", "unhandled")];
                self.out.batch(|em| em.response(kind.as_str(), seq, &error));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", is_handled.to_string())];
                if is_handled && kind.as_str() == "dragover" {
                    answer.push(val("action", "copy"));
                }
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            _ => {}
        }
    }

    /// The files that were dropped on a window
    fn dropped(&mut self, seq: u64, props: &[Prop]) {
        let Some(drag) = self.pasting.remove(&seq) else {
            return;
        };
        let list = match (get(props, "text"), get(props, "path")) {
            (Some(text), _) => text.to_owned(),
            (_, Some(path)) => {
                let data = byo::memory::read(path, 1 << 20).unwrap_or_default();
                String::from_utf8_lossy(&data).into_owned()
            }
            _ => String::new(),
        };
        let paths = uri::to_paths(&list);
        let action = (!paths.is_empty()).then(|| val("action", "copy"));
        self.page(|page| page.message("dropped", &drag, action.as_slice()));
        self.open(paths);
    }

    fn setting(&mut self, key: &str, value: &str) {
        match key {
            "wrap" => self.settings.wraps = value == "true",
            "monospace" => self.settings.is_mono = value == "true",
            "font-size" => {
                let size = value.parse::<f64>().map_or(SIZE, |s| s.round() as i64);
                self.settings.size = size.clamp(*SIZES.start(), *SIZES.end());
            }
            "recent" => {
                let paths = value.lines().filter(|l| l.starts_with('/'));
                self.recent = paths.take(RECENT).map(str::to_owned).collect();
            }
            _ => return,
        }
        self.draw_all();
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        if id == "main" {
            match kind {
                "open" => {
                    let paths = get(props, "paths").unwrap_or_default().lines();
                    self.open(paths.map(PathBuf::from).collect());
                }
                "share" => return self.receive(props),
                "activate" if self.windows.is_empty() => {
                    self.create(false);
                }
                "action" => {
                    self.create(get(props, "name") == Some("rich"));
                }
                "quit" => self.quit(),
                _ => return false,
            }
            return true;
        }
        if let Some(key) = id.strip_prefix("set-") {
            if kind == "change" {
                self.setting(key, get(props, "value").unwrap_or_default());
            }
            return kind == "change";
        }
        let at = id.find(|c: char| c.is_ascii_digit()).unwrap_or(id.len());
        let (part, rest) = id.split_at(at);
        let (number_text, rest) = rest.split_once('-').unwrap_or((rest, ""));
        let n = number_text.parse().unwrap_or(0);
        let Some(window) = self.windows.get_mut(&n) else {
            return false;
        };
        if !seat.is_empty() {
            seat.clone_into(&mut window.seat);
        }
        // What was asked or shown before may still say something.
        let is_current = match part {
            "text" | "lines" => rest == window.round.to_string(),
            "ask" | "askbody" | "answer" | "typed" => {
                let number = rest.split('-').next().unwrap_or_default();
                window.ask.is_some() && number == window.asked.to_string()
            }
            _ => true,
        };
        if !is_current {
            return false;
        }
        match (part, kind) {
            ("text", "input") => self.typed(n, props, seat),
            ("text", "format") => {
                let all = STYLES.iter().enumerate();
                let all = all.filter(|(_, name)| has(props, name));
                let paragraph = get(props, "paragraph").unwrap_or_default();
                window.look = Look {
                    styles: all.fold(0, |sum, (i, _)| sum | 1 << i),
                    block: Block::from_name(paragraph).unwrap_or_default(),
                    link: get(props, "link").unwrap_or_default().to_owned(),
                };
                self.draw(n);
            }
            ("text", "selection") => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                let (from, to) = (at("from"), at("to"));
                window.selection = (from, to.max(from));
                window.place = text::place(&window.document.content.text, at("caret"));
                if window.find.is_open {
                    window.find.at = window.found();
                }
                self.draw(n);
                self.mark(n);
            }
            ("lines", "range") => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                window.range = (at("first"), at("last") + 1);
                self.draw(n);
            }
            ("lines", "select") => {
                let line = number(props, "current").unwrap_or(0.0) as usize;
                window.place = (line + 1, 1);
                if let Kind::Large(starts) = &window.document.kind {
                    let start = starts.get(line).copied().unwrap_or(0);
                    let at = window.document.content.text[..start].chars().count();
                    window.selection = (at, at);
                }
                self.draw(n);
            }
            ("do", "press" | "activate") => {
                // Those in menus have another name.
                if let Some(name) = rest.strip_suffix("-p") {
                    // Otherwise, it would turn that off.
                    let block = if name == "code-block" { "code" } else { name };
                    let is_same = window.look.block.name() == block;
                    return (is_same && name != "plain") || self.act(n, name, seat);
                }
                let name = rest.strip_suffix("-m").unwrap_or(rest);
                return self.act(n, name, seat);
            }
            ("para", "press") => {
                let block = window.look.block;
                self.page(|page| draw::styles(n, block, seat, page));
            }
            ("styles", "close") => self.page(|page| page.remove("popup", id)),
            ("body", "keydown") => return self.key(n, props, seat),
            ("over", "keydown") => return self.find_key(n, props, seat),
            ("find", "input") => {
                let text = get(props, "value").unwrap_or_default();
                text.clone_into(&mut window.find.text);
                self.find(n, true, seat);
            }
            ("with", "input") => {
                let text = get(props, "value").unwrap_or_default();
                text.clone_into(&mut window.find.with);
            }
            ("case", "change") => {
                window.find.has_case = get(props, "checked") == Some("true");
                self.find(n, true, seat);
            }
            ("body", "dragover") => return has_files(props),
            ("body", "drop") => {
                let drag = get(props, "drag").unwrap_or_default().to_owned();
                let seq = self.number();
                self.out
                    .batch(|em| em.request("paste", seq, &drag, &[val("type", LIST)]));
                self.pasting.insert(seq, drag);
            }
            ("w", "close") => self.close(n),
            ("w", "activate") => {
                self.front = n;
                self.focus(n);
                self.check(n);
            }
            ("w", "configure") => {
                window.is_full = get(props, "mode") == Some("fullscreen");
                self.take_size(id, props);
            }
            ("ask", "configure") => self.take_size(id, props),
            ("ask", "activate") => {
                let has_field = matches!(window.ask, Some(Ask::Link | Ask::Line));
                let part = if has_field { "typed" } else { "askbody" };
                let part = format!("{part}{n}-{rest}");
                self.page(|page| page.focus(&part, seat));
            }
            ("ask", "close") => self.answer(n, "cancel", seat),
            ("askbody", "keydown") => {
                let answers = window.ask.as_ref().map(draw::answers).unwrap_or_default();
                let answer = match get(props, "key") {
                    Some("Escape") => "cancel",
                    // The last one is what most want.
                    Some("Enter") => answers.last().map_or("cancel", |a| a.0),
                    _ => return false,
                };
                self.answer(n, answer, seat);
            }
            ("answer", "press") => {
                let answer = rest.split_once('-').map_or("", |(_, answer)| answer);
                self.answer(n, answer, seat);
            }
            ("typed", "input") => {
                let text = get(props, "value").unwrap_or_default();
                text.clone_into(&mut window.typed);
            }
            ("share", "done" | "close") => self.page(|page| page.remove("share", id)),
            ("from" | "to", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                let paths = get(props, "paths").unwrap_or_default().lines();
                let mut paths = paths.map(PathBuf::from);
                match (part, kind) {
                    ("from", "select") => self.open(paths.collect()),
                    ("to", "select") => {
                        if let Some(window) = self.windows.get_mut(&n) {
                            window.target = paths.next();
                        }
                        self.save(n);
                    }
                    ("to", _) => self.stay(n),
                    _ => {}
                }
            }
            _ => return false,
        }
        true
    }

    fn take_size(&self, id: &str, props: &[Prop]) {
        if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
            let size = [val("width", width), val("height", height)];
            self.page(|page| page.patch("app-window", id, &size));
        }
    }

    /// The text has changed.
    fn typed(&mut self, n: u64, props: &[Prop], seat: &str) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        let of = |name| get(props, name).unwrap_or_default().to_owned();
        window.document.content = Content {
            text: of("value"),
            spans: of("spans"),
            paragraphs: of("paragraphs"),
        };
        window.is_drafted = false;
        window.count();
        if window.find.is_open {
            // The field has moved what was marked, or lost it.
            window.find.marked = "?".into();
            let goes_on = std::mem::take(&mut window.find.goes_on);
            return self.find(n, goes_on, seat);
        }
        self.draw(n);
    }

    fn key(&mut self, n: u64, props: &[Prop], seat: &str) -> bool {
        let mut items = MENUS.iter().flat_map(|(_, items)| items.iter());
        let is_it = |keys: &str| !keys.is_empty() && byo_kit::keys::is_shortcut(keys, props);
        let found = items.find(|(_, _, keys)| is_it(keys));
        match found {
            Some((name, ..)) => self.act(n, name, seat),
            None => false,
        }
    }

    /// A key in one of the fields for finding something
    fn find_key(&mut self, n: u64, props: &[Prop], seat: &str) -> bool {
        match get(props, "key") {
            Some("Escape") => self.close_find(n),
            Some("Enter") => self.step(n, !has(props, "mod-shift"), seat),
            _ => return false,
        }
        true
    }
}

fn remove_draft(window: &mut Window) {
    if std::mem::take(&mut window.has_draft)
        && let Err(e) = std::fs::remove_file(&window.draft)
    {
        tracing::warn!("can't remove a draft: {e}");
    }
    window.is_drafted = false;
}

/// Whether files are dragged. Links to websites are a list, too, but text fields can take those.
fn has_files(props: &[Prop]) -> bool {
    let all = |name| {
        get(props, name)
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
    };
    let has = |one: &str| all("types").any(|t| byo::mime::is_same(t, one));
    has(LIST)
        && !has("text/x-moz-url")
        && !has("text/html")
        && (get(props, "actions").is_none() || all("actions").any(|a| a == "copy"))
}

/// What someone most likely means with `example.org`
fn whole_address(typed: &str) -> String {
    let typed = typed.trim();
    match typed.contains(':') || typed.is_empty() {
        true => typed.to_owned(),
        false if typed.contains('@') => format!("mailto:{typed}"),
        false => format!("https://{typed}"),
    }
}

/// `notes copy.txt`
fn copy_name(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, end)) if !stem.is_empty() => format!("{stem} copy.{end}"),
        _ => format!("{name} copy"),
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let out = SharedOut::new(io::stdout());
    let mut editor = Editor::new(out, sender.clone(), doc::drafts_folder());
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        drop(sender.send(Input::End));
    });
    let args = std::env::args_os().skip(1);
    let (options, paths): (Vec<_>, Vec<_>) = args.partition(|a| a == "--rich");
    let paths = paths.into_iter().map(PathBuf::from);
    let paths = paths.map(|p| std::path::absolute(&p).unwrap_or(p));
    let paths: Vec<PathBuf> = paths.collect();
    editor.restore();
    if !options.is_empty() || (paths.is_empty() && editor.windows.is_empty()) {
        editor.create(!options.is_empty());
    }
    editor.open(paths);
    let mut last = Instant::now();
    loop {
        match inputs.recv_timeout(TICK) {
            Ok(input) => {
                if !editor.take(input) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if last.elapsed() >= TICK {
            last = Instant::now();
            editor.tick(last);
        }
    }
    editor.write_drafts();
    // What is being saved should be all there.
    while !editor.works.is_empty() {
        match inputs.recv_timeout(Duration::from_secs(5)) {
            Ok(input) => {
                editor.take(input);
            }
            Err(_) => break,
        }
    }
}

#[cfg(test)]
mod tests;
