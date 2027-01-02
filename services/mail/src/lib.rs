//! Gets mail, keeps it, and sends it, for whoever shows it. See `MAIL.md`.

mod accounts;
mod answer;
mod codec;
mod compose;
mod discover;
mod dns;
mod drafts;
mod html;
mod imap;
mod lists;
mod live;
mod mime;
mod net;
mod plain;
mod rich;
mod smtp;
mod store;
mod sync;
mod work;
mod writing;

#[cfg(test)]
mod test_server;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::apps::Badge;
use byo_kit::findable::{Findable, Item};
use byo_kit::objects::local;
use byo_kit::opening;
use byo_kit::out::{SharedOut, flag, lines, val};
use byo_kit::page::flag_if;
use byo_kit::props::{get, has, number};
use byo_kit::task::Task;
use byo_kit::{tr, trn};

use accounts::{Ask, Checked};
use drafts::Drafts;
use live::{Health, Live, Outcome};
use smtp::Failure;
use store::{Mail, Mailbox, Role, SEEN};
use work::{Event, Sending};

/// Who gets the requests
const ALL: &str = "all";

/// How many changes can be undone
const UNDOS: usize = 50;

/// Others are told about what comes by itself this often at most.
const PACE: Duration = Duration::from_millis(300);

/// How often `byo-search` is told what is new, and how many mails it gets at most, the newest
const FINDABLE: Duration = Duration::from_secs(60);
const MOST_FINDABLE: usize = 20_000;

/// What has a `task` if it takes longer
const LONG: Duration = Duration::from_secs(1);

pub enum Input {
    Commands(Vec<Command>),
    /// From the thread of an account, with the number of its worker
    Event(String, u64, Event),
    Found(u64, Option<discover::Found>),
    Checked(Box<Checked>),
    /// How far a mail is that goes out
    Going(String, u64, u64),
    Sent(String, Result<Vec<u8>, Failure>),
    End,
}

/// A request, to answer it later
#[derive(Clone)]
struct Asked {
    kind: String,
    seq: u64,
    props: Vec<Prop>,
}

/// What an answer has, or nothing if it comes later, or why there is none
type Answer = Result<Option<Vec<Prop>>, String>;

/// How a mail was before someone has changed it
struct Before {
    account: String,
    key: u32,
    folder: u32,
    flags: u8,
}

struct Step {
    /// What was done, for people
    label: String,
    before: Vec<Before>,
}

struct Searching {
    asked: Asked,
    left: usize,
    found: Vec<String>,
    problem: String,
}

struct Settings {
    /// Seconds in which one can still stop a mail
    delay: i64,
    notifies: bool,
    /// How often to look for new mail if the server doesn't tell
    every: Duration,
}

struct Mailer {
    out: SharedOut,
    root: PathBuf,
    input: Sender<Input>,
    accounts: BTreeMap<String, Live>,
    drafts: Drafts,
    sending: HashMap<String, Sending>,
    settings: Settings,
    /// What others know about accounts and folders
    told: BTreeMap<(&'static str, String), Vec<Prop>>,
    badge: Badge,
    version: u64,
    is_changed: bool,
    /// For `byo-search`, when it was told, and whether something has changed since then
    findable: Findable,
    offered: Option<Instant>,
    is_new: bool,
    undo: Vec<Step>,
    /// For requests and other things that need a number
    next: u64,
    asks: HashMap<u64, Ask>,
    /// Requests that wait for a mail
    waiting: Vec<(String, Asked)>,
    searches: HashMap<u64, Searching>,
    tasks: HashMap<String, Task>,
    /// Notifications that are shown, and the mails that they are about
    shown: BTreeMap<String, Vec<String>>,
    opener: Option<String>,
}

/// The IDs in a prop, with a line for each
fn ids(props: &[Prop]) -> Vec<String> {
    let all = get(props, "ids").or(get(props, "id")).unwrap_or_default();
    let all = all.lines().filter(|l| !l.is_empty());
    all.map(|id| local(id).to_owned()).collect()
}

/// `a1-532` is a mail of the account `a1`.
fn split(id: &str) -> Option<(&str, u32)> {
    let (account, key) = id.split_once('-')?;
    Some((account, key.parse().ok()?))
}

/// `a1-f3` is a folder of it.
fn split_folder(id: &str) -> Option<(&str, u32)> {
    let (account, key) = local(id).split_once("-f")?;
    Some((account, key.parse().ok()?))
}

fn now() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |n| n.as_secs() as i64)
}

