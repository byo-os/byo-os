//! Finding mines, with the rules of Minesweeper in Windows.

use byo_kit::tr;
/// How large a field can be, as one could say in Windows
pub const WIDTHS: (usize, usize) = (9, 30);
pub const HEIGHTS: (usize, usize) = (9, 24);
pub const LEAST_MINES: usize = 10;
const MOST_MINES: usize = 999;

/// The clock doesn't go further.
pub const LONGEST: u32 = 999;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Size {
    pub width: usize,
    pub height: usize,
    pub mines: usize,
}

impl Size {
    /// The closest one that there may be
    pub fn new(width: usize, height: usize, mines: usize) -> Self {
        let width = width.clamp(WIDTHS.0, WIDTHS.1);
        let height = height.clamp(HEIGHTS.0, HEIGHTS.1);
        Self {
            width,
            height,
            mines: mines.clamp(LEAST_MINES, Self::most_mines(width, height)),
        }
    }

    pub fn most_mines(width: usize, height: usize) -> usize {
        ((width - 1) * (height - 1)).min(MOST_MINES)
    }

    pub fn count(self) -> usize {
        self.width * self.height
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Level {
    #[default]
    Beginner,
    Intermediate,
    Expert,
    Custom,
}

impl Level {
    pub const ALL: [Self; 4] = [
        Self::Beginner,
        Self::Intermediate,
        Self::Expert,
        Self::Custom,
    ];

    /// Those that there are best times for
    pub const TIMED: [Self; 3] = [Self::Beginner, Self::Intermediate, Self::Expert];

    pub fn name(self) -> &'static str {
        match self {
            Self::Beginner => "beginner",
            Self::Intermediate => "intermediate",
            Self::Expert => "expert",
            Self::Custom => "custom",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Beginner => tr!("Beginner"),
            // Translators: How difficult a game is, between Beginner and Expert
            Self::Intermediate => tr!("Intermediate"),
            Self::Expert => tr!("Expert"),
            Self::Custom => tr!("Custom"),
        }
    }

    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.name() == name)
    }

    /// `None` if people choose it
    pub fn size(self) -> Option<Size> {
        let (width, height, mines) = match self {
            Self::Beginner => (9, 9, 10),
            Self::Intermediate => (16, 16, 40),
            Self::Expert => (30, 16, 99),
            Self::Custom => return None,
        };
        Some(Size::new(width, height, mines))
    }
}

/// Numbers that look like chance, but are always the same for the same seed (SplitMix64)
struct Random(u64);

impl Random {
    fn number(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Less than `end`, each as likely as the others
    fn below(&mut self, end: u64) -> u64 {
        // The last numbers would make the first ones more likely.
        let most = u64::MAX - u64::MAX % end;
        loop {
            let number = self.number();
            if number < most {
                return number % end;
            }
        }
    }
}

/// A seed that nobody can guess
pub fn new_seed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    // The keys of these come from the system.
    std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish()
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    #[default]
    None,
    Flag,
    Question,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub has_mine: bool,
    pub is_open: bool,
    pub mark: Mark,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Nothing has been uncovered yet, so the clock doesn't run.
    #[default]
    Ready,
    Playing,
    Won,
    Lost,
}

/// What one sees of a cell
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sight {
    Closed,
    /// With how many mines around it
    Open(u8),
    Flag,
    Question,
    /// It was there all the time, as one sees in the end.
    Mine,
    /// This one went off.
    Hit,
    /// There was a flag, but no mine.
    Wrong,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    pub size: Size,
    pub cells: Vec<Cell>,
    pub state: State,
    /// From 1 on, as in Windows
    pub seconds: u32,
}

impl Board {
    pub fn new(size: Size, seed: u64) -> Self {
        let mut random = Random(seed);
        let mut places: Vec<usize> = (0..size.count()).collect();
        let mut cells = vec![Cell::default(); size.count()];
        // The first ones of a shuffled list
        for i in 0..size.mines {
            let other = i + random.below((places.len() - i) as u64) as usize;
            places.swap(i, other);
            cells[places[i]].has_mine = true;
        }
        Self {
            size,
            cells,
            state: State::Ready,
            seconds: 0,
        }
    }

    pub fn is_over(&self) -> bool {
        matches!(self.state, State::Won | State::Lost)
    }

