//! What someone looks for: words, `"a phrase"`, `-not`, `a OR b`, and conditions such as `kind:pdf` or `date:last-week`.
//! Plain words are always enough, and what isn't known is just text, such as `C:`.

use jiff::civil::{Date, Weekday};

use crate::dates::{self, Days};
use crate::kinds::Kind;
use crate::words::{folded, for_query, is_long_enough};

/// Nobody types more than that.
const LONGEST: usize = 1000;
const MOST_TERMS: usize = 32;

/// Where a term has to be
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Place {
    #[default]
    Anywhere,
    Name,
    /// Who made it, or whom it is from
    Person,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Term {
    /// As it was typed
    pub text: String,
    /// For comparing with names, see [`folded`]
    pub plain: String,
    pub place: Place,
    /// The last word may not be finished.
    pub is_open: bool,
}

/// What isn't about words
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    /// One of these, unless there are none
    pub kinds: Vec<Kind>,
    pub not_kinds: Vec<Kind>,
    /// Names of folders that it is in, see [`folded`]
    pub folders: Vec<String>,
    pub larger: Option<i64>,
    pub smaller: Option<i64>,
    pub changed: Option<Days>,
    pub taken: Option<Days>,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn has_kind(&self, kind: Kind) -> bool {
        (self.kinds.is_empty() || self.kinds.contains(&kind)) && !self.not_kinds.contains(&kind)
    }

    /// Whether something that isn't a file could fit
    pub fn allows_items(&self) -> bool {
        self.folders.is_empty()
            && self.larger.is_none()
            && self.smaller.is_none()
            && self.taken.is_none()
            && (self.kinds.is_empty() || self.kinds.iter().any(|k| !k.is_file()))
    }

    pub fn allows_files(&self) -> bool {
        self.kinds.is_empty() || self.kinds.iter().any(|k| k.is_file())
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    /// One of each group has to be there.
    pub all: Vec<Vec<Term>>,
    pub not: Vec<Term>,
    pub filter: Filter,
    /// All that was typed, without conditions, see [`folded`]
    pub whole: String,
}

/// A part of what was typed
struct Piece {
    /// `kind` in `kind:pdf`
    key: Option<String>,
    text: String,
    is_not: bool,
    is_quoted: bool,
}

fn is_quote(c: char) -> bool {
    matches!(c, '"' | '“' | '”' | '„' | '«' | '»')
}

fn pieces(text: &str) -> Vec<Piece> {
    let mut found = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() && found.len() < MOST_TERMS {
        let mut piece = Piece {
            key: None,
            text: String::new(),
            is_not: false,
            is_quoted: false,
        };
        // A lone minus is only a sign.
        if let Some(after) = rest.strip_prefix('-')
            && after.starts_with(|c: char| c.is_alphanumeric() || is_quote(c))
        {
            piece.is_not = true;
            rest = after;
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || is_quote(c))
            .unwrap_or(rest.len());
        if let Some((key, _)) = rest[..end].split_once(':')
            && is_key(&key.to_lowercase())
        {
            piece.key = Some(key.to_lowercase());
            rest = &rest[key.len() + 1..];
        }
        if let Some(after) = rest.strip_prefix(is_quote) {
            let end = after.find(is_quote).unwrap_or(after.len());
            after[..end].clone_into(&mut piece.text);
            piece.is_quoted = true;
            rest = after[end..].trim_start_matches(is_quote);
        } else {
            let end = rest
                .find(|c: char| c.is_whitespace() || is_quote(c))
                .unwrap_or(rest.len());
            rest[..end].clone_into(&mut piece.text);
            rest = &rest[end..];
        }
        rest = rest.trim_start();
        found.push(piece);
    }
    found
}

fn is_key(key: &str) -> bool {
    matches!(
        key,
        "kind"
            | "type"
            | "name"
            | "author"
            | "from"
            | "to"
            | "in"
            | "size"
            | "date"
            | "modified"
            | "changed"
            | "taken"
    )
}

/// `>10mb` as `(true, 10000000)`
fn size(text: &str) -> Option<(bool, i64)> {
    let (is_more, rest) = match text.strip_prefix(['>', '<']) {
        Some(rest) => (text.starts_with('>'), rest.trim_start_matches('=')),
        None => (true, text),
    };
    let rest = rest.trim().to_lowercase();
    let at = rest
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(rest.len());
    let number: f64 = rest[..at].parse().ok()?;
    let unit = match rest[at..].trim() {
        "" | "b" => 1.0,
        "k" | "kb" => 1e3,
        "m" | "mb" => 1e6,
        "g" | "gb" => 1e9,
        "t" | "tb" => 1e12,
        _ => return None,
    };
    let bytes = number * unit;
    (bytes.is_finite() && bytes < 1e18).then_some((is_more, bytes as i64))
}

impl Query {
    pub fn parse(text: &str, today: Date, first_day: Weekday) -> Self {
        let text = &text[..text.floor_char_boundary(LONGEST)];
        let is_finished = text.ends_with(char::is_whitespace);
        let mut query = Self::default();
        let pieces = pieces(text);
        let count = pieces.len();
        let mut whole = Vec::new();
        let mut is_or = false;
        for (at, piece) in pieces.into_iter().enumerate() {
            let is_last = at + 1 == count;
            if piece.key.is_none() && !piece.is_quoted && !piece.is_not && piece.text == "OR" {
                is_or = !query.all.is_empty() && !is_last;
                continue;
            }
            if query.condition(&piece, today, first_day) {
                continue;
            }
            let (place, text) = match piece.key.as_deref() {
                Some("name") => (Place::Name, piece.text),
                Some("author" | "from" | "to") => (Place::Person, piece.text),
                // It isn't a condition that makes sense, so it is text.
                Some(key) => (Place::Anywhere, format!("{key}:{}", piece.text)),
                None => (Place::Anywhere, piece.text),
            };
            let plain = folded(text.trim());
            if plain.is_empty() {
                continue;
            }
            let term = Term {
                text,
                plain,
                place,
                is_open: is_last && !piece.is_quoted && !is_finished,
            };
            if piece.is_not {
                query.not.push(term);
                continue;
            }
            if place == Place::Anywhere {
                whole.push(term.plain.clone());
            }
            match query.all.last_mut() {
                Some(group) if is_or => group.push(term),
                _ => query.all.push(vec![term]),
            }
            is_or = false;
        }
        query.whole = whole.join(" ");
        query
    }

    /// Returns whether it was one.
    fn condition(&mut self, piece: &Piece, today: Date, first_day: Weekday) -> bool {
        let Some(key) = piece.key.as_deref() else {
            return false;
        };
        let text = piece.text.as_str();
        match key {
            "kind" | "type" => {
                let Some(kinds) = Kind::parse(text) else {
                    return false;
                };
                let list = match piece.is_not {
                    true => &mut self.filter.not_kinds,
                    false => &mut self.filter.kinds,
                };
                list.extend(kinds);
            }
            _ if piece.is_not => return false,
            "in" => {
                let folder = folded(text.trim_matches('/'));
                if folder.is_empty() {
                    return false;
                }
                self.filter.folders.push(folder);
            }
            "size" => match size(text) {
                Some((true, bytes)) => self.filter.larger = Some(bytes),
                Some((false, bytes)) => self.filter.smaller = Some(bytes),
                None => return false,
            },
            "date" | "modified" | "changed" | "taken" => {
                let Some(days) = dates::parse(text, today, first_day) else {
                    return false;
                };
                match key {
                    "taken" => self.filter.taken = Some(days),
                    _ => self.filter.changed = Some(days),
                }
            }
            _ => return false,
        }
        true
    }

    /// Nothing was asked for.
    pub fn is_empty(&self) -> bool {
        self.all.is_empty() && self.filter.is_empty()
    }

    pub fn terms(&self) -> impl Iterator<Item = &Term> {
        self.all.iter().flatten()
    }

    /// What FTS5 looks for. `None` if this can't be answered by it, or it would find half of everything.
    pub fn for_words(&self) -> Option<String> {
        if self.terms().any(|t| t.place == Place::Name) {
            return None;
        }
        if !self.terms().any(|t| is_long_enough(&t.plain)) {
            return None;
        }
        let one = |term: &Term| {
            // Too many words begin with only two letters.
            let is_open = term.is_open && is_long_enough(&term.plain);
            let text = for_query(&term.text, is_open)?;
            Some(match term.place {
                Place::Person => format!("author : {text}"),
                _ => text,
            })
        };
        let mut groups = Vec::new();
        for group in &self.all {
            let terms: Vec<String> = group.iter().filter_map(one).collect();
            // Signs alone aren't in the index, but the rest can be.
            if !terms.is_empty() {
                groups.push(format!("({})", terms.join(" OR ")));
            }
        }
        if groups.is_empty() {
            return None;
        }
        let mut all = groups.join(" AND ");
        let not = self.for_not();
        if let Some(not) = not {
            all = format!("({all}) NOT ({not})");
        }
        Some(all)
    }

    /// The words that may not be there
    pub fn for_not(&self) -> Option<String> {
        let not = self.not.iter().filter_map(|t| for_query(&t.text, false));
        let not: Vec<String> = not.collect();
        (!not.is_empty()).then(|| not.join(" OR "))
    }

    /// Whether the last word isn't finished, and so short that many others begin like it
    pub fn is_vague(&self) -> bool {
        let last = self.all.last().and_then(|g| g.last());
        last.is_some_and(|t| t.is_open && t.plain.chars().count() < 4)
    }
}

/// What someone may have meant by “PDFs from last week”: `kind:pdf date:last-week`
pub fn suggest(text: &str) -> Option<String> {
    const TIMES: [&str; 8] = [
        "last week",
        "this week",
        "last month",
        "this month",
        "last year",
        "this year",
        "yesterday",
        "today",
    ];
    if text.len() > 100 || text.contains([':', '"', '-']) {
        return None;
    }
    let mut words: Vec<&str> = text.split_whitespace().collect();
    let lower = words.join(" ").to_lowercase();
    let mut date = None;
    for time in TIMES {
        let count = time.split(' ').count();
        if words.len() > count && lower.ends_with(&format!(" {time}")) {
            words.truncate(words.len() - count);
            date = Some(time.replace(' ', "-"));
            break;
        }
    }
    let is_small = |w: &&str| {
        matches!(
            w.to_lowercase().as_str(),
            "from" | "of" | "since" | "modified" | "changed"
        )
    };
    while date.is_some() && words.last().is_some_and(is_small) {
        words.pop();
    }
    // Only in the plural, as in “photos from yesterday”: “mail” and “pdf” are ordinary words.
    let first = words.first().map(|w| w.to_lowercase());
    let kind = first.filter(|w| w.ends_with('s') || w == "music");
    let kind = kind.and_then(|w| Some(Kind::parse(&w)?.first()?.name()));
    let kind = kind.filter(|_| words.len() > 1 || date.is_some());
    if kind.is_some() {
        words.remove(0);
        if words.first().is_some_and(is_small) {
            words.remove(0);
        }
    }
    if kind.is_none() && date.is_none() {
        return None;
    }
    let mut parts: Vec<String> = kind.map(|k| format!("kind:{k}")).into_iter().collect();
    parts.extend(date.map(|d| format!("date:{d}")));
    parts.extend(words.into_iter().map(str::to_owned));
    Some(parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Query {
        Query::parse(text, Date::new(2026, 12, 29).unwrap(), Weekday::Monday)
    }

    #[test]
    fn words_and_conditions() {
        let query = parse("budget kind:pdf OR \"next year\" -draft size:>10mb in:Documents pla");
        assert_eq!(query.filter.kinds, [Kind::Pdf]);
        assert_eq!(query.filter.larger, Some(10_000_000));
        assert_eq!(query.filter.folders, ["documents"]);
        assert_eq!(query.not[0].text, "draft");
        assert_eq!(query.all.last().unwrap()[0].text, "pla");
        assert!(query.all.last().unwrap()[0].is_open);
        assert_eq!(query.whole, "budget next year pla");
        let query = parse("cats OR dogs food");
        assert_eq!(query.all.len(), 2);
        assert_eq!(query.all[0].len(), 2);
        assert_eq!(
            query.for_words().unwrap(),
            "(\"cats\" OR \"dogs\") AND (\"food\"*)"
        );
    }

    #[test]
    fn what_is_not_known_is_text() {
        for text in [
            "C:",
            "http://a.b",
            "kind:nothing",
            "date:someday",
            "size:big",
        ] {
            let query = parse(text);
            assert!(query.filter.is_empty(), "{text}");
            assert_eq!(query.all.len(), 1, "{text}");
        }
        assert_eq!(parse("kind:nothing").all[0][0].text, "kind:nothing");
    }

    #[test]
    fn nothing_gets_to_the_index_as_it_is() {
        for text in [
            "\"",
            "*",
            "NEAR(",
            "a:b",
            "-",
            "(",
            "OR",
            "OR OR",
            "- - -",
            "\" \" \"",
            "{a b}:c^2 AND NOT",
        ] {
            let query = parse(text);
            let Some(words) = query.for_words() else {
                continue;
            };
            // What is left outside of quotes is ours.
            let outside: String = words.split('"').step_by(2).collect();
            let mut signs = outside.chars();
            assert!(
                signs.all(|c| "() *ANDORNOT:author".contains(c)),
                "{text}: {words}"
            );
        }
        let long = "a".repeat(10_000);
        assert_eq!(parse(&long).all[0][0].text.len(), LONGEST);
        assert!(parse(&"b ".repeat(5000)).all.len() <= MOST_TERMS);
    }

    #[test]
    fn short_words_only_find_names() {
        assert_eq!(parse("ab").for_words(), None);
        assert_eq!(
            parse("ab report").for_words().unwrap(),
            "(\"ab\") AND (\"report\"*)"
        );
        assert!(parse("京").for_words().is_some());
        assert_eq!(parse("name:report").for_words(), None);
        assert_eq!(
            parse("from:ana").for_words().unwrap(),
            "(author : \"ana\"*)"
        );
    }

    #[test]
    fn suggestions() {
        let of = |text| suggest(text).unwrap_or_default();
        assert_eq!(of("PDFs from last week"), "kind:pdf date:last-week");
        assert_eq!(
            of("photos of Ana yesterday"),
            "kind:image date:yesterday Ana"
        );
        assert_eq!(of("budget last month"), "date:last-month budget");
        for text in [
            "notes",
            "last week",
            "today",
            "a report",
            "kind:pdf last week",
        ] {
            assert_eq!(suggest(text), None, "{text}");
        }
    }
}
