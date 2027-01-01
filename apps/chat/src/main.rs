//! Shows conversations with people and groups, and lets one write in them.
//!
//! The messages belong to `byo-messages`, which also brings them to others, so they go on without this app. Everything
//! that others have written is only data here. See `services/messages/MESSAGES.md` for what is asked.

mod draw;
mod model;
mod settings;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::copied::Copied;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, cut};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::tr;
use byo_kit::uri::encode_part;
use byo_kit::{context, find, keys, opening, routes};

use model::{Clock, Conversation, Message, bare};

const APP: &str = "org.byo.Chat";
const MESSAGES: &str = "messages:all";
const LIST: &str = "text/uri-list";
const PICTURES: [(&str, &str); 4] = [
    ("image/png", "png"),
    ("image/jpeg", "jpg"),
    ("image/webp", "webp"),
    ("image/gif", "gif"),
];

/// It isn't drawn more often than that.
const FRAME: Duration = Duration::from_millis(40);
/// How long to wait after a key before searching
const PAUSE: Duration = Duration::from_millis(200);
/// What someone looks at only counts for a minute.
const LOOK: Duration = Duration::from_secs(30);
/// How often it is said that someone writes
const WRITING: Duration = Duration::from_secs(3);
/// How many messages are loaded at once
const PART: &str = "60";
const LARGEST_PASTE: u64 = 20 << 20;
/// As many as a message can have
const MOST_FILES: usize = 20;
/// How many people can be chosen from. Others can be searched for.
const MOST_PEOPLE: usize = 200;

enum Input {
    Commands(Vec<Command>),
    End,
}

/// The conversation that is shown
#[derive(Default)]
struct Open {
    messages: Vec<Message>,
    has_more: bool,
    is_loaded: bool,
    is_loading: bool,
    /// Which version of the conversation this is
    version: String,
    /// Where the new ones began when it was opened
    first_unread: Option<String>,
    /// One that was searched for
    goal: Option<String>,
    /// The last one that was marked as read, and how many weren't before that
    marked: (String, u64),
}

/// What a message is an answer to
#[derive(Clone)]
struct Replied {
    id: String,
    name: String,
    text: String,
}

/// What someone is writing in a conversation
#[derive(Clone, Default)]
struct Draft {
    text: String,
    /// What was in the field when it was made
    first: String,
    files: Vec<PathBuf>,
    reply: Option<Replied>,
    /// The message that is changed, and what was written before that
    editing: Option<(String, String)>,
    /// Another field is needed for another text.
    round: u64,
    has_kept: bool,
}

impl Draft {
    fn put(&mut self, text: String) {
        self.first.clone_from(&text);
        self.text = text;
        self.round += 1;
    }
}

enum Sheet {
    /// Whom to write to
    New {
        query: String,
        chosen: Option<String>,
    },
    /// With the messages that have files, once they are known
    Details(Option<Vec<Message>>),
}

#[derive(Clone, PartialEq)]
enum Row {
    Talk(String),
    /// A message, by its place among those that were found
    Found(usize),
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    /// The newest ones, or all from the first one that is there
    All,
    Older,
}

