//! Shows passwords, and changes them.
//!
//! `byo-passwords` has them, see `PASSWORDS.md`. This never gets to know the password of the file, and asks
//! for each of the others only when someone wants to see or change it.

mod draw;
mod settings;

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::objects::{is, text};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::uri::{decode, encode};
use byo_kit::{context, share};
use byo_kit::{tr, tr_now, trn};
use zeroize::Zeroizing;

const APP: &str = "org.byo.Passwords";

/// How long it says that something was copied
const COPIED: Duration = Duration::from_secs(4);

/// While someone types into a form, the file shouldn't be locked.
const TOUCH: Duration = Duration::from_secs(30);

type Text = Zeroizing<String>;

#[derive(Debug, Clone, PartialEq)]
struct Vault {
    id: String,
    label: String,
    order: f64,
    /// The file that it is in
    path: String,
    is_locked: bool,
}

impl Vault {
    fn file(&self) -> Option<&Path> {
        (!self.path.is_empty()).then(|| Path::new(&self.path))
    }
}

/// One in the list
#[derive(Debug, Clone, Default, PartialEq)]
struct Entry {
    id: String,
    title: String,
    username: String,
    url: String,
    group: String,
    has_code: bool,
    issue: String,
}

/// The rest about the one that is chosen
#[derive(Debug, Clone, Default, PartialEq)]
struct Details {
    entry: Entry,
    has_password: bool,
    is_removed: bool,
    notes: String,
    modified: String,
    /// Other fields, by their names. Those without a value are secret.
    fields: Vec<(String, Option<String>)>,
}

struct Code {
    text: String,
    until: Instant,
    period: u64,
}

/// A field with a name that people have chosen
struct Extra {
    /// What it is called in the file, unless it is new
    old: Option<String>,
    name: String,
    value: Text,
    /// What the text field gets, which isn't what someone has typed since then
    shown: Text,
    is_secret: bool,
    is_gone: bool,
}

/// What someone changes about an entry
struct Form {
    id: Option<String>,
    /// By their names. The first one is what the text field gets.
    values: HashMap<&'static str, (Text, Text)>,
    extras: Vec<Extra>,
    /// Secrets that are still to come
    missing: usize,
    touched: Instant,
    /// Someone has changed something in it.
    is_changed: bool,
}

const FIELDS: [&str; 7] = [
    "title", "username", "password", "url", "otp", "group", "notes",
];

/// What was asked for
enum Asked {
    Entries,
    Details,
    Code,
    /// To be seen
    Secret(String),
    /// For the form
    Value(String),
    Generated,
    Saved,
    Unlocked,
    Copied(String),
    /// Which one, and whether that was to redo it
    Removed(String, bool),
    Restored(String),
    Imported,
    Added,
    Nothing,
}

struct Keyring {
    out: SharedOut,
    settings: Settings,
    client: String,
    is_open: bool,
    width: f64,
    tree: ObjectTree,
    /// The service, once it is there, and the version of what it knows
    service: Option<(String, String)>,
    opener: Option<String>,
    vaults: Vec<Vault>,
    vault: String,
    /// Whether it was asked for the password yet, without anyone having to press something
    was_asked: bool,
    /// `all`, `codes`, `issues`, `removed` or `in GROUP`
    filter: String,
    text: String,
    entries: Vec<Entry>,
    groups: Vec<String>,
    chosen: Option<String>,
    details: Option<Details>,
    /// Secrets that can be seen
    seen: HashMap<String, Text>,
    code: Option<Code>,
    copied: Option<(String, Instant)>,
    form: Option<Form>,
    /// The IDs of those that were deleted, to bring them back, and of those that came back. It ends when the file
    /// is locked.
    undo: Vec<String>,
    redo: Vec<String>,
    /// The one that someone is asked about, as it would be gone for good
    asks_about: Option<String>,
    /// Which items the list wants
    range: (usize, usize),
    /// What the file dialog is for
    asks_import: bool,
    asked: HashMap<u64, Asked>,
    next: u64,
    bar: Parts,
    side: Parts,
    items: Parts,
    stage: Parts,
    rows: Parts,
    titles: Parts,
}

/// An address without a name and a password for it, which some people have there
fn without_user(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(end);
    let host = host.rsplit('@').next().unwrap_or(host);
    format!("{scheme}://{host}{path}")
}

