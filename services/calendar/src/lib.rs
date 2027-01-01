//! Knows what is in calendars, for everyone who shows or changes them, and reminds of it. See
//! `CALENDAR.md`.

mod ics;
mod kept;
mod repeat;
mod store;

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::apps::Badge;
use byo_kit::findable::{Findable, Item};
use byo_kit::objects::local;
use byo_kit::opening;
use byo_kit::out::{SharedOut, flag, lines, val};
use byo_kit::props::{get, has};
use byo_kit::tr;
use byo_kit::undo::History;
use byo_kit::watch::Watch;
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{ToSpan, Zoned};
use kept::Kept;
use store::todo::{Todo, TodoChange};
use store::{Before, Change, Moment, Scope, Store};

/// Who gets the requests
const ALL: &str = "all";

/// Reminders can be this long before what they are about.
const AHEAD: i64 = 32;

enum Input {
    Commands(Vec<Command>),
    /// Something in the folder
    Changed,
    End,
}

/// What a notification is about
enum About {
    Event(Moment),
    Todo(Todo),
}

/// A reminder that is shown, or will be again
struct Reminder {
    about: About,
    /// When it comes back
    later: Option<Zoned>,
}

struct Calendars {
    out: SharedOut,
    store: Store,
    /// What others know about the calendars and lists, by their types and IDs
    told: BTreeMap<(&'static str, String), Vec<Prop>>,
    version: u64,
    /// For `byo-search`
    findable: [Findable; 2],
    /// Until when reminders have been shown
    reminded: Zoned,
    /// The same for what is to be done, which counts even if nobody was there at the time
    reminded_todos: Zoned,
    /// Where that is kept
    kept: Option<PathBuf>,
    reminders: BTreeMap<u64, Reminder>,
    /// How many are due, at the icon of the app
    badge: Badge,
    next: u64,
    /// Undoing something in one app shouldn't change what is in another one.
    events: History,
    todos: History,
    opener: Option<String>,
    requests: u64,
}

/// `2026-12-24` or `2026-12-24T18:00`, and whether it is a whole day
fn time(text: &str) -> Option<(DateTime, bool)> {
    match text.contains('T') {
        true => Some((text.parse().ok()?, false)),
        false => Some((text.parse::<Date>().ok()?.to_datetime(Time::MIN), true)),
    }
}

/// The calendar with the event that is meant, as the same one can be in several
fn from(props: &[Prop]) -> Option<&str> {
    get(props, "from").map(local)
}

fn zoned(at: DateTime) -> Option<Zoned> {
    at.to_zoned(TimeZone::system()).ok()
}

fn show_time(time: &Zoned, is_all_day: bool) -> String {
    let format = if is_all_day {
        "%Y-%m-%d"
    } else {
        "%Y-%m-%dT%H:%M"
    };
    time.strftime(format).to_string()
}

/// Read what someone wants an event to be like.
fn change(props: &[Prop]) -> Result<Change, String> {
    let text = |name: &str| get(props, name).map(str::to_owned);
    let time = match (get(props, "start"), get(props, "end")) {
        (None, None) => None,
        (start, end) => {
            let start = start.and_then(time);
            let end = end.and_then(time);
            let Some(((start, is_day), (end, _))) = start.zip(end).filter(|(s, e)| s.1 == e.1)
            else {
                return Err(tr!("The start and end must both be dates or both be times.").into());
            };
            let is_ordered = if is_day { start < end } else { start <= end };
            if !is_ordered {
                return Err(tr!("The end must be after the start.").into());
            }
            Some((start, end, is_day))
        }
    };
    let remind = get(props, "remind").map(|all| {
        let all = all.split_whitespace().filter_map(|m| m.parse().ok());
        all.collect()
    });
    // A line break would be a line of its own in the file.
    let repeat = text("repeat").map(|r| r.replace(|c: char| c.is_control() || c == ':', ""));
    Ok(Change {
        title: text("title"),
        place: text("place"),
        notes: text("notes"),
        url: text("url"),
        time,
        repeat,
        remind,
        calendar: text("calendar").map(|c| local(&c).to_owned()),
    })
}

/// Read what someone wants a reminder to be like.
fn todo_change(props: &[Prop]) -> Result<TodoChange, String> {
    let text = |name: &str| get(props, name).map(str::to_owned);
    let due = match get(props, "due") {
        Some("") => Some(None),
        Some(due) => Some(Some(time(due).ok_or(tr!("The due date isn’t valid."))?)),
        None => None,
    };
    let priority = match get(props, "priority") {
        Some("high") => Some(1),
        Some("medium") => Some(5),
        Some("low") => Some(9),
        Some("" | "none") => Some(0),
        Some(_) => return Err(tr!("The priority must be high, medium, low, or none.").into()),
        None => None,
    };
    let is_flagged = match get(props, "flagged") {
        Some(value) => Some(value != "false"),
        None => has(props, "flagged").then_some(true),
    };
    let remind = get(props, "remind").map(|all| {
        let all = all.split_whitespace().filter_map(|m| m.parse().ok());
        all.collect()
    });
    let tags = get(props, "tags").map(|all| {
        let all = all.split([',', '\n']).map(str::trim);
        all.filter(|t| !t.is_empty()).map(str::to_owned).collect()
    });
    Ok(TodoChange {
        title: text("title").map(|t| t.replace(['\n', '\r'], " ")),
        notes: text("notes"),
        url: text("url"),
        due,
        repeat: text("repeat").map(|r| r.replace(|c: char| c.is_control() || c == ':', "")),
        remind,
        priority,
        is_flagged,
        tags,
        parent: text("parent"),
        list: get(props, "list").map(list_id),
    })
}

/// A list is the same as a calendar, but another object if someone looks at it.
fn list_id(id: &str) -> String {
    let id = local(id);
    match id.strip_prefix("todo-") {
        Some(name) => format!("in-{name}"),
        None => id.to_owned(),
    }
}

fn list_object(id: &str) -> String {
    format!("todo-{}", id.strip_prefix("in-").unwrap_or(id))
}

fn show_priority(priority: u8) -> &'static str {
    match priority {
        0 => "",
        1..5 => "high",
        5 => "medium",
        _ => "low",
    }
}

