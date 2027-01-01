//! Reminders: what someone has to do, maybe until some time. Files call them `VTODO`.

use super::*;
use byo_kit::tr;

/// What `X-APPLE-SORT-ORDER` counts from without being there, as Apple and Nextcloud do it
const ORDER_FROM: i64 = 978_307_200;

/// Between two of them, when all get new places
const STEP: i64 = 1024;

/// Reminders can be in each other, but nobody has them deeper than this.
const DEEPEST: usize = 32;

/// How many are left out at most to find the next one that is still to come
const SKIPPED: usize = 4000;

#[derive(Debug, Clone, PartialEq)]
pub struct Todo {
    pub id: String,
    /// The list that it is in
    pub list: String,
    pub title: String,
    pub notes: String,
    pub url: String,
    pub due: Option<Zoned>,
    pub is_all_day: bool,
    pub is_done: bool,
    pub completed: Option<Zoned>,
    /// From 1, which is the highest, to 9. 0 is none.
    pub priority: u8,
    pub is_flagged: bool,
    pub tags: Vec<String>,
    /// The one that it is a part of
    pub parent: String,
    pub repeat: String,
    pub order: i64,
    /// When one wants to know
    pub alarms: Vec<Zoned>,
}

/// What to change. Whatever isn't mentioned stays.
#[derive(Debug, Clone, Default)]
pub struct TodoChange {
    pub title: Option<String>,
    pub notes: Option<String>,
    pub url: Option<String>,
    /// On the clock of whoever says it, and whether it is a whole day. `Some(None)` removes it.
    pub due: Option<Option<(DateTime, bool)>>,
    pub repeat: Option<String>,
    /// In minutes before it is due
    pub remind: Option<Vec<i64>>,
    pub priority: Option<u8>,
    pub is_flagged: Option<bool>,
    pub tags: Option<Vec<String>>,
    pub parent: Option<String>,
    pub list: Option<String>,
}

impl Todo {
    /// In minutes before it is due
    pub fn remind(&self) -> Vec<i64> {
        let Some(due) = &self.due else {
            return Vec::new();
        };
        let alarms = self.alarms.iter();
        alarms.map(|t| due.duration_since(t).as_mins()).collect()
    }
}

fn is_todo(component: &Component) -> bool {
    component.name == "VTODO"
}

/// The one that counts. Others are about a single time of one that repeats.
fn is_main(component: &Component) -> bool {
    is_todo(component) && component.line("RECURRENCE-ID").is_none()
}

fn split_commas(text: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == ',' {
            parts.push(String::new());
            continue;
        }
        let last = parts.last_mut().expect("there is one");
        last.push(c);
        if c == '\\' {
            last.extend(chars.next());
        }
    }
    parts
}

/// The time until which it should be done
fn due_of(todo: &Component) -> Option<Time> {
    if let Some(due) = todo.line("DUE").and_then(Time::parse) {
        return Some(due);
    }
    let start = todo.line("DTSTART").and_then(Time::parse)?;
    let long = todo.line("DURATION").and_then(|l| span(&l.value))?;
    let at = match &start.clock {
        Clock::In(zone) => {
            let end = start.zoned().checked_add(long).ok()?;
            end.with_time_zone(zone.clone()).datetime()
        }
        _ => start.at.checked_add(long).ok()?,
    };
    Some(Time { at, ..start })
}

fn is_parent_line(line: &Line) -> bool {
    let kind = line.param("RELTYPE").unwrap_or("PARENT");
    line.name == "RELATED-TO" && kind.eq_ignore_ascii_case("PARENT")
}

fn is_done(todo: &Component) -> bool {
    let status = todo.text("STATUS").to_ascii_uppercase();
    match status.as_str() {
        "COMPLETED" | "CANCELLED" => true,
        "NEEDS-ACTION" | "IN-PROCESS" => false,
        _ => todo.line("COMPLETED").is_some() || todo.text("PERCENT-COMPLETE") == "100",
    }
}

fn utc(at: Timestamp) -> String {
    compact(at.to_zoned(TimeZone::UTC).datetime()) + "Z"
}

