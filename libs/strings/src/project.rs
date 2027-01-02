//! Where everything is in our repository: programs, templates and translations.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use crate::document::{Document, Entry, Key};
use crate::extract::{Unmarked, extract};
use crate::merge::{Memory, merge};

/// The catalog that is written by hand, with words for all programs
pub const COMMON: &str = "common";
/// What is in the `app.toml` files: names of apps and so on
pub const APPS: &str = "apps";
/// What is in `services/components/list`
pub const COMPONENTS: &str = "components";
/// What is in `services/widgets/widgets`
pub const WIDGETS: &str = "widgets";
/// What is in `services/menus/menus`
pub const MENUS: &str = "app-menus";

pub struct Project {
    pub root: PathBuf,
}

/// What was found in the source of one program
#[derive(Default)]
pub struct Program {
    pub template: Document,
    pub unmarked: Vec<(String, Unmarked)>,
    pub mistakes: Vec<String>,
}

fn sources(folder: &Path, all: &mut Vec<PathBuf>) -> io::Result<()> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)?
        .flatten()
        .map(|f| f.path())
        .collect();
    files.sort();
    for path in files {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if path.is_dir() {
            // One that is a program of its own
            if name != "tests" && !path.join("Cargo.toml").is_file() {
                sources(&path, all)?;
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") {
            all.push(path);
        }
    }
    Ok(())
}

/// What is the same is there once, with all its places and comments. The order is that of the files.
fn add(document: &mut Document, entry: Entry) -> Option<String> {
    let found = document.entries.iter_mut().find(|e| e.key() == entry.key());
    let Some(old) = found else {
        document.entries.push(entry);
        return None;
    };
    for place in entry.places {
        if !old.places.contains(&place) {
            old.places.push(place);
        }
    }
    for comment in entry.comments {
        if !old.comments.contains(&comment) {
            old.comments.push(comment);
        }
    }
    match (&old.plural, entry.plural) {
        (Some(a), Some(b)) if *a != b => Some(format!("{:?} has two plurals", old.id)),
        (None, Some(new)) => {
            old.plural = Some(new);
            None
        }
        _ => None,
    }
}

impl Project {
    /// The one that this was built from, or that the current folder is in
    pub fn find() -> Self {
        let here = std::env::current_dir().unwrap_or_default();
        let found = here.ancestors().find(|f| f.join("assets/locale").is_dir());
        let built = || Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        Self {
            root: found.unwrap_or_else(built).to_owned(),
        }
    }

    pub fn locale(&self) -> PathBuf {
        self.root.join("assets/locale")
    }

    pub fn template(&self, domain: &str) -> PathBuf {
        self.locale().join(format!("templates/{domain}.pot"))
    }

    pub fn translation(&self, language: &str, domain: &str) -> PathBuf {
        self.locale().join(format!("{language}/{domain}.po"))
    }

    /// Those that there is a glossary for
    pub fn languages(&self) -> Vec<String> {
        self.names("glossary", "toml")
    }

    /// The names of all templates
    pub fn domains(&self) -> Vec<String> {
        self.names("templates", "pot")
    }

    fn names(&self, folder: &str, end: &str) -> Vec<String> {
        let all = std::fs::read_dir(self.locale().join(folder));
        let all = all.into_iter().flatten().flatten().map(|f| f.path());
        let all = all.filter(|p| p.extension().is_some_and(|e| e == end));
        let mut all: Vec<String> = all
            .filter_map(|p| Some(p.file_stem()?.to_str()?.to_owned()))
            .collect();
        all.sort();
        all
    }

    fn toml(&self, path: &Path) -> Option<toml::Value> {
        std::fs::read_to_string(path).ok()?.parse().ok()
    }

