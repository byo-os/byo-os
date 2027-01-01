//! Shows and changes everything that programs keep in their settings.
//!
//! `byo-settings` has it, see "Whole domains" in `SETTINGS.md`. This never writes the files itself.

mod domain;
mod draw;
mod history;
mod known;
mod search;
mod sheet;
mod tree;
mod value;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::path::Path as FilePath;

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::formats;
use byo_kit::objects::{is, text};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::routes;
use byo_kit::{tr, tr_later, tr_now};
use toml_edit::{Datetime, Value};

use domain::{Domain, Edit, Path, is_name, mistake, read_path, show_path};
use history::{History, Step};
use search::Hit;
use sheet::{About, Field, Sheet};
use tree::{Domains, Line, Node, Place, Tree};
use value::{Kind, based, convert, is_same, written};

/// What it is called wherever people see it, except for the `.desktop` file
const NAME: &str = tr_later!("Config Editor");
const APP: &str = "org.byo.ConfigEditor";

/// Whose window shows where a file is
const FILES: &str = "org.byo.Explorer";

/// Settings are never that long.
const LONGEST: u64 = 1 << 20;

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
    domains: Domains,
    /// The versions of those that there are objects for
    versions: HashMap<String, String>,
    /// The folder that is shown at the right
    place: Place,
    /// In a narrow window, there is either the tree or that.
    is_in_content: bool,
    /// The line of the table, which can be a folder, too
    selected: Option<Place>,
    /// The folders that are open in the tree
    open: HashSet<Place>,
    only_own: bool,
    /// What is in the text field to search with
    text: String,
    /// What was searched for last, for the next one
    sought: String,
    nodes: Vec<Node>,
    lines: Vec<Line>,
    hits: Vec<Hit>,
    /// An address that there is nothing at
    lost: Option<String>,
    sheet: Option<Sheet>,
    history: History,
    copied: Option<Copied>,
    /// What to write into the file that someone chooses
    export: String,
    /// What was typed before a crash: for which key, with which type, and the text
    restored: Option<(String, Path, Kind, String)>,
    has_state: bool,
    asked: HashMap<u64, Asked>,
    next: u64,
    /// For the ID of the list, so that another one begins at its top
    list: u64,
    /// The same for the text field to search with
    find: u64,
    /// And for that with the address
    address_field: u64,
    range: (usize, usize),
    tree_range: (usize, usize),
    parts: draw::Places,
}

