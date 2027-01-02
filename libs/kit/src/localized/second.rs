//! Labels in two languages at once, for themes that want that, such as for the screens of a place where people from two countries
//! work. Whoever draws a label only has it in the language of the person, so it is looked up in our translations again.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use super::{COMMON, closest, code, folder, in_folder, read_once};
use crate::language::main_part;

/// Longer ones are no labels.
const LONGEST: usize = 48;

type Table = Arc<HashMap<&'static str, &'static str>>;

/// What has such labels
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Of windows
    Title,
    /// Titles of groups of settings
    Group,
    /// Of rows in a group
    Label,
    Sidebar,
    Button,
    /// Of the sizes `lg` and `xl`, which have space for it
    LargeButton,
    Menu,
}

impl Kind {
    pub const ALL: [Self; 7] = [
        Self::Title,
        Self::Group,
        Self::Label,
        Self::Sidebar,
        Self::Button,
        Self::LargeButton,
        Self::Menu,
    ];

    /// In the setting
    pub fn name(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Group => "group",
            Self::Label => "label",
            Self::Sidebar => "sidebar",
            Self::Button => "button",
            Self::LargeButton => "large-button",
            Self::Menu => "menu",
        }
    }
}

/// How large it is, as in classes such as `text-sm`
pub const SIZES: [&str; 5] = ["xs", "sm", "base", "lg", "xl"];
const NONE: &str = "none";

fn size(name: &str) -> Option<&'static str> {
    SIZES.into_iter().find(|s| *s == name)
}