    /// The up to eight cells next to one
    pub fn around(&self, at: usize) -> impl Iterator<Item = usize> + use<> {
        let Size { width, height, .. } = self.size;
        let (x, y) = (at % width, at / width);
        let rows = y.saturating_sub(1)..(y + 2).min(height);
        let columns = x.saturating_sub(1)..(x + 2).min(width);
        let all = rows.flat_map(move |y| columns.clone().map(move |x| y * width + x));
        all.filter(move |other| *other != at)
    }

    fn count_around(&self, at: usize, is_it: impl Fn(&Cell) -> bool) -> u8 {
        self.around(at).filter(|i| is_it(&self.cells[*i])).count() as u8
    }

    pub fn mines_around(&self, at: usize) -> u8 {
        self.count_around(at, |c| c.has_mine)
    }

    /// Uncover a cell, and those around it if there are no mines. Returns whether anything has changed.
    pub fn open(&mut self, at: usize) -> bool {
        if self.is_over() || self.cells[at].is_open || self.cells[at].mark == Mark::Flag {
            return false;
        }
        if self.state == State::Ready {
            // Nobody loses with the first one: its mine goes to the first free cell from the top left.
            if self.cells[at].has_mine
                && let Some(free) = self.cells.iter().position(|c| !c.has_mine)
            {
                self.cells[at].has_mine = false;
                self.cells[free].has_mine = true;
            }
            self.state = State::Playing;
            self.seconds = 1;
        }
        self.uncover(at);
        self.finish();
        true
    }

    fn uncover(&mut self, at: usize) {
        let mut left = vec![at];
        while let Some(at) = left.pop() {
            let cell = &mut self.cells[at];
            // Those with a flag stay covered, even if they are wrong.
            if cell.is_open || cell.mark == Mark::Flag {
                continue;
            }
            cell.is_open = true;
            cell.mark = Mark::None;
            if cell.has_mine {
                self.state = State::Lost;
            } else if self.mines_around(at) == 0 {
                left.extend(self.around(at));
            }
        }
    }

    fn finish(&mut self) {
        let is_done = |c: &Cell| c.is_open != c.has_mine;
        if self.state == State::Playing && self.cells.iter().all(is_done) {
            self.state = State::Won;
            for cell in self.cells.iter_mut().filter(|c| c.has_mine) {
                cell.mark = Mark::Flag;
            }
        }
    }

    /// Whether as many of those around a number have flags as it says, so that the others can be uncovered
    pub fn can_chord(&self, at: usize) -> bool {
        let cell = self.cells[at];
        let mines = self.mines_around(at);
        let flags = self.count_around(at, |c| !c.is_open && c.mark == Mark::Flag);
        self.state == State::Playing && cell.is_open && mines > 0 && mines == flags
    }

    /// Uncover all around a number that have no flag. Mines go off if a flag is wrong.
    pub fn chord(&mut self, at: usize) -> bool {
        if !self.can_chord(at) {
            return false;
        }
        let left = |i: &usize| !self.cells[*i].is_open && self.cells[*i].mark != Mark::Flag;
        let others: Vec<_> = self.around(at).filter(left).collect();
        others.iter().for_each(|i| self.uncover(*i));
        self.finish();
        !others.is_empty()
    }

    /// From nothing to a flag, to a question mark if there are any, and back
    pub fn mark(&mut self, at: usize, has_questions: bool) -> bool {
        let is_over = self.is_over();
        let cell = &mut self.cells[at];
        if is_over || cell.is_open {
            return false;
        }
        cell.mark = match cell.mark {
            Mark::None => Mark::Flag,
            Mark::Flag if has_questions => Mark::Question,
            _ => Mark::None,
        };
        true
    }

    /// Without question marks
    pub fn clear_questions(&mut self) {
        let questions = self.cells.iter_mut().filter(|c| c.mark == Mark::Question);
        questions.for_each(|c| c.mark = Mark::None);
    }

    /// How many mines have no flag yet. It is negative if there are too many.
    pub fn left(&self) -> i32 {
        let flags = self.cells.iter().filter(|c| c.mark == Mark::Flag).count();
        self.size.mines as i32 - flags as i32
    }

    pub fn has_clock(&self) -> bool {
        self.state == State::Playing && self.seconds < LONGEST
    }

    pub fn tick(&mut self) {
        if self.has_clock() {
            self.seconds += 1;
        }
    }

    pub fn sight(&self, at: usize) -> Sight {
        let cell = self.cells[at];
        let is_lost = self.state == State::Lost;
        match (cell.is_open, cell.has_mine, cell.mark) {
            (true, true, _) => Sight::Hit,
            (true, false, _) => Sight::Open(self.mines_around(at)),
            (_, false, Mark::Flag) if is_lost => Sight::Wrong,
            (_, _, Mark::Flag) => Sight::Flag,
            (_, true, _) if is_lost => Sight::Mine,
            (_, _, Mark::Question) => Sight::Question,
            _ => Sight::Closed,
        }
    }
}