fn now() -> Datetime {
    let now = jiff::Zoned::now().strftime("%Y-%m-%dT%H:%M:%S").to_string();
    now.parse().expect("that is how it is written")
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
            place: Place::Domain("appearance".to_owned()),
            is_in_content: false,
            selected: None,
            open: HashSet::from([Place::Root]),
            only_own: false,
            text: String::new(),
            sought: String::new(),
            nodes: Vec::new(),
            lines: Vec::new(),
            hits: Vec::new(),
            lost: None,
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
            address_field: 0,
            range: (0, 0),
            tree_range: (0, 0),
            parts: draw::Places::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn open(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.refresh();
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
        }
    }

    fn folders(&self) -> Tree<'_> {
        Tree::new(&self.domains, self.only_own, &self.place)
    }

    /// Work out what is shown, after something has changed, and show it.
    fn refresh(&mut self) {
        // What was shown may be gone.
        let place = {
            let folders = self.folders();
            let mut trail = folders.trail(&self.place).into_iter().rev();
            trail.find(|p| folders.has(p))
        };
        let place = place.unwrap_or(Place::Root);
        if place != self.place {
            self.place = place;
            self.new_list();
        }
        (self.nodes, self.lines) = {
            let folders = self.folders();
            (folders.nodes(&self.open), folders.lines(&self.place))
        };
        self.hits = search::find(self.domains.values(), &self.text);
        if self.at().is_none() {
            self.selected = None;
        }
        self.draw();
    }

    /// Something else is shown, so the list begins at its top.
    fn new_list(&mut self) {
        self.list += 1;
        self.range = (0, 0);
        self.selected = None;
        if self.lost.is_some() {
            self.reset_address();
        }
    }

    fn is_searching(&self) -> bool {
        !self.text.trim().is_empty()
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    /// What menus and buttons are about: the line that is selected, or else the folder that is shown
    fn target(&self) -> &Place {
        self.selected.as_ref().unwrap_or(&self.place)
    }

    fn current_name(&self) -> Option<&str> {
        self.target().domain()
    }

    fn current(&self) -> Option<&Domain> {
        self.domains.get(self.current_name()?)
    }

    /// The value that it is, and where that is
    fn value(&self) -> Option<(&Domain, &Path, &Value)> {
        let Place::Key(domain, path) = self.target() else {
            return None;
        };
        let domain = self.domains.get(domain)?;
        Some((domain, path, domain.get(path)?))
    }

    fn address(&self) -> String {
        self.folders().address(&self.place)
    }

    /// The text field with the address says again where this is.
    fn reset_address(&mut self) {
        self.address_field += 1;
        self.lost = None;
    }

    fn note(&self, title: &str, body: &str) {
        let note = [
            val("app", tr_now!(NAME)),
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
                    "no-app" => tr!("No app is installed that can open this type of file."),
                    other => other,
                };
                self.note(tr!("The file couldn’t be opened"), body);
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
            if known::about(&name).is_none() && Some(&*name) != self.place.domain() {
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
        let draft = self.sheet.as_ref().and_then(sheet::draft);
        let has_state = draft.is_some();
        match draft {
            Some(props) => self.page(|page| page.put("state", "draft", &props)),
            None if self.has_state => self.page(|page| page.remove("state", "draft")),
            None => {}
        }
        self.has_state = has_state;
    }

    /// What was typed before a crash is there again.
    fn restore(&mut self, name: &str) {
        let Some((domain, path, kind, text)) = self.restored.take_if(|r| r.0 == name) else {
            return;
        };
        let value = self.domains.get(&domain).and_then(|d| d.get(&path));
        let value = value.map_or_else(|| kind.empty(now()), |v| convert(v, kind, now()));
        self.visit(Place::Key(domain, path.clone()), false, "");
        let field = Field::new(self.number(), &value);
        let field = field.with(self.number(), text);
        self.show_sheet(About::Edit(path), "", Some(field));
        self.save_draft();
    }

    /// Save what was typed for a value. Returns whether there is nothing left of that.
    fn finish(&mut self) -> bool {
        let has_draft = |app: &Self| app.sheet.as_ref().and_then(sheet::draft).is_some();
        if has_draft(self) {
            self.accept(false, "");
        }
        !has_draft(self)
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// The text field with a value, or something else in its place. Returns whether it was handled.
    fn typed(&mut self, number: &str, props: &[Prop], seat: &str) -> bool {
        let Some(sheet) = &mut self.sheet else {
            return true;
        };
        let is_it = |f: &&mut Field| f.number.to_string() == number;
        // One that isn't there any more
        let Some(field) = sheet.field.as_mut().filter(is_it) else {
            return true;
        };
        if let Some(value) = get(props, "checked").or(get(props, "value")) {
            value.clone_into(&mut field.text);
        }
        sheet.mistake = None;
        self.save_draft();
        if has(props, "entered") {
            self.accept(false, seat);
        } else {
            self.draw();
        }
        true
    }

    /// Another type, another way to write a number, or one of the values that make sense
    fn set(&mut self, what: &str, number: &str, value: &str, seat: &str) -> bool {
        let new = self.number();
        let Some(sheet) = &mut self.sheet else {
            return true;
        };
        let is_it = |f: &mut Field| f.number.to_string() == number;
        let Some(field) = sheet.field.take_if(is_it) else {
            return true;
        };
        let kind = Kind::from_name(value);
        let field = match (what, kind, based(&field.text, value == "hex")) {
            ("kind", Some(kind), _) => {
                // What was typed is worth keeping, if it makes sense.
                let old = field.read();
                let old = old.unwrap_or_else(|_| field.text.as_str().into());
                Field::new(new, &convert(&old, kind, now()))
            }
            ("base", _, Some(text)) => field.with(new, text),
            ("pick", ..) => field.with(new, value.to_owned()),
            _ => field,
        };
        sheet.field = Some(field);
        sheet.mistake = None;
        let focus = sheet.focus();
        self.save_draft();
        self.draw();
        if focus != "sheet-name" {
            self.page(|page| page.focus(&focus, seat));
        }
        true
    }

    // What is shown

    /// Show another folder.
    /// The folder that is shown, or the key in it that is selected. It never has a value in it.
    fn route(&self) -> String {
        let place = match &self.selected {
            Some(key @ Place::Key(..)) if !self.folders().has(key) => key,
            _ => &self.place,
        };
        match place {
            Place::Root => "/".to_owned(),
            Place::Group(name) => routes::of(["groups", name]),
            Place::Domain(name) => routes::of(["domains", name]),
            Place::Key(domain, path) => {
                let path = path.iter().map(String::as_str);
                routes::of(["domains", domain].into_iter().chain(path))
            }
        }
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str, seat: &str) -> bool {
        let parts = routes::parts(route).unwrap_or_default();
        let place = match parts.as_slice() {
            [] if route.starts_with('/') => Place::Root,
            [kind, name] if kind == "groups" => Place::Group(name.clone()),
            [kind, name, path @ ..] if kind == "domains" && self.domains.contains_key(name) => {
                match path.is_empty() {
                    true => Place::Domain(name.clone()),
                    false => Place::Key(name.clone(), path.to_vec()),
                }
            }
            _ => return false,
        };
        if matches!(place, Place::Group(_)) && !self.folders().has(&place) {
            return false;
        }
        self.visit(place, true, seat);
        true
    }

    fn go(&mut self, place: Place) {
        if let Some(name) = place.domain() {
            let domain = self.domains.entry(name.to_owned());
            domain.or_insert_with(|| Domain::new(name));
        }
        self.place = place;
        let trail = self.folders().trail(&self.place);
        self.open
            .extend(trail.into_iter().filter(|p| *p != self.place));
        self.close_search();
        self.new_list();
    }

    fn close_search(&mut self) {
        if !self.text.is_empty() {
            self.text.clear();
            self.find += 1;
        }
    }

    /// Show a folder, or something in the one that it is in. `goes_in` is for tables, which can be both.
    fn visit(&mut self, to: Place, goes_in: bool, seat: &str) {
        if let Place::Key(domain, path) = &to {
            let is_own = self.domains.get(domain).is_some_and(|d| d.is_own(path));
            self.only_own &= is_own;
        }
        let is_folder = goes_in && self.folders().has(&to);
        if is_folder || !matches!(to, Place::Key(..)) {
            self.go(to);
        } else {
            let parent = self.folders().parent(&to);
            self.go(parent);
            self.selected = Some(to);
        }
        self.show(seat);
    }

    /// Show what has just been chosen, and give the list the focus.
    fn show(&mut self, seat: &str) {
        self.is_in_content = true;
        self.refresh();
        let list = self.list_id();
        let place = match draw::is_empty(self) {
            true => "body".to_owned(),
            false => list.clone(),
        };
        self.page(|page| {
            if let Some(at) = self.node_at() {
                page.message("reveal", "tree", &[val("index", at.to_string())]);
            }
            if let Some(at) = self.at() {
                page.message("reveal", &list, &[val("index", at.to_string())]);
            }
            page.focus(&place, seat);
        });
    }

    /// The folder around this one, with this one selected
    fn up(&mut self, seat: &str) {
        let old = self.place.clone();
        let parent = self.folders().parent(&old);
        self.go(parent);
        self.selected = Some(old);
        self.show(seat);
    }

    fn list_id(&self) -> String {
        let kind = if self.is_searching() { "found" } else { "rows" };
        format!("{kind}-{}", self.list)
    }

    /// How many lines the table has
    fn count(&self) -> usize {
        match self.is_searching() {
            true => self.hits.len(),
            false => self.lines.len(),
        }
    }

    /// What is in a line of it
    fn line(&self, at: usize) -> Option<Place> {
        if self.is_searching() {
            let hit = self.hits.get(at)?;
            return Some(Place::key(&hit.domain, &hit.path));
        }
        Some(self.lines.get(at)?.place.clone())
    }

    /// Which line of it is selected
    fn at(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        (0..self.count()).find(|i| self.line(*i).as_ref() == Some(selected))
    }

    /// Which line of the tree is shown
    fn node_at(&self) -> Option<usize> {
        self.nodes.iter().position(|n| n.place == self.place)
    }

    /// Open or close a folder of the tree. Returns whether it is one that wasn't like that.
    fn toggle(&mut self, at: usize, to: Option<bool>) -> bool {
        let Some(node) = self.nodes.get(at) else {
            return false;
        };
        let place = node.place.clone();
        let Some(is_open) = node.is_open.filter(|o| to != Some(*o)) else {
            return false;
        };
        if is_open {
            // What is shown would be in a folder that is closed.
            let is_inside = self.folders().trail(&self.place).contains(&place);
            if is_inside && self.place != place {
                self.go(place.clone());
            }
            self.open.remove(&place);
        } else {
            self.open.insert(place);
        }
        self.refresh();
        true
    }

    /// Left and right in the tree, which can also go to a folder around or in this one
    fn step_in_tree(&mut self, is_right: bool) {
        let Some(at) = self.node_at() else {
            return;
        };
        if self.toggle(at, Some(is_right)) {
            return;
        }
        let to = match is_right {
            true => self
                .nodes
                .get(at + 1)
                .filter(|_| self.nodes[at].is_open == Some(true)),
            false => None,
        };
        let to = match (to, is_right) {
            (Some(node), _) => node.place.clone(),
            (None, false) if self.place != Place::Root => self.folders().parent(&self.place),
            _ => return,
        };
        self.go(to);
        self.refresh();
    }

    /// A line was double-clicked, or Enter pressed.
    fn enter(&mut self, at: usize, seat: &str) {
        let Some(place) = self.line(at) else {
            return;
        };
        if self.is_searching() {
            self.text.clone_into(&mut self.sought);
            return self.visit(place, false, seat);
        }
        self.selected = Some(place.clone());
        if self.folders().has(&place) {
            return self.visit(place, true, seat);
        }
        let on = self.value().and_then(|(_, _, value)| value.as_bool());
        match (on, place) {
            // There is nothing to type.
            (Some(is_on), Place::Key(domain, path)) => {
                self.change(&domain, &path, Some((!is_on).into()));
                self.refresh();
            }
            _ => self.edit(),
        }
    }

    /// Go to the next key with what was searched for, or the one before.
    fn find_next(&mut self, is_back: bool, seat: &str) {
        if self.is_searching() {
            self.text.clone_into(&mut self.sought);
        }
        let hits = search::find(self.domains.values(), &self.sought);
        if hits.is_empty() {
            return self.focus_search(seat);
        }
        let place = |hit: &Hit| Place::key(&hit.domain, &hit.path);
        let at = hits.iter().position(|h| Some(place(h)) == self.selected);
        let to = match (at, is_back) {
            (Some(at), false) => (at + 1) % hits.len(),
            (None, false) => 0,
            (Some(at), true) if at > 0 => at - 1,
            _ => hits.len() - 1,
        };
        self.visit(place(&hits[to]), false, seat);
    }

    fn focus_search(&mut self, seat: &str) {
        self.is_in_content &= !self.is_narrow();
        self.draw();
        let id = format!("find-{}", self.find);
        self.page(|page| page.focus(&id, seat));
    }

    // What someone does

    fn show_sheet(&mut self, about: About, name: &str, field: Option<Field>) {
        self.close_sheet();
        let sheet = Sheet {
            about,
            domain: self.current_name().unwrap_or_default().to_owned(),
            given: name.to_owned(),
            name: name.to_owned(),
            field,
            mistake: None,
        };
        self.page(|page| sheet.window(page));
        self.sheet = Some(sheet);
        self.draw();
    }

    fn close_sheet(&mut self) {
        if let Some(sheet) = self.sheet.take() {
            let (kind, id) = sheet.object();
            self.parts.sheet.clear();
            self.page(|page| page.remove(kind, id));
            self.save_draft();
        }
    }

    /// Ask for another value.
    fn edit(&mut self) {
        let value = self.value().map(|(_, path, v)| (path.clone(), v.clone()));
        if let Some((path, value)) = value {
            let field = Field::new(self.number(), &value);
            self.show_sheet(About::Edit(path), "", Some(field));
        }
    }

    /// What Enter does
    fn accept_usual(&mut self, seat: &str) {
        let adds = self.sheet.as_ref().is_some_and(|s| s.adds(&self.domains));
        self.accept(adds, seat);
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
            About::Edit(_) => None,
            About::NewKey(table) => {
                let path = [table.as_slice(), std::slice::from_ref(&name)].concat();
                let taken = self.domains.get(&sheet.domain).and_then(|d| d.get(&path));
                let taken = taken.map(|_| tr!("A key with this name already exists"));
                mistake(&name, !table.is_empty()).or(taken)
            }
            About::Rename(path) if path.last() == Some(&name) => None,
            About::Rename(path) => {
                let new = [&path[..path.len() - 1], std::slice::from_ref(&name)].concat();
                let taken = self.domains.get(&sheet.domain).and_then(|d| d.get(&new));
                let taken = taken.map(|_| tr!("A key with this name already exists"));
                mistake(&name, path.len() > 1).or(taken)
            }
        };
        let value = sheet.field.as_ref().map(Field::read).transpose();
        let value = match (mistake, value) {
            (None, Ok(value)) => value,
            (mistake, value) => {
                sheet.mistake = mistake.map(str::to_owned).or(value.err());
                if sheet.is_alert() {
                    self.page(|page| sheet.window(page));
                }
                self.sheet = Some(sheet);
                return self.draw();
            }
        };
        let (kind, id) = sheet.object();
        self.parts.sheet.clear();
        self.page(|page| page.remove(kind, id));
        self.save_draft();
        match sheet.about {
            About::Warning => {
                let value = [val("value", "true"), val("type", "bool")];
                self.page(|page| page.message("set", "warned", &value));
            }
            About::NewDomain => {
                self.visit(Place::Domain(name.clone()), true, seat);
                self.load(&name);
            }
            About::NewKey(mut path) => {
                path.push(name);
                self.change(&sheet.domain, &path, value);
                self.visit(Place::Key(sheet.domain, path), false, seat);
            }
            About::Edit(path) => {
                let old = self.domains.get(&sheet.domain).and_then(|d| d.get(&path));
                let is_new = old.zip(value.as_ref()).is_none_or(|(a, b)| !is_same(a, b));
                if is_new {
                    self.change(&sheet.domain, &path, value);
                }
                self.show(seat);
            }
            About::Rename(path) if path.last() == Some(&name) => {}
            About::Rename(path) => self.rename(&sheet.domain, &path, &name),
            About::Import(text) => {
                self.visit(Place::Domain(name.clone()), true, seat);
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
        // It may be what is shown, or around that.
        let moved = |place: &Place| match place {
            Place::Key(domain, inner) if domain == name => {
                let rest = inner.strip_prefix(path)?;
                Some(Place::Key(name.to_owned(), [new.as_slice(), rest].concat()))
            }
            _ => None,
        };
        let open = self.open.iter().filter_map(moved).collect::<Vec<_>>();
        let (place, selected) = (moved(&self.place), self.selected.as_ref().and_then(moved));
        self.open.extend(open);
        if let Some(place) = place {
            self.place = place;
        }
        self.selected = selected.or(self.selected.take());
        self.refresh();
    }

    /// Read a file, and ask which domain it is for.
    fn import(&mut self, path: &FilePath) {
        let text = match std::fs::metadata(path) {
            Ok(about) if about.len() > LONGEST => Err(tr!("The file is too large.").to_owned()),
            _ => std::fs::read_to_string(path).map_err(|e| e.to_string()),
        };
        let text = text.and_then(|t| {
            let document = t.parse::<toml_edit::DocumentMut>();
            document.map(|_| t).map_err(|e| value::reason(&e))
        });
        match text {
            Err(e) => self.note(tr!("The file couldn’t be imported"), &e),
            Ok(text) => {
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                let name = if is_name(&name) { &*name } else { "" };
                self.show_sheet(About::Import(text), name, None);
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
            (_, _, None) => self.note(
                tr!("The file couldn’t be opened"),
                tr!("Apps can’t be opened because byo-apps isn’t running."),
            ),
        }
    }

    fn ask_file(&mut self, is_import: bool) {
        let mut props = vec![
            val("parent", "w"),
            val(
                "filters",
                format!("{}:*.toml;{}:*", tr!("Settings"), tr!("All files")),
            ),
            val("mode", if is_import { "open" } else { "save" }),
        ];
        if !is_import {
            let Some(domain) = self.current() else {
                return;
            };
            props.push(val("title", tr!("Export “{domain}”", domain = domain.name)));
            props.push(val("name", format!("{}.toml", domain.name)));
            self.export = domain.own.clone().unwrap_or_default();
        } else {
            props.push(val("title", tr!("Import Settings")));
        }
        let id = if is_import { "import" } else { "export" };
        self.page(|page| page.put("file-dialog", id, &props));
    }

    /// Whether something can be done now, for menus and buttons
    fn can(&self, name: &str) -> bool {
        let is_own = |(domain, path, _): (&Domain, &Path, &Value)| domain.is_own(path);
        let has_own = self.current().is_some_and(|d| d.own.is_some());
        let has_service = self.service.is_some();
        match name {
            "domain" | "import" => has_service,
            "undo" => self.history.can_undo(),
            "redo" => self.history.can_redo(),
            "export" | "clear" => has_own,
            "file" | "show" => self.current().is_some_and(draw::has_file),
            "copy-command" | "copy-value" => self.value().is_some(),
            "change" => has_service && self.value().is_some(),
            "rename" | "reset" => self.value().is_some_and(is_own),
            "up" => self.place != Place::Root,
            _ if name.starts_with("new") => has_service && self.current().is_some(),
            _ => true,
        }
    }

    /// Something from the menu or a button. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !self.can(name) {
            return false;
        }
        match name {
            "domain" => self.show_sheet(About::NewDomain, "", None),
            "import" => self.ask_file(true),
            "export" => self.ask_file(false),
            "file" => self.open_file(false),
            "show" => self.open_file(true),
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
            "copy-path" => {
                let text = self.target().written();
                self.copy(text, seat);
            }
            "change" => self.edit(),
            "rename" => {
                let path = self.value().map(|(_, path, _)| path.clone());
                if let Some(path) = path {
                    let name = path.last().cloned().unwrap_or_default();
                    self.show_sheet(About::Rename(path), &name, None);
                }
            }
            "reset" => {
                if let Place::Key(domain, path) = self.target().clone() {
                    self.change(&domain, &path, None);
                    self.refresh();
                }
            }
            "clear" => {
                let domain = self.current_name().unwrap_or_default().to_owned();
                let asked = Asked::Edit(domain.clone(), Vec::new());
                self.replace(&domain, "", None, asked);
            }
            "find" => self.focus_search(seat),
            "find-next" => self.find_next(false, seat),
            "find-previous" => self.find_next(true, seat),
            "up" => self.up(seat),
            "address" => {
                self.is_in_content = true;
                self.draw();
                let id = format!("address-{}", self.address_field);
                self.page(|page| {
                    page.focus(&id, seat);
                    let mut all = vec![val("by", "all")];
                    all.extend((!seat.is_empty()).then(|| val("seat", seat)));
                    page.message("select", &id, &all);
                });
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
            // What was typed is saved, unless it is wrong. Then people get to see that.
            "close" if !self.finish() => {}
            "close" => self.close(),
            "new" => self.new_key(Kind::Text),
            _ => {
                let kind = name.strip_prefix("new-").and_then(Kind::from_name);
                let Some(kind) = kind else {
                    return false;
                };
                self.new_key(kind);
            }
        }
        true
    }

    /// Ask for a key in the folder that is shown, or else in the domain that is selected.
    fn new_key(&mut self, kind: Kind) {
        if self.is_searching() || self.place.domain().is_none() {
            let selected = self.current_name().map(|d| Place::Domain(d.to_owned()));
            let place = match self.place.domain() {
                Some(_) => Some(self.place.clone()),
                None => selected,
            };
            place.into_iter().for_each(|p| self.go(p));
        }
        self.is_in_content = true;
        self.selected = None;
        self.refresh();
        let path = self.place.path().to_vec();
        let field = Field::new(self.number(), &kind.empty(now()));
        self.show_sheet(About::NewKey(path), "", Some(field));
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
                    self.show_sheet(About::Warning, "", None);
                }
            }
            ("w", "close") => return self.act("close", seat),
            ("sheet", "close") => self.close_sheet(),
            ("w" | "sheet", "configure") => {
                self.page(|page| page.resize(id, props));
            }
            ("w", "activate") => {
                let place = match draw::is_empty(self) {
                    true => "body".to_owned(),
                    false => self.list_id(),
                };
                self.page(|page| page.focus(&place, seat));
            }
            ("sheet", "activate") => {
                if let Some(sheet) = &self.sheet {
                    self.page(|page| page.focus(&sheet.focus(), seat));
                }
            }
            ("sheet-body", "keydown") => match get(props, "key").unwrap_or_default() {
                "Escape" => self.close_sheet(),
                "Enter" => self.accept_usual(seat),
                _ => return false,
            },
            ("question", "press") => {
                let answer = Answer::of(props);
                if let Some(sheet) = &mut self.sheet {
                    answer.text.clone_into(&mut sheet.name);
                    sheet.mistake = None;
                }
                match answer.button {
                    "ok" => self.accept(false, seat),
                    _ => self.close_sheet(),
                }
            }
            ("sheet-name", "input" | "change") => {
                if let Some(sheet) = &mut self.sheet {
                    value.clone_into(&mut sheet.name);
                    sheet.mistake = None;
                }
                if has(props, "entered") {
                    self.accept_usual(seat);
                } else {
                    // There can be settings in it already.
                    self.draw();
                }
            }
            ("body", "keydown") => return self.key(props, seat),
            ("split", "navigate") => {
                return self.go_to(get(props, "route").unwrap_or_default(), seat);
            }
            ("split", "back") => return self.act("back", seat),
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
                        if let Err(e) = byo_kit::files::write(path, &self.export) {
                            self.note(tr!("The settings couldn’t be exported"), &e.to_string());
                        }
                    }
                    None => {}
                }
            }
            ("tree", "range") => {
                self.tree_range = range;
                self.draw();
            }
            ("tree", "select") => {
                let node = selected().and_then(|i| self.nodes.get(i));
                if let Some(place) = node.map(|n| n.place.clone()) {
                    self.go(place);
                    self.is_in_content = true;
                    self.refresh();
                }
            }
            ("tree", "open") => return self.toggle(at("index"), None),
            (_, "range") if is_list => {
                self.range = range;
                self.draw();
            }
            (_, "select") if is_list => {
                self.selected = selected().and_then(|i| self.line(i));
                self.draw();
            }
            (_, "open") if is_list => self.enter(at("index"), seat),
            // One that was there before
            (_, "range" | "select" | "open") => {}
            ("middle" | "tree-box", "pointerdown") => {
                if get(props, "button") != Some("2") {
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
                (Some(("address", number)), "input" | "change") => {
                    // One that isn't there any more loses the focus, too.
                    if number == self.address_field.to_string() {
                        self.find_address(value, kind, props, seat);
                    }
                }
                (Some(("edit", number)), "input" | "change") => {
                    return self.typed(number, props, seat);
                }
                (Some((what @ ("kind" | "base" | "pick"), number)), "change") => {
                    return self.set(what, number, value, seat);
                }
                _ => return false,
            },
        }
        true
    }

    /// Someone types an address.
    fn find_address(&mut self, value: &str, kind: &str, props: &[Prop], seat: &str) {
        let had_mistake = self.lost.take().is_some();
        if has(props, "entered") {
            let found = self.folders().find(value);
            match found {
                Some(place) => {
                    // The same place can be written in several ways.
                    self.reset_address();
                    return self.visit(place, true, seat);
                }
                None => self.lost = Some(byo_kit::page::cut(value.trim(), 80)),
            }
        } else if kind == "change" && value != self.address() {
            // Someone does something else instead.
            self.reset_address();
        } else if !had_mistake {
            return;
        }
        self.draw();
    }

    fn search(&mut self, value: &str, props: &[Prop]) {
        if value != self.text {
            let was_searching = self.is_searching();
            value.clone_into(&mut self.text);
            if was_searching != self.is_searching() {
                self.new_list();
            }
            self.refresh();
        }
        if has(props, "entered") && self.is_searching() && self.is_narrow() {
            self.is_in_content = true;
            self.draw();
        }
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let items = draw::MENUS.iter().flat_map(|(_, items)| items.iter());
        let mut items = items.chain(&draw::NEW);
        let found =
            items.find(|(_, _, keys)| !keys.is_empty() && byo_kit::keys::is_shortcut(keys, props));
        if let Some((name, ..)) = found {
            return self.act(name, seat);
        }
        let target = get(props, "target").unwrap_or_default();
        let is_in_list = target == self.list_id();
        match get(props, "key").unwrap_or_default() {
            "Escape" if self.lost.is_some() || target.starts_with("address-") => {
                self.reset_address();
                self.show(seat);
            }
            "Escape" if self.is_searching() => {
                self.close_search();
                self.new_list();
                self.refresh();
            }
            "Escape" if self.is_narrow() && self.is_in_content => return self.act("back", seat),
            "Delete" | "Backspace" if is_in_list => return self.act("reset", seat),
            "ArrowRight" if target == "tree" => self.step_in_tree(true),
            "ArrowLeft" if target == "tree" => self.step_in_tree(false),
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
                return !(quits && self.finish()) && self.is_open;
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
                    let kind = get(&props, "kind").and_then(Kind::from_name);
                    if let (Some(domain), Some(path), Some(text)) = (domain, path, text) {
                        let kind = kind.unwrap_or(Kind::Text);
                        self.restored = Some((domain.to_owned(), path, kind, text.to_owned()));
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
        if self.is_open && formats::is_new(&commands) {
            self.page(|page| page.patch("app-window", "w", &[val("title", tr_now!(NAME))]));
            self.refresh();
        }
        commands.into_iter().all(|c| self.command(c))
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = std::sync::mpsc::channel();
    let mut app = App::new(SharedOut::new(io::stdout()));
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    formats::observe(&app.out);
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
