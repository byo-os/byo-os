//! 256 colors, as screens of the nineties had them.
//!
//! The first ones are always the same: a cube of 4 × 6 × 4 colors, with which everything can be drawn, and grays. The others
//! are what would be seen most. If they change, nothing may be drawn with them at that time, or it would have wrong colors for
//! a moment. So they are left out first ([`Palette::retire`]), all that had them is drawn with others, and only then they
//! are replaced ([`Palette::replace`]).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU16, Ordering};

use crate::pixmap::Pixmap;

/// The steps of red, green and blue in the cube. One sees more greens than others.
pub(crate) const CUBE: [u8; 3] = [4, 6, 4];
/// With black and white, which the cube has
pub(crate) const GRAYS: u8 = 16;
/// How many colors never change
const FIXED: usize = 4 * 6 * 4 + GRAYS as usize - 2;
/// At most that many of the others are for things with one color, so that some are left for pictures.
const MOST_SOLID: usize = 96;
/// Larger differences than this one can see, as a square of them
const SEEN: u32 = 9 * 36;
/// A color that is that close to one that is wanted stays.
const SAME: u32 = 9 * 20;
/// How many colors of a picture are looked at
const MOST_BINS: usize = 4096;

/// How different two colors look, roughly, as a square
#[inline(always)]
pub(crate) fn away(a: u32, b: u32) -> u32 {
    let ([b0, g0, r0, _], [b1, g1, r1, _]) = (a.to_le_bytes(), b.to_le_bytes());
    let by = |a: u8, b: u8| u32::from(a.abs_diff(b)).pow(2);
    2 * by(r0, r1) + 4 * by(g0, g1) + 3 * by(b0, b1)
}

/// Finds the closest of some colors. What was found is kept for all that are nearly the same.
#[derive(Debug)]
pub(crate) struct Nearest {
    /// The colors, and whether each can be used
    all: Vec<(u32, bool)>,
    found: Vec<AtomicU16>,
}

const UNKNOWN: u16 = u16::MAX;

impl Nearest {
    pub fn new(all: impl IntoIterator<Item = u32>) -> Self {
        Self {
            all: all.into_iter().map(|c| (c, true)).collect(),
            found: (0..1 << 15).map(|_| AtomicU16::new(UNKNOWN)).collect(),
        }
    }

    fn change(&mut self, at: usize, color: u32, can: bool) {
        self.all[at] = (color, can);
        self.found
            .iter_mut()
            .for_each(|f| *f = AtomicU16::new(UNKNOWN));
    }

    /// Its number
    #[inline(always)]
    pub fn of(&self, rgb: u32) -> usize {
        let cell = (rgb >> 9 & 0x7c00 | rgb >> 6 & 0x3e0 | rgb >> 3 & 0x1f) as usize;
        match self.found[cell].load(Ordering::Relaxed) {
            UNKNOWN => self.look(cell),
            at => usize::from(at),
        }
    }

    #[cold]
    fn look(&self, cell: usize) -> usize {
        let cell_ = cell as u32;
        let middle = (cell_ & 0x7c00) << 9 | (cell_ & 0x3e0) << 6 | (cell_ & 0x1f) << 3 | 0x04_0404;
        let all = self.all.iter().enumerate().filter(|(_, (_, can))| *can);
        let best = all.min_by_key(|(_, (color, _))| away(*color, middle));
        let at = best.map_or(0, |(at, _)| at);
        self.found[cell].store(at as u16, Ordering::Relaxed);
        at
    }

    pub fn color(&self, rgb: u32) -> u32 {
        self.all[self.of(rgb)].0
    }
}

/// The colors of a screen that has 256
#[derive(Debug)]
pub struct Palette {
    near: Nearest,
    exact: HashMap<u32, u8>,
    next: Vec<(u8, u32)>,
}

