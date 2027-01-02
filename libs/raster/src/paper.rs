//! Pictures for screens that have only a few colors, such as e-ink.
//!
//! What is between two colors becomes a pattern of both. It is always the same one at the same place, so a pixel only
//! changes if what is drawn there does: on e-ink, each change takes time and leaves a trace.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex};

use glam::{IVec2, Vec3, Vec4};

use crate::color::{decode, encode, from_srgb, to_srgb};
use crate::ink::Inks;
use crate::order::{self, Dither};
use crate::palette::{self, Nearest, Palette};
use crate::photo::Photo;
use crate::pixmap::Pixmap;
use crate::region::{IRect, Region};
use crate::tidy::{even, is_other_hue, mixes};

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
    /// As many bits for red, green and blue, such as 5, 6 and 5
    Bits(u8, u8, u8),
    /// Only these, such as black, white and red
    Inks(Inks),
    /// 256 of all colors, most of which are always the same, see [`Palette`]
    Indexed,
}

impl Screen {
    /// Whether it has enough colors for smooth edges
    pub fn is_smooth(&self) -> bool {
        match *self {
            Screen::Mono | Screen::Inks(_) => false,
            Screen::Gray(count) | Screen::Color(count) => count >= 8,
            Screen::Bits(r, g, b) => r.min(g).min(b) >= 2 && r + g + b >= 8,
            Screen::Indexed => true,
        }
    }

    /// A gray in the middle that it really has, so that nothing has to be dots for it
    pub fn gray(&self) -> Option<u32> {
        const MIDDLE: u32 = 0xff80_8080;
        match self {
            Screen::Mono => None,
            Screen::Inks(inks) => {
                let mut all = inks.all().iter().map(|ink| ink.color);
                all.find(|color| *color == MIDDLE)
            }
            // The next one of theirs is close enough.
            Screen::Gray(count) | Screen::Color(count) => (*count > 2).then_some(MIDDLE),
            Screen::Bits(r, g, b) => (r.min(g).min(b) > &1).then_some(MIDDLE),
            Screen::Indexed => Some(MIDDLE),
        }
    }
}

/// The values of a channel
#[derive(Debug)]
pub(crate) struct Ladder {
    /// As numbers of sRGB
    pub values: Vec<u8>,
    /// For each value, the step below it, and how much of the next one there is, up to 255
    steps: Vec<(u8, u8)>,
    /// Which values are patterns that look even
    is_even: Vec<bool>,
}

/// Inks can't make a color if all that they can is further away than that, as light.
const UNREACHED: f32 = 0.02;
/// What is nearly a color that the screen has becomes that, or there would be a few lonely dots in it.
const CLOSE: (f32, f32) = (0.03, 0.07);

fn light_of(v: u8) -> f32 {
    from_srgb(f32::from(v) / 255.0)
}

impl Ladder {
    fn new(count: u8) -> Self {
        let count = count.clamp(2, 64);
        let value = |i: u8| (u32::from(i) * 255 * 2 / u32::from(count - 1)).div_ceil(2) as u8;
        let values: Vec<u8> = (0..count).map(value).collect();
        let steps = (0..=255_u8).map(|v| {
            let next = values.iter().position(|step| *step > v);
            let Some(next) = next else {
                return (count - 2, 255);
            };
            let (low, high) = (light_of(values[next - 1]), light_of(values[next]));
            let part = (light_of(v) - low) / (high - low);
            let part = match part {
                p if p < CLOSE.0 => 0.0,
                p if p > 1.0 - CLOSE.1 => 1.0,
                p => p,
            };
            (next as u8 - 1, (part * 255.0) as u8)
        });
        let mut steps: Vec<(u8, u8)> = steps.collect();
        let mut is_even = vec![false; 256];
        values.iter().for_each(|v| is_even[usize::from(*v)] = true);
        // Those of `tidy.rs` are exactly that, without a few dots more or less.
        for (low, pair) in values.windows(2).enumerate() {
            let (from, to) = (light_of(pair[0]), light_of(pair[1]));
            for part in even(values.len()).iter().filter(|p| (1..16).contains(*p)) {
                let value = to_srgb(from + (to - from) * f32::from(*part) / 16.0);
                let value = (value * 255.0).round() as usize;
                steps[value] = (low as u8, part * 16);
                is_even[value] = true;
            }
        }
        Self {
            values,
            steps,
            is_even,
        }
    }

