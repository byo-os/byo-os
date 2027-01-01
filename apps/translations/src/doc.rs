//! The file that is open: what is in it, what was changed, and how it gets back into the file.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use byo_kit::localized::plural::Forms;
use byo_kit::tr;
use byo_kit::{files, language};
use byo_strings::checks::{self, Problem};
use byo_strings::document::{Document, Entry};
use byo_strings::merge::{Memory, merge};
use byo_strings::original::Original;

use crate::plurals;

/// Larger files aren't opened. That of the largest program has 5 MB.
const LARGEST: u64 = 32 << 20;

/// What someone types within this time is taken back at once.
const TOGETHER: Duration = Duration::from_secs(3);

/// How much can be taken back
const MOST_STEPS: usize = 500;

/// How to notice that someone else has changed a file
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

impl Stamp {
    /// Nothing if there is no such file
    pub fn of(path: &Path) -> Option<Self> {
        let data = fs::metadata(path).ok()?;
        Some(Self {
            modified: data.modified().ok(),
            len: data.len(),
        })
    }
}

/// What is changed together, so that it is taken back together
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Group {
    Alone,
    /// A field of an entry that someone types in
    Field(usize, String),
    /// Everything that was translated at once
    Batch(u64),
}

#[derive(Debug, Clone)]
enum Old {
    Entries(Vec<(usize, Entry)>),
    Whole(Box<Document>),
}

#[derive(Debug, Clone)]
struct Step {
    old: Old,
    group: Group,
    time: Instant,
}

/// Where a text is with its translation
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Untranslated,
    NeedsWork,
    Done,
}

pub fn state_of(entry: &Entry) -> State {
    match (entry.is_translated(), entry.is_fuzzy) {
        (false, _) => State::Untranslated,
        (true, true) => State::NeedsWork,
        (true, false) => State::Done,
    }
}

pub struct Doc {
    /// Where it is, unless it was never saved
    pub path: Option<PathBuf>,
    /// The template that it was made from, as long as it has no file of its own
    pub template: Option<PathBuf>,
    original: Original,
    pub document: Document,
    /// What the file has
    saved: Option<Document>,
    pub stamp: Option<Stamp>,
    pub is_gone: bool,
    /// The code, such as `pt-BR`, or nothing if nobody knows it
    pub language: String,
    forms: Option<Forms>,
    /// For each entry
    pub problems: Vec<Vec<Problem>>,
    undo: Vec<Step>,
    redo: Vec<Step>,
}

pub fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// Whether it looks like a code of a language that we know, such as `pt_BR`
pub fn is_code(text: &str) -> bool {
    let code = language::plain(text);
    let main = language::main_part(&code);
    let is_fine = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let is_short = code.split('-').all(|p| (2..=8).contains(&p.len()));
    let is_known = plurals::is_known(&main) || language::name(&main) != main;
    is_short && code.chars().all(is_fine) && (2..=3).contains(&main.len()) && is_known
}

/// The language that a file is in by where it is: `de.po`, `app.de.po`, `de/app.po` or `de/LC_MESSAGES/app.po`
pub fn language_of(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy();
    let last = stem.rsplit('.').next().unwrap_or_default();
    let mut folders = path.parent().into_iter().flat_map(Path::iter).rev();
    let mut folder = folders.next().unwrap_or_default().to_string_lossy();
    if folder.eq_ignore_ascii_case("LC_MESSAGES") {
        folder = folders.next().unwrap_or_default().to_string_lossy();
    }
    let all = [&*folder, last];
    let found = all.into_iter().find(|t| is_code(t))?;
    Some(language::plain(found))
}

/// How the language is written in the file
fn header_code(code: &str) -> String {
    code.replace('-', "_")
}

pub fn explain(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => tr!("The file doesn’t exist.").to_owned(),
        io::ErrorKind::PermissionDenied => tr!("You don’t have permission.").to_owned(),
        io::ErrorKind::StorageFull => tr!("The disk is full.").to_owned(),
        _ => error.to_string(),
    }
}

/// Who translates, for the file
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Translator {
    pub name: String,
    pub email: String,
}

impl Translator {
    fn line(&self) -> Option<String> {
        let (name, email) = (self.name.trim(), self.email.trim());
        let all = match (name, email) {
            ("", _) => return None,
            (name, "") => name.to_owned(),
            (name, email) => format!("{name} <{email}>"),
        };
        Some(all.replace(char::is_control, " "))
    }
}

