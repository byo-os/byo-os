//! What the weather is like.

use std::collections::BTreeMap;

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::form;
use byo_kit::objects::text;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::tr;
use byo_kit::weather::{Day, SERVICE, Sun, Weather, degrees};
use byo_kit::widgets::{Answers, Ask, Config, Draw, Provider, Question, Size, Timeline};
use jiff::civil::DateTime;

use crate::look;

const APP: &str = "app:byo-forecast";

/// The place that someone has chosen only for this widget
const OTHER: &str = "other";

#[derive(Default)]
pub struct Forecast {
    out: Option<SharedOut>,
    /// The widgets that someone sees now, and of which places
    seen: BTreeMap<String, Vec<Prop>>,
}

/// Which place a widget shows, as the service wants to have it: nothing for the one in the menu bar
fn place_of(ask: &Ask, tree: &ObjectTree) -> Vec<Prop> {
    let get = |name| ask.config.or(name, "");
    let is_there = |id: &str| tree.get(&format!("weather:{id}")).is_some();
    match get("place") {
        // It may not have been chosen yet.
        OTHER if get("lat").is_empty() || get("lon").is_empty() => Vec::new(),
        OTHER => ["lat", "lon", "label"]
            .map(|name| val(name, get(name)))
            .into(),
        place if !place.is_empty() && is_there(place) => vec![val("place", place)],
        _ => Vec::new(),
    }
}

/// With as many digits as people want to read
fn short(degrees: &str) -> String {
    degrees
        .parse()
        .map_or(String::new(), |n: f64| format!("{n:.2}"))
}

/// The object that has the service keep the forecast for a widget up to date
fn viewer(id: &str) -> String {
    let id: String = id.chars().filter(char::is_ascii_alphanumeric).collect();
    format!("viewer-{id}")
}

/// What the sky looks like, from the names of an icon
fn sky(icon: &str) -> &'static str {
    let is = |words: &[&str]| words.iter().any(|w| icon.contains(w));
    match icon {
        _ if is(&["bolt", "storm"]) => "bg-linear-to-b from-[#3d3a63] to-[#7a6a94]",
        _ if is(&["snow", "sleet", "hail"]) => "bg-linear-to-b from-[#7f9cc4] to-[#c2d3e8]",
        _ if is(&["rain", "drizzle", "shower"]) => "bg-linear-to-b from-[#3f5873] to-[#6f92ad]",
        _ if is(&["moon", "night"]) => "bg-linear-to-b from-[#131a3a] to-[#3b4a86]",
        _ if is(&["fog", "haze", "smoke"]) => "bg-linear-to-b from-[#7b8794] to-[#b0b9c2]",
        _ if is(&["cloud.sun", "few-clouds"]) => "bg-linear-to-b from-[#3f8fe0] to-[#8cc0ef]",
        _ if is(&["cloud", "overcast"]) => "bg-linear-to-b from-[#5f7891] to-[#9db1c4]",
        _ => "bg-linear-to-b from-[#1f7be8] to-[#6fbcf7]",
    }
}

/// The same in one color, for icons on tiles
fn behind(icon: &str) -> &'static str {
    let upper = sky(icon).split_once("from-[").map_or("", |(_, rest)| rest);
    upper.split_once(']').map_or("", |(color, _)| color)
}

/// The weather as of an hour
struct Then<'a> {
    at: i64,
    temperature: i32,
    icon: &'a str,
    text: &'a str,
    /// The hours after it
    next: usize,
}

/// A time on the clock there, in seconds since 1970
fn second(weather: &Weather, time: DateTime) -> i64 {
    let zone = weather
        .zone
        .as_deref()
        .and_then(|z| jiff::tz::TimeZone::get(z).ok());
    let zone = zone.unwrap_or_else(jiff::tz::TimeZone::system);
    time.to_zoned(zone).map_or(0, |t| t.timestamp().as_second())
}

