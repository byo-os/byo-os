//! Which keys there are, where they are, and which one a finger means.

use crate::full::{self, Level};
use crate::large::{self, Extra, Shape};
use crate::layouts::{self, Layout, Script, place_of, shifted};
use crate::mods::Mod;
use crate::pads::{self, Pad};

/// Wider than that, and thumbs would have to go too far.
const WIDEST: f64 = 760.0;

/// How high a row is, with the space around its keys
const ROW: f64 = 54.0;
/// On its side, a phone has less space.
const LOW_ROW: f64 = 40.0;
const LARGE_ROW: f64 = 58.0;
/// Rows above the letters, compared with theirs
const EXTRA_ROW: f64 = 0.76;

/// From that size on, there is space for a keyboard as a computer has it. Whether it is a tablet doesn't matter.
const LARGE: (f64, f64) = (700.0, 600.0);
/// Keys of such a one aren't wider and higher than that, and all of it takes at most this much of the screen.
const LARGE_KEY: (f64, f64) = (82.0, 64.0);
const LARGE_MOST: f64 = 0.52;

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

/// What the input methods show can be chosen there, above the keys. Our own suggestions are there, too.
pub const CANDIDATES: f64 = 44.0;

/// The first row while emoji are shown, with their categories
const CATEGORIES_ROW: f64 = 40.0;

/// How far from the keys at the bottom a finger still means one. Next to them is the bar for going home.
const STRIP_REACH: f64 = 10.0;
/// Further up than that, a finger that has left the keys means none any more.
const FAR_ABOVE: f64 = 60.0;

/// For one hand: how much of the width of a phone it has, and how wide it is next to everything else
const ONE_HAND: f64 = 0.84;
const COLUMN: f64 = 330.0;
/// How wide one is that people can move, and the part of it that they do that with
const FLOATING: f64 = 350.0;
pub const HANDLE: f64 = 18.0;
/// Each of two halves, without the letters that the other one has as well
const HALF: f64 = 250.0;
const SPLITS_FROM: f64 = 600.0;

/// How much likely letters take from others next to them. What is this close to the middle of a key is always that.
const SURE: f64 = 0.28;
const BLUR: f64 = 0.42;

/// Categories of a `character-view`, and what stands for them
pub const CATEGORIES: [(&str, &str); 9] = [
    ("recent", "🕘"),
    ("emoji-smileys", "😀"),
    ("emoji-nature", "🐻"),
    ("emoji-food", "🍔"),
    ("emoji-activities", "⚽"),
    ("emoji-travel", "🚗"),
    ("emoji-objects", "💡"),
    ("emoji-signs", "🔣"),
    ("emoji-flags", "🏁"),
];

/// The same as one list, for `sideways` of a `character-view`. People come right after faces, as on phones of others.
pub const SIDEWAYS: &str = "recent, emoji-smileys+emoji-people, emoji-nature, emoji-food, emoji-activities, \
                            emoji-travel, emoji-objects, emoji-signs, emoji-flags";

/// The same for what isn't an emoji
pub const CHARACTERS: [(&str, &str); 10] = [
    ("recent", "🕘"),
    ("favorites", "☆"),
    ("symbols", "§"),
    ("punctuation", "¶"),
    ("currency", "¤"),
    ("math", "∑"),
    ("arrows", "→"),
    ("script-latin", "ñ"),
    ("script-greek", "Ω"),
    ("script-cyrillic", "Ж"),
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
    /// All others that Unicode has
    Characters,
    Stickers,
    /// A trackpad instead of keys
    Track,
}

impl Page {
    /// It has something else than keys, with categories above it.
    pub fn categories(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Emoji => &CATEGORIES,
            Self::Characters => &CHARACTERS,
            _ => &[],
        }
    }

    pub fn has_grid(self) -> bool {
        matches!(
            self,
            Self::Emoji | Self::Characters | Self::Stickers | Self::Track
        )
    }
}

/// What the field that has the focus is for
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Purpose {
    #[default]
    Text,
    Search,
    Email,
    Url,
    /// Posts, with names and tags
    Social,
    /// Only digits
    Digits,
    /// Also with a comma, or below zero
    Number,
    /// Something to calculate
    Calculator,
    Phone,
    Password,
    /// Commands, which shouldn't be corrected
    Terminal,
    /// Programs, with many brackets
    Code,
}

impl Purpose {
    /// From `input-purpose`, or the `inputmode` of HTML
    pub fn parse(name: &str) -> Self {
        match name {
            "search" => Self::Search,
            "email" => Self::Email,
            "url" | "uri" => Self::Url,
            "social" => Self::Social,
            "digits" | "numeric" | "pin" => Self::Digits,
            "number" | "decimal" => Self::Number,
            "calculator" => Self::Calculator,
            "tel" | "phone" => Self::Phone,
            "password" => Self::Password,
            "terminal" => Self::Terminal,
            "code" => Self::Code,
            _ => Self::Text,
        }
    }

    /// Large keys for numbers only
    pub fn has_pad(self) -> bool {
        matches!(
            self,
            Self::Digits | Self::Number | Self::Phone | Self::Calculator
        )
    }

