//! What appears next to a word that someone looks up, in whatever app that is.

use byo::Prop;
use byo_kit::dictionary::{self, Article, Size};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, cut};

const WIDTH: f64 = 380.0;
const HIGHEST: f64 = 340.0;

/// If there is that much space below the word, it is there.
const ENOUGH: f64 = 240.0;

/// How close to the edges of the screen it may be, and to the word
const EDGE: f64 = 8.0;
const GAP: f64 = 6.0;

/// What is below the text in it, and around that
const AROUND: f64 = 60.0;

/// Where a word is on the screen
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub height: f64,
}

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
    anchor: Option<Rect>,
    /// How many answers there were, so that the next one starts at the top
    round: usize,
    /// The words that can be pressed
    links: Vec<String>,
    parts: Parts,
}

/// The classes for where it is, and how high the text in it can be
fn place(anchor: Option<Rect>, (width, height): (f64, f64)) -> (String, f64) {
    let own = WIDTH.min(width - 2.0 * EDGE);
    let x = anchor.map_or((width - own) / 2.0, |a| a.x);
    let x = x.min(width - EDGE - own).max(EDGE);
    let (side, space) = match anchor {
        None => (format!("top-[{:.0}px]", height / 4.0), height * 0.75 - EDGE),
        Some(anchor) => {
            // The word can be outside, if someone has scrolled since they have chosen it.
            let y = anchor.y.clamp(0.0, (height - anchor.height).max(0.0));
            let top = y + anchor.height + GAP;
            let below = height - EDGE - top;
            let above = y - GAP - EDGE;
            match below >= ENOUGH || below >= above {
                true => (format!("top-[{top:.0}px]"), below),
                false => (format!("bottom-[{:.0}px]", height - y + GAP), above),
            }
        }
    };
    let most = (space.min(HIGHEST) - AROUND).max(60.0);
    (format!("left-[{x:.0}px] w-[{own:.0}px] {side}"), most)
}

impl Panel {
    /// Put it on the screen. What it says comes with `draw`.
    pub fn open(
        id: String,
        seat: String,
        anchor: Option<Rect>,
        screen: (f64, f64),
        page: &mut Page,
    ) -> Self {
        let panel = Self {
            id,
            seat,
            word: String::new(),
            anchor,
            round: 0,
            links: Vec::new(),
            parts: Parts::default(),
        };
        let root = [
            // A press next to it closes it.
            val(
                "class",
                "absolute left-0 top-0 w-full h-full pointer-events-auto",
            ),
            val("events", "keydown capture, pointerdown"),
            flag("focus-over"),
        ];
        page.patch_with("view", "panels", |page| {
            page.put_with("view", &panel.id, &root, |page| {
                page.put("view", &panel.part("panel"), &panel.props(screen));
            });
        });
        panel
    }

    fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.id)
    }

    fn props(&self, screen: (f64, f64)) -> [Prop; 3] {
        let (place, _) = place(self.anchor, screen);
        let class = format!(
            "absolute {place} flex-col gap-2 p-3 rounded-menu border border-line-faint bg-raised shadow-xl \
             pointer-events-auto"
        );
        // It takes the keys. What is below it shouldn't get clicks.
        [
            val("class", class),
            flag("focusable"),
            val("events", "pointerdown"),
        ]
    }

    pub fn focus(&self, page: &mut Page) {
        page.focus(&self.part("panel"), &self.seat);
    }

    pub fn move_to(&self, screen: (f64, f64), page: &mut Page) {
        page.patch("view", &self.part("panel"), &self.props(screen));
    }

    pub fn draw(&mut self, shown: &Shown, screen: (f64, f64), page: &mut Page) {
        self.round += 1;
        self.links.clear();
        let most = place(self.anchor, screen).1;
        let mut links = Vec::new();
        let text = self.part(&format!("text{}", self.round));
        let body = Part::new("scroll-view", format!("{text}-scroll"), |_, page| {
            let outside = format!("w-full max-h-[{most:.0}px]");
            page.scroll(&text, &outside, "flex-col", |page| {
                links = match shown {
                    Shown::Found(all) => dictionary::draw(&text, all, Size::Short, page),
                    Shown::Unknown(near) => unknown(&text, &self.word, near, page),
                    Shown::Nothing => {
                        let class = "text-sm text-fg w-full";
                        page.text(&format!("{text}-none"), "No dictionaries installed", class);
                        Vec::new()
                    }
                };
            });
        });
        self.links = links;
        let label = match shown {
            Shown::Nothing => "Get Dictionaries",
            _ => "Open in Dictionary",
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
    let text = format!("No results for “{}”", cut(word, 40));
    page.text(&format!("{start}-none"), &text, "text-sm text-fg w-full");
    dictionary::draw_near(start, near, page);
    near.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stays_on_the_screen() {
        let screen = (1280.0, 800.0);
        let at = |x, y| {
            let word = Rect { x, y, height: 20.0 };
            place(Some(word), screen)
        };
        assert_eq!(
            at(100.0, 100.0),
            ("left-[100px] w-[380px] top-[126px]".to_owned(), 280.0)
        );
        // Above it
        assert_eq!(at(100.0, 700.0).0, "left-[100px] w-[380px] bottom-[106px]");
        assert!(at(1270.0, 100.0).0.starts_with("left-[892px]"));
        assert!(at(100.0, -900.0).0.ends_with("top-[26px]"));
        assert!(place(None, screen).0.starts_with("left-[450px]"));
        // Too small for it
        assert_eq!(place(None, (200.0, 100.0)).1, 60.0);
    }
}
