//! Translates the texts of apps in `.po` files. `byo_strings` reads, writes, checks and merges them. See `TRANSLATIONS.md`.

mod doc;
mod draw;
mod memory;
mod plurals;
mod settings;
mod tools;
mod words;

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::find::simplify;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::{get, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::text_tools::TextTools;
use byo_kit::{here, language, ranges, tr, tr_later, trn, uri};
use byo_strings::document::{Document, Entry};
use byo_strings::glossary::Glossary;
use byo_strings::project::Project;

use doc::{Doc, Group, Stamp, State, Translator, name_of, state_of};
use memory::{Memory, Suggestion};

const APP: &str = "org.byo.Translations";
/// The domain of its settings
const DOMAIN: &str = "translations";

/// How often it looks at the file
const TICK: Duration = Duration::from_secs(1);

/// How many files it remembers
const RECENT: usize = 10;

/// A list with one thing per file
const LIST: &str = "text/uri-list";

/// How many suggestions have a key
const KEYS: usize = 3;

enum Input {
    Commands(Vec<Command>),
    /// What was found in other files, for the one that is open. The number is which search it was.
    Memory(u64, Memory),
    End,
}

/// Which texts are in the list
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Untranslated,
    NeedsWork,
    Problems,
}

const FILTERS: [(&str, Filter); 4] = [
    ("all", Filter::All),
    ("untranslated", Filter::Untranslated),
    ("needs-work", Filter::NeedsWork),
    ("problems", Filter::Problems),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    File,
    /// What there is to do comes first.
    State,
    Alphabet,
}

const SORTS: [(&str, Sort); 3] = [
    ("by-file", Sort::File),
    ("by-state", Sort::State),
    ("by-text", Sort::Alphabet),
];

/// What someone is asked
#[derive(Debug, Clone, PartialEq)]
enum Ask {
    Unsaved,
    /// Someone else has changed the file, which is like this now.
    Changed(Stamp),
    /// The same, but it was only noticed when saving.
    Conflict(PathBuf),
    Revert,
    /// Only something to read
    Told,
    /// The writing tools are off.
    NoTools,
}

/// What happens once the file is saved, or doesn't have to be
#[derive(Debug, Clone, PartialEq, Default)]
enum Then {
    #[default]
    Nothing,
    Close,
    Quit,
    Open(PathBuf),
    HandOver,
}

/// Which files the dialog is for
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choosing {
    Open,
    Template,
    Save,
    Update,
    Source,
    Glossary,
}

/// The sheet for the language of a file
#[derive(Debug, Clone, PartialEq)]
struct LanguageSheet {
    /// It makes a new translation from the template that is open.
    is_new: bool,
    code: String,
    forms: String,
    error: String,
}

struct App {
    out: SharedOut,
    sender: Sender<Input>,
    client: String,
    is_open: bool,
    is_full: bool,
    is_over: bool,
    width: f64,
    settings: Settings,
    recent: Vec<String>,
    tools: TextTools,
    doc: Option<Doc>,
    /// The entry that is shown
    current: Option<usize>,
    /// Entries in the list, in its order
    shown: Vec<usize>,
    /// Places in the list that are selected
    selected: Vec<usize>,
    /// Which places the list needs
    range: Range<usize>,
    filter: Filter,
    sort: Sort,
    query: String,
    /// The number of the field to search in, as another one is needed to empty it
    finder: u64,
    /// The list is shown, if there isn't enough space for more.
    has_side: bool,
    memory: Memory,
    /// Which search for other files counts
    loading: u64,
    suggestions: Vec<Suggestion>,
    glossary: Option<(PathBuf, Glossary)>,
    /// What arguments are in the preview, by their names
    values: BTreeMap<String, String>,
    /// The number that plurals are shown with
    carets: HashMap<usize, (usize, usize)>,
    /// The form that someone writes
    form: usize,
    work: Option<tools::Work>,
    proof: Option<tools::Proof>,
    /// The request for a session with an agent
    handing: Option<u64>,
    asks: Option<Ask>,
    then: Then,
    sheet: Option<LanguageSheet>,
    choosing: Option<Choosing>,
    pasting: HashMap<u64, String>,
    next: u64,
    drawn: draw::Drawn,
}

fn filters() -> String {
    format!("{}:*.po *.pot;{}:*", tr!("Translations"), tr!("All files"))
}

fn templates() -> String {
    format!("{}:*.pot *.po;{}:*", tr!("Templates"), tr!("All files"))
}

