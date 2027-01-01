//! What is in calendars, and what is to be done.

use byo::tree::ObjectTree;
use byo_kit::objects::text;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::widgets::{Answers, Ask, Draw, Press, Provider, Question, Size, Timeline};
use jiff::civil::{Date, DateTime, Weekday};

use byo_kit::dates::plus;

use crate::look::{self, rows};

const APP: &str = "app:byo-agenda";
const SERVICE: &str = "calendar:all";

pub struct Calendar;

#[derive(Debug, Clone, PartialEq)]
struct Event {
    title: String,
    place: String,
    color: String,
    start: DateTime,
    end: DateTime,
    is_whole_day: bool,
}

/// A day, or a time on one
fn time(text: &str) -> Option<(DateTime, bool)> {
    match text.contains('T') {
        true => Some((text.parse().ok()?, false)),
        false => Some((
            text.parse::<Date>()
                .ok()?
                .to_datetime(jiff::civil::Time::midnight()),
            true,
        )),
    }
}

fn events(answers: &Answers, tree: &ObjectTree) -> Vec<Event> {
    let names = ["titles", "places", "calendars", "starts", "ends"];
    let all = rows(answers.first().map_or(&[], |a| a), names);
    let events = all
        .into_iter()
        .filter_map(|[title, place, calendar, start, end]| {
            let calendar = tree
                .objects_of_type("calendar")
                .into_iter()
                .find(|c| byo_kit::objects::local(&c.id) == calendar);
            if calendar.is_some_and(|c| byo_kit::objects::is(c, "hidden")) {
                return None;
            }
            let color = calendar.map(|c| text(c, "color")).unwrap_or_default();
            let (start, is_whole_day) = time(&start)?;
            Some(Event {
                title: if title.is_empty() {
                    "New Event".into()
                } else {
                    title
                },
                place,
                color: look::color(color, "#3478f6").to_owned(),
                start,
                end: time(&end).map_or(start, |(end, _)| end),
                is_whole_day,
            })
        });
    events.collect()
}

fn week_start(ask: &Ask) -> Weekday {
    match ask.config.or("first", "") {
        "monday" => Weekday::Monday,
        "sunday" => Weekday::Sunday,
        "saturday" => Weekday::Saturday,
        _ => byo_kit::dates::first_day(),
    }
}

/// When an event is, in a few words
fn when(event: &Event) -> String {
    let show = |time: DateTime| {
        let zoned = time.to_zoned(jiff::tz::TimeZone::system());
        zoned.map(|t| look::format(&t, "%H:%M")).unwrap_or_default()
    };
    match event.is_whole_day {
        true => "All day".to_owned(),
        false => format!("{} – {}", show(event.start), show(event.end)),
    }
}

fn day_name(day: Date, today: Date) -> String {
    match today.until(day).map_or(0, |s| s.get_days()) {
        0 => "Today".to_owned(),
        1 => "Tomorrow".to_owned(),
        _ => {
            let day = day.to_zoned(jiff::tz::TimeZone::system());
            day.map(|d| look::format(&d, "%A, %-d %B"))
                .unwrap_or_default()
        }
    }
}

/// A line with an event: its color, what it is and when
fn event_row(page: &mut Page, id: &str, event: &Event) {
    page.view(id, "w-full shrink-0 flex-row items-center gap-2", |page| {
        let class = format!("w-1 h-7 shrink-0 rounded-full bg-[{}]", event.color);
        page.view(&format!("{id}-color"), &class, |_| ());
        page.view(&format!("{id}-words"), "flex-1 min-w-0 flex-col", |page| {
            page.text(
                &format!("{id}-title"),
                &event.title,
                "w-full truncate text-xs font-semibold text-fg",
            );
            let mut more = when(event);
            if !event.place.is_empty() {
                more = format!("{more} · {}", event.place);
            }
            page.text(
                &format!("{id}-when"),
                &more,
                "w-full truncate text-xs text-fg-muted",
            );
        });
    });
}

impl Calendar {
    /// When something looks different during the next day: at midnight, and when events begin or end
    fn moments(ask: &Ask, events: &[Event]) -> Vec<DateTime> {
        let now = ask.time().datetime();
        let midnight = plus(now.date(), 1).to_datetime(jiff::civil::Time::midnight());
        let mut all: Vec<DateTime> = events
            .iter()
            .filter(|e| !e.is_whole_day)
            .flat_map(|e| [e.start, e.end])
            .chain([midnight])
            .filter(|t| *t > now && *t <= midnight)
            .collect();
        all.sort();
        all.dedup();
        all.truncate(40);
        all.insert(0, now);
        all
    }

