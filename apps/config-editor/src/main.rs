//! Shows and changes everything that programs keep in their settings.
//!
//! `byo-settings` has it, see "Whole domains" in `SETTINGS.md`. This never writes the files itself.

mod domain;
mod draw;
mod history;
mod known;
mod search;
mod value;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::path::Path as FilePath;

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::objects::{is, text};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use toml_edit::{Datetime, Value};

use domain::{Domain, Edit, Path, Row, is_name, mistake, read_path, show_path};
use history::{History, Step};
use search::Hit;
use value::{Kind, Shape, convert, written};

/// What it is called wherever people see it, except for the `.desktop` file
const NAME: &str = "Config Editor";
const APP: &str = "org.byo.ConfigEditor";

/// Whose window shows where a file is
const FILES: &str = "org.byo.Explorer";

/// Settings are never that long.
const LONGEST: u64 = 1 << 20;

/// What the value that is selected is changed with
struct Editor {
    /// For the ID, so that each has a text field of its own
    number: u64,
    domain: String,
    path: Path,
    shape: Shape,
    /// What the text field got, which isn't what someone has typed since then
    given: String,
    /// That, until it is saved
    draft: Option<String>,
    mistake: Option<String>,
}

/// What a sheet is about
enum About {
    Warning,
    NewDomain,
    NewKey(Path),
    Rename(Path),
    /// The text of a file
    Import(String),
}

struct Sheet {
    about: About,
    domain: String,
    /// What the text field got, and what is in it now
    given: String,
    name: String,
    kind: Kind,
    mistake: Option<String>,
}

struct Copied {
    id: String,
    seat: String,
    text: String,
}

/// What was asked for
enum Asked {
    Read(String),
    /// A change of these keys, which are none if it is about the whole file
    Edit(String, Vec<Path>),
    /// Something is undone, or done again.
    Step(Step),
    /// The same, one by one
    Single,
    Open,
}

struct App {
    out: SharedOut,
    is_open: bool,
    width: f64,
    tree: ObjectTree,
    /// The object that answers questions
    service: Option<String>,
    opener: Option<String>,
    explorer: Option<String>,
    /// Those that are there or known, by their names
    domains: BTreeMap<String, Domain>,
    /// The versions of those that there are objects for
    versions: HashMap<String, String>,
    chosen: String,
    /// In a narrow window, there is only one of the two.
    is_in_content: bool,
    selected: Option<(String, Path)>,
    /// The tables that are open, by their domains
    open: HashMap<String, HashSet<Path>>,
    only_own: bool,
    text: String,
    rows: Vec<Row>,
    hits: Vec<Hit>,
    editor: Option<Editor>,
    sheet: Option<Sheet>,
    history: History,
    copied: Option<Copied>,
    /// What to write into the file that someone chooses
    export: String,
    /// What was typed before a crash
    restored: Option<(String, Path, String)>,
    has_state: bool,
    asked: HashMap<u64, Asked>,
    next: u64,
    /// For the ID of the list, so that another one begins at its top
    list: u64,
    /// The same for the text field to search with
    find: u64,
    range: (usize, usize),
    domains_range: (usize, usize),
    parts: draw::Places,
}

fn now() -> Datetime {
    let now = jiff::Zoned::now().strftime("%Y-%m-%dT%H:%M:%S").to_string();
    now.parse().expect("that is how it is written")
}

/// So that nobody ever finds half of it
fn write(path: &FilePath, text: &str) -> io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".new-{}", std::process::id()));
    let new = path.with_file_name(name);
    std::fs::write(&new, text)?;
    std::fs::rename(&new, path)
}

