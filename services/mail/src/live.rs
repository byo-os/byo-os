//! An account while this runs: what has to be done with its server next, and what came of it.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use crate::net::Trouble;
use crate::store::{Change, FLAGS, Folder, Mail, Mailbox, Role, SEEN};
use crate::sync::{Job, Known, Place, Said};
use crate::work::{Event, Password, Tell, Worker};
use byo_kit::tr;

/// Mails that nobody has asked for are only fetched if they aren't older than so many seconds, or larger.
const RECENT: i64 = 90 * 86_400;
const SMALL: u32 = 2 << 20;
/// Larger ones aren't fetched at all.
const LARGEST: u32 = 60 << 20;

/// How many are fetched at once if nobody has asked for them
const BATCH: usize = 20;

/// Folders that nobody looks at are read this often.
const OTHERS: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone, PartialEq)]
pub enum Health {
    /// Nobody has asked yet.
    Starting,
    Fine,
    Offline(String),
    /// The server doesn't take the password.
    Login(String),
    Certificate {
        host: String,
        why: String,
        print: String,
    },
    /// The passwords are locked.
    Locked,
    /// Nobody has told us the password.
    NoPassword,
}

/// What others have to know
#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// A mail that someone wants is there.
    Arrived(u32),
    Failed(u32, String),
    Coming(u32, u64, u64),
    /// What a search has found
    Found(u64, Result<Vec<u32>, String>),
    /// A mail that was sent is in its folder.
    Kept(String, Result<(), String>),
    /// Something that someone has done couldn't be done on the server.
    Undone(String),
    /// A folder is up to date.
    Read(u32),
}

#[derive(Debug, Clone, PartialEq)]
enum Running {
    Folders,
    Create(String),
    Change(Change),
    Body(u32),
    Search,
    Read(u32),
    Keep,
    /// Mails that nobody has asked for
    Bodies(Vec<u32>),
}

struct Search {
    id: u64,
    text: String,
    folders: Vec<u32>,
    found: Vec<u32>,
}

pub struct Live {
    pub mailbox: Mailbox,
    pub health: Health,
    pub password: Option<Password>,
    /// Which of the workers it is, as an old one may still say something
    pub run: u64,
    /// The password isn't kept anywhere, so it is asked for again.
    pub is_unsaved: bool,
    /// New ones in the inbox, for notifications
    pub news: Vec<u32>,
    worker: Option<Worker>,
    running: Option<Running>,
    needs_folders: bool,
    dirty: BTreeSet<u32>,
    read: HashMap<u32, Instant>,
    wanted: VecDeque<u32>,
    searches: VecDeque<Search>,
    /// Mails that were sent, by the IDs of their drafts
    keep: VecDeque<(String, Vec<u8>)>,
    moved: Vec<(u32, u32)>,
    /// What can't be fetched, so that it isn't tried forever
    bad: HashSet<u32>,
    tries: u32,
    again: Option<Instant>,
    is_cancelled: bool,
}

fn is_syncable(folder: &Folder) -> bool {
    // What is in “All mail” is in the others as well, so it is only read if someone opens it.
    !folder.is_shelf && !folder.is_new && folder.role != Role::All
}

impl Live {
    pub fn new(mailbox: Mailbox) -> Self {
        Self {
            mailbox,
            health: Health::Starting,
            password: None,
            run: 0,
            is_unsaved: false,
            news: Vec::new(),
            worker: None,
            running: None,
            needs_folders: true,
            dirty: BTreeSet::new(),
            read: HashMap::new(),
            wanted: VecDeque::new(),
            searches: VecDeque::new(),
            keep: VecDeque::new(),
            moved: Vec::new(),
            bad: HashSet::new(),
            tries: 0,
            again: None,
            is_cancelled: false,
        }
    }

    pub fn is_connected(&self) -> bool {
        self.worker.is_some()
    }

    /// Mails to tell people about. It waits a bit for what is in them.
    pub fn take_news(&mut self) -> Vec<u32> {
        let is_done = self.running.is_none();
        let mailbox = &self.mailbox;
        let is_ready = |key: &u32| is_done || mailbox.mail(*key).is_none_or(|m| m.has_body);
        let (ready, rest) = std::mem::take(&mut self.news)
            .into_iter()
            .partition(is_ready);
        self.news = rest;
        ready
    }

    /// Whether something goes on that people may want to know about
    pub fn is_busy(&self) -> bool {
        matches!(self.running, Some(Running::Folders | Running::Read(_)))
    }