/// Now, and as the next hours will be, so that nobody has to be asked until then
fn times<'a>(ask: &Ask, weather: &'a Weather) -> Vec<Then<'a>> {
    let now = weather.now.as_ref().map(|n| Then {
        at: ask.now,
        temperature: n.temperature,
        icon: &n.icon,
        text: &n.text,
        next: 0,
    });
    let later = weather.hours.iter().enumerate().filter_map(|(i, hour)| {
        let at = second(weather, hour.time);
        (at > ask.now).then_some(Then {
            at,
            temperature: hour.temperature,
            icon: &hour.icon,
            text: &hour.text,
            next: i + 1,
        })
    });
    now.into_iter().chain(later.take(8)).collect()
}

fn hour(time: DateTime) -> String {
    let zoned = time.to_zoned(jiff::tz::TimeZone::system());
    let text = zoned.map(|t| look::format(&t, "%H:%M")).unwrap_or_default();
    // “15” or “3 PM”
    text.replace(":00", "")
}

/// From when the first hour is that is shown
fn first_hour(weather: &Weather, then: &Then) -> usize {
    let is_later = |h: &byo_kit::weather::Hour| second(weather, h.time) > then.at;
    match then.next {
        0 => weather.hours.iter().position(is_later).unwrap_or(0),
        next => next,
    }
}

fn head(page: &mut Page, weather: &Weather, then: &Then, is_wide: bool) {
    let today = weather.days.first();
    page.view(
        "head",
        "w-full shrink-0 flex-row items-start gap-2",
        |page| {
            page.view("place", "flex-1 min-w-0 flex-col", |page| {
                page.text(
                    "label",
                    &weather.label,
                    "w-full truncate text-xs font-semibold text-white",
                );
                page.text(
                    "temperature",
                    &degrees(then.temperature),
                    "text-4xl font-light leading-none text-white",
                );
            });
            if is_wide {
                page.view("words", "shrink-0 flex-col items-end gap-0.5", |page| {
                    page.symbol("icon", then.icon, 24, "");
                    page.text("text", then.text, "text-xs font-medium text-white");
                    if let Some(day) = today {
                        page.text("range", &range(day), "text-xs text-white/80");
                    }
                });
            }
        },
    );
}

fn range(day: &Day) -> String {
    format!("H:{} L:{}", degrees(day.high), degrees(day.low))
}

impl Forecast {
    /// Forecasts are only asked for while someone looks at one.
    fn watch(&mut self, id: &str, place: Option<Vec<Prop>>) {
        let Some(out) = &self.out else { return };
        if self.seen.get(id) == place.as_ref() {
            return;
        }
        match place {
            Some(place) => {
                out.page(|page| page.put("weather-viewer", &viewer(id), &place));
                self.seen.insert(id.to_owned(), place);
            }
            None => {
                out.page(|page| page.remove("weather-viewer", &viewer(id)));
                self.seen.remove(id);
            }
        }
    }

    fn now(page: &mut Page, weather: &Weather, then: &Then) {
        head(page, weather, then, false);
        look::space(page, "gap");
        page.symbol("icon", then.icon, 24, "");
        page.text(
            "text",
            then.text,
            "w-full mt-1 truncate text-xs font-semibold text-white",
        );
        if let Some(day) = weather.days.first() {
            page.text(
                "range",
                &range(day),
                "w-full truncate text-xs text-white/80",
            );
        }
    }

    fn hours(page: &mut Page, weather: &Weather, then: &Then) {
        page.view(
            "hours",
            "w-full shrink-0 flex-row justify-between",
            |page| {
                let first = first_hour(weather, then);
                for (i, one) in weather.hours.iter().skip(first).take(6).enumerate() {
                    page.view(
                        &format!("hour-{i}"),
                        "flex-col items-center gap-1",
                        |page| {
                            page.text(
                                &format!("hour-{i}-time"),
                                &hour(one.time),
                                "text-[10px] font-medium text-white/80",
                            );
                            page.symbol(&format!("hour-{i}-icon"), &one.icon, 18, "");
                            let temperature = degrees(one.temperature);
                            page.text(
                                &format!("hour-{i}-degrees"),
                                &temperature,
                                "text-xs font-semibold text-white",
                            );
                        },
                    );
                }
            },
        );
    }

