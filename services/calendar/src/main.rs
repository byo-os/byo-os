//! Knows what is in calendars, for everyone who shows or changes them, and reminds of it. See
//! `CALENDAR.md`.

mod ics;
mod repeat;
mod store;

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

use byo::{Command, Prop};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::props::{get, has};
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{ToSpan, Zoned};
use store::{Before, Change, Moment, Scope, Store};

/// Who gets the requests
const ALL: &str = "all";

/// Reminders can be this long before what they are about.
const AHEAD: i64 = 32;

/// How many changes can be undone
const UNDOS: usize = 50;

enum Input {
    Commands(Vec<Command>),
    /// Something in the folder
    Changed,
    End,
}

/// A reminder that is shown, or will be again
struct Reminder {
    moment: Moment,
    /// When it comes back
    later: Option<Zoned>,
}

struct Calendars {
    out: SharedOut,
    store: Store,
    /// What others know about the calendars
    told: BTreeMap<String, Vec<Prop>>,
    version: u64,
    /// Until when reminders have been shown
    reminded: Zoned,
    reminders: BTreeMap<u64, Reminder>,
    next: u64,
    undo: Vec<Before>,
    redo: Vec<Before>,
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

/// One value per line, for each of them
fn lines(name: &str, all: &[Moment], f: impl Fn(&Moment) -> String) -> Prop {
    let all: Vec<_> = all
        .iter()
        .map(|m| f(m).replace(['\n', '\r'], " "))
        .collect();
    val(name, all.join("\n"))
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
                return Err("start and end should be two days, or two times".into());
            };
            let is_ordered = if is_day { start < end } else { start <= end };
            if !is_ordered {
                return Err("it ends before it starts".into());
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
        calendar: text("calendar").map(|c| c.rsplit(':').next().unwrap_or_default().to_owned()),
    })
}

fn scope(props: &[Prop]) -> Scope {
    match get(props, "scope") {
        Some("one") => Scope::One,
        Some("following") => Scope::Following,
        _ => Scope::All,
    }
}

/// When it is, for people
fn describe(moment: &Moment, now: &Zoned) -> String {
    let days = (moment.start.date() - now.date()).get_days();
    let day = match days {
        0 => "Today".to_owned(),
        1 => "Tomorrow".to_owned(),
        _ => moment.start.strftime("%A, %-d %B").to_string(),
    };
    let mut text = day;
    if !moment.is_all_day {
        text += &moment.start.strftime(" at %H:%M").to_string();
    }
    if !moment.place.is_empty() {
        text += &format!("\n{}", moment.place);
    }
    text
}

impl Calendars {
    fn new(out: SharedOut, store: Store, now: Zoned) -> Self {
        Self {
            out,
            store,
            told: BTreeMap::new(),
            version: 0,
            reminded: now,
            reminders: BTreeMap::new(),
            next: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            opener: None,
            requests: 0,
        }
    }

    fn start(&mut self) {
        self.out.batch(|em| {
            em.observe_many(&["opener"])?;
            em.upsert("calendars", ALL, &[val("version", "0")])
        });
        self.tell();
    }