    /// The names and folders of all programs and libraries
    pub fn programs(&self) -> Vec<(String, PathBuf)> {
        let all = self.toml(&self.root.join("Cargo.toml"));
        let members = all
            .as_ref()
            .and_then(|t| t.get("workspace")?.get("members")?.as_array());
        let mut programs = Vec::new();
        for member in members.into_iter().flatten().filter_map(|m| m.as_str()) {
            let folder = self.root.join(member);
            let package = self.toml(&folder.join("Cargo.toml"));
            let name = package
                .as_ref()
                .and_then(|p| p.get("package")?.get("name")?.as_str());
            programs.extend(name.map(|n| (n.to_owned(), folder)));
        }
        programs.sort();
        programs
    }

    pub fn common(&self) -> Document {
        self.read(&self.template(COMMON))
    }

    pub fn read(&self, path: &Path) -> Document {
        std::fs::read_to_string(path).map_or_else(|_| Document::default(), |t| Document::read(&t))
    }

    /// Everything that a program says, without what is common
    pub fn extract(&self, folder: &Path, common: &Document) -> io::Result<Program> {
        let mut program = Program::default();
        let mut files = Vec::new();
        sources(&folder.join("src"), &mut files)?;
        for path in files {
            let source = std::fs::read_to_string(&path)?;
            let name = path.strip_prefix(&self.root).unwrap_or(&path);
            let name = name.to_string_lossy().replace('\\', "/");
            let found = extract(&name, &source);
            program.mistakes.extend(found.mistakes);
            let unmarked = found.unmarked.into_iter().map(|u| (name.clone(), u));
            program.unmarked.extend(unmarked);
            for entry in found.entries {
                let is_common = common.entries.iter().any(|c| {
                    c.key() == entry.key() && c.plural.is_some() == entry.plural.is_some()
                });
                if !is_common && !entry.id.trim().is_empty() {
                    program.mistakes.extend(add(&mut program.template, entry));
                }
            }
        }
        Ok(program)
    }