impl Default for Palette {
    fn default() -> Self {
        let step = |i: u8, count: u8| u32::from(i) * 255 / u32::from(count - 1);
        let [r, g, b] = CUBE;
        let reds = (0..r).flat_map(|r| (0..g).map(move |g| (r, g)));
        let all = reds.flat_map(|(r, g)| (0..b).map(move |b| (r, g, b)));
        let cube = all.map(|(r, g, b)| {
            step(r, CUBE[0]) << 16 | step(g, CUBE[1]) << 8 | step(b, CUBE[2]) | 0xff00_0000
        });
        let grays = (1..GRAYS - 1).map(|i| (step(i, GRAYS) * 0x01_0101) | 0xff00_0000);
        let fixed: Vec<u32> = cube.chain(grays).collect();
        let exact = fixed.iter().enumerate().map(|(i, c)| (*c, i as u8));
        let mut near = Nearest::new(fixed.iter().copied());
        // The others are black and not used until someone needs them.
        near.all.resize(256, (0xff00_0000, false));
        Self {
            exact: exact.collect(),
            near,
            next: Vec::new(),
        }
    }
}

impl Palette {
    /// All of them, as the screen has to know them
    pub fn colors(&self) -> impl Iterator<Item = u32> {
        self.near.all.iter().map(|(color, _)| *color)
    }

    /// The number of a color that [`crate::Paper`] has used
    pub fn index(&self, color: u32) -> u8 {
        let exact = self.exact.get(&color).copied();
        exact.unwrap_or_else(|| self.near.of(color) as u8)
    }

    pub(crate) fn has(&self, color: u32) -> bool {
        self.exact.contains_key(&color)
    }

    pub(crate) fn nearest(&self, color: u32) -> u32 {
        self.near.color(color)
    }

    /// Whether some colors are left out now, and will be replaced
    pub fn is_changing(&self) -> bool {
        !self.next.is_empty()
    }

    /// Look at a picture with all colors, and at things that have only one (`solid`, with how many pixels they have), and find
    /// better colors than there are. Returns whether there are some. From now on, those that they replace aren't used.
    pub fn retire(&mut self, picture: &Pixmap, solid: &HashMap<u32, i64>) -> bool {
        if self.is_changing() {
            return true;
        }
        let Some(next) = self.plan(picture, solid) else {
            return false;
        };
        for (at, _) in &next {
            let (color, _) = self.near.all[usize::from(*at)];
            if self.exact.get(&color) == Some(at) {
                self.exact.remove(&color);
            }
            self.near.change(usize::from(*at), color, false);
        }
        self.next = next;
        true
    }

    /// Put in what was planned. Returns the numbers and new colors, which the screen has to be told before the next picture.
    pub fn replace(&mut self) -> Vec<(u8, u32)> {
        let next = std::mem::take(&mut self.next);
        for (at, color) in &next {
            self.near.change(usize::from(*at), *color, true);
            self.exact.insert(*color, *at);
        }
        next
    }

