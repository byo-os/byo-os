//! What is different from the last time.

use std::collections::HashMap;

use glam::IVec2;

use crate::behind::seen_in;
use crate::item::{Item, Look};
use crate::region::{IRect, Region};

/// What has to be done to a picture so that it is right again
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    /// First, fill these pixels with those that are this far away: `to` has what was at `to - by`.
    pub shift: Option<(Region, IVec2)>,
    /// Then draw these.
    pub damage: Region,
}

/// With more parts, it takes longer to draw than it saves.
const MOST_PARTS: usize = 12;

/// It isn't worth it to copy less than this.
const LEAST_COPIED: i64 = 2048;

/// Find out what differs in a picture with these pixels.
pub fn changes(old: &[Item], new: &[Item], all: IRect) -> Change {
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
    let mut add = |rect: IRect| damage.add(rect.intersect(&all));
    for item in new {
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
        if !is_same {
            if let Some(at) = before {
                add(old[at].bounds());
            }
            add(item.bounds());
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
    for (item, _) in old.iter().zip(&is_gone).filter(|(_, gone)| **gone) {
        add(item.bounds());
    }
    let by = votes
        .into_iter()
        .max_by_key(|(by, area)| (*area, by.x, by.y));
    let shift = by.and_then(|(by, _)| {
        let right = still_right((old, &places), new, &pairs, &is_gone, all, by);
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
    Change { shift, damage }
}

/// The pixels that are what the old picture has `by` away from them, which can be found out without looking at it: going
/// from the front to the back, what has moved by that is the same there, and so is what has only one color.
fn still_right(
    (old, places): (&[Item], &HashMap<(u64, u32), usize>),
    new: &[Item],
    pairs: &[Option<(usize, IVec2)>],
    is_gone: &[bool],
    all: IRect,
    by: IVec2,
) -> Region {
    let mut right = Region::default();
    // Nothing in front of these is different.
    let mut open = Open::new(all.intersect(&all.shifted(by)));
    // What is gone can have been in front of everything.
    for (item, _) in old.iter().zip(is_gone).filter(|(_, gone)| **gone) {
        open.remove(&item.bounds().shifted(by));
    }
    for (item, pair) in new.iter().zip(pairs).rev() {
        if open.parts.is_empty() {
            break;
        }
        if matches!(item.look, Look::Capture(_)) {
            continue;
        }
        let here = item.bounds();
        let Some((before, moved)) = pair else {
            open.remove(&here);
            // It may have been something else, or somewhere else in the order.
            if let Some(before) = places.get(&item.key) {
                open.remove(&old[*before].bounds().shifted(by));
            }
            continue;
        };
        item.news.iter().for_each(|part| open.remove(part));
        let before = &old[*before];
        let there = before.bounds().shifted(by);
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
            let mut apart = Region::from(here);
            apart.add(there);
            apart.remove(&both);
            apart.rects().iter().for_each(|part| open.remove(part));
        } else {
            open.remove(&here);
            open.remove(&there);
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
    const MOST_WRONG: usize = 24;

    fn new(all: IRect) -> Self {
        Self {
            parts: Region::from(all),
            wrong: Region::default(),
        }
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