    #[inline(always)]
    fn step(&self, value: u8, order: u8) -> u8 {
        let (low, part) = self.steps[value as usize];
        self.values[low as usize + usize::from(part > order)]
    }

    /// The one that is closest as light
    #[inline(always)]
    pub(crate) fn nearest(&self, value: u8) -> u8 {
        self.step(value, 127)
    }
}

/// Makes pictures with the colors of a screen
#[derive(Debug)]
pub struct Paper {
    pub(crate) screen: Screen,
    /// For red, green and blue. Grays only need the first one.
    pub(crate) ladders: [Ladder; 3],
    /// For grays on a screen with 256 colors
    pub(crate) grays: Ladder,
    /// What each ink is, and what it looks like as light
    pub(crate) inks: Vec<(u32, Vec3)>,
    /// Parts of two inks, by the color that they give
    pub(crate) mixes: HashMap<u32, Mixed>,
    pub(crate) near: Option<Nearest>,
    palette: Option<Palette>,
    /// The last mixes of inks that were looked for, each at a place that depends on its color. It is
    /// somewhere else, as everything here would have to be read again for each pixel if a part of it could change.
    last: Box<Mutex<Vec<(u32, Mixed)>>>,
}

/// A part of a picture in which colors are mixed in another way. Later ones are in front of earlier ones.
#[derive(Clone, Debug)]
pub struct Area {
    pub rect: IRect,
    pub dither: Dither,
    /// Where the first dot of the pattern is, which moves with what is scrolled
    pub by: IVec2,
    /// A photo that is there, where nothing else is in front of it
    pub photo: Option<Arc<Photo>>,
}

impl Area {
    /// What is outside of all others
    const NONE: Self = Self {
        rect: IRect::EMPTY,
        dither: Dither::Even,
        by: IVec2::ZERO,
        photo: None,
    };

    /// Whether the same colors become the same dots in both, if this one is `by` away from the other one
    fn is_like(&self, old: &Self, by: IVec2) -> bool {
        let side = order::side(self.dither);
        let away = self.by - old.by - by;
        self.dither == old.dither
            && away.x % side == 0
            && away.y % side == 0
            && match (&self.photo, &old.photo) {
                (Some(new), Some(old)) => new.is_like(old, by),
                (None, None) => true,
                _ => false,
            }
    }
}

/// The part of `to` in which all dots are those that were `by` away from there, if the colors are. Later areas are in front.
pub fn still_dotted(old: &[Area], new: &[Area], to: &Region, by: IVec2) -> Region {
    /// With more, it takes longer to find out than to make the dots again.
    const MOST_PARTS: usize = 64;
    let mut right = Region::default();
    let behind = [(Area::NONE, None)];
    let all = |areas: &[Area], by: IVec2| -> Vec<(Area, Option<IRect>)> {
        let areas = areas.iter().rev();
        let areas = areas.map(|a| (a.clone(), Some(a.rect.shifted(by))));
        areas.chain(behind.clone()).collect()
    };
    let (new, old) = (all(new, IVec2::ZERO), all(old, by));
    let mut open = to.clone();
    for (area, rect) in &new {
        let mut here = open.clone();
        if let Some(rect) = rect {
            here = open.cut(rect);
            open.remove(rect);
        }
        for (before, rect) in &old {
            if here.is_empty() {
                break;
            }
            let mut both = here.clone();
            if let Some(rect) = rect {
                both = here.cut(rect);
                here.remove(rect);
            }
            if area.is_like(before, by) {
                right.add_all(&both);
            }
        }
        if open.is_empty() || open.rects().len() + right.rects().len() > MOST_PARTS {
            break;
        }
    }
    right
}