impl App {
    fn new(out: SharedOut) -> Self {
        out.batch(|em| {
            em.observe_many(&[
                "settings",
                "settings-domain",
                "opener",
                "application",
                "clipboard",
            ])?;
            let warned = [
                val("domain", APP),
                val("key", "warned"),
                val("default", "false"),
            ];
            em.upsert("setting", "warned", &warned)?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let known = known::DOMAINS.iter();
        let known = known.map(|(name, _)| ((*name).to_owned(), Domain::new(name)));
        Self {
            out,
            is_open: false,
            width: 0.0,
            tree: ObjectTree::new(),
            service: None,
            opener: None,
            explorer: None,
            domains: known.collect(),
            versions: HashMap::new(),
            chosen: known::DOMAINS[0].0.to_owned(),
            is_in_content: false,
            selected: None,
            open: HashMap::new(),
            only_own: false,
            text: String::new(),
            rows: Vec::new(),
            hits: Vec::new(),
            editor: None,
            sheet: None,
            history: History::default(),
            copied: None,
            export: String::new(),
            restored: None,
            has_state: false,
            asked: HashMap::new(),
            next: 0,
            list: 0,
            find: 0,
            range: (0, 0),
            domains_range: (0, 0),
            parts: draw::Places::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn open(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.draw();
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
        }
    }

    /// Work out what is shown, after something has changed, and show it.
    fn refresh(&mut self) {
        if let Some(domain) = self.domains.get(&self.chosen) {
            let open = self.open.get(&self.chosen);
            let is_open = |path: &[String]| open.is_some_and(|o| o.contains(path));
            self.rows = domain.rows(is_open, self.only_own);
        }
        self.hits = search::find(self.domains.values(), &self.text);
        self.update_editor();
        self.draw();
    }

    fn update_editor(&mut self) {
        // What someone types isn't lost if others change it.
        if self.editor.as_ref().is_some_and(|e| e.draft.is_some()) {
            return;
        }
        let selected = self.selected.as_ref();
        let found = selected.and_then(|(domain, path)| {
            let value = self.domains.get(domain)?.get(path)?;
            let shape = Shape::of(value);
            Some((domain, path, shape, shape.show(value)))
        });
        let Some((domain, path, shape, given)) = found else {
            self.selected = None;
            self.editor = None;
            return;
        };
        if let Some(editor) = &mut self.editor
            && (&editor.domain, &editor.path, editor.shape) == (domain, path, shape)
        {
            editor.given = given;
            return;
        }
        self.next += 1;
        self.editor = Some(Editor {
            number: self.next,
            domain: domain.clone(),
            path: path.clone(),
            shape,
            given,
            draft: None,
            mistake: None,
        });
    }

    fn is_searching(&self) -> bool {
        !self.text.trim().is_empty()
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    fn current(&self) -> Option<&Domain> {
        self.domains.get(&self.chosen)
    }

    /// The value that is selected, and where it is
    fn value(&self) -> Option<(&Domain, &Path, &Value)> {
        let (domain, path) = self.selected.as_ref()?;
        let domain = self.domains.get(domain)?;
        Some((domain, path, domain.get(path)?))
    }

    fn note(&self, title: &str, body: &str) {
        let note = [
            val("app", NAME),
            val("app-id", APP),
            val("summary", title),
            val("body", body),
            flag("transient"),
        ];
        self.page(|page| page.put("notification", "note", &note));
    }

    // What the settings daemon does

    fn request(&mut self, kind: &str, target: &str, props: &[Prop], asked: Asked) {
        self.next += 1;
        let seq = self.next;
        self.asked.insert(seq, asked);
        self.out.batch(|em| em.request(kind, seq, target, props));
    }

    fn ask(&mut self, kind: &str, props: &[Prop], asked: Asked) {
        if let Some(service) = self.service.clone() {
            self.request(kind, &service, props, asked);
        }
    }

    fn load(&mut self, name: &str) {
        self.ask("read", &[val("domain", name)], Asked::Read(name.to_owned()));
    }

    /// Those that nobody has written anything into, so there is no object that says what changes
    fn load_others(&mut self) {
        let names = self.domains.keys();
        let names = names.filter(|n| !self.versions.contains_key(*n));
        let names: Vec<String> = names.cloned().collect();
        names.iter().for_each(|n| self.load(n));
    }

    fn edit_props(domain: &str, path: &[String], value: Option<&Value>) -> Vec<Prop> {
        let mut props = vec![val("domain", domain), val("key", show_path(path))];
        props.extend(value.map(|v| val("value", written(v))));
        props
    }

    /// Have another value somewhere, or the default with `None`.
    fn change(&mut self, name: &str, path: &[String], value: Option<Value>) {
        let Some(domain) = self
            .domains
            .get_mut(name)
            .filter(|_| self.service.is_some())
        else {
            return;
        };
        let edit = domain.edit(path, value);
        domain.apply(&edit);
        let props = Self::edit_props(name, &edit.path, edit.value.as_ref());
        let asked = Asked::Edit(name.to_owned(), vec![edit.path]);
        self.ask("edit", &props, asked);
    }

    /// Have another text in a file, if `was` is what is in it now.
    fn replace(&mut self, name: &str, text: &str, was: Option<&str>, asked: Asked) {
        let mut props = vec![val("domain", name), val("text", text)];
        props.extend(was.map(|w| val("was", w)));
        self.ask("edit", &props, asked);
    }

    fn step(&mut self, step: Option<Step>) {
        if let Some(step) = step {
            let (domain, was) = (step.domain.clone(), step.before.clone());
            let text = step.after.clone();
            self.replace(&domain, &text, Some(&was), Asked::Step(step));
        }
    }

    fn answer(&mut self, asked: Asked, props: &[Prop]) {
        let error = get(props, "error");
        match (asked, error) {
            (Asked::Read(name), None) => {
                let base = get(props, "base").unwrap_or_default();
                let global = get(props, "global").unwrap_or_default();
                let domain = self
                    .domains
                    .entry(name.clone())
                    .or_insert_with(|| Domain::new(&name));
                domain.read(get(props, "own"), base, global);
                domain.mistake = get(props, "mistake").map(str::to_owned);
                self.restore(&name);
                self.refresh();
            }
            (Asked::Edit(domain, paths), None) => {
                let text = |name| get(props, name).unwrap_or_default();
                let step = Step::new(&domain, paths, text("before"), text("after"));
                self.history.add(step);
                self.draw();
            }
            // Others have changed something else in the file, which should stay.
            (Asked::Step(step), Some("changed")) => {
                for (path, value) in step.edits() {
                    let props = Self::edit_props(&step.domain, &path, value.as_ref());
                    self.ask("edit", &props, Asked::Single);
                }
            }
            (Asked::Step(_) | Asked::Single | Asked::Open, None) => {}
            // Such as removing a key that nobody has any more
            (Asked::Read(_) | Asked::Single, Some(_)) => {}
            (Asked::Open, Some(error)) => {
                let body = match error {
                    "no-app" => "There is no app for this kind of file.",
                    other => other,
                };
                self.note("The file can’t be opened", body);
            }
            (Asked::Edit(domain, _) | Asked::Step(Step { domain, .. }), Some(error)) => {
                self.note(&format!("“{domain}” wasn’t changed"), error);
                self.load(&domain);
            }
        }
    }

    /// Look at the objects that say which domains there are.
    fn learn(&mut self) {
        let service = self.tree.objects_of_type("settings").pop();
        let service = service.map(|s| s.id.clone());
        let is_new = service != self.service;
        if is_new {
            self.service = service;
            self.versions.clear();
        }
        let mut found = HashMap::new();
        for object in self.tree.objects_of_type("settings-domain") {
            let name = text(object, "name").to_owned();
            let domain = self
                .domains
                .entry(name.clone())
                .or_insert_with(|| Domain::new(&name));
            text(object, "path").clone_into(&mut domain.file);
            let mistake = text(object, "mistake");
            domain.mistake = is(object, "mistake").then(|| mistake.to_owned());
            found.insert(name, text(object, "version").to_owned());
        }
        let gone: Vec<String> = self.versions.keys().cloned().collect();
        let gone = gone.into_iter().filter(|n| !found.contains_key(n));
        let gone: BTreeSet<String> = gone.collect();
        let changed: Vec<String> = found
            .iter()
            .filter(|(name, version)| self.versions.get(*name) != Some(*version))
            .map(|(name, _)| name.clone())
            .collect();
        self.versions = found;
        changed.iter().for_each(|n| self.load(n));
        for name in gone {
            // It may still be there without a file, as others know its keys.
            if known::about(&name).is_none() && name != self.chosen {
                self.domains.remove(&name);
            } else {
                self.load(&name);
            }
        }
        // What is in `global` counts for them, too.
        if is_new || changed.iter().any(|n| n == "global") {
            self.load_others();
        }
        self.refresh();
    }

    // What someone types

    /// Keep it in case this crashes.
    fn save_draft(&mut self) {
        let draft = self.editor.as_ref().and_then(|e| {
            let text = e.draft.as_deref()?;
            Some([
                val("domain", &*e.domain),
                val("key", show_path(&e.path)),
                val("text", text),
            ])
        });
        match draft {
            Some(props) => self.page(|page| page.put("state", "draft", &props)),
            None if self.has_state => self.page(|page| page.remove("state", "draft")),
            None => {}
        }
        self.has_state = self.editor.as_ref().is_some_and(|e| e.draft.is_some());
    }

    /// What was typed before a crash is there again.
    fn restore(&mut self, name: &str) {
        let Some((domain, path, text)) = self.restored.take_if(|r| r.0 == name) else {
            return;
        };
        self.choose(&domain);
        self.show_path(&domain, &path);
        self.selected = Some((domain, path));
        self.update_editor();
        if let Some(editor) = &mut self.editor {
            editor.given.clone_from(&text);
            editor.draft = Some(text);
        }
        self.save_draft();
    }

    /// Save what was typed. Returns whether there is nothing left of that.
    fn commit(&mut self) -> bool {
        let Some(editor) = &mut self.editor else {
            return true;
        };
        let Some(draft) = &editor.draft else {
            return true;
        };
        match editor.shape.read(draft) {
            Err(mistake) => {
                editor.mistake = Some(mistake);
                self.draw();
                false
            }
            Ok(new) => {
                editor.given.clone_from(draft);
                editor.draft = None;
                editor.mistake = None;
                let (domain, path) = (editor.domain.clone(), editor.path.clone());
                let old = self.domains.get(&domain).and_then(|d| d.get(&path));
                if old.map(written) != Some(written(&new)) {
                    self.change(&domain, &path, Some(new));
                }
                self.save_draft();
                self.refresh();
                true
            }
        }
    }

    fn forget_draft(&mut self) {
        // The field has to be another one to have the old text again.
        self.editor = None;
        self.save_draft();
        self.refresh();
    }

    /// Returns whether it was handled.
    fn typed(&mut self, id: &str, kind: &str, props: &[Prop]) -> bool {
        let is_it = |e: &&mut Editor| id == format!("value-{}", e.number);
        // One that isn't there any more was saved before.
        let Some(editor) = self.editor.as_mut().filter(is_it) else {
            return true;
        };
        if let Some(value) = get(props, "value") {
            let is_same = editor.draft.is_none() && editor.given == value;
            editor.draft = (!is_same).then(|| value.to_owned());
        }
        if kind == "change" {
            self.commit();
            return true;
        }
        let had_mistake = editor.mistake.take().is_some();
        self.save_draft();
        if had_mistake {
            self.draw();
        }
        true
    }

    // What is shown

    /// Show another domain.
    fn choose(&mut self, name: &str) {
        self.domains
            .entry(name.to_owned())
            .or_insert_with(|| Domain::new(name));
        name.clone_into(&mut self.chosen);
        self.selected = None;
        self.editor = None;
        if !self.text.is_empty() {
            self.text.clear();
            self.find += 1;
        }
        self.list += 1;
        self.range = (0, 0);
    }

    fn choose_domain(&mut self, name: &str) {
        if self.commit() {
            self.choose(name);
            self.is_in_content = true;
        } else {
            let at = self.domain_at().map_or(String::new(), |i| i.to_string());
            self.page(|page| page.message("select", "domains", &[val("selected", at)]));
        }
        self.refresh();
    }

    /// Open the tables that something is in.
    fn show_path(&mut self, domain: &str, path: &[String]) {
        let open = self.open.entry(domain.to_owned()).or_default();
        open.extend((1..path.len()).map(|n| path[..n].to_vec()));
    }

    fn list_id(&self) -> String {
        let kind = if self.is_searching() { "found" } else { "rows" };
        format!("{kind}-{}", self.list)
    }

    /// Which line is selected
    fn at(&self) -> Option<usize> {
        let (domain, path) = self.selected.as_ref()?;
        if self.is_searching() {
            let mut hits = self.hits.iter();
            return hits.position(|h| (&h.domain, &h.path) == (domain, path));
        }
        let mut rows = self.rows.iter();
        rows.position(|r| r.path == *path)
            .filter(|_| *domain == self.chosen)
    }

    /// What is in a line
    fn line(&self, at: usize) -> Option<(String, Path)> {
        if self.is_searching() {
            let hit = self.hits.get(at)?;
            return Some((hit.domain.clone(), hit.path.clone()));
        }
        Some((self.chosen.clone(), self.rows.get(at)?.path.clone()))
    }

    fn select(&mut self, at: Option<usize>) {
        let new = at.and_then(|at| self.line(at));
        if new == self.selected {
            return;
        }
        if self.commit() {
            self.selected = new;
            return self.refresh();
        }
        // What was typed is wrong, and would be lost.
        let at = self.at().map_or(String::new(), |i| i.to_string());
        let list = self.list_id();
        self.page(|page| page.message("select", &list, &[val("selected", at)]));
    }

    /// Open or close a table. Returns whether it is one that wasn't like that.
    fn toggle(&mut self, at: usize, to: Option<bool>) -> bool {
        let row = self.rows.get(at).filter(|_| !self.is_searching());
        let Some((path, is_open)) = row.and_then(|r| Some((r.path.clone(), r.is_open?))) else {
            return false;
        };
        if to == Some(is_open) {
            return false;
        }
        let open = self.open.entry(self.chosen.clone()).or_default();
        match is_open {
            true => drop(open.remove(&path)),
            false => drop(open.insert(path)),
        }
        self.refresh();
        true
    }

    /// A line was double-clicked, or Enter pressed.
    fn enter(&mut self, at: usize, seat: &str) {
        if self.is_searching() {
            let Some((domain, path)) = self.line(at).filter(|_| self.commit()) else {
                return;
            };
            self.choose(&domain);
            self.show_path(&domain, &path);
            self.only_own &= self.domains[&domain].is_own(&path);
            self.selected = Some((domain, path));
            self.is_in_content = true;
            self.refresh();
            let at = self.at().unwrap_or(0).to_string();
            let list = self.list_id();
            return self.page(|page| {
                page.message("reveal", &list, &[val("index", at)]);
                page.focus(&list, seat);
            });
        }
        if !self.toggle(at, None) {
            self.focus_editor(seat);
        }
    }

    fn focus_editor(&self, seat: &str) {
        let editor = self.editor.as_ref();
        if let Some(editor) = editor.filter(|e| e.shape != Shape::Table) {
            self.page(|page| page.focus(&format!("value-{}", editor.number), seat));
        }
    }

    // What someone does

    fn show_sheet(&mut self, about: About, name: &str) {
        self.close_sheet();
        let sheet = Sheet {
            about,
            domain: self.chosen.clone(),
            given: name.to_owned(),
            name: name.to_owned(),
            kind: Kind::Text,
            mistake: None,
        };
        self.page(|page| draw::sheet_window(&sheet, page));
        self.sheet = Some(sheet);
        self.draw();
    }

    fn close_sheet(&mut self) {
        if self.sheet.take().is_some() {
            self.parts.sheet.clear();
            self.page(|page| page.remove("app-window", "sheet"));
        }
    }

    /// The table that a new key goes to: the one that is selected, or that is around what is
    fn table(&self) -> Path {
        match self.value() {
            Some((domain, path, value)) if domain.name == self.chosen => {
                let end = path.len() - usize::from(!value.is_inline_table());
                path[..end].to_vec()
            }
            _ => Path::new(),
        }
    }

    /// Someone has pressed the button of a sheet. `adds` is for the one that keeps other keys.
    fn accept(&mut self, adds: bool, seat: &str) {
        let Some(mut sheet) = self.sheet.take() else {
            return;
        };
        let name = sheet.name.trim().to_owned();
        let mistake = match &sheet.about {
            About::Warning => None,
            About::NewDomain | About::Import(_) => mistake(&name, false),
            About::NewKey(table) => {
                let path = [table.as_slice(), std::slice::from_ref(&name)].concat();
                let taken = self.domains.get(&sheet.domain).and_then(|d| d.get(&path));
                let taken = taken.map(|_| "There is a key with this name");
                mistake(&name, !table.is_empty()).or(taken)
            }
            About::Rename(path) if path.last() == Some(&name) => None,
            About::Rename(path) => {
                let new = [&path[..path.len() - 1], std::slice::from_ref(&name)].concat();
                let taken = self.domains.get(&sheet.domain).and_then(|d| d.get(&new));
                let taken = taken.map(|_| "There is a key with this name");
                mistake(&name, path.len() > 1).or(taken)
            }
        };
        if let Some(mistake) = mistake {
            sheet.mistake = Some(mistake.to_owned());
            self.sheet = Some(sheet);
            return self.draw();
        }
        self.parts.sheet.clear();
        self.page(|page| page.remove("app-window", "sheet"));
        match sheet.about {
            About::Warning => {
                let value = [val("value", "true"), val("type", "bool")];
                self.page(|page| page.message("set", "warned", &value));
            }
            About::NewDomain => {
                self.choose_domain(&name);
                self.load(&name);
            }
            About::NewKey(mut path) => {
                path.push(name);
                self.change(&sheet.domain, &path, Some(sheet.kind.empty(now())));
                self.show_path(&sheet.domain, &path);
                self.selected = Some((sheet.domain, path));
                self.refresh();
                self.focus_editor(seat);
            }
            About::Rename(path) if path.last() == Some(&name) => {}
            About::Rename(path) => self.rename(&sheet.domain, &path, &name),
            About::Import(text) => {
                self.choose_domain(&name);
                let own = self.current().and_then(|d| d.own.clone());
                let asked = Asked::Edit(name.clone(), Vec::new());
                match own.filter(|_| adds) {
                    Some(own) => {
                        let text = domain::merge(&own, &text);
                        self.replace(&name, &text, Some(&own), asked);
                    }
                    None => self.replace(&name, &text, None, asked),
                }
            }
        }
    }

    fn rename(&mut self, name: &str, path: &[String], to: &str) {
        let Some(domain) = self.domains.get_mut(name) else {
            return;
        };
        let mut new = path.to_vec();
        if let Some(last) = new.last_mut() {
            to.clone_into(last);
        }
        let value = domain.get(path).cloned();
        for (path, value) in [(path.to_vec(), None), (new.clone(), value)] {
            domain.apply(&Edit { path, value });
        }
        let props = [
            val("domain", name),
            val("key", show_path(path)),
            val("to", to),
        ];
        let paths = vec![path.to_vec(), new.clone()];
        self.ask("edit", &props, Asked::Edit(name.to_owned(), paths));
        self.selected = Some((name.to_owned(), new));
        self.refresh();
    }

    /// Read a file, and ask which domain it is for.
    fn import(&mut self, path: &FilePath) {
        let text = match std::fs::metadata(path) {
            Ok(about) if about.len() > LONGEST => Err("It is too large.".to_owned()),
            _ => std::fs::read_to_string(path).map_err(|e| e.to_string()),
        };
        let text = text.and_then(|t| {
            let document = t.parse::<toml_edit::DocumentMut>();
            document.map(|_| t).map_err(|e| value::reason(&e))
        });
        match text {
            Err(e) => self.note("This file can’t be imported", &e),
            Ok(text) => {
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                let name = if is_name(&name) { &*name } else { "" };
                self.show_sheet(About::Import(text), name);
            }
        }
    }

    fn copy(&mut self, text: String, seat: &str) {
        self.uncopy();
        self.next += 1;
        let id = format!("copied-{}", self.next);
        let props = [val("seat", seat), val("types", "text/plain;charset=utf-8")];
        self.page(|page| page.put("clipboard", &id, &props));
        let seat = seat.to_owned();
        self.copied = Some(Copied { id, seat, text });
    }

    fn uncopy(&mut self) {
        if let Some(old) = self.copied.take() {
            self.page(|page| page.remove("clipboard", &old.id));
        }
    }

    fn open_file(&mut self, is_shown: bool) {
        let Some(domain) = self.current().filter(|d| draw::has_file(d)) else {
            return;
        };
        let file = domain.file.clone();
        let paths = [val("paths", &*file)];
        match (is_shown, self.explorer.clone(), self.opener.clone()) {
            (true, Some(app), _) => self.request("launch", &app, &paths, Asked::Open),
            (true, None, Some(opener)) => {
                let folder = FilePath::new(&file).parent().unwrap_or(FilePath::new("/"));
                let folder = [val("paths", folder.to_string_lossy())];
                self.request("open", &opener, &folder, Asked::Open);
            }
            (false, _, Some(opener)) => self.request("open", &opener, &paths, Asked::Open),
            (_, _, None) => self.note("The file can’t be opened", "Nothing here starts apps."),
        }
    }

    fn ask_file(&mut self, is_import: bool) {
        let mut props = vec![
            val("parent", "w"),
            val("filters", "Settings:*.toml;All:*"),
            val("mode", if is_import { "open" } else { "save" }),
        ];
        if !is_import {
            let Some(domain) = self.current() else {
                return;
            };
            props.push(val("title", format!("Export “{}”", domain.name)));
            props.push(val("name", format!("{}.toml", domain.name)));
            self.export = domain.own.clone().unwrap_or_default();
        } else {
            props.push(val("title", "Import settings"));
        }
        let id = if is_import { "import" } else { "export" };
        self.page(|page| page.put("file-dialog", id, &props));
    }

    /// Whether something can be done now, for menus and buttons
    fn can(&self, name: &str) -> bool {
        let is_own = |(domain, path, _): (&Domain, &Path, &Value)| domain.is_own(path);
        let has_own = self.current().is_some_and(|d| d.own.is_some());
        match name {
            "new" | "domain" | "import" => self.service.is_some(),
            "undo" => {
                self.history.can_undo() || self.editor.as_ref().is_some_and(|e| e.draft.is_some())
            }
            "redo" => self.history.can_redo(),
            "export" | "clear" => has_own,
            "edit" | "show" => self.current().is_some_and(draw::has_file),
            "copy-command" | "copy-value" => self.value().is_some(),
            "rename" | "reset" => self.value().is_some_and(is_own),
            _ => true,
        }
    }

    /// Something from the menu or a button. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !self.can(name) {
            return false;
        }
        // The rest needs what was typed to be saved, or doesn't matter for it.
        let is_about_values = matches!(
            name,
            "new"
                | "domain"
                | "import"
                | "export"
                | "clear"
                | "redo"
                | "copy-command"
                | "copy-value"
                | "rename"
                | "apply"
                | "close"
        );
        if is_about_values && !self.commit() {
            return true;
        }
        match name {
            "new" => {
                self.is_in_content = true;
                // Search results are from anywhere.
                if self.is_searching() {
                    let chosen = self.chosen.clone();
                    self.choose_domain(&chosen);
                }
                self.show_sheet(About::NewKey(self.table()), "");
            }
            "domain" => self.show_sheet(About::NewDomain, ""),
            "import" => self.ask_file(true),
            "export" => self.ask_file(false),
            "edit" => self.open_file(false),
            "show" => self.open_file(true),
            "undo" if self.editor.as_ref().is_some_and(|e| e.draft.is_some()) => {
                self.forget_draft();
            }
            "undo" => {
                let step = self.history.undo();
                self.step(step);
                self.draw();
            }
            "redo" => {
                let step = self.history.redo();
                self.step(step);
                self.draw();
            }
            "copy-command" => {
                // The command can only set a table as a whole.
                let found = self.value().and_then(|(domain, path, _)| {
                    let entry = domain.entry(path.first()?)?;
                    Some(value::command(&domain.name, &entry.name, &entry.value))
                });
                found.into_iter().for_each(|text| self.copy(text, seat));
            }
            "copy-value" => {
                let text = self.value().map(|(_, _, v)| match v.as_str() {
                    Some(text) => text.to_owned(),
                    None => written(v),
                });
                text.into_iter().for_each(|text| self.copy(text, seat));
            }
            "rename" => {
                let Some((domain, path)) = self.selected.clone() else {
                    return false;
                };
                let name = path.last().cloned().unwrap_or_default();
                self.show_sheet(About::Rename(path), &name);
                if let Some(sheet) = &mut self.sheet {
                    sheet.domain = domain;
                }
            }
            "reset" => {
                let Some((domain, path)) = self.selected.clone() else {
                    return false;
                };
                self.editor = None;
                self.save_draft();
                self.change(&domain, &path, None);
                self.refresh();
            }
            "clear" => {
                let domain = self.chosen.clone();
                let asked = Asked::Edit(domain.clone(), Vec::new());
                self.replace(&domain, "", None, asked);
            }
            "apply" => {}
            "find" => {
                self.is_in_content &= !self.is_narrow();
                self.draw();
                let id = format!("find-{}", self.find);
                self.page(|page| page.focus(&id, seat));
            }
            "results" => {
                self.is_in_content = true;
                self.draw();
            }
            "only-own" => {
                self.only_own = !self.only_own;
                self.refresh();
            }
            "toolbar" => {
                let props = [val("seat", seat)];
                self.page(|page| page.message("customize", "bar-top", &props));
            }
            "back" => {
                self.is_in_content = false;
                self.draw();
            }
            "ok" => self.accept(false, seat),
            "add" => self.accept(true, seat),
            "cancel" => self.close_sheet(),
            "close" => self.close(),
            _ => return false,
        }
        true
    }

    fn close(&mut self) {
        self.close_sheet();
        self.is_open = false;
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
        self.parts = draw::Places::default();
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let at = |name| number(props, name).unwrap_or(0.0) as usize;
        let range = (at("first"), at("last") + 1);
        let selected = || get(props, "selected").and_then(|s| s.parse::<usize>().ok());
        let is_list = id == self.list_id();
        match (id, kind) {
            ("main", "open") => {
                self.open();
                let path = get(props, "paths").unwrap_or_default().lines().next();
                if let Some(path) = path {
                    self.import(FilePath::new(path));
                }
            }
            ("main", "activate") => self.open(),
            ("note", "close") => self.page(|page| page.remove("notification", "note")),
            ("warned", "change") => {
                if value != "true" && self.sheet.is_none() && self.is_open {
                    self.show_sheet(About::Warning, "");
                }
            }
            ("w", "close") => return self.act("close", seat),
            ("sheet", "close") => self.close_sheet(),
            ("w" | "sheet", "configure") => {
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    self.page(|page| page.patch("app-window", id, &size));
                }
            }
            ("w", "activate") => {
                let place = match draw::is_empty(self) {
                    true => "body".to_owned(),
                    false => self.list_id(),
                };
                self.page(|page| page.focus(&place, seat));
            }
            ("sheet", "activate") => {
                let has_name = self.sheet.as_ref().is_some_and(Sheet::has_name);
                let place = if has_name { "sheet-name" } else { "sheet-body" };
                self.page(|page| page.focus(place, seat));
            }
            ("sheet-body", "keydown") => match get(props, "key").unwrap_or_default() {
                "Escape" => self.close_sheet(),
                "Enter" => self.accept(false, seat),
                _ => return false,
            },
            ("sheet-name", "input" | "change") => {
                if let Some(sheet) = &mut self.sheet {
                    value.clone_into(&mut sheet.name);
                }
                if has(props, "entered") {
                    self.accept(false, seat);
                } else {
                    // There can be settings in it already.
                    self.draw();
                }
            }
            ("sheet-kind", "change") => {
                if let (Some(sheet), Some(kind)) = (&mut self.sheet, Kind::from_name(value)) {
                    sheet.kind = kind;
                    self.draw();
                }
            }
            ("body", "keydown") => return self.key(props, seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("import" | "export", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                let path = get(props, "paths").unwrap_or_default().lines().next();
                match path.filter(|_| kind == "select").map(FilePath::new) {
                    Some(path) if id == "import" => self.import(path),
                    Some(path) => {
                        if let Err(e) = write(path, &self.export) {
                            self.note("The settings weren’t exported", &e.to_string());
                        }
                    }
                    None => {}
                }
            }
            ("domains", "range") => {
                self.domains_range = range;
                self.draw();
            }
            ("domains", "select") => {
                let name = selected().and_then(|i| self.shown_domains().get(i).cloned());
                if let Some(name) = name {
                    self.choose_domain(&name);
                }
            }
            (_, "range") if is_list => {
                self.range = range;
                self.draw();
            }
            (_, "select") if is_list => self.select(selected()),
            (_, "open") if is_list => self.enter(at("index"), seat),
            // One that was there before
            (_, "range" | "select" | "open") => {}
            ("middle", "pointerdown") => {
                if get(props, "button") != Some("2") || self.selected.is_none() {
                    return false;
                }
                self.page(|page| draw::popup(self, props, page));
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "tb" | "menu" | "pop", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                (Some(("tw", i)), "pointerdown") => {
                    return i.parse().is_ok_and(|i| self.toggle(i, None));
                }
                (Some(("find", _)), "input" | "change") => self.search(value, props),
                (Some(("value", _)), "input" | "change") if !has(props, "checked") => {
                    return self.typed(id, kind, props);
                }
                (Some(("value" | "pick" | "kind", number)), "change") => {
                    return self.set(id, number, props);
                }
                _ => return false,
            },
        }
        true
    }

    /// Which domains are at the left
    fn shown_domains(&self) -> Vec<String> {
        let all = self.domains.values();
        let all = all.filter(|d| {
            !self.only_own || d.own.is_some() || d.mistake.is_some() || d.name == self.chosen
        });
        let mut names: Vec<String> = all.map(|d| d.name.clone()).collect();
        names.sort_by_cached_key(|n| n.to_lowercase());
        names
    }

    fn domain_at(&self) -> Option<usize> {
        let mut names = self.shown_domains().into_iter();
        names.position(|n| n == self.chosen)
    }

    fn search(&mut self, value: &str, props: &[Prop]) {
        if value != self.text {
            if !self.commit() {
                return;
            }
            let was_searching = self.is_searching();
            value.clone_into(&mut self.text);
            if was_searching != self.is_searching() {
                self.list += 1;
                self.range = (0, 0);
            }
            self.refresh();
        }
        if has(props, "entered") && self.is_searching() && self.is_narrow() {
            self.is_in_content = true;
            self.draw();
        }
    }

    /// Something else than a text field has changed the value.
    fn set(&mut self, id: &str, of: &str, props: &[Prop]) -> bool {
        let is_it = |e: &&Editor| e.number.to_string() == of;
        let Some(editor) = self.editor.as_ref().filter(is_it) else {
            return true;
        };
        let (domain, path) = (editor.domain.clone(), editor.path.clone());
        let value = get(props, "value").unwrap_or_default();
        let new = match id.split_once('-').map_or("", |(name, _)| name) {
            "value" => Value::from(get(props, "checked") == Some("true")),
            "pick" => Value::from(value),
            _ => {
                let old = self.domains.get(&domain).and_then(|d| d.get(&path));
                let Some((old, kind)) = old.zip(Kind::from_name(value)) else {
                    return false;
                };
                convert(old, kind, now())
            }
        };
        self.editor = None;
        self.save_draft();
        self.change(&domain, &path, Some(new));
        self.refresh();
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let mut items = draw::MENUS.iter().flat_map(|(_, items)| items.iter());
        let found =
            items.find(|(_, _, keys)| !keys.is_empty() && byo_kit::keys::is_shortcut(keys, props));
        if let Some((name, ..)) = found {
            return self.act(name, seat);
        }
        let target = get(props, "target").unwrap_or_default();
        let is_in_list = target == self.list_id();
        let has_draft = self.editor.as_ref().is_some_and(|e| e.draft.is_some());
        match (get(props, "key").unwrap_or_default(), self.at()) {
            ("Escape", _) if has_draft => self.forget_draft(),
            ("Escape", _) if self.is_searching() => {
                let chosen = self.chosen.clone();
                self.choose(&chosen);
                self.refresh();
            }
            ("Escape", _) if self.is_narrow() && self.is_in_content => {
                return self.act("back", seat);
            }
            ("Delete" | "Backspace", Some(_)) if is_in_list => return self.act("reset", seat),
            ("ArrowRight", Some(at)) if is_in_list => return self.toggle(at, Some(true)),
            ("ArrowLeft", Some(at)) if is_in_list => return self.toggle(at, Some(false)),
            _ => return false,
        }
        true
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(asked, &props);
                }
            }
            Command::Request {
                kind, seq, props, ..
            } => {
                let kinds = get(&props, "type").unwrap_or("*/*");
                let fits = byo::mime::choose(&["text/plain;charset=utf-8"], kinds).is_some();
                let answer = match &self.copied {
                    _ if kind.as_str() != "paste" => vec![val("error", "unhandled")],
                    Some(copied) if fits => vec![
                        val("type", "text/plain;charset=utf-8"),
                        val("text", &*copied.text),
                    ],
                    _ => vec![val("error", "no-such-type")],
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                let quits = kind.as_str() == "quit" && id == "main";
                // What was typed is saved, unless it is wrong. Then people get to see that.
                return !(quits && self.commit()) && self.is_open;
            }
            Command::Upsert { kind, id, props } => match &*kind {
                "opener" => self.opener = Some(id.to_string()),
                "application" if get(&props, "app-id") == Some(FILES) => {
                    self.explorer = Some(id.to_string());
                }
                "clipboard" => {
                    let is_other = |c: &Copied| {
                        id.rsplit(':').next() != Some(&*c.id)
                            && get(&props, "seat") == Some(&*c.seat)
                            && !has(&props, "primary")
                    };
                    if self.copied.as_ref().is_some_and(is_other) {
                        self.uncopy();
                    }
                }
                "state" => {
                    let path = get(&props, "key").and_then(read_path);
                    let text = get(&props, "text");
                    let domain = get(&props, "domain");
                    if let (Some(domain), Some(path), Some(text)) = (domain, path, text) {
                        self.restored = Some((domain.to_owned(), path, text.to_owned()));
                    }
                    self.has_state = true;
                }
                _ => {}
            },
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            Command::Destroy { id, .. } if self.explorer.as_deref() == Some(&*id) => {
                self.explorer = None;
            }
            _ => {}
        }
        true
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: Vec<Command>) -> bool {
        let is_ours = |c: &Command| match c {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => kind == "settings" || kind == "settings-domain",
            _ => false,
        };
        if commands.iter().any(is_ours) {
            let objects: Vec<_> = commands.iter().filter(|c| is_ours(c)).cloned().collect();
            self.tree.apply(&objects, str::to_owned, |_, _| ());
            self.learn();
        }
        commands.into_iter().all(|c| self.command(c))
    }
}

impl Sheet {
    fn has_name(&self) -> bool {
        !matches!(self.about, About::Warning)
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = std::sync::mpsc::channel();
    let mut app = App::new(SharedOut::new(io::stdout()));
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    app.open();
    if let Some(file) = std::env::args_os().nth(1) {
        app.import(FilePath::new(&file));
    }
    while let Ok(commands) = inputs.recv() {
        if !app.commands(commands) {
            break;
        }
    }
}

#[cfg(test)]
mod tests;
