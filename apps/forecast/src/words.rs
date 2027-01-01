//! Days, times and so on as people say them.

use byo_kit::dates::days_between;
use byo_kit::weather::{Day, Now, Sun, Weather, degrees};
use byo_kit::{formats, tr, trc};
use jiff::civil::{Date, DateTime};

pub fn day(date: Date, today: Date) -> String {
    match days_between(today, date) {
        0 => tr!("Today").to_owned(),
        1 => tr!("Tomorrow").to_owned(),
        // There can be the same day of the next week.
        ..=6 => formats::time(date, "%A"),
        _ => formats::time(date, "%a, %-d %b"),
    }
}

/// When that was
pub fn since(then: DateTime, now: DateTime) -> String {
    let time = formats::time(then, "%H:%M");
    match days_between(then.date(), now.date()) {
        ..=0 => time,
        1 => tr!("yesterday at {time}", time),
        _ => formats::time(then, "%-d %B at %H:%M"),
    }
}

/// Why there is nothing new
pub fn trouble(name: &str) -> &'static str {
    match name {
        "offline" => tr!("The server can’t be reached."),
        "busy" => tr!("The server is busy."),
        "refused" => tr!("The server rejected the request."),
        "broken" => tr!("The server sent an invalid response."),
        _ => tr!("No new forecast is available."),
    }
}

/// A number of the service as people write it, such as `0,6` for `0.6`
fn number(text: &str) -> String {
    let digits = text.split_once('.').map_or(0, |(_, part)| part.len());
    let value = text.parse().ok();
    value.map_or_else(|| text.to_owned(), |v| formats::fixed(v, digits))
}

/// An amount with its unit, such as `0.6 mm`
pub fn amount(value: &str, unit: &str) -> String {
    let unit = match unit {
        "km/h" => tr!("km/h"),
        "mph" => tr!("mph"),
        "m/s" => tr!("m/s"),
        // Translators: Knots
        "kn" => tr!("kn"),
        "mm" => tr!("mm"),
        // Translators: Inches
        "in" => tr!("in"),
        "hPa" => tr!("hPa"),
        unit => unit,
    };
    format!("{} {unit}", number(value))
}

/// `20%` for `20`
pub fn percent(value: &str) -> String {
    let part = value.parse::<f64>();
    part.map_or_else(|_| value.to_owned(), |p| formats::percent(p / 100.0))
}

/// Where the wind comes from
fn direction(name: &str) -> &str {
    // Translators: These are directions, such as north.
    match name {
        "N" => trc!("direction", "N"),
        "NE" => trc!("direction", "NE"),
        "E" => trc!("direction", "E"),
        "SE" => trc!("direction", "SE"),
        "S" => trc!("direction", "S"),
        "SW" => trc!("direction", "SW"),
        "W" => trc!("direction", "W"),
        "NW" => trc!("direction", "NW"),
        name => name,
    }
}

/// Such as `15 km/h from SW, gusts of 33`
pub fn wind(now: &Now, unit: &str) -> String {
    let wind = match &*now.wind {
        "" => return String::new(),
        "0" => trc!("wind", "Calm").to_owned(),
        wind => amount(wind, unit),
    };
    let has_from = now.wind != "0" && !now.wind_from.is_empty();
    let has_gust = !now.gust.is_empty() && now.gust != now.wind;
    let (from, gust) = (direction(&now.wind_from), number(&now.gust));
    match (has_from, has_gust) {
        // Translators: {wind} is a speed, and {from} a direction such as SW.
        (true, true) => tr!("{wind} from {from}, gusts of {gust}", wind, from, gust),
        (true, false) => tr!("{wind} from {from}", wind, from),
        (false, true) => tr!("{wind}, gusts of {gust}", wind, gust),
        (false, false) => wind,
    }
}

pub fn rain(now: &Now, unit: &str) -> String {
    let amount = match &*now.rain {
        "" => String::new(),
        "0" => trc!("rain", "None").to_owned(),
        rain => amount(rain, unit),
    };
    let chance = percent(&now.chance);
    match (&*amount, &*now.chance) {
        (_, "") => amount,
        ("", _) => tr!("{chance} likely", chance),
        (_, _) => tr!("{amount}, {chance} likely", amount, chance),
    }
}

