//! Making text of others safe to look at.

use byo_kit::page::cut;

/// Characters that one doesn't see, or that change the order of those around them. With these, a command or an
/// address could look like another one.
fn is_hidden(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{61c}'
            | '\u{115f}'
            | '\u{1160}'
            | '\u{17b4}'
            | '\u{17b5}'
            | '\u{180b}'..='\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{3164}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e007f}'
    )
}

/// For commands, paths, addresses and so on: whatever can't be seen is shown as its number.
pub fn reveal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.replace("\r\n", "\n").chars() {
        match c {
            '\n' => out.push(c),
            '\t' => out.push_str("    "),
            c if c.is_control() || is_hidden(c) => out += &format!("⟨U+{:04X}⟩", u32::from(c)),
            c => out.push(c),
        }
    }
    out
}

/// For what people read: only what would be drawn as nothing, or turn things around, is left out.
pub fn plain(text: &str) -> String {
    let is_gone = |c: char| {
        let turns = matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        (c.is_control() && c != '\n') || turns || matches!(c, '\u{e0000}'..='\u{e007f}')
    };
    let text = text.replace("\r\n", "\n").replace('\t', "    ");
    text.chars().filter(|c| !is_gone(*c)).collect()
}

/// The first line that says something, for lists and so on
pub fn line(text: &str, most: usize) -> String {
    let text = plain(text);
    let line = text.lines().map(str::trim).find(|l| !l.is_empty());
    cut(line.unwrap_or_default(), most)
}

/// The start of something long, and how many lines were left out
pub fn start(text: &str, most_lines: usize, most: usize) -> (&str, usize) {
    let mut end = text.len();
    if let Some((at, _)) = text.match_indices('\n').nth(most_lines.saturating_sub(1)) {
        end = at;
    }
    if let Some((at, _)) = text.char_indices().nth(most) {
        end = end.min(at);
    }
    let rest = &text[end..];
    (&text[..end], rest.trim().lines().count())
}

/// A program and its arguments, as one would type them
pub fn command(program: &str, words: &[String]) -> String {
    let words = std::iter::once(program).chain(words.iter().map(String::as_str));
    let quoted = words.map(|w| {
        let word = shlex::try_quote(w);
        word.map_or_else(|_| w.to_owned(), |w| w.into_owned())
    });
    quoted.collect::<Vec<_>>().join(" ")
}

/// Such as "34 k"
pub fn count(number: u64) -> String {
    match number {
        0..1000 => number.to_string(),
        1000..1_000_000 => format!("{} k", number / 1000),
        _ => format!("{} M", byo_kit::formats::fixed(number as f64 / 1e6, 1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_be_seen() {
        assert_eq!(
            reveal("rm\u{202e} a\u{200b}\x1b[1m\n\tb"),
            "rm⟨U+202E⟩ a⟨U+200B⟩⟨U+001B⟩[1m\n    b"
        );
        assert_eq!(plain("a\u{202e}b\x07\r\n👩\u{200d}🚀"), "ab\n👩\u{200d}🚀");
        assert_eq!(line("\n\n  Hello \x1b there\nmore", 9), "Hello  t…");
    }

    #[test]
    fn long_text() {
        assert_eq!(start("a\nb\nc\nd", 2, 100), ("a\nb", 2));
        assert_eq!(start("a\nb", 2, 100), ("a\nb", 0));
        assert_eq!(start("äöü", 5, 2), ("äö", 1));
        assert_eq!(start("", 5, 2), ("", 0));
    }

    #[test]
    fn commands() {
        let words = ["a b", "it's", "-x", ""].map(str::to_owned);
        assert_eq!(command("ls", &words), "ls 'a b' \"it's\" -x ''");
        assert_eq!(
            [999, 34_500, 1_250_000].map(count),
            ["999", "34 k", "1.2 M"]
        );
    }
}