impl Mailer {
    fn new(out: SharedOut, root: PathBuf, input: Sender<Input>) -> Self {
        let mut accounts = BTreeMap::new();
        for entry in std::fs::read_dir(&root).into_iter().flatten().flatten() {
            let path = entry.path();
            if !path.join("account.json").is_file() {
                continue;
            }
            match Mailbox::load(path) {
                Ok(mailbox) => _ = accounts.insert(mailbox.account.id.clone(), Live::new(mailbox)),
                Err(e) => tracing::error!("an account can't be read: {e}"),
            }
        }
        Self {
            findable: Findable::new(
                out.clone(),
                byo_kit::here!(),
                byo_kit::tr_later!("Mail"),
                "byo-mailbox",
            ),
            offered: None,
            is_new: true,
            out,
            drafts: Drafts::load(root.join("drafts")),
            root,
            input,
            accounts,
            sending: HashMap::new(),
            settings: Settings {
                delay: 10,
                notifies: true,
                every: Duration::from_secs(5 * 60),
            },
            told: BTreeMap::new(),
            badge: Badge::new("byo-mailbox"),
            version: 0,
            is_changed: false,
            undo: Vec::new(),
            next: 0,
            asks: HashMap::new(),
            waiting: Vec::new(),
            searches: HashMap::new(),
            tasks: HashMap::new(),
            shown: BTreeMap::new(),
            opener: None,
        }
    }

