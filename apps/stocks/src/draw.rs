//! What the window looks like.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if, shorten};
use byo_kit::props::get;
use byo_kit::{form, split};

use super::{APP, App, State, TEXT};
use crate::item::{Item, Kind, Quote, Range, percent};
use crate::plot::{self, Chart, Color, Pictures, Size};
use crate::sources::{Source, Trouble};
use crate::words;

/// A `navigation-view` has only one of its two parts below that.
pub const NARROW: f64 = 672.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Entry = (&'static str, &'static str, &'static str);
const LINE: Entry = ("-", "", "");
pub const MENUS: [(&str, &[Entry]); 4] = [
    (
        "File",
        &[
            ("add", "Add Symbol", "Ctrl+N"),
            ("new-list", "New List…", "Ctrl+Shift+N"),
            LINE,
            ("key", "Alpha Vantage Key…", ""),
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
            ("delete", "Remove Symbol", "Ctrl+Backspace"),
        ],
    ),
    ("List", &LIST),
    (
        "View",
        &[
            ("refresh", "Refresh", "Ctrl+R"),
            LINE,
            ("toolbar", "Customize Toolbar…", ""),
            ("full", "Enter Full Screen", "Ctrl+Alt+F"),
        ],
    ),
];

const LIST: [Entry; 6] = [
    ("rename", "Rename List…", ""),
    ("delete-list", "Delete List", ""),
    LINE,
    ("up", "Move Symbol Up", "Ctrl+Alt+Up"),
    ("down", "Move Symbol Down", "Ctrl+Alt+Down"),
    LINE,
];

/// The menu of the right button on one in the list
const SYMBOL: [Entry; 4] = [
    ("up", "Move Up", ""),
    ("down", "Move Down", ""),
    LINE,
    ("delete", "Remove Symbol", ""),
];

const ADD: &str = "sf:plus fd:list-add";
const REFRESH: &str = "sf:arrow.clockwise fd:view-refresh";
const OFFLINE: &str = "sf:wifi.slash fd:network-offline";
const CHART: &str = "sf:chart.line.uptrend.xyaxis fd:office-chart-line fd:utilities-system-monitor";
const KEY: &str = "sf:key fd:dialog-password";

/// The small charts at the side
const SMALL: Size = Size {
    width: 56.0,
    height: 24.0,
    scale: 2.0,
};

/// What the window got last, so that only what is different is sent
#[derive(Default)]
pub struct Drawn {
    props: HashMap<&'static str, Vec<Prop>>,
    bar: Parts,
    lists: Parts,
    sides: Parts,
    credits: Parts,
    page: Parts,
    titles: Parts,
    pub pictures: Pictures,
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Stocks"),
        val("app-id", APP),
        val("width", "940"),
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
                        page.view("all", "w-full max-w-3xl flex-col gap-5 flex-1", |_| ());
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
        page.view("side-top", "w-full shrink-0 flex-col px-sidebar", |_| ());
        let list = [
            val("count", "0"),
            val("class", "w-full flex-1 min-h-0"),
            flag("draggable"),
        ];
        page.put("source-list", "items", &list);
        page.view("side-end", "w-full shrink-0 flex-col px-sidebar", |_| ());
    });
}

/// What the page is called, if it isn't next to the sidebar
fn title(app: &App) -> &str {
    match app.item() {
        Some(_) if app.is_adding => "Add Symbol",
        Some(item) => &item.name,
        None => "Stocks",
    }
}

fn navigation(app: Option<&App>) -> [Prop; 8] {
    let is_choosing = app.is_none_or(|a| a.is_choosing);
    [
        val("toolbar", "bar-top"),
        val("title", app.map_or("Stocks", title)),
        val("sidebar-title", "Stocks"),
        val("class", "w-full h-full"),
        val("showing", if is_choosing { "sidebar" } else { "content" }),
        val("name", APP),
        val("sidebar-width", "280"),
        flag("collapsible"),
    ]
}

