//! A file with entries: what is in it, and how to change that.

use std::collections::HashMap;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use zeroize::Zeroizing;

use crate::kdbx::{Container, Error, Key, random};
use crate::xml::Node;

/// Seconds from the first day of the year 1, which KeePass counts from, to 1970
const EPOCH: i64 = 62_135_596_800;

/// What fields are called in the file, and here
const NAMES: [(&str, &str); 6] = [
    ("Title", "title"),
    ("UserName", "username"),
    ("Password", "password"),
    ("URL", "url"),
    ("Notes", "notes"),
    ("otp", "otp"),
];

/// A string that is a name of a field, in the file
pub fn key_of(name: &str) -> &str {
    let found = NAMES.iter().find(|(_, own)| *own == name);
    found.map_or(name, |(key, _)| key)
}

fn name_of(key: &str) -> &str {
    let found = NAMES.iter().find(|(k, _)| *k == key);
    found.map_or(key, |(_, own)| own)
}

/// What anyone who may see the entries gets to know, which is nothing secret
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub username: String,
    pub url: String,
    /// The names of the groups that it is in, with a slash between them
    pub group: String,
    pub tags: String,
    /// In seconds since 1970
    pub modified: i64,
    pub has_code: bool,
    /// `reused` or `weak`
    pub issue: &'static str,
    pub is_removed: bool,
}

/// What an entry should be like
#[derive(Default)]
pub struct Change {
    /// Names, values or `None` if they should be gone, and whether they are secret
    pub fields: Vec<(String, Option<Zeroizing<String>>, bool)>,
    pub group: Option<String>,
    pub tags: Option<String>,
}

pub struct Vault {
    pub path: PathBuf,
    container: Container,
    key: Key,
    file: Node,
    /// The bytes that are in the file, as a hash
    seen: [u8; 32],
    /// The groups that entries were in before someone has removed them, by their IDs. Nobody knows that any more
    /// once it is locked.
    removed_from: HashMap<String, String>,
}

#[derive(Debug)]
pub enum Failure {
    Io(std::io::Error),
    File(Error),
    Other(&'static str),
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::File(error)
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => e.fmt(f),
            Self::File(e) => e.fmt(f),
            Self::Other(text) => f.write_str(text),
        }
    }
}

type Result<T> = std::result::Result<T, Failure>;

fn hash(bytes: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).into()
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

fn write_time(seconds: i64) -> String {
    BASE64_STANDARD.encode((seconds + EPOCH).to_le_bytes())
}

fn read_time(text: &str) -> i64 {
    let bytes = BASE64_STANDARD.decode(text.trim()).ok();
    let bytes = bytes.and_then(|b| <[u8; 8]>::try_from(b).ok());
    let old = || Some(text.parse::<jiff::Timestamp>().ok()?.as_second());
    bytes
        .map(|b| i64::from_le_bytes(b).saturating_sub(EPOCH))
        .or_else(old)
        .unwrap_or(0)
}

fn new_id() -> String {
    BASE64_STANDARD.encode(random::<16>())
}

