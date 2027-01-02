//! The page with free books from websites, see `catalog.rs`. No website is asked before someone has agreed to that one.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use byo::Prop;
use byo_kit::consent::{self as question, Question};
use byo_kit::localized;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, shorten};
use byo_kit::props::{get, has};
use byo_kit::{form, tr, trc};

use crate::catalog::{self, Hit, Problem, Source};
use crate::work::Done;
use crate::{APP, App};

/// What someone wants a website to be asked for
#[derive(Debug, Clone, PartialEq)]
enum Wanted {
    Search(String),
    Book(Hit),
}

struct Consent {
    source: Source,
    wanted: Wanted,
    shows_more: bool,
}

#[derive(Default)]
pub struct Free {
    source: Source,
    typed: String,
    /// The number of the search that we wait for
    asked: Option<u64>,
    /// What was found, unless nobody has searched
    hits: Option<Vec<Hit>>,
    note: String,
    /// Books that are on their way, and those that are there now, by their website and ID
    loading: HashSet<(&'static str, String)>,
    files: HashMap<(&'static str, String), PathBuf>,
    consent: Option<Consent>,
}

fn key(hit: &Hit) -> (&'static str, String) {
    (hit.source.id(), hit.id.clone())
}

impl Free {
    fn shown(&self) -> Vec<Hit> {
        let popular = || catalog::popular(&localized::code());
        self.hits.clone().unwrap_or_else(popular)
    }

    /// Everything on the page
    pub fn draw(&self) -> Part {
        Part::new("view", "free", |id, page| {
            page.view(id, "w-full h-full flex-col", |page| {
                let class = "w-full shrink-0 flex-row flex-wrap items-center gap-2 px-4 pt-3 pb-2";
                page.view("free-top", class, |page| {
                    let field = [
                        val("placeholder", tr!("Title or author")),
                        val("aria-label", tr!("Title or author")),
                        val("purpose", "search"),
                        val("events", "input,change"),
                        val("class", "flex-1 min-w-[180px]"),
                    ];
                    page.put("text-field", "free-find", &field);
                    let all = Source::ALL.map(|s| format!("{}={}", s.id(), s.name()));
                    let sources = [
                        val("options", all.join("\n")),
                        val("value", self.source.id()),
                        val("aria-label", tr!("Website")),
                        val("class", "shrink-0"),
                    ];
                    page.put("select", "free-source", &sources);
                });
                let inside = "flex-col px-4 pt-1 pb-4";
                page.scroll("free-list", "w-full flex-1 min-h-0", inside, |page| {
                    self.list(page)
                });
            });
        })
    }

    fn list(&self, page: &mut Page) {
        let note = match (self.asked, &self.hits) {
            (Some(_), _) => tr!("Searching…"),
            (None, _) if !self.note.is_empty() => &self.note,
            (None, Some(hits)) if hits.is_empty() => tr!("No Results"),
            _ => "",
        };
        let class = if note.is_empty() {
            "hidden"
        } else {
            "w-full text-sm text-fg-muted pb-2"
        };
        page.text("free-note", note, class);
        let hits = self.shown();
        let title = match self.hits {
            Some(_) => tr!("Results"),
            None => tr!("Popular Books"),
        };
        if !hits.is_empty() {
            form::card("free-books", title, page, |page| {
                hits.iter()
                    .enumerate()
                    .for_each(|(i, hit)| self.row(i, hit, page));
            });
        }
        if self.hits.is_none() {
            form::card("free-sites", tr!("More Websites"), page, |page| {
                for (i, (name, url)) in catalog::WEBSITES.iter().enumerate() {
                    let short = byo_feeds::address::short(url);
                    form::row(&format!("free-site-line-{i}"), name, short, page, |page| {
                        let props = [
                            val("label", tr!("Open")),
                            val("size", "sm"),
                            val("class", "shrink-0"),
                        ];
                        page.put("button", &format!("free-site-{i}"), &props);
                    });
                }
            });
        }
    }

    fn row(&self, i: usize, hit: &Hit, page: &mut Page) {
        let (title, author) = (shorten(&hit.title, 90), shorten(&hit.author, 60));
        form::row(&format!("free-line-{i}"), &title, &author, page, |page| {
            let is_loading = self.loading.contains(&key(hit));
            let label = match self.files.contains_key(&key(hit)) {
                true => tr!("Open"),
                false if is_loading => tr!("Downloading…"),
                false => tr!("Download"),
            };
            let mut props = vec![
                val("label", label),
                val("size", "sm"),
                val("class", "shrink-0"),
            ];
            props.extend(is_loading.then(|| flag("disabled")));
            page.put("button", &format!("free-get-{i}"), &props);
        });
    }
}

impl Consent {
    fn draw(&self, page: &mut Page, is_new: bool) {
        let (name, hosts) = (self.source.name(), self.source.hosts());
        let (title, text, yes) = match &self.wanted {
            Wanted::Search(text) => (
                tr!("Search {name}?", name),
                tr!(
                    "Your search text “{text}” and your IP address are sent to {name} ({hosts}). Nothing is sent until you agree.",
                    text = cut(text, 60),
                    name,
                    hosts
                ),
                trc!("button", "Search"),
            ),
            Wanted::Book(hit) => (
                tr!("Download from {name}?", name),
                tr!(
                    "{name} ({hosts}) is asked for “{title}”, and sees your IP address. Nothing is sent until you agree.",
                    name,
                    hosts,
                    title = cut(&hit.title, 60)
                ),
                tr!("Download"),
            ),
        };
        let question = Question {
            app: APP,
            title: &title,
            text: &text,
            more: tr!(
                "If you agree, this website also receives your later searches and which books you download. Requests include the \
                 name of this app. Nothing is sent while you type, and what you read isn’t sent. Books there are free in the USA. \
                 In other countries, copyright can last longer."
            ),
            shows_more: self.shows_more,
            yes,
        };
        match is_new {
            true => question.open(page, ""),
            false => question.draw(page),
        }
    }
}

impl App {
    /// Do it, or ask whether it may be done.
    fn want(&mut self, source: Source, wanted: Wanted) {
        self.is_dirty = true;
        if !self.settings.is(source.setting()) {
            let consent = Consent {
                source,
                wanted,
                shows_more: false,
            };
            self.page(|page| consent.draw(page, true));
            self.free.consent = Some(consent);
            return;
        }
        let web = self.web.clone();
        match wanted {
            Wanted::Search(text) => {
                let number = self.number();
                self.free.asked = Some(number);
                self.free.note.clear();
                let language = localized::code();
                self.workers.add(Box::new(move || {
                    Done::FreeBooks(number, source.search(&*web, &text, &language))
                }));
            }
            Wanted::Book(hit) => {
                let folder = self.books_folder();
                self.free.note.clear();
                self.free.loading.insert(key(&hit));
                self.workers.add(Box::new(move || {
                    let result = hit.download(&*web, &folder);
                    Done::FreeBook(hit, result)
                }));
            }
        }
    }

    pub fn free_found(&mut self, number: u64, result: Result<Vec<Hit>, Problem>) {
        if self.free.asked != Some(number) {
            return;
        }
        self.free.asked = None;
        match result {
            Ok(hits) => self.free.hits = Some(hits),
            Err(problem) => self.free.note = problem.text(self.free.source),
        }
    }

    pub fn free_arrived(&mut self, hit: &Hit, result: Result<PathBuf, Problem>) {
        self.free.loading.remove(&key(hit));
        match result {
            Ok(path) => {
                self.free.files.insert(key(hit), path);
                // It may look at the folder already, from before it was there.
                self.is_scanning = false;
                self.scan();
            }
            Err(problem) => self.free.note = problem.text(hit.source),
        }
    }

    pub fn free_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        self.is_dirty = true;
        let of = |start: &str| id.strip_prefix(start).and_then(|i| i.parse::<usize>().ok());
        match (id, kind) {
            ("free-find", "input" | "change") => {
                let text = get(props, "value").unwrap_or_default();
                text.clone_into(&mut self.free.typed);
                if text.trim().is_empty() {
                    (self.free.hits, self.free.asked) = (None, None);
                    self.free.note.clear();
                } else if kind == "change" && has(props, "entered") {
                    self.search_free();
                }
            }
            ("free-source", "change") => {
                let Some(source) = get(props, "value").and_then(Source::named) else {
                    return false;
                };
                self.free.source = source;
                self.free.asked = None;
                if self.free.hits.is_some() {
                    self.search_free();
                }
            }
            (_, "press") => {
                if let Some((_, url)) = of("free-site-").and_then(|i| catalog::WEBSITES.get(i)) {
                    self.open_link(url, props);
                    return true;
                }
                let hit = of("free-get-").and_then(|i| self.free.shown().into_iter().nth(i));
                let Some(hit) = hit else {
                    return false;
                };
                match self.free.files.get(&key(&hit)).filter(|p| p.exists()) {
                    Some(path) => self.open_book(path.clone()),
                    None if self.free.loading.contains(&key(&hit)) => {}
                    None => self.want(hit.source, Wanted::Book(hit)),
                }
            }
            _ => return false,
        }
        true
    }

    fn search_free(&mut self) {
        let text = self.free.typed.trim().to_owned();
        if !text.is_empty() {
            self.want(self.free.source, Wanted::Search(text));
        }
    }

    pub fn consent_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        if (id, kind) == (question::SHEET, "configure") {
            self.configure(id, props);
            return true;
        }
        let Some(answer) = question::answer(kind, id, props) else {
            return false;
        };
        let Some(mut consent) = self.free.consent.take() else {
            return false;
        };
        if answer == question::Answer::More {
            consent.shows_more = !consent.shows_more;
            self.page(|page| consent.draw(page, false));
            self.free.consent = Some(consent);
            return true;
        }
        self.page(|page| page.remove("app-window", question::SHEET));
        if answer == question::Answer::Yes {
            self.settings
                .set(consent.source.setting(), "true", &self.out);
            self.want(consent.source, consent.wanted);
        }
        true
    }
}
