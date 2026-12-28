//! The sheet for adding a feed. Nobody is asked anything before someone has pressed Add.

use byo::Prop;
use byo_feeds::{Ask, Found, Link, Outline, Problem, address};
use byo_kit::form;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, SHEET, SHEET_TITLE, shorten};
use byo_kit::props::{get, has};
use byo_kit::web::Fetch;

use super::{AGENT, APP, App};
use crate::draw::button;
use crate::feeds::Choice;
use crate::work::Done;

const WINDOW: &str = "add-sheet";
const BODY: &str = "add-body";
const FIELD: &str = "add-field";

/// Some that many people like, for a start. These are only names here: nothing is asked before one of them is added.
const IDEAS: [(&str, &str); 6] = [
    ("BBC News", "https://feeds.bbci.co.uk/news/rss.xml"),
    ("LWN.net", "https://lwn.net/headlines/rss"),
    ("NASA", "https://www.nasa.gov/feed/"),
    ("Planet GNOME", "https://planet.gnome.org/atom.xml"),
    ("Quanta Magazine", "https://www.quantamagazine.org/feed/"),
    ("xkcd", "https://xkcd.com/atom.xml"),
];

const AGREE: &str =
    "The website will be asked for new articles regularly, and sees your IP address.";

/// What the sheet shows
pub struct Adding {
    typed: String,
    note: &'static str,
    /// The number of the search that we wait for
    asked: Option<u64>,
    links: Vec<Link>,
    /// Links were shown the last time, instead of suggestions.
    had_links: bool,
}

impl Adding {
    fn draw(&self, page: &mut Page) {
        let window = [
            val("title", "Add Feed"),
            val("app-id", APP),
            val("parent", "w"),
            val("width", "440"),
            val("height", "480"),
            flag("fixed"),
            flag("sheet"),
            flag("modal"),
        ];
        let body = [
            val("class", SHEET),
            val("events", "keydown"),
            flag("focusable"),
        ];
        page.put_with("app-window", WINDOW, &window, |page| {
            page.put_with("view", BODY, &body, |page| {
                page.text("add-title", "Add a feed", SHEET_TITLE);
                let field = [
                    val("placeholder", "example.org"),
                    val("aria-label", "Address of a website or feed"),
                    val("value", &*self.typed),
                    val("spelling", "off"),
                    val("events", "input,change"),
                    val("class", "w-full"),
                ];
                page.text(
                    "add-text",
                    "Enter the address of a website or feed.",
                    "text-sm text-fg w-full",
                );
                page.put("text-field", FIELD, &field);
                let (note, class) = match (self.asked, self.note) {
                    (Some(_), _) => ("Looking for feeds…", "text-fg-muted"),
                    (None, "") => (AGREE, "text-fg-muted"),
                    (None, note) => (note, "text-danger"),
                };
                page.text("add-note", note, &format!("text-xs w-full {class}"));
                let class = "w-full flex-1 min-h-0 -mx-dialog px-dialog flex-col pt-1";
                page.put_with("scroll-view", "add-list", &[val("class", class)], |page| {
                    self.rows(page)
                });
                page.view(
                    "add-row",
                    "w-full shrink-0 flex-row items-center justify-end gap-buttons",
                    |page| {
                        button("add-cancel", "Cancel", "", page);
                        button("add-ok", "Add", "primary", page);
                    },
                );
            });
        });
    }

    fn rows(&self, page: &mut Page) {
        let row = |id: &str, name: &str, note: &str, page: &mut Page| {
            form::row(
                &format!("{id}-line"),
                &shorten(name, 60),
                &shorten(note, 60),
                page,
                |page| {
                    let props = [
                        val("label", "Add"),
                        val("size", "sm"),
                        val("class", "shrink-0"),
                    ];
                    page.put("button", id, &props);
                },
            );
        };
        if self.links.is_empty() {
            form::card("add-ideas", "Suggestions", page, |page| {
                for (i, (name, url)) in IDEAS.iter().enumerate() {
                    row(&format!("add-idea-{i}"), name, address::short(url), page);
                }
            });
        } else {
            form::card("add-links", "Feeds of this website", page, |page| {
                for (i, link) in self.links.iter().enumerate() {
                    let short = address::short(&link.url);
                    let name = if link.title.is_empty() {
                        short
                    } else {
                        &link.title
                    };
                    row(&format!("add-link-{i}"), name, short, page);
                }
            });
        }
    }
}