    /// Start to talk to the server.
    pub fn start(&mut self, password: Password, tell: Tell) {
        let worker = Worker::start(&self.mailbox.account, &password, tell);
        self.password = Some(password);
        self.worker = Some(worker);
        self.running = None;
        self.needs_folders = true;
        self.again = None;
        self.tries = 0;
        self.health = Health::Starting;
    }

    pub fn stop(&mut self) {
        self.worker = None;
        self.running = None;
    }

    pub fn wake(&mut self) {
        self.again = None;
        self.tries = 0;
        if let Some(worker) = &self.worker {
            worker.wake();
        }
    }

    fn place(&self, folder: u32) -> Option<Place> {
        let folder = self.mailbox.folder(folder)?;
        Some(Place {
            id: folder.id,
            name: folder.name.clone(),
            validity: folder.validity,
        })
    }

    // What someone wants

    /// Someone looks at a folder.
    pub fn look_at(&mut self, folder: u32, at_most: Duration) {
        let is_new = self
            .read
            .get(&folder)
            .is_some_and(|r| r.elapsed() < at_most);
        let is_there = self
            .mailbox
            .folder(folder)
            .is_some_and(|f| !f.is_shelf && !f.is_new);
        if is_there && !is_new {
            self.dirty.insert(folder);
        }
    }

    /// Look for new mail everywhere.
    pub fn refresh(&mut self) {
        self.needs_folders = true;
        self.again = None;
    }

    /// Get a mail. Whether it comes is told later.
    pub fn want(&mut self, key: u32) -> Result<(), String> {
        let mail = self
            .mailbox
            .mail(key)
            .ok_or(tr!("This message no longer exists."))?;
        if mail.size > LARGEST {
            return Err(tr!("This message is too large to display.").into());
        }
        if self.worker.is_none() {
            return Err(self.why());
        }
        // Someone is waiting, so it is worth another try.
        self.again = None;
        if !self.wanted.contains(&key) && self.running != Some(Running::Body(key)) {
            self.wanted.push_back(key);
        }
        Ok(())
    }

    /// Why the server can't be asked
    pub fn why(&self) -> String {
        match &self.health {
            Health::Starting | Health::Fine => tr!("The server can’t be reached right now.").into(),
            Health::Offline(why) => why.clone(),
            Health::Login(_) => tr!("Incorrect user name or password.").into(),
            Health::Certificate { .. } => tr!("The server’s certificate isn’t trusted.").into(),
            Health::Locked => tr!("Your passwords are locked.").into(),
            Health::NoPassword => tr!("No password is saved for this account.").into(),
        }
    }

    /// Nobody wants that mail any more.
    pub fn cancel(&mut self, key: u32) {
        self.wanted.retain(|k| *k != key);
        if self.running == Some(Running::Body(key))
            && let Some(worker) = &self.worker
        {
            self.is_cancelled = true;
            worker.interrupt();
        }
    }

    pub fn search(&mut self, id: u64, text: &str, folder: Option<u32>) -> Result<(), String> {
        if self.worker.is_none() {
            return Err(self.why());
        }
        let is_wanted = |f: &&Folder| match folder {
            Some(id) => f.id == id,
            None => is_syncable(f) && !matches!(f.role, Role::Junk | Role::Trash),
        };
        let folders = self.mailbox.folders().iter();
        // Those that weren't read yet have nothing that could be shown.
        let folders = folders.filter(is_wanted).filter(|f| f.is_known());
        self.again = None;
        self.searches.push_back(Search {
            id,
            text: text.to_owned(),
            folders: folders.map(|f| f.id).collect(),
            found: Vec::new(),
        });
        Ok(())
    }

    /// Put a mail that was sent into the folder for that.
    pub fn keep(&mut self, draft: String, data: Vec<u8>) {
        self.keep.push_back((draft, data));
    }

    pub fn keeps(&self, draft: &str) -> bool {
        self.keep.iter().any(|(id, _)| id == draft)
    }

    // What is next

    /// When to look again, if nothing happens before
    pub fn next_time(&self) -> Option<Instant> {
        self.again.filter(|_| self.worker.is_some())
    }