impl Doc {
    /// The error is for people.
    pub fn open(path: &Path) -> Result<Self, String> {
        let problem = |e: io::Error| explain(&e);
        let data = fs::metadata(path).map_err(problem)?;
        if !data.is_file() {
            return Err(tr!("This isn’t a regular file.").into());
        }
        if data.len() > LARGEST {
            return Err(tr!("The file is too large.").into());
        }
        let stamp = Stamp::of(path);
        let bytes = fs::read(path).map_err(problem)?;
        let text = String::from_utf8(bytes)
            .map_err(|_| tr!("The file isn’t UTF-8 text. Convert it with msgconv first."))?;
        let mut doc = Self::read(&text)?;
        doc.language = match doc.document.field("Language").unwrap_or_default().trim() {
            "" => language_of(path).unwrap_or_default(),
            code => language::plain(code),
        };
        if path.extension().is_some_and(|e| e == "pot") {
            doc.language.clear();
        }
        doc.path = Some(path.to_owned());
        doc.stamp = stamp;
        doc.look_again();
        Ok(doc)
    }

    pub fn read(text: &str) -> Result<Self, String> {
        let (original, document) = Original::read(text);
        if document.entries.is_empty() && document.header.is_empty() && !text.trim().is_empty() {
            return Err(tr!("This isn’t a file with translations.").into());
        }
        let mut doc = Self {
            path: None,
            template: None,
            original,
            saved: Some(document.clone()),
            document,
            stamp: None,
            is_gone: false,
            language: String::new(),
            forms: None,
            problems: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
        };
        doc.look_again();
        Ok(doc)
    }

    /// A template has no language, so nothing can be translated in it.
    pub fn is_template(&self) -> bool {
        let mut path = self.path.iter();
        path.any(|p| p.extension().is_some_and(|e| e == "pot"))
    }

    /// A new translation from this one, which is a template
    pub fn translate_into(&self, code: &str, plural_forms: &str) -> Self {
        let mut doc = Self {
            path: None,
            template: self.path.clone(),
            original: self.original.clone(),
            document: self.document.clone(),
            saved: None,
            stamp: None,
            is_gone: false,
            language: String::new(),
            forms: None,
            problems: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
        };
        doc.put_language(code, plural_forms);
        doc.document.entries.retain(|e| !e.is_obsolete);
        for entry in &mut doc.document.entries {
            entry.texts.iter_mut().for_each(String::clear);
            entry.is_fuzzy = false;
        }
        doc.look_again();
        doc
    }

    fn put_language(&mut self, code: &str, plural_forms: &str) {
        self.language = language::plain(code);
        self.document.set_field("Language", &header_code(code));
        if self.document.field("Content-Type").is_none() {
            self.document
                .set_field("Content-Type", "text/plain; charset=UTF-8");
            self.document.set_field("Content-Transfer-Encoding", "8bit");
        }
        if !plural_forms.trim().is_empty() {
            self.document.set_field("Plural-Forms", plural_forms.trim());
        }
        let forms = self.document.forms();
        for entry in &mut self.document.entries {
            let count = if entry.plural.is_some() { forms } else { 1 };
            if !entry.is_obsolete {
                entry.texts.resize(count, String::new());
            }
        }
    }

    /// Say which language it is, and which forms that has.
    pub fn set_language(&mut self, code: &str, plural_forms: &str) {
        self.remember(Old::Whole(Box::new(self.document.clone())), Group::Alone);
        self.put_language(code, plural_forms);
        self.look_again();
    }

    /// The line about the forms in the file
    pub fn plural_forms(&self) -> &str {
        self.document.field("Plural-Forms").unwrap_or_default()
    }

    fn look_again(&mut self) {
        let line = match self.plural_forms() {
            "" => plurals::usual(&self.language).unwrap_or_default(),
            line => line,
        };
        self.forms = Forms::read(line);
        self.problems = (0..self.document.entries.len())
            .map(|i| self.check(i))
            .collect();
    }