/// The ID as others get it. In the file, it is base64, which has characters that don't fit
/// everywhere.
fn show_id(id: &str) -> String {
    let bytes = BASE64_STANDARD.decode(id.trim()).unwrap_or_default();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn times() -> Node {
    let time = write_time(now());
    let mut times = Node::new("Times");
    for name in [
        "LastModificationTime",
        "CreationTime",
        "LastAccessTime",
        "ExpiryTime",
        "LocationChanged",
    ] {
        times.set(name, &time);
    }
    times.set("Expires", "False");
    times.set("UsageCount", "0");
    times
}

fn new_group(name: &str) -> Node {
    let mut group = Node::new("Group");
    group.set("UUID", &new_id());
    group.set("Name", name);
    group.set("Notes", "");
    group.set("IconID", "48");
    group.children.push(times());
    for (name, value) in [
        ("IsExpanded", "True"),
        ("DefaultAutoTypeSequence", ""),
        ("EnableAutoType", "null"),
        ("EnableSearching", "null"),
        ("LastTopVisibleEntry", "AAAAAAAAAAAAAAAAAAAAAA=="),
    ] {
        group.set(name, value);
    }
    group
}

fn string<'a>(entry: &'a Node, key: &'a str) -> Option<&'a Node> {
    let found = entry.all("String").find(|s| s.get("Key") == key);
    found.and_then(|s| s.child("Value"))
}

fn text<'a>(entry: &'a Node, key: &'a str) -> &'a str {
    string(entry, key).map_or("", |v| v.text.as_str())
}

/// Whoever tries all that are this short has it soon.
fn is_weak(password: &str) -> bool {
    let mut kinds = [false; 4];
    for c in password.chars() {
        let kind = match c {
            'a'..='z' => 0,
            'A'..='Z' => 1,
            '0'..='9' => 2,
            _ => 3,
        };
        kinds[kind] = true;
    }
    let sizes = [26.0, 26.0, 10.0, 33.0];
    let size: f64 = kinds.iter().zip(sizes).filter(|k| *k.0).map(|k| k.1).sum();
    let mut different: Vec<char> = password.chars().collect();
    different.sort_unstable();
    different.dedup();
    password.chars().count() as f64 * size.max(1.0).log2() < 50.0 || different.len() < 6
}

/// The groups in a group, with their names, and the entries of each
fn walk<'a>(group: &'a Node, path: &str, f: &mut impl FnMut(&'a Node, &str)) {
    f(group, path);
    for inner in group.all("Group") {
        let name = inner.get("Name").replace('/', "∕");
        let path = match path {
            "" => name,
            path => format!("{path}/{name}"),
        };
        walk(inner, &path, f);
    }
}

/// What a `Group` has directly in it that is wanted, and that group
fn find_mut<'a>(
    group: &'a mut Node,
    is_it: &dyn Fn(&Node) -> bool,
) -> Option<(&'a mut Node, usize)> {
    if let Some(at) = group.children.iter().position(is_it) {
        return Some((group, at));
    }
    let mut groups = group.children.iter_mut().filter(|c| c.name == "Group");
    groups.find_map(|g| find_mut(g, is_it))
}

/// Have what was in KDBX 3 be as it is in KDBX 4.
fn modernize(file: &mut Node, container: &mut Container) {
    /// The numbers of attachments are their places now.
    fn walk(node: &mut Node, places: &std::collections::HashMap<String, usize>) {
        let is_time = node.name.ends_with("Time") || node.name.ends_with("Changed");
        if is_time && let Ok(time) = node.text.trim().parse::<jiff::Timestamp>() {
            *node.text = write_time(time.as_second());
        }
        if node.name == "Binary" {
            for value in node.children.iter_mut().filter(|c| c.name == "Value") {
                if let Some(place) = value.attribute("Ref").and_then(|r| places.get(r)) {
                    value.set_attribute("Ref", &place.to_string());
                }
            }
        }
        node.children.iter_mut().for_each(|c| walk(c, places));
    }
    let mut places = std::collections::HashMap::new();
    let meta = file.child_mut("Meta");
    for binary in meta.child("Binaries").iter().flat_map(|b| b.all("Binary")) {
        let mut data = match binary.is_secret {
            true => Zeroizing::new(binary.text.as_bytes().to_vec()),
            false => {
                let data = BASE64_STANDARD.decode(binary.text.trim());
                Zeroizing::new(data.unwrap_or_default())
            }
        };
        let is_packed = binary.attribute("Compressed");
        if is_packed.is_some_and(|c| c.eq_ignore_ascii_case("true"))
            && let Ok(all) = crate::kdbx::unpack(&data)
        {
            data = all;
        }
        let id = binary.attribute("ID").unwrap_or_default().to_owned();
        places.insert(id, container.files.len());
        // The first byte says whether it should be hidden in memory.
        let mut whole = vec![u8::from(binary.is_secret)];
        whole.extend(&*data);
        container.files.push(whole);
    }
    meta.children
        .retain(|c| c.name != "Binaries" && c.name != "HeaderHash");
    walk(file, &places);
}