    fn days(page: &mut Page, weather: &Weather) {
        let days = &weather.days[..weather.days.len().min(5)];
        let low = days.iter().map(|d| d.low).min().unwrap_or(0);
        let high = days.iter().map(|d| d.high).max().unwrap_or(1).max(low + 1);
        let share = |t: i32| f64::from(t - low) / f64::from(high - low) * 100.0;
        for (i, day) in days.iter().enumerate() {
            let id = format!("day-{i}");
            page.view(&id, "w-full flex-row items-center gap-2", |page| {
                let zoned = day.date.to_zoned(jiff::tz::TimeZone::system());
                let name = zoned.map(|d| look::format(&d, "%a")).unwrap_or_default();
                let name = if i == 0 { tr!("Today").to_owned() } else { name };
                page.text(&format!("{id}-name"), &name, "w-12 shrink-0 text-xs font-semibold text-white");
                page.symbol(&format!("{id}-icon"), &day.icon, 18, "");
                page.text(&format!("{id}-low"), &degrees(day.low), "w-8 shrink-0 text-right text-xs text-white/75");
                page.view(&format!("{id}-line"), "relative flex-1 h-1 rounded-full bg-black/20", |page| {
                    let (from, to) = (share(day.low), 100.0 - share(day.high));
                    let class = format!("absolute top-0 bottom-0 left-[{from:.0}%] right-[{to:.0}%] rounded-full bg-linear-to-r from-[#8fe3a5] to-[#ffb13d]");
                    page.view(&format!("{id}-range"), &class, |_| ());
                });
                page.text(&format!("{id}-high"), &degrees(day.high), "w-8 shrink-0 text-xs font-semibold text-white");
            });
        }
    }

    fn weather(ask: &Ask, weather: &Weather) -> Timeline {
        let mut all = Timeline::new();
        for then in times(ask, weather) {
            all = all.at(then.at, sky(then.icon), |page| {
                page.link("weather", APP, "w-full h-full flex-col", |page| {
                    match ask.size {
                        Size::Mini => page.view(
                            "mini",
                            "w-full h-full flex-row items-center gap-2",
                            |page| {
                                page.symbol("icon", then.icon, 28, "");
                                page.view("words", "flex-1 min-w-0 flex-col", |page| {
                                    page.text(
                                        "temperature",
                                        &degrees(then.temperature),
                                        "text-xl font-semibold leading-none text-white",
                                    );
                                    page.text(
                                        "text",
                                        then.text,
                                        "w-full truncate text-[10px] font-medium text-white/85",
                                    );
                                });
                            },
                        ),
                        Size::Small => Self::now(page, weather, &then),
                        Size::Medium => {
                            head(page, weather, &then, true);
                            look::space(page, "gap");
                            Self::hours(page, weather, &then);
                        }
                        Size::Large => {
                            head(page, weather, &then, true);
                            let line = "w-full h-px my-2.5 shrink-0 bg-white/25";
                            page.view("line", line, |_| ());
                            Self::hours(page, weather, &then);
                            page.view("line2", line, |_| ());
                            page.view("days", "w-full flex-1 flex-col justify-between", |page| {
                                Self::days(page, weather)
                            });
                        }
                    }
                });
            });
        }
        all.reload(ask.now + 3600)
    }