    /// Give the worker something to do if it has nothing.
    pub fn pump(&mut self, now: Instant, every: Duration, today: i64) -> Vec<Outcome> {
        if self.worker.is_none() || self.running.is_some() {
            return Vec::new();
        }
        if self.again.is_some_and(|a| a > now) {
            return Vec::new();
        }
        self.again = None;
        self.find_old(now, every);
        let mut out = Vec::new();
        if let Some((running, job)) = self.next_job(today, &mut out) {
            self.running = Some(running);
            if let Some(worker) = &self.worker {
                worker.give(job);
            }
        }
        out
    }

    fn find_old(&mut self, now: Instant, every: Duration) {
        for folder in self.mailbox.folders().iter().filter(|f| is_syncable(f)) {
            let limit = if folder.role == Role::Inbox {
                every
            } else {
                OTHERS
            };
            let read = self.read.get(&folder.id);
            if read.is_none_or(|r| now.saturating_duration_since(*r) > limit) {
                self.dirty.insert(folder.id);
            }
        }
    }

    fn next_job(&mut self, today: i64, out: &mut Vec<Outcome>) -> Option<(Running, Job)> {
        if self.needs_folders {
            self.needs_folders = false;
            return Some((Running::Folders, Job::Folders));
        }
        if let Some(new) = self.mailbox.folders().iter().find(|f| f.is_new) {
            let name = new.name.clone();
            return Some((Running::Create(name.clone()), Job::Create(name)));
        }
        if let Some(job) = self.next_wanted(out) {
            return Some(job);
        }
        let change = self.mailbox.next_change().filter(|change| {
            // As long as a folder wasn't read once, nobody can say whether its numbers are still right.
            let folder = self.mailbox.folder(change.folder());
            folder.is_some_and(|f| f.validity != 0)
        });
        if let Some(change) = change
            && let Some(job) = self.job_of(&change)
        {
            return Some((Running::Change(change), job));
        }
        if let Some(job) = self.next_search(out) {
            return Some(job);
        }
        if let Some((_, data)) = self.keep.front() {
            let folder = self.mailbox.role(Role::Sent).map(|f| f.name.clone());
            return Some(match folder {
                Some(folder) => (Running::Keep, Job::Keep(folder, data.clone())),
                None => {
                    let id = self.mailbox.need(Role::Sent);
                    let name = self.mailbox.folder(id)?.name.clone();
                    (Running::Create(name.clone()), Job::Create(name))
                }
            });
        }
        self.next_read().or_else(|| self.next_bodies(today))
    }

    fn next_wanted(&mut self, out: &mut Vec<Outcome>) -> Option<(Running, Job)> {
        while let Some(key) = self.wanted.pop_front() {
            let mail = self.mailbox.mail(key).filter(|m| m.uid > 0);
            let place = mail.and_then(|m| Some((m.uid, self.place(m.home)?)));
            match place {
                Some((uid, place)) => {
                    return Some((Running::Body(key), Job::Bodies(place, vec![(key, uid)])));
                }
                None => out.push(Outcome::Failed(
                    key,
                    tr!("This message is being moved.").into(),
                )),
            }
        }
        None
    }

    fn job_of(&self, change: &Change) -> Option<Job> {
        let place = self.place(change.folder())?;
        let mails = change.keys().iter().filter_map(|k| self.mailbox.mail(*k));
        let uids = mails.map(|m| m.uid).collect();
        Some(match change {
            Change::Flag { flag, is_on, .. } => {
                let (_, name) = FLAGS.iter().find(|(bit, _)| bit == flag)?;
                Job::Flag(place, uids, name, *is_on)
            }
            Change::Move { to, .. } => Job::Move(place, uids, self.place(*to)?.name),
            Change::Delete { .. } => Job::Delete(place, uids),
        })
    }

    fn next_search(&mut self, out: &mut Vec<Outcome>) -> Option<(Running, Job)> {
        while let Some(search) = self.searches.front_mut() {
            let text = search.text.clone();
            if let Some(folder) = search.folders.pop() {
                if let Some(place) = self.place(folder) {
                    return Some((Running::Search, Job::Search(place, text)));
                }
                continue;
            }
            let search = self.searches.pop_front()?;
            out.push(Outcome::Found(search.id, Ok(search.found)));
        }
        None
    }

