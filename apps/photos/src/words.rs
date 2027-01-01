//! How dates, numbers and places are written.

use byo_kit::{tr, trn};
use jiff::civil::DateTime;

/// How many of what: only photos, only videos, or both
pub fn items(photos: usize, videos: usize) -> String {
    match (photos, videos) {
        (0, 0) => tr!("No items").to_owned(),
        (photos, 0) => trn!("{count} photo", "{count} photos", photos),
        (0, videos) => trn!("{count} video", "{count} videos", videos),
        (photos, videos) => tr!(
            "{photos, plural, one {# photo} other {# photos}}, {videos, plural, one {# video} other {# videos}}",
            photos,
            videos
        ),
    }
}

pub fn count(items: usize) -> String {
    trn!("{count} item", "{count} items", items)
}

pub fn day(date: DateTime) -> String {
    byo_kit::formats::time(date, "%-d %B %Y")
}

pub fn month(date: DateTime) -> String {
    byo_kit::formats::time(date, "%B %Y")
}

pub fn time(date: DateTime) -> String {
    byo_kit::formats::time(date, "%A, %-d %B %Y, %H:%M")
}

/// `1:05`, or `1:01:05`
pub fn length(seconds: u32) -> String {
    byo_kit::formats::clock(seconds.into())
}

/// `38.722° N, 9.139° W`
pub fn spot((lat, lon): (f64, f64)) -> String {
    let north = if lat < 0.0 { 'S' } else { 'N' };
    let east = if lon < 0.0 { 'W' } else { 'E' };
    // Such letters are the same everywhere, and can be pasted into others.
    format!("{:.3}° {north}, {:.3}° {east}", lat.abs(), lon.abs())
}

/// `1/250 s`, or `2.5 s`
pub fn exposure(seconds: f64) -> String {
    match seconds {
        // Translators: How long the light came into a camera, in seconds: “1/250 s”
        s if s < 0.3 => tr!("1/{part} s", part = format!("{:.0}", 1.0 / s)),
        s => tr!("{seconds} s", seconds = short(s)),
    }
}

/// With at most one digit after the point
pub fn short(number: f64) -> String {
    byo_kit::formats::number(number, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_it_is_written() {
        assert_eq!(items(1, 0), "1 photo");
        assert_eq!(items(12, 2), "12 photos, 2 videos");
        assert_eq!(
            (length(65), length(3665)),
            ("1:05".into(), "1:01:05".into())
        );
        assert_eq!(spot((38.7223, -9.1393)), "38.722° N, 9.139° W");
        assert_eq!(
            (exposure(0.004), exposure(2.5)),
            ("1/250 s".into(), "2.5 s".into())
        );
        assert_eq!((short(35.0), short(1.8)), ("35".into(), "1.8".into()));
        let date = "2024-06-02T14:03:22".parse().unwrap();
        assert_eq!(day(date), "2 June 2024");
        assert_eq!(time(date), "Sunday, 2 June 2024, 14:03");
    }
}
