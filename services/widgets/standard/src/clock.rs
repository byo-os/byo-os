//! Clocks, and how far the year is.

use byo::Prop;
use byo::tree::ObjectTree;
use byo_kit::form;
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::widgets::{Answers, Ask, Config, Draw, Provider, Size, Timeline};
use byo_kit::{tr, tr_later, tr_now, trn};
use jiff::civil::Date;

use crate::look;

pub struct Clock;

/// For the clock with several cities
const CITIES: [(&str, &str); 28] = [
    ("America/Anchorage", tr_later!("Anchorage")),
    ("America/Los_Angeles", tr_later!("Los Angeles")),
    ("America/Denver", tr_later!("Denver")),
    ("America/Mexico_City", tr_later!("Mexico City")),
    ("America/Chicago", tr_later!("Chicago")),
    ("America/New_York", tr_later!("New York")),
    ("America/Toronto", tr_later!("Toronto")),
    ("America/Sao_Paulo", tr_later!("São Paulo")),
    ("America/Argentina/Buenos_Aires", tr_later!("Buenos Aires")),
    ("Atlantic/Reykjavik", tr_later!("Reykjavík")),
    ("Europe/Lisbon", tr_later!("Lisbon")),
    ("Europe/London", tr_later!("London")),
    ("Africa/Lagos", tr_later!("Lagos")),
    ("Europe/Paris", tr_later!("Paris")),
    ("Europe/Berlin", tr_later!("Berlin")),
    ("Europe/Kyiv", tr_later!("Kyiv")),
    ("Africa/Cairo", tr_later!("Cairo")),
    ("Africa/Nairobi", tr_later!("Nairobi")),
    ("Europe/Istanbul", tr_later!("Istanbul")),
    ("Asia/Dubai", tr_later!("Dubai")),
    ("Asia/Kolkata", tr_later!("Delhi")),
    ("Asia/Dhaka", tr_later!("Dhaka")),
    ("Asia/Bangkok", tr_later!("Bangkok")),
    ("Asia/Shanghai", tr_later!("Shanghai")),
    ("Asia/Singapore", tr_later!("Singapore")),
    ("Asia/Seoul", tr_later!("Seoul")),
    ("Asia/Tokyo", tr_later!("Tokyo")),
    ("Australia/Sydney", tr_later!("Sydney")),
];

const FIRST: [&str; 4] = [
    "America/New_York",
    "Europe/London",
    "Asia/Kolkata",
    "Asia/Tokyo",
];

fn city(zone: &str) -> &str {
    let known = CITIES.iter().find(|(z, _)| *z == zone);
    known.map_or(zone, |(_, name)| tr_now!(name))
}

/// How a clock with hands looks
struct Face {
    plate: &'static str,
    edge: &'static str,
    mark: &'static str,
    number: &'static str,
    hand: &'static str,
}

const LIGHT: Face = Face {
    plate: "bg-linear-to-b from-[#ffffff] to-[#e8ebf2]",
    edge: "border-[#c9cedb]",
    mark: "bg-[#8b92a5]",
    number: "text-[#2a2f3c]",
    hand: "bg-[#2a2f3c]",
};

const DARK: Face = Face {
    plate: "bg-linear-to-b from-[#3a3f4f] to-[#171923]",
    edge: "border-[#555b70]",
    mark: "bg-[#8f97ad]",
    number: "text-[#eef1f8]",
    hand: "bg-[#f4f6fb]",
};

