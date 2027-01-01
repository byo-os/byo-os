//! What is kept of an account: its folders, what is in them, and the mails themselves.
//!
//! For each mail there is how it is here, and how it was on the server when we last looked. If these differ, someone
//! has changed it here, and the server is told once it can be reached. So nothing gets lost in
//! between, and undoing something is only another change.
//!
//! ```text
//! a1/account.json   servers and so on, without the password
//! a1/folders.json
//! a1/index.jsonl    one change per line, only ever added to while this runs
//! a1/mails/3/3120.eml
//! ```

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

use byo_kit::find::{compare_names, simplify};
use byo_kit::{tr_later, tr_now, trc_later};
use serde::{Deserialize, Serialize};

use crate::imap::{Listed, Selected};
use crate::mime::Person;
use crate::net::Server;
use crate::{codec, plain};

pub const SEEN: u8 = 1;
pub const FLAGGED: u8 = 2;
pub const ANSWERED: u8 = 4;
pub const FORWARDED: u8 = 8;
pub const DRAFT: u8 = 16;
/// Another program has marked it to be deleted, but not deleted it yet.
pub const DELETED: u8 = 32;

/// How the servers call them, in small letters, and as we write them
pub const FLAGS: [(u8, &str); 6] = [
    (SEEN, "\\Seen"),
    (FLAGGED, "\\Flagged"),
    (ANSWERED, "\\Answered"),
    (FORWARDED, "$Forwarded"),
    (DRAFT, "\\Draft"),
    (DELETED, "\\Deleted"),
];

pub fn read_flags(all: &[String]) -> u8 {
    let mut found = 0;
    for (bit, name) in FLAGS {
        if all.iter().any(|f| f.eq_ignore_ascii_case(name)) {
            found |= bit;
        }
    }
    found
}

