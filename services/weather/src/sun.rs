//! When the sun rises and sets. That is computed here, so nobody has to be asked.

use jiff::Timestamp;
use jiff::civil::Date;

use crate::place::At;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sun {
    Times(Timestamp, Timestamp),
    /// It doesn't set on that day.
    Up,
    /// It doesn't rise.
    Down,
}

/// Days from 1970 to noon of the first day of 2000, which the formula counts from
const START: f64 = 10957.5;

/// The usual formula, which is right to a few minutes. See “Sunrise equation” in Wikipedia.
pub fn of(date: Date, at: At) -> Sun {
    let (lat, lon) = at.degrees();
    let epoch = jiff::civil::date(1970, 1, 1);
    let day = f64::from((date - epoch).get_days()) + 0.5 - START;
    // When it is noon there
    let noon = day + 0.0008 - lon / 360.0;
    let around = (357.5291 + 0.985_600_28 * noon)
        .rem_euclid(360.0)
        .to_radians();
    let center =
        1.9148 * around.sin() + 0.02 * (2.0 * around).sin() + 0.0003 * (3.0 * around).sin();
    let long = (around.to_degrees() + center + 180.0 + 102.9372).rem_euclid(360.0);
    let long = long.to_radians();
    let highest = noon + 0.0053 * around.sin() - 0.0069 * (2.0 * long).sin();
    let tilt = (long.sin() * 23.4397_f64.to_radians().sin()).asin();
    let lat = lat.to_radians();
    // The air bends light, and it counts as soon as one sees the upper edge.
    let edge = (-0.833_f64).to_radians().sin();
    let angle = (edge - lat.sin() * tilt.sin()) / (lat.cos() * tilt.cos());
    if angle < -1.0 {
        return Sun::Up;
    }
    if angle > 1.0 || angle.is_nan() {
        return Sun::Down;
    }
    let half = angle.acos().to_degrees() / 360.0;
    let time = |days: f64| {
        let seconds = ((days + START) * 86400.0).round() as i64;
        Timestamp::from_second(seconds).unwrap_or(Timestamp::UNIX_EPOCH)
    };
    Sun::Times(time(highest - half), time(highest + half))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_and_short_days() {
        let of = |date: &str, lat, lon| of(date.parse().unwrap(), At::new(lat, lon).unwrap());
        let is = |sun: Sun, rise: &str, set: &str| {
            let Sun::Times(rises, sets) = sun else {
                panic!("{sun:?}")
            };
            for (time, expected) in [(rises, rise), (sets, set)] {
                let expected: Timestamp = expected.parse().unwrap();
                let wrong = (time.as_second() - expected.as_second()).abs();
                assert!(wrong < 6 * 60, "{time} {expected}");
            }
        };
        let lisbon = of("2026-06-21", 38.72, -9.14);
        is(lisbon, "2026-06-21T05:12:00Z", "2026-06-21T20:05:00Z");
        // It is the evening before in Greenwich when the sun rises in Sydney.
        let sydney = of("2026-12-21", -33.87, 151.21);
        is(sydney, "2026-12-20T18:41:00Z", "2026-12-21T09:05:00Z");
        assert_eq!(of("2026-06-21", 69.65, 18.96), Sun::Up);
        assert_eq!(of("2026-12-21", 69.65, 18.96), Sun::Down);
        assert_eq!(of("2026-12-21", -90.0, 0.0), Sun::Up);
    }
}
