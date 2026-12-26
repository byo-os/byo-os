//! Cards, and shuffling them.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Suit {
    Spades,
    Hearts,
    Diamonds,
    Clubs,
}

impl Suit {
    pub const ALL: [Self; 4] = [Self::Spades, Self::Hearts, Self::Diamonds, Self::Clubs];

    pub fn name(self) -> &'static str {
        match self {
            Self::Spades => "spades",
            Self::Hearts => "hearts",
            Self::Diamonds => "diamonds",
            Self::Clubs => "clubs",
        }
    }

    pub fn is_red(self) -> bool {
        matches!(self, Self::Hearts | Self::Diamonds)
    }
}

pub const ACE: u8 = 1;
pub const KING: u8 = 13;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Card {
    pub suit: Suit,
    /// From 1 for an ace to 13 for a king
    pub rank: u8,
}

/// How many there are
pub const COUNT: usize = 52;

impl Card {
    /// All of them, in the order of [`Card::index`]
    pub fn all() -> impl Iterator<Item = Self> {
        let suits = Suit::ALL.into_iter();
        suits.flat_map(|suit| (ACE..=KING).map(move |rank| Self { suit, rank }))
    }

    pub fn index(self) -> usize {
        self.suit as usize * KING as usize + self.rank as usize - 1
    }

    /// What its picture is called, such as `hearts-10`
    pub fn name(self) -> String {
        format!("{}-{}", self.suit.name(), self.rank_name())
    }

    pub fn rank_name(self) -> String {
        match self.rank {
            ACE => "a".into(),
            11 => "j".into(),
            12 => "q".into(),
            KING => "k".into(),
            rank => rank.to_string(),
        }
    }

    /// Whether it can lie on that in a column: the next lower one, in the other color
    pub fn fits_on(self, below: Self) -> bool {
        self.rank + 1 == below.rank && self.suit.is_red() != below.suit.is_red()
    }
}

/// Numbers that look like chance, but are always the same for the same seed (SplitMix64)
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn number(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Less than `end`, each as likely as the others
    pub fn below(&mut self, end: u64) -> u64 {
        // The last numbers would make the first ones more likely.
        let most = u64::MAX - u64::MAX % end;
        loop {
            let number = self.number();
            if number < most {
                return number % end;
            }
        }
    }

    pub fn between(&mut self, start: f64, end: f64) -> f64 {
        let share = (self.number() >> 11) as f64 / (1u64 << 53) as f64;
        start + (end - start) * share
    }
}

/// All cards in the order that they have for a seed
pub fn shuffled(seed: u64) -> Vec<Card> {
    let mut random = Random::new(seed);
    let mut cards: Vec<_> = Card::all().collect();
    for i in (1..cards.len()).rev() {
        cards.swap(i, random.below(i as u64 + 1) as usize);
    }
    cards
}

/// A seed that nobody can guess
pub fn new_seed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    // The keys of these come from the system.
    std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deck() {
        let all: Vec<_> = Card::all().collect();
        assert_eq!(all.len(), COUNT);
        assert!(all.iter().enumerate().all(|(i, c)| c.index() == i));
        let names: Vec<_> = [0, 9, 10, 25, 38, 51].map(|i| all[i].name()).into();
        let wanted = [
            "spades-a",
            "spades-10",
            "spades-j",
            "hearts-k",
            "diamonds-k",
            "clubs-k",
        ];
        assert_eq!(names, wanted);
    }

    #[test]
    fn what_fits() {
        let card = |suit, rank| Card { suit, rank };
        let black = card(Suit::Clubs, 8);
        assert!(card(Suit::Hearts, 7).fits_on(black));
        assert!(!card(Suit::Spades, 7).fits_on(black));
        assert!(!card(Suit::Diamonds, 9).fits_on(black));
        assert!(!card(Suit::Diamonds, 6).fits_on(black));
    }

    #[test]
    fn shuffling() {
        assert_eq!(shuffled(5), shuffled(5));
        assert_ne!(shuffled(5), shuffled(6));
        let mut indices: Vec<_> = shuffled(7).into_iter().map(Card::index).collect();
        indices.sort_unstable();
        assert!(indices.into_iter().eq(0..COUNT));
        assert_ne!(new_seed(), new_seed());
        // Each card is on top about as often as any other.
        let mut counts = [0; COUNT];
        (0..5200).for_each(|seed| counts[shuffled(seed)[0].index()] += 1);
        assert!(counts.iter().all(|c| (50..160).contains(c)), "{counts:?}");
        let mut random = Random::new(1);
        assert!((0..100).all(|_| (2.0..3.0).contains(&random.between(2.0, 3.0))));
    }
}
