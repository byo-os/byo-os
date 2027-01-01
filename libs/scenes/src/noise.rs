//! Numbers that look like chance, but are the same each time

/// From 0 to 1, always the same for a place
pub fn at(x: i32, y: i32, seed: u32) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x9E37_79B1)
        ^ (y as u32).wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    n = (n ^ (n >> 12)).wrapping_mul(0x297A_2D39);
    ((n ^ (n >> 15)) & 0xFF_FFFF) as f32 / 16_777_216.0
}

/// Soft hills from 0 to 1. They begin again after `period` in both directions, if that isn't 0.
pub fn soft_tile(x: f32, y: f32, period: i32, seed: u32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let (ix, iy) = (fx as i32, fy as i32);
    let ease = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v) = (ease(x - fx), ease(y - fy));
    let wrap = |i: i32| if period > 0 { i.rem_euclid(period) } else { i };
    let corner = |dx: i32, dy: i32| at(wrap(ix + dx), wrap(iy + dy), seed);
    let top = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * u;
    let bottom = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * u;
    top + (bottom - top) * v
}

pub fn soft(x: f32, y: f32, seed: u32) -> f32 {
    soft_tile(x, y, 0, seed)
}

/// The same with more and more details, from 0 to 1
pub fn rough(x: f32, y: f32, octaves: u32, seed: u32) -> f32 {
    rough_tile(x, y, octaves, 0, seed)
}

pub fn rough_tile(x: f32, y: f32, octaves: u32, period: i32, seed: u32) -> f32 {
    let (mut sum, mut all, mut much, mut size) = (0.0, 0.0, 1.0, 1.0);
    let mut period = period;
    for i in 0..octaves {
        sum += much * soft_tile(x * size, y * size, period, seed.wrapping_add(i * 101));
        all += much;
        much *= 0.5;
        size *= 2.0;
        period *= 2;
    }
    sum / all
}

/// Numbers one after the other
#[derive(Debug, Clone)]
pub struct Chance(u64);

impl Chance {
    pub fn new(seed: u64) -> Self {
        let mut chance = Self(seed ^ 0x9E37_79B9_7F4A_7C15);
        // Seeds that are almost the same shouldn't begin alike.
        for _ in 0..4 {
            chance.next();
        }
        chance
    }

    fn next(&mut self) -> u64 {
        // SplitMix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// From 0 to 1
    pub fn one(&mut self) -> f32 {
        (self.next() >> 40) as f32 / 16_777_216.0
    }

    pub fn range(&mut self, from: f32, to: f32) -> f32 {
        from + (to - from) * self.one()
    }

    /// Less than `count`
    pub fn below(&mut self, count: usize) -> usize {
        (self.next() % count.max(1) as u64) as usize
    }

    pub fn is(&mut self, often: f32) -> bool {
        self.one() < often
    }

    pub fn pick<'a, T>(&mut self, all: &'a [T]) -> &'a T {
        &all[self.below(all.len())]
    }

    pub fn shuffle<T>(&mut self, all: &mut [T]) {
        for i in (1..all.len()).rev() {
            let other = self.below(i + 1);
            all.swap(i, other);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_the_same_each_time() {
        let all = |seed| {
            let mut chance = Chance::new(seed);
            [chance.one(), chance.range(2.0, 3.0), chance.below(9) as f32]
        };
        assert_eq!(all(1), all(1));
        assert_ne!(all(1), all(2));
        assert!((2.0..3.0).contains(&all(7)[1]));
        for i in 0..1000 {
            assert!((0.0..1.0).contains(&at(i, -i, 3)));
            assert!((0.0..=1.0).contains(&rough(i as f32 * 0.37, 4.2, 5, 1)));
        }
    }

    #[test]
    fn tiles_fit_together() {
        for i in 0..50 {
            let y = i as f32 * 0.17;
            let (a, b) = (rough_tile(0.0, y, 4, 8, 5), rough_tile(8.0, y, 4, 8, 5));
            assert!((a - b).abs() < 1e-4, "{a} {b}");
        }
    }
}
