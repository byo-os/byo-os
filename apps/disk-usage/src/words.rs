//! Numbers as people read them

pub fn size(bytes: u64) -> String {
    let units = ["bytes", "KB", "MB", "GB", "TB", "PB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    // 999.95 KB would be shown as 1000.0.
    while value >= (if unit == 0 { 1000.0 } else { 999.95 }) && unit < units.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    match (unit, bytes) {
        (_, 1) => "1 byte".to_owned(),
        (0, _) => format!("{bytes} bytes"),
        _ if value >= 100.0 => format!("{value:.0} {}", units[unit]),
        _ => format!("{value:.1} {}", units[unit]),
    }
}

/// With a comma after every three digits
pub fn number(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub fn files(count: u64) -> String {
    match count {
        1 => "1 file".to_owned(),
        count => format!("{} files", number(count)),
    }
}

/// How much one thing is of another, from 0 to 1
pub fn share(part: u64, all: u64) -> f64 {
    match all {
        0 => 0.0,
        all => (part as f64 / all as f64).clamp(0.0, 1.0),
    }
}

pub fn percent(share: f64) -> String {
    match share * 100.0 {
        0.0 => "0%".to_owned(),
        p if p < 0.1 => "<0.1%".to_owned(),
        p if p > 99.94 => "100%".to_owned(),
        p => format!("{p:.1}%"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(size(0), "0 bytes");
        assert_eq!(size(1), "1 byte");
        assert_eq!(size(999), "999 bytes");
        assert_eq!(size(1500), "1.5 KB");
        assert_eq!(size(999_999), "1.0 MB");
        assert_eq!(size(123_400_000_000), "123 GB");
        assert_eq!(number(0), "0");
        assert_eq!(number(1234567), "1,234,567");
        assert_eq!(number(123), "123");
        assert_eq!(files(1), "1 file");
        assert_eq!(files(12_000), "12,000 files");
        assert_eq!(percent(share(1, 3)), "33.3%");
        assert_eq!(percent(share(1, 100_000)), "<0.1%");
        assert_eq!(percent(share(5, 5)), "100%");
        assert_eq!(percent(share(5, 0)), "0%");
    }
}