    fn start(&mut self) {
        byo_kit::formats::observe(&self.out);
        self.out.batch(|em| {
            em.upsert("mail", ALL, &[val("version", "0"), val("unread", "0")])?;
            for (key, default) in [
                ("send-delay", "10"),
                ("notify", "true"),
                ("check-every", "5"),
            ] {
                let props = [
                    val("domain", "mail"),
                    val("key", key),
                    val("default", default),
                ];
                em.upsert("setting", key, &props)?;
            }
            em.observe_many(&["opener", "vaults"])
        });
        let all: Vec<_> = self.accounts.keys().cloned().collect();
        for id in all {
            self.get_password(&id);
        }
        self.tell();
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    // What others see

    fn account_props(&self, order: usize, live: &Live) -> Vec<Prop> {
        let account = &live.mailbox.account;
        let (state, error) = match &live.health {
            Health::Starting => ("starting", String::new()),
            Health::Fine => ("ok", String::new()),
            Health::Offline(why) => ("offline", why.clone()),
            Health::Login(why) => ("login", net::Trouble::Login(why.clone()).to_string()),
            Health::Certificate { host, why, print } => {
                let trouble = net::Trouble::Certificate {
                    host: host.clone(),
                    why: why.clone(),
                    print: print.clone(),
                };
                ("certificate", trouble.to_string())
            }
            Health::Locked => ("locked", live.why()),
            Health::NoPassword => ("password", live.why()),
        };
        let mut props = vec![
            val("label", &*account.label),
            val("address", &*account.person.address),
            val("name", &*account.person.name),
            val("order", order.to_string()),
            val("state", state),
        ];
        if !error.is_empty() {
            props.push(val("error", error));
        }
        if let Health::Certificate { host, print, .. } = &live.health {
            props.extend([val("host", &**host), val("print", &**print)]);
        }
        flag_if(&mut props, "busy", live.is_busy());
        flag_if(&mut props, "unsaved", live.is_unsaved);
        props
    }

    /// How many mails a folder has, and how many of them nobody has read, by account and folder
    fn counts(live: &Live) -> HashMap<u32, (usize, usize)> {
        let mut counts: HashMap<u32, (usize, usize)> = HashMap::new();
        for mail in live.mailbox.mails().filter(|m| m.is_shown()) {
            let count = counts.entry(mail.folder).or_default();
            count.0 += 1;
            count.1 += usize::from(!mail.is(SEEN));
        }
        counts
    }

    fn objects(&self) -> (BTreeMap<(&'static str, String), Vec<Prop>>, usize) {
        let mut new = BTreeMap::new();
        let mut unread = 0;
        for (i, (id, live)) in self.accounts.iter().enumerate() {
            new.insert(("mail-account", id.clone()), self.account_props(i, live));
            let counts = Self::counts(live);
            for (order, folder) in live.mailbox.folders().iter().enumerate() {
                let (total, new_ones) = counts.get(&folder.id).copied().unwrap_or_default();
                if folder.role == Role::Inbox {
                    unread += new_ones;
                }
                let name = codec::decode_folder(&folder.name);
                let depth = folder.separator.map_or(0, |s| name.matches(s).count());
                let mut props = vec![
                    val("account", &**id),
                    val("label", folder.shown()),
                    val("order", order.to_string()),
                    val("depth", depth.to_string()),
                    val("total", total.to_string()),
                    val("unread", new_ones.to_string()),
                ];
                if folder.role != Role::None {
                    props.push(val("role", folder.role.name()));
                }
                flag_if(&mut props, "shelf", folder.is_shelf);
                new.insert(("mail-folder", format!("{id}-f{}", folder.id)), props);
            }
        }
        (new, unread)
    }

    /// Something is different. Whoever shows it asks again.
    fn tell(&mut self) {
        self.is_changed = false;
        self.is_new = true;
        let (new, unread) = self.objects();
        self.version += 1;
        let props = [
            val("version", self.version.to_string()),
            val("unread", unread.to_string()),
        ];
        self.out.batch(|em| {
            for ((kind, id), props) in &new {
                if self.told.get(&(*kind, id.clone())) != Some(props) {
                    em.upsert(kind, id, props)?;
                }
            }
            for (kind, id) in self.told.keys().filter(|k| !new.contains_key(*k)) {
                em.destroy(kind, id)?;
            }
            em.patch("mail", ALL, &props)
        });
        self.badge.tell(unread, &self.out);
        self.told = new;
        self.forget_old_news();
    }

    /// Tell `byo-search` what there is, from time to time. Returns how long until then.
    fn offer(&mut self) -> Duration {
        let wait = self
            .offered
            .map_or(Duration::ZERO, |at| FINDABLE.saturating_sub(at.elapsed()));
        if !self.is_new || !wait.is_zero() {
            return if self.is_new { wait } else { Duration::MAX };
        }
        (self.offered, self.is_new) = (Some(Instant::now()), false);
        let mut all = Vec::new();
        for (account, live) in &self.accounts {
            let is_wanted = |m: &&Mail| {
                let role = live.mailbox.role_of(m);
                m.is_shown() && !matches!(role, Role::Junk | Role::Trash | Role::Drafts)
            };
            all.extend(live.mailbox.mails().filter(is_wanted).map(|m| (account, m)));
        }
        all.sort_by_key(|(_, m)| std::cmp::Reverse(m.date));
        all.truncate(MOST_FINDABLE);
        let person = |p: &mime::Person| format!("{} {}", p.name, p.address);
        let item = |(account, m): (&String, &Mail)| {
            let key = format!("{account}-{}", m.key);
            let people: Vec<String> = std::iter::once(&m.from).chain(&m.to).map(person).collect();
            Item {
                kind: "mail",
                title: if m.subject.is_empty() {
                    tr!("(No Subject)").into()
                } else {
                    m.subject.clone()
                },
                people: people.join("\n"),
                date: Some(m.date),
                text: m.snippet.clone(),
                uri: format!("byo-mail:message/{key}"),
                key,
            }
        };
        let items: Vec<Item> = all.into_iter().map(item).collect();
        self.findable.set(items);
        Duration::MAX
    }

    fn mail(&self, id: &str) -> Option<(&Live, &Mail)> {
        let (account, key) = split(id)?;
        let live = self.accounts.get(account)?;
        Some((live, live.mailbox.mail(key)?))
    }

    // Requests

    fn request(&mut self, asked: &Asked) -> Answer {
        let props = &asked.props;
        match &*asked.kind {
            "list" => self.list(props).map(Some),
            "summaries" => Ok(Some(self.summaries(props))),
            "thread" => self.thread(props).map(Some),
            "message" => self.message(asked),
            "attachment" => self.attachment(asked),
            "mark" => self.mark(props).map(Some),
            "move" => self.move_to(props).map(Some),
            "delete" => self.delete(props).map(Some),
            "empty" => self.empty(props).map(Some),
            "undo" => self.take_back().map(Some),
            "search" => self.search(asked),
            "sync" => Ok(Some(self.refresh(props))),
            "drafts" => Ok(Some(self.list_drafts())),
            "draft" => self.draft(props).map(Some),
            "begin" => self.begin(asked),
            "put-draft" => self.put_draft(props).map(Some),
            "remove-draft" => self.remove_draft(props).map(Some),
            "attach" => self.attach(props).map(Some),
            "detach" => self.detach(props).map(Some),
            "send" => self.send(props).map(Some),
            "unsend" => self.unsend(props).map(Some),
            "find-settings" => self.find_settings(asked),
            "account" => self.account(props).map(Some),
            "add-account" | "change-account" => self.put_account(asked),
            "remove-account" => self.remove_account(props).map(Some),
            "set-password" => self.set_password(asked),
            "unlock" => self.unlock(asked),
            _ => Err("unhandled".into()),
        }
    }

    /// Do what someone asks for, and answer at once if that is possible.
    fn ask(&mut self, asked: Asked) {
        match self.request(&asked) {
            Ok(Some(answer)) => self.answer(&asked, &answer),
            Ok(None) => {}
            Err(why) => self.answer(&asked, &[val("error", why)]),
        }
    }

    fn answer(&self, asked: &Asked, props: &[Prop]) {
        self.out
            .batch(|em| em.response(&asked.kind, asked.seq, props));
    }

    /// Something that was waited for is there, or won't come.
    fn mail_came(&mut self, id: &str, why_not: Option<&str>) {
        let (ready, rest) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|(wanted, _)| wanted == id);
        self.waiting = rest;
        let ready: Vec<(String, Asked)> = ready;
        for (_, asked) in ready {
            match why_not {
                Some(why) => self.answer(&asked, &[val("error", why)]),
                None => self.ask(asked),
            }
        }
        self.end_task(&format!("get-{id}"));
    }

    // Tasks

    fn progress(&mut self, id: &str, title: &str, done: u64, total: u64) {
        let new = || {
            let props = [
                val("title", title),
                val("unit", "bytes"),
                val("app-id", APP),
                val("can", "cancel"),
            ];
            Task::new(id).with(props).after(LONG)
        };
        let task = self.tasks.entry(id.to_owned()).or_insert_with(new);
        self.out.page(|page| task.at(done, total, page));
    }

    fn end_task(&mut self, id: &str) {
        if let Some(mut task) = self.tasks.remove(id) {
            self.out.page(|page| task.end(page));
        }
    }

    fn cancel(&mut self, task: &str) {
        if let Some(draft) = task.strip_prefix("send-") {
            if let Some(sending) = self.sending.get_mut(draft) {
                sending.is_cancelled = true;
                sending.stopper.stop();
            }
        } else if let Some(id) = task.strip_prefix("get-")
            && let Some((account, key)) = split(id)
            && let Some(live) = self.accounts.get_mut(account)
        {
            live.cancel(key);
        }
    }

    // Accounts at work

    fn event(&mut self, id: &str, run: u64, event: Event) {
        let Some(live) = self.accounts.get_mut(id).filter(|l| l.run == run) else {
            return;
        };
        self.is_changed |= !matches!(event, Event::Coming(..));
        let outcomes = live.event(event);
        self.outcomes(id, outcomes);
    }

    fn outcomes(&mut self, account: &str, all: Vec<Outcome>) {
        for outcome in all {
            match outcome {
                Outcome::Arrived(key) => self.mail_came(&format!("{account}-{key}"), None),
                Outcome::Failed(key, why) => {
                    self.mail_came(&format!("{account}-{key}"), Some(&why));
                }
                Outcome::Coming(key, done, total) => {
                    let id = format!("{account}-{key}");
                    let subject = self.mail(&id).map(|(_, m)| m.subject.clone());
                    let subject = subject.unwrap_or_default();
                    let title = tr!("Downloading “{subject}”", subject);
                    self.progress(&format!("get-{id}"), &title, done, total);
                }
                Outcome::Found(search, result) => {
                    let keys = result.map(|keys| {
                        let ids = keys.iter().map(|k| format!("{account}-{k}"));
                        ids.collect()
                    });
                    self.found(search, keys);
                }
                Outcome::Kept(draft, result) => self.kept(&draft, result),
                Outcome::Undone(why) => {
                    self.complain(tr!("A change couldn’t be made on the server"), &why)
                }
                Outcome::Read(_) => {}
            }
        }
    }

    /// Give everyone something to do.
    fn pump(&mut self) {
        let all: Vec<_> = self.accounts.keys().cloned().collect();
        for id in all {
            let Some(live) = self.accounts.get_mut(&id) else {
                continue;
            };
            let outcomes = live.pump(Instant::now(), self.settings.every, now());
            let news = live.take_news();
            self.outcomes(&id, outcomes);
            self.announce(&id, &news);
        }
    }

    // Notifications

    fn announce(&mut self, account: &str, news: &[u32]) {
        let ids = news.iter().map(|k| format!("{account}-{k}"));
        // Someone may have read them elsewhere already.
        let is_new = |id: &String| {
            let mail = self.mail(id);
            mail.is_some_and(|(_, m)| m.is_shown() && !m.is(SEEN))
        };
        let ids: Vec<_> = ids.filter(is_new).collect();
        if ids.is_empty() || !self.settings.notifies {
            return;
        }
        if ids.len() > 3 {
            let label = self.accounts.get(account);
            let label = label.map_or("", |l| &*l.mailbox.account.label);
            let mut props = notification(
                &trn!("{count} new message", "{count} new messages", ids.len()),
                label,
            );
            props.push(flag("default"));
            let id = format!("news-{account}");
            self.out.batch(|em| em.upsert("notification", &id, &props));
            self.shown.insert(id, ids);
            return;
        }
        for id in ids {
            let Some((_, mail)) = self.mail(&id) else {
                continue;
            };
            let body = match mail.snippet.is_empty() {
                true => mail.subject.clone(),
                false => format!("{}\n{}", mail.subject, mail.snippet),
            };
            let mut props = notification(mail.from.title(), &body);
            props.push(flag("default"));
            let name = format!("new-{id}");
            self.out.batch(|em| {
                em.upsert_with("notification", &name, &props, |em| {
                    em.upsert(
                        "action",
                        &format!("archive-{id}"),
                        &[val("label", tr!("Archive"))],
                    )?;
                    em.upsert(
                        "action",
                        &format!("reply-{id}"),
                        &[val("label", tr!("Reply"))],
                    )
                })
            });
            self.shown.insert(name, vec![id]);
        }
    }

    /// Something went wrong, and nobody may be looking.
    fn complain(&mut self, summary: &str, body: &str) {
        let id = format!("problem-{}", self.number());
        let mut props = notification(summary, body);
        props.push(flag("default"));
        self.out.batch(|em| em.upsert("notification", &id, &props));
        self.shown.insert(id, Vec::new());
    }

    /// Take back notifications about mails that someone has read by now.
    fn forget_old_news(&mut self) {
        let is_old = |ids: &Vec<String>| {
            let is_new = |id: &String| {
                let mail = self.mail(id);
                mail.is_some_and(|(live, m)| {
                    m.is_shown() && !m.is(SEEN) && live.mailbox.role_of(m) == Role::Inbox
                })
            };
            !ids.is_empty() && !ids.iter().any(is_new)
        };
        let old = self.shown.iter().filter(|(_, ids)| is_old(ids));
        let old: Vec<_> = old.map(|(name, _)| name.clone()).collect();
        for name in old {
            self.take_down(&name);
        }
    }

    fn take_down(&mut self, name: &str) {
        if self.shown.remove(name).is_some() {
            self.out.batch(|em| em.destroy("notification", name));
        }
    }

    /// `by` is the event that asks for it.
    fn open(&mut self, url: &str, by: &[Prop]) {
        let seq = self.number();
        let mut props = vec![val("url", url)];
        props.extend(opening::asked_by(by));
        if let Some(opener) = &self.opener {
            self.out.batch(|em| em.request("open", seq, opener, &props));
        }
    }

    /// Someone has clicked on a notification, or closed it.
    fn noticed(&mut self, kind: &str, id: &str, props: &[Prop]) {
        if kind == "activate" {
            if let Some(mail) = id.strip_prefix("new-") {
                self.open(&format!("byo-mail:message/{mail}"), props);
            } else if let Some(mail) = id.strip_prefix("reply-") {
                self.open(&format!("byo-mail:reply/{mail}"), props);
            } else if let Some(mail) = id.strip_prefix("archive-") {
                let props = [val("ids", mail), val("role", "archive")];
                if let Err(why) = self.move_to(&props) {
                    self.complain(tr!("The message couldn’t be archived"), &why);
                }
            } else if id.starts_with("problem-") {
                self.open("byo-mail:outbox", props);
            } else {
                self.open("byo-mail:inbox", props);
            }
        }
        let mail = ["new-", "reply-", "archive-"]
            .iter()
            .find_map(|start| id.strip_prefix(start));
        match mail {
            Some(mail) => self.take_down(&format!("new-{mail}")),
            None => self.take_down(id),
        }
    }

    // What comes in

    fn set(&mut self, key: &str, props: &[Prop]) {
        let value = number(props, "value");
        match key {
            "send-delay" => self.settings.delay = value.unwrap_or(10.0).clamp(0.0, 600.0) as i64,
            "notify" => self.settings.notifies = get(props, "value") != Some("false"),
            "check-every" => {
                let minutes = value.unwrap_or(5.0).clamp(1.0, 1440.0);
                self.settings.every = Duration::from_secs((minutes * 60.0) as u64);
            }
            _ => {}
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| &**t).unwrap_or_default();
                if self.findable.answer(kind.as_str(), seq, target, &props) {
                    return;
                }
                let asked = Asked {
                    kind: kind.as_str().to_owned(),
                    seq,
                    props,
                };
                match targets.first().is_some_and(|t| local(t) == ALL) {
                    true => self.ask(asked),
                    false => self.answer(&asked, &[val("error", "unhandled")]),
                }
            }
            Command::Response { seq, props, .. } => {
                if let Some(ask) = self.asks.remove(&seq) {
                    self.answered(ask, &props);
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let kind = kind.as_str();
                self.out
                    .batch(|em| em.ack(kind, seq, &[val("handled", "true")]));
                match kind {
                    "change" => self.set(&id, &props),
                    "cancel" => self.cancel(&id),
                    "activate" | "close" => self.noticed(kind, &id, &props),
                    _ => {}
                }
            }
            Command::Upsert { kind, id, props } => match &*kind {
                "opener" => self.opener = Some(id.to_string()),
                "vaults" => self.vaults_changed(&props),
                _ => {}
            },
            Command::Patch { kind, props, .. } if &*kind == "vaults" => self.vaults_changed(&props),
            Command::Destroy { kind, .. } if &*kind == "opener" => self.opener = None,
            _ => {}
        }
    }

