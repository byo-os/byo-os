//! Who has the copyright, from lines such as `Copyright (c) 2014-2019 Ana Lima <ana@example.org>. All rights reserved.`

/// More than that is of no use to anyone.
const MOST: usize = 400;

/// A name that is longer is a sentence.
const LONGEST: usize = 90;

/// Without these, a line that begins with "Copyright" is about something else.
const NO_NAMES: &[&str] = &[
    "those",
    "notice",
    "notices",
    "holder",
    "holder(s",
    "holders",
    "owner",
    "owners",
    "license",
    "licenses",
    "law",
    "laws",
    "and",
    "or",
    "statement",
    "statements",
    "interest",
    "interests",
    "act",
    "permission",
    "in",
    "is",
    "of",
    "assignment",
    "years",
    "treaty",
];

/// What templates have in place of a name
const TEMPLATES: &[&str] = &[
    "name of author",
    "name of copyright",
    "name of the author",
    "copyright holder",
    "copyright owner",
    "your name",
    "<name",
    "fullname",
    "yyyy",
    "<year>",
];

/// Ends of names of companies, which have a comma before them
const COMPANIES: &[&str] = &[
    "inc",
    "ltd",
    "llc",
    "corp",
    "co",
    "gmbh",
    "ag",
    "sa",
    "bv",
    "jr",
    "sr",
    "plc",
    "limited",
    "incorporated",
];

/// The same for names that only differ in case, spaces, dots and so on
pub fn key(name: &str) -> String {
    let name = byo_kit::find::simplify(name);
    let name = name.strip_prefix("the ").unwrap_or(&name);
    name.chars().filter(|c| c.is_alphanumeric()).collect()
}

fn find(text: &str, part: &str) -> Option<usize> {
    // Only ASCII changes, so places stay the same.
    text.to_ascii_lowercase().find(part)
}

/// What is after the word, the sign and so on, and whether there was a sign or a year
fn after_signs(mut rest: &str) -> (&str, bool) {
    let mut is_sure = false;
    loop {
        rest = rest.trim_start_matches([' ', '\t', ':', ',', ';', '-', '–']);
        let signs = ["(c)", "©", "&copy;", "copyright", "(©)", "\u{fffd}"];
        let sign = signs.iter().find(|s| {
            rest.get(..s.len())
                .is_some_and(|r| r.eq_ignore_ascii_case(s))
        });
        if let Some(sign) = sign {
            rest = &rest[sign.len()..];
            is_sure = true;
            continue;
        }
        let word = rest.split([' ', '\t']).next().unwrap_or_default();
        if is_year(word) {
            rest = &rest[word.len()..];
            is_sure = true;
            continue;
        }
        if word.eq_ignore_ascii_case("by") {
            rest = &rest[word.len()..];
            continue;
        }
        return (rest, is_sure);
    }
}

/// `2014`, `2014-2019,`, `[2015]` or `2019-present`
fn is_year(word: &str) -> bool {
    if word.is_empty() {
        return false;
    }
    let word = word.to_lowercase();
    let word = word.replace("present", "").replace("now", "");
    let digits = word.chars().filter(char::is_ascii_digit).count();
    // `--` is what is left of `2016--`.
    let is_fine = |c: char| c.is_ascii_digit() || "-–—,./[]()+;:".contains(c);
    word.chars().all(is_fine) && (digits >= 2 || word.len() < 3)
}

/// Without what is in `<…>` or `(…)` if that is an address
fn without_addresses(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(['<', '(']) {
        let end = if rest[at..].starts_with('<') {
            '>'
        } else {
            ')'
        };
        out.push_str(&rest[..at]);
        let length = rest[at..].find(end).map_or(rest.len() - at, |e| e + 1);
        let inside = &rest[at..at + length];
        let is_address = ["@", "://", "www.", " at ", ".com", ".org", ".net"]
            .iter()
            .any(|p| inside.contains(p));
        if !is_address && !inside.starts_with('<') {
            out.push_str(inside);
        }
        rest = &rest[at + length..];
    }
    out.push_str(rest);
    let words = out.split_whitespace();
    let words = words.filter(|w| !w.contains("://") && !(w.contains('@') && w.contains('.')));
    words.collect::<Vec<_>>().join(" ")
}

