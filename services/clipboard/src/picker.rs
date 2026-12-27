//! The small one that opens with a key, over whatever has the focus.

use std::time::{Duration, Instant};

use byo::Prop;
use byo_clipboard::look::{self, Content};
use byo_clipboard::row::Row;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};

/// How long to wait for someone to say where the caret is
pub const PATIENCE: Duration = Duration::from_millis(300);

const SIZE: (f64, f64) = (660.0, 400.0);

/// What a picture has in it
const SPACE: (f64, f64) = (320.0, 230.0);

/// How close to the edges of the screen it may be, and to the caret
const EDGE: f64 = 8.0;
const GAP: f64 = 6.0;

/// Below the menu bar
const TOP: f64 = 40.0;

/// How many can be seen below each other
pub const SCREENFUL: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Anchor {
    /// Where someone types: left, top and height
    Caret(f64, f64, f64),
    /// The menu bar, which someone has clicked
    Bar,
    Middle,
}

pub struct Picker {
    pub number: u64,
    pub seat: String,
    /// What has the focus below it, once we know, if it takes text
    pub target: Option<String>,
    pub anchor: Anchor,
    pub is_open: bool,
    /// When to stop waiting
    pub until: Instant,
    pub text: String,
    pub rows: Vec<Row>,
    pub current: usize,
    pub range: (usize, usize),
    items: Parts,
    side: Parts,
    foot: Parts,
    /// What the list was told last
    listed: Option<(usize, usize)>,
}

/// Below the caret, or above it if there is more space
fn place(anchor: Anchor, screen: (f64, f64)) -> [f64; 4] {
    let width = SIZE.0.min(screen.0 - 2.0 * EDGE).max(280.0);
    let height = SIZE.1.min(screen.1 - 2.0 * EDGE).max(200.0);
    let inside = |at: f64, size: f64, all: f64| at.min(all - EDGE - size).max(EDGE);
    let (x, y) = match anchor {
        Anchor::Bar => (screen.0, TOP),
        Anchor::Middle => ((screen.0 - width) / 2.0, (screen.1 - height) / 2.0),
        Anchor::Caret(x, y, h) => {
            let below = y + h + GAP;
            let space = screen.1 - EDGE - below;
            match space < height && y - GAP - EDGE > space {
                true => (x, y - GAP - height),
                false => (x, below),
            }
        }
    };
    [
        inside(x, width, screen.0),
        inside(y, height, screen.1),
        width,
        height,
    ]
}

impl Picker {
    pub fn new(number: u64, seat: String, anchor: Anchor, now: Instant) -> Self {
        Self {
            number,
            seat,
            target: None,
            anchor,
            is_open: false,
            until: now + PATIENCE,
            text: String::new(),
            rows: Vec::new(),
            current: 0,
            range: (0, 2 * SCREENFUL),
            items: Parts::default(),
            side: Parts::default(),
            foot: Parts::default(),
            listed: None,
        }
    }

    pub fn id(&self, part: &str) -> String {
        format!("k{}-{part}", self.number)
    }

    pub fn root(&self) -> String {
        format!("k{}", self.number)
    }

    pub fn row(&self) -> Option<&Row> {
        self.rows.get(self.current)
    }

    /// There are others now. What was chosen stays so, if it is still there.
    pub fn set_rows(&mut self, rows: Vec<Row>) {
        let old = self.row().map(|r| r.id);
        let at = rows.iter().position(|r| Some(r.id) == old);
        self.current = at.unwrap_or(self.current).min(rows.len().saturating_sub(1));
        self.rows = rows;
    }

    /// Returns whether there is anything to go to.
    pub fn go(&mut self, by: isize) -> bool {
        let last = self.rows.len().saturating_sub(1);
        self.current = self.current.saturating_add_signed(by).min(last);
        !self.rows.is_empty()
    }

    fn panel(&self, screen: (f64, f64)) -> [Prop; 2] {
        let [x, y, width, height] = place(self.anchor, screen);
        let class = format!(
            "absolute left-[{x:.0}px] top-[{y:.0}px] w-[{width:.0}px] h-[{height:.0}px] flex-col gap-2 \
             p-2.5 rounded-menu border border-line-faint bg-raised shadow-xl pointer-events-auto"
        );
        // What is below it shouldn't get that.
        [val("class", class), val("events", "pointerdown")]
    }

    pub fn move_to(&self, screen: (f64, f64), page: &mut Page) {
        page.patch("view", &self.id("panel"), &self.panel(screen));
    }

    pub fn open(&mut self, screen: (f64, f64), page: &mut Page) {
        self.is_open = true;
        let class = "absolute left-0 top-0 w-full h-full pointer-events-auto";
        let root = [
            val("class", class),
            // Before the field gets them
            val("events", "keydown capture, pointerdown"),
            flag("focus-over"),
        ];
        page.patch_with("view", "all", |page| {
            page.put_with("view", &self.root(), &root, |page| {
                page.put_with("view", &self.id("panel"), &self.panel(screen), |page| {
                    self.frame(page);
                });
            });
        });
    }

