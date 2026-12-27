//! In which languages the text daemon checks the spelling, on the page “Keyboard”

use std::path::Path;

use byo::Prop;
use byo_kit::out::SharedOut;
use byo_kit::page::Page;
use byo_kit::props::get;

use crate::dictionaries::{Dictionaries, Said, language_of};
use crate::parts::{card, row, select, switch};

const LANGUAGES: [(&str, &str); 46] = [
    ("af", "Afrikaans"),
    ("ar", "Arabic"),
    ("be", "Belarusian"),
    ("bg", "Bulgarian"),
    ("bn", "Bengali"),
    ("br", "Breton"),
    ("ca", "Catalan"),
    ("cs", "Czech"),
    ("cy", "Welsh"),
    ("da", "Danish"),
    ("de", "German"),
    ("el", "Greek"),
    ("en", "English"),
    ("eo", "Esperanto"),
    ("es", "Spanish"),
    ("et", "Estonian"),
    ("eu", "Basque"),
    ("fa", "Persian"),
    ("fr", "French"),
    ("ga", "Irish"),
    ("gd", "Scottish Gaelic"),
    ("gl", "Galician"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hr", "Croatian"),
    ("hu", "Hungarian"),
    ("id", "Indonesian"),
    ("is", "Icelandic"),
    ("it", "Italian"),
    ("ko", "Korean"),
    ("la", "Latin"),
    ("lt", "Lithuanian"),
    ("lv", "Latvian"),
    ("nb", "Norwegian Bokmål"),
    ("nl", "Dutch"),
    ("nn", "Norwegian Nynorsk"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("sk", "Slovak"),
    ("sl", "Slovenian"),
    ("sr", "Serbian"),
    ("sv", "Swedish"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
];

/// What people call a dictionary such as `en_US`
pub fn name_of(code: &str) -> String {
    let (language, rest) = code.split_once(['_', '-']).unwrap_or((code, ""));
    let found = LANGUAGES.iter().find(|(c, _)| *c == language);
    match (found, rest) {
        (None, _) => code.to_owned(),
        (Some((_, name)), "") => (*name).to_owned(),
        (Some((_, name)), rest) => format!("{name} ({})", rest.replace('_', ", ")),
    }
}

/// The names of the dictionaries in the folders that `services/text/src/spelling.rs` looks into
pub fn installed(folders: &[impl AsRef<Path>]) -> Vec<String> {
    let mut all = Vec::new();
    for folder in folders {
        for place in ["hunspell", "myspell/dicts", "myspell", "byo/dictionaries"] {
            let entries = folder.as_ref().join(place).read_dir();
            for entry in entries.into_iter().flatten().flatten() {
                let path = entry.path();
                let is_one = path.extension().is_some_and(|e| e == "dic")
                    && path.with_extension("aff").exists();
                let name = path.file_stem().and_then(|n| n.to_str());
                // Those for hyphens look the same.
                let name = name.filter(|n| is_one && !n.starts_with("hyph"));
                // Spaces are between several.
                all.extend(name.filter(|n| !n.contains([' ', '='])).map(str::to_owned));
            }
        }
    }
    all.sort();
    all.dedup();
    all
}

/// The languages of the system, as the text daemon finds them
fn system_languages() -> Vec<String> {
    let vars = ["LANGUAGE", "LC_ALL", "LC_CTYPE", "LANG"];
    let all: Vec<String> = vars.iter().filter_map(|v| std::env::var(v).ok()).collect();
    let mut found: Vec<String> = Vec::new();
    for name in all.join(":").split(':') {
        let name = name
            .split(['.', '@'])
            .next()
            .unwrap_or(name)
            .replace('-', "_");
        if !matches!(name.as_str(), "" | "C" | "POSIX") && !found.contains(&name) {
            found.push(name);
        }
    }
    if found.is_empty() {
        found.push("en_US".into());
    }
    found
}

/// Which dictionaries the text daemon takes for `auto`
fn for_languages(languages: &[String], installed: &[String]) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for wanted in languages {
        let is_same = |n: &&String| language_of(n) == language_of(wanted);
        let exact = installed.iter().find(|n| *n == wanted);
        let close = || installed.iter().find(|n| n.starts_with(wanted.as_str()));
        let found = exact
            .or_else(close)
            .or_else(|| installed.iter().find(is_same));
        all.extend(found.filter(|n| !all.contains(n)).cloned());
    }
    all
}

pub struct Spelling {
    installed: Vec<String>,
    languages: Vec<String>,
    pub dictionaries: Dictionaries,
    /// What it was before someone turned it off
    before: String,
}

/// Those in the setting. None are there if it is about the languages of the system.
fn chosen(value: &str) -> Vec<&str> {
    match value {
        "off" | "false" | "auto" | "true" => Vec::new(),
        value => value.split_whitespace().collect(),
    }
}

impl Spelling {
    pub fn new(installed: Vec<String>) -> Self {
        Self {
            installed,
            languages: system_languages(),
            dictionaries: Dictionaries::default(),
            before: "auto".into(),
        }
    }

    /// Something about a download. If one has arrived, this returns what the setting should be now, so that it counts.
    pub fn hear(
        &mut self,
        said: Said,
        value: &str,
        find: impl FnOnce() -> Vec<String>,
        out: &SharedOut,
    ) -> Option<String> {
        let code = self.dictionaries.hear(said, out)?;
        self.installed = find();
        self.with(code, value)
    }

    /// What the setting should be to use another dictionary, too
    fn with(&self, code: &str, value: &str) -> Option<String> {
        let mut all: Vec<String> = match value {
            "off" | "false" => return None,
            "auto" | "true" | "" => for_languages(&self.languages, &self.installed),
            value => value.split_whitespace().map(str::to_owned).collect(),
        };
        if all.iter().any(|c| c == code) {
            return None;
        }
        all.push(code.to_owned());
        Some(all.join(" "))
    }

    pub fn draw(&self, value: &str, page: &mut Page) {
        self.draw_languages(value, page);
        if !matches!(value, "off" | "false") {
            self.dictionaries
                .draw(&self.languages, &self.installed, page);
        }
    }

    fn draw_languages(&self, value: &str, page: &mut Page) {
        let is_on = !matches!(value, "off" | "false");
        card("spell", "Spelling", page, |page| {
            let note = match self.installed.is_empty() {
                true => "No dictionaries are installed. Download one below.",
                false => "Words that aren’t in a dictionary are underlined",
            };
            row("spelling-r", "Check spelling", note, page, |page| {
                switch("spelling", is_on, page);
            });
            if !is_on || self.installed.is_empty() {
                return;
            }
            let chosen = chosen(value);
            // Anything can be in the setting, but not in an ID.
            for (i, code) in chosen.iter().enumerate() {
                row(&format!("spell-{i}"), &name_of(code), "", page, |page| {
                    let id = format!("spell-remove-{i}");
                    byo_kit::form::remove(&id, &name_of(code), false, page);
                });
            }
            let others = self
                .installed
                .iter()
                .filter(|c| !chosen.contains(&c.as_str()));
            let others: Vec<_> = others.map(|c| format!("{c}={}", name_of(c))).collect();
            if others.is_empty() {
                return;
            }
            let (label, note) = match chosen.is_empty() {
                true => (
                    "Languages",
                    "Your system languages are used until you add others",
                ),
                false => ("Add language", ""),
            };
            row("spell-add-r", label, note, page, |page| {
                select("spell-add", &others.join("\n"), "", page);
            });
        });
    }

    /// What the setting should be now, if it was about this
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop], old: &str) -> Option<String> {
        match (kind, id) {
            ("change", "spelling") if get(props, "checked") == Some("true") => {
                Some(self.before.clone())
            }
            ("change", "spelling") => {
                if !matches!(old, "off" | "false") {
                    old.clone_into(&mut self.before);
                }
                Some("off".into())
            }
            ("change", "spell-add") => {
                let new = get(props, "value").filter(|v| self.installed.iter().any(|i| i == v))?;
                let mut all = chosen(old);
                all.retain(|c| *c != new);
                all.push(new);
                Some(all.join(" "))
            }
            ("press", id) => {
                let i: usize = id.strip_prefix("spell-remove-")?.parse().ok()?;
                let mut all = chosen(old);
                if i < all.len() {
                    all.remove(i);
                }
                Some(match all.is_empty() {
                    true => "auto".into(),
                    false => all.join(" "),
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::out::val;

    #[test]
    fn dictionaries() {
        let folder = std::env::temp_dir().join(format!("byo-dictionaries-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("hunspell")).unwrap();
        for file in [
            "de_DE.dic",
            "de_DE.aff",
            "hyph_de.dic",
            "hyph_de.aff",
            "x.dic",
        ] {
            std::fs::write(folder.join("hunspell").join(file), "").unwrap();
        }
        assert_eq!(installed(&[&folder]), ["de_DE"]);
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(name_of("de_DE"), "German (DE)");
        assert_eq!(name_of("eo"), "Esperanto");
        assert_eq!(name_of("xx_YY"), "xx_YY");
    }

    #[test]
    fn new_ones_count() {
        let list = |text: &str| {
            text.split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let with = |languages: &str, installed: &str, code: &str, value: &str| {
            let mut spelling = Spelling::new(list(installed));
            spelling.languages = list(languages);
            spelling.with(code, value)
        };
        // The text daemon takes it by itself.
        assert_eq!(with("de_DE", "de_DE", "de_DE", "auto"), None);
        assert_eq!(with("fr_FR", "fr", "fr", "auto"), None);
        let both = Some("en_US de_DE".to_owned());
        assert_eq!(with("en_US", "de_DE en_US", "de_DE", "auto"), both);
        assert_eq!(with("en_US", "de_DE en_US", "de_DE", "en_US"), both);
        assert_eq!(with("en_US", "de_DE en_US", "de_DE", "off"), None);
    }

    #[test]
    fn languages() {
        let mut spelling = Spelling::new(vec!["de_DE".into(), "en_US".into()]);
        let mut send = |kind: &str, id: &str, props: &[Prop], old: &str| {
            spelling.event(kind, id, props, old).unwrap_or_default()
        };
        let add = |code: &str| [val("value", code)];
        assert_eq!(send("change", "spell-add", &add("de_DE"), "auto"), "de_DE");
        let both = send("change", "spell-add", &add("en_US"), "de_DE");
        assert_eq!(both, "de_DE en_US");
        assert_eq!(send("change", "spell-add", &add("no"), "auto"), "");
        assert_eq!(send("press", "spell-remove-0", &[], &both), "en_US");
        assert_eq!(send("press", "spell-remove-0", &[], "en_US"), "auto");
        // They are still known after it was off.
        let checked = |is: &str| [val("checked", is)];
        assert_eq!(send("change", "spelling", &checked("false"), &both), "off");
        assert_eq!(send("change", "spelling", &checked("true"), "off"), both);
    }
}
