//! Reading and writing mail.
//!
//! `byo-mail` gets it, keeps it and sends it, see `services/mail/MAIL.md`. This shows it. What others have written is
//! only ever shown by a `web-view` without scripts and without a network, or as text.

mod compose;
mod draw;
mod fitting;
mod letter;
mod settings;
mod setup;
mod words;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::ranges;
use byo_kit::routes;
use byo_kit::settings::{Heard, Settings};
use byo_kit::{tr, trn};
use jiff::Zoned;

use compose::Composer;
use setup::Setup;
use words::{Line, Link};

const APP: &str = "org.byo.Mail";

/// What others can go on with here: a message, by its `Message-ID`. Also in our `.desktop` file
const MESSAGE: &str = "org.byo.Mail.message";
const FILES: &str = "text/uri-list";
/// Mails that are dragged to a folder. Only this app understands it.
const MAILS: &str = "application/x-byo-mail";

/// How long one can take something back with the button for that
const TOAST: Duration = Duration::from_secs(8);

/// The service should be there after that.
const PATIENCE: Duration = Duration::from_secs(5);

/// Lines of the list that aren't seen any more are forgotten if there are more than that.
const LINES: usize = 3000;

#[derive(Debug, Clone, Default, PartialEq)]
struct Account {
    id: String,
    label: String,
    address: String,
    order: f64,
    state: String,
    error: String,
    /// The certificate that nobody trusts, with the server that has it
    host: String,
    print: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Folder {
    id: String,
    account: String,
    label: String,
    role: String,
    order: f64,
    depth: usize,
    unread: usize,
    total: usize,
    is_shelf: bool,
}

/// What is chosen at the left
#[derive(Debug, Clone, PartialEq)]
enum Place {
    /// The inboxes of all accounts
    Inbox,
    Flagged,
    Folder(String),
    Drafts,
    /// What is on its way, or couldn't be sent
    Outbox,
}

/// One at the left
#[derive(Debug, Clone, PartialEq)]
enum Side {
    /// An account
    Heading(String),
    Place(Place),
}

/// What is shown if there isn't enough space for everything
#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Places,
    List,
    Mail,
}

/// Something that came with a mail
#[derive(Debug, Clone, PartialEq)]
struct Attached {
    name: String,
    size: u64,
    /// It could start a program, so it is only saved.
    is_risky: bool,
    is_inline: bool,
}

/// The mail that is shown
#[derive(Debug, Clone, Default, PartialEq)]
struct Open {
    id: String,
    /// What it is called on all devices
    message_id: String,
    /// Counts them, so that each has a page of its own
    number: u64,
    is_there: bool,
    error: String,
    subject: String,
    from: String,
    name: String,
    address: String,
    to: Vec<String>,
    cc: Vec<String>,
    date: i64,
    text: String,
    html: Option<String>,
    links: Vec<Link>,
    warnings: Vec<String>,
    files: Vec<Attached>,
    is_encrypted: bool,
    /// Pictures of websites that aren't shown
    blocked: usize,
    shows_pictures: bool,
    /// Nobody should load its pictures without being asked, whatever the settings say.
    is_dubious: bool,
    /// Someone wants to see the text and not the page.
    is_plain: bool,
    has_details: bool,
}

/// A question in front of everything else
#[derive(Debug, Clone, PartialEq)]
enum Sheet {
    /// Where does this link go?
    Link(String),
    /// Delete these for good, as the props for that say
    Forever(Vec<Prop>, String),
}

/// What was done, and can be taken back for a moment
struct Toast {
    text: String,
    /// The draft that is about to be sent, or nothing if it is about the last change
    draft: Option<String>,
    until: Instant,
}

/// What someone wants from outside of our windows
enum Wish {
    /// Open an address, or something of ours
    Open(String),
    /// Send what another app shares
    Share(Vec<Prop>),
    /// Show the message with this `Message-ID`, which was open on another device
    Continue(String),
}

struct Drag {
    id: String,
    mails: Vec<String>,
}

/// What has happened to messages
#[derive(Debug, Clone, Copy, PartialEq)]
enum Done {
    Deleted,
    Archived,
    Moved,
    Junk,
    Inbox,
}

impl Done {
    fn said(self, count: usize) -> String {
        match self {
            Self::Deleted => trn!("Deleted {count} message", "Deleted {count} messages", count),
            Self::Archived => trn!(
                "Archived {count} message",
                "Archived {count} messages",
                count
            ),
            Self::Moved => trn!("Moved {count} message", "Moved {count} messages", count),
            Self::Junk => trn!(
                "Moved {count} message to Junk",
                "Moved {count} messages to Junk",
                count
            ),
            Self::Inbox => trn!(
                "Moved {count} message to Inbox",
                "Moved {count} messages to Inbox",
                count
            ),
        }
    }
}