    fn frame(&self, page: &mut Page) {
        let class = "w-full flex-row items-center gap-2 shrink-0";
        page.view(&self.id("top"), class, |page| {
            page.view(&self.id("field"), "flex-1 min-w-0", |page| {
                let props = [
                    val("placeholder", "Search clipboard history"),
                    val("purpose", "search"),
                    val("spelling", "off"),
                    val("events", "input"),
                    val("class", "w-full"),
                ];
                page.put("text-field", &self.id("find"), &props);
            });
            for (name, icon, label) in [
                (
                    "do-settings",
                    "sf:gearshape fd:preferences-system",
                    "Settings",
                ),
                (
                    "do-app",
                    "sf:arrow.up.forward.app fd:window-new",
                    "Open in Window",
                ),
            ] {
                let props = [
                    val("icon", icon),
                    val("label", label),
                    val("variant", "bubble"),
                ];
                page.put("button", &self.id(name), &props);
            }
        });
        page.view(
            &self.id("middle"),
            "w-full flex-1 min-h-0 flex-row gap-2.5",
            |page| {
                let list = [
                    val("count", "0"),
                    val("item-height", look::ROW.to_string()),
                    val("class", "w-[280px] h-full shrink min-w-0 p-0"),
                ];
                page.put("list-view", &self.id("list"), &list);
                let class = "flex-1 min-w-0 h-full flex-col gap-2 p-2.5 rounded-card bg-surface";
                page.view(&self.id("side"), class, |_| ());
            },
        );
        let class = "w-full shrink-0 flex-row items-center justify-end gap-buttons";
        page.view(&self.id("foot"), class, |_| ());
    }

    /// `picture` is the prop with the image of what is chosen, and `note` what to say if there is nothing.
    pub fn draw(
        &mut self,
        content: &Content,
        picture: Option<Prop>,
        note: &str,
        now: i64,
        page: &mut Page,
    ) {
        let list = self.id("list");
        let count = self.rows.len();
        let range = self.range.0.min(count)..self.range.1.min(count);
        let item = |i: usize| look::item(&self.id(&format!("item-{i}")), i, &self.rows[i], now);
        let items = range.map(item).collect();
        page.patch("list-view", &list, &[val("count", count.to_string())]);
        self.items.update_in("list-view", &list, items, page);
        let start = self.id("p");
        let side = match self.row() {
            Some(row) => look::preview(&start, row, content, picture, SPACE, "2.5", now),
            None => vec![Part::new("view", format!("{start}-none"), |id, page| {
                let class = "w-full h-full flex-col items-center justify-center p-4";
                page.view(id, class, |page| {
                    let class = "text-sm text-fg-muted text-center";
                    page.text(&format!("{id}-text"), note, class);
                });
            })],
        };
        self.side.update(&self.id("side"), side, page);
        let foot = self.buttons();
        self.foot.update(&self.id("foot"), foot, page);
        let selected = (self.current, count);
        if count > 0 && self.listed != Some(selected) {
            let at = [val("selected", self.current.to_string())];
            page.message("select", &list, &at);
            self.listed = Some(selected);
        }
    }

    fn buttons(&self) -> Vec<Part> {
        let row = self.row();
        let is_pinned = row.is_some_and(|r| r.is_pinned);
        let has_plain = row.is_some_and(|r| r.is_rich);
        let all = [
            ("remove", "Delete", "ghost", row.is_some()),
            (
                "pin",
                if is_pinned { "Unpin" } else { "Pin" },
                "ghost",
                row.is_some(),
            ),
            ("copy", "Copy", "default", row.is_some()),
            ("plain", "Paste as Plain Text", "default", has_plain),
            ("paste", "Paste", "primary", row.is_some()),
        ];
        let shown = all
            .into_iter()
            .filter(|(name, ..)| *name != "plain" || has_plain);
        let part = |(name, label, variant, is_usable): (&str, &str, &str, bool)| {
            Part::new("button", self.id(&format!("do-{name}")), |id, page| {
                let mut props = vec![val("label", label), val("variant", variant)];
                flag_if(&mut props, "disabled", !is_usable);
                page.put("button", id, &props);
            })
        };
        shown.map(part).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stays_on_the_screen() {
        let screen = (1280.0, 800.0);
        let at = |anchor| {
            let [x, y, ..] = place(anchor, screen);
            (x, y)
        };
        assert_eq!(at(Anchor::Caret(100.0, 100.0, 20.0)), (100.0, 126.0));
        assert_eq!(at(Anchor::Caret(100.0, 700.0, 20.0)), (100.0, 294.0));
        assert_eq!(at(Anchor::Caret(1270.0, 100.0, 20.0)).0, 612.0);
        assert_eq!(at(Anchor::Bar), (612.0, 40.0));
        assert_eq!(at(Anchor::Middle), (310.0, 200.0));
        assert_eq!(place(Anchor::Bar, (500.0, 300.0)), [8.0, 8.0, 484.0, 284.0]);
    }

    #[test]
    fn what_is_chosen_stays_so() {
        let mut picker = Picker::new(1, "c:s".to_owned(), Anchor::Middle, Instant::now());
        let row = |id| Row {
            id,
            ..Row::default()
        };
        assert!(!picker.go(1));
        picker.set_rows(vec![row(1), row(2), row(3)]);
        assert!(picker.go(1));
        picker.set_rows(vec![row(4), row(1), row(2), row(3)]);
        assert_eq!(picker.row().unwrap().id, 2);
        // The next one takes the place of one that is gone.
        picker.set_rows(vec![row(4), row(1), row(3)]);
        assert_eq!(picker.row().unwrap().id, 3);
        picker.go(9);
        picker.set_rows(vec![row(4)]);
        assert_eq!(picker.row().unwrap().id, 4);
    }
}