    /// Where the sun is between rising and setting
    fn sun(ask: &Ask, weather: &Weather) -> Timeline {
        let today = weather.days.first().map_or(Sun::Unknown, |d| d.sun);
        let (rise, set) = match today {
            Sun::Times(rise, set) => (rise, set),
            other => {
                let words = match other {
                    Sun::Up => tr!("The sun doesn’t set today"),
                    Sun::Down => tr!("The sun doesn’t rise today"),
                    _ => tr!("Nobody knows when the sun sets here"),
                };
                return look::nothing(ask.now, "sf:sun.horizon.fill fd:weather-clear", words, APP);
            }
        };
        let (from, to) = (second(weather, rise), second(weather, set));
        let show = |time: DateTime| {
            let zoned = time.to_zoned(jiff::tz::TimeZone::system());
            zoned.map(|t| look::format(&t, "%H:%M")).unwrap_or_default()
        };
        let mut all = Timeline::new();
        // The arc is drawn for every quarter of an hour.
        for i in 0..16 {
            let at = ask.now + i * 900;
            let share = (at - from) as f64 / (to - from).max(1) as f64;
            let is_day = (0.0..=1.0).contains(&share);
            let class = match is_day {
                true => "bg-linear-to-b from-[#f5a34b] to-[#e4577c]",
                false => "bg-linear-to-b from-[#1b2150] to-[#5a3f83]",
            };
            let (label, time) = match share {
                s if s < 0.0 => (tr!("Sunrise"), show(rise)),
                s if s > 1.0 => (tr!("Sunset was at"), show(set)),
                _ => (tr!("Sunset"), show(set)),
            };
            all = all.at(at, class, |page| {
                look::title(
                    page,
                    "sf:sun.horizon.fill fd:weather-clear",
                    label,
                    look::ON_COLOR,
                );
                page.text(
                    "time",
                    &time,
                    "text-2xl font-semibold leading-none text-white",
                );
                look::space(page, "gap");
                page.picture(
                    "arc",
                    &arc(share),
                    (ask.width - 28.0, (ask.width - 28.0) * 0.46),
                    "self-center",
                );
            });
        }
        all.reload(ask.now + 4 * 3600)
    }

    fn icon(ask: &Ask, weather: &Weather) -> Timeline {
        let mut all = Timeline::new();
        for then in times(ask, weather) {
            let class = format!("{} flex-col items-center justify-center", sky(then.icon));
            all = all.icon(then.at, then.icon, behind(then.icon), &class, |page| {
                page.symbol("icon", then.icon, 72, "");
                page.text(
                    "temperature",
                    &degrees(then.temperature),
                    "text-[32px] leading-none font-semibold text-white",
                );
            });
        }
        all.reload(ask.now + 3600)
    }
}

/// The way of the sun over the horizon, and where it is
fn arc(share: f64) -> String {
    let (width, height) = (114.0, 52.0);
    let point = |s: f64| {
        let x = 7.0 + s.clamp(0.0, 1.0) * (width - 14.0);
        let y = 42.0 - (s.clamp(0.0, 1.0) * std::f64::consts::PI).sin() * 34.0;
        (x, y)
    };
    let path = |to: f64| -> String {
        let points = (0..=30).map(|i| point(f64::from(i) / 30.0 * to));
        points
            .map(|(x, y)| format!("{x:.1},{y:.1}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let sun = (0.0..=1.0).contains(&share).then(|| {
        let (x, y) = point(share);
        format!(
            "<polyline points='{}' fill='none' stroke='#fff' stroke-width='2.5' stroke-linecap='round'/>\
             <circle cx='{x:.1}' cy='{y:.1}' r='7' fill='#fff' fill-opacity='.3'/><circle cx='{x:.1}' cy='{y:.1}' r='4.5' fill='#fff'/>",
            path(share)
        )
    });
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {width} {height}' width='{width}' height='{height}'>\
         <polyline points='{}' fill='none' stroke='#fff' stroke-opacity='.35' stroke-width='2.5' stroke-linecap='round'/>\
         <path d='M0 42H{width}' stroke='#fff' stroke-opacity='.5'/>{}</svg>",
        path(1.0),
        sun.unwrap_or_default()
    )
}

impl Provider for Forecast {
    fn start(&mut self, out: &SharedOut) {
        self.out = Some(out.clone());
        out.page(|page| page.put("widget-watcher", "watcher", &[]));
        out.batch(|em| em.observe_many(&["weather", "weather-place"]));
    }

