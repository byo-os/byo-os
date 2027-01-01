//! Numbers as people read them

use byo_kit::{formats, tr, trn};

/// With something between every three digits
pub fn number(number: u64) -> String {
    formats::number(number as f64, 0)
}

pub fn files(count: u64) -> String {
    trn!("{count} file", "{count} files", count)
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
        0.0 => formats::percent(0.0),
        p if p < 0.1 => tr!("<{number}%", number = formats::fixed(0.1, 1)),
        p if p > 99.94 => formats::percent(1.0),
        p => tr!("{number}%", number = formats::fixed(p, 1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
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