    /// Addresses and most passwords have Latin letters, as commands do.
    pub fn wants_latin(self) -> bool {
        matches!(
            self,
            Self::Email | Self::Url | Self::Password | Self::Terminal | Self::Code
        )
    }

    /// Words are written there, which can be suggested.
    pub fn has_words(self) -> bool {
        matches!(self, Self::Text | Self::Search | Self::Social)
    }

    /// Keys there have shortcuts, such as Ctrl+C.
    pub fn has_commands(self) -> bool {
        matches!(self, Self::Terminal | Self::Code)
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
    /// A key that types nothing, by its name and where it is
    Named(&'static str),
    Mod(Mod),
    Caps,
    /// One of a few large keys with several letters, or what belongs to those
    Pad(Pad),
    /// One of those above the keys, by its place
    Word(usize),
    /// To other keys
    Page(Page),
    /// The next language
    Globe,
    Hide,
    /// Text by speaking
    Dictate,
    /// What can be done with the text
    Tools,
    /// As wide as the screen again, or for the other hand
    Move(Spot),
    /// Other emoji, by their place among the categories of the page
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
    /// What is on it, if that isn't clear from what it does
    pub label: &'static str,
    /// What it types with Shift, or without while that is pressed, unless that is only another size of a letter
    pub other: String,
    /// The half for the other hand has it, but nobody sees it here.
    pub is_hidden: bool,
    pub arm: Option<Arm>,
}

/// What a high Enter key has in the upper row besides the rest of it: how far that goes to the left, and how high it is
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arm {
    pub wide: f64,
    pub high: f64,
}

impl Arm {
    /// All that the key `at` has in the upper row
    pub fn row(self, at: Rect) -> Rect {
        Rect {
            x: at.x - self.wide,
            y: at.y,
            w: at.w + self.wide,
            h: self.high,
        }
    }

    /// Whether a place is in it, or closer to it than to the next key
    pub fn has(arm: Option<Self>, at: Rect, x: f64, y: f64) -> bool {
        arm.is_some_and(|arm| arm.row(at).distance(x, y) < 2.0)
    }
}

/// Where the keys are
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Spot {
    #[default]
    Full,
    /// For one hand
    Left,
    Right,
    /// One half for each hand
    Split,
    /// Where someone has put it
    Floating,
}

impl Spot {
    pub fn parse(name: &str) -> Self {
        match name {
            "left" => Self::Left,
            "right" => Self::Right,
            "split" => Self::Split,
            "floating" => Self::Floating,
            _ => Self::Full,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Left => "left",
            Self::Right => "right",
            Self::Split => "split",
            Self::Floating => "floating",
        }
    }
}

/// What is above the keys
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Above {
    #[default]
    Nothing,
    /// What an input method offers, which it draws itself
    Candidates,
    /// So many words of ours. There is space for them also if there are none. The last one can have twice as much of it.
    Words(usize, bool),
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
    /// What is held, as far as it changes what is on the keys
    pub level: Level,
    pub has_globe: bool,
    pub above: Above,
    pub spot: Spot,
    /// Where it is if someone has moved it
    pub moved: Option<(f64, f64)>,
    /// A few large keys instead of one for each letter
    pub has_few: bool,
    // What there is besides the letters
    pub has_digits: bool,
    pub has_mods: bool,
    pub has_arrows: bool,
    pub has_functions: bool,
    pub extra: Extra,
    pub has_emoji: bool,
    pub can_dictate: bool,
    pub has_tools: bool,
    pub has_track: bool,
    pub has_stickers: bool,
    pub is_mac: bool,
    /// Keys for numbers begin with 7, as on a calculator, not with 1, as on a phone.
    pub is_calculator: bool,
}

/// A part of it that one sees, with keys on it
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pane {
    /// In the same way as the keys
    pub at: Rect,
    /// It isn't at an edge of the screen.
    pub is_loose: bool,
}

/// How much of the screen it takes at each side
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sides {
    pub bottom: f64,
    pub left: f64,
    pub right: f64,
}

/// Where everything is
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Board {
    pub keys: Vec<Key>,
    /// Of what the keys are in, on the screen
    pub x: f64,
    pub y: f64,
    pub width: f64,
    /// Of that, without the bar for going home
    pub inner: f64,
    /// Of all of it
    pub height: f64,
    pub panes: Vec<Pane>,
    pub takes: Sides,
    /// For the emoji
    pub grid: Option<Rect>,
    /// There is space above the keys for what an input method offers.
    pub has_candidates: bool,
    /// People can move it.
    pub is_loose: bool,
    /// All keys of a computer keyboard
    pub is_large: bool,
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
            self.keys.push(Key::new(id, act, at));
            x += wide * unit;
        }
        self.y += self.height;
    }

    /// The key that was added as the last one is two, one above the other.
    fn halve(&mut self, id: &str, below: &str, act: Act) {
        let Some(up) = self.keys.iter_mut().find(|k| k.id == id) else {
            return;
        };
        up.at.h = (up.at.h - 2.0) / 2.0;
        let at = Rect {
            y: up.at.y + up.at.h + 2.0,
            ..up.at
        };
        self.keys.push(Key::new(below.to_owned(), act, at));
    }
}