/// How the color of the last pixel is made, as most are like the one before
#[derive(Clone, Copy)]
enum Made {
    /// Of two grays
    Gray(u8),
    /// Each channel by itself
    Channels([u8; 3]),
    Mixed(Mixed),
}

impl Paper {
    pub fn new(screen: Screen) -> Self {
        let counts = match screen {
            Screen::Mono | Screen::Inks(_) => [2; 3],
            Screen::Gray(count) | Screen::Color(count) => [count; 3],
            Screen::Bits(r, g, b) => [r, g, b].map(|bits| 1 << bits.clamp(1, 6)),
            Screen::Indexed => palette::CUBE,
        };
        let inks: Vec<(u32, Vec3)> = match &screen {
            Screen::Inks(inks) => {
                let all = inks.all().iter();
                all.map(|ink| (ink.color, decode(ink.seen).truncate()))
                    .collect()
            }
            _ => Vec::new(),
        };
        let near = match &screen {
            Screen::Inks(inks) => Some(Nearest::new(inks.all().iter().map(|ink| ink.seen))),
            _ => None,
        };
        Self {
            screen,
            ladders: counts.map(Ladder::new),
            grays: Ladder::new(palette::GRAYS),
            mixes: mixes(&inks),
            inks,
            near,
            palette: (screen == Screen::Indexed).then(Palette::default),
            last: Box::default(),
        }
    }

    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// The colors of a screen with 256 of them
    pub fn palette(&self) -> Option<&Palette> {
        self.palette.as_ref()
    }

    pub fn palette_mut(&mut self) -> Option<&mut Palette> {
        self.palette.as_mut()
    }

    /// All colors that there are, in the order of their numbers, if a palette could have them: at most 256
    pub fn colors(&self) -> Vec<u32> {
        let gray = |v: &u8| (u32::from(*v) * 0x01_0101) | 0xff00_0000;
        match self.screen {
            Screen::Mono | Screen::Gray(_) => self.ladders[0].values.iter().map(gray).collect(),
            Screen::Inks(_) => self.inks.iter().map(|(ink, _)| *ink).collect(),
            Screen::Indexed => (self.palette.iter().flat_map(Palette::colors)).collect(),
            Screen::Color(_) | Screen::Bits(..) => Vec::new(),
        }
    }

    /// The number of a color of the screen, as it has to be in its memory, for [`Layout::write`](crate::Layout::write)
    pub fn value(&self, color: u32) -> u32 {
        let [b, g, r, _] = color.to_le_bytes();
        let step = |ladder: &Ladder, v: u8| {
            let values = ladder.values.iter().position(|step| *step == v);
            values.unwrap_or(0) as u32
        };
        match self.screen {
            Screen::Mono | Screen::Gray(_) => step(&self.ladders[0], g),
            Screen::Color(count) => {
                let bits = (usize::BITS - usize::from(count.max(2) - 1).leading_zeros()) as u8;
                let [r, g, b] = [r, g, b].map(|v| step(&self.ladders[0], v));
                (r << bits | g) << bits | b
            }
            Screen::Bits(r, g, b) => crate::pack::bits(color, (r, g, b)),
            Screen::Inks(_) => {
                let at = self.inks.iter().position(|(ink, _)| *ink == color);
                at.unwrap_or(0) as u32
            }
            Screen::Indexed => (self.palette.as_ref()).map_or(0, |p| u32::from(p.index(color))),
        }
    }

    /// Edges that are between two colors would only be rough.
    pub fn is_smooth(&self) -> bool {
        self.screen.is_smooth()
    }

    /// How many steps there are between black and white
    pub(crate) fn count(&self) -> usize {
        let counts = self.ladders.iter().map(|l| l.values.len());
        counts.min().unwrap_or(2)
    }