/// The three characters of a counter: digits, or a minus and two of them
pub fn digits(number: i32) -> [char; 3] {
    let text = match number {
        ..0 => format!("-{:02}", number.unsigned_abs().min(99)),
        _ => format!("{:03}", number.min(999)),
    };
    let mut letters = text.chars();
    std::array::from_fn(|_| letters.next().unwrap_or('0'))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// `*` is a mine. These can be smaller than what people can choose.
    pub fn board(rows: &str) -> Board {
        let rows: Vec<&str> = rows.split_whitespace().collect();
        let cells = rows.iter().flat_map(|r| r.chars()).map(|c| Cell {
            has_mine: c == '*',
            ..Cell::default()
        });
        let cells: Vec<_> = cells.collect();
        Board {
            size: Size {
                width: rows[0].len(),
                height: rows.len(),
                mines: cells.iter().filter(|c| c.has_mine).count(),
            },
            cells,
            state: State::Ready,
            seconds: 0,
        }
    }

    pub fn show(board: &Board) -> String {
        let cells = (0..board.size.count()).map(|i| {
            let sign = match board.sight(i) {
                Sight::Closed => '#',
                Sight::Open(0) => '.',
                Sight::Open(count) => char::from(b'0' + count),
                Sight::Flag => 'F',
                Sight::Question => '?',
                Sight::Mine => '*',
                Sight::Hit => 'X',
                Sight::Wrong => 'W',
            };
            let is_end = (i + 1) % board.size.width == 0;
            format!("{sign}{}", if is_end { " " } else { "" })
        });
        cells.collect::<String>().trim_end().to_owned()
    }

    #[test]
    fn sizes() {
        let size = |level: Level| level.size().map(|s| (s.width, s.height, s.mines));
        assert_eq!(size(Level::Beginner), Some((9, 9, 10)));
        assert_eq!(size(Level::Intermediate), Some((16, 16, 40)));
        assert_eq!(size(Level::Expert), Some((30, 16, 99)));
        assert_eq!(size(Level::Custom), None);
        let limited = |w, h, m| {
            let size = Size::new(w, h, m);
            (size.width, size.height, size.mines)
        };
        assert_eq!(limited(1, 1, 1), (9, 9, 10));
        assert_eq!(limited(99, 99, 9999), (30, 24, 667));
        assert_eq!(limited(9, 9, 70), (9, 9, 64));
    }

    #[test]
    fn mines_are_where_the_seed_says() {
        for level in Level::TIMED {
            let size = level.size().unwrap();
            for seed in 0..20 {
                let board = Board::new(size, seed);
                let mines = board.cells.iter().filter(|c| c.has_mine).count();
                assert_eq!(mines, size.mines);
                assert_eq!(board, Board::new(size, seed));
                assert_ne!(board, Board::new(size, seed + 1));
            }
        }
        assert_ne!(new_seed(), new_seed());
        // Every cell has about as many as the others.
        let size = Level::Beginner.size().unwrap();
        let mut counts = vec![0; size.count()];
        for seed in 0..8100 {
            let board = Board::new(size, seed);
            let mines = board.cells.iter().enumerate().filter(|(_, c)| c.has_mine);
            mines.for_each(|(i, _)| counts[i] += 1);
        }
        assert!(counts.iter().all(|c| (850..1150).contains(c)), "{counts:?}");
    }

    #[test]
    fn neighbors() {
        let board = board("... ... ...");
        let around = |at| board.around(at).collect::<Vec<_>>();
        assert_eq!(around(0), [1, 3, 4]);
        assert_eq!(around(4), [0, 1, 2, 3, 5, 6, 7, 8]);
        assert_eq!(around(5), [1, 2, 4, 7, 8]);
    }

    #[test]
    fn uncovering() {
        let mut b = board("..... ....* ..... *....");
        assert!(b.open(0));
        assert_eq!(show(&b), "...1# ...1# 11.11 #1...");
        assert_eq!((b.state, b.seconds), (State::Playing, 1));
        assert!(!b.open(0));
        assert!(b.open(4));
        assert_eq!(b.state, State::Won);
        assert_eq!(show(&b), "...11 ...1F 11.11 F1...");
        assert_eq!(b.left(), 0);
        assert!(!b.open(9) && !b.mark(9, true));
    }

    #[test]
    fn flags_and_questions_in_the_way() {
        let mut b = board("..... ..... ....*");
        b.mark(1, true);
        b.mark(2, true);
        b.mark(2, true);
        assert_eq!(show(&b), "#F?## ##### #####");
        assert!(!b.open(1));
        b.open(10);
        // The question mark doesn't stop anything.
        assert_eq!(show(&b), ".F... ...11 ...1#");
        assert_eq!(b.state, State::Playing);
        b.mark(1, true);
        b.mark(1, true);
        assert!(b.open(1));
        assert_eq!(b.state, State::Won);
    }

    #[test]
    fn the_first_one_is_safe() {
        let mut b = board("*.. .*. ..*");
        assert!(b.open(4));
        assert_eq!(b.state, State::Playing);
        // Its mine is now in the first free cell.
        assert!(b.cells[1].has_mine && !b.cells[4].has_mine);
        assert_eq!(b.sight(4), Sight::Open(3));
        for level in Level::TIMED {
            for seed in 0..200 {
                let mut b = Board::new(level.size().unwrap(), seed);
                b.open(seed as usize % b.size.count());
                assert_ne!(b.state, State::Lost);
                assert_eq!(b.cells.iter().filter(|c| c.has_mine).count(), b.size.mines);
            }
        }
    }

    #[test]
    fn losing() {
        let mut b = board("..*. ...* *...");
        b.open(0);
        b.mark(3, false);
        b.mark(8, false);
        assert!(b.open(7));
        assert_eq!(b.state, State::Lost);
        assert_eq!(show(&b), ".1*W 12#X F###");
        assert!(!b.open(11) && !b.mark(11, true) && !b.chord(1));
    }

    #[test]
    fn chords() {
        let mut b = board("*.. ... ..*");
        b.open(4);
        assert!(!b.can_chord(4) && !b.chord(4));
        b.mark(0, false);
        assert!(!b.chord(4), "one flag is missing");
        b.mark(8, false);
        assert!(b.can_chord(4));
        assert!(b.chord(4));
        assert_eq!(b.state, State::Won);

        // As many flags as there are mines, but in the wrong places
        let mut b = board("*.. ... ..*");
        b.open(4);
        b.mark(1, false);
        b.mark(8, false);
        assert!(b.chord(4));
        assert_eq!((b.state, show(&b).as_str()), (State::Lost, "XW. 121 .1F"));
    }

    #[test]
    fn marking() {
        let mut b = board("*... .... .... ....");
        assert!(b.mark(5, true));
        assert_eq!((b.sight(5), b.left()), (Sight::Flag, 0));
        b.mark(6, true);
        assert_eq!(b.left(), -1);
        b.mark(5, true);
        assert_eq!((b.sight(5), b.left()), (Sight::Question, 0));
        b.mark(5, true);
        assert_eq!(b.sight(5), Sight::Closed);
        b.mark(6, false);
        assert_eq!(b.sight(6), Sight::Closed);
        b.mark(5, true);
        b.mark(5, true);
        b.mark(6, true);
        b.clear_questions();
        assert_eq!(show(&b), "#### ##F# #### ####");
        assert_eq!(b.state, State::Ready);
    }

    #[test]
    fn the_clock() {
        let mut b = board("*... .... ....");
        b.tick();
        assert_eq!(b.seconds, 0);
        b.open(1);
        assert_eq!(b.seconds, 1);
        (0..2000).for_each(|_| b.tick());
        assert_eq!(b.seconds, LONGEST);
        b.open(11);
        let seconds = b.seconds;
        b.tick();
        assert_eq!(b.seconds, seconds);
    }

    #[test]
    fn counters() {
        let text = |n| digits(n).iter().collect::<String>();
        assert_eq!(
            [0, 7, 99, 667, 1200].map(text),
            ["000", "007", "099", "667", "999"]
        );
        assert_eq!([-1, -42, -150].map(text), ["-01", "-42", "-99"]);
    }

    /// Someone who only knows the numbers finds them all.
    #[test]
    fn games_can_be_won() {
        for seed in 0..30 {
            let mut b = Board::new(Level::Intermediate.size().unwrap(), seed);
            b.open(100);
            while b.state == State::Playing {
                let next =
                    (0..b.size.count()).find(|i| !b.cells[*i].is_open && !b.cells[*i].has_mine);
                assert!(b.open(next.unwrap()));
            }
            assert_eq!((b.state, b.left()), (State::Won, 0));
        }
    }
}
