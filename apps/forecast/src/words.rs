//! Days, times and so on as people say them.

use byo_kit::dates::days_between;
use byo_kit::weather::{Day, Now, Sun, Weather, degrees};
use jiff::civil::{Date, DateTime};

pub fn day(date: Date, today: Date) -> String {
    match days_between(today, date) {
        0 => "Today".to_owned(),
        1 => "Tomorrow".to_owned(),
        // There can be the same day of the next week.
        ..=6 => date.strftime("%A").to_string(),
        _ => date
            .strftime(&byo_kit::formats::shown("%a, %-d %b"))
            .to_string(),
    }
}

/// When that was
pub fn since(then: DateTime, now: DateTime) -> String {
    let time = then.strftime(&byo_kit::formats::shown("%H:%M")).to_string();
    match days_between(then.date(), now.date()) {
        ..=0 => time,
        1 => format!("yesterday at {time}"),
        _ => then
            .strftime(&byo_kit::formats::shown("%-d %B at %H:%M"))
            .to_string(),
    }
}

/// Why there is nothing new
pub fn trouble(name: &str) -> &'static str {
    match name {
        "offline" => "The server can’t be reached.",
        "busy" => "The server is busy.",
        "refused" => "The server rejected the request.",
        "broken" => "The server sent an invalid response.",
        _ => "No new forecast is available.",
    }
}

/// Such as `15 km/h from SW, gusts of 33`
pub fn wind(now: &Now, unit: &str) -> String {
    let mut text = match &*now.wind {
        "" => return String::new(),
        "0" => "Calm".to_owned(),
        wind => format!("{wind} {unit}"),
    };
    if now.wind != "0" && !now.wind_from.is_empty() {
        text += &format!(" from {}", now.wind_from);
    }
    if !now.gust.is_empty() && now.gust != now.wind {
        text += &format!(", gusts of {}", now.gust);
    }
    text
}

pub fn rain(now: &Now, unit: &str) -> String {
    let amount = match &*now.rain {
        "" => String::new(),
        "0" => "None".to_owned(),
        rain => format!("{rain} {unit}"),
    };
    match (&*amount, &*now.chance) {
        (_, "") => amount,
        ("", chance) => format!("{chance} % likely"),
        (_, chance) => format!("{amount}, {chance} % likely"),
    }
}

/// What the sun does on a day, as labels with texts
pub fn sun(day: &Day) -> Vec<(&'static str, &'static str, String)> {
    const RISE: &str = "sf:sunrise fd:weather-clear";
    const SET: &str = "sf:sunset fd:weather-clear-night";
    let time = |time: DateTime| time.strftime(&byo_kit::formats::shown("%H:%M")).to_string();
    match day.sun {
        Sun::Times(rise, set) => vec![("Sunrise", RISE, time(rise)), ("Sunset", SET, time(set))],
        Sun::Up => vec![("Sun", RISE, "Up all day".to_owned())],
        Sun::Down => vec![("Sun", SET, "Down all day".to_owned())],
        Sun::Unknown => Vec::new(),
    }
}

/// Whose times these are, if one could be wrong about that
pub fn zone(weather: &Weather) -> Option<String> {
    match &weather.zone {
        None => Some(format!(
            "Times are in this computer’s time zone, because the time zone of {} is unknown.",
            weather.label
        )),
        Some(_) if weather.is_other_time => Some(format!("Times are local to {}.", weather.label)),
        Some(_) => None,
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
        lines[0] += &format!(", {}", now.text.to_lowercase());
    }
    if let Some(day) = weather.days.first() {
        let (low, high) = (degrees(day.low), degrees(day.high));
        lines.push(format!("Today between {low} and {high}"));
    }
    if let Some(day) = weather.days.get(1) {
        let (low, high) = (degrees(day.low), degrees(day.high));
        let text = day.text.to_lowercase();
        lines.push(format!("Tomorrow between {low} and {high}, {text}"));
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
        assert_eq!(rain(&now, "mm"), "0.6 mm, 20 % likely");
        now.wind = "0".into();
        now.gust = String::new();
        assert_eq!(wind(&now, "km/h"), "Calm");
        assert_eq!(wind(&Now::default(), "km/h"), "");
    }
}
