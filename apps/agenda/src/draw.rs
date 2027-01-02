//! What the window looks like.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part};
use byo_kit::share;
use byo_kit::split::{self, Panes, Route};
use byo_kit::{tr, tr_later, tr_now, trc, trc_later, trn};
use jiff::civil::Date;

use super::layout::{self, Event, HOUR, LINE, Shown, after, days_between, minutes, plus};
use super::{APP, Agenda, Calendar, Drag, Mode, words};

/// For the hours, next to the days
pub const GUTTER: f64 = 52.0;

/// For the number of a day in a month
pub const NUMBER: f64 = 28.0;

/// The names of the days, above a month
const NAMES: f64 = 26.0;

/// Narrower windows have either the side or the days.
pub const NARROW: f64 = 620.0;

/// How many events of a day have a dot in a small month
const DOTS: usize = 3;

/// The menu bar, as in Files: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE_ITEM: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        trc_later!("menu", "File"),
        &[
            ("new", tr_later!("New Event"), "Ctrl+N"),
            ("calendar", tr_later!("New Calendar"), "Ctrl+Shift+N"),
            LINE_ITEM,
            ("import", tr_later!("Import…"), "Ctrl+O"),
            ("share", tr_later!("Share…"), ""),
            LINE_ITEM,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE_ITEM,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("undo", tr_later!("Undo"), "Ctrl+Z"),
            ("redo", tr_later!("Redo"), "Ctrl+Shift+Z"),
            LINE_ITEM,
            ("delete", tr_later!("Delete Event"), ""),
            LINE_ITEM,
            ("find", tr_later!("Find…"), "Ctrl+F"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("day", tr_later!("Day"), "Ctrl+1"),
            ("week", tr_later!("Week"), "Ctrl+2"),
            ("month", tr_later!("Month"), "Ctrl+3"),
            LINE_ITEM,
            ("today", tr_later!("Today"), "Ctrl+T"),
            ("previous", tr_later!("Previous"), "Ctrl+Left"),
            ("next", tr_later!("Next"), "Ctrl+Right"),
            LINE_ITEM,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
            ("full", tr_later!("Full Screen"), "Ctrl+Shift+F"),
        ],
    ),
];

/// For calendars, in their menu
const COLORS: [(&str, &str); 8] = [
    ("3478f6", tr_later!("Blue")),
    ("12a5b8", tr_later!("Turquoise")),
    ("34a853", tr_later!("Green")),
    ("c08a1e", tr_later!("Gold")),
    ("f2994a", tr_later!("Orange")),
    ("e5484d", tr_later!("Red")),
    ("e0569b", tr_later!("Pink")),
    ("a259d9", tr_later!("Purple")),
];

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Calendar")),
        val("app-id", APP),
        val("width", "1060"),
        val("height", "680"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "420"),
        val("min-height", "360"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        let props = byo_kit::page::window("row", "keydown,resize");
        page.put_with("view", "body", &props, |page| {
            split::split_at(page, APP, 272, Route::At("/"), |_| (), |page| {
                page.view("right", "w-full flex-1 min-h-0 flex-col", |page| {
                    let bar = [
                        val("name", APP),
                        val("window", "w"),
                        val(
                            "class",
                            "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar border-b border-line-faint",
                        ),
                    ];
                    page.put("toolbar", "bar-top", &bar);
                    let stage = [
                        val("class", "relative w-full flex-1 min-h-0 overflow-clip rounded-b-concentric skin-document"),
                        // Days with a color of their own, and what is scrolled, would stick out at the round corners.
                        val("clip-corners", "true"),
                        val("events", "resize"),
                    ];
                    page.put("view", "stage", &stage);
                });
            });
        });
    });
    // The sidebar is about what someone has chosen in the rest.
    page.patch("navigation-view", "split", &[val("first", "content")]);
    page.put("menu", "bar", &[val("window", "w")]);
}

pub fn all(agenda: &mut Agenda, page: &mut Page) {
    let is_narrow = agenda.is_narrow();
    let has_one = agenda.chosen.is_some() || agenda.is_side_shown;
    let panes = Panes::of(!is_narrow || has_one, !is_narrow || !has_one);
    split::show(page, panes);
    split::go(page, &agenda.route());
    let bar = split::with_toggle(bar(agenda), panes);
    agenda.bar.update_in("toolbar", "bar-top", bar, page);
    // While it slides away, it stays as it was.
    if panes != Panes::Rest {
        let side = side_parts(agenda);
        agenda.side.update("side", side, page);
    }
    let is_month = agenda.mode == Mode::Month;
    let stage = match (agenda.text.is_empty(), is_month) {
        (false, _) => vec![results(agenda)],
        (_, true) if agenda.is_small() => vec![small_month_frame(agenda)],
        (_, true) => vec![month_frame(agenda)],
        _ => vec![week_frame(agenda)],
    };
    let place = if is_month { "days" } else { "grid" };
    let had = agenda.stage.has("month") || agenda.stage.has("week");
    let before = (agenda.stage.has("month"), agenda.stage.has("week"));
    agenda.stage.update("stage", stage, page);
    if before != (agenda.stage.has("month"), agenda.stage.has("week")) || !had {
        agenda.grid.clear();
        agenda.above.clear();
    }
    if agenda.text.is_empty() {
        let grid = match is_month {
            true if agenda.is_small() => small_month(agenda),
            true => month(agenda),
            false => week(agenda),
        };
        agenda.grid.update(place, grid, page);
        if !is_month {
            let above = above(agenda);
            agenda.above.update("above", above, page);
        }
    }
    let menus = menus(agenda);
    agenda.titles.update_in("menu", "bar", menus, page);
}

