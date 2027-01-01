//! Names of files and folders, from what people call them. They should be possible everywhere, as
//! the folder may be synchronized with a phone or a computer with Windows.

/// In bytes, so that there is space for a number and the ending. Most disks take 255.
const LONGEST: usize = 120;

/// What the file of a note without any text is called. It is the same in all languages, as it is renamed once there is a text.
pub const NOTHING: &str = "New Note"; // Not translated

/// What it was called before. Files with this name are still renamed once there is a text.
const BEFORE: &str = "New note"; // Not translated

/// Files that Windows can't have, with any ending
const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];

fn clean(text: &str) -> String {
    let sign = |c: char| match c {
        '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
        c if c.is_control() || is_invisible(c) => ' ',
        c => c,
    };
    let text: String = text.chars().map(sign).collect();
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut name = words.join(" ");
    if name.len() > LONGEST {
        let end = (0..=LONGEST).rev().find(|i| name.is_char_boundary(*i));
        name.truncate(end.unwrap_or(0));
    }
    // A dot at the start hides a file, and Windows takes those at the end away.
    let name = name.trim_matches(['.', ' ']);
    let lower = name.to_lowercase();
    let start = lower.split('.').next().unwrap_or_default().trim_end();
    let is_port = |name: &str| {
        let number = name
            .strip_prefix("com")
            .or_else(|| name.strip_prefix("lpt"));
        number.is_some_and(|n| n.len() == 1 && n.bytes().all(|b| b.is_ascii_digit()))
    };
    match DEVICES.contains(&start) || is_port(start) {
        true => format!("{name}_"),
        false => name.to_owned(),
    }
}

/// Signs that change the direction of text, or can't be seen
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// The name of the file of a note, without its ending
pub fn of_title(title: &str) -> String {
    match clean(title) {
        name if name.is_empty() => NOTHING.to_owned(),
        name => name,
    }
}

/// `None` if a folder can't be called that.
pub fn of_folder(name: &str) -> Option<String> {
    Some(clean(name)).filter(|n| !n.is_empty())
}

/// Whether a file could have got its name from that title, maybe with a number. Files with
/// other names keep them, as someone has chosen those.
pub fn fits(name: &str, title: &str) -> bool {
    let own = of_title(title);
    let before = || name.strip_prefix(BEFORE).filter(|_| own == NOTHING);
    let Some(rest) = name.strip_prefix(&own).or_else(before) else {
        return false;
    };
    let number = rest.strip_prefix(' ');
    rest.is_empty()
        || number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The same name, or with the first number that isn't taken
pub fn free(name: &str, is_taken: impl Fn(&str) -> bool) -> String {
    let numbered = (2..).map(|n| format!("{name} {n}"));
    let mut all = std::iter::once(name.to_owned()).chain(numbered);
    all.find(|n| !is_taken(n))
        .unwrap_or_else(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_names() {
        for (title, name) in [
            ("Shopping list", "Shopping list"),
            ("a/b\\c: d?", "a b c d"),
            ("../../etc/passwd", "etc passwd"),
            (".hidden.", "hidden"),
            ("  a \n b\t", "a b"),
            ("Ünïcödé 日本", "Ünïcödé 日本"),
            ("con", "con_"),
            ("NUL.txt", "NUL.txt_"),
            ("com1", "com1_"),
            ("Comic", "Comic"),
            ("\u{202e}abc", "abc"),
            ("...", NOTHING),
            ("", NOTHING),
        ] {
            assert_eq!(of_title(title), name);
        }
        let long = of_title(&"é".repeat(500));
        assert!(long.len() <= LONGEST && long.chars().all(|c| c == 'é'));
        assert_eq!(of_folder("//"), None);
        assert_eq!(of_folder("Work / Ideas").as_deref(), Some("Work Ideas"));
    }

    #[test]
    fn numbers() {
        let taken = ["a", "a 2"];
        assert_eq!(free("a", |n| taken.contains(&n)), "a 3");
        assert_eq!(free("b", |n| taken.contains(&n)), "b");
        assert!(fits("a", "a") && fits("a 12", "a") && fits("New Note", ""));
        assert!(fits("New note 2", "") && !fits("New note", "a"));
        assert!(!fits("a b", "a") && !fits("ab", "a") && !fits("2026-12-24", "a"));
        assert!(!fits("a ", "a"));
    }
}