fn lines(props: &[Prop], name: &str) -> Vec<String> {
    let all = get(props, name).unwrap_or_default();
    all.split('\n').map(str::to_owned).collect()
}

impl Entry {
    fn read_all(props: &[Prop]) -> Vec<Self> {
        let count = number(props, "count").unwrap_or(0.0) as usize;
        let names = [
            "ids",
            "titles",
            "usernames",
            "urls",
            "entry-groups",
            "codes",
            "issues",
        ];
        let columns = names.map(|n| lines(props, n));
        let get = |column: usize, i: usize| columns[column].get(i).cloned().unwrap_or_default();
        let read = |i| Self {
            id: get(0, i),
            title: get(1, i),
            username: get(2, i),
            url: get(3, i),
            group: get(4, i),
            has_code: !get(5, i).is_empty(),
            issue: get(6, i),
        };
        (0..count).map(read).collect()
    }
}

impl Details {
    fn read(props: &[Prop]) -> Self {
        let text = |name: &str| get(props, name).unwrap_or_default().to_owned();
        let fields = get(props, "fields").unwrap_or_default().lines();
        let fields = fields.map(|line| match line.split_once('=') {
            Some((name, value)) => (decode(name), Some(decode(value))),
            None => (decode(line), None),
        });
        Self {
            entry: Entry {
                id: text("id"),
                title: text("title"),
                username: text("username"),
                url: text("url"),
                group: text("group"),
                has_code: has(props, "code"),
                issue: text("issue"),
            },
            has_password: has(props, "password"),
            is_removed: has(props, "removed"),
            notes: text("notes"),
            modified: text("modified"),
            fields: fields.collect(),
        }
    }
}

impl Form {
    fn new(details: Option<&Details>, group: &str) -> Self {
        let mut values: HashMap<_, _> = FIELDS.map(|f| (f, Default::default())).into();
        let mut set = |name: &'static str, value: &str| {
            let value: Text = value.to_owned().into();
            values.insert(name, (value.clone(), value));
        };
        set("group", group);
        let mut extras = Vec::new();
        if let Some(details) = details {
            set("title", &details.entry.title);
            set("username", &details.entry.username);
            set("url", &details.entry.url);
            set("group", &details.entry.group);
            set("notes", &details.notes);
            extras.extend(details.fields.iter().map(|(name, value)| {
                let text: Text = value.clone().unwrap_or_default().into();
                Extra {
                    old: Some(name.clone()),
                    name: name.clone(),
                    shown: text.clone(),
                    value: text,
                    is_secret: value.is_none(),
                    is_gone: false,
                }
            }));
        }
        Self {
            id: details.map(|d| d.entry.id.clone()),
            values,
            extras,
            missing: 0,
            touched: Instant::now(),
            is_changed: false,
        }
    }

    fn put(&mut self, name: &str, value: &str) {
        let value: Text = value.to_owned().into();
        if let Some(name) = FIELDS.iter().find(|f| **f == name) {
            self.values.insert(name, (value.clone(), value));
        } else if let Some(extra) = self.extras.iter_mut().find(|e| e.name == name) {
            extra.shown = value.clone();
            extra.value = value;
        }
    }

    fn props(&self) -> Vec<Prop> {
        let mut props: Vec<_> = FIELDS
            .iter()
            .map(|name| val(name, self.values[name].1.trim_end_matches(['\n', '\r'])))
            .collect();
        props.extend(self.id.as_deref().map(|id| val("id", id)));
        let (mut open, mut secret, mut without) = (vec![], vec![], vec![]);
        for extra in &self.extras {
            let name = extra.name.trim();
            if let Some(old) = extra.old.as_ref().filter(|o| extra.is_gone || *o != name) {
                without.push(encode(old.as_bytes()));
            }
            if extra.is_gone || name.is_empty() {
                continue;
            }
            let line = format!(
                "{}={}",
                encode(name.as_bytes()),
                encode(extra.value.as_bytes())
            );
            match extra.is_secret {
                true => secret.push(line),
                false => open.push(line),
            }
        }
        props.extend([
            val("fields", open.join("\n")),
            val("secrets", secret.join("\n")),
            val("without", without.join("\n")),
        ]);
        props
    }
}

