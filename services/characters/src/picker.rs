//! The small one that appears where someone types, over whatever has the focus.

use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, flag_if};

use crate::categories::{self, RECENT, SMILEYS, SYMBOLS};
use crate::details;
use crate::used::Used;
use crate::view::{Settings, View};

/// How long to wait for someone to say where the text goes, and where that is
pub const PATIENCE: Duration = Duration::from_millis(400);

/// How often to look where the caret is by now
pub const REFRESH: Duration = Duration::from_millis(500);

/// The size of a cell, and how many there are in a row and can be seen below each other. It says itself that
/// they are a bit smaller, so that a row always has as many.
const CELL: u32 = 40;
pub const COLUMNS: usize = 10;
pub const ROWS: usize = 6;

const SIZE: (f64, f64) = (424.0, 386.0);

/// How close to the edges of the screen it may be, and to the caret
const EDGE: f64 = 8.0;
const GAP: f64 = 6.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub struct Picker {
    pub number: u64,
    pub seat: String,
    /// What gets the character, once we know
    pub target: Option<String>,
    /// Where that is typed, or the bottom of the target
    pub anchor: Option<Rect>,
    pub view: View,
    pub is_open: bool,
    /// Someone was asked where the caret is, and hasn't said it yet.
    pub is_asking: bool,
    /// When to stop waiting, or to ask again
    pub next: Instant,
}

/// Which there are at the bottom
fn kinds() -> impl Iterator<Item = categories::Category> {
    let all = categories::all().into_iter();
    all.filter(|c| c.group == "Emoji" || c.id == RECENT || c.id == SYMBOLS)
}

/// Below the caret, or above it if there is more space
fn place(anchor: Option<Rect>, screen: (f64, f64)) -> (f64, f64) {
    let (width, height) = SIZE;
    let inside = |at: f64, size: f64, all: f64| at.min(all - EDGE - size).max(EDGE);
    let Some(anchor) = anchor else {
        let middle = |size: f64, all: f64| inside((all - size) / 2.0, size, all);
        return (middle(width, screen.0), middle(height, screen.1));
    };
    let below = anchor.y + anchor.h + GAP;
    let space = screen.1 - EDGE - below;
    let above = anchor.y - GAP - height;
    let y = match space < height && anchor.y - GAP - EDGE > space {
        true => above,
        false => below,
    };
    (
        inside(anchor.x, width, screen.0),
        inside(y, height, screen.1),
    )
}

impl Picker {
    pub fn new(number: u64, seat: String, used: &Used, now: Instant) -> Self {
        let category = if used.recent.is_empty() {
            SMILEYS
        } else {
            RECENT
        };
        let settings = Settings {
            category: Some(category.to_owned()),
            size: Some(CELL - 1),
            outside: vec![val("class", "relative flex-col w-full flex-1 min-h-0")],
            ..Settings::default()
        };
        Self {
            number,
            seat,
            target: None,
            anchor: None,
            view: View::new(format!("k{number}-v"), settings, true, used),
            is_open: false,
            is_asking: false,
            next: now + PATIENCE,
        }
    }

    pub fn id(&self, part: &str) -> String {
        format!("k{}-{part}", self.number)
    }

    /// The view that has all of it. What is typed into it doesn't take the focus from the app.
    pub fn root(&self) -> String {
        format!("k{}", self.number)
    }

    fn panel(&self, screen: (f64, f64)) -> [Prop; 2] {
        let (x, y) = place(self.anchor, screen);
        let (width, height) = SIZE;
        let class = format!(
            "absolute left-[{x:.0}px] top-[{y:.0}px] w-[{width}px] h-[{height}px] flex-col gap-2 p-2.5 \
             rounded-menu border border-line-faint bg-raised shadow-xl pointer-events-auto"
        );
        // What is below it shouldn't get that.
        [val("class", class), val("events", "pointerdown")]
    }

    /// Something was typed since that has moved the caret. It only follows into another line, or it would
    /// tremble.
    pub fn follow(&mut self, anchor: Rect) -> bool {
        let is_same = self.anchor.is_some_and(|old| {
            let is_near = |a: f64, b: f64, most: f64| (a - b).abs() < most;
            is_near(old.y, anchor.y, 3.0)
                && is_near(old.h, anchor.h, 3.0)
                && is_near(old.x, anchor.x, 200.0)
        });
        if !is_same {
            self.anchor = Some(anchor);
        }
        !is_same
    }

    pub fn open(&mut self, used: &Used, screen: (f64, f64), page: &mut Page) {
        self.is_open = true;
        let root = [
            val(
                "class",
                "absolute left-0 top-0 w-full h-full pointer-events-auto",
            ),
            // Before the field gets them
            val("events", "keydown capture, pointerdown"),
            flag("focus-over"),
        ];
        page.patch_with("view", "all", |page| {
            page.put_with("view", &self.root(), &root, |page| {
                page.put_with("view", &self.id("panel"), &self.panel(screen), |page| {
                    self.draw(used, page);
                });
            });
        });
    }