fn is_about_todos(kind: &str, props: &[Prop]) -> bool {
    match kind {
        "undo" | "redo" => get(props, "of") == Some("reminders"),
        _ => matches!(
            kind,
            "put-reminder"
                | "remove-reminder"
                | "complete"
                | "arrange"
                | "create-list"
                | "remove-list"
                | "import-reminders"
        ),
    }
}

fn scope(props: &[Prop]) -> Scope {
    match get(props, "scope") {
        Some("one") => Scope::One,
        Some("following") => Scope::Following,
        _ => Scope::All,
    }
}

/// When it is, for people
fn describe(at: &Zoned, is_all_day: bool, more: &str, now: &Zoned) -> String {
    let days = (at.date() - now.date()).get_days();
    let mut text = match days {
        -1 => tr!("Yesterday").to_owned(),
        0 => tr!("Today").to_owned(),
        1 => tr!("Tomorrow").to_owned(),
        _ => byo_kit::formats::time(at, "%A, %-d %B"),
    };
    if !is_all_day {
        // Translators: {day} is a day such as “Tomorrow” or “Thursday, 24 December”.
        text = tr!(
            "{day} at {time}",
            day = text,
            time = byo_kit::formats::time(at, "%H:%M")
        );
    }
    if !more.is_empty() {
        text += &format!("\n{more}");
    }
    text
}

impl Calendars {
    fn new(out: SharedOut, store: Store, now: Zoned) -> Self {
        let events = Findable::new(
            out.clone(),
            byo_kit::here!(),
            byo_kit::tr_later!("Calendar"),
            "byo-agenda",
        );
        let todos = Findable::new(
            out.clone(),
            byo_kit::here!(),
            byo_kit::tr_later!("Reminders"),
            "byo-reminders",
        )
        .called("findable-reminders");
        Self {
            findable: [events, todos],
            out,
            store,
            told: BTreeMap::new(),
            version: 0,
            reminded: now.clone(),
            reminded_todos: now,
            kept: None,
            reminders: BTreeMap::new(),
            badge: Badge::new("byo-reminders"),
            next: 0,
            events: History::default(),
            todos: History::default(),
            opener: None,
            requests: 0,
        }
    }

    fn start(&mut self) {
        byo_kit::formats::observe(&self.out);
        self.out.batch(|em| {
            em.observe_many(&["opener"])?;
            em.upsert("calendars", ALL, &[val("version", "0")])
        });
        self.tell();
    }

    /// Go on after a restart, with what is in this file.
    fn remember(&mut self, path: PathBuf) {
        let kept = Kept::read(&path);
        self.kept = Some(path);
        if let Some(shown) = kept.shown {
            self.reminded_todos = shown.to_zoned(TimeZone::system());
        }
        for (time, id) in kept.later {
            if let Some(todo) = self.store.todo(&id).filter(|t| !t.is_done) {
                self.next += 1;
                let later = Some(time.to_zoned(TimeZone::system()));
                let about = About::Todo(todo);
                self.reminders.insert(self.next, Reminder { about, later });
            }
        }
    }

    /// Those that are shown now would be gone if this ended.
    fn keep(&self, now: &Zoned) {
        let Some(path) = &self.kept else { return };
        let later = self.reminders.values().filter_map(|r| match &r.about {
            About::Todo(todo) => {
                let time = r.later.as_ref().unwrap_or(now);
                Some((time.timestamp(), todo.id.clone()))
            }
            About::Event(_) => None,
        });
        let kept = Kept {
            shown: Some(self.reminded_todos.timestamp()),
            later: later.collect(),
        };
        kept.write(path);
    }

