//! What the window looks like.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if, shorten};
use byo_kit::props::get;
use byo_kit::weather::{Day, Hour, Now, Weather, degrees};
use byo_kit::{form, share, split};

use super::{APP, App, Spot, TEXT};
use crate::words;

/// A `navigation-view` has only one of its two parts below that.
pub const NARROW: f64 = 672.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 4] = [
    (
        "File",
        &[
            ("add", "Add Place", "Ctrl+N"),
            ("share", "Share…", ""),
            LINE,
            ("settings", "Settings…", "Ctrl+,"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("undo", "Undo", "Ctrl+Z"),
            ("redo", "Redo", "Ctrl+Shift+Z"),
            LINE,
            ("delete", "Remove Place", "Ctrl+Backspace"),
        ],
    ),
    ("Place", &PLACE),
    (
        "View",
        &[
            ("refresh", "Refresh", "Ctrl+R"),
            LINE,
            ("toolbar", "Customize Toolbar…", ""),
            ("full", "Full Screen", "Ctrl+Alt+F"),
        ],
    ),
];

const PLACE: [Item; 6] = [
    ("panel", "Show in Menu Bar", ""),
    ("rename", "Rename", ""),
    LINE,
    ("up", "Move Up", "Ctrl+Alt+Up"),
    ("down", "Move Down", "Ctrl+Alt+Down"),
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
    props: HashMap<&'static str, Vec<Prop>>,
    bar: Parts,
    sides: Parts,
    page: Parts,
    titles: Parts,
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Weather"),
        val("app-id", APP),
        val("width", "860"),
        val("height", "680"),
        val("min-width", "340"),
        val("min-height", "360"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let body = [
        val(
            "class",
            "w-full h-full flex-col skin-window-content rounded-concentric overflow-clip",
        ),
        val("events", "keydown,resize"),
        flag("focusable"),
    ];
    let rest = [
        val("class", "w-full flex-1 min-h-0 flex-col"),
        // The toolbar is below the buttons of the window already.
        val("safe-area", "0 inherit inherit"),
        val("safe-corners", "0 0 inherit inherit"),
    ];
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
    let class = "w-full h-full flex-col bg-raised rounded-bl-concentric";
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
        Some(_) if app.is_adding => "Add Place".to_owned(),
        Some(place) => place,
        None => "Weather".to_owned(),
    }
}

fn navigation(app: Option<&App>) -> [Prop; 8] {
    let is_choosing = app.is_none_or(|a| a.is_choosing);
    [
        val("toolbar", "bar-top"),
        val("title", app.map_or("Weather".to_owned(), title)),
        val("sidebar-title", "Weather"),
        val("class", "w-full h-full"),
        val("showing", if is_choosing { "sidebar" } else { "content" }),
        val("name", APP),
        val("sidebar-width", "230"),
        flag("collapsible"),
    ]
}

impl Drawn {
    pub fn update(&mut self, app: &App, page: &mut Page) {
        self.patch("navigation-view", "nav", &navigation(Some(app)), page);
        self.bar.update_in("toolbar", "bar-top", toolbar(app), page);
        let at = app.at().filter(|_| !app.is_adding);
        let list = [
            val("count", app.places.len().to_string()),
            val("selected", at.map_or(String::new(), |i| i.to_string())),
        ];
        self.patch("source-list", "places", &list, page);
        let sides = app.places.iter().enumerate();
        let sides = sides.map(|(i, place)| side(app, i, place)).collect();
        self.sides.update_in("source-list", "places", sides, page);
        let can_pull = !app.is_adding && !app.places.is_empty() && can(app, "refresh");
        let pull = [("refreshes", can_pull), ("refreshing", app.is_refreshing)];
        let pull = pull.map(|(name, is_on)| match is_on {
            true => flag(name),
            false => Prop::remove(name),
        });
        self.patch("scroll-view", "sheet-scroll", &pull, page);
        self.page.update("all", content(app), page);
        self.titles.update_in("menu", "bar", titles(app), page);
    }

    fn patch(&mut self, kind: &str, id: &'static str, props: &[Prop], page: &mut Page) {
        if self.props.get(id).is_none_or(|old| old != props) {
            page.patch(kind, id, props);
            self.props.insert(id, props.to_vec());
        }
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
        button("add", ADD, "Add Place", app.is_adding),
        Part::new("toolbar-space", "space", |id, page| {
            page.put("toolbar-space", id, &[flag("flexible")]);
        }),
        button("refresh", REFRESH, "Refresh", false),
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
                        "absolute left-2 right-2 h-0.5 rounded-full bg-accent pointer-events-none {side}"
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
        return vec![nothing(PIN, "The weather service isn’t running", "", None)];
    }
    if app.is_adding || app.places.is_empty() {
        return adding(app);
    }
    let Some(weather) = app.weather() else {
        return vec![nothing(UNKNOWN, "Loading…", "", None)];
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

/// Something in the middle, with a button if there is something to do
fn nothing(name: &str, text: &str, more: &str, action: Option<(&str, &str)>) -> Part {
    Part::new("view", "nothing", |id, page| {
        let class = "w-full flex-1 flex-col items-center justify-center gap-3 p-6";
        page.view(id, class, |page| {
            icon("nothing-icon", name, "56", "opacity-50", page);
            page.text("nothing-text", text, "text-sm text-fg text-center");
            if !more.is_empty() {
                let class = "text-xs text-fg-muted text-center max-w-sm";
                page.text("nothing-more", more, class);
            }
            if let Some((id, label)) = action {
                button(id, label, "", "", page);
            }
        });
    })
}

/// There is no forecast for a place.
fn without(app: &App, weather: &Weather) -> Part {
    let trouble = words::trouble(&weather.trouble);
    match &*weather.state {
        "not-allowed" => {
            let more = "Forecasts come from an online server. You have to allow this first.";
            let action = Some(("do-allow", "Get Forecast…"));
            nothing(UNKNOWN, "No Forecast", more, action)
        }
        "trouble" => {
            let more = app.next_try(weather);
            let action = can(app, "refresh").then_some(("do-refresh-now", "Try Again"));
            let name = match &*weather.trouble {
                "offline" => OFFLINE,
                _ => UNKNOWN,
            };
            nothing(name, trouble, &more, action)
        }
        _ => nothing(UNKNOWN, "Loading forecast…", "", None),
    }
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
                    parts.extend(feels.map(|f| format!("Feels like {}", degrees(f))));
                    parts.extend(
                        today.map(|d| format!("Low {}, high {}", degrees(d.low), degrees(d.high))),
                    );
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
                Some(since) => format!("{trouble} This is the forecast from {since}."),
                None => trouble.to_owned(),
            };
            let action = can(app, "refresh").then_some(("do-refresh-now", "Try Again"));
            (OFFLINE, text, action)
        }
        "not-allowed" => {
            let text = "Forecast updates are turned off.".to_owned();
            (UNKNOWN, text, Some(("do-allow", "Allow…")))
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
        form::card(id, "Hourly forecast", page, |page| {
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
            (0, _) => ("Now".to_owned(), "font-semibold text-fg"),
            // Another day begins.
            (_, 0) => (
                hour.time.strftime("%a").to_string(),
                "font-semibold text-fg",
            ),
            _ => (
                hour.time
                    .strftime(&byo_kit::formats::shown("%H:%M"))
                    .to_string(),
                "text-fg-muted",
            ),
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
            rain => format!("{rain} {}", weather.rain_unit),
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
        form::card(id, "Daily forecast", page, |page| {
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
            rain => format!("{rain} {}", weather.rain_unit),
        };
        let class = "text-xs text-fg-muted w-16 shrink-0 whitespace-nowrap";
        page.text(&format!("day-{i}-rain"), &rain, class);
    }
    let class = "text-sm text-fg-muted w-10 shrink-0 text-right";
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
    let class = "text-sm text-fg w-10 shrink-0 text-right";
    page.text(&format!("day-{i}-high"), &degrees(day.high), class);
}

fn details(weather: &Weather, now: &Now) -> Part {
    let with = |value: &str, unit: &str| match value {
        "" => String::new(),
        value => format!("{value}{unit}"),
    };
    let mut rows = vec![
        (
            "Wind",
            "sf:wind fd:weather-windy",
            words::wind(now, &weather.wind_unit),
        ),
        (
            "Rain",
            "sf:umbrella fd:weather-showers",
            words::rain(now, &weather.rain_unit),
        ),
        (
            "Humidity",
            "sf:humidity fd:weather-fog",
            with(&now.humidity, " %"),
        ),
        (
            "Pressure",
            "sf:barometer fd:utilities-system-monitor",
            with(&now.pressure, " hPa"),
        ),
        (
            "Clear-sky UV index",
            "sf:sun.max fd:weather-clear",
            with(&now.uv, ""),
        ),
    ];
    rows.extend(weather.days.first().map(words::sun).unwrap_or_default());
    rows.retain(|(_, _, value)| !value.is_empty());
    Part::new("form-group", "details", |id, page| {
        form::card(id, "Current conditions", page, |page| {
            for (i, (label, name, value)) in rows.iter().enumerate() {
                let id = format!("detail-{i}");
                form::row_with_icon(&id, name, label, "", page, |page| {
                    let class = "text-sm text-fg-muted text-right";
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
        lines.push(format!(
            "As of {since}. Values are rounded and summarized by day."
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
                true => Some("Add a place to see its weather"),
                false => Some("Add a place").filter(|_| !app.is_narrow()),
            };
            if let Some(title) = title {
                page.text("add-title", title, "text-xl font-bold text-fg w-full");
            }
            let text = "Enter the name of a town and press Enter. Nothing is sent while you type.";
            page.text("add-text", text, "text-sm text-fg-muted w-full");
        });
    })];
    all.push(Part::new("view", "add-row", |id, page| {
        page.view(id, "w-full shrink-0 flex-row items-center gap-2", |page| {
            let props = [
                val("placeholder", "Lisbon"),
                val("aria-label", "Place"),
                val("spelling", "off"),
                val("events", "input,change"),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("text-field", &format!("find-{}", app.field), &props);
            button("do-find", "Search", "", "", page);
        });
    }));
    if !app.note.is_empty() {
        all.push(Part::new("text", "add-note", |id, page| {
            page.text(id, &app.note, "text-sm text-fg-muted w-full shrink-0");
        }));
    }
    if !app.found.is_empty() {
        all.push(Part::new("form-group", "found", |id, page| {
            form::card(id, "Results", page, |page| {
                for (i, found) in app.found.iter().enumerate() {
                    let detail = shorten(&found.detail, 60);
                    form::row(&format!("found-{i}"), &found.label, &detail, page, |page| {
                        button(&format!("found-{i}"), "Add", "", "sm", page);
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
    for (i, (name, label, keys)) in items.iter().enumerate() {
        if *name == "-" {
            let line = [val("type", "separator")];
            page.put("menu-item", &format!("line-{start}-{title}-{i}"), &line);
            continue;
        }
        let mut props = vec![val("label", *label)];
        props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
        // “Delete” would say less.
        props.extend(byo_kit::bar::standard(title, name).filter(|_| *name != "delete"));
        flag_if(&mut props, "disabled", !can(app, name));
        if *name == "panel" {
            props.push(val("type", "checkbox"));
            let is_on = app.at().is_some_and(|at| app.places[at].is_chosen);
            flag_if(&mut props, "checked", is_on);
        }
        page.put("menu-item", &format!("{start}-{name}"), &props);
    }
}

fn titles(app: &App) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, all)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &byo_kit::bar::title(title), |page| {
                items(app, "menu", title, all, page);
                if *title == "Place" {
                    places(app, page);
                }
            });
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
    let names = [("x", "client-x"), ("y", "client-y"), ("seat", "seat")];
    let at = names.iter();
    let at = at.filter_map(|(to, from)| Some(val(to, get(event, from)?)));
    let at: Vec<_> = at.collect();
    page.put_with("popup", "popup", &at, |page| {
        items(app, "pop", "place", &PLACE, page);
        items(app, "pop", "more", &[("delete", "Remove Place", "")], page);
    });
}

/// What is at the pointer while someone drags a place
pub fn dragged(id: &str, place: &Spot, seat: &str, page: &mut Page) {
    let mut props = vec![
        val("types", TEXT),
        val("actions", "move,copy"),
        val("x", "10"),
        val("y", "10"),
    ];
    props.extend((!seat.is_empty()).then(|| val("seat", seat)));
    page.put_with("drag", id, &props, |page| {
        let class = "flex-row items-center gap-2 px-2 py-1 rounded-lg bg-raised border \
                     border-line shadow-lg";
        page.view(&format!("{id}-box"), class, |page| {
            icon(&format!("{id}-icon"), PIN, "16", "", page);
            let class = "text-sm text-fg whitespace-nowrap";
            page.text(&format!("{id}-text"), &shorten(&place.label, 30), class);
        });
    });
}
