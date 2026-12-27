//! Where cards are on the table, and what is where someone points.

use crate::cards::Card;
use crate::game::{COLUMNS, Column, FOUNDATIONS, Pile, Table};

/// How wide and high the pictures are
pub const SHAPE: (f64, f64) = (71.0, 96.0);

/// The smallest and largest cards
const WIDTHS: (f64, f64) = (36.0, 260.0);

/// These are parts of the width of a card.
const GAP: f64 = 0.16;
const WIDEST_GAP: f64 = 0.42;
const FAN: f64 = 0.22;

/// Narrower tables, such as on a phone, have as large cards as possible, with hardly anything between them
const NARROW: f64 = 480.0;
const NARROW_GAP: f64 = 0.07;

/// These are parts of its height: how much one sees of covered cards, and of others
const STEPS: (f64, f64) = (0.055, 0.2);
/// There is more than enough space below narrow columns, and fingers need it.
const NARROW_STEPS: (f64, f64) = (0.1, 0.32);

/// The table should be so many times as high as a card. If a column needs more, its cards get closer.
const ROWS: f64 = 3.3;

/// A pixel of thickness is so many cards.
const THICK: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn has(&self, (x, y): (f64, f64)) -> bool {
        (self.x..self.x + self.width).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }

    /// How much of the two is at the same place
    pub fn overlap(&self, other: &Self) -> f64 {
        let along = |a: f64, b: f64, c: f64, d: f64| ((a + b).min(c + d) - a.max(c)).max(0.0);
        along(self.x, self.width, other.x, other.width)
            * along(self.y, self.height, other.y, other.height)
    }
}

/// A card that is somewhere
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub card: Card,
    pub pile: Pile,
    /// From 0 for the lowest one of its pile
    pub index: usize,
    pub x: f64,
    pub y: f64,
    pub is_up: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    /// Of the table
    pub width: f64,
    pub height: f64,
    /// Of a card
    pub card: (f64, f64),
    gap: f64,
    left: f64,
    top: f64,
}

impl Layout {
    pub fn new(width: f64, height: f64) -> Self {
        let columns = COLUMNS as f64;
        let least = if width < NARROW { NARROW_GAP } else { GAP };
        let by_width = width / (columns + (columns + 1.0) * least);
        let by_height = height / ROWS * SHAPE.0 / SHAPE.1;
        let card = by_width.min(by_height).clamp(WIDTHS.0, WIDTHS.1).floor();
        let free = (width - columns * card) / (columns + 1.0);
        let gap = free.clamp(2.0, card * WIDEST_GAP).floor();
        let left = (width - columns * card - (columns - 1.0) * gap) / 2.0;
        Self {
            width,
            height,
            card: (card, (card * SHAPE.1 / SHAPE.0).round()),
            gap,
            left: left.max(0.0).floor(),
            top: (card * GAP).round().max(4.0),
        }
    }

    fn column_x(&self, column: usize) -> f64 {
        self.left + column as f64 * (self.card.0 + self.gap)
    }

    /// Where the columns begin
    fn second_row(&self) -> f64 {
        self.top * 2.0 + self.card.1
    }

    /// Where the first card of a pile is, or would be
    pub fn slot(&self, pile: Pile) -> Rect {
        let (x, y) = match pile {
            Pile::Stock => (self.column_x(0), self.top),
            Pile::Waste => (self.column_x(1), self.top),
            Pile::Foundation(i) => (self.column_x(COLUMNS - FOUNDATIONS + i), self.top),
            Pile::Column(i) => (self.column_x(i), self.second_row()),
        };
        self.card_at(x, y)
    }

    fn card_at(&self, x: f64, y: f64) -> Rect {
        Rect {
            x,
            y,
            width: self.card.0,
            height: self.card.1,
        }
    }

    /// How far cards of a column are from those below them, for covered and for others
    fn steps(&self, column: &Column) -> (f64, f64) {
        let high = self.card.1;
        let (covered, shown) = match self.width < NARROW {
            true => NARROW_STEPS,
            false => STEPS,
        };
        let steps = (
            (high * covered).round().max(2.0),
            (high * shown).round().max(6.0),
        );
        let wanted =
            column.hidden as f64 * steps.0 + column.shown().saturating_sub(1) as f64 * steps.1;
        let free = (self.height - self.second_row() - high - self.top).max(0.0);
        if wanted <= free {
            return steps;
        }
        let share = free / wanted;
        (steps.0 * share, steps.1 * share)
    }

