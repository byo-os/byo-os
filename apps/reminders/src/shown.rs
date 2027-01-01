//! Which reminders are shown, and in which order.

use std::collections::{HashMap, HashSet};

use byo::Prop;
use byo_kit::dates::{days_between, read_time};
use byo_kit::props::get;
use byo_kit::{tr, tr_later};
use jiff::civil::{Date, DateTime};

use crate::words;

/// What is inside of something inside of something is only moved to the right so often.
const DEEPEST: usize = 6;

/// One reminder, as the list knows it
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Todo {
    pub id: String,
    pub list: String,
    pub title: String,
    pub notes: String,
    pub due: Option<(DateTime, bool)>,
    pub priority: String,
    pub is_flagged: bool,
    pub tags: Vec<String>,
    /// What it is a part of, or nothing
    pub parent: String,
    pub repeat: String,
    pub is_done: bool,
    pub completed: Option<DateTime>,
}

impl Todo {
    pub fn read_all(props: &[Prop]) -> Vec<Self> {
        let count = get(props, "count").and_then(|c| c.parse().ok());
        let columns: HashMap<_, Vec<_>> = [
            "ids",
            "lists",
            "titles",
            "notes",
            "dues",
            "priorities",
            "flags",
            "tags",
            "parents",
            "repeats",
            "done",
        ]
        .into_iter()
        .map(|name| {
            (
                name,
                get(props, name).unwrap_or_default().split('\n').collect(),
            )
        })
        .collect();
        let read = |i: usize| {
            let text = |name: &str| {
                let column: Option<&Vec<&str>> = columns.get(name);
                column.and_then(|c| c.get(i)).copied().unwrap_or_default()
            };
            let tags = text("tags").split(',').filter(|t| !t.is_empty());
            Self {
                id: text("ids").to_owned(),
                list: text("lists").to_owned(),
                title: text("titles").to_owned(),
                notes: text("notes").to_owned(),
                due: read_time(text("dues")),
                priority: text("priorities").to_owned(),
                is_flagged: !text("flags").is_empty(),
                tags: tags.map(str::to_owned).collect(),
                parent: text("parents").to_owned(),
                repeat: text("repeats").to_owned(),
                is_done: !text("done").is_empty(),
                completed: read_time(text("done")).map(|(time, _)| time),
            }
        };
        let all = (0..count.unwrap_or(0)).map(read);
        all.filter(|t| !t.id.is_empty()).collect()
    }

    pub fn is_overdue(&self, now: DateTime) -> bool {
        let is_over = |(due, is_all_day): (DateTime, bool)| match is_all_day {
            true => due.date() < now.date(),
            false => due < now,
        };
        !self.is_done && self.due.is_some_and(is_over)
    }
}