    fn month(ask: &Ask, events: &[Event]) -> Timeline {
        let today = ask.time().date();
        let mut all = Timeline::new();
        for i in 0..2 {
            let day = plus(today, i);
            let at = if i == 0 { ask.now } else { look::midnight(day) };
            all = all.at(at, "p-3", |page| {
                page.link("month", APP, "w-full h-full flex-col", |page| {
                    Self::month_page(page, ask, day, events);
                });
            });
        }
        all
    }

    fn month_page(page: &mut Page, ask: &Ask, today: Date, events: &[Event]) {
        let first = today.first_of_month();
        let start = week_start(ask);
        let before = i64::from(start.until(first.weekday()));
        let weeks = (before + i64::from(today.days_in_month()) + 6) / 7;
        let is_large = ask.is(Size::Large);
        let name = first.to_zoned(jiff::tz::TimeZone::system());
        let name = name.map(|n| look::format(&n, if is_large { "%B %Y" } else { "%B" }));
        let (title, cell) = match is_large {
            true => ("text-base", "text-sm"),
            false => ("text-[11px]", "text-[10px]"),
        };
        page.text(
            "name",
            &name.unwrap_or_default(),
            &format!("w-full mb-1 px-1 {title} font-bold text-danger"),
        );
        let row = "w-full flex-1 flex-row items-center";
        page.view("days", row, |page| {
            for i in 0..7 {
                let day = start.wrapping_add(i);
                let letter = &format!("{day:?}")[..1];
                let class =
                    format!("flex-1 text-center {cell} leading-none font-semibold text-fg-faint");
                page.text(&format!("day-{i}"), letter, &class);
            }
        });
        for week in 0..weeks {
            page.view(&format!("week-{week}"), row, |page| {
                for i in 0..7 {
                    let number = week * 7 + i - before;
                    let day = plus(first, number as i32);
                    let id = format!("cell-{week}-{i}");
                    page.view(
                        &id,
                        "flex-1 h-full flex-col items-center justify-center",
                        |page| {
                            if day.month() != today.month() {
                                return;
                            }
                            let is_today = day == today;
                            let is_weekend =
                                matches!(day.weekday(), Weekday::Saturday | Weekday::Sunday);
                            let round = match (is_today, is_large) {
                                (true, true) => "w-7 h-7 rounded-full bg-danger",
                                (true, false) => "w-4.5 h-4.5 rounded-full bg-danger",
                                (false, true) => "w-7 h-7",
                                (false, false) => "w-4.5 h-4.5",
                            };
                            let round = format!("{round} flex-row items-center justify-center");
                            page.view(&format!("{id}-round"), &round, |page| {
                                let color = match (is_today, is_weekend) {
                                    (true, _) => "text-white font-bold",
                                    (_, true) => "text-fg-faint font-medium",
                                    _ => "text-fg font-medium",
                                };
                                let class = format!("{cell} leading-none {color}");
                                page.text(&format!("{id}-number"), &day.day().to_string(), &class);
                            });
                            if is_large {
                                let midnight = jiff::civil::Time::midnight();
                                let (from, to) = (
                                    day.to_datetime(midnight),
                                    plus(day, 1).to_datetime(midnight),
                                );
                                let of = events
                                    .iter()
                                    .filter(|e| e.start < to && (e.end > from || e.start >= from));
                                page.view(&format!("{id}-dots"), "h-1 flex-row gap-0.5", |page| {
                                    for (n, event) in of.take(3).enumerate() {
                                        let class =
                                            format!("w-1 h-1 rounded-full bg-[{}]", event.color);
                                        page.view(&format!("{id}-dot-{n}"), &class, |_| ());
                                    }
                                });
                            }
                        },
                    );
                }
            });
        }
    }