impl Vault {
    /// Encrypted files can only be made with a password.
    pub fn create(path: &Path, label: &str, key: Key) -> Result<Self> {
        let mut root = Node::new("Root");
        root.children.push(new_group(label));
        root.children.push(Node::new("DeletedObjects"));
        let mut meta = Node::new("Meta");
        let time = write_time(now());
        for (name, value) in [
            ("Generator", "BYO/OS"),
            ("DatabaseName", label),
            ("DatabaseNameChanged", &time),
            ("DatabaseDescription", ""),
            ("DefaultUserName", ""),
            ("MaintenanceHistoryDays", "365"),
            ("MasterKeyChanged", &time),
            ("MasterKeyChangeRec", "-1"),
            ("MasterKeyChangeForce", "-1"),
        ] {
            meta.set(name, value);
        }
        let mut protection = Node::new("MemoryProtection");
        for name in ["Title", "UserName", "Password", "URL", "Notes"] {
            let is_protected = name == "Password";
            protection.set(
                &format!("Protect{name}"),
                if is_protected { "True" } else { "False" },
            );
        }
        meta.children.push(protection);
        for (name, value) in [
            ("RecycleBinEnabled", "True"),
            ("RecycleBinUUID", "AAAAAAAAAAAAAAAAAAAAAA=="),
            ("RecycleBinChanged", &time),
            ("HistoryMaxItems", "10"),
            ("HistoryMaxSize", "6291456"),
        ] {
            meta.set(name, value);
        }
        let mut vault = Self {
            path: path.to_owned(),
            container: Container::new(),
            key,
            file: Node::with("KeePassFile", vec![meta, root]),
            seen: [0; 32],
            removed_from: HashMap::new(),
        };
        if path.exists() {
            return Err(Failure::Other("A file with this name already exists."));
        }
        vault.write()?;
        Ok(vault)
    }

    pub fn open(path: &Path, key: Key) -> Result<Self> {
        Self::load(path, key, None)
    }

    fn load(path: &Path, key: Key, before: Option<&Container>) -> Result<Self> {
        let bytes = std::fs::read(path)?;
        let (mut container, xml, mut stream) = Container::read(&bytes, &key, before)?;
        let mut file = Node::read(&xml, &mut stream)?;
        if container.is_old {
            modernize(&mut file, &mut container);
        }
        if file.child("Root").and_then(|r| r.child("Group")).is_none() {
            return Err(Error::Broken("invalid contents").into());
        }
        Ok(Self {
            path: path.to_owned(),
            container,
            key,
            file,
            seen: hash(&bytes),
            removed_from: HashMap::new(),
        })
    }

    /// Someone else may have changed the file, such as a program that synchronizes it. Returns
    /// whether that is so.
    pub fn update(&mut self) -> Result<bool> {
        let bytes = std::fs::read(&self.path)?;
        if hash(&bytes) == self.seen {
            return Ok(false);
        }
        let mut new = Self::load(&self.path, self.key.clone(), Some(&self.container))?;
        new.removed_from = std::mem::take(&mut self.removed_from);
        *self = new;
        Ok(true)
    }

    fn write(&mut self) -> Result<()> {
        let file = &self.file;
        let bytes = (self.container).write(&self.key, |stream| file.write(stream))?;
        // A link to somewhere else stays one.
        let path = self.path.canonicalize().unwrap_or(self.path.clone());
        let folder = path.parent().unwrap_or(Path::new("."));
        if !folder.exists() {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true).mode(0o700).create(folder)?;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let new = folder.join(format!(".{name}.new"));
        // Either the old or the new one is there, whatever happens.
        let mut options = std::fs::OpenOptions::new();
        let options = options.write(true).create(true).truncate(true).mode(0o600);
        let mut out = options.open(&new)?;
        out.write_all(&bytes)?;
        out.sync_all()?;
        if let Ok(old) = std::fs::metadata(&path) {
            let _ = out.set_permissions(old.permissions());
        }
        std::fs::rename(&new, &path)?;
        let _ = std::fs::File::open(folder).and_then(|f| f.sync_all());
        self.seen = hash(&bytes);
        Ok(())
    }