impl App {
    fn new(out: SharedOut, client: String, sender: Sender<Input>) -> Self {
        byo_kit::formats::observe(&out);
        let settings = Settings::new(
            here!(),
            DOMAIN,
            APP,
            tr_later!("Translations"),
            &settings::CARDS,
        );
        settings.start(&out);
        out.batch(|em| {
            em.observe_many(&["writing-tools"])?;
            em.upsert("app", "main", &[val("app-id", APP)])?;
            let props = [val("domain", DOMAIN), val("key", "recent")];
            em.upsert("setting", "set-recent", &props)
        });
        Self {
            out,
            sender,
            client,
            is_open: false,
            is_full: false,
            is_over: false,
            width: 0.0,
            settings,
            recent: Vec::new(),
            tools: TextTools::default(),
            doc: None,
            current: None,
            shown: Vec::new(),
            selected: Vec::new(),
            range: 0..30,
            filter: Filter::All,
            sort: Sort::File,
            query: String::new(),
            finder: 0,
            has_side: false,
            memory: Memory::default(),
            loading: 0,
            suggestions: Vec::new(),
            glossary: None,
            values: BTreeMap::new(),
            carets: HashMap::new(),
            form: 0,
            work: None,
            proof: None,
            handing: None,
            asks: None,
            then: Then::Nothing,
            sheet: None,
            choosing: None,
            pasting: HashMap::new(),
            next: 0,
            drawn: draw::Drawn::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn open(&mut self, seat: &str) {
        if self.is_open {
            let seat = (!seat.is_empty()).then(|| val("seat", seat));
            return self.page(|page| page.message("activate", "w", seat.as_slice()));
        }
        self.is_open = true;
        self.page(draw::window);
        self.draw();
        self.page(|page| page.focus("body", seat));
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
        }
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    // -- Files ---------------------------------------------------------------------------------

    fn translator(&self) -> Translator {
        Translator {
            name: self.settings.get("name").to_owned(),
            email: self.settings.get("email").to_owned(),
        }
    }

    /// Open a file, and ask first if something isn't saved.
    fn open_file(&mut self, path: &Path, seat: &str) {
        let is_there = self.doc.as_ref().and_then(|d| d.path.as_deref()) == Some(path);
        if is_there || !self.may_leave(Then::Open(path.to_owned())) {
            return;
        }
        match Doc::open(path) {
            Ok(doc) => {
                self.remember(path);
                let is_template = doc.is_template();
                self.show_doc(doc, seat);
                if is_template {
                    self.ask_language(true);
                }
            }
            Err(why) => {
                let name = name_of(path);
                self.tell(&tr!("“{name}” can’t be opened", name), &why);
            }
        }
    }

    /// Whether what is open can be closed now. Otherwise, someone is asked, and `then` comes after that.
    fn may_leave(&mut self, then: Then) -> bool {
        if self.doc.as_ref().is_none_or(|d| !d.is_changed()) {
            return true;
        }
        self.then = then;
        self.ask(Ask::Unsaved);
        false
    }

    fn show_doc(&mut self, doc: Doc, seat: &str) {
        self.end_work();
        self.close_sheet();
        self.doc = Some(doc);
        self.filter = Filter::All;
        self.query.clear();
        self.finder += 1;
        self.current = None;
        self.values.clear();
        self.memory = Memory::default();
        self.drawn.clear_page(&self.out);
        self.look_around();
        self.list();
        let first = self.shown.first().copied();
        self.current = first;
        self.chosen();
        if let Some(i) = first {
            self.selected = vec![0];
            self.focus_text(i, seat);
        }
        self.has_side = true;
        self.draw();
    }

    /// Find the glossary and the other files in this language.
    fn look_around(&mut self) {
        let Some(doc) = &self.doc else {
            return;
        };
        let place = doc.path.clone().or_else(|| {
            let (folder, name) = doc.suggested();
            Some(folder?.join(name))
        });
        let language = doc.language.clone();
        self.glossary = None;
        self.loading += 1;
        if language.is_empty() {
            self.memory = Memory::default();
            return;
        }
        let chosen = self.settings.get("glossaries").lines();
        let chosen = chosen.filter_map(|l| l.split_once('='));
        let chosen = chosen
            .filter(|(l, _)| *l == language)
            .map(|(_, p)| p.into());
        let near = place.as_ref().and_then(|p| memory::glossary(p, &language));
        let all = chosen.chain(near);
        let mut all = all.filter_map(|p: PathBuf| Some((p.clone(), Glossary::open(&p)?)));
        self.glossary = all.next();
        if !self.settings.is("suggest") {
            self.memory = Memory::default();
            return;
        }
        let Some(place) = place else {
            return;
        };
        let (sender, number) = (self.sender.clone(), self.loading);
        std::thread::spawn(move || {
            let memory = Memory::load(&place, &language);
            drop(sender.send(Input::Memory(number, memory)));
        });
    }

    fn remember(&mut self, path: &Path) {
        let path = path.to_string_lossy().into_owned();
        if self.recent.first() == Some(&path) || path.contains('\n') {
            return;
        }
        self.recent.retain(|r| *r != path);
        self.recent.insert(0, path);
        self.recent.truncate(RECENT);
        self.set_recent();
    }

    fn set_recent(&self) {
        let props = [val("value", self.recent.join("\n")), val("type", "list")];
        self.page(|page| page.message("set", "set-recent", &props));
    }

    fn save(&mut self) {
        let Some(doc) = &self.doc else {
            return;
        };
        let Some(path) = doc.path.clone() else {
            return self.choose_file(Choosing::Save);
        };
        let now = Stamp::of(&path);
        if now.is_some() && now != doc.stamp {
            return self.ask(Ask::Conflict(path));
        }
        self.save_to(&path);
    }

    fn save_to(&mut self, path: &Path) {
        let translator = self.translator();
        let Some(doc) = &mut self.doc else {
            return;
        };
        let is_other = doc.path.as_deref() != Some(path);
        if let Err(why) = doc.save(path, &translator) {
            self.then = Then::Nothing;
            return self.tell(tr!("The file can’t be saved"), &why);
        }
        if is_other {
            self.remember(path);
            self.look_around();
            self.chosen();
        }
        self.draw();
        self.go_on();
    }

    /// What was waiting for the file
    fn go_on(&mut self) {
        match std::mem::take(&mut self.then) {
            Then::Nothing => {}
            Then::Close => self.close(),
            Then::Quit => {
                self.close();
                self.is_over = true;
            }
            Then::Open(path) => {
                // It was saved, or nobody wants it.
                self.doc = None;
                self.open_file(&path, "");
            }
            Then::HandOver => self.hand_over(),
        }
    }

    fn close(&mut self) {
        self.end_work();
        self.close_sheet();
        self.stop_choosing();
        self.doc = None;
        self.is_open = false;
        self.drawn.clear_page(&self.out);
        let mut drawn = std::mem::take(&mut self.drawn);
        self.page(|page| {
            drawn.doing.end(page);
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
    }

    fn reload(&mut self) {
        let Some(path) = self.doc.as_ref().and_then(|d| d.path.clone()) else {
            return;
        };
        match Doc::open(&path) {
            Ok(doc) => {
                let old = self.current.and_then(|i| self.doc.as_ref()?.entry(i));
                let key = old.map(Entry::key);
                self.end_work();
                let same = doc
                    .document
                    .entries
                    .iter()
                    .position(|e| Some(e.key()) == key);
                self.doc = Some(doc);
                self.current = same;
                self.drawn.clear_page(&self.out);
                self.list();
                self.chosen();
                self.draw();
            }
            Err(why) => {
                let name = name_of(&path);
                self.tell(&tr!("“{name}” can’t be opened", name), &why);
            }
        }
    }

    /// Look whether someone else has changed the file.
    fn tick(&mut self) {
        if self.asks.is_some() {
            return;
        }
        let Some(doc) = &mut self.doc else {
            return;
        };
        let Some(path) = &doc.path else {
            return;
        };
        let now = Stamp::of(path);
        if now.is_none() {
            if !doc.is_gone {
                doc.is_gone = true;
                self.draw();
            }
            return;
        }
        let was_gone = std::mem::take(&mut doc.is_gone);
        if now == doc.stamp {
            if was_gone {
                self.draw();
            }
            return;
        }
        match now {
            Some(stamp) if doc.is_changed() => self.ask(Ask::Changed(stamp)),
            _ => self.reload(),
        }
    }

    // -- Asking --------------------------------------------------------------------------------

    fn tell(&mut self, title: &str, text: &str) {
        self.asks = Some(Ask::Told);
        self.page(|page| Alert::new(title).text(text).parent("w").put("ask", page));
    }

    fn ask(&mut self, ask: Ask) {
        let name = self.doc.as_ref().map(Doc::name).unwrap_or_default();
        let alert = match &ask {
            Ask::Unsaved => Alert::new(&tr!("Do you want to save the changes to “{name}”?", name))
                .text(tr!("Your changes will be lost if you don’t save them."))
                .button("save", tr!("Save"))
                .danger("drop", tr!("Don’t Save"))
                .cancel(),
            Ask::Changed(_) | Ask::Conflict(_) => {
                let text =
                    tr!("You have unsaved changes, and another program has changed the file, too.");
                let alert = Alert::new(&tr!("“{name}” has been changed", name)).text(text);
                match ask {
                    Ask::Conflict(_) => alert
                        .danger("replace", tr!("Replace"))
                        .button("reload", tr!("Discard My Changes"))
                        .cancel(),
                    _ => alert
                        .button("keep", tr!("Keep My Changes"))
                        .danger("reload", tr!("Discard My Changes")),
                }
            }
            Ask::Revert => Alert::new(&tr!("Revert “{name}” to the saved version?", name))
                .text(tr!("All changes since then will be lost."))
                .danger("reload", tr!("Revert"))
                .cancel(),
            Ask::NoTools => Alert::new(tr!("Writing Tools aren’t available"))
                .text(tr!("Check the Writing Tools settings."))
                .button("provider", tr!("Open Settings"))
                .cancel(),
            Ask::Told => return,
        };
        self.asks = Some(ask);
        self.page(|page| alert.parent("w").put("ask", page));
    }

    fn answer(&mut self, button: &str) {
        self.page(|page| page.remove("alert", "ask"));
        let Some(ask) = self.asks.take() else {
            return;
        };
        match (ask, button) {
            (Ask::Unsaved, "save") => self.save(),
            (Ask::Unsaved, "drop") => {
                if self.then == Then::HandOver {
                    self.then = Then::Nothing;
                } else {
                    self.go_on();
                }
            }
            (Ask::Changed(stamp), "keep") => {
                if let Some(doc) = &mut self.doc {
                    doc.stamp = Some(stamp);
                }
            }
            (Ask::Conflict(path), "replace") => self.save_to(&path),
            (Ask::Changed(_) | Ask::Conflict(_) | Ask::Revert, "reload") => {
                self.then = Then::Nothing;
                self.reload();
            }
            (Ask::NoTools, "provider") => self.show_provider(),
            _ => self.then = Then::Nothing,
        }
    }

    fn show_provider(&mut self) {
        let (seq, props) = (self.number(), [val("url", "byo-settings:writing")]);
        self.out
            .batch(|em| em.request("open", seq, "apps:opener", &props));
    }

    fn choose_file(&mut self, what: Choosing) {
        self.stop_choosing();
        let mut props = vec![val("parent", "w")];
        let doc = self.doc.as_ref();
        let suggested = doc.map(Doc::suggested);
        let (mode, title) = match what {
            Choosing::Open => ("open", tr!("Open Translation")),
            Choosing::Template => ("open", tr!("Choose a Template")),
            Choosing::Save => ("save", tr!("Save Translation")),
            Choosing::Update => ("open", tr!("Choose a Template")),
            Choosing::Source => ("folder", tr!("Choose the Folder of the Program")),
            Choosing::Glossary => ("open", tr!("Choose a Glossary")),
        };
        props.extend([val("mode", mode), val("title", title)]);
        let mut folder = suggested.as_ref().and_then(|(f, _)| f.clone());
        match what {
            Choosing::Open => props.push(val("filters", filters())),
            Choosing::Template => props.push(val("filters", templates())),
            Choosing::Update => {
                props.push(val("filters", templates()));
                // Where they are in our repository
                let near = folder.as_ref().and_then(|f| f.parent());
                let near = near.map(|f| f.join("templates")).filter(|f| f.is_dir());
                folder = near.or(folder);
            }
            Choosing::Save => {
                let name = suggested.map(|(_, name)| name).unwrap_or_default();
                props.extend([val("name", name), val("filters", filters())]);
            }
            Choosing::Glossary => {
                props.push(val("filters", format!("{}:*.toml", tr!("Glossaries"))));
            }
            Choosing::Source => {}
        }
        props.extend(folder.map(|f| val("folder", f.to_string_lossy())));
        self.choosing = Some(what);
        self.page(|page| page.put("file-dialog", "file", &props));
    }

    fn stop_choosing(&mut self) -> Option<Choosing> {
        let what = self.choosing.take()?;
        self.page(|page| page.remove("file-dialog", "file"));
        Some(what)
    }

    fn chose_file(&mut self, path: &Path, seat: &str) {
        match self.stop_choosing() {
            Some(Choosing::Open | Choosing::Template) => self.open_file(path, seat),
            Some(Choosing::Save) => self.save_to(path),
            Some(Choosing::Update) => match Doc::open(path) {
                Ok(template) => self.update(&template.document),
                Err(why) => {
                    let name = name_of(path);
                    self.tell(&tr!("“{name}” can’t be opened", name), &why);
                }
            },
            Some(Choosing::Source) => self.update_from_source(path),
            Some(Choosing::Glossary) => self.choose_glossary(path),
            None => {}
        }
    }

    fn choose_glossary(&mut self, path: &Path) {
        let language = self.doc.as_ref().map(|d| d.language.clone());
        let Some(language) = language.filter(|l| !l.is_empty()) else {
            return;
        };
        if Glossary::open(path).is_none() {
            return self.tell(
                tr!("The glossary can’t be read"),
                tr!("A glossary is a TOML file with a list of terms."),
            );
        }
        let old = self.settings.get("glossaries").lines();
        let old = old.filter(|l| l.split_once('=').is_none_or(|(l, _)| l != language));
        let mut all: Vec<String> = old.map(str::to_owned).collect();
        all.push(format!("{language}={}", path.display()));
        self.settings.set("glossaries", &all.join("\n"), &self.out);
        self.look_around();
        self.draw();
    }

    // -- Updating ------------------------------------------------------------------------------

    fn update_from_source(&mut self, folder: &Path) {
        let root = folder.ancestors().find(|f| f.join("libs/strings").is_dir());
        let project = Project {
            root: root.unwrap_or(folder).to_owned(),
        };
        let common = match root {
            Some(_) => project.common(),
            None => Document::default(),
        };
        match project.extract(folder, &common) {
            Ok(program) if !program.template.entries.is_empty() => self.update(&program.template),
            Ok(_) => self.tell(
                tr!("No texts found"),
                tr!("The folder has to be that of a Rust program with texts in tr!."),
            ),
            Err(e) => self.tell(tr!("The folder can’t be read"), &doc::explain(&e)),
        }
    }

    fn update(&mut self, template: &Document) {
        let memory = self.memory.exact();
        let Some(doc) = &mut self.doc else {
            return;
        };
        let key = self.current.and_then(|i| doc.entry(i)).map(Entry::key);
        let report = doc.update(template, &memory);
        let same = doc
            .document
            .entries
            .iter()
            .position(|e| Some(e.key()) == key);
        self.current = same;
        self.end_work();
        self.drawn.clear_page(&self.out);
        self.list();
        self.chosen();
        self.draw();
        let mut lines = vec![
            trn!("{count} new text", "{count} new texts", report.new),
            trn!(
                "{count} similar text, which needs work",
                "{count} similar texts, which need work",
                report.similar
            ),
            trn!("{count} text removed", "{count} texts removed", report.gone),
        ];
        let is_new = [report.new, report.similar, report.gone];
        let mut is_new = is_new.iter();
        lines.retain(|_| is_new.next().is_some_and(|n| *n > 0));
        let title = match lines.is_empty() {
            true => tr!("The translation is up to date"),
            false => tr!("The translation has been updated"),
        };
        if report.untranslated > 0 {
            lines.push(trn!(
                "{count} text is untranslated",
                "{count} texts are untranslated",
                report.untranslated
            ));
        }
        self.tell(title, &lines.join("\n"));
    }

    // -- The language --------------------------------------------------------------------------

    fn ask_language(&mut self, is_new: bool) {
        let Some(doc) = &self.doc else {
            return;
        };
        let own = language::plain(&language::system());
        let code = match &*doc.language {
            "" if is_new && !own.starts_with("en") => plurals::codes()
                .into_iter()
                .find(|c| *c == own || *c == language::main_part(&own))
                .unwrap_or_default(),
            code => code.to_owned(),
        };
        let forms = match doc.plural_forms() {
            line if !is_new && !line.is_empty() => line.to_owned(),
            _ => self.usual_forms(&code),
        };
        self.sheet = Some(LanguageSheet {
            is_new,
            code,
            forms,
            error: String::new(),
        });
        self.drawn.sheet.clear();
        self.draw();
    }

    /// What the glossary says, or else what is usual
    fn usual_forms(&self, code: &str) -> String {
        let place = self.doc.as_ref().and_then(|d| d.path.as_ref());
        let path = place.and_then(|p| memory::glossary(p, code));
        let found = path
            .and_then(|p| Glossary::open(&p))
            .map(|g| g.plural_forms);
        let found = found.filter(|f| !f.is_empty());
        found.unwrap_or_else(|| plurals::usual(code).unwrap_or_default().to_owned())
    }

    fn close_sheet(&mut self) {
        if self.sheet.take().is_some() {
            self.drawn.sheet.clear();
            self.page(|page| page.remove("app-window", "language"));
        }
    }

    fn confirm_language(&mut self, seat: &str) {
        let usual = self.sheet.as_ref().map(|s| self.usual_forms(&s.code));
        let Some(sheet) = &mut self.sheet else {
            return;
        };
        if !doc::is_code(&sheet.code) {
            sheet.error = tr!("Choose a language").to_owned();
            return self.draw();
        }
        if sheet.forms.trim().is_empty() {
            sheet.forms = usual.unwrap_or_default();
        }
        if byo_kit::localized::plural::Forms::read(&sheet.forms).is_none() {
            sheet.error = tr!("The plural forms aren’t valid").to_owned();
            return self.draw();
        }
        let sheet = sheet.clone();
        self.close_sheet();
        let Some(doc) = &mut self.doc else {
            return;
        };
        if sheet.is_new {
            let new = doc.translate_into(&sheet.code, &sheet.forms);
            self.show_doc(new, seat);
        } else {
            doc.set_language(&sheet.code, &sheet.forms);
            self.drawn.clear_page(&self.out);
            self.look_around();
            self.list();
            self.chosen();
            self.draw();
        }
    }

    // -- The list ------------------------------------------------------------------------------

    /// Find out what is in the list. What is changed later stays there until the next time, so that nothing moves away while someone
    /// works on it.
    fn list(&mut self) {
        let Some(doc) = &self.doc else {
            self.shown.clear();
            return;
        };
        let query = simplify(self.query.trim());
        let has = |text: &str| simplify(text).contains(&query);
        let is_found = |e: &Entry| {
            let more = [&e.plural, &e.context].into_iter().flatten();
            let all = [&e.id].into_iter().chain(more).chain(&e.texts);
            let mut all = all.chain(&e.notes).chain(&e.comments);
            query.is_empty() || all.any(|t| has(t))
        };
        let fits = |i: usize, e: &Entry| match self.filter {
            Filter::All => true,
            Filter::Untranslated => state_of(e) == State::Untranslated,
            Filter::NeedsWork => state_of(e) == State::NeedsWork,
            Filter::Problems => !doc.problems[i].is_empty(),
        };
        let all = doc.document.entries.iter().enumerate();
        let all = all.filter(|(i, e)| !e.is_obsolete && fits(*i, e) && is_found(e));
        self.shown = all.map(|(i, _)| i).collect();
        let entry = |i: &usize| &doc.document.entries[*i];
        match self.sort {
            Sort::File => {}
            Sort::State => self.shown.sort_by_key(|i| state_of(entry(i))),
            Sort::Alphabet => self.shown.sort_by_cached_key(|i| simplify(&entry(i).id)),
        }
        let place = self.place();
        self.selected = place.into_iter().collect();
    }

    /// Where the current one is in the list
    fn place(&self) -> Option<usize> {
        let current = self.current?;
        self.shown.iter().position(|i| *i == current)
    }

    fn set_filter(&mut self, filter: Filter) {
        self.filter = filter;
        self.list();
        self.draw();
    }

    /// Another entry is shown.
    fn chosen(&mut self) {
        self.carets.clear();
        self.form = 0;
        self.suggestions = match (&self.doc, self.current) {
            (Some(doc), Some(i)) if !doc.is_template() => self.memory.suggest(&doc.document, i),
            _ => Vec::new(),
        };
    }

    fn focus_text(&self, i: usize, seat: &str) {
        let can_write = self.doc.as_ref().is_some_and(|d| !d.is_template());
        if can_write && !self.is_narrow() {
            self.page(|page| page.focus(&format!("text-{i}-0"), seat));
        }
    }

    /// Show one of the list, by someone who writes.
    fn go(&mut self, place: usize, seat: &str) {
        let Some(i) = self.shown.get(place).copied() else {
            return;
        };
        self.current = Some(i);
        self.selected = vec![place];
        self.has_side = false;
        self.chosen();
        self.draw();
        self.page(|page| page.message("reveal", "list", &[val("index", place.to_string())]));
        self.focus_text(i, seat);
    }

    /// The next one in the list, or the one before
    fn neighbor(&self, is_next: bool) -> Option<usize> {
        match (self.place(), is_next) {
            (None, _) => (!self.shown.is_empty()).then_some(0),
            (Some(place), true) => Some(place + 1).filter(|p| *p < self.shown.len()),
            (Some(place), false) => place.checked_sub(1),
        }
    }

    /// The next one that isn't done yet, and after the last one from the start again
    fn unfinished(&self, is_next: bool) -> Option<usize> {
        let doc = self.doc.as_ref()?;
        let count = self.shown.len();
        let from = self.place().unwrap_or(count.saturating_sub(1));
        let steps = 1..=count;
        let mut all = steps.map(|n| match is_next {
            true => (from + n) % count,
            false => (from + count - n) % count,
        });
        all.find(|place| {
            let i = self.shown[*place];
            Some(i) != self.current && doc.entry(i).is_some_and(|e| !e.is_done())
        })
    }

    // -- Changing ------------------------------------------------------------------------------

    /// Change the current entry, and show it.
    fn change(&mut self, group: Group, f: impl FnOnce(&mut Entry)) -> bool {
        let (Some(doc), Some(i)) = (&mut self.doc, self.current) else {
            return false;
        };
        if doc.is_template() {
            return false;
        }
        doc.change(i, group, f);
        self.draw();
        true
    }

    /// Someone writes a translation. What was only a suggestion is theirs then, but still needs someone to approve it.
    fn typed(&mut self, i: usize, form: usize, text: &str) {
        if self.current != Some(i) {
            return;
        }
        self.form = form;
        let group = Group::Field(i, format!("text-{form}"));
        self.change(group, |e| {
            if let Some(old) = e.texts.get_mut(form) {
                text.clone_into(old);
            }
        });
    }

    fn approve(&mut self) {
        self.change(Group::Alone, |e| e.is_fuzzy = false);
    }

    fn copy_source(&mut self) {
        self.change(Group::Alone, |e| {
            let many = e.plural.clone().unwrap_or_else(|| e.id.clone());
            let count = e.texts.len();
            for (form, text) in e.texts.iter_mut().enumerate() {
                let is_one = form == 0 && count > 1;
                text.clone_from(if is_one { &e.id } else { &many });
            }
        });
    }

    fn take(&mut self, number: usize) -> bool {
        let Some(suggestion) = self.suggestions.get(number).cloned() else {
            return false;
        };
        // Only what is exactly the same is right without anyone looking at it, and someone did by taking it.
        self.change(Group::Alone, |e| {
            e.texts = suggestion.texts;
            e.is_fuzzy = suggestion.likeness < 1.0;
        })
    }

    /// Put something where the caret is.
    fn insert(&mut self, text: &str, seat: &str) {
        let Some(i) = self.current else {
            return;
        };
        let form = self.form;
        let entry = self.doc.as_ref().and_then(|d| d.entry(i));
        let Some(old) = entry.and_then(|e| e.texts.get(form)) else {
            return;
        };
        let count = old.chars().count();
        let (from, to) = self.carets.get(&form).copied().unwrap_or((count, count));
        let (from, to) = (from.min(count), to.min(count));
        let (from, to) = (from.min(to), from.max(to));
        let field = format!("text-{i}-{form}");
        // The field does it, so that one can take it back there, and says what it has then.
        let props = [val("ranges", format!("{from}-{to}")), val("text", text)];
        let caret = (from + text.chars().count()).to_string();
        let mut select = vec![val("from", caret.as_str()), val("to", caret.as_str())];
        select.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| {
            page.message("replace", &field, &props);
            page.focus(&field, seat);
            page.message("select", &field, &select);
        });
    }

    fn go_back(&mut self, is_undo: bool) {
        let Some(doc) = &mut self.doc else {
            return;
        };
        match doc.go_back(is_undo) {
            Some(i) => {
                if self.current != Some(i) {
                    self.current = Some(i);
                    self.selected = self.place().into_iter().collect();
                    self.chosen();
                }
            }
            None => {
                self.current = self.current.filter(|i| doc.entry(*i).is_some());
                self.drawn.clear_page(&self.out);
                self.list();
                self.chosen();
            }
        }
        self.draw();
    }

    // -- What people do ------------------------------------------------------------------------

    fn can(&self, name: &str) -> bool {
        let Some(doc) = &self.doc else {
            return matches!(
                name,
                "open" | "template" | "recent" | "close" | "settings" | "full" | "provider"
            ) || name.starts_with("recent-");
        };
        let entry = self.current.and_then(|i| doc.entry(i));
        let can_write = !doc.is_template();
        let has_entry = entry.is_some() && can_write;
        let has_tools = self.tools.writer().is_some() && !doc.language.is_empty();
        match name {
            "save" | "save-as" | "update" | "source" | "language" | "glossary" => can_write,
            "new" => !can_write,
            "revert" => doc.path.is_some() && doc.is_changed() && !doc.is_gone,
            "undo" => doc.can_undo(),
            "redo" => doc.can_redo(),
            "next" => self.neighbor(true).is_some(),
            "previous" => self.neighbor(false).is_some(),
            "next-unfinished" => self.unfinished(true).is_some(),
            "previous-unfinished" => self.unfinished(false).is_some(),
            "approve" => has_entry && entry.is_some_and(Entry::is_translated),
            "needs-work" => has_entry && entry.is_some_and(Entry::is_translated),
            "copy-source" => has_entry,
            "clear" => has_entry && entry.is_some_and(|e| e.texts.iter().any(|t| !t.is_empty())),
            "suggest" => has_entry && has_tools && self.work.is_none(),
            "proofread" => {
                let text = entry.and_then(|e| e.texts.get(self.form));
                has_entry && has_tools && text.is_some_and(|t| !t.is_empty())
            }
            "translate" => {
                can_write && has_tools && self.work.is_none() && !self.untranslated().is_empty()
            }
            "stop" => self.work.is_some(),
            "hand-over" => can_write && !doc.language.is_empty(),
            _ => match name.strip_prefix("take-") {
                Some(number) => number
                    .parse()
                    .is_ok_and(|n: usize| n < self.suggestions.len()),
                None => true,
            },
        }
    }

    /// Something from a menu, a button or a key. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !self.can(name) {
            return false;
        }
        match name {
            "open" => self.choose_file(Choosing::Open),
            "template" => self.choose_file(Choosing::Template),
            "new" => self.ask_language(true),
            "language" => self.ask_language(false),
            "update" => self.choose_file(Choosing::Update),
            "source" => self.choose_file(Choosing::Source),
            "glossary" => self.choose_file(Choosing::Glossary),
            "save" => self.save(),
            "save-as" => self.choose_file(Choosing::Save),
            "revert" => self.ask(Ask::Revert),
            "forget" => {
                self.recent.clear();
                self.set_recent();
                self.draw();
            }
            "close" => {
                if self.may_leave(Then::Close) {
                    self.close();
                }
            }
            "settings" => self.settings.show(seat, &self.out),
            "provider" => self.show_provider(),
            "undo" | "redo" => self.go_back(name == "undo"),
            "find" => {
                self.has_side = true;
                self.draw();
                let id = format!("find-{}", self.finder);
                self.page(|page| page.focus(&id, seat));
            }
            "next" | "previous" | "next-unfinished" | "previous-unfinished" => {
                let is_next = name.starts_with("next");
                let place = match name.ends_with("unfinished") {
                    true => self.unfinished(is_next),
                    false => self.neighbor(is_next),
                };
                if let Some(place) = place {
                    self.go(place, seat);
                }
            }
            "approve" => {
                self.approve();
                let place = self.unfinished(true);
                if let Some(place) = place {
                    self.go(place, seat);
                }
            }
            "needs-work" => {
                self.change(Group::Alone, |e| e.is_fuzzy = !e.is_fuzzy);
            }
            "copy-source" => self.copy_source(),
            "clear" => {
                self.change(Group::Alone, |e| e.texts.iter_mut().for_each(String::clear));
            }
            "suggest" => self.suggest(seat),
            "proofread" => self.proofread(seat),
            "translate" => self.translate(seat),
            "stop" => {
                self.end_work();
                self.draw();
            }
            "hand-over" => {
                if self.may_leave(Then::HandOver) {
                    self.hand_over();
                }
            }
            "toolbar" => {
                let seat = [val("seat", seat)];
                self.page(|page| page.message("customize", "bar-top", &seat));
            }
            "full" => {
                let is_full = !self.is_full;
                self.page(|page| page.toggle_full("w", is_full));
            }
            _ => {
                if let Some((_, filter)) = FILTERS
                    .iter()
                    .find(|(n, _)| name.strip_prefix("show-") == Some(*n))
                {
                    self.set_filter(*filter);
                } else if let Some((_, sort)) = SORTS.iter().find(|(n, _)| *n == name) {
                    self.sort = *sort;
                    self.list();
                    self.draw();
                } else if let Some(number) = name.strip_prefix("take-") {
                    return number.parse().is_ok_and(|n| self.take(n));
                } else if let Some(at) = name.strip_prefix("recent-") {
                    let path = at.parse().ok().and_then(|at: usize| self.recent.get(at));
                    match path.map(PathBuf::from) {
                        Some(path) => self.open_file(&path, seat),
                        None => return false,
                    }
                } else {
                    return false;
                }
            }
        }
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) else {
            return false;
        };
        let target = get(props, "target").unwrap_or_default();
        // Other fields, such as the one to search in, take back what was done in them.
        let is_field = ["find-", "value-"].iter().any(|f| target.contains(f));
        if matches!(name, "undo" | "redo") && is_field {
            return false;
        }
        self.act(name, seat)
    }