    fn questions(&mut self, ask: &Ask, tree: &ObjectTree) -> Vec<Question> {
        let place = place_of(ask, tree);
        if !ask.is_icon {
            self.watch(&ask.id, ask.is_visible.then(|| place.clone()));
        }
        vec![Question::new("forecast", SERVICE, place)]
    }

    fn hear(&mut self, command: &Command, _: &SharedOut) -> bool {
        match command {
            Command::Event { kind, props, .. } if kind.as_str() == "disappear" => {
                let id = byo_kit::props::get(props, "id").unwrap_or_default();
                self.watch(&id.to_owned(), None);
                false
            }
            Command::Upsert { .. } | Command::Patch { .. } | Command::Destroy { .. } => true,
            _ => false,
        }
    }

    fn draw(&mut self, ask: &Ask, _: &ObjectTree, answers: &Answers) -> Timeline {
        let weather = Weather::read(answers.first().map_or(&[], |a| a));
        // Without any state, the service isn't there yet, such as right after the start.
        let again = match &*weather.state {
            "loading" | "" => 60,
            _ => 1800,
        };
        if ask.is_icon {
            return match weather.now {
                // The usual icon stays.
                None => Timeline::new().reload(ask.now + again),
                Some(_) => Self::icon(ask, &weather),
            };
        }
        if weather.now.is_none() {
            let words = match &*weather.state {
                "not-allowed" => tr!("Open Weather to turn on forecasts"),
                "loading" => tr!("Loading…"),
                "trouble" => tr!("The weather isn’t available"),
                _ => tr!("Add a place in Weather"),
            };
            let icon = "sf:cloud.sun.fill fd:weather-few-clouds";
            return look::nothing(ask.now, icon, words, APP).reload(ask.now + again);
        }
        match &*ask.kind {
            "sun" => Self::sun(ask, &weather),
            _ => Self::weather(ask, &weather),
        }
    }

    fn settings(&mut self, ask: &Ask, tree: &ObjectTree, page: &mut Page) {
        let mut all = vec![format!("={}", tr!("Same as in the Menu Bar"))];
        let places = tree.objects_of_type("weather-place").into_iter();
        all.extend(places.map(|p| {
            let label = byo_kit::plain::line(text(p, "label"), 80);
            format!("{}={label}", byo_kit::objects::local(&p.id))
        }));
        all.extend(["-".to_owned(), format!("{OTHER}={}", tr!("Other Location"))]);
        form::card("card", "", page, |page| {
            form::row("place-row", tr!("Location"), "", page, |page| {
                form::select_as_wide(
                    "place",
                    &all.join("\n"),
                    ask.config.or("place", ""),
                    "w-52",
                    page,
                );
            });
            let get = |name| ask.config.or(name, "");
            let mut row = vec![val("label", tr!("Other location"))];
            flag_if(&mut row, "hidden", get("place") != OTHER);
            page.put_with("form-row", "where-row", &row, |page| {
                let mut props = vec![
                    val("label", tr!("Location")),
                    val("placeholder", tr!("Choose…")),
                    val("class", "w-52"),
                ];
                if !get("lat").is_empty() {
                    let all = [("latitude", "lat"), ("longitude", "lon"), ("name", "label")];
                    props.extend(all.map(|(prop, key)| val(prop, get(key))));
                }
                page.put("location-well", "where", &props);
            });
        });
    }

    fn set(&mut self, config: &mut Config, id: &str, props: &[Prop]) -> bool {
        let get = |name| byo_kit::props::get(props, name).unwrap_or_default();
        match id {
            "place" => config.set("place", get("value")),
            "where" => {
                let (lat, lon) = (get("latitude"), get("longitude"));
                // What someone has chosen on the map may have no name.
                let at = format!("{}, {}", short(lat), short(lon));
                let names = [get("name"), get("address"), &at];
                let label = names.into_iter().find(|n| !n.trim().is_empty());
                config.set("lat", lat);
                config.set("lon", lon);
                config.set("label", label.unwrap_or_default());
            }
            _ => {}
        }
        // The other row comes or goes.
        true
    }
}