impl Keyring {
    fn new(out: SharedOut, client: String) -> Self {
        out.batch(|em| {
            em.observe_many(&["vaults", "vault", "opener"])?;
            byo_kit::formats::begin();
            em.observe(byo_kit::formats::OBSERVED)?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Passwords"),
            &settings::CARDS,
        );
        settings.start(&out);
        Self {
            out,
            settings,
            client,
            is_open: false,
            width: 0.0,
            tree: ObjectTree::new(),
            service: None,
            opener: None,
            vaults: Vec::new(),
            vault: String::new(),
            was_asked: false,
            filter: "all".to_owned(),
            text: String::new(),
            entries: Vec::new(),
            groups: Vec::new(),
            chosen: None,
            details: None,
            seen: HashMap::new(),
            code: None,
            copied: None,
            form: None,
            undo: Vec::new(),
            redo: Vec::new(),
            asks_about: None,
            range: (0, 0),
            asks_import: false,
            asked: HashMap::new(),
            next: 0,
            bar: Parts::default(),
            side: Parts::default(),
            items: Parts::default(),
            stage: Parts::default(),
            rows: Parts::default(),
            titles: Parts::default(),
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
        self.load();
        self.draw();
        self.unlock_once();
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
        }
    }

    fn current(&self) -> Option<&Vault> {
        self.vaults.iter().find(|v| v.id == self.vault)
    }

    fn is_locked(&self) -> bool {
        self.current().is_none_or(|v| v.is_locked)
    }

    /// Those in the list
    fn shown(&self) -> Vec<&Entry> {
        let is_shown = |e: &&Entry| match self.filter.as_str() {
            "codes" => e.has_code,
            "issues" => !e.issue.is_empty(),
            _ => true,
        };
        self.entries.iter().filter(is_shown).collect()
    }

    fn ask(&mut self, kind: &str, props: &[Prop], asked: Asked) {
        let Some((service, _)) = self.service.clone() else {
            return;
        };
        self.next += 1;
        self.asked.insert(self.next, asked);
        let mut all = vec![val("vault", &*self.vault)];
        if self.vault.is_empty() {
            all.clear();
        }
        all.extend(props.iter().cloned());
        let seq = self.next;
        self.out.batch(|em| em.request(kind, seq, &service, &all));
    }

    fn load(&mut self) {
        if self.is_locked() {
            return;
        }
        let mut props = Vec::new();
        if !self.text.is_empty() {
            props.push(val("text", &*self.text));
        }
        if let Some(group) = self.filter.strip_prefix("in ") {
            props.push(val("group", group));
        }
        if self.filter == "removed" {
            props.push(flag("removed"));
        }
        self.ask("entries", &props, Asked::Entries);
        self.load_details();
    }

    fn load_details(&mut self) {
        if let Some(id) = self.chosen.clone() {
            self.ask("entry", &[val("id", id)], Asked::Details);
        }
    }

    fn forget(&mut self) {
        self.details = None;
        self.seen.clear();
        self.code = None;
        self.form = None;
        self.copied = None;
    }

    /// Another file, or none: nothing can be undone there.
    fn forget_steps(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.end_question();
    }

    fn end_question(&mut self) {
        if self.asks_about.take().is_some() {
            self.page(|page| page.remove("alert", "sure"));
        }
    }

    /// Whether what is chosen was deleted already
    fn is_removed(&self) -> bool {
        self.filter == "removed" || self.details.as_ref().is_some_and(|d| d.is_removed)
    }

    fn remove(&mut self) -> bool {
        let Some(id) = self.chosen.clone() else {
            return false;
        };
        if self.is_removed() {
            self.end_question();
            let question = Alert::new(tr!("Permanently delete this password?"))
                .text(tr!("You can’t undo this action."))
                .danger("delete", tr!("Delete"))
                .cancel()
                .with("app-id", APP)
                .parent("w");
            self.page(|page| question.put("sure", page));
            self.asks_about = Some(id);
            return true;
        }
        self.ask("remove", &[val("id", &*id)], Asked::Removed(id, false));
        self.choose(None);
        true
    }

    /// Delete it again, or bring it back.
    fn step(&mut self, is_undo: bool) -> bool {
        let steps = if is_undo {
            &mut self.undo
        } else {
            &mut self.redo
        };
        let Some(id) = steps.pop() else {
            return false;
        };
        let props = [val("id", &*id)];
        match is_undo {
            true => self.ask("restore", &props, Asked::Restored(id)),
            false => {
                if self.chosen.as_ref() == Some(&id) {
                    self.choose(None);
                }
                self.ask("remove", &props, Asked::Removed(id, true));
            }
        }
        self.draw();
        true
    }

    /// The website that what is chosen is for, if it is one. It is never a file or a program.
    pub fn website(&self) -> Option<String> {
        let details = self.details.as_ref().map(|d| &d.entry);
        let entry = details.or_else(|| {
            let mut all = self.entries.iter();
            all.find(|e| Some(&e.id) == self.chosen.as_ref())
        })?;
        match entry.url.split_once("://") {
            _ if entry.url.is_empty() => None,
            Some(("http" | "https", _)) => Some(entry.url.clone()),
            Some(_) => None,
            None => Some(format!("https://{}", entry.url)),
        }
    }

    fn choose(&mut self, id: Option<String>) {
        if self.chosen != id {
            self.forget();
            self.chosen = id;
        }
        self.load_details();
        self.draw();
    }

    /// The daemon asks for the password, not us.
    fn unlock(&mut self) {
        if self.is_open {
            let parent = [val("parent", format!("{}:w", self.client))];
            self.ask("unlock", &parent, Asked::Unlocked);
        }
    }

    fn unlock_once(&mut self) {
        if self.current().is_some_and(|v| v.is_locked) && !self.was_asked {
            self.was_asked = true;
            self.unlock();
        }
    }

    /// Whether something would be lost that someone has typed. They are told so.
    fn is_changing(&self) -> bool {
        let is_changed = self.form.as_ref().is_some_and(|f| f.is_changed);
        if is_changed {
            self.note(
                tr!("You have unsaved changes"),
                tr!("Save or cancel your changes first."),
            );
        }
        is_changed
    }

    fn edit(&mut self) {
        let Some(details) = self.details.clone().filter(|d| !d.is_removed) else {
            return;
        };
        let mut form = Form::new(Some(&details), "");
        let mut secrets: Vec<String> = Vec::new();
        secrets.extend(details.has_password.then(|| "password".to_owned()));
        secrets.extend(details.entry.has_code.then(|| "otp".to_owned()));
        let hidden = details.fields.iter().filter(|f| f.1.is_none());
        secrets.extend(hidden.map(|f| f.0.clone()));
        form.missing = secrets.len();
        self.form = Some(form);
        for field in secrets {
            let props = [val("id", &*details.entry.id), val("field", &*field)];
            self.ask("secret", &props, Asked::Value(field));
        }
        self.draw();
    }

    fn add(&mut self) {
        if self.is_locked() {
            return self.unlock();
        }
        self.chosen = None;
        self.forget();
        let group = self.filter.strip_prefix("in ").unwrap_or_default();
        self.form = Some(Form::new(None, group));
        self.draw();
        self.page(|page| page.focus("in-title", ""));
    }

    fn save(&mut self) {
        // What isn't there yet would be lost.
        let form = self.form.as_ref().filter(|f| f.missing == 0);
        if let Some(props) = form.map(Form::props) {
            self.ask("put", &props, Asked::Saved);
        }
    }

    fn copy(&mut self, field: &str, seat: &str) {
        let Some(id) = self.chosen.clone() else {
            return;
        };
        let props = [val("id", id), val("field", field), val("seat", seat)];
        self.ask("copy", &props, Asked::Copied(field.to_owned()));
    }

    fn note(&self, title: &str, body: &str) {
        let note = [
            val("app", tr!("Passwords")),
            val("app-id", APP),
            val("summary", title),
            val("body", body),
            flag("transient"),
        ];
        self.page(|page| page.put("notification", "note", &note));
    }

    fn files(&mut self, paths: &str, is_import: bool) {
        for path in paths.lines() {
            let props = [val("path", path)];
            match is_import && !path.ends_with(".kdbx") {
                true => self.ask("import", &props, Asked::Imported),
                false => self.ask("add", &props, Asked::Added),
            }
        }
    }

    fn choose_file(&mut self, is_import: bool) {
        self.asks_import = is_import;
        let filter = match is_import {
            true => format!("{}:*.csv", tr!("CSV files")),
            false => "KeePass:*.kdbx".to_owned(),
        };
        let title = match is_import {
            true => tr!("Import Passwords"),
            false => tr!("Open KeePass File"),
        };
        let props = [
            val("mode", "open"),
            val("title", title),
            val("filters", filter),
            val("parent", "w"),
        ];
        self.page(|page| page.put("file-dialog", "ask", &props));
    }

    /// Something from the menu or the toolbar. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        let parent = val("parent", format!("{}:w", self.client));
        match name {
            "new" | "new-bar" | "new-too" | "edit" | "delete" | "close" if self.is_changing() => {}
            "new" | "new-bar" | "new-too" => self.add(),
            "edit" => self.edit(),
            "save" => self.save(),
            "cancel" => {
                self.form = None;
                self.draw();
            }
            "undo" | "redo" if self.form.is_some() => return false,
            "undo" | "redo" => return self.step(name == "undo"),
            "delete" => return self.remove(),
            // Only where it is for. Nothing else of it is for others.
            "share" => {
                let Some(url) = self.website().map(|u| without_user(&u)) else {
                    return false;
                };
                let what = vec![val("url", url)];
                self.page(|page| share::ask("share", "w", what, seat, page));
            }
            "lock" => self.ask("lock", &[], Asked::Nothing),
            "unlock" => self.unlock(),
            "vault" => {
                let count = self.vaults.len();
                let label = match count {
                    0 => tr!("Passwords").to_owned(),
                    n => tr!("Passwords {number}", number = n + 1),
                };
                self.ask("create", &[val("label", label), parent], Asked::Added);
            }
            "password" => self.ask("change-password", &[parent], Asked::Nothing),
            "import" => self.choose_file(true),
            "add" => self.choose_file(false),
            "find" => self.page(|page| page.focus("find", seat)),
            "copy-username" | "copy-password" | "copy-code" | "copy-url" => {
                self.copy(&name[5..], seat);
            }
            "open" => {
                let (Some(url), Some(opener)) = (self.website(), self.opener.clone()) else {
                    return false;
                };
                self.next += 1;
                let seq = self.next;
                let url = [val("url", url)];
                self.out.batch(|em| em.request("open", seq, &opener, &url));
            }
            "generate" => {
                let mut props = vec![
                    val("length", self.settings.get("length")),
                    val("symbols", self.settings.is("symbols").to_string()),
                ];
                props.extend(self.settings.is("readable").then(|| flag("readable")));
                self.ask("generate", &props, Asked::Generated);
            }
            "field" | "secret-field" => {
                if let Some(form) = &mut self.form {
                    form.extras.push(Extra {
                        old: None,
                        name: String::new(),
                        value: Text::default(),
                        shown: Text::default(),
                        is_secret: name == "secret-field",
                        is_gone: false,
                    });
                    let id = format!("xname-{}", form.extras.len() - 1);
                    self.draw();
                    self.page(|page| page.focus(&id, seat));
                }
            }
            "toolbar" => {
                let props = [val("seat", seat)];
                self.page(|page| page.message("customize", "bar-top", &props));
            }
            "back" => self.choose(None),
            "settings" => self.settings.show(seat, &self.out),
            "close" => self.close(),
            _ => return false,
        }
        true
    }