    fn check(&self, i: usize) -> Vec<Problem> {
        let entry = &self.document.entries[i];
        if entry.is_obsolete || self.is_template() {
            return Vec::new();
        }
        let language = if self.language.is_empty() {
            "en"
        } else {
            &self.language
        };
        checks::check(language, self.document.forms(), entry)
    }

    /// Which form a number has
    pub fn form_of(&self, number: u64) -> usize {
        let count = self.document.forms();
        let form = self.forms.as_ref().map(|f| f.of(number as f64));
        let form = form.unwrap_or_else(|| usize::from(number != 1));
        form.min(count - 1)
    }

    /// The first numbers that have a form, and whether there are more
    pub fn numbers_of(&self, form: usize) -> (Vec<u64>, bool) {
        let mut all = (0..=1000).filter(|n| self.form_of(*n) == form);
        let first: Vec<u64> = all.by_ref().take(4).collect();
        (first, all.next().is_some())
    }

    /// Whether something would be lost if it was closed now
    pub fn is_changed(&self) -> bool {
        self.is_gone || self.saved.as_ref() != Some(&self.document)
    }

    pub fn entry(&self, i: usize) -> Option<&Entry> {
        self.document.entries.get(i)
    }

    /// How many are done, and how many there are
    pub fn progress(&self) -> (usize, usize) {
        let all = self.document.used();
        all.fold((0, 0), |(done, all), e| {
            (done + usize::from(e.is_done()), all + 1)
        })
    }

    pub fn name(&self) -> String {
        match (&self.path, &self.template) {
            (Some(path), _) => name_of(path),
            (None, _) => self.suggested().1,
        }
    }

    /// Where a new file would be: in the folder of the language if there is one, as in `templates/app.pot` and `de/app.po`, or else next
    /// to its template
    pub fn suggested(&self) -> (Option<PathBuf>, String) {
        let Some(template) = self.path.as_ref().or(self.template.as_ref()) else {
            return (None, format!("{}.po", self.language));
        };
        if self.path.is_some() {
            return (template.parent().map(Path::to_owned), name_of(template));
        }
        let folder = template.parent();
        let codes = [self.language.clone(), header_code(&self.language)];
        let near = [folder, folder.and_then(Path::parent)];
        for near in near.into_iter().flatten() {
            for code in &codes {
                for end in ["", "LC_MESSAGES"] {
                    let place = match end {
                        "" => near.join(code),
                        end => near.join(code).join(end),
                    };
                    let is_last = end.is_empty() && place.join("LC_MESSAGES").is_dir();
                    if place.is_dir() && !is_last {
                        let stem = template.file_stem().unwrap_or_default().to_string_lossy();
                        return (Some(place), format!("{stem}.po"));
                    }
                }
            }
        }
        let name = format!("{}.po", codes[1]);
        (folder.map(Path::to_owned), name)
    }

    // -- changing ------------------------------------------------------------------------------

    fn remember(&mut self, old: Old, group: Group) {
        self.redo.clear();
        let now = Instant::now();
        if let Some(last) = self.undo.last_mut()
            && last.group == group
            && group != Group::Alone
            && (matches!(group, Group::Batch(_)) || now - last.time < TOGETHER)
            && let (Old::Entries(all), Old::Entries(new)) = (&mut last.old, &old)
        {
            last.time = now;
            for (i, entry) in new {
                if !all.iter().any(|(known, _)| known == i) {
                    all.push((*i, entry.clone()));
                }
            }
            return;
        }
        self.undo.push(Step {
            old,
            group,
            time: now,
        });
        if self.undo.len() > MOST_STEPS {
            self.undo.remove(0);
        }
    }

    /// Change one. Returns whether it is different now.
    pub fn change(&mut self, i: usize, group: Group, f: impl FnOnce(&mut Entry)) -> bool {
        let Some(entry) = self.document.entries.get_mut(i) else {
            return false;
        };
        let old = entry.clone();
        f(entry);
        if *entry == old {
            return false;
        }
        // What is approved isn't about another text any more, and what is empty needs no work.
        if !entry.texts.iter().any(|t| !t.is_empty()) {
            entry.is_fuzzy = false;
        }
        if !entry.is_fuzzy {
            entry.previous = None;
        }
        self.remember(Old::Entries(vec![(i, old)]), group);
        self.problems[i] = self.check(i);
        true
    }

