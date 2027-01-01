//! Dictionaries that someone can download. `byo-dictionary` finds them in the folder that
//! `services/components/scripts/lexicon.sh` puts them into.

use std::sync::{Arc, LazyLock};

use byo_kit::component::list::{self, Entry};
use byo_kit::component::{Heard, Installer, News, show};
use byo_kit::dictionary::Installed;
use byo_kit::form;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::{tr, trc};

/// The one to start with
const FIRST: &str = "wordnet-en";

pub struct Download {
    entry: &'static Entry,
    /// The languages of its words, and of what it says about them
    from: &'static str,
    to: &'static str,
}

impl Download {
    fn name(&self) -> &'static str {
        let name = self.entry.component.name;
        name.strip_suffix(" dictionary").unwrap_or(name)
    }
}

/// Those in `services/components/list/lexicon.toml`
static ALL: LazyLock<Vec<Download>> = LazyLock::new(|| {
    let all = list::all().iter().filter_map(|entry| {
        entry.there.strip_prefix("lexicon/")?;
        let [_, _, _, _, from, to, ..] = entry.component.download.as_ref()?.arguments else {
            return None;
        };
        Some(Download { entry, from, to })
    });
    all.collect()
});

/// What was said about a download, and about which
pub struct Said(u64, News);

type Tell = Arc<dyn Fn(Said) + Send + Sync>;

#[derive(Default)]
pub struct Downloads {
    tell: Option<Tell>,
    /// Which of [`ALL`] is on its way, or was the last one
    getting: Option<(usize, Installer)>,
    /// How many there were, as one that was stopped may still say something
    number: u64,
    shows_all: bool,
}

/// The languages of the system, such as `de`
pub fn system_languages() -> Vec<String> {
    let vars = ["LANGUAGE", "LC_ALL", "LC_CTYPE", "LANG"];
    let all: Vec<String> = vars.iter().filter_map(|v| std::env::var(v).ok()).collect();
    languages(&all.join(":"))
}

fn languages(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for name in text.split(':') {
        let name = name.split(['.', '@', '_', '-']).next().unwrap_or(name);
        if !matches!(name, "" | "C" | "POSIX") && !found.iter().any(|f| f == name) {
            found.push(name.to_owned());
        }
    }
    found
}

/// Those that someone with these languages may want first: about words in them, and to and from English
fn suggested(languages: &[String]) -> Vec<usize> {
    let is_known = |code: &str| code == "en" || languages.iter().any(|l| l == code);
    let fits = |d: &Download| d.entry.id == FIRST || is_known(d.from) && is_known(d.to);
    let fits = |i: &usize| fits(&ALL[*i]);
    (0..ALL.len()).filter(fits).collect()
}

fn first() -> usize {
    let first = ALL.iter().position(|d| d.entry.id == FIRST);
    first.unwrap_or_default()
}

impl Downloads {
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

