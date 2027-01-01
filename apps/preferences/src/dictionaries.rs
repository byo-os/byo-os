//! Dictionaries for spelling that someone can download, on the page “Keyboard”. The text daemon looks into the folder that
//! `services/components/scripts/spelling.sh` puts them into.

use std::sync::{Arc, LazyLock};

use byo_kit::component::{Component, Heard, Installer, News, list};
use byo_kit::out::SharedOut;
use byo_kit::page::Page;
use byo_kit::tr;

use crate::parts::{button, card, row};

pub struct Dictionary {
    /// The name of its files
    pub code: &'static str,
    component: &'static Component,
}

impl Dictionary {
    /// Only the language, as far as that is possible in the language of whoever reads it
    fn language(&self) -> &'static str {
        let name = self.component.shown_name();
        name.strip_suffix(" dictionary").unwrap_or(name)
    }
}

/// Those in `services/components/list/spelling.toml`
static ALL: LazyLock<Vec<Dictionary>> = LazyLock::new(|| {
    let all = list::all().iter().filter_map(|entry| {
        entry.id.strip_prefix("spelling-")?;
        let download = entry.component.download.as_ref()?;
        Some(Dictionary {
            code: download.arguments.first()?,
            component: &entry.component,
        })
    });
    all.collect()
});

/// What was said about a download, and about which
pub struct Said(u64, News);

type Tell = Arc<dyn Fn(Said) + Send + Sync>;

#[derive(Default)]
pub struct Dictionaries {
    tell: Option<Tell>,
    /// Which of [`ALL`] is on its way, or was the last one
    getting: Option<(usize, Installer)>,
    /// How many there were, as one that was stopped may still say something
    number: u64,
    shows_all: bool,
}

/// `de` for `de_DE`
pub fn language_of(code: &str) -> &str {
    code.split(['_', '-']).next().unwrap_or(code)
}

/// Whether one is there. Those of some systems are called `de_DE_frami`.
fn is_there(code: &str, installed: &[String]) -> bool {
    let is_close = |n: &String| {
        let rest = n.strip_prefix(code).filter(|_| code.contains('_'));
        n == code || rest.is_some_and(|r| r.starts_with('_'))
    };
    installed.iter().any(is_close)
}

/// Those for the languages of the system that aren't there: for that country, or else all of the language
fn suggested(languages: &[String], installed: &[String]) -> Vec<usize> {
    let mut all: Vec<usize> = Vec::new();
    for wanted in languages {
        let own: Vec<usize> = match ALL.iter().position(|d| d.code == wanted) {
            Some(_) if is_there(wanted, installed) => continue,
            Some(i) => vec![i],
            None => {
                let language = language_of(wanted);
                if installed.iter().any(|n| language_of(n) == language) {
                    continue;
                }
                let is_same = |i: &usize| language_of(ALL[*i].code) == language;
                (0..ALL.len()).filter(is_same).collect()
            }
        };
        let new: Vec<usize> = own.into_iter().filter(|i| !all.contains(i)).collect();
        all.extend(new);
    }
    all
}

impl Dictionaries {
    /// Who gets the news, to give them to `hear`
    pub fn tell(&mut self, tell: impl Fn(Said) + Send + Sync + 'static) {
        self.tell = Some(Arc::new(tell));
    }

    pub fn is_busy(&self) -> bool {
        let getting = self.getting.as_ref();
        getting.is_some_and(|(_, installer)| installer.is_running())
    }

    pub fn stop(&mut self, out: &SharedOut) {
        if let Some((_, installer)) = &mut self.getting {
            installer.act("stop-component", out);
        }
    }

    fn start(&mut self, i: usize, out: &SharedOut) {
        if self.is_busy() || i >= ALL.len() {
            return;
        }
        if self.getting.as_ref().is_none_or(|(last, _)| *last != i) {
            let mut installer = Installer::new(ALL[i].component, crate::APP);
            self.number += 1;
            if let Some(tell) = self.tell.clone() {
                let number = self.number;
                installer.tell(move |news| tell(Said(number, news)));
            }
            self.getting = Some((i, installer));
        }
        if let Some((_, installer)) = &mut self.getting {
            installer.act("get-component", out);
        }
    }