    fn close(&mut self) {
        self.settings.close(&self.out);
        self.is_open = false;
        self.forget_steps();
        self.forget();
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
        for parts in [
            &mut self.bar,
            &mut self.side,
            &mut self.items,
            &mut self.stage,
            &mut self.rows,
            &mut self.titles,
        ] {
            parts.clear();
        }
    }

    /// Look at what the service says about files.
    fn learn(&mut self) {
        let service = self.tree.objects_of_type("vaults").pop();
        let service = service.map(|s| (s.id.clone(), text(s, "version").to_owned()));
        let vaults = self.tree.objects_of_type("vault").into_iter();
        let vaults = vaults.map(|v| Vault {
            id: v.id.rsplit(':').next().unwrap_or_default().to_owned(),
            label: text(v, "label").to_owned(),
            order: text(v, "order").parse().unwrap_or(0.0),
            path: text(v, "path").to_owned(),
            is_locked: is(v, "locked"),
        });
        self.vaults = vaults.collect();
        self.vaults.sort_by(|a, b| a.order.total_cmp(&b.order));
        if self.current().is_none() {
            let first = self.vaults.first().map(|v| v.id.clone());
            self.vault = first.unwrap_or_default();
            self.chosen = None;
        }
        if self.is_locked() {
            self.forget();
            self.forget_steps();
            self.entries.clear();
            self.chosen = None;
        } else {
            // It isn't in the way when it is locked again.
            self.was_asked = true;
        }
        if service != self.service {
            self.service = service;
            self.load();
        }
        self.draw();
        self.unlock_once();
    }

