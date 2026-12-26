//! Finding something in text. All places are numbers of characters.

/// More than this can't be counted by anyone.
const MOST: usize = 100_000;

/// The same letter whether it is large or small. Those that become several stay as they are, so that
/// everything is still where it was.
fn fold(c: char) -> char {
    let mut small = c.to_lowercase();
    match (small.next(), small.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

/// All places where `sought` is, which don't overlap
pub fn all(text: &str, sought: &str, has_case: bool) -> Vec<(usize, usize)> {
    if sought.is_empty() {
        return Vec::new();
    }
    let len = sought.chars().count();
    let folded = |text: &str| -> String { text.chars().map(fold).collect() };
    let (small, sought) = match has_case {
        true => (None, sought.to_owned()),
        false => (Some(folded(text)), folded(sought)),
    };
    let text = small.as_deref().unwrap_or(text);
    let (mut byte, mut at) = (0, 0);
    let found = text.match_indices(&sought).take(MOST).map(|(start, _)| {
        at += text[byte..start].chars().count();
        byte = start;
        (at, at + len)
    });
    found.collect()
}

/// The one to go to from somewhere, and around the end if there is none
pub fn next(all: &[(usize, usize)], from: usize) -> Option<usize> {
    let at = all.partition_point(|(start, _)| *start < from);
    (!all.is_empty()).then_some(if at == all.len() { 0 } else { at })
}

/// The last one that ends before a place
pub fn previous(all: &[(usize, usize)], before: usize) -> Option<usize> {
    let count = all.partition_point(|(_, end)| *end <= before);
    count.checked_sub(1).or(all.len().checked_sub(1))
}

/// `3-5, 9-11`, as fields want it: some of them, around one
pub fn ranges(all: &[(usize, usize)], around: usize, most: usize) -> String {
    let from = around.saturating_sub(most / 2).min(all.len());
    let some = all[from..].iter().take(most);
    let some: Vec<_> = some.map(|(from, to)| format!("{from}-{to}")).collect();
    some.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finding() {
        let text = "Één één\nİ een één";
        assert_eq!(all(text, "één", false), [(0, 3), (4, 7), (14, 17)]);
        assert_eq!(all(text, "één", true), [(4, 7), (14, 17)]);
        assert!(all(text, "", true).is_empty());
        assert_eq!(all("aaaa", "aa", true), [(0, 2), (2, 4)]);
    }

    #[test]
    fn going_around() {
        let all = [(0, 2), (4, 6), (8, 10)];
        assert_eq!(next(&all, 0), Some(0));
        assert_eq!(next(&all, 1), Some(1));
        assert_eq!(next(&all, 9), Some(0));
        assert_eq!(previous(&all, 8), Some(1));
        assert_eq!(previous(&all, 1), Some(2));
        assert_eq!((next(&[], 0), previous(&[], 5)), (None, None));
        assert_eq!(ranges(&all, 2, 2), "4-6, 8-10");
        assert_eq!(ranges(&[], 0, 2), "");
    }
}