    /// Something is different. Whoever shows it asks again.
    fn tell(&mut self) {
        let mut new = BTreeMap::new();
        for (i, calendar) in self.store.calendars.iter().enumerate() {
            let mut props = vec![
                val("label", &*calendar.label),
                val("color", &*calendar.color),
                val("order", i.to_string()),
                val("path", calendar.path.to_string_lossy()),
            ];
            props.extend(calendar.is_hidden.then(|| flag("hidden")));
            props.extend(calendar.is_read_only.then(|| flag("read-only")));
            new.insert(calendar.id.clone(), props);
        }
        self.version += 1;
        let version = [val("version", self.version.to_string())];
        self.out.batch(|em| {
            for (id, props) in &new {
                if self.told.get(id) != Some(props) {
                    em.upsert("calendar", id, props)?;
                }
            }
            for id in self.told.keys().filter(|id| !new.contains_key(*id)) {
                em.destroy("calendar", id)?;
            }
            em.patch("calendars", ALL, &version)
        });
        self.told = new;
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
        let (moment, details) = self.store.details(id, at).ok_or("there is no such event")?;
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

    fn take_back(&mut self, is_redo: bool) -> io::Result<Vec<Prop>> {
        let from = if is_redo {
            &mut self.redo
        } else {
            &mut self.undo
        };
        let Some(before) = from.pop() else {
            return Err(io::Error::other("there is nothing to undo"));
        };
        let now = self.store.restore(before)?;
        let to = if is_redo {
            &mut self.undo
        } else {
            &mut self.redo
        };
        to.push(now);
        Ok(Vec::new())
    }

    fn request(&mut self, kind: &str, props: &[Prop]) -> Result<Vec<Prop>, String> {
        match kind {
            "events" => return self.events(props),
            "event" => return self.event(props),
            _ => {}
        }
        self.store.before.clear();
        let id = get(props, "id").unwrap_or_default();
        let at = get(props, "at").unwrap_or_default();
        let calendar = get(props, "calendar").map(|c| c.rsplit(':').next().unwrap_or_default());
        let done = match kind {
            "put" => {
                let change = change(props)?;
                let id = match id {
                    "" => self.store.add(&change),
                    id => self.store.change(id, at, scope(props), &change),
                };
                id.map(|id| vec![val("id", id)])
            }
            "remove" => self.store.remove(id, at, scope(props)).map(|()| Vec::new()),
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
                let done = self.take_back(kind == "redo");
                self.store.before.clear();
                done
            }
            _ => return Err("unhandled".into()),
        };
        let before = std::mem::take(&mut self.store.before);
        if !before.is_empty() {
            self.undo.push(before);
            self.redo.clear();
            if self.undo.len() > UNDOS {
                self.undo.remove(0);
            }
        }
        self.tell();
        done.map_err(|e| e.to_string())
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
                let is_ours = targets.iter().any(|t| t.rsplit(':').next() == Some(ALL));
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
                let id = target.rsplit(':').next().unwrap_or(&target).to_owned();
                for name in ["label", "color", "hidden"] {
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
            Command::Event { kind, seq, id, .. } => {
                let kind = kind.as_str();
                let handled = [val("handled", "true")];
                self.out.batch(|em| em.ack(kind, seq, &handled));
                self.answered(kind, &id);
            }
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            _ => {}
        }
    }

    /// Someone did something with a reminder.
    fn answered(&mut self, kind: &str, id: &str) {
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
        let day = reminder.moment.start.date();
        match (name, kind) {
            ("later", "activate") => {
                reminder.later = Zoned::now().checked_add(5.minutes()).ok();
            }
            ("reminder", "activate") => {
                self.reminders.remove(&number);
                if let Some(opener) = &self.opener {
                    let url = [val("url", format!("byo-calendar:{day}"))];
                    self.requests += 1;
                    self.out
                        .batch(|em| em.request("open", self.requests, opener, &url));
                }
            }
            (_, "close") => drop(self.reminders.remove(&number)),
            _ => return,
        }
        let id = format!("reminder-{number}");
        self.out.batch(|em| em.destroy("notification", &id));
    }

    fn remind(&self, number: u64, moment: &Moment, now: &Zoned) {
        let title = match moment.title.as_str() {
            "" => "Event",
            title => title,
        };
        let props = [
            val("app", "Calendar"),
            val("app-id", "org.byo.Agenda"),
            val("summary", title),
            val("body", describe(moment, now)),
            val("category", "calendar.reminder"),
            val("timeout", "0"),
            flag("default"),
        ];
        let later = [val("label", "In 5 minutes")];
        self.out.batch(|em| {
            em.upsert_with(
                "notification",
                &format!("reminder-{number}"),
                &props,
                |em| em.upsert("action", &format!("later-{number}"), &later),
            )
        });
    }

    /// Show the reminders whose time has come. Returns when there are more.
    fn tick(&mut self, now: &Zoned) -> Option<Zoned> {
        let again = self.reminders.iter_mut().filter_map(|(number, r)| {
            let is_due = r.later.as_ref().is_some_and(|l| l <= now);
            is_due.then(|| r.later = None).map(|()| *number)
        });
        for number in again.collect::<Vec<_>>() {
            self.remind(number, &self.reminders[&number].moment, now);
        }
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
                self.next += 1;
                self.remind(self.next, &moment, now);
                let later = None;
                self.reminders.insert(self.next, Reminder { moment, later });
                continue;
            }
            let coming = moment.reminders.into_iter().filter(|t| t > now);
            next = coming.chain(next).min();
        }
        self.reminded = now.clone();
        next
    }
}

fn watch(root: &Path, sender: Sender<Input>) -> Option<notify::RecommendedWatcher> {
    use notify::Watcher;
    let _ = std::fs::create_dir_all(root);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.is_ok_and(|e| !e.kind.is_access()) {
            let _ = sender.send(Input::Changed);
        }
    })
    .ok()?;
    if let Err(e) = watcher.watch(root, notify::RecursiveMode::Recursive) {
        tracing::warn!("can't watch {}: {e}", root.display());
    }
    Some(watcher)
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let store = Store::new(Store::folder());
    let _watcher = watch(store.root(), sender.clone());
    let mut calendars = Calendars::new(SharedOut::new(io::stdout()), store, Zoned::now());
    calendars.start();
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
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
                Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return,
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
        assert_eq!(take(), "");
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
}