/// What an answer is about
enum Asked {
    Messages(String, Part),
    Found(String),
    Files(String),
    /// What to give back if it couldn't be sent
    Sent(String, Draft),
    /// What to say if it didn't work
    Wish(&'static str),
    Dropped(String),
    /// The type, and how files of it end
    Pasted(&'static str, &'static str),
    /// Where the text is, and its links
    Link(Vec<(std::ops::Range<usize>, String)>),
}

struct App {
    out: SharedOut,
    client: String,
    seq: u64,
    asked: HashMap<u64, Asked>,
    settings: Settings,
    clock: Clock,
    /// What `byo-messages` has
    tree: ObjectTree,
    has_service: bool,
    all: Vec<Conversation>,
    opener: Option<String>,
    /// What each seat has copied elsewhere, and its types
    clips: HashMap<String, (String, String)>,
    copied: Copied,
    current: Option<String>,
    open: Open,
    drafts: HashMap<String, Draft>,
    /// A conversation to show as soon as it is known
    wished: Option<String>,
    /// Whom one could write to before someone wanted to add a person. The next one that is new is shown.
    adds: Option<HashSet<String>>,
    /// Texts and files that others have shared with us, until it is known with whom
    shared: Vec<(String, Vec<PathBuf>)>,
    query: String,
    searches: Option<Instant>,
    found: Vec<Message>,
    sheet: Option<Sheet>,
    is_sheet_new: bool,
    /// The message that a menu, a question or the panel is about
    about: String,
    has_reactions: bool,
    looked: (Option<String>, Option<Instant>),
    said: Option<Instant>,
    badge: u64,
    is_open: bool,
    is_active: bool,
    is_minimized: bool,
    width: f64,
    range: (usize, usize),
    wants_selection: bool,
    view: draw::View,
    is_dirty: bool,
    is_ending: bool,
}

fn has_files(props: &[Prop]) -> bool {
    let types = get(props, "types").unwrap_or_default().split(',');
    types.map(str::trim).any(|t| byo::mime::is_same(t, LIST))
}

/// The text of an answer to `?paste`, or the bytes
fn pasted(props: &[Prop]) -> Vec<u8> {
    match (get(props, "text"), get(props, "path")) {
        (Some(text), _) => text.as_bytes().to_vec(),
        (_, Some(path)) => byo::memory::read(path, LARGEST_PASTE).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Whether a file of someone else can be opened at once. Everything that could be a program is only shown in its folder.
fn is_harmless(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let kind = byo_kit::types::by_name(&name).unwrap_or_default();
    let starts = [
        "image/",
        "audio/",
        "video/",
        "application/vnd.oasis.opendocument.",
        "application/vnd.openxmlformats-officedocument.",
    ];
    let known = [
        "application/pdf",
        "application/zip",
        "application/epub+zip",
        "text/plain",
        "text/markdown",
        "text/csv",
    ];
    // Pictures of this kind can have scripts in them.
    let is_plain = kind != "image/svg+xml"
        && (starts.iter().any(|s| kind.starts_with(s)) || known.contains(&kind));
    is_plain && !byo_kit::component::is_program(path)
}

fn reacted(reaction: &model::Reaction) -> String {
    let mut who = reaction.names.clone();
    if reaction.own {
        who.insert(0, tr!("You").into());
    }
    model::names(&who)
}

/// Keep a picture that was copied, as it has to be a file until all others have it.
fn keep_picture(data: &[u8], end: &str) -> io::Result<PathBuf> {
    let folder = byo_kit::folders::data().join("byo-os/chat/pasted");
    byo_kit::folders::keep_private(&folder)?;
    let path = byo_kit::files::free(&folder, format!("Picture.{end}"));
    byo_kit::files::store(&path, data)?;
    Ok(path)
}

impl App {
    fn new(out: SharedOut, client: String, clock: Clock) -> Self {
        out.batch(|em| {
            em.observe_many(&["opener", "clipboard", "messages", "conversation"])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        byo_kit::formats::observe(&out);
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Chat"),
            &settings::CARDS,
        );
        settings.start(&out);
        Self {
            out,
            client,
            seq: 0,
            asked: HashMap::new(),
            settings,
            clock,
            tree: ObjectTree::new(),
            has_service: false,
            all: Vec::new(),
            opener: None,
            clips: HashMap::new(),
            copied: Copied::default(),
            current: None,
            open: Open::default(),
            drafts: HashMap::new(),
            adds: None,
            wished: None,
            shared: Vec::new(),
            query: String::new(),
            searches: None,
            found: Vec::new(),
            sheet: None,
            is_sheet_new: false,
            about: String::new(),
            has_reactions: false,
            looked: (None, None),
            said: None,
            badge: 0,
            is_open: false,
            is_active: false,
            is_minimized: false,
            width: 0.0,
            range: (0, 0),
            wants_selection: false,
            view: draw::View::default(),
            is_dirty: true,
            is_ending: false,
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn ask(&mut self, kind: &str, target: &str, props: &[Prop], what: Asked) {
        self.seq += 1;
        let seq = self.seq;
        self.asked.insert(seq, what);
        self.out.batch(|em| em.request(kind, seq, target, props));
    }

    /// Have the service do something. `problem` is the title of the message if it can't.
    fn wish(&mut self, kind: &str, props: &[Prop], problem: &'static str) {
        self.ask(kind, MESSAGES, props, Asked::Wish(problem));
    }

    fn find(&self, id: &str) -> Option<&Conversation> {
        self.all.iter().find(|c| c.id == id)
    }

    fn conversation(&self) -> Option<&Conversation> {
        self.find(self.current.as_ref()?)
    }

    fn draft(&self) -> Option<&Draft> {
        self.drafts.get(self.current.as_ref()?)
    }

    fn draft_mut(&mut self) -> Option<&mut Draft> {
        self.drafts.get_mut(self.current.as_ref()?)
    }

    fn message(&self, id: &str) -> Option<&Message> {
        self.open.messages.iter().find(|m| m.id == id)
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    // -- Lists ------------------------------------------------------------------------------------

    /// What is in the sidebar
    fn rows(&self) -> Vec<Row> {
        let query = find::simplify(self.query.trim());
        if query.is_empty() {
            let is_shown = |c: &&Conversation| {
                !c.is_empty
                    || Some(&c.id) == self.current.as_ref()
                    || self.drafts.get(&c.id).is_some_and(|d| !d.text.is_empty())
            };
            let shown = self.all.iter().filter(is_shown);
            return shown.map(|c| Row::Talk(c.id.clone())).collect();
        }
        let is_it = |c: &&Conversation| {
            let mut names = c.names.iter().chain([&c.title]);
            names.any(|n| find::simplify(n).contains(&query))
        };
        let talks = self
            .all
            .iter()
            .filter(is_it)
            .map(|c| Row::Talk(c.id.clone()));
        talks.chain((0..self.found.len()).map(Row::Found)).collect()
    }

    /// Whom one can write to, in the sheet
    fn people(&self) -> Vec<&Conversation> {
        let Some(Sheet::New { query, .. }) = &self.sheet else {
            return Vec::new();
        };
        let query = find::simplify(query.trim());
        let mut all: Vec<_> = self.all.iter().filter(|c| !c.is_closed).collect();
        all.retain(|c| find::simplify(&c.title).contains(&query));
        all.sort_by(|a, b| find::compare_names(&a.title, &b.title));
        all.truncate(MOST_PEOPLE);
        all
    }

    fn last_to_edit(&self) -> Option<&Message> {
        let mut all = self.open.messages.iter().rev();
        all.find(|m| m.own && !m.gone && !m.text.is_empty())
    }

    // -- The service ------------------------------------------------------------------------------

    /// Its objects are different.
    fn learn(&mut self) {
        self.has_service = !self.tree.objects_of_type("messages").is_empty();
        let all = self.tree.objects_of_type("conversation");
        self.all = all.into_iter().filter_map(Conversation::read).collect();
        model::sort(&mut self.all);
        self.is_dirty = true;
        if !self.has_service {
            // It comes back with everything, and what was asked for won't be answered.
            self.open.is_loading = false;
            self.open.version.clear();
            self.looked = (None, None);
        }
        if self.has_service && self.current.is_some() && self.conversation().is_none() {
            self.choose(None);
        }
        if let Some(wished) = self.wished.take_if(|w| self.all.iter().any(|c| c.id == *w)) {
            self.choose(Some(wished));
        }
        let is_new = |c: &&Conversation, known: &HashSet<_>| !c.is_group && !known.contains(&c.id);
        let added = self.adds.as_ref();
        let added = added.and_then(|known| self.all.iter().find(|c| is_new(c, known)));
        if let Some(added) = added.map(|c| c.id.clone()) {
            self.choose(Some(added));
        }
        let unread: u64 = self
            .all
            .iter()
            .filter(|c| !c.is_muted)
            .map(|c| c.unread)
            .sum();
        if self.badge != unread {
            self.badge = unread;
            let badge = [val("badge", unread.to_string())];
            self.page(|page| page.patch("app", "main", &badge));
        }
        self.load();
    }

    /// Ask for the messages of the conversation, if there is anything new in it.
    fn load(&mut self) {
        let Some(one) = self.conversation() else {
            return;
        };
        if self.open.is_loading || !self.is_open || self.open.version == one.version {
            return;
        }
        let (talk, version) = (one.id.clone(), one.version.clone());
        let first = self.open.messages.first().map(|m| m.id.clone());
        let first = first.or_else(|| self.open.goal.clone());
        let from = match first {
            Some(first) => val("from", first),
            None => val("limit", PART),
        };
        self.open.version = version;
        self.open.is_loading = true;
        let props = [val("conversation", &*talk), from];
        self.ask(
            "messages",
            MESSAGES,
            &props,
            Asked::Messages(talk, Part::All),
        );
    }

    /// Ask for older messages, if someone is about to see the first one.
    fn load_older(&mut self) {
        let is_wanted = self.open.has_more && self.open.is_loaded && !self.open.is_loading;
        if !is_wanted || !self.view.is_near_start() {
            return;
        }
        let (Some(talk), Some(first)) = (self.current.clone(), self.open.messages.first()) else {
            return;
        };
        let props = [
            val("conversation", &*talk),
            val("before", &*first.id),
            val("limit", PART),
        ];
        self.open.is_loading = true;
        self.ask(
            "messages",
            MESSAGES,
            &props,
            Asked::Messages(talk, Part::Older),
        );
    }

    fn loaded(&mut self, talk: &str, part: Part, props: &[Prop]) {
        // Someone may look at another one by now.
        if self.current.as_deref() != Some(talk) || !self.open.is_loading {
            return;
        }
        self.open.is_loading = false;
        let found = get(props, "messages").and_then(model::read_messages);
        let Some(found) = found.filter(|_| !has(props, "error")) else {
            let why = get(props, "error").unwrap_or("its answer makes no sense");
            tracing::warn!("the messages can't be loaded: {why}");
            // It isn't tried again before anything is different.
            self.open.has_more &= part != Part::Older;
            if self.open.messages.is_empty() && self.open.goal.take().is_some() {
                // The one that was searched for is gone.
                self.view.leave();
                self.open.version.clear();
                self.load();
            }
            return;
        };
        self.open.has_more = has(props, "more");
        match part {
            Part::Older => {
                self.view.grow();
                model::put_before(&mut self.open.messages, found);
            }
            Part::All => {
                self.open.messages = found;
                if !self.open.is_loaded {
                    self.open.first_unread = get(props, "first-unread").map(str::to_owned);
                }
            }
        }
        self.open.is_loaded = true;
        // More may have come since it was asked.
        self.load();
    }

    /// Say that all of it is read, if someone sees it.
    fn mark_read(&mut self) {
        let is_seen = self.is_open && self.is_active && !self.is_minimized && !self.view.is_away;
        let (Some(one), Some(last)) = (self.conversation(), self.open.messages.last()) else {
            return;
        };
        let marked = (last.id.clone(), one.unread);
        if !is_seen || one.unread == 0 || !self.open.is_loaded || self.open.marked == marked {
            return;
        }
        let props = [val("conversation", &*one.id), val("message", &*last.id)];
        self.open.marked = marked;
        self.page(|page| page.message("mark-read", MESSAGES, &props));
    }

    /// Say which conversation someone looks at. There are no notifications for that one.
    fn look(&mut self) {
        let is_seen = self.is_open && self.is_active && !self.is_minimized;
        let now = self.current.clone().filter(|_| is_seen);
        let is_old = self.looked.1.is_none_or(|time| time.elapsed() >= LOOK);
        if !self.has_service || (self.looked.0 == now && (now.is_none() || !is_old)) {
            return;
        }
        let props = [val("conversation", now.as_deref().unwrap_or_default())];
        self.page(|page| page.message("look", MESSAGES, &props));
        self.looked = (now, Some(Instant::now()));
    }

    fn search(&mut self) {
        self.searches = None;
        let query = self.query.trim().to_owned();
        if query.chars().count() < 2 {
            self.found.clear();
            self.is_dirty = true;
            return;
        }
        let props = [val("text", &*query), val("limit", "50")];
        self.ask("find", MESSAGES, &props, Asked::Found(query));
    }

    // -- The window -------------------------------------------------------------------------------

    fn show(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.is_active = true;
        self.page(draw::window);
        self.is_dirty = true;
        self.load();
    }

    fn close(&mut self) {
        self.settings.close(&self.out);
        self.is_open = false;
        self.look();
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
        self.is_ending = true;
    }

    fn draw(&mut self) {
        self.is_dirty = false;
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
            self.mark_read();
        }
        self.look();
    }

    fn focus(&mut self, seat: &str) {
        if !self.is_open || self.sheet.is_some() {
            return;
        }
        // It may not be there yet.
        self.draw();
        let can_write = self.conversation().is_some_and(|c| !c.is_closed);
        let place = match (&self.current, self.draft()) {
            (Some(talk), Some(draft)) if can_write => format!("say-{}-{talk}", draft.round),
            _ => "body".to_owned(),
        };
        self.page(|page| page.focus(&place, seat));
    }

    /// Something didn't work.
    fn tell(&mut self, title: &str, why: &str) {
        let alert = Alert::new(title).text(&cut(why, 300)).parent("w");
        self.page(|page| alert.put("problem", page));
    }

    fn open_sheet(&mut self, sheet: Sheet) {
        self.sheet = Some(sheet);
        self.is_sheet_new = true;
        self.is_dirty = true;
    }

    fn close_sheet(&mut self) {
        if self.sheet.take().is_some() {
            self.shared.clear();
            self.focus("");
        }
        self.is_dirty = true;
    }

    /// It only has the ID of a conversation, as addresses are kept, and others can see them.
    fn route(&self) -> String {
        let parts = self.current.iter().flat_map(|id| ["conversations", id]);
        routes::of(parts)
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn navigate(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let talk = match parts.as_slice() {
            [] => None,
            ["conversations", id] if self.find(id).is_some() => Some((*id).to_owned()),
            _ => return false,
        };
        self.choose(talk);
        true
    }

    fn choose(&mut self, talk: Option<String>) {
        // Whoever does something else in the meantime isn't interrupted.
        self.adds = None;
        self.is_dirty = true;
        if self.current != talk {
            self.change(talk);
            self.load();
        }
    }

    fn change(&mut self, talk: Option<String>) {
        self.close_reactions();
        self.open = Open::default();
        self.view.leave();
        if let Some(talk) = &talk {
            let draft = self.drafts.entry(talk.clone()).or_default();
            let text = std::mem::take(&mut draft.text);
            draft.put(text);
        }
        self.current = talk;
    }

    /// Show a message that was found, or that was answered.
    fn go_to(&mut self, talk: String, message: &str) {
        if self.current.as_ref() != Some(&talk) {
            self.change(Some(talk));
        }
        self.open.goal = Some(message.to_owned());
        self.view.goal = Some(message.to_owned());
        self.view.is_away = true;
        self.is_dirty = true;
        if self.open.is_loaded && self.message(message).is_none() {
            // All from there on has to be loaded.
            let goal = self.open.goal.take();
            self.open = Open {
                goal,
                ..Open::default()
            };
        }
        // Another answer may be on its way, which doesn't have it. It isn't waited for any more.
        if self.open.messages.is_empty() {
            self.asked.retain(|_, a| !matches!(a, Asked::Messages(..)));
            self.open.is_loading = false;
            self.open.version.clear();
        }
        self.load();
    }

    fn step(&mut self, by: isize) {
        let shown: Vec<_> = self
            .all
            .iter()
            .filter(|c| !c.is_empty)
            .map(|c| &c.id)
            .collect();
        if shown.is_empty() {
            return;
        }
        let at = shown
            .iter()
            .position(|id| Some(*id) == self.current.as_ref());
        let last = shown.len() - 1;
        let new = match at {
            Some(at) => at.saturating_add_signed(by).min(last),
            None if by < 0 => last,
            None => 0,
        };
        let new = shown[new].clone();
        self.choose(Some(new));
    }

    // -- Writing ----------------------------------------------------------------------------------

    fn send(&mut self) {
        let can_write = self.conversation().is_some_and(|c| !c.is_closed);
        let Some(talk) = self
            .current
            .clone()
            .filter(|_| can_write && self.has_service)
        else {
            return;
        };
        let Some(draft) = self.drafts.get_mut(&talk) else {
            return;
        };
        let text = draft.text.trim().to_owned();
        if text.is_empty() && draft.files.is_empty() {
            return;
        }
        let old = draft.clone();
        let editing = draft.editing.take();
        draft.put(
            editing
                .as_ref()
                .map_or(String::new(), |(_, before)| before.clone()),
        );
        if let Some((id, _)) = editing {
            let props = [val("message", id), val("text", text)];
            self.ask("edit", MESSAGES, &props, Asked::Sent(talk.clone(), old));
        } else {
            draft.files.clear();
            let mut props = vec![val("conversation", &*talk), val("text", text)];
            if !old.files.is_empty() {
                let paths = old.files.iter().map(|p| p.to_string_lossy());
                props.push(val("paths", paths.collect::<Vec<_>>().join("\n")));
            }
            props.extend(draft.reply.take().map(|r| val("reply", r.id)));
            self.open.first_unread = None;
            self.ask("write", MESSAGES, &props, Asked::Sent(talk.clone(), old));
            self.view.follow();
        }
        self.said = None;
        self.keep_draft(&talk);
        self.is_dirty = true;
        // The new field needs the focus of the old one.
        self.focus("");
    }

    /// It couldn't be sent, so whoever has written it gets it back.
    fn give_back(&mut self, talk: &str, old: Draft, why: &str) {
        let title = match old.editing.is_some() {
            true => tr!("The message couldn’t be changed"),
            false => tr!("The message couldn’t be sent"),
        };
        let draft = self.drafts.entry(talk.to_owned()).or_default();
        // What was written since comes after it.
        let parts = [old.text.as_str(), draft.text.trim()];
        let parts: Vec<_> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        let text = match old.editing.is_some() {
            true => old.text.clone(),
            false => parts.join("\n\n"),
        };
        let round = draft.round;
        *draft = Draft {
            round,
            has_kept: draft.has_kept,
            ..old
        };
        draft.put(text);
        self.keep_draft(talk);
        self.tell(title, why);
        self.is_dirty = true;
    }

    fn edit(&mut self, id: &str) {
        let Some(message) = self.message(id).filter(|m| m.own && !m.gone) else {
            return;
        };
        let text = message.text.clone();
        let Some(draft) = self.draft_mut() else {
            return;
        };
        let before = match draft.editing.take() {
            Some((_, before)) => before,
            None => std::mem::take(&mut draft.text),
        };
        draft.editing = Some((id.to_owned(), before));
        draft.put(text);
        self.is_dirty = true;
    }

    fn reply(&mut self, id: &str) {
        let Some(message) = self.message(id).filter(|m| !m.gone) else {
            return;
        };
        let text = match (message.text.is_empty(), message.files.first()) {
            (true, Some(file)) => file.name.clone(),
            _ => cut(&message.text.replace('\n', " "), 200),
        };
        let name = if message.own {
            "yourself".into()
        } else {
            message.name.clone()
        };
        let id = id.to_owned();
        self.stop_editing();
        if let Some(draft) = self.draft_mut() {
            draft.reply = Some(Replied { id, name, text });
        }
        self.is_dirty = true;
    }

    /// Returns whether there was anything to stop.
    fn stop_editing(&mut self) -> bool {
        let Some(draft) = self.draft_mut() else {
            return false;
        };
        let editing = draft.editing.take();
        let is_it = editing.is_some() || draft.reply.take().is_some();
        if let Some((_, before)) = editing {
            draft.put(before);
        }
        self.is_dirty |= is_it;
        is_it
    }

    fn attach(&mut self, paths: Vec<PathBuf>) {
        let can_write = self.conversation().is_some_and(|c| !c.is_closed);
        let Some(draft) = self.draft_mut().filter(|_| can_write) else {
            return;
        };
        let mut problem = None;
        for path in paths {
            // An edit has no files.
            if draft.editing.is_some() || draft.files.contains(&path) {
                continue;
            }
            if path.is_dir() {
                problem = Some(tr!("Compress a folder to send it."));
            } else if draft.files.len() >= MOST_FILES {
                problem = Some(tr!("A message can have up to 20 files."));
            } else {
                draft.files.push(path);
            }
        }
        if let Some(why) = problem {
            self.tell(tr!("Not everything could be attached"), why);
        }
        self.is_dirty = true;
    }

    fn typed(&mut self, talk: &str, round: u64, text: &str) {
        let Some(draft) = self.drafts.get_mut(talk).filter(|d| d.round == round) else {
            return;
        };
        text.clone_into(&mut draft.text);
        let is_new = !text.trim().is_empty() && draft.editing.is_none();
        self.keep_draft(talk);
        if is_new && self.said.is_none_or(|time| time.elapsed() >= WRITING) {
            self.said = Some(Instant::now());
            let props = [val("conversation", talk)];
            self.page(|page| page.message("writing", MESSAGES, &props));
        }
    }

    /// What is written but not sent survives a crash of ours.
    fn keep_draft(&mut self, talk: &str) {
        let Some(draft) = self.drafts.get_mut(talk) else {
            return;
        };
        // The text of a message that is changed is still there anyway.
        let text = match &draft.editing {
            Some((_, before)) => before.clone(),
            None => draft.text.clone(),
        };
        let (had, has) = (draft.has_kept, !text.is_empty());
        draft.has_kept = has;
        let id = format!("draft-{talk}");
        if has {
            self.page(|page| page.put("state", &id, &[val("text", text)]));
        } else if had {
            self.page(|page| page.remove("state", &id));
        }
    }

    fn restore_draft(&mut self, id: &str, props: &[Prop]) {
        let Some(talk) = bare(id).strip_prefix("draft-") else {
            return;
        };
        let draft = self.drafts.entry(talk.to_owned()).or_default();
        if draft.text.is_empty() {
            draft.put(get(props, "text").unwrap_or_default().to_owned());
        }
        draft.has_kept = true;
        self.is_dirty = true;
    }

    /// Someone shares something with us. It goes into what they write, and nothing is sent before they do that.
    fn receive(&mut self, props: &[Prop]) -> bool {
        let of = |name| get(props, name).unwrap_or_default().trim();
        let parts = [of("text"), of("url")];
        let parts = parts.into_iter().filter(|p| !p.is_empty());
        let text = parts.collect::<Vec<_>>().join("\n");
        let paths: Vec<_> = of("paths").lines().map(PathBuf::from).collect();
        if text.is_empty() && paths.is_empty() {
            return false;
        }
        self.show();
        self.shared.push((text, paths));
        self.open_sheet(Sheet::New {
            query: String::new(),
            chosen: self.current.clone(),
        });
        true
    }

    fn add_shared(&mut self) {
        for (text, paths) in std::mem::take(&mut self.shared) {
            self.stop_editing();
            if let Some(draft) = self.draft_mut().filter(|_| !text.is_empty()) {
                let parts = [draft.text.trim(), &*text];
                let parts: Vec<_> = parts.into_iter().filter(|p| !p.is_empty()).collect();
                let all = parts.join("\n\n");
                draft.put(all);
            }
            self.attach(paths);
        }
        if let Some(talk) = self.current.clone() {
            self.keep_draft(&talk);
        }
    }

    // -- The clipboard and files ------------------------------------------------------------------

    /// Files or a picture that were copied elsewhere. Returns whether there are any. If there is text, the field gets that.
    fn paste(&mut self, seat: &str) -> bool {
        let Some((clip, types)) = self.clips.get(seat).cloned() else {
            return false;
        };
        let has = |wanted: &str| {
            types
                .split(',')
                .any(|t| byo::mime::is_same(t.trim(), wanted))
        };
        if has(LIST) {
            self.ask(
                "paste",
                &clip,
                &[val("type", LIST)],
                Asked::Pasted(LIST, ""),
            );
            return true;
        }
        let picture = PICTURES.into_iter().find(|(kind, _)| has(kind));
        let Some((kind, end)) = picture.filter(|_| !has("text/plain")) else {
            return false;
        };
        self.ask(
            "paste",
            &clip,
            &[val("type", kind)],
            Asked::Pasted(kind, end),
        );
        true
    }

    /// Someone has copied something.
    fn clipboard(&mut self, id: &str, props: &[Prop]) {
        let is_own = id.split_once(':').is_none_or(|(c, _)| c == self.client);
        if is_own || has(props, "primary") {
            return;
        }
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let types = get(props, "types").unwrap_or_default().to_owned();
        self.clips.insert(seat, (id.to_owned(), types));
        // There is only one at a time.
        let mut page = Page::new(());
        self.copied.drop(&mut page);
        page.send(&self.out);
    }

    fn copy(&mut self, text: String, seat: &str) {
        self.clips.remove(seat);
        let mut page = Page::new(());
        self.copied.put(&mut page, text, seat);
        page.send(&self.out);
    }

    fn open_with(&mut self, name: &'static str, value: &str, event: &[Prop]) {
        let mut props = vec![val(name, value)];
        props.extend(opening::asked_by(event));
        if let Some(opener) = self.opener.clone() {
            self.ask(
                "open",
                &opener,
                &props,
                Asked::Wish(tr!("The item couldn’t be opened")),
            );
        }
    }

    fn show_in_files(&mut self, path: &str, event: &[Prop]) {
        let mut props = vec![val("paths", path)];
        props.extend(opening::asked_by(event));
        self.ask(
            "launch",
            "apps:byo-explorer",
            &props,
            Asked::Wish(tr!("Files couldn’t be opened")),
        );
    }

    /// Devices has a sheet for that, which nobody else can open.
    fn add_person(&mut self, event: &[Prop]) {
        let mut props = vec![val("action", "add-person")];
        props.extend(opening::asked_by(event));
        self.adds = Some(self.all.iter().map(|c| c.id.clone()).collect());
        let problem = Asked::Wish(tr!("Devices couldn’t be opened"));
        self.ask("launch", "apps:byo-device-center", &props, problem);
    }

    /// Someone has pressed a file of a message.
    fn open_file(&mut self, message: &str, n: usize, event: &[Prop]) {
        let is_it = |m: &&Message| m.id == message;
        let mut found = self.message(message);
        if let Some(Sheet::Details(Some(files))) = &self.sheet {
            found = found.or_else(|| files.iter().find(is_it));
        }
        let Some((file, is_own)) = found.and_then(|m| Some((m.files.get(n)?.clone(), m.own)))
        else {
            return;
        };
        match &file.path {
            Some(path) if is_own || is_harmless(Path::new(path)) => {
                self.open_with("paths", path, event);
            }
            Some(path) => self.show_in_files(path, event),
            None if draw::can_save(&file) => self.save(message, n),
            None => {}
        }
    }

    fn save(&mut self, message: &str, n: usize) {
        let props = [val("message", message), val("file", n.to_string())];
        self.wish("save", &props, tr!("The file couldn’t be saved"));
    }

    // -- What messages have in their menu ---------------------------------------------------------

    fn open_menu(&mut self, id: &str, event: &[Prop]) {
        let can_write = self.conversation().is_some_and(|c| !c.is_closed);
        let is_group = self.conversation().is_some_and(|c| c.is_group);
        let Some(message) = self.message(id) else {
            return;
        };
        let has_text = !message.text.is_empty();
        // In a group, nothing else says who has reacted.
        let signs = message.reactions.iter().filter(|_| is_group).take(10);
        let signs = signs
            .enumerate()
            .map(|(i, r)| (format!("who-{i}"), format!("{} {}", r.with, reacted(r))));
        let signs: Vec<(String, String)> = signs.collect();
        let mut items: Vec<context::Item> = Vec::new();
        if !message.gone {
            items.extend([
                ("reply", tr!("Reply"), can_write),
                ("react", tr!("Add Reaction…"), can_write),
                ("-", "", true),
                ("copy", tr!("Copy"), has_text),
                (
                    "share",
                    tr!("Share…"),
                    has_text || message.files.iter().any(|f| f.path.is_some()),
                ),
            ]);
        }
        if message.state == "failed" {
            items.push(("again", tr!("Send Again"), true));
        }
        if message.own && !message.gone {
            items.extend([
                ("-", "", true),
                ("edit", tr!("Edit"), can_write && has_text),
                ("delete", tr!("Delete…"), true),
            ]);
        }
        if items.is_empty() {
            return;
        }
        if !signs.is_empty() {
            items.push(("-", "", true));
            items.extend(
                signs
                    .iter()
                    .map(|(name, label)| (name.as_str(), label.as_str(), false)),
            );
        }
        id.clone_into(&mut self.about);
        self.page(|page| context::open("popup", event, &items, page));
    }

    fn act_on_message(&mut self, name: &str, seat: &str) {
        let id = self.about.clone();
        let Some(message) = self.message(&id).cloned() else {
            return;
        };
        match name {
            "reply" => {
                self.reply(&id);
                self.focus(seat);
            }
            "react" => {
                self.close_reactions();
                self.has_reactions = true;
                self.page(|page| {
                    draw::reactions(&id, page);
                    page.focus("react-find", seat);
                });
            }
            "copy" => self.copy(message.text, seat),
            "share" => {
                let paths: Vec<_> = message
                    .files
                    .iter()
                    .filter_map(|f| f.path.as_deref())
                    .collect();
                let mut what = Vec::new();
                what.extend((!paths.is_empty()).then(|| val("paths", paths.join("\n"))));
                what.extend((!message.text.is_empty()).then(|| val("text", &*message.text)));
                self.page(|page| byo_kit::share::ask("share", "w", what, seat, page));
            }
            "again" => self.wish(
                "retry",
                &[val("message", id)],
                tr!("The message couldn’t be sent"),
            ),
            "edit" => {
                self.edit(&id);
                self.focus(seat);
            }
            "delete" => {
                let is_group = self.conversation().is_some_and(|c| c.is_group);
                let text = if is_group {
                    tr!(
                        "The devices of everyone in this group are asked to delete it, too. Someone may have read it already. You can’t undo this action."
                    )
                } else {
                    tr!(
                        "The devices of the other person are asked to delete it, too. Someone may have read it already. You can’t undo this action."
                    )
                };
                let alert = Alert::new(tr!("Delete this message?")).text(text);
                let alert = alert.danger("delete", tr!("Delete")).cancel().parent("w");
                self.page(|page| alert.put("ask-delete", page));
            }
            _ => {}
        }
    }

    fn react(&mut self, id: &str, with: &str, is_on: bool) {
        let props = [
            val("message", id),
            val("with", with),
            val("on", is_on.to_string()),
        ];
        self.wish("react", &props, tr!("The reaction couldn’t be added"));
    }

    fn close_reactions(&mut self) {
        if std::mem::take(&mut self.has_reactions) {
            self.page(|page| page.remove(byo_kit::floating::KIND, "react"));
        }
    }

    fn set_flag(&mut self, kind: &'static str, is_on: bool) {
        if let Some(talk) = self.current.clone() {
            let props = [val("conversation", talk), val("on", is_on.to_string())];
            self.wish(kind, &props, tr!("The conversation couldn’t be changed"));
        }
    }

    // -- Commands and events ----------------------------------------------------------------------

    /// Something from the menu or the toolbar. Returns whether there was something to do.
    fn act(&mut self, name: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        self.is_dirty = true;
        match name {
            "new" | "new-bar" | "new-too" | "new-here" => {
                self.shared.clear();
                self.open_sheet(Sheet::New {
                    query: String::new(),
                    chosen: None,
                });
            }
            "add-person" => self.add_person(props),
            "details" => {
                let Some(talk) = self.current.clone() else {
                    return false;
                };
                self.open_sheet(Sheet::Details(None));
                let props = [val("conversation", &*talk)];
                self.ask("files", MESSAGES, &props, Asked::Files(talk));
            }
            "attach" => {
                if self.conversation().is_none_or(|c| c.is_closed) {
                    return false;
                }
                let props = [
                    val("mode", "open"),
                    val("parent", "w"),
                    flag("multiple"),
                    val("title", tr!("Attach Files")),
                ];
                self.page(|page| page.put("file-dialog", "ask", &props));
            }
            "send" => self.send(),
            "cancel" => {
                self.stop_editing();
                self.focus(seat);
            }
            "edit-last" => {
                let Some(id) = self.last_to_edit().map(|m| m.id.clone()) else {
                    return false;
                };
                self.edit(&id);
                self.focus(seat);
            }
            "pin" | "mute" => {
                let Some(one) = self.conversation() else {
                    return false;
                };
                let (kind, is_on) = match name {
                    "pin" => ("pin", !one.is_pinned),
                    _ => ("mute", !one.is_muted),
                };
                self.set_flag(kind, is_on);
            }
            "find" => {
                if self.is_narrow() {
                    self.choose(None);
                    self.draw();
                }
                self.page(|page| page.focus("find", seat));
            }
            "next" => self.step(1),
            "previous" => self.step(-1),
            "end" => self.view.follow(),
            "back" => self.choose(None),
            "settings" => self.settings.show(seat, &self.out),
            "toolbar" => {
                let props = [val("seat", seat)];
                self.page(|page| page.message("customize", "bar-top", &props));
            }
            "close" => self.close(),
            _ => return false,
        }
        true
    }

    /// A button of a sheet
    fn sheet_act(&mut self, name: &str, props: &[Prop]) {
        match (name, &self.sheet) {
            (
                "yes",
                Some(Sheet::New {
                    chosen: Some(talk), ..
                }),
            ) => {
                let talk = talk.clone();
                self.sheet = None;
                self.choose(Some(talk));
                self.add_shared();
                self.is_dirty = true;
                self.focus(get(props, "seat").unwrap_or_default());
            }
            ("add", _) => self.add_person(props),
            ("devices", _) => {
                let who = self
                    .conversation()
                    .map(|c| format!("byo-settings:people?id={}", encode_part(&c.who)));
                if let Some(who) = who {
                    self.open_with("url", &who, props);
                }
            }
            ("no", _) => self.close_sheet(),
            _ => {}
        }
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        self.is_dirty = true;
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window | Heard::Changed { .. } => return true,
        }
        match (id, kind) {
            ("main", "open") => {
                self.show();
                self.open_address(get(props, "url").unwrap_or_default());
            }
            ("main", "share") => return self.receive(props),
            ("main", "activate") => self.show(),
            ("main", "action") => {
                self.show();
                return self.act(get(props, "name").unwrap_or_default(), props);
            }
            ("main", "quit") | ("w", "close") => self.close(),
            ("w", "configure") => {
                // Rows have another height there.
                byo_kit::device::configured("w", props);
                self.is_active = has(props, "active");
                self.is_minimized = has(props, "minimized");
                self.page(|page| page.resize("w", props));
            }
            // On a phone, that would bring up the keyboard, although someone may only want to read.
            ("w", "activate") if byo_kit::device::is_phone("w") => {
                self.page(|page| page.focus("body", seat));
            }
            ("w", "activate") => self.focus(seat),
            ("sheet", "close") => self.close_sheet(),
            ("sheet", "configure") => self.page(|page| page.resize("sheet", props)),
            ("sheet-body", "keydown") => match get(props, "key") {
                Some("Escape") => self.close_sheet(),
                Some("Enter") if matches!(self.sheet, Some(Sheet::New { .. })) => {
                    self.sheet_act("yes", props);
                }
                _ => return false,
            },
            ("body", "keydown") => return self.key(props),
            ("split", "navigate") => {
                return self.navigate(get(props, "route").unwrap_or_default());
            }
            ("split", "back") => return self.act("back", props),
            ("body", "resize") => self.width = number(props, "width").unwrap_or(0.0),
            ("body", "dragover") => return self.draft().is_some() && has_files(props),
            ("body", "drop") => {
                let drag = get(props, "drag").unwrap_or_default().to_owned();
                let kind = [val("type", LIST)];
                self.ask("paste", &drag.clone(), &kind, Asked::Dropped(drag));
            }
            ("composer", "keydown") => return self.composer_key(props),
            ("talk", "scroll") => {
                self.view.scrolled(props);
                self.load_older();
            }
            ("talk", "resize") => {
                if let Some(by) = self.view.resized(props) {
                    let by = [val("dy", by.to_string())];
                    self.page(|page| page.message("scroll-by", "talk", &by));
                }
                self.load_older();
            }
            ("ask", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", "ask"));
                let paths = get(props, "paths").unwrap_or_default().lines();
                self.attach(paths.map(PathBuf::from).collect());
                self.focus(seat);
            }
            ("find", "input") => {
                value.clone_into(&mut self.query);
                self.searches = Some(Instant::now() + PAUSE);
            }
            ("list", "range") => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                self.range = (at("first"), at("last").saturating_add(1));
            }
            ("list", "select" | "open") => self.select(props),
            ("list-box", "pointerdown") => return self.list_menu(props),
            ("people", "select" | "open") => {
                let at = get(props, "selected").or(get(props, "index"));
                let at = at.and_then(|s| s.parse::<usize>().ok());
                let new = at.and_then(|i| Some(self.people().get(i)?.id.clone()));
                if let Some(Sheet::New { chosen, .. }) = &mut self.sheet {
                    *chosen = new;
                }
                if kind == "open" {
                    self.sheet_act("yes", props);
                }
            }
            ("new-find", "input") => {
                if let Some(Sheet::New { query, chosen }) = &mut self.sheet {
                    value.clone_into(query);
                    *chosen = None;
                }
                // Then Return is enough.
                let first = self.people().first().map(|c| c.id.clone());
                if let Some(Sheet::New { query, chosen }) = &mut self.sheet {
                    *chosen = first.filter(|_| !query.trim().is_empty());
                }
            }
            ("switch-pin", "change") => self.set_flag("pin", get(props, "checked") == Some("true")),
            ("switch-mute", "change") => {
                self.set_flag("mute", get(props, "checked") == Some("true"));
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("problem", "press") => self.page(|page| page.remove("alert", "problem")),
            ("ask-delete", "press") => {
                self.page(|page| page.remove("alert", "ask-delete"));
                if Answer::of(props).button == "delete" {
                    let props = [val("message", &*self.about)];
                    self.wish("delete", &props, tr!("The message couldn’t be deleted"));
                }
            }
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("react", "close") => self.close_reactions(),
            ("react-find", "input") => {
                let props = [val("text", value)];
                self.page(|page| page.patch("character-view", "chars", &props));
            }
            ("chars", "open") => {
                let with = get(props, "text").unwrap_or_default().to_owned();
                self.close_reactions();
                self.react(&self.about.clone(), &with, true);
            }
            _ => return self.part_event(kind, id, props),
        }
        true
    }

    /// The same for those with more in their IDs
    fn part_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let Some((start, rest)) = id.split_once('-') else {
            return false;
        };
        // Most have a number, and then what it is a part of.
        let (n, of) = rest.split_once('-').unwrap_or((rest, ""));
        let n: usize = n.parse().unwrap_or(usize::MAX);
        match (start, kind) {
            ("do" | "menu", "press" | "activate") => return self.act(rest, props),
            ("sheet", "press") => self.sheet_act(rest, props),
            ("pop", "activate") => match rest.strip_prefix("list-") {
                Some(name) => self.act_on_talk(name),
                None => self.act_on_message(rest, seat),
            },
            ("say", "input") => {
                let text = get(props, "value").unwrap_or_default();
                self.typed(of, n as u64, text);
            }
            ("without", "press") => {
                if let Some(draft) = self.draft_mut().filter(|d| n < d.files.len()) {
                    draft.files.remove(n);
                }
            }
            ("bub", "pointerdown") => {
                if get(props, "button") != Some("2") {
                    return false;
                }
                self.open_menu(rest, props);
            }
            ("quo", "click") => {
                let to = self
                    .message(rest)
                    .and_then(|m| Some(m.reply.as_ref()?.id.clone()));
                if let (Some(talk), Some(to)) = (self.current.clone(), to) {
                    self.go_to(talk, &to);
                }
            }
            ("prose", "click") => {
                let Some(message) = self.message(rest) else {
                    return false;
                };
                let links = model::links(&message.text);
                let point = ["client-x", "client-y"];
                let point = point.map(|n| val(n, get(props, n).unwrap_or("0")));
                self.ask("text-hit", id, &point, Asked::Link(links));
            }
            ("file" | "shared", "click") => self.open_file(of, n, props),
            ("save", "press") => self.save(of, n),
            ("sign", "press") => {
                let found = self.message(of).and_then(|m| m.reactions.get(n)).cloned();
                if let Some(reaction) = found {
                    self.react(of, &reaction.with, !reaction.own);
                }
            }
            ("quick", "press") => {
                let Some(with) = draw::QUICK.get(n) else {
                    return false;
                };
                self.close_reactions();
                self.react(&self.about.clone(), with, true);
            }
            _ => return false,
        }
        true
    }

    fn select(&mut self, props: &[Prop]) {
        let at = get(props, "selected").or(get(props, "index"));
        let at = at.and_then(|s| s.parse::<usize>().ok());
        let row = at.and_then(|i| self.rows().get(i).cloned());
        match row {
            Some(Row::Talk(talk)) => self.choose(Some(talk)),
            Some(Row::Found(n)) => {
                if let Some(found) = self.found.get(n).cloned()
                    && self.find(&found.conversation).is_some()
                {
                    self.go_to(found.conversation, &found.id);
                }
            }
            None => self.wants_selection = true,
        }
    }

    /// The menu of a conversation in the sidebar
    fn list_menu(&mut self, props: &[Prop]) -> bool {
        if !context::is_wanted(props, "item-") {
            return false;
        }
        let target = bare(get(props, "target").unwrap_or_default());
        let at = target
            .strip_prefix("item-")
            .and_then(|i| i.parse::<usize>().ok());
        let row = at.and_then(|i| self.rows().get(i).cloned());
        let Some(Row::Talk(talk)) = row else {
            return false;
        };
        let Some(one) = self.find(&talk) else {
            return false;
        };
        let items = [
            (
                "list-pin",
                if one.is_pinned {
                    tr!("Unpin")
                } else {
                    tr!("Pin")
                },
                true,
            ),
            (
                "list-mute",
                if one.is_muted {
                    tr!("Unmute")
                } else {
                    tr!("Mute")
                },
                true,
            ),
            ("list-read", tr!("Mark as Read"), one.unread > 0),
        ];
        self.page(|page| context::open("popup", props, &items, page));
        self.about = talk;
        true
    }

    fn act_on_talk(&mut self, name: &str) {
        let Some(one) = self.find(&self.about) else {
            return;
        };
        let talk = val("conversation", &*one.id);
        let (kind, props) = match name {
            "pin" => ("pin", vec![talk, val("on", (!one.is_pinned).to_string())]),
            "mute" => ("mute", vec![talk, val("on", (!one.is_muted).to_string())]),
            "read" => ("mark-read", vec![talk]),
            _ => return,
        };
        self.wish(kind, &props, tr!("The conversation couldn’t be changed"));
    }

    /// An address of ours, `byo-chat:` with a conversation
    fn open_address(&mut self, url: &str) {
        let Some(talk) = url.strip_prefix("byo-chat:").filter(|t| !t.is_empty()) else {
            return;
        };
        match self.find(talk).is_some() {
            true => self.choose(Some(talk.to_owned())),
            // It isn't known yet which there are.
            false => self.wished = Some(talk.to_owned()),
        }
    }

    fn key(&mut self, props: &[Prop]) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            return self.act(name, props);
        }
        if get(props, "key") != Some("Escape") {
            return false;
        }
        if self.stop_editing() {
            return true;
        }
        if self.is_narrow() && self.current.is_some() {
            self.choose(None);
            return true;
        }
        false
    }

    fn composer_key(&mut self, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        if keys::is_shortcut("Ctrl+V", props) {
            return self.paste(seat);
        }
        let mods = ["mod-ctrl", "mod-alt", "mod-meta", "mod-shift"];
        if mods.iter().any(|m| has(props, m)) {
            return false;
        }
        match get(props, "key").unwrap_or_default() {
            "Enter" => self.send(),
            "ArrowUp"
                if self
                    .draft()
                    .is_some_and(|d| d.text.is_empty() && d.files.is_empty()) =>
            {
                return self.act("edit-last", props);
            }
            _ => return false,
        }
        true
    }

    fn responded(&mut self, seq: u64, props: &[Prop]) {
        let Some(asked) = self.asked.remove(&seq) else {
            return;
        };
        self.is_dirty = true;
        // Words such as `unhandled` are for programs.
        let error = get(props, "error").map(|e| match e.contains(' ') {
            true => e.to_owned(),
            false => tr!("The service for it isn’t responding.").to_owned(),
        });
        match asked {
            Asked::Messages(talk, part) => self.loaded(&talk, part, props),
            Asked::Found(query) => {
                if query == self.query.trim() {
                    let found = get(props, "messages").and_then(model::read_messages);
                    self.found = found.unwrap_or_default();
                }
            }
            Asked::Files(talk) => {
                if self.current.as_ref() == Some(&talk)
                    && let Some(Sheet::Details(files)) = &mut self.sheet
                {
                    let found = get(props, "messages").and_then(model::read_messages);
                    let mut found = found.unwrap_or_default();
                    // The newest ones are first.
                    found.sort_by_key(|m| std::cmp::Reverse(m.time));
                    *files = Some(found);
                }
            }
            Asked::Sent(talk, old) => {
                if let Some(why) = error {
                    self.give_back(&talk, old, &why);
                }
            }
            Asked::Wish(title) => {
                if let Some(why) = error {
                    self.tell(title, &why);
                }
            }
            Asked::Dropped(drag) => {
                let list = String::from_utf8_lossy(&pasted(props)).into_owned();
                let paths = byo_kit::uri::to_paths(&list);
                let action = (!paths.is_empty()).then(|| val("action", "copy"));
                self.page(|page| page.message("dropped", &drag, action.as_slice()));
                self.attach(paths);
            }
            Asked::Pasted(LIST, _) => {
                let list = String::from_utf8_lossy(&pasted(props)).into_owned();
                self.attach(byo_kit::uri::to_paths(&list));
            }
            Asked::Pasted(kind, end) => {
                let data = pasted(props);
                // What it really is counts.
                if byo_kit::types::by_content(&data) != kind {
                    return;
                }
                match keep_picture(&data, end) {
                    Ok(path) => self.attach(vec![path]),
                    Err(e) => self.tell(
                        tr!("The picture couldn’t be pasted"),
                        &tr!("It couldn’t be saved: {error}", error = e),
                    ),
                }
            }
            Asked::Link(links) => {
                let index = number(props, "index").unwrap_or(-1.0);
                let is_in =
                    |r: &std::ops::Range<usize>| index >= r.start as f64 && index <= r.end as f64;
                if let Some((_, url)) = links.iter().find(|(range, _)| is_in(range)) {
                    self.open_with("url", url, &[]);
                }
            }
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Response { seq, props, .. } => self.responded(seq, &props),
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let answer = self.copied.answer(kind.as_str(), &target, &props);
                let answer = answer.unwrap_or_else(|| vec![val("error", "unhandled")]);
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", is_handled.to_string())];
                if is_handled && kind.as_str() == "dragover" {
                    answer.push(val("action", "copy"));
                }
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Upsert { kind, id, props } => match &*kind {
                "opener" => self.opener = Some(id.to_string()),
                "clipboard" => self.clipboard(&id, &props),
                "state" => self.restore_draft(&id, &props),
                _ => {}
            },
            Command::Destroy { kind, id } if &*kind == "clipboard" => {
                self.clips.retain(|_, (clip, _)| *clip != *id);
            }
            Command::Destroy { kind, .. } if &*kind == "opener" => self.opener = None,
            _ => {}
        }
    }

    fn input(&mut self, input: Input) {
        let commands = match input {
            Input::Commands(commands) => commands,
            Input::End => {
                self.is_ending = true;
                return;
            }
        };
        let is_theirs = |c: &&Command| match c {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => {
                matches!(&**kind, "messages" | "conversation")
            }
            _ => false,
        };
        let theirs: Vec<Command> = commands.iter().filter(is_theirs).cloned().collect();
        if !theirs.is_empty() {
            self.tree.apply(&theirs, str::to_owned, |_, _| ());
            self.learn();
        }
        // The region may be another one now.
        self.is_dirty = true;
        commands.into_iter().for_each(|c| self.command(c));
    }

    /// How long nothing has to be done
    fn wait(&self, drawn: Instant) -> Duration {
        let mut wait = Duration::from_secs(3600);
        if self.is_dirty {
            wait = FRAME.saturating_sub(drawn.elapsed());
        }
        if let Some(time) = self.searches {
            wait = wait.min(time.saturating_duration_since(Instant::now()));
        }
        if self.is_open {
            // What someone looks at has to be said again.
            wait = wait.min(LOOK);
        }
        wait
    }

    fn tick(&mut self) {
        if self.searches.is_some_and(|time| time <= Instant::now()) {
            self.search();
        }
        self.look();
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "chat".into());
    let mut app = App::new(SharedOut::new(io::stdout()), client, Clock::system());
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    app.show();
    for argument in std::env::args().skip(1) {
        match &*argument {
            "--settings" | "--new" => {
                app.act(&argument[2..], &[]);
            }
            url => app.open_address(url),
        }
    }
    let mut drawn = Instant::now();
    while !app.is_ending {
        match inputs.recv_timeout(app.wait(drawn)) {
            Ok(input) => {
                app.input(input);
                // Everything that has come by now, so that it is drawn only once
                for input in inputs.try_iter().take(500) {
                    app.input(input);
                }
            }
            // It can be another day by now.
            Err(RecvTimeoutError::Timeout) => app.is_dirty = true,
            Err(RecvTimeoutError::Disconnected) => break,
        }
        app.tick();
        app.clock = Clock::system();
        if app.is_dirty && drawn.elapsed() >= FRAME {
            app.draw();
            drawn = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests;