fn read(todo: &Component, list: &str) -> Todo {
    let due = due_of(todo);
    let end = due.as_ref().map(Time::zoned);
    let start = todo.line("DTSTART").and_then(Time::parse);
    let start = start.map(|s| s.zoned()).or_else(|| end.clone());
    let alarms = match (&start, &end) {
        (Some(start), Some(end)) => reminders(todo, start, end),
        (Some(start), None) => reminders(todo, start, start),
        // These can only have times of their own.
        _ => {
            let now = Zoned::new(Timestamp::UNIX_EPOCH, TimeZone::UTC);
            let all = reminders(todo, &now, &now);
            all.into_iter().filter(|t| *t > now).collect()
        }
    };
    let time = |name: &str| Some(Time::parse(todo.line(name)?)?.zoned());
    let order = todo.text("X-APPLE-SORT-ORDER").trim().parse().ok();
    let order = order.unwrap_or_else(|| {
        let made = time("CREATED").or_else(|| time("DTSTAMP"));
        made.map_or(0, |t| t.timestamp().as_second() - ORDER_FROM)
    });
    let tags = todo.all("CATEGORIES").flat_map(|l| split_commas(&l.value));
    let tags = tags.map(|t| ics::unescape(&t).trim().to_owned());
    let parent = todo.lines.iter().find(|l| is_parent_line(l));
    Todo {
        id: todo.text("UID"),
        list: list.to_owned(),
        title: todo.text("SUMMARY"),
        notes: todo.text("DESCRIPTION"),
        url: todo.text("URL"),
        is_all_day: due.is_some_and(|d| d.clock == Clock::Day),
        due: end,
        is_done: is_done(todo),
        completed: time("COMPLETED"),
        priority: todo.text("PRIORITY").trim().parse().unwrap_or(0).min(9),
        is_flagged: todo.text("X-BYO-FLAGGED").eq_ignore_ascii_case("TRUE"),
        tags: tags.filter(|t| !t.is_empty()).collect(),
        parent: parent.map(|l| ics::unescape(&l.value)).unwrap_or_default(),
        repeat: todo
            .line("RRULE")
            .map(|l| l.value.clone())
            .unwrap_or_default(),
        order,
        alarms,
    }
}

/// Have it be due at another time, and with that everything that depends on it.
fn set_due(todo: &mut Component, due: Option<&Time>) {
    let old = due_of(todo);
    let start = todo.line("DTSTART").and_then(Time::parse);
    todo.remove("DURATION");
    let Some(due) = due else {
        ["DUE", "DTSTART", "RRULE", "RDATE", "EXDATE"]
            .iter()
            .for_each(|n| todo.remove(n));
        // There is nothing left that these are before.
        todo.children.retain(|c| c.name != "VALARM");
        return;
    };
    if let (Some(start), Some(old)) = (&start, &old) {
        let is_alike = start.clock == due.clock && old.clock == due.clock && start.at < old.at;
        let new = match is_alike {
            true => Time {
                at: shift(start.at, old.at, due.at),
                clock: due.clock.clone(),
            },
            // Both have to be days, or both times.
            false => due.clone(),
        };
        todo.set(new.line("DTSTART"));
    } else if start.is_some() {
        todo.set(due.line("DTSTART"));
    }
    if let Some(old) = &old {
        // Times that aren't relative to anything
        let by = due.zoned().duration_since(&old.zoned());
        for alarm in todo.children.iter_mut().filter(|c| c.name == "VALARM") {
            let trigger = alarm.line("TRIGGER").cloned();
            let Some(trigger) = trigger.filter(|t| span(&t.value).is_none()) else {
                continue;
            };
            let new = Time::parse(&trigger).and_then(|t| t.zoned().checked_add(by).ok());
            if let Some(new) = new {
                let line = Line::new("TRIGGER", utc(new.timestamp()));
                alarm.set(line.with("VALUE", "DATE-TIME"));
            }
        }
        if let Some(rule) = todo.line("RRULE").map(|l| l.value.clone()) {
            let rule = move_rule(&rule, old.at.date(), due.at.date());
            todo.set(Line::new("RRULE", rule));
        }
    }
    todo.set(due.line("DUE"));
}

