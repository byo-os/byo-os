//! How to show the text of a license. Most have a line break after 70 letters or so, which looks bad where there is more or
//! less space than that. So lines of a paragraph are put together, unless it matters where they end.

/// A line that is at least that much of the longest one goes on in the next.
const FULL: f64 = 0.62;

/// Tables, code and files for programs stay as they are. Returns the text, and whether it needs letters that are all
/// equally wide.
pub fn flow(text: &str) -> (String, bool) {
    if is_set(text) {
        return (text.to_owned(), true);
    }
    let longest = text.lines().map(|l| l.chars().count()).max().unwrap_or(0);
    // Someone has already written it with long lines.
    if longest > 120 {
        return (text.to_owned(), false);
    }
    let mut out = String::with_capacity(text.len());
    // How long the line before was, if this one can go on with it
    let mut before: Option<usize> = None;
    for line in text.lines() {
        let words = line.trim();
        if words.is_empty() {
            if !out.is_empty() {
                out.push_str(if before.is_some() { "\n\n" } else { "\n" });
            }
            before = None;
            continue;
        }
        let is_full = before.is_some_and(|b| b as f64 >= FULL * longest as f64);
        match before {
            Some(_) if is_full && !begins_something(words) => out.push(' '),
            Some(_) => out.push('\n'),
            None => {}
        }
        out.push_str(words);
        before = Some(line.trim_end().chars().count());
    }
    while out.ends_with('\n') {
        out.pop();
    }
    out.push('\n');
    (out, false)
}

/// Whether a line is the start of an item in a list, or a line of its own
fn begins_something(line: &str) -> bool {
    let word = line.split_whitespace().next().unwrap_or_default();
    let is_sign = matches!(word, "*" | "-" | "•" | "o" | "--");
    let inside = word
        .trim_start_matches('(')
        .trim_end_matches([')', '.', ':']);
    let is_short = !inside.is_empty() && inside.len() <= 3 && inside.is_ascii();
    let has_end = word.len() > inside.len();
    let is_number = inside.chars().all(|c| c.is_ascii_digit() || c == '.');
    let is_letter = inside.len() == 1 || inside.chars().all(|c| matches!(c, 'i' | 'v' | 'x'));
    let is_item = is_short && has_end && (is_number || is_letter && word.ends_with(')'));
    let is_line = line.chars().all(|c| "-=_*#~".contains(c));
    is_sign || is_item || is_line || line.starts_with("Copyright") || line.starts_with("SPDX-")
}

/// Whether where something is in a line means something
fn is_set(text: &str) -> bool {
    let start = text.trim_start().get(..7).unwrap_or_default();
    if start.eq_ignore_ascii_case("format:") {
        return true;
    }
    let lines = text.lines().filter(|l| !l.trim().is_empty());
    let (mut all, mut wide) = (0, 0);
    for line in lines {
        all += 1;
        // Boxes made of signs are only there to be noticed.
        let line = line.trim().trim_matches('*').trim();
        if line.contains("    ") || line.contains('\t') || line.contains(" | ") {
            wide += 1;
        }
    }
    wide * 10 > all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs() {
        let text = "\
The Example License

Copyright (c) 2015 Ana Lima
Copyright (c) 2016 Bo Ek

Permission is hereby granted, free of charge, to any person obtaining
a copy of this software, subject to these conditions:

  1. The first is long enough to go on in the line that comes next to
     it.
  2. The second.
  (a) A letter that is long enough to go on in the line that comes ne
  * A sign

";
        let (out, is_mono) = flow(text);
        assert!(!is_mono);
        let lines: Vec<_> = out.lines().collect();
        assert_eq!(
            lines,
            [
                "The Example License",
                "",
                "Copyright (c) 2015 Ana Lima",
                "Copyright (c) 2016 Bo Ek",
                "",
                "Permission is hereby granted, free of charge, to any person obtaining a copy of this \
                 software, subject to these conditions:",
                "",
                "1. The first is long enough to go on in the line that comes next to it.",
                "2. The second.",
                "(a) A letter that is long enough to go on in the line that comes ne",
                "* A sign",
            ]
        );
    }

    #[test]
    fn what_stays_as_it_is() {
        let (out, is_mono) = flow("Format: x\n\nFiles: *\nLicense: MIT\n");
        assert!(is_mono && out.contains("Files: *\n"));
        assert!(flow("name    license\nleft    MIT\n").1);
        let long = format!("{}\nb\n", "a ".repeat(100));
        assert_eq!(flow(&long), (long.clone(), false));
        assert_eq!(flow(""), ("\n".to_owned(), false));
    }

    #[test]
    fn no_word_is_lost() {
        for name in [
            "MIT",
            "Apache-2.0",
            "GPL-3.0",
            "BSD-3-Clause",
            "MPL-2.0",
            "CC0-1.0",
        ] {
            let text = crate::texts::standard(name).unwrap();
            let (out, is_mono) = flow(text);
            assert!(!is_mono, "{name}");
            assert!(out.split_whitespace().eq(text.split_whitespace()), "{name}");
        }
    }
}