    fn draw(&mut self, used: &Used, page: &mut Page) {
        page.view(
            &self.id("top"),
            "w-full flex-row items-center gap-2 shrink-0",
            |page| {
                page.view(&self.id("field"), "flex-1 min-w-0", |page| {
                    let props = [
                        val("placeholder", "Search"),
                        val("purpose", "search"),
                        val("spelling", "off"),
                        val("events", "input"),
                        val("class", "w-full"),
                    ];
                    page.put("text-field", &self.id("find"), &props);
                });
                let props = [
                    val("icon", "sf:arrow.up.forward.app fd:window-new"),
                    val("label", "Open in Character Map"),
                    val("variant", "bubble"),
                ];
                page.put("button", &self.id("app"), &props);
            },
        );
        self.view.draw(used, page);
        page.view(
            &self.id("foot"),
            "w-full h-5 px-1 flex-row items-center shrink-0",
            |page| {
                let class = "text-xs text-fg-muted truncate flex-1";
                page.text(&self.id("name"), &self.name(), class);
            },
        );
        page.view(
            &self.id("bar"),
            "w-full flex-row justify-center shrink-0",
            |page| {
                page.put_with(
                    "button-group",
                    &self.id("kinds"),
                    &[val("size", "sm")],
                    |page| {
                        for kind in kinds() {
                            let mut props = vec![
                                val("icon", format!("emoji:{}", kind.glyph)),
                                val("label", kind.label),
                            ];
                            flag_if(&mut props, "selected", self.has(&kind.id));
                            page.put("button", &self.id(&format!("kind-{}", kind.id)), &props);
                        }
                    },
                );
            },
        );
    }

    /// Whether a category is what is shown
    fn has(&self, id: &str) -> bool {
        self.view.text.trim().is_empty() && self.view.category == id
    }

    fn name(&self) -> String {
        self.view.current().map(details::title).unwrap_or_default()
    }

    /// Say what the character is called that would be chosen, or another one.
    pub fn say(&self, name: Option<String>, page: &mut Page) {
        let name = name.unwrap_or_else(|| self.name());
        page.patch("text", &self.id("name"), &[val("content", name)]);
    }

    pub fn move_to(&self, screen: (f64, f64), page: &mut Page) {
        page.patch("view", &self.id("panel"), &self.panel(screen));
    }

    /// Show another category, or what fits the text.
    pub fn show(&mut self, category: Option<&str>, text: &str, used: &Used, page: &mut Page) {
        self.view.show(category, text, used, page);
        for kind in kinds() {
            let selected = match self.has(&kind.id) {
                true => flag("selected"),
                false => Prop::remove("selected"),
            };
            page.patch(
                "button",
                &self.id(&format!("kind-{}", kind.id)),
                &[selected],
            );
        }
        self.say(None, page);
    }

    /// The category next to this one, for Tab
    pub fn next_kind(&self, backwards: bool) -> String {
        let ids: Vec<_> = kinds().map(|k| k.id).collect();
        let at = ids
            .iter()
            .position(|id| *id == self.view.category)
            .unwrap_or(0);
        let step = if backwards { ids.len() - 1 } else { 1 };
        ids[(at + step) % ids.len()].clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stays_on_the_screen() {
        let screen = (1280.0, 800.0);
        let at = |x, y| {
            let caret = Rect {
                x,
                y,
                w: 1.0,
                h: 20.0,
            };
            place(Some(caret), screen)
        };
        assert_eq!(at(100.0, 100.0), (100.0, 126.0));
        // Above it
        assert_eq!(at(100.0, 700.0), (100.0, 700.0 - GAP - SIZE.1));
        assert_eq!(at(1270.0, 100.0).0, 1280.0 - EDGE - SIZE.0);
        assert_eq!(at(-50.0, 100.0).0, EDGE);
        assert_eq!(place(None, screen), (428.0, 207.0));
        // Too small for it
        assert_eq!(place(None, (300.0, 200.0)), (EDGE, EDGE));
    }

    #[test]
    fn it_only_follows_into_another_line() {
        let mut picker = Picker::new(1, "c:s".to_owned(), &Used::default(), Instant::now());
        let caret = |x, y| Rect {
            x,
            y,
            w: 1.0,
            h: 20.0,
        };
        assert!(picker.follow(caret(10.0, 10.0)));
        assert!(!picker.follow(caret(26.0, 10.0)));
        assert!(picker.follow(caret(10.0, 34.0)));
    }

    #[test]
    fn tab_goes_through_the_categories() {
        let mut picker = Picker::new(1, "c:s".to_owned(), &Used::default(), Instant::now());
        assert_eq!(picker.view.category, SMILEYS);
        assert_eq!(picker.next_kind(false), "emoji-people");
        assert_eq!(picker.next_kind(true), RECENT);
        picker.view.category = SYMBOLS.to_owned();
        assert_eq!(picker.next_kind(false), RECENT);
        assert_eq!(kinds().count(), 11);
    }
}