    /// What is said about components. `byo_kit::component` shows it.
    pub fn extract_components(&self, common: &Document) -> Document {
        let mut document = Document::default();
        let folder = self.root.join("services/components/list");
        let files = std::fs::read_dir(&folder).into_iter().flatten().flatten();
        let mut files: Vec<_> = files.map(|f| f.path()).collect();
        files.sort();
        for path in files {
            let all = self.toml(&path);
            let Some(all) = all.as_ref().and_then(|a| a.as_table()) else {
                continue;
            };
            let place = path.strip_prefix(&self.root).unwrap_or(&path);
            let place = place.to_string_lossy().into_owned();
            let mut pending = vec![all];
            while let Some(table) = pending.pop() {
                for (key, value) in table {
                    match (key.as_str(), value) {
                        // Names of packages and files aren't for people.
                        ("packages" | "files", toml::Value::Table(inside)) => {
                            let notes = inside.values().filter_map(|v| v.as_table());
                            pending.extend(notes);
                        }
                        ("files", toml::Value::Array(_)) => {}
                        (_, toml::Value::Table(inside)) => pending.push(inside),
                        (_, toml::Value::Array(several)) => {
                            pending.extend(several.iter().filter_map(|v| v.as_table()));
                        }
                        (key, toml::Value::String(text)) => {
                            let is_package = table.len() <= 2 && table.contains_key("note");
                            let comment = match key {
                                "name" if !is_package => "The name of a program or a dictionary",
                                "to" if table.contains_key("license")
                                    || table.contains_key("name") =>
                                {
                                    "Comes after “Install ffmpeg to …”, and says what one can do then"
                                }
                                "why" => "More about a program or a dictionary",
                                "license" => "The license",
                                "note" => "About a package",
                                _ => continue,
                            };
                            let entry = Entry {
                                id: text.clone(),
                                comments: vec![comment.to_owned()],
                                places: vec![place.clone()],
                                ..Entry::default()
                            };
                            let is_common = common.entries.iter().any(|c| c.key() == entry.key());
                            if !text.is_empty() && !is_common {
                                add(&mut document, entry);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        document
    }

    /// The names of widgets, and what they say about themselves
    pub fn extract_widgets(&self, common: &Document) -> Document {
        let mut document = Document::default();
        let folder = self.root.join("services/widgets/widgets");
        let files = std::fs::read_dir(&folder).into_iter().flatten().flatten();
        let mut files: Vec<_> = files.map(|f| f.path()).collect();
        files.sort();
        for path in files {
            let all = self.toml(&path);
            let all = all.as_ref().and_then(|a| a.get("widget")?.as_array());
            let place = path.strip_prefix(&self.root).unwrap_or(&path);
            for widget in all.into_iter().flatten() {
                let texts = [
                    ("name", "The name of a widget"),
                    ("about", "What a widget shows"),
                ];
                for (key, comment) in texts {
                    let text = widget.get(key).and_then(|t| t.as_str());
                    let entry = Entry {
                        id: text.unwrap_or_default().to_owned(),
                        comments: vec![comment.to_owned()],
                        places: vec![place.to_string_lossy().into_owned()],
                        ..Entry::default()
                    };
                    let is_common = common.entries.iter().any(|c| c.key() == entry.key());
                    if !entry.id.is_empty() && !is_common {
                        add(&mut document, entry);
                    }
                }
            }
        }
        document
    }

    /// The labels in menu bars for apps of others. `byo-menus` shows them, and finds words such as “File” with the context `menu`.
    pub fn extract_menus(&self, common: &Document) -> Document {
        fn find<'a>(items: Option<&'a toml::Value>, above: &str, all: &mut Vec<(&'a str, String)>) {
            for item in items.and_then(|i| i.as_array()).into_iter().flatten() {
                let Some(label) = item.get("label").and_then(|l| l.as_str()) else {
                    continue;
                };
                all.push((label, above.to_owned()));
                find(item.get("items"), &format!("In the menu “{label}”"), all);
            }
        }
        let mut document = Document::default();
        let folder = self.root.join("services/menus/menus");
        let files = std::fs::read_dir(&folder).into_iter().flatten().flatten();
        let mut files: Vec<_> = files.map(|f| f.path()).collect();
        files.sort();
        for path in files {
            let Some(all) = self.toml(&path) else {
                continue;
            };
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            let place = path.strip_prefix(&self.root).unwrap_or(&path);
            let mut found = Vec::new();
            find(all.get("app"), "In the menu of the app", &mut found);
            find(all.get("menu"), "In the menu bar", &mut found);
            for (label, above) in found {
                let is_known = |c: &Entry| {
                    c.id == label && matches!(c.context.as_deref(), None | Some("menu"))
                };
                if !common.entries.iter().any(is_known) {
                    let entry = Entry {
                        id: label.to_owned(),
                        comments: vec![format!("{above} of {name}")],
                        places: vec![place.to_string_lossy().into_owned()],
                        ..Entry::default()
                    };
                    add(&mut document, entry);
                }
            }
        }
        document
    }

    /// The names of apps and their actions, from the files that the `.desktop` files are made from
    pub fn extract_apps(&self, common: &Document) -> Document {
        let mut document = Document::default();
        for (_, folder) in self.programs() {
            let path = folder.join("app.toml");
            let Some(app) = self.toml(&path) else {
                continue;
            };
            let place = path
                .strip_prefix(&self.root)
                .unwrap_or(&path)
                .to_string_lossy()
                .into_owned();
            let mut put = |value: Option<&toml::Value>, comment: &str| {
                let Some(text) = value.and_then(|v| v.as_str()).filter(|t| !t.is_empty()) else {
                    return;
                };
                let entry = Entry {
                    id: text.to_owned(),
                    comments: vec![comment.to_owned()],
                    places: vec![place.clone()],
                    ..Entry::default()
                };
                if !common.entries.iter().any(|c| c.key() == entry.key()) {
                    add(&mut document, entry);
                }
            };
            put(app.get("name"), "The name of an app");
            put(app.get("generic-name"), "What kind of app it is");
            put(app.get("comment"), "What an app is for");
            let actions = app.get("action").and_then(|a| a.as_array());
            for action in actions.into_iter().flatten() {
                put(action.get("label"), "An item in the menu of an app’s icon");
            }
            // For searching, with a semicolon between them
            let words = app.get("keywords").and_then(|k| k.as_array());
            let words: Vec<&str> = words
                .into_iter()
                .flatten()
                .filter_map(|w| w.as_str())
                .collect();
            if !words.is_empty() {
                let words = toml::Value::String(words.join(";"));
                let comment = "Words that people may search for to find this app, with semicolons between them. Others can be added";
                put(Some(&words), comment);
            }
        }
        document
    }

    /// The templates of everything as they should be now, and what is wrong in the source
    pub fn templates(&self) -> io::Result<(BTreeMap<String, Document>, Vec<String>)> {
        let common = self.common();
        let mut all = BTreeMap::new();
        let mut mistakes = Vec::new();
        for (name, folder) in self.programs() {
            if !folder.join("src").is_dir() {
                continue;
            }
            let program = self.extract(&folder, &common)?;
            mistakes.extend(program.mistakes);
            if !program.template.entries.is_empty() {
                all.insert(name, program.template);
            }
        }
        all.insert(APPS.to_owned(), self.extract_apps(&common));
        all.insert(COMPONENTS.to_owned(), self.extract_components(&common));
        all.insert(WIDGETS.to_owned(), self.extract_widgets(&common));
        all.insert(MENUS.to_owned(), self.extract_menus(&common));
        for document in all.values_mut() {
            let fields = [
                ("Project-Id-Version", "BYO/OS"),
                ("Content-Type", "text/plain; charset=UTF-8"),
                ("Content-Transfer-Encoding", "8bit"),
            ];
            document.header = fields.map(|(k, v)| (k.to_owned(), v.to_owned())).to_vec();
        }
        Ok((all, mistakes))
    }

    /// The line about forms for numbers, from the glossary of a language
    pub fn plural_forms(&self, language: &str) -> String {
        let path = self.locale().join(format!("glossary/{language}.toml"));
        let found = self.toml(&path);
        let found = found
            .as_ref()
            .and_then(|g| g.get("style")?.get("plural_forms")?.as_str());
        found.unwrap_or("nplurals=2; plural=(n != 1);").to_owned()
    }

    /// Everything that is translated in a language
    pub fn memory(&self, language: &str) -> Memory {
        let mut memory = Memory::new();
        for domain in self.domains() {
            let document = self.read(&self.translation(language, &domain));
            for entry in document.entries.iter().filter(|e| e.is_done()) {
                let key = (entry.key(), entry.plural.is_some());
                memory.entry(key).or_insert_with(|| entry.texts.clone());
            }
        }
        memory
    }

    /// A translation as it should be now, for a template
    pub fn merged(
        &self,
        language: &str,
        domain: &str,
        template: &Document,
        memory: &Memory,
    ) -> Document {
        let mut old = self.read(&self.translation(language, domain));
        for (name, value) in &template.header {
            old.set_field(name, value);
        }
        old.set_field("Language", &language.replace('-', "_"));
        old.set_field("Plural-Forms", &self.plural_forms(language));
        // British English only has what is different.
        let mut new = merge(template, &old, memory);
        if is_variant(language) {
            new.entries.retain(|e| e.is_translated());
        }
        new
    }
}

/// Whether the source is also fine in it, so that only what is different has to be there
pub fn is_variant(language: &str) -> bool {
    language.starts_with("en-")
}

/// Write a file if it is another one. Returns whether it was.
pub fn write(path: &Path, text: &str) -> io::Result<bool> {
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(false);
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, text)?;
    Ok(true)
}

/// A key as one text, for lists
pub fn name((context, id): &Key) -> String {
    match context {
        Some(context) => format!("{id:?} ({context})"),
        None => format!("{id:?}"),
    }
}
