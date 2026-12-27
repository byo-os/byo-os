//! Keeps passwords in encrypted files, for everyone who may use them. See `PASSWORDS.md`.

mod dialog;
mod kdbx;
mod vault;
mod words;
mod xml;

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use byo::{Command, Prop};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};
use byo_kit::uri::{decode, encode};
use dialog::{Dialog, Kind};
use kdbx::Key;
use vault::{Change, Entry, Failure, Vault};
use zeroize::Zeroizing;

/// Who gets the requests
const ALL: &str = "all";

/// How long something that was copied can be pasted
const COPIED: Duration = Duration::from_secs(30);

/// Minutes without use until everything is locked, if nobody has set it
const LOCK_AFTER: u64 = 10;

/// Larger tables aren't passwords.
const LARGEST: u64 = 16 << 20;

enum Input {
    Commands(Vec<Command>),
    /// Something in the folder
    Changed,
    /// A file could be opened, or not. With the number of the dialog.
    Opened(u64, Box<Result<Vault, Failure>>),
    End,
}

/// One of the files
struct File {
    path: PathBuf,
    label: String,
    open: Option<Vault>,
}

struct Copied {
    seat: String,
    text: Zeroizing<String>,
    until: Instant,
}

struct Passwords {
    out: SharedOut,
    sender: Sender<Input>,
    root: PathBuf,
    files: BTreeMap<String, File>,
    told: BTreeMap<String, Vec<Prop>>,
    version: u64,
    dialog: Option<Dialog>,
    /// Each dialog has its own number, as opening a file may still go on when it is closed.
    dialogs: u64,
    copied: Option<Copied>,
    lock_after: Option<Duration>,
    used: Instant,
}

/// What a request is answered with, or nothing yet
type Answer = Result<Option<Vec<Prop>>, String>;

fn show(failure: Failure) -> String {
    failure.to_string()
}

fn seconds() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default().as_secs()
}

fn day(seconds: i64) -> String {
    let time = jiff::Timestamp::from_second(seconds).unwrap_or_default();
    let time = time.to_zoned(jiff::tz::TimeZone::system());
    time.strftime("%Y-%m-%dT%H:%M").to_string()
}

/// One value per line, for each of them
fn lines(name: &str, all: &[Entry], f: impl Fn(&Entry) -> String) -> Prop {
    let line = |e| f(e).replace(['\n', '\r'], " ");
    val(name, all.iter().map(line).collect::<Vec<_>>().join("\n"))
}

/// The part of an ID that doesn't say whose it is
fn own(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

/// `name=value` in each line, encoded like in a URL
fn pairs(text: &str) -> impl Iterator<Item = (String, Zeroizing<String>)> + '_ {
    let all = text.lines().filter_map(|l| l.split_once('='));
    all.map(|(name, value)| (decode(name), Zeroizing::new(decode(value))))
}

/// Read what someone wants an entry to be like.
fn change(props: &[Prop]) -> Result<Change, String> {
    let mut change = Change {
        group: get(props, "group").map(str::to_owned),
        tags: get(props, "tags").map(|t| t.replace(',', ";")),
        ..Change::default()
    };
    for name in ["title", "username", "password", "url", "notes", "otp"] {
        if let Some(value) = get(props, name) {
            if name == "otp" && !value.is_empty() && !vault::is_code(value) {
                return Err("The setup key isn’t valid.".into());
            }
            let value = Zeroizing::new(value.to_owned());
            change.fields.push((name.to_owned(), Some(value), false));
        }
    }
    for (prop, is_secret) in [("fields", false), ("secrets", true)] {
        for (name, value) in pairs(get(props, prop).unwrap_or_default()) {
            change.fields.push((name, Some(value), is_secret));
        }
    }
    for name in get(props, "without").unwrap_or_default().lines() {
        change.fields.push((decode(name), None, false));
    }
    Ok(change)
}

impl Passwords {
    fn new(out: SharedOut, root: PathBuf, sender: Sender<Input>) -> Self {
        Self {
            out,
            sender,
            root,
            files: BTreeMap::new(),
            told: BTreeMap::new(),
            version: 0,
            dialog: None,
            dialogs: 0,
            copied: None,
            lock_after: Some(Duration::from_secs(60 * LOCK_AFTER)),
            used: Instant::now(),
        }
    }