/// A clock with hands that is `side` pixels wide. All lengths follow it, so it can also be an icon.
fn face(page: &mut Page, side: f64, zone: &str, face: &Face, has_seconds: bool) {
    let px = |share: f64| format!("[{:.1}px]", side * share);
    let class = format!(
        "relative shrink-0 w-{0} h-{0} rounded-full border {1} {2} shadow-md",
        px(1.0),
        face.edge,
        face.plate
    );
    page.view("face", &class, |page| {
        for i in 0..12 {
            let is_quarter = i % 3 == 0;
            let (wide, high) = if is_quarter {
                (0.022, 0.065)
            } else {
                (0.012, 0.045)
            };
            let whole = format!("absolute inset-0 flex-col items-center rotate-{}", i * 30);
            page.view(&format!("mark-{i}"), &whole, |page| {
                let class = format!(
                    "mt-{} w-{} h-{} rounded-full {}",
                    px(0.045),
                    px(wide),
                    px(high),
                    face.mark
                );
                page.view(&format!("mark-{i}-line"), &class, |_| ());
            });
        }
        if side > 90.0 {
            for (i, (x, y)) in [
                ("12", (0.5, 0.2)),
                ("3", (0.8, 0.5)),
                ("6", (0.5, 0.8)),
                ("9", (0.2, 0.5)),
            ] {
                let class = format!(
                    "absolute left-{} top-{} w-{2} h-{2} flex-row items-center justify-center",
                    px(x - 0.1),
                    px(y - 0.1),
                    px(0.2)
                );
                page.view(&format!("number-{i}"), &class, |page| {
                    let class = format!(
                        "text-{} leading-none font-semibold {}",
                        px(0.105),
                        face.number
                    );
                    page.text(&format!("number-{i}-text"), i, &class);
                });
            }
        }
        // Each hand is in a view as large as the face, which turns around its middle.
        let mut hand = |name: &str, period: u32, length: f64, wide: f64, back: f64, color: &str| {
            let props = [
                val("period", period.to_string()),
                val("class", "absolute inset-0 flex-col items-center"),
            ];
            let mut props = props.to_vec();
            props.extend((!zone.is_empty()).then(|| val("zone", zone)));
            page.put_with("dial", &format!("hand-{name}"), &props, |page| {
                let class = format!(
                    "mt-{} w-{} h-{} rounded-full shadow-sm {color}",
                    px(0.5 - length),
                    px(wide),
                    px(length + back)
                );
                page.view(&format!("hand-{name}-line"), &class, |_| ());
            });
        };
        hand("hour", 43_200, 0.25, 0.044, 0.05, face.hand);
        hand("minute", 3_600, 0.37, 0.032, 0.05, face.hand);
        if has_seconds {
            hand("second", 60, 0.4, 0.014, 0.1, "bg-[#ff6a2b]");
        }
        let middle = "absolute inset-0 flex-row items-center justify-center";
        page.view("middle", middle, |page| {
            let class = format!("w-{0} h-{0} rounded-full bg-[#ff6a2b]", px(0.06));
            page.view("middle-dot", &class, |_| ());
        });
    });
}

/// The day that is counted down to, and its name
fn target(config: &Config, today: Date) -> (Date, String) {
    let chosen = config.get("date").and_then(|d| d.trim().parse().ok());
    let next_year = Date::new(today.year() + 1, 1, 1).unwrap_or(today);
    let title = config.or(
        "title",
        if chosen.is_some() {
            tr!("The Day")
        } else {
            tr!("New Year")
        },
    );
    (chosen.unwrap_or(next_year), title.to_owned())
}

fn days(from: Date, to: Date) -> i64 {
    from.until(to).map_or(0, |s| i64::from(s.get_days()))
}

impl Clock {
    fn analog(ask: &Ask) -> Timeline {
        let zone = ask.config.or("zone", "");
        let style = match ask.config.or("face", "light") {
            "dark" => &DARK,
            _ => &LIGHT,
        };
        let label = if zone.is_empty() { "" } else { city(zone) };
        let has_date = ask.is(Size::Large);
        let below = if has_date || !label.is_empty() {
            26.0
        } else {
            0.0
        };
        let side = ask.width.min(ask.height) - 20.0 - below;
        // It is the same for a whole day, as the hands go on by themselves.
        let day = ask.time().date();
        let mut all = Timeline::new();
        for i in 0..2 {
            let date = day.checked_add(jiff::Span::new().days(i)).unwrap_or(day);
            let at = if i == 0 {
                ask.now
            } else {
                look::midnight(date)
            };
            all = all.at(at, "p-2.5", |page| {
                page.view(
                    "middle-of-all",
                    "w-full h-full flex-col items-center justify-center gap-2",
                    |page| {
                        face(page, side, zone, style, true);
                        if has_date {
                            page.time("date", "%A, %-d %B", "text-sm font-medium text-fg");
                        } else if !label.is_empty() {
                            page.text("city", label, "text-xs font-medium text-fg-muted");
                        }
                    },
                );
            });
        }
        all.reload(ask.now + 86_400)
    }