impl Drawn {
    pub fn update(&mut self, app: &App, page: &mut Page) {
        self.patch("navigation-view", "nav", &navigation(Some(app)), page);
        self.bar.update_in("toolbar", "bar-top", toolbar(app), page);
        let lists = lists(app).into_iter().collect();
        self.lists.update("side-top", lists, page);
        let at = app.at().filter(|_| !app.is_adding);
        let list = [
            val("count", app.lists.items().len().to_string()),
            val("selected", at.map_or(String::new(), |i| i.to_string())),
        ];
        self.patch("source-list", "items", &list, page);
        let mut sides = Vec::new();
        for (i, item) in app.lists.items().iter().enumerate() {
            sides.push(side(app, i, item, &mut self.pictures));
        }
        self.sides.update_in("source-list", "items", sides, page);
        let credits = credits(app).into_iter().collect();
        self.credits.update("side-end", credits, page);
        let can_pull = !app.is_adding && app.item().is_some() && can(app, "refresh");
        let pull = [("refreshes", can_pull), ("refreshing", app.is_refreshing)];
        let pull = pull.map(|(name, is_on)| match is_on {
            true => flag(name),
            false => Prop::remove(name),
        });
        self.patch("scroll-view", "sheet-scroll", &pull, page);
        let content = content(app, &mut self.pictures);
        self.page.update("all", content, page);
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
    let more = [("variant", variant), ("size", size)];
    let more = more.into_iter().filter(|(_, value)| !value.is_empty());
    props.extend(more.map(|(name, value)| val(name, value)));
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
        button("add", ADD, "Add Symbol", app.is_adding),
        Part::new("toolbar-space", "space", |id, page| {
            page.put("toolbar-space", id, &[flag("flexible")]);
        }),
        button("refresh", REFRESH, "Refresh", false),
    ];
    toggle.into_iter().chain(rest).collect()
}

// -- The sidebar ----------------------------------------------------------------

/// What chooses another list, if there are several
fn lists(app: &App) -> Option<Part> {
    if app.lists.count() < 2 {
        return None;
    }
    let names = app.lists.names().enumerate();
    let options: Vec<_> = names
        .map(|(i, name)| format!("{i}={}", shorten(name, 40)))
        .collect();
    let props = [
        val("options", options.join("\n")),
        val("value", app.lists.at().to_string()),
        val("aria-label", "List"),
        val("events", "change"),
        val("class", "w-full"),
    ];
    Some(Part::new("view", "lists", |id, page| {
        page.view(id, "w-full shrink-0 flex-col pt-2", |page| {
            page.put("select", "list", &props);
        });
    }))
}

/// Whoever the prices at the side are from has to be named there, too.
fn credits(app: &App) -> Option<Part> {
    let items = app.lists.items();
    let has = |kind: Kind| {
        let mut own = items.iter().filter(move |i| i.kind == kind);
        own.any(|i| app.quote(i).is_some())
    };
    let kinds = Kind::ALL.into_iter().filter(|k| has(*k));
    let names: Vec<_> = kinds.map(|k| crate::sources::of(k).credit()[0]).collect();
    (!names.is_empty()).then(|| {
        Part::new("view", "credits", |id, page| {
            let class = "w-full shrink-0 flex-col px-side-item pt-1 pb-safe-offset-2";
            page.view(id, class, |page| {
                for (i, name) in names.iter().enumerate() {
                    page.text(&format!("credits-{i}"), name, "text-xs text-fg-muted");
                }
            });
        })
    })
}

/// The colors for something that went up or down: in a chart, and for text
fn colors(app: &App, change: Option<f64>) -> (Color, &'static str) {
    let is_red_up = app.settings.get("gains") == "red";
    match change {
        Some(change) if change != 0.0 => match (change > 0.0) != is_red_up {
            true => (plot::GREEN, "text-success"),
            false => (plot::RED, "text-danger"),
        },
        _ => (plot::GRAY, "text-fg-muted"),
    }
}

