//! What has moved up or down, such as while someone scrolls. Only where it is now is sent then, not what it is.

use std::collections::HashMap;

use crate::bytes::{Broken, Put, Reader};
use crate::cache::hash;
use crate::{Area, Grid, TILE};

/// Fewer rows aren't worth it.
const LEAST_ROWS: usize = 16;

/// Where something is now, and how much further up or down that is than before
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Move {
    pub to: Area,
    pub down: i32,
}

/// What has the pixels of the screen, row by row
#[derive(Clone, Copy)]
pub struct Rows<'a> {
    pub pixels: &'a [u32],
    pub width: usize,
}

impl<'a> Rows<'a> {
    fn part(&self, y: usize, (left, right): (usize, usize)) -> &'a [u32] {
        let start = y * self.width;
        &self.pixels[start + left..start + right]
    }
}

/// A column of tiles in which something has changed: its sides, and its first and last rows
struct Strip {
    sides: (usize, usize),
    rows: (usize, usize),
}

impl Strip {
    fn hashes(&self, of: Rows) -> Vec<u64> {
        let rows = self.rows.0..self.rows.1;
        rows.map(|y| hash(of.part(y, self.sides))).collect()
    }
}

/// How far each row that there is only once has moved
fn count(old: &[u64], new: &[u64], votes: &mut HashMap<i32, usize>) {
    let mut places: HashMap<u64, Option<usize>> = HashMap::new();
    for (y, hash) in old.iter().enumerate() {
        let place = places.entry(*hash);
        place.and_modify(|p| *p = None).or_insert(Some(y));
    }
    for (y, hash) in new.iter().enumerate() {
        if let Some(Some(before)) = places.get(hash) {
            *votes.entry(y as i32 - *before as i32).or_default() += 1;
        }
    }
}

/// Find what has moved, for all that has moved as far as most of it. `is_new` says in which tiles something has changed.
pub fn find(old: Rows, new: Rows, grid: Grid, is_new: impl Fn(usize) -> bool) -> Vec<Move> {
    let strip = |column: usize| {
        let mut rows = (0..grid.rows()).filter(|r| is_new(r * grid.columns() + column));
        let first = rows.next()?;
        // A single tile is sent faster than this finds out something.
        let last = rows.last()?;
        let left = column * TILE;
        Some(Strip {
            sides: (left, (left + TILE).min(grid.width)),
            rows: (first * TILE, ((last + 1) * TILE).min(grid.height)),
        })
    };
    let strips: Vec<Strip> = (0..grid.columns()).filter_map(strip).collect();
    let hashes: Vec<_> = strips
        .iter()
        .map(|s| (s.hashes(old), s.hashes(new)))
        .collect();
    let mut votes = HashMap::new();
    for (old, new) in &hashes {
        count(old, new, &mut votes);
    }
    // What didn't move at all has no part in this.
    votes.remove(&0);
    let best = votes
        .into_iter()
        .max_by_key(|(down, count)| (*count, -down.abs()));
    let Some((down, _)) = best.filter(|(_, count)| *count >= LEAST_ROWS) else {
        return Vec::new();
    };
    let mut moves: Vec<Move> = Vec::new();
    for (strip, (old_hashes, new_hashes)) in strips.iter().zip(&hashes) {
        for (top, bottom) in runs(strip, (old, old_hashes), (new, new_hashes), down) {
            let (left, right) = strip.sides;
            let to = Area::new(left, top, right - left, bottom - top);
            // The one next to it often is a part of the same thing.
            let is_next = |m: &Move| {
                m.to.x + m.to.width == left && (m.to.y, m.to.height) == (to.y, to.height)
            };
            match moves.iter().rposition(is_next) {
                Some(other) => moves[other].to.width += to.width,
                None => moves.push(Move { to, down }),
            }
        }
    }
    // Nothing may be overwritten before it was read.
    moves.sort_by_key(|m| m.to.y);
    if down > 0 {
        moves.reverse();
    }
    moves
}

/// The rows of a strip that were `down` rows further up before
fn runs(
    strip: &Strip,
    (old, old_hashes): (Rows, &[u64]),
    (new, new_hashes): (Rows, &[u64]),
    down: i32,
) -> Vec<(usize, usize)> {
    let (first, last) = strip.rows;
    let is_moved = |y: usize| {
        let i = y - first;
        let before = usize::try_from(i as i64 - i64::from(down)).ok();
        let before = before.filter(|b| old_hashes.get(*b) == Some(&new_hashes[i]));
        before.is_some_and(|b| new.part(y, strip.sides) == old.part(first + b, strip.sides))
    };
    let mut runs = Vec::new();
    let mut start = None;
    for y in first..=last {
        let is_moved = y < last && is_moved(y);
        match (start, is_moved) {
            (None, true) => start = Some(y),
            (Some(from), false) => {
                start = None;
                // What is there already doesn't have to move, such as if all of it is empty.
                let is_other = |y: &usize| new_hashes[y - first] != old_hashes[y - first];
                if (from..y).filter(is_other).count() >= LEAST_ROWS / 2 && y - from >= LEAST_ROWS {
                    runs.push((from, y));
                }
            }
            _ => {}
        }
    }
    runs
}