/// A name without anything around it
fn tidy(name: &str) -> Option<String> {
    let mut name = name.trim();
    loop {
        let before = name;
        name = name.trim_matches(|c: char| c.is_whitespace() || ",;:*#/|\\\"-–=~".contains(c));
        for end in [
            "et al.",
            "et al",
            "and others",
            "and contributors",
            "and other contributors",
            "and individual contributors",
            "and the contributors",
            "& contributors",
            "and",
            "or",
            "&",
        ] {
            let cut = name.len().checked_sub(end.len());
            let cut = cut.filter(|at| name.get(*at..).is_some_and(|e| e.eq_ignore_ascii_case(end)));
            if let Some(at) = cut
                && name[..at].ends_with(' ')
            {
                name = &name[..at];
            }
        }
        let is_whole = name.starts_with('[') && name.ends_with(']') && name.len() > 1;
        if is_whole {
            name = &name[1..name.len() - 1];
        }
        // Years can be at the end, too.
        if let Some((start, last)) = name.rsplit_once(' ')
            && is_year(last)
        {
            name = start;
        }
        if name == before {
            break;
        }
    }
    let last = name.rsplit([' ', ',']).next().unwrap_or_default();
    let is_short = COMPANIES.contains(&&*last.to_lowercase().replace('.', ""));
    // `S.A.` and `J.R.` keep their dots, too.
    if !is_short && last.matches('.').count() < 2 {
        name = name.trim_end_matches('.');
    }
    let lower = name.to_lowercase();
    let is_template = TEMPLATES.iter().any(|t| lower.contains(t));
    let has_letters = name.chars().filter(|c| c.is_alphabetic()).count() > 1;
    let is_name = has_letters && !is_template && name.chars().count() <= LONGEST;
    is_name.then(|| name.to_owned())
}

/// Whether something looks like the name of someone, and not like a part of one
fn is_whole_name(part: &str) -> bool {
    let words: Vec<_> = part.split_whitespace().collect();
    let first = part.trim_start().chars().next();
    (2..=5).contains(&words.len())
        && first.is_some_and(char::is_uppercase)
        && !COMPANIES.contains(&&*words[0].to_lowercase().replace('.', ""))
}

/// `Ana Lima, Bo Ek and Foo, Inc.` are three.
fn split(names: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    for part in names.split(',') {
        let word = part.trim().to_lowercase().replace('.', "");
        let first = word.split(' ').next().unwrap_or_default();
        match parts.last_mut() {
            Some(last) if COMPANIES.contains(&first) => {
                last.push(',');
                last.push_str(part);
            }
            _ => parts.push(part.to_owned()),
        }
    }
    let plain = |part: &str| after_signs(part).0.trim().to_owned();
    let parts: Vec<String> = parts.iter().map(|p| plain(p)).collect();
    let parts: Vec<String> = parts.into_iter().filter(|p| !p.is_empty()).collect();
    let without_and = |p: &str| p.strip_prefix("and ").unwrap_or(p).to_owned();
    let all: Vec<String> = parts.iter().map(|p| without_and(p)).collect();
    let is_list = all.iter().all(|p| {
        let mut both = p.split(" and ");
        both.all(is_whole_name) || is_whole_name(p)
    });
    let parts = if is_list { all } else { vec![parts.join(", ")] };
    let mut names = Vec::new();
    for part in parts {
        let halves: Vec<_> = [" and ", " & ", " + "]
            .iter()
            .find_map(|a| part.split_once(a))
            .map(|(a, b)| vec![a.to_owned(), plain(b)])
            .unwrap_or_default();
        match halves.iter().all(|h| is_whole_name(h)) && !halves.is_empty() {
            true => names.extend(halves),
            false => names.push(part),
        }
    }
    names
}

