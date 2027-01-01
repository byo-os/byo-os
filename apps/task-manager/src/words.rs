//! Numbers and times as people read them. Sizes and what is left are as in the panel.

use byo_kit::{formats, tr};

pub fn describe_size(bytes: f64) -> String {
    formats::bytes(bytes as u64)
}

pub fn describe_rate(bytes: f64) -> String {
    tr!("{size}/s", size = describe_size(bytes))
}

pub fn describe_part(done: f64, total: f64) -> String {
    formats::part(done as u64, total as u64)
}

/// For how long something runs already
pub fn describe_duration(seconds: u64) -> String {
    let (days, hours) = (seconds / 86400, seconds / 3600 % 24);
    let minutes = seconds / 60 % 60;
    match (days, hours, minutes) {
        (0, 0, 0) => tr!("{seconds} s", seconds),
        (0, 0, m) => tr!("{minutes} min", minutes = m),
        (0, h, m) => tr!("{hours} h {minutes} min", hours = h, minutes = m),
        (d, h, _) => tr!("{days} d {hours} h", days = d, hours = h),
    }
}

/// A round number for the top of a graph, which everything fits below
pub fn scale_for(most: f64, least: f64) -> f64 {
    let most = most.max(least).max(f64::MIN_POSITIVE);
    let power = 10f64.powf(most.log10().floor());
    let steps = [1.0, 2.0, 5.0].map(|step| step * power);
    // What is a tiny bit more isn't worth another scale.
    let fits = steps.into_iter().find(|s| most <= s * (1.0 + 1e-9));
    fits.unwrap_or(10.0 * power)
}

/// A command with its arguments, with quotes where one couldn't tell them apart otherwise
pub fn describe_command(words: &[String]) -> String {
    let show = |word: &String| match word.is_empty() || word.contains(char::is_whitespace) {
        true => format!("'{word}'"),
        false => word.clone(),
    };
    words.iter().map(show).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(describe_rate(2e6), "2.0 MB/s");
        assert_eq!(describe_part(3.1e9, 16e9), "3.1 of 16.0 GB");
    }

    #[test]
    fn times() {
        assert_eq!(describe_duration(42), "42 s");
        assert_eq!(describe_duration(130), "2 min");
        assert_eq!(describe_duration(7500), "2 h 5 min");
        assert_eq!(describe_duration(200_000), "2 d 7 h");
    }

    #[test]
    fn scales() {
        let is = |most, scale: f64| {
            let found = scale_for(most, 1e4);
            assert!((found - scale).abs() < scale * 1e-6, "{found} for {most}");
        };
        is(0.0, 1e4);
        is(1.1e4, 2e4);
        is(2e6, 2e6);
        is(4.2e6, 5e6);
        is(6e6, 1e7);
    }

    #[test]
    fn commands() {
        let words = ["cp", "my file", "b"].map(str::to_owned);
        assert_eq!(describe_command(&words), "cp 'my file' b");
    }
}