    /// One after the other
    fn act(&mut self, i: usize, name: &str, out: &SharedOut) {
        let is_it = self.getting.as_ref().is_some_and(|(last, _)| *last == i);
        if i >= ALL.len() || self.is_busy() && !is_it {
            return;
        }
        if !is_it {
            let mut installer = Installer::new(&ALL[i].entry.component, crate::APP);
            self.number += 1;
            if let Some(tell) = self.tell.clone() {
                let number = self.number;
                installer.tell(move |news| tell(Said(number, news)));
            }
            self.getting = Some((i, installer));
        }
        if let Some((_, installer)) = &mut self.getting {
            installer.act(name, out);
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
        match id {
            "downloads-show" => self.shows_all = !self.shows_all,
            // Those of the page without dictionaries
            "do-show-components" => show("dictionary", out),
            "do-get-component" | "do-component-info" => {
                let shown = self.first_shown();
                self.act(shown, id.trim_start_matches("do-"), out);
            }
            "do-stop-component" => self.stop(out),
            "do-again" => {
                if let Some((_, installer)) = &mut self.getting {
                    installer.look_again();
                }
            }
            _ => {
                if let Some(i) = id.strip_prefix("do-get-component-") {
                    if let Ok(i) = i.parse() {
                        self.act(i, "get-component", out);
                    }
                } else if id.starts_with("do-stop-component-") {
                    self.stop(out);
                } else {
                    return false;
                }
            }
        }
        true
    }

    /// Returns whether one has arrived.
    pub fn hear(&mut self, Said(number, news): Said, out: &SharedOut) -> bool {
        let Some((_, installer)) = &mut self.getting else {
            return false;
        };
        if number != self.number || installer.hear(news, out) != Heard::Installed {
            return false;
        }
        self.getting = None;
        true
    }

    /// Which one is offered if there is none: what is on its way already, or else the usual one
    fn first_shown(&self) -> usize {
        let running = self.getting.as_ref().filter(|_| self.is_busy());
        running.map_or_else(first, |(i, _)| *i)
    }

    fn with(&self, i: usize, f: impl FnOnce(&Installer)) {
        match self.getting.as_ref().filter(|(at, _)| *at == i) {
            Some((_, installer)) => f(installer),
            None => f(&Installer::new(&ALL[i].entry.component, crate::APP)),
        }
    }

    /// What there is to see as long as there are no dictionaries
    pub fn draw_first(&self, page: &mut Page) {
        self.with(self.first_shown(), |installer| {
            installer.shown().draw("", page);
        });
    }

    /// Those that aren't there yet, as rows
    pub fn draw(&self, languages: &[String], installed: &[Installed], page: &mut Page) {
        let is_there = |i: &usize| installed.iter().any(|d| d.id == ALL[*i].entry.id);
        let mut shown = suggested(languages);
        // It stays where people have seen it, or can at least be stopped.
        let last = self.getting.as_ref().map(|(i, _)| *i);
        if let Some(last) = last.filter(|i| !shown.contains(i)) {
            shown.push(last);
        }
        if self.shows_all {
            let others: Vec<usize> = (0..ALL.len()).filter(|i| !shown.contains(i)).collect();
            shown.extend(others);
        }
        shown.retain(|i| !is_there(i));
        form::card("downloads", trc!("downloads", "Available"), page, |page| {
            for i in shown {
                self.draw_row(i, page);
            }
            let label = match self.shows_all {
                true => tr!("Show Fewer"),
                false => tr!("Show All"),
            };
            form::row(
                "downloads-manage",
                tr!("Other downloads"),
                "",
                page,
                |page| {
                    let props = [val("label", tr!("Manage Components…"))];
                    page.put("button", "do-show-components", &props);
                },
            );
            form::row("downloads-more", tr!("More languages"), "", page, |page| {
                let props = [val("label", label), val("variant", "ghost")];
                page.put("button", "downloads-show", &props);
            });
        });
    }

    fn draw_row(&self, i: usize, page: &mut Page) {
        let end = format!("-{i}");
        let is_own = self.getting.as_ref().is_some_and(|(at, _)| *at == i);
        self.with(i, |installer| {
            let shown = installer.shown();
            let id = format!("download{end}");
            form::row(&id, ALL[i].name(), &shown.status(), page, |page| {
                if is_own || !self.is_busy() {
                    shown.draw_button(&end, page);
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_there_is() {
        assert!(ALL.len() > 40);
        assert_eq!(ALL[first()].entry.id, FIRST);
        for of in ALL.iter() {
            assert!(of.from.len() == 2 && of.to.len() == 2, "{}", of.entry.id);
        }
    }

    #[test]
    fn for_the_system() {
        let ids = |text: &str| {
            let all = suggested(&languages(text)).into_iter();
            all.map(|i| ALL[i].entry.id).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(languages("de_AT.UTF-8:de:en_US:C"), ["de", "en"]);
        assert_eq!(ids("en_US.UTF-8"), FIRST);
        assert_eq!(ids("C"), FIRST);
        assert_eq!(ids("sv_SE"), "wordnet-en thesaurus-sv eng-swe swe-eng");
        assert_eq!(
            ids("de:fr"),
            "wordnet-en thesaurus-fr thesaurus-de eng-fra eng-deu fra-eng fra-deu deu-eng deu-fra"
        );
    }
}