fn side(app: &App, i: usize, item: &Item, pictures: &mut Pictures) -> Part {
    let line = match app.over {
        Some((at, false)) if at == i => Some("top-0"),
        Some((at, true)) if at == i => Some("bottom-0"),
        _ => None,
    };
    let is_selected = app.at() == Some(i) && !app.is_adding;
    let quote = app.quote(item);
    let (color, class) = colors(app, quote.as_ref().and_then(Quote::change));
    // It has to be readable on what is selected.
    let class = if is_selected { "text-fg" } else { class };
    let chart = quote.as_ref().map(|q| Chart {
        values: q.line.clone(),
        size: SMALL,
        color,
        has_grid: false,
    });
    let picture = chart.and_then(|c| pictures.put(&format!("side-{}", item.symbol), c, &app.out));
    Part::new("source-item", format!("item-{i}"), |id, page| {
        let props = [
            val("index", i.to_string()),
            val("label", &*item.short),
            val("detail", &*item.name),
        ];
        page.put_with("source-item", id, &props, |page| {
            if let Some(quote) = &quote {
                page.slot("end", |page| {
                    side_price(id, quote, picture, class, page);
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

fn side_price(id: &str, quote: &Quote, picture: Option<Prop>, class: &str, page: &mut Page) {
    let around = "flex-row items-center gap-2 shrink-0 pointer-events-none";
    page.view(&format!("{id}-end"), around, |page| {
        if let Some(picture) = picture {
            let props = [
                val("class", "shrink-0"),
                val("width", SMALL.width.to_string()),
                val("height", SMALL.height.to_string()),
                picture,
            ];
            page.put("view", &format!("{id}-chart"), &props);
        }
        page.view(&format!("{id}-prices"), "flex-col items-end", |page| {
            let price = quote.unit.show(quote.price);
            let look = "text-sm text-fg tabular-nums whitespace-nowrap";
            page.text(&format!("{id}-price"), &price, look);
            if let Some(percent) = quote.percent() {
                let class = format!("text-xs tabular-nums whitespace-nowrap {class}");
                page.text(&format!("{id}-change"), &words::percent(percent), &class);
            }
        });
    });
}

// -- The page -------------------------------------------------------------------

fn content(app: &App, pictures: &mut Pictures) -> Vec<Part> {
    let item = app.item().filter(|_| !app.is_adding);
    let Some(item) = item else {
        return adding(app);
    };
    let source = crate::sources::of(item.kind);
    let quote = app.quote(item);
    let mut all = vec![head(app, item, quote.as_ref())];
    let Some(quote) = quote else {
        all.push(without(app, source));
        return all;
    };
    all.extend(note(app, source));
    all.push(chart(app, source, &quote, pictures));
    all.push(details(&quote));
    all.push(credit(app, source, &quote));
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

fn no_key() -> Part {
    let text = "Add an Alpha Vantage key to see share prices";
    nothing(KEY, text, "", Some(("do-key", "Enter Key…")))
}

/// There are no prices for a symbol.
fn without(app: &App, source: &dyn Source) -> Part {
    match app.state(source) {
        State::NotAllowed => {
            let more = "Prices come from an online server. You have to allow this first.";
            nothing(CHART, "No Prices", more, Some(("do-allow", "Get Prices…")))
        }
        State::NoKey => no_key(),
        State::Trouble(trouble) => {
            let text = words::trouble(trouble, source.label());
            let (name, action) = match trouble {
                Trouble::Key => (KEY, Some(("do-key", "Change Key…"))),
                Trouble::Offline => (OFFLINE, Some(("do-refresh-now", "Try Again"))),
                _ => (CHART, None),
            };
            nothing(name, &text, &app.next_try(source), action)
        }
        State::Good => nothing(CHART, "Loading…", "", None),
    }
}

fn head(app: &App, item: &Item, quote: Option<&Quote>) -> Part {
    let change = quote.and_then(Quote::change);
    let (_, class) = colors(app, change);
    let arrow = match change {
        Some(change) if change > 0.0 => "sf:arrow.up fd:go-up",
        Some(change) if change < 0.0 => "sf:arrow.down fd:go-down",
        _ => "",
    };
    Part::new("view", "head", |id, page| {
        page.view(id, "w-full shrink-0 flex-col gap-2", |page| {
            page.view("head-names", "w-full flex-col", |page| {
                // The toolbar has the name if the others aren't next to it.
                if !app.is_narrow() {
                    let class = "text-xl font-bold text-fg truncate w-full";
                    page.text("head-name", &item.name, class);
                }
                let class = "text-sm text-fg-muted truncate w-full";
                page.text("head-symbol", &item.short, class);
            });
            let Some(quote) = quote else { return };
            let row = "w-full flex-row flex-wrap items-baseline gap-x-3";
            page.view("head-now", row, |page| {
                let price = quote.unit.show(quote.price);
                let look = "text-3xl text-fg tabular-nums whitespace-nowrap";
                page.text("head-price", &price, look);
                let Some(change) = quote.change_text() else {
                    return;
                };
                page.view("head-change", "flex-row items-center gap-1", |page| {
                    if !arrow.is_empty() {
                        icon("head-arrow", arrow, "14", class, page);
                    }
                    let class = format!("text-sm font-medium tabular-nums {class}");
                    page.text("head-by", &change, &class);
                    let class = "text-sm text-fg-muted whitespace-nowrap";
                    page.text("head-since", &quote.since, class);
                });
            });
        });
    })
}

/// Why this isn't the newest
fn note(app: &App, source: &dyn Source) -> Option<Part> {
    let (name, text, action) = match app.state(source) {
        State::NotAllowed => {
            let text = "Price updates are turned off.".to_owned();
            (CHART, text, Some(("do-allow", "Allow…")))
        }
        State::NoKey => {
            let text = "Price updates require an Alpha Vantage key.".to_owned();
            (KEY, text, Some(("do-key", "Enter Key…")))
        }
        State::Trouble(trouble) => {
            let text = words::trouble(trouble, source.label());
            let (name, action) = match trouble {
                Trouble::Key => (KEY, Some(("do-key", "Change Key…"))),
                Trouble::Offline => (OFFLINE, Some(("do-refresh-now", "Try Again"))),
                _ => (CHART, None),
            };
            let text = format!("{text} {}", app.next_try(source));
            (name, text.trim_end().to_owned(), action)
        }
        State::Good if !app.note.is_empty() => (REFRESH, app.note.clone(), None),
        State::Good => return None,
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

/// What the line above the chart says while the pointer is elsewhere
pub fn chart_text(app: &App) -> String {
    let (Some(first), Some(last)) = (app.points.first(), app.points.last()) else {
        return String::new();
    };
    let past = match app.range() {
        Range::Day => "past 24 hours".to_owned(),
        Range::Week => "past week".to_owned(),
        Range::Month => "past month".to_owned(),
        Range::Quarter => "past 3 months".to_owned(),
        Range::Year => "past year".to_owned(),
        Range::Five => "past 5 years".to_owned(),
        Range::All => {
            let start = words::moment(first.at, Range::All.days(), true, &app.zone);
            format!("since {start}")
        }
    };
    match percent(first.value, last.value) {
        Some(percent) => format!("{}, {past}", words::percent(percent)),
        None => String::new(),
    }
}

fn chart(app: &App, source: &dyn Source, quote: &Quote, pictures: &mut Pictures) -> Part {
    let values: Vec<_> = app.points.iter().map(|p| p.value).collect();
    let (low, high) = plot::bounds(&values);
    let change = match (values.first(), values.last()) {
        (Some(first), Some(last)) => Some(last - first),
        _ => None,
    };
    let has_line = values.len() > 1;
    let picture = app.plot.and_then(|size| {
        let chart = Chart {
            values,
            size,
            color: colors(app, change).0,
            has_grid: true,
        };
        pictures.put("chart", chart, &app.out)
    });
    let options = source.ranges().iter();
    let options: Vec<_> = options
        .map(|r| format!("{}={}", r.name(), r.label()))
        .collect();
    let ranges = [
        val("options", options.join("\n")),
        val("value", app.range().name()),
        val("size", "sm"),
        val("aria-label", "Time range"),
        val("events", "change"),
        val("class", "shrink-0"),
    ];
    let mut plot = vec![
        val("class", "relative flex-1 min-w-0 h-56"),
        val("events", "resize,pointermove,pointerleave"),
    ];
    plot.extend(picture);
    Part::new("view", "chart", |id, page| {
        page.view(id, "w-full shrink-0 flex-col gap-2", |page| {
            let class = "w-full flex-row flex-wrap items-center gap-x-3 gap-y-1";
            page.view("chart-top", class, |page| {
                page.put("segmented", "range", &ranges);
                let class = "text-sm text-fg-muted tabular-nums";
                page.text("chart-at", &chart_text(app), class);
            });
            page.view("chart-row", "w-full flex-row gap-2", |page| {
                page.put_with("view", "plot", &plot, |page| {
                    if !has_line {
                        let class = "absolute inset-0 flex-row items-center justify-center";
                        page.view("plot-nothing", class, |page| {
                            let text = match app.state(source) {
                                State::Good => "Loading…",
                                _ => "No Chart",
                            };
                            page.text("plot-text", text, "text-sm text-fg-muted");
                        });
                    }
                    let line = [
                        val(
                            "class",
                            "absolute top-0 bottom-0 w-px bg-line-strong pointer-events-none",
                        ),
                        flag("hidden"),
                    ];
                    page.put("view", "plot-line", &line);
                });
                // As high as the chart, so that each is next to its line
                let class = "w-20 h-56 shrink-0 flex-col justify-between";
                page.view("chart-prices", class, |page| {
                    if has_line {
                        for (i, value) in [high, (low + high) / 2.0, low].into_iter().enumerate() {
                            let class = "text-xs text-fg-muted tabular-nums whitespace-nowrap";
                            let price = quote.unit.show(value);
                            page.text(&format!("chart-price-{i}"), &price, class);
                        }
                    }
                });
            });
            if has_line {
                chart_times(app, page);
            }
        });
    })
}

fn chart_times(app: &App, page: &mut Page) {
    page.view("chart-times", "w-full flex-row gap-2", |page| {
        let class = "flex-1 min-w-0 flex-row justify-between";
        page.view("chart-ends", class, |page| {
            let ends = [app.points.first(), app.points.last()];
            for (i, point) in ends.into_iter().flatten().enumerate() {
                let class = "text-xs text-fg-muted whitespace-nowrap";
                page.text(&format!("chart-time-{i}"), &app.moment(point.at), class);
            }
        });
        page.view("chart-corner", "w-20 shrink-0", |_| ());
    });
}

fn details(quote: &Quote) -> Part {
    Part::new("form-group", "details", |id, page| {
        form::card(id, "Details", page, |page| {
            for (i, (label, value)) in quote.rows.iter().enumerate() {
                let id = format!("detail-{i}");
                form::row(&id, label, "", page, |page| {
                    let class = "text-sm text-fg-muted text-right tabular-nums";
                    page.text(&format!("{id}-value"), value, class);
                });
            }
        });
    })
}

/// Who it is from and how old it is
fn credit(app: &App, source: &dyn Source, quote: &Quote) -> Part {
    let mut lines = vec![format!("{}.", words::when(quote.when, app.now, &app.zone))];
    if source.kind() == Kind::Shares && app.range() > Range::Quarter {
        lines.push("This chart is adjusted for splits and dividends.".into());
    }
    lines.push("For information only, not for trading.".into());
    let label = source.credit()[0];
    Part::new("view", "credit", |id, page| {
        page.view(id, "w-full shrink-0 flex-col gap-1", |page| {
            // The name of the button begins a bit further in.
            page.view("credit-links", "w-full flex-row -mx-2", |page| {
                button("link-credit", label, "ghost", "sm", page);
            });
            let class = "text-xs text-fg-muted w-full";
            page.text("credit-text", &lines.join(" "), class);
        });
    })
}

// -- Adding ---------------------------------------------------------------------

fn adding(app: &App) -> Vec<Part> {
    let title = match app.lists.items().is_empty() {
        true => Some("Add a symbol to see its price"),
        // The toolbar has it otherwise.
        false => Some("Add a symbol").filter(|_| !app.is_narrow()),
    };
    let options: Vec<_> = Kind::ALL
        .iter()
        .map(|k| format!("{}={}", k.name(), k.label()))
        .collect();
    let kinds = [
        val("options", options.join("\n")),
        val("value", app.kind.name()),
        val("aria-label", "Kind"),
        val("events", "change"),
        val("class", "w-full max-w-md"),
    ];
    let needs_key = app.lacks_key(crate::sources::of(app.kind));
    let text = match app.kind {
        Kind::Currencies => "Enter a currency, or a pair such as USD/EUR.",
        _ => "Enter a name or symbol. Nothing is sent until you press Enter.",
    };
    let mut all = vec![Part::new("view", "add-head", |id, page| {
        page.view(id, "w-full shrink-0 flex-col gap-3", |page| {
            if let Some(title) = title {
                page.text("add-title", title, "text-xl font-bold text-fg w-full");
            }
            page.put("segmented", "kind", &kinds);
            if !needs_key {
                page.text("add-text", text, "text-sm text-fg-muted w-full");
            }
        });
    })];
    if needs_key {
        all.push(no_key());
        return all;
    }
    let hint = match app.kind {
        Kind::Shares => "IBM",
        Kind::Currencies => "USD/EUR",
        Kind::Crypto => "Bitcoin",
    };
    all.push(Part::new("view", "add-row", |id, page| {
        page.view(id, "w-full shrink-0 flex-row items-center gap-2", |page| {
            let props = [
                val("placeholder", hint),
                val("aria-label", "Name or symbol"),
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
        all.push(results(app));
    }
    all
}

fn results(app: &App) -> Part {
    Part::new("form-group", "found", |id, page| {
        form::card(id, "Results", page, |page| {
            for (i, found) in app.found.iter().enumerate() {
                let detail = shorten(&found.detail, 60);
                let name = shorten(&found.item.name, 60);
                form::row(&format!("found-{i}"), &name, &detail, page, |page| {
                    let is_there = app.lists.has(&found.item.id());
                    let label = if is_there { "Added" } else { "Add" };
                    let mut props = vec![
                        val("label", label),
                        val("size", "sm"),
                        val("class", "shrink-0"),
                    ];
                    flag_if(&mut props, "disabled", is_there);
                    page.put("button", &format!("found-{i}"), &props);
                });
            }
        });
    })
}

// -- Menus ----------------------------------------------------------------------

/// Whether something can be done now
pub fn can(app: &App, name: &str) -> bool {
    let at = app.at().filter(|_| !app.is_adding);
    match name {
        "undo" => app.lists.can(true),
        "redo" => app.lists.can(false),
        "refresh" => app
            .lists
            .items()
            .iter()
            .any(|i| app.can_ask(crate::sources::of(i.kind))),
        "allow" | "delete" => at.is_some(),
        "delete-list" => app.lists.count() > 1,
        "up" => at.is_some_and(|at| at > 0),
        "down" => at.is_some_and(|at| at + 1 < app.lists.items().len()),
        _ => true,
    }
}

/// `start` is in all IDs, as the same can be in several menus.
fn entries(app: &App, start: &str, title: &str, entries: &[Entry], page: &mut Page) {
    for (i, (name, label, keys)) in entries.iter().enumerate() {
        if *name == "-" {
            let line = [val("type", "separator")];
            page.put("menu-item", &format!("line-{start}-{title}-{i}"), &line);
            continue;
        }
        let label = match *name {
            "full" if app.is_full => "Exit Full Screen",
            _ => label,
        };
        let mut props = vec![val("label", label)];
        props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
        // “Delete” would say less.
        props.extend(byo_kit::bar::standard(title, name).filter(|_| *name != "delete"));
        flag_if(&mut props, "disabled", !can(app, name));
        page.put("menu-item", &format!("{start}-{name}"), &props);
    }
}

fn titles(app: &App) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, all)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &byo_kit::bar::title(title), |page| {
                entries(app, "menu", title, all, page);
                if *title == "List" {
                    for (i, name) in app.lists.names().enumerate() {
                        let mut props = vec![val("label", name), val("type", "radio")];
                        flag_if(&mut props, "checked", i == app.lists.at());
                        page.put("menu-item", &format!("menu-list-{i}"), &props);
                    }
                }
            });
        })
    });
    menus.collect()
}

pub fn symbol_menu(app: &App, event: &[Prop], page: &mut Page) {
    let names = [("x", "client-x"), ("y", "client-y"), ("seat", "seat")];
    let at = names.iter();
    let at = at.filter_map(|(to, from)| Some(val(to, get(event, from)?)));
    let at: Vec<_> = at.collect();
    page.put_with("popup", "popup", &at, |page| {
        entries(app, "pop", "symbol", &SYMBOL, page);
    });
}

/// What is at the pointer while someone drags a symbol
pub fn dragged(id: &str, item: &Item, seat: &str, page: &mut Page) {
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
            let class = "text-sm text-fg whitespace-nowrap";
            page.text(&format!("{id}-text"), &shorten(&item.short, 30), class);
        });
    });
}
