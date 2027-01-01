//! What is different from the last time.

use std::collections::HashMap;

use glam::IVec2;

use crate::behind::seen_in;
use crate::item::{Item, Look};
use crate::region::{IRect, Region};

/// What has to be done to a picture so that it is right again
#[derive(Clone, Debug, Default)]
pub struct Change {
    /// First, fill these pixels with those that are this far away: `to` has what was at `to - by`.
    pub shift: Option<(Region, IVec2)>,
    /// Then invert what these do, with [`flip`](crate::flip), which also removes those that were there before. Nothing below
    /// them has to be drawn again for that.
    pub flips: Vec<Item>,
    /// Then draw these.
    pub damage: Region,
}

/// With more parts, it takes longer to draw than it saves.
const MOST_PARTS: usize = 12;

/// It isn't worth it to copy less than this.
const LEAST_COPIED: i64 = 2048;

/// Find out what differs in a picture with these pixels. `is_smooth` is as in [`Options`](crate::Options).
pub fn changes(old: &[Item], new: &[Item], all: IRect, is_smooth: bool) -> Change {
    let places: HashMap<(u64, u32), usize> = old
        .iter()
        .enumerate()
        .map(|(i, item)| (item.key, i))
        .collect();
    let mut damage = Region::default();
    let mut is_gone = vec![true; old.len()];
    // For each new one: which one it was, unless its order or what it looks like is another one, and how far it has moved
    let mut pairs: Vec<Option<(usize, IVec2)>> = Vec::with_capacity(new.len());
    let mut votes: HashMap<IVec2, i64> = HashMap::new();
    let mut last = 0;
    // Those that only have to be drawn again: in the old or the new ones, and where there
    let mut flips: Vec<(&[Item], usize)> = Vec::new();
    let mut add = |rect: IRect| damage.add(rect.intersect(&all));
    for (i, item) in new.iter().enumerate() {
        let before = places.get(&item.key).copied();
        let moved = before.filter(|at| *at >= last).and_then(|at| {
            let by = item.moved(&old[at])?;
            Some((at, by))
        });
        let is_same = before.is_some_and(|at| at >= last && old[at] == *item);
        if let Some(at) = before {
            is_gone[at] = false;
            last = last.max(at);
        }
        // Without smooth edges, all becomes black or white, and then nobody knows what it was.
        let can_flip = |item: &Item| is_smooth && item.is_undone_twice();
        if !is_same && can_flip(item) && before.is_none_or(|at| can_flip(&old[at])) {
            flips.extend(before.map(|at| (old, at)));
            flips.push((new, i));
        } else if !is_same {
            if let Some(at) = before {
                old[at].drawn().rects().iter().for_each(|r| add(*r));
            }
            item.drawn().rects().iter().for_each(|r| add(*r));
            if let Some((_, by)) = moved
                && by != IVec2::ZERO
            {
                *votes.entry(by).or_default() += item.bounds().area().max(1);
            }
        } else {
            item.news
                .iter()
                .for_each(|r| add(r.intersect(&item.bounds())));
        }
        pairs.push(match is_same {
            true => before.map(|at| (at, IVec2::ZERO)),
            false => moved,
        });
    }
    for (i, item) in old.iter().enumerate().filter(|(i, _)| is_gone[*i]) {
        match is_smooth && item.is_undone_twice() {
            true => flips.push((old, i)),
            false => item.drawn().rects().iter().for_each(|r| add(*r)),
        }
    }
    let has_moved = !votes.is_empty();
    for (items, i) in &flips {
        for part in items[*i].drawn().rects() {
            if has_moved {
                add(*part);
                continue;
            }
            // It was drawn before these, and they can't be taken away for that.
            for above in &items[i + 1..] {
                if !(is_smooth && above.is_undone_twice()) && above.bounds().touches(part) {
                    add(above.bounds().intersect(part));
                }
            }
        }
    }
    let flips = match has_moved {
        true => Vec::new(),
        false => flips.iter().map(|(items, i)| items[*i].clone()).collect(),
    };
    let by = votes
        .into_iter()
        .max_by_key(|(by, area)| (*area, by.x, by.y));
    let shift = by.and_then(|(by, _)| {
        let right = still_right((old, &places), new, &pairs, &is_gone, &damage, all, by);
        let mut to = Region::default();
        for part in damage.rects() {
            to.add_all(&right.cut(part));
        }
        (to.area() >= LEAST_COPIED).then_some((to, by))
    });
    if let Some((to, _)) = &shift {
        damage.remove_all(to);
    }
    damage.simplify(MOST_PARTS);
    Change {
        shift,
        flips,
        damage,
    }
}

