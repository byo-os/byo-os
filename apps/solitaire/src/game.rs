//! Klondike, with the rules and the scoring of Solitaire in Windows.
//!
//! A game is its seed and the moves since. Undoing plays all but the last one again.

use crate::cards::{ACE, Card, KING, shuffled};

/// How many cards all suits have together
const ALL_HOME: usize = 52;

/// What it costs to play with the scoring of Vegas
pub const ANTE: i32 = -52;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Scoring {
    #[default]
    Standard,
    Vegas,
    None,
}

impl Scoring {
    pub const ALL: [Self; 3] = [Self::Standard, Self::Vegas, Self::None];

    pub fn name(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Vegas => "vegas",
            Self::None => "none",
        }
    }

    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// What can't change during a game
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    pub draws_three: bool,
    pub scoring: Scoring,
    pub is_timed: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            draws_three: true,
            scoring: Scoring::Standard,
            is_timed: true,
        }
    }
}

impl Rules {
    /// How often one can go through the stock
    pub fn most_passes(&self) -> Option<u32> {
        let most = if self.draws_three { 3 } else { 1 };
        (self.scoring == Scoring::Vegas).then_some(most)
    }

    fn start(&self) -> i32 {
        match self.scoring {
            Scoring::Vegas => ANTE,
            _ => 0,
        }
    }