    /// Something is different. Whoever shows it asks again.
    fn tell(&mut self) {
        let mut new = BTreeMap::new();
        for (i, calendar) in self.store.calendars.iter().enumerate() {
            let props = |order: i64| {
                vec![
                    val("label", &*calendar.label),
                    val("color", &*calendar.color),
                    val("order", order.to_string()),
                    val("path", calendar.path.to_string_lossy()),
                ]
            };
            let order = i as i64;
            let read_only = || calendar.is_read_only.then(|| flag("read-only"));
            if calendar.is_calendar() {
                let mut props = props(order);
                props.extend(calendar.is_hidden.then(|| flag("hidden")));
                props.extend(read_only());
                new.insert(("calendar", calendar.id.clone()), props);
            }
            if calendar.is_list() {
                // Those that nobody has moved are after the others.
                let mut props = props(calendar.place.unwrap_or(order + 10_000));
                props.push(val("icon", &*calendar.symbol));
                props.extend(read_only());
                new.insert(("reminder-list", list_object(&calendar.id)), props);
            }
        }
        self.withdraw();
        self.version += 1;
        let version = [val("version", self.version.to_string())];
        self.out.batch(|em| {
            for (key, props) in &new {
                if self.told.get(key) != Some(props) {
                    em.upsert(key.0, &key.1, props)?;
                }
            }
            for key in self.told.keys().filter(|key| !new.contains_key(*key)) {
                em.destroy(key.0, &key.1)?;
            }
            em.patch("calendars", ALL, &version)
        });
        self.told = new;
        let events = self.items();
        let todo = |t: Todo| Item {
            kind: "reminder",
            title: t.title,
            date: t.due.map(|d| d.timestamp().as_second()),
            text: t.notes,
            uri: format!("byo-reminders:{}", t.id),
            key: t.id,
            people: String::new(),
        };
        let todos: Vec<Item> = self
            .store
            .todos()
            .into_iter()
            .filter(|t| !t.is_done)
            .map(todo)
            .collect();
        self.findable[0].set(events);
        self.findable[1].set(todos);
    }

    /// Events, for `byo-search`: of those that repeat, the next one, or else the last
    fn items(&self) -> Vec<Item> {
        let now = Zoned::now();
        let (Ok(from), Ok(to)) = (now.checked_sub(5.years()), now.checked_add(2.years())) else {
            return Vec::new();
        };
        let mut best: BTreeMap<String, Moment> = BTreeMap::new();
        // They are in order.
        for moment in self.store.moments(&from, &to) {
            let key = format!("{}/{}", moment.calendar, moment.id);
            if best.get(&key).is_none_or(|old| old.end < now) {
                best.insert(key, moment);
            }
        }
        let item = |(key, m): (String, Moment)| Item {
            kind: "event",
            title: m.title.clone(),
            date: Some(m.start.timestamp().as_second()),
            text: format!("{}\n{}", m.place, self.store.notes(&m)),
            uri: format!("byo-calendar:{}", m.start.date()),
            key,
            people: String::new(),
        };
        best.into_iter().map(item).collect()
    }

    /// Take back notifications about what is done by now, or will be at another time.
    fn withdraw(&mut self) {
        let is_old = |r: &Reminder| match &r.about {
            About::Todo(old) => {
                let now = self.store.todo(&old.id);
                now.is_none_or(|now| now.is_done || now.due != old.due)
            }
            About::Event(_) => false,
        };
        let old = self.reminders.iter().filter(|(_, r)| is_old(r));
        let old: Vec<_> = old.map(|(number, _)| *number).collect();
        for number in &old {
            let shown = self.reminders.remove(number);
            if shown.is_some_and(|r| r.later.is_none()) {
                let id = format!("reminder-{number}");
                self.out.batch(|em| em.destroy("notification", &id));
            }
        }
        if !old.is_empty() {
            self.keep(&Zoned::now());
        }
    }

