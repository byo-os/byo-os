//! How text is cut into words, in the same way for the index and for what someone looks for.
//!
//! SQLite cuts at spaces and signs, which finds nothing in Chinese, Japanese and Korean text. So these are written as
//! pairs that overlap: `東京都` as `東京 京都 都`. Looking for `東京都` is looking for its pairs in a row.

use std::borrow::Cow;

use byo_kit::find::simplify;
use icu_normalizer::ComposingNormalizerBorrowed;

/// How many words are around the one that was found
const AROUND: usize = 6;

/// Letters that are written without spaces between words
pub fn is_joined(c: char) -> bool {
    matches!(c,
        '\u{1100}'..='\u{11ff}'
        | '\u{3005}'..='\u{3007}'
        | '\u{3041}'..='\u{3096}'
        | '\u{309d}'..='\u{309f}'
        | '\u{30a1}'..='\u{30fa}'
        | '\u{30fc}'..='\u{30ff}'
        | '\u{3131}'..='\u{318e}'
        | '\u{31f0}'..='\u{31ff}'
        | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}'
        | '\u{a960}'..='\u{a97c}'
        | '\u{ac00}'..='\u{d7a3}'
        | '\u{f900}'..='\u{faff}'
        | '\u{ff66}'..='\u{ff9f}'
        | '\u{20000}'..='\u{323af}')
}

/// The same letters written in the same way. Names of files from a Mac have their accents apart.
pub fn plain(text: &str) -> Cow<'_, str> {
    let text = ComposingNormalizerBorrowed::new_nfc().normalize(text);
    match text.contains(['ß', 'ẞ', 'İ', '\0']) {
        false => text,
        true => {
            let text = text.replace(['ß', 'ẞ'], "ss");
            Cow::Owned(text.replace('İ', "I").replace('\0', " "))
        }
    }
}

/// For comparing: small letters without accents
pub fn folded(text: &str) -> String {
    simplify(&plain(text))
}

/// What is written into the index
pub fn for_index(text: &str) -> String {
    let text = plain(text);
    let mut out = String::with_capacity(text.len() + 16);
    pairs(&text, true, &mut out);
    out
}

/// `is_whole` also writes the last letter of each run alone, so that a single one is found.
fn pairs(text: &str, is_whole: bool, out: &mut String) {
    let mut last: Option<char> = None;
    let mut is_pair = false;
    for c in text.chars() {
        match (is_joined(c), last) {
            (true, None) => {
                out.push(' ');
                (last, is_pair) = (Some(c), false);
            }
            (true, Some(before)) => {
                out.extend([before, c, ' ']);
                (last, is_pair) = (Some(c), true);
            }
            (false, before) => {
                if let Some(before) = before {
                    out.extend([before, ' ']);
                    last = None;
                }
                out.push(c);
            }
        }
    }
    if let Some(c) = last
        && (is_whole || !is_pair)
    {
        out.push(c);
    }
}

/// The text of something to look for, for FTS5, with a `*` if it may go on. It is always in quotes, so nothing in it can
/// mean anything else. `None` if there is nothing in it to look for.
pub fn for_query(text: &str, is_open: bool) -> Option<String> {
    let text = plain(text).replace('"', " ");
    if !text.contains(char::is_alphanumeric) {
        return None;
    }
    let mut out = String::from("\"");
    pairs(text.trim(), false, &mut out);
    out.push('"');
    // A single letter without spaces is the beginning of many pairs.
    let mut end = text.trim_end().chars().rev();
    let is_single = end.next().is_some_and(is_joined) && !end.next().is_some_and(is_joined);
    if is_open || is_single {
        out.push('*');
    }
    Some(out)
}

/// Whether there is enough of a word to look for all that begin with it
pub fn is_long_enough(word: &str) -> bool {
    word.contains(is_joined) || word.chars().filter(|c| c.is_alphanumeric()).count() >= 3
}

/// One line with the words around the first of those that are looked for. They have to be [`folded`].
pub fn snippet(text: &str, wanted: &[String]) -> String {
    // The first part of a phrase is enough to find it.
    let firsts: Vec<&str> = wanted
        .iter()
        .filter_map(|w| {
            w.split(|c: char| !c.is_alphanumeric())
                .find(|p| !p.is_empty())
        })
        .collect();
    let mut words: std::collections::VecDeque<&str> = std::collections::VecDeque::new();
    let mut after = None;
    let mut is_cut = false;
    let mut out: Vec<&str> = Vec::new();
    for word in text.split_whitespace() {
        // Nobody reads such a long one, and it may be data.
        let word = &word[..word.floor_char_boundary(80)];
        if let Some(left) = after {
            if left == 0 {
                out.push("…");
                break;
            }
            out.push(word);
            after = Some(left - 1);
            continue;
        }
        let plain = folded(word);
        let is_it = |f: &&str| match f.contains(is_joined) {
            true => plain.contains(*f),
            false => {
                let mut parts = plain.split(|c: char| !c.is_alphanumeric());
                parts.any(|p| p.starts_with(*f))
            }
        };
        if firsts.iter().any(is_it) {
            if is_cut {
                out.push("…");
            }
            out.extend(words.iter());
            out.push(word);
            after = Some(AROUND);
        } else {
            words.push_back(word);
            if words.len() > AROUND {
                words.pop_front();
                is_cut = true;
            }
        }
    }
    let line = out.join(" ").replace("… ", "…").replace(" …", "…");
    line.chars().filter(|c| !c.is_control()).take(300).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_of_letters() {
        assert_eq!(for_index("東京都").trim(), "東京 京都 都");
        assert_eq!(for_index("a東b"), "a 東 b");
        assert_eq!(for_query("東京都", false).unwrap(), "\" 東京 京都 \"");
        assert_eq!(for_query("東京", true).unwrap(), "\" 東京 \"*");
        assert_eq!(for_query("京", false).unwrap(), "\" 京\"*");
        assert_eq!(for_query("東京 abc", false).unwrap(), "\" 東京 京  abc\"");
    }

    #[test]
    fn nothing_of_people_means_anything() {
        for text in ["\"", "*", "^", " - ", "()", ""] {
            assert_eq!(for_query(text, true), None, "{text}");
        }
        assert_eq!(for_query("NEAR(a\" b*", false).unwrap(), "\"NEAR(a  b*\"");
        assert_eq!(for_query("a\0b", false).unwrap(), "\"a b\"");
    }

    #[test]
    fn the_same_letters() {
        assert_eq!(folded("Cafe\u{301}"), "cafe");
        assert_eq!(folded("Straße"), "strasse");
        assert_eq!(folded("İstanbul"), "istanbul");
    }

    #[test]
    fn words_around() {
        let text = "one two three four five six seven eight nine\nten eleven twelve thirteen fourteen fifteen sixteen seventeen";
        let line = snippet(text, &["nin".into()]);
        assert_eq!(
            line,
            "…three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen…"
        );
        assert_eq!(snippet("a Straße", &["strasse".into()]), "a Straße");
        assert_eq!(snippet("a b", &["c".into()]), "");
        assert_eq!(
            snippet("我们的会议记录在这里", &["记录".into()]),
            "我们的会议记录在这里"
        );
    }
}
