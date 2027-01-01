//! What appears next to a word that someone looks up, in whatever app that is.

use byo::Prop;
use byo_kit::dictionary::{self, Article, Size};
use byo_kit::floating::{self, Floating, Rect};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, cut};
use byo_kit::tr;

const WIDTH: f64 = 380.0;
const HIGHEST: f64 = 340.0;

/// What it says
#[derive(Debug, Clone, PartialEq)]
pub enum Shown {
    /// There are no dictionaries at all.
    Nothing,
    Found(Vec<Article>),
    /// Nobody knows it. These may be what was meant.
    Unknown(Vec<String>),
}

pub struct Panel {
    /// The start of all its IDs
    pub id: String,
    pub seat: String,
    pub word: String,
    /// Someone has moved it, so it stays until they close it.
    pub is_pinned: bool,
    /// How many answers there were, so that the next one starts at the top
    round: usize,
    /// The words that can be pressed
    links: Vec<String>,
    parts: Parts,
}

impl Panel {
    /// Put it on the screen. What it says comes with `draw`.
    pub fn open(id: String, seat: String, anchor: Option<Rect>, page: &mut Page) -> Self {
        let panel = Self {
            id,
            seat,
            word: String::new(),
            is_pinned: false,
            round: 0,
            links: Vec::new(),
            parts: Parts::default(),
        };
        let place = Floating {
            title: tr!("Dictionary"),
            width: WIDTH,
            max_height: Some(HIGHEST),
            anchor,
            is_transient: true,
            ..Floating::default()
        };
        // It takes the keys.
        let content = [
            val(
                "class",
                format!("{} gap-2 px-3 pt-1 pb-3", floating::CONTENT),
            ),
            flag("focusable"),
            val("events", "keydown capture"),
        ];
        page.put_with(floating::KIND, &panel.id, &place.props(), |page| {
            page.put("view", &panel.part("panel"), &content);
        });
        panel
    }

    fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.id)
    }

    pub fn focus(&self, page: &mut Page) {
        page.focus(&self.part("panel"), &self.seat);
    }

    pub fn draw(&mut self, shown: &Shown, page: &mut Page) {
        self.round += 1;
        self.links.clear();
        let mut links = Vec::new();
        let text = self.part(&format!("text{}", self.round));
        let body = Part::new("scroll-view", format!("{text}-scroll"), |_, page| {
            page.scroll(&text, "w-full min-h-0 shrink", "flex-col", |page| {
                links = match shown {
                    Shown::Found(all) => dictionary::draw(&text, all, Size::Short, page),
                    Shown::Unknown(near) => unknown(&text, &self.word, near, page),
                    Shown::Nothing => {
                        let class = "text-sm text-fg w-full";
                        page.text(
                            &format!("{text}-none"),
                            tr!("No dictionaries installed"),
                            class,
                        );
                        Vec::new()
                    }
                };
            });
        });
        self.links = links;
        let label = match shown {
            Shown::Nothing => tr!("Get Dictionaries"),
            _ => tr!("Open in Dictionary"),
        };
        let foot = Part::new("view", self.part("foot"), |id, page| {
            page.view(id, "w-full flex-row justify-end shrink-0", |page| {
                let props = [val("label", label), val("size", "sm")];
                page.put("button", &self.part("app"), &props);
            });
        });
        let panel = self.part("panel");
        self.parts.update(&panel, vec![body, foot], page);
    }

    /// The word that was pressed in it, if it was one
    pub fn pressed(&self, id: &str, props: &[Prop]) -> Option<String> {
        let start = self.part(&format!("text{}", self.round));
        dictionary::pressed(&start, &self.links, id, props).cloned()
    }
}

/// What to say if there is nothing. The words can be pressed like those in articles.
fn unknown(start: &str, word: &str, near: &[String], page: &mut Page) -> Vec<String> {
    let text = tr!("No results for “{text}”", text = cut(word, 40));
    page.text(&format!("{start}-none"), &text, "text-sm text-fg w-full");
    dictionary::draw_near(start, near, page);
    near.to_vec()
}
