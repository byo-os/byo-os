//! What the weather will be like, wherever that comes from, and which hours and days it has.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};

/// At a moment, in °C, m/s, hPa, % and mm. What isn't there wasn't said.
#[derive(Debug, Clone, PartialEq)]
pub struct Moment {
    pub time: Timestamp,
    pub temperature: f64,
    /// What it feels like, with the wind and so on
    pub feels: Option<f64>,
    pub wind: Option<f64>,
    pub gust: Option<f64>,
    /// Where it comes from, in degrees
    pub wind_from: Option<f64>,
    pub humidity: Option<f64>,
    pub pressure: Option<f64>,
    pub uv: Option<f64>,
    /// What is between this and an hour later
    pub hour: Option<Period>,
    /// The same for six hours
    pub six: Option<Period>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Period {
    /// As in `symbols.rs`
    pub symbol: String,
    pub rain: Option<f64>,
    /// The chance of that
    pub chance: Option<f64>,
    pub low: Option<f64>,
    pub high: Option<f64>,
}

/// Sorted by time
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Forecast(pub Vec<Moment>);

#[derive(Debug, Clone, PartialEq)]
pub struct Day {
    pub date: Date,
    pub low: f64,
    pub high: f64,
    pub symbol: String,
    pub rain: Option<f64>,
    pub wind: Option<f64>,
}

/// How long something is about what comes after it, in seconds
const HOUR: i64 = 3600;
const SIX: i64 = 6 * HOUR;

/// How many days are shown
const DAYS: usize = 10;

/// A day at the end of which less is known isn't shown.
const ENOUGH: i64 = 18 * HOUR;

impl Moment {
    /// How long it goes on, and what there is in that time
    pub fn period(&self) -> Option<(i64, &Period)> {
        let hour = self.hour.as_ref().map(|p| (HOUR, p));
        hour.or(self.six.as_ref().map(|p| (SIX, p)))
    }

    pub fn symbol(&self) -> &str {
        self.period().map_or("", |(_, p)| &p.symbol)
    }
}

/// How many seconds of a period are in a day
fn overlap(start: i64, length: i64, day: (i64, i64)) -> i64 {
    ((start + length).min(day.1) - start.max(day.0)).max(0)
}

impl Forecast {
    /// What counts now. An old forecast still knows that, but nothing if all of it is over.
    pub fn now(&self, now: Timestamp) -> Option<&Moment> {
        let at = self.0.iter().rposition(|m| m.time <= now);
        let Some(at) = at else {
            // The next full hour is close enough.
            let first = self.0.first()?;
            return (first.time.as_second() - now.as_second() <= HOUR).then_some(first);
        };
        let moment = &self.0[at];
        let length = moment.period().map_or(HOUR, |(length, _)| length);
        // It counts until the next one, or for as long as it says if it is the last.
        let next = self.0.get(at + 1).map(|m| m.time.as_second());
        let end = next.unwrap_or(moment.time.as_second() + length);
        (now.as_second() < end).then_some(moment)
    }

    /// From now on, for as many hours
    pub fn hours(&self, now: Timestamp, count: i64) -> Vec<&Moment> {
        let Some(first) = self.now(now) else {
            return Vec::new();
        };
        let end = now.as_second() + count * HOUR;
        let all = self.0.iter().filter(|m| m.time >= first.time);
        all.take_while(|m| m.time.as_second() < end).collect()
    }

    /// Days on the clock of that place. Of today, it is only what is left.
    pub fn days(&self, now: Timestamp, zone: &TimeZone) -> Vec<Day> {
        let today = now.to_zoned(zone.clone()).date();
        let dates = (0..DAYS as i64 + 1).map_while(|n| today.checked_add(n.days()).ok());
        let days = dates.filter_map(|date| self.day(date, date == today, zone));
        days.take(DAYS).collect()
    }