/// What is wanted
#[derive(Debug, Clone, Default, PartialEq)]
struct Wanted {
    language: String,
    /// For each kind, or nothing if it has none. Without a word about any, all have small ones.
    sizes: [Option<&'static str>; Kind::ALL.len()],
}

static WANTED: RwLock<Option<Wanted>> = RwLock::new(None);

/// The last table, and from which language to which it is
static LAST: RwLock<Option<([String; 2], Table)>> = RwLock::new(None);

/// A label in the second language
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Second {
    pub text: &'static str,
    /// What it is in, for the prop `lang`
    pub language: String,
    /// A class such as `text-xs`
    pub size: String,
}

/// Whether this can be the setting that says which labels have one: `title=lg group=sm menu=none`
pub fn is_choice(sizes: &str) -> bool {
    sizes.split_whitespace().all(|word| {
        word.split_once('=').is_some_and(|(kind, size)| {
            let is_kind = kind == "all" || Kind::ALL.iter().any(|k| k.name() == kind);
            is_kind && (size == NONE || SIZES.contains(&size))
        })
    })
}

/// How large a setting says that labels of a kind are, or `none`
pub fn size_in(sizes: &str, kind: Kind) -> &str {
    let all = sizes.split_whitespace().filter_map(|w| w.split_once('='));
    let mut all = all.filter(|(name, _)| *name == "all" || *name == kind.name());
    all.next_back().map_or("xs", |(_, size)| size)
}

/// The same setting with another size for a kind
pub fn with(sizes: &str, kind: &str, size: &str) -> String {
    let all = Kind::ALL.iter().map(|k| {
        let now = if k.name() == kind {
            size
        } else {
            size_in(sizes, *k)
        };
        format!("{}={now}", k.name())
    });
    all.collect::<Vec<_>>().join(" ")
}

/// Use this language from now on, or none if it is empty, for the kinds of labels that `sizes` has, as in [`is_choice`]. Returns
/// whether something is different now.
pub fn set(language: &str, sizes: &str) -> bool {
    let all = Kind::ALL.map(|kind| size(size_in(sizes, kind)));
    let new = Some(language)
        .filter(|l| !l.is_empty() && *l != NONE)
        .map(|language| Wanted {
            language: language.to_owned(),
            sizes: all,
        });
    let Ok(mut wanted) = WANTED.write() else {
        return false;
    };
    let is_other = *wanted != new;
    *wanted = new;
    is_other
}

/// Which one there is next to that of the person. Those who read that one anyway get English.
fn language() -> Option<String> {
    let wanted = WANTED.read().ok()?.as_ref()?.language.clone();
    match main_part(&wanted) == main_part(&code()) {
        true => Some("en".into()).filter(|_| main_part(&wanted) != "en"),
        false => Some(wanted),
    }
}

/// Whether labels have a second language
pub fn is_on() -> bool {
    language().is_some()
}

/// What is in all files for a language, by the English text. Words that all programs have count first.
fn table(language: &str) -> HashMap<&'static str, &'static str> {
    let folder = folder();
    let all = in_folder(&folder);
    let Some(found) = closest(language, all.iter().map(String::as_str)) else {
        return HashMap::new();
    };
    let folder = folder.join(found);
    let files = std::fs::read_dir(&folder).into_iter().flatten().flatten();
    let mut files: Vec<_> = files.map(|f| f.path()).collect();
    files.retain(|f| f.extension().is_some_and(|e| e == "po"));
    files.sort_by_key(|f| (f.file_stem().is_none_or(|s| s != COMMON), f.clone()));
    let mut all = HashMap::new();
    for (id, text) in files
        .into_iter()
        .filter_map(read_once)
        .flat_map(|p| p.labels())
    {
        let is_label = |t: &str| t.len() <= 3 * LONGEST && !t.contains(['{', '\n']);
        if is_label(id) && is_label(text) {
            all.entry(id).or_insert(text);
        }
    }
    all
}

fn make(from: &str, to: &str) -> HashMap<&'static str, &'static str> {
    let of = |language: &str| (main_part(language) != "en").then(|| table(language));
    match (of(from), of(to)) {
        (None, Some(to)) => to,
        (Some(from), None) => from.into_iter().map(|(id, text)| (text, id)).collect(),
        (Some(from), Some(to)) => {
            let all = from.into_iter();
            all.filter_map(|(id, text)| Some((text, *to.get(id)?)))
                .collect()
        }
        (None, None) => HashMap::new(),
    }
}

/// A label that someone sees, in the second language. What nobody has translated, such as the name of a file, has none. `own` is
/// what the control itself says with its prop `second`: a size, or `none`.
pub fn of(kind: Kind, own: &str, label: &str) -> Option<Second> {
    let language = language()?;
    let usual = WANTED.read().ok()?.as_ref()?.sizes[kind as usize];
    let size = match own {
        NONE => None,
        own => size(own).or(usual),
    }?;
    if label.trim().is_empty() || label.chars().count() > LONGEST {
        return None;
    }
    let pair = [code(), language.clone()];
    let last = LAST.read().ok()?.clone();
    let table = match last {
        Some((known, table)) if known == pair => table,
        _ => {
            let table = Arc::new(make(&pair[0], &pair[1]));
            *LAST.write().ok()? = Some((pair, Arc::clone(&table)));
            table
        }
    };
    let text = *table.get(label)?;
    (text != label).then(|| Second {
        text,
        language,
        size: format!("text-{size}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::localized::within;

    #[test]
    fn labels_have_a_second_language() {
        assert!(set("ja", "group=lg menu=none") && !set("ja", "group=lg menu=none"));
        let text = |label: &str| of(Kind::Button, "", label).map(|s| (s.text, s.language));
        let cancel = within("en", || text("Cancel")).unwrap();
        assert_eq!(cancel, ("キャンセル", "ja".to_owned()));
        // From one translation to another one, and English for those who read Japanese
        assert_eq!(within("de", || text("Abbrechen")).unwrap(), cancel);
        let english = within("ja", || text("キャンセル")).unwrap();
        assert_eq!(english, ("Cancel", "en".to_owned()));
        assert_eq!(within("en", || text("holiday-2026.jpg")), None);

        // Each kind has its size, and each control can have another one.
        let size = |kind, own| within("en", || of(kind, own, "Cancel")).map(|s| s.size);
        assert_eq!(size(Kind::Group, "").as_deref(), Some("text-lg"));
        assert_eq!(size(Kind::Group, "none"), None);
        assert_eq!(size(Kind::Button, "").as_deref(), Some("text-xs"));
        assert_eq!(size(Kind::Menu, ""), None);
        assert_eq!(size(Kind::Menu, "xl").as_deref(), Some("text-xl"));
        set("ja", "all=none title=sm");
        assert_eq!(size(Kind::Button, ""), None);
        assert_eq!(size(Kind::Title, "").as_deref(), Some("text-sm"));
        set("", "");
        assert!(!is_on());
        assert_eq!(within("en", || text("Cancel")), None);
    }

    #[test]
    fn what_the_setting_can_be() {
        assert!(is_choice("") && is_choice("all=none title=lg"));
        let other = with("all=none title=lg", "menu", "sm");
        assert_eq!(
            other,
            "title=lg group=none label=none sidebar=none button=none large-button=none menu=sm"
        );
        assert!(!is_choice("title") && !is_choice("title=huge") && !is_choice("tile=lg"));
    }
}