    /// Put some pixels of a picture into another one of the same size. Returns those that have changed there.
    pub fn show(&self, from: &Pixmap, to: &mut Pixmap, part: IRect, areas: &[Area]) -> IRect {
        let part = part.intersect(&from.rect()).intersect(&to.rect());
        let mut changed = IRect::EMPTY;
        if part.is_empty() {
            return changed;
        }
        let here: Vec<&Area> = areas.iter().filter(|a| a.rect.touches(&part)).collect();
        // Between these rows, the same areas are next to each other.
        let mut ends = vec![part.y0, part.y1];
        ends.extend(here.iter().flat_map(|a| [a.rect.y0, a.rect.y1]));
        ends.retain(|y| (part.y0..=part.y1).contains(y));
        ends.sort_unstable();
        ends.dedup();
        for rows in ends.windows(2) {
            for (columns, area) in spans(&here, rows[0], part.x0..part.x1) {
                let band = IRect::new(columns.start, rows[0], columns.end, rows[1]);
                changed = changed.union(&self.band(from, to, band, area));
            }
        }
        changed
    }

    fn band(&self, from: &Pixmap, to: &mut Pixmap, band: IRect, area: Option<&Area>) -> IRect {
        let (dither, by) = area.map_or((Dither::Even, IVec2::ZERO), |a| (a.dither, a.by));
        let photo = area.and_then(|a| a.photo.as_deref());
        let mut changed = IRect::EMPTY;
        // Most are like the one before.
        let (mut last, mut made) = (None, Made::Gray(0));
        let mut tile = Vec::new();
        for y in band.y0..band.y1 {
            let order = order::row(dither, y - by.y);
            // Where its first pixel is in the order
            let begin = (band.x0 - by.x).rem_euclid(order.len() as i32) as usize;
            let columns = band.x0 as usize..band.x1 as usize;
            let source = &from.row(y as u32)[columns.clone()];
            let row = &mut to.row_mut(y as u32)[columns.clone()];
            let own = photo.and_then(|p| p.row(y, band.x0..band.x1));
            // The first and last one that are others
            let mut ends: Option<(i32, i32)> = None;
            let mut note = |from: usize, to: usize| {
                let (from, to) = (band.x0 + from as i32, band.x0 + to as i32);
                ends = Some((ends.map_or(from, |e| e.0), to));
            };
            // What the last color is in this row, with all dots of the order
            let mut is_tile = false;
            let mut start = 0;
            // Each block ends where the order begins again.
            while start < source.len() {
                let first = (begin + start) % order.len();
                let end = (start + order.len() - first).min(source.len());
                let (new, old) = (&source[start..end], &mut row[start..end]);
                if own.is_none() && new.iter().fold(0, |all, p| all | (p ^ new[0])) == 0 {
                    if last != Some(new[0]) {
                        (last, is_tile) = (Some(new[0]), false);
                        made = self.made(new[0], dither);
                    }
                    if !is_tile {
                        is_tile = true;
                        tile.clear();
                        tile.extend(order.iter().map(|order| self.pixel(made, *order)));
                    }
                    let shown = &tile[first..first + new.len()];
                    if old != shown {
                        old.copy_from_slice(shown);
                        note(start, end);
                    }
                    start = end;
                    continue;
                }
                let order = &order[first..first + new.len()];
                for (i, ((old, new), order)) in old.iter_mut().zip(new).zip(order).enumerate() {
                    let i = start + i;
                    let shown = match own {
                        Some((pixels, shown)) if pixels[i] == *new => shown[i],
                        _ => {
                            if last != Some(*new) {
                                (last, is_tile) = (Some(*new), false);
                                made = self.made(*new, dither);
                            }
                            self.pixel(made, *order)
                        }
                    };
                    if *old != shown {
                        *old = shown;
                        note(i, i + 1);
                    }
                }
                start = end;
            }
            if let Some((x0, x1)) = ends {
                changed = changed.union(&IRect::new(x0, y, x1, y + 1));
            }
        }
        changed
    }

    #[inline(always)]
    fn pixel(&self, made: Made, order: u8) -> u32 {
        match made {
            Made::Gray(v) => {
                let grays = match self.screen {
                    Screen::Indexed => &self.grays,
                    _ => &self.ladders[0],
                };
                0xff00_0000 | (u32::from(grays.step(v, order)) * 0x01_0101)
            }
            Made::Channels([r, g, b]) => {
                // The pattern of each is somewhere else, so that grays aren't made of black and white.
                let other = (order ^ 0x55).min(254);
                let [red, green, blue] = &self.ladders;
                let (r, g, b) = (
                    red.step(r, order),
                    green.step(g, other),
                    blue.step(b, order),
                );
                u32::from_le_bytes([b, g, r, 0xff])
            }
            Made::Mixed(mixed) => match order {
                o if o < mixed.ends.0 => mixed.inks[0],
                o if o < mixed.ends.1 => mixed.inks[1],
                _ => mixed.inks[2],
            },
        }
    }