    fn answer(&mut self, asked: Asked, props: &[Prop]) {
        if let Some(error) = get(props, "error") {
            match (error, asked) {
                ("cancelled", _) | (_, Asked::Entries | Asked::Code | Asked::Nothing) => {}
                ("no-such-entry", Asked::Details) => self.choose(None),
                ("locked", _) => self.unlock(),
                (error, _) => {
                    let why = match error {
                        "unhandled" => {
                            tr!(
                                "The passwords service isn’t running, or Passwords isn’t allowed to use it."
                            )
                        }
                        "no-such-entry" => tr!("The item no longer exists."),
                        "no-such-field" => tr!("The item doesn’t contain this information."),
                        "no-such-vault" => tr!("The vault no longer exists."),
                        error => error,
                    };
                    self.note(tr!("The action couldn’t be completed"), why);
                }
            }
            return;
        }
        let text = || get(props, "text").unwrap_or_default();
        match asked {
            Asked::Entries => {
                self.entries = Entry::read_all(props);
                self.groups = lines(props, "groups");
                self.groups.retain(|g| !g.is_empty());
            }
            Asked::Details => {
                let details = Details::read(props);
                if self.chosen.as_ref() != Some(&details.entry.id) {
                    return;
                }
                let is_other =
                    self.details.as_ref().map(|d| &d.modified) != Some(&details.modified);
                if is_other {
                    self.seen.clear();
                    self.code = None;
                }
                let has_code = details.entry.has_code && self.code.is_none();
                self.details = Some(details);
                if has_code {
                    self.ask_code();
                }
            }
            Asked::Code => {
                let seconds = |name| number(props, name).unwrap_or(30.0).max(1.0);
                self.code = Some(Code {
                    text: text().to_owned(),
                    until: Instant::now() + Duration::from_secs_f64(seconds("left")),
                    period: seconds("period") as u64,
                });
            }
            Asked::Secret(field) => {
                self.seen.insert(field, text().to_owned().into());
            }
            Asked::Value(field) => {
                if let Some(form) = &mut self.form {
                    form.put(&field, text());
                    form.missing = form.missing.saturating_sub(1);
                }
            }
            Asked::Generated => {
                if let Some(form) = &mut self.form {
                    form.put("password", text());
                    form.is_changed = true;
                }
            }
            Asked::Saved => {
                self.form = None;
                self.chosen = get(props, "id").map(str::to_owned);
                self.seen.clear();
                self.code = None;
                self.details = None;
                self.load();
            }
            Asked::Unlocked => {}
            Asked::Copied(field) => self.copied = Some((field, Instant::now() + COPIED)),
            Asked::Added => {
                let id = get(props, "vault").unwrap_or_default().to_owned();
                if self.vault != id {
                    self.vault = id;
                    self.was_asked = false;
                    self.chosen = None;
                    self.forget();
                    self.forget_steps();
                    self.entries.clear();
                    self.load();
                }
                self.unlock_once();
            }
            Asked::Removed(id, is_redo) => {
                if !is_redo {
                    self.redo.clear();
                }
                self.undo.retain(|i| *i != id);
                // Without a place for the deleted ones in the file, it is gone.
                if !has(props, "final") {
                    self.undo.push(id);
                }
            }
            Asked::Restored(id) => {
                self.redo.push(id.clone());
                if self.form.is_none() {
                    self.choose(Some(id));
                }
                self.load();
            }
            Asked::Imported => {
                let count = number(props, "count").unwrap_or(0.0) as u64;
                let title = trn!(
                    "Imported {count} password",
                    "Imported {count} passwords",
                    count
                );
                let body =
                    tr!("Delete the original file. The passwords in it can be read by anyone.");
                self.note(&title, body);
            }
            Asked::Nothing => {}
        }
        self.draw();
    }

