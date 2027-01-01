//! Who says what the weather will be like. There is only one now, but another one would only need this.
//!
//! Whoever adds one has to read its terms, and say in `WEATHER.md` how they are met.

use jiff::Timestamp;
use serde_json::Value;

use crate::forecast::{Forecast, Moment, Period};
use crate::place::At;
use byo_kit::tr;

pub trait Provider: Sync {
    /// What the setting calls it
    fn name(&self) -> &'static str;
    fn label(&self) -> &'static str;
    /// The computer that is asked, which people have to agree to
    fn host(&self) -> &'static str;
    /// It may send us to other computers whose names end like this.
    fn family(&self) -> &'static str;
    /// Who has to be named wherever the weather is shown, and pages about that and about the license
    fn credit(&self) -> [&'static str; 4];
    fn url(&self, at: At) -> String;
    fn read(&self, data: &[u8]) -> Option<Forecast>;
    /// How long to wait at least until asking for the same again, in seconds. What the server says
    /// counts as well.
    fn least(&self, at: At) -> i64;
}

/// The first one is that which is used if nobody has chosen another.
static ALL: [&dyn Provider; 1] = [&MetNorway];

pub fn find(name: &str) -> &'static dyn Provider {
    let found = ALL.iter().find(|p| p.name() == name);
    *found.unwrap_or(&ALL[0])
}

/// Locationforecast 2.0 of the Norwegian Meteorological Institute
struct MetNorway;

impl Provider for MetNorway {
    fn name(&self) -> &'static str {
        "met-norway"
    }

    fn label(&self) -> &'static str {
        "MET Norway"
    }

    fn host(&self) -> &'static str {
        "api.met.no"
    }

    fn family(&self) -> &'static str {
        "met.no"
    }

    fn credit(&self) -> [&'static str; 4] {
        [
            tr!("Weather data from MET Norway"),
            "https://www.met.no/en",
            "CC BY 4.0",
            "https://creativecommons.org/licenses/by/4.0/",
        ]
    }

    fn url(&self, at: At) -> String {
        let (lat, lon) = at.text();
        let host = self.host();
        format!("https://{host}/weatherapi/locationforecast/2.0/complete?lat={lat}&lon={lon}")
    }

    fn read(&self, data: &[u8]) -> Option<Forecast> {
        let all: Value = serde_json::from_slice(data).ok()?;
        let series = all["properties"]["timeseries"].as_array()?;
        let mut moments: Vec<_> = series.iter().filter_map(read_moment).collect();
        moments.sort_by_key(|m| m.time);
        (!moments.is_empty()).then_some(Forecast(moments))
    }

    /// The documentation says 30 minutes for the north, where there is something new every hour, and
    /// 3 hours for all others. It doesn't say where the north ends, so this is a bit less.
    fn least(&self, at: At) -> i64 {
        let is_north = (5500..=7200).contains(&at.lat) && (400..=2900).contains(&at.lon);
        // Those on the other side of the Baltic Sea, and around Saint Petersburg, aren't among them.
        let is_east = (at.lat < 5970 && at.lon >= 2090) || (at.lat < 6150 && at.lon >= 2780);
        if is_north && !is_east {
            30 * 60
        } else {
            3 * 3600
        }
    }
}

fn number(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| n.is_finite())
}

fn read_period(value: &Value) -> Option<Period> {
    let details = &value["details"];
    let period = Period {
        symbol: value["summary"]["symbol_code"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        rain: number(&details["precipitation_amount"]).filter(|r| *r >= 0.0),
        chance: number(&details["probability_of_precipitation"]),
        low: number(&details["air_temperature_min"]),
        high: number(&details["air_temperature_max"]),
    };
    // Some only have a probability.
    let says = !period.symbol.is_empty() || period.rain.is_some();
    says.then_some(period)
}

fn read_moment(value: &Value) -> Option<Moment> {
    let data = &value["data"];
    let now = &data["instant"]["details"];
    let of = |name: &str| number(&now[name]);
    Some(Moment {
        time: value["time"].as_str()?.parse::<Timestamp>().ok()?,
        temperature: of("air_temperature")?,
        feels: of("apparent_air_temperature"),
        wind: of("wind_speed"),
        gust: of("wind_speed_of_gust"),
        wind_from: of("wind_from_direction"),
        humidity: of("relative_humidity"),
        pressure: of("air_pressure_at_sea_level"),
        uv: of("ultraviolet_index_clear_sky"),
        hour: read_period(&data["next_1_hours"]),
        six: read_period(&data["next_6_hours"]),
    })
}

#[cfg(test)]
pub const EXAMPLE: &[u8] = include_bytes!("../tests/forecast.json");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading() {
        let met = find("met-norway");
        let forecast = met.read(EXAMPLE).unwrap();
        assert_eq!(forecast.0.len(), 9);
        let first = &forecast.0[0];
        assert_eq!(first.time.to_string(), "2026-06-10T12:00:00Z");
        assert_eq!((first.temperature, first.feels), (18.4, Some(17.2)));
        assert_eq!((first.wind, first.gust), (Some(4.2), Some(9.1)));
        assert_eq!(first.symbol(), "partlycloudy_day");
        let six = first.six.as_ref().unwrap();
        assert_eq!((six.low, six.high), (Some(14.1), Some(19.0)));
        // Later, there are only six hours, and nothing at all in the end.
        assert_eq!(forecast.0[3].symbol(), "cloudy");
        assert_eq!(forecast.0[8].period(), None);
        let days = forecast.days(first.time, &jiff::tz::TimeZone::UTC);
        assert_eq!(days.len(), 2);
        assert_eq!((days[1].low, days[1].high), (9.0, 23.4));
        assert_eq!(days[1].symbol, "clearsky_day");
        for wrong in [
            &b"<html>"[..],
            b"{}",
            br#"{"properties":{"timeseries":[]}}"#,
        ] {
            assert_eq!(met.read(wrong), None);
        }
    }

    #[test]
    fn asking() {
        let met = find("something else");
        let at = At::new(-3.456, 10.0).unwrap();
        assert_eq!(
            met.url(at),
            "https://api.met.no/weatherapi/locationforecast/2.0/complete?lat=-3.45&lon=10.00"
        );
        assert_eq!(met.least(at), 3 * 3600);
        assert_eq!(met.least(At::new(59.91, 10.75).unwrap()), 1800);
        // Tallinn and Saint Petersburg, across from Helsinki
        for (lat, lon, least) in [
            (60.17, 24.94, 1800),
            (59.44, 24.75, 10800),
            (59.94, 30.31, 10800),
        ] {
            assert_eq!(met.least(At::new(lat, lon).unwrap()), least);
        }
    }
}