    fn next_read(&mut self) -> Option<(Running, Job)> {
        while !self.dirty.is_empty() {
            let inbox = self.mailbox.role(Role::Inbox).map(|f| f.id);
            let inbox = inbox.filter(|i| self.dirty.contains(i));
            let id = inbox.or_else(|| self.dirty.first().copied())?;
            self.dirty.remove(&id);
            let Some((place, folder)) = self.place(id).zip(self.mailbox.folder(id)) else {
                continue;
            };
            let known = Known {
                place,
                next: folder.next,
                modseq: folder.modseq,
                uids: self.mailbox.uids(id),
            };
            return Some((Running::Read(id), Job::Sync(known)));
        }
        None
    }

    /// Mails to have here before someone opens them, or is without a network
    fn next_bodies(&self, today: i64) -> Option<(Running, Job)> {
        let is_wanted = |m: &&Mail| {
            !m.has_body
                && m.uid > 0
                && m.size <= SMALL
                && m.date > today - RECENT
                && m.is_shown()
                && !self.bad.contains(&m.key)
                && !matches!(self.mailbox.role_of(m), Role::Junk | Role::Trash)
        };
        let newest = self
            .mailbox
            .mails()
            .filter(is_wanted)
            .max_by_key(|m| m.date)?;
        let place = self.place(newest.home)?;
        let all = self.mailbox.mails().filter(is_wanted);
        let mut all: Vec<_> = all.filter(|m| m.home == newest.home).collect();
        all.sort_by_key(|m| std::cmp::Reverse(m.date));
        all.truncate(BATCH);
        let numbers: Vec<_> = all.iter().map(|m| (m.key, m.uid)).collect();
        let keys = numbers.iter().map(|n| n.0).collect();
        Some((Running::Bodies(keys), Job::Bodies(place, numbers)))
    }

    // What came of it

    pub fn event(&mut self, event: Event) -> Vec<Outcome> {
        // It was stopped before.
        if self.worker.is_none() {
            return Vec::new();
        }
        match event {
            Event::Said(said) => return self.said(said),
            Event::Coming(done, total) => {
                if let Some(Running::Body(key)) = self.running {
                    return vec![Outcome::Coming(key, done, total)];
                }
            }
            Event::Changed => {
                let inbox = self.mailbox.role(Role::Inbox).map(|f| f.id);
                self.dirty.extend(inbox);
            }
            Event::Done(Ok(())) => {
                self.health = Health::Fine;
                self.tries = 0;
                return self.done();
            }
            Event::Done(Err(Trouble::Refused(why))) => {
                self.health = Health::Fine;
                self.tries = 0;
                return self.refused(&why);
            }
            Event::Done(Err(trouble)) => return self.failed(trouble),
        }
        Vec::new()
    }

    fn said(&mut self, said: Said) -> Vec<Outcome> {
        let mut result = Ok(());
        let mut out = Vec::new();
        match said {
            Said::Folders(all) => result = self.mailbox.set_folders(all),
            Said::Reset(folder) => self.mailbox.reset(folder),
            Said::Uids(folder, uids) => self.mailbox.keep(folder, &uids),
            Said::Gone(folder, ranges) => self.mailbox.drop_ranges(folder, &ranges),
            Said::Flags(folder, all) => {
                for (uid, flags) in all {
                    self.mailbox.set_there(folder, uid, flags);
                }
            }
            Said::New(id, mails) => {
                let folder = self.mailbox.folder(id);
                // The first time, all of them are new.
                let is_news = folder.is_some_and(|f| f.role == Role::Inbox && f.is_known());
                for mail in mails {
                    let is_unread = mail.there & SEEN == 0;
                    let key = self.mailbox.add(id, mail);
                    self.news.extend(key.filter(|_| is_news && is_unread));
                }
            }
            Said::Read(folder, now) => {
                result = self.mailbox.set_read(folder, &now);
                self.read.insert(folder, Instant::now());
                out.push(Outcome::Read(folder));
            }
            Said::Body(key, data) => {
                result = self.mailbox.add_body(key, &data);
                out.push(match &result {
                    Ok(()) => Outcome::Arrived(key),
                    Err(e) => Outcome::Failed(key, e.to_string()),
                });
                if result.is_err() {
                    self.bad.insert(key);
                }
            }
            Said::Moved(moved) => self.moved = moved,
            Said::Found(folder, uids) => {
                let keys = uids
                    .iter()
                    .filter_map(|uid| self.mailbox.key_of(folder, *uid));
                let keys: Vec<_> = keys.collect();
                if let Some(search) = self.searches.front_mut() {
                    search.found.extend(keys);
                }
            }
        }
        if let Err(e) = result {
            tracing::error!("mail can't be written to the disk: {e}");
        }
        out
    }