    #[inline(always)]
    fn made(&self, pixel: u32, dither: Dither) -> Made {
        let [b, g, r, _] = pixel.to_le_bytes();
        match self.screen {
            Screen::Mono | Screen::Gray(_) => Made::Gray(gray(r, g, b)),
            Screen::Color(_) | Screen::Bits(..) => Made::Channels([r, g, b]),
            Screen::Inks(_) => Made::Mixed(self.mixed([r, g, b])),
            Screen::Indexed => self.indexed(pixel | 0xff00_0000, dither),
        }
    }

    #[inline(never)]
    fn indexed(&self, pixel: u32, dither: Dither) -> Made {
        let Some(palette) = &self.palette else {
            return Made::Gray(0);
        };
        let only = |color: u32| Made::Mixed(Mixed::of(color, 255, color));
        if palette.has(pixel) {
            return only(pixel);
        }
        let [b, g, r, _] = pixel.to_le_bytes();
        if dither == Dither::Even {
            // Something with one color, which was given one with a pattern before
            let is_even = |ladder: &Ladder, v: u8| ladder.is_even[usize::from(v)];
            let [red, green, blue] = &self.ladders;
            if r == g && g == b && is_even(&self.grays, r) {
                return Made::Gray(r);
            }
            if is_even(red, r) && is_even(green, g) && is_even(blue, b) {
                return Made::Channels([r, g, b]);
            }
            return only(palette.nearest(pixel));
        }
        // The closest color, and the one on the other side
        let first = palette.nearest(pixel);
        let goal = decode(pixel).truncate();
        let light = |c: u32| decode(c).truncate();
        let own = light(first);
        let away = goal - own;
        for by in [1.0, 2.0, 4.0] {
            let beyond = (goal + away * by).clamp(Vec3::ZERO, Vec3::ONE);
            let second = palette.nearest(encode(beyond.extend(1.0)));
            if second == first {
                continue;
            }
            let line = light(second) - own;
            let part = (away.dot(line) / line.length_squared().max(1e-9)).clamp(0.0, 1.0);
            return Made::Mixed(Mixed::of(second, (part * 255.0) as u8, first));
        }
        only(first)
    }

    /// The up to three inks that together come closest to a color. If that has another hue, it is a gray instead.
    #[inline(never)]
    fn mixed(&self, color: [u8; 3]) -> Mixed {
        let [r, g, b] = color;
        let pixel = u32::from_le_bytes([b, g, r, 0xff]);
        if let Some(mixed) = self.known(pixel) {
            return mixed;
        }
        const COUNT: usize = 1 << 13;
        // Similar colors, which are often in the same picture, get different places.
        let place = (pixel.wrapping_mul(0x9e37_79b1) >> 19) as usize;
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((known, mixed)) = last.get(place)
            && *known == pixel
        {
            return *mixed;
        }
        let (mut mixed, light) = self.look_for(color, false);
        if is_other_hue(pixel, encode(light.extend(1.0))) {
            mixed = self.look_for(color, true).0;
        }
        last.resize(COUNT, (0, Mixed::default()));
        last[place] = (pixel, mixed);
        mixed
    }

    /// The light of a color, or of the closest one that these inks can make if they can't make that one. Also whether only gray
    /// inks are for it: one such as orange can be closer to a gray than black and white, but nothing would make up for it.
    pub(crate) fn reachable(&self, pixel: u32) -> (Vec3, bool) {
        let goal = decode(pixel).truncate();
        if !matches!(self.screen, Screen::Inks(_)) {
            return (goal, false);
        }
        let [b, g, r, _] = pixel.to_le_bytes();
        let (mut mixed, mut light) = self.look_for([r, g, b], false);
        if is_other_hue(pixel, encode(light.extend(1.0))) {
            (mixed, light) = self.look_for([r, g, b], true);
        }
        let light = match self.can_make(goal) {
            true => goal,
            false => light,
        };
        let has_grays = self.inks.iter().filter(|i| is_gray_ink(i.0)).count() > 1;
        (
            light,
            has_grays && mixed.inks.iter().all(|ink| is_gray_ink(*ink)),
        )
    }