    fn ask_code(&mut self) {
        if let Some(id) = self.chosen.clone() {
            self.ask("code", &[val("id", id)], Asked::Code);
        }
    }

    /// Something in the form. Returns whether it was handled.
    fn typed(&mut self, id: &str, props: &[Prop]) -> bool {
        let Some(form) = &mut self.form else {
            return false;
        };
        let Some(value) = get(props, "value") else {
            return false;
        };
        let text: Text = value.to_owned().into();
        let extra =
            |form: &Form, i: &str| i.parse::<usize>().ok().filter(|i| *i < form.extras.len());
        match id.split_once('-') {
            Some(("in", name)) => {
                let Some(name) = FIELDS.iter().find(|f| **f == name) else {
                    return false;
                };
                form.values.entry(name).or_default().1 = text;
            }
            Some(("xname", i)) if let Some(i) = extra(form, i) => {
                value.clone_into(&mut form.extras[i].name);
            }
            Some(("xval", i)) if let Some(i) = extra(form, i) => form.extras[i].value = text,
            _ => return false,
        }
        form.is_changed = true;
        let is_done = has(props, "entered") && id != "in-notes";
        if form.touched.elapsed() > TOUCH {
            form.touched = Instant::now();
            self.ask("entries", &[val("text", "-")], Asked::Nothing);
        }
        if is_done {
            self.save();
        }
        true
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        if self.settings.event(kind, id, props, &self.out) != Heard::Nothing {
            return true;
        }
        match (id, kind) {
            ("main", "action") if get(props, "name") == Some("settings") => {
                self.open();
                return self.act("settings", seat);
            }
            ("main", "open") => {
                self.open();
                self.files(get(props, "paths").unwrap_or_default(), true);
            }
            ("main", "activate") => self.open(),
            ("main", _) => return false,
            ("note", "close") => self.page(|page| page.remove("notification", "note")),
            ("w", "close") if self.is_changing() => {}
            ("w", "close") => self.close(),
            ("w", "configure") => {
                self.page(|page| page.resize("w", props));
            }
            ("w", "activate") => {
                let is_empty = self.is_locked() || self.entries.is_empty();
                let place = if is_empty { "body" } else { "list" };
                self.page(|page| page.focus(place, seat));
            }
            ("body", "keydown") => return self.key(props, seat),
            ("split", "back") => return self.act("back", seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("ask", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", "ask"));
                self.files(get(props, "paths").unwrap_or_default(), self.asks_import);
            }
            ("find", "input") => {
                value.trim().clone_into(&mut self.text);
                self.load();
            }
            ("filter" | "vaults", "change") if self.is_changing() => {}
            ("filter", "change") => {
                value.clone_into(&mut self.filter);
                self.choose(None);
                self.load();
            }
            ("vaults", "change") => {
                value.clone_into(&mut self.vault);
                self.forget_steps();
                self.filter = "all".to_owned();
                self.was_asked = false;
                self.entries.clear();
                self.choose(None);
                self.load();
                self.unlock_once();
            }
            ("list", "range") => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                self.range = (at("first"), at("last") + 1);
                self.draw();
            }
            ("list", "select") if self.is_changing() => {
                let mut all = self.shown().into_iter();
                let at = all.position(|e| Some(&e.id) == self.chosen.as_ref());
                let at = at.map_or(String::new(), |i| i.to_string());
                self.page(|page| page.message("select", "list", &[val("selected", at)]));
            }
            ("list", "select") => {
                let at = get(props, "selected").and_then(|s| s.parse().ok());
                let id = at.and_then(|i: usize| Some(self.shown().get(i)?.id.clone()));
                self.choose(id);
            }
            ("list", "open") => self.edit(),
            ("list-box", "pointerdown") => {
                let has_one = self.chosen.is_some() && self.form.is_none();
                if !has_one || !context::is_wanted(props, "item-") {
                    return false;
                }
                let has_website = self.website().is_some();
                let items = [
                    ("copy-username", tr!("Copy User Name"), true),
                    ("copy-password", tr!("Copy Password"), true),
                    ("-", "", true),
                    (
                        "open",
                        tr!("Open Website"),
                        has_website && self.opener.is_some(),
                    ),
                    ("share", tr_now!(draw::SHARE), has_website),
                    ("-", "", true),
                    ("delete", tr!("Delete"), true),
                ];
                self.page(|page| context::open("popup", props, &items, page));
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("sure", "press") => {
                let id = self.asks_about.clone();
                self.end_question();
                if let Some(id) = id.filter(|_| Answer::of(props).button == "delete") {
                    self.ask("remove", &[val("id", &*id)], Asked::Removed(id, false));
                    self.choose(None);
                }
            }
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "page" | "menu" | "pop", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                (Some(("show", field)), "press") => self.reveal(field),
                (Some(("copy", field)), "press") => {
                    if let Some(field) = self.field(field) {
                        self.copy(&field, seat);
                    }
                }
                (Some(("xdel", i)), "press") => {
                    let form = self.form.as_mut();
                    let i = i.parse::<usize>().ok();
                    if let Some(extra) = form.zip(i).and_then(|(f, i)| f.extras.get_mut(i)) {
                        extra.is_gone = true;
                        self.form.as_mut().expect("it has it").is_changed = true;
                        self.draw();
                    }
                }
                (_, "input" | "change") => return self.typed(id, props),
                _ => return false,
            },
        }
        true
    }

