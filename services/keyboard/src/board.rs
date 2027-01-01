//! Which keys there are, where they are, and which one a finger means.

use crate::layouts::{self, Layout, Script, place_of, shifted};

/// Wider than that, and thumbs would have to go too far.
const WIDEST: f64 = 760.0;

/// How high a row is, with the space around its keys
const ROW: f64 = 54.0;
/// On its side, a phone has less space.
const LOW_ROW: f64 = 40.0;
const LARGE_ROW: f64 = 58.0;

/// Above the first row, and at the sides
const TOP: f64 = 5.0;
const SIDE: f64 = 3.0;

/// Around each key. What is there belongs to the closest one.
const GAP: (f64, f64) = (3.0, 5.0);

/// Below the rows, for what isn't typed: emoji, and hiding all of it
const STRIP: f64 = 32.0;
const STRIP_KEY: f64 = 52.0;

/// How much of the bottom the bar for going home needs on a phone
pub const HOME: f64 = 20.0;

/// What the input methods show can be chosen there, above the keys.
pub const CANDIDATES: f64 = 44.0;

/// The first row while emoji are shown, with their categories
const CATEGORIES_ROW: f64 = 40.0;

/// How far from the keys at the bottom a finger still means one. Next to them is the bar for going home.
const STRIP_REACH: f64 = 10.0;
/// Further up than that, a finger that has left the keys means none any more.
const FAR_ABOVE: f64 = 60.0;

/// Categories of a `character-view`, and what stands for them
pub const CATEGORIES: [(&str, &str); 10] = [
    ("recent", "🕘"),
    ("emoji-smileys", "😀"),
    ("emoji-people", "👋"),
    ("emoji-nature", "🐻"),
    ("emoji-food", "🍔"),
    ("emoji-travel", "🚗"),
    ("emoji-activities", "⚽"),
    ("emoji-objects", "💡"),
    ("emoji-signs", "💟"),
    ("emoji-flags", "🏁"),
];

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    /// How far away a point is. It is 0 inside.
    pub fn distance(&self, x: f64, y: f64) -> f64 {
        let (across, along) = self.beside(x, y);
        across.hypot(along)
    }

    /// How far it is above or below, and then to the side. The row that a finger is in counts more than which key
    /// is closest, as rows start at different places.
    fn beside(&self, x: f64, y: f64) -> (f64, f64) {
        let beside = |at: f64, start: f64, size: f64| (start - at).max(at - start - size).max(0.0);
        (beside(y, self.y, self.h), beside(x, self.x, self.w))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Letters,
    Numbers,
    Symbols,
    Emoji,
}

/// What the field that has the focus is for
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Purpose {
    #[default]
    Text,
    Search,
    Email,
    Url,
    /// Only digits
    Digits,
    /// Also with a comma, or below zero
    Number,
    Phone,
    Password,
    /// Commands, which shouldn't be corrected
    Terminal,
}

impl Purpose {
    /// From `input-purpose`, or the `inputmode` of HTML
    pub fn parse(name: &str) -> Self {
        match name {
            "search" => Self::Search,
            "email" => Self::Email,
            "url" | "uri" => Self::Url,
            "digits" | "numeric" | "pin" => Self::Digits,
            "number" | "decimal" => Self::Number,
            "tel" | "phone" => Self::Phone,
            "password" => Self::Password,
            "terminal" => Self::Terminal,
            _ => Self::Text,
        }
    }

    /// Large keys for numbers only
    fn has_pad(self) -> bool {
        matches!(self, Self::Digits | Self::Number | Self::Phone)
    }

    /// Addresses and most passwords have Latin letters.
    pub fn wants_latin(self) -> bool {
        matches!(self, Self::Email | Self::Url | Self::Password)
    }

    fn has_emoji(self) -> bool {
        matches!(self, Self::Text | Self::Search)
    }
}

/// What the return key does
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Enter {
    /// A new line, or nobody has said it
    #[default]
    Return,
    Search,
    Go,
    Send,
    Next,
    Done,
}