    fn day(&self, date: Date, is_today: bool, zone: &TimeZone) -> Option<Day> {
        let second = |date: Date| {
            let start = date.to_zoned(zone.clone()).ok()?;
            Some(start.timestamp().as_second())
        };
        // It has 23 or 25 hours twice a year.
        let day = (second(date)?, second(date.tomorrow().ok()?)?);
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut wind: Option<f64> = None;
        let mut rain: Option<f64> = None;
        let mut known = 0;
        // Each hour also says what is in the next six, which shouldn't count again.
        let mut until = i64::MIN;
        // The symbol that is closest to noon
        let mut best: Option<(i64, &str)> = None;
        for moment in &self.0 {
            let start = moment.time.as_second();
            let is_inside = day.0 <= start && start < day.1;
            if is_inside {
                low = low.min(moment.temperature);
                high = high.max(moment.temperature);
                wind = moment
                    .wind
                    .map(|w| wind.map_or(w, |old| old.max(w)))
                    .or(wind);
                let symbol = moment.six.as_ref().filter(|p| !p.symbol.is_empty());
                let symbol = symbol.map_or(moment.symbol(), |p| &p.symbol);
                let far = (start - (day.0 + day.1) / 2).abs();
                if !symbol.is_empty() && best.is_none_or(|(old, _)| far < old) {
                    best = Some((far, symbol));
                }
            }
            let Some((length, period)) = moment.period().filter(|_| start >= until) else {
                continue;
            };
            until = start + length;
            let part = overlap(start, length, day);
            known += part;
            if part > 0
                && let Some(amount) = period.rain
            {
                // Rain around midnight belongs to both days.
                let share = amount * part as f64 / length as f64;
                rain = Some(rain.unwrap_or(0.0) + share);
            }
            if part == length {
                low = period.low.map_or(low, |l| low.min(l));
                high = period.high.map_or(high, |h| high.max(h));
            }
        }
        let is_enough = known >= ENOUGH || is_today;
        (is_enough && low.is_finite()).then(|| Day {
            date,
            low,
            high,
            symbol: best.map_or(String::new(), |(_, s)| s.to_owned()),
            rain,
            wind,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn moment(text: &str, temperature: f64) -> Moment {
        Moment {
            time: time(text),
            temperature,
            feels: None,
            wind: Some(temperature / 2.0),
            gust: None,
            wind_from: None,
            humidity: None,
            pressure: None,
            uv: None,
            hour: None,
            six: None,
        }
    }

    fn rain(symbol: &str, rain: f64) -> Option<Period> {
        Some(Period {
            symbol: symbol.into(),
            rain: Some(rain),
            ..Period::default()
        })
    }

    #[test]
    fn days_end_at_midnight() {
        // Two hours before midnight there, and four after it
        let zone = TimeZone::fixed(jiff::tz::offset(2));
        let mut all = vec![moment("2026-06-10T20:00:00Z", 10.0)];
        all[0].six = rain("rain", 6.0);
        for (at, temperature, symbol) in [
            ("2026-06-11T02:00:00Z", 8.0, "fog"),
            ("2026-06-11T08:00:00Z", 20.0, "clearsky_day"),
            ("2026-06-11T14:00:00Z", 24.0, "cloudy"),
            ("2026-06-11T20:00:00Z", 12.0, "snow"),
        ] {
            let mut next = moment(at, temperature);
            next.six = rain(symbol, 0.0);
            all.push(next);
        }
        all[3].six.as_mut().unwrap().high = Some(26.0);
        // This one goes on after midnight, so its lowest can be of the next day.
        all[4].six.as_mut().unwrap().low = Some(1.0);
        let forecast = Forecast(all);
        let days = forecast.days(time("2026-06-10T20:30:00Z"), &zone);
        assert_eq!(days.len(), 2, "{days:?}");
        assert_eq!(days[0].date.to_string(), "2026-06-10");
        assert_eq!((days[0].low, days[0].high), (10.0, 10.0));
        assert_eq!(days[0].rain, Some(2.0));
        assert_eq!((days[1].low, days[1].high), (8.0, 26.0));
        assert_eq!(days[1].rain, Some(4.0));
        assert_eq!(days[1].symbol, "clearsky_day");
        assert_eq!(days[1].wind, Some(12.0));
        // The same in another zone
        let days = forecast.days(time("2026-06-10T20:30:00Z"), &TimeZone::UTC);
        assert_eq!((days[1].low, days[1].high), (8.0, 26.0));
        assert_eq!((days[0].rain, days[1].rain), (Some(4.0), Some(2.0)));
    }

    #[test]
    fn hours_and_now() {
        let mut all: Vec<_> = (0..5)
            .map(|h| moment(&format!("2026-06-10T1{h}:00:00Z"), f64::from(h)))
            .collect();
        for m in &mut all {
            m.hour = rain("rain", 1.0);
            m.six = rain("heavyrain", 6.0);
        }
        let forecast = Forecast(all);
        let now = |text| forecast.now(time(text)).map(|m| m.temperature);
        assert_eq!(now("2026-06-10T11:59:00Z"), Some(1.0));
        assert_eq!(now("2026-06-10T09:30:00Z"), Some(0.0));
        assert_eq!(now("2026-06-10T08:30:00Z"), None);
        assert_eq!(now("2026-06-10T15:00:00Z"), None);
        assert_eq!(forecast.hours(time("2026-06-10T11:20:00Z"), 2).len(), 3);
        // What the next six hours have isn't added to that of each hour.
        let days = forecast.days(time("2026-06-10T10:00:00Z"), &TimeZone::UTC);
        assert_eq!(days.len(), 1);
        assert_eq!(days[0].rain, Some(5.0));
    }
}