    /// Where a card of a pile is
    pub fn place(&self, table: &Table, pile: Pile, index: usize) -> Rect {
        let slot = self.slot(pile);
        let thick = (index / THICK) as f64;
        let (x, y) = match pile {
            Pile::Stock | Pile::Foundation(_) => (slot.x + thick, slot.y),
            Pile::Waste => {
                let first = table.waste.len() - table.fan;
                let step = (self.card.0 * FAN).round();
                let beside = index.saturating_sub(first) as f64;
                (slot.x + thick + beside * step, slot.y)
            }
            Pile::Column(i) => {
                let column = &table.columns[i];
                let (covered, shown) = self.steps(column);
                let below = index.min(column.hidden) as f64;
                let above = index.saturating_sub(column.hidden) as f64;
                (slot.x, slot.y + below * covered + above * shown)
            }
        };
        self.card_at(x, y)
    }

    /// The last card of a pile, or its slot
    pub fn top(&self, table: &Table, pile: Pile) -> Rect {
        match table.cards(pile).len() {
            0 => self.slot(pile),
            count => self.place(table, pile, count - 1),
        }
    }

    /// All cards, each pile from its lowest one up
    pub fn places(&self, table: &Table) -> Vec<Place> {
        let places = piles().flat_map(|pile| {
            let cards = table.cards(pile).iter().enumerate();
            cards.map(move |(index, card)| {
                let rect = self.place(table, pile, index);
                Place {
                    card: *card,
                    pile,
                    index,
                    x: rect.x,
                    y: rect.y,
                    is_up: match pile {
                        Pile::Stock => false,
                        Pile::Column(i) => index >= table.columns[i].hidden,
                        _ => true,
                    },
                }
            })
        });
        places.collect()
    }

    /// The pile at a point, and how many of its cards are from there to the last one. That is 0 if the
    /// pile is empty.
    pub fn hit(&self, table: &Table, point: (f64, f64)) -> Option<(Pile, usize)> {
        piles().find_map(|pile| {
            let count = table.cards(pile).len();
            match pile {
                Pile::Column(_) => {
                    let mut all = (0..count).rev();
                    let found = all.find(|i| self.place(table, pile, *i).has(point));
                    let found = found.map(|i| (pile, count - i));
                    let is_empty = count == 0 && self.slot(pile).has(point);
                    found.or(is_empty.then_some((pile, 0)))
                }
                // Only the last one can be used.
                _ => self
                    .top(table, pile)
                    .has(point)
                    .then_some((pile, count.min(1))),
            }
        })
    }

    /// The pile that cards are dropped on: of those that would take them, the one that they cover most of
    /// It has to be more than of where they were, `from`, as people also move them a bit by accident.
    pub fn target(
        &self,
        table: &Table,
        from: Rect,
        cards: Rect,
        takes: impl Fn(Pile) -> bool,
    ) -> Option<Pile> {
        let least = from.overlap(&cards);
        let covered = piles().filter(|p| takes(*p)).map(|pile| {
            let rect = self.top(table, pile);
            (pile, rect.overlap(&cards))
        });
        let covered = covered.filter(|(_, area)| *area > least);
        Some(covered.max_by(|a, b| a.1.total_cmp(&b.1))?.0)
    }

    /// Around the last cards of a pile
    pub fn run(&self, table: &Table, pile: Pile, count: usize) -> Rect {
        let last = self.top(table, pile);
        let all = table.cards(pile).len();
        if all == 0 || count == 0 {
            return last;
        }
        let first = self.place(table, pile, all.saturating_sub(count));
        Rect {
            height: last.y + last.height - first.y,
            ..first
        }
    }
}

pub fn piles() -> impl Iterator<Item = Pile> {
    [Pile::Stock, Pile::Waste]
        .into_iter()
        .chain((0..FOUNDATIONS).map(Pile::Foundation))
        .chain((0..COLUMNS).map(Pile::Column))
}

/// What arrow keys go around
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    pub pile: Pile,
    /// So many cards from the end of a column
    pub count: usize,
}

