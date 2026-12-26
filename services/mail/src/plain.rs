//! Plain text as it is in mail: lines that go on in the next one (`format=flowed`, RFC 3676), quotes, and
//! what a list shows of it.

/// How long lines are, for programs that show them as they are
const WIDTH: usize = 72;

/// How many `>` a line begins with, and the rest of it
fn quotes(line: &str) -> (usize, &str) {
    let rest = line.trim_start_matches('>');
    (line.len() - rest.len(), rest)
}

/// Join lines that are only broken so that they aren't too long. `joins` leaves out the space at the end,
/// for languages without spaces between words.
pub fn unflow(text: &str, joins: bool) -> String {
    let mut out: Vec<String> = Vec::new();
    // How deep the last line was quoted, if it goes on
    let mut open: Option<usize> = None;
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let (depth, rest) = quotes(line);
        let rest = rest.strip_prefix(' ').unwrap_or(rest);
        // This is always a line of its own.
        let is_signature = rest == "-- ";
        let goes_on = rest.ends_with(' ') && !is_signature;
        let content = match goes_on && joins {
            true => &rest[..rest.len() - 1],
            false => rest,
        };
        match out.last_mut() {
            Some(last) if open == Some(depth) && !is_signature => *last += content,
            _ => {
                let quote = match depth {
                    0 => String::new(),
                    _ => ">".repeat(depth) + " ",
                };
                out.push(quote + content);
            }
        }
        open = goes_on.then_some(depth);
    }
    let trim = |line: &String| match line == "-- " {
        true => line.clone(),
        false => line.trim_end().to_owned(),
    };
    out.iter().map(trim).collect::<Vec<_>>().join("\n")
}

/// The other way around
pub fn flow(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 40);
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if line == "-- " {
            out += line;
            continue;
        }
        let (depth, rest) = quotes(line.trim_end());
        let rest = match depth {
            0 => rest,
            _ => rest.strip_prefix(' ').unwrap_or(rest),
        };
        let quote = match depth {
            0 => String::new(),
            _ => ">".repeat(depth) + " ",
        };
        let mut width = 0;
        for word in rest.split_inclusive(' ') {
            let length = word.chars().count();
            let is_first = width == 0;
            if !is_first && width + length > WIDTH {
                // The space at the end says that the line goes on.
                out.push('\n');
                width = 0;
            }
            if width == 0 {
                out += &quote;
                // It would mean something at the start of a line.
                if quote.is_empty() && (word.starts_with([' ', '>']) || word.starts_with("From ")) {
                    out.push(' ');
                }
            }
            out += word;
            width += length;
        }
        if rest.is_empty() {
            out += quote.trim_end();
        }
    }
    out
}

/// Quote all of it once more.
pub fn quote(text: &str) -> String {
    let line = |line: &str| match line.starts_with('>') {
        _ if line.is_empty() => ">".to_owned(),
        true => format!(">{line}"),
        false => format!("> {line}"),
    };
    let lines = text.trim_end().lines().map(line);
    lines.collect::<Vec<_>>().join("\n")
}

/// Without the signature, which nobody wants in an answer
pub fn without_signature(text: &str) -> &str {
    match text.split_once("\n-- \n") {
        Some((before, _)) => before,
        None => text,
    }
}

/// How it begins, for a list: without quotes, and without what says who has written them
pub fn snippet(text: &str, most: usize) -> String {
    let mut out = String::new();
    for line in without_signature(text).lines().map(str::trim) {
        let is_quoted = line.starts_with('>');
        let is_rule = !line.is_empty() && line.chars().all(|c| "-—_=*~ ".contains(c));
        if is_quoted || is_rule {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out += line;
        if out.len() > most * 6 {
            break;
        }
    }
    // It may only be a quote.
    if out.trim().is_empty() {
        let start = &text[..text.floor_char_boundary(most * 6)];
        out = start.replace('>', " ");
    }
    crate::codec::line(&out, most)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_that_go_on() {
        assert_eq!(unflow("a \nb \nc\nd", false), "a b c\nd");
        assert_eq!(unflow("> a \n> b\n>> c \n> d", false), "> a b\n>> c\n> d");
        assert_eq!(unflow(" From x\r\n  y", false), "From x\n y");
        assert_eq!(unflow("a \n-- \nb", false), "a\n-- \nb");
        assert_eq!(unflow("日 \n本", true), "日本");
    }

    #[test]
    fn there_and_back() {
        let long = "word ".repeat(40);
        let text = format!("{0}\n\n> {0}\n>\n>> x\n From\n>\n-- \nAna", long.trim_end());
        let flowed = flow(&text);
        assert!(flowed.lines().all(|l| l.chars().count() < 78), "{flowed}");
        assert!(flowed.lines().count() > 10);
        assert_eq!(unflow(&flowed, false), text);
        assert_eq!(flow("From me"), " From me");
        let word = "x".repeat(300);
        assert_eq!(flow(&word), word);
    }

    #[test]
    fn quoting() {
        assert_eq!(quote("a\n\n> b\n"), "> a\n>\n>> b");
        assert_eq!(without_signature("a\n-- \nAna"), "a");
    }

    #[test]
    fn how_it_begins() {
        assert_eq!(
            snippet("Hi,\n\nyes!\n> no?\n-----\n-- \nBo", 80),
            "Hi, yes!"
        );
        assert_eq!(snippet("> only this", 80), "only this");
        assert_eq!(snippet(&"é ".repeat(5000), 10).chars().count(), 10);
    }
}
