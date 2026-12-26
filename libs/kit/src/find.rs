//! Finding things by what someone types.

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

/// Without accents, so that `calculo` finds "Cálculo". Only those of Latin letters matter.
pub fn simplify(text: &str) -> String {
    let plain = |c: char| match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'è'..='ë' | 'ē' | 'ę' | 'ě' => 'e',
        'ì'..='ï' | 'ī' | 'ı' => 'i',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ś' | 'š' | 'ş' => 's',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        c => c,
    };
    text.to_lowercase().chars().map(plain).collect()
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

/// As people would sort them: `a2` before `A10`.
pub fn compare_names(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        let (Some(&c), Some(&d)) = (x.peek(), y.peek()) else {
            let order = x.peek().is_some().cmp(&y.peek().is_some());
            return order.then_with(|| a.cmp(b));
        };
        let order = if c.is_ascii_digit() && d.is_ascii_digit() {
            let number = |chars: &mut std::iter::Peekable<std::str::Chars>| {
                let digits = std::iter::from_fn(|| chars.next_if(char::is_ascii_digit));
                let digits: String = digits.collect();
                digits.trim_start_matches('0').to_owned()
            };
            let (m, n) = (number(&mut x), number(&mut y));
            m.len().cmp(&n.len()).then(m.cmp(&n))
        } else {
            x.next();
            y.next();
            c.to_lowercase().cmp(d.to_lowercase())
        };
        if order.is_ne() {
            return order;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