    fn swap(&mut self, old: Old) -> Old {
        match old {
            Old::Entries(all) => {
                let mut other = Vec::with_capacity(all.len());
                for (i, entry) in all {
                    other.push((i, std::mem::replace(&mut self.document.entries[i], entry)));
                    self.problems[i] = self.check(i);
                }
                Old::Entries(other)
            }
            Old::Whole(document) => {
                let other = std::mem::replace(&mut self.document, *document);
                let code = language::plain(self.document.field("Language").unwrap_or_default());
                if !code.is_empty() {
                    self.language = code;
                }
                self.look_again();
                Old::Whole(Box::new(other))
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Take back the last change, or what was taken back last. Returns the entry that it was about, or `None` if that is all of
    /// them.
    pub fn go_back(&mut self, is_undo: bool) -> Option<usize> {
        let from = if is_undo {
            &mut self.undo
        } else {
            &mut self.redo
        };
        let step = from.pop()?;
        let about = match &step.old {
            Old::Entries(all) => all.first().map(|(i, _)| *i),
            Old::Whole(_) => None,
        };
        let step = Step {
            old: self.swap(step.old),
            group: Group::Alone,
            time: step.time,
        };
        let to = if is_undo {
            &mut self.redo
        } else {
            &mut self.undo
        };
        to.push(step);
        about
    }

    /// Bring it up to date with a template. Returns how many are new, were changed, and are gone.
    pub fn update(&mut self, template: &Document, memory: &Memory) -> Report {
        let new = merge(template, &self.document, memory);
        let keys =
            |d: &Document| -> HashMap<_, _> { d.used().map(|e| (e.key(), e.clone())).collect() };
        let (before, after) = (keys(&self.document), keys(&new));
        let added = after.iter().filter(|(k, _)| !before.contains_key(*k));
        let (similar, added): (Vec<_>, Vec<_>) = added.partition(|(_, e)| e.is_fuzzy);
        let report = Report {
            new: added.len(),
            similar: similar.len(),
            gone: before.keys().filter(|k| !after.contains_key(*k)).count(),
            untranslated: new.used().filter(|e| !e.is_translated()).count(),
        };
        // What was obsolete before stays so.
        let mut new = new;
        let known: std::collections::HashSet<_> = new.entries.iter().map(Entry::key).collect();
        let old = self.document.entries.iter();
        let old = old.filter(|e| e.is_obsolete && !known.contains(&e.key()));
        new.entries.extend(old.cloned());
        if let Some(date) = template.field("POT-Creation-Date") {
            new.set_field("POT-Creation-Date", date);
        }
        if new != self.document {
            let old = std::mem::replace(&mut self.document, new);
            self.remember(Old::Whole(Box::new(old)), Group::Alone);
            self.look_again();
        }
        report
    }

    // -- files ---------------------------------------------------------------------------------

    /// What goes into the file
    pub fn text(&self) -> String {
        self.original.write(&self.document)
    }

    /// Save it there. Whether someone else has changed the file is up to whoever asks for this.
    pub fn save(&mut self, path: &Path, translator: &Translator) -> Result<(), String> {
        self.sign(translator);
        let text = self.text();
        files::write(path, &text).map_err(|e| explain(&e))?;
        self.path = Some(path.to_owned());
        self.template = None;
        self.stamp = Stamp::of(path);
        self.is_gone = false;
        self.saved = Some(self.document.clone());
        self.original = Original::read(&text).0;
        // What is typed next is another step.
        if let Some(last) = self.undo.last_mut() {
            last.group = Group::Alone;
        }
        Ok(())
    }

    /// Who has changed it, and when. Files that don't have these fields don't get them, as some leave them out on purpose.
    fn sign(&mut self, translator: &Translator) {
        if !self.is_changed() {
            return;
        }
        let now = jiff::Zoned::now();
        let date = now.strftime("%Y-%m-%d %H:%M%z").to_string();
        let fields = [
            ("PO-Revision-Date", Some(date)),
            ("Last-Translator", translator.line()),
        ];
        for (name, value) in fields {
            if let Some(value) = value.filter(|_| self.document.field(name).is_some()) {
                self.document.set_field(name, &value);
            }
        }
    }
}

/// What is different after an update
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub new: usize,
    /// New ones that have got the translation of a similar one
    pub similar: usize,
    pub gone: usize,
    pub untranslated: usize,
}