    fn plan(&self, picture: &Pixmap, solid: &HashMap<u32, i64>) -> Option<Vec<(u8, u32)>> {
        let fixed: Vec<u32> = self.colors().take(FIXED).collect();
        let is_fixed = |c: &u32| fixed.contains(c);
        let mut solid: Vec<(u32, i64)> = solid.iter().map(|(c, n)| (*c, *n)).collect();
        solid.retain(|(c, _)| !is_fixed(c));
        solid.sort_by_key(|(c, n)| (-n, *c));
        solid.truncate(MOST_SOLID);
        let bins = bins(picture);
        let error = |color: u32, all: &[u32]| {
            let all = all.iter().map(|c| away(*c, color));
            all.min().unwrap_or(u32::MAX)
        };
        let now: Vec<u32> = self.near.all.iter().filter(|c| c.1).map(|c| c.0).collect();
        let total = |all: &[u32]| -> u64 {
            let of = |(color, count): &(u32, u32)| {
                let error = error(*color, all);
                u64::from(error.saturating_sub(SEEN / 4)) * u64::from(*count)
            };
            bins.iter().map(of).sum()
        };

        let mut wanted: Vec<u32> = solid.iter().map(|(c, _)| *c).collect();
        let base: Vec<u32> = fixed.iter().chain(&wanted).copied().collect();
        wanted.extend(spread(&bins, &base, 256 - FIXED - wanted.len()));
        // What is there already and as good stays, so that as little as possible changes.
        let solids = solid.len();
        let slots = FIXED..256;
        let old: Vec<(usize, u32, bool)> = slots
            .map(|i| (i, self.near.all[i].0, self.near.all[i].1))
            .collect();
        let mut kept = vec![false; 256];
        let mut missing = Vec::new();
        for (i, color) in wanted.iter().enumerate() {
            let most = if i < solids { 0 } else { SAME };
            let can = old.iter().filter(|(at, _, is_used)| *is_used && !kept[*at]);
            let same = can.min_by_key(|(_, c, _)| away(*c, *color));
            match same.filter(|(_, c, _)| away(*c, *color) <= most) {
                Some((at, ..)) => kept[*at] = true,
                None => missing.push((*color, i < solids)),
            }
        }
        let needs_solid = missing.iter().any(|(_, is_solid)| *is_solid);
        // Empty ones first
        let mut free: Vec<(usize, bool)> = old
            .iter()
            .filter(|(at, ..)| !kept[*at])
            .map(|(at, _, is_used)| (*at, *is_used))
            .collect();
        free.sort_by_key(|(at, is_used)| (*is_used, *at));
        let next: Vec<(u8, u32)> = missing
            .iter()
            .zip(free)
            .map(|((color, _), (at, _))| (at as u8, *color))
            .collect();
        if next.is_empty() {
            return None;
        }
        let mut then = self.near.all.clone();
        for (at, color) in &next {
            then[usize::from(*at)] = (*color, true);
        }
        let then: Vec<u32> = then.iter().filter(|c| c.1).map(|c| c.0).collect();
        // It has to be worth it, as all is drawn again twice.
        let is_better = total(&then) * 5 < total(&now) * 4;
        (needs_solid || is_better).then_some(next)
    }
}

/// Which colors there are in a picture, and how many of each
fn bins(picture: &Pixmap) -> Vec<(u32, u32)> {
    let mut counts = vec![[0_u32; 4]; 1 << 15];
    let size = picture.size();
    let pace = if size.x * size.y > 250_000 { 2 } else { 1 };
    for y in (0..size.y).step_by(pace) {
        // Every other one, at another place in each row
        let start = (y as usize / pace) % pace;
        for pixel in picture.row(y).iter().skip(start).step_by(pace) {
            let cell = (pixel >> 9 & 0x7c00 | pixel >> 6 & 0x3e0 | pixel >> 3 & 0x1f) as usize;
            let [b, g, r, _] = pixel.to_le_bytes().map(u32::from);
            let count = &mut counts[cell];
            *count = [count[0] + 1, count[1] + r, count[2] + g, count[3] + b];
        }
    }
    let used = counts.iter().filter(|c| c[0] > 0);
    let mut all: Vec<(u32, u32)> = used
        .map(|[count, r, g, b]| {
            let rgb = ((r / count) << 16) | ((g / count) << 8) | (b / count);
            // Large areas aren't that much more important than small ones.
            (rgb | 0xff00_0000, (*count as f32).sqrt().ceil() as u32)
        })
        .collect();
    all.sort_by_key(|(c, n)| (std::cmp::Reverse(*n), *c));
    all.truncate(MOST_BINS);
    all
}