/// What a folder is for
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Inbox,
    Drafts,
    Sent,
    Archive,
    Junk,
    Trash,
    /// Everything that is in others as well
    All,
    #[default]
    None,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Self::Inbox => "inbox",
            Self::Drafts => "drafts",
            Self::Sent => "sent",
            Self::Archive => "archive",
            Self::Junk => "junk",
            Self::Trash => "trash",
            Self::All => "all",
            Self::None => "",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let all = [
            Self::Inbox,
            Self::Drafts,
            Self::Sent,
            Self::Archive,
            Self::Junk,
            Self::Trash,
            Self::All,
        ];
        all.into_iter().find(|r| r.name() == name)
    }

    /// What the server says
    fn from_flags(flags: &[String]) -> Self {
        let has = |name: &str| flags.iter().any(|f| f == name);
        match () {
            () if has("\\drafts") => Self::Drafts,
            () if has("\\sent") => Self::Sent,
            () if has("\\archive") => Self::Archive,
            () if has("\\junk") => Self::Junk,
            () if has("\\trash") => Self::Trash,
            () if has("\\all") => Self::All,
            () => Self::None,
        }
    }

    /// What others call it, if the server doesn't say
    fn from_label(label: &str) -> Self {
        match &*label.to_lowercase() {
            "drafts" | "draft" | "entwürfe" | "brouillons" | "borradores" | "rascunhos" => {
                Self::Drafts
            }
            "sent" | "sent items" | "sent mail" | "sent messages" | "gesendet"
            | "gesendete objekte" | "envoyés" | "enviados" => Self::Sent,
            "archive" | "archives" | "archiv" | "arquivo" => Self::Archive,
            "junk" | "spam" | "junk e-mail" | "junk mail" | "spamverdacht" => Self::Junk,
            "trash" | "deleted" | "deleted items" | "deleted messages" | "bin" | "papierkorb"
            | "corbeille" | "papelera" | "lixo" => Self::Trash,
            _ => Self::None,
        }
    }

    /// What we call it if we have to make it, in English. [`Folder::shown`] translates it.
    pub fn title(self) -> &'static str {
        match self {
            Self::Inbox => tr_later!("Inbox"),
            Self::Drafts => tr_later!("Drafts"),
            Self::Sent => trc_later!("folder", "Sent"),
            Self::Archive => trc_later!("folder", "Archive"),
            // Translators: The folder for unwanted messages
            Self::Junk => tr_later!("Junk"),
            Self::Trash => tr_later!("Trash"),
            Self::All => tr_later!("All Mail"),
            Self::None => "",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Account {
    #[serde(skip)]
    pub id: String,
    /// What its password is found by. Other computers can have the same passwords, but other accounts.
    #[serde(default)]
    pub token: String,
    /// What people call it
    pub label: String,
    /// Who mails are from
    pub person: Person,
    pub imap: Server,
    pub smtp: Server,
    /// What to log in with
    pub login: String,
    #[serde(default)]
    pub signature: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub id: u32,
    /// As the server writes it
    pub name: String,
    pub label: String,
    pub separator: Option<char>,
    pub role: Role,
    /// There can only be other folders in it.
    #[serde(default)]
    pub is_shelf: bool,
    /// Someone wants to put something there, but the server doesn't have it yet.
    #[serde(default)]
    pub is_new: bool,
    /// How it was when it was last read to the end
    #[serde(default)]
    pub validity: u32,
    #[serde(default)]
    pub next: u32,
    #[serde(default)]
    pub modseq: u64,
}

impl Folder {
    /// What people see. Those that have the same name everywhere are called so in their language.
    pub fn shown(&self) -> &str {
        match self.label == self.role.title() {
            true => tr_now!(&self.label),
            false => &self.label,
        }
    }

    /// Whether everything in it has been read at least once
    pub fn is_known(&self) -> bool {
        self.next > 0
    }
}

/// A mail, without what is in it
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Mail {
    #[serde(rename = "i")]
    pub key: u32,
    /// Where it is here, and on the server
    #[serde(rename = "f")]
    pub folder: u32,
    #[serde(rename = "h")]
    pub home: u32,
    /// Its number there. 0 if it was moved, and the server hasn't said which one it has now.
    #[serde(rename = "u")]
    pub uid: u32,
    #[serde(rename = "g")]
    pub flags: u8,
    /// Those on the server
    #[serde(rename = "t")]
    pub there: u8,
    /// Someone wants to be rid of it, so it isn't shown any more.
    #[serde(rename = "x", default, skip_serializing_if = "is_false")]
    pub is_going: bool,
    #[serde(rename = "d")]
    pub date: i64,
    #[serde(rename = "z")]
    pub size: u32,
    #[serde(rename = "a", default)]
    pub from: Person,
    #[serde(rename = "o", default, skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<Person>,
    #[serde(rename = "s", default)]
    pub subject: String,
    #[serde(rename = "p", default, skip_serializing_if = "String::is_empty")]
    pub snippet: String,
    #[serde(rename = "m", default, skip_serializing_if = "String::is_empty")]
    pub message_id: String,
    /// The mails that it is an answer to
    #[serde(rename = "r", default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<String>,
    #[serde(rename = "c", default, skip_serializing_if = "is_false")]
    pub has_files: bool,
    #[serde(rename = "b", default, skip_serializing_if = "is_false")]
    pub has_body: bool,
    #[serde(skip)]
    pub(crate) words: Words,
}

/// What it can be found by, once someone has searched
#[derive(Debug, Clone, Default)]
pub(crate) struct Words(OnceCell<String>);

impl PartialEq for Words {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

fn is_false(value: &bool) -> bool {
    !value
}

impl Mail {
    pub fn is(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    pub fn is_shown(&self) -> bool {
        !self.is_going && !self.is(DELETED)
    }

    /// Whether all words are in it. They have to be simplified.
    pub fn has_words(&self, wanted: &[String]) -> bool {
        let words = self.words.0.get_or_init(|| {
            let mut all = format!("{}\n{} {}", self.subject, self.from.name, self.from.address);
            for person in &self.to {
                all += &format!("\n{} {}", person.name, person.address);
            }
            simplify(&(all + "\n" + &self.snippet))
        });
        wanted.iter().all(|w| words.contains(&**w))
    }
}

/// A line of the index
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Line {
    /// All about one, also if it changes
    Put(Box<Mail>),
    /// Its flags here and there
    Flags(u32, u8, u8),
    Gone(u32),
}

pub struct Mailbox {
    pub account: Account,
    dir: PathBuf,
    folders: Vec<Folder>,
    mails: BTreeMap<u32, Mail>,
    /// Keys by folders and numbers there
    uids: HashMap<(u32, u32), u32>,
    next: u32,
    log: Option<BufWriter<File>>,
    /// Which mails belong together, by a number for each such group, if nothing has changed since
    threads: OnceCell<HashMap<u32, u32>>,
}

/// A change that the server doesn't know yet
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Flag {
        folder: u32,
        keys: Vec<u32>,
        flag: u8,
        is_on: bool,
    },
    Move {
        folder: u32,
        keys: Vec<u32>,
        to: u32,
    },
    Delete {
        folder: u32,
        keys: Vec<u32>,
    },
}

impl Change {
    pub fn keys(&self) -> &[u32] {
        match self {
            Self::Flag { keys, .. } | Self::Move { keys, .. } | Self::Delete { keys, .. } => keys,
        }
    }

    pub fn folder(&self) -> u32 {
        match self {
            Self::Flag { folder, .. } | Self::Move { folder, .. } | Self::Delete { folder, .. } => {
                *folder
            }
        }
    }
}

pub fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let new = path.with_file_name(format!(".{name}.new"));
    let mut file = private(&new)?;
    file.write_all(data)?;
    file.sync_all()?;
    std::fs::rename(&new, path)
}

/// A new file that only its owner can read
fn private(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut options = File::options();
    options.write(true).create(true).truncate(true).mode(0o600);
    options.open(path)
}

fn to_json<T: Serialize>(value: &T) -> io::Result<Vec<u8>> {
    Ok(serde_json::to_vec_pretty(value)?)
}

/// The last part of the name of a folder, as people read it
fn label_of(folder: &Listed) -> String {
    let name = codec::decode_folder(&folder.name);
    let last = folder.separator.and_then(|s| name.rsplit(s).next());
    let label = codec::line(last.unwrap_or(&name), 100);
    match label.is_empty() {
        true => name,
        false => label,
    }
}

impl Mailbox {
    /// Make a new account.
    pub fn create(dir: PathBuf, account: Account) -> io::Result<Self> {
        std::fs::create_dir_all(dir.join("mails"))?;
        let mut new = Self::empty(dir, account);
        new.save_account()?;
        new.compact()?;
        Ok(new)
    }

    fn empty(dir: PathBuf, mut account: Account) -> Self {
        account.id = dir.file_name().unwrap_or_default().to_string_lossy().into();
        Self {
            account,
            dir,
            folders: Vec::new(),
            mails: BTreeMap::new(),
            uids: HashMap::new(),
            next: 1,
            log: None,
            threads: OnceCell::new(),
        }
    }

    pub fn load(dir: PathBuf) -> io::Result<Self> {
        let account = serde_json::from_slice(&std::fs::read(dir.join("account.json"))?)?;
        let mut all = Self::empty(dir, account);
        let folders = std::fs::read(all.dir.join("folders.json")).ok();
        all.folders = folders
            .and_then(|f| serde_json::from_slice(&f).ok())
            .unwrap_or_default();
        if let Ok(file) = File::open(all.dir.join("index.jsonl")) {
            for line in BufReader::new(file).split(b'\n') {
                // The last one can be half there, if the computer went off.
                match serde_json::from_slice(&line?) {
                    Ok(Line::Put(mail)) => all.put(*mail),
                    Ok(Line::Flags(key, flags, there)) => {
                        if let Some(mail) = all.mails.get_mut(&key) {
                            (mail.flags, mail.there) = (flags, there);
                        }
                    }
                    Ok(Line::Gone(key)) => all.forget(key),
                    Err(_) => {}
                }
            }
        }
        // Folders that aren't there any more, as both files aren't written at once
        let known: HashSet<u32> = all.folders.iter().map(|f| f.id).collect();
        let lost: Vec<_> = all
            .mails
            .values()
            .filter(|m| !known.contains(&m.home) || !known.contains(&m.folder))
            .map(|m| m.key)
            .collect();
        lost.into_iter().for_each(|key| all.forget(key));
        all.compact()?;
        Ok(all)
    }

    pub fn save_account(&mut self) -> io::Result<()> {
        write(&self.dir.join("account.json"), &to_json(&self.account)?)
    }

    pub fn save_folders(&mut self) -> io::Result<()> {
        // What is in them has to be there first.
        self.flush()?;
        write(&self.dir.join("folders.json"), &to_json(&self.folders)?)
    }

    /// Write the index anew, without what isn't true any more.
    fn compact(&mut self) -> io::Result<()> {
        let path = self.dir.join("index.jsonl");
        let new = self.dir.join(".index.jsonl.new");
        let mut file = BufWriter::new(private(&new)?);
        for mail in self.mails.values() {
            serde_json::to_writer(&mut file, &Line::Put(Box::new(mail.clone())))?;
            file.write_all(b"\n")?;
        }
        file.flush()?;
        file.get_ref().sync_all()?;
        std::fs::rename(&new, &path)?;
        self.log = Some(file);
        Ok(())
    }

    fn write_line(&mut self, line: &Line) {
        let Some(log) = &mut self.log else { return };
        let written = serde_json::to_writer(&mut *log, line).map_err(io::Error::from);
        if let Err(e) = written.and_then(|()| log.write_all(b"\n")) {
            tracing::error!("the index of {} can't be written: {e}", self.account.id);
        }
    }

    /// Make sure that what was changed is on the disk.
    pub fn flush(&mut self) -> io::Result<()> {
        let Some(log) = &mut self.log else {
            return Ok(());
        };
        log.flush()?;
        log.get_ref().sync_data()
    }

    fn put(&mut self, mail: Mail) {
        self.threads.take();
        self.next = self.next.max(mail.key + 1);
        if let Some(old) = self.mails.get(&mail.key) {
            self.uids.remove(&(old.home, old.uid));
        }
        if mail.uid > 0 {
            self.uids.insert((mail.home, mail.uid), mail.key);
        }
        self.mails.insert(mail.key, mail);
    }

    fn forget(&mut self, key: u32) {
        self.threads.take();
        if let Some(old) = self.mails.remove(&key)
            && self.uids.get(&(old.home, old.uid)) == Some(&key)
        {
            self.uids.remove(&(old.home, old.uid));
        }
    }

    /// Change one, here and on the disk.
    fn change(&mut self, key: u32, f: impl FnOnce(&mut Mail)) {
        let Some(old) = self.mails.get(&key) else {
            return;
        };
        let mut new = old.clone();
        f(&mut new);
        if new == *old {
            return;
        }
        let only_flags = Mail {
            flags: old.flags,
            there: old.there,
            ..new.clone()
        } == *old;
        if only_flags {
            self.write_line(&Line::Flags(key, new.flags, new.there));
            self.mails.insert(key, new);
            return;
        }
        new.words = Words::default();
        self.write_line(&Line::Put(Box::new(new.clone())));
        self.put(new);
    }

    fn remove(&mut self, key: u32) {
        self.write_line(&Line::Gone(key));
        self.forget(key);
        let _ = std::fs::remove_file(self.path(key));
    }

    // Folders

    pub fn folders(&self) -> &[Folder] {
        &self.folders
    }

    pub fn folder(&self, id: u32) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }

    pub fn role(&self, role: Role) -> Option<&Folder> {
        self.folders.iter().find(|f| f.role == role)
    }

    pub fn role_of(&self, mail: &Mail) -> Role {
        self.folder(mail.folder).map_or(Role::None, |f| f.role)
    }

    /// The server says which folders there are.
    pub fn set_folders(&mut self, listed: Vec<Listed>) -> io::Result<()> {
        let mut all: Vec<Folder> = Vec::new();
        let mut next = self.folders.iter().map(|f| f.id).max().unwrap_or(0) + 1;
        for folder in listed {
            // The last two are only views of what is in others.
            let without = ["\\nonexistent", "\\flagged", "\\important"];
            let is_gone = folder.flags.iter().any(|f| without.contains(&&**f));
            if is_gone || all.iter().any(|f| f.name == folder.name) {
                continue;
            }
            let is_inbox = folder.name.eq_ignore_ascii_case("inbox");
            let label = label_of(&folder);
            let old = self.folders.iter().find(|f| f.name == folder.name);
            let mut new = old.cloned().unwrap_or_default();
            if old.is_none() {
                new.id = next;
                next += 1;
            }
            new.role = match is_inbox {
                true => Role::Inbox,
                false => Role::from_flags(&folder.flags),
            };
            new.label = if is_inbox {
                tr_later!("Inbox").into()
            } else {
                label
            };
            new.is_new = false;
            new.separator = folder.separator;
            new.is_shelf = folder.flags.iter().any(|f| f == "\\noselect");
            new.name = folder.name;
            all.push(new);
        }
        let new = self.folders.iter().filter(|f| f.is_new);
        let missing: Vec<_> = new
            .filter(|n| all.iter().all(|f| f.name != n.name))
            .collect();
        all.extend(missing.into_iter().cloned());
        // By their names, if the server hasn't said it of any
        for i in 0..all.len() {
            let role = Role::from_label(&all[i].label);
            let is_free = role != Role::None && all.iter().all(|f| f.role != role);
            if all[i].role == Role::None && is_free && !all[i].is_shelf {
                all[i].role = role;
            }
        }
        all.sort_by(|a, b| {
            let names = || {
                compare_names(
                    &codec::decode_folder(&a.name),
                    &codec::decode_folder(&b.name),
                )
            };
            a.role.cmp(&b.role).then_with(names)
        });
        let kept: HashSet<u32> = all.iter().map(|f| f.id).collect();
        let mails = self.mails.values();
        let changed: Vec<_> = mails
            .filter(|m| !kept.contains(&m.home) || !kept.contains(&m.folder))
            .map(|m| (m.key, kept.contains(&m.home)))
            .collect();
        for (key, is_there) in changed {
            match is_there {
                // It can't go there any more.
                true => self.change(key, |m| m.folder = m.home),
                false => self.remove(key),
            }
        }
        if all != self.folders {
            self.folders = all;
            return self.save_folders();
        }
        Ok(())
    }

    /// The folder for something. If there is none, there will be.
    pub fn need(&mut self, role: Role) -> u32 {
        let found = self.role(role);
        // With Gmail, what is archived is only there.
        let is_archive = role == Role::Archive;
        let found = found.or_else(|| self.role(Role::All).filter(|_| is_archive));
        if let Some(folder) = found {
            return folder.id;
        }
        let id = self.folders.iter().map(|f| f.id).max().unwrap_or(0) + 1;
        self.folders.push(Folder {
            id,
            name: self.new_name(role),
            label: role.title().to_owned(),
            role,
            is_new: true,
            ..Folder::default()
        });
        self.folders.sort_by_key(|f| f.role);
        if let Err(e) = self.save_folders() {
            tracing::error!("the folders can't be written: {e}");
        }
        id
    }

    /// A new folder was made, or the server doesn't want it.
    pub fn made(&mut self, name: &str, is_there: bool) {
        for folder in self.folders.iter_mut().filter(|f| f.name == name) {
            folder.is_new = false;
        }
        if is_there {
            return;
        }
        let Some(id) = self.folders.iter().find(|f| f.name == name).map(|f| f.id) else {
            return;
        };
        let inside = self.mails.values().filter(|m| m.folder == id);
        let inside: Vec<_> = inside.map(|m| m.key).collect();
        inside
            .into_iter()
            .for_each(|key| self.change(key, |m| m.folder = m.home));
        self.folders.retain(|f| f.id != id);
    }

    /// The name for a folder that isn't there yet. Some servers want all of them to be in the inbox.
    pub fn new_name(&self, role: Role) -> String {
        let inside = |f: &Folder| {
            let start = format!("INBOX{}", f.separator?);
            (f.role != Role::Inbox).then(|| f.name.starts_with(&start).then_some(start))
        };
        let mut starts = self.folders.iter().filter_map(inside).peekable();
        let is_inside = starts.peek().is_some();
        match starts.collect::<Option<Vec<_>>>() {
            Some(all) if is_inside => format!("{}{}", all[0], role.title()),
            _ => role.title().to_owned(),
        }
    }

    // What the server says

    pub fn uids(&self, folder: u32) -> Vec<u32> {
        let all = self.uids.iter().filter(|((home, _), _)| *home == folder);
        let mut all: Vec<_> = all.map(|((_, uid), _)| *uid).collect();
        all.sort_unstable();
        all
    }

    /// The folder counts anew, so nothing that we know about it is true.
    pub fn reset(&mut self, folder: u32) {
        let home = self.mails.values().filter(|m| m.home == folder);
        let keys: Vec<_> = home.map(|m| m.key).collect();
        // Changes that were made here go with it. There is no way to find these mails again.
        keys.into_iter().for_each(|key| self.remove(key));
        if let Some(folder) = self.folders.iter_mut().find(|f| f.id == folder) {
            (folder.validity, folder.next, folder.modseq) = (0, 0, 0);
        }
    }

    /// These are all that there are.
    pub fn keep(&mut self, folder: u32, uids: &[u32]) {
        let there: HashSet<_> = uids.iter().copied().collect();
        self.drop_if(folder, |uid| !there.contains(&uid));
    }

    pub fn drop_ranges(&mut self, folder: u32, ranges: &[(u32, u32)]) {
        self.drop_if(folder, |uid| {
            ranges.iter().any(|(from, to)| (*from..=*to).contains(&uid))
        });
    }

    fn drop_if(&mut self, folder: u32, is_gone: impl Fn(u32) -> bool) {
        let all = self.uids.iter();
        let gone: Vec<_> = all
            .filter(|((home, uid), _)| *home == folder && is_gone(*uid))
            .map(|(_, key)| *key)
            .collect();
        gone.into_iter().for_each(|key| self.remove(key));
    }

    /// How the server marks a mail. What was changed here since stays.
    pub fn set_there(&mut self, folder: u32, uid: u32, flags: u8) {
        let Some(key) = self.uids.get(&(folder, uid)).copied() else {
            return;
        };
        self.change(key, |mail| {
            let ours = mail.flags ^ mail.there;
            mail.flags = mail.flags & ours | flags & !ours;
            mail.there = flags;
        });
    }

    /// A mail that we don't know. Returns its key if it is really new, and not one that was moved.
    pub fn add(&mut self, folder: u32, mut mail: Mail) -> Option<u32> {
        if self.uids.contains_key(&(folder, mail.uid)) {
            self.set_there(folder, mail.uid, mail.there);
            return None;
        }
        // One that we have moved there ourselves, without knowing its number
        let is_it = |m: &&Mail| {
            m.home == folder && m.uid == 0 && m.message_id == mail.message_id && m.size == mail.size
        };
        if let Some(key) = self.mails.values().find(is_it).map(|m| m.key) {
            let (uid, there) = (mail.uid, mail.there);
            self.change(key, |m| m.uid = uid);
            self.set_there(folder, uid, there);
            return None;
        }
        mail.key = self.next;
        mail.flags = mail.there;
        (mail.home, mail.folder) = (folder, folder);
        self.write_line(&Line::Put(Box::new(mail.clone())));
        let key = mail.key;
        self.put(mail);
        Some(key)
    }

    /// All of a folder was read.
    pub fn set_read(&mut self, folder: u32, now: &Selected) -> io::Result<()> {
        // Those that were moved there, but aren't
        let lost = self
            .mails
            .values()
            .filter(|m| m.home == folder && m.uid == 0);
        let lost: Vec<_> = lost.map(|m| m.key).collect();
        lost.into_iter().for_each(|key| self.remove(key));
        let Some(folder) = self.folders.iter_mut().find(|f| f.id == folder) else {
            return Ok(());
        };
        let new = (now.validity, now.next.max(1), now.modseq);
        if (folder.validity, folder.next, folder.modseq) == new {
            return self.flush();
        }
        (folder.validity, folder.next, folder.modseq) = new;
        self.save_folders()
    }

    // Changes that were made here

    /// What the server has to be told next
    pub fn next_change(&self) -> Option<Change> {
        let differs =
            |m: &&Mail| m.uid > 0 && (m.is_going || m.folder != m.home || m.flags != m.there);
        let first = self.mails.values().find(differs)?;
        let folder = first.home;
        let same = |is_it: &dyn Fn(&Mail) -> bool| {
            let all = self
                .mails
                .values()
                .filter(|m| m.uid > 0 && m.home == folder);
            all.filter(|m| is_it(m)).map(|m| m.key).collect::<Vec<_>>()
        };
        // Flags come first, as they go along when it is moved.
        let bits = (first.flags ^ first.there) & !DELETED;
        if bits != 0 && !first.is_going {
            let flag = 1 << bits.trailing_zeros();
            let is_on = first.is(flag);
            let keys = same(&|m| (m.flags ^ m.there) & flag != 0 && m.is(flag) == is_on);
            return Some(Change::Flag {
                folder,
                keys,
                flag,
                is_on,
            });
        }
        if first.is_going {
            let keys = same(&|m| m.is_going);
            return Some(Change::Delete { folder, keys });
        }
        let to = first.folder;
        let keys = same(&|m| m.folder == to && !m.is_going && m.flags == m.there);
        (to != folder).then_some(Change::Move { folder, keys, to })
    }

    /// The server has done it. `moved` are the old and new numbers, if it has said them.
    pub fn did(&mut self, change: &Change, moved: &[(u32, u32)]) {
        let moved: HashMap<_, _> = moved.iter().copied().collect();
        match change {
            Change::Flag {
                keys, flag, is_on, ..
            } => {
                for key in keys {
                    self.change(*key, |m| match is_on {
                        true => m.there |= flag,
                        false => m.there &= !flag,
                    });
                }
            }
            Change::Move { keys, to, .. } => {
                for key in keys {
                    self.change(*key, |m| {
                        m.home = *to;
                        m.uid = moved.get(&m.uid).copied().unwrap_or(0);
                    });
                }
            }
            Change::Delete { keys, .. } => keys.iter().for_each(|key| self.remove(*key)),
        }
    }

    /// The server doesn't want that, so it is again as it is there.
    pub fn give_up(&mut self, change: &Change) {
        for key in change.keys() {
            self.change(*key, |m| match change {
                Change::Flag { flag, .. } => m.flags = m.flags & !flag | m.there & flag,
                Change::Move { .. } => m.folder = m.home,
                Change::Delete { .. } => m.is_going = false,
            });
        }
    }

    pub fn mark(&mut self, key: u32, flag: u8, is_on: bool) {
        self.change(key, |m| match is_on {
            true => m.flags |= flag,
            false => m.flags &= !flag,
        });
    }

    pub fn place(&mut self, key: u32, folder: u32) {
        if self.folder(folder).is_some_and(|f| !f.is_shelf) {
            self.change(key, |m| m.folder = folder);
        }
    }

    /// Delete one for good, as soon as the server can be reached.
    pub fn let_go(&mut self, key: u32) {
        self.change(key, |m| m.is_going = true);
    }

    // Mails

    pub fn mails(&self) -> impl Iterator<Item = &Mail> {
        self.mails.values()
    }

    pub fn mail(&self, key: u32) -> Option<&Mail> {
        self.mails.get(&key)
    }

    pub fn key_of(&self, folder: u32, uid: u32) -> Option<u32> {
        self.uids.get(&(folder, uid)).copied()
    }

    fn path(&self, key: u32) -> PathBuf {
        let folder = self.dir.join("mails").join((key / 1000).to_string());
        folder.join(format!("{key}.eml"))
    }

    pub fn body(&self, key: u32) -> io::Result<Vec<u8>> {
        std::fs::read(self.path(key))
    }

    pub fn add_body(&mut self, key: u32, data: &[u8]) -> io::Result<()> {
        if !self.mails.contains_key(&key) {
            return Ok(());
        }
        let path = self.path(key);
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        write(&path, data)?;
        let message = crate::mime::Message::read(data);
        let snippet = plain::snippet(&message.text, 200);
        let has_files = message.attachments.iter().any(|a| !a.is_inline);
        self.change(key, |m| {
            m.has_body = true;
            m.snippet = snippet;
            m.has_files = has_files;
        });
        Ok(())
    }

    /// It should be there, but isn't.
    pub fn lose_body(&mut self, key: u32) {
        self.change(key, |m| m.has_body = false);
    }

    /// The group of mails that one belongs to: answers, and answers to those
    pub fn thread(&self, key: u32) -> u32 {
        let threads = self.threads.get_or_init(|| group(&self.mails));
        threads.get(&key).copied().unwrap_or(key)
    }

    /// Delete everything about this account here. Nothing changes on the server.
    pub fn destroy(mut self) -> io::Result<()> {
        self.log = None;
        std::fs::remove_dir_all(&self.dir)
    }
}

/// Mails belong together if one has the ID of the other among those that it is an answer to, or both have the
/// same one there.
fn group(mails: &BTreeMap<u32, Mail>) -> HashMap<u32, u32> {
    fn root(parents: &mut [usize], mut at: usize) -> usize {
        while parents[at] != at {
            parents[at] = parents[parents[at]];
            at = parents[at];
        }
        at
    }
    let mut parents: Vec<usize> = (0..mails.len()).collect();
    let mut ids: HashMap<&str, usize> = HashMap::new();
    for (i, mail) in mails.values().enumerate() {
        let own = Some(&mail.message_id).filter(|id| !id.is_empty());
        for id in own.into_iter().chain(&mail.refs) {
            let other = *ids.entry(id.as_str()).or_insert(i);
            let (a, b) = (root(&mut parents, other), root(&mut parents, i));
            // The oldest one gives its number.
            parents[a.max(b)] = a.min(b);
        }
    }
    let keys: Vec<_> = mails.keys().copied().collect();
    let all = (0..keys.len()).map(|i| (keys[i], keys[root(&mut parents, i)]));
    all.collect()
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
