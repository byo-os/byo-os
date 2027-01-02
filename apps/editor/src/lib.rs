//! Opens, changes and saves text, plain or with styles.
//!
//! The text daemon has the field: the caret, the selection, undoing and how styles look. This is about what
//! is around it: files (`doc.rs`), how they are written (`text.rs`, `rtf.rs`), and finding something
//! (`find.rs`). Each document is a tab of a window (`windows.rs`).
//!
//! The text daemon can have what someone typed after it has crashed itself, but not after this app has. So
//! what isn't saved is also in drafts, which are opened again the next time.

mod doc;
mod draw;
mod find;
mod pages;
mod rtf;
mod settings;
mod styles;
mod text;
mod windows;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::mirror::Writing;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings as Preferences};
use byo_kit::uri;
use byo_kit::{tr, tr_later, trc_later};
use doc::{Document, Kind, Problem, Stamp};
use styles::{BLOCKS, Block, Content, STYLES};
use text::{Counts, Encoding, Format};
use windows::{Closing, Window};

const APP: &str = "org.byo.Editor";

/// The domain of its settings
const DOMAIN: &str = "editor";

/// The kinds of files in the dialog for opening
fn filters() -> String {
    format!(
        "{}:*.txt *.md *.rtf *.log *.csv *.json *.toml *.yaml *.yml *.xml *.ini *.conf;{}:*.rtf;{}:*",
        tr!("Text"),
        tr!("Rich text"),
        tr!("All")
    )
}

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
const MENUS: [(&str, &[Item]); 5] = [
    (
        trc_later!("menu", "File"),
        &[
            ("new", tr_later!("New Text Document"), "Ctrl+N"),
            ("rich", tr_later!("New Rich Text Document"), "Ctrl+Shift+N"),
            ("tab", tr_later!("New Tab"), "Ctrl+T"),
            ("open", tr_later!("Open…"), "Ctrl+O"),
            ("recent", tr_later!("Open Recent"), ""),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
            ("close-window", tr_later!("Close Window"), "Ctrl+Shift+W"),
            ("save", tr_later!("Save"), "Ctrl+S"),
            ("save-as", tr_later!("Save As…"), "Ctrl+Shift+S"),
            ("duplicate", tr_later!("Duplicate"), "Ctrl+Shift+D"),
            ("revert", tr_later!("Revert to Saved"), "Ctrl+Alt+R"),
            LINE,
            ("share", tr_later!("Share…"), ""),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            // What can be done with the text is what the field says, see `DESKTOP.md`.
            ("find", tr_later!("Find…"), "Ctrl+F"),
            ("replace", tr_later!("Find and Replace…"), "Ctrl+Alt+F"),
            ("find-next", tr_later!("Find Next"), "Ctrl+G"),
            ("find-previous", tr_later!("Find Previous"), "Ctrl+Shift+G"),
            ("line", tr_later!("Go to Line…"), "Ctrl+L"),
        ],
    ),
    (
        trc_later!("menu", "Format"),
        &[
            ("bold", tr_later!("Bold"), "Ctrl+B"),
            ("italic", tr_later!("Italic"), "Ctrl+I"),
            ("underline", tr_later!("Underline"), "Ctrl+U"),
            ("strike", tr_later!("Strikethrough"), "Ctrl+Shift+X"),
            ("code", tr_later!("programming", "Code"), "Ctrl+E"),
            ("link", tr_later!("Add Link…"), "Ctrl+K"),
            LINE,
            // Translators: The style of ordinary text, as opposed to headings
            ("plain", tr_later!("Body"), "Ctrl+Alt+0"),
            ("heading-1", tr_later!("Heading 1"), "Ctrl+Alt+1"),
            ("heading-2", tr_later!("Heading 2"), "Ctrl+Alt+2"),
            ("heading-3", tr_later!("Heading 3"), "Ctrl+Alt+3"),
            ("bullet", tr_later!("Bulleted List"), "Ctrl+Shift+8"),
            ("number", tr_later!("Numbered List"), "Ctrl+Shift+7"),
            ("quote", "Quote", "Ctrl+Shift+9"),
            ("code-block", tr_later!("Code Block"), ""),
            LINE,
            ("fonts", tr_later!("Font…"), ""),
            ("convert", tr_later!("Make Rich Text"), "Ctrl+Shift+T"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("wrap", tr_later!("Wrap Lines"), "Ctrl+Alt+W"),
            ("mono", tr_later!("Monospaced Font"), "Ctrl+Alt+M"),
            ("writing", tr_later!("Text Direction"), ""),
            LINE,
            ("larger", tr_later!("Larger"), "Ctrl++"),
            ("smaller", tr_later!("Smaller"), "Ctrl+-"),
            ("usual", tr_later!("Default Size"), "Ctrl+0"),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
            ("full", tr_later!("Full Screen"), "F11"),
        ],
    ),
    // The tabs themselves are there anyway.
    (
        trc_later!("menu", "Window"),
        &[("in-tabs", tr_later!("Open Files in Tabs"), "")],
    ),
];

/// How plain text looks, and where files are opened
#[derive(Debug, Clone, PartialEq)]
struct Settings {
    wraps: bool,
    /// As `font-well` says it
    family: String,
    size: i64,
    /// Where lines go, unless a document has its own
    writing: String,
    /// In a tab of the window that was used last, and not in one of their own
    in_tabs: bool,
}

/// What a tab wants to know from someone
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

/// A text, with all that is about it
struct Tab {
    document: Document,
    /// The window that it is in
    window: u64,
    /// Counts the fields that it had. Another text gets another one, which can't undo what was before.
    round: u64,
    seat: String,
    /// In characters
    selection: (usize, usize),
    /// In characters
    caret: usize,
    /// Line and column of the caret
    place: (usize, usize),
    counts: Counts,
    look: Look,
    find: Find,
    ask: Option<Ask>,
    /// Counts what was asked.
    asked: u64,
    then: Then,
    is_saving: bool,
    /// The version of others is loaded, as nothing was changed here.
    is_following: bool,
    /// The panel with fonts is about this text.
    has_fonts: bool,
    /// Another font or direction was chosen since it was saved last. That isn't part of the content.
    has_new_font: bool,
    /// Someone has said that what isn't saved can go.
    is_lost: bool,
    /// Where to save it, if someone has chosen another place
    target: Option<PathBuf>,
    /// What someone has agreed to
    may_lose: bool,
    may_replace: bool,
    draft: PathBuf,
    has_draft: bool,
    /// The draft has all that there is.
    is_drafted: bool,
    /// The lines that the list wants
    range: (usize, usize),
    shown: Shown,
}

/// What was sent
#[derive(Default)]
struct Shown {
    label: Vec<Prop>,
    /// The field or list, and what can change about it
    stage: Option<(&'static str, String)>,
    look: Vec<Prop>,
    lines: Parts,
    top: Parts,
    over: Parts,
    foot: Parts,
}

impl Tab {
    fn new(document: Document, draft: PathBuf) -> Self {
        let mut tab = Self {
            document,
            window: 0,
            round: 0,
            seat: String::new(),
            selection: (0, 0),
            caret: 0,
            place: (1, 1),
            counts: Counts::default(),
            look: Look::default(),
            find: Find::default(),
            ask: None,
            asked: 0,
            then: Then::Nothing,
            is_saving: false,
            is_following: false,
            has_fonts: false,
            has_new_font: false,
            is_lost: false,
            target: None,
            may_lose: false,
            may_replace: false,
            draft,
            has_draft: false,
            is_drafted: false,
            range: (0, 0),
            shown: Shown::default(),
        };
        tab.count();
        tab
    }

    fn count(&mut self) {
        self.counts = text::counts(&self.document.content.text);
        // Where the caret is comes before the text that someone has typed.
        self.place = text::place(&self.document.content.text, self.caret);
    }

    /// Nothing is lost if it is closed, or nobody minds.
    fn is_done(&self) -> bool {
        (!self.document.is_changed() || self.is_lost) && !self.is_saving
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
    /// With what was in the tab when it began
    Reloaded(u64, Content, Result<Document, String>),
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
    tabs: BTreeMap<u64, Tab>,
    windows: BTreeMap<u64, Window>,
    /// Counts tabs, windows, work and requests.
    next: u64,
    /// The tab that was used last
    front: u64,
    /// How many documents had no name yet
    count: u64,
    settings: Settings,
    /// Where they are from, and changed
    preferences: Preferences,
    recent: Vec<String>,
    works: BTreeMap<u64, Work>,
    /// The `drag` that each `?paste` is for
    pasting: HashMap<u64, String>,
    closing: Closing,
}

fn with_seat(mut props: Vec<Prop>, seat: &str) -> Vec<Prop> {
    props.extend((!seat.is_empty()).then(|| val("seat", seat)));
    props
}

impl Editor {
    fn new(out: SharedOut, sender: Sender<Input>, drafts: PathBuf) -> Self {
        let settings = Settings {
            wraps: true,
            family: settings::MONO.to_owned(),
            size: SIZE,
            writing: "auto".to_owned(),
            in_tabs: false,
        };
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.upsert("app", "main", &[val("app-id", APP)])?;
            let props = [
                val("domain", DOMAIN),
                val("key", "recent"),
                val("default", ""),
            ];
            em.upsert("setting", "set-recent", &props)
        });
        let preferences = Preferences::new(
            byo_kit::here!(),
            DOMAIN,
            APP,
            byo_kit::tr_later!("Text Editor"),
            &settings::CARDS,
        );
        preferences.start(&out);
        Self {
            out,
            sender,
            drafts,
            tabs: BTreeMap::new(),
            windows: BTreeMap::new(),
            next: 0,
            front: 0,
            count: 0,
            settings,
            preferences,
            recent: Vec::new(),
            works: BTreeMap::new(),
            pasting: HashMap::new(),
            closing: Closing::Nothing,
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn draw(&mut self, n: u64) {
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        let mut page = Page::new(());
        draw::tab(n, tab, &self.settings, &mut page);
        // The title and the menus are about the one that is shown.
        let window = self.windows.get_mut(&tab.window);
        if let Some(window) = window.filter(|w| w.active == n) {
            draw::window(n, window, tab, &self.settings, &self.recent, &mut page);
        }
        page.send(&self.out);
    }

    fn draw_all(&mut self) {
        let all: Vec<u64> = self.tabs.keys().copied().collect();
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

    // -- documents --------------------------------------------------------------------------------

    /// What was left over from the last time
    fn restore(&mut self) {
        for (path, document) in doc::read_drafts(&self.drafts.clone()) {
            let n = self.show(document, None, "");
            if let Some(tab) = self.tabs.get_mut(&n) {
                tab.draft = path;
                tab.has_draft = true;
                tab.is_drafted = true;
            }
        }
    }

    fn unnamed(&mut self, is_rich: bool) -> Document {
        self.count += 1;
        let name = match self.count {
            1 => tr!("Untitled").to_owned(),
            count => tr!("Untitled {count}", count),
        };
        Document::new(name, is_rich)
    }

    /// Something new, in a window of its own
    fn create(&mut self, is_rich: bool) -> u64 {
        let document = self.unnamed(is_rich);
        self.show(document, None, "")
    }

    /// The window that files are opened in, if they don't get their own ones
    fn place(&self) -> Option<u64> {
        let front = self.tabs.get(&self.front).filter(|_| self.settings.in_tabs);
        front.map(|tab| tab.window)
    }

    /// Another text in the same tab
    fn replace(&mut self, n: u64, document: Document) {
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        tab.document = document;
        tab.round += 1;
        tab.selection = (0, 0);
        (tab.caret, tab.place) = (0, (1, 1));
        tab.range = (0, 0);
        tab.look = Look::default();
        tab.is_drafted = false;
        tab.find.marked.clear();
        tab.count();
        tab.search();
        self.draw(n);
        self.mark(n);
        self.focus(n);
        self.write_draft(n);
    }

    /// Show what others have made of the file, in the same field. So the caret stays, as does the focus, and it can be undone.
    fn follow(&mut self, n: u64, document: Document) {
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        let old = &tab.document.content.text;
        let change = text::difference(old, &document.content.text);
        let is_same = *old == document.content.text;
        let mut document = document;
        document.writing = document.writing.or(tab.document.writing);
        let fits = !document.is_large() && !document.is_rich() && !tab.seat.is_empty();
        match change {
            _ if is_same && fits => tab.document = document,
            // The rest comes with the event for it.
            Some(change) if fits => {
                let (from, to) = tab.selection;
                let (from, to) = (text::moved(from, &change), text::moved(to, &change));
                tab.document = document;
                let (start, end, text) = change;
                let props = vec![val("ranges", format!("{start}-{end}")), val("text", text)];
                self.tell(n, "replace", props, "");
                self.select(n, from, to, "");
            }
            _ => return self.replace(n, document),
        }
        self.draw(n);
        self.write_draft(n);
    }

    fn open(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            let there = self.tabs.iter().find(|(_, t)| t.is_of(&path));
            if let Some((n, id)) = there.map(|(n, t)| (*n, format!("w{}", t.window))) {
                if !self.is_shown(n) {
                    self.choose(n);
                }
                self.page(|page| page.message("activate", &id, &[]));
                continue;
            }
            let title = tr!("Opening “{name}”", name = doc::name_of(&path));
            self.work(title, move || {
                let document = Document::open(&path);
                Done::Opened(path, document)
            });
        }
    }

    /// Show it in a tab.
    fn put(&mut self, document: Document) {
        // An empty one that nobody has used isn't of any use then, best of all the one in front.
        let is_free = |t: &Tab| t.document.is_untouched() && t.ask.is_none() && !t.is_saving;
        let free = self.tabs.iter().filter(|(_, t)| is_free(t));
        match free.map(|(n, _)| *n).max_by_key(|n| *n == self.front) {
            Some(n) => {
                self.replace(n, document);
                if !self.is_shown(n) {
                    self.choose(n);
                }
            }
            None => {
                self.show(document, self.place(), "");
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
            "" => tr!("Shared Text").to_owned(),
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
        let Some(tab) = self.tabs.get(&n) else {
            return;
        };
        let document = &tab.document;
        let mut props = vec![val("parent", format!("w{}", tab.window))];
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
                if self.tabs.values().any(|t| t.is_of(&path)) {
                    return;
                }
                self.remember(&path);
                self.put(document);
            }
            Err(why) => {
                let title = tr!("“{name}” couldn’t be opened", name = doc::name_of(&path));
                let n = match self.tabs.contains_key(&self.front) {
                    true => self.front,
                    false => self.create(false),
                };
                self.ask(n, Ask::Error(title, why));
            }
        }
    }

    // -- asking -----------------------------------------------------------------------------------

    fn ask(&mut self, n: u64, ask: Ask) {
        self.end_ask(n);
        // One should see what it is about.
        if !self.is_shown(n) {
            self.choose(n);
        }
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        tab.asked += 1;
        let mut page = Page::new(());
        draw::ask(n, tab, &ask, &mut page);
        tab.ask = Some(ask);
        page.send(&self.out);
    }

    /// Returns what was asked.
    fn end_ask(&mut self, n: u64) -> Option<Ask> {
        let tab = self.tabs.get_mut(&n)?;
        let ask = tab.ask.take()?;
        let id = format!("ask{n}-{}", tab.asked);
        self.page(|page| page.remove("alert", &id));
        Some(ask)
    }

    /// `typed` is what is in the field, if there is one.
    fn answer(&mut self, n: u64, answer: &str, typed: &str, seat: &str) {
        let Some(ask) = self.end_ask(n) else {
            return;
        };
        self.focus(n);
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        match (ask, answer) {
            (Ask::Unsaved, "save") => self.save(n),
            (Ask::Unsaved, "discard") => {
                tab.is_lost = true;
                self.close(n);
            }
            (Ask::Loses, "yes") => {
                tab.may_lose = true;
                self.save(n);
            }
            (Ask::Loses, "other") => self.save_as(n),
            (Ask::Conflict, "yes") => {
                tab.may_replace = true;
                self.save(n);
            }
            (Ask::Encoding(_), "yes") => {
                tab.document.kind = match &tab.document.kind {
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
                tab.document.stamp = Some(stamp);
                tab.document.saved = None;
                tab.is_drafted = false;
                self.draw(n);
            }
            (Ask::Plain, "yes") => self.convert(n),
            (Ask::Link, "yes" | "remove") => {
                let link = match answer {
                    "yes" => whole_address(typed),
                    _ => String::new(),
                };
                self.format(n, val("link", link), seat);
            }
            (Ask::Line, "yes") => {
                if let Ok(line) = typed.trim().parse::<usize>() {
                    let text = &tab.document.content.text;
                    let (from, to) = text::line(text, line);
                    self.select(n, from, to, seat);
                }
            }
            _ => self.stay(n),
        }
    }

    /// Nobody wants to close or save anything any more.
    fn stay(&mut self, n: u64) {
        self.closing = Closing::Nothing;
        self.tabs.values_mut().for_each(|t| t.is_lost = false);
        if let Some(tab) = self.tabs.get_mut(&n) {
            tab.then = Then::Nothing;
            tab.target = None;
            tab.may_lose = false;
            tab.may_replace = false;
        }
    }

    // -- files ------------------------------------------------------------------------------------

    fn save(&mut self, n: u64) {
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        let document = &tab.document;
        if tab.is_saving || document.is_large() {
            return;
        }
        let Some(path) = tab.target.clone().or(document.path.clone()) else {
            return self.save_as(n);
        };
        let is_other = tab.target.is_some();
        if !is_other && !document.is_changed() {
            return self.saved(n);
        }
        if !is_other && !document.loses.is_empty() && !tab.may_lose {
            return self.ask(n, Ask::Loses);
        }
        let bytes = match document.bytes() {
            Ok(bytes) => bytes,
            Err(c) => return self.ask(n, Ask::Encoding(c)),
        };
        let expected = document.stamp.filter(|_| !is_other && !tab.may_replace);
        let content = document.content.clone();
        tab.is_saving = true;
        tab.has_new_font = false;
        let title = tr!("Saving “{name}”", name = doc::name_of(&path));
        self.work(title, move || {
            let result = doc::save(&path, &bytes, expected);
            Done::Saved(n, path, content, result)
        });
    }

    fn written(&mut self, n: u64, path: PathBuf, content: Content, result: Result<Stamp, Problem>) {
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        tab.is_saving = false;
        tab.may_replace = false;
        match result {
            Ok(stamp) => {
                tab.may_lose = false;
                tab.target = None;
                let document = &mut tab.document;
                document.name = doc::name_of(&path);
                document.folder = path.parent().map(Path::to_owned);
                document.path = Some(path.clone());
                // One can choose a font while it is written.
                document.saved = (!tab.has_new_font).then_some(content);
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
                let title = tr!("“{name}” couldn’t be saved", name = doc::name_of(&path));
                self.ask(n, Ask::Error(title, why));
            }
        }
    }

    /// Go on with what should happen then.
    fn saved(&mut self, n: u64) {
        let tab = self.tabs.get_mut(&n);
        if tab.is_some_and(|w| std::mem::take(&mut w.then) == Then::Close) {
            // Someone may have typed since.
            self.close(n);
        }
    }

    fn save_as(&mut self, n: u64) {
        let Some(tab) = self.tabs.get(&n).filter(|w| !w.document.is_large()) else {
            return;
        };
        let document = &tab.document;
        let mut props = vec![
            val("parent", format!("w{}", tab.window)),
            val("mode", "save"),
            val("title", tr!("Save As")),
            val("accept", tr!("Save")),
            val("name", document.suggestion()),
        ];
        let folder = document.folder.as_ref();
        props.extend(folder.map(|f| val("folder", f.to_string_lossy())));
        self.page(|page| page.put("file-dialog", &format!("to{n}"), &props));
    }

    fn reload(&mut self, n: u64) {
        let Some(document) = self.tabs.get(&n).map(|t| &t.document) else {
            return;
        };
        let Some(path) = document.path.clone() else {
            return;
        };
        let before = document.content.clone();
        let title = tr!("Opening “{name}”", name = doc::name_of(&path));
        self.work(title, move || {
            Done::Reloaded(n, before, Document::open(&path))
        });
    }

    /// Whether others have changed a file
    fn check(&mut self, n: u64) {
        // Others are looked at when someone gets to them, as nobody knows what it is about before.
        if !self.is_shown(n) {
            return;
        }
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        let document = &mut tab.document;
        // Large ones are often written to all the time, and nothing can be lost.
        if tab.is_saving || tab.is_following || tab.ask.is_some() || document.is_large() {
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
        // Rich text would need a new field.
        let is_asked = document.is_changed() || document.is_rich();
        tab.is_following = is_new.is_some() && !is_asked;
        if document.is_gone != was_gone {
            tab.is_drafted = false;
            self.draw(n);
        }
        match is_new {
            Some(stamp) if is_asked => self.ask(n, Ask::Changed(stamp)),
            // Without changes of one's own, there is nothing to ask.
            Some(_) => self.reload(n),
            None => {}
        }
    }

    /// Bring the draft up to date, or remove it if there is nothing to lose.
    fn write_draft(&mut self, n: u64) {
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        if !tab.document.is_changed() {
            return remove_draft(tab);
        }
        if tab.is_drafted {
            return;
        }
        // It is tried again after the next change.
        tab.is_drafted = true;
        match doc::write_draft(&tab.draft, &tab.document) {
            Ok(()) => tab.has_draft = true,
            Err(e) => tracing::error!("can't write a draft: {e}"),
        }
    }

    fn write_drafts(&mut self) {
        let all: Vec<u64> = self.tabs.keys().copied().collect();
        all.into_iter().for_each(|n| self.write_draft(n));
    }

    fn tick(&mut self, now: Instant) {
        self.write_drafts();
        let all: Vec<u64> = self.tabs.keys().copied().collect();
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
        self.set_recent();
        self.draw_all();
    }

    fn set_recent(&self) {
        let props = [val("value", self.recent.join("\n")), val("type", "list")];
        self.page(|page| page.message("set", "set-recent", &props));
    }

    // -- the text ---------------------------------------------------------------------------------

    /// Tell the field to do something.
    fn tell(&self, n: u64, verb: &str, props: Vec<Prop>, seat: &str) {
        if let Some(tab) = self.tabs.get(&n).filter(|w| !w.document.is_large()) {
            let seat = match seat.is_empty() {
                true => &*tab.seat,
                false => seat,
            };
            let (_, id) = tab.stage(n);
            self.page(|page| page.message(verb, &id, &with_seat(props, seat)));
        }
    }

    fn format(&self, n: u64, what: Prop, seat: &str) {
        if self.tabs.get(&n).is_some_and(|t| t.document.is_rich()) {
            self.tell(n, "format", vec![what], seat);
        }
    }

    fn select(&mut self, n: u64, from: usize, to: usize, seat: &str) {
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        tab.selection = (from, to);
        if tab.document.is_large() {
            let (line, _) = text::place(&tab.document.content.text, from);
            tab.place = (line, 1);
            let line = [val("selected", (line - 1).to_string())];
            let (_, id) = tab.stage(n);
            return self.page(|page| page.message("select", &id, &line));
        }
        let place = [val("from", from.to_string()), val("to", to.to_string())];
        self.tell(n, "select", place.to_vec(), seat);
    }

    fn convert(&mut self, n: u64) {
        if let Some(tab) = self.tabs.get(&n) {
            let mut document = tab.document.clone();
            document.convert();
            self.replace(n, document);
            // The panel is about something else then.
            if let Some(tab) = self.tabs.get(&n).filter(|t| t.has_fonts) {
                self.page(|page| draw::fonts(n, tab, &self.settings, page));
            }
        }
    }

    /// Have the lines of one document go somewhere else. What it says itself is part of a file only if that is rich.
    fn choose_writing(&mut self, n: u64, chosen: &str) {
        let Some(tab) = self.tabs.get_mut(&n).filter(|t| !t.document.is_large()) else {
            return;
        };
        let new = (chosen != "auto").then(|| Writing::named(chosen));
        if std::mem::replace(&mut tab.document.writing, new) == new {
            return;
        }
        if tab.document.is_rich() {
            tab.has_new_font = true;
            tab.document.saved = None;
            tab.is_lost = false;
        }
        tab.is_drafted = false;
        self.draw(n);
    }

    // -- finding ----------------------------------------------------------------------------------

    fn open_find(&mut self, n: u64, is_replacing: bool, seat: &str) {
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        let is_large = tab.document.is_large();
        let (from, to) = tab.selection;
        let text = &tab.document.content.text;
        // What is selected is often what someone wants to find.
        let selected = match to - from {
            1..=200 if !is_large => text::slice(text, from, to),
            _ => "",
        };
        let find = &mut tab.find;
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
        tab.search();
        self.draw(n);
        self.mark(n);
        self.page(|page| {
            let id = format!("find{n}");
            page.focus(&id, seat);
            page.message("select", &id, &with_seat(Vec::new(), seat));
        });
    }

    fn close_find(&mut self, n: u64) {
        if let Some(tab) = self.tabs.get_mut(&n) {
            tab.find.is_open = false;
            tab.find.goes_on = false;
            self.draw(n);
            self.mark(n);
            self.focus(n);
        }
    }

    /// Show where it was found. What is marked is only sent if it is something else.
    fn mark(&mut self, n: u64) {
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        let find = &mut tab.find;
        let marked = match find.is_open && !tab.document.is_large() {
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
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        tab.search();
        if goes_there {
            let at = find::next(&tab.find.all, tab.find.from);
            self.go_to(n, at, seat);
        }
        self.draw(n);
        self.mark(n);
    }

    fn go_to(&mut self, n: u64, at: Option<usize>, seat: &str) {
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        tab.find.at = at;
        if let Some((from, to)) = at.and_then(|at| tab.find.all.get(at).copied()) {
            self.select(n, from, to, seat);
        }
    }

    fn step(&mut self, n: u64, is_forward: bool, seat: &str) {
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        if tab.find.text.is_empty() {
            return self.open_find(n, false, seat);
        }
        if !tab.find.is_open {
            tab.search();
        }
        let (from, to) = tab.selection;
        let at = match is_forward {
            // Not the same again
            true if tab.found().is_some() => find::next(&tab.find.all, to),
            true => find::next(&tab.find.all, from),
            false => find::previous(&tab.find.all, from),
        };
        self.go_to(n, at, seat);
        if let Some(tab) = self.tabs.get_mut(&n) {
            tab.find.from = tab.selection.0;
        }
        self.draw(n);
        self.mark(n);
    }

    fn replace_one(&mut self, n: u64, seat: &str) {
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        let (from, to) = tab.selection;
        let is_same = text::slice(&tab.document.content.text, from, to) == tab.find.with;
        if tab.found().is_none() || is_same {
            return self.step(n, true, seat);
        }
        tab.find.from = from + tab.find.with.chars().count();
        tab.find.goes_on = true;
        let props = vec![
            val("ranges", format!("{from}-{to}")),
            val("text", &*tab.find.with),
        ];
        self.tell(n, "replace", props, seat);
    }

    fn replace_all(&mut self, n: u64, seat: &str) {
        let Some(tab) = self.tabs.get(&n).filter(|w| !w.find.all.is_empty()) else {
            return;
        };
        let all = &tab.find.all;
        let props = vec![
            val("ranges", find::ranges(all, 0, all.len())),
            val("text", &*tab.find.with),
        ];
        self.tell(n, "replace", props, seat);
    }

    // -- what people do ---------------------------------------------------------------------------

    /// Something from the menu, the toolbar or a key. Returns whether there is such a thing.
    fn act(&mut self, n: u64, name: &str, seat: &str) -> bool {
        let Some(tab) = self.tabs.get(&n) else {
            return false;
        };
        let is_rich = tab.document.is_rich();
        let is_large = tab.document.is_large();
        if STYLES.contains(&name) {
            self.format(n, val("style", name), seat);
            return is_rich;
        }
        let block = if name == "code-block" { "code" } else { name };
        if BLOCKS.iter().any(|(b, ..)| *b == block) {
            self.format(n, val("paragraph", block), seat);
            return is_rich;
        }
        if let Some(chosen) = name.strip_prefix("writing-") {
            self.choose_writing(n, chosen);
            return !is_large;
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
            "tab" => {
                let window = tab.window;
                let document = self.unnamed(false);
                self.show(document, Some(window), seat);
            }
            "in-tabs" => {
                let in_tabs = !self.settings.in_tabs;
                self.set("open-in-tabs", &in_tabs.to_string());
            }
            "settings" => self.preferences.show(seat, &self.out),
            "open" => {
                let mut props = vec![
                    val("parent", format!("w{}", tab.window)),
                    val("mode", "open"),
                    flag("multiple"),
                    val("filters", filters()),
                ];
                let folder = tab.document.folder.as_ref();
                props.extend(folder.map(|f| val("folder", f.to_string_lossy())));
                self.page(|page| page.put("file-dialog", &format!("from{n}"), &props));
            }
            "forget" => {
                self.recent.clear();
                self.set_recent();
                self.draw_all();
            }
            "close" => self.close(n),
            "close-window" => self.close_all(Closing::Window(tab.window)),
            "save" => self.save(n),
            "save-as" => self.save_as(n),
            "share" => self.share(n, seat),
            "duplicate" if !is_large => {
                let mut document = tab.document.clone();
                document.name = copy_name(&document.name);
                document.path = None;
                document.stamp = None;
                document.saved = None;
                document.is_gone = false;
                self.show(document, self.place(), seat);
            }
            "revert" if tab.document.path.is_some() => {
                match tab.document.is_changed() {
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
            "convert" if !is_large => match tab.document.content.has_styles() {
                true => self.ask(n, Ask::Plain),
                false => self.convert(n),
            },
            "wrap" => {
                let wraps = !self.settings.wraps;
                self.set("wrap", &wraps.to_string());
            }
            "mono" => {
                let family = match self.settings.family == settings::MONO {
                    true => "",
                    false => settings::MONO,
                };
                self.set("font-family", family);
            }
            "fonts" if !is_large => {
                self.page(|page| draw::fonts(n, tab, &self.settings, page));
                if let Some(tab) = self.tabs.get_mut(&n) {
                    tab.has_fonts = true;
                }
            }
            "larger" => self.resize(self.settings.size + 1),
            "smaller" => self.resize(self.settings.size - 1),
            "usual" => self.resize(SIZE),
            "toolbar" if is_rich => {
                let seat = with_seat(Vec::new(), seat);
                self.page(|page| page.message("customize", &format!("bar{n}"), &seat));
            }
            "full" => {
                let id = format!("w{}", tab.window);
                let is_full = self.windows.get(&tab.window).is_some_and(|w| w.is_full);
                self.page(|page| page.toggle_full(&id, is_full));
            }
            _ => return false,
        }
        true
    }

    fn resize(&mut self, size: i64) {
        let size = size.clamp(*SIZES.start(), *SIZES.end());
        self.set("font-size", &size.to_string());
    }

    /// Someone has chosen it in the panel.
    fn choose_font(&mut self, n: u64, props: &[Prop]) {
        let family = get(props, "family").unwrap_or_default();
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        let Kind::Rich(base) = &mut tab.document.kind else {
            let size = number(props, "size").map(|s| s.round() as i64);
            if let Some(size) = size.filter(|s| *s != self.settings.size) {
                self.resize(size);
            }
            if family != self.settings.family {
                self.set("font-family", family);
            }
            return;
        };
        // Other programs don't know what the fonts of our system are.
        let family = match family {
            "" => "Helvetica",
            settings::MONO => "Courier New",
            family => family,
        };
        if base.font == family {
            return;
        }
        family.clone_into(&mut base.font);
        tab.has_new_font = true;
        // The file has another one now.
        tab.document.saved = None;
        tab.is_drafted = false;
        tab.is_lost = false;
        self.draw(n);
    }

    fn set(&mut self, key: &'static str, value: &str) {
        self.preferences.set(key, value, &self.out);
        self.follow_settings();
    }

    fn follow_settings(&mut self) {
        let size = self.preferences.number("font-size").round() as i64;
        self.settings = Settings {
            wraps: self.preferences.is("wrap"),
            family: self.preferences.get("font-family").trim().to_owned(),
            size: size.clamp(*SIZES.start(), *SIZES.end()),
            writing: self.preferences.get("writing").to_owned(),
            in_tabs: self.preferences.is("open-in-tabs"),
        };
        self.draw_all();
    }

    /// Returns whether to go on.
    fn take(&mut self, input: Input) -> bool {
        match input {
            Input::End => return false,
            Input::Commands(commands) => {
                let is_new = byo_kit::formats::is_new(&commands);
                for command in commands {
                    self.command(command);
                }
                if is_new {
                    self.draw_all();
                }
            }
            Input::Done(id, done) => {
                if self.works.remove(&id).is_some_and(|w| w.is_shown) {
                    self.page(|page| page.remove("task", &format!("task{id}")));
                }
                match *done {
                    Done::Opened(path, result) => self.opened(path, result),
                    Done::Reloaded(n, before, Ok(document)) => {
                        let tab = self.tabs.get_mut(&n);
                        let is_following = tab.is_some_and(|t| std::mem::take(&mut t.is_following));
                        let tab = self.tabs.get(&n);
                        // Someone may have gone on typing.
                        match tab.is_some_and(|t| t.document.content != before) {
                            // This asks which version it should be.
                            true if is_following => self.check(n),
                            true => self.ask(n, Ask::Revert),
                            false if is_following => self.follow(n, document),
                            false => self.replace(n, document),
                        }
                    }
                    Done::Reloaded(n, _, Err(why)) => {
                        if let Some(tab) = self.tabs.get_mut(&n) {
                            tab.is_following = false;
                        }
                        let title = tr!("The file couldn’t be opened").to_owned();
                        self.ask(n, Ask::Error(title, why));
                    }
                    Done::Saved(n, path, content, result) => {
                        self.written(n, path, content, result);
                    }
                }
            }
        }
        !(self.tabs.is_empty() && self.works.is_empty() && !self.preferences.is_open())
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

    /// The files that were dropped on a text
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
                "activate" if self.tabs.is_empty() => {
                    self.create(false);
                }
                "action" if get(props, "name") == Some("settings") => {
                    self.preferences.show(seat, &self.out);
                }
                "action" => {
                    self.create(get(props, "name") == Some("rich"));
                }
                "quit" => self.close_all(Closing::Everything),
                _ => return false,
            }
            return true;
        }
        if (id, kind) == ("set-recent", "change") {
            let paths = get(props, "value").unwrap_or_default().lines();
            let paths = paths.filter(|l| l.starts_with('/')).take(RECENT);
            self.recent = paths.map(str::to_owned).collect();
            self.draw_all();
            return true;
        }
        match self.preferences.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { .. } => {
                self.follow_settings();
                return true;
            }
        }
        let at = id.find(|c: char| c.is_ascii_digit()).unwrap_or(id.len());
        let (part, rest) = id.split_at(at);
        let (number_text, rest) = rest.split_once('-').unwrap_or((rest, ""));
        let n = number_text.parse().unwrap_or(0);
        match part {
            "tab" => return self.tab_event(kind, id, props),
            "w" | "tabs" | "frame" => return self.window_event(part, kind, n, props),
            _ => {}
        }
        let Some(tab) = self.tabs.get_mut(&n) else {
            return false;
        };
        if !seat.is_empty() {
            seat.clone_into(&mut tab.seat);
        }
        // What was asked or shown before may still say something.
        let is_current = match part {
            "text" | "lines" => rest == tab.round.to_string(),
            "ask" => tab.ask.is_some() && rest == tab.asked.to_string(),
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
                tab.look = Look {
                    styles: all.fold(0, |sum, (i, _)| sum | 1 << i),
                    block: Block::from_name(paragraph).unwrap_or_default(),
                    link: get(props, "link").unwrap_or_default().to_owned(),
                };
                self.draw(n);
            }
            ("text", "selection") => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                let (from, to) = (at("from"), at("to"));
                tab.selection = (from, to.max(from));
                tab.caret = at("caret");
                tab.place = text::place(&tab.document.content.text, tab.caret);
                if tab.find.is_open {
                    tab.find.at = tab.found();
                }
                self.draw(n);
                self.mark(n);
            }
            ("lines", "range") => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                tab.range = (at("first"), at("last") + 1);
                self.draw(n);
            }
            ("lines", "select") => {
                let line = number(props, "current").unwrap_or(0.0) as usize;
                tab.place = (line + 1, 1);
                if let Kind::Large(starts) = &tab.document.kind {
                    let start = starts.get(line).copied().unwrap_or(0);
                    let at = tab.document.content.text[..start].chars().count();
                    tab.selection = (at, at);
                }
                self.draw(n);
            }
            ("do", "press" | "activate") => {
                // Those in menus have another name.
                if let Some(name) = rest.strip_suffix("-p") {
                    // Otherwise, it would turn that off.
                    let block = if name == "code-block" { "code" } else { name };
                    let is_same = tab.look.block.name() == block;
                    return (is_same && name != "plain") || self.act(n, name, seat);
                }
                let name = rest.strip_suffix("-m").unwrap_or(rest);
                return self.act(n, name, seat);
            }
            ("para", "press") => {
                let block = tab.look.block;
                self.page(|page| draw::styles(n, block, seat, page));
            }
            ("styles", "close") => self.page(|page| page.remove("popup", id)),
            ("body", "keydown") => return self.key(n, props, seat),
            ("over", "keydown") => return self.find_key(n, props, seat),
            ("find", "input") => {
                let text = get(props, "value").unwrap_or_default();
                text.clone_into(&mut tab.find.text);
                self.find(n, true, seat);
            }
            ("with", "input") => {
                let text = get(props, "value").unwrap_or_default();
                text.clone_into(&mut tab.find.with);
            }
            ("case", "change") => {
                tab.find.has_case = get(props, "checked") == Some("true");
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
            ("ask", "press") => {
                let answer = Answer::of(props);
                self.answer(n, answer.button, answer.text, seat);
            }
            ("fonts", "input") => {}
            ("fonts", "change") => self.choose_font(n, props),
            ("fonts", "close") => {
                tab.has_fonts = false;
                self.page(|page| page.remove("font-dialog", id));
            }
            ("share", "done" | "close") => self.page(|page| page.remove("share", id)),
            ("from" | "to", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                let paths = get(props, "paths").unwrap_or_default().lines();
                let mut paths = paths.map(PathBuf::from);
                match (part, kind) {
                    ("from", "select") => self.open(paths.collect()),
                    ("to", "select") => {
                        if let Some(tab) = self.tabs.get_mut(&n) {
                            tab.target = paths.next();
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
        self.page(|page| page.resize(id, props));
    }

    /// The text has changed.
    fn typed(&mut self, n: u64, props: &[Prop], seat: &str) {
        let Some(tab) = self.tabs.get_mut(&n) else {
            return;
        };
        let of = |name| get(props, name).unwrap_or_default().to_owned();
        tab.document.content = Content {
            text: of("value"),
            spans: of("spans"),
            paragraphs: of("paragraphs"),
        };
        tab.is_drafted = false;
        tab.is_lost = false;
        tab.count();
        if tab.find.is_open {
            // The field has moved what was marked, or lost it.
            tab.find.marked = "?".into();
            let goes_on = std::mem::take(&mut tab.find.goes_on);
            return self.find(n, goes_on, seat);
        }
        self.draw(n);
    }

    fn key(&mut self, n: u64, props: &[Prop], seat: &str) -> bool {
        let found = byo_kit::menus::pressed(&MENUS, props);
        match found {
            Some(name) => self.act(n, name, seat),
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

fn remove_draft(tab: &mut Tab) {
    if std::mem::take(&mut tab.has_draft)
        && let Err(e) = std::fs::remove_file(&tab.draft)
    {
        tracing::warn!("can't remove a draft: {e}");
    }
    tab.is_drafted = false;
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
        // Translators: The name of a file that was duplicated, without its ending
        Some((stem, end)) if !stem.is_empty() => {
            format!("{}.{end}", tr!("{name} copy", name = stem))
        }
        _ => tr!("{name} copy", name),
    }
}

/// Until its window is closed
pub fn run(io: Io, args: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let out = SharedOut::new(io.output);
    let mut editor = Editor::new(out, sender.clone(), doc::drafts_folder());
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)))
        });
        drop(sender.send(Input::End));
    });
    let args = args.into_iter();
    let (settings, args): (Vec<_>, Vec<_>) = args.partition(|a| a == "--settings");
    let args = args.into_iter();
    let (options, paths): (Vec<_>, Vec<_>) = args.partition(|a| a == "--rich");
    let paths = paths.into_iter().map(PathBuf::from);
    let paths = paths.map(|p| std::path::absolute(&p).unwrap_or(p));
    let paths: Vec<PathBuf> = paths.collect();
    editor.restore();
    let is_empty = paths.is_empty() && editor.tabs.is_empty() && settings.is_empty();
    if !options.is_empty() || is_empty {
        editor.create(!options.is_empty());
    }
    if !settings.is_empty() {
        editor.preferences.show("", &editor.out);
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
    0
}

#[cfg(test)]
mod tests;