fn names_of(rest: &str) -> Vec<String> {
    let mut rest = without_addresses(rest);
    for end in [
        "all rights reserved",
        "with reserved font name",
        "released under",
    ] {
        if let Some(at) = find(&rest, end) {
            rest.truncate(at);
        }
    }
    split(&rest).iter().filter_map(|n| tidy(n)).collect()
}

/// The names in one line that is about a copyright, with or without the word. For fields of which one knows that, and
/// for authors
pub fn clean(line: &str) -> Vec<String> {
    names_of(after_signs(line.trim()).0)
}

/// The names in one line of any text. Most lines have none.
fn of_line(line: &str) -> Vec<String> {
    let line = line.trim_matches(|c: char| c.is_whitespace() || "*#/;|<>!%\"".contains(c));
    let line = line.trim_start_matches(['-', '•', ' ']);
    let word = find(line, "copyright");
    let begins = |sign: &str| find(line, sign) == Some(0);
    let rest = match word {
        Some(at) => {
            let before = line[..at].split_whitespace().count();
            let after = &line[at + "copyright".len()..];
            let after = after.strip_prefix(['s', 'S']).unwrap_or(after);
            let (_, is_sure) = after_signs(after);
            // In a sentence, only a sign or a year says that a name follows.
            if (at > 0 && !is_sure) || before > 8 {
                return Vec::new();
            }
            after
        }
        None if begins("(c)") || begins("©") => {
            // It may be the third of a list. Then no year follows.
            let first = after_signs(line).0;
            let has_year = line[..line.len() - first.len()].contains(|c: char| c.is_ascii_digit());
            if !has_year {
                return Vec::new();
            }
            line
        }
        None => return Vec::new(),
    };
    let (names, is_sure) = after_signs(rest);
    let first = names.split_whitespace().next().unwrap_or_default();
    let is_word = NO_NAMES.contains(&&*first.trim_matches([',', '.', ')', '"']).to_lowercase());
    let is_upper = names.chars().next().is_some_and(char::is_uppercase);
    // Headings and what is written in capitals to be noticed
    let is_loud = names.split_whitespace().count() > 3 && !names.contains(char::is_lowercase);
    if is_word || (!is_sure && (!is_upper || is_loud)) {
        return Vec::new();
    }
    names_of(names)
}

