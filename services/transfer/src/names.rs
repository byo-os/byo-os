//! Names of files from other devices. They can be anything, and must never lead out of the folder that they are for, or
//! look like something else than they are.

use std::collections::HashSet;

use unicode_normalization::UnicodeNormalization as _;

/// Longer names can't be on most disks.
const LONGEST: usize = 255;

/// Whether a part of a path can be one at all. Such an offer isn't from us, so nothing of it is taken.
pub fn is_possible(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\0']) && name.len() <= LONGEST
}

/// Characters that have others be read in another order, so `exe.txt` could be `txt.exe`, or that nobody can see
fn is_odd(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2028}' | '\u{2029}'
            | '\u{2060}' | '\u{2066}'..='\u{2069}' | '\u{61c}' | '\u{feff}')
}

/// A name that can be shown, and used on every disk
pub fn clean(name: &str) -> String {
    let shown = |c| if is_odd(c) { '\u{fffd}' } else { c };
    let name: String = name.chars().map(shown).collect();
    shorten(&name, "")
}

/// Text of others that is shown in a single line
pub fn line(text: &str, most: usize) -> String {
    let shown = |c| if is_odd(c) { ' ' } else { c };
    text.chars().map(shown).take(most).collect()
}

/// `name` with `more` before what says which kind it is, cut so that it fits
fn shorten(name: &str, more: &str) -> String {
    let dot = name.rfind('.').filter(|d| *d > 0 && name.len() - d <= 16);
    let (start, end) = name.split_at(dot.unwrap_or(name.len()));
    let room = LONGEST - end.len() - more.len();
    let mut length = start.len().min(room);
    while !start.is_char_boundary(length) {
        length -= 1;
    }
    format!("{}{more}{end}", &start[..length])
}

/// Two names with the same key are one file on some disks, or look the same.
fn key(name: &str) -> String {
    name.nfc().flat_map(char::to_lowercase).nfc().collect()
}

/// The names that are taken in folders which are being filled
#[derive(Default)]
pub struct Taken(HashSet<(String, String)>);

impl Taken {
    /// Take a name in a folder, with a number if it is there already.
    pub fn take(&mut self, folder: &str, name: &str) -> String {
        let name = clean(name);
        let mut new = name.clone();
        let mut number = 1;
        while !self.0.insert((folder.to_owned(), key(&new))) {
            number += 1;
            new = shorten(&name, &format!(" {number}"));
        }
        new
    }

    /// One that was taken before a restart
    pub fn again(&mut self, folder: &str, name: &str) {
        self.0.insert((folder.to_owned(), key(name)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impossible_ones() {
        for name in ["", ".", "..", "../x", "a/b", "/", "a\0", &"a".repeat(300)] {
            assert!(!is_possible(name), "{name}");
        }
        for name in [".ssh", "a b", "...", "ä"] {
            assert!(is_possible(name), "{name}");
        }
    }

    #[test]
    fn odd_ones() {
        assert_eq!(clean("a\u{202e}txt.exe"), "a\u{fffd}txt.exe");
        assert_eq!(clean("a\x1b[1m\n"), "a\u{fffd}[1m\u{fffd}");
        assert_eq!(line("a\nb\u{202e}c", 4), "a b ");
        // Replacing characters makes names longer.
        let long = clean(&format!("{}.txt", "\u{1}".repeat(200)));
        assert!(long.len() <= LONGEST && long.ends_with(".txt"));
    }

    #[test]
    fn the_same_name_twice() {
        let mut taken = Taken::default();
        assert_eq!(taken.take("", "a.txt"), "a.txt");
        assert_eq!(taken.take("", "A.txt"), "A 2.txt");
        assert_eq!(taken.take("", "a.TXT"), "a 3.TXT");
        assert_eq!(taken.take("x", "a.txt"), "a.txt");
        // Composed, and with an accent of its own
        assert_eq!(taken.take("", "\u{e9}"), "\u{e9}");
        assert_eq!(taken.take("", "e\u{301}"), "e\u{301} 2");
        taken.again("", "b");
        assert_eq!(taken.take("", "B"), "B 2");
        let long = "ä".repeat(127);
        assert_eq!(taken.take("", &long), long);
        let second = taken.take("", &long);
        assert!(second.len() <= LONGEST && second.ends_with(" 2"));
    }
}