    fn list_todos(&self, props: &[Prop]) -> Vec<Prop> {
        let mut all = self.store.todos();
        if !has(props, "completed") {
            all.retain(|t| !t.is_done);
        }
        if let Some(list) = get(props, "list").map(list_id) {
            all.retain(|t| t.list == list);
        }
        let text = get(props, "text").unwrap_or_default().trim();
        if !text.is_empty() {
            let finds = |t: &Todo| {
                let tags = t.tags.join(" ");
                byo_kit::find::rank(&[&t.title, &t.notes, &tags], text).is_some()
            };
            all.retain(finds);
        }
        let due = |t: &Todo| {
            let due = t.due.as_ref();
            due.map(|d| show_time(d, t.is_all_day)).unwrap_or_default()
        };
        vec![
            val("count", all.len().to_string()),
            lines("ids", &all, |t| t.id.clone()),
            lines("lists", &all, |t| list_object(&t.list)),
            lines("titles", &all, |t| t.title.clone()),
            lines("notes", &all, |t| t.notes.chars().take(200).collect()),
            lines("dues", &all, due),
            lines("priorities", &all, |t| show_priority(t.priority).to_owned()),
            lines("flags", &all, |t| {
                let flag = if t.is_flagged { "yes" } else { "" };
                flag.to_owned()
            }),
            lines("tags", &all, |t| t.tags.join(",")),
            lines("parents", &all, |t| t.parent.clone()),
            lines("repeats", &all, |t| t.repeat.clone()),
            lines("done", &all, |t| {
                let time = t.completed.as_ref().map(|c| show_time(c, false));
                // Some don't say when.
                let time = time.unwrap_or_else(|| "yes".to_owned());
                if t.is_done { time } else { String::new() }
            }),
        ]
    }

    fn todo(&self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let id = get(props, "id").unwrap_or_default();
        let todo = self
            .store
            .todo(id)
            .ok_or(tr!("The reminder doesn’t exist."))?;
        let remind: Vec<_> = todo.remind().iter().map(i64::to_string).collect();
        let due = todo.due.as_ref().map(|d| show_time(d, todo.is_all_day));
        let mut all = vec![
            val("id", &*todo.id),
            val("list", list_object(&todo.list)),
            val("title", &*todo.title),
            val("notes", &*todo.notes),
            val("url", &*todo.url),
            val("due", due.unwrap_or_default()),
            val("repeat", &*todo.repeat),
            val("remind", remind.join(" ")),
            val("priority", show_priority(todo.priority)),
            val("tags", todo.tags.join(",")),
            val("parent", &*todo.parent),
        ];
        all.extend(todo.is_flagged.then(|| flag("flagged")));
        all.extend(todo.is_done.then(|| flag("done")));
        Ok(all)
    }

    fn change_todos(&mut self, kind: &str, props: &[Prop]) -> io::Result<Vec<Prop>> {
        let id = get(props, "id").filter(|id| !id.is_empty());
        let ids = get(props, "ids").or(id).unwrap_or_default().lines();
        let ids: Vec<_> = ids.map(str::to_owned).collect();
        let list = get(props, "list").map(list_id);
        let label = get(props, "label").unwrap_or_default().trim();
        let done = match kind {
            "put-reminder" => {
                let change = todo_change(props).map_err(io::Error::other)?;
                vec![val("id", self.store.put_todo(id, &change)?)]
            }
            "remove-reminder" => {
                for id in &ids {
                    // It may have been a part of one before.
                    if ids.len() == 1 || self.store.todo(id).is_some() {
                        self.store.remove_todo(id)?;
                    }
                }
                Vec::new()
            }
            "complete" => {
                let is_done = get(props, "done") != Some("false");
                for id in &ids {
                    self.store.complete(id, is_done, &Zoned::now())?;
                }
                Vec::new()
            }
            "arrange" => {
                self.store.arrange(&ids)?;
                Vec::new()
            }
            "create-list" => {
                let id = self.store.create_list(label)?;
                vec![val("id", list_object(&id))]
            }
            "remove-list" => {
                self.store.remove_list(&list.unwrap_or_default())?;
                Vec::new()
            }
            _ => {
                let path = Path::new(get(props, "path").unwrap_or_default());
                let count = self.store.import_todos(path, list.as_deref())?;
                vec![val("count", count.to_string())]
            }
        };
        Ok(done)
    }

    fn events(&self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let now = Zoned::now();
        let text = get(props, "text").unwrap_or_default().trim();
        let limit = |name: &str, or: i64| match get(props, name) {
            Some(value) => {
                let time = time(value).and_then(|t| zoned(t.0));
                time.ok_or_else(|| format!("{name} should be a day or a time"))
            }
            None if text.is_empty() => Err(format!("{name} is missing")),
            None => now.checked_add(or.years()).map_err(|e| e.to_string()),
        };
        let mut all = self.store.moments(&limit("from", -1)?, &limit("to", 1)?);
        if !text.is_empty() {
            all.retain(|m| {
                let notes = self.store.notes(m);
                byo_kit::find::rank(&[&m.title, &m.place, &notes], text).is_some()
            });
        }
        if let Some(most) = get(props, "limit").and_then(|l| l.parse().ok()) {
            all.truncate(most);
        }
        Ok(vec![
            val("count", all.len().to_string()),
            lines("ids", &all, |m| m.id.clone()),
            lines("at", &all, |m| m.at.clone()),
            lines("calendars", &all, |m| m.calendar.clone()),
            lines("titles", &all, |m| m.title.clone()),
            lines("places", &all, |m| m.place.clone()),
            lines("starts", &all, |m| show_time(&m.start, m.is_all_day)),
            lines("ends", &all, |m| show_time(&m.end, m.is_all_day)),
        ])
    }