impl Key {
    fn new(id: String, act: Act, at: Rect) -> Self {
        Self {
            id,
            act,
            at,
            is_quiet: false,
            label: "",
            other: String::new(),
            is_hidden: false,
            arm: None,
        }
    }

    /// See [`Rect::beside`]
    fn beside(&self, x: f64, y: f64) -> (f64, f64) {
        match Arm::has(self.arm, self.at, x, y) {
            true => (0.0, 0.0),
            false => self.at.beside(x, y),
        }
    }
}

fn signs(all: &str) -> impl Iterator<Item = Cell> {
    all.chars().map(|c| Cell(1.0, "", Act::Type(Sign::of(c))))
}

fn sign(wide: f64, text: &str) -> Cell {
    Cell(wide, "", Act::Type(Sign::of_text(text)))
}

/// Where a letter is on a real keyboard for it, so that shortcuts work with any letters
fn with_place(mut sign: Sign, layout: &Layout) -> Sign {
    let mut chars = sign.text.chars();
    if let (true, Some(one), None) = (sign.code.is_empty(), chars.next(), chars.next()) {
        let full = full::of(layout);
        for shift in [false, true] {
            let level = Level {
                shift,
                ..Level::default()
            };
            let mut codes = full::CODES.iter().flat_map(|row| row.iter());
            if let Some(code) = codes.find(|c| full.sign(c, level) == Some(one)) {
                (sign.code, sign.has_shift) = ((*code).to_owned(), shift);
                break;
            }
        }
    }
    sign
}

