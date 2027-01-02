//! Which time zone a place is in, from the list of zones that every computer has.
//!
//! That list only has one point for each zone, and no borders. So this only says something if it is
//! almost certain: if there is a place of that country nearby, and all that have another time
//! are much further away. Nobody else is asked.

use jiff::Timestamp;
use jiff::ToSpan;
use jiff::tz::{Offset, TimeZone};

use crate::place::At;

/// How much further away all with another time have to be
const SURE: f64 = 4.0;

/// How far it can be to the closest one, in kilometers. Some islands belong to a country far away.
const FURTHEST: f64 = 1500.0;

const FILES: [&str; 2] = [
    "/usr/share/zoneinfo/zone.tab",
    "/usr/share/lib/zoneinfo/tab/zone_sun.tab",
];

pub fn list() -> String {
    let mut all = FILES.iter().map(std::fs::read_to_string);
    all.find_map(Result::ok).unwrap_or_default()
}

/// `+4043-07400` or `-331500+1511300`
fn point(text: &str) -> Option<(f64, f64)> {
    let middle = text.get(1..)?.find(['+', '-'])? + 1;
    let one = |text: &str, digits: usize| {
        let number = text.get(1..)?;
        let part = |from: usize, to: usize| number.get(from..to)?.parse::<f64>().ok();
        let mut degrees = part(0, digits)? + part(digits, digits + 2)? / 60.0;
        degrees += part(digits + 2, digits + 4).unwrap_or(0.0) / 3600.0;
        Some(if text.starts_with('-') {
            -degrees
        } else {
            degrees
        })
    };
    Some((one(text.get(..middle)?, 2)?, one(text.get(middle..)?, 3)?))
}

/// In kilometers
fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (lat, other) = (a.0.to_radians(), b.0.to_radians());
    let up = ((lat - other) / 2.0).sin().powi(2);
    let along = ((a.1 - b.1).to_radians() / 2.0).sin().powi(2);
    let part = up + lat.cos() * other.cos() * along;
    2.0 * 6371.0 * part.sqrt().min(1.0).asin()
}

/// `country` has two letters. The result is empty if nobody can be sure.
pub fn find(list: &str, at: At, country: &str, now: Timestamp) -> String {
    find_in(list, at, |other| other.eq_ignore_ascii_case(country), now)
}

/// The same if nobody has said in which country it is, so what is over the border counts, too
pub fn find_anywhere(list: &str, at: At, now: Timestamp) -> String {
    find_in(list, at, |_| true, now)
}

fn find_in(list: &str, at: At, fits: impl Fn(&str) -> bool, now: Timestamp) -> String {
    let lines = list.lines().filter(|l| !l.starts_with('#'));
    let zones = lines.filter_map(|line| {
        let mut parts = line.split('\t');
        let is_there = fits(parts.next()?);
        let point = point(parts.next()?)?;
        is_there.then_some((point, parts.next()?))
    });
    // Two that have the same time now may not in half a year.
    let times = |name: &str| -> Option<[Offset; 2]> {
        let zone = TimeZone::get(name).ok()?;
        let later = now.checked_add((182 * 24).hours()).ok()?;
        Some([now, later].map(|t| zone.to_offset(t)))
    };
    let all = zones.filter_map(|(point, name)| {
        let far = distance(at.degrees(), point);
        Some((far, name, times(name)?))
    });
    let mut all: Vec<_> = all.collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some((far, name, own)) = all.first().filter(|z| z.0 < FURTHEST) else {
        return String::new();
    };
    let other = all.iter().find(|z| z.2 != *own);
    match other.is_none_or(|o| o.0 > far * SURE) {
        true => (*name).to_owned(),
        false => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "# comment\n\
        PT\t+3843-00908\tEurope/Lisbon\tPortugal (mainland)\n\
        PT\t+3238-01654\tAtlantic/Madeira\tMadeira Islands\n\
        PT\t+3744-02540\tAtlantic/Azores\tAzores\n\
        FR\t+4852+00220\tEurope/Paris\n\
        US\t+404251-0740023\tAmerica/New_York\tEastern (most areas)\n\
        US\t+415100-0873900\tAmerica/Chicago\tCentral (most areas)\n\
        US\t+394421-1045903\tAmerica/Denver\tMountain (most areas)\n";

    #[test]
    fn only_if_it_is_certain() {
        let now = "2026-12-27T12:00:00Z".parse().unwrap();
        let is = |lat, lon, country: &str, zone: &str| {
            let at = At::new(lat, lon).unwrap();
            assert_eq!(find(LIST, at, country, now), zone, "{lat} {lon}");
        };
        is(41.15, -8.62, "pt", "Europe/Lisbon");
        is(37.74, -25.67, "pt", "Atlantic/Azores");
        is(43.3, 5.4, "fr", "Europe/Paris");
        // Réunion is a part of France, but not in the list as that.
        is(-20.88, 55.45, "fr", "");
        is(42.36, -71.06, "us", "America/New_York");
        // Dallas is between two of them.
        is(32.78, -96.8, "us", "");
        is(42.36, -71.06, "xx", "");
        is(42.36, -71.06, "", "");
    }

    #[test]
    fn without_a_country() {
        let now = "2026-12-27T12:00:00Z".parse().unwrap();
        let of = |lat, lon| find_anywhere(LIST, At::new(lat, lon).unwrap(), now);
        assert_eq!(of(38.71, -9.14), "Europe/Lisbon");
        assert_eq!(of(48.9, 2.3), "Europe/Paris");
        // Bilbao is between two of them, and nowhere near any in this list.
        assert_eq!(of(43.26, -2.93), "");
    }

    #[test]
    fn points() {
        let (lat, lon) = point("-331500+1511300").unwrap();
        assert!((lat + 33.25).abs() < 1e-9 && (lon - 151.2166).abs() < 1e-3);
        assert_eq!(point("+4030-07430"), Some((40.5, -74.5)));
        assert!(point("").is_none() && point("nothing").is_none() && point("+40").is_none());
    }
}
