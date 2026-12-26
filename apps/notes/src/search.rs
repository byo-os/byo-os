//! Finding notes by what is in them.

/// How much is shown before what was found
const BEFORE: usize = 24;

/// How much is shown altogether
const SHOWN: usize = 160;

/// Without large letters and accents, and with as many characters as before, so that places in it
/// are places in the text, too
pub fn fold(text: &str) -> String {
    text.chars().map(fold_one).collect()
}

fn fold_one(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    let simple = byo_kit::find::simplify(c.encode_utf8(&mut [0; 4]));
    simple.chars().next().unwrap_or(c)
}

/// The words that someone looks for, all of which have to be there
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query(Vec<String>);

impl Query {
    pub fn new(text: &str) -> Self {
        Self(fold(text).split_whitespace().map(str::to_owned).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether it is about a text that was folded before
    pub fn finds(&self, folded: &str) -> bool {
        self.0.iter().all(|w| folded.contains(w.as_str()))
    }

    /// What is around the first of the words, on a single line, and `spans` with `class` for all of
    /// them. The first line isn't looked at if they are somewhere else as well, as that is
    /// shown anyway.
    pub fn excerpt(&self, text: &str, folded: &str, class: &str) -> (String, String) {
        let title = folded.trim_start();
        let start = folded.len() - title.len();
        let start = start + title.find('\n').unwrap_or(title.len());
        let first = |from: usize| {
            let places = self
                .0
                .iter()
                .filter_map(|w| folded[from..].find(w.as_str()));
            places.min().map(|i| from + i)
        };
        let found = first(start).unwrap_or(start);
        let found = folded[..found].chars().count();
        let from = found.saturating_sub(BEFORE);
        // From the start of a word on
        let mut before = text.chars().skip(from).take(found - from);
        let cut = match from {
            0 => 0,
            _ => before.position(char::is_whitespace).map_or(0, |i| i + 1),
        };
        let from = (from + cut).max(folded[..start].chars().count());
        let part = |text: &str| -> String { text.chars().skip(from).take(SHOWN).collect() };
        let (shown, folded) = (part(text), part(folded));
        let blank = shown.chars().take_while(|c| c.is_whitespace()).count();
        let sign = |c: char| if c.is_whitespace() { ' ' } else { c };
        let shown: String = shown.chars().skip(blank).map(sign).collect();
        let folded: String = folded.chars().skip(blank).collect();
        let mut spans = Vec::new();
        for word in &self.0 {
            let length = word.chars().count();
            for (at, _) in folded.match_indices(word.as_str()) {
                let at = folded[..at].chars().count();
                spans.push(format!("{at}-{} {class}", at + length));
            }
        }
        (shown.trim_end().to_owned(), spans.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        let folded = fold("Crème BRÛLÉE\nwith İce");
        assert_eq!(folded.chars().count(), 21);
        let finds = |text| Query::new(text).finds(&folded);
        assert!(finds("creme") && finds("ICE brul") && finds(""));
        assert!(!finds("creme cake"));
    }

    #[test]
    fn excerpts() {
        let text =
            "Cakes\nThere is one that I like more than all the others:\nCrème brûlée, of course";
        let folded = fold(text);
        let excerpt = |query: &str| Query::new(query).excerpt(text, &folded, "x");
        let (shown, spans) = excerpt("creme course");
        assert_eq!(shown, "than all the others: Crème brûlée, of course");
        assert_eq!(spans, "21-26 x, 38-44 x");
        // Only in the title
        let (shown, spans) = excerpt("cakes");
        assert!(shown.starts_with("There is one") && spans.is_empty());
        let (shown, _) = excerpt("nothing");
        assert!(shown.starts_with("There is one"));
        assert_eq!(Query::new("a").excerpt("", "", "x"), Default::default());
    }
}
