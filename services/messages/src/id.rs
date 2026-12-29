//! Names of messages, and text from others.

use std::fmt;
use std::str::FromStr;

/// Everything that is counted or timed is below this, so that it is exact everywhere, also in JSON.
pub const HIGHEST: i64 = 1 << 53;

/// The device that has made a message, and which one of it this is. Later ones have higher numbers.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id {
    pub device: String,
    pub counter: i64,
}

impl Id {
    pub fn new(device: &str, counter: i64) -> Self {
        Self {
            device: device.to_owned(),
            counter,
        }
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.device, self.counter)
    }
}

impl FromStr for Id {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let (device, counter) = text.rsplit_once('-').ok_or(())?;
        // Each number can be written in one way only, or there would be several names for the same message.
        let is_plain = counter.bytes().all(|b| b.is_ascii_digit()) && !counter.starts_with('0');
        let counter = counter.parse().map_err(|_| ())?;
        if !is_plain || !is_name(device) || !(1..HIGHEST).contains(&counter) {
            return Err(());
        }
        Ok(Self::new(device, counter))
    }
}

/// Whether something can be the ID of a device, person or group. It is then fine as a part of an ID of an object, too.
pub fn is_name(text: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    text.len() <= 64
        && text.starts_with(|c: char| c.is_ascii_lowercase())
        && text.bytes().all(is_fine)
}

/// Characters that nobody sees, or that change the direction of what is around them. Those that join emoji are fine.
fn is_odd(c: char) -> bool {
    matches!(c, '\u{61c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e001f}')
}

/// Text that can have several lines, without whatever could make it look like something else
pub fn clean(text: &str) -> String {
    let text = text
        .replace("\r\n", "\n")
        .replace(['\r', '\u{2028}', '\u{2029}'], "\n");
    let is_fine = |c: &char| matches!(c, '\n' | '\t') || !c.is_control() && !is_odd(*c);
    let text: String = text.chars().filter(is_fine).collect();
    let text = text.trim_end().trim_start_matches('\n');
    text.to_owned()
}

/// The same as one line, such as a name
pub fn line(text: &str, longest: usize) -> String {
    let text = clean(text);
    let words: Vec<_> = text.split_whitespace().collect();
    words.join(" ").chars().take(longest).collect()
}

/// Whether something can be a reaction: a single character as people see it, or a few of them.
pub fn is_reaction(text: &str) -> bool {
    let is_wrong = |c: char| c.is_control() || c.is_whitespace() || is_odd(c);
    !text.is_empty() && text.len() <= 64 && text.chars().count() <= 16 && !text.contains(is_wrong)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        let id: Id = "dabc-17".parse().unwrap();
        assert_eq!(id, Id::new("dabc", 17));
        assert_eq!(id.to_string(), "dabc-17");
        let long = format!("{}-1", "d".repeat(65));
        let wrong = [
            "",
            "d",
            "d-",
            "d-0",
            "d-017",
            "d-+1",
            "-1",
            "D-1",
            "a b-1",
            "a:b-1",
            "d-99999999999999999999",
            "d-9007199254740992",
            &long,
        ];
        for wrong in wrong {
            assert!(wrong.parse::<Id>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn cleaning() {
        assert_eq!(clean("a\r\nb\u{1b}[31m\u{202e}c\0\n\n"), "a\nb[31mc");
        assert_eq!(clean("  code\n\tmore"), "  code\n\tmore");
        // A family is several characters that are joined.
        assert_eq!(clean("👩\u{200d}👧"), "👩\u{200d}👧");
        assert_eq!(line("A\nna \u{200f} B", 80), "A na B");
        assert_eq!(line("abc", 2), "ab");
    }

    #[test]
    fn reactions() {
        assert!(is_reaction("👍") && is_reaction("👩\u{200d}👧") && is_reaction("❤️"));
        assert!(!is_reaction("") && !is_reaction("a b") && !is_reaction("\u{202e}x"));
        assert!(!is_reaction(&"x".repeat(17)));
    }
}
