//! What is read at once: a text in sentences, and about when each word of them is heard.

/// Longer ones are read in parts, so that the first of them is there soon.
const LONGEST: usize = 280;

/// A sentence, or a part of a long one
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub text: String,
    pub words: Vec<Word>,
}

/// All places are in characters of the whole text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Word {
    pub from: usize,
    pub to: usize,
    /// Which share of the sentence is over when it begins. No engine says that, so it is only about right.
    pub start: f64,
}

fn ends_sentence(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '…' | ':')
}

/// Those of Chinese and Japanese need no space after them.
fn ends_wide_sentence(c: char) -> bool {
    matches!(c, '。' | '！' | '？')
}

fn is_closing(c: char) -> bool {
    matches!(c, '"' | '\'' | '”' | '’' | '»' | ')' | ']' | '」' | '』')
}

/// Languages that don't have spaces between words
fn is_wide(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}')
}

/// Where the sentence that begins at `start` ends
fn end_of(all: &[char], start: usize) -> usize {
    let mut space = None;
    let mut i = start;
    while i < all.len() {
        let c = all[i];
        if c == '\n' {
            return i;
        }
        if ends_sentence(c) || ends_wide_sentence(c) {
            let mut end = i + 1;
            while end < all.len() && (is_closing(all[end]) || ends_sentence(all[end])) {
                end += 1;
            }
            let is_alone = all.get(end).is_none_or(|c| c.is_whitespace());
            if is_alone || ends_wide_sentence(c) {
                return end;
            }
        }
        if c.is_whitespace() {
            space = Some(i);
        }
        if i - start >= LONGEST {
            return space.filter(|s| *s > start).unwrap_or(i);
        }
        i += 1;
    }
    all.len()
}

/// About how long a word takes, compared to others
fn weight(word: &[char]) -> f64 {
    let one = |c: &char| match c {
        c if is_wide(*c) => 2.5,
        // Each is a word of its own.
        '0'..='9' => 3.0,
        c if c.is_alphanumeric() => 1.0,
        _ => 0.0,
    };
    let pause = match word.last() {
        Some(',' | ';' | ':' | '–' | '—' | '、' | '，') => 4.0,
        _ => 0.0,
    };
    word.iter().map(one).sum::<f64>() + 1.5 + pause
}

/// Where the words of a sentence are
fn words(all: &[char], start: usize, end: usize) -> Vec<Word> {
    let mut found: Vec<(usize, usize)> = Vec::new();
    let mut is_open = false;
    for (i, c) in all.iter().enumerate().take(end).skip(start) {
        if c.is_whitespace() {
            is_open = false;
        } else if is_wide(*c) {
            found.push((i, i + 1));
            is_open = false;
        } else if is_open {
            found.last_mut().expect("it is open").1 = i + 1;
        } else {
            found.push((i, i + 1));
            is_open = true;
        }
    }
    let weights: Vec<f64> = found.iter().map(|(a, b)| weight(&all[*a..*b])).collect();
    let sum: f64 = weights.iter().sum();
    let mut before = 0.0;
    let both = found.into_iter().zip(weights);
    both.map(|((from, to), weight)| {
        let start = before / sum;
        before += weight;
        Word { from, to, start }
    })
    .collect()
}

/// All that there is to read. What has no letters or numbers is left out.
pub fn pieces(text: &str) -> Vec<Piece> {
    let all: Vec<char> = text.chars().collect();
    let mut pieces = Vec::new();
    let mut start = 0;
    while start < all.len() {
        if all[start].is_whitespace() {
            start += 1;
            continue;
        }
        let end = end_of(&all, start).max(start + 1);
        let part = &all[start..end];
        if part.iter().any(|c| c.is_alphanumeric()) {
            pieces.push(Piece {
                text: speakable(part),
                words: words(&all, start, end),
            });
        }
        start = end;
    }
    pieces
}

/// The same without what engines would take for commands, such as `[[volm 0]]`
fn speakable(part: &[char]) -> String {
    let clean = |c: &char| if c.is_control() { ' ' } else { *c };
    let mut text: String = part.iter().map(clean).collect();
    for sign in ["[[", "]]"] {
        while text.contains(sign) {
            text = text.replace(sign, " ");
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(text: &str) -> Vec<String> {
        pieces(text).into_iter().map(|p| p.text).collect()
    }

    #[test]
    fn sentences() {
        assert_eq!(
            texts("It costs 3.50. “Really?” she said.\n\n* * *\nYes"),
            ["It costs 3.50.", "“Really?”", "she said.", "Yes"]
        );
        assert_eq!(texts("東京です。大阪です。"), ["東京です。", "大阪です。"]);
        assert!(texts(" \n--- ").is_empty());
    }

    #[test]
    fn long_ones_are_read_in_parts() {
        let text = "word ".repeat(200);
        let all = texts(&text);
        assert!(all.len() > 3 && all.iter().all(|t| t.chars().count() <= LONGEST + 1));
        assert!(
            all.iter()
                .all(|t| t.starts_with("word") && t.trim_end().ends_with("word"))
        );
        assert!(texts(&"x".repeat(1000)).len() >= 3);
    }

    #[test]
    fn places_of_words() {
        let all = pieces("Ä b.\nOne, two");
        let places: Vec<_> = all[1].words.iter().map(|w| (w.from, w.to)).collect();
        assert_eq!(places, [(5, 9), (10, 13)]);
        let starts: Vec<_> = all[1].words.iter().map(|w| w.start).collect();
        // There is a pause after the comma.
        assert!(
            starts[0] == 0.0 && starts[1] > 0.6 && starts[1] < 1.0,
            "{starts:?}"
        );
        assert_eq!(pieces("東京")[0].words.len(), 2);
    }

    #[test]
    fn nothing_is_a_command() {
        assert_eq!(texts("a [[volm 0]] b"), ["a  volm 0  b"]);
        assert!(!texts("a [[[[x]]]] b")[0].contains("[["));
        assert_eq!(texts("a\u{1b}b"), ["a b"]);
    }
}