    /// Whether some mix of any of the inks is this color. Goes towards it from ink to ink, as far as each of them helps.
    fn can_make(&self, goal: Vec3) -> bool {
        const STEPS: usize = 64;
        let inks = || self.inks.iter().map(|ink| ink.1);
        let mut at = inks().next().unwrap_or_default();
        for _ in 0..STEPS {
            let left = goal - at;
            if left.length() < UNREACHED {
                return true;
            }
            let best = inks().max_by(|a, b| left.dot(*a).total_cmp(&left.dot(*b)));
            let way = best.unwrap_or_default() - at;
            let part = left.dot(way) / way.length_squared().max(1e-9);
            if part <= 0.0 {
                return false;
            }
            at += way * part.min(1.0);
        }
        false
    }

    /// Looks for one ink after the other. Also returns what they look like together.
    fn look_for(&self, color: [u8; 3], is_gray: bool) -> (Mixed, Vec3) {
        const PARTS: i32 = 16;
        let (least, most) = (color.iter().min(), color.iter().max());
        let is_gray = is_gray || most.zip(least).is_some_and(|(a, b)| a - b < LEAST_COLOR);
        let is_gray = is_gray && self.inks.iter().filter(|i| is_gray_ink(i.0)).count() > 1;
        // Steps of dark colors are easier to see.
        let seen = |c: Vec3| Vec3::from_array(c.to_array().map(|v| v.max(0.0).sqrt()));
        let goal = seen(Vec3::from(color.map(light_of)));
        let mut counts = [0; 16];
        let mut sum = Vec3::ZERO;
        for used in 0..PARTS {
            let kinds = counts.iter().filter(|c| **c > 0).count();
            let after = |ink: usize| (sum + self.inks[ink].1) / (used + 1) as f32;
            let error = |ink: &usize| (seen(after(*ink)) - goal).length_squared();
            let can = (0..self.inks.len())
                .filter(|i| kinds < 3 || counts[*i] > 0)
                .filter(|i| !is_gray || is_gray_ink(self.inks[*i].0));
            let best = can
                .min_by(|a, b| error(a).total_cmp(&error(b)))
                .unwrap_or(0);
            counts[best] += 1;
            sum += self.inks[best].1;
        }
        let mut mixed = Mixed::default();
        let used = (0..self.inks.len()).filter(|i| counts[*i] > 0);
        let mut end = 0;
        for (place, ink) in used.enumerate() {
            end += counts[ink] * 256 / PARTS;
            mixed.inks[place] = self.inks[ink].0;
            let end = end.min(255) as u8;
            match place {
                0 => mixed.ends = (end, end),
                1 => mixed.ends.1 = end,
                _ => {}
            }
            // What is left over belongs to the last one.
            for rest in &mut mixed.inks[place..] {
                *rest = self.inks[ink].0;
            }
        }
        (mixed, sum / PARTS as f32)
    }

    /// The same with only black, white and grays
    pub(crate) fn nearest_gray(&self, pixel: u32) -> (u32, Vec3) {
        let grays = self.inks.iter().filter(|ink| is_gray_ink(ink.0));
        let best = grays.min_by_key(|ink| palette::away(ink.0, pixel));
        best.copied().unwrap_or_else(|| self.nearest(pixel))
    }