    /// What a move is worth. `passes` is how often the stock was used up before.
    fn gain(&self, one: Move, passes: u32) -> i32 {
        use Pile::{Column, Foundation, Waste};
        match self.scoring {
            Scoring::None => 0,
            Scoring::Vegas => match one {
                Move::Shift {
                    to: Foundation(_), ..
                } => 5,
                Move::Shift {
                    from: Foundation(_),
                    ..
                } => -5,
                _ => 0,
            },
            Scoring::Standard => match one {
                Move::Shift {
                    to: Foundation(_), ..
                } => 10,
                Move::Shift {
                    from: Waste,
                    to: Column(_),
                    ..
                } => 5,
                Move::Shift {
                    from: Foundation(_),
                    ..
                } => -15,
                Move::Turn(_) => 5,
                // The first pass is free, or the first three.
                Move::Recycle if !self.draws_three => -100,
                Move::Recycle if passes + 1 >= 3 => -20,
                _ => 0,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pile {
    Stock,
    Waste,
    Foundation(usize),
    Column(usize),
}

pub const FOUNDATIONS: usize = 4;
pub const COLUMNS: usize = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    /// From the stock to the waste
    Deal,
    /// The waste is the stock again.
    Recycle,
    /// Turn over the last card of a column.
    Turn(usize),
    /// The last ones of a pile go to another.
    Shift { from: Pile, count: usize, to: Pile },
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Column {
    /// The last one is on top.
    pub cards: Vec<Card>,
    /// So many at the start are face down.
    pub hidden: usize,
}

impl Column {
    /// How many are face up
    pub fn shown(&self) -> usize {
        self.cards.len() - self.hidden
    }

    /// Whether the last one can be turned over
    pub fn is_covered(&self) -> bool {
        !self.cards.is_empty() && self.shown() == 0
    }
}

/// Where all cards are
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    /// The last one of each is on top.
    pub stock: Vec<Card>,
    pub waste: Vec<Card>,
    /// How many of the waste are next to each other instead of on each other
    pub fan: usize,
    pub foundations: [Vec<Card>; FOUNDATIONS],
    pub columns: [Column; COLUMNS],
    /// How often the stock was used up and made again
    pub passes: u32,
}

impl Table {
    pub fn deal(seed: u64) -> Self {
        let mut stock = shuffled(seed);
        let mut columns: [Column; COLUMNS] = Default::default();
        for row in 0..COLUMNS {
            for column in &mut columns[row..] {
                column.cards.extend(stock.pop());
            }
        }
        for (i, column) in columns.iter_mut().enumerate() {
            column.hidden = i;
        }
        Self {
            stock,
            waste: Vec::new(),
            fan: 0,
            foundations: Default::default(),
            columns,
            passes: 0,
        }
    }

    pub fn cards(&self, pile: Pile) -> &[Card] {
        match pile {
            Pile::Stock => &self.stock,
            Pile::Waste => &self.waste,
            Pile::Foundation(i) => &self.foundations[i],
            Pile::Column(i) => &self.columns[i].cards,
        }
    }

    /// How many of a pile can be moved together
    pub fn movable(&self, pile: Pile) -> usize {
        match pile {
            Pile::Stock => 0,
            Pile::Waste | Pile::Foundation(_) => self.cards(pile).len().min(1),
            Pile::Column(i) => self.columns[i].shown(),
        }
    }

    fn accepts(&self, to: Pile, card: Card, count: usize) -> bool {
        match to {
            Pile::Stock | Pile::Waste => false,
            Pile::Foundation(i) => {
                count == 1
                    && match self.foundations[i].last() {
                        Some(top) => top.suit == card.suit && top.rank + 1 == card.rank,
                        None => card.rank == ACE,
                    }
            }
            Pile::Column(i) => match self.columns[i].cards.last() {
                Some(top) => !self.columns[i].is_covered() && card.fits_on(*top),
                None => card.rank == KING,
            },
        }
    }

    /// Whether there may be another pass. It doesn't matter whether there are any cards.
    pub fn has_passes(&self, rules: &Rules) -> bool {
        rules.most_passes().is_none_or(|m| self.passes + 1 < m)
    }

    pub fn can(&self, rules: &Rules, one: Move) -> bool {
        match one {
            Move::Deal => !self.stock.is_empty(),
            Move::Recycle => {
                self.stock.is_empty() && !self.waste.is_empty() && self.has_passes(rules)
            }
            Move::Turn(i) => self.columns.get(i).is_some_and(Column::is_covered),
            Move::Shift { from, count, to } => {
                let is_there = |pile| match pile {
                    Pile::Foundation(i) => i < FOUNDATIONS,
                    Pile::Column(i) => i < COLUMNS,
                    _ => true,
                };
                if from == to || count == 0 || !is_there(from) || !is_there(to) {
                    return false;
                }
                // It would only look different.
                if matches!((from, to), (Pile::Foundation(_), Pile::Foundation(_))) {
                    return false;
                }
                let cards = self.cards(from);
                count <= self.movable(from) && self.accepts(to, cards[cards.len() - count], count)
            }
        }
    }

    /// Do something that [`Self::can`] be done.
    fn apply(&mut self, rules: &Rules, one: Move) {
        match one {
            Move::Deal => {
                let count = if rules.draws_three { 3 } else { 1 };
                let count = count.min(self.stock.len());
                let rest = self.stock.len() - count;
                self.waste.extend(self.stock.drain(rest..).rev());
                self.fan = count;
            }
            Move::Recycle => {
                self.stock.extend(self.waste.drain(..).rev());
                self.fan = 0;
                self.passes += 1;
            }
            Move::Turn(i) => self.columns[i].hidden -= 1,
            Move::Shift { from, count, to } => {
                let old = match from {
                    Pile::Stock => &mut self.stock,
                    Pile::Waste => &mut self.waste,
                    Pile::Foundation(i) => &mut self.foundations[i],
                    Pile::Column(i) => &mut self.columns[i].cards,
                };
                let cards = old.split_off(old.len() - count);
                if from == Pile::Waste {
                    self.fan = self.fan.saturating_sub(1).max(1).min(self.waste.len());
                }
                match to {
                    Pile::Stock => self.stock.extend(cards),
                    Pile::Waste => self.waste.extend(cards),
                    Pile::Foundation(i) => self.foundations[i].extend(cards),
                    Pile::Column(i) => self.columns[i].cards.extend(cards),
                }
            }
        }
    }

    /// Where the last card of a pile could go to the others of its suit
    pub fn way_home(&self, from: Pile) -> Option<Move> {
        if self.movable(from) == 0 || matches!(from, Pile::Foundation(_)) {
            return None;
        }
        let card = *self.cards(from).last()?;
        let mut all = (0..FOUNDATIONS).map(Pile::Foundation);
        let to = all.find(|to| self.accepts(*to, card, 1))?;
        Some(Move::Shift { from, count: 1, to })
    }

    fn is_done(&self) -> bool {
        self.foundations.iter().map(Vec::len).sum::<usize>() == ALL_HOME
    }
}

/// What is undone at once
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub moves: Vec<Move>,
    /// By how much the score has really changed, as it doesn't go below 0
    pub gain: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    pub seed: u64,
    pub rules: Rules,
    pub table: Table,
    pub points: i32,
    pub seconds: u32,
    /// The clock runs from the first move on.
    pub is_started: bool,
    pub history: Vec<Step>,
    pub undone: Vec<Step>,
    pub is_won: bool,
    /// The reward for having been fast
    pub bonus: i32,
}

/// 700000 by the seconds that it took, but nothing for less than 30 of them
pub fn bonus(seconds: u32) -> i32 {
    match seconds {
        0..30 => 0,
        _ => (700_000 / seconds) as i32,
    }
}

impl Game {
    pub fn new(seed: u64, rules: Rules) -> Self {
        Self {
            seed,
            rules,
            table: Table::deal(seed),
            points: rules.start(),
            seconds: 0,
            is_started: false,
            history: Vec::new(),
            undone: Vec::new(),
            is_won: false,
            bonus: 0,
        }
    }

    pub fn can(&self, one: Move) -> bool {
        !self.is_won && self.table.can(&self.rules, one)
    }

    /// Returns by how much the score has changed.
    fn score(&mut self, gain: i32) -> i32 {
        let old = self.points;
        self.points += gain;
        if self.rules.scoring == Scoring::Standard {
            self.points = self.points.max(0);
        }
        self.points - old
    }

    fn apply(&mut self, one: Move) -> i32 {
        let gain = self.rules.gain(one, self.table.passes);
        self.table.apply(&self.rules, one);
        self.score(gain)
    }

    /// Returns whether it could be done. With `turns`, a card that isn't covered any more is turned
    /// over with it.
    pub fn play(&mut self, one: Move, turns: bool) -> bool {
        if !self.can(one) {
            return false;
        }
        let mut step = Step {
            moves: vec![one],
            gain: self.apply(one),
        };
        if let Move::Shift {
            from: Pile::Column(i),
            ..
        } = one
            && turns
            && self.table.columns[i].is_covered()
        {
            step.moves.push(Move::Turn(i));
            step.gain += self.apply(Move::Turn(i));
        }
        self.history.push(step);
        self.undone.clear();
        self.is_started = true;
        self.finish();
        true
    }

    fn finish(&mut self) {
        if self.table.is_done() && !self.is_won {
            self.is_won = true;
            if self.rules.scoring == Scoring::Standard && self.rules.is_timed {
                self.bonus = bonus(self.seconds);
                self.points += self.bonus;
            }
        }
    }

    /// The same as [`Self::play`] for a click on the stock
    pub fn draw(&mut self) -> bool {
        self.play(Move::Deal, false) || self.play(Move::Recycle, false)
    }

    /// Send all cards to their suits that can go there, as one step. Returns whether there were any.
    pub fn send_all(&mut self, turns: bool) -> bool {
        let start = self.history.len();
        while let Some(one) = sources().find_map(|p| self.table.way_home(p)) {
            if !self.play(one, turns) {
                break;
            }
        }
        let steps = self.history.split_off(start);
        if steps.is_empty() {
            return false;
        }
        self.history.push(Step {
            gain: steps.iter().map(|s| s.gain).sum(),
            moves: steps.into_iter().flat_map(|s| s.moves).collect(),
        });
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.is_won && !self.history.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.is_won && !self.undone.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        if !self.can_undo() {
            return false;
        }
        let Some(step) = self.history.pop() else {
            return false;
        };
        self.table = Table::deal(self.seed);
        for one in self.history.iter().flat_map(|s| &s.moves) {
            self.table.apply(&self.rules, *one);
        }
        self.score(-step.gain);
        self.undone.push(step);
        true
    }

    pub fn redo(&mut self) -> bool {
        if !self.can_redo() {
            return false;
        }
        let Some(mut step) = self.undone.pop() else {
            return false;
        };
        step.gain = step.moves.iter().map(|one| self.apply(*one)).sum();
        self.history.push(step);
        self.finish();
        true
    }

    /// The same moves as in `history`, such as after a crash. Returns whether all of them could be done.
    pub fn replay(&mut self, history: Vec<Step>) -> bool {
        for one in history.iter().flat_map(|s| &s.moves) {
            if !self.table.can(&self.rules, *one) {
                return false;
            }
            self.table.apply(&self.rules, *one);
        }
        self.is_started = !history.is_empty();
        self.history = history;
        self.is_won = self.table.is_done();
        true
    }

    pub fn has_clock(&self) -> bool {
        self.rules.is_timed && self.is_started && !self.is_won
    }

    /// Another second went by. Every ten cost two points.
    pub fn tick(&mut self) {
        if !self.has_clock() {
            return;
        }
        self.seconds = self.seconds.saturating_add(1);
        if self.rules.scoring == Scoring::Standard && self.seconds.is_multiple_of(10) {
            self.score(-2);
        }
    }

    /// Nothing has happened yet.
    pub fn is_new(&self) -> bool {
        !self.is_started && self.history.is_empty()
    }

    /// What makes sense to do, the best first
    pub fn hints(&self) -> Vec<Move> {
        let can = |one: &Move| self.can(*one);
        let turns = (0..COLUMNS).map(Move::Turn).filter(can);
        let home = sources().filter_map(|p| self.table.way_home(p)).filter(can);
        let runs = (0..COLUMNS).flat_map(|from| {
            let column = &self.table.columns[from];
            // Another place for a whole column helps nobody.
            let is_useful = column.hidden > 0;
            let targets = (0..COLUMNS).map(move |to| Move::Shift {
                from: Pile::Column(from),
                count: column.shown(),
                to: Pile::Column(to),
            });
            targets.filter(can).filter(move |_| is_useful).take(1)
        });
        let waste = (0..COLUMNS).map(|to| Move::Shift {
            from: Pile::Waste,
            count: 1,
            to: Pile::Column(to),
        });
        let waste = waste.filter(can).take(1);
        let mut all: Vec<_> = turns.chain(home).chain(runs).chain(waste).collect();
        if all.is_empty() {
            all.extend([Move::Deal, Move::Recycle].into_iter().filter(can));
        }
        all
    }
}

/// Where cards that can go to their suits are
fn sources() -> impl Iterator<Item = Pile> {
    std::iter::once(Pile::Waste).chain((0..COLUMNS).map(Pile::Column))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::cards::Suit;

    pub fn card(text: &str) -> Card {
        Card::all().find(|c| c.name() == text).unwrap()
    }

    pub fn cards(text: &str) -> Vec<Card> {
        text.split_whitespace().map(card).collect()
    }

    fn empty() -> Table {
        Table {
            stock: Vec::new(),
            waste: Vec::new(),
            fan: 0,
            foundations: Default::default(),
            columns: Default::default(),
            passes: 0,
        }
    }

    fn game(rules: Rules, table: Table) -> Game {
        let mut game = Game::new(1, rules);
        game.table = table;
        game
    }

    fn rules(draws_three: bool, scoring: Scoring) -> Rules {
        Rules {
            draws_three,
            scoring,
            is_timed: true,
        }
    }

    fn shift(from: Pile, count: usize, to: Pile) -> Move {
        Move::Shift { from, count, to }
    }

    /// All but the last card of each suit are home, and these are the columns.
    pub fn almost_won(rules: Rules) -> Game {
        let mut table = empty();
        for (i, suit) in Suit::ALL.into_iter().enumerate() {
            table.foundations[i] = (ACE..KING).map(|rank| Card { suit, rank }).collect();
            table.columns[i].cards = vec![Card { suit, rank: KING }];
        }
        game(rules, table)
    }

    #[test]
    fn a_new_game() {
        let table = Table::deal(3);
        assert_eq!(table.stock.len(), 24);
        for (i, column) in table.columns.iter().enumerate() {
            assert_eq!((column.cards.len(), column.shown()), (i + 1, 1));
        }
        assert_eq!(Game::new(3, rules(true, Scoring::Vegas)).points, -52);
        assert_eq!(Game::new(3, rules(true, Scoring::Standard)).points, 0);
    }

    #[test]
    fn dealing_one_or_three() {
        let mut game = Game::new(1, rules(true, Scoring::None));
        let stock = game.table.stock.clone();
        assert!(game.draw());
        assert_eq!((game.table.waste.len(), game.table.fan), (3, 3));
        // The third one is on top.
        assert_eq!(game.table.waste[2], stock[21]);
        (0..7).for_each(|_| assert!(game.draw()));
        assert!(game.table.stock.is_empty());
        assert!(game.draw());
        assert_eq!((&game.table.stock, game.table.waste.len()), (&stock, 0));

        let mut game = Game::new(1, rules(false, Scoring::None));
        game.draw();
        assert_eq!((game.table.waste.len(), game.table.fan), (1, 1));
    }

    #[test]
    fn where_cards_can_go() {
        let mut table = empty();
        table.columns[0].cards = cards("spades-9 hearts-8 clubs-7");
        table.columns[0].hidden = 1;
        table.columns[1].cards = cards("clubs-9");
        table.columns[2].cards = cards("hearts-k");
        table.columns[4].cards = cards("diamonds-9");
        table.columns[4].hidden = 1;
        table.waste = cards("spades-2 clubs-8");
        table.foundations[0] = cards("spades-a");
        let game = game(Rules::default(), table);
        let (c, f) = (Pile::Column, Pile::Foundation);
        assert!(game.can(shift(c(0), 2, c(1))));
        assert!(!game.can(shift(c(0), 1, c(1))));
        assert!(!game.can(shift(c(0), 3, c(1))), "one of them is face down");
        assert!(game.can(shift(c(2), 1, c(3))), "a king on nothing");
        assert!(!game.can(shift(c(1), 1, c(3))));
        assert!(!game.can(shift(Pile::Waste, 1, c(4))), "it is face down");
        assert!(game.can(Move::Turn(4)) && !game.can(Move::Turn(0)));
        assert!(!game.can(shift(Pile::Waste, 1, f(0))));
        assert!(!game.can(shift(f(0), 1, f(1))));
        assert!(!game.can(shift(c(0), 0, c(1))));
        assert!(!game.can(shift(c(0), 2, c(0))));
        assert!(!game.can(shift(c(9), 1, c(0))));
        assert!(!game.can(shift(Pile::Stock, 1, c(0))));
        assert!(!game.can(shift(c(1), 1, Pile::Waste)));
    }

    /// From the waste to a column and home from there, or home at once
    #[test]
    fn standard_points() {
        let mut table = empty();
        table.waste = cards("hearts-a hearts-2 clubs-a");
        table.fan = 3;
        table.columns[0].cards = cards("diamonds-5 spades-3");
        table.columns[0].hidden = 1;
        table.columns[1].cards = cards("hearts-4");
        let mut game = game(rules(false, Scoring::Standard), table);
        let (c, f) = (Pile::Column, Pile::Foundation);
        assert!(game.play(shift(Pile::Waste, 1, f(0)), true));
        assert_eq!((game.points, game.table.fan), (10, 2));
        assert!(game.play(shift(Pile::Waste, 1, c(0)), true));
        assert_eq!((game.points, game.table.fan), (15, 1));
        game.play(shift(Pile::Waste, 1, f(1)), true);
        assert_eq!((game.points, game.table.fan), (25, 0));
        game.play(shift(c(0), 1, f(1)), true);
        assert_eq!(game.points, 35);
        // Between columns, only turning over the next card counts.
        assert!(game.play(shift(c(0), 1, c(1)), true));
        assert_eq!(game.points, 40);
        assert_eq!(game.table.columns[0].shown(), 1);
        assert!(game.play(shift(f(1), 1, c(1)), true));
        assert_eq!(game.points, 25);
    }

    #[test]
    fn turning_over_by_hand() {
        let mut table = empty();
        table.columns[0].cards = cards("diamonds-5 spades-3");
        table.columns[0].hidden = 1;
        table.columns[1].cards = cards("hearts-4");
        let mut game = game(Rules::default(), table);
        game.play(shift(Pile::Column(0), 1, Pile::Column(1)), false);
        assert!(game.table.columns[0].is_covered());
        assert_eq!(game.points, 0);
        assert!(game.play(Move::Turn(0), false));
        assert_eq!(game.points, 5);
    }

    #[test]
    fn what_another_pass_costs() {
        let costs = |draws_three| {
            let mut game = Game::new(1, rules(draws_three, Scoring::Standard));
            game.points = 1000;
            let mut costs = Vec::new();
            while costs.len() < 4 {
                let (old, passes) = (game.points, game.table.passes);
                assert!(game.draw());
                if game.table.passes > passes {
                    costs.push(old - game.points);
                }
            }
            costs
        };
        assert_eq!(costs(false), [100, 100, 100, 100]);
        assert_eq!(costs(true), [0, 0, 20, 20]);
        let mut game = Game::new(1, rules(false, Scoring::Standard));
        game.points = 30;
        (0..25).for_each(|_| assert!(game.draw()));
        assert_eq!(game.points, 0, "it never gets negative");
        game.undo();
        assert_eq!(game.points, 30);
    }

    #[test]
    fn vegas() {
        for (draws_three, most) in [(false, 1), (true, 3)] {
            let mut game = Game::new(1, rules(draws_three, Scoring::Vegas));
            while game.draw() {}
            assert_eq!(game.table.passes + 1, most);
            assert!(game.table.stock.is_empty());
            assert!(!game.table.has_passes(&game.rules));
            assert_eq!(game.points, -52);
        }
        let mut table = empty();
        table.waste = cards("clubs-a");
        table.foundations[1] = cards("hearts-a hearts-2");
        table.columns[0].cards = cards("spades-3");
        let mut game = game(rules(true, Scoring::Vegas), table);
        game.points = ANTE;
        game.play(shift(Pile::Waste, 1, Pile::Foundation(0)), true);
        assert_eq!(game.points, -47);
        game.play(shift(Pile::Foundation(1), 1, Pile::Column(0)), true);
        assert_eq!(game.points, -52);
        (0..100).for_each(|_| game.tick());
        assert_eq!((game.points, game.seconds), (-52, 100));
    }

    #[test]
    fn time() {
        let mut game = Game::new(1, Rules::default());
        (0..20).for_each(|_| game.tick());
        assert_eq!(game.seconds, 0, "it starts with the first move");
        game.draw();
        game.points = 5;
        (0..19).for_each(|_| game.tick());
        assert_eq!((game.points, game.seconds), (3, 19));
        (0..11).for_each(|_| game.tick());
        assert_eq!((game.points, game.seconds), (0, 30));
        let still = Rules {
            is_timed: false,
            ..Rules::default()
        };
        let mut game = Game::new(1, still);
        game.draw();
        game.tick();
        assert_eq!(game.seconds, 0);
    }

    #[test]
    fn winning() {
        assert_eq!([29, 30, 100, 3000].map(bonus), [0, 23333, 7000, 233]);
        let mut game = almost_won(Rules::default());
        game.seconds = 100;
        game.points = 500;
        assert!(game.send_all(true));
        assert!(game.is_won);
        assert_eq!((game.points, game.bonus), (7540, 7000));
        assert!(!game.can_undo() && !game.undo() && !game.draw());
        game.tick();
        assert_eq!(game.seconds, 100);

        let mut game = almost_won(rules(true, Scoring::Vegas));
        game.seconds = 100;
        game.send_all(true);
        assert_eq!((game.points, game.bonus), (-32, 0));
    }

    #[test]
    fn sending_home() {
        let mut table = empty();
        table.waste = cards("spades-2");
        table.columns[0].cards = cards("spades-3 spades-a");
        table.columns[0].hidden = 1;
        table.columns[1].cards = cards("hearts-5");
        let mut game = game(Rules::default(), table);
        assert_eq!(game.table.way_home(Pile::Waste), None);
        assert!(game.send_all(true));
        assert_eq!(
            game.table.foundations[0],
            cards("spades-a spades-2 spades-3")
        );
        // Three cards, and one that was turned over
        assert_eq!((game.points, game.history.len()), (35, 1));
        assert_eq!(game.history[0].moves.len(), 4);
        assert!(!game.send_all(true));
    }

    /// Whatever someone does, undoing all of it leads back to the start.
    #[test]
    fn there_and_back() {
        for seed in 0..40 {
            for scoring in Scoring::ALL {
                let rules = rules(seed % 2 == 0, scoring);
                let mut game = Game::new(seed, rules);
                let mut random = crate::cards::Random::new(seed);
                let mut tables = vec![game.table.clone()];
                for _ in 0..150 {
                    let hints = game.hints();
                    let one = match hints.len() as u64 {
                        0 => break,
                        count => hints[random.below(count) as usize],
                    };
                    let one = match random.below(4) {
                        0 if game.can(Move::Deal) => Move::Deal,
                        _ => one,
                    };
                    assert!(game.play(one, random.below(2) == 0));
                    let table = &game.table;
                    let columns = table.columns.iter().map(|c| c.cards.len()).sum::<usize>();
                    let home = table.foundations.iter().map(Vec::len).sum::<usize>();
                    assert_eq!(table.stock.len() + table.waste.len() + columns + home, 52);
                    assert!(table.fan <= table.waste.len());
                    tables.push(table.clone());
                }
                if game.is_won {
                    continue;
                }
                let last = game.clone();
                while game.undo() {
                    tables.pop();
                    assert_eq!(Some(&game.table), tables.last());
                }
                assert_eq!(game.table, Table::deal(seed));
                while game.redo() {}
                assert_eq!((&game.table, &game.history), (&last.table, &last.history));

                let mut again = Game::new(seed, rules);
                assert!(again.replay(last.history.clone()));
                assert_eq!(again.table, last.table);
            }
        }
    }

    #[test]
    fn hints() {
        let mut table = empty();
        table.stock = cards("clubs-2");
        table.columns[0].cards = cards("spades-9 hearts-8");
        table.columns[0].hidden = 1;
        table.columns[1].cards = cards("clubs-9");
        table.waste = cards("diamonds-a");
        let mut game = game(Rules::default(), table);
        let (c, f) = (Pile::Column, Pile::Foundation);
        assert_eq!(
            game.hints(),
            [shift(Pile::Waste, 1, f(0)), shift(c(0), 1, c(1))]
        );
        game.play(shift(Pile::Waste, 1, f(0)), true);
        game.play(shift(c(0), 1, c(1)), true);
        assert_eq!(game.hints(), [Move::Deal]);
        game.draw();
        assert_eq!(game.hints(), [Move::Recycle]);
    }
}