fn set_reminders(todo: &mut Component, minutes: &[i64]) {
    let is_mail = |c: &Component| c.text("ACTION").eq_ignore_ascii_case("EMAIL");
    todo.children.retain(|c| c.name != "VALARM" || is_mail(c));
    if todo.line("DUE").is_none() {
        return;
    }
    for minutes in minutes {
        let mut alarm = Component::new("VALARM");
        alarm.lines = vec![
            Line::new("ACTION", "DISPLAY"),
            Line::text("DESCRIPTION", &todo.text("SUMMARY")),
            // It is the end that counts, as it may have to be begun long before.
            Line::new("TRIGGER", trigger(*minutes)).with("RELATED", "END"),
        ];
        todo.children.push(alarm);
    }
}

fn apply(todo: &mut Component, change: &TodoChange) -> io::Result<()> {
    for (name, text) in [
        ("SUMMARY", &change.title),
        ("DESCRIPTION", &change.notes),
        ("URL", &change.url),
    ] {
        if let Some(text) = text {
            todo.set_text(name, text);
        }
    }
    if let Some(due) = &change.due {
        let old = due_of(todo);
        let new = due.map(|(at, is_all_day)| {
            let clock = match (old.map(|o| o.clock), is_all_day) {
                (_, true) => Clock::Day,
                (None | Some(Clock::Day), false) => Clock::In(TimeZone::system()),
                (Some(clock), false) => clock,
            };
            let clock_here = here(is_all_day);
            let time = Time {
                at,
                clock: clock_here,
            };
            Time {
                at: time.on(&clock),
                clock,
            }
        });
        set_due(todo, new.as_ref());
    }
    match &change.repeat {
        Some(rule) if rule.is_empty() => ["RRULE", "RDATE", "EXDATE"]
            .iter()
            .for_each(|n| todo.remove(n)),
        Some(rule) => {
            let due = due_of(todo)
                .ok_or_else(|| io::Error::other(tr!("Repeating reminders need a due date.")))?;
            todo.set(Line::new("RRULE", &**rule));
            // Rules begin with that.
            if todo.line("DTSTART").is_none() {
                todo.set(due.line("DTSTART"));
            }
        }
        None => {}
    }
    if let Some(minutes) = &change.remind {
        set_reminders(todo, minutes);
    }
    match change.priority {
        Some(0) => todo.remove("PRIORITY"),
        Some(priority) => todo.set(Line::new("PRIORITY", priority.min(9).to_string())),
        None => {}
    }
    match change.is_flagged {
        Some(true) => todo.set(Line::new("X-BYO-FLAGGED", "TRUE")),
        Some(false) => todo.remove("X-BYO-FLAGGED"),
        None => {}
    }
    if let Some(tags) = &change.tags {
        let tags: Vec<_> = tags.iter().map(|t| ics::escape(t)).collect();
        match tags.is_empty() {
            true => todo.remove("CATEGORIES"),
            false => todo.set(Line::new("CATEGORIES", tags.join(","))),
        }
    }
    if let Some(parent) = &change.parent {
        todo.lines.retain(|l| !is_parent_line(l));
        if !parent.is_empty() {
            todo.lines.push(Line::text("RELATED-TO", parent));
        }
    }
    touch(todo);
    Ok(())
}

fn set_done(todo: &mut Component, now: Option<Timestamp>) {
    match now {
        Some(now) => {
            todo.set(Line::new("STATUS", "COMPLETED"));
            todo.set(Line::new("COMPLETED", utc(now)));
            todo.set(Line::new("PERCENT-COMPLETE", "100"));
        }
        None => {
            todo.set(Line::new("STATUS", "NEEDS-ACTION"));
            todo.remove("COMPLETED");
            todo.remove("PERCENT-COMPLETE");
        }
    }
    touch(todo);
}