    fn event(&self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let at = get(props, "at").unwrap_or_default();
        let id = get(props, "id").unwrap_or_default();
        let (moment, details) = self
            .store
            .details(id, from(props), at)
            .ok_or(tr!("The event doesn’t exist."))?;
        let remind: Vec<_> = details.remind.iter().map(i64::to_string).collect();
        Ok(vec![
            val("id", moment.id),
            val("at", moment.at),
            val("calendar", moment.calendar),
            val("title", moment.title),
            val("place", moment.place),
            val("start", show_time(&moment.start, moment.is_all_day)),
            val("end", show_time(&moment.end, moment.is_all_day)),
            val("notes", details.notes),
            val("url", details.url),
            val("repeat", details.repeat),
            val("zone", details.zone),
            val("remind", remind.join(" ")),
        ])
    }

    fn take_back(&mut self, is_redo: bool, is_todo: bool) -> io::Result<Vec<Prop>> {
        let history = match is_todo {
            true => &mut self.todos,
            false => &mut self.events,
        };
        history.take_back(is_redo, |before| self.store.restore(before))?;
        Ok(Vec::new())
    }

    fn request(&mut self, kind: &str, props: &[Prop]) -> Result<Vec<Prop>, String> {
        match kind {
            "events" => return self.events(props),
            "event" => return self.event(props),
            "reminders" => return Ok(self.list_todos(props)),
            "reminder" => return self.todo(props),
            _ => {}
        }
        self.store.before.clear();
        let is_todo = is_about_todos(kind, props);
        let id = get(props, "id").unwrap_or_default();
        let at = get(props, "at").unwrap_or_default();
        let from = from(props);
        let calendar = get(props, "calendar").map(local);
        let done = match kind {
            "put" => {
                let change = change(props)?;
                let id = match id {
                    "" => self.store.add(&change),
                    id => self.store.change(id, from, at, scope(props), &change),
                };
                id.map(|id| vec![val("id", id)])
            }
            "remove" => self
                .store
                .remove(id, from, at, scope(props))
                .map(|()| Vec::new()),
            "import" => {
                let path = Path::new(get(props, "path").unwrap_or_default());
                let count = self.store.import(path, calendar);
                count.map(|count| vec![val("count", count.to_string())])
            }
            "create" => {
                let label = get(props, "label").unwrap_or_default().trim();
                self.store.create(label).map(|id| vec![val("id", id)])
            }
            "undo" | "redo" => {
                let done = self.take_back(kind == "redo", is_todo);
                self.store.before.clear();
                done
            }
            _ if is_todo => self.change_todos(kind, props),
            _ => return Err("unhandled".into()),
        };
        let before = std::mem::take(&mut self.store.before);
        self.changed(before, is_todo);
        self.tell();
        done.map_err(|e| e.to_string())
    }