impl Cursor {
    pub fn new(pile: Pile) -> Self {
        Self { pile, count: 1 }
    }

    /// Its column among those of the table, and whether it is in the upper row
    fn spot(self) -> (usize, bool) {
        match self.pile {
            Pile::Stock => (0, true),
            Pile::Waste => (1, true),
            Pile::Foundation(i) => (COLUMNS - FOUNDATIONS + i, true),
            Pile::Column(i) => (i, false),
        }
    }

    /// It may be that there are fewer cards now.
    pub fn valid(self, table: &Table) -> Self {
        let most = table.movable(self.pile).max(1);
        Self {
            count: self.count.clamp(1, most),
            ..self
        }
    }

    /// Where an arrow key leads. With `whole`, only piles matter, as cards are being carried.
    pub fn go(self, table: &Table, key: &str, whole: bool) -> Option<Self> {
        let (x, is_upper) = self.spot();
        let upper = |x: usize| match x {
            0 => Pile::Stock,
            1 | 2 => Pile::Waste,
            _ => Pile::Foundation(x - (COLUMNS - FOUNDATIONS)),
        };
        let at = |x: usize| match is_upper {
            true => upper(x),
            false => Pile::Column(x),
        };
        let last = COLUMNS - 1;
        let pile = match key {
            // There is nothing in the third column of the upper row.
            "ArrowLeft" if is_upper && x == 3 => at(1),
            "ArrowRight" if is_upper && x == 1 => at(3),
            "ArrowLeft" => at(x.checked_sub(1).unwrap_or(last)),
            "ArrowRight" => at((x + 1) % COLUMNS),
            "Home" => at(0),
            "End" => at(last),
            "ArrowUp" if !is_upper => {
                if !whole && self.count < table.movable(self.pile) {
                    let count = self.count + 1;
                    return Some(Self { count, ..self });
                }
                upper(x)
            }
            "ArrowDown" if is_upper => Pile::Column(x),
            "ArrowDown" if self.count > 1 && !whole => {
                let count = self.count - 1;
                return Some(Self { count, ..self });
            }
            "ArrowUp" | "ArrowDown" => return Some(self),
            _ => return None,
        };
        Some(Self::new(pile))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::{Card, KING, Suit};
    use crate::game::{Game, Move, Rules};

    fn sizes() -> [Layout; 5] {
        [
            (300.0, 200.0),
            (680.0, 430.0),
            (2000.0, 500.0),
            (900.0, 1400.0),
            // A phone
            (390.0, 680.0),
        ]
        .map(|(w, h)| Layout::new(w, h))
    }

    #[test]
    fn everything_fits() {
        let mut game = Game::new(4, Rules::default());
        game.draw();
        for layout in sizes() {
            let (w, h) = layout.card;
            assert!((w / h - SHAPE.0 / SHAPE.1).abs() < 0.02);
            let places = layout.places(&game.table);
            assert_eq!(places.len(), 52);
            for place in places {
                assert!(place.x >= 0.0 && place.x + w <= layout.width, "{place:?}");
                assert!(place.y >= 0.0 && place.y + h <= layout.height, "{place:?}");
            }
            let x: Vec<_> = (0..7).map(|i| layout.slot(Pile::Column(i)).x).collect();
            assert!(x.windows(2).all(|x| x[0] + w < x[1]));
            assert_eq!(layout.slot(Pile::Foundation(3)).x, x[6]);
        }
        assert!(sizes()[0].card.0 < sizes()[1].card.0);
        assert_eq!(sizes()[4].card.0, 51.0);
    }

    /// Six covered cards, and all from a king to an ace
    #[test]
    fn the_longest_column() {
        let mut game = Game::new(4, Rules::default());
        let column = &mut game.table.columns[6];
        column.cards.truncate(6);
        let run = (1..=KING).rev().map(|rank| {
            let suit = [Suit::Clubs, Suit::Hearts][usize::from(rank % 2)];
            Card { suit, rank }
        });
        column.cards.extend(run);
        for layout in sizes() {
            let last = layout.top(&game.table, Pile::Column(6));
            assert!(last.y + last.height <= layout.height);
            let y = |i| layout.place(&game.table, Pile::Column(6), i).y;
            assert!((1..19).all(|i| y(i) > y(i - 1)));
        }
    }

    #[test]
    fn what_is_where() {
        let mut game = Game::new(4, Rules::default());
        let layout = Layout::new(680.0, 430.0);
        let middle = |r: Rect| (r.x + r.width / 2.0, r.y + r.height / 2.0);
        let hit = |game: &Game, point| layout.hit(&game.table, point);
        assert_eq!(
            hit(&game, middle(layout.slot(Pile::Stock))),
            Some((Pile::Stock, 1))
        );
        assert_eq!(
            hit(&game, middle(layout.slot(Pile::Waste))),
            Some((Pile::Waste, 0))
        );
        let column = Pile::Column(3);
        let top = layout.top(&game.table, column);
        assert_eq!(hit(&game, middle(top)), Some((column, 1)));
        assert_eq!(hit(&game, (top.x + 5.0, top.y - 1.0)), Some((column, 2)));
        assert_eq!(hit(&game, (0.0, 0.0)), None);
        game.table.columns[3] = Column::default();
        assert_eq!(hit(&game, middle(layout.slot(column))), Some((column, 0)));
        // Those of the waste that are covered can't be used.
        assert!(game.play(Move::Deal, false));
        let first = layout.place(&game.table, Pile::Waste, 0);
        assert_eq!(hit(&game, (first.x + 1.0, first.y + 1.0)), None);
        let last = layout.place(&game.table, Pile::Waste, 2);
        assert_eq!(hit(&game, middle(last)), Some((Pile::Waste, 1)));
    }

    #[test]
    fn dropping() {
        let game = Game::new(4, Rules::default());
        let layout = Layout::new(680.0, 430.0);
        let from = layout.top(&game.table, Pile::Column(2));
        // Where they were doesn't take them.
        let others = |p| p != Pile::Column(2);
        let target = |x: f64, y: f64| {
            let cards = Rect {
                x: from.x + layout.card.0 * x,
                y: from.y + y,
                ..from
            };
            layout.target(&game.table, from, cards, others)
        };
        assert_eq!(target(0.8, 0.0), Some(Pile::Column(3)));
        assert_eq!(target(-0.8, 0.0), Some(Pile::Column(1)));
        // These are still more on their own pile, though they touch the next one.
        assert_eq!(target(0.4, 0.0), None);
        assert_eq!(target(0.8, 5000.0), None);
    }

    #[test]
    fn arrows() {
        let mut game = Game::new(4, Rules::default());
        game.table.columns[5].hidden = 3;
        let table = &game.table;
        let go = |pile, keys: &str| {
            let mut cursor = Cursor::new(pile);
            for key in keys.split(' ') {
                cursor = cursor.go(table, key, false).unwrap();
            }
            (cursor.pile, cursor.count)
        };
        assert_eq!(
            go(Pile::Stock, "ArrowRight ArrowRight"),
            (Pile::Foundation(0), 1)
        );
        assert_eq!(go(Pile::Foundation(0), "ArrowLeft"), (Pile::Waste, 1));
        assert_eq!(go(Pile::Stock, "ArrowLeft"), (Pile::Foundation(3), 1));
        assert_eq!(go(Pile::Column(6), "ArrowRight"), (Pile::Column(0), 1));
        assert_eq!(go(Pile::Column(5), "ArrowUp ArrowUp"), (Pile::Column(5), 3));
        assert_eq!(
            go(Pile::Column(5), "ArrowUp ArrowUp ArrowUp"),
            (Pile::Foundation(2), 1)
        );
        assert_eq!(
            go(Pile::Column(5), "ArrowUp ArrowDown"),
            (Pile::Column(5), 1)
        );
        assert_eq!(
            go(Pile::Column(2), "ArrowUp ArrowDown"),
            (Pile::Column(1), 1)
        );
        assert_eq!(Cursor::new(Pile::Stock).go(table, "a", false), None);
        let carried = Cursor::new(Pile::Column(5)).go(table, "ArrowUp", true);
        assert_eq!(carried, Some(Cursor::new(Pile::Foundation(2))));
        let deep = Cursor {
            pile: Pile::Column(5),
            count: 9,
        };
        assert_eq!(deep.valid(table).count, 3);
    }
}
