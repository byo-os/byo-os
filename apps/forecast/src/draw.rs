//! What the window looks like.

use byo::Prop;
use byo_kit::empty::Empty;
use byo_kit::formats;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if, shorten};
use byo_kit::weather::{Day, Hour, Now, Weather, degrees};
use byo_kit::{form, share, split};
use byo_kit::{tr, tr_later, trc, trc_later};

use super::{APP, App, Spot, TEXT};
use crate::words;

/// A `navigation-view` has only one of its two parts below that.
pub const NARROW: f64 = 672.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 4] = [
    (
        trc_later!("menu", "File"),
        &[
            ("add", tr_later!("Add Place"), "Ctrl+N"),
            ("share", tr_later!("Share…"), ""),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("undo", tr_later!("Undo"), "Ctrl+Z"),
            ("redo", tr_later!("Redo"), "Ctrl+Shift+Z"),
            LINE,
            ("delete", tr_later!("Remove Place"), "Ctrl+Backspace"),
        ],
    ),
    (trc_later!("menu", "Place"), &PLACE),
    (
        trc_later!("menu", "View"),
        &[
            ("refresh", tr_later!("Refresh"), "Ctrl+R"),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
            ("full", tr_later!("Full Screen"), "Ctrl+Alt+F"),
        ],
    ),
];

const PLACE: [Item; 6] = [
    ("panel", tr_later!("Show in Menu Bar"), ""),
    ("rename", tr_later!("Rename"), ""),
    LINE,
    ("up", tr_later!("Move Up"), "Ctrl+Alt+Up"),
    ("down", tr_later!("Move Down"), "Ctrl+Alt+Down"),
    LINE,
];

/// How many places have keys
pub const KEYS: usize = 9;

/// How many hours are shown next to each other
const HOURS: usize = 26;

const ADD: &str = "sf:plus fd:list-add";
const REFRESH: &str = "sf:arrow.clockwise fd:view-refresh";
const OFFLINE: &str = "sf:wifi.slash fd:network-offline";
const PIN: &str = "sf:mappin.and.ellipse fd:mark-location";
const UNKNOWN: &str = "sf:thermometer.medium fd:weather-none-available";