    /// Returns whether it was about this.
    pub fn event(&mut self, kind: &str, id: &str, out: &SharedOut) -> bool {
        if let Some((_, installer)) = &mut self.getting
            && installer.event(kind, id, out)
        {
            return true;
        }
        if kind != "press" {
            return false;
        }
        if id == "dictionaries-show" {
            self.shows_all = !self.shows_all;
        } else if let Some(i) = id.strip_prefix("do-get-component-") {
            if let Ok(i) = i.parse() {
                self.start(i, out);
            }
        } else if id.starts_with("do-stop-component-") {
            self.stop(out);
        } else {
            return false;
        }
        true
    }

    /// Returns the name of one that has arrived.
    pub fn hear(&mut self, Said(number, news): Said, out: &SharedOut) -> Option<&'static str> {
        let (i, installer) = self.getting.as_mut()?;
        if number != self.number || installer.hear(news, out) != Heard::Installed {
            return None;
        }
        let code = ALL[*i].code;
        self.getting = None;
        Some(code)
    }

    pub fn draw(&self, languages: &[String], installed: &[String], page: &mut Page) {
        let mut shown = suggested(languages, installed);
        // It stays where people have seen it, or can at least be stopped.
        let last = self.getting.as_ref().map(|(i, _)| *i);
        if let Some(last) = last.filter(|i| !shown.contains(i)) {
            shown.push(last);
        }
        if self.shows_all {
            let others = (0..ALL.len()).filter(|i| !is_there(ALL[*i].code, installed));
            let others: Vec<usize> = others.filter(|i| !shown.contains(i)).collect();
            shown.extend(others);
        }
        card("dictionaries", tr!("Dictionaries"), page, |page| {
            let (note, label) = match self.shows_all {
                true => (tr!("From the LibreOffice project"), tr!("Show Fewer")),
                false => (tr!("From the LibreOffice project"), tr!("Show All")),
            };
            for i in shown {
                self.draw_row(i, page);
            }
            row(
                "dictionaries-more-r",
                tr!("More languages"),
                note,
                page,
                |page| {
                    button("dictionaries-show", label, "ghost", page);
                },
            );
        });
    }

    fn draw_row(&self, i: usize, page: &mut Page) {
        let end = format!("-{i}");
        let own = self.getting.as_ref().filter(|(at, _)| *at == i);
        let new;
        let installer = match own {
            Some((_, installer)) => installer,
            None => {
                new = Installer::new(ALL[i].component, crate::APP);
                &new
            }
        };
        let shown = installer.shown();
        let id = format!("dictionary{end}");
        row(&id, ALL[i].language(), &shown.status(), page, |page| {
            // One after the other
            if own.is_some() || !self.is_busy() {
                shown.draw_button(&end, page);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_there_is() {
        assert!(ALL.len() > 50);
        for Dictionary { code, component } in ALL.iter() {
            assert!(component.name.ends_with(" dictionary"), "{code}");
        }
    }

    #[test]
    fn for_the_system() {
        let codes = |languages: &str, installed: &str| {
            let list = |text: &str| {
                text.split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            };
            let all = suggested(&list(languages), &list(installed));
            let all: Vec<_> = all.into_iter().map(|i| ALL[i].code).collect();
            all.join(" ")
        };
        assert_eq!(codes("de_DE en_US", ""), "de_DE en_US");
        assert_eq!(codes("de_DE en_US", "de_DE_frami"), "en_US");
        assert_eq!(codes("de_LU", ""), "de_AT de_DE de_CH");
        assert_eq!(codes("de_LU", "de_AT"), "");
        assert_eq!(codes("de_AT de", ""), "de_AT de_DE de_CH");
        assert_eq!(codes("fr_CA", ""), "fr");
        assert_eq!(codes("xx_YY", ""), "");
        assert!(is_there("sr", &["sr".into()]) && !is_there("sr", &["sr_Latn".into()]));
    }
}