    fn digital(ask: &Ask) -> Timeline {
        let has_seconds = ask.config.is("seconds", false);
        let (format, size) = match (ask.size, has_seconds) {
            (Size::Mini, false) => ("%H:%M", "text-3xl"),
            (Size::Mini, true) => ("%H:%M:%S", "text-2xl"),
            (_, false) => ("%H:%M", "text-6xl"),
            (_, true) => ("%H:%M:%S", "text-5xl"),
        };
        let class = "bg-linear-to-br from-[#4b5bf0] via-[#7a4cf0] to-[#d14ac9]";
        let all = Timeline::new().at(ask.now, class, |page| {
            page.view(
                "middle",
                "w-full h-full flex-col items-center justify-center",
                |page| {
                    let class = format!("{size} font-semibold leading-none text-white");
                    page.time("time", format, &class);
                    page.time(
                        "date",
                        "%A, %-d %B",
                        "mt-1 text-xs font-medium text-white/80",
                    );
                },
            );
        });
        all.reload(ask.now + 86_400)
    }

    fn world(ask: &Ask) -> Timeline {
        let count = if ask.is(Size::Small) { 2 } else { 4 };
        let side = if ask.is(Size::Small) { 46.0 } else { 54.0 };
        Timeline::new()
            .at(ask.now, "", |page| {
                let class = match ask.is(Size::Small) {
                    true => "w-full h-full flex-col justify-between",
                    false => "w-full h-full flex-row items-center justify-between",
                };
                page.view("cities", class, |page| {
                    for (i, usual) in FIRST.iter().enumerate().take(count) {
                        let zone = ask.config.or(&format!("zone{i}"), usual);
                        let class = match ask.is(Size::Small) {
                            true => "w-full flex-row items-center gap-2.5",
                            false => "flex-1 min-w-0 flex-col items-center gap-1.5",
                        };
                        page.view(&format!("city-{i}"), class, |page| {
                            small_face(page, i, side, zone);
                            let class = match ask.is(Size::Small) {
                                true => "flex-1 min-w-0 flex-col",
                                false => "w-full flex-col items-center",
                            };
                            page.view(&format!("city-{i}-words"), class, |page| {
                                page.text(
                                    &format!("city-{i}-name"),
                                    city(zone),
                                    "max-w-full truncate text-xs font-medium text-fg-muted",
                                );
                                let props = [val("format", "%H:%M"), val("zone", zone)];
                                page.time_with(
                                    &format!("city-{i}-time"),
                                    &props,
                                    "text-sm font-semibold text-fg",
                                );
                            });
                        });
                    }
                });
            })
            .reload(ask.now + 86_400)
    }

