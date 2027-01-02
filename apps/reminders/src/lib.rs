//! What is to be done, in lists.
//!
//! The reminders are in files, which `byo-calendar` takes care of, see `CALENDAR.md`. It also says when
//! something is due. This shows them (`shown.rs`), and says what should be different. New ones are
//! written in one line, with dates and so on in it (`quick.rs`).

mod draw;
mod quick;
mod settings;
mod shown;
mod words;

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use byo::pipes::Io;
use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::drags::Drags;
use byo_kit::objects::{is, local, text};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::routes;
use byo_kit::settings::{Heard, Settings};
use byo_kit::tr;
use jiff::Zoned;
use jiff::civil::{Date, DateTime, Time};

use quick::Quick;
use shown::{Place, Row, Sort, Todo, View};

const APP: &str = "org.byo.Reminders";

/// Addresses with it lead to a place or a reminder in here.
const SCHEME: &str = "byo-reminders";

/// What a reminder is while it is dragged to somewhere else
const TEXT: &str = "text/plain;charset=utf-8";

/// When something is due in lists that are only about a time
const EVENING: i8 = 18;

#[derive(Debug, Clone, PartialEq)]
struct List {
    /// The object, and its name in what the service says
    object: String,
    id: String,
    label: String,
    color: String,
    icon: String,
    order: f64,
    is_read_only: bool,
}