/// Up to `count` colors that are missing most in `base`
fn spread(bins: &[(u32, u32)], base: &[u32], count: usize) -> Vec<u32> {
    let least = |color: u32, all: &[u32]| {
        let all = all.iter().map(|c| away(*c, color));
        all.min().unwrap_or(u32::MAX)
    };
    let mut errors: Vec<u32> = bins.iter().map(|(c, _)| least(*c, base)).collect();
    let mut found = Vec::new();
    while found.len() < count {
        let worth = |i: usize| match errors[i] {
            e if e <= SEEN => 0,
            e => u64::from(e) * u64::from(bins[i].1),
        };
        let best = (0..bins.len()).max_by_key(|i| (worth(*i), std::cmp::Reverse(*i)));
        let Some(best) = best.filter(|i| worth(*i) > 0) else {
            break;
        };
        let color = bins[best].0;
        found.push(color);
        for (error, (other, _)) in errors.iter_mut().zip(bins) {
            *error = (*error).min(away(*other, color));
        }
    }
    // Each goes to the middle of those that are closest to it.
    for _ in 0..3 {
        let mut sums = vec![[0_u64; 4]; found.len()];
        for (color, count) in bins {
            let all = found.iter().enumerate();
            let best = all.min_by_key(|(_, c)| away(**c, *color));
            let Some((at, own)) = best else { continue };
            if away(*own, *color) > least(*color, base) {
                continue;
            }
            let [b, g, r, _] = color.to_le_bytes().map(u64::from);
            let count = u64::from(*count);
            let sum = &mut sums[at];
            *sum = [
                sum[0] + count,
                sum[1] + r * count,
                sum[2] + g * count,
                sum[3] + b * count,
            ];
        }
        for (color, [count, r, g, b]) in found.iter_mut().zip(sums) {
            let mean = |sum: u64| sum.checked_div(count).map(|v| v as u32);
            if let (Some(r), Some(g), Some(b)) = (mean(r), mean(g), mean(b)) {
                *color = 0xff00_0000 | (r << 16) | (g << 8) | b;
            }
        }
    }
    found.sort_unstable();
    found.dedup();
    found.retain(|c| !base.contains(c));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::UVec2;

    fn blues() -> Pixmap {
        let pixels = (0..64 * 64).map(|i| {
            let (x, y) = (i % 64, i / 64);
            0xff00_0000 | (x * 2) << 16 | (80 + y) << 8 | (100 + x + y)
        });
        Pixmap::from_pixels(UVec2::splat(64), pixels.collect())
    }

    #[test]
    fn no_color_changes_while_it_is_used() {
        let mut palette = Palette::default();
        let solid = HashMap::from([(0xff12_3456, 5000), (0xffff_ffff, 9000)]);
        let first: Vec<u32> = palette.colors().take(FIXED).collect();
        assert!(palette.retire(&blues(), &solid));
        assert!(!palette.replace().is_empty());
        assert!(palette.has(0xff12_3456));
        assert!(!palette.retire(&blues(), &solid), "it is good already");

        let old: Vec<u32> = palette.colors().collect();
        let solid = HashMap::from([(0xff65_4321, 5000)]);
        let red = Pixmap::from_pixels(
            UVec2::splat(64),
            blues()
                .pixels
                .iter()
                .map(|p| p.rotate_left(8) | 0xff00_0000)
                .collect(),
        );
        assert!(palette.retire(&red, &solid));
        let used: Vec<u32> = (0..1 << 15)
            .map(|i| palette.nearest((i & 0x7c00) << 9 | (i & 0x3e0) << 6 | (i & 0x1f) << 3))
            .collect();
        assert_eq!(
            old,
            palette.colors().collect::<Vec<_>>(),
            "nothing has changed yet"
        );
        let new = palette.replace();
        for (at, color) in &new {
            assert!(usize::from(*at) >= FIXED);
            assert!(
                !used.contains(&old[usize::from(*at)]) || first.contains(&old[usize::from(*at)])
            );
            assert_eq!(palette.index(*color), *at);
        }
        assert_eq!(first, palette.colors().take(FIXED).collect::<Vec<_>>());
    }

    #[test]
    fn pictures_get_closer() {
        let mut palette = Palette::default();
        let picture = blues();
        let error = |palette: &Palette| -> u64 {
            let all = picture.pixels.iter();
            all.map(|p| u64::from(away(*p, palette.nearest(*p)))).sum()
        };
        let before = error(&palette);
        palette.retire(&picture, &HashMap::new());
        palette.replace();
        assert!(error(&palette) * 8 < before, "{before} {}", error(&palette));
    }
}
