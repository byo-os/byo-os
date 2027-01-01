//! Pictures for screens that have only a few colors, such as e-ink.
//!
//! What is between two colors becomes a pattern of both. It is always the same one at the same place, so a pixel only
//! changes if what is drawn there does: on e-ink, each change takes time and leaves a trace.

use std::sync::LazyLock;

use glam::Vec3;

use crate::color::{from_srgb, to_srgb};
use crate::pixmap::Pixmap;
use crate::region::IRect;
use crate::tidy::{even, known};

/// Which colors a screen has
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    /// Black and white
    #[default]
    Mono,
    /// As many grays, with black and white
    Gray(u8),
    /// As many steps for each of red, green and blue, as with a filter in front of gray e-ink
    Color(u8),
    /// Black, white, red, yellow, green and blue, as in e-ink with colored particles
    Inks,
}

impl Screen {
    /// Whether it has enough colors for smooth edges
    pub fn is_smooth(&self) -> bool {
        match *self {
            Screen::Mono | Screen::Inks => false,
            Screen::Gray(count) | Screen::Color(count) => count >= 8,
        }
    }
}

/// What these look like on paper, which is less bright than on a screen, so that what is between them is mixed right
pub(crate) const INKS: [(u32, [f32; 3]); 6] = [
    (0xff00_0000, [0.0, 0.0, 0.0]),
    (0xffff_ffff, [1.0, 1.0, 1.0]),
    (0xffff_0000, [0.75, 0.05, 0.03]),
    (0xffff_ff00, [0.9, 0.75, 0.03]),
    (0xff00_ff00, [0.06, 0.4, 0.1]),
    (0xff00_00ff, [0.05, 0.1, 0.5]),
];

/// Makes pictures with the colors of a screen
#[derive(Debug)]
pub struct Paper {
    pub(crate) screen: Screen,
    /// For each value, the step below it, and how much of the next one there is, up to 255
    steps: Vec<(u8, u8)>,
    /// The step of each, as a number of sRGB
    pub(crate) values: Vec<u8>,
}

