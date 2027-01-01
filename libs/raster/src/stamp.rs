//! Shadows and edges that were calculated once, so that something that moves, or that other things move behind, only has to
//! be put there again. They are much more work than anything else, and hardly ever change.

use std::ops::Range;
use std::sync::{Arc, Mutex};

use glam::{IVec2, Vec2, Vec4, vec2};

use crate::item::{Item, Look};
use crate::shape::Shade;

/// All of them together may have so many colors, which are 32 MB.
const MOST: usize = 2 << 20;
/// More than this in one of them wouldn't leave enough for the others.
const MOST_IN_ONE: usize = MOST / 4;
/// So many are known, with those that were only seen once.
const MOST_KNOWN: usize = 256;

/// A row of colors, of which there is only one in the middle
#[derive(Debug, Default)]
pub(crate) struct Row {
    pub left: Vec<Vec4>,
    /// Where the middle is
    pub same: Range<i32>,
    pub between: Vec4,
    pub right: Vec<Vec4>,
}

/// Calculate the part of a row in `x`. The place of the item in its first pixel is `part`. All places are from that pixel,
/// so they are exactly the same wherever it is.
pub(crate) fn row<S: Shade>(
    shade: &S,
    part: Vec2,
    middle: f32,
    x: Range<i32>,
    color: impl Fn(Vec2) -> Vec4,
    row: &mut Row,
) {
    let same = shade.same_along(middle);
    let first = ((same.start + part.x - 0.5).max(-1e8).ceil() as i32).clamp(x.start, x.end);
    let last = ((same.end + part.x - 0.5).min(1e8).floor() as i32 + 1).clamp(first, x.end);
    let place = |x: i32| vec2(x as f32 + 0.5 - part.x, middle);
    row.left.clear();
    row.left.extend((x.start..first).map(|x| color(place(x))));
    row.right.clear();
    row.right.extend((last..x.end).map(|x| color(place(x))));
    row.between = match first < last {
        true => color(vec2((same.start + same.end) / 2.0, middle)),
        false => Vec4::ZERO,
    };
    row.same = first..last;
}

/// The middle of a row, and whether others are the same. What is nearly the same is always taken from the same place, or
/// there would be faint traces where only a part is drawn again.
pub(crate) fn middle(down: &Range<f32>, y: i32, part: Vec2) -> (f32, bool) {
    let middle = y as f32 + 0.5 - part.y;
    match down.start < middle && middle < down.end {
        true => ((down.start + down.end) / 2.0, true),
        false => (middle, false),
    }
}

/// All of something, from the pixel that it begins in
#[derive(Debug)]
pub(crate) struct Stamp {
    /// Its first row and column
    at: IVec2,
    rows: Vec<Row>,
    /// These are all the same, and there is only one for them.
    same: Range<i32>,
}

impl Stamp {
    fn new<S: Shade>(shade: &S, part: Vec2, (min, max): (Vec2, Vec2)) -> Option<Self> {
        let at = (min + part).floor().as_ivec2();
        let end = (max + part).ceil().as_ivec2();
        let down = shade.same_down();
        let mut rows = Vec::new();
        let (mut same, mut count) = (0..0, 0);
        for y in at.y..end.y {
            let (middle, is_same) = middle(&down, y, part);
            if is_same && !same.is_empty() {
                same.end = y + 1;
                continue;
            }
            if is_same {
                same = y..y + 1;
            }
            let mut new = Row::default();
            row(shade, part, middle, at.x..end.x, |p| shade.at(p), &mut new);
            count += new.left.len() + new.right.len() + 1;
            if count > MOST_IN_ONE {
                return None;
            }
            rows.push(new);
        }
        Some(Self { at, rows, same })
    }

    fn count(&self) -> usize {
        let rows = self.rows.iter();
        rows.map(|r| r.left.len() + r.right.len() + 1).sum()
    }