    /// The passwords have changed, or are unlocked now.
    pub fn vaults_changed(&mut self, props: &[Prop]) {
        if !has(props, "version") {
            return;
        }
        let is_waiting = |l: &&Live| matches!(l.health, Health::Locked | Health::NoPassword);
        let all = self.accounts.values().filter(is_waiting);
        let all: Vec<_> = all.map(|l| l.mailbox.account.id.clone()).collect();
        for id in all {
            self.get_password(&id);
        }
    }

    /// Something other than a command
    fn take(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => {
                // The names of folders, and what is wrong
                if byo_kit::formats::is_new(&commands) {
                    self.tell();
                }
                commands.into_iter().for_each(|c| self.command(c));
            }
            Input::Event(id, run, event) => self.event(&id, run, event),
            Input::Found(seq, found) => self.settings_found(seq, found),
            Input::Checked(checked) => self.checked(*checked),
            Input::Going(draft, done, total) => {
                let subject = self.drafts.get(&draft).map(|d| d.subject.clone());
                let subject = subject.unwrap_or_default();
                let title = tr!("Sending “{subject}”", subject);
                self.progress(&format!("send-{draft}"), &title, done, total);
            }
            Input::Sent(draft, result) => self.sent(&draft, result),
            Input::End => {}
        }
    }

    /// Do what is due. Returns when to look again at the latest.
    fn tick(&mut self) -> Duration {
        let next = self.send_due(now());
        self.pump();
        let mut wait = Duration::from_secs(30);
        if let Some(at) = next {
            wait = wait.min(Duration::from_secs((at - now()).max(0) as u64 + 1));
        }
        let again = self.accounts.values().filter_map(Live::next_time);
        for at in again {
            let left = at.saturating_duration_since(Instant::now());
            wait = wait.min(left + Duration::from_millis(50));
        }
        wait
    }

    fn wake(&mut self) {
        self.accounts.values_mut().for_each(Live::wake);
    }
}