/// All in a text, each once, in the order in which they are there
pub fn of_text(text: &str) -> Vec<String> {
    let mut all = Vec::new();
    let mut keys = std::collections::HashSet::new();
    let lines: Vec<_> = text.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        // Those of the licenses of GNU are about the license itself.
        let next = lines[i..].iter().skip(1).take(4);
        let mut next = next.map(|l| l.to_ascii_lowercase());
        if line.contains("Free Software Foundation")
            && next.any(|l| l.contains("everyone is permitted to copy"))
        {
            continue;
        }
        for name in of_line(line) {
            if keys.insert(key(&name)) {
                all.push(name);
            }
            if all.len() == MOST {
                return all;
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn line(line: &str, names: &[&str]) {
        assert_eq!(of_text(line), names, "{line}");
    }

    #[test]
    fn what_is_around_a_name() {
        line(
            "Copyright (c) 2014 The Rust Project Developers",
            &["The Rust Project Developers"],
        );
        line(
            "Copyright 2019 The Fuchsia Authors.",
            &["The Fuchsia Authors"],
        );
        line("Copyright © 1991-2026 Unicode, Inc.", &["Unicode, Inc."]);
        line(
            "Copyright (c) 2009 The Go Authors. All rights reserved.",
            &["The Go Authors"],
        );
        line(
            "Copyright (c) 2020 Ana Lima All rights reserved.",
            &["Ana Lima"],
        );
        line("Copyright 2018 Ana Lima <ana@example.org>", &["Ana Lima"]);
        line(
            "Copyright (C) 2018 Ana Lima (ana@example.org), 2019",
            &["Ana Lima"],
        );
        line("Copyright [2015] [Ana Lima]", &["Ana Lima"]);
        line(
            "Copyright (c) Ana \"al\" Lima 2015-2023",
            &["Ana \"al\" Lima"],
        );
        line("Copyright (c) 2016--2023 Ana Lima et al.", &["Ana Lima"]);
        line(
            "Copyright (c) 2020-present, Ana Lima and contributors",
            &["Ana Lima"],
        );
        line(" * Portions Copyright (c) 2001 Ana Lima", &["Ana Lima"]);
        line(
            "(C) 1987-2022 Free Software Foundation, Inc.",
            &["Free Software Foundation, Inc."],
        );
        line("Copyrights 2004, Ana Lima", &["Ana Lima"]);
        line("Copyright Mozilla Foundation", &["Mozilla Foundation"]);
        line("Copyright 2012 Telefonica S.A.", &["Telefonica S.A."]);
        line(
            "Copyright 2011 The X Authors (https://example.org/x), with Reserved Font Name \"X\".",
            &["The X Authors"],
        );
        line(
            "Copyright: 2004 Kungliga Tekniska Högskolan",
            &["Kungliga Tekniska Högskolan"],
        );
    }

    #[test]
    fn several_in_a_line() {
        line(
            "Copyright (c) 2014-2022 Ana Lima, Bo Ek",
            &["Ana Lima", "Bo Ek"],
        );
        line(
            "Copyright (c) 2019 Ana Lima, 2021 Bo Ek",
            &["Ana Lima", "Bo Ek"],
        );
        line("Copyright 2019 Ana Lima and Bo Ek", &["Ana Lima", "Bo Ek"]);
        line(
            "Copyright 2010 Ana Lima, Bo Ek, and Foo Tools, Inc.",
            &["Ana Lima", "Bo Ek", "Foo Tools, Inc."],
        );
        line(
            "Copyright 2010 Johnson and Johnson",
            &["Johnson and Johnson"],
        );
        line(
            "Copyright 2010 Ana Lima\nCopyright 2012 ana  lima.",
            &["Ana Lima"],
        );
    }

    #[test]
    fn lines_without_names() {
        for text in [
            "The above copyright notice and this permission notice shall be included in",
            "Copyright and Related Rights include, but are not",
            "copyright notice, this list of conditions and the following disclaimer.",
            "COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY",
            "COPYRIGHT AND PERMISSION NOTICE",
            "Copyright [yyyy] [name of copyright owner]",
            "Copyright (C) <year>  <name of author>",
            "Copyrights in the project are retained by their contributors.",
            "No copyright assignment is required to contribute.",
            "(c) You must retain, in the Source form of any Derivative Works",
            "that You distribute, all copyright, patent, trademark, and",
            "Copyright (c) 2015",
            "Copyright",
            "",
        ] {
            line(text, &[]);
        }
        let gpl = "Copyright (C) 2007 Free Software Foundation, Inc. <https://fsf.org/>\n\
                   Everyone is permitted to copy and distribute verbatim copies\n";
        line(gpl, &[]);
    }

    #[test]
    fn the_same_name_in_different_spellings() {
        assert_eq!(key("Google Inc."), key("google, inc"));
        assert_eq!(
            key("The Rust Project Developers"),
            key("Rust project developers")
        );
        assert_ne!(key("Ana Lima"), key("Ana Limar"));
    }

    #[test]
    fn fields_and_authors() {
        assert_eq!(clean("2010-2012, Ana Lima <ana@example.org>"), ["Ana Lima"]);
        assert_eq!(clean("Ana Lima <ana@example.org>"), ["Ana Lima"]);
        assert_eq!(clean("1995-1998, Ana Lima, Bo Ek"), ["Ana Lima", "Bo Ek"]);
        assert_eq!(clean("2005,2007-2020 Nokia"), ["Nokia"]);
        assert!(clean("ana@example.org").is_empty());
    }

    #[test]
    fn nothing_makes_it_fail() {
        for text in [
            "Copyright ©ü (",
            "© 20ü <",
            "copyright\u{130}(c)\u{130}",
            "(c)(c)(c) 1 ,,,",
        ] {
            of_text(text);
            clean(text);
        }
    }
}
