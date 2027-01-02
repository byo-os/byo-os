//! In which order the pixels of a pattern get the brighter color, or another one.

use std::sync::LazyLock;

/// How colors that a screen doesn't have are made of others
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dither {
    /// Something with one color, which gets a pattern that looks even
    #[default]
    Even,
    /// Dots without any pattern, which are always at the same places, so that nothing flickers in videos
    Noise,
}

/// 16 × 16 pixels, spread as evenly as can be
static EVEN: LazyLock<[[u8; 16]; 16]> = LazyLock::new(|| {
    let mut order = [[0; 16]; 16];
    for (y, row) in order.iter_mut().enumerate() {
        for (x, v) in row.iter_mut().enumerate() {
            let mut value = 0;
            for bit in 0..4 {
                let (a, b) = ((x >> bit) & 1, (y >> bit) & 1);
                value |= ((a ^ b) << 1 | b) << (2 * (3 - bit));
            }
            // All of them are below 255, which stands for a whole step.
            *v = value.min(254) as u8;
        }
    }
    order
});

/// How many pixels the noise has in each direction until it repeats
const SIDE: usize = 64;

/// Blue noise: each dot is as far away from the others as it can be, but not in a grid.
static NOISE: LazyLock<Vec<[u8; SIDE]>> = LazyLock::new(noise);

/// After how many pixels it begins again
pub(crate) fn side(dither: Dither) -> i32 {
    match dither {
        Dither::Even => 16,
        Dither::Noise => SIDE as i32,
    }
}

/// A row of an order, which can also begin above 0
pub(crate) fn row(dither: Dither, y: i32) -> &'static [u8] {
    match dither {
        Dither::Even => &EVEN[y.rem_euclid(16) as usize],
        Dither::Noise => &NOISE[y.rem_euclid(SIDE as i32) as usize],
    }
}

/// The method of void and cluster, by Robert Ulichney: each next dot is put where there is most space
fn noise() -> Vec<[u8; SIDE]> {
    const COUNT: usize = SIDE * SIDE;
    const REACH: i32 = 7;
    let near: Vec<(i32, i32, f32)> = (-REACH..=REACH)
        .flat_map(|y| (-REACH..=REACH).map(move |x| (x, y)))
        .map(|(x, y)| (x, y, (-((x * x + y * y) as f32) / (2.0 * 1.9 * 1.9)).exp()))
        .collect();
    let add = |energy: &mut [f32], at: usize, by: f32| {
        let (x, y) = ((at % SIDE) as i32, (at / SIDE) as i32);
        for (dx, dy, e) in &near {
            let wrap = |v: i32| v.rem_euclid(SIDE as i32) as usize;
            energy[wrap(y + dy) * SIDE + wrap(x + dx)] += e * by;
        }
    };
    // The one with the least or most around it, of those that are or aren't dots
    let find = |energy: &[f32], dots: &[bool], is_dot: bool| {
        let all = (0..COUNT).filter(|i| dots[*i] == is_dot);
        let best = match is_dot {
            true => all.max_by(|a, b| energy[*a].total_cmp(&energy[*b])),
            false => all.min_by(|a, b| energy[*a].total_cmp(&energy[*b])),
        };
        best.unwrap_or(0)
    };
    let (mut energy, mut dots) = (vec![0.0; COUNT], vec![false; COUNT]);
    let first = COUNT / 10;
    let mut random = 0x2545_f491_u32;
    let mut placed = 0;
    while placed < first {
        random ^= random << 13;
        random ^= random >> 17;
        random ^= random << 5;
        let at = random as usize % COUNT;
        if !dots[at] {
            dots[at] = true;
            add(&mut energy, at, 1.0);
            placed += 1;
        }
    }
    // Until moving one doesn't help any more
    for _ in 0..COUNT {
        let from = find(&energy, &dots, true);
        dots[from] = false;
        add(&mut energy, from, -1.0);
        let to = find(&energy, &dots, false);
        dots[to] = true;
        add(&mut energy, to, 1.0);
        if from == to {
            break;
        }
    }
    let mut ranks = vec![0; COUNT];
    let (mut rest, mut left) = (energy.clone(), dots.clone());
    for rank in (0..first).rev() {
        let at = find(&rest, &left, true);
        left[at] = false;
        add(&mut rest, at, -1.0);
        ranks[at] = rank;
    }
    for rank in first..COUNT {
        let at = find(&energy, &dots, false);
        dots[at] = true;
        add(&mut energy, at, 1.0);
        ranks[at] = rank;
    }
    let value = |rank: usize| (rank * 255 / COUNT) as u8;
    let rows = ranks.chunks_exact(SIDE);
    rows.map(|row| std::array::from_fn(|x| value(row[x])))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_even() {
        for part in [32, 64, 128, 200] {
            let has = |x: usize, y: usize| NOISE[y % SIDE][x % SIDE] < part;
            let all = (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y)));
            let count = all.clone().filter(|(x, y)| has(*x, *y)).count();
            let goal = SIDE * SIDE * usize::from(part) / 255;
            assert!(count.abs_diff(goal) < 20, "{part}: {count}");
            // Each 8 × 8 pixels have about as many.
            for (x, y) in all.filter(|(x, y)| x % 8 == 0 && y % 8 == 0) {
                let near = (0..64).filter(|i| has(x + i % 8, y + i / 8)).count();
                assert!(near.abs_diff(goal / 64) <= 7, "{part}: {near} at {x}, {y}");
            }
        }
    }
}
