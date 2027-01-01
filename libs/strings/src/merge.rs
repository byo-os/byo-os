//! Bringing a file with translations up to date with the program.

use std::collections::HashMap;

use crate::document::{Document, Entry, Key};

/// Translations that there are already, from other files in the same language
pub type Memory = HashMap<(Key, bool), Vec<String>>;

/// How many old texts a new one is compared to
const MOST: usize = 2000;

/// Everything that is in `template`, in its order, with the translations of `old`. New texts get that of the same text in `memory`, or
/// of a similar one that is gone, which someone has to look at. What was translated, but is gone, stays as obsolete.
pub fn merge(template: &Document, old: &Document, memory: &Memory) -> Document {
    let forms = old.forms();
    let known: HashMap<Key, &Entry> = old.entries.iter().map(|e| (e.key(), e)).collect();
    let in_template: std::collections::HashSet<Key> =
        template.entries.iter().map(Entry::key).collect();
    let gone: Vec<&Entry> = old
        .entries
        .iter()
        .filter(|e| !in_template.contains(&e.key()) && e.is_translated())
        .collect();
    let mut entries = Vec::with_capacity(template.entries.len());
    for new in &template.entries {
        let mut entry = new.clone();
        let count = if entry.plural.is_some() { forms } else { 1 };
        entry.texts = vec![String::new(); count];
        let same_form = |e: &Entry| e.plural.is_some() == new.plural.is_some();
        if let Some(before) = known.get(&new.key()).filter(|e| same_form(e)) {
            entry.notes.clone_from(&before.notes);
            entry.is_fuzzy = before.is_fuzzy;
            entry.previous.clone_from(&before.previous);
            entry.texts.clone_from(&before.texts);
            entry.texts.resize(count, String::new());
        }
        if !entry.is_translated() {
            if let Some(texts) = memory.get(&(new.key(), new.plural.is_some()))
                && texts.len() == count
            {
                entry.texts.clone_from(texts);
                entry.is_fuzzy = false;
            } else if let Some(similar) =
                similar(new, gone.iter().take(MOST).filter(|e| same_form(e)))
                && similar.texts.len() == count
            {
                entry.texts.clone_from(&similar.texts);
                entry.previous = Some(similar.id.clone());
                entry.is_fuzzy = true;
            }
        }
        entries.push(entry);
    }
    for old in gone {
        let mut old = old.clone();
        old.is_obsolete = true;
        old.comments.clear();
        old.places.clear();
        entries.push(old);
    }
    Document {
        notes: old.notes.clone(),
        header: old.header.clone(),
        entries,
    }
}

/// The one that is most like it, if that is close enough
fn similar<'a>(new: &Entry, all: impl Iterator<Item = &'a &'a Entry>) -> Option<&'a Entry> {
    let best = all
        .map(|e| (likeness(&new.id, &e.id), *e))
        .max_by(|(a, _), (b, _)| a.total_cmp(b))?;
    (best.0 > 0.75).then_some(best.1)
}

/// How much two texts have in common, from 0 to 1, by pairs of letters
pub fn likeness(a: &str, b: &str) -> f64 {
    let pairs = |text: &str| {
        let all: Vec<char> = text.to_lowercase().chars().collect();
        all.windows(2).map(|p| (p[0], p[1])).collect::<Vec<_>>()
    };
    let (a, mut b) = (pairs(a), pairs(b));
    let total = a.len() + b.len();
    if total == 0 {
        return 0.0;
    }
    let mut same = 0;
    for pair in &a {
        if let Some(i) = b.iter().position(|p| p == pair) {
            b.swap_remove(i);
            same += 1;
        }
    }
    f64::from(same) * 2.0 / total as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_to_date() {
        let template = "msgid \"Open\"\nmsgstr \"\"\n\nmsgid \"Delete this note?\"\nmsgstr \"\"\n\nmsgid \"Cancel\"\nmsgstr \"\"\n\nmsgid \"Else\"\nmsgstr \"\"\n";
        let old = "msgid \"Delete the note?\"\nmsgstr \"Apagar a nota?\"\n\n# Mine\nmsgid \"Open\"\nmsgstr \"Abrir\"\n\nmsgid \"Never\"\nmsgstr \"\"\n";
        let memory = Memory::from([(
            ((None, "Cancel".to_owned()), false),
            vec!["Cancelar".to_owned()],
        )]);
        let new = merge(&Document::read(template), &Document::read(old), &memory);
        let texts: Vec<_> = new
            .entries
            .iter()
            .map(|e| (&*e.id, &*e.texts[0], e.is_fuzzy))
            .collect();
        assert_eq!(
            texts,
            [
                ("Open", "Abrir", false),
                ("Delete this note?", "Apagar a nota?", true),
                ("Cancel", "Cancelar", false),
                ("Else", "", false),
                ("Delete the note?", "Apagar a nota?", false),
            ]
        );
        assert_eq!(new.entries[0].notes, ["Mine"]);
        assert!(new.entries[4].is_obsolete);
    }
}