impl Enter {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "return" => Self::Return,
            "search" => Self::Search,
            "go" => Self::Go,
            "send" => Self::Send,
            "next" => Self::Next,
            "done" => Self::Done,
            _ => return None,
        })
    }
}

/// Something to type
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sign {
    /// What is on the key
    pub label: String,
    /// What it inserts
    pub text: String,
    /// Which key it is on an English keyboard, and whether with Shift. It is empty if there is none.
    pub code: String,
    pub has_shift: bool,
}

impl Sign {
    pub fn of(character: char) -> Self {
        let (code, has_shift) = place_of(character).unwrap_or_default();
        Self {
            label: layouts::label(character),
            text: character.to_string(),
            code,
            has_shift,
        }
    }

    pub fn of_text(text: &str) -> Self {
        let mut chars = text.chars();
        match (chars.next(), chars.next()) {
            (Some(one), None) => Self::of(one),
            _ => Self {
                label: text.to_owned(),
                text: text.to_owned(),
                ..Self::default()
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Type(Sign),
    Space,
    Shift,
    Backspace,
    Return,
    /// To other keys
    Page(Page),
    /// The next language
    Globe,
    Hide,
    /// Other emoji, by their place in [`CATEGORIES`]
    Category(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub id: String,
    pub act: Act,
    /// What one sees of it, in the view with all keys
    pub at: Rect,
    /// It is below the rows, or among the categories, where it looks like less.
    pub is_quiet: bool,
}

/// What the keys depend on
#[derive(Clone, Copy)]
pub struct Wants {
    pub screen: (f64, f64),
    pub is_phone: bool,
    /// How much higher keys are, 1 as usual
    pub scale: f64,
    pub layout: &'static Layout,
    pub page: Page,
    pub purpose: Purpose,
    /// Letters are large.
    pub is_shifted: bool,
    pub has_globe: bool,
    pub has_candidates: bool,
}

/// Where everything is
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Board {
    pub keys: Vec<Key>,
    /// Of the view with the keys, on the screen
    pub x: f64,
    pub width: f64,
    /// Of that view, without the bar for going home
    pub inner: f64,
    /// Of all of it
    pub height: f64,
    /// For the emoji
    pub grid: Option<Rect>,
    /// There is space above the keys for what an input method offers.
    pub has_candidates: bool,
    /// Where the rows end
    rows_end: f64,
}

/// A key that isn't placed yet, with how wide it is
struct Cell(f64, &'static str, Act);

struct Rows {
    keys: Vec<Key>,
    y: f64,
    height: f64,
    width: f64,
}

impl Rows {
    /// Put keys next to each other. `units` is how much the whole width is. What is missing is at both sides.
    fn add(&mut self, units: f64, cells: Vec<Cell>) {
        let unit = (self.width - 2.0 * SIDE) / units;
        let taken: f64 = cells.iter().map(|c| c.0).sum();
        let mut x = SIDE + (units - taken).max(0.0) / 2.0 * unit;
        // Where keys are small, more of the space is theirs.
        let (row, gap) = (self.y, GAP.1.min(self.height * 0.09));
        let beside = GAP.0.min(unit * 0.1);
        for (i, Cell(wide, name, act)) in cells.into_iter().enumerate() {
            let id = match name {
                "" => format!("k{row:.0}-{i}"),
                name => name.to_owned(),
            };
            let at = Rect {
                x: x + beside,
                y: row + gap,
                w: wide * unit - 2.0 * beside,
                h: self.height - 2.0 * gap,
            };
            self.keys.push(Key {
                id,
                act,
                at,
                is_quiet: false,
            });
            x += wide * unit;
        }
        self.y += self.height;
    }
}

fn signs(all: &str) -> impl Iterator<Item = Cell> {
    all.chars().map(|c| Cell(1.0, "", Act::Type(Sign::of(c))))
}

fn sign(wide: f64, text: &str) -> Cell {
    Cell(wide, "", Act::Type(Sign::of_text(text)))
}

/// A letter, or whatever an input method makes of that key
fn letter(layout: &Layout, key: char, is_shifted: bool) -> Sign {
    match layout.script {
        // The apostrophe of French isn't another sign with Shift.
        Script::Letters if is_shifted => Sign::of(layout.with_shift(key)),
        Script::Letters => Sign::of(key),
        Script::Places(label) => {
            let key = if is_shifted { shifted(key) } else { key };
            let mut sign = Sign::of(key);
            if let Some(label) = label(key) {
                sign.label = label.to_string();
            }
            sign
        }
    }
}

/// The three signs for money that aren't that of the layout
fn other_money(own: &str) -> impl Iterator<Item = &'static str> {
    let all = ["€", "$", "£", "¥"].into_iter();
    all.filter(move |c| *c != own).take(3)
}

impl Board {
    pub fn new(wants: &Wants) -> Self {
        let width = wants.screen.0.min(WIDEST);
        let is_low = wants.screen.1 < 500.0;
        let has_pad = wants.purpose.has_pad();
        let row = match wants.screen.0 {
            _ if is_low => LOW_ROW,
            w if w >= 600.0 => LARGE_ROW,
            _ => ROW,
        };
        let row = (row * wants.scale).round();
        let count = match wants.page {
            Page::Letters if !has_pad => wants.layout.rows.len() + 1,
            _ => 4,
        };
        // One row more shouldn't take that much more.
        let height = if count > 4 { (row * 0.88).round() } else { row };
        let has_candidates = wants.has_candidates && !has_pad;
        let top = match has_candidates {
            true => CANDIDATES,
            false => TOP,
        };
        let mut rows = Rows {
            keys: Vec::new(),
            y: top,
            height,
            width,
        };
        let rows_end = top + height * count as f64;
        let mut grid = None;
        match wants.page {
            Page::Emoji => {
                rows.height = CATEGORIES_ROW;
                let all = (0..CATEGORIES.len()).map(|i| Cell(1.0, "", Act::Category(i)));
                let end = [Cell(1.25, "backspace", Act::Backspace)];
                rows.add(CATEGORIES.len() as f64 + 1.25, all.chain(end).collect());
                rows.keys.iter_mut().for_each(|k| k.is_quiet = true);
                grid = Some(Rect {
                    x: SIDE,
                    y: rows.y,
                    w: width - 2.0 * SIDE,
                    h: rows_end - rows.y,
                });
            }
            _ if has_pad => pad(wants.purpose, &mut rows),
            Page::Letters => letters(wants, &mut rows),
            Page::Numbers | Page::Symbols => numbers(wants, &mut rows),
        }
        let mut keys = rows.keys;
        let place = |x| Rect {
            x,
            y: rows_end,
            w: STRIP_KEY,
            h: STRIP - 4.0,
        };
        let mut quiet = |id: &str, x: f64, act: Act| {
            keys.push(Key {
                id: id.to_owned(),
                act,
                at: place(x),
                is_quiet: true,
            });
        };
        let side = SIDE + GAP.0;
        if wants.page == Page::Emoji {
            quiet("letters", side, Act::Page(Page::Letters));
        } else if wants.purpose.has_emoji() {
            quiet("emoji", side, Act::Page(Page::Emoji));
        }
        quiet("hide", width - side - STRIP_KEY, Act::Hide);
        let inner = rows_end + STRIP;
        Self {
            keys,
            x: ((wants.screen.0 - width) / 2.0).round(),
            width,
            inner,
            height: inner + if wants.is_phone { HOME } else { 0.0 },
            grid,
            has_candidates,
            rows_end,
        }
    }

    /// The key that a finger means: the closest one, so nothing is lost between them.
    pub fn at(&self, x: f64, y: f64) -> Option<&Key> {
        if y < -FAR_ABOVE {
            return None;
        }
        let is_below = y >= self.rows_end;
        let in_rows = |k: &&Key| k.at.y < self.rows_end;
        let closest = |is_wanted: &dyn Fn(&&Key) -> bool| {
            let keys = self.keys.iter().filter(|k| is_wanted(k));
            let keys = keys.map(|k| (k.at.beside(x, y), k));
            let found = keys.min_by(|(a, _), (b, _)| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
            found.map(|(_, k)| (k.at.distance(x, y), k))
        };
        let strip = closest(&|k| !in_rows(k)).filter(|(far, _)| *far <= STRIP_REACH);
        let found = match strip.filter(|_| is_below) {
            Some(found) => Some(found),
            // The bar for going home is next to those at the bottom, but right below the space bar still means that.
            None => closest(&in_rows).filter(|_| y < self.rows_end + STRIP_REACH),
        };
        // Below the categories are the emoji themselves.
        let found = found.filter(|(far, _)| self.grid.is_none() || *far <= STRIP_REACH);
        found.map(|(_, key)| key)
    }

    #[cfg(test)]
    pub fn find(&self, id: &str) -> Option<&Key> {
        self.keys.iter().find(|k| k.id == id)
    }
}

fn letters(wants: &Wants, rows: &mut Rows) {
    let layout = wants.layout;
    let all = layout.rows;
    let count = |row: &&str| row.chars().count() as f64;
    let last = all.len() - 1;
    let units = all[..last].iter().map(count).fold(10.0, f64::max);
    let cells = |row: &str| -> Vec<Cell> {
        let keys = row.chars().map(|c| letter(layout, c, wants.is_shifted));
        keys.map(|s| Cell(1.0, "", Act::Type(s))).collect()
    };
    for row in &all[..last] {
        rows.add(units, cells(row));
    }
    // Shift and Backspace take what is left at both sides, but are never too narrow.
    let many = count(&all[last]);
    let mut row = cells(all[last]);
    let units = match layout.has_shift {
        true => {
            let wide = ((units - many) / 2.0).max(1.2);
            row.insert(0, Cell(wide, "shift", Act::Shift));
            row.push(Cell(wide, "backspace", Act::Backspace));
            many + 2.0 * wide
        }
        false => {
            let wide = (units - many).max(1.2);
            row.push(Cell(wide, "backspace", Act::Backspace));
            many + wide
        }
    };
    rows.add(units, row);
    rows.add(10.0, bottom(wants, Page::Numbers));
}

fn numbers(wants: &Wants, rows: &mut Rows) {
    let money = wants.layout.currency;
    let (first, second, other) = match wants.page {
        Page::Symbols => {
            let mut second: Vec<Cell> = signs("_\\|~<>").collect();
            second.extend(other_money(money).map(|c| sign(1.0, c)));
            second.push(sign(1.0, "•"));
            ("[]{}#%^*+=", second, Page::Numbers)
        }
        _ => {
            let mut second: Vec<Cell> = signs("-/:;()").collect();
            second.push(sign(1.0, money));
            second.extend(signs("&@\""));
            (wants.layout.digits, second, Page::Symbols)
        }
    };
    rows.add(10.0, signs(first).collect());
    rows.add(10.0, second);
    let mut third = vec![Cell(1.5, "page", Act::Page(other))];
    let marks = wants.layout.marks.chars();
    third.extend(marks.map(|c| Cell(1.4, "", Act::Type(Sign::of(c)))));
    third.push(Cell(1.5, "backspace", Act::Backspace));
    rows.add(10.0, third);
    rows.add(10.0, bottom(wants, Page::Letters));
}

/// The row with the space bar
fn bottom(wants: &Wants, other: Page) -> Vec<Cell> {
    let is_wide = wants.screen.0 >= 600.0;
    let mut start = vec![Cell(1.5, "other", Act::Page(other))];
    if wants.has_globe {
        start.push(Cell(1.1, "globe", Act::Globe));
    }
    let mut end = match wants.purpose {
        Purpose::Email => vec![sign(1.0, "@"), sign(1.0, ".")],
        Purpose::Url => vec![sign(1.2, "."), sign(1.2, "/"), sign(1.7, ".com")],
        _ if is_wide => vec![sign(1.0, ","), sign(1.0, ".")],
        _ => Vec::new(),
    };
    end.push(Cell(2.2, "return", Act::Return));
    let taken: f64 = start.iter().chain(&end).map(|c| c.0).sum();
    start.push(Cell(10.0 - taken, "space", Act::Space));
    start.extend(end);
    start
}

/// Large keys for digits, as on a phone
fn pad(purpose: Purpose, rows: &mut Rows) {
    let backspace = || Cell(1.0, "backspace", Act::Backspace);
    let enter = || Cell(1.0, "return", Act::Return);
    let ends = match purpose {
        Purpose::Digits => [vec![], vec![], vec![]],
        Purpose::Phone => [
            vec![backspace()],
            vec![sign(1.0, "+")],
            vec![Cell(1.0, "space", Act::Space)],
        ],
        _ => [
            vec![backspace()],
            vec![sign(1.0, "-")],
            vec![Cell(1.0, "space", Act::Space)],
        ],
    };
    let units = if purpose == Purpose::Digits { 3.0 } else { 4.0 };
    for (digits, end) in ["123", "456", "789"].into_iter().zip(ends) {
        rows.add(units, signs(digits).chain(end).collect());
    }
    let last = match purpose {
        Purpose::Digits => vec![backspace(), sign(1.0, "0"), enter()],
        Purpose::Phone => vec![sign(1.0, "*"), sign(1.0, "0"), sign(1.0, "#"), enter()],
        _ => vec![sign(1.0, ","), sign(1.0, "0"), sign(1.0, "."), enter()],
    };
    rows.add(units, last);
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::layouts::{LAYOUTS, find, of_source};

    pub fn wants(width: f64, layout: &str) -> Wants {
        Wants {
            screen: (width, 844.0),
            is_phone: true,
            scale: 1.0,
            layout: find(layout).or_else(|| of_source(layout)).unwrap(),
            page: Page::Letters,
            purpose: Purpose::Text,
            is_shifted: false,
            has_globe: true,
            has_candidates: false,
        }
    }

    fn labels(board: &Board) -> String {
        let keys = board.keys.iter().map(|k| match &k.act {
            Act::Type(sign) => sign.label.clone(),
            _ => " ".to_owned(),
        });
        keys.collect::<String>().split_whitespace().collect()
    }

    fn on(board: &Board, x: f64, y: f64) -> &str {
        match &board.at(x, y).unwrap().act {
            Act::Type(sign) => &sign.label,
            _ => &board.at(x, y).unwrap().id,
        }
    }

    #[test]
    fn keys_are_on_the_screen_and_apart() {
        let pages = [Page::Letters, Page::Numbers, Page::Symbols, Page::Emoji];
        let purposes = [
            Purpose::Text,
            Purpose::Email,
            Purpose::Url,
            Purpose::Digits,
            Purpose::Number,
            Purpose::Phone,
        ];
        let sources = ["korean", "korean-3", "japanese", "pinyin", "zhuyin"];
        for width in [320.0, 390.0, 500.0, 1024.0] {
            for id in LAYOUTS.iter().map(|l| l.id).chain(sources) {
                for page in pages {
                    for purpose in purposes {
                        let board = Board::new(&Wants {
                            page,
                            purpose,
                            ..wants(width, id)
                        });
                        let name = format!("{width} {id} {page:?} {purpose:?}");
                        for (i, key) in board.keys.iter().enumerate() {
                            let at = key.at;
                            assert!(at.x >= 0.0 && at.x + at.w <= board.width + 0.1, "{name}");
                            assert!(at.w >= 20.0 && at.h >= 25.0, "{name}: {key:?}");
                            assert!(at.y + at.h <= board.inner, "{name}: {key:?}");
                            for other in &board.keys[..i] {
                                assert_ne!(key.id, other.id, "{name}");
                                let b = other.at;
                                let is_apart = at.x >= b.x + b.w
                                    || b.x >= at.x + at.w
                                    || at.y >= b.y + b.h
                                    || b.y >= at.y + at.h;
                                assert!(is_apart, "{name}: {key:?} {other:?}");
                            }
                            // Its middle is it, whatever is around it.
                            let found = board.at(at.x + at.w / 2.0, at.y + at.h / 2.0);
                            assert_eq!(found, Some(key), "{name}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn what_is_on_them() {
        let board = Board::new(&wants(390.0, "de"));
        assert_eq!(labels(&board), "qwertzuiopüasdfghjklöäyxcvbnm");
        let board = Board::new(&Wants {
            is_shifted: true,
            ..wants(390.0, "fr")
        });
        assert_eq!(labels(&board), "AZERTYUIOPQSDFGHJKLMWXCVBN'");
        let board = Board::new(&wants(390.0, "korean"));
        assert!(labels(&board).starts_with("ㅂㅈㄷㄱㅅ"));
        let Act::Type(sign) = &board.keys[0].act else {
            panic!("no letter")
        };
        assert_eq!((sign.text.as_str(), sign.code.as_str()), ("q", "KeyQ"));
        let board = Board::new(&Wants {
            page: Page::Numbers,
            ..wants(390.0, "en-gb")
        });
        assert_eq!(labels(&board), "1234567890-/:;()£&@\".,?!'");
        let board = Board::new(&Wants {
            page: Page::Symbols,
            ..wants(390.0, "en-gb")
        });
        assert_eq!(labels(&board), "[]{}#%^*+=_\\|~<>€$¥•.,?!'");
    }

    #[test]
    fn fields_have_what_they_need() {
        let of = |purpose| {
            let board = Board::new(&Wants {
                purpose,
                ..wants(390.0, "en")
            });
            (labels(&board), board)
        };
        assert!(of(Purpose::Email).0.ends_with("@."));
        assert!(of(Purpose::Url).0.ends_with("./.com"));
        assert_eq!(of(Purpose::Digits).0, "1234567890");
        assert_eq!(of(Purpose::Number).0, "123456-789,0.");
        assert_eq!(of(Purpose::Phone).0, "123456+789*0#");
        assert!(of(Purpose::Password).1.find("emoji").is_none());
        assert!(of(Purpose::Text).1.find("emoji").is_some());
        assert_eq!(Purpose::parse("numeric"), Purpose::Digits);
        assert_eq!(Purpose::parse("name"), Purpose::Text);
    }

    #[test]
    fn gaps_belong_to_the_closest_key() {
        let board = Board::new(&wants(390.0, "en"));
        let q = board.keys[0].at;
        // At the very edge, and between two of them
        assert_eq!(on(&board, 0.0, 0.0), "q");
        assert_eq!(on(&board, q.x + q.w + 1.0, q.y + 10.0), "q");
        assert_eq!(on(&board, q.x + q.w + 5.0, q.y + 10.0), "w");
        // Next to the second row, which is narrower
        assert_eq!(on(&board, 0.0, q.y + 54.0 + 10.0), "a");
        // Also if a finger has slid a bit above all of them
        assert_eq!(on(&board, 20.0, -20.0), "q");
        assert_eq!(board.at(20.0, -90.0), None);
        // The bar for going home is in the middle of the bottom.
        assert_eq!(board.at(195.0, board.inner), None);
        assert_eq!(on(&board, 385.0, board.inner - 5.0), "hide");
    }

    #[test]
    fn sizes() {
        let phone = Board::new(&wants(390.0, "en"));
        assert_eq!((phone.width, phone.x), (390.0, 0.0));
        assert_eq!(phone.height, 5.0 + 4.0 * 54.0 + 32.0 + 20.0);
        let tablet = Board::new(&Wants {
            is_phone: false,
            ..wants(1024.0, "en")
        });
        assert_eq!((tablet.width, tablet.x), (760.0, 132.0));
        assert_eq!(tablet.height, tablet.inner);
        // Other pages don't change the height.
        for page in [Page::Numbers, Page::Symbols, Page::Emoji] {
            let board = Board::new(&Wants {
                page,
                ..wants(390.0, "en")
            });
            assert_eq!(board.height, phone.height);
        }
        let on_its_side = Board::new(&Wants {
            screen: (844.0, 390.0),
            ..wants(390.0, "en")
        });
        assert!(on_its_side.height < 390.0 * 0.6);
    }
}