/// The feed at an address, or those that the website there has. If it only has one, that is meant.
fn find(web: &dyn Fetch, typed: &str) -> Result<Found, Problem> {
    let look = |at: &str| byo_feeds::fetch::find(web, at, &Ask::new(AGENT));
    match look(typed)? {
        Found::Links(links) if links.len() == 1 => match look(&links[0].url) {
            Ok(Found::Feed(news)) => Ok(Found::Feed(news)),
            _ => Ok(Found::Links(links)),
        },
        found => Ok(found),
    }
}

impl App {
    pub fn open_adding(&mut self, typed: &str, seat: &str) {
        let adding = Adding {
            typed: address::typed(typed).unwrap_or_default(),
            note: "",
            asked: None,
            links: Vec::new(),
            had_links: false,
        };
        self.page(|page| {
            adding.draw(page);
            page.focus(FIELD, seat);
        });
        self.adding = Some(adding);
    }

    fn close_adding(&mut self) {
        if self.adding.take().is_some() {
            self.page(|page| page.remove("app-window", WINDOW));
        }
    }

    fn draw_adding(&mut self) {
        let Some(adding) = &mut self.adding else {
            return;
        };
        let mut page = Page::new(());
        let has_links = !adding.links.is_empty();
        if std::mem::replace(&mut adding.had_links, has_links) != has_links {
            page.remove(
                "form-group",
                if has_links { "add-ideas" } else { "add-links" },
            );
        }
        adding.draw(&mut page);
        page.send(&self.out);
    }

    pub fn adding_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let Some(adding) = &mut self.adding else {
            return false;
        };
        let of = |start: &str| id.strip_prefix(start).and_then(|i| i.parse::<usize>().ok());
        match (id, kind) {
            (FIELD, "input" | "change") => {
                get(props, "value")
                    .unwrap_or_default()
                    .clone_into(&mut adding.typed);
                if kind == "change" && has(props, "entered") {
                    self.look_for();
                }
            }
            ("add-ok", "press") => self.look_for(),
            ("add-cancel", "press") | (WINDOW, "close") => self.close_adding(),
            (BODY, "keydown") if get(props, "key") == Some("Escape") => self.close_adding(),
            (WINDOW, "configure") => self.configure(WINDOW, props),
            (_, "press") => {
                let link = of("add-link-").and_then(|i| adding.links.get(i)).cloned();
                let idea = of("add-idea-").and_then(|i| IDEAS.get(i));
                let outline = match (link, idea) {
                    (Some(link), _) => Outline {
                        title: link.title,
                        url: link.url,
                        ..Outline::default()
                    },
                    (None, Some((name, url))) => Outline {
                        title: (*name).to_owned(),
                        url: (*url).to_owned(),
                        ..Outline::default()
                    },
                    _ => return false,
                };
                let feed = self.add_feed(&outline);
                self.close_adding();
                self.choose(Choice::Feed(feed));
            }
            _ => return false,
        }
        true
    }

    fn look_for(&mut self) {
        let number = self.number();
        let Some(adding) = &mut self.adding else {
            return;
        };
        if adding.asked.is_some() || adding.typed.trim().is_empty() {
            return;
        }
        adding.links.clear();
        adding.note = "";
        if address::typed(&adding.typed).is_none() {
            adding.note = Problem::NoAddress.text();
            return self.draw_adding();
        }
        adding.asked = Some(number);
        let (typed, web) = (adding.typed.clone(), self.web.clone());
        self.workers
            .add(Box::new(move || Done::Found(number, find(&*web, &typed))));
        self.draw_adding();
    }

    pub fn found(&mut self, number: u64, result: Result<Found, Problem>) {
        let Some(adding) = self.adding.as_mut().filter(|a| a.asked == Some(number)) else {
            return;
        };
        adding.asked = None;
        match result {
            Ok(Found::Links(links)) => adding.links = links,
            Err(problem) => adding.note = problem.text(),
            Ok(Found::Feed(news)) => {
                let outline = Outline {
                    title: news.feed.title.clone(),
                    url: news.url.clone(),
                    home: news.feed.home.clone(),
                    folder: String::new(),
                };
                let feed = self.store.add(&outline);
                self.store.news(&feed, *news, self.now);
                self.fetch_icon(&feed);
                self.close_adding();
                return self.choose(Choice::Feed(feed));
            }
        }
        self.draw_adding();
    }
}