    // -- Commands ------------------------------------------------------------------------------

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let of = |name| get(props, name).unwrap_or_default();
        let seat = of("seat");
        match (id, kind) {
            ("main", "activate") => self.open(seat),
            ("main", "open") => {
                self.open(seat);
                if let Some(path) = of("paths").lines().next() {
                    self.open_file(Path::new(path), seat);
                }
            }
            ("main", "action") if of("name") == "settings" => self.settings.show(seat, &self.out),
            ("main", "action") => self.open(seat),
            ("main", "quit") => {
                if self.may_leave(Then::Quit) {
                    self.is_over = true;
                } else {
                    self.open(seat);
                }
            }
            ("main", "translating") => {}
            ("set-recent", "change") => {
                let all = of("value").lines().take(RECENT);
                self.recent = all.map(str::to_owned).collect();
                self.draw();
            }
            ("w", "close") => return self.act("close", seat),
            ("w", "configure") => {
                byo_kit::device::configured("w", props);
                self.is_full = of("mode") == "fullscreen";
                self.page(|page| page.resize("w", props));
            }
            ("w", "activate") => {
                match self.current.filter(|_| self.sheet.is_none()) {
                    Some(i) => self.focus_text(i, seat),
                    None => self.page(|page| page.focus("body", seat)),
                }
                self.tick();
            }
            ("nav", "back") => {
                self.has_side = true;
                self.draw();
            }
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("body", "keydown") => return self.key(props, seat),
            ("body", "dragover") => return of("types").split_whitespace().any(|t| t == LIST),
            ("body", "drop") => {
                let (seq, drag) = (self.number(), of("drag").to_owned());
                self.out
                    .batch(|em| em.request("paste", seq, &drag, &[val("type", LIST)]));
                self.pasting.insert(seq, drag);
            }
            ("list", "range") => {
                let of = |name| number(props, name).unwrap_or(0.0) as usize;
                self.range = of("first")..of("last") + 1;
                self.draw();
            }
            ("list", "select") => {
                self.selected = ranges::read(of("selected"), self.shown.len());
                let current = of("current").parse().ok();
                let current = current.filter(|c| self.selected.contains(c));
                let place = current.or(self.selected.first().copied());
                let i = place.and_then(|p: usize| self.shown.get(p).copied());
                if i.is_some() {
                    self.has_side = false;
                }
                if i.is_some() && i != self.current {
                    self.current = i;
                    self.chosen();
                }
                self.draw();
            }
            ("list", "open") => {
                if let Some(i) = self.current {
                    self.focus_text(i, seat);
                }
            }
            ("filter", "change") => {
                let found = FILTERS.iter().find(|(n, _)| *n == of("value"));
                self.set_filter(found.map_or(Filter::All, |(_, f)| *f));
            }
            ("sort", "change") => return self.act(of("value"), seat),
            ("fuzzy", "change") => {
                let is_on = of("checked") == "true"
                    || byo_kit::props::has(props, "checked") && of("checked") != "false";
                self.change(Group::Alone, |e| e.is_fuzzy = is_on);
            }
            ("ask", "press") => self.answer(Answer::of(props).button),
            ("file", "select") => match of("paths").lines().next() {
                Some(path) => self.chose_file(Path::new(path), seat),
                None => drop(self.stop_choosing()),
            },
            ("file", "close") => {
                self.stop_choosing();
                self.then = Then::Nothing;
            }
            ("job", "cancel") => {
                self.end_work();
                self.draw();
            }
            ("job", "activate") => self.open(seat),
            ("language", "close") | ("language-no", "press") => self.close_sheet(),
            ("language", "configure") => self.page(|page| page.resize("language", props)),
            ("language", "activate") => self.page(|page| page.focus("language-body", seat)),
            ("language-yes", "press") => self.confirm_language(seat),
            ("language-body", "keydown") => match of("key") {
                "Escape" => self.close_sheet(),
                "Enter" => self.confirm_language(seat),
                _ => return false,
            },
            ("language-code", "change") => {
                let forms = self.usual_forms(of("value"));
                if let Some(sheet) = &mut self.sheet {
                    of("value").clone_into(&mut sheet.code);
                    (sheet.forms, sheet.error) = (forms, String::new());
                    self.draw();
                }
            }
            ("language-forms", "input") => {
                if let Some(sheet) = &mut self.sheet {
                    of("value").clone_into(&mut sheet.forms);
                    sheet.error.clear();
                    self.draw();
                }
            }
            (_, "ping") => {}
            _ => return self.part_event(kind, id, props),
        }
        true
    }

    /// Something with a number or a name in its ID
    fn part_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let of = |name| get(props, name).unwrap_or_default();
        let seat = of("seat");
        let Some((part, name)) = id.split_once('-') else {
            return false;
        };
        let text = || {
            let (i, form) = name.split_once('-')?;
            Some((i.parse::<usize>().ok()?, form.parse::<usize>().ok()?))
        };
        match (part, kind) {
            ("do" | "go" | "menu", "press" | "activate") => return self.act(name, seat),
            ("find", "input") => {
                of("value").clone_into(&mut self.query);
                self.list();
                self.draw();
            }
            ("text", "input") => {
                let Some((i, form)) = text() else {
                    return false;
                };
                self.typed(i, form, of("value"));
            }
            ("text", "selection") => {
                let Some((i, form)) = text().filter(|(i, _)| self.current == Some(*i)) else {
                    return false;
                };
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                self.carets.insert(form, (at("from"), at("to")));
                if self.form != form {
                    self.form = form;
                    self.draw();
                }
                return Some(i) == self.current;
            }
            ("note", "input") => {
                let Ok(i) = name.parse::<usize>() else {
                    return false;
                };
                if self.current == Some(i) {
                    let notes: Vec<String> = match of("value") {
                        "" => Vec::new(),
                        text => text.split('\n').map(|l| l.trim_end().to_owned()).collect(),
                    };
                    self.change(Group::Field(i, "note".into()), |e| e.notes = notes);
                }
            }
            ("value", "input") => {
                self.values.insert(name.to_owned(), of("value").to_owned());
                self.draw();
            }
            ("place", "press") => {
                let entry = self.current.and_then(|i| self.doc.as_ref()?.entry(i));
                let places = entry.map(words::places).unwrap_or_default();
                let place = name.parse().ok().and_then(|n: usize| places.get(n));
                match place {
                    Some(place) => self.insert(place, seat),
                    None => return false,
                }
            }
            ("term", "press") => {
                let terms = self.terms().into_iter().map(|t| t.translation.clone());
                let term = name.parse().ok().and_then(|n: usize| terms.skip(n).next());
                match term {
                    Some(term) => self.insert(&term, seat),
                    None => return false,
                }
            }
            ("take", "pointerdown") => return self.act(id, seat),
            _ => {
                return match self.settings.event(kind, id, props, &self.out) {
                    Heard::Nothing => false,
                    Heard::Window => true,
                    Heard::Changed { key, .. } => {
                        if matches!(key, "suggest" | "glossaries") {
                            self.look_around();
                            self.chosen();
                            self.draw();
                        }
                        true
                    }
                };
            }
        }
        true
    }

    /// What the glossary has about the current text
    fn terms(&self) -> Vec<&byo_strings::glossary::Term> {
        let entry = self.current.and_then(|i| self.doc.as_ref()?.entry(i));
        match (&self.glossary, entry) {
            (Some((_, glossary)), Some(entry)) => glossary.terms_in(&entry.id),
            _ => Vec::new(),
        }
    }

    fn command(&mut self, command: Command) {
        match command {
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
            Command::Request { kind, seq, .. } => {
                let error = [val("error", "unhandled")];
                self.out.batch(|em| em.response(kind.as_str(), seq, &error));
            }
            Command::Response {
                kind, seq, props, ..
            } => match kind.as_str() {
                "translate" => self.translated(seq, &props),
                "write" => self.proofed(seq, &props),
                "share" => self.handed(seq, &props),
                _ => self.dropped(seq, &props),
            },
            Command::Upsert { kind, id, props } => self.learn(&kind, &id, &props, true),
            Command::Patch { kind, id, props } => self.learn(&kind, &id, &props, false),
            Command::Destroy { kind, id } => {
                if self.tools.forget(&kind, &id) {
                    // Whoever did it can't answer any more.
                    if self.tools.writer().is_none() {
                        self.end_work();
                    }
                    self.draw();
                }
            }
            _ => {}
        }
    }

    fn learn(&mut self, kind: &str, id: &str, props: &[Prop], is_new: bool) {
        if self.tools.learn(kind, id, props, is_new) {
            self.draw();
        }
    }

    /// The files that were dropped on the window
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
        if let Some(path) = paths.first() {
            self.open_file(Path::new(path), "");
        }
    }

    /// Returns whether to go on.
    fn hear(&mut self, input: Input) -> bool {
        match input {
            Input::Commands(commands) => {
                if byo_kit::formats::is_new(&commands) {
                    self.draw();
                }
                commands.into_iter().for_each(|c| self.command(c));
            }
            Input::Memory(number, memory) => {
                if number == self.loading {
                    self.memory = memory;
                    let form = self.form;
                    let carets = std::mem::take(&mut self.carets);
                    self.chosen();
                    (self.form, self.carets) = (form, carets);
                    self.draw();
                }
            }
            Input::End => return false,
        }
        !self.is_over && (self.is_open || self.settings.is_open())
    }
}

/// Until its window is closed
pub fn run(io: Io, args: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let mut app = App::new(SharedOut::new(io.output), io.client, sender.clone());
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)))
        });
        drop(sender.send(Input::End));
    });
    let (options, paths): (Vec<_>, Vec<_>) = args.into_iter().partition(|a| a == "--settings");
    if options.is_empty() || !paths.is_empty() {
        app.open("");
    }
    if let Some(path) = paths.first().map(PathBuf::from) {
        let path = std::path::absolute(&path).unwrap_or(path);
        app.open_file(&path, "");
    }
    if !options.is_empty() {
        app.settings.show("", &app.out);
    }
    let mut last = Instant::now();
    loop {
        match inputs.recv_timeout(TICK) {
            Ok(input) => {
                if !app.hear(input) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if last.elapsed() >= TICK {
            last = Instant::now();
            app.tick();
        }
    }
    0
}

#[cfg(test)]
mod tests;