/// What is chosen at the left
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    Today,
    Scheduled,
    All,
    Flagged,
    Completed,
    List(String),
    Tag(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sort {
    Manual,
    Due,
    Priority,
    Title,
}

impl Sort {
    pub const ALL: [(Self, &'static str, &'static str); 4] = [
        (Self::Manual, "manual", tr_later!("Sort Manually")),
        (Self::Due, "due", tr_later!("Sort by Due Date")),
        (Self::Priority, "priority", tr_later!("Sort by Priority")),
        (Self::Title, "title", tr_later!("Sort by Title")),
    ];

    pub fn of(name: &str) -> Self {
        let found = Self::ALL.iter().find(|s| s.1 == name);
        found.map_or(Self::Manual, |s| s.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    Heading {
        label: String,
        is_late: bool,
    },
    /// Which one it is, and in how many others it is
    Todo {
        at: usize,
        depth: usize,
    },
}

pub struct View<'a> {
    pub todos: &'a [Todo],
    /// The IDs and names of lists, in their order
    pub lists: &'a [(String, String)],
    pub place: &'a Place,
    pub sort: Sort,
    pub shows_done: bool,
    pub text: &'a str,
    pub now: DateTime,
}

fn heading(label: impl Into<String>) -> Row {
    Row::Heading {
        label: label.into(),
        is_late: false,
    }
}

fn late() -> Row {
    Row::Heading {
        // Translators: A heading above reminders that are late
        label: tr!("Overdue").to_owned(),
        is_late: true,
    }
}

/// Whether one that isn't done belongs into a place
pub fn is_in(todo: &Todo, place: &Place, today: Date) -> bool {
    match place {
        Place::Today => todo.due.is_some_and(|(due, _)| due.date() <= today),
        Place::Scheduled => todo.due.is_some(),
        Place::All => true,
        Place::Flagged => todo.is_flagged,
        Place::Completed => todo.is_done,
        Place::List(list) => todo.list == *list,
        Place::Tag(tag) => {
            let tag = tag.to_lowercase();
            todo.tags.iter().any(|t| t.to_lowercase() == tag)
        }
    }
}

fn rank(priority: &str) -> u8 {
    match priority {
        "high" => 0,
        "medium" => 1,
        "low" => 2,
        _ => 3,
    }
}

impl View<'_> {
    pub fn rows(&self) -> Vec<Row> {
        if !self.text.trim().is_empty() {
            return self.found();
        }
        let today = self.now.date();
        let is_shown = |t: &Todo| match self.place {
            Place::Completed => t.is_done,
            _ => (self.shows_done || !t.is_done) && is_in(t, self.place, today),
        };
        let all = (0..self.todos.len()).filter(|i| is_shown(&self.todos[*i]));
        let all: Vec<_> = all.collect();
        match self.place {
            Place::Today | Place::Scheduled => self.by_day(all),
            Place::Completed => self.completed(all),
            Place::List(_) => self.tree(&all),
            Place::All => {
                let mut rows = Vec::new();
                for (id, label) in self.lists {
                    let own = all.iter().copied().filter(|i| self.todos[*i].list == *id);
                    let own: Vec<_> = own.collect();
                    if !own.is_empty() {
                        rows.push(heading(&**label));
                        rows.extend(self.tree(&own));
                    }
                }
                rows
            }
            Place::Flagged | Place::Tag(_) => self.flat(all),
        }
    }

    fn sort(&self, all: &mut [usize]) {
        let todo = |i: &usize| &self.todos[*i];
        // Without a day, they are after the others.
        let due = |i: &usize| todo(i).due.map_or(DateTime::MAX, |(due, _)| due);
        match self.sort {
            Sort::Manual => {}
            Sort::Due => all.sort_by_key(due),
            Sort::Priority => all.sort_by_key(|i| (rank(&todo(i).priority), due(i))),
            Sort::Title => {
                all.sort_by(|a, b| byo_kit::find::compare_names(&todo(a).title, &todo(b).title));
            }
        }
        // What is done is out of the way.
        all.sort_by_key(|i| todo(i).is_done);
    }

    fn flat(&self, mut all: Vec<usize>) -> Vec<Row> {
        self.sort(&mut all);
        let row = |at| Row::Todo { at, depth: 0 };
        all.into_iter().map(row).collect()
    }

    /// Each with its parts below it
    fn tree(&self, all: &[usize]) -> Vec<Row> {
        let shown: HashMap<&str, usize> = all.iter().map(|i| (&*self.todos[*i].id, *i)).collect();
        let mut parts: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
        for i in all {
            let parent = shown.get(&*self.todos[*i].parent).copied();
            parts.entry(parent.filter(|p| p != i)).or_default().push(*i);
        }
        parts.values_mut().for_each(|p| self.sort(p));
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        let mut open: Vec<(usize, usize)> = Vec::new();
        let first = parts.get(&None).into_iter().flatten();
        open.extend(first.rev().map(|i| (*i, 0)));
        loop {
            while let Some((at, depth)) = open.pop() {
                if !seen.insert(at) {
                    continue;
                }
                rows.push(Row::Todo {
                    at,
                    depth: depth.min(DEEPEST),
                });
                let inside = parts.get(&Some(at)).into_iter().flatten();
                open.extend(inside.rev().map(|i| (*i, depth + 1)));
            }
            // In broken files, things can be parts of each other. They are still there.
            match all.iter().find(|i| !seen.contains(*i)) {
                Some(lost) => open.push((*lost, 0)),
                None => return rows,
            }
        }
    }

    fn by_day(&self, mut all: Vec<usize>) -> Vec<Row> {
        let today = self.now.date();
        // Something for the whole day is before what has a time.
        all.sort_by_key(|i| {
            self.todos[*i]
                .due
                .map(|(due, is_all_day)| (due.date(), !is_all_day, due))
        });
        let (overdue, rest): (Vec<_>, Vec<_>) = all
            .into_iter()
            .partition(|i| self.todos[*i].is_overdue(self.now));
        let has_overdue = !overdue.is_empty();
        let mut rows = Vec::new();
        if has_overdue {
            rows.push(late());
            rows.extend(overdue.into_iter().map(|at| Row::Todo { at, depth: 0 }));
        }
        let needs_names = has_overdue || *self.place == Place::Scheduled;
        let mut last = None;
        for at in rest {
            let day = self.todos[at].due.map(|(due, _)| due.date());
            if last != day && needs_names {
                rows.extend(day.map(|day| heading(words::day(day, today))));
                last = day;
            }
            rows.push(Row::Todo { at, depth: 0 });
        }
        rows
    }

    fn completed(&self, mut all: Vec<usize>) -> Vec<Row> {
        let today = self.now.date();
        all.sort_by_key(|i| std::cmp::Reverse(self.todos[*i].completed));
        let mut rows = Vec::new();
        let mut last = String::new();
        for at in all {
            let day = self.todos[at].completed.map(|c| c.date());
            let label = match day {
                Some(day) if days_between(day, today) <= 6 => day_ago(day, today),
                Some(day) => byo_kit::formats::time(day, "%B %Y"),
                None => tr!("Unknown date").to_owned(),
            };
            if label != last {
                rows.push(heading(&*label));
                last = label;
            }
            rows.push(Row::Todo { at, depth: 0 });
        }
        rows
    }

    fn found(&self) -> Vec<Row> {
        let find = |i: usize| {
            let todo = &self.todos[i];
            if todo.is_done && !self.shows_done && *self.place != Place::Completed {
                return None;
            }
            let tags = todo.tags.join(" ");
            let texts = [&*todo.title, &*todo.notes, &*tags];
            Some((byo_kit::find::rank(&texts, self.text)?, i))
        };
        let mut found: Vec<_> = (0..self.todos.len()).filter_map(find).collect();
        found.sort_by_key(|(rank, i)| (self.todos[*i].is_done, std::cmp::Reverse(*rank)));
        let row = |(_, at)| Row::Todo { at, depth: 0 };
        found.into_iter().map(row).collect()
    }
}

fn day_ago(day: Date, today: Date) -> String {
    match days_between(day, today) {
        ..=1 => words::day(day, today),
        _ => byo_kit::formats::time(day, "%A"),
    }
}

/// All tags of what is still to be done
pub fn tags(todos: &[Todo]) -> Vec<String> {
    let mut all: Vec<&String> = Vec::new();
    let own = todos.iter().filter(|t| !t.is_done);
    for tag in own.flat_map(|t| &t.tags) {
        let low = tag.to_lowercase();
        if !all.iter().any(|t| t.to_lowercase() == low) {
            all.push(tag);
        }
    }
    all.sort_by(|a, b| byo_kit::find::compare_names(a, b));
    all.into_iter().cloned().collect()
}

/// Whether one is a part of another, or is it
pub fn is_inside(todos: &[Todo], id: &str, of: &str) -> bool {
    let mut id = id;
    // There may be circles in broken files.
    for _ in 0..todos.len() {
        if id == of {
            return true;
        }
        match todos.iter().find(|t| t.id == id) {
            Some(todo) if !todo.parent.is_empty() => id = &todo.parent,
            _ => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn todos() -> Vec<Todo> {
        // A title, the due time, what it is a part of, and more
        let all = [
            ("a", "2026-06-10", "", "flag"),
            ("b", "2026-06-09T10:00", "", ""),
            ("c", "", "a", "#x"),
            ("d", "2026-06-12T09:00", "c", "#X"),
            ("e", "2026-06-10T18:00", "", "high"),
            ("f", "", "", "done"),
        ];
        let read = |(id, due, parent, more): (&str, &str, &str, &str)| Todo {
            id: id.into(),
            title: id.into(),
            list: if id == "e" { "two" } else { "one" }.into(),
            due: read_time(due),
            parent: parent.into(),
            is_flagged: more == "flag",
            priority: if more == "high" { more } else { "" }.into(),
            tags: more
                .strip_prefix('#')
                .map(str::to_owned)
                .into_iter()
                .collect(),
            is_done: more == "done",
            completed: (more == "done").then(|| "2026-06-08T10:00".parse().unwrap()),
            ..Todo::default()
        };
        all.into_iter().map(read).collect()
    }

    fn show(place: Place, sort: Sort, shows_done: bool, text: &str) -> String {
        let todos = todos();
        let lists = [("two".into(), "Two".into()), ("one".into(), "One".into())];
        let view = View {
            todos: &todos,
            lists: &lists,
            place: &place,
            sort,
            shows_done,
            text,
            now: "2026-06-10T14:20".parse().unwrap(),
        };
        let rows = view.rows().into_iter().map(|row| match row {
            Row::Heading { label, .. } => format!("[{label}]"),
            Row::Todo { at, depth } => format!("{}{}", ">".repeat(depth), todos[at].id),
        });
        rows.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn places() {
        let show = |place| show(place, Sort::Manual, false, "");
        assert_eq!(show(Place::Today), "[Overdue] b [Today] a e");
        let all = "[Overdue] b [Today] a e [Friday] d";
        assert_eq!(show(Place::Scheduled), all);
        assert_eq!(show(Place::All), "[Two] e [One] a >c >>d b");
        assert_eq!(show(Place::Flagged), "a");
        assert_eq!(show(Place::Tag("x".into())), "c d");
        assert_eq!(show(Place::Completed), "[Monday] f");
        assert_eq!(show(Place::List("one".into())), "a >c >>d b");
        assert_eq!(tags(&todos()), ["x"]);
    }

    #[test]
    fn orders() {
        let one = |sort, shows_done| show(Place::List("one".into()), sort, shows_done, "");
        assert_eq!(one(Sort::Due, true), "b a >c >>d f");
        assert_eq!(one(Sort::Title, false), "a >c >>d b");
        assert_eq!(show(Place::Today, Sort::Manual, false, "F"), "");
        assert_eq!(show(Place::Today, Sort::Manual, true, "F"), "f");
    }

    #[test]
    fn circles() {
        let mut todos = todos();
        todos[0].parent = "d".into();
        assert!(is_inside(&todos, "d", "a") && is_inside(&todos, "a", "d"));
        assert!(!is_inside(&todos, "b", "a"));
        let place = Place::List("one".into());
        let view = View {
            todos: &todos,
            lists: &[],
            place: &place,
            sort: Sort::Manual,
            shows_done: false,
            text: "",
            now: "2026-06-10T14:20".parse().unwrap(),
        };
        assert_eq!(view.rows().len(), 4);
    }

    #[test]
    fn what_the_service_says() {
        let props = byo_kit::out::val;
        let all = Todo::read_all(&[
            props("count", "2"),
            props("ids", "m1\nm2"),
            props("lists", "todo-a\ntodo-a"),
            props("titles", "Milk\nOats"),
            props("notes", "\n"),
            props("dues", "2026-12-24T17:00\n"),
            props("flags", "yes\n"),
            props("tags", "kitchen,cheap\n"),
            props("parents", "\nm1"),
            props("done", "\nyes"),
        ]);
        assert_eq!(all.len(), 2);
        assert!(all[0].is_flagged && all[0].tags.len() == 2 && !all[0].is_done);
        assert!(all[1].is_done && all[1].parent == "m1" && all[1].completed.is_none());
    }
}