    /// Remember what files were like, to undo that.
    fn changed(&mut self, before: Before, is_todo: bool) {
        let (own, other) = match is_todo {
            true => (&mut self.todos, &mut self.events),
            false => (&mut self.events, &mut self.todos),
        };
        other.forget(&before);
        own.add(before);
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
                let target = targets.first().map(|t| &**t).unwrap_or_default();
                if self
                    .findable
                    .iter()
                    .any(|f| f.answer(kind.as_str(), seq, target, &props))
                {
                    return;
                }
                let is_ours = targets.iter().any(|t| local(t) == ALL);
                let answer = match is_ours {
                    true => self.request(kind.as_str(), &props),
                    false => Err("unhandled".into()),
                };
                let answer = answer.unwrap_or_else(|e| vec![val("error", e)]);
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "set" => {
                let is_list = local(&target).starts_with("todo-");
                let id = list_id(&target);
                let names = match is_list {
                    true => &["label", "color", "icon", "order"][..],
                    false => &["label", "color", "hidden"],
                };
                for name in names {
                    let value = match get(&props, name) {
                        Some(value) => value,
                        None if has(&props, name) => "true",
                        None => continue,
                    };
                    if let Err(e) = self.store.set(&id, name, value) {
                        tracing::warn!("can't set {name} of {id}: {e}");
                    }
                }
                self.tell();
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let kind = kind.as_str();
                let handled = [val("handled", "true")];
                self.out.batch(|em| em.ack(kind, seq, &handled));
                self.answered(kind, &id, &props);
            }
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            _ => {}
        }
    }

    /// Someone did something with a reminder.
    fn answered(&mut self, kind: &str, id: &str, props: &[Prop]) {
        let Some((name, number)) = id.rsplit_once('-') else {
            return;
        };
        let Some((number, reminder)) = number
            .parse()
            .ok()
            .and_then(|n: u64| Some((n, self.reminders.get_mut(&n)?)))
        else {
            return;
        };
        match (name, kind) {
            ("later", "activate") => {
                let wait = match reminder.about {
                    About::Event(_) => 5_i64,
                    About::Todo(_) => 60,
                };
                reminder.later = Zoned::now().checked_add(wait.minutes()).ok();
            }
            ("complete", "activate") => {
                if let Some(About::Todo(todo)) = self.reminders.remove(&number).map(|r| r.about) {
                    self.store.before.clear();
                    if let Err(e) = self.store.complete(&todo.id, true, &Zoned::now()) {
                        tracing::warn!("can't complete “{}”: {e}", todo.title);
                    }
                    let before = std::mem::take(&mut self.store.before);
                    self.changed(before, true);
                    self.tell();
                }
            }
            ("reminder", "activate") => {
                let about = self.reminders.remove(&number).map(|r| r.about);
                let url = about.map(|about| match about {
                    About::Event(moment) => format!("byo-calendar:{}", moment.start.date()),
                    About::Todo(todo) => {
                        let id = byo_kit::uri::encode(todo.id.as_bytes());
                        format!("byo-reminders:{id}")
                    }
                });
                if let (Some(opener), Some(url)) = (&self.opener, url) {
                    let mut wish = vec![val("url", url)];
                    wish.extend(opening::asked_by(props));
                    self.requests += 1;
                    self.out
                        .batch(|em| em.request("open", self.requests, opener, &wish));
                }
            }
            (_, "close") => drop(self.reminders.remove(&number)),
            _ => return,
        }
        let id = format!("reminder-{number}");
        self.out.batch(|em| em.destroy("notification", &id));
        self.keep(&Zoned::now());
    }

    fn remind(&self, number: u64, about: &About, now: &Zoned) {
        let (app, app_id, title, none, body, category, actions) = match about {
            About::Event(moment) => (
                tr!("Calendar"),
                "org.byo.Agenda",
                &moment.title,
                tr!("Event"),
                describe(&moment.start, moment.is_all_day, &moment.place, now),
                "calendar.reminder",
                &[("later", tr!("Snooze 5 Minutes"))][..],
            ),
            About::Todo(todo) => {
                let list = self.store.calendars.iter().find(|c| c.id == todo.list);
                let list = list.map_or("", |c| c.label.as_str());
                let body = match &todo.due {
                    Some(due) => describe(due, todo.is_all_day, list, now),
                    None => list.to_owned(),
                };
                (
                    tr!("Reminders"),
                    "org.byo.Reminders",
                    &todo.title,
                    tr!("Reminder"),
                    body,
                    "reminder.due",
                    &[
                        // Translators: The verb, on a button: mark a reminder as completed
                        ("complete", tr!("Complete")),
                        ("later", tr!("Snooze 1 Hour")),
                    ][..],
                )
            }
        };
        let title = if title.is_empty() { none } else { title };
        let props = [
            val("app", app),
            val("app-id", app_id),
            val("summary", title),
            val("body", body),
            val("category", category),
            val("timeout", "0"),
            flag("default"),
        ];
        self.out.batch(|em| {
            let id = format!("reminder-{number}");
            em.upsert_with("notification", &id, &props, |em| {
                for (name, label) in actions {
                    let label = [val("label", *label)];
                    em.upsert("action", &format!("{name}-{number}"), &label)?;
                }
                Ok(())
            })
        });
    }

    /// Show the reminders whose time has come. Returns when there are more.
    fn tick(&mut self, now: &Zoned) -> Option<Zoned> {
        let again = self.reminders.iter_mut().filter_map(|(number, r)| {
            let is_due = r.later.as_ref().is_some_and(|l| l <= now);
            is_due.then(|| r.later = None).map(|()| *number)
        });
        let again: Vec<_> = again.collect();
        for number in &again {
            self.remind(*number, &self.reminders[number].about, now);
        }
        let mut is_new = !again.is_empty();
        // They can be long after it has begun, but only in broken files.
        let from = self.reminded.checked_sub(1.days()).ok()?;
        let to = now.checked_add(AHEAD.days()).ok()?;
        let all = self.store.moments(&from, &to);
        let mut next: Option<Zoned> = self
            .reminders
            .values()
            .filter_map(|r| r.later.clone())
            .min();
        for moment in all {
            // Twice at the same time says nothing more.
            let is_due = |t: &&Zoned| **t > self.reminded && *t <= now;
            if moment.reminders.iter().any(|t| is_due(&t)) {
                self.show(About::Event(moment), now);
                continue;
            }
            let coming = moment.reminders.into_iter().filter(|t| t > now);
            next = coming.chain(next).min();
        }
        self.reminded = now.clone();
        let mut count = 0;
        for todo in self.store.todos().into_iter().filter(|t| !t.is_done) {
            // Those for a whole day are due when it begins.
            if let Some(due) = &todo.due {
                match due <= now {
                    true => count += 1,
                    false => next = next.into_iter().chain([due.clone()]).min(),
                }
            }
            let is_due = |t: &Zoned| *t > self.reminded_todos && t <= now;
            let coming = todo.alarms.iter().filter(|t| *t > now).cloned();
            next = coming.chain(next).min();
            if todo.alarms.iter().any(is_due) {
                self.show(About::Todo(todo), now);
                is_new = true;
            }
        }
        self.badge.tell(count, &self.out);
        self.reminded_todos = now.clone();
        if is_new {
            self.keep(now);
        }
        next
    }

    fn show(&mut self, about: About, now: &Zoned) {
        self.next += 1;
        self.remind(self.next, &about, now);
        let later = None;
        self.reminders.insert(self.next, Reminder { about, later });
    }
}