    /// What is next, as of each time that this changes
    fn next(ask: &Ask, events: &[Event]) -> Timeline {
        let mut all = Timeline::new();
        for at in Self::moments(ask, events) {
            let today = at.date();
            let left: Vec<&Event> = events
                .iter()
                .filter(|e| e.end > at || e.start >= at)
                .collect();
            let count = match ask.size {
                Size::Mini => 1,
                Size::Small | Size::Medium => 2,
                Size::Large => 6,
            };
            let second = if at == ask.time().datetime() {
                ask.now
            } else {
                look::second(at)
            };
            all = all.at(second, "", |page| {
                page.link("all", APP, "w-full h-full flex-col", |page| {
                    if ask.is(Size::Mini) {
                        return match left.first() {
                            Some(event) => event_row(page, "event", event),
                            None => page.text(
                                "nothing",
                                "No Upcoming Events",
                                "my-auto text-xs text-fg-muted",
                            ),
                        };
                    }
                    let class = "w-full flex-row items-end gap-2 mb-2";
                    page.view("top", class, |page| {
                        page.time(
                            "number",
                            "%-d",
                            "text-3xl font-semibold leading-none text-fg",
                        );
                        page.time(
                            "weekday",
                            "%A",
                            "flex-1 truncate text-xs font-bold text-danger",
                        );
                    });
                    let mut shown = today;
                    for (i, event) in left.iter().take(count).enumerate() {
                        let day = event.start.date().max(today);
                        if day != shown {
                            shown = day;
                            let name = day_name(day, today);
                            page.text(
                                &format!("name-{i}"),
                                &name,
                                "w-full mt-1 truncate text-[10px] font-bold text-fg-faint",
                            );
                        }
                        event_row(page, &format!("event-{i}"), event);
                        page.view(&format!("gap-{i}"), "h-1.5 shrink-0", |_| ());
                    }
                    if left.is_empty() {
                        look::space(page, "gap");
                        page.text("nothing", "No Upcoming Events", "text-xs text-fg-muted");
                    }
                });
            });
        }
        all
    }

    fn reminders(ask: &Ask, tree: &ObjectTree, answers: &Answers) -> Timeline {
        let names = ["ids", "titles", "dues", "lists", "parents", "priorities"];
        let mut all = rows(answers.first().map_or(&[], |a| a), names);
        let today = ask.time().date().to_string();
        // What is due first, and then in the order that people have put them in
        all.retain(|[.., parent, _]| parent.is_empty());
        all.sort_by_key(|[_, _, due, ..]| (due.is_empty(), due.clone()));
        let count = if ask.is(Size::Large) { 8 } else { 3 };
        Timeline::new().at(ask.now, "", |page| {
            page.link(
                "top",
                "app:byo-reminders",
                "w-full flex-row items-center gap-2 mb-2",
                |page| {
                    page.text(
                        "title",
                        "Reminders",
                        "flex-1 truncate text-xs font-bold text-accent",
                    );
                    page.text(
                        "count",
                        &all.len().to_string(),
                        "text-xl font-bold leading-none text-fg",
                    );
                },
            );
            for (i, [id, title, due, list, ..]) in all.iter().take(count).enumerate() {
                let lists = tree.objects_of_type("reminder-list");
                let list = lists
                    .into_iter()
                    .find(|l| byo_kit::objects::local(&l.id) == list);
                let color = list.map(|l| text(l, "color")).unwrap_or_default();
                let color = look::color(color, "#3478f6");
                let row = format!("row-{i}");
                page.view(
                    &row,
                    "w-full shrink-0 flex-row items-center gap-2 py-1",
                    |page| {
                        let circle =
                            format!("w-4.5 h-4.5 shrink-0 rounded-full border-2 border-[{color}]");
                        page.action(&format!("{row}-done"), ("complete", id), &circle, |_| ());
                        page.text(
                            &format!("{row}-title"),
                            title,
                            "flex-1 min-w-0 truncate text-xs font-medium text-fg",
                        );
                        let is_late = !due.is_empty() && due[..10.min(due.len())] < *today;
                        let words = match due.split_once('T') {
                            _ if is_late => "Overdue".to_owned(),
                            Some((day, time)) if *day == today => time.to_owned(),
                            _ if *due == today => "Today".to_owned(),
                            _ => String::new(),
                        };
                        if !words.is_empty() {
                            let color = if is_late {
                                "text-danger"
                            } else {
                                "text-fg-muted"
                            };
                            page.text(
                                &format!("{row}-due"),
                                &words,
                                &format!("shrink-0 text-xs {color}"),
                            );
                        }
                    },
                );
            }
            if all.is_empty() {
                look::space(page, "gap");
                page.text(
                    "nothing",
                    "All Done",
                    "w-full text-center text-sm text-fg-muted",
                );
                look::space(page, "gap2");
            }
        })
    }