    /// The closest color that the screen has, and what it looks like as light
    #[inline(always)]
    pub(crate) fn nearest(&self, pixel: u32) -> (u32, Vec3) {
        let [b, g, r, _] = pixel.to_le_bytes();
        let color = match self.screen {
            Screen::Mono | Screen::Gray(_) => {
                (u32::from(self.ladders[0].nearest(g)) * 0x01_0101) | 0xff00_0000
            }
            Screen::Color(_) | Screen::Bits(..) => {
                let [red, green, blue] = &self.ladders;
                let all = [blue.nearest(b), green.nearest(g), red.nearest(r), 0xff];
                u32::from_le_bytes(all)
            }
            Screen::Inks(_) => {
                let at = self.near.as_ref().map_or(0, |near| near.of(pixel));
                return self.inks[at];
            }
            Screen::Indexed => (self.palette.as_ref()).map_or(pixel, |p| p.nearest(pixel)),
        };
        (color, decode(color).truncate())
    }
}

/// Which areas there are in a row, from the left to the right
fn spans<'a>(
    areas: &[&'a Area],
    y: i32,
    columns: Range<i32>,
) -> Vec<(Range<i32>, Option<&'a Area>)> {
    let here = areas.iter().filter(|a| (a.rect.y0..a.rect.y1).contains(&y));
    let here: Vec<&&Area> = here.collect();
    let mut ends = vec![columns.start, columns.end];
    ends.extend(here.iter().flat_map(|a| [a.rect.x0, a.rect.x1]));
    ends.retain(|x| (columns.start..=columns.end).contains(x));
    ends.sort_unstable();
    ends.dedup();
    let top = |x: i32| {
        let mut all = here.iter().rev();
        all.find(|a| (a.rect.x0..a.rect.x1).contains(&x))
            .map(|a| **a)
    };
    ends.windows(2).map(|x| (x[0]..x[1], top(x[0]))).collect()
}

pub(crate) fn is_gray_ink(color: u32) -> bool {
    let [b, g, r, _] = color.to_le_bytes();
    r == g && g == b
}

pub(crate) fn gray(r: u8, g: u8, b: u8) -> u8 {
    if r == g && g == b {
        return r;
    }
    let light = crate::color::Light::get();
    let color = light.decode(u32::from_le_bytes([b, g, r, 0xff]));
    let sum = color.dot(Vec4::new(0.2126, 0.7152, 0.0722, 0.0));
    light.encode(Vec4::splat(sum)) as u8
}

/// What a color becomes
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Mixed {
    /// Up to three inks, and where the second and third begin
    pub inks: [u32; 3],
    ends: (u8, u8),
}

impl Mixed {
    /// So much of 255 is the first one.
    pub fn of(ink: u32, part: u8, other: u32) -> Self {
        Self {
            inks: [ink, other, other],
            ends: (part, part),
        }
    }
}

/// Less than this between the channels is a gray, which would have red or green dots otherwise.
pub(crate) const LEAST_COLOR: u8 = 24;

#[cfg(test)]
mod tests {
    use super::*;
    use glam::UVec2;

    fn shown(screen: Screen, color: u32) -> Pixmap {
        let size = UVec2::splat(64);
        let from = Pixmap::from_pixels(size, vec![color; 64 * 64]);
        let mut to = Pixmap::new(size);
        let changed = Paper::new(screen).show(&from, &mut to, from.rect(), &[]);
        assert_eq!(changed, from.rect());
        let again = Paper::new(screen).show(&from, &mut to, from.rect(), &[]);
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
            Screen::Bits(5, 6, 5),
            Screen::Bits(3, 3, 2),
            Screen::Indexed,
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
        let screen = Screen::Inks(Inks::six());
        let inks: Vec<u32> = Inks::six().all().iter().map(|i| i.color).collect();
        for color in [0xff80_a030, 0xff00_40c0, 0xffff_8000, 0xff90_9090] {
            let used = all(shown(screen, color));
            assert!(used.len() <= 3 && used.iter().all(|p| inks.contains(p)));
        }
        assert_eq!(all(shown(screen, 0xffff_ffff)), [0xffff_ffff]);
        let gray = all(shown(screen, 0xff71_717a));
        assert_eq!(gray, [0xff00_0000, 0xffff_ffff]);
        let orange = all(shown(screen, 0xffff_8000));
        assert!(orange.contains(&0xffff_0000) && orange.contains(&0xffff_ff00));
    }
}