fn watch(root: &Path, sender: Sender<Input>) -> Option<Watch> {
    let _ = std::fs::create_dir_all(root);
    let mut watch = Watch::new(move |_| drop(sender.send(Input::Changed)))?;
    watch.tree(root);
    Some(watch)
}

/// Until the input ends
pub fn run(io: Io, _args: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let store = Store::new(Store::folder());
    let _watcher = watch(store.root(), sender.clone());
    let mut calendars = Calendars::new(SharedOut::new(io.output), store, Zoned::now());
    calendars.start();
    calendars.remember(Kept::path());
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)));
        });
        let _ = sender.send(Input::End);
    });
    loop {
        let now = Zoned::now();
        let next = calendars.tick(&now);
        // Someone may set the clock, or the computer may sleep.
        let minute = Duration::from_secs(60);
        let wait = next.map(|n| n.duration_since(&now).unsigned_abs());
        let wait = wait.map_or(minute, |w| w.min(minute));
        let mut has_changed = false;
        let mut input = inputs.recv_timeout(wait);
        loop {
            match input {
                Ok(Input::Commands(commands)) => {
                    commands.into_iter().for_each(|c| calendars.command(c));
                }
                Ok(Input::Changed) => {
                    // Whoever synchronizes changes many at once.
                    if !std::mem::replace(&mut has_changed, true) {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
                Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return 0,
                Err(RecvTimeoutError::Timeout) => break,
            }
            input = inputs.try_recv().map_err(|_| RecvTimeoutError::Timeout);
        }
        if has_changed {
            calendars.store.update();
            calendars.tell();
        }
    }
}

#[cfg(test)]
mod tests {
    use byo_kit::out::test_out;

    use super::*;

    #[test]
    fn requests_and_reminders() {
        let root = std::env::temp_dir().join(format!("byo-calendar-main-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (out, take) = test_out();
        let noon = zoned("2026-12-24T12:00".parse().unwrap()).unwrap();
        let mut calendars = Calendars::new(out, Store::new(root.clone()), noon.clone());
        calendars.start();
        let out = take();
        assert!(
            out.contains("+calendar in-personal label=Personal"),
            "{out}"
        );
        let mut send = |text: &str| {
            let commands = byo::parser::parse(text).unwrap();
            commands.into_iter().for_each(|c| calendars.command(c));
            take()
        };
        let out = send(
            "+opener a:opener ?put 0 all title=\"Tea\" start=\"2026-12-24T14:00\" \
             end=\"2026-12-24T15:00\" remind=\"60\" repeat=\"FREQ=DAILY\"",
        );
        assert!(
            out.contains(".put 0 id=") && out.contains("version=2"),
            "{out}"
        );
        let out = send("?events 1 all from=2026-12-24 to=2026-12-26");
        assert!(
            out.contains("count=2") && out.contains("titles=\"Tea\\nTea\""),
            "{out}"
        );
        assert!(
            out.contains("starts=\"2026-12-24T14:00\\n2026-12-25T14:00\""),
            "{out}"
        );
        assert!(send("?events 2 all text=tea limit=1").contains("count=1"));
        assert!(send("?events 3 all").contains("error"));
        assert!(
            send("?put 4 all title=x start=\"2026-12-24\" end=\"2026-12-24\"").contains("error")
        );
        assert!(send("?put 5 other title=x").contains("error=unhandled"));
        send("?undo 6 all");
        assert!(send("?events 7 all text=tea").contains("count=0"));
        send("?redo 8 all");
        let out = send(".set in-personal color=\"#123456\" hidden");
        assert!(
            out.contains("color=\"#123456\"") && out.contains(" hidden"),
            "{out}"
        );
        assert!(send("?events 9 all text=tea").contains("count=0"));
        send(".set in-personal hidden=false");

        let later = |minutes: i64| noon.checked_add(minutes.minutes()).unwrap();
        assert_eq!(calendars.tick(&later(59)), Some(later(60)));
        assert!(!take().contains("notification"));
        assert_eq!(calendars.tick(&later(60)), Some(later(60 + 24 * 60)));
        let out = take();
        assert!(out.contains("body=\"Today at 14:00\""), "{out}");
        calendars.tick(&later(61));
        assert_eq!(take(), "");
        let mut send = |text: &str| {
            let commands = byo::parser::parse(text).unwrap();
            commands.into_iter().for_each(|c| calendars.command(c));
            take()
        };
        assert!(send("!activate 0 later-1").contains("-notification reminder-1"));
        calendars.tick(&Zoned::now().checked_add(6.minutes()).unwrap());
        assert!(take().contains("+notification reminder-1"));
        for command in byo::parser::parse("!activate 1 reminder-1").unwrap() {
            calendars.command(command);
        }
        assert!(take().contains("?open 1 a:opener url=byo-calendar:2026-12-24"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn what_is_to_be_done() {
        let root = std::env::temp_dir().join(format!("byo-to-do-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (out, take) = test_out();
        let noon = zoned("2026-12-24T12:00".parse().unwrap()).unwrap();
        let mut calendars = Calendars::new(out, Store::new(root.clone()), noon.clone());
        calendars.start();
        calendars.remember(root.join(".kept"));
        assert!(!take().contains("reminder-list"));
        fn send(calendars: &mut Calendars, take: &dyn Fn() -> String, text: &str) -> String {
            let commands = byo::parser::parse(text).unwrap();
            commands.into_iter().for_each(|c| calendars.command(c));
            take()
        }
        let out = send(
            &mut calendars,
            &take,
            "?put-reminder 0 all title=Milk due=\"2026-12-24T17:00\" remind=0 priority=high \
             flagged tags=\"shop,home\"",
        );
        // The first one makes a list, and there is still a calendar.
        assert!(
            out.contains("+reminder-list todo-reminders label=Reminders"),
            "{out}"
        );
        assert!(!out.contains("-calendar"), "{out}");
        let id = out.split(" id=").last().unwrap().split_whitespace().next();
        let id = id.unwrap().to_owned();
        let out = send(&mut calendars, &take, "?reminders 1 all");
        for part in [
            "count=1",
            "lists=todo-reminders",
            "titles=Milk",
            "dues=2026-12-24T17:00",
            "priorities=high",
            "flags=yes",
            "tags=\"shop,home\"",
        ] {
            assert!(
                out.contains(part) || out.replace('"', "").contains(part),
                "{part}: {out}"
            );
        }
        assert!(
            send(
                &mut calendars,
                &take,
                "?events 2 all from=2026-12-24 to=2026-12-25"
            )
            .contains("count=0")
        );
        assert!(send(&mut calendars, &take, "?undo 3 all").contains("error"));
        let out = send(
            &mut calendars,
            &take,
            "?put-reminder 4 all title=x due=soon",
        );
        assert!(out.contains("error"), "{out}");
        let set = ".set in:todo-reminders color=\"#112233\" icon=\"sf:cart\" order=3";
        let out = send(&mut calendars, &take, set);
        assert!(out.contains("order=3") && out.contains("sf:cart"), "{out}");

        let five = noon.checked_add(5.hours()).unwrap();
        assert_eq!(calendars.tick(&noon), Some(five.clone()));
        assert!(take().ends_with("+app-badge app-badge for=byo-reminders count=0\n\x1b\\"));
        calendars.tick(&five);
        let out = take();
        assert!(
            out.contains("+notification reminder-1") && out.contains("+action complete-1"),
            "{out}"
        );
        assert!(out.contains("Today at 17:00\\nReminders"), "{out}");
        // It is at the icon from then on.
        assert!(out.contains("for=byo-reminders count=1"), "{out}");

        // It comes back if this ends before someone has done anything about it.
        let (other, take_other) = test_out();
        let later = five.checked_add(2.hours()).unwrap();
        let mut next = Calendars::new(other, Store::new(root.clone()), later.clone());
        next.kept = None;
        next.remember(root.join(".kept"));
        next.tick(&Zoned::now().max(later));
        assert!(take_other().contains("summary=Milk"));

        let out = send(&mut calendars, &take, "!activate 0 complete-1");
        assert!(out.contains("-notification reminder-1"), "{out}");
        assert!(send(&mut calendars, &take, "?reminders 5 all").contains("count=0"));
        calendars.tick(&five);
        assert!(take().contains("for=byo-reminders count=0"));
        let out = send(
            &mut calendars,
            &take,
            "?undo 6 all of=reminders ?reminders 7 all",
        );
        assert!(out.contains("count=1"), "{out}");
        send(
            &mut calendars,
            &take,
            &format!("?remove-reminder 8 all id={id}"),
        );
        let out = send(&mut calendars, &take, "?reminders 9 all completed");
        assert!(
            out.contains("count=0") && !out.contains("-reminder-list"),
            "{out}"
        );
        let out = send(
            &mut calendars,
            &take,
            "?remove-list 10 all list=todo-reminders",
        );
        assert!(out.contains("-reminder-list todo-reminders"), "{out}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
