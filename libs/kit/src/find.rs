//! Finding things by what someone types.

use unicode_normalization::UnicodeNormalization;

/// How well `text` fits `query`, which is in small letters. `None` if it doesn't.
fn score(text: &str, query: &str) -> Option<u32> {
    let text = simplify(text);
    if text == query {
        return Some(100);
    }
    if text.starts_with(query) {
        // "Files" before "File Manager Settings"
        return Some(80 + (15 * query.len() / text.len()) as u32);
    }
    let is_start = |i: usize| !text[..i].ends_with(char::is_alphanumeric);
    if text.match_indices(query).any(|(i, _)| is_start(i)) {
        return Some(75);
    }
    if text.contains(query) {
        return Some(50);
    }
    // First letters of words, as in `lw` for "LibreOffice Writer"
    let mut before = ' ';
    let mut starts = String::new();
    for c in text.chars() {
        if c.is_alphanumeric() && !before.is_alphanumeric() {
            starts.push(c);
        }
        before = c;
    }
    (query.len() > 1 && starts.starts_with(query)).then_some(60)
}

/// A small letter without what is above, below or through it, if it is Latin or Greek: `a` for `ấ`. Also one for letters of other
/// scripts that people type in place of each other.
pub(crate) fn plain(letter: char) -> char {
    match letter {
        ..='\u{7f}' => letter,
        'ß' => 's',
        'ø' => 'o',
        'æ' => 'a',
        'œ' => 'o',
        'ł' => 'l',
        'đ' | 'ð' => 'd',
        'þ' => 't',
        'ħ' => 'h',
        'ŧ' => 't',
        'ı' => 'i',
        'ə' => 'e',
        'ς' => 'σ',
        'ё' => 'е',
        // Arabic: letters with a hamza or without, and those of Persian
        'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
        'ى' | 'ی' => 'ي',
        'ک' => 'ك',
        'ة' => 'ه',
        // Katakana, such as フ, as hiragana
        'ァ'..='ヶ' => char::from_u32(letter as u32 - 0x60).unwrap_or(letter),
        // Wide Latin letters and digits
        '！'..='～' => {
            let narrow = char::from_u32(letter as u32 - 0xfee0).unwrap_or(letter);
            narrow.to_ascii_lowercase()
        }
        _ => match letter.nfd().next() {
            Some(base) if base.is_ascii() || ('α'..='ω').contains(&base) => base,
            _ => letter,
        },
    }
}

/// Marks that most people don't write: points of Hebrew and Arabic, and what was left over from a capital such as `İ`
fn is_mark(letter: char) -> bool {
    matches!(letter, '\u{300}'..='\u{36f}' | '\u{591}'..='\u{5bd}' | '\u{5bf}'..='\u{5c7}' | '\u{640}' | '\u{64b}'..='\u{65f}' | '\u{670}')
}

/// Small letters, each with its accents in one character, however it was written. Names of files on a Mac have them apart.
pub(crate) fn composed(text: &str) -> Vec<char> {
    text.nfc()
        .flat_map(char::to_lowercase)
        .filter(|c| !is_mark(*c))
        .collect()
}

/// In small letters, without accents and so on, so that `calculo` finds "Cálculo", and `ふぁいる` "ファイル"
pub fn simplify(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    composed(text).into_iter().map(plain).collect()
}

/// The words of `query` have to fit any of `texts`, the most important of which come first.
pub fn rank(texts: &[&str], query: &str) -> Option<u32> {
    let query = simplify(query.trim());
    let best = |word: &str| {
        let scores = texts.iter().enumerate().filter_map(|(i, text)| {
            let score = score(text, word)?;
            Some(score.saturating_sub(20 * i as u32).max(1))
        });
        scores.max()
    };
    if let Some(score) = best(&query) {
        return Some(score * 2);
    }
    let mut total = 0;
    let mut count = 0;
    for word in query.split_whitespace() {
        total += best(word)?;
        count += 1;
    }
    (count > 0).then(|| total / count)
}

/// As people would sort them, in the language that they have chosen: `a2` before `A10`, and “Äpfel” next to “Apfel” in German, but after “Z” in Swedish
pub fn compare_names(a: &str, b: &str) -> std::cmp::Ordering {
    crate::localized::alphabet().compare(a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ways_to_write_the_same() {
        let same = |a: &str, b: &str| assert_eq!(simplify(a), simplify(b), "{a} {b}");
        same("Cálculo", "ca\u{301}lculo");
        same("Đặt Lại", "dat lai");
        same("İstanbul", "istanbul");
        same("ISPARTA", "ısparta");
        same("Άλφα", "αλφα");
        same("ファイル", "ふぁいる");
        same("ＡＢＣ１", "abc1");
        same("إعدادات", "اعدادات");
        same("مُحَمَّد", "محمد");
        same("שָׁלוֹם", "שלום");
        same("Ёлка", "елка");
        // These are letters of their own.
        assert_ne!(simplify("й"), simplify("и"));
        assert_ne!(simplify("が"), simplify("か"));
    }

    #[test]
    fn the_best_comes_first() {
        let rank = |texts: &[&str], query| rank(texts, query).unwrap_or(0);
        let order = [
            rank(&["Files"], "files"),
            rank(&["File roller"], "file"),
            rank(&["My files"], "file"),
            rank(&["LibreOffice Writer"], "lw"),
            rank(&["Profiles"], "file"),
            rank(&["Nautilus", "File manager"], "roller file"),
        ];
        assert!(order.is_sorted_by(|a, b| a > b), "{order:?}");
        assert_eq!(order[5], 0);
        assert!(rank(&["Cálculo"], "calculo") > 0 && rank(&["Calculo"], "CÁLC") > 0);
        assert!(rank(&["Firefox", "Web browser"], "browser fire") > 0);
    }
}