    /// Change what is in it. If it can't be written, nothing has changed.
    fn change<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.update()?;
        let before = self.file.clone();
        let done = f(self).and_then(|done| self.write().map(|()| done));
        if done.is_err() {
            self.file = before;
        }
        done
    }

    fn meta(&self, name: &str) -> &str {
        self.file.child("Meta").map_or("", |m| m.get(name))
    }

    fn top(&self) -> &Node {
        let root = self.file.child("Root").and_then(|r| r.child("Group"));
        root.expect("it was there when it was read")
    }

    fn top_mut(&mut self) -> &mut Node {
        self.file.child_mut("Root").child_mut("Group")
    }

    pub fn label(&self) -> &str {
        match self.meta("DatabaseName") {
            "" => self.top().get("Name"),
            name => name,
        }
    }

    /// The group for what was removed
    fn bin(&self) -> &str {
        match self.meta("RecycleBinEnabled") {
            "False" | "false" => "",
            _ => self.meta("RecycleBinUUID"),
        }
    }

    pub fn entries(&self) -> Vec<Entry> {
        let bin = self.bin();
        let mut all = Vec::new();
        let mut passwords: Vec<Option<&str>> = Vec::new();
        let mut bins: Vec<String> = Vec::new();
        walk(self.top(), "", &mut |group, path| {
            if !bin.is_empty() && group.get("UUID") == bin {
                bins.push(path.to_owned());
            }
            let is_removed = bins
                .iter()
                .any(|b| path == b || path.strip_prefix(&**b).is_some_and(|p| p.starts_with('/')));
            for entry in group.all("Entry") {
                let modified = entry.child("Times").map(|t| t.get("LastModificationTime"));
                let password = text(entry, "Password");
                passwords.push(Some(password).filter(|p| !p.is_empty() && !is_removed));
                all.push(Entry {
                    id: show_id(entry.get("UUID")),
                    title: text(entry, "Title").to_owned(),
                    username: text(entry, "UserName").to_owned(),
                    url: text(entry, "URL").to_owned(),
                    group: path.to_owned(),
                    tags: entry.get("Tags").to_owned(),
                    modified: read_time(modified.unwrap_or_default()),
                    has_code: code_of(entry).is_some(),
                    issue: "",
                    is_removed,
                });
            }
        });
        let mut counts = std::collections::HashMap::new();
        for password in passwords.iter().flatten() {
            *counts.entry(*password).or_insert(0) += 1;
        }
        for (entry, password) in all.iter_mut().zip(&passwords) {
            entry.issue = match password {
                Some(p) if counts[p] > 1 => "reused",
                Some(p) if is_weak(p) => "weak",
                _ => "",
            };
        }
        all
    }

    pub fn groups(&self) -> Vec<String> {
        let mut all = Vec::new();
        let bin = self.bin();
        walk(self.top(), "", &mut |group, path| {
            if !path.is_empty() && group.get("UUID") != bin {
                all.push(path.to_owned());
            }
        });
        all
    }

    fn entry(&self, id: &str) -> Option<&Node> {
        let mut found = None;
        walk(self.top(), "", &mut |group, _| {
            let mut entries = group.all("Entry");
            found = found.or_else(|| entries.find(|e| show_id(e.get("UUID")) == id));
        });
        found
    }

    pub fn has(&self, id: &str) -> bool {
        self.entry(id).is_some()
    }

    /// The names of all fields that aren't empty, and whether they are secret
    pub fn fields(&self, id: &str) -> Vec<(String, bool)> {
        let all = self.entry(id).into_iter().flat_map(|e| e.all("String"));
        all.filter_map(|s| {
            let value = s.child("Value").filter(|v| !v.text.is_empty())?;
            let name = name_of(s.get("Key"));
            let is_secret = value.is_secret || matches!(name, "password" | "otp");
            Some((name.to_owned(), is_secret))
        })
        .collect()
    }

    pub fn get(&self, id: &str, name: &str) -> Option<Zeroizing<String>> {
        let value = string(self.entry(id)?, key_of(name))?;
        Some(value.text.clone())
    }

    pub fn created(&self, id: &str) -> i64 {
        let times = self.entry(id).and_then(|e| e.child("Times"));
        times.map_or(0, |t| read_time(t.get("CreationTime")))
    }

    /// The code that is valid now, for how many seconds more, and how long each is
    pub fn code(&self, id: &str, now: u64) -> Option<(String, u64, u64)> {
        let code = code_of(self.entry(id)?)?;
        Some((code.at(now), code.period - now % code.period, code.period))
    }

    /// Change fields of an entry, or make a new one without an ID. Returns the ID.
    pub fn put(&mut self, id: Option<&str>, change: &Change) -> Result<String> {
        self.change(|vault| vault.apply(id, change))
    }

    /// Several new ones
    pub fn put_all(&mut self, all: &[Change]) -> Result<()> {
        self.change(|vault| {
            all.iter()
                .try_for_each(|c| vault.apply(None, c).map(|_| ()))
        })
    }

    fn apply(&mut self, id: Option<&str>, change: &Change) -> Result<String> {
        let id = match id {
            Some(id) => {
                self.remember(id)?;
                id.to_owned()
            }
            None => self.add(),
        };
        let meta = self.file.child("Meta");
        let protection = meta.and_then(|m| m.child("MemoryProtection"));
        let is_secret = |key: &str| {
            let is_usual = matches!(key, "Password" | "otp");
            let name = format!("Protect{key}");
            is_usual || protection.is_some_and(|p| p.get(&name) == "True")
        };
        let fields: Vec<_> = (change.fields.iter())
            .map(|(name, value, is_hidden)| {
                let key = key_of(name);
                (key, value, *is_hidden || is_secret(key))
            })
            .collect();
        let is_it = |n: &Node| n.name == "Entry" && show_id(n.get("UUID")) == id;
        let found = find_mut(self.top_mut(), &is_it);
        let (parent, at) = found.ok_or(Failure::Other("The item doesn’t exist."))?;
        let entry = &mut parent.children[at];
        for (key, value, is_secret) in fields {
            let is_string = |c: &Node| c.name == "String" && c.get("Key") == key;
            let at = entry.children.iter().position(is_string);
            match (value, at) {
                (None, Some(at)) => drop(entry.children.remove(at)),
                (None, None) => {}
                (Some(value), at) => {
                    let at = at.unwrap_or_else(|| {
                        let last = entry.children.iter().rposition(|c| c.name == "String");
                        let at = last.map_or(entry.children.len(), |l| l + 1);
                        let string = Node::with("String", vec![Node::with_text("Key", key)]);
                        entry.children.insert(at, string);
                        at
                    });
                    let node = entry.children[at].child_mut("Value");
                    node.text = value.clone();
                    node.is_secret |= is_secret;
                }
            }
        }
        if let Some(tags) = &change.tags {
            entry.set("Tags", tags);
        }
        let time = write_time(now());
        entry.child_mut("Times").set("LastModificationTime", &time);
        if let Some(group) = &change.group {
            self.move_to(&id, group)?;
        }
        Ok(id)
    }

    fn add(&mut self) -> String {
        let mut entry = Node::new("Entry");
        let id = new_id();
        entry.set("UUID", &id);
        entry.set("IconID", "0");
        for name in ["ForegroundColor", "BackgroundColor", "OverrideURL", "Tags"] {
            entry.set(name, "");
        }
        entry.children.push(times());
        for (key, _) in &NAMES[..5] {
            let mut value = Node::new("Value");
            value.is_secret = *key == "Password";
            let parts = vec![Node::with_text("Key", key), value];
            entry.children.push(Node::with("String", parts));
        }
        entry.children.push(Node::new("History"));
        let top = self.top_mut();
        // Entries are before the groups in a group.
        let at = top.children.iter().position(|c| c.name == "Group");
        let at = at.unwrap_or(top.children.len());
        top.children.insert(at, entry);
        show_id(&id)
    }

    /// Keep an entry as it was in its history.
    fn remember(&mut self, id: &str) -> Result<()> {
        let most = self.meta("HistoryMaxItems").parse().unwrap_or(10i64);
        let is_it = |n: &Node| n.name == "Entry" && show_id(n.get("UUID")) == id;
        let found = find_mut(self.top_mut(), &is_it);
        let (parent, at) = found.ok_or(Failure::Other("The item doesn’t exist."))?;
        let entry = &mut parent.children[at];
        let mut old = entry.clone();
        old.children.retain(|c| c.name != "History");
        let history = entry.child_mut("History");
        history.children.push(old);
        if let Ok(most) = usize::try_from(most) {
            let too_many = history.children.len().saturating_sub(most);
            history.children.drain(..too_many);
        }
        Ok(())
    }

    /// Put an entry into a group, which is made if it isn't there.
    fn move_to(&mut self, id: &str, path: &str) -> Result<()> {
        let is_it = |n: &Node| n.name == "Entry" && show_id(n.get("UUID")) == id;
        let found = find_mut(self.top_mut(), &is_it);
        let (parent, at) = found.ok_or(Failure::Other("The item doesn’t exist."))?;
        let mut entry = parent.children.remove(at);
        let from = parent.get("UUID").to_owned();
        let mut group = self.top_mut();
        for name in path.split('/').map(str::trim).filter(|n| !n.is_empty()) {
            let name = name.replace('∕', "/");
            let at =
                (group.children.iter()).position(|c| c.name == "Group" && c.get("Name") == name);
            let at = at.unwrap_or_else(|| {
                group.children.push(new_group(&name));
                group.children.len() - 1
            });
            group = &mut group.children[at];
        }
        if group.get("UUID") != from {
            let time = write_time(now());
            entry.child_mut("Times").set("LocationChanged", &time);
        }
        let at = group.children.iter().position(|c| c.name == "Group");
        let at = at.unwrap_or(group.children.len());
        group.children.insert(at, entry);
        Ok(())
    }

    /// Put it to what was removed, or forget it if it is there already. Returns whether it is gone for good.
    pub fn remove(&mut self, id: &str) -> Result<bool> {
        self.change(|vault| {
            let all = vault.entries();
            let entry = all.iter().find(|e| e.id == id);
            let entry = entry.ok_or(Failure::Other("The item doesn’t exist."))?;
            let is_final = entry.is_removed || vault.meta("RecycleBinEnabled") == "False";
            let is_it = |n: &Node| n.name == "Entry" && show_id(n.get("UUID")) == id;
            let (parent, at) = find_mut(vault.top_mut(), &is_it).expect("it was just there");
            let mut entry = parent.children.remove(at);
            let from = parent.get("UUID").to_owned();
            let time = write_time(now());
            if is_final {
                let gone = Node::with(
                    "DeletedObject",
                    vec![
                        Node::with_text("UUID", entry.get("UUID")),
                        Node::with_text("DeletionTime", &time),
                    ],
                );
                let root = vault.file.child_mut("Root");
                root.child_mut("DeletedObjects").children.push(gone);
                vault.removed_from.remove(id);
                return Ok(true);
            }
            vault.removed_from.insert(id.to_owned(), from);
            entry.child_mut("Times").set("LocationChanged", &time);
            let bin = vault.bin().to_owned();
            let is_bin = |n: &Node| n.name == "Group" && n.get("UUID") == bin;
            if find_mut(vault.top_mut(), &is_bin).is_none() {
                let mut group = new_group("Recycle Bin");
                group.set("IconID", "43");
                group.set("EnableAutoType", "false");
                group.set("EnableSearching", "false");
                let id = group.get("UUID").to_owned();
                vault.top_mut().children.push(group);
                let meta = vault.file.child_mut("Meta");
                meta.set("RecycleBinUUID", &id);
                meta.set("RecycleBinChanged", &time);
            }
            let bin = vault.bin().to_owned();
            let is_bin = |n: &Node| n.name == "Group" && n.get("UUID") == bin;
            let (parent, at) = find_mut(vault.top_mut(), &is_bin).expect("it was just made");
            parent.children[at].children.push(entry);
            Ok(false)
        })
    }

    /// Bring back what was removed, to the group that it was in, or else to the top.
    pub fn restore(&mut self, id: &str) -> Result<()> {
        self.change(|vault| {
            let mut all = vault.entries().into_iter();
            if !all.any(|e| e.id == id && e.is_removed) {
                return Err(Failure::Other(
                    "This item is no longer among the deleted ones.",
                ));
            }
            let from = vault.removed_from.remove(id).unwrap_or_default();
            let is_it = |n: &Node| n.name == "Entry" && show_id(n.get("UUID")) == id;
            let (parent, at) = find_mut(vault.top_mut(), &is_it).expect("it was just there");
            let mut entry = parent.children.remove(at);
            let time = write_time(now());
            entry.child_mut("Times").set("LocationChanged", &time);
            let is_group = |n: &Node| n.name == "Group" && n.get("UUID") == from;
            let mut group = vault.top_mut();
            if find_mut(group, &is_group).is_some() {
                let (parent, at) = find_mut(group, &is_group).expect("it was just there");
                group = &mut parent.children[at];
            }
            // Entries are before the groups in a group.
            let at = group.children.iter().position(|c| c.name == "Group");
            let at = at.unwrap_or(group.children.len());
            group.children.insert(at, entry);
            Ok(())
        })
    }

    pub fn is_key(&self, key: &Key) -> bool {
        self.key.is(key)
    }

    pub fn set_key(&mut self, key: Key) -> Result<()> {
        self.update()?;
        let old = std::mem::replace(&mut self.key, key);
        self.container.renew();
        let time = write_time(now());
        self.file.child_mut("Meta").set("MasterKeyChanged", &time);
        let done = self.write();
        if done.is_err() {
            self.key = old;
        }
        done
    }
}