    fn done(&mut self) -> Vec<Outcome> {
        match self.running.take() {
            Some(Running::Create(name)) => {
                self.mailbox.made(&name, true);
                self.needs_folders = true;
            }
            Some(Running::Change(change)) => {
                let moved = std::mem::take(&mut self.moved);
                self.mailbox.did(&change, &moved);
                if let Change::Move { keys, to, .. } = &change
                    && moved.len() < keys.len()
                {
                    // Their numbers there have to be found out.
                    self.dirty.insert(*to);
                }
                if let Err(e) = self.mailbox.flush() {
                    tracing::error!("mail can't be written to the disk: {e}");
                }
            }
            Some(Running::Keep) => {
                let sent = self.mailbox.role(Role::Sent).map(|f| f.id);
                self.dirty.extend(sent);
                let kept = self.keep.pop_front();
                return kept
                    .into_iter()
                    .map(|(id, _)| Outcome::Kept(id, Ok(())))
                    .collect();
            }
            Some(Running::Body(key)) if self.mailbox.mail(key).is_none_or(|m| !m.has_body) => {
                return vec![Outcome::Failed(
                    key,
                    tr!("This message is no longer on the server.").into(),
                )];
            }
            _ => {}
        }
        Vec::new()
    }

    fn refused(&mut self, why: &str) -> Vec<Outcome> {
        match self.running.take() {
            Some(Running::Create(name)) => {
                self.mailbox.made(&name, false);
                // Without a folder for them, they can't be kept.
                let lost = self.keep.drain(..);
                let mut out: Vec<_> = lost
                    .map(|(id, _)| Outcome::Kept(id, Err(why.to_owned())))
                    .collect();
                out.push(Outcome::Undone(tr!(
                    "The folder “{name}” couldn’t be created on the server: {reason}",
                    name,
                    reason = why
                )));
                out
            }
            Some(Running::Change(change)) => {
                self.mailbox.give_up(&change);
                self.dirty.insert(change.folder());
                vec![Outcome::Undone(why.to_owned())]
            }
            Some(Running::Body(key)) => {
                self.dirty.extend(self.mailbox.mail(key).map(|m| m.home));
                vec![Outcome::Failed(key, why.to_owned())]
            }
            Some(Running::Keep) => {
                let kept = self.keep.pop_front();
                let all = kept.into_iter();
                all.map(|(id, _)| Outcome::Kept(id, Err(why.to_owned())))
                    .collect()
            }
            Some(Running::Bodies(keys)) => {
                self.bad.extend(keys);
                Vec::new()
            }
            Some(Running::Read(folder)) => {
                tracing::warn!("a folder can't be read: {why}");
                // It is tried again with all others.
                self.read.insert(folder, Instant::now());
                Vec::new()
            }
            Some(Running::Folders) => {
                tracing::warn!("the folders can't be listed: {why}");
                Vec::new()
            }
            Some(Running::Search) | None => Vec::new(),
        }
    }

    fn failed(&mut self, trouble: Trouble) -> Vec<Outcome> {
        let why = trouble.to_string();
        let running = self.running.take();
        let mut out = Vec::new();
        match running {
            Some(Running::Read(folder)) => _ = self.dirty.insert(folder),
            Some(Running::Folders) => self.needs_folders = true,
            Some(Running::Body(key)) => out.push(Outcome::Failed(key, why.clone())),
            Some(Running::Bodies(keys)) if matches!(trouble, Trouble::Broken(_)) => {
                self.bad.extend(keys);
            }
            _ => {}
        }
        if std::mem::take(&mut self.is_cancelled) {
            return out;
        }
        // Nobody should wait for what doesn't come.
        let wanted = self.wanted.drain(..);
        out.extend(wanted.map(|key| Outcome::Failed(key, why.clone())));
        let searches = self.searches.drain(..);
        out.extend(searches.map(|s| Outcome::Found(s.id, Err(why.clone()))));
        self.health = match trouble {
            Trouble::Login(why) => {
                self.password = None;
                self.stop();
                Health::Login(why)
            }
            Trouble::Certificate { host, why, print } => {
                self.stop();
                Health::Certificate { host, why, print }
            }
            _ => {
                let wait = Duration::from_secs(15 * (1 << self.tries.min(6)));
                self.again = Some(Instant::now() + wait.min(Duration::from_secs(600)));
                self.tries += 1;
                Health::Offline(why)
            }
        };
        out
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