    /// A part of a row: the colors at the left, where there is only one, which one, and the colors at the right
    pub fn row(&self, y: i32, x: Range<i32>) -> Option<(&[Vec4], Range<i32>, Vec4, &[Vec4])> {
        let index = match y {
            y if y < self.same.start || self.same.is_empty() => y - self.at.y,
            y if y < self.same.end => self.same.start - self.at.y,
            y => y - self.at.y - (self.same.end - self.same.start - 1),
        };
        let row = self.rows.get(usize::try_from(index).ok()?)?;
        let end = row.same.end + row.right.len() as i32;
        if x.start < self.at.x || x.end > end || x.is_empty() {
            return None;
        }
        let same = row.same.start.clamp(x.start, x.end)..row.same.end.clamp(x.start, x.end);
        let left =
            (x.start.min(same.start) - self.at.x) as usize..(same.start - self.at.x) as usize;
        let left = row.left.get(left).unwrap_or_default();
        let from = |x: i32| (x - row.same.end).max(0) as usize;
        let right = row
            .right
            .get(from(same.end)..from(x.end))
            .unwrap_or_default();
        Some((left, same, row.between, right))
    }
}

struct Known {
    look: Look,
    part: Vec2,
    /// When it was used last
    used: u64,
    /// `None` within if it would be too large
    stamp: Option<Option<Arc<Stamp>>>,
}

#[derive(Default)]
struct Stamps {
    known: Vec<Known>,
    time: u64,
}

static STAMPS: Mutex<Stamps> = Mutex::new(Stamps {
    known: Vec::new(),
    time: 0,
});

/// What is there for an item. Something is only kept once it is there for the second time, as what changes with each frame
/// never would be used.
pub(crate) fn stamp(item: &Item) -> Option<Arc<Stamp>> {
    if !item.is_plain() || !matches!(item.look, Look::Shadow(_) | Look::Relief(_)) {
        return None;
    }
    let at = item.place.translation;
    let part = at - at.floor();
    let mut all = STAMPS.lock().ok()?;
    all.time += 1;
    let time = all.time;
    let mut known = all.known.iter_mut();
    let Some(known) = known.find(|k| k.part == part && k.look == item.look) else {
        if all.known.len() >= MOST_KNOWN {
            all.forget();
        }
        all.known.push(Known {
            look: item.look.clone(),
            part,
            used: time,
            stamp: None,
        });
        return None;
    };
    known.used = time;
    if let Some(stamp) = &known.stamp {
        return stamp.clone();
    }
    let new = match &item.look {
        Look::Shadow(l) => Stamp::new(l, part, item.area()),
        Look::Relief(l) => Stamp::new(&**l, part, item.area()),
        _ => None,
    };
    let new = new.map(Arc::new);
    known.stamp = Some(new.clone());
    while all.count() > MOST {
        all.forget();
    }
    new
}

impl Stamps {
    fn count(&self) -> usize {
        let stamps = self.known.iter().filter_map(|k| k.stamp.as_ref()?.as_ref());
        stamps.map(|s| s.count()).sum()
    }

    /// Without what nobody has used for the longest time
    fn forget(&mut self) {
        let oldest = self.known.iter().enumerate().min_by_key(|(_, k)| k.used);
        if let Some((at, _)) = oldest {
            self.known.swap_remove(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Clip, IRect, Options, Pixmap, Region, Relief, RoundBox, Shadow, Surfaces, paint};
    use glam::{Affine2, UVec2};

    #[test]
    fn what_is_kept_looks_the_same() {
        let size = UVec2::new(120, 90);
        let shape = RoundBox {
            min: Vec2::ZERO,
            max: vec2(70.3, 50.0),
            corners: crate::Corners::all(9.0),
        };
        let shadow = Shadow {
            shape,
            blur: 3.7,
            color: Vec4::new(0.0, 0.1, 0.3, 0.6),
        };
        let relief = Relief {
            shape,
            color: Vec4::new(0.4, 0.5, 0.6, 0.9),
            height: 3.0,
            edge: 4.0,
            bubble: 1.0,
            ..Relief::default()
        };
        for look in [Look::Shadow(shadow), Look::Relief(Box::new(relief).into())] {
            let mut pictures = Vec::new();
            for _ in 0..3 {
                let at = Affine2::from_translation(vec2(21.25, 18.5));
                let item = Item::new((7, 1), at, Clip::all(), look.clone());
                let mut to = Pixmap::new(size);
                let all = Region::from(IRect::new(3, 5, 110, 88));
                let options = Options::default();
                paint(&[item], &all, &mut to, &mut Surfaces::default(), &options);
                pictures.push(to);
            }
            assert!(
                pictures[0]
                    .pixels
                    .iter()
                    .any(|p| *p != pictures[0].pixels[0])
            );
            assert!(pictures[0] == pictures[1] && pictures[1] == pictures[2]);
        }
    }
}