/// How to make codes that are only valid for a while (RFC 6238)
struct Code {
    secret: Zeroizing<Vec<u8>>,
    digits: u32,
    period: u64,
    hash: Hash,
}

#[derive(Clone, Copy)]
enum Hash {
    Sha1,
    Sha256,
    Sha512,
}

fn from_base32(text: &str) -> Option<Zeroizing<Vec<u8>>> {
    let (mut bits, mut count) = (0u32, 0);
    let mut out = Zeroizing::new(Vec::new());
    for c in text.bytes() {
        let value = match c.to_ascii_uppercase() {
            c @ b'A'..=b'Z' => c - b'A',
            c @ b'2'..=b'7' => c - b'2' + 26,
            b' ' | b'-' | b'=' => continue,
            _ => return None,
        };
        bits = (bits << 5) | u32::from(value);
        count += 5;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Whether a text is something that codes can be made with, such as what is in a QR code
pub fn is_code(text: &str) -> bool {
    Code::read(text).is_some()
}

impl Code {
    /// An address such as `otpauth://totp/a?secret=ABCD`, or only the secret
    fn read(text: &str) -> Option<Self> {
        let mut code = Self {
            secret: Zeroizing::default(),
            digits: 6,
            period: 30,
            hash: Hash::Sha1,
        };
        let text = text.trim();
        let Some(rest) = text.strip_prefix("otpauth://totp/") else {
            code.secret = from_base32(text).filter(|_| !text.contains("://"))?;
            return Some(code);
        };
        let (_, query) = rest.split_once('?')?;
        for (name, value) in query.split('&').filter_map(|p| p.split_once('=')) {
            let value = Zeroizing::new(byo_kit::uri::decode(value));
            match name {
                "secret" => code.secret = from_base32(&value)?,
                "digits" => code.digits = value.parse().ok().filter(|d| (4..=9).contains(d))?,
                "period" => code.period = value.parse().ok().filter(|p| (1..=3600).contains(p))?,
                "algorithm" => {
                    code.hash = match value.to_ascii_uppercase().as_str() {
                        "SHA1" => Hash::Sha1,
                        "SHA256" => Hash::Sha256,
                        "SHA512" => Hash::Sha512,
                        _ => return None,
                    }
                }
                // Steam has letters.
                "encoder" => return None,
                _ => {}
            }
        }
        (!code.secret.is_empty()).then_some(code)
    }

    fn at(&self, now: u64) -> String {
        use hmac::{Hmac, Mac};
        fn sign<M: Mac + hmac::digest::KeyInit>(key: &[u8], count: u64) -> Vec<u8> {
            let mut mac = <M as Mac>::new_from_slice(key).expect("any size is fine");
            mac.update(&count.to_be_bytes());
            mac.finalize().into_bytes().to_vec()
        }
        let count = now / self.period;
        let hash = match self.hash {
            Hash::Sha1 => sign::<Hmac<sha1::Sha1>>(&self.secret, count),
            Hash::Sha256 => sign::<Hmac<sha2::Sha256>>(&self.secret, count),
            Hash::Sha512 => sign::<Hmac<sha2::Sha512>>(&self.secret, count),
        };
        let at = usize::from(hash[hash.len() - 1] & 15);
        let number: [u8; 4] = hash[at..at + 4].try_into().expect("it is long enough");
        let number = u32::from_be_bytes(number) & 0x7fff_ffff;
        let digits = self.digits as usize;
        format!("{:0digits$}", number % 10u32.pow(self.digits))
    }
}

fn code_of(entry: &Node) -> Option<Code> {
    if let Some(code) = Code::read(text(entry, "otp")) {
        return Some(code);
    }
    // KeePassXC before 2.4, and KeePass itself
    let seed = ["TOTP Seed", "TimeOtp-Secret-Base32"];
    let seed = seed
        .iter()
        .map(|k| text(entry, k))
        .find(|t| !t.is_empty())?;
    let mut code = Code::read(seed)?;
    let mut settings = text(entry, "TOTP Settings").split(';');
    let own = |k| text(entry, k).parse().ok();
    let period = settings.next().and_then(|p| p.parse().ok());
    let digits = settings.next().and_then(|d| d.parse().ok());
    let period = period.or(own("TimeOtp-Period").map(u64::from));
    code.period = period.filter(|p| (1..=3600).contains(p)).unwrap_or(30);
    let digits = digits.or(own("TimeOtp-Length"));
    code.digits = digits.filter(|d| (4..=9).contains(d)).unwrap_or(6);
    Some(code)
}

#[cfg(test)]
#[path = "vault_tests.rs"]
mod tests;
