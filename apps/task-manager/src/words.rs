//! Numbers and times as people read them. Sizes and what is left are as in the panel.

pub fn describe_size(bytes: f64) -> String {
    let units = ["bytes", "KB", "MB", "GB", "TB", "PB"];
    let power = (bytes.max(1.0).log10() / 3.0) as usize;
    let power = power.min(units.len() - 1);
    let value = bytes / 1000f64.powi(power as i32);
    match value {
        value if power == 0 || value >= 100.0 => format!("{value:.0} {}", units[power]),
        value => format!("{value:.1} {}", units[power]),
    }
}

pub fn describe_rate(bytes: f64) -> String {
    format!("{}/s", describe_size(bytes))
}

/// Such as `3.1 of 16.0 GB`, with the unit only once if it is the same
pub fn describe_part(done: f64, total: f64) -> String {
    let (done, total) = (describe_size(done), describe_size(total));
    let done = match (done.split_once(' '), total.split_once(' ')) {
        (Some((number, a)), Some((_, b))) if a == b => number.to_owned(),
        _ => done,
    };
    format!("{done} of {total}")
}

/// For how long something runs already
pub fn describe_duration(seconds: u64) -> String {
    let (days, hours) = (seconds / 86400, seconds / 3600 % 24);
    let minutes = seconds / 60 % 60;
    match (days, hours, minutes) {
        (0, 0, 0) => format!("{seconds} s"),
        (0, 0, m) => format!("{m} min"),
        (0, h, m) => format!("{h} h {m} min"),
        (d, h, _) => format!("{d} d {h} h"),
    }
}

/// How long something still takes. Nobody can know it exactly.
pub fn describe_left(seconds: f64) -> Option<String> {
    let several = |count: f64, what: &str| match count {
        1.0 => format!("1 {what} remaining"),
        count => format!("{count} {what}s remaining"),
    };
    Some(match seconds {
        s if !s.is_finite() || s > 60.0 * 86400.0 => return None,
        ..5.5 => "a few seconds remaining".to_owned(),
        ..55.0 => several((seconds / 5.0).ceil() * 5.0, "second"),
        ..3300.0 => several((seconds / 60.0).round().max(1.0), "minute"),
        ..86400.0 => {
            let minutes = (seconds / 300.0).round() * 5.0;
            match (minutes / 60.0).floor() {
                hours if minutes % 60.0 == 0.0 => several(hours, "hour"),
                hours => format!("{hours} h {} min remaining", minutes % 60.0),
            }
        }
        _ => several((seconds / 86400.0).round(), "day"),
    })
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
        assert_eq!(describe_size(0.0), "0 bytes");
        assert_eq!(describe_size(999.0), "999 bytes");
        assert_eq!(describe_size(1000.0), "1.0 KB");
        assert_eq!(describe_size(1_234_567.0), "1.2 MB");
        assert_eq!(describe_size(456e9), "456 GB");
        assert_eq!(describe_rate(2e6), "2.0 MB/s");
        assert_eq!(describe_part(3.1e9, 16e9), "3.1 of 16.0 GB");
        assert_eq!(describe_part(3.1e6, 16e9), "3.1 MB of 16.0 GB");
    }

    #[test]
    fn times() {
        assert_eq!(describe_duration(42), "42 s");
        assert_eq!(describe_duration(130), "2 min");
        assert_eq!(describe_duration(7500), "2 h 5 min");
        assert_eq!(describe_duration(200_000), "2 d 7 h");
        let is = |seconds, text: &str| assert_eq!(describe_left(seconds).as_deref(), Some(text));
        is(2.0, "a few seconds remaining");
        is(31.0, "35 seconds remaining");
        is(57.0, "1 minute remaining");
        is(3600.0, "1 hour remaining");
        is(5000.0, "1 h 25 min remaining");
        is(2e5, "2 days remaining");
        assert_eq!(describe_left(f64::INFINITY), None);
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