/// An order of 16 × 16 pixels in which they get the brighter color, spread as evenly as can be
static ORDER: LazyLock<[[u8; 16]; 16]> = LazyLock::new(|| {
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

/// What is nearly a color that the screen has becomes that, or there would be a few lonely dots in it.
const CLOSE: (f32, f32) = (0.03, 0.07);

impl Paper {
    pub fn new(screen: Screen) -> Self {
        let count = match screen {
            Screen::Mono => 2,
            Screen::Gray(count) | Screen::Color(count) => count.clamp(2, 64),
            Screen::Inks => 2,
        };
        let last = f32::from(count - 1);
        let value = |step: f32| (step / last * 255.0).round() as u8;
        let values: Vec<u8> = (0..count).map(|i| value(f32::from(i))).collect();
        let light = |v: u8| from_srgb(f32::from(v) / 255.0);
        let steps = (0..=255_u8).map(|v| {
            let next = values.iter().position(|step| *step > v);
            let Some(next) = next else {
                return (count - 2, 255);
            };
            let (low, high) = (light(values[next - 1]), light(values[next]));
            let part = (light(v) - low) / (high - low);
            let part = match part {
                p if p < CLOSE.0 => 0.0,
                p if p > 1.0 - CLOSE.1 => 1.0,
                p => p,
            };
            (next as u8 - 1, (part * 255.0) as u8)
        });
        let mut steps: Vec<(u8, u8)> = steps.collect();
        // Those of `tidy.rs` are exactly that, without a few dots more or less.
        for (low, pair) in values.windows(2).enumerate() {
            let (from, to) = (light(pair[0]), light(pair[1]));
            for part in even(values.len()).iter().filter(|p| (1..16).contains(*p)) {
                let value = to_srgb(from + (to - from) * f32::from(*part) / 16.0);
                steps[(value * 255.0).round() as usize] = (low as u8, part * 16);
            }
        }
        Self {
            screen,
            steps,
            values,
        }
    }

    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// Edges that are between two colors would only be rough.
    pub fn is_smooth(&self) -> bool {
        self.screen.is_smooth()
    }

    #[inline(always)]
    fn step(&self, value: u8, order: u8) -> u8 {
        let (low, part) = self.steps[value as usize];
        self.values[low as usize + usize::from(part > order)]
    }

    /// Put some pixels of a picture into another one of the same size. Returns those that have changed there.
    pub fn show(&self, from: &Pixmap, to: &mut Pixmap, part: IRect) -> IRect {
        let part = part.intersect(&from.rect()).intersect(&to.rect());
        let mut changed = IRect::EMPTY;
        // Most pixels are like the one before.
        let (mut last, mut mixed) = (None, Mixed::default());
        for y in part.y0..part.y1 {
            let order = &ORDER[y as usize % 16];
            let source = &from.row(y as u32)[part.x0 as usize..part.x1 as usize];
            let row = &mut to.row_mut(y as u32)[part.x0 as usize..part.x1 as usize];
            for ((old, new), x) in row.iter_mut().zip(source).zip(part.x0..) {
                let order = order[x as usize % 16];
                let [b, g, r, _] = new.to_le_bytes();
                let shown = match self.screen {
                    Screen::Mono | Screen::Gray(_) => {
                        if last != Some(*new) {
                            last = Some(*new);
                            mixed.gray = gray(r, g, b);
                        }
                        let v = u32::from(self.step(mixed.gray, order));
                        0xff00_0000 | v << 16 | v << 8 | v
                    }
                    Screen::Color(_) => {
                        // The pattern of each is somewhere else, so that grays aren't made of black and white.
                        let parts = [(b, order), (g, (order ^ 0x55).min(254)), (r, order)];
                        let [b, g, r] = parts.map(|(v, order)| self.step(v, order));
                        u32::from_le_bytes([b, g, r, 0xff])
                    }
                    Screen::Inks => {
                        if last != Some(*new) {
                            last = Some(*new);
                            mixed = inks([r, g, b]);
                        }
                        match order {
                            o if o < mixed.ends.0 => mixed.inks[0],
                            o if o < mixed.ends.1 => mixed.inks[1],
                            _ => mixed.inks[2],
                        }
                    }
                };
                if *old != shown {
                    *old = shown;
                    changed = changed.union(&IRect::new(x, y, x + 1, y + 1));
                }
            }
        }
        changed
    }
}

pub(crate) fn gray(r: u8, g: u8, b: u8) -> u8 {
    if r == g && g == b {
        return r;
    }
    let light = |v: u8| from_srgb(f32::from(v) / 255.0);
    let sum = 0.2126 * light(r) + 0.7152 * light(g) + 0.0722 * light(b);
    (to_srgb(sum) * 255.0).round() as u8
}

/// What a color becomes
#[derive(Clone, Copy, Default)]
pub(crate) struct Mixed {
    gray: u8,
    /// Up to three inks, and where the second and third begin
    pub inks: [u32; 3],
    ends: (u8, u8),
}

impl Mixed {
    /// So much of 255 is the first one.
    pub fn of(ink: u32, part: u8, other: u32) -> Self {
        Self {
            gray: 0,
            inks: [ink, other, other],
            ends: (part, part),
        }
    }
}

/// Less than this between the channels is a gray, which would have red or green dots otherwise.
pub(crate) const LEAST_COLOR: u8 = 24;

/// The up to three inks that together come closest to a color, looking for one after the other
fn inks(color: [u8; 3]) -> Mixed {
    const PARTS: i32 = 16;
    let [r, g, b] = color;
    if let Some(mixed) = known(u32::from_le_bytes([b, g, r, 0xff])) {
        return mixed;
    }
    let (least, most) = (color.iter().min(), color.iter().max());
    let is_gray = most.zip(least).is_some_and(|(a, b)| a - b < LEAST_COLOR);
    let inks = if is_gray { 2 } else { INKS.len() };
    let color = color.map(|v| from_srgb(f32::from(v) / 255.0));
    let goal = Vec3::from(color);
    // Steps of dark colors are easier to see.
    let seen = |c: Vec3| c.map(|v| v.max(0.0).sqrt());
    let mut counts = [0; INKS.len()];
    let mut sum = Vec3::ZERO;
    for used in 0..PARTS {
        let kinds = counts.iter().filter(|c| **c > 0).count();
        let after = |ink: usize| (sum + Vec3::from(INKS[ink].1)) / (used + 1) as f32;
        let error = |ink: &usize| (seen(after(*ink)) - seen(goal)).length_squared();
        let can = (0..inks).filter(|i| kinds < 3 || counts[*i] > 0);
        let best = can
            .min_by(|a, b| error(a).total_cmp(&error(b)))
            .unwrap_or(0);
        counts[best] += 1;
        sum += Vec3::from(INKS[best].1);
    }
    let mut mixed = Mixed::default();
    let used = (0..INKS.len()).filter(|i| counts[*i] > 0);
    let mut end = 0;
    for (place, ink) in used.enumerate() {
        end += counts[ink] * 256 / PARTS;
        mixed.inks[place] = INKS[ink].0;
        let end = end.min(255) as u8;
        match place {
            0 => mixed.ends = (end, end),
            1 => mixed.ends.1 = end,
            _ => {}
        }
        // What is left over belongs to the last one.
        for rest in &mut mixed.inks[place..] {
            *rest = INKS[ink].0;
        }
    }
    mixed
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::UVec2;

    fn shown(screen: Screen, color: u32) -> Pixmap {
        let size = UVec2::splat(64);
        let from = Pixmap::from_pixels(size, vec![color; 64 * 64]);
        let mut to = Pixmap::new(size);
        let changed = Paper::new(screen).show(&from, &mut to, from.rect());
        assert_eq!(changed, from.rect());
        let again = Paper::new(screen).show(&from, &mut to, from.rect());
        assert!(again.is_empty(), "it is the same picture");
        to
    }

    fn mean(image: &Pixmap) -> Vec3 {
        let light = image
            .pixels
            .iter()
            .map(|p| crate::color::decode(*p).truncate());
        light.sum::<Vec3>() / image.pixels.len() as f32
    }

    #[test]
    fn grays_are_as_bright_as_before() {
        for screen in [
            Screen::Mono,
            Screen::Gray(4),
            Screen::Gray(16),
            Screen::Color(16),
        ] {
            for v in [60_u32, 128, 188, 220] {
                let color = 0xff00_0000 | v << 16 | v << 8 | v;
                let goal = from_srgb(v as f32 / 255.0);
                let all = mean(&shown(screen, color));
                assert!((all.x - goal).abs() < 0.04, "{screen:?} {v}: {all} {goal}");
            }
        }
    }

    #[test]
    fn only_colors_that_there_are() {
        let all = |image: Pixmap| {
            let mut all = image.pixels;
            all.sort_unstable();
            all.dedup();
            all
        };
        assert_eq!(
            all(shown(Screen::Mono, 0xff80_a030)),
            [0xff00_0000, 0xffff_ffff]
        );
        assert_eq!(all(shown(Screen::Mono, 0xfffa_fafa)), [0xffff_ffff]);
        for pixel in all(shown(Screen::Gray(4), 0xff80_a030)) {
            assert!([0, 85, 170, 255].contains(&(pixel & 0xff)), "{pixel:x}");
        }
        let inks = INKS.map(|i| i.0);
        for color in [0xff80_a030, 0xff00_40c0, 0xffff_8000, 0xff90_9090] {
            let used = all(shown(Screen::Inks, color));
            assert!(used.len() <= 3 && used.iter().all(|p| inks.contains(p)));
        }
        assert_eq!(all(shown(Screen::Inks, 0xffff_ffff)), [0xffff_ffff]);
        let gray = all(shown(Screen::Inks, 0xff71_717a));
        assert_eq!(gray, [0xff00_0000, 0xffff_ffff]);
        let orange = all(shown(Screen::Inks, 0xffff_8000));
        assert!(orange.contains(&0xffff_0000) && orange.contains(&0xffff_ff00));
    }
}