/// The heading without what there is no space for: the year, if it is this one
fn short_heading(agenda: &Agenda) -> String {
    let (from, to) = agenda.range();
    let last = plus(to, -1);
    let this = agenda.now.year();
    let day = match agenda.mode {
        Mode::Day => {
            return byo_kit::formats::time(agenda.day, "%a, %-d %b");
        }
        Mode::Month => agenda.day,
        Mode::Week if from.month() != last.month() => {
            return format!(
                "{} – {}",
                byo_kit::formats::time(from, "%b"),
                byo_kit::formats::time(last, "%b")
            );
        }
        Mode::Week => from,
    };
    let format = if day.year() == this { "%B" } else { "%b %Y" };
    byo_kit::formats::time(day, format)
}

fn heading(agenda: &Agenda) -> String {
    let (from, to) = agenda.range();
    let last = plus(to, -1);
    match agenda.mode {
        Mode::Day => byo_kit::formats::time(agenda.day, "%A, %-d %B %Y"),
        Mode::Month => byo_kit::formats::time(agenda.day, "%B %Y"),
        Mode::Week if from.month() == last.month() => byo_kit::formats::time(from, "%B %Y"),
        Mode::Week => {
            let format = if from.year() == last.year() {
                "%b"
            } else {
                "%b %Y"
            };
            format!(
                "{} – {}",
                byo_kit::formats::time(from, format),
                byo_kit::formats::time(last, "%b %Y")
            )
        }
    }
}