    fn start(&mut self) {
        let setting = [
            val("domain", "passwords"),
            val("key", "lock-after"),
            val("default", LOCK_AFTER.to_string()),
        ];
        self.out.batch(|em| {
            em.observe_many(&["clipboard", "lock"])?;
            em.upsert("setting", "lock-after", &setting)?;
            em.upsert("vaults", ALL, &[val("version", "0")])
        });
        self.look();
        self.tell();
    }

    /// Find out which files there are.
    fn look(&mut self) {
        let mut paths: Vec<PathBuf> = std::fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "kdbx") && p.is_file())
            .collect();
        paths.sort();
        let mut old = std::mem::take(&mut self.files);
        for path in paths {
            let label = path.file_stem().unwrap_or_default().to_string_lossy();
            let is_plain = |c: char| c.is_ascii_alphanumeric();
            let name: String = label
                .chars()
                .map(|c| if is_plain(c) { c } else { '-' })
                .collect();
            let mut id = format!("v-{name}");
            while self.files.contains_key(&id) {
                id.push('-');
            }
            let file = old.remove(&id).filter(|f| f.path == path);
            let label = label.into_owned();
            let file = file.unwrap_or(File {
                path,
                label,
                open: None,
            });
            self.files.insert(id, file);
        }
    }

    /// Something is different. Whoever shows it asks again.
    fn tell(&mut self) {
        let mut new = BTreeMap::new();
        for (i, (id, file)) in self.files.iter().enumerate() {
            let label = file.open.as_ref().map(Vault::label);
            let label = label.filter(|l| !l.is_empty()).unwrap_or(&file.label);
            let mut props = vec![
                val("label", label),
                val("order", i.to_string()),
                val("path", file.path.to_string_lossy()),
            ];
            props.extend(file.open.is_none().then(|| flag("locked")));
            new.insert(id.clone(), props);
        }
        self.version += 1;
        let version = [val("version", self.version.to_string())];
        self.out.batch(|em| {
            for (id, props) in &new {
                if self.told.get(id) != Some(props) {
                    em.upsert("vault", id, props)?;
                }
            }
            for id in self.told.keys().filter(|id| !new.contains_key(*id)) {
                em.destroy("vault", id)?;
            }
            em.patch("vaults", ALL, &version)
        });
        self.told = new;
    }

    /// Someone else may have changed the files.
    fn update(&mut self) {
        self.look();
        for file in self.files.values_mut() {
            let Some(vault) = &mut file.open else {
                continue;
            };
            match vault.update() {
                Ok(_) => {}
                Err(Failure::File(kdbx::Error::WrongKey)) => file.open = None,
                // It may only be written by half.
                Err(e) => tracing::warn!("can't read {}: {e}", file.path.display()),
            }
        }
        self.tell();
    }

    fn lock(&mut self, id: Option<&str>) {
        for (name, file) in &mut self.files {
            if id.is_none_or(|id| id == name) {
                file.open = None;
            }
        }
        self.tell();
    }

    // Asking for passwords

    fn draw(&mut self) {
        if let Some(dialog) = &mut self.dialog {
            let mut page = Page::new(());
            dialog.draw(&mut page);
            page.send(&self.out);
        }
    }

    fn focus(&self, id: &str, seat: &str) {
        let mut page = Page::new(());
        page.focus(id, seat);
        page.send(&self.out);
    }

    /// Close it, and answer whoever has waited for it.
    fn close(&mut self, result: Result<String, String>) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        let answer = match result {
            Ok(id) => [val("vault", id)],
            Err(error) => [val("error", error)],
        };
        self.out.batch(|em| {
            em.destroy("app-window", "ask")?;
            let mut all = dialog.waiting.iter();
            all.try_for_each(|(kind, seq)| em.response(kind, *seq, &answer))
        });
    }

    /// `request` is what it is an answer to.
    fn ask(
        &mut self,
        kind: Kind,
        vault: String,
        label: &str,
        request: (&str, u64),
        props: &[Prop],
    ) {
        let is_same = |d: &Dialog| d.kind == kind && d.vault == vault;
        let parent = get(props, "parent");
        let mut waiting = Vec::new();
        // It goes to the window that asks now, as the other one may be behind it. All who wait get the answer.
        if let Some(dialog) = self
            .dialog
            .take_if(|d| is_same(d) && !d.is_busy && d.parent.as_deref() != parent)
        {
            waiting = dialog.waiting;
            self.out.batch(|em| em.destroy("app-window", "ask"));
        }
        if !self.dialog.as_ref().is_some_and(is_same) {
            self.close(Err("cancelled".into()));
            self.dialogs += 1;
            let mut dialog = Dialog::new(kind, vault, label.to_owned());
            let limit = |text| byo_kit::out::clean(text, 60);
            dialog.who = get(props, "who").map(limit).unwrap_or_default();
            dialog.parent = parent.map(str::to_owned);
            dialog.waiting = waiting;
            self.dialog = Some(dialog);
        }
        let dialog = self.dialog.as_mut().expect("it was just made");
        dialog.waiting.push((request.0.to_owned(), request.1));
        self.draw();
    }

    fn accept(&mut self) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        if dialog.is_busy {
            return;
        }
        if let Some(problem) = dialog.problem() {
            problem.clone_into(&mut dialog.error);
            return self.draw();
        }
        let old = Key::new(dialog.typed("old"), None);
        let new = Key::new(dialog.typed("new"), None);
        if dialog.kind == Kind::Change {
            let vault = dialog.vault.clone();
            let open = self.files.get_mut(&vault).and_then(|f| f.open.as_mut());
            let done = match open {
                Some(open) if !open.is_key(&old) => {
                    Err("The current password is incorrect.".into())
                }
                Some(open) => open.set_key(new).map_err(show),
                None => Err("The vault is locked.".into()),
            };
            match done {
                Ok(()) => self.close(Ok(vault)),
                Err(error) => self.fail(error),
            }
            return;
        }
        dialog.is_busy = true;
        let (kind, label) = (dialog.kind, dialog.label.clone());
        let path = match self.files.get(&dialog.vault) {
            Some(file) => file.path.clone(),
            None => self.root.join(format!("{}.kdbx", label.replace('/', "∕"))),
        };
        let (sender, number) = (self.sender.clone(), self.dialogs);
        // That takes a while on purpose.
        std::thread::spawn(move || {
            let vault = match kind {
                Kind::Create => Vault::create(&path, &label, new),
                _ => Vault::open(&path, old),
            };
            let _ = sender.send(Input::Opened(number, Box::new(vault)));
        });
        self.draw();
    }

    fn fail(&mut self, error: String) {
        if let Some(dialog) = &mut self.dialog {
            dialog.is_busy = false;
            dialog.error = error;
        }
        self.draw();
    }

    fn opened(&mut self, number: u64, result: Result<Vault, Failure>) {
        let is_wanted = self.dialog.is_some() && number == self.dialogs;
        match result {
            Ok(vault) => {
                self.look();
                let mut files = self.files.iter_mut();
                let Some((id, file)) = files.find(|(_, f)| f.path == vault.path) else {
                    return self.fail("The file no longer exists.".into());
                };
                let id = id.clone();
                // If someone has closed the dialog, it stays locked.
                file.open = is_wanted.then_some(vault);
                self.used = Instant::now();
                self.tell();
                if is_wanted {
                    self.close(Ok(id));
                }
            }
            Err(e) if is_wanted => self.fail(show(e)),
            Err(_) => {}
        }
    }

    // Requests

    fn first(&self) -> Option<String> {
        self.files.keys().next().cloned()
    }

    /// The file that it is about, or else the first one
    fn vault_id(&self, props: &[Prop]) -> Result<String, String> {
        let id = get(props, "vault").map(|v| own(v).to_owned());
        let id = id.or_else(|| self.first());
        let id = id.filter(|id| self.files.contains_key(id));
        id.ok_or_else(|| "no-such-vault".to_owned())
    }

    fn open(&mut self, props: &[Prop]) -> Result<&mut Vault, String> {
        let id = self.vault_id(props)?;
        self.used = Instant::now();
        let file = self.files.get_mut(&id).expect("there is one");
        let vault = file.open.as_mut().ok_or_else(|| "locked".to_owned())?;
        match vault.update() {
            Ok(_) => Ok(vault),
            Err(e) => Err(show(e)),
        }
    }

    fn entries(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let vault = self.open(props)?;
        let mut all = vault.entries();
        let text = get(props, "text").unwrap_or_default().trim();
        if !text.is_empty() {
            all.retain(|e| {
                let place = [&*e.title, &e.username, &e.url, &e.tags, &e.group];
                byo_kit::find::rank(&place, text).is_some()
            });
        }
        if let Some(group) = get(props, "group") {
            all.retain(|e| {
                let rest = e.group.strip_prefix(group);
                rest.is_some_and(|r| r.is_empty() || r.starts_with('/'))
            });
        }
        // Those that have all of these
        for (name, value) in pairs(get(props, "with").unwrap_or_default()) {
            all.retain(|e| vault.get(&e.id, &name).is_some_and(|v| v == value));
        }
        all.retain(|e| e.is_removed == has(props, "removed"));
        all.sort_by_cached_key(|e| (e.title.to_lowercase(), e.username.to_lowercase()));
        Ok(vec![
            val("count", all.len().to_string()),
            val("groups", vault.groups().join("\n")),
            lines("ids", &all, |e| e.id.clone()),
            lines("titles", &all, |e| e.title.clone()),
            lines("usernames", &all, |e| e.username.clone()),
            lines("urls", &all, |e| e.url.clone()),
            lines("entry-groups", &all, |e| e.group.clone()),
            lines("codes", &all, |e| {
                if e.has_code { "yes" } else { "" }.into()
            }),
            lines("issues", &all, |e| e.issue.into()),
        ])
    }

    fn entry(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let id = get(props, "id").unwrap_or_default();
        let vault = self.open(props)?;
        let all = vault.entries();
        let entry = all.into_iter().find(|e| e.id == id);
        let entry = entry.ok_or("no-such-entry")?;
        let mut answer = vec![
            val("id", id),
            val("title", entry.title),
            val("username", entry.username),
            val("url", entry.url),
            val("group", entry.group),
            val("tags", entry.tags.replace(';', ",")),
            val("modified", day(entry.modified)),
            val("created", day(vault.created(id))),
            val("issue", entry.issue),
        ];
        answer.extend(entry.is_removed.then(|| flag("removed")));
        answer.extend(entry.has_code.then(|| flag("code")));
        let mut fields = Vec::new();
        for (name, is_secret) in vault.fields(id) {
            match (name.as_str(), is_secret) {
                ("title" | "username" | "url", _) => {}
                ("otp", _) => {}
                ("password", _) => answer.push(flag("password")),
                ("notes", false) => {
                    let notes = vault.get(id, "notes").unwrap_or_default();
                    answer.push(val("notes", &**notes));
                }
                (_, true) => fields.push(encode(name.as_bytes())),
                (_, false) => {
                    let value = vault.get(id, &name).unwrap_or_default();
                    let value = encode(value.as_bytes());
                    fields.push(format!("{}={value}", encode(name.as_bytes())));
                }
            }
        }
        answer.push(val("fields", fields.join("\n")));
        Ok(answer)
    }

    fn code(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let id = get(props, "id").unwrap_or_default();
        // Showing them isn't using it, or it would never be locked.
        let used = self.used;
        let code = self.open(props)?.code(id, seconds());
        self.used = used;
        let (code, left, period) = code.ok_or("no-such-field")?;
        Ok(vec![
            val("text", code),
            val("left", left.to_string()),
            val("period", period.to_string()),
        ])
    }

    fn secret(&mut self, props: &[Prop]) -> Result<Zeroizing<String>, String> {
        let id = get(props, "id").unwrap_or_default();
        let field = get(props, "field").unwrap_or("password");
        if field == "code" {
            let code = self.open(props)?.code(id, seconds());
            return Ok(Zeroizing::new(code.ok_or("no-such-field")?.0));
        }
        let vault = self.open(props)?;
        if !vault.has(id) {
            return Err("no-such-entry".into());
        }
        vault.get(id, field).ok_or_else(|| "no-such-field".into())
    }

    /// Others can paste it for a while.
    fn copy(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let text = match get(props, "text") {
            Some(text) => Zeroizing::new(text.to_owned()),
            None => self.secret(props)?,
        };
        let seat = get(props, "seat").ok_or("seat is missing")?.to_owned();
        let clipboard = [
            val("seat", &*seat),
            val("types", "text/plain;charset=utf-8"),
            flag("secret"),
        ];
        self.out.batch(|em| {
            if self.copied.is_some() {
                em.destroy("clipboard", "copied")?;
            }
            em.upsert("clipboard", "copied", &clipboard)
        });
        let until = Instant::now() + COPIED;
        self.copied = Some(Copied { seat, text, until });
        Ok(vec![val("seconds", COPIED.as_secs().to_string())])
    }

    fn forget(&mut self) {
        if self.copied.take().is_some() {
            self.out.batch(|em| em.destroy("clipboard", "copied"));
        }
    }

    fn import(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let path = Path::new(get(props, "path").unwrap_or_default());
        let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
        let none = "No passwords were found in this file.";
        if size > LARGEST {
            return Err(none.into());
        }
        let text = std::fs::read(path).map_err(|e| e.to_string())?;
        let text = Zeroizing::new(String::from_utf8_lossy(&text).into_owned());
        let mut all = words::read_table(&text).ok_or(none)?;
        if let Some(group) = get(props, "group") {
            all.iter_mut()
                .for_each(|c| c.group = Some(group.to_owned()));
        }
        let vault = self.open(props)?;
        vault.put_all(&all).map_err(show)?;
        self.tell();
        Ok(vec![val("count", all.len().to_string())])
    }

    /// Use a file that is somewhere else, which only a link to is made for.
    fn add(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let path = Path::new(get(props, "path").unwrap_or_default());
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        let is_ours = |f: &File| f.path.canonicalize().is_ok_and(|p| p == path);
        if !self.files.values().any(is_ours) {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let mut link = self.root.join(format!("{stem}.kdbx"));
            for i in 2.. {
                if link.symlink_metadata().is_err() {
                    break;
                }
                link = self.root.join(format!("{stem} {i}.kdbx"));
            }
            std::fs::create_dir_all(&self.root).map_err(|e| e.to_string())?;
            std::os::unix::fs::symlink(&path, link).map_err(|e| e.to_string())?;
            self.look();
            self.tell();
        }
        let is_ours = |f: &File| f.path.canonicalize().is_ok_and(|p| p == path);
        let found = self.files.iter().find(|(_, f)| is_ours(f));
        let (id, _) = found.ok_or("The file name must end with .kdbx.")?;
        Ok(vec![val("vault", &**id)])
    }

    fn request(&mut self, kind: &str, seq: u64, props: &[Prop]) -> Answer {
        let id = get(props, "id").filter(|id| !id.is_empty());
        let answer = match kind {
            "unlock" => {
                if self.files.is_empty() {
                    self.ask(Kind::Create, String::new(), "Passwords", (kind, seq), props);
                    return Ok(None);
                }
                let id = self.vault_id(props)?;
                let file = &self.files[&id];
                if file.open.is_none() {
                    let label = file.label.clone();
                    self.ask(Kind::Unlock, id, &label, (kind, seq), props);
                    return Ok(None);
                }
                vec![val("vault", id)]
            }
            "create" => {
                let label = get(props, "label").unwrap_or("Passwords").trim();
                let label = label.trim_start_matches('.').to_owned();
                if label.is_empty() {
                    return Err("Enter a name.".into());
                }
                self.ask(Kind::Create, String::new(), &label, (kind, seq), props);
                return Ok(None);
            }
            "change-password" => {
                let label = self.open(props)?.label().to_owned();
                let id = self.vault_id(props)?;
                self.ask(Kind::Change, id, &label, (kind, seq), props);
                return Ok(None);
            }
            "lock" => {
                let id = get(props, "vault").map(own);
                self.lock(id);
                Vec::new()
            }
            "add" => self.add(props)?,
            "entries" => self.entries(props)?,
            "entry" => self.entry(props)?,
            "code" => self.code(props)?,
            "secret" => vec![val("text", &**self.secret(props)?)],
            "copy" => self.copy(props)?,
            "put" => {
                let change = change(props)?;
                let id = self.open(props)?.put(id, &change).map_err(show)?;
                self.tell();
                vec![val("id", id)]
            }
            "remove" => {
                let id = id.unwrap_or_default();
                let is_final = self.open(props)?.remove(id).map_err(show)?;
                self.tell();
                is_final.then(|| flag("final")).into_iter().collect()
            }
            "restore" => {
                let id = id.unwrap_or_default();
                self.open(props)?.restore(id).map_err(show)?;
                self.tell();
                Vec::new()
            }
            "import" => self.import(props)?,
            "generate" => {
                let length = get(props, "length").and_then(|l| l.parse().ok());
                let kinds = words::Kinds {
                    length: length.unwrap_or(20),
                    digits: get(props, "digits") != Some("false"),
                    symbols: get(props, "symbols") != Some("false"),
                    is_readable: has(props, "readable"),
                };
                vec![val("text", &**words::generate(&kinds))]
            }
            _ => return Err("unhandled".into()),
        };
        Ok(Some(answer))
    }

    fn paste(&self, seq: u64, props: &[Prop]) {
        let own = "text/plain;charset=utf-8".to_owned();
        let kinds = get(props, "type").unwrap_or("text/plain");
        let kind = byo::mime::choose(&[&own], kinds).is_some();
        let answer = match (&self.copied, kind) {
            (Some(copied), true) => vec![val("type", own), val("text", &**copied.text)],
            _ => vec![val("error", "no-such-type")],
        };
        self.out.batch(|em| em.response("paste", seq, &answer));
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let value = get(props, "value").unwrap_or_default();
        if (kind, id) == ("change", "lock-after") {
            let minutes = value.parse::<f64>().ok().filter(|m| *m > 0.0);
            self.lock_after = minutes.map(|m| Duration::from_secs_f64(60.0 * m.min(1e6)));
            return true;
        }
        let Some(part) = id.strip_prefix("ask") else {
            return false;
        };
        match (kind, part.trim_start_matches('-')) {
            ("close", _) | ("press", "cancel") => self.close(Err("cancelled".into())),
            ("keydown", _) if get(props, "key") == Some("Escape") => {
                self.close(Err("cancelled".into()));
            }
            ("activate", "") => {
                let Some(dialog) = &self.dialog else {
                    return false;
                };
                let id = format!("ask-{}", dialog.fields()[0].0);
                self.focus(&id, get(props, "seat").unwrap_or_default());
            }
            ("press", "accept") => self.accept(),
            ("input" | "change", field) => {
                let Some(dialog) = &mut self.dialog else {
                    return false;
                };
                let is_done = dialog.set_typed(field, value) && has(props, "entered");
                if kind != "change" || !is_done {
                    return true;
                }
                match dialog.after(field) {
                    // The others have to be typed first.
                    Some(next) if dialog.typed(next).is_empty() => {
                        let id = format!("ask-{next}");
                        self.focus(&id, get(props, "seat").unwrap_or_default());
                    }
                    _ => self.accept(),
                }
            }
            _ => return false,
        }
        true
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
                ..
            } => {
                let is_for = |id| targets.iter().any(|t| own(t) == id);
                if kind.as_str() == "paste" && is_for("copied") {
                    return self.paste(seq, &props);
                }
                let answer = match is_for(ALL) {
                    true => self.request(kind.as_str(), seq, &props),
                    false => Err("unhandled".into()),
                };
                let answer = answer.unwrap_or_else(|e| Some(vec![val("error", e)]));
                if let Some(answer) = answer {
                    self.out
                        .batch(|em| em.response(kind.as_str(), seq, &answer));
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let kind = kind.as_str();
                let handled = self.event(kind, own(&id), &props);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind, seq, &handled));
            }
            // Whoever opens the screen may be someone who only knows that password.
            Command::Upsert { kind, .. } if kind == "lock" => self.lock(None),
            // Someone else has copied something.
            Command::Upsert { kind, props, .. } if kind == "clipboard" => {
                let is_same = |c: &Copied| get(&props, "seat") == Some(&*c.seat);
                if !has(&props, "primary") && self.copied.as_ref().is_some_and(is_same) {
                    self.forget();
                }
            }
            _ => {}
        }
    }

    /// Lock and forget what was not used for long enough. Returns when to come back.
    fn tick(&mut self, now: Instant) -> Option<Instant> {
        if self.copied.as_ref().is_some_and(|c| c.until <= now) {
            self.forget();
        }
        let is_open = self.files.values().any(|f| f.open.is_some());
        let mut until = self.lock_after.map(|l| self.used + l).filter(|_| is_open);
        if until.is_some_and(|u| u <= now) {
            self.lock(None);
            until = None;
        }
        let copied = self.copied.as_ref().map(|c| c.until);
        until.into_iter().chain(copied).min()
    }
}