    fn year(ask: &Ask) -> Timeline {
        let today = ask.time().date();
        let first = Date::new(today.year(), 1, 1).unwrap_or(today);
        let all = i64::from(today.days_in_year());
        let class = "bg-linear-to-br from-[#0fa77c] to-[#0b5f6b]";
        let mut timeline = Timeline::new();
        for i in 0..3 {
            let day = today
                .checked_add(jiff::Span::new().days(i))
                .unwrap_or(today);
            if day.year() != today.year() {
                break;
            }
            let gone = days(first, day) + 1;
            let share = gone as f64 / all as f64;
            let at = if i == 0 { ask.now } else { look::midnight(day) };
            timeline = timeline.at(at, class, |page| {
                look::title(
                    page,
                    "sf:hourglass fd:chronometer",
                    &today.year().to_string(),
                    look::ON_COLOR_MUTED,
                );
                look::space(page, "gap");
                if ask.is(Size::Medium) {
                    look::space(page, "above");
                    // A dot for each week
                    let weeks = (all + 6) / 7;
                    for row in 0..3 {
                        page.view(
                            &format!("row-{row}"),
                            "w-full flex-row justify-between mb-1",
                            |page| {
                                for week in (row * weeks / 3)..((row + 1) * weeks / 3) {
                                    let color = if week * 7 < gone {
                                        "bg-white"
                                    } else {
                                        "bg-white/25"
                                    };
                                    let class = format!("w-2 h-2 rounded-full {color}");
                                    page.view(&format!("week-{week}"), &class, |_| ());
                                }
                            },
                        );
                    }
                }
                page.text(
                    "share",
                    &byo_kit::formats::percent((share * 100.0).floor() / 100.0),
                    &format!("{} {}", look::BIG, look::ON_COLOR),
                );
                let left = trn!("{count} day left", "{count} days left", all - gone);
                page.text("left", &left, "text-xs font-medium text-white/80");
            });
        }
        timeline
    }

    fn countdown(ask: &Ask) -> Timeline {
        let today = ask.time().date();
        let (day, title) = target(&ask.config, today);
        let class = match ask.config.or("color", "orange") {
            "blue" => "bg-linear-to-br from-[#36a7f5] to-[#2453d6]",
            "green" => "bg-linear-to-br from-[#4fcf70] to-[#0c8a5f]",
            "pink" => "bg-linear-to-br from-[#ff7ab0] to-[#c9307e]",
            _ => "bg-linear-to-br from-[#ffa53d] to-[#ec4b2c]",
        };
        let mut timeline = Timeline::new();
        for i in 0..7 {
            let now = today
                .checked_add(jiff::Span::new().days(i))
                .unwrap_or(today);
            let at = if i == 0 { ask.now } else { look::midnight(now) };
            let left = days(now, day);
            let (number, words) = match left {
                0 => ("🎉".to_owned(), tr!("is today").to_owned()),
                n if n < 0 => (
                    byo_kit::formats::number(-n as f64, 0),
                    tr!(
                        "{count, plural, one {day since} other {days since}}",
                        count = -n
                    ),
                ),
                n => (
                    byo_kit::formats::number(n as f64, 0),
                    tr!(
                        "{count, plural, one {day until} other {days until}}",
                        count = n
                    ),
                ),
            };
            timeline = timeline.at(at, class, |page| {
                page.view("middle", "w-full h-full flex-col justify-between", |page| {
                    page.text(
                        "number",
                        &number,
                        "text-5xl font-bold leading-none text-white",
                    );
                    page.view("words", "w-full flex-col", |page| {
                        let (first, second) = if left == 0 {
                            (&*title, &*words)
                        } else {
                            (&*words, &*title)
                        };
                        page.text(
                            "first",
                            first,
                            "w-full truncate text-xs font-medium text-white/80",
                        );
                        page.text(
                            "second",
                            second,
                            "w-full truncate text-sm font-semibold text-white",
                        );
                    });
                });
            });
        }
        timeline
    }

    /// The icon of other clocks, which shows the time
    fn icon() -> Timeline {
        let class =
            "bg-linear-to-b from-[#3f4556] to-[#15171f] flex-row items-center justify-center";
        Timeline::new().at(0, class, |page| face(page, 104.0, "", &LIGHT, true))
    }
}

