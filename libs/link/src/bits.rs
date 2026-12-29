//! Sets of operations, by their number in the log.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bits(Vec<u64>);

impl Bits {
    /// All numbers below this one.
    pub fn below(count: usize) -> Self {
        let mut bits = Self(vec![u64::MAX; count / 64]);
        if !count.is_multiple_of(64) {
            bits.0.push((1 << (count % 64)) - 1);
        }
        bits
    }

    pub fn has(&self, at: usize) -> bool {
        self.0
            .get(at / 64)
            .is_some_and(|word| word >> (at % 64) & 1 == 1)
    }

    pub fn put(&mut self, at: usize) {
        if self.0.len() <= at / 64 {
            self.0.resize(at / 64 + 1, 0);
        }
        self.0[at / 64] |= 1 << (at % 64);
    }

    pub fn add(&mut self, other: &Bits) {
        if self.0.len() < other.0.len() {
            self.0.resize(other.0.len(), 0);
        }
        for (word, more) in self.0.iter_mut().zip(&other.0) {
            *word |= more;
        }
    }

    pub fn without(mut self, other: &Bits) -> Self {
        for (word, less) in self.0.iter_mut().zip(&other.0) {
            *word &= !less;
        }
        self
    }

    pub fn both(mut self, other: &Bits) -> Self {
        self.0.truncate(other.0.len());
        for (word, same) in self.0.iter_mut().zip(&other.0) {
            *word &= same;
        }
        self
    }

    pub fn touches(&self, other: &Bits) -> bool {
        self.0.iter().zip(&other.0).any(|(one, two)| one & two != 0)
    }

    pub fn count(&self) -> usize {
        self.0.iter().map(|word| word.count_ones() as usize).sum()
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().flat_map(|(at, word)| {
            let mut left = *word;
            std::iter::from_fn(move || {
                if left == 0 {
                    return None;
                }
                let bit = left.trailing_zeros() as usize;
                left &= left - 1;
                Some(at * 64 + bit)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets() {
        let mut bits = Bits::default();
        for at in [0, 3, 200] {
            bits.put(at);
        }
        assert_eq!(bits.iter().collect::<Vec<_>>(), [0, 3, 200]);
        assert!(bits.has(200) && !bits.has(64) && !bits.has(9999));
        assert_eq!(bits.count(), 3);
        for count in [0, 1, 63, 64, 65, 130] {
            assert_eq!(
                Bits::below(count).iter().collect::<Vec<_>>(),
                (0..count).collect::<Vec<_>>()
            );
        }
        assert!(
            bits.touches(&Bits::below(1))
                && !bits
                    .clone()
                    .without(&Bits::below(4))
                    .touches(&Bits::below(100))
        );
        assert_eq!(
            bits.clone()
                .both(&Bits::below(4))
                .iter()
                .collect::<Vec<_>>(),
            [0, 3]
        );
        assert_eq!(
            Bits::below(4).both(&bits).iter().collect::<Vec<_>>(),
            [0, 3]
        );
        let mut more = Bits::below(2);
        more.add(&bits);
        assert_eq!(more.iter().collect::<Vec<_>>(), [0, 1, 3, 200]);
    }
}