const APP: &str = "org.byo.Mail";

fn notification(summary: &str, body: &str) -> Vec<Prop> {
    vec![
        val("app", tr!("Mail")),
        val("app-id", APP),
        val("summary", codec::line(summary, 200)),
        val("body", body),
        val("category", "email.arrived"),
    ]
}

fn folder() -> PathBuf {
    byo_kit::folders::data().join("byo-os/mail")
}

pub fn run(io: Io, _: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let root = folder();
    if let Err(e) = std::fs::create_dir_all(&root) {
        tracing::error!("{} can't be made: {e}", root.display());
    }
    // Nobody else on this computer should be able to look into it.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700));
    }
    let mut mailer = Mailer::new(SharedOut::new(io.output), root, sender.clone());
    mailer.start();
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)))
        });
        let _ = sender.send(Input::End);
    });
    let mut told = Instant::now();
    let (mut clock, mut watch) = (SystemTime::now(), Instant::now());
    loop {
        let mut wait = mailer.tick();
        wait = wait.min(mailer.offer());
        if mailer.is_changed {
            wait = wait.min(PACE.saturating_sub(told.elapsed()));
        }
        let mut input = inputs.recv_timeout(wait);
        loop {
            match input {
                Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return 0,
                Ok(input) => mailer.take(input),
                Err(RecvTimeoutError::Timeout) => break,
            }
            input = inputs.try_recv().map_err(|_| RecvTimeoutError::Timeout);
        }
        if mailer.is_changed && told.elapsed() >= PACE {
            mailer.tell();
            told = Instant::now();
        }
        // The computer was asleep if more time has gone by than here, and someone may have carried it elsewhere.
        let slept = clock.elapsed().unwrap_or_default();
        if slept > watch.elapsed() + Duration::from_secs(20) || slept > Duration::from_secs(120) {
            mailer.wake();
        }
        (clock, watch) = (SystemTime::now(), Instant::now());
    }
}

/// Where the threads send what they have found
fn teller(input: &Sender<Input>, id: &str, run: u64) -> work::Tell {
    let input = std::sync::Mutex::new(input.clone());
    let id = id.to_owned();
    Arc::new(move |event| {
        if let Ok(input) = input.lock() {
            let _ = input.send(Input::Event(id.clone(), run, event));
        }
    })
}

#[cfg(test)]
mod tests;