    /// The sheet of a calendar, for today and the days after it
    fn day_icon(ask: &Ask) -> Timeline {
        let today = ask.time().date();
        let mut all = Timeline::new();
        for i in 0..10 {
            let day = plus(today, i);
            let at = if i == 0 { ask.now } else { look::midnight(day) };
            let zoned = day.to_zoned(jiff::tz::TimeZone::system());
            let name = zoned.map(|d| look::format(&d, "%b")).unwrap_or_default();
            let name = name.to_uppercase();
            let sheet = format!("calendar:{}+{name}", day.day());
            all = all.icon(at, &sheet, "", "p-0 bg-linear-to-b from-[#ffffff] to-[#e9ecf3]", |page| {
                let bar = "w-full h-[36px] shrink-0 flex-row items-center justify-center bg-linear-to-b from-[#ff6257] to-[#e0342c]";
                page.view("bar", bar, |page| {
                    page.text("name", &name, "text-[21px] leading-none font-bold text-white");
                });
                page.view("paper", "w-full h-[92px] flex-row items-center justify-center", |page| {
                    page.text("number", &day.day().to_string(), "text-[72px] leading-none font-semibold text-[#262a35]");
                });
            });
        }
        all
    }

    /// How much is due today, next to what the icon always has
    fn reminders_icon(ask: &Ask, answers: &Answers) -> Timeline {
        let today = ask.time().date().to_string();
        let all = rows(answers.first().map_or(&[], |a| a), ["ids", "dues"]);
        let due = all
            .iter()
            .filter(|[_, due]| !due.is_empty() && due[..10.min(due.len())] <= *today)
            .count();
        Timeline::new().at(ask.now, "bg-linear-to-b from-[#ffffff] to-[#e9ecf3]", |page| {
            page.view("lines", "w-full h-full flex-col justify-center gap-[11px] px-[18px]", |page| {
                for (i, color) in ["#3478f6", "#ff9500", "#34c759"].into_iter().enumerate() {
                    page.view(&format!("line-{i}"), "w-full flex-row items-center gap-[10px]", |page| {
                        let is_done = i >= due.min(3);
                        let inside = if is_done { format!("bg-[{color}]") } else { String::new() };
                        let class = format!("w-[20px] h-[20px] shrink-0 rounded-full border-[3px] border-[{color}] {inside}");
                        page.view(&format!("line-{i}-dot"), &class, |_| ());
                        page.view(&format!("line-{i}-text"), "flex-1 h-[7px] rounded-full bg-[#c3c9d6]", |_| ());
                    });
                }
            });
            if due > 0 {
                let class = "absolute right-[8px] bottom-[8px] h-[40px] min-w-[40px] px-[8px] rounded-full bg-[#e0342c] flex-row items-center justify-center";
                page.view("due", class, |page| {
                    page.text("due-count", &due.min(99).to_string(), "text-[26px] leading-none font-bold text-white");
                });
            }
        })
    }
}

impl Provider for Calendar {
    fn start(&mut self, out: &SharedOut) {
        out.page(|page| page.put("widget-watcher", "watcher", &[]));
        out.batch(|em| em.observe_many(&["calendar", "calendars", "reminder-list"]));
    }

    fn questions(&mut self, ask: &Ask, _: &ObjectTree) -> Vec<Question> {
        let today = ask.time().date();
        match &*ask.kind {
            "reminders" | "reminders-icon" => vec![Question::new("reminders", SERVICE, vec![])],
            "day-icon" => Vec::new(),
            "month" if !ask.is(Size::Large) => Vec::new(),
            kind => {
                let (from, to) = match kind {
                    "month" => (today.first_of_month(), plus(today.last_of_month(), 2)),
                    _ => (today, plus(today, 15)),
                };
                let props = vec![val("from", from.to_string()), val("to", to.to_string())];
                vec![Question::new("events", SERVICE, props)]
            }
        }
    }

    fn draw(&mut self, ask: &Ask, tree: &ObjectTree, answers: &Answers) -> Timeline {
        match &*ask.kind {
            "month" => Self::month(ask, &events(answers, tree)),
            "reminders" => Self::reminders(ask, tree, answers),
            "day-icon" => Self::day_icon(ask),
            "reminders-icon" => Self::reminders_icon(ask, answers),
            _ => Self::next(ask, &events(answers, tree)),
        }
    }

    fn press(&mut self, _: &Ask, press: &Press, _: &ObjectTree, out: &SharedOut) {
        if press.action == "complete" {
            out.batch(|em| em.request("complete", 0, SERVICE, &[val("id", &*press.value)]));
        }
    }

    fn settings(&mut self, ask: &Ask, _: &ObjectTree, page: &mut Page) {
        byo_kit::form::card("card", "", page, |page| {
            byo_kit::form::row("first-row", "Week starts on", "", page, |page| {
                let all = "=Automatic\nmonday=Monday\nsunday=Sunday\nsaturday=Saturday";
                byo_kit::form::select_as_wide(
                    "first",
                    all,
                    ask.config.or("first", ""),
                    "w-40",
                    page,
                );
            });
        });
    }
}