/// What the window got last, so that only what is different is sent
#[derive(Default)]
pub struct Drawn {
    sent: byo_kit::page::Sent,
    bar: Parts,
    sides: Parts,
    page: Parts,
    titles: Parts,
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Weather")),
        val("app-id", APP),
        val("width", "860"),
        val("height", "680"),
        val("min-width", "340"),
        val("min-height", "360"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let body = [
        val("class", byo_kit::page::WINDOW),
        val("events", "keydown,resize"),
        flag("focusable"),
    ];
    let rest = byo_kit::page::below_toolbar();
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class =
                "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.put_with("view", "rest", &rest, |page| {
                page.put_with("navigation-view", "nav", &navigation(None), |page| {
                    page.slot("sidebar", sidebar);
                    let class = "flex-col items-center px-5 pt-5 pb-safe-offset-5";
                    page.scroll("sheet", "w-full h-full", class, |page| {
                        // Lines that are too long are hard to follow.
                        page.view("all", "w-full max-w-2xl flex-col gap-5 flex-1", |_| ());
                    });
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

fn sidebar(page: &mut Page) {
    let class = "w-full h-full flex-col skin-sidebar-back rounded-es-concentric";
    page.view("side", class, |page| {
        let list = [
            val("count", "0"),
            val("class", "w-full flex-1 min-h-0"),
            flag("draggable"),
        ];
        page.put("source-list", "places", &list);
    });
}

/// What the page is called, if it isn't next to the sidebar
fn title(app: &App) -> String {
    let place = app.at().map(|at| app.places[at].label.clone());
    match place.filter(|_| app.is_there()) {
        Some(_) if app.is_adding => tr!("Add Place").to_owned(),
        Some(place) => place,
        None => tr!("Weather").to_owned(),
    }
}

fn navigation(app: Option<&App>) -> [Prop; 9] {
    let is_choosing = app.is_none_or(|a| a.is_choosing);
    [
        val("route", app.map_or_else(|| "/".into(), App::route)),
        val("toolbar", "bar-top"),
        val("title", app.map_or(tr!("Weather").to_owned(), title)),
        val("sidebar-title", tr!("Weather")),
        val("class", "w-full h-full"),
        val("showing", if is_choosing { "sidebar" } else { "content" }),
        val("name", APP),
        val("sidebar-width", "230"),
        flag("collapsible"),
    ]
}

impl Drawn {
    pub fn update(&mut self, app: &App, page: &mut Page) {
        self.sent
            .patch("navigation-view", "nav", &navigation(Some(app)), page);
        self.bar.update_in("toolbar", "bar-top", toolbar(app), page);
        let at = app.at().filter(|_| !app.is_adding);
        let list = [
            val("count", app.places.len().to_string()),
            val("selected", at.map_or(String::new(), |i| i.to_string())),
        ];
        self.sent.patch("source-list", "places", &list, page);
        let sides = app.places.iter().enumerate();
        let sides = sides.map(|(i, place)| side(app, i, place)).collect();
        self.sides.update_in("source-list", "places", sides, page);
        let can_pull = !app.is_adding && !app.places.is_empty() && can(app, "refresh");
        let pull = [("refreshes", can_pull), ("refreshing", app.is_refreshing)];
        let pull = pull.map(|(name, is_on)| match is_on {
            true => flag(name),
            false => Prop::remove(name),
        });
        self.sent.patch("scroll-view", "sheet-scroll", &pull, page);
        self.page.update("all", content(app), page);
        self.titles.update_in("menu", "bar", titles(app), page);
    }
}

fn icon(id: &str, name: &str, size: &str, class: &str, page: &mut Page) {
    let props = [val("name", name), val("size", size), val("class", class)];
    page.put("icon", id, &props);
}

/// `size` can be `sm`, or nothing.
fn button(id: &str, label: &str, variant: &str, size: &str, page: &mut Page) {
    let mut props = vec![val("label", label), val("class", "shrink-0")];
    if !variant.is_empty() {
        props.push(val("variant", variant));
    }
    if !size.is_empty() {
        props.push(val("size", size));
    }
    page.put("button", id, &props);
}

fn toolbar(app: &App) -> Vec<Part> {
    let button = |name: &'static str, icon: &str, label: &str, is_on: bool| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !can(app, name));
        flag_if(&mut props, "selected", is_on);
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    // In a narrow window, there is only the sidebar or the rest.
    let toggle = (!app.is_narrow()).then(|| split::toggle("nav"));
    let rest = [
        button("add", ADD, tr!("Add Place"), app.is_adding),
        Part::new("toolbar-space", "space", |id, page| {
            page.put("toolbar-space", id, &[flag("flexible")]);
        }),
        button("refresh", REFRESH, tr!("Refresh"), false),
        share::button("do-share", can(app, "share")),
    ];
    toggle.into_iter().chain(rest).collect()
}

fn side(app: &App, i: usize, place: &Spot) -> Part {
    let is_renamed = app.renaming.as_ref() == Some(&place.id);
    let line = match app.over {
        Some((at, false)) if at == i => Some("top-0"),
        Some((at, true)) if at == i => Some("bottom-0"),
        _ => None,
    };
    Part::new("source-item", format!("place-{i}"), |id, page| {
        let name = match &*place.icon {
            "" => PIN,
            icon => icon,
        };
        let mut props = vec![
            val("index", i.to_string()),
            val("label", &*place.label),
            val("icon", name),
        ];
        if !place.detail.is_empty() {
            props.push(val("detail", &*place.detail));
        }
        flag_if(&mut props, "editing", is_renamed);
        page.put_with("source-item", id, &props, |page| {
            if is_renamed {
                page.slot("label", |page| {
                    let props = [
                        val("value", &*place.label),
                        val("variant", "inline"),
                        val("spelling", "off"),
                        val("events", "change"),
                        val("class", "flex-1 min-w-0"),
                    ];
                    page.put("text-field", "place-name", &props);
                });
                return;
            }
            if let Some(temperature) = place.temperature {
                page.slot("end", |page| {
                    let class = "text-sm text-fg shrink-0 pointer-events-none";
                    page.text(&format!("{id}-now"), &degrees(temperature), class);
                });
            }
            let over = [
                val("class", "absolute inset-0"),
                val("events", "dragover,pointerdown"),
            ];
            page.put_with("view", &format!("{id}-in"), &over, |page| {
                if let Some(side) = line {
                    let class = format!(
                        "absolute start-2 end-2 h-0.5 rounded-full bg-accent pointer-events-none {side}"
                    );
                    page.view(&format!("{id}-line"), &class, |_| ());
                }
            });
        });
    })
}

// -- The page -------------------------------------------------------------------

fn content(app: &App) -> Vec<Part> {
    if !app.is_there() {
        return vec![
            Empty::new(tr!("The weather service isn’t running"))
                .icon(PIN)
                .part("nothing"),
        ];
    }
    if app.is_adding || app.places.is_empty() {
        return adding(app);
    }
    let Some(weather) = app.weather() else {
        return vec![Empty::line(tr!("Loading…")).icon(UNKNOWN).part("nothing")];
    };
    let Some(now) = &weather.now else {
        return vec![head(app, weather, None), without(app, weather)];
    };
    let mut all = vec![head(app, weather, Some(now))];
    all.extend(note(app, weather));
    if !weather.hours.is_empty() {
        all.push(hours(weather));
    }
    if !weather.days.is_empty() {
        all.push(days(app, weather));
    }
    all.push(details(weather, now));
    all.push(credit(app, weather));
    all
}

/// There is no forecast for a place.
fn without(app: &App, weather: &Weather) -> Part {
    let nothing = match &*weather.state {
        "not-allowed" => Empty::new(tr!("No Forecast"))
            .icon(UNKNOWN)
            .note(tr!(
                "Forecasts come from an online server. You have to allow this first."
            ))
            .button("do-allow", tr!("Get Forecast…"), "primary"),
        "trouble" => {
            let name = match &*weather.trouble {
                "offline" => OFFLINE,
                _ => UNKNOWN,
            };
            let nothing = Empty::new(words::trouble(&weather.trouble)).icon(name);
            let nothing = nothing.note(app.next_try(weather));
            match can(app, "refresh") {
                true => nothing.button("do-refresh-now", tr!("Try Again"), "primary"),
                false => nothing,
            }
        }
        _ => Empty::line(tr!("Loading forecast…")).icon(UNKNOWN),
    };
    nothing.part("nothing")
}

/// The place, and how it is there now
fn head(app: &App, weather: &Weather, now: Option<&Now>) -> Part {
    let today = weather.days.first();
    Part::new("view", "head", |id, page| {
        page.view(id, "w-full shrink-0 flex-col gap-3", |page| {
            page.view("head-names", "w-full flex-col", |page| {
                // The toolbar has the name if the places aren't next to it.
                if !app.is_narrow() {
                    let class = "text-xl font-bold text-fg truncate w-full";
                    page.text("head-name", &weather.label, class);
                }
                if !weather.detail.is_empty() {
                    let class = "text-sm text-fg-muted truncate w-full";
                    page.text("head-detail", &weather.detail, class);
                }
            });
            let Some(now) = now else { return };
            page.view("head-now", "w-full flex-row items-center gap-4", |page| {
                icon("head-icon", &now.icon, "64", "shrink-0", page);
                let temperature = degrees(now.temperature);
                page.text(
                    "head-temperature",
                    &temperature,
                    "text-4xl text-fg shrink-0",
                );
                page.view("head-words", "flex-1 min-w-0 flex-col", |page| {
                    if !now.text.is_empty() {
                        page.text("head-text", &now.text, "text-base text-fg");
                    }
                    let mut parts = Vec::new();
                    let feels = now.feels.filter(|f| *f != now.temperature);
                    parts.extend(
                        feels.map(|f| tr!("Feels like {temperature}", temperature = degrees(f))),
                    );
                    parts.extend(today.map(|d| {
                        tr!(
                            "Low {low}, high {high}",
                            low = degrees(d.low),
                            high = degrees(d.high)
                        )
                    }));
                    let more = parts.join("  ·  ");
                    page.text("head-more", &more, "text-sm text-fg-muted");
                });
            });
        });
    })
}

/// That this isn't the newest, and why
fn note(app: &App, weather: &Weather) -> Option<Part> {
    let (name, text, action) = match &*weather.state {
        "old" => {
            let trouble = words::trouble(&weather.trouble);
            let since = weather.checked.map(|t| words::since(t, app.now));
            let text = match since {
                Some(since) => tr!(
                    "{trouble} This is the forecast from {since}.",
                    trouble,
                    since
                ),
                None => trouble.to_owned(),
            };
            let action = can(app, "refresh").then_some(("do-refresh-now", tr!("Try Again")));
            (OFFLINE, text, action)
        }
        "not-allowed" => {
            let text = tr!("Forecast updates are turned off.").to_owned();
            (UNKNOWN, text, Some(("do-allow", tr!("Allow…"))))
        }
        _ if !app.note.is_empty() => (REFRESH, app.note.clone(), None),
        _ => return None,
    };
    Some(Part::new("view", "note", |id, page| {
        let class = "w-full shrink-0 flex-row items-center gap-2";
        page.view(id, class, |page| {
            icon("note-icon", name, "16", "shrink-0", page);
            page.text("note-text", &text, "text-sm text-fg-muted flex-1 min-w-0");
            if let Some((id, label)) = action {
                button(id, label, "", "sm", page);
            }
        });
    }))
}

fn hours(weather: &Weather) -> Part {
    let shown = &weather.hours[..weather.hours.len().min(HOURS)];
    Part::new("form-group", "hours", |id, page| {
        form::card(id, tr!("Hourly forecast"), page, |page| {
            form::plain_row("hours-row", page, |page| {
                let props = [
                    val("direction", "horizontal"),
                    val("class", "w-full flex-row"),
                    val("events", "none"),
                ];
                page.put_with("scroll-view", "hours-scroll", &props, |page| {
                    for (i, hour) in shown.iter().enumerate() {
                        one_hour(i, hour, weather, page);
                    }
                });
            });
        });
    })
}

fn one_hour(i: usize, hour: &Hour, weather: &Weather, page: &mut Page) {
    let class = "w-14 shrink-0 flex-col items-center gap-1 py-1";
    page.view(&format!("hour-{i}"), class, |page| {
        let (time, look) = match (i, hour.time.hour()) {
            (0, _) => (tr!("Now").to_owned(), "font-semibold text-fg"),
            // Another day begins.
            (_, 0) => (formats::time(hour.time, "%a"), "font-semibold text-fg"),
            _ => (formats::time(hour.time, "%H:%M"), "text-fg-muted"),
        };
        page.text(&format!("hour-{i}-time"), &time, &format!("text-xs {look}"));
        let props = [
            val("name", &*hour.icon),
            val("size", "28"),
            val("aria-label", &*hour.text),
        ];
        page.put("icon", &format!("hour-{i}-icon"), &props);
        let temperature = degrees(hour.temperature);
        page.text(&format!("hour-{i}-t"), &temperature, "text-sm text-fg");
        // The space stays if it is dry.
        let rain = match &*hour.rain {
            "" | "0" => " ".to_owned(),
            rain => words::amount(rain, &weather.rain_unit),
        };
        let class = "text-xs text-fg-muted whitespace-nowrap";
        page.text(&format!("hour-{i}-rain"), &rain, class);
    });
}

fn days(app: &App, weather: &Weather) -> Part {
    let today = app.today(weather);
    let low = weather.days.iter().map(|d| d.low).min().unwrap_or(0);
    let high = weather.days.iter().map(|d| d.high).max().unwrap_or(0);
    let is_narrow = app.is_narrow();
    Part::new("form-group", "days", |id, page| {
        form::card(id, tr!("Daily forecast"), page, |page| {
            for (i, day) in weather.days.iter().enumerate() {
                let label = words::day(day.date, today);
                form::plain_row(&format!("day-{i}"), page, |page| {
                    let class = "w-full flex-row items-center gap-2.5";
                    page.view(&format!("day-{i}-in"), class, |page| {
                        one_day(i, &label, day, (low, high), is_narrow, weather, page);
                    });
                });
            }
        });
    })
}

/// `all` is between which temperatures all days are.
fn one_day(
    i: usize,
    label: &str,
    day: &Day,
    all: (i32, i32),
    is_narrow: bool,
    weather: &Weather,
    page: &mut Page,
) {
    let class = "text-sm text-fg w-24 shrink-0 truncate";
    page.text(&format!("day-{i}-name"), label, class);
    let props = [
        val("name", &*day.icon),
        val("size", "24"),
        val("class", "shrink-0"),
        val("aria-label", &*day.text),
    ];
    page.put("icon", &format!("day-{i}-icon"), &props);
    if !is_narrow {
        let rain = match &*day.rain {
            "" | "0" => String::new(),
            rain => words::amount(rain, &weather.rain_unit),
        };
        let class = "text-xs text-fg-muted w-16 shrink-0 whitespace-nowrap";
        page.text(&format!("day-{i}-rain"), &rain, class);
    }
    let class = "text-sm text-fg-muted w-10 shrink-0 text-end";
    page.text(&format!("day-{i}-low"), &degrees(day.low), class);
    // Where it is between the lowest and the highest of all days
    let whole = f64::from((all.1 - all.0).max(1));
    let left = 100.0 * f64::from(day.low - all.0) / whole;
    let width = (100.0 * f64::from(day.high - day.low) / whole).max(3.0);
    let class = "relative flex-1 min-w-0 h-1 rounded-full bg-line overflow-clip";
    page.view(&format!("day-{i}-track"), class, |page| {
        let props = [
            val("class", "absolute top-0 h-1 rounded-full bg-accent"),
            val("left", format!("{:.1}%", left.min(97.0))),
            val("width", format!("{width:.1}%")),
        ];
        page.put("view", &format!("day-{i}-bar"), &props);
    });
    let class = "text-sm text-fg w-10 shrink-0 text-end";
    page.text(&format!("day-{i}-high"), &degrees(day.high), class);
}

fn details(weather: &Weather, now: &Now) -> Part {
    let with = |value: &str, show: fn(&str) -> String| match value {
        "" => String::new(),
        value => show(value),
    };
    let mut rows = vec![
        (
            tr!("Wind"),
            "sf:wind fd:weather-windy",
            words::wind(now, &weather.wind_unit),
        ),
        (
            trc!("amount", "Rain"),
            "sf:umbrella fd:weather-showers",
            words::rain(now, &weather.rain_unit),
        ),
        (
            tr!("Humidity"),
            "sf:humidity fd:weather-fog",
            with(&now.humidity, words::percent),
        ),
        (
            // Translators: The pressure of the air
            tr!("Pressure"),
            "sf:barometer fd:utilities-system-monitor",
            with(&now.pressure, |p| words::amount(p, "hPa")),
        ),
        (
            tr!("Clear-sky UV index"),
            "sf:sun.max fd:weather-clear",
            with(&now.uv, str::to_owned),
        ),
    ];
    rows.extend(weather.days.first().map(words::sun).unwrap_or_default());
    rows.retain(|(_, _, value)| !value.is_empty());
    Part::new("form-group", "details", |id, page| {
        form::card(id, tr!("Current conditions"), page, |page| {
            for (i, (label, name, value)) in rows.iter().enumerate() {
                let id = format!("detail-{i}");
                form::row_with_icon(&id, name, label, "", page, |page| {
                    let class = "text-sm text-fg-muted text-end";
                    page.text(&format!("{id}-value"), value, class);
                });
            }
        });
    })
}

/// Who it is from and how old it is, which the license and the terms want to be here
fn credit(app: &App, weather: &Weather) -> Part {
    let mut lines = Vec::new();
    if let Some(checked) = weather.checked {
        let since = words::since(checked, app.now);
        lines.push(tr!(
            "As of {since}. Values are rounded and summarized by day.",
            since
        ));
    }
    lines.extend(words::zone(weather));
    let lines = lines.join(" ");
    Part::new("view", "credit", |id, page| {
        page.view(id, "w-full shrink-0 flex-col gap-1", |page| {
            // The names of the buttons begin a bit further in.
            page.view("credit-links", "w-full flex-row flex-wrap -mx-2", |page| {
                button("link-credit", app.about("credit"), "ghost", "sm", page);
                button("link-license", app.about("license"), "ghost", "sm", page);
            });
            page.text("credit-text", &lines, "text-xs text-fg-muted w-full");
        });
    })
}

// -- Adding places --------------------------------------------------------------

fn adding(app: &App) -> Vec<Part> {
    let is_first = app.places.is_empty();
    let mut all = vec![Part::new("view", "add-head", |id, page| {
        page.view(id, "w-full shrink-0 flex-col gap-1", |page| {
            let title = match is_first {
                true => Some(tr!("Add a place to see its weather")),
                false => Some(tr!("Add a place")).filter(|_| !app.is_narrow()),
            };
            if let Some(title) = title {
                page.text("add-title", title, "text-xl font-bold text-fg w-full");
            }
            let text =
                tr!("Enter the name of a town and press Enter. Nothing is sent while you type.");
            page.text("add-text", text, "text-sm text-fg-muted w-full");
        });
    })];
    all.push(Part::new("view", "add-row", |id, page| {
        page.view(id, "w-full shrink-0 flex-row items-center gap-2", |page| {
            let props = [
                val("placeholder", tr!("Lisbon")),
                val("aria-label", tr!("Place")),
                val("spelling", "off"),
                val("events", "input,change"),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("text-field", &format!("find-{}", app.field), &props);
            button("do-find", trc!("button", "Search"), "", "", page);
        });
    }));
    if !app.note.is_empty() {
        all.push(Part::new("text", "add-note", |id, page| {
            page.text(id, &app.note, "text-sm text-fg-muted w-full shrink-0");
        }));
    }
    if !app.found.is_empty() {
        all.push(Part::new("form-group", "found", |id, page| {
            form::card(id, tr!("Results"), page, |page| {
                for (i, found) in app.found.iter().enumerate() {
                    let detail = shorten(&found.detail, 60);
                    form::row(&format!("found-{i}"), &found.label, &detail, page, |page| {
                        button(&format!("found-{i}"), tr!("Add"), "", "sm", page);
                    });
                }
            });
        }));
        all.push(Part::new("view", "found-credit", |id, page| {
            page.view(id, "w-full shrink-0 flex-row -mx-2", |page| {
                button(
                    "link-osm",
                    "© OpenStreetMap contributors",
                    "ghost",
                    "sm",
                    page,
                );
            });
        }));
    }
    all
}

// -- Menus ----------------------------------------------------------------------

/// Whether something can be done now
pub fn can(app: &App, name: &str) -> bool {
    let at = app.at().filter(|_| !app.is_adding);
    let weather = app.weather().filter(|_| !app.is_adding);
    match name {
        "add" | "undo" | "redo" => app.is_there(),
        "share" => weather.is_some_and(|w| w.now.is_some()),
        "refresh" => weather.is_some_and(|w| w.state != "not-allowed"),
        "allow" => weather.is_some(),
        "delete" | "rename" | "panel" => at.is_some(),
        "up" => at.is_some_and(|at| at > 0),
        "down" => at.is_some_and(|at| at + 1 < app.places.len()),
        _ => true,
    }
}

/// `start` is in all IDs, as the same can be in several menus.
fn items(app: &App, start: &str, title: &str, items: &[Item], page: &mut Page) {
    byo_kit::menus::items(byo_kit::here!(), page, start, title, items, |item| {
        item.disable(!can(app, item.name));
        match item.name {
            // “Delete” would say less.
            "delete" => item.standard = "",
            "panel" => item.check(app.at().is_some_and(|at| app.places[at].is_chosen)),
            _ => {}
        }
    });
}

fn titles(app: &App) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, all)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with(
                "menu-item",
                id,
                &byo_kit::bar::title(byo_kit::here!(), title),
                |page| {
                    items(app, "menu", title, all, page);
                    if *title == "Place" {
                        places(app, page);
                    }
                },
            );
        })
    });
    menus.collect()
}

/// To go to them
fn places(app: &App, page: &mut Page) {
    let here = app.at().filter(|_| !app.is_adding);
    for (i, place) in app.places.iter().enumerate() {
        let mut props = vec![val("label", &*place.label), val("type", "radio")];
        if i < KEYS {
            props.push(val("shortcut", format!("Ctrl+{}", i + 1)));
        }
        flag_if(&mut props, "checked", here == Some(i));
        page.put("menu-item", &format!("menu-go-{i}"), &props);
    }
}

/// The menu of the right button
pub fn place_menu(app: &App, event: &[Prop], page: &mut Page) {
    byo_kit::context::open_with("popup", event, page, |page| {
        items(app, "pop", "place", &PLACE, page);
        items(
            app,
            "pop",
            "more",
            &[("delete", tr!("Remove Place"), "")],
            page,
        );
    });
}

/// What is at the pointer while someone drags a place
pub fn dragged(id: &str, place: &Spot, seat: &str, page: &mut Page) {
    let badge = byo_kit::drags::Badge {
        types: TEXT,
        actions: "move,copy",
        icon: PIN,
        title: &place.label,
        more: Vec::new(),
    };
    badge.draw(id, seat, page);
}