/// One of several, without numbers. Those where it is night are dark.
fn small_face(page: &mut Page, i: usize, side: f64, zone: &str) {
    let hour = jiff::tz::TimeZone::get(zone).map(|z| jiff::Timestamp::now().to_zoned(z).hour());
    let is_day = hour.is_ok_and(|h| (6..18).contains(&h));
    let style = if is_day { &LIGHT } else { &DARK };
    let class = format!(
        "relative shrink-0 w-[{side}px] h-[{side}px] rounded-full border {} {} shadow-sm",
        style.edge, style.plate
    );
    page.view(&format!("face-{i}"), &class, |page| {
        for (name, period, length, wide) in
            [("hour", "43200", 0.24, 3.0), ("minute", "3600", 0.36, 2.0)]
        {
            let props = [
                val("period", period),
                val("zone", zone),
                val("class", "absolute inset-0 flex-col items-center"),
            ];
            page.put_with("dial", &format!("face-{i}-{name}"), &props, |page| {
                let class = format!(
                    "mt-[{:.1}px] w-[{wide}px] h-[{:.1}px] rounded-full {}",
                    side * (0.5 - length),
                    side * length + wide / 2.0,
                    style.hand
                );
                page.view(&format!("face-{i}-{name}-line"), &class, |_| ());
            });
        }
    });
}

fn zones(has_own: bool) -> String {
    let own = has_own.then(|| format!("={}", tr!("Local Time")));
    let all = CITIES
        .iter()
        .map(|(zone, name)| format!("{zone}={}", tr_now!(name)));
    own.into_iter().chain(all).collect::<Vec<_>>().join("\n")
}

impl Provider for Clock {
    fn draw(&mut self, ask: &Ask, _: &ObjectTree, _: &Answers) -> Timeline {
        match &*ask.kind {
            "digital" => Self::digital(ask),
            "world" => Self::world(ask),
            "year" => Self::year(ask),
            "countdown" => Self::countdown(ask),
            "icon" => Self::icon(),
            _ => Self::analog(ask),
        }
    }

    fn settings(&mut self, ask: &Ask, _: &ObjectTree, page: &mut Page) {
        let config = &ask.config;
        let wide = "w-44";
        form::card("clock-card", "", page, |page| match &*ask.kind {
            "digital" => form::row("seconds-row", tr!("Show seconds"), "", page, |page| {
                form::switch("seconds", config.is("seconds", false), page);
            }),
            "world" => {
                for (i, usual) in FIRST.iter().enumerate() {
                    let id = format!("zone{i}");
                    let label = tr!("City {number, number}", number = i + 1);
                    form::row(&format!("{id}-row"), &label, "", page, |page| {
                        form::select_as_wide(&id, &zones(false), config.or(&id, usual), wide, page);
                    });
                }
            }
            "countdown" => {
                form::row("title-row", tr!("Name"), "", page, |page| {
                    let props = [
                        val("value", config.or("title", "")),
                        val("placeholder", tr!("New Year")),
                        val("class", wide),
                    ];
                    page.put("text-field", "title", &props);
                });
                form::row(
                    "date-row",
                    tr!("Date"),
                    tr!("Such as 2027-06-21"),
                    page,
                    |page| {
                        let props = [
                            val("value", config.or("date", "")),
                            val("placeholder", "YYYY-MM-DD"),
                            val("class", wide),
                        ];
                        page.put("text-field", "date", &props);
                    },
                );
                form::row("color-row", tr!("Color"), "", page, |page| {
                    let all = byo_kit::out::options(&[
                        ("orange", tr!("Orange")),
                        ("blue", tr!("Blue")),
                        ("green", tr!("Green")),
                        ("pink", tr!("Pink")),
                    ]);
                    form::select_as_wide("color", &all, config.or("color", "orange"), wide, page);
                });
            }
            _ => {
                form::row("zone-row", tr!("City"), "", page, |page| {
                    form::select_as_wide("zone", &zones(true), config.or("zone", ""), wide, page);
                });
                form::row("face-row", tr!("Clock face"), "", page, |page| {
                    form::select_as_wide(
                        "face",
                        &byo_kit::out::options(&[("light", tr!("Light")), ("dark", tr!("Dark"))]),
                        config.or("face", "light"),
                        wide,
                        page,
                    );
                });
            }
        });
    }

    fn set(&mut self, config: &mut Config, id: &str, props: &[Prop]) -> bool {
        let value = ["value", "checked"]
            .into_iter()
            .find_map(|n| byo_kit::props::get(props, n));
        if let Some(value) = value {
            config.set(id, value);
        }
        false
    }
}
