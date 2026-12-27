//! What `byo-weather` answers to `?forecast`, for those that show it. See `WEATHER.md`.

use byo::Prop;
use jiff::civil::{Date, DateTime};

use crate::props::{get, has};

/// The object that is asked
pub const SERVICE: &str = "weather:all";

/// For a place, in the units that people want
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Weather {
    /// Such as `place-1`
    pub place: String,
    pub label: String,
    pub detail: String,
    /// `ok`, `old`, `loading`, `trouble` or `not-allowed`
    pub state: String,
    pub trouble: String,
    /// The time zone of the place, if anybody knows it. All times are in it, or in that of this computer.
    pub zone: Option<String>,
    /// The clocks there show something else than those here.
    pub is_other_time: bool,
    /// When somebody has asked successfully, and can again, on the clock of this computer
    pub checked: Option<DateTime>,
    pub next: Option<DateTime>,
    pub now: Option<Now>,
    pub hours: Vec<Hour>,
    pub days: Vec<Day>,
    pub temperature_unit: String,
    pub wind_unit: String,
    pub rain_unit: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Now {
    pub temperature: i32,
    /// Names for an `icon`
    pub icon: String,
    pub text: String,
    pub feels: Option<i32>,
    /// The rest is empty if nobody knows it.
    pub wind: String,
    pub wind_from: String,
    pub gust: String,
    pub humidity: String,
    pub pressure: String,
    pub uv: String,
    pub rain: String,
    /// That it rains, in percent
    pub chance: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hour {
    pub time: DateTime,
    pub temperature: i32,
    pub icon: String,
    pub text: String,
    pub rain: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Day {
    pub date: Date,
    pub low: i32,
    pub high: i32,
    pub icon: String,
    pub text: String,
    pub rain: String,
    pub wind: String,
    pub sun: Sun,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sun {
    Times(DateTime, DateTime),
    /// It doesn't set on that day.
    Up,
    /// It doesn't rise.
    Down,
    Unknown,
}

/// A temperature as people write it, with a real minus
pub fn degrees(temperature: i32) -> String {
    let sign = if temperature < 0 { "−" } else { "" };
    format!("{sign}{}°", temperature.unsigned_abs())
}

impl Weather {
    pub fn read(props: &[Prop]) -> Self {
        let text = |name| get(props, name).unwrap_or_default().to_owned();
        let time = |name| get(props, name).and_then(|t| t.parse().ok());
        // One line for each hour or day
        let column = |name: &str| -> Vec<&str> {
            let all = get(props, name).unwrap_or_default();
            all.split('\n').collect()
        };
        let mut weather = Self {
            place: text("place"),
            label: text("label"),
            detail: text("detail"),
            state: text("state"),
            trouble: text("trouble"),
            zone: get(props, "zone").map(str::to_owned),
            is_other_time: has(props, "other-time"),
            checked: time("checked"),
            next: time("next"),
            temperature_unit: text("temperature-unit"),
            wind_unit: text("wind-unit"),
            rain_unit: text("rain-unit"),
            ..Self::default()
        };
        let number = |name| get(props, name).and_then(|n| n.parse().ok());
        weather.now = number("temperature").map(|temperature| Now {
            temperature,
            icon: text("icon"),
            text: text("text"),
            feels: number("feels"),
            wind: text("wind"),
            wind_from: text("wind-from"),
            gust: text("gust"),
            humidity: text("humidity"),
            pressure: text("pressure"),
            uv: text("uv"),
            rain: text("rain"),
            chance: text("chance"),
        });

        let names = [
            "hours",
            "hour-temperatures",
            "hour-icons",
            "hour-texts",
            "hour-rains",
        ];
        let columns = names.map(column);
        let hours = (0..columns[0].len()).filter_map(|i| {
            let [time, temperature, icon, text, rain] = at(&columns, i);
            Some(Hour {
                time: time.parse().ok()?,
                temperature: temperature.parse().ok()?,
                icon: icon.to_owned(),
                text: text.to_owned(),
                rain: rain.to_owned(),
            })
        });
        weather.hours = hours.collect();

        let names = [
            "days",
            "day-lows",
            "day-highs",
            "day-icons",
            "day-texts",
            "day-rains",
            "day-winds",
            "sunrises",
            "sunsets",
        ];
        let columns = names.map(column);
        let days = (0..columns[0].len()).filter_map(|i| {
            let [date, low, high, icon, text, rain, wind, rise, set] = at(&columns, i);
            let sun = match (rise, rise.parse(), set.parse()) {
                ("up", ..) => Sun::Up,
                ("down", ..) => Sun::Down,
                (_, Ok(rise), Ok(set)) => Sun::Times(rise, set),
                _ => Sun::Unknown,
            };
            Some(Day {
                date: date.parse().ok()?,
                low: low.parse().ok()?,
                high: high.parse().ok()?,
                icon: icon.to_owned(),
                text: text.to_owned(),
                rain: rain.to_owned(),
                wind: wind.to_owned(),
                sun,
            })
        });
        weather.days = days.collect();
        weather
    }
}

/// A row. What is missing is empty.
fn at<'a, const N: usize>(columns: &[Vec<&'a str>; N], row: usize) -> [&'a str; N] {
    std::array::from_fn(|i| columns[i].get(row).copied().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out::val;

    #[test]
    fn reading() {
        let props = [
            val("place", "place-1"),
            val("label", "Lisboa"),
            val("state", "ok"),
            val("zone", "Europe/Lisbon"),
            val("checked", "2026-06-10T13:05"),
            val("temperature", "-3"),
            val("text", "Clear"),
            val("hours", "2026-06-10T13:00\n2026-06-10T14:00\nnonsense"),
            val("hour-temperatures", "18\n19\n20"),
            val("hour-rains", "\n0.6\n"),
            val("days", "2026-06-10\n2026-06-11"),
            val("day-lows", "9\n-2"),
            val("day-highs", "19\n3"),
            val("sunrises", "2026-06-10T06:11\nup"),
            val("sunsets", "2026-06-10T21:01\nup"),
        ];
        let weather = Weather::read(&props);
        assert_eq!((&*weather.label, &*weather.state), ("Lisboa", "ok"));
        assert!(weather.checked.is_some() && weather.next.is_none());
        let now = weather.now.unwrap();
        assert_eq!((now.temperature, now.feels), (-3, None));
        assert_eq!(weather.hours.len(), 2);
        assert_eq!(
            (&*weather.hours[0].rain, &*weather.hours[1].rain),
            ("", "0.6")
        );
        assert_eq!((weather.days[1].low, weather.days[1].sun), (-2, Sun::Up));
        assert!(matches!(weather.days[0].sun, Sun::Times(..)));
        assert_eq!(Weather::read(&[]), Weather::default());
        assert_eq!([18, 0, -3].map(degrees), ["18°", "0°", "−3°"]);
    }
}