fn bar(agenda: &Agenda) -> Vec<Part> {
    let is_narrow = agenda.is_narrow();
    let title = match is_narrow {
        true => short_heading(agenda),
        false => heading(agenda),
    };
    let title = Part::new("toolbar-item", "title", |id, page| {
        let props = [
            val("label", tr!("Title")),
            val("min-width", "120"),
            flag("flexible"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            let look = "text-lg font-semibold text-fg truncate flex-1 min-w-0 ps-1";
            page.text("heading", &title, look);
        });
    });
    let button = |name: &str, icon: &str, label: &str, more: Option<Prop>| {
        let mut props = vec![val("name", name), val("label", label)];
        props.extend((!icon.is_empty()).then(|| val("icon", icon)));
        props.extend(more);
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let steps = Part::new("button-group", "steps", |id, page| {
        let props = [val("label", tr!("Navigation")), flag("separators")];
        page.put_with("button-group", id, &props, |page| {
            for (name, icon, label) in [
                (
                    "previous",
                    "sf:chevron.left fd:go-previous",
                    tr!("Previous"),
                ),
                ("today", "", tr!("Today")),
                ("next", "sf:chevron.right fd:go-next", tr!("Next")),
            ] {
                // It is a button of its own then, which goes into the menu if there is no space.
                if is_narrow && name == "today" {
                    continue;
                }
                let mut props = vec![val("label", label)];
                props.extend((!icon.is_empty()).then(|| val("icon", icon)));
                page.put("button", &format!("do-{name}"), &props);
            }
        });
    });
    let mode = match agenda.mode {
        Mode::Day => "day",
        Mode::Week => "week",
        Mode::Month => "month",
    };
    let modes = Part::new("button-group", "modes", |id, page| {
        page.put_with(
            "button-group",
            id,
            &[val("label", trc!("noun", "View"))],
            |page| {
                for (name, label) in [
                    ("day", tr!("Day")),
                    ("week", tr!("Week")),
                    ("month", tr!("Month")),
                ] {
                    let mut props = vec![val("label", label)];
                    props.extend((name == mode).then(|| flag("selected")));
                    page.put("button", &format!("do-{name}"), &props);
                }
            },
        );
    });
    let find = Part::new("toolbar-item", "search", |id, page| {
        let props = [
            val("label", tr!("Search")),
            flag("field"),
            val("priority", "-1"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            let props = [
                val("placeholder", tr!("Search")),
                val("purpose", "search"),
                val("spelling", "off"),
                val("events", "input"),
                val("variant", "bubble"),
                val("class", "w-36 shrink-0 grow"),
            ];
            page.put("text-field", "find", &props);
        });
    });
    let hidden = || Some(flag("hidden"));
    let first = is_narrow.then(|| val("priority", "1"));
    let import = "sf:square.and.arrow.down fd:document-import";
    let calendar = "sf:calendar.badge.plus fd:appointment-new";
    let mut all = vec![
        title,
        steps,
        modes,
        find,
        button("new", "sf:plus fd:list-add", tr!("New Event"), first),
        share::button("do-share", agenda.chosen.is_some()),
        // For those who want them
        button("calendar-new", calendar, tr!("New Calendar"), hidden()),
        button("import", import, tr!("Import…"), hidden()),
        button(
            "undo",
            "sf:arrow.uturn.backward fd:edit-undo",
            tr!("Undo"),
            hidden(),
        ),
        button(
            "redo",
            "sf:arrow.uturn.forward fd:edit-redo",
            tr!("Redo"),
            hidden(),
        ),
    ];
    if is_narrow {
        let list = "sf:list.bullet fd:view-list";
        all.insert(2, button("today", "", tr!("Today"), None));
        all.insert(3, button("calendars", list, tr!("Calendars"), None));
    }
    all
}

/// The days of a month, to go to one
fn mini(agenda: &Agenda) -> Part {
    let (from, today) = (
        layout::month_of(agenda.day, agenda.first),
        agenda.now.date(),
    );
    Part::new("view", "mini-box", |id, page| {
        page.view(id, "w-full px-sidebar pb-2 shrink-0 flex flex-col", |page| {
            // Next to the buttons of the window
            page.view("mini-top", "w-full h-safe-top-or-3 shrink-0", |_| ());
            let title = byo_kit::formats::time(agenda.day, "%B %Y");
            page.text("mini-title", &title, "text-xs font-semibold text-fg-muted px-side-item pt-1 pb-1.5");
            let props = [
                val("class", "w-full flex flex-col"),
                val("events", "pointerdown"),
            ];
            page.put_with("view", "mini", &props, |page| {
                for week in 0..6 {
                    let class = "w-full h-6 flex flex-row pointer-events-none";
                    page.view(&format!("mini-{week}"), class, |page| {
                        for i in 0..7 {
                            let day = plus(from, week * 7 + i);
                            let (back, color) = match day {
                                day if day == today => ("bg-accent", "text-on-accent font-semibold"),
                                day if day == agenda.day => ("bg-control", "text-fg"),
                                day if day.month() == agenda.day.month() => ("", "text-fg"),
                                _ => ("", "text-fg-faint"),
                            };
                            let n = week * 7 + i;
                            page.view(&format!("mini-day-{n}"), "flex-1 h-6 flex items-center justify-center", |page| {
                                let class = format!("w-6 h-6 rounded-full flex items-center justify-center {back}");
                                page.view(&format!("mini-back-{n}"), &class, |page| {
                                    let class = format!("text-xs {color}");
                                    page.text(&format!("mini-text-{n}"), &day.day().to_string(), &class);
                                });
                            });
                        }
                    });
                }
            });
        });
    })
}

fn side_parts(agenda: &Agenda) -> Vec<Part> {
    let rest = match &agenda.chosen {
        Some(event) => form(agenda, event),
        None => calendars(agenda),
    };
    let top = match agenda.is_narrow() {
        true => side_top(agenda),
        false => mini(agenda),
    };
    vec![top, rest]
}

/// The month isn't needed there if the side is a page of its own, but a way back is.
fn side_top(agenda: &Agenda) -> Part {
    let title = match agenda.chosen {
        Some(_) => tr!("Event"),
        None => tr!("Calendars"),
    };
    Part::new("view", "side-top", |id, page| {
        let class = "w-full h-safe-top-or-toolbar px-safe-top-or-3 shrink-0 flex-row items-center justify-between";
        page.view(id, class, |page| {
            page.text(
                "side-title",
                title,
                "text-lg font-semibold text-fg truncate min-w-0 ps-1",
            );
            page.put("button", "do-back", &[val("label", tr!("Done"))]);
        });
    })
}

fn calendars(agenda: &Agenda) -> Part {
    Part::new("source-list", "calendars", |id, page| {
        let props = [val("class", "w-full flex-1 min-h-0")];
        page.put_with("source-list", id, &props, |page| {
            let props = [
                val("index", "0"),
                val("label", tr!("Calendars")),
                flag("heading"),
            ];
            page.put_with("source-item", "cal-head", &props, |page| {
                page.slot("end", |page| {
                    let props = [
                        val("label", tr!("New")),
                        val("variant", "ghost"),
                        val("size", "sm"),
                        val("class", "ms-auto shrink-0"),
                    ];
                    page.put("button", "do-calendar", &props);
                });
            });
            for (i, calendar) in agenda.calendars.iter().enumerate() {
                let is_renamed = agenda.renaming.as_ref() == Some(&calendar.id);
                calendar_row(i, calendar, is_renamed, page);
            }
        });
    })
}

fn calendar_row(i: usize, calendar: &Calendar, is_renamed: bool, page: &mut Page) {
    let mut props = vec![
        val("index", (i + 1).to_string()),
        val("label", &*calendar.label),
    ];
    props.extend(is_renamed.then(|| flag("editing")));
    page.put_with("source-item", &format!("calendar-{i}"), &props, |page| {
        // A press shows or hides it, and selects nothing.
        let props = [
            val("class", "absolute inset-0"),
            val("events", "pointerdown"),
        ];
        page.put("view", &format!("cal-{i}"), &props);
        page.slot("start", |page| {
            let class = "w-3.5 h-3.5 rounded-full border-2 shrink-0 pointer-events-none";
            let mut dot = vec![val("class", class), val("border-color", &*calendar.color)];
            if !calendar.is_hidden {
                dot.push(val("background-color", &*calendar.color));
            }
            page.put("view", &format!("cal-dot-{i}"), &dot);
        });
        if is_renamed {
            page.slot("label", |page| {
                let props = [
                    val("value", &*calendar.label),
                    val("variant", "inline"),
                    val("spelling", "off"),
                    val("events", "change"),
                    val("class", "flex-1 min-w-0"),
                ];
                page.put("text-field", "cal-name", &props);
            });
        } else if calendar.is_hidden {
            page.slot("label", |page| {
                let class = "text-sm text-fg-muted truncate flex-1 min-w-0 pointer-events-none";
                page.text(&format!("cal-text-{i}"), &calendar.label, class);
            });
        }
    });
}

pub fn calendar_menu(calendar: &Calendar, event: &[Prop], page: &mut Page) {
    byo_kit::context::open_with("cal-menu", event, page, |page| {
        page.put("menu-item", "cal-rename", &[val("label", tr!("Rename"))]);
        page.put("menu-item", "cal-line", &[val("type", "separator")]);
        for (color, label) in COLORS {
            let mut props = vec![val("label", tr_now!(label)), val("type", "radio")];
            let is_it = calendar
                .color
                .trim_start_matches('#')
                .eq_ignore_ascii_case(color);
            props.extend(is_it.then(|| flag("checked")));
            page.put("menu-item", &format!("color-{color}"), &props);
        }
    });
}

/// All about the chosen event, to change it
fn form(agenda: &Agenda, event: &Event) -> Part {
    let calendar = agenda.calendar(&event.calendar);
    let is_locked = calendar.is_some_and(|c| c.is_read_only);
    let details = agenda.details.clone().unwrap_or_default();
    let field = |page: &mut Page, name: &str, value: &str, hint: &str, rest: &[Prop]| {
        let mut props = vec![
            val("value", value),
            val("placeholder", hint),
            val("events", "change"),
        ];
        props.extend_from_slice(rest);
        props.extend(is_locked.then(|| flag("disabled")));
        page.put("text-field", &format!("in-{name}"), &props);
    };
    let row = |page: &mut Page, name: &str, label: &str, inside: &dyn Fn(&mut Page)| {
        let class = "w-full flex flex-row items-center gap-1.5 shrink-0";
        page.view(&format!("row-{name}"), class, |page| {
            page.text(
                &format!("label-{name}"),
                label,
                "text-xs text-fg-muted w-14 phone:w-16 shrink-0",
            );
            inside(page);
        });
    };
    let select = |page: &mut Page, name: &str, options: &str, value: &str| {
        let mut props = vec![
            val("options", options),
            val("value", value),
            val("events", "change"),
            val("class", "flex-1 min-w-0"),
        ];
        props.extend(is_locked.then(|| flag("disabled")));
        page.put("select", &format!("in-{name}"), &props);
    };
    let wide = [val("class", "w-full shrink-0")];
    let flexible = [val("class", "flex-1 min-w-0"), val("spelling", "off")];
    let short = [
        val("class", "w-[66px] phone:w-20 shrink-0"),
        val("spelling", "off"),
    ];
    Part::new("scroll-view", "event-scroll", |_, page| {
        let class = "flex-col px-3 pt-1 pb-safe-offset-3 gap-2";
        page.scroll("event", "w-full flex-1 min-h-0", class, |page| {
            if !agenda.is_narrow() {
                page.view(
                    "event-head",
                    "w-full flex flex-row items-center justify-between ps-1.5",
                    |page| {
                        page.text(
                            "event-title",
                            tr!("Event"),
                            "text-xs font-semibold text-fg-muted",
                        );
                        let props = [
                            val("label", tr!("Done")),
                            val("variant", "ghost"),
                            val("size", "sm"),
                        ];
                        page.put("button", "do-back", &props);
                    },
                );
            }
            if !event.at.is_empty() {
                // Translators: what a change is for, if an event repeats. There isn’t much space.
                let props = [
                    val(
                        "options",
                        format!(
                            "one={}\nfollowing={}\nall={}",
                            trc!("events", "Only this"),
                            trc!("events", "This and later"),
                            trc!("events", "All")
                        ),
                    ),
                    val("value", agenda.scope),
                    val("events", "change"),
                    val("class", "w-full"),
                ];
                page.put("segmented", "in-scope", &props);
            }
            field(page, "title", &event.title, tr!("Title"), &wide);
            let class = "w-full flex-row items-center gap-1.5 shrink-0";
            page.view("row-place", class, |page| {
                field(
                    page,
                    "place",
                    &event.place,
                    tr!("Location"),
                    &[val("class", "flex-1 min-w-0")],
                );
                if !is_locked {
                    let props = [
                        val("icon", "sf:mappin.and.ellipse fd:mark-location"),
                        val("aria-label", tr!("Choose on Map")),
                        val("tooltip", tr!("Choose on Map")),
                    ];
                    page.put("button", "do-place", &props);
                }
            });
            row(page, "whole", tr!("All day"), &|page| {
                let mut props = vec![
                    val("checked", event.is_all_day.to_string()),
                    val("events", "change"),
                ];
                props.extend(is_locked.then(|| flag("disabled")));
                page.put("switch", "in-whole", &props);
            });
            let time = |time: jiff::civil::DateTime| time.strftime("%H:%M").to_string();
            // Translators: A label for the date and time when the event begins
            row(page, "from", tr!("Starts"), &|page| {
                field(
                    page,
                    "from-day",
                    &words::show_date(event.start.date()),
                    "",
                    &flexible,
                );
                if !event.is_all_day {
                    field(page, "from-time", &time(event.start), "", &short);
                }
            });
            // Translators: Label of the time when an event ends
            row(page, "to", tr!("Ends"), &|page| {
                let last = if event.is_all_day {
                    event.last()
                } else {
                    event.end.date()
                };
                field(page, "to-day", &words::show_date(last), "", &flexible);
                if !event.is_all_day {
                    field(page, "to-time", &time(event.end), "", &short);
                }
            });
            let (every, end) = words::split_rule(&details.repeat, event.start.date());
            // Translators: A label for how often the event repeats
            row(page, "repeat", trc!("noun", "Repeat"), &|page| {
                let mut options: Vec<_> =
                    words::RULES.iter().map(|r| (r.0, tr_now!(r.1))).collect();
                if !options.iter().any(|o| o.0 == every) {
                    options.push((&every, tr!("Custom")));
                }
                // An equals sign would end the value.
                let lines = options
                    .iter()
                    .enumerate()
                    .map(|(i, o)| format!("{i}={}", o.1));
                let at = options.iter().position(|o| o.0 == every).unwrap_or(0);
                select(
                    page,
                    "repeat",
                    &lines.collect::<Vec<_>>().join("\n"),
                    &at.to_string(),
                );
            });
            if !every.is_empty() {
                // Translators: A label for the date on which an event stops repeating
                row(page, "until", tr!("Until"), &|page| {
                    field(
                        page,
                        "until",
                        &end,
                        &tr!("Date or “{example}”", example = byo_kit::dates::times(5)),
                        &flexible,
                    );
                });
            }
            row(page, "calendar", tr!("Calendar"), &|page| {
                let own = agenda
                    .calendars
                    .iter()
                    .filter(|c| !c.is_read_only || c.id == event.calendar);
                let own = own.map(|c| format!("{}={}", c.id, c.label.replace(['\n', '='], " ")));
                select(
                    page,
                    "calendar",
                    &own.collect::<Vec<_>>().join("\n"),
                    &event.calendar,
                );
            });
            // Translators: When to be reminded of an event
            row(page, "remind", tr!("Alert"), &|page| {
                let mut options: Vec<(String, String)> = match event.is_all_day {
                    // At 9 on the day itself, the day before, and a week before
                    true => vec![
                        ("-540", tr!("On day of event")),
                        ("900", tr!("1 day before")),
                        ("9540", tr!("1 week before")),
                    ],
                    false => vec![
                        ("0", tr!("At time of event")),
                        ("5", tr!("5 minutes before")),
                        ("10", tr!("10 minutes before")),
                        ("30", tr!("30 minutes before")),
                        ("60", tr!("1 hour before")),
                        ("1440", tr!("1 day before")),
                    ],
                }
                .into_iter()
                .map(|(a, b)| (a.to_owned(), b.to_owned()))
                .collect();
                options.insert(0, ("none".into(), tr!("None").into()));
                let now = match details.remind.as_str() {
                    "" => "none",
                    now => now,
                };
                if !options.iter().any(|o| o.0 == now) {
                    options.push((now.to_owned(), tr!("Custom").into()));
                }
                let lines = options.iter().map(|(a, b)| format!("{a}={b}"));
                select(page, "remind", &lines.collect::<Vec<_>>().join("\n"), now);
            });
            field(
                page,
                "url",
                &details.url,
                // Translators: A web address. The noun
                tr!("Link"),
                &[val("class", "w-full shrink-0"), val("spelling", "off")],
            );
            let notes = [
                val("class", "w-full shrink-0"),
                flag("multiline"),
                flag("grow"),
                val("rows", "3"),
            ];
            field(
                page,
                "notes",
                &details.notes,
                trc!("remarks", "Notes"),
                &notes,
            );
            if !is_locked {
                let props = [val("label", tr!("Delete")), val("class", "w-full shrink-0")];
                page.put("button", "do-delete", &props);
            }
        });
    })
}

/// The height of a week in a month, and how many lines there are in it
pub fn week_size(height: f64) -> (f64, usize) {
    let height = ((height - NAMES) / 6.0).max(NUMBER + LINE);
    (height, ((height - NUMBER) / LINE).floor().max(1.0) as usize)
}

/// Where an event is while it is dragged
fn dragged(agenda: &Agenda) -> Vec<Event> {
    let mut events = agenda.events.clone();
    let day = |e: &Event| e.start.date();
    let moved = |e: &Event, time, by| after(day(e), minutes(day(e), time) + by);
    match &agenda.drag {
        Some(Drag::Move { event, by, .. }) => {
            for e in events.iter_mut().filter(|e| e.is(event)) {
                (e.start, e.end) = (moved(event, event.start, *by), moved(event, event.end, *by));
            }
        }
        Some(Drag::Stretch { event, by }) => {
            for e in events.iter_mut().filter(|e| e.is(event)) {
                e.end = moved(event, event.end, *by);
            }
        }
        Some(Drag::New { from, to }) if from != to => events.push(Event {
            id: "new".into(),
            at: String::new(),
            calendar: String::new(),
            title: tr!("New Event").into(),
            place: String::new(),
            start: *from.min(to),
            end: *from.max(to),
            is_all_day: false,
        }),
        _ => {}
    }
    events
}

/// An event at its place. `is_line` is for one that has no hours.
fn draw_event(
    agenda: &Agenda,
    id: &str,
    event: &Event,
    shown: &Shown,
    dy: f64,
    is_line: bool,
    page: &mut Page,
) {
    let color = agenda
        .calendar(&event.calendar)
        .map_or("#3478f6", |c| c.color.as_str());
    let is_chosen = agenda.chosen.as_ref().is_some_and(|c| c.is(event));
    // A time in a month is only a dot and a text.
    let is_plain = is_line && !event.is_bar() && !is_chosen;
    let is_strong = is_chosen || (is_line && event.is_bar());
    let round = if shown.height < 30.0 {
        "rounded"
    } else {
        "rounded-md"
    };
    let flow = if is_line {
        "flex-row items-center gap-1.5 px-1.5"
    } else {
        "flex-row"
    };
    let mut props = vec![
        val(
            "class",
            format!("absolute flex {flow} {round} overflow-clip pointer-events-none"),
        ),
        val("start", format!("{:.1}", shown.x)),
        val("top", format!("{:.1}", shown.y + dy)),
        val("width", format!("{:.1}", shown.width.max(4.0))),
        val("height", format!("{:.1}", shown.height)),
    ];
    if !is_plain {
        // The rest of eight digits is how opaque it is.
        let back = if is_strong {
            color.to_owned()
        } else {
            format!("{color}38")
        };
        props.push(val("background-color", back));
    }
    let text = if is_strong { "text-white" } else { "text-fg" };
    let faint = if is_strong {
        "text-white/80"
    } else {
        "text-fg-muted"
    };
    let title = if event.title.is_empty() {
        tr!("Event")
    } else {
        &event.title
    };
    let time = byo_kit::formats::time(event.start, "%H:%M");
    page.put_with("view", id, &props, |page| {
        if is_line {
            if is_plain {
                let dot = [
                    val("class", "w-2 h-2 rounded-full shrink-0"),
                    val("background-color", color),
                ];
                page.put("view", &format!("{id}-dot"), &dot);
            }
            page.text(
                &format!("{id}-t"),
                title,
                &format!("text-xs truncate flex-1 min-w-0 {text}"),
            );
            if !event.is_bar() && shown.width > 110.0 {
                page.text(
                    &format!("{id}-h"),
                    &time,
                    &format!("text-xs shrink-0 {faint}"),
                );
            }
            return;
        }
        let edge = [
            val("class", "w-1 h-full shrink-0"),
            val("background-color", color),
        ];
        page.put("view", &format!("{id}-edge"), &edge);
        // Dots would be all that one sees in one that is narrow.
        let (inset, cut) = match shown.width < 72.0 {
            true => ("px-1", "whitespace-nowrap"),
            false => ("px-1.5", "truncate max-w-full"),
        };
        let class = if shown.height < 30.0 {
            "flex-row items-center gap-1.5"
        } else {
            "flex-col pt-1"
        };
        page.view(
            &format!("{id}-in"),
            &format!("flex flex-1 min-w-0 overflow-clip {inset} {class}"),
            |page| {
                page.text(
                    &format!("{id}-t"),
                    title,
                    &format!("text-xs font-semibold {cut} {text}"),
                );
                if shown.height < 30.0 && shown.width < 130.0 {
                    return;
                }
                let about = match event.place.as_str() {
                    "" => format!("{time} – {}", byo_kit::formats::time(event.end, "%H:%M")),
                    place => format!("{time}  ·  {place}"),
                };
                page.text(
                    &format!("{id}-h"),
                    &about,
                    &format!("text-xs {cut} {faint}"),
                );
            },
        );
    });
}

/// Names of days, above them
fn day_names(from: Date, days: i32, page: &mut Page, look: impl Fn(Date) -> (String, String)) {
    for i in 0..days {
        let day = plus(from, i);
        page.view(
            &format!("name-{i}"),
            "flex-1 min-w-0 h-full flex flex-row items-center justify-center gap-1.5",
            |page| {
                let (number, _) = look(day);
                let name = if days == 1 { "%A" } else { "%a" };
                let name = byo_kit::formats::time(day, name);
                let class = "text-xs text-fg-muted";
                // Arabic has no short names of days.
                let is_short = name.chars().count() <= 5;
                if days <= 3 || number.is_empty() && is_short {
                    page.text(&format!("name-{i}-t"), &name, class);
                } else {
                    // There is hardly any space in small windows.
                    page.view(&format!("name-{i}-long"), "hidden @3xl:flex", |page| {
                        page.text(&format!("name-{i}-t"), &name, class);
                    });
                    let letter = byo_kit::formats::day_letters()
                        [day.weekday().to_monday_zero_offset() as usize];
                    page.view(&format!("name-{i}-short"), "flex @3xl:hidden", |page| {
                        page.text(&format!("name-{i}-l"), letter, class);
                    });
                }
                if !number.is_empty() {
                    let (back, text) = class.split_once('|').unwrap_or(("", class));
                    let class = format!(
                        "h-6 min-w-6 px-1 rounded-full flex items-center justify-center {back}"
                    );
                    page.view(&format!("name-{i}-b"), &class, |page| {
                        page.text(&format!("name-{i}-n"), &number, &format!("text-sm {text}"));
                    });
                }
            },
        );
    }
}

const POINTER: &str = "pointerdown,pointermove,pointerup,pointercancel,dblclick";

fn month_frame(agenda: &Agenda) -> Part {
    let from = agenda.range().0;
    Part::new("view", "month", |id, page| {
        page.view(id, "absolute inset-0 flex flex-col", |page| {
            let class = "w-full h-[26px] shrink-0 flex flex-row border-b border-line-faint";
            page.view("names", class, |page| {
                day_names(from, 7, page, |_| (String::new(), String::new()));
            });
            let props = [
                val("class", "relative w-full flex-1 min-h-0"),
                val("events", POINTER),
            ];
            page.put("view", "days", &props);
        });
    })
}

/// The height of a week in a small month
pub fn small_week(height: f64) -> f64 {
    ((height / 2.0 - NAMES) / 6.0).clamp(34.0, 44.0)
}

/// A month without the names of events, and below it those of the day that is chosen
fn small_month_frame(agenda: &Agenda) -> Part {
    let from = agenda.range().0;
    Part::new("view", "month", |id, page| {
        page.view(id, "absolute inset-0 flex flex-col", |page| {
            page.view("names", "w-full h-[26px] shrink-0 flex flex-row", |page| {
                day_names(from, 7, page, |_| (String::new(), String::new()));
            });
            let props = [
                val("class", "relative w-full shrink-0"),
                val("height", format!("{:.1}", small_week(agenda.space.1) * 6.0)),
                val("events", POINTER),
            ];
            page.put("view", "days", &props);
            let class = "w-full flex-1 min-h-0 border-t border-line-faint";
            page.scroll("on-day", class, "flex-col p-2 pb-safe-or-2", |page| {
                let day = byo_kit::formats::time(agenda.day, "%A, %-d %B");
                page.text(
                    "on-day-title",
                    &day,
                    "text-sm font-semibold text-fg-muted px-3 py-1.5",
                );
                let events = agenda.on_day();
                if events.is_empty() {
                    page.text(
                        "on-day-none",
                        tr!("No Events"),
                        "text-sm text-fg-faint px-3 py-2",
                    );
                }
                for (i, event) in events.iter().enumerate() {
                    let when = match event.is_bar() {
                        true => tr!("All day").to_owned(),
                        false => {
                            let time = |at| byo_kit::formats::time(at, "%H:%M");
                            format!("{} – {}", time(event.start), time(event.end))
                        }
                    };
                    event_row(agenda, &format!("at-day-{i}"), event, &when, page);
                }
            });
        });
    })
}

/// The weeks of a small month
fn small_month(agenda: &Agenda) -> Vec<Part> {
    let from = agenda.range().0;
    let height = small_week(agenda.space.1);
    let weeks = (0..6).map(|row| {
        Part::new("view", format!("week-{row}"), |id, page| {
            let props = [
                val(
                    "class",
                    "absolute left-0 w-full flex flex-row pointer-events-none",
                ),
                val("top", format!("{:.1}", f64::from(row) * height)),
                val("height", format!("{height:.1}")),
            ];
            page.put_with("view", id, &props, |page| {
                for i in 0..7 {
                    small_day(agenda, &format!("{id}-{i}"), plus(from, row * 7 + i), page);
                }
            });
        })
    });
    weeks.collect()
}

fn small_day(agenda: &Agenda, id: &str, day: Date, page: &mut Page) {
    let is_chosen = day == agenda.day;
    let (back, look) = match day == agenda.now.date() {
        true if is_chosen => ("bg-accent", "text-on-accent font-semibold"),
        true => ("", "text-accent font-semibold"),
        false if is_chosen => ("bg-control", "text-fg font-semibold"),
        false if day.month() == agenda.day.month() => ("", "text-fg"),
        false => ("", "text-fg-faint"),
    };
    let class = "flex-1 min-w-0 h-full flex flex-col items-center gap-0.5";
    page.view(id, class, |page| {
        let class =
            format!("h-7 w-7 shrink-0 rounded-full flex items-center justify-center {back}");
        page.view(&format!("{id}-b"), &class, |page| {
            let number = day.day().to_string();
            page.text(&format!("{id}-n"), &number, &format!("text-sm {look}"));
        });
        let events = layout::on_day(&agenda.events, day);
        page.view(&format!("{id}-dots"), "h-1 flex flex-row gap-0.5", |page| {
            for (n, event) in events.into_iter().take(DOTS).enumerate() {
                let color = agenda.calendar(&event.calendar);
                let props = [
                    val("class", "w-1 h-1 rounded-full"),
                    val(
                        "background-color",
                        color.map_or("#3478f6", |c| c.color.as_str()),
                    ),
                ];
                page.put("view", &format!("{id}-dot-{n}"), &props);
            }
        });
    });
}

/// The weeks of a month, each as one part
fn month(agenda: &Agenda) -> Vec<Part> {
    let from = agenda.range().0;
    let (width, (height, rows)) = (agenda.space.0, week_size(agenda.space.1));
    let events = dragged(agenda);
    let column = width / 7.0;
    let weeks = (0..6).map(|row| {
        let first = plus(from, row * 7);
        let (shown, more) = layout::week(&events, first, width, rows);
        Part::new("view", format!("week-{row}"), |id, page| {
            let line = if row < 5 {
                "border-b border-line-faint"
            } else {
                ""
            };
            let props = [
                val(
                    "class",
                    format!("absolute start-0 pointer-events-none {line}"),
                ),
                val("top", format!("{:.1}", f64::from(row) * height)),
                val("width", format!("{width:.1}")),
                val("height", format!("{height:.1}")),
            ];
            page.put_with("view", id, &props, |page| {
                for i in 0..7 {
                    let day = plus(first, i);
                    let is_other = day.month() != agenda.day.month();
                    let back = match (is_other, day == agenda.day) {
                        (_, true) => "bg-accent/8",
                        (true, _) => "bg-control/25",
                        _ => "",
                    };
                    let line = if i < 6 {
                        "border-e border-line-faint"
                    } else {
                        ""
                    };
                    let props = [
                        val(
                            "class",
                            format!(
                                "absolute top-0 h-full flex flex-col items-end p-1 {line} {back}"
                            ),
                        ),
                        val("start", format!("{:.1}", f64::from(i) * column)),
                        val("width", format!("{column:.1}")),
                    ];
                    let is_today = day == agenda.now.date();
                    page.put_with("view", &format!("{id}-{i}"), &props, |page| {
                        let back = if is_today { "bg-accent" } else { "" };
                        let class = format!(
                            "h-6 min-w-6 px-1 rounded-full flex items-center justify-center {back}"
                        );
                        page.view(&format!("{id}-{i}-b"), &class, |page| {
                            let look = match (is_today, is_other) {
                                (true, _) => "text-on-accent font-semibold",
                                (_, true) => "text-fg-faint",
                                _ => "text-fg",
                            };
                            let text = match day.day() {
                                1 => byo_kit::formats::time(day, "%-d %b"),
                                n => n.to_string(),
                            };
                            page.text(&format!("{id}-{i}-n"), &text, &format!("text-sm {look}"));
                        });
                    });
                    if more[i as usize] > 0 {
                        let props = [
                            val("class", "absolute px-1.5 flex items-center"),
                            val("start", format!("{:.1}", f64::from(i) * column)),
                            val("top", format!("{:.1}", NUMBER + (rows - 1) as f64 * LINE)),
                            val("height", format!("{LINE}")),
                        ];
                        page.put_with("view", &format!("{id}-{i}-m"), &props, |page| {
                            // Translators: Events of a day that there is no space for
                            let text = trn!("{count} more", "{count} more", more[i as usize]);
                            page.text(&format!("{id}-{i}-mt"), &text, "text-xs text-fg-muted");
                        });
                    }
                }
                for (n, one) in shown.iter().enumerate() {
                    draw_event(
                        agenda,
                        &format!("{id}-e{n}"),
                        &events[one.event],
                        one,
                        NUMBER,
                        true,
                        page,
                    );
                }
            });
        })
    });
    weeks.collect()
}

fn week_frame(agenda: &Agenda) -> Part {
    let (from, days) = (agenda.range().0, agenda.days());
    let today = agenda.now.date();
    let (_, rows) = layout::bars(&agenda.events, from, days, agenda.grid_width());
    Part::new("view", "week", |id, page| {
        page.view(id, "absolute inset-0 flex flex-col", |page| {
            // Days end where those below do, if there is a scroll bar next to them.
            let bar = agenda.bar_width();
            let end = if bar > 0.0 { format!("pe-[{bar:.1}px]") } else { String::new() };
            let class = format!("w-full h-9 shrink-0 flex flex-row ps-[{GUTTER}px] {end}");
            page.view("names", &class, |page| {
                day_names(from, days, page, |day| {
                    let look = match day == today {
                        true => "bg-accent|text-on-accent font-semibold",
                        false => "|text-fg",
                    };
                    (day.day().to_string(), look.to_owned())
                });
            });
            let height = (rows as f64 * LINE + 4.0).max(LINE);
            let class = format!("w-full shrink-0 flex flex-row border-b border-line-faint {end}");
            page.view("above-row", &class, |page| {
                let props = [
                    val("class", "shrink-0 flex items-center justify-end pe-2"),
                    val("width", format!("{GUTTER}")),
                ];
                page.put_with("view", "above-name", &props, |page| {
                    page.text("above-text", tr!("All day"), "text-[10px] text-fg-faint");
                });
                let props = [
                    val("class", "relative flex-1 min-w-0"),
                    val("height", format!("{height}")),
                    val("events", POINTER),
                ];
                page.put("view", "above", &props);
            });
            // The days are next to each other above it as well.
            let class = "w-full flex-1 min-h-0 flow-horizontal";
            let props = [val("class", class), val("events", "resize")];
            page.put_with("scroll-view", "hours", &props, |page| {
                let props = [
                    val("class", "relative w-full self-start shrink-0 flex flex-row"),
                    val("height", format!("{}", 24.0 * HOUR)),
                ];
                let around = "w-full self-start shrink-0 flex flex-col pb-safe";
                page.view("around-hours", around, |page| page.put_with("view", "all-hours", &props, |page| {
                    for hour in 1..24 {
                        let props = [
                            val("class", "absolute left-0 w-full flex flex-row items-center pointer-events-none h-4"),
                            val("top", format!("{}", f64::from(hour) * HOUR - 8.0)),
                        ];
                        page.put_with("view", &format!("hour-{hour}"), &props, |page| {
                            page.view(&format!("hour-{hour}-b"), "w-[52px] shrink-0 flex justify-end pe-2", |page| {
                                page.text(&format!("hour-{hour}-t"), &format!("{hour}:00"), "text-[10px] text-fg-faint");
                            });
                            page.view(&format!("hour-{hour}-l"), "flex-1 h-px bg-line-faint", |_| ());
                        });
                    }
                    let props = [
                        val("class", "absolute top-0 end-0 h-full"),
                        val("start", format!("{GUTTER}")),
                        val("events", POINTER),
                    ];
                    page.put("view", "grid", &props);
                }));
            });
        });
    })
}

/// What is above the hours
fn above(agenda: &Agenda) -> Vec<Part> {
    let (from, days) = (agenda.range().0, agenda.days());
    let events = dragged(agenda);
    let (shown, _) = layout::bars(&events, from, days, agenda.grid_width());
    let parts = shown.iter().enumerate().map(|(n, one)| {
        Part::new("view", format!("bar-{n}"), |id, page| {
            draw_event(agenda, id, &events[one.event], one, 0.0, true, page);
        })
    });
    parts.collect()
}

/// What is at an hour, in days next to each other
fn week(agenda: &Agenda) -> Vec<Part> {
    let (from, days) = (agenda.range().0, agenda.days());
    let width = agenda.grid_width();
    let column = width / f64::from(days);
    let events = dragged(agenda);
    let mut parts = vec![Part::new("view", "columns", |id, page| {
        page.view(id, "absolute inset-0 pointer-events-none", |page| {
            for i in 0..days {
                let is_weekend = plus(from, i).weekday().to_monday_zero_offset() > 4;
                let back = if is_weekend && days > 1 {
                    "bg-control/25"
                } else {
                    ""
                };
                let props = [
                    val(
                        "class",
                        format!("absolute top-0 h-full border-s border-line-faint {back}"),
                    ),
                    val("start", format!("{:.1}", f64::from(i) * column)),
                    val("width", format!("{column:.1}")),
                ];
                page.put("view", &format!("column-{i}"), &props);
            }
        });
    })];
    let shown = layout::hours(&events, from, days, width);
    parts.extend(shown.iter().enumerate().map(|(n, one)| {
        Part::new("view", format!("at-{n}"), |id, page| {
            draw_event(agenda, id, &events[one.event], one, 0.0, false, page);
        })
    }));
    let today = days_between(from, agenda.now.date());
    if (0..days).contains(&today) {
        let y = f64::from(minutes(agenda.now.date(), agenda.now)) / 60.0 * HOUR;
        parts.push(Part::new("view", "now", |id, page| {
            let props = [
                val(
                    "class",
                    "absolute h-2 flex flex-row items-center pointer-events-none",
                ),
                val("start", format!("{:.1}", f64::from(today) * column - 4.0)),
                val("top", format!("{:.1}", y - 4.0)),
                val("width", format!("{:.1}", column + 4.0)),
            ];
            page.put_with("view", id, &props, |page| {
                page.view("now-dot", "w-2 h-2 rounded-full bg-danger shrink-0", |_| ());
                page.view("now-line", "flex-1 h-px bg-danger", |_| ());
            });
        }));
    }
    parts
}

/// An event in a list, such as of those that were found
fn event_row(agenda: &Agenda, id: &str, event: &Event, when: &str, page: &mut Page) {
    let props = [
        val(
            "class",
            "w-full h-11 shrink-0 rounded-item px-3 flex flex-row items-center gap-3 hover:bg-hover",
        ),
        val("events", "click"),
    ];
    page.put_with("view", id, &props, |page| {
        let color = agenda
            .calendar(&event.calendar)
            .map_or("#3478f6", |c| c.color.as_str());
        let dot = [
            val("class", "w-2.5 h-2.5 rounded-full shrink-0"),
            val("background-color", color),
        ];
        page.put("view", &format!("{id}-d"), &dot);
        page.view(
            &format!("{id}-in"),
            "flex-1 min-w-0 flex flex-col",
            |page| {
                let class = "text-sm text-fg truncate max-w-full";
                page.text(&format!("{id}-t"), &event.title, class);
                if !event.place.is_empty() {
                    let class = "text-xs text-fg-muted truncate max-w-full";
                    page.text(&format!("{id}-p"), &event.place, class);
                }
            },
        );
        let class = "text-xs text-fg-muted shrink-0";
        page.text(&format!("{id}-w"), when, class);
    });
}

fn results(agenda: &Agenda) -> Part {
    Part::new("scroll-view", "results-scroll", |_, page| {
        let class = "flex-col p-2 pb-safe-or-2";
        page.scroll("results", "absolute inset-0", class, |page| {
            if agenda.results.is_empty() {
                page.text("no-results", tr!("No Results"), "text-sm text-fg-muted p-3");
            }
            for (i, event) in agenda.results.iter().enumerate() {
                let mut when = words::show_date(event.start.date());
                if !event.is_all_day {
                    when += &format!("  {}", byo_kit::formats::time(event.start, "%H:%M"));
                }
                event_row(agenda, &format!("result-{i}"), event, &when, page);
            }
        });
    })
}

fn menus(agenda: &Agenda) -> Vec<Part> {
    let mode = match agenda.mode {
        Mode::Day => "day",
        Mode::Week => "week",
        Mode::Month => "month",
    };
    byo_kit::menus::draw(byo_kit::here!(), &MENUS, |item| {
        let name = item.name;
        if matches!(name, "day" | "week" | "month") {
            item.choose(name == mode);
        }
        if matches!(name, "delete" | "share") && agenda.chosen.is_none() {
            item.props.push(flag("disabled"));
        }
    })
}