/// What the sun does on a day, as labels with texts
pub fn sun(day: &Day) -> Vec<(&'static str, &'static str, String)> {
    const RISE: &str = "sf:sunrise fd:weather-clear";
    const SET: &str = "sf:sunset fd:weather-clear-night";
    let time = |time: DateTime| formats::time(time, "%H:%M");
    match day.sun {
        Sun::Times(rise, set) => vec![
            (tr!("Sunrise"), RISE, time(rise)),
            (tr!("Sunset"), SET, time(set)),
        ],
        // Translators: The sun in the sky, not short for Sunday
        Sun::Up => vec![(tr!("Sun"), RISE, tr!("Up all day").to_owned())],
        // Translators: The sun in the sky, not short for Sunday
        Sun::Down => vec![(tr!("Sun"), SET, tr!("Down all day").to_owned())],
        Sun::Unknown => Vec::new(),
    }
}

/// Whose times these are, if one could be wrong about that
pub fn zone(weather: &Weather) -> Option<String> {
    match &weather.zone {
        None => Some(tr!(
            "Times are in this computer’s time zone, because the time zone of {place} is unknown.",
            place = weather.label
        )),
        Some(_) if weather.is_other_time => {
            Some(tr!("Times are local to {place}.", place = weather.label))
        }
        Some(_) => None,
    }
}

/// A text such as “Partly cloudy” for the middle of a sentence. In other languages, it may begin with a noun that has to stay large.
fn inside(text: &str) -> String {
    match &*byo_kit::language::main_part(&byo_kit::localized::code()) {
        "en" => text.to_lowercase(),
        _ => text.to_owned(),
    }
}

/// What people send to others
pub fn shared(weather: &Weather, credit: &str) -> Option<String> {
    let now = weather.now.as_ref()?;
    let mut lines = vec![format!(
        "{}: {}{}",
        weather.label,
        degrees(now.temperature),
        weather.temperature_unit.trim_start_matches('°')
    )];
    if !now.text.is_empty() {
        lines[0] += &format!(", {}", inside(&now.text));
    }
    if let Some(day) = weather.days.first() {
        let (low, high) = (degrees(day.low), degrees(day.high));
        lines.push(tr!("Today between {low} and {high}", low, high));
    }
    if let Some(day) = weather.days.get(1) {
        let (low, high) = (degrees(day.low), degrees(day.high));
        let text = inside(&day.text);
        lines.push(tr!(
            "Tomorrow between {low} and {high}, {text}",
            low,
            high,
            text
        ));
    }
    if !credit.is_empty() {
        lines.push(credit.to_owned());
    }
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_times() {
        let today = "2026-06-10".parse().unwrap();
        let of = |text: &str| day(text.parse().unwrap(), today);
        assert_eq!(of("2026-06-10"), "Today");
        assert_eq!(of("2026-06-11"), "Tomorrow");
        assert_eq!(of("2026-06-16"), "Tuesday");
        assert_eq!(of("2026-06-17"), "Wed, 17 Jun");
        let now = "2026-06-10T14:20".parse().unwrap();
        let of = |text: &str| since(text.parse().unwrap(), now);
        assert_eq!(of("2026-06-10T09:05"), "09:05");
        assert_eq!(of("2026-06-09T23:59"), "yesterday at 23:59");
        assert_eq!(of("2026-06-01T10:00"), "1 June at 10:00");
    }

    #[test]
    fn details() {
        let mut now = Now {
            wind: "15".into(),
            wind_from: "SW".into(),
            gust: "33".into(),
            rain: "0".into(),
            ..Now::default()
        };
        assert_eq!(wind(&now, "km/h"), "15 km/h from SW, gusts of 33");
        assert_eq!(rain(&now, "mm"), "None");
        now.chance = "20".into();
        now.rain = "0.6".into();
        assert_eq!(rain(&now, "mm"), "0.6 mm, 20% likely");
        now.wind = "0".into();
        now.gust = String::new();
        assert_eq!(wind(&now, "km/h"), "Calm");
        assert_eq!(wind(&Now::default(), "km/h"), "");
    }
}