/// The pixels that are what the old picture has `by` away from them, which can be found out without looking at it: going
/// from the front to the back, what has moved by that is the same there, and so is what has only one color.
fn still_right(
    (old, places): (&[Item], &HashMap<(u64, u32), usize>),
    new: &[Item],
    pairs: &[Option<(usize, IVec2)>],
    is_gone: &[bool],
    damage: &Region,
    all: IRect,
    by: IVec2,
) -> Region {
    let mut right = Region::default();
    // Nothing in front of these is different. What isn't damaged stays as it is, so nobody has to know that.
    let mut open = Open::new(damage.cut(&all.intersect(&all.shifted(by))));
    // What is gone can have been in front of everything.
    for (item, _) in old.iter().zip(is_gone).filter(|(_, gone)| **gone) {
        open.remove_all(&item.drawn().shifted(by));
    }
    for (item, pair) in new.iter().zip(pairs).rev() {
        if open.parts.is_empty() {
            break;
        }
        if matches!(item.look, Look::Capture(_)) {
            continue;
        }
        let Some((before, moved)) = pair else {
            open.remove_all(&item.drawn());
            // It may have been something else, or somewhere else in the order.
            if let Some(before) = places.get(&item.key) {
                open.remove_all(&old[*before].drawn().shifted(by));
            }
            continue;
        };
        item.news.iter().for_each(|part| open.remove(part));
        let before = &old[*before];
        let covers = Region::from_all(item.covers());
        let covered = Region::from_all(before.covers()).shifted(by);
        let is_even = item.is_even() && item.look == before.look;
        if *moved == by || is_even {
            // The same in both, so nothing behind it matters there
            for a in covers.rects() {
                for b in covered.rects() {
                    let part = a.intersect(b);
                    if open.parts.touches(&part) {
                        right.add_all(&open.parts.cut(&part));
                        open.parts.remove(&part);
                    }
                }
            }
        }
        if *moved == by {
            // It is seen here but not there, or the other way around, as it is cut off somewhere else.
            let both = item.uncut().intersect(&before.uncut().shifted(by));
            let mut apart = item.drawn();
            apart.add_all(&before.drawn().shifted(by));
            apart.remove(&both);
            open.remove_all(&apart);
        } else {
            // A border around a list isn't in front of what is in it.
            open.remove_all(&item.drawn());
            open.remove_all(&before.drawn().shifted(by));
            // What is around glass is only right if that is drawn again, too.
            if let Some(around) = seen_in(item, new) {
                open.remove(&around);
            }
        }
    }
    // There is nothing but the color behind everything.
    right.add_all(&open.parts);
    right
}

/// Pixels that may still be right
struct Open {
    parts: Region,
    /// Those that aren't
    wrong: Region,
}

impl Open {
    /// This is only to save time, so it may not take much itself.
    const MOST_WRONG: usize = 64;

    fn new(parts: Region) -> Self {
        Self {
            parts,
            wrong: Region::default(),
        }
    }

    fn remove_all(&mut self, all: &Region) {
        all.rects().iter().for_each(|rect| self.remove(rect));
    }

    fn remove(&mut self, rect: &IRect) {
        if !self.parts.touches(rect) {
            return;
        }
        self.parts.remove(rect);
        self.wrong.add(*rect);
        if self.wrong.rects().len() > Self::MOST_WRONG {
            // Small things that are next to each other, such as labels, become one, with what is between them.
            self.wrong.simplify(Self::MOST_WRONG / 2);
            self.parts.remove_all(&self.wrong);
        }
    }
}

impl Region {
    fn from_all(rects: Vec<IRect>) -> Self {
        let mut new = Self::default();
        rects.into_iter().for_each(|r| new.add(r));
        new
    }
}
