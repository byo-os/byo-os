//! What files in archives are called. Archives can come from anywhere, so a name can be anything:
//! in an encoding of its own, or one that leads out of the folder that it is extracted to.

use encoding_rs::Encoding;

/// Longer names can't be on most disks.
const MAX_NAME: usize = 255;

/// Deeper folders are of no use to anybody.
const MAX_DEPTH: usize = 200;

/// Which encoding names have that don't say it. `None` if all are UTF-8, or it is that of the first
/// PCs, which most programs mean if they say nothing.
pub fn encoding_of<'a>(names: impl Iterator<Item = &'a [u8]>) -> Option<&'static Encoding> {
    let mut detector = chardetng::EncodingDetector::new();
    let mut is_other = false;
    let (mut letters, mut others) = (0, 0);
    for name in names.filter(|n| !n.is_ascii()) {
        letters += name.iter().filter(|b| b.is_ascii_alphabetic()).count();
        others += name.iter().filter(|b| !b.is_ascii()).count();
        is_other |= std::str::from_utf8(name).is_err();
        detector.feed(name, false);
        detector.feed(b"\n", false);
    }
    // Single letters with accents between others are no Chinese, although they could be.
    if !is_other || others * 2 < letters {
        return None;
    }
    detector.feed(b"", true);
    let guess = detector.guess(None, false);
    // It takes the letters of the first PCs for something from Windows.
    let is_western = guess.name().starts_with("windows-125") && guess.name() != "windows-1251";
    (!is_western && !guess.name().starts_with("ISO-8859")).then_some(guess)
}

/// The folders that something is in, and its own name. `None` if it leads somewhere else, and
/// nothing for the archive itself.
pub fn parts_of(name: &str, has_backslashes: bool) -> Option<Vec<String>> {
    let is_end = |c: char| c == '/' || has_backslashes && c == '\\';
    let mut parts = Vec::new();
    for (i, part) in name.split(is_end).enumerate() {
        let is_disk = i == 0 && part.len() == 2 && part.ends_with(':');
        match part {
            "" | "." => {}
            ".." => return None,
            _ if is_disk => {}
            _ => parts.push(clean(part)),
        }
    }
    (parts.len() <= MAX_DEPTH).then_some(parts)
}

/// Without characters that nobody can see, which can also end lines, and not too long
fn clean(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| if c.is_control() { '\u{fffd}' } else { c })
        .collect();
    if name.len() <= MAX_NAME {
        return name;
    }
    let end = name.rfind('.').filter(|dot| name.len() - dot <= 16);
    let end = end.map_or("", |dot| &name[dot..]);
    let mut start = MAX_NAME - end.len();
    while !name.is_char_boundary(start) {
        start -= 1;
    }
    format!("{}{end}", &name[..start])
}

/// `name`, and then others that are like it: `a.txt`, `a 2.txt`
pub fn alternatives(name: &str, is_folder: bool) -> impl Iterator<Item = String> {
    let dot = name.rfind('.').filter(|d| *d > 0 && !is_folder);
    let (start, end) = name.split_at(dot.unwrap_or(name.len()));
    let (start, end) = (start.to_owned(), end.to_owned());
    let more = (2..10_000).map(move |i| {
        let mut start = &*start;
        while !start.is_empty() && start.len() + end.len() + 5 > MAX_NAME {
            start = &start[..start.char_indices().next_back().map_or(0, |(i, _)| i)];
        }
        format!("{start} {i}{end}")
    });
    std::iter::once(name.to_owned()).chain(more)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_lead_elsewhere() {
        let parts = |name| parts_of(name, false).map(|p| p.join("|"));
        assert_eq!(parts("a/b.txt").as_deref(), Some("a|b.txt"));
        assert_eq!(parts("/etc/passwd").as_deref(), Some("etc|passwd"));
        assert_eq!(parts("./a//b/").as_deref(), Some("a|b"));
        assert_eq!(parts("a\\b").as_deref(), Some("a\\b"));
        assert_eq!(parts("./").as_deref(), Some(""));
        for name in ["../a", "a/../../b", ".."] {
            assert_eq!(parts(name), None, "{name}");
        }
        let windows = |name| parts_of(name, true).map(|p| p.join("|"));
        assert_eq!(windows("C:\\a\\b").as_deref(), Some("a|b"));
        assert_eq!(windows("..\\a"), None);
        assert_eq!(parts("a\nb").as_deref(), Some("a\u{fffd}b"));
        assert_eq!(parts(&"a/".repeat(300)), None);
    }

    #[test]
    fn long_names() {
        let name = format!("{}.txt", "ä".repeat(200));
        let short = &parts_of(&name, false).unwrap()[0];
        assert!(short.len() <= 255 && short.ends_with("ä.txt"));
        let second = alternatives(short, false).nth(1).unwrap();
        assert!(
            second.len() <= 255 && second.ends_with("ä 2.txt"),
            "{second}"
        );
    }

    #[test]
    fn old_encodings() {
        let (japanese, ..) = encoding_rs::SHIFT_JIS.encode("日本語の新しいフォルダ/書類の一覧.txt");
        let found = encoding_of([&*japanese].into_iter());
        assert_eq!(found, Some(encoding_rs::SHIFT_JIS));
        assert_eq!(encoding_of(["äöü".as_bytes(), b"abc"].into_iter()), None);
        // "Größe.txt" as DOS had it
        assert_eq!(encoding_of([&b"Gr\x94\xe1e.txt"[..]].into_iter()), None);
    }
}
