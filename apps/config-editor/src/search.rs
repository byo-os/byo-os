//! Finding keys in all domains.

use byo_kit::find::simplify;
use toml_edit::Value;

use crate::domain::{Domain, Path};
use crate::known;
use crate::value::{Look, short};

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub domain: String,
    pub path: Path,
    pub look: Look,
    pub text: String,
    pub is_own: bool,
    /// Those with less come first.
    rank: usize,
}

struct Search<'a> {
    words: Vec<&'a str>,
    hits: Vec<Hit>,
}

/// All keys with all of the words, wherever these are
pub fn find<'a>(domains: impl Iterator<Item = &'a Domain>, text: &str) -> Vec<Hit> {
    let text = simplify(text);
    let mut search = Search {
        words: text.split_whitespace().collect(),
        hits: Vec::new(),
    };
    if search.words.is_empty() {
        return Vec::new();
    }
    for domain in domains {
        for entry in &domain.entries {
            let mut path = vec![entry.name.clone()];
            let is_own = domain.is_own(&path);
            search.look(domain, &mut path, &entry.value, is_own);
        }
    }
    // Others stay in the order that they are in.
    search.hits.sort_by_key(|h| h.rank);
    search.hits
}

impl Search<'_> {
    fn look(&mut self, domain: &Domain, path: &mut Path, value: &Value, is_own: bool) {
        let text = short(value);
        let known = path.first().and_then(|k| known::find(&domain.name, k));
        // What is the same for all keys in a domain says nothing about one.
        let known = known.filter(|k| k.key != "*");
        let (about, in_english) = known.map_or(("", ""), |k| (k.about(), k.about));
        let places = [
            path.last().map_or("", String::as_str),
            &path.join(" "),
            &domain.name,
            &text,
            about,
            in_english,
        ];
        let places = places.map(simplify);
        let has = |places: &[String]| {
            let mut words = self.words.iter();
            words.all(|w| places.iter().any(|p| p.contains(w)))
        };
        let rank = (1..=places.len()).find(|n| has(&places[..*n]));
        if let Some(rank) = rank {
            let is_start = places[0].starts_with(self.words[0]);
            self.hits.push(Hit {
                domain: domain.name.clone(),
                path: path.clone(),
                look: Look::of(value),
                text,
                is_own,
                rank: if is_start && rank == 1 { 0 } else { rank },
            });
        }
        for (name, value) in value.as_inline_table().into_iter().flatten() {
            path.push(name.to_owned());
            self.look(domain, path, value, is_own);
            path.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::show_path;

    #[test]
    fn everywhere() {
        let domain = |name: &str, own: &str| {
            let mut domain = Domain::new(name);
            domain.read(Some(own), "", "");
            domain
        };
        let all = [
            domain("deck", "icon-size = 64\nedge = { side = 'left' }\n"),
            domain("notes", "size = 12\nfont = 'Deck Sans'\n"),
            domain("lock", ""),
        ];
        let show = |text: &str| {
            let hits = find(all.iter(), text).into_iter();
            let hits = hits.map(|h| format!("{} {}", h.domain, show_path(&h.path)));
            hits.collect::<Vec<_>>().join(", ")
        };
        assert_eq!(show("SIZE"), "notes size, deck icon-size");
        assert_eq!(
            show("deck"),
            "deck edge, deck edge.side, deck icon-size, notes font"
        );
        assert_eq!(show("deck left"), "deck edge.side");
        // What it means counts, too.
        assert!(show("minutes").contains("lock after"));
        assert_eq!(show(" "), "");
        assert_eq!(show("nothing"), "");
    }
}