/// Have one that repeats be at its next time, which is after now. Returns whether there is one.
fn go_on(todo: &mut Component, now: &Zoned) -> bool {
    let Some(due) = due_of(todo) else {
        return false;
    };
    let start = todo.line("DTSTART").and_then(Time::parse);
    let start = start.filter(|s| s.clock == due.clock);
    let start = start.unwrap_or_else(|| due.clone());
    let Some(rule) = rule_of(todo, &start.clock) else {
        return false;
    };
    let end = start.at.checked_add(200.years()).unwrap_or(DateTime::MAX);
    let without = times(todo, "EXDATE", &start.clock);
    let all = rule.times(start.at, start.at, end, SKIPPED);
    let mut all = all.into_iter().enumerate().skip(1);
    let next = all.find(|(_, at)| {
        let due = Time {
            at: shift(*at, start.at, due.at),
            clock: due.clock.clone(),
        };
        let is_to_come = match due.clock {
            Clock::Day => due.at.date() >= now.date(),
            _ => due.zoned() > *now,
        };
        is_to_come && !without.contains(at)
    });
    let Some((gone, at)) = next else {
        return false;
    };
    let new = Time {
        at: shift(due.at, start.at, at),
        clock: due.clock.clone(),
    };
    let old_rule = todo.line("RRULE").map(|l| l.value.clone());
    set_due(todo, Some(&new));
    // It is the same rule as before: only the first time is another one.
    if let Some(mut text) = old_rule {
        if let Some(count) = rule.count {
            let left = count.saturating_sub(gone).max(1).to_string();
            text = set_part(&text, "COUNT", Some(&left));
        }
        todo.set(Line::new("RRULE", text));
    }
    if todo.line("DTSTART").is_none() {
        todo.set(new.line("DTSTART"));
    }
    set_done(todo, None);
    true
}

/// Numbers that are in order, of which as many as possible are what they were
fn arranged(orders: &[i64]) -> Vec<i64> {
    // The longest row of them that is in order already stays.
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = vec![None; orders.len()];
    for (i, order) in orders.iter().enumerate() {
        let at = ends.partition_point(|e| orders[*e] < *order);
        before[i] = at.checked_sub(1).map(|at| ends[at]);
        match ends.get_mut(at) {
            Some(end) => *end = i,
            None => ends.push(i),
        }
    }
    let mut stays = vec![false; orders.len()];
    let mut next = ends.last().copied();
    while let Some(i) = next {
        stays[i] = true;
        next = before[i];
    }
    let mut new = orders.to_vec();
    let mut i = 0;
    while i < new.len() {
        if stays[i] {
            i += 1;
            continue;
        }
        let end = (i..new.len()).find(|n| stays[*n]).unwrap_or(new.len());
        let count = (end - i) as i64;
        let low = i.checked_sub(1).map(|n| new[n]);
        let high = new.get(end).copied();
        let (from, step) = match (low, high) {
            (Some(low), Some(high)) => (low, high.saturating_sub(low) / (count + 1)),
            (Some(low), None) => (low, STEP),
            (None, Some(high)) => (high.saturating_sub(STEP * (count + 1)), STEP),
            (None, None) => (0, STEP),
        };
        if step < 1 {
            // There is no space between them.
            let first = new[0];
            return (0..new.len() as i64).map(|n| first + n * STEP).collect();
        }
        for n in i..end {
            new[n] = from + step * ((n - i) as i64 + 1);
        }
        i = end;
    }
    new
}

impl Calendar {
    fn todo_file(&self, id: &str) -> Option<&PathBuf> {
        let has = |f: &File| {
            let mut all = f.roots.iter().flat_map(|r| &r.children);
            all.any(|c| is_todo(c) && c.text("UID") == id)
        };
        self.files.iter().find(|(_, f)| has(f)).map(|(p, _)| p)
    }
}

impl Store {
    /// All reminders, also those that are done
    pub fn todos(&self) -> Vec<Todo> {
        let mut found = Vec::new();
        for calendar in &self.calendars {
            let roots = calendar.files.values().flat_map(|f| &f.roots);
            let all = roots.flat_map(|r| &r.children).filter(|c| is_main(c));
            found.extend(all.map(|c| read(c, &calendar.id)));
        }
        found.sort_by(|a, b| (a.order, &a.id).cmp(&(b.order, &b.id)));
        found
    }

