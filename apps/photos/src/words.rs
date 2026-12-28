//! How dates, numbers and places are written.

pub use byo_kit::formats::count;
use jiff::civil::DateTime;

/// How many of what: only photos, only videos, or both
pub fn items(photos: usize, videos: usize) -> String {
    match (photos, videos) {
        (0, 0) => "No items".to_owned(),
        (photos, 0) => count(photos, "photo"),
        (0, videos) => count(videos, "video"),
        (photos, videos) => format!("{}, {}", count(photos, "photo"), count(videos, "video")),
    }
}

pub fn day(date: DateTime) -> String {
    date.strftime(&byo_kit::formats::shown("%-d %B %Y"))
        .to_string()
}

pub fn month(date: DateTime) -> String {
    date.strftime("%B %Y").to_string()
}

pub fn time(date: DateTime) -> String {
    date.strftime(&byo_kit::formats::shown("%A, %-d %B %Y, %H:%M"))
        .to_string()
}

/// `1:05`, or `1:01:05`
pub fn length(seconds: u32) -> String {
    byo_kit::formats::clock(seconds.into())
}

/// `38.722° N, 9.139° W`
pub fn spot((lat, lon): (f64, f64)) -> String {
    let north = if lat < 0.0 { 'S' } else { 'N' };
    let east = if lon < 0.0 { 'W' } else { 'E' };
    format!("{:.3}° {north}, {:.3}° {east}", lat.abs(), lon.abs())
}

/// `1/250 s`, or `2.5 s`
pub fn exposure(seconds: f64) -> String {
    match seconds {
        s if s < 0.3 => format!("1/{:.0} s", 1.0 / s),
        s => format!("{} s", short(s)),
    }
}

/// With at most one digit after the point
pub fn short(number: f64) -> String {
    let text = format!("{number:.1}");
    text.strip_suffix(".0").unwrap_or(&text).to_owned()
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