    /// The name of a field, which is a number in IDs if people have chosen it
    fn field(&self, id: &str) -> Option<String> {
        match id.parse::<usize>() {
            Ok(i) => Some(self.details.as_ref()?.fields.get(i)?.0.clone()),
            Err(_) => Some(id.to_owned()),
        }
    }

    fn reveal(&mut self, field: &str) {
        let (Some(field), Some(id)) = (self.field(field), self.chosen.clone()) else {
            return;
        };
        if self.seen.remove(&field).is_none() {
            let props = [val("id", id), val("field", &*field)];
            self.ask("secret", &props, Asked::Secret(field));
        }
        self.draw();
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let found = byo_kit::menus::pressed(&draw::MENUS, props);
        let is_in_field = get(props, "target").is_some_and(|t| t != "body" && t != "list");
        if let Some(name) = found {
            // They are about the text there.
            let is_text = is_in_field && ["undo", "redo"].contains(&name);
            return !is_text && self.act(name, seat);
        }
        match get(props, "key").unwrap_or_default() {
            "Escape" if self.form.is_some() => return self.act("cancel", seat),
            "Escape" if self.is_narrow() && self.chosen.is_some() => self.choose(None),
            "Enter" if self.is_locked() => self.unlock(),
            "Delete" if !is_in_field && self.form.is_none() => return self.act("delete", seat),
            _ => return false,
        }
        true
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(asked, &props);
                }
            }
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
                let handled = self.event(kind.as_str(), &id, &props);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                return !(kind.as_str() == "quit" && id == "main") && self.is_open;
            }
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            _ => {}
        }
        true
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: Vec<Command>) -> bool {
        let is_new = byo_kit::formats::is_new(&commands);
        let is_ours = |c: &Command| match c {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => kind == "vaults" || kind == "vault",
            _ => false,
        };
        if commands.iter().any(is_ours) {
            let is_object =
                |c: &&Command| is_ours(c) || matches!(c, Command::Push { .. } | Command::Pop);
            let objects: Vec<_> = commands.iter().filter(is_object).cloned().collect();
            self.tree.apply(&objects, str::to_owned, |_, _| ());
            self.learn();
        }
        let goes_on = commands.into_iter().all(|c| self.command(c));
        if is_new {
            self.draw();
        }
        goes_on
    }

    /// What changes with time. Returns whether to come back in a second.
    fn tick(&mut self, now: Instant) -> bool {
        let is_old = self.copied.as_ref().is_some_and(|c| c.1 <= now);
        if is_old {
            self.copied = None;
        }
        let has_code = self.code.is_some() && self.form.is_none();
        if has_code && self.code.as_ref().is_some_and(|c| c.until <= now) {
            self.ask_code();
        }
        if has_code || is_old {
            self.draw();
        }
        has_code || self.copied.is_some()
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "keyring".into());
    let mut keyring = Keyring::new(SharedOut::new(io::stdout()), client);
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    let wants_settings = std::env::args().any(|a| a == "--settings");
    let files = std::env::args()
        .skip(1)
        .filter(|a| a != "--settings")
        .filter_map(|a| std::path::absolute(a).ok());
    let mut files: Vec<String> = files.map(|f| f.to_string_lossy().into_owned()).collect();
    keyring.open();
    if wants_settings {
        keyring.act("settings", "");
    }
    loop {
        let wait = match keyring.tick(Instant::now()) {
            true => Duration::from_secs(1),
            false => Duration::from_secs(3600),
        };
        match inputs.recv_timeout(wait) {
            Ok(commands) => {
                if !keyring.commands(commands) {
                    break;
                }
                if keyring.service.is_some() && !files.is_empty() {
                    keyring.files(&std::mem::take(&mut files).join("\n"), true);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests;