    pub fn todo(&self, id: &str) -> Option<Todo> {
        self.calendars.iter().find_map(|calendar| {
            let file = calendar.files.get(calendar.todo_file(id)?)?;
            let mut all = file.roots.iter().flat_map(|r| &r.children);
            let found = all.find(|c| is_main(c) && c.text("UID") == id)?;
            Some(read(found, &calendar.id))
        })
    }

    fn list_of(&self, id: &str) -> io::Result<usize> {
        let mut all = self.calendars.iter();
        let place = all.position(|c| c.todo_file(id).is_some());
        let place = place.ok_or_else(|| not_found(tr!("The reminder doesn’t exist.")))?;
        match self.calendars[place].is_read_only {
            true => Err(io::ErrorKind::PermissionDenied.into()),
            false => Ok(place),
        }
    }

    /// Write what is in a file, or remove it if there is nothing in it any more.
    fn save(&mut self, list: usize, path: &Path, mut roots: Vec<Component>) -> io::Result<()> {
        let calendar = &mut self.calendars[list];
        let was_list = calendar.is_list();
        self.before
            .push((path.to_owned(), std::fs::read(path).ok()));
        let is_empty = |r: &Component| r.children.iter().all(|c| c.name == "VTIMEZONE");
        match calendar.is_folder() && roots.iter().all(is_empty) {
            true => std::fs::remove_file(path)?,
            false => {
                roots.iter_mut().for_each(add_zones);
                if let Some(folder) = path.parent() {
                    std::fs::create_dir_all(folder)?;
                }
                write_all(path, &roots)?;
            }
        }
        // One that was written twice within a moment has the same time.
        calendar.files.remove(path);
        calendar.update();
        if was_list && !calendar.is_list() && calendar.is_folder() {
            // An empty list is still one.
            super::write(&calendar.path.join(FOR_TODOS), "")?;
            calendar.update();
        }
        Ok(())
    }

    /// Change one in its file. What else is in there stays.
    fn edit_todo(
        &mut self,
        id: &str,
        f: impl FnOnce(&mut Component) -> io::Result<()>,
    ) -> io::Result<()> {
        let list = self.list_of(id)?;
        let calendar = &self.calendars[list];
        let path = calendar.todo_file(id).cloned().unwrap_or_default();
        let mut roots = calendar.files[&path].roots.clone();
        let mut all = roots.iter_mut().flat_map(|r| &mut r.children);
        let todo = all.find(|c| is_main(c) && c.text("UID") == id);
        f(todo.ok_or_else(|| not_found(tr!("The reminder doesn’t exist.")))?)?;
        self.save(list, &path, roots)
    }

    /// Put new ones into a list, all with the same ID.
    fn insert_todo(&mut self, list: usize, new: Vec<Component>) -> io::Result<()> {
        let id = new.first().map(|c| c.text("UID")).unwrap_or_default();
        let calendar = &self.calendars[list];
        let path = match calendar.is_folder() {
            true => {
                let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_.@".contains(c);
                let is_name = !id.is_empty()
                    && id.len() < 200
                    && id.chars().all(is_plain)
                    && !id.starts_with('.');
                let name = if is_name { id.clone() } else { random::id() };
                calendar.path.join(name + ".ics")
            }
            false => calendar.path.clone(),
        };
        let old = calendar.files.get(&path).map(|f| f.roots.clone());
        let mut roots = old.unwrap_or_default();
        if roots.is_empty() {
            roots.push(new_root());
        }
        for root in &mut roots {
            let is_old = |c: &Component| is_todo(c) && c.text("UID") == id;
            root.children.retain(|c| !is_old(c));
        }
        roots[0].children.extend(new);
        self.save(list, &path, roots)
    }

    /// Take one out of its list, with all that is about it.
    fn take_todo(&mut self, list: usize, id: &str) -> io::Result<()> {
        let calendar = &self.calendars[list];
        let path = calendar.todo_file(id).cloned().unwrap_or_default();
        let mut roots = calendar.files[&path].roots.clone();
        for root in &mut roots {
            root.children.retain(|c| !is_todo(c) || c.text("UID") != id);
        }
        self.save(list, &path, roots)
    }

