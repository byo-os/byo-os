//! For tests: numbers that are random, but the same each time, and a network that isn't a good one.

/// xorshift64*
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// Less than `end`
    pub fn below(&mut self, end: u64) -> u64 {
        (self.next() >> 11) % end.max(1)
    }

    pub fn is(&mut self, likely: f64) -> bool {
        (self.below(1_000_000) as f64) < likely * 1e6
    }
}

/// One direction of a network, on which datagrams are lost, late, and there twice
pub struct Way {
    random: Random,
    pub loss: f64,
    pub twice: f64,
    pub delay: u64,
    /// How much longer than that it can take, which also changes the order
    pub jitter: u64,
    /// Nothing arrives, and it isn't lost, either.
    pub is_frozen: bool,
    /// Nothing gets in.
    pub is_cut: bool,
    under_way: Vec<(u64, u64, Vec<u8>)>,
    count: u64,
}

impl Way {
    pub fn new(seed: u64, loss: f64, delay: u64, jitter: u64) -> Self {
        Self {
            random: Random::new(seed),
            loss,
            twice: loss / 2.0,
            delay,
            jitter,
            is_frozen: false,
            is_cut: false,
            under_way: Vec::new(),
            count: 0,
        }
    }

    pub fn send(&mut self, data: Vec<u8>, now: u64) {
        let copies = 1 + usize::from(self.random.is(self.twice));
        for _ in 0..copies {
            if self.is_cut || self.random.is(self.loss) {
                continue;
            }
            let at = now + self.delay + self.random.below(self.jitter + 1);
            self.count += 1;
            self.under_way.push((at, self.count, data.clone()));
        }
    }

    /// What has arrived by now
    pub fn arrived(&mut self, now: u64) -> Vec<Vec<u8>> {
        if self.is_frozen {
            return Vec::new();
        }
        let mut all: Vec<_> = self
            .under_way
            .extract_if(.., |(at, ..)| *at <= now)
            .collect();
        all.sort_by_key(|(at, count, _)| (*at, *count));
        all.into_iter().map(|(_, _, data)| data).collect()
    }
}
