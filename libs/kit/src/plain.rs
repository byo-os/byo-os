//! Text that others wrote, such as names of devices, networks and files, without what could make it look like something
//! else: control characters, those that nobody sees, and those that turn the text around them.
//!
//! What emoji and some scripts need stays: joiners (Persian, Hindi, families), variation selectors (emoji, Japanese
//! names), and the tags after a black flag (Scotland).

/// Tags after a black flag, with the one at the end
const FLAG: usize = 8;

/// Whether a character has no place in text for people. Line breaks and tabs are odd, too.
pub fn is_odd(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}'
            | '\u{fff9}'..='\u{fffb}' | '\u{fffe}' | '\u{ffff}' | '\u{e0000}'..='\u{e00ff}' | '\u{e01f0}'..='\u{e0fff}')
}

/// All characters, and which of them may stay where they are
fn looked_at(text: &str) -> impl Iterator<Item = (char, bool)> + '_ {
    let mut tags = 0;
    text.chars().map(move |c| {
        let is_tag = matches!(c, '\u{e0020}'..='\u{e007f}') && tags > 0;
        tags = match c {
            '\u{1f3f4}' => FLAG,
            _ if is_tag => tags - 1,
            _ => 0,
        };
        (c, is_tag || !is_odd(c))
    })
}

/// A single line with at most `most` characters, and one space between words
pub fn line(text: &str, most: usize) -> String {
    let mut line = String::new();
    let mut count = 0;
    let mut is_apart = false;
    for (c, is_fine) in looked_at(text) {
        if c.is_whitespace() {
            is_apart = count > 0;
            continue;
        }
        if !is_fine {
            continue;
        }
        let more = 1 + usize::from(is_apart);
        if count + more > most {
            break;
        }
        if std::mem::take(&mut is_apart) {
            line.push(' ');
        }
        line.push(c);
        count += more;
    }
    line
}

/// The same with its lines and spaces. It never has more lines than there are `\n` in `text`, as whoever has replaced those
/// counts on that.
pub fn lines(text: &str, most: usize) -> String {
    let text = text.replace("\r\n", "\n");
    let all = looked_at(&text).filter_map(|(c, is_fine)| match c {
        '\n' => Some(c),
        _ if is_fine => Some(c),
        _ if c.is_whitespace() => Some(' '),
        _ => None,
    });
    all.take(most).collect()
}

/// All of a text, with a sign (`\u{fffd}`) in the place of everything odd. For names of files and parts of programs, where one should
/// see that there is something.
pub fn marked(text: &str) -> String {
    let all = looked_at(text);
    all.map(|(c, is_fine)| if is_fine { c } else { '\u{fffd}' })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_lines() {
        assert_eq!(
            line(" Ana\r\n’s \t Mac\u{202e}\x1b[1m ", 80),
            "Ana ’s Mac[1m"
        );
        assert_eq!(line("a\u{2028}b\u{a0}c\u{200b}d\u{feff}", 80), "a b cd");
        assert_eq!(line("ab cd", 3), "ab");
        assert_eq!(line("ab cd", 4), "ab c");
        assert_eq!(line("\u{ad}\u{3164} \n", 80), "");
        assert_eq!(line("abc", 0), "");
    }

    #[test]
    fn several_lines() {
        assert_eq!(lines("a\r\n  b\tc\0\n", 80), "a\n  b c\n");
        // Whoever has replaced line breaks gets none back.
        assert_eq!(lines("a\rb\u{2028}c\u{85}d", 80), "a b c d");
        assert_eq!(lines("a\nbc", 3), "a\nb");
    }

    #[test]
    fn signs_for_what_is_odd() {
        assert_eq!(marked("a\u{202e}gpj.exe"), "a\u{fffd}gpj.exe");
        assert_eq!(marked("a\nb"), "a\u{fffd}b");
    }

    #[test]
    fn what_emoji_and_scripts_need() {
        let scotland = "🏴\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}";
        let all = [
            "👩\u{200d}👧 ❤\u{fe0f}",
            "می\u{200c}خواهم",
            "क्\u{200d}ष",
            "葛\u{e0100}城",
            scotland,
        ];
        for text in all {
            assert_eq!(line(text, 80), text);
            assert_eq!(lines(text, 80), text);
            assert_eq!(marked(text), text);
        }
        // Nobody would see these otherwise.
        assert_eq!(line("a\u{e0067}\u{e0062}", 80), "a");
        let long = format!("🏴{}", "\u{e0067}".repeat(100));
        assert_eq!(line(&long, 200).chars().count(), 1 + FLAG);
    }
}