fn watch(root: &Path, sender: Sender<Input>) -> Option<notify::RecommendedWatcher> {
    use notify::Watcher;
    let _ = std::fs::create_dir_all(root);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.is_ok_and(|e| !e.kind.is_access()) {
            let _ = sender.send(Input::Changed);
        }
    })
    .ok()?;
    if let Err(e) = watcher.watch(root, notify::RecursiveMode::NonRecursive) {
        tracing::warn!("can't watch {}: {e}", root.display());
    }
    Some(watcher)
}

fn folder() -> PathBuf {
    let own = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share");
    let data = own.filter(|p| p.is_absolute()).unwrap_or_else(home);
    data.join("passwords")
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    // Neither a crash nor another program may write down what is in our memory.
    #[cfg(target_os = "linux")]
    let hidden = {
        use rustix::process::{DumpableBehavior, set_dumpable_behavior};
        set_dumpable_behavior(DumpableBehavior::NotDumpable)
    };
    #[cfg(not(target_os = "linux"))]
    let hidden = {
        use rustix::process::{Resource, Rlimit, setrlimit};
        let none = Some(0);
        setrlimit(
            Resource::Core,
            Rlimit {
                current: none,
                maximum: none,
            },
        )
    };
    if let Err(e) = hidden {
        tracing::warn!("others can read what is in memory: {e}");
    }
    let (sender, inputs) = mpsc::channel();
    let root = folder();
    let _watcher = watch(&root, sender.clone());
    let mut passwords = Passwords::new(SharedOut::new(io::stdout()), root, sender.clone());
    passwords.start();
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    loop {
        let now = Instant::now();
        // The clock that is used doesn't go on while the computer sleeps.
        let most = Duration::from_secs(3600);
        let next = passwords.tick(now).map(|n| n - now);
        let mut input = inputs.recv_timeout(next.map_or(most, |n| n.min(most)));
        let mut has_changed = false;
        loop {
            match input {
                Ok(Input::Commands(commands)) => {
                    commands.into_iter().for_each(|c| passwords.command(c));
                }
                Ok(Input::Opened(number, result)) => passwords.opened(number, *result),
                Ok(Input::Changed) => {
                    if !std::mem::replace(&mut has_changed, true) {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
                Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => break,
            }
            input = inputs.try_recv().map_err(|_| RecvTimeoutError::Timeout);
        }
        if has_changed {
            passwords.update();
        }
    }
}

#[cfg(test)]
mod tests {
    use byo_kit::out::test_out;

    use super::*;

    #[test]
    fn unlocking_and_requests() {
        let root = std::env::temp_dir().join(format!("byo-passwords-main-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (out, take) = test_out();
        let (sender, inputs) = mpsc::channel();
        let mut passwords = Passwords::new(out, root.clone(), sender);
        passwords.start();
        take();
        let send = |passwords: &mut Passwords, text: &str| {
            let commands = byo::parser::parse(text).unwrap();
            commands.into_iter().for_each(|c| passwords.command(c));
            take()
        };
        let wait = |passwords: &mut Passwords| {
            let Ok(Input::Opened(number, vault)) = inputs.recv() else {
                panic!("it wasn't opened");
            };
            passwords.opened(number, *vault);
            take()
        };
        let p = &mut passwords;
        // The first one
        let out = send(p, "?unlock 0 all parent=mail:w1 who=Mail");
        assert!(
            out.contains("+app-window ask") && out.contains("parent=mail:w1"),
            "{out}"
        );
        assert!(
            out.contains("ask-again") && !out.contains(".unlock"),
            "{out}"
        );
        let out = send(p, "!input 0 ask-new value=geheim12 !press 0 ask-accept");
        assert!(out.contains("The passwords don’t match."), "{out}");
        assert!(send(p, "!activate 0 ask seat=c:s").contains(".focus ask-new seat=c:s"));
        send(p, "!change 0 ask-again value=geheim12 entered");
        let out = wait(p);
        assert!(
            out.contains("-app-window ask\n.unlock 0 vault=v-Passwords"),
            "{out}"
        );
        assert!(out.contains("+vault v-Passwords label=Passwords"), "{out}");

        let out = send(
            p,
            "?put 1 all title=Shop username=ana password=\"s p\" fields=\"a%20b=c%3Dd\" \
             secrets=\"PIN=12\" otp=GEZDGNBV",
        );
        assert!(
            out.contains("version=") && out.contains(".put 1 id="),
            "{out}"
        );
        let id = out.split(".put 1 id=").nth(1).unwrap();
        let id = id
            .split([' ', '\x1b'])
            .next()
            .unwrap()
            .trim_matches('"')
            .to_owned();
        let out = send(p, "?entries 2 all with=\"a%20b=c%3Dd\"");
        assert!(
            out.contains("count=1") && out.contains("titles=Shop"),
            "{out}"
        );
        assert!(send(p, "?entries 3 all with=\"a%20b=x\"").contains("count=0"));
        let out = send(p, &format!("?entry 4 all id={id}"));
        assert!(out.contains("a%20b=c%3Dd") && out.contains("PIN"), "{out}");
        assert!(
            !out.contains("s p") && !out.contains("PIN=") && !out.contains("GEZ"),
            "{out}"
        );
        let out = send(p, &format!("?secret 5 all id={id}"));
        assert!(out.contains("text=\"s p\""), "{out}");
        assert!(send(p, &format!("?code 6 all id={id}")).contains("period=30"));
        assert!(send(p, "?put 7 all title=x otp=\"not one!\"").contains("error"));

        let out = send(
            p,
            &format!("?remove 20 all id={id} ?restore 21 all id={id}"),
        );
        assert!(
            !out.contains("final") && !out.contains("error") && out.contains(".restore 21"),
            "{out}"
        );
        assert!(send(p, &format!("?restore 22 all id={id}")).contains("error"));

        // What is copied is gone again after a while.
        let out = send(p, &format!("?copy 7 all id={id} seat=c:s"));
        assert!(
            out.contains("+clipboard copied seat=c:s") && out.contains("secret"),
            "{out}"
        );
        assert!(send(p, "?paste 8 copied type=text/plain").contains("text=\"s p\""));
        p.tick(Instant::now() + COPIED);
        assert!(take().contains("-clipboard copied"));
        assert!(send(p, "?paste 9 copied type=text/plain").contains("error"));
        send(p, &format!("?copy 10 all id={id} seat=c:s"));
        assert!(!send(p, "+clipboard x:y seat=c:other").contains("-clipboard"));
        assert!(send(p, "+clipboard x:y seat=c:s").contains("-clipboard copied"));

        // It is locked with the screen.
        assert!(send(p, "+lock lock:screen-1").contains(" locked"));
        send(p, "?unlock 17 all");
        send(p, "!change 4 ask-old value=geheim12 entered");
        assert!(wait(p).contains(".unlock 17 vault="));

        // It is locked by itself.
        send(p, "!change 1 lock-after value=5");
        let later = |minutes: u64| Instant::now() + Duration::from_secs(60 * minutes);
        assert!(p.tick(later(4)).is_some());
        assert!(p.tick(later(6)).is_none());
        assert!(take().contains(" locked"));
        assert!(send(p, "?secret 11 all id=x").contains("error=locked"));
        let out = send(p, "?unlock 12 all");
        assert!(!out.contains("ask-again"), "{out}");
        send(p, "!change 2 ask-old value=falsch entered");
        assert!(wait(p).contains("Incorrect password"));
        assert!(send(p, "!press 1 ask-cancel").contains(".unlock 12 error=cancelled"));
        // Another window wants it, too.
        send(p, "?unlock 15 all parent=mail:w1 who=Mail");
        let out = send(p, "?unlock 16 all parent=browser:w1 who=Browser");
        assert!(
            out.contains("-app-window ask") && out.contains("parent=browser:w1"),
            "{out}"
        );
        let out = send(p, "!press 2 ask-cancel");
        assert!(
            out.contains(".unlock 15 error") && out.contains(".unlock 16 error"),
            "{out}"
        );
        send(p, "?unlock 13 all");
        send(p, "!change 3 ask-old value=geheim12 entered");
        // Whoever closes it doesn't want it any more.
        send(p, "!close 0 ask");
        wait(p);
        assert!(send(p, "?entries 14 all").contains("error=locked"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
