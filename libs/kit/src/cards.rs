//! Playing cards, and what they look like: those of Nudge where they are installed, and our own drawings for all others.
//! Solitaire has them, and a screen saver.

pub mod art;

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
}