/// One at the left
#[derive(Debug, Clone, PartialEq)]
enum Side {
    Heading(&'static str),
    Place(Place),
}

/// The rest about the one that is chosen
#[derive(Debug, Clone, Default, PartialEq)]
struct Details {
    notes: String,
    url: String,
    remind: String,
}

/// Where something would be dropped
#[derive(Debug, Clone, Copy, PartialEq)]
enum Over {
    /// One of the lists
    Side(usize),
    /// A reminder, which it would be before, a part of, or after
    Before(usize),
    Onto(usize),
    After(usize),
}

/// What was asked for
enum Asked {
    All,
    /// About the one with this ID
    Details(String),
    /// A new one, whose title is still to be written
    New,
    /// What was typed for a new one, and whether dates in it are only text
    Added(String, bool),
    /// A text about one: its ID, the field and the text
    Typed(String, String, String),
    /// Something else that was typed, whose field still has it
    Field,
    List,
    Other,
}

/// A text about a reminder that isn't saved yet, or couldn't be
struct Kept {
    id: String,
    name: String,
    text: String,
    /// The service has it, and hasn't answered yet.
    is_asked: bool,
}

/// What an error means to people
fn in_words(error: &str) -> &str {
    match error {
        // Nobody has answered.
        "unhandled" => {
            tr!("The calendar service isn’t running, or Reminders isn’t allowed to use it.")
        }
        "permission denied" => tr!("You don’t have permission to change this list."),
        error => error,
    }
}

struct Reminders {
    out: SharedOut,
    client: String,
    now: DateTime,
    is_open: bool,
    is_full: bool,
    width: f64,
    /// The service, once it is there, and the version of what it knows
    service: Option<(String, String)>,
    tree: ObjectTree,
    lists: Vec<List>,
    /// Their IDs and labels
    names: Vec<(String, String)>,
    todos: Vec<Todo>,
    /// Whether those that are done were asked for, too
    has_done: bool,
    place: Place,
    /// The lists are shown, if there isn't space for both.
    is_choosing: bool,
    sort: Sort,
    shows_done: bool,
    /// What is searched for
    text: String,
    rows: Vec<Row>,
    chosen: Option<String>,
    /// One to show once we know which there are, and so which list it is in
    wanted: Option<String>,
    details: Option<Details>,
    /// Everything about it is shown instead of the list, if there isn't space for both.
    is_detailed: bool,
    /// What is typed for a new one, and whether dates in it are only text
    entry: String,
    /// The start of that, from before a crash, or as it couldn't be saved
    old_entry: String,
    is_literal: bool,
    /// Others that couldn't be saved, until the field is empty
    refused: VecDeque<(String, bool)>,
    /// What someone has typed about the chosen one and not finished: its ID, the field and the text
    typed: Option<(String, String, String)>,
    /// Such texts until they are saved, also from before a crash
    kept: Vec<Kept>,
    /// What someone shares, until the service is there. It may only just have started, as we have.
    shared: Vec<Vec<Prop>>,
    /// Numbers of the fields that are emptied by having a new one
    adder: u64,
    finder: u64,
    /// Counts forms, so that a field doesn't keep what was typed about something else
    form: u64,
    renaming: Option<String>,
    /// The reminders that are dragged
    drags: Drags<String>,
    over: Option<Over>,
    action: Option<&'static str>,
    side_range: (usize, usize),
    range: (usize, usize),
    asked: HashMap<u64, Asked>,
    next: u64,
    /// The question whose answer is shown. Older ones don't matter any more.
    latest: u64,
    drawn: draw::Drawn,
    settings: Settings,
}

fn index_of(id: &str, start: &str) -> Option<usize> {
    let id = local(id).strip_prefix(start)?;
    id.split('-').next()?.parse().ok()
}

impl Reminders {
    fn new(out: SharedOut, client: String, now: DateTime) -> Self {
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe_many(&["calendars", "reminder-list"])?;
            em.upsert("app", "main", &[val("app-id", APP)])?;
            let sort = [
                val("domain", settings::DOMAIN),
                val("key", "sort"),
                val("default", "manual"),
            ];
            em.upsert("setting", "sort", &sort)
        });
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Reminders"),
            &settings::CARDS,
        );
        settings.start(&out);
        Self {
            out,
            client,
            now,
            is_open: false,
            is_full: false,
            width: 0.0,
            service: None,
            tree: ObjectTree::new(),
            lists: Vec::new(),
            names: Vec::new(),
            todos: Vec::new(),
            has_done: false,
            place: Place::Today,
            is_choosing: true,
            sort: Sort::Manual,
            shows_done: false,
            text: String::new(),
            rows: Vec::new(),
            chosen: None,
            wanted: None,
            details: None,
            is_detailed: false,
            entry: String::new(),
            old_entry: String::new(),
            is_literal: false,
            refused: VecDeque::new(),
            typed: None,
            kept: Vec::new(),
            shared: Vec::new(),
            adder: 0,
            finder: 0,
            form: 0,
            renaming: None,
            drags: Drags::default(),
            over: None,
            action: None,
            side_range: (0, 0),
            range: (0, 0),
            asked: HashMap::new(),
            next: 0,
            latest: 0,
            drawn: draw::Drawn::default(),
            settings,
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn show(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.load();
        self.draw();
    }

    fn close(&mut self) {
        self.finish_typing();
        self.settings.close(&self.out);
        self.is_open = false;
        self.drawn = draw::Drawn::default();
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        self.rows = self.view().rows();
        let mut page = Page::new(());
        // It is only away while someone looks at the rest.
        let mut drawn = std::mem::take(&mut self.drawn);
        drawn.update(self, &mut page);
        self.drawn = drawn;
        page.send(&self.out);
    }

    fn view(&self) -> View<'_> {
        View {
            todos: &self.todos,
            lists: &self.names,
            place: &self.place,
            sort: self.sort,
            shows_done: self.shows_done,
            text: &self.text,
            now: self.now,
        }
    }

    fn tell(&self, body: &str) {
        let note = [
            val("app", tr!("Reminders")),
            val("app-id", APP),
            val("summary", tr!("The action couldn’t be completed")),
            val("body", in_words(body)),
            flag("transient"),
        ];
        self.page(|page| page.put("notification", "trouble", &note));
    }

    // -- What there is ----------------------------------------------------------

    fn todo(&self, id: &str) -> Option<&Todo> {
        self.todos.iter().find(|t| t.id == id)
    }

    fn chosen(&self) -> Option<&Todo> {
        self.todo(self.chosen.as_deref()?)
    }

    fn list(&self, id: &str) -> Option<&List> {
        self.lists.iter().find(|l| l.id == id)
    }

    fn is_locked(&self, todo: &Todo) -> bool {
        self.list(&todo.list).is_some_and(|l| l.is_read_only)
    }

    fn todo_at(&self, row: usize) -> Option<&Todo> {
        match self.rows.get(row)? {
            Row::Todo { at, .. } => self.todos.get(*at),
            Row::Heading { .. } => None,
        }
    }

    /// Where the chosen one is in the list
    fn at(&self) -> Option<usize> {
        let id = self.chosen.as_deref()?;
        (0..self.rows.len()).find(|row| self.todo_at(*row).is_some_and(|t| t.id == id))
    }

    fn sides(&self) -> Vec<Side> {
        let smart = [
            Place::Today,
            Place::Scheduled,
            Place::All,
            Place::Flagged,
            Place::Completed,
        ];
        let mut all: Vec<_> = smart.into_iter().map(Side::Place).collect();
        if !self.lists.is_empty() {
            all.push(Side::Heading(tr!("Lists")));
        }
        let lists = self.lists.iter().map(|l| Place::List(l.id.clone()));
        all.extend(lists.map(Side::Place));
        let tags = shown::tags(&self.todos);
        if !tags.is_empty() {
            all.push(Side::Heading(tr!("Tags")));
        }
        all.extend(tags.into_iter().map(Place::Tag).map(Side::Place));
        all
    }

    /// When there is a notification, if nobody says anything else. It is empty for none.
    fn usual_alarm(&self, is_all_day: bool) -> &str {
        if !is_all_day {
            return "0";
        }
        let minutes = self.settings.get("remind-at");
        match minutes.parse::<i32>() {
            Ok(_) => minutes,
            Err(_) => "",
        }
    }

    /// Something is set to another value.
    fn set(&mut self, key: &str, is_first: bool) {
        match key {
            "completed" => self.show_done(self.settings.is(key)),
            // Someone can have been faster, or wants to see a certain one.
            "start" if is_first && self.place == Place::Today && self.chosen.is_none() => {
                let place = match self.settings.get(key) {
                    "scheduled" => Place::Scheduled,
                    "all" => Place::All,
                    "flagged" => Place::Flagged,
                    _ => return,
                };
                self.place = place;
                self.draw();
            }
            _ => {}
        }
    }

    /// How many are to be done in a place
    fn count(&self, place: &Place) -> usize {
        let today = self.now.date();
        let all = self.todos.iter().filter(|t| !t.is_done);
        all.filter(|t| shown::is_in(t, place, today)).count()
    }

    /// Whether people can put them in another order here, and into each other
    fn is_arrangeable(&self) -> bool {
        matches!(self.place, Place::List(_)) && self.sort == Sort::Manual && self.text.is_empty()
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    /// There isn't space for everything about one next to the others.
    fn is_stepping(&self) -> bool {
        self.width > 0.0 && self.width < draw::WIDE
    }

    // -- The service ------------------------------------------------------------

    fn ask(&mut self, kind: &str, props: &[Prop], asked: Asked) -> u64 {
        let Some((service, _)) = self.service.clone() else {
            return 0;
        };
        self.next += 1;
        self.asked.insert(self.next, asked);
        let seq = self.next;
        self.out.batch(|em| em.request(kind, seq, &service, props));
        seq
    }

    fn load(&mut self) {
        self.has_done = self.shows_done || self.place == Place::Completed;
        let done = self.has_done.then(|| flag("completed"));
        self.latest = self.ask("reminders", done.as_slice(), Asked::All);
        self.load_details();
    }

    fn load_details(&mut self) {
        if let Some(id) = self.chosen.clone() {
            self.ask("reminder", &[val("id", &*id)], Asked::Details(id));
        }
    }

    /// Have one be different.
    fn change(&mut self, id: &str, props: &[Prop]) {
        let mut all = vec![val("id", id)];
        all.extend(props.iter().cloned());
        self.ask("put-reminder", &all, Asked::Other);
    }

    /// Look at what the service says about lists.
    fn learn(&mut self) {
        let service = self.tree.objects_of_type("calendars").pop();
        let service = service.map(|s| (s.id.clone(), text(s, "version").to_owned()));
        let lists = self.tree.objects_of_type("reminder-list").into_iter();
        let lists = lists.map(|l| List {
            object: l.id.clone(),
            id: local(&l.id).to_owned(),
            label: text(l, "label").to_owned(),
            color: text(l, "color").to_owned(),
            icon: text(l, "icon").to_owned(),
            order: text(l, "order").parse().unwrap_or(0.0),
            is_read_only: is(l, "read-only"),
        });
        self.lists = lists.collect();
        self.lists.sort_by(|a, b| a.order.total_cmp(&b.order));
        let names = self.lists.iter().map(|l| (l.id.clone(), l.label.clone()));
        self.names = names.collect();
        let lists = self.lists.iter().filter(|l| !l.is_read_only);
        let names = lists.map(|l| (&*l.id, &*l.label));
        self.settings.offer("list", names, &self.out);
        if let Place::List(id) = &self.place
            && service.is_some()
            && self.list(id).is_none()
        {
            self.place = Place::All;
        }
        if service != self.service {
            self.service = service;
            self.save_kept();
            self.load();
            self.add_shared();
        }
        self.draw();
    }

    fn answer(&mut self, seq: u64, asked: Asked, props: &[Prop]) {
        if let Some(error) = get(props, "error") {
            tracing::warn!("the calendar says: {error}");
            match asked {
                Asked::All => {}
                Asked::Details(id) => {
                    if self.chosen.as_ref() == Some(&id) {
                        (self.chosen, self.details) = (None, None);
                    }
                }
                Asked::Added(text, is_literal) => {
                    self.tell(error);
                    self.refused.push_back((text, is_literal));
                    self.put_back();
                }
                Asked::Typed(id, name, text) => {
                    self.tell(error);
                    self.not_saved(&id, &name, &text);
                }
                Asked::Field => self.tell(error),
                _ => {
                    self.tell(error);
                    // What was chosen isn't true.
                    self.new_form();
                    self.load();
                }
            }
            return self.draw();
        }
        match asked {
            Asked::All if seq == self.latest => {
                self.todos = Todo::read_all(props);
                if let Place::Tag(_) = &self.place
                    && self.count(&self.place) == 0
                {
                    self.place = Place::All;
                }
                if !self.todos.is_empty()
                    && let Some(id) = self.wanted.take()
                {
                    self.reveal(id);
                }
            }
            Asked::Details(id) if self.chosen.as_ref() == Some(&id) => {
                let text = |name| get(props, name).unwrap_or_default().to_owned();
                self.details = Some(Details {
                    notes: text("notes"),
                    url: text("url"),
                    remind: text("remind"),
                });
            }
            Asked::Typed(id, name, text) => self.is_saved(&id, &name, text),
            Asked::New => {
                let id = get(props, "id").map(str::to_owned);
                self.is_detailed = true;
                self.choose(id);
                return self.write_title("");
            }
            Asked::List => {
                if let Some(id) = get(props, "id") {
                    self.renaming = Some(id.to_owned());
                    self.go(Place::List(id.to_owned()));
                    self.is_choosing = true;
                    self.draw();
                    self.page(|page| {
                        page.focus("place-name", "");
                        page.message("select", "place-name", &[val("by", "all")]);
                    });
                }
                return;
            }
            _ => {}
        }
        self.draw();
    }

    // -- Choosing ---------------------------------------------------------------

    fn go(&mut self, place: Place) {
        self.wanted = None;
        self.is_choosing = false;
        self.is_detailed = false;
        if self.place != place || !self.text.is_empty() {
            self.end_search();
            self.place = place;
            self.choose(None);
            let needs_done = self.place == Place::Completed || self.shows_done;
            if needs_done != self.has_done {
                self.load();
            }
        }
        self.draw();
    }

    /// Where someone is. It is the same however much space there is.
    fn route(&self) -> String {
        if self.is_choosing {
            return routes::of([] as [&str; 0]);
        }
        if let Some(id) = &self.wanted {
            return routes::of(["reminders", id]);
        }
        if let Some(todo) = self.chosen().filter(|_| self.is_detailed) {
            return routes::of(["reminders", &todo.id]);
        }
        match &self.place {
            Place::Today => routes::of(["today"]),
            Place::Scheduled => routes::of(["scheduled"]),
            Place::All => routes::of(["all"]),
            Place::Flagged => routes::of(["flagged"]),
            Place::Completed => routes::of(["completed"]),
            Place::List(id) => routes::of(["lists", id]),
            Place::Tag(tag) => routes::of(["tags", tag]),
        }
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let place = match parts[..] {
            [] | ["today"] => Place::Today,
            ["scheduled"] => Place::Scheduled,
            ["all"] => Place::All,
            ["flagged"] => Place::Flagged,
            ["completed"] => Place::Completed,
            // Lists and reminders can still be on their way.
            ["lists", id] if self.lists.is_empty() || self.list(id).is_some() => {
                Place::List(id.to_owned())
            }
            ["tags", tag] => Place::Tag(tag.to_owned()),
            ["reminders", id] => {
                self.reveal(id.to_owned());
                return true;
            }
            _ => return false,
        };
        self.go(place);
        if parts.is_empty() {
            self.is_choosing = true;
            self.draw();
        }
        true
    }

    fn end_search(&mut self) {
        if !self.text.is_empty() {
            self.text.clear();
            self.finder += 1;
        }
    }

    fn choose(&mut self, id: Option<String>) {
        if self.chosen != id {
            self.finish_typing();
            self.chosen = id;
            self.details = None;
            self.form += 1;
            self.load_details();
        }
        self.draw();
    }

    fn write_title(&self, seat: &str) {
        let field = format!("in{}-title", self.form);
        self.page(|page| {
            page.focus(&field, seat);
            page.message("select", &field, &[val("by", "all")]);
        });
    }

    /// Say again what is selected, as the lists have something else now.
    fn reselect(&self) {
        let show = |at: Option<usize>| [val("selected", at.map_or("".into(), |i| i.to_string()))];
        let here = Side::Place(self.place.clone());
        let side = self.sides().iter().position(|s| *s == here);
        let at = self.at();
        self.page(|page| {
            page.message("select", "places", &show(side));
            page.message("select", "todos", &show(at));
        });
    }

    // -- New ones ---------------------------------------------------------------

    fn read_entry(&self) -> Quick {
        match self.is_literal {
            true => Quick::plain(&self.entry),
            false => quick::read(&self.entry, self.now),
        }
    }

    fn typed_entry(&mut self, value: &str) {
        value.clone_into(&mut self.entry);
        if value.trim().is_empty() {
            self.is_literal = false;
            self.page(|page| page.remove("state", "entry"));
        } else {
            // If this crashes, the next one gets it.
            let text = [val("text", value)];
            self.page(|page| page.put("state", "entry", &text));
        }
        self.draw();
    }

    fn add(&mut self, seat: &str) {
        let quick = self.read_entry();
        if quick.title.is_empty() {
            return;
        }
        if self.service.is_none() {
            return self.tell("unhandled");
        }
        let mut due = quick.due;
        let mut tags = quick.tags;
        let mut props = vec![val("title", &*quick.title)];
        match &self.place {
            Place::Today => {
                let today = self.now.date().to_datetime(Time::MIN);
                due = due.or(Some((today, true)));
            }
            Place::Flagged => props.push(val("flagged", "true")),
            Place::List(id) => props.push(val("list", &**id)),
            Place::Tag(tag) if !tags.contains(tag) => tags.push(tag.clone()),
            _ => {}
        }
        let list = self.settings.get("list");
        if !matches!(self.place, Place::List(_)) && self.list(list).is_some() {
            props.push(val("list", list));
        }
        if let Some((due, is_all_day)) = due {
            props.push(val("due", words::write_time(due, is_all_day)));
            props.push(val("remind", self.usual_alarm(is_all_day)));
        }
        for (name, value) in [
            ("repeat", quick.repeat),
            ("priority", quick.priority.to_owned()),
            ("tags", tags.join(",")),
        ] {
            props.extend((!value.is_empty()).then(|| val(name, value)));
        }
        let entry = std::mem::take(&mut self.entry);
        let asked = Asked::Added(entry, self.is_literal);
        self.ask("put-reminder", &props, asked);
        self.old_entry.clear();
        self.is_literal = false;
        self.adder += 1;
        self.page(|page| page.remove("state", "entry"));
        self.put_back();
        self.draw();
        // The next one often follows.
        let field = format!("add-{}", self.adder);
        self.page(|page| page.focus(&field, seat));
    }

    /// Have what couldn't be saved in the field again, unless there is something else by now.
    fn put_back(&mut self) {
        if !self.entry.trim().is_empty() {
            return;
        }
        let Some((text, is_literal)) = self.refused.pop_front() else {
            return;
        };
        if self.old_entry == text {
            // The same value again wouldn't change the field.
            self.adder += 1;
        }
        self.old_entry.clone_from(&text);
        self.is_literal = is_literal;
        self.typed_entry(&text);
    }

    /// Someone shares something with us, which is a new reminder. Returns whether there is something in it.
    fn receive(&mut self, props: &[Prop]) -> bool {
        self.show();
        let text = |name| get(props, name).unwrap_or_default().trim();
        let (title, notes, url) = (text("title"), text("text"), text("url"));
        // The first line of a text without a title is one.
        let (title, notes) = match title.is_empty() {
            true => notes.split_once('\n').unwrap_or((notes, "")),
            false if notes == title => (title, ""),
            false => (title, notes),
        };
        let title = if title.is_empty() { url } else { title };
        if title.is_empty() {
            return false;
        }
        let title = byo_kit::page::cut(title.trim(), 200);
        let mut todo = vec![val("title", title)];
        for (name, value) in [("notes", notes.trim()), ("url", url)] {
            todo.extend((!value.is_empty()).then(|| val(name, value)));
        }
        self.shared.push(todo);
        self.add_shared();
        true
    }

    /// The one that is chosen, as text. Returns whether there is one.
    fn share(&self, seat: &str) -> bool {
        let Some(todo) = self.chosen() else {
            return false;
        };
        // Those in the list may only have the first words of them.
        let details = self.details.as_ref();
        let notes = details.map_or(&todo.notes, |d| &d.notes);
        let due = todo.due.map(|(due, is_all_day)| match is_all_day {
            true => tr!("Due {date}", date = words::long_day(due.date())),
            false => tr!(
                "Due {date}, {time}",
                date = words::long_day(due.date()),
                time = byo_kit::formats::time(due, "%H:%M")
            ),
        });
        let lines = [
            &*todo.title,
            due.as_deref().unwrap_or_default(),
            notes.trim(),
        ];
        let lines: Vec<_> = lines.into_iter().filter(|l| !l.is_empty()).collect();
        let mut props = vec![
            val("parent", "w"),
            val("title", &*todo.title),
            val("text", lines.join("\n")),
        ];
        let url = details.map(|d| &*d.url).filter(|u| !u.is_empty());
        props.extend(url.map(|u| val("url", u)));
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| page.put("share", "share", &props));
        true
    }

    fn add_shared(&mut self) {
        if self.service.is_none() || self.shared.is_empty() {
            return;
        }
        // It is shown there without a day.
        if !matches!(self.place, Place::List(_)) {
            self.go(Place::All);
        }
        for mut todo in std::mem::take(&mut self.shared) {
            if let Place::List(id) = &self.place {
                todo.push(val("list", &**id));
            }
            self.ask("put-reminder", &todo, Asked::New);
        }
        self.draw();
    }

    fn add_part(&mut self) -> bool {
        let Some(id) = self.chosen.clone() else {
            return false;
        };
        let props = [val("title", tr!("New Reminder")), val("parent", id)];
        self.ask("put-reminder", &props, Asked::New);
        true
    }

    // -- Changing them ----------------------------------------------------------

    fn complete(&mut self, id: &str, is_done: bool) {
        let props = [val("id", id), val("done", is_done.to_string())];
        self.ask("complete", &props, Asked::Other);
    }

    /// What is typed is only saved when someone is done, but it shouldn't be lost before.
    fn typing(&mut self, name: &str, value: &str) {
        let Some(id) = self.chosen.clone() else {
            return;
        };
        let props = [val("id", &*id), val("name", name), val("text", value)];
        self.page(|page| page.put("state", "typed", &props));
        self.typed = Some((id, name.to_owned(), value.to_owned()));
    }

    /// Save it, as its field is about to be gone, and try again what couldn't be saved.
    fn finish_typing(&mut self) {
        if let Some((id, name, text)) = self.typed.take() {
            self.page(|page| page.remove("state", "typed"));
            self.keep(id, name, text);
        }
        self.save_kept();
    }

    fn keep(&mut self, id: String, name: String, text: String) {
        self.forget(&id, &name);
        self.kept.push(Kept {
            id,
            name,
            text,
            is_asked: false,
        });
    }

    /// Returns whether there was something.
    fn forget(&mut self, id: &str, name: &str) -> bool {
        let count = self.kept.len();
        self.kept.retain(|k| (&*k.id, &*k.name) != (id, name));
        self.kept.len() < count
    }

    fn kept(&self, id: &str, name: &str) -> Option<&str> {
        let mut kept = self.kept.iter();
        let kept = kept.find(|k| (&*k.id, &*k.name) == (id, name));
        kept.map(|k| &*k.text)
    }

    fn save_kept(&mut self) {
        if self.service.is_none() {
            return;
        }
        let left = self.kept.iter_mut().filter(|k| !k.is_asked);
        let left = left.map(|k| {
            k.is_asked = true;
            (k.id.clone(), k.name.clone(), k.text.clone())
        });
        for (id, name, text) in left.collect::<Vec<_>>() {
            let props = [val("id", &*id), val(&name, &*text)];
            self.ask("put-reminder", &props, Asked::Typed(id, name, text));
        }
    }

    fn is_saved(&mut self, id: &str, name: &str, text: String) {
        if self.kept(id, name) != Some(&*text) {
            return;
        }
        self.forget(id, name);
        // Until all of it is loaded again, the field would have the old text otherwise.
        let is_chosen = self.chosen.as_deref() == Some(id);
        let details = self.details.as_mut().filter(|_| is_chosen);
        match (name, details) {
            ("title", _) => {
                if let Some(todo) = self.todos.iter_mut().find(|t| t.id == id) {
                    todo.title = text;
                }
            }
            ("notes", Some(details)) => details.notes = text,
            ("url", Some(details)) => details.url = text,
            _ => {}
        }
    }

    fn not_saved(&mut self, id: &str, name: &str, text: &str) {
        if !self.todos.is_empty() && self.todo(id).is_none() {
            // There is nothing any more that it could be about.
            self.forget(id, name);
            return;
        }
        let mut kept = self.kept.iter_mut();
        let kept = kept.find(|k| k.id == id && k.name == name && k.text == text);
        let Some(kept) = kept else { return };
        kept.is_asked = false;
        if self.typed.is_none() {
            // If this crashes, the next one gets it.
            let props = [val("id", id), val("name", name), val("text", text)];
            self.page(|page| page.put("state", "typed", &props));
        }
    }

    /// Have new fields, which show what is true, except for what isn't finished.
    fn new_form(&mut self) {
        if let Some((id, name, text)) = self.typed.clone() {
            self.keep(id, name, text);
        }
        self.form += 1;
    }

    fn set_due(&mut self, id: &str, new: Option<(DateTime, bool)>) {
        let Some(old) = self.todo(id).map(|t| t.due) else {
            return;
        };
        let Some((due, is_all_day)) = new else {
            let nothing = ["due", "repeat", "remind"].map(|name| val(name, ""));
            return self.change(id, &nothing);
        };
        let mut props = vec![val("due", words::write_time(due, is_all_day))];
        if old.is_none_or(|(_, was)| was != is_all_day) {
            props.push(val("remind", self.usual_alarm(is_all_day)));
        }
        self.change(id, &props);
    }

    /// Move one to another day. If it has a time, that stays.
    fn set_day(&mut self, id: &str, day: Date) {
        let old = self.todo(id).and_then(|t| t.due);
        let time = old.filter(|(_, is_all_day)| !is_all_day);
        let new = match time {
            Some((due, _)) => (day.to_datetime(due.time()), false),
            None => (day.to_datetime(Time::MIN), true),
        };
        self.set_due(id, Some(new));
    }

    /// Put one next to another, or into it.
    fn put_at(&mut self, id: &str, over: Over) {
        let (at, is_after) = match over {
            Over::Before(at) => (at, false),
            Over::After(at) => (at, true),
            Over::Onto(at) => {
                let Some(parent) = self.todo_at(at).map(|t| t.id.clone()) else {
                    return;
                };
                let parts = self.siblings(&parent, id);
                self.change(id, &[val("parent", &*parent)]);
                return self.arrange(parts, id, None);
            }
            Over::Side(_) => return,
        };
        let Some(next) = self.todo_at(at).cloned() else {
            return;
        };
        // In a list with only what is to be done, its parent may be done, and not there.
        if self.todo(id).is_some_and(|t| t.parent != next.parent) {
            self.change(id, &[val("parent", &*next.parent)]);
        }
        let all = self.siblings(&next.parent, id);
        self.arrange(all, id, Some((&next.id, is_after)));
    }

    /// Those in the list that are parts of the same, without this one
    fn siblings(&self, parent: &str, without: &str) -> Vec<String> {
        let all = self.rows.iter().filter_map(|row| match row {
            Row::Todo { at, .. } => self.todos.get(*at),
            Row::Heading { .. } => None,
        });
        let all = all.filter(|t| t.parent == parent && t.id != without);
        all.map(|t| t.id.clone()).collect()
    }

    fn arrange(&mut self, mut all: Vec<String>, id: &str, next: Option<(&str, bool)>) {
        let at = next.and_then(|(next, is_after)| {
            let at = all.iter().position(|other| other == next)?;
            Some(at + usize::from(is_after))
        });
        all.insert(at.unwrap_or(all.len()), id.to_owned());
        if all.len() > 1 {
            let ids = [val("ids", all.join("\n"))];
            self.ask("arrange", &ids, Asked::Other);
        }
    }

    /// Up or down among those that are parts of the same
    fn step(&mut self, by: isize) -> bool {
        let Some(todo) = self.chosen().filter(|_| self.is_arrangeable()).cloned() else {
            return false;
        };
        let mut all = self.siblings(&todo.parent, "");
        let Some(at) = all.iter().position(|id| *id == todo.id) else {
            return false;
        };
        let Some(to) = at.checked_add_signed(by).filter(|to| *to < all.len()) else {
            return false;
        };
        all.swap(at, to);
        self.ask("arrange", &[val("ids", all.join("\n"))], Asked::Other);
        true
    }

    /// Have it be a part of the one before it.
    fn indent(&mut self) -> bool {
        let Some(todo) = self.chosen().filter(|_| self.is_arrangeable()).cloned() else {
            return false;
        };
        let all = self.siblings(&todo.parent, "");
        let at = all.iter().position(|id| *id == todo.id);
        let Some(parent) = at
            .and_then(|at| at.checked_sub(1))
            .map(|at| all[at].clone())
        else {
            return false;
        };
        let parts = self.siblings(&parent, &todo.id);
        self.change(&todo.id, &[val("parent", parent)]);
        self.arrange(parts, &todo.id, None);
        true
    }

    /// Have it not be a part of something, but come after that.
    fn outdent(&mut self) -> bool {
        let Some(todo) = self.chosen().filter(|t| !t.parent.is_empty()).cloned() else {
            return false;
        };
        let parent = self
            .todo(&todo.parent)
            .map(|t| (t.id.clone(), t.parent.clone()));
        let (parent, above) = parent.unwrap_or_default();
        let all = self.siblings(&above, &todo.id);
        self.change(&todo.id, &[val("parent", above)]);
        if self.is_arrangeable() {
            self.arrange(all, &todo.id, Some((&parent, true)));
        }
        true
    }

    fn remove(&mut self) -> bool {
        let Some(id) = self.chosen.clone() else {
            return false;
        };
        // The next one, so that one can go on with the keyboard
        let at = self.at();
        let next = at.and_then(|at| {
            let near = (at + 1..self.rows.len()).chain((0..at).rev());
            let mut near = near.filter_map(|row| self.todo_at(row));
            let next = near.find(|t| !shown::is_inside(&self.todos, &t.id, &id));
            next.map(|t| t.id.clone())
        });
        // It has nothing to be saved any more.
        if self.typed.take().is_some() {
            self.page(|page| page.remove("state", "typed"));
        }
        self.kept.retain(|k| k.id != id);
        self.ask("remove-reminder", &[val("id", id)], Asked::Other);
        self.is_detailed = false;
        self.choose(next);
        true
    }

    // -- Lists ------------------------------------------------------------------

    fn set_list(&self, id: &str, name: &str, value: &str) {
        if let Some(list) = self.list(id) {
            self.page(|page| page.message("set", &list.object, &[val(name, value)]));
        }
    }

    /// Put a list where another one is.
    fn move_list(&mut self, id: &str, by: isize) {
        let Some(at) = self.lists.iter().position(|l| l.id == id) else {
            return;
        };
        let to = at
            .checked_add_signed(by)
            .filter(|to| *to < self.lists.len());
        let Some(to) = to else { return };
        let mut all: Vec<_> = self.lists.iter().map(|l| l.object.clone()).collect();
        all.swap(at, to);
        self.page(|page| {
            for (i, object) in all.iter().enumerate() {
                page.message("set", object, &[val("order", i.to_string())]);
            }
        });
    }

    // -- Dragging ---------------------------------------------------------------

    fn start_drag(&mut self, row: usize, seat: &str) {
        let Some(todo) = self.todo_at(row).filter(|t| !self.is_locked(t)).cloned() else {
            return;
        };
        self.next += 1;
        let id = format!("drag{}", self.next);
        self.page(|page| draw::dragged(&id, &todo.title, seat, page));
        self.drags.add(id, todo.id);
    }

    /// The reminder, if it is one that is dragged
    fn own_drag(&self, props: &[Prop]) -> Option<String> {
        self.drags.get(get(props, "drag")?, &self.client).cloned()
    }

    /// Where it would be dropped, if it can be there
    fn over(&self, id: &str, props: &[Prop]) -> Option<Over> {
        let dragged = self.own_drag(props)?;
        let todo = self.todo(&dragged)?;
        if let Some(at) = index_of(id, "place-") {
            let can_go = match self.sides().into_iter().nth(at)? {
                Side::Place(Place::List(list)) => {
                    todo.list != list && self.list(&list).is_some_and(|l| !l.is_read_only)
                }
                Side::Place(Place::Tag(_) | Place::Today | Place::Flagged | Place::Completed) => {
                    true
                }
                _ => false,
            };
            return can_go.then_some(Over::Side(at));
        }
        let at = index_of(id, "row-").filter(|_| self.is_arrangeable())?;
        let target = self.todo_at(at)?;
        // Nothing can be a part of itself.
        if shown::is_inside(&self.todos, &target.id, &dragged) {
            return None;
        }
        let side = |name| number(props, name).unwrap_or(0.0);
        let share = side("y") / side("height").max(1.0);
        Some(match share {
            ..0.25 => Over::Before(at),
            0.75.. => Over::After(at),
            _ => Over::Onto(at),
        })
    }

    fn dragged_over(&mut self, id: &str, props: &[Prop]) -> bool {
        let over = self.over(id, props);
        self.action = over.map(|_| "move");
        if self.over != over {
            self.over = over;
            self.draw();
        }
        over.is_some()
    }

    fn drop(&mut self, id: &str, props: &[Prop]) {
        let over = self.over(id, props);
        let dragged = self.own_drag(props);
        self.over = None;
        self.end_drag(get(props, "drag").unwrap_or_default());
        if let (Some(over), Some(id)) = (over, dragged) {
            match over {
                Over::Side(at) => {
                    if let Some(Side::Place(place)) = self.sides().into_iter().nth(at) {
                        self.put_in(&id, &place);
                    }
                }
                _ => self.put_at(&id, over),
            }
        }
        self.draw();
    }

    fn put_in(&mut self, id: &str, place: &Place) {
        match place {
            Place::Today => self.set_day(id, self.now.date()),
            Place::Flagged => self.change(id, &[val("flagged", "true")]),
            Place::Completed => self.complete(id, true),
            Place::List(list) => self.change(id, &[val("list", &**list)]),
            Place::Tag(tag) => {
                let Some(todo) = self.todo(id).filter(|t| !t.tags.contains(tag)) else {
                    return;
                };
                let mut tags = todo.tags.clone();
                tags.push(tag.clone());
                self.change(id, &[val("tags", tags.join(","))]);
            }
            Place::Scheduled | Place::All => {}
        }
    }

    fn end_drag(&mut self, id: &str) {
        if let Some((id, _)) = self.drags.remove(id, &self.client) {
            self.page(|page| page.remove("drag", &id));
        }
    }

    /// The title, for other programs
    fn give(&self, target: &str, props: &[Prop]) -> Vec<Prop> {
        let own = self.drags.get(target, &self.client);
        let Some(todo) = own.and_then(|id| self.todo(id)) else {
            return vec![val("error", "failed")];
        };
        byo_kit::copied::give(&todo.title, props)
    }

    // -- What people do ---------------------------------------------------------

    /// Something from a menu, the toolbar or a key. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        // Buttons below the form have the same names as those above it.
        let name = name.strip_prefix("form-").unwrap_or(name);
        if !draw::can(self, name) {
            return false;
        }
        let id = self.chosen.clone().unwrap_or_default();
        match name.split_once('-') {
            Some(("sort", sort)) => {
                self.sort = Sort::of(sort);
                self.page(|page| page.message("set", "sort", &[val("value", sort)]));
                self.draw();
                return true;
            }
            Some(("due", day)) => {
                let today = self.now.date();
                let plus = |days| byo_kit::dates::plus(today, days);
                match day {
                    "today" => self.set_day(&id, today),
                    "tomorrow" => self.set_day(&id, plus(1)),
                    "week" => self.set_day(&id, plus(7)),
                    "evening" => {
                        let time = Time::constant(EVENING, 0, 0, 0);
                        self.set_due(&id, Some((today.to_datetime(time), false)));
                    }
                    _ => self.set_due(&id, None),
                }
                return true;
            }
            Some(("priority", priority)) => {
                self.change(&id, &[val("priority", priority)]);
                return true;
            }
            Some(("to", at)) => {
                let list = at.parse().ok().and_then(|at: usize| self.lists.get(at));
                let Some(list) = list.map(|l| l.id.clone()) else {
                    return false;
                };
                self.change(&id, &[val("list", list)]);
                return true;
            }
            Some(("go", at)) => {
                let at = at.parse().ok().and_then(|at: usize| at.checked_sub(1));
                let place = at.and_then(|at| self.sides().into_iter().nth(at));
                let Some(Side::Place(place)) = place else {
                    return false;
                };
                self.go(place);
                return true;
            }
            Some(("list", what)) => return self.act_on_list(what, seat),
            _ => {}
        }
        match name {
            "new" => {
                self.is_choosing = false;
                self.is_detailed = false;
                self.draw();
                let field = format!("add-{}", self.adder);
                self.page(|page| page.focus(&field, seat));
            }
            "part" => return self.add_part(),
            "newlist" => {
                let label = [val("label", tr!("New List"))];
                self.ask("create-list", &label, Asked::List);
            }
            "import" => {
                let props = [
                    val("mode", "open"),
                    val("parent", "w"),
                    val(
                        "filters",
                        format!("{}:*.ics;{}:*", tr!("Calendars"), tr!("All")),
                    ),
                ];
                self.page(|page| page.put("file-dialog", "ask", &props));
            }
            "settings" => self.settings.show(seat, &self.out),
            "close" => self.close(),
            "undo" | "redo" => {
                self.ask(name, &[val("of", "reminders")], Asked::Other);
            }
            "done" => {
                let is_done = self.chosen().is_some_and(|t| t.is_done);
                self.complete(&id, !is_done);
            }
            "flag" => {
                let is_flagged = self.chosen().is_some_and(|t| t.is_flagged);
                self.change(&id, &[val("flagged", (!is_flagged).to_string())]);
            }
            "delete" => return self.remove(),
            "share" => return self.share(seat),
            "up" => return self.step(-1),
            "down" => return self.step(1),
            "indent" => return self.indent(),
            "outdent" => return self.outdent(),
            "find" => {
                let field = format!("find-{}", self.finder);
                self.page(|page| page.focus(&field, seat));
            }
            "completed" => {
                let shows_done = !self.shows_done;
                self.settings
                    .set("completed", &shows_done.to_string(), &self.out);
                self.show_done(shows_done);
            }
            "literal" => {
                self.is_literal = !self.is_literal;
                self.draw();
            }
            "info" => {
                self.is_detailed = true;
                self.draw();
                self.write_title(seat);
            }
            "back" if self.is_stepping() => {
                self.is_detailed = false;
                self.draw();
                self.page(|page| page.focus("todos", seat));
            }
            "back" => self.choose(None),
            "toolbar" => {
                self.page(|page| page.message("customize", "bar-top", &[val("seat", seat)]));
            }
            "full" => {
                let is_full = self.is_full;
                self.page(|page| page.toggle_full("w", is_full));
            }
            _ => return false,
        }
        true
    }

    fn act_on_list(&mut self, what: &str, seat: &str) -> bool {
        let Place::List(id) = self.place.clone() else {
            return false;
        };
        match what.split_once('-') {
            Some(("color", color)) => self.set_list(&id, "color", &format!("#{color}")),
            Some(("icon", at)) => {
                let icon = at.parse().ok().and_then(|at: usize| draw::ICONS.get(at));
                let Some((icon, _)) = icon else { return false };
                self.set_list(&id, "icon", icon);
            }
            _ => match what {
                "rename" => {
                    self.renaming = Some(id);
                    self.is_choosing = true;
                    self.draw();
                    self.page(|page| page.focus("place-name", seat));
                }
                "up" => self.move_list(&id, -1),
                "down" => self.move_list(&id, 1),
                "delete" => {
                    self.ask("remove-list", &[val("list", id)], Asked::Other);
                }
                _ => return false,
            },
        }
        true
    }

    fn show_done(&mut self, shows_done: bool) {
        if self.shows_done != shows_done {
            self.shows_done = shows_done;
            self.load();
            self.draw();
        }
    }

    /// Something in the form for the chosen one
    fn edit(&mut self, name: &str, kind: &str, props: &[Prop]) -> bool {
        let Some(todo) = self.chosen().cloned() else {
            return false;
        };
        let value = get(props, "value").unwrap_or_default();
        let is_text = matches!(name, "title" | "notes" | "url");
        match kind {
            "input" if is_text => {
                self.typing(name, value);
                return true;
            }
            "change" => {}
            _ => return false,
        }
        let details = self.details.clone().unwrap_or_default();
        let id = todo.id.as_str();
        let last = self.next;
        match name {
            _ if is_text => {
                self.typed = None;
                self.page(|page| page.remove("state", "typed"));
                let old = match name {
                    "title" => &todo.title,
                    "url" => &details.url,
                    _ => &details.notes,
                };
                if self.forget(id, name) || old != value {
                    self.keep(id.to_owned(), name.to_owned(), value.to_owned());
                    self.save_kept();
                }
            }
            "day" if value.trim().is_empty() => {
                if todo.due.is_some() {
                    self.set_due(id, None);
                }
            }
            "day" => match words::read_day(value, self.now) {
                Some(day) => self.set_day(id, day),
                None => self.forget_text(),
            },
            "time" => {
                let day = todo.due.map_or(self.now.date(), |(due, _)| due.date());
                match quick::read_time(value) {
                    _ if value.trim().is_empty() => {
                        self.set_due(id, Some((day.to_datetime(Time::MIN), true)));
                    }
                    Some(time) => self.set_due(id, Some((day.to_datetime(time), false))),
                    None => self.forget_text(),
                }
            }
            "repeat" | "until" => {
                let (every, end) = words::split_rule(&todo.repeat);
                // Its number in the list. The one after the last is what there is already.
                let rule = value.parse().ok().and_then(|i: usize| words::RULES.get(i));
                let (every, end) = match name {
                    "repeat" => (rule.map_or(every.as_str(), |r| r.0), end.as_str()),
                    _ => (every.as_str(), value),
                };
                match words::with_end(every, end, self.now) {
                    Some(rule) => self.change(id, &[val("repeat", rule)]),
                    None => self.forget_text(),
                }
            }
            "remind" => {
                let remind = if value == "none" { "" } else { value };
                self.change(id, &[val("remind", remind)]);
            }
            "priority" => self.change(id, &[val("priority", value)]),
            "flag" => {
                let is_flagged = get(props, "checked") == Some("true");
                self.change(id, &[val("flagged", is_flagged.to_string())]);
            }
            "tags" => {
                // Without them, it is only about what is still being typed.
                let Some(values) = get(props, "values") else {
                    return true;
                };
                let mut tokens = byo_kit::tokens::Tokens::default();
                tokens.take(&[val("values", values)]);
                let all = tokens.all().map(|(t, _)| t.trim_start_matches('#'));
                let all: Vec<_> = all.filter(|t| !t.is_empty()).collect();
                self.change(id, &[val("tags", all.join(","))]);
            }
            "list" => self.change(id, &[val("list", value)]),
            _ => return false,
        }
        if matches!(name, "day" | "time" | "until") && self.next > last {
            self.asked.insert(self.next, Asked::Field);
        }
        true
    }

    /// Show what is true again instead of what nobody understands.
    fn forget_text(&mut self) {
        self.new_form();
        self.draw();
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let at = |name| number(props, name).unwrap_or(0.0).max(0.0) as usize;
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, is_first } => {
                self.set(key, is_first);
                return true;
            }
        }
        match (id, kind) {
            ("main", "activate") => self.show(),
            ("main", "action") if get(props, "name") == Some("settings") => {
                self.show();
                return self.act("settings", seat);
            }
            ("main", "open") => {
                self.show();
                for path in get(props, "paths").unwrap_or_default().lines() {
                    self.ask("import-reminders", &[val("path", path)], Asked::Other);
                }
                let url = get(props, "url").unwrap_or_default();
                if let Some(id) = id_of(url) {
                    self.reveal(id);
                } else if let Some(route) = routes::in_url(url, SCHEME) {
                    return self.go_to(route);
                }
            }
            ("nav", "navigate") => return self.go_to(get(props, "route").unwrap_or_default()),
            ("main", "share") => return self.receive(props),
            ("main", "quit") => {
                self.close();
                return true;
            }
            ("sort", "change") => {
                self.sort = Sort::of(value);
                self.draw();
            }
            ("trouble", "close") => self.page(|page| page.remove("notification", "trouble")),
            ("w", "close") => self.close(),
            ("w", "configure") => {
                byo_kit::device::configured("w", props);
                self.is_full = get(props, "mode") == Some("fullscreen");
                self.page(|page| page.resize("w", props));
            }
            ("w", "activate") => self.page(|page| page.focus("todos", seat)),
            ("body", "keydown") => return self.key(props, seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("pages", "back") => return self.act("back", seat),
            ("nav", "back") => {
                self.is_choosing = true;
                self.draw();
            }
            ("places", "range") => {
                self.side_range = (at("first"), at("last") + 1);
                self.draw();
            }
            ("todos", "range") => {
                self.range = (at("first"), at("last") + 1);
                self.draw();
            }
            ("places", "select") => {
                let side = get(props, "selected").and_then(|s| s.parse().ok());
                let side = side.and_then(|at| self.sides().into_iter().nth(at));
                match side {
                    Some(Side::Place(place)) => self.go(place),
                    _ => self.reselect(),
                }
            }
            ("todos", "select") => {
                let row = get(props, "selected").and_then(|s| s.parse().ok());
                let id = row.and_then(|row| self.todo_at(row)).map(|t| t.id.clone());
                match row.is_some() && id.is_none() {
                    true => self.reselect(),
                    false => self.choose(id),
                }
            }
            ("places", "open") => self.page(|page| page.focus("todos", seat)),
            ("todos", "open") => {
                let id = self.todo_at(at("index")).map(|t| t.id.clone());
                if id.is_some() {
                    self.is_detailed = true;
                    self.choose(id);
                    // On a phone, that would bring up the keyboard for everyone who only wants to look.
                    if !byo_kit::device::is_phone("w") {
                        self.write_title(seat);
                    }
                }
            }
            // Someone has swiped one.
            ("todos", "press") => {
                let name = get(props, "action").unwrap_or_default();
                let id = self.todo_at(at("index")).map(|t| t.id.clone());
                if id.is_none() || !matches!(name, "delete" | "flag" | "done") {
                    return false;
                }
                self.choose(id);
                return self.act(name, seat);
            }
            ("todos", "dragstart") => self.start_drag(at("index"), seat),
            ("place-name", "change") => {
                if let Some(id) = self.renaming.take()
                    && !value.trim().is_empty()
                {
                    self.set_list(&id, "label", value.trim());
                }
                self.draw();
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("ask", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", "ask"));
                let list = match &self.place {
                    Place::List(id) => Some(val("list", &**id)),
                    _ => None,
                };
                for path in get(props, "paths").unwrap_or_default().lines() {
                    let mut all = vec![val("path", path)];
                    all.extend(list.clone());
                    self.ask("import-reminders", &all, Asked::Other);
                }
            }
            (_, "dragend") if self.drags.get(id, &self.client).is_some() => {
                // Whoever has taken it says so later.
                if get(props, "action").is_none_or(str::is_empty) {
                    self.end_drag(id);
                }
            }
            (_, "dragover") => return self.dragged_over(id, props),
            (_, "dragleave") => {
                self.over = None;
                self.draw();
            }
            (_, "drop") => self.drop(id, props),
            (_, "pointerdown") => return self.menu_for(id, props),
            _ if id.starts_with("find-") && kind == "input" => {
                value.clone_into(&mut self.text);
                // Where there is only space for one page, it is the one with what was found.
                (self.is_choosing, self.is_detailed) = (false, false);
                self.draw();
            }
            _ if id.starts_with("add-") => {
                if index_of(id, "add-").map(|n| n as u64) != Some(self.adder) {
                    return false;
                }
                self.typed_entry(value);
                match kind == "change" {
                    true if has(props, "entered") => self.add(seat),
                    true => self.put_back(),
                    false => {}
                }
            }
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "menu" | "pop", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                (Some(("info", row)), "press") => {
                    let todo = row.parse().ok().and_then(|row| self.todo_at(row));
                    let id = todo.map(|t| t.id.clone());
                    self.is_detailed = id.is_some();
                    self.choose(id);
                }
                (Some(("check", row)), "change") => {
                    let row = row.parse().ok().and_then(|row| self.todo_at(row));
                    let Some(todo) = row.cloned() else {
                        return false;
                    };
                    self.complete(&todo.id, !todo.is_done);
                }
                (Some((form, name)), _) if form == format!("in{}", self.form) => {
                    return self.edit(name, kind, props);
                }
                _ => return false,
            },
        }
        true
    }

    /// Show one that someone has clicked on elsewhere.
    fn reveal(&mut self, id: String) {
        self.is_choosing = false;
        if self.todos.is_empty() {
            self.wanted = Some(id);
            return self.draw();
        }
        self.end_search();
        self.is_detailed = true;
        let list = self.todo(&id).map(|t| t.list.clone());
        self.place = list.map_or(Place::All, Place::List);
        self.choose(Some(id));
        self.load();
    }

    /// The menu of the right button, for a list or a reminder
    fn menu_for(&mut self, id: &str, props: &[Prop]) -> bool {
        if get(props, "button") != Some("2") {
            return false;
        }
        let mut page = Page::new(());
        if let Some(at) = index_of(id, "place-") {
            let Some(Side::Place(Place::List(list))) = self.sides().into_iter().nth(at) else {
                return false;
            };
            // The menu is about the one that is shown.
            self.go(Place::List(list));
            self.is_choosing = true;
            self.draw();
            draw::list_menu(self, props, &mut page);
        } else {
            let row = index_of(id, "row-").and_then(|at| self.todo_at(at));
            let Some(id) = row.map(|t| t.id.clone()) else {
                return false;
            };
            self.choose(Some(id));
            draw::todo_menu(self, props, &mut page);
        }
        page.send(&self.out);
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let target = get(props, "target").unwrap_or_default();
        let target = local(target);
        let is_finding = target.starts_with("find-");
        let is_adding = target.starts_with("add-");
        let is_in_field =
            is_finding || is_adding || index_of(target, "in").is_some() || target == "place-name";
        let key = get(props, "key").unwrap_or_default();
        if self.renaming.is_some() && matches!(key, "Escape" | "Enter") {
            self.renaming = None;
            self.draw();
            return true;
        }
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            // In a field, these are about its text.
            let is_about_text = is_in_field && matches!(name, "delete" | "undo" | "redo");
            return !is_about_text && self.act(name, seat);
        }
        match key {
            "Delete" | "Backspace" if !is_in_field => return self.act("delete", seat),
            " " if !is_in_field => return self.act("done", seat),
            // Fields only say that something was entered if it is another text than at first.
            "Enter" if is_adding => {
                let is_old = !self.entry.is_empty() && self.entry == self.old_entry;
                if !is_old || target != format!("add-{}", self.adder) {
                    return false;
                }
                self.add(seat);
            }
            "Enter" if index_of(target, "in").is_some() => {
                self.finish_typing();
                return false;
            }
            "ArrowDown" if is_finding || is_adding => {
                self.page(|page| page.focus("todos", seat));
            }
            "Escape" if is_finding => {
                self.end_search();
                self.draw();
                self.page(|page| page.focus("todos", seat));
            }
            "Escape" if is_adding => self.page(|page| page.focus("todos", seat)),
            "Escape" if self.is_stepping() && self.is_detailed => return self.act("back", seat),
            "Escape" if self.chosen.is_some() => self.choose(None),
            "Escape" if self.is_narrow() && !self.is_choosing => {
                self.is_choosing = true;
                self.draw();
            }
            _ => return false,
        }
        true
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            // From before a crash
            Command::Upsert { kind, id, props } if kind == "state" => {
                let text = |name| get(&props, name).unwrap_or_default().to_owned();
                self.page(|page| page.remove("state", &id));
                if id == "entry" {
                    self.adder += 1;
                    self.old_entry = text("text");
                    self.typed_entry(&text("text"));
                } else if id == "typed" {
                    self.keep(text("id"), text("name"), text("text"));
                    self.save_kept();
                }
            }
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(seq, asked, &props);
                }
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map_or("", |t| t.as_ref());
                let answer = match kind.as_str() {
                    "paste" => self.give(target, &props),
                    _ => vec![val("error", "unhandled")],
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Message { kind, target, .. } if kind.as_str() == "dropped" => {
                self.end_drag(&target);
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
                return self.is_open;
            }
            _ => {}
        }
        true
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: Vec<Command>) -> bool {
        if byo_kit::formats::is_new(&commands) && self.is_open {
            self.page(draw::translate);
            self.draw();
        }
        let is_ours = |c: &Command| match c {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => kind == "calendars" || kind == "reminder-list",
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
}

/// `byo-reminders:<id>`, as notifications have it. What begins with a slash is a route.
fn id_of(url: &str) -> Option<String> {
    let id = url.strip_prefix(SCHEME)?.strip_prefix(':')?;
    (!id.is_empty() && !id.starts_with('/')).then(|| byo_kit::uri::decode(id))
}

/// Until its window is closed
pub fn run(io: Io, args: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let now = Zoned::now().datetime();
    let mut reminders = Reminders::new(SharedOut::new(io.output), io.client, now);
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| drop(sender.send(commands)));
    });
    reminders.show();
    if let Some(id) = args.iter().find_map(|a| id_of(a)) {
        reminders.reveal(id);
    }
    if let Some(route) = args.iter().find_map(|a| routes::in_url(a, SCHEME)) {
        reminders.go_to(route);
    }
    if args.iter().any(|a| a == "--settings") {
        reminders.act("settings", "");
    }
    loop {
        // What is due changes with the time.
        let wait = 60 - Zoned::now().second().clamp(0, 59) as u64;
        let input = inputs.recv_timeout(Duration::from_secs(wait));
        reminders.now = Zoned::now().datetime();
        match input {
            Ok(commands) => {
                if !reminders.commands(commands) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => reminders.draw(),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    reminders.finish_typing();
    0
}

#[cfg(test)]
mod tests;
