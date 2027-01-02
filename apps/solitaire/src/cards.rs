//! Shuffling cards. The cards themselves are in the kit.

pub use byo_kit::cards::{ACE, COUNT, Card, KING, Suit};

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