/// A letter, or whatever an input method makes of that key
fn letter(layout: &Layout, key: char, is_shifted: bool) -> Sign {
    match layout.script {
        // The apostrophe of French isn't another sign with Shift.
        Script::Letters if is_shifted => with_place(Sign::of(layout.with_shift(key)), layout),
        Script::Letters => with_place(Sign::of(key), layout),
        Script::Places(label) => {
            let key = if is_shifted { shifted(key) } else { key };
            let mut sign = Sign::of(key);
            if let Some(label) = label(key) {
                sign.label = layouts::label(label);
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

/// What it is made of, before it is known where on the screen it is
struct Made {
    rows: Rows,
    rows_end: f64,
    grid: Option<Rect>,
}

impl Wants {
    /// There is space for the keys of a computer.
    pub fn is_large(&self) -> bool {
        self.screen.0 >= LARGE.0 && self.screen.1 >= LARGE.1
    }

    fn is_low(&self) -> bool {
        self.screen.1 < 500.0
    }

    /// What is possible of what someone wants
    fn spot(&self) -> Spot {
        match self.spot {
            Spot::Split if self.screen.0 < SPLITS_FROM || self.page.has_grid() => Spot::Full,
            Spot::Split if self.purpose.has_pad() => Spot::Full,
            spot => spot,
        }
    }

    fn has_all_keys(&self) -> bool {
        let is_plain = matches!(self.page, Page::Letters | Page::Numbers | Page::Symbols);
        self.is_large() && self.spot() == Spot::Full && is_plain && !self.purpose.has_pad()
    }

    pub fn is_shifted(&self) -> bool {
        self.level.shift != self.level.caps
    }

    fn row(&self) -> f64 {
        let is_column = matches!(self.spot(), Spot::Left | Spot::Right | Spot::Floating);
        let row = match self.screen.0 {
            _ if is_column && !self.is_phone || is_column && self.is_low() => ROW - 4.0,
            _ if self.is_low() => LOW_ROW,
            w if w >= 600.0 => LARGE_ROW,
            _ => ROW,
        };
        (row * self.scale).round()
    }

    /// Those of a computer keyboard
    fn shape(&self) -> Shape {
        Shape {
            full: full::of(self.layout),
            has_functions: self.has_functions,
            extra: self.extra,
            has_globe: self.has_globe,
            is_mac: self.is_mac,
            decimal: self.layout.decimal(),
        }
    }

    /// How large a letter is there
    fn large_key(&self) -> (f64, f64) {
        let shape = self.shape();
        let wide = ((self.screen.0 - 2.0 * SIDE) / shape.units()).min(LARGE_KEY.0);
        let high = (wide * self.scale).min(LARGE_KEY.1 * self.scale);
        let most = self.screen.1 * LARGE_MOST / (shape.rows() + 1.0);
        (wide, high.min(most).round())
    }

    /// How wide the keys are, without the space between two halves
    fn width(&self) -> f64 {
        let screen = self.screen.0;
        match self.spot() {
            Spot::Full if self.has_all_keys() => {
                let wide = self.large_key().0 * self.shape().units() + 2.0 * SIDE;
                wide.min(screen)
            }
            Spot::Full if self.purpose.has_pad() && self.is_large() => 420.0,
            Spot::Full => screen.min(WIDEST),
            Spot::Left | Spot::Right if self.is_phone && !self.is_low() => {
                (screen * ONE_HAND).round()
            }
            Spot::Left | Spot::Right => COLUMN.min((screen * 0.45).round()),
            Spot::Split => 2.0 * HALF.min((screen * 0.34).round()),
            Spot::Floating => FLOATING.min(screen - 16.0),
        }
    }

    fn make(&self, width: f64) -> Made {
        let row = self.row();
        let has_pad = self.purpose.has_pad();
        let has_few = self.has_few && self.page == Page::Letters && !has_pad;
        let extras = match self.page {
            Page::Letters if !has_pad && !has_few => self.extra_rows(),
            _ => Vec::new(),
        };
        let count = match self.page {
            Page::Letters if !has_pad && !has_few => self.layout.rows.len() + 1,
            _ => 4,
        };
        // One row more shouldn't take that much more.
        let height = if count > 4 { (row * 0.88).round() } else { row };
        let extra = (row * EXTRA_ROW).round();
        let top = match self.above {
            Above::Nothing => TOP,
            _ if has_pad => TOP,
            _ => CANDIDATES,
        };
        let mut rows = Rows {
            keys: Vec::new(),
            y: top,
            height,
            width,
        };
        // Other pages are as high as the letters.
        let mut others = self.extra_rows().len() as f64 * extra;
        if has_pad || self.page.has_grid() {
            others = 0.0;
        }
        let rows_end = top + height * count as f64 + others;
        let mut grid = None;
        if let (Above::Words(count, is_wide), false) = (self.above, has_pad) {
            words(count, is_wide, width, &mut rows);
        }
        match self.page {
            _ if has_pad => pad(self, &mut rows),
            page if page.has_grid() => {
                let all = page.categories();
                // Trackpads have nothing above them.
                if !all.is_empty() {
                    rows.height = CATEGORIES_ROW;
                    let cells = (0..all.len()).map(|i| Cell(1.0, "", Act::Category(i)));
                    let end = [Cell(1.25, "backspace", Act::Backspace)];
                    rows.add(all.len() as f64 + 1.25, cells.chain(end).collect());
                }
                rows.keys.iter_mut().for_each(|k| k.is_quiet = true);
                grid = Some(Rect {
                    x: SIDE,
                    y: rows.y,
                    w: width - 2.0 * SIDE,
                    h: rows_end - rows.y,
                });
            }
            _ if has_few => {
                for (units, cells) in pads::rows(self.layout, self.has_globe) {
                    let cells = cells.into_iter().map(|(w, name, act)| Cell(w, name, act));
                    rows.add(units, cells.collect());
                }
            }
            Page::Letters => {
                rows.height = extra;
                for cells in extras {
                    let units = cells.iter().map(|c| c.0).sum();
                    rows.add(units, cells);
                }
                rows.height = height;
                letters(self, &mut rows);
            }
            _ => {
                rows.height = (rows_end - top) / 4.0;
                numbers(self, &mut rows);
            }
        }
        Made {
            rows,
            rows_end,
            grid,
        }
    }

    /// What is above the letters
    fn extra_rows(&self) -> Vec<Vec<Cell>> {
        let named = |wide, id, name| Cell(wide, id, Act::Named(name));
        let modifier = |id, one| Cell(1.2, id, Act::Mod(one));
        let mut all = Vec::new();
        let is_terminal = self.purpose == Purpose::Terminal;
        if self.has_mods {
            let mut row = vec![named(1.2, "escape", "Escape"), named(1.2, "tab", "Tab")];
            row.push(modifier("ctrl", Mod::Ctrl));
            row.push(modifier("alt", Mod::Alt));
            if is_terminal {
                row.extend(signs("|/~-_"));
            } else {
                row.push(modifier("meta", Mod::Meta));
                row.push(named(1.2, "home", "Home"));
                row.push(named(1.2, "end", "End"));
                row.push(named(1.2, "delete", "Delete"));
            }
            all.push(row);
        }
        if self.purpose == Purpose::Code && !(self.is_low() && self.has_mods) {
            let mut row = Vec::new();
            if !self.has_mods {
                row.push(named(1.2, "tab", "Tab"));
            }
            row.extend(signs("(){}[];\"_="));
            all.push(row);
        }
        if self.has_digits && !self.is_low() {
            all.push(signs(self.layout.digits).collect());
        }
        all
    }

    /// The same with all keys of a computer
    fn make_large(&self) -> Made {
        let (wide, high) = self.large_key();
        let shape = self.shape();
        let top = match self.above {
            Above::Nothing => TOP,
            _ => CANDIDATES,
        };
        let width = self.width();
        let mut rows = Rows {
            keys: Vec::new(),
            y: top,
            height: high,
            width,
        };
        if let Above::Words(count, is_wide) = self.above {
            words(count, is_wide, width, &mut rows);
        }
        let left = (width - wide * shape.units()) / 2.0;
        for key in shape.place(wide, high) {
            let act = match key.act {
                large::Act::Sign => Act::Type(self.sign_of(key.code)),
                large::Act::Types(sign) => Act::Type(Sign {
                    code: key.code.to_owned(),
                    has_shift: false,
                    ..Sign::of(sign)
                }),
                large::Act::Space => Act::Space,
                large::Act::Named("Enter") => Act::Return,
                large::Act::Named("Backspace") => Act::Backspace,
                large::Act::Named(name) => Act::Named(name),
                large::Act::Mod(Mod::Shift) => Act::Shift,
                large::Act::Mod(one) => Act::Mod(one),
                large::Act::Caps => Act::Caps,
                large::Act::Globe => Act::Globe,
            };
            let other = match key.act {
                large::Act::Sign => self.other_of(key.code),
                _ => String::new(),
            };
            let at = Rect {
                x: key.at.x + left,
                y: key.at.y + top,
                ..key.at
            };
            let id = match key.code {
                "Backspace" => "backspace",
                "Enter" => "return",
                "ShiftLeft" => "shift",
                "Space" => "space",
                "Globe" => "globe",
                code => code,
            };
            let mut made = Key::new(id.to_owned(), act, at);
            (made.label, made.other, made.arm) = (key.label, other, key.arm);
            rows.keys.push(made);
        }
        Made {
            rows,
            rows_end: top + high * shape.rows(),
            grid: None,
        }
    }

    /// What a key of a computer types now. It can be an accent that waits for a letter.
    fn sign_of(&self, code: &str) -> Sign {
        self.sign_at(code, self.level)
    }

    /// What is above that on the key, as on a real one
    fn other_of(&self, code: &str) -> String {
        let level = Level {
            shift: !self.level.shift,
            ..self.level
        };
        let (now, other) = (self.sign_of(code), self.sign_at(code, level));
        match now.text.to_lowercase() == other.text.to_lowercase() {
            true => String::new(),
            false => other.label,
        }
    }

    fn sign_at(&self, code: &str, level: Level) -> Sign {
        let Some(one) = full::of(self.layout).sign(code, level) else {
            return Sign::default();
        };
        let label = match self.layout.script {
            Script::Places(label) => layouts::label(label(one).unwrap_or(one)),
            Script::Letters if full::is_accent(one) => full::alone(one).to_string(),
            Script::Letters => layouts::label(one),
        };
        Sign {
            label,
            text: one.to_string(),
            code: code.to_owned(),
            has_shift: level.shift,
        }
    }
}

/// Suggestions next to each other, above the keys
fn words(count: usize, is_wide: bool, width: f64, rows: &mut Rows) {
    let wide = (width - 2.0 * SIDE) / (count + usize::from(is_wide)).max(1) as f64;
    for i in 0..count {
        let at = Rect {
            x: SIDE + wide * i as f64 + 2.0,
            y: 4.0,
            w: if is_wide && i + 1 == count { 2.0 } else { 1.0 } * wide - 4.0,
            h: CANDIDATES - 7.0,
        };
        let mut key = Key::new(format!("word-{i}"), Act::Word(i), at);
        key.is_quiet = true;
        rows.keys.push(key);
    }
}

impl Board {
    pub fn new(wants: &Wants) -> Self {
        let is_large = wants.has_all_keys();
        let width = wants.width();
        let made = match is_large {
            true => wants.make_large(),
            false => wants.make(width),
        };
        let rows_end = made.rows_end;
        let has_pad = wants.purpose.has_pad();
        let has_candidates = wants.above == Above::Candidates && !has_pad;
        let spot = wants.spot();
        let mut board = Self {
            keys: made.rows.keys,
            width,
            grid: made.grid,
            has_candidates,
            is_large,
            rows_end,
            inner: rows_end + STRIP,
            is_loose: spot == Spot::Floating
                || spot == Spot::Split && !(wants.is_phone || wants.is_low()),
            ..Self::default()
        };
        board.add_strip(wants);
        if spot == Spot::Split {
            board.split(wants);
        }
        board.place(wants, spot);
        board
    }

    /// What is below the rows
    fn add_strip(&mut self, wants: &Wants) {
        let side = SIDE + GAP.0;
        let y = self.rows_end;
        let mut quiet = |id: &str, x: f64, act: Act| {
            let at = Rect {
                x,
                y,
                w: STRIP_KEY,
                h: STRIP - 4.0,
            };
            let mut key = Key::new(id.to_owned(), act, at);
            key.is_quiet = true;
            self.keys.push(key);
        };
        let mut start: Vec<(&str, Act)> = Vec::new();
        if wants.page.has_grid() {
            start.push(("letters", Act::Page(Page::Letters)));
            if wants.page != Page::Track {
                for (id, page) in [
                    ("emoji", Page::Emoji),
                    ("stickers", Page::Stickers),
                    ("characters", Page::Characters),
                ] {
                    let is_there = page != Page::Stickers || wants.has_stickers;
                    if page != wants.page && is_there {
                        start.push((id, Act::Page(page)));
                    }
                }
            }
        } else if wants.has_emoji {
            start.push(("emoji", Act::Page(Page::Emoji)));
        }
        if wants.has_track && wants.page != Page::Track {
            start.push(("track", Act::Page(Page::Track)));
        }
        let mut end: Vec<(&str, Act)> = vec![("hide", Act::Hide)];
        if wants.can_dictate && !wants.page.has_grid() {
            end.push(("dictate", Act::Dictate));
        }
        if wants.has_tools && !wants.page.has_grid() {
            end.push(("tools", Act::Tools));
        }
        for (i, (id, act)) in start.into_iter().enumerate() {
            quiet(id, side + STRIP_KEY * i as f64, act);
        }
        for (i, (id, act)) in end.into_iter().enumerate() {
            quiet(id, self.width - side - STRIP_KEY * (i + 1) as f64, act);
        }
    }

    /// Each hand gets its half, at its side of the screen. The letters next to where it is cut are in both, as far as
    /// fingers know: people who are used to reach for them with the other hand still hit them.
    fn split(&mut self, wants: &Wants) {
        let (middle, apart) = (self.width / 2.0, wants.screen.0 - self.width);
        let unit = (self.width - 2.0 * SIDE) / 10.0;
        // How wide a half is, with space for the letters of the other one
        let wide = middle + 1.1 * unit;
        let space = self.keys.iter().find(|k| matches!(k.act, Act::Space));
        let bottom = space.map(|k| k.at.y);
        let mut all: Vec<Key> = Vec::new();
        for mut key in std::mem::take(&mut self.keys) {
            let (start, end) = (key.at.x, key.at.x + key.at.w);
            let center = (start + end) / 2.0;
            let is_right = center > middle + 1.0;
            let is_letter = matches!(key.act, Act::Type(_));
            let is_wide = key.at.w > 1.6 * unit && start < middle - 1.0 && end > middle + 1.0;
            if is_wide && matches!(key.act, Act::Space | Act::Word(_)) {
                // Each thumb has one of its own.
                let mut other = key.clone();
                // The space bar goes up to the edge, as there is nothing else.
                let inner = match key.act {
                    Act::Space => wide - SIDE - GAP.0,
                    _ => middle - GAP.0,
                };
                key.at.w = inner - start;
                other.at.x = self.width - inner + apart;
                other.at.w = end + apart - other.at.x;
                other.id += "-2";
                all.extend([key, other]);
                continue;
            }
            let is_close = (center - middle).abs() < 1.3 * unit;
            if is_letter && is_close && Some(key.at.y) != bottom {
                let mut other = key.clone();
                other.at.x += if is_right { 0.0 } else { apart };
                other.id += "-2";
                other.is_hidden = true;
                all.push(other);
            }
            if is_right {
                key.at.x += apart;
            }
            all.push(key);
        }
        self.keys = all;
        self.width = wants.screen.0;
        let pane = |x| Pane {
            at: Rect {
                x,
                y: 0.0,
                w: wide,
                h: self.inner,
            },
            is_loose: false,
        };
        self.panes = vec![pane(0.0), pane(self.width - wide)];
    }

    /// Where it is on the screen
    fn place(&mut self, wants: &Wants, spot: Spot) {
        let (wide, high) = wants.screen;
        let home = if wants.is_phone { HOME } else { 0.0 };
        self.height = self.inner + home;
        self.y = high - self.height;
        // Next to everything else, on a phone that lies on its side
        let is_beside = wants.is_low() && matches!(spot, Spot::Left | Spot::Right | Spot::Split);
        let full = Rect {
            x: 0.0,
            y: 0.0,
            w: self.width,
            h: self.height,
        };
        match spot {
            Spot::Full => {
                self.x = ((wide - self.width) / 2.0).round();
                self.panes = vec![Pane {
                    at: Rect {
                        x: -self.x,
                        w: wide,
                        ..full
                    },
                    is_loose: false,
                }];
            }
            Spot::Left | Spot::Right => {
                self.x = if spot == Spot::Left {
                    0.0
                } else {
                    wide - self.width
                };
                // On a phone, what is left is at the other side, with a key to change that.
                let x = if is_beside { 0.0 } else { -self.x };
                self.panes = vec![Pane {
                    at: Rect {
                        x,
                        w: if is_beside { self.width } else { wide },
                        ..full
                    },
                    is_loose: false,
                }];
                if !is_beside && wants.is_phone {
                    self.add_moves(wants, spot);
                }
            }
            Spot::Split => {
                for pane in &mut self.panes {
                    pane.at.h = self.height;
                }
            }
            Spot::Floating => {
                self.x = ((wide - self.width) / 2.0).round();
                self.panes = vec![Pane {
                    at: full,
                    is_loose: true,
                }];
            }
        }
        if self.is_loose {
            // The handle is below the rows, next to what is there.
            self.height = self.inner + HANDLE;
            let (x, y) = wants.moved.unwrap_or((self.x, high - self.height - 24.0));
            if spot == Spot::Floating {
                self.x = x.clamp(0.0, (wide - self.width).max(0.0));
            }
            self.y = y.clamp(0.0, (high - self.height).max(0.0));
            for pane in &mut self.panes {
                (pane.at.h, pane.is_loose) = (self.height, true);
            }
            return;
        }
        if is_beside {
            // They go up to the top, so that nothing is above them.
            for pane in &mut self.panes {
                pane.at.y = -self.y;
                pane.at.h = high;
            }
            let wide = self.panes.first().map_or(0.0, |p| p.at.w);
            self.takes = Sides {
                bottom: 0.0,
                left: if spot == Spot::Right { 0.0 } else { wide },
                right: if spot == Spot::Left { 0.0 } else { wide },
            };
            return;
        }
        self.takes.bottom = self.height;
    }

    /// Next to keys for one hand
    fn add_moves(&mut self, wants: &Wants, spot: Spot) {
        let free = wants.screen.0 - self.width;
        let (x, other) = match spot {
            Spot::Left => (self.width, Spot::Right),
            _ => (-free, Spot::Left),
        };
        let size = (free - 2.0 * GAP.0).min(48.0);
        let middle = self.rows_end / 2.0;
        for (id, y, act) in [
            ("full", middle - size - 6.0, Act::Move(Spot::Full)),
            ("other-hand", middle + 6.0, Act::Move(other)),
        ] {
            let at = Rect {
                x: x + (free - size) / 2.0,
                y,
                w: size,
                h: size,
            };
            let mut key = Key::new(id.to_owned(), act, at);
            key.is_quiet = true;
            self.keys.push(key);
        }
    }

    /// The key that a finger means: the closest one, so nothing is lost between them.
    pub fn at(&self, x: f64, y: f64) -> Option<&Key> {
        if y < -FAR_ABOVE {
            return None;
        }
        let is_below = y >= self.rows_end;
        let is_move = |k: &Key| matches!(k.act, Act::Move(_));
        if let Some(key) = self
            .keys
            .iter()
            .find(|k| is_move(k) && k.at.distance(x, y) <= 6.0)
        {
            return Some(key);
        }
        let in_rows = |k: &&Key| k.at.y < self.rows_end && !is_move(k);
        let closest = |is_wanted: &dyn Fn(&&Key) -> bool| {
            let keys = self.keys.iter().filter(|k| is_wanted(k));
            let keys = keys.map(|k| (k.beside(x, y), k));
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

    /// The same, but letters that are likely next are larger than they look. `likely` says how much, from 0 to 1.
    pub fn at_likely(&self, x: f64, y: f64, likely: &dyn Fn(char) -> f64) -> Option<&Key> {
        let found = self.at(x, y)?;
        let letter = |key: &Key| match &key.act {
            Act::Type(sign) => sign.text.chars().next().filter(|c| c.is_alphabetic()),
            _ => None,
        };
        // The space bar and so on are where they look.
        if letter(found).is_none() {
            return Some(found);
        }
        // In sizes of a key
        let far = |key: &Key| {
            let at = key.at;
            let across = (x - at.x - at.w / 2.0) / (at.w + 2.0 * GAP.0);
            let down = (y - at.y - at.h / 2.0) / (at.h + 2.0 * GAP.1);
            across.hypot(down)
        };
        if far(found) <= SURE {
            return Some(found);
        }
        let score = |key: &Key, one: char| {
            let far = far(key) / BLUR;
            // Nothing is impossible: names and so on aren't in any dictionary.
            (likely(one) + 0.03).ln() * 0.5 - far * far / 2.0
        };
        let keys = self.keys.iter().filter(|k| far(k) < 0.95);
        let keys = keys.filter_map(|k| Some((score(k, letter(k)?), k)));
        keys.max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, k)| k)
    }

    /// The keys in one of its parts, with where they are in there. Nobody sees those that are hidden.
    pub fn keys_of(&self, index: usize) -> Vec<Key> {
        let Some(pane) = self.panes.get(index).map(|p| p.at) else {
            return Vec::new();
        };
        let is_in = |key: &&Key| {
            let middle = key.at.x + key.at.w / 2.0;
            !key.is_hidden && middle >= pane.x && middle < pane.x + pane.w
        };
        let moved = |key: &Key| {
            let mut key = key.clone();
            key.at.x -= pane.x;
            key.at.y -= pane.y;
            key
        };
        self.keys.iter().filter(is_in).map(moved).collect()
    }

    /// Where a letter is, for words that someone draws
    pub fn center_of(&self, letter: char) -> Option<(f64, f64)> {
        let is_it = |k: &&Key| match &k.act {
            Act::Type(sign) => !k.is_hidden && sign.text.to_lowercase().starts_with(letter),
            _ => false,
        };
        let at = self.keys.iter().find(is_it)?.at;
        Some((at.x + at.w / 2.0, at.y + at.h / 2.0))
    }

    /// How wide a letter is, with the space around it
    pub fn key_size(&self) -> f64 {
        let is_letter = |k: &&Key| matches!(k.act, Act::Type(_)) && !k.is_hidden;
        let first = self.keys.iter().find(is_letter);
        first.map_or(39.0, |k| k.at.w + 2.0 * GAP.0)
    }

    /// The letters that a finger can have meant, and how unlikely each is, for finding words. `letter` is the one that it was.
    pub fn letters_near(&self, x: f64, y: f64, letter: char) -> Vec<(char, f32)> {
        /// How far fingers usually are from the middle of a key, in sizes of one
        const BLUR: f64 = 0.45;
        const MOST: f64 = 7.0;
        let size = self.key_size();
        let cost = |key: &Key| {
            let Act::Type(sign) = &key.act else {
                return None;
            };
            let one = *byo_words::fold(&sign.text).first()?;
            let at = key.at;
            let across = (x - at.x - at.w / 2.0) / size;
            let down = (y - at.y - at.h / 2.0) / (at.h + 2.0 * GAP.1);
            Some((one, (across * across + down * down) / (BLUR * BLUR) / 2.0))
        };
        let mut all: Vec<(char, f64)> = self.keys.iter().filter_map(cost).collect();
        let own = all
            .iter()
            .filter(|(c, _)| *c == letter)
            .map(|(_, far)| *far);
        let least = own.fold(f64::MAX, f64::min);
        // It was held, or comes from elsewhere.
        if least > MOST {
            return vec![(letter, 0.0)];
        }
        all.retain(|(c, far)| far - least < MOST && (*c == letter || c.is_alphabetic()));
        all.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut found: Vec<(char, f32)> = Vec::new();
        for (one, far) in all {
            if !found.iter().any(|(c, _)| *c == one) {
                found.push((one, (far - least).max(0.0) as f32));
            }
        }
        found
    }

    /// The handle with which one moves it
    pub fn is_handle(&self, y: f64) -> bool {
        self.is_loose && y > self.inner - 4.0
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
        let keys = row.chars().map(|c| letter(layout, c, wants.is_shifted()));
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
    add_bottom(wants, Page::Numbers, rows);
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
    add_bottom(wants, Page::Letters, rows);
}

/// The row with the space bar
fn add_bottom(wants: &Wants, other: Page, rows: &mut Rows) {
    let is_wide = wants.screen.0 >= 600.0;
    let few = wants.has_arrows;
    let mut start = vec![Cell(if few { 1.3 } else { 1.5 }, "other", Act::Page(other))];
    if wants.has_globe {
        start.push(Cell(if few { 1.0 } else { 1.1 }, "globe", Act::Globe));
    }
    let mut end = match wants.purpose {
        _ if few && !is_wide => Vec::new(),
        Purpose::Email => vec![sign(1.0, "@"), sign(1.0, ".")],
        Purpose::Social => vec![sign(1.0, "@"), sign(1.0, "#")],
        Purpose::Url => vec![sign(1.2, "."), sign(1.2, "/"), sign(1.7, ".com")],
        _ if is_wide => vec![sign(1.0, ","), sign(1.0, ".")],
        _ => Vec::new(),
    };
    if few {
        for (id, name) in [
            ("left", "ArrowLeft"),
            ("up", "ArrowUp"),
            ("right", "ArrowRight"),
        ] {
            end.push(Cell(0.95, id, Act::Named(name)));
        }
    }
    // In the corner, whatever else there is, as people press it without looking
    end.push(Cell(if few { 1.9 } else { 2.2 }, "return", Act::Return));
    let taken: f64 = start.iter().chain(&end).map(|c| c.0).sum();
    start.push(Cell(10.0 - taken, "space", Act::Space));
    start.extend(end);
    rows.add(10.0, start);
    if few {
        rows.halve("up", "down", Act::Named("ArrowDown"));
    }
}

/// Large keys for digits, as on a phone or a calculator
fn pad(wants: &Wants, rows: &mut Rows) {
    let purpose = wants.purpose;
    let backspace = || Cell(1.0, "backspace", Act::Backspace);
    let enter = || Cell(1.0, "return", Act::Return);
    if purpose == Purpose::Calculator {
        let decimal = wants.layout.decimal().to_string();
        rows.add(5.0, signs("789÷").chain([backspace()]).collect());
        rows.add(5.0, signs("456×(").collect());
        rows.add(5.0, signs("123-)").collect());
        let last = vec![
            sign(1.0, "0"),
            sign(1.0, &decimal),
            sign(1.0, "%"),
            sign(1.0, "+"),
            enter(),
        ];
        rows.add(5.0, last);
        return;
    }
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
    // Numbers of phones are always as on a phone.
    let order = match wants.is_calculator && purpose != Purpose::Phone {
        true => ["789", "456", "123"],
        false => ["123", "456", "789"],
    };
    for (digits, end) in order.into_iter().zip(ends) {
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
            level: Level::default(),
            has_globe: true,
            above: Above::Nothing,
            spot: Spot::Full,
            moved: None,
            has_few: false,
            has_digits: false,
            has_mods: false,
            has_arrows: false,
            has_functions: false,
            extra: Extra::default(),
            has_emoji: true,
            can_dictate: false,
            has_tools: false,
            has_track: false,
            has_stickers: false,
            is_mac: true,
            is_calculator: false,
        }
    }

    #[test]
    fn both_space_bars_go_up_to_the_edges_of_the_halves() {
        let mut wants = wants(1180.0, "en");
        for screen in [(1180.0, 820.0), (844.0, 390.0)] {
            (wants.spot, wants.screen, wants.is_phone) = (Spot::Split, screen, screen.1 < 500.0);
            let board = Board::new(&wants);
            let [left, right] = &board.panes[..] else {
                panic!("there are two halves");
            };
            let key = |id: &str| board.keys.iter().find(|k| k.id == id).unwrap();
            let (one, other, first) = (key("space"), key("space-2"), key("other"));
            let edge = first.at.x - left.at.x;
            let gap = left.at.x + left.at.w - (one.at.x + one.at.w);
            assert!((gap - edge).abs() < 0.1, "{gap} {edge}");
            assert!((other.at.x - right.at.x - edge).abs() < 0.1);
            // Nothing that one doesn't see is there, too.
            let hidden = board.keys.iter().filter(|k| k.is_hidden);
            assert!(hidden.clone().count() > 3 && hidden.clone().all(|k| k.at.y < one.at.y));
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
            level: Level {
                shift: true,
                ..Level::default()
            },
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
        let large = Board::new(&Wants {
            is_phone: false,
            ..wants(1024.0, "en")
        });
        assert!(large.is_large);
        assert_eq!((large.width, large.x), (1024.0, 0.0));
        assert_eq!(large.height, large.inner);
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