/// Do it. The place has to be in the picture, and so has where it comes from.
pub fn apply(pixels: &mut [u32], width: usize, one: &Move) {
    let Area {
        x,
        y,
        width: count,
        height,
    } = one.to;
    let mut row = |i: usize| {
        let to = (y + i) * width + x;
        let from = (y as i64 + i as i64 - i64::from(one.down)) as usize * width + x;
        pixels.copy_within(from..from + count, to);
    };
    if one.down > 0 {
        (0..height).rev().for_each(&mut row);
    } else {
        (0..height).for_each(&mut row);
    }
}

pub fn write(moves: &[Move], out: &mut Vec<u8>) {
    out.put_small(moves.len() as u32);
    for one in moves {
        for side in [one.to.x, one.to.y, one.to.width, one.to.height] {
            out.put_u16(side as u16);
        }
        out.put_u16(one.down as i16 as u16);
    }
}

/// Only those that are possible, and no more pixels than two such pictures have
pub fn read(reader: &mut Reader, grid: Grid) -> Result<Vec<Move>, Broken> {
    let count = reader.small()?;
    let mut left = grid.width * grid.height * 2;
    let mut moves = Vec::new();
    for _ in 0..count {
        let mut side = || reader.u16().map(usize::from);
        let to = Area::new(side()?, side()?, side()?, side()?);
        let down = i32::from(reader.u16()? as i16);
        let from = to.y as i64 - i64::from(down);
        let is_inside = to.within(grid.width, grid.height) == to
            && from >= 0
            && from as usize + to.height <= grid.height;
        if to.is_empty() || !is_inside {
            return Err(Broken("something moves where nothing is"));
        }
        left = left
            .checked_sub(to.width * to.height)
            .ok_or(Broken("too much moves"))?;
        moves.push(Move { to, down });
    }
    Ok(moves)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (usize, usize) = (200, 300);

    /// Lines of text between a header and a footer that stay
    fn page(scrolled: usize) -> Vec<u32> {
        let (width, height) = SIZE;
        let pixel = |i: usize| {
            let (x, y) = (i % width, i / width);
            match y {
                0..40 | 280.. => (y as u32) << 8,
                _ => ((x * 31 + (y + scrolled) * 7919) % 65_521) as u32,
            }
        };
        (0..width * height).map(pixel).collect()
    }

    fn moves(old: &[u32], new: &[u32]) -> Vec<Move> {
        let (width, height) = SIZE;
        let rows = |pixels| Rows { pixels, width };
        find(rows(old), rows(new), Grid { width, height }, |_| true)
    }

    #[test]
    fn up_and_down() {
        for (before, after) in [(0, 30), (30, 0), (5, 100)] {
            let (old, new) = (page(before), page(after));
            let moves = moves(&old, &new);
            let down = before as i32 - after as i32;
            assert_eq!(moves.len(), 1, "{moves:?}");
            assert_eq!((moves[0].down, moves[0].to.width), (down, SIZE.0));
            let mut pixels = old.clone();
            moves.iter().for_each(|m| apply(&mut pixels, SIZE.0, m));
            let wrong = pixels.iter().zip(&new).filter(|(a, b)| a != b).count();
            assert_eq!(wrong, SIZE.0 * down.unsigned_abs() as usize);

            let mut data = Vec::new();
            write(&moves, &mut data);
            let grid = Grid {
                width: SIZE.0,
                height: SIZE.1,
            };
            assert_eq!(read(&mut Reader::new(&data), grid), Ok(moves));
        }
    }

    #[test]
    fn nothing_moves() {
        let old = page(0);
        assert!(moves(&old, &old).is_empty());
        // One color looks the same everywhere.
        assert!(moves(&vec![1; old.len()], &vec![2; old.len()]).is_empty());
    }

    #[test]
    fn nothing_outside() {
        let grid = Grid {
            width: 100,
            height: 100,
        };
        let is_fine = |x, y, width, height, down| {
            let to = Area::new(x, y, width, height);
            let mut data = Vec::new();
            write(&[Move { to, down }], &mut data);
            read(&mut Reader::new(&data), grid).is_ok()
        };
        assert!(is_fine(0, 10, 100, 90, 10) && is_fine(0, 0, 100, 90, -10));
        assert!(!is_fine(0, 10, 100, 90, 11) && !is_fine(0, 0, 100, 90, -11));
        assert!(!is_fine(1, 0, 100, 1, 0) && !is_fine(0, 0, 0, 1, 0));
        // It would take forever.
        let to = Area::new(0, 0, 100, 100);
        let mut data = Vec::new();
        write(&[Move { to, down: 0 }; 3], &mut data);
        assert!(read(&mut Reader::new(&data), grid).is_err());
    }
}