    /// Those in one, and in those, in this order
    fn below(&self, id: &str) -> Vec<String> {
        let all = self.todos();
        let mut found = vec![id.to_owned()];
        let mut from = 0;
        for _ in 0..DEEPEST {
            let to = found.len();
            for todo in &all {
                let is_in = !todo.parent.is_empty() && found[from..to].contains(&todo.parent);
                if is_in && !found.contains(&todo.id) {
                    found.push(todo.id.clone());
                }
            }
            from = to;
        }
        found.remove(0);
        found
    }

    fn list_for(&mut self, list: Option<&str>) -> io::Result<usize> {
        if let Some(list) = list {
            return self.writable(Some(list));
        }
        let is_one = |c: &Calendar| c.is_list() && !c.is_read_only;
        if let Some(place) = self.calendars.iter().position(is_one) {
            return Ok(place);
        }
        let id = self.create_list(tr!("Reminders"))?;
        self.writable(Some(&id))
    }

    /// Make a new reminder, or change one. Returns its ID.
    pub fn put_todo(&mut self, id: Option<&str>, change: &TodoChange) -> io::Result<String> {
        let parent = change.parent.as_deref().filter(|p| !p.is_empty());
        let parent_list = match parent {
            Some(parent) => {
                let is_inside = id.is_some_and(|id| {
                    id == parent || self.below(id).iter().any(|below| below == parent)
                });
                if is_inside {
                    return Err(io::Error::other(tr!(
                        "A reminder can’t be a subtask of itself."
                    )));
                }
                Some(
                    self.todo(parent)
                        .ok_or_else(|| not_found(tr!("The reminder doesn’t exist.")))?
                        .list,
                )
            }
            None => None,
        };
        // Something is always in the same list as what it is a part of.
        let to = parent_list.as_deref().or(change.list.as_deref());
        let Some(id) = id else {
            let list = self.list_for(to)?;
            let id = random::id();
            let mut todo = Component::new("VTODO");
            todo.lines = vec![
                Line::new("UID", &*id),
                Line::new("CREATED", utc(Timestamp::now())),
                Line::new("STATUS", "NEEDS-ACTION"),
            ];
            apply(&mut todo, change)?;
            self.insert_todo(list, vec![todo])?;
            return Ok(id);
        };
        self.edit_todo(id, |todo| apply(todo, change))?;
        if let Some(to) = to.map(|to| self.writable(Some(to))).transpose()?
            && to != self.list_of(id)?
        {
            if parent.is_none() {
                self.edit_todo(id, |todo| {
                    todo.lines.retain(|l| !is_parent_line(l));
                    Ok(())
                })?;
            }
            let to = self.calendars[to].id.clone();
            for id in std::iter::once(id.to_owned()).chain(self.below(id)) {
                let from = self.list_of(&id)?;
                let to = self.writable(Some(&to))?;
                if from == to {
                    continue;
                }
                let calendar = &self.calendars[from];
                let path = calendar.todo_file(&id).cloned().unwrap_or_default();
                let roots = calendar.files[&path].roots.iter();
                let is_it = |c: &&Component| is_todo(c) && c.text("UID") == id;
                let copy = roots.flat_map(|r| r.children.iter().filter(is_it));
                // First there, so that it is never nowhere
                self.insert_todo(to, copy.cloned().collect())?;
                self.take_todo(from, &id)?;
            }
        }
        Ok(id.to_owned())
    }

    /// Say that something is done, with all that is a part of it, or that it isn't. One that repeats
    /// goes on to its next time, and leaves behind a copy that is done.
    pub fn complete(&mut self, id: &str, is_done: bool, now: &Zoned) -> io::Result<()> {
        let list = self.list_of(id)?;
        if !is_done {
            return self.edit_todo(id, |todo| {
                set_done(todo, None);
                Ok(())
            });
        }
        let mut copy = None;
        self.edit_todo(id, |todo| {
            let mut old = todo.clone();
            if !go_on(todo, now) {
                set_done(todo, Some(now.timestamp()));
                return Ok(());
            }
            old.set(Line::text("UID", &random::id()));
            for name in ["RRULE", "RDATE", "EXDATE"] {
                old.remove(name);
            }
            old.children.retain(|c| c.name != "VALARM");
            set_done(&mut old, Some(now.timestamp()));
            copy = Some(old);
            Ok(())
        })?;
        let goes_on = copy.is_some();
        for id in self.below(id) {
            // They are to be done again next time.
            self.edit_todo(&id, |todo| {
                let was_done = self::is_done(todo);
                if was_done == goes_on {
                    set_done(todo, (!goes_on).then(|| now.timestamp()));
                }
                Ok(())
            })?;
        }
        match copy {
            Some(copy) => self.insert_todo(list, vec![copy]),
            None => Ok(()),
        }
    }