/// What was asked for
enum Asked {
    List,
    /// The message that was open on another device
    Continue,
    Summaries,
    Drafts,
    Thread(String),
    Message(String),
    /// What the servers have found
    Search(u64),
    /// A change, and what to say when it is done
    Change(Done),
    Undo,
    /// A file to open
    File,
    Saved,
    Open,
    /// A summary, which the writing tools show by themselves
    Summary,
    /// A new draft, and the files that it gets
    Begin(Vec<String>),
    /// One that is opened again
    Draft(String),
    PutDraft(u64),
    Attach(u64),
    /// Which files a draft has, after something went wrong
    Files(u64),
    Sent(u64),
    Unsent,
    /// People for a field: the window, and which question it was
    Complete(u64, u64, &'static str),
    /// What was dropped into the window of a draft: which one, and by whom
    Dropped(u64, String),
    Setup(u64, setup::Asked),
    Other,
}

struct Mail {
    out: SharedOut,
    settings: Settings,
    client: String,
    now: Zoned,
    is_open: bool,
    is_full: bool,
    width: f64,
    /// The service, once it is there, and the version of what it knows
    service: Option<(String, String)>,
    contacts: Option<String>,
    opener: Option<String>,
    /// What can summarize mails, if someone has turned that on
    writing: Option<String>,
    tree: ObjectTree,
    accounts: Vec<Account>,
    folders: Vec<Folder>,
    place: Place,
    step: Step,
    /// What is searched for
    text: String,
    /// What the servers have found is in the list, or is looked for
    finds: Finds,
    is_threaded: bool,
    only_unread: bool,
    ids: Vec<String>,
    counts: Vec<usize>,
    unread: Vec<bool>,
    is_loaded: bool,
    lines: HashMap<String, Line>,
    /// Those that were asked for since something has changed
    fresh: HashSet<String>,
    drafts: Vec<(String, Line)>,
    chosen: Vec<String>,
    open: Option<Open>,
    thread: Vec<String>,
    /// Without the engine, there is only text.
    has_engine: bool,
    /// The link that someone was asked about, so that it doesn't come again at once
    last_link: Option<usize>,
    composers: BTreeMap<u64, Composer>,
    setup: Option<Setup>,
    sheet: Option<Sheet>,
    /// A sheet that is about to be shown, or to show something else
    fitting: Option<fitting::Fitting>,
    toast: Option<Toast>,
    drag: Option<Drag>,
    over: Option<usize>,
    action: Option<&'static str>,
    /// What a file dialog is about: which file, or all of them
    saving: Option<usize>,
    finder: u64,
    side_range: (usize, usize),
    range: (usize, usize),
    asked: HashMap<u64, Asked>,
    next: u64,
    /// The last question for the list. Answers to older ones don't matter any more.
    latest: u64,
    /// What to do once the service is there
    wishes: Vec<Wish>,
    /// Drafts that were open before a crash
    kept: Vec<Vec<Prop>>,
    started: Instant,
    drawn: draw::Drawn,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Finds {
    /// Only what is here
    Here,
    Asking,
    Server,
}

fn index_of(id: &str, start: &str) -> Option<usize> {
    let id = bare(id).strip_prefix(start)?;
    id.split('-').next()?.parse().ok()
}

fn bare(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

impl Mail {
    fn new(out: SharedOut, client: String, now: Zoned) -> Self {
        out.batch(|em| {
            em.observe_many(&["mail", "mail-account", "mail-folder", "contacts", "opener"])?;
            em.observe_many(&["writing-tools"])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        byo_kit::formats::observe(&out);
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Mail"),
            &settings::CARDS,
        );
        settings.start(&out);
        Self {
            out,
            settings,
            client,
            now,
            is_open: false,
            is_full: false,
            width: 0.0,
            service: None,
            contacts: None,
            opener: None,
            writing: None,
            tree: ObjectTree::new(),
            accounts: Vec::new(),
            folders: Vec::new(),
            place: Place::Inbox,
            step: Step::List,
            text: String::new(),
            finds: Finds::Here,
            is_threaded: true,
            only_unread: false,
            ids: Vec::new(),
            counts: Vec::new(),
            unread: Vec::new(),
            is_loaded: false,
            lines: HashMap::new(),
            fresh: HashSet::new(),
            drafts: Vec::new(),
            chosen: Vec::new(),
            open: None,
            thread: Vec::new(),
            has_engine: true,
            last_link: None,
            composers: BTreeMap::new(),
            setup: None,
            sheet: None,
            fitting: None,
            toast: None,
            drag: None,
            over: None,
            action: None,
            saving: None,
            finder: 0,
            side_range: (0, 0),
            range: (0, 0),
            asked: HashMap::new(),
            next: 0,
            latest: 0,
            wishes: Vec::new(),
            kept: Vec::new(),
            started: Instant::now(),
            drawn: draw::Drawn::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    /// How others call something of ours
    fn global(&self, id: &str) -> String {
        format!("{}:{id}", self.client)
    }

    fn show(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.load();
        self.draw();
        self.welcome();
    }

    /// Without an account, there is nothing else to do.
    fn welcome(&mut self) {
        if self.is_open
            && self.service.is_some()
            && self.accounts.is_empty()
            && self.setup.is_none()
        {
            self.set_up(None);
        }
    }

    /// They aren't needed any more once the last window is closed.
    fn close_settings(&mut self) {
        if !self.is_open && self.composers.is_empty() {
            self.settings.close(&self.out);
        }
    }

    fn close(&mut self) {
        if self.setup.is_some() {
            self.end_setup();
        }
        self.end_sheet();
        self.is_open = false;
        self.close_settings();
        let mut drawn = std::mem::take(&mut self.drawn);
        self.page(|page| {
            drawn.doing.end(page);
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        self.want_lines();
        let mut page = Page::new(());
        // It is only away while someone looks at the rest.
        let mut drawn = std::mem::take(&mut self.drawn);
        drawn.update(self, &mut page);
        self.drawn = drawn;
        page.send(&self.out);
    }

    fn tell(&self, summary: &str, body: &str) {
        let body = match body {
            // Nobody has answered.
            "unhandled" => tr!("The mail service isn’t running, or Mail isn’t allowed to use it."),
            body => body,
        };
        let note = [
            val("app", tr!("Mail")),
            val("app-id", APP),
            val("summary", summary),
            val("body", body),
            flag("transient"),
        ];
        self.page(|page| page.put("notification", "note", &note));
    }

    // -- What there is ----------------------------------------------------------

    fn folder(&self, id: &str) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }

    fn account(&self, id: &str) -> Option<&Account> {
        self.accounts.iter().find(|a| a.id == id)
    }

    fn sides(&self) -> Vec<Side> {
        let mut all = vec![Side::Place(Place::Inbox), Side::Place(Place::Flagged)];
        all.push(Side::Place(Place::Drafts));
        if self.place == Place::Outbox || self.outbox().next().is_some() {
            all.push(Side::Place(Place::Outbox));
        }
        for account in &self.accounts {
            all.push(Side::Heading(account.id.clone()));
            let folders = self.folders.iter().filter(|f| f.account == account.id);
            all.extend(folders.map(|f| Side::Place(Place::Folder(f.id.clone()))));
        }
        all
    }

    fn outbox(&self) -> impl Iterator<Item = &(String, Line)> {
        self.drafts.iter().filter(|(_, l)| l.state != "draft")
    }

    /// Whether the list has drafts, and not mails
    fn has_drafts(&self) -> bool {
        matches!(self.place, Place::Drafts | Place::Outbox)
    }

    /// What the folder is for that is shown
    fn role(&self) -> &str {
        match &self.place {
            Place::Inbox => "inbox",
            Place::Folder(id) => self.folder(id).map_or("", |f| &f.role),
            _ => "",
        }
    }

    fn line(&self, id: &str) -> Option<&Line> {
        if id.starts_with('d') {
            return self.drafts.iter().find(|(d, _)| d == id).map(|(_, l)| l);
        }
        self.lines.get(id)
    }

    fn is_unread(&self, row: usize) -> bool {
        let id = self.ids.get(row);
        let line = id.and_then(|id| self.line(id)).is_some_and(|l| l.is_unread);
        self.unread.get(row).copied().unwrap_or(line)
    }

    /// The rows of those that are chosen
    fn at(&self) -> Vec<usize> {
        let rows = self.ids.iter().enumerate();
        let rows = rows.filter(|(_, id)| self.chosen.contains(id));
        rows.map(|(i, _)| i).collect()
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    /// There isn't space for the folders next to the rest.
    fn is_stepping(&self) -> bool {
        self.width > 0.0 && self.width < draw::WIDE
    }

    /// The account of what is chosen, if all is of the same
    fn chosen_account(&self) -> Option<&str> {
        let account = |id: &String| id.split_once('-').map(|(a, _)| a.to_owned());
        let first = account(self.chosen.first()?)?;
        let is_same = self
            .chosen
            .iter()
            .all(|id| account(id).as_ref() == Some(&first));
        let account = self.accounts.iter().find(|a| is_same && a.id == first)?;
        Some(&account.id)
    }

    /// Folders that what is chosen could be moved to
    fn targets(&self) -> Vec<&Folder> {
        let account = self.chosen_account();
        let is_it = |f: &&Folder| Some(&*f.account) == account && !f.is_shelf;
        self.folders.iter().filter(is_it).collect()
    }

    // -- The service ------------------------------------------------------------

    fn ask_who(&mut self, who: &str, kind: &str, props: &[Prop], asked: Asked) -> u64 {
        self.next += 1;
        self.asked.insert(self.next, asked);
        let seq = self.next;
        self.out.batch(|em| em.request(kind, seq, who, props));
        seq
    }

    fn ask(&mut self, kind: &str, props: &[Prop], asked: Asked) -> u64 {
        match self.service.clone() {
            Some((service, _)) => self.ask_who(&service, kind, props, asked),
            None => 0,
        }
    }

    /// Ask for the list anew.
    fn load(&mut self) {
        self.ask("drafts", &[], Asked::Drafts);
        if self.has_drafts() {
            return;
        }
        // What the servers have found stays until someone looks for something else.
        if self.finds != Finds::Here {
            return;
        }
        let mut props = vec![match &self.place {
            Place::Folder(id) => val("folder", &**id),
            Place::Flagged => val("view", "flagged"),
            _ => val("view", "inbox"),
        }];
        if !self.text.is_empty() {
            props.push(val("text", &*self.text));
        }
        if self.is_threaded {
            props.push(flag("threads"));
        }
        if self.only_unread {
            props.push(flag("unread"));
        }
        self.latest = self.ask("list", &props, Asked::List);
    }

    /// Ask for the lines that can be seen, and aren't known, or not as they are now.
    fn want_lines(&mut self) {
        if self.has_drafts() {
            return;
        }
        let end = self.range.1.min(self.ids.len());
        let shown = self.ids[self.range.0.min(end)..end].iter();
        let wanted = shown
            .chain(&self.thread)
            .filter(|id| !self.fresh.contains(*id));
        let wanted: Vec<_> = wanted.cloned().collect();
        if wanted.is_empty() || self.service.is_none() {
            return;
        }
        self.ask(
            "summaries",
            &[val("ids", wanted.join("\n"))],
            Asked::Summaries,
        );
        if self.lines.len() > LINES {
            let kept: HashSet<_> = self.ids[self.range.0.min(end)..end]
                .iter()
                .chain(&self.thread)
                .collect();
            self.lines.retain(|id, _| kept.contains(id));
            self.fresh.retain(|id| kept.contains(id));
        }
        self.fresh.extend(wanted);
    }

    fn show_ids(&mut self, props: &[Prop]) {
        let read = |name: &str| words::split(props, name);
        self.ids = read("ids");
        self.counts = read("counts")
            .iter()
            .map(|c| c.parse().unwrap_or(1))
            .collect();
        self.unread = match get(props, "unread") {
            Some(text) if !self.ids.is_empty() => text.split('\n').map(|u| u == "yes").collect(),
            _ => Vec::new(),
        };
        self.is_loaded = true;
        // The mail that is open stays, even if it is somewhere else now, such as after a filter.
        let ids: HashSet<_> = self.ids.iter().collect();
        self.chosen.retain(|id| ids.contains(id));
    }

    /// Look at what the service says about accounts and folders.
    fn learn(&mut self) {
        let first =
            |tree: &ObjectTree, kind: &str| tree.objects_of_type(kind).pop().map(|o| o.id.clone());
        self.opener = first(&self.tree, "opener");
        self.contacts = first(&self.tree, "contacts");
        let writing = self.tree.objects_of_type("writing-tools").into_iter();
        let mut writing = writing.filter(|o| o.props.contains_key("available"));
        self.writing = writing.next().map(|o| o.id.clone());
        let service = self.tree.objects_of_type("mail").pop();
        let service = service.map(|s| (s.id.clone(), text(s, "version").to_owned()));
        let accounts = self.tree.objects_of_type("mail-account").into_iter();
        let accounts = accounts.map(|a| Account {
            id: bare(&a.id).to_owned(),
            label: text(a, "label").to_owned(),
            address: text(a, "address").to_owned(),
            order: text(a, "order").parse().unwrap_or(0.0),
            state: text(a, "state").to_owned(),
            error: text(a, "error").to_owned(),
            host: text(a, "host").to_owned(),
            print: text(a, "print").to_owned(),
        });
        let accounts: Vec<_> = accounts.collect();
        let is_ok = |all: &[Account], id: &str| all.iter().any(|a| a.id == id && a.state == "ok");
        // What couldn't be read without a password can be now.
        let broken = self.open.as_ref().filter(|o| !o.error.is_empty());
        let again = broken.map(|o| o.id.clone()).filter(|id| {
            let account = id.split('-').next().unwrap_or_default();
            is_ok(&accounts, account) && !is_ok(&self.accounts, account)
        });
        self.accounts = accounts;
        self.accounts.sort_by(|a, b| a.order.total_cmp(&b.order));
        let folders = self.tree.objects_of_type("mail-folder").into_iter();
        let count = |o: &Object, name: &str| text(o, name).parse().unwrap_or(0);
        let folders = folders.map(|f| Folder {
            id: bare(&f.id).to_owned(),
            account: text(f, "account").to_owned(),
            label: text(f, "label").to_owned(),
            role: text(f, "role").to_owned(),
            order: text(f, "order").parse().unwrap_or(0.0),
            depth: count(f, "depth"),
            unread: count(f, "unread"),
            total: count(f, "total"),
            is_shelf: is(f, "shelf"),
        });
        self.folders = folders.collect();
        self.folders.sort_by(|a, b| a.order.total_cmp(&b.order));
        if let Place::Folder(id) = &self.place
            && self.folder(id).is_none()
        {
            self.place = Place::Inbox;
            self.is_loaded = false;
        }
        if let Some(id) = again {
            self.look_at(&id);
        }
        self.need_no_setup();
        if service != self.service {
            let is_first = self.service.is_none();
            self.service = service;
            self.fresh.clear();
            if self.is_open {
                self.load();
                self.load_thread();
            }
            if is_first && self.service.is_some() {
                self.fulfil();
                self.welcome();
            }
        }
        self.draw();
        self.draw_composers();
    }

    /// Do what someone wanted before the service was there.
    fn fulfil(&mut self) {
        for wish in std::mem::take(&mut self.wishes) {
            match wish {
                Wish::Open(url) => self.open_url(&url),
                Wish::Share(props) => self.receive(&props),
                Wish::Continue(id) => self.go_on_with(id),
            }
        }
        let drafts = self.kept.iter().filter_map(|p| get(p, "draft"));
        let drafts: Vec<_> = drafts.map(str::to_owned).collect();
        drafts.iter().for_each(|id| self.edit_draft(id));
    }

    fn answer(&mut self, asked: Asked, seq: u64, props: &[Prop]) {
        if let Some(error) = get(props, "error").filter(|e| !e.is_empty()) {
            return self.failed(asked, error, props);
        }
        match asked {
            Asked::List if seq == self.latest => self.show_ids(props),
            Asked::Search(number) if number == self.finder && self.finds == Finds::Asking => {
                self.finds = Finds::Server;
                self.show_ids(props);
            }
            Asked::Continue => match words::split(props, "ids").into_iter().next() {
                Some(id) => self.open_message(id),
                None => self.tell(
                    tr!("The message isn’t here yet"),
                    tr!(
                        "Mail on this device may not have received it, or doesn’t have the account."
                    ),
                ),
            },
            Asked::Summaries => self.lines.extend(Line::read_all(props)),
            Asked::Drafts => {
                self.drafts = Line::read_all(props);
                self.show_drafts();
            }
            Asked::Thread(id) if self.chosen.len() == 1 && self.chosen[0] == id => {
                self.thread = words::split(props, "ids");
            }
            Asked::Message(id) if self.open.as_ref().is_some_and(|o| o.id == id) => {
                self.read(props)
            }
            Asked::Change(what) => {
                let count = number(props, "count").unwrap_or(0.0) as usize;
                if count > 0 {
                    self.toast = Some(Toast {
                        text: what.said(count),
                        draft: None,
                        until: Instant::now() + TOAST,
                    });
                }
            }
            Asked::Undo => self.toast = None,
            Asked::File => {
                if let Some(path) = get(props, "path") {
                    self.open_with(&[val("paths", path)]);
                }
            }
            Asked::Begin(paths) => {
                self.compose(props, true);
                self.attach_to(get(props, "id").unwrap_or_default(), &paths);
            }
            Asked::Draft(_) => self.compose(props, false),
            Asked::PutDraft(window) => self.is_kept(window),
            Asked::Attach(window) | Asked::Files(window) => self.attached(window, props),
            Asked::Sent(window) => self.is_sent(window, props),
            Asked::Unsent => {
                self.toast = None;
                self.page(|page| page.remove("notification", "sending"));
                let id = get(props, "id").unwrap_or_default();
                self.ask("draft", &[val("id", id)], Asked::Draft(id.to_owned()));
            }
            Asked::Complete(window, question, field) => {
                self.completed(window, question, field, props)
            }
            Asked::Dropped(window, drag) => self.take_dropped(window, &drag, props),
            Asked::Setup(number, what) => self.set_up_with(number, what, props),
            _ => {}
        }
        self.draw();
    }

    fn failed(&mut self, asked: Asked, error: &str, props: &[Prop]) {
        match asked {
            Asked::List
            | Asked::Summaries
            | Asked::Thread(_)
            | Asked::Drafts
            | Asked::Complete(..) => {
                tracing::warn!("the mail service says: {error}");
            }
            Asked::Message(id) => {
                if let Some(open) = self.open.as_mut().filter(|o| o.id == id) {
                    error.clone_into(&mut open.error);
                }
            }
            Asked::Search(number) => {
                if number == self.finder && self.finds == Finds::Asking {
                    self.finds = Finds::Here;
                    self.load();
                }
                self.tell(tr!("Couldn’t search on the server"), error);
            }
            Asked::Open => {
                let error = match error {
                    "unhandled" => {
                        tr!("No app can open this item, or Mail isn’t allowed to open other apps.")
                    }
                    error => error,
                };
                self.tell(tr!("This item couldn’t be opened"), error);
            }
            Asked::Summary => {
                let why = match error {
                    "cancelled" | "empty" => return,
                    "too-long" => tr!("It’s too long."),
                    "off" => tr!("Writing tools are turned off in Settings."),
                    _ => {
                        tr!(
                            "The service for writing tools isn’t running, or Mail isn’t allowed to use it."
                        )
                    }
                };
                self.tell(tr!("The message couldn’t be summarized"), why);
            }
            Asked::File => self.tell(tr!("The attachment couldn’t be opened"), error),
            Asked::Saved => self.tell(tr!("The attachment couldn’t be saved"), error),
            Asked::Attach(window) => {
                self.tell(tr!("The file couldn’t be attached"), error);
                self.reload_files(window);
            }
            Asked::Draft(id) => self.lost_draft(&id, error),
            Asked::Sent(window) => self.not_sent(window, error),
            Asked::PutDraft(window) => self.not_kept(window, error),
            Asked::Dropped(_, drag) => self.page(|page| page.message("dropped", &drag, &[])),
            Asked::Setup(number, what) => self.set_up_failed(number, what, error, props),
            _ => self.tell(tr!("The action couldn’t be completed"), error),
        }
        self.draw();
    }

    // -- Choosing ---------------------------------------------------------------

    /// It only has IDs, as addresses are kept, and others can see them.
    fn route(&self) -> String {
        let folder = match &self.place {
            _ if self.step == Step::Places => return routes::of(["folders"]),
            Place::Inbox => vec!["inbox"],
            Place::Flagged => vec!["flagged"],
            Place::Folder(id) => vec!["folders", id],
            Place::Drafts => return routes::of(["drafts"]),
            Place::Outbox => return routes::of(["outbox"]),
        };
        let mail = match &self.chosen[..] {
            [id] if self.step == Step::Mail || !self.is_stepping() => Some(id.as_str()),
            _ => None,
        };
        routes::of(folder.into_iter().chain(mail))
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let (place, mail) = match parts.as_slice() {
            ["folders"] => {
                self.step = Step::Places;
                self.draw();
                return true;
            }
            [] => (Place::Inbox, None),
            ["inbox", mail @ ..] if mail.len() < 2 => (Place::Inbox, mail.first()),
            ["flagged", mail @ ..] if mail.len() < 2 => (Place::Flagged, mail.first()),
            ["folders", id, mail @ ..] if mail.len() < 2 && self.folder(id).is_some() => {
                (Place::Folder((*id).to_owned()), mail.first())
            }
            ["drafts"] => (Place::Drafts, None),
            ["outbox"] => (Place::Outbox, None),
            _ => return false,
        };
        // It only holds other folders.
        if self.is_shelf(&place) {
            return false;
        }
        self.go(place);
        if mail.is_some() {
            self.step = Step::Mail;
        }
        self.choose(mail.map(|id| (*id).to_owned()).into_iter().collect());
        true
    }

    fn go(&mut self, place: Place) {
        self.step = Step::List;
        if self.place != place || !self.text.is_empty() {
            self.end_search();
            self.place = place;
            self.ids.clear();
            self.unread.clear();
            self.counts.clear();
            self.is_loaded = false;
            self.chosen.clear();
            self.shut();
            self.show_drafts();
            self.load();
        }
        self.draw();
    }

    /// Put drafts into the list, if it is about them.
    fn show_drafts(&mut self) {
        if !self.has_drafts() {
            return;
        }
        let is_here = |line: &Line| (line.state == "draft") == (self.place == Place::Drafts);
        let words = byo_kit::find::simplify(&self.text);
        let has_words = |line: &Line| {
            let all =
                byo_kit::find::simplify(&format!("{} {} {}", line.subject, line.to, line.snippet));
            words.split_whitespace().all(|w| all.contains(w))
        };
        let ids = self
            .drafts
            .iter()
            .filter(|(_, l)| is_here(l) && has_words(l));
        self.ids = ids.map(|(id, _)| id.clone()).collect();
        (self.counts, self.unread) = (Vec::new(), Vec::new());
        self.is_loaded = true;
        let ids: HashSet<_> = self.ids.iter().cloned().collect();
        self.chosen.retain(|id| ids.contains(id));
    }

    fn end_search(&mut self) {
        self.finds = Finds::Here;
        if !self.text.is_empty() {
            self.text.clear();
            self.finder += 1;
        }
    }

    fn search(&mut self, text: &str) {
        text.trim().clone_into(&mut self.text);
        self.finds = Finds::Here;
        if self.is_narrow() {
            self.step = Step::List;
        }
        self.show_drafts();
        self.load();
        self.draw();
    }

    /// Have the servers look for it, also in what isn't here.
    fn search_servers(&mut self) -> bool {
        if self.text.is_empty() || self.has_drafts() {
            return false;
        }
        let mut props = vec![val("text", &*self.text)];
        if let Place::Folder(id) = &self.place {
            props.push(val("folder", &**id));
        }
        self.finds = Finds::Asking;
        self.ask("search", &props, Asked::Search(self.finder));
        self.draw();
        true
    }

    /// Nothing is shown any more.
    fn shut(&mut self) {
        self.open = None;
        self.thread.clear();
        self.last_link = None;
    }

    fn choose(&mut self, ids: Vec<String>) {
        self.chosen = ids;
        match &self.chosen[..] {
            [id] if !self.has_drafts() => {
                let id = id.clone();
                self.thread.clear();
                self.look_at(&id);
                self.load_thread();
            }
            _ => self.shut(),
        }
        self.draw();
    }

    fn load_thread(&mut self) {
        if let [id] = &self.chosen[..]
            && self.is_threaded
            && !self.has_drafts()
        {
            let id = id.clone();
            self.ask("thread", &[val("id", &*id)], Asked::Thread(id.clone()));
        }
    }

    /// Show a mail at the right.
    fn look_at(&mut self, id: &str) {
        if self
            .open
            .as_ref()
            .is_some_and(|o| o.id == id && o.error.is_empty())
        {
            return;
        }
        self.next += 1;
        self.last_link = None;
        self.open = Some(Open {
            id: id.to_owned(),
            number: self.next,
            ..Open::default()
        });
        self.ask("message", &[val("id", id)], Asked::Message(id.to_owned()));
    }

    /// All about the mail that is open is there.
    fn read(&mut self, props: &[Prop]) {
        let is_read = !get(props, "marks")
            .unwrap_or_default()
            .split(' ')
            .any(|m| m == "unread");
        let Some(open) = &mut self.open else { return };
        let text = |name: &str| get(props, name).unwrap_or_default().to_owned();
        let (sizes, risky) = (words::split(props, "sizes"), words::split(props, "risky"));
        let inline = words::split(props, "inline");
        let is_yes = |all: &[String], i: usize| all.get(i).is_some_and(|v| v == "yes");
        let files = words::split(props, "files").into_iter().enumerate();
        let files = files.map(|(i, name)| Attached {
            name,
            size: sizes.get(i).and_then(|s| s.parse().ok()).unwrap_or(0),
            is_risky: is_yes(&risky, i),
            is_inline: is_yes(&inline, i),
        });
        let body = text("text");
        let warnings = words::split(props, "warnings");
        // Newsletters often want answers elsewhere, which alone means nothing.
        let is_odd = warnings.iter().any(|w| w != "other-reply");
        *open = Open {
            id: open.id.clone(),
            message_id: text("message-id"),
            number: open.number,
            is_there: true,
            subject: text("subject"),
            from: text("from"),
            name: text("from-name"),
            address: text("from-address"),
            to: words::split(props, "to"),
            cc: words::split(props, "cc"),
            date: text("date").parse().unwrap_or(0),
            links: words::links(&body),
            text: body,
            html: get(props, "html").map(str::to_owned),
            is_dubious: is_odd || text("role") == "junk",
            warnings,
            files: files.collect(),
            is_encrypted: has(props, "encrypted"),
            ..Open::default()
        };
        if !is_read {
            let id = open.id.clone();
            let props = [val("ids", id), val("flag", "seen"), flag("quiet")];
            self.ask("mark", &props, Asked::Other);
        }
        self.allow_pictures();
    }

    /// Say again what is selected, as the lists have something else now.
    fn reselect(&self) {
        let here = Side::Place(self.place.clone());
        let side = self.sides().iter().position(|s| *s == here);
        let side = side.map_or(String::new(), |i| i.to_string());
        self.page(|page| page.message("select", "places", &[val("selected", side)]));
    }

    // -- Changing them ----------------------------------------------------------

    /// Whether someone has chosen another mail of the conversation than the newest
    fn is_one_of_several(&self) -> bool {
        let open = self.open.as_ref();
        self.chosen.len() == 1 && open.is_some_and(|o| !self.chosen.contains(&o.id))
    }

    /// The IDs that an action is about
    fn meant(&self) -> Vec<&String> {
        let open = self.open.as_ref().map(|o| &o.id);
        match open.filter(|id| !self.chosen.contains(id)) {
            Some(open) => vec![open],
            None => self.chosen.iter().collect(),
        }
    }

    /// What an action is about: all that is chosen with what belongs to it, or only the one that is open, if someone
    /// has chosen that one of a conversation
    fn about(&self) -> Vec<Prop> {
        if let Some(open) = &self.open
            && !self.chosen.contains(&open.id)
        {
            return vec![val("ids", &*open.id)];
        }
        let mut props = vec![val("ids", self.chosen.join("\n"))];
        props.extend(self.is_threaded.then(|| flag("threads")));
        props
    }

    /// The one to go on with once those that are chosen are gone
    fn after_these(&self) -> Option<String> {
        let last = self.at().last().copied()?;
        let mut next = (last + 1..self.ids.len()).chain((0..last).rev());
        let next = next.find(|row| !self.chosen.contains(&self.ids[*row]));
        next.map(|row| self.ids[row].clone())
    }

    /// Put what is chosen somewhere else.
    fn put_away(&mut self, kind: &str, more: Option<Prop>, what: Done) -> bool {
        if self.chosen.is_empty() && self.open.is_none() {
            return false;
        }
        let mut props = self.about();
        props.extend(more);
        let next = self.after_these();
        self.ask(kind, &props, Asked::Change(what));
        if self.is_one_of_several() {
            // The rest of the conversation stays.
            let id = self.chosen[0].clone();
            self.thread
                .retain(|other| Some(other) != self.open.as_ref().map(|o| &o.id));
            self.look_at(&id);
            return true;
        }
        if self.is_narrow() {
            self.step = Step::List;
            self.choose(Vec::new());
        } else {
            self.choose(next.into_iter().collect());
        }
        true
    }

    /// Someone has swiped a message in the list. It may be another one than what is open, which stays, and it isn't opened, as
    /// it would count as read then.
    fn swiped(&mut self, action: &str, row: usize) -> bool {
        let Some(id) = self.ids.get(row).cloned() else {
            return false;
        };
        let chosen = std::mem::replace(&mut self.chosen, vec![id.clone()]);
        let open = self.open.take();
        let thread = std::mem::take(&mut self.thread);
        let is_usual = !self.has_drafts() && !matches!(self.role(), "trash" | "junk");
        let mut is_away = false;
        let is_done = match action {
            "delete" if is_usual => {
                let props = self.about();
                self.ask("delete", &props, Asked::Change(Done::Deleted));
                is_away = true;
                true
            }
            "delete" => self.delete(),
            "archive" if draw::can(self, "archive") => {
                let mut props = self.about();
                props.push(val("role", "archive"));
                self.ask("move", &props, Asked::Change(Done::Archived));
                is_away = true;
                true
            }
            "read" => {
                let is_read = self.is_read();
                self.mark("seen", !is_read)
            }
            _ => false,
        };
        (self.chosen, self.open, self.thread) = (chosen, open, thread);
        if is_away && self.chosen.contains(&id) {
            self.choose(Vec::new());
        }
        self.draw();
        is_done
    }

    fn delete(&mut self) -> bool {
        if self.has_drafts() {
            if self.chosen.is_empty() {
                return false;
            }
            let ids = [val("ids", self.chosen.join("\n"))];
            let is_edited = |c: &&Composer| self.chosen.contains(&c.id);
            let edited: Vec<_> = self
                .composers
                .values()
                .filter(is_edited)
                .map(|c| c.number)
                .collect();
            for number in edited {
                self.forget_composer(number);
            }
            self.ask("remove-draft", &ids, Asked::Other);
            self.choose(Vec::new());
            return true;
        }
        if matches!(self.role(), "trash" | "junk") {
            let mut props = self.about();
            props.push(flag("forever"));
            let title = trn!(
                "Delete this message?",
                "Delete these {count} messages?",
                self.chosen.len()
            );
            self.ask_first(Sheet::Forever(props, title));
            return true;
        }
        self.put_away("delete", None, Done::Deleted)
    }

    fn mark(&mut self, name: &str, is_on: bool) -> bool {
        if self.meant().is_empty() || self.has_drafts() {
            return false;
        }
        let mut props = self.about();
        props.push(val("flag", name));
        props.push(val("value", is_on.to_string()));
        self.ask("mark", &props, Asked::Other);
        true
    }

    /// Whether all that is chosen is flagged, or read
    fn is_all(&self, is_it: impl Fn(&Line) -> bool) -> bool {
        let ids = self.meant();
        let mut lines = ids.iter().filter_map(|id| self.line(id));
        !ids.is_empty() && lines.all(is_it)
    }

    /// Whether nothing of what is chosen is unread, also not in the conversations
    fn is_read(&self) -> bool {
        let has_open = self
            .open
            .as_ref()
            .is_some_and(|o| !self.chosen.contains(&o.id));
        self.is_all(|l| !l.is_unread)
            && (has_open || !self.at().iter().any(|row| self.is_unread(*row)))
    }

    fn undo(&mut self) {
        let draft = self.toast.take().and_then(|t| t.draft);
        match draft {
            Some(id) => self.ask("unsend", &[val("id", id)], Asked::Unsent),
            None => self.ask("undo", &[], Asked::Undo),
        };
    }

    // -- Questions --------------------------------------------------------------

    fn ask_first(&mut self, sheet: Sheet) {
        self.end_sheet();
        match &sheet {
            Sheet::Link(url) => {
                let mut page = Page::new(());
                draw::link(url, &mut page);
                self.measure(fitting::What::Link, draw::SHEET, 230.0, &page);
            }
            Sheet::Forever(_, title) => self.page(|page| draw::forever(title, page)),
        }
        self.sheet = Some(sheet);
    }

    fn show_link(&self, height: f64) {
        if let Some(Sheet::Link(url)) = &self.sheet {
            self.page(|page| draw::link_sheet(url, height as u32, page));
        }
    }

    fn end_sheet(&mut self) {
        let is_hidden = self.end_fitting(fitting::What::Link);
        match self.sheet.take() {
            Some(Sheet::Link(_)) if !is_hidden => {
                self.page(|page| page.remove("app-window", "sheet"));
            }
            Some(Sheet::Forever(..)) => self.page(|page| page.remove("alert", "forever")),
            _ => {}
        }
    }

    fn answer_sheet(&mut self, name: &str, seat: &str) -> bool {
        let Some(sheet) = self.sheet.clone() else {
            return false;
        };
        match (name, sheet) {
            ("copy", Sheet::Link(url)) => {
                let mut props = vec![val("types", "text/plain;charset=utf-8"), val("text", url)];
                props.extend((!seat.is_empty()).then(|| val("seat", seat)));
                self.copy(props);
            }
            ("yes", Sheet::Link(url)) => self.open_with(&[val("url", url)]),
            ("yes", Sheet::Forever(props, _)) => {
                let is_all = get(&props, "folder").is_some();
                self.ask(
                    if is_all { "empty" } else { "delete" },
                    &props,
                    Asked::Other,
                );
                self.choose(Vec::new());
            }
            _ => {}
        }
        self.end_sheet();
        true
    }

    /// Someone has clicked on a link of a mail. What it says and where it goes can be different, so that is
    /// shown first.
    fn follow(&mut self, url: &str) {
        if let Some(mail) = words::read_mailto(url) {
            return self.write(&mail);
        }
        match words::is_safe(url) {
            true => self.ask_first(Sheet::Link(url.to_owned())),
            false => self.tell(
                tr!("This link can’t be opened"),
                tr!("It doesn’t lead to a website."),
            ),
        }
    }

    fn open_with(&mut self, props: &[Prop]) {
        match self.opener.clone() {
            Some(opener) => _ = self.ask_who(&opener, "open", props, Asked::Open),
            None => self.tell(
                tr!("This item couldn’t be opened"),
                tr!("The service that opens files and links isn’t running."),
            ),
        }
    }

    // -- Files ------------------------------------------------------------------

    fn save_file(&mut self, file: Option<usize>) -> bool {
        let Some(open) = self.open.as_ref().filter(|o| !o.files.is_empty()) else {
            return false;
        };
        let mut props = vec![val("parent", "w")];
        match file {
            Some(i) => {
                let Some(file) = open.files.get(i) else {
                    return false;
                };
                props.extend([val("mode", "save"), val("name", &*file.name)]);
            }
            None => props.extend([val("mode", "folder"), val("accept", tr!("Save Here"))]),
        }
        self.saving = file;
        self.page(|page| page.put("file-dialog", "save", &props));
        true
    }

    fn save_to(&mut self, path: &str) {
        let Some(open) = &self.open else { return };
        let id = open.id.clone();
        let files = match self.saving {
            Some(i) => i..i + 1,
            None => 0..open.files.len(),
        };
        for file in files {
            let props = [
                val("id", &*id),
                val("file", file.to_string()),
                val("path", path),
            ];
            self.ask("attachment", &props, Asked::Saved);
        }
    }

    // -- Dragging ---------------------------------------------------------------

    fn start_drag(&mut self, row: usize, seat: &str) {
        let Some(id) = self.ids.get(row).filter(|_| !self.has_drafts()).cloned() else {
            return;
        };
        self.end_drag();
        if !self.chosen.contains(&id) {
            self.choose(vec![id]);
        }
        self.next += 1;
        let drag = format!("drag{}", self.next);
        let title = match &self.chosen[..] {
            [id] => self.line(id).map_or(String::new(), |l| l.subject.clone()),
            all => trn!("{count} message", "{count} messages", all.len()),
        };
        self.page(|page| draw::dragged(&drag, &title, seat, page));
        self.drag = Some(Drag {
            id: drag,
            mails: self.chosen.clone(),
        });
    }

    fn end_drag(&mut self) {
        if let Some(drag) = self.drag.take() {
            self.page(|page| page.remove("drag", &drag.id));
        }
    }

    fn is_own_drag(&self, props: &[Prop]) -> bool {
        let drag = get(props, "drag").unwrap_or_default();
        let (client, id) = drag.split_once(':').unwrap_or((self.client.as_str(), drag));
        client == self.client && self.drag.as_ref().is_some_and(|d| d.id == id)
    }

    /// The folder at the left that something is over, if it can go there
    fn target_of(&self, id: &str, props: &[Prop]) -> Option<(usize, String)> {
        let at = index_of(id, "place-").filter(|_| self.is_own_drag(props))?;
        let Side::Place(Place::Folder(folder)) = self.sides().into_iter().nth(at)? else {
            return None;
        };
        let mails = &self.drag.as_ref()?.mails;
        let account = self
            .folder(&folder)
            .filter(|f| !f.is_shelf)?
            .account
            .clone();
        let is_its = |id: &String| id.split_once('-').is_some_and(|(a, _)| a == account);
        mails.iter().all(is_its).then_some((at, folder))
    }

    fn dragged_over(&mut self, id: &str, props: &[Prop]) -> bool {
        let over = self.target_of(id, props).map(|(at, _)| at);
        self.action = over.map(|_| "move");
        if self.over != over {
            self.over = over;
            self.draw();
        }
        over.is_some()
    }

    fn drop_on(&mut self, id: &str, props: &[Prop]) {
        let target = self.target_of(id, props);
        (self.action, self.over) = (None, None);
        self.end_drag();
        if let Some((_, folder)) = target {
            self.put_away("move", Some(val("to", folder)), Done::Moved);
        }
        self.draw();
    }

    // -- What people do ---------------------------------------------------------

    /// Something from a menu, the toolbar or a key. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        // Some buttons are there twice: for several mails, and next to what is wrong.
        let name = name.strip_prefix("several-").unwrap_or(name);
        let name = name.strip_prefix("here-").unwrap_or(name);
        if !draw::can(self, name) {
            return false;
        }
        match name.split_once('-') {
            Some(("to", at)) => {
                let at = at
                    .parse()
                    .ok()
                    .and_then(|at: usize| self.targets().get(at).map(|f| f.id.clone()));
                return at
                    .is_some_and(|id| self.put_away("move", Some(val("to", id)), Done::Moved));
            }
            Some(("account", at)) => {
                let id = at
                    .parse()
                    .ok()
                    .and_then(|at: usize| self.accounts.get(at).map(|a| a.id.clone()));
                if id.is_some() {
                    self.show();
                    self.set_up(id);
                }
                return true;
            }
            Some(("fix", id)) => {
                match self.account(id).map(|a| a.state.clone()).as_deref() {
                    Some("locked") => {
                        let parent = [val("parent", self.global("w"))];
                        self.ask("unlock", &parent, Asked::Other);
                    }
                    Some("offline") => {
                        let why = self.account(id).map_or(String::new(), |a| a.error.clone());
                        self.tell(tr!("Can’t connect to the server"), &why);
                        self.ask("sync", &[val("account", id)], Asked::Other);
                    }
                    _ => self.set_up(Some(id.to_owned())),
                }
                return true;
            }
            Some(("open", file)) => {
                let file: Option<usize> = file.parse().ok();
                let open = self.open.as_ref();
                let found = file.and_then(|i| open?.files.get(i).map(|f| (i, open, f.is_risky)));
                let Some((i, Some(open), is_risky)) = found else {
                    return false;
                };
                if is_risky {
                    return self.save_file(Some(i));
                }
                let props = [val("id", &*open.id), val("file", i.to_string())];
                self.ask("attachment", &props, Asked::File);
                return true;
            }
            Some(("save", file)) => return self.save_file(file.parse().ok()),
            _ => {}
        }
        match name {
            "new" => self.write(&words::Mailto::default()),
            "sync" => _ = self.ask("sync", &[], Asked::Other),
            "reply" | "reply-all" | "forward" => {
                let Some(id) = self.open.as_ref().map(|o| o.id.clone()) else {
                    return false;
                };
                self.ask(
                    "begin",
                    &[val("id", id), val("how", name)],
                    Asked::Begin(Vec::new()),
                );
            }
            "summarize" => {
                let text = self.open.as_ref().map(|o| o.text.clone());
                if let (Some(text), Some(writing)) = (text, self.writing.clone()) {
                    let mut props = vec![val("action", "summarize"), val("text", text)];
                    props.extend((!seat.is_empty()).then(|| val("seat", seat)));
                    self.ask_who(&writing, "write", &props, Asked::Summary);
                }
            }
            "edit" => {
                let ids = self.chosen.clone();
                ids.iter().for_each(|id| self.edit_draft(id));
            }
            "saveall" => return self.save_file(None),
            "close" => self.close(),
            "undo" => self.undo(),
            "delete" => return self.delete(),
            "archive" => {
                return self.put_away("move", Some(val("role", "archive")), Done::Archived);
            }
            "junk" => {
                return self.put_away("move", Some(val("role", "junk")), Done::Junk);
            }
            "notjunk" => {
                return self.put_away("move", Some(val("role", "inbox")), Done::Inbox);
            }
            "read" => {
                let is_read = self.is_read();
                return self.mark("seen", !is_read);
            }
            "flag" => {
                let is_flagged = self.is_all(|l| l.is_flagged);
                return self.mark("flagged", !is_flagged);
            }
            "empty" => {
                let Place::Folder(id) = &self.place else {
                    return false;
                };
                let props = vec![val("folder", &**id)];
                let count = self.folder(id).map_or(0, |f| f.total);
                self.ask_first(Sheet::Forever(
                    props,
                    trn!(
                        "Delete the message in this folder?",
                        "Delete all {count} messages in this folder?",
                        count
                    ),
                ));
            }
            "pictures" | "plain" | "details" => {
                let Some(open) = &mut self.open else {
                    return false;
                };
                match name {
                    "pictures" => {
                        open.shows_pictures = true;
                        open.blocked = 0;
                    }
                    "plain" => open.is_plain = !open.is_plain,
                    _ => open.has_details = !open.has_details,
                }
            }
            "threads" => {
                self.is_threaded = !self.is_threaded;
                let value = self.is_threaded.to_string();
                self.settings.set("conversations", &value, &self.out);
                self.load();
            }
            "unread" => {
                self.only_unread = !self.only_unread;
                self.load();
            }
            "server" => return self.search_servers(),
            "share" => {
                let Some(open) = &self.open else {
                    return false;
                };
                let mut props = vec![
                    val("parent", "w"),
                    val("title", &*open.subject),
                    val("text", &*open.text),
                ];
                props.extend((!seat.is_empty()).then(|| val("seat", seat)));
                self.page(|page| page.put("share", "share", &props));
            }
            "again" => {
                let id = self.open.take().map(|o| o.id);
                id.iter().for_each(|id| self.look_at(id));
            }
            "addaccount" => {
                self.show();
                self.set_up(None);
            }
            "settings" => self.settings.show(seat, &self.out),
            "places" => self.step = Step::Places,
            "find" => {
                if self.is_narrow() && self.step != Step::List {
                    // It is above the list there.
                    self.step = Step::List;
                    self.draw();
                }
                let field = format!("find-{}", self.finder);
                self.page(|page| page.focus(&field, seat));
            }
            "toolbar" => {
                self.page(|page| page.message("customize", "bar-top", &[val("seat", seat)]));
            }
            "full" => {
                let is_full = self.is_full;
                self.page(|page| page.toggle_full("w", is_full));
            }
            _ => return false,
        }
        self.draw();
        true
    }

    fn open_message(&mut self, id: String) {
        self.show();
        self.go(Place::Inbox);
        self.step = Step::Mail;
        self.choose(vec![id]);
    }

    fn go_on_with(&mut self, id: String) {
        if self.service.is_none() {
            return self.wishes.push(Wish::Continue(id));
        }
        let props = [val("view", "all"), val("message-id", id)];
        self.ask("list", &props, Asked::Continue);
    }

    /// Open something of ours, or a `mailto:` link.
    fn open_url(&mut self, url: &str) {
        if self.service.is_none() {
            return self.wishes.push(Wish::Open(url.to_owned()));
        }
        if let Some(mail) = words::read_mailto(url) {
            return self.write(&mail);
        }
        match words::read_own(url) {
            Some(("message", id)) => self.open_message(id.to_owned()),
            Some((how @ ("reply" | "reply-all" | "forward"), id)) => {
                self.ask(
                    "begin",
                    &[val("id", id), val("how", how)],
                    Asked::Begin(Vec::new()),
                );
            }
            Some(("outbox", _)) => {
                self.show();
                self.go(Place::Outbox);
            }
            Some(_) => {
                self.show();
                self.go(Place::Inbox);
            }
            None => self.show(),
        }
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let at = |name| number(props, name).unwrap_or(0.0).max(0.0) as usize;
        if let Some((number, name)) = compose::window_of(id) {
            return self.composer_event(number, name, kind, props);
        }
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, .. } => {
                self.changed_setting(key);
                return true;
            }
        }
        match (id, kind) {
            ("main", "activate") => self.show(),
            ("main", "open") => match get(props, "url") {
                Some(url) => self.open_url(url),
                None => self.show(),
            },
            ("main", "share") => self.receive(props),
            ("main", "continue") => match get(props, "state") {
                Some(id) if get(props, "type") == Some(MESSAGE) => self.go_on_with(id.to_owned()),
                _ => return false,
            },
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("main", "quit") => {
                self.close_composers();
                self.close();
                self.toast = None;
            }
            ("main", "action") if get(props, "name") == Some("settings") => {
                return self.act("settings", seat);
            }
            ("note", "close") => self.page(|page| page.remove("notification", "note")),
            ("unsend", "activate") => {
                self.undo();
                self.page(|page| page.remove("notification", "sending"));
            }
            ("sending", "close" | "activate") => {
                self.page(|page| page.remove("notification", "sending"));
            }
            ("w", "close") => self.close(),
            ("w", "configure") => {
                // Rows have another height there.
                if byo_kit::device::configured("w", props) {
                    self.draw();
                }
                self.is_full = get(props, "mode") == Some("fullscreen");
                self.resize("w", props);
            }
            ("w", "activate") => {
                if self.sheet.is_none() && self.setup.is_none() {
                    self.page(|page| page.focus("rows", seat));
                }
            }
            ("body", "keydown") => return self.key(props, seat),
            ("split", "back") => return self.act("places", seat),
            ("body", "resize") => {
                let was_narrow = self.is_narrow();
                self.width = number(props, "width").unwrap_or(0.0);
                if was_narrow != self.is_narrow() && !self.text.is_empty() {
                    // There is another field for it now, which is empty.
                    self.end_search();
                    self.load();
                }
                self.draw();
            }
            ("nav", "navigate") => {
                return self.go_to(get(props, "route").unwrap_or_default());
            }
            ("nav", "back") => {
                self.step = Step::List;
                self.draw();
            }
            ("places", "range") => {
                self.side_range = (at("first"), at("last") + 1);
                self.draw();
            }
            ("rows", "range") => {
                self.range = (at("first"), at("last") + 1);
                self.draw();
            }
            ("places", "select") => {
                let side = get(props, "selected").and_then(|s| s.parse().ok());
                match side.and_then(|at| self.sides().into_iter().nth(at)) {
                    Some(Side::Place(place)) if !self.is_shelf(&place) => self.go(place),
                    _ => self.reselect(),
                }
            }
            ("rows", "select") => {
                let rows = get(props, "selected").unwrap_or_default();
                let rows = ranges::read(rows, self.ids.len());
                let ids: Vec<_> = rows.iter().map(|row| self.ids[*row].clone()).collect();
                if ids.len() == 1 && self.is_narrow() && !self.has_drafts() {
                    self.step = Step::Mail;
                }
                self.choose(ids);
            }
            ("rows", "open") => {
                if self.has_drafts() {
                    return self.act("edit", seat);
                }
                self.step = Step::Mail;
                self.draw();
            }
            ("rows", "press") => {
                return self.swiped(get(props, "action").unwrap_or_default(), at("index"));
            }
            ("rows", "refresh") => return self.act("sync", seat),
            ("rows", "dragstart") => self.start_drag(at("index"), seat),
            ("places", "open") => self.page(|page| page.focus("rows", seat)),
            ("thread", "select") => {
                let row = get(props, "selected").and_then(|s| s.parse().ok());
                let id = row.and_then(|row: usize| self.thread.get(row).cloned());
                id.iter().for_each(|id| self.look_at(id));
                self.draw();
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("save", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                let path = get(props, "paths").and_then(|p| p.lines().next());
                if let Some(path) = path.filter(|_| kind == "select") {
                    self.save_to(path);
                }
            }
            ("sheet", "close") => self.end_sheet(),
            ("forever", "press") => return self.answer_sheet(Answer::of(props).button, seat),
            ("sheet-body", "keydown") => {
                return match get(props, "key") {
                    Some("Escape") => self.answer_sheet("cancel", seat),
                    Some("Enter") => self.answer_sheet("yes", seat),
                    _ => false,
                };
            }
            (_, "dragend") if self.drag.as_ref().is_some_and(|d| d.id == id) => self.end_drag(),
            (_, "dragover") => return self.dragged_over(id, props),
            (_, "dragleave") => {
                self.over = None;
                self.draw();
            }
            (_, "drop") => self.drop_on(id, props),
            (_, "pointerdown") => return self.menu_for(id, props),
            _ if id.starts_with("find-") && kind == "input" => self.search(value),
            _ if id.starts_with("page-") || id.starts_with("plain-") => {
                return self.page_event(kind, id, props);
            }
            _ if id.starts_with("ghost") => return self.fitting_event(kind, id, props),
            _ if id.starts_with("setup") => return self.setup_event(kind, id, props),
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "menu" | "pop", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                (Some(("sheet", name)), "press") => return self.answer_sheet(name, seat),
                _ => return false,
            },
        }
        true
    }

    fn changed_setting(&mut self, key: &str) {
        match key {
            "conversations" => {
                let is_threaded = self.settings.is("conversations");
                if self.is_threaded != is_threaded {
                    self.is_threaded = is_threaded;
                    self.load();
                }
            }
            "pictures" => self.allow_pictures(),
            // The others are for the service.
            _ => return,
        }
        self.draw();
    }

    /// Load the pictures of the mail that is open, if someone always wants that.
    fn allow_pictures(&mut self) {
        let is_always = self.settings.get("pictures") == "always";
        if let Some(open) = &mut self.open
            && is_always
            && open.is_there
            && !open.is_dubious
        {
            open.shows_pictures = true;
            open.blocked = 0;
        }
    }

    fn is_shelf(&self, place: &Place) -> bool {
        match place {
            Place::Folder(id) => self.folder(id).is_some_and(|f| f.is_shelf),
            _ => false,
        }
    }

    fn resize(&self, window: &str, props: &[Prop]) {
        self.page(|page| page.resize(window, props));
    }

    /// The page or the text of the mail that is open says something.
    fn page_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let Some(open) = &mut self.open else {
            return false;
        };
        // It may be about the one before.
        if id
            .rsplit_once('-')
            .is_none_or(|(_, n)| n != open.number.to_string())
        {
            return false;
        }
        match kind {
            // The page did nothing with it, so it may be one of ours.
            "key" => return self.key(props, get(props, "seat").unwrap_or_default()),
            "state" if get(props, "error") == Some("no-engine") => self.has_engine = false,
            "state" if get(props, "error").is_some() => open.is_plain = true,
            "state" => return true,
            "blocked" => open.blocked = number(props, "pictures").unwrap_or(0.0) as usize,
            "link" => {
                let url = get(props, "url").unwrap_or_default().to_owned();
                self.follow(&url);
            }
            "selection" => {
                let place = |name| number(props, name).map(|n| n as usize);
                let (Some(from), Some(to)) = (place("from"), place("to")) else {
                    return true;
                };
                // A click puts the caret there. Whoever selects something wants to copy it.
                let is_in = |l: &Link| from == to && l.from < from && from < l.to;
                let link = open.links.iter().position(is_in);
                let is_same = self.last_link == link;
                let url = link.map(|i| open.links[i].url.clone());
                self.last_link = link;
                if let Some(url) = url.filter(|_| !is_same) {
                    self.follow(&url);
                }
                return true;
            }
            _ => return false,
        }
        self.draw();
        true
    }

    /// The menu of the right button
    fn menu_for(&mut self, id: &str, props: &[Prop]) -> bool {
        if get(props, "button") != Some("2") {
            return false;
        }
        let mut page = Page::new(());
        if let Some(row) = index_of(id, "row-") {
            let Some(id) = self.ids.get(row).cloned() else {
                return false;
            };
            if !self.chosen.contains(&id) {
                self.choose(vec![id]);
            }
            let items = if self.has_drafts() {
                &draw::FOR_DRAFT[..]
            } else {
                &draw::FOR_MAIL[..]
            };
            draw::popup(self, items, props, &mut page);
        } else if let Some(at) = index_of(id, "place-") {
            let Some(Side::Place(place)) = self.sides().into_iter().nth(at) else {
                return false;
            };
            if self.is_shelf(&place) {
                return false;
            }
            // The menu is about the one that is shown.
            let step = self.step;
            self.go(place);
            self.step = step;
            self.draw();
            draw::popup(self, &draw::FOR_PLACE, props, &mut page);
        } else {
            return false;
        }
        page.send(&self.out);
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let target = bare(get(props, "target").unwrap_or_default());
        let is_finding = target.starts_with("find-");
        let is_in_text = is_finding || target.starts_with("plain-");
        let key = get(props, "key").unwrap_or_default();
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            // In a field, these are about its text.
            let is_about_text = matches!(name, "delete" | "undo");
            return !(is_finding && is_about_text) && self.act(name, seat);
        }
        match key {
            "Delete" | "Backspace" if !is_in_text => return self.act("delete", seat),
            "Enter" if is_finding => return self.search_servers(),
            "ArrowDown" if is_finding => self.page(|page| page.focus("rows", seat)),
            "Escape" if is_finding => {
                self.end_search();
                self.show_drafts();
                self.load();
                self.draw();
                self.page(|page| page.focus("rows", seat));
            }
            "Escape" if self.is_narrow() && self.step == Step::Mail => {
                self.step = Step::List;
                self.draw();
            }
            _ => return false,
        }
        true
    }

    fn copy(&mut self, props: Vec<Prop>) {
        // Whoever pastes asks for it, and `byo-clipboard` keeps it when this ends.
        self.drawn.copied = get(&props, "text").unwrap_or_default().to_owned();
        let shown: Vec<_> = props.into_iter().filter(|p| p.key() != "text").collect();
        self.page(|page| page.put("clipboard", "copied", &shown));
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            // From before a crash
            Command::Upsert { kind, id, props } if kind == "state" => {
                self.page(|page| page.remove("state", &id));
                self.kept.push(props);
                if self.service.is_some() {
                    self.fulfil();
                }
            }
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(asked, seq, &props);
                }
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let is_copied = targets.first().is_some_and(|t| bare(t) == "copied");
                let wanted = get(&props, "type").unwrap_or("*/*");
                let plain = "text/plain;charset=utf-8";
                let answer = match kind.as_str() {
                    "paste" if is_copied && byo::mime::choose(&[plain], wanted).is_some() => {
                        vec![val("type", plain), val("text", &*self.drawn.copied)]
                    }
                    "paste" => vec![val("error", "no-such-type")],
                    _ => vec![val("error", "unhandled")],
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
                let mut answer = vec![val("handled", handled.to_string())];
                answer.extend(self.action.take().map(|a| val("action", a)));
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            _ => {}
        }
        !self.is_over()
    }

    /// Whether nothing is left to do. A mail that is about to be sent can still be stopped here for a moment.
    fn is_over(&self) -> bool {
        let is_waiting = self.toast.as_ref().is_some_and(|t| t.draft.is_some());
        let is_kept = |a: &Asked| {
            matches!(
                a,
                Asked::PutDraft(_)
                    | Asked::Sent(_)
                    | Asked::Begin(_)
                    | Asked::Draft(_)
                    | Asked::Unsent
                    | Asked::Attach(_)
            )
        };
        !self.is_open
            && !self.settings.is_open()
            && self.composers.is_empty()
            && self.wishes.is_empty()
            && self.kept.is_empty()
            && !is_waiting
            && !self.asked.values().any(is_kept)
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: Vec<Command>) -> bool {
        if byo_kit::formats::is_new(&commands) {
            self.draw();
        }
        let is_ours = |c: &Command| match c {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => {
                matches!(
                    &**kind,
                    "mail"
                        | "mail-account"
                        | "mail-folder"
                        | "contacts"
                        | "opener"
                        | "writing-tools"
                )
            }
            _ => false,
        };
        if commands.iter().any(is_ours) {
            let objects =
                |c: &Command| is_ours(c) || matches!(c, Command::Push { .. } | Command::Pop);
            let objects: Vec<_> = commands.iter().filter(|c| objects(c)).cloned().collect();
            self.tree.apply(&objects, str::to_owned, |_, _| ());
            self.learn();
        }
        commands.into_iter().all(|c| self.command(c))
    }

    /// Do what is due. Returns when to look again.
    fn tick(&mut self, now: Instant) -> Duration {
        let mut wait = Duration::from_secs(60);
        if let Some(toast) = &self.toast {
            match toast.until.checked_duration_since(now) {
                Some(left) if !left.is_zero() => wait = wait.min(left),
                _ => {
                    self.toast = None;
                    self.page(|page| page.remove("notification", "sending"));
                    self.draw();
                }
            }
        }
        wait = self.hurry(now).map_or(wait, |left| wait.min(left));
        // Whoever clicks on an address should see why nothing happens.
        if self.service.is_none()
            && !self.is_open
            && !(self.wishes.is_empty() && self.kept.is_empty())
        {
            match (self.started + PATIENCE).checked_duration_since(now) {
                Some(left) if !left.is_zero() => wait = wait.min(left),
                _ => self.show(),
            }
        }
        wait.min(self.keep_drafts(now))
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "mailbox".into());
    let mut mail = Mail::new(SharedOut::new(io::stdout()), client, Zoned::now());
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    let args = std::env::args().skip(1);
    let (wants, urls): (Vec<_>, Vec<_>) = args.partition(|a| a == "--settings");
    if !wants.is_empty() {
        mail.act("settings", "");
    } else if urls.is_empty() {
        mail.show();
    }
    urls.iter().for_each(|url| mail.open_url(url));
    let mut day = mail.now.date();
    loop {
        let wait = mail.tick(Instant::now());
        if mail.is_over() {
            break;
        }
        match inputs.recv_timeout(wait) {
            Ok(commands) => {
                mail.now = Zoned::now();
                if !mail.commands(commands) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                mail.now = Zoned::now();
                if mail.now.date() != day {
                    day = mail.now.date();
                    mail.draw();
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    mail.close_composers();
}

/// The paths in a list of what was dropped
fn dropped_paths(props: &[Prop]) -> Vec<PathBuf> {
    /// Longer lists aren't what someone has dragged.
    const LONGEST: u64 = 4 << 20;
    let list = match (get(props, "text"), get(props, "path")) {
        (Some(text), _) => text.to_owned(),
        (_, Some(path)) => match byo::memory::read(path, LONGEST) {
            Ok(data) => String::from_utf8_lossy(&data).into_owned(),
            Err(e) => {
                tracing::warn!("can't read what was dropped: {e}");
                String::new()
            }
        },
        _ => String::new(),
    };
    byo_kit::uri::to_paths(&list)
}

#[cfg(test)]
mod tests;