    /// Delete one, with all that is a part of it.
    pub fn remove_todo(&mut self, id: &str) -> io::Result<()> {
        self.list_of(id)?;
        for id in self.below(id) {
            self.take_todo(self.list_of(&id)?, &id)?;
        }
        self.take_todo(self.list_of(id)?, id)
    }

    /// Have these be in this order.
    pub fn arrange(&mut self, ids: &[String]) -> io::Result<()> {
        let all: HashMap<_, _> = self.todos().into_iter().map(|t| (t.id, t.order)).collect();
        let mut ids: Vec<_> = ids.iter().filter(|id| all.contains_key(*id)).collect();
        let mut seen = std::collections::HashSet::new();
        ids.retain(|id| seen.insert(*id));
        let old: Vec<_> = ids.iter().map(|id| all[*id]).collect();
        let new = arranged(&old);
        for ((id, old), new) in ids.into_iter().zip(old).zip(new) {
            if old != new {
                self.edit_todo(id, |todo| {
                    todo.set(Line::new("X-APPLE-SORT-ORDER", new.to_string()));
                    touch(todo);
                    Ok(())
                })?;
            }
        }
        Ok(())
    }

    /// Delete a list with everything in it, unless there is something else in it, too.
    pub fn remove_list(&mut self, id: &str) -> io::Result<()> {
        let place = self.writable(Some(id))?;
        let calendar = &self.calendars[place];
        if !calendar.is_list() || !calendar.is_folder() || calendar.has("VEVENT") {
            return Err(io::Error::other(tr!(
                "This list also contains events, so it can’t be deleted in Reminders."
            )));
        }
        let path = calendar.path.clone();
        let files: Vec<PathBuf> = std::fs::read_dir(&path)?
            .flatten()
            .map(|e| e.path())
            .collect();
        for file in files.into_iter().filter(|f| f.is_file()) {
            self.before.push((file.clone(), std::fs::read(&file).ok()));
            std::fs::remove_file(&file)?;
        }
        // There may be folders of others in it.
        if let Err(e) = std::fs::remove_dir(&path) {
            tracing::warn!("can't remove {}: {e}", path.display());
        }
        self.update();
        Ok(())
    }

    /// Copy the reminders in a file into a list. Returns how many there were.
    pub fn import_todos(&mut self, path: &Path, list: Option<&str>) -> io::Result<usize> {
        let file = File::read(path).ok_or_else(|| invalid(tr!("The file couldn’t be read.")))?;
        let all = file.roots.into_iter().flat_map(|r| r.children);
        let mut sets: Vec<(String, Vec<Component>)> = Vec::new();
        for mut todo in all.filter(is_todo) {
            let mut id = todo.text("UID");
            if id.is_empty() {
                id = random::id();
                todo.set(Line::text("UID", &id));
            }
            match sets.iter_mut().find(|s| s.0 == id) {
                Some(set) => set.1.push(todo),
                None => sets.push((id, vec![todo])),
            }
        }
        let count = sets.len();
        if count > 0 {
            let place = self.list_for(list)?;
            let to = self.calendars[place].id.clone();
            for (id, set) in sets {
                // It may be in another list already.
                if let Ok(list) = self.list_of(&id) {
                    self.take_todo(list, &id)?;
                }
                let place = self.writable(Some(&to))?;
                self.insert_todo(place, set)?;
            }
        }
        Ok(count)
    }
}

#[cfg(test)]
#[path = "todo_tests.rs"]
mod tests;
