//! What has moved, such as while someone scrolls or pans. Only where it is now is sent then, not what it is.

use std::collections::HashMap;

use crate::bytes::{Broken, Put, Reader};
use crate::cache::hash;
use crate::{Area, Grid, TILE, cut_out, put_into};

/// Fewer rows or columns aren't worth it.
const LEAST: usize = 16;

/// How many different ways there can be in one frame, such as for two lists that scroll
const MOST_WAYS: usize = 4;

/// How many places a frame can say. Nobody needs as many.
const MOST_MOVES: u32 = 4096;

/// Where something is now, and how much further down and to the right that is than before
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Move {
    pub to: Area,
    pub right: i32,
    pub down: i32,
}

impl Move {
    /// Where it was, if that is in the picture
    fn from(&self, grid: Grid) -> Option<Area> {
        let side = |to: usize, by: i32| usize::try_from(to as i64 - i64::from(by)).ok();
        let from = Area {
            x: side(self.to.x, self.right)?,
            y: side(self.to.y, self.down)?,
            ..self.to
        };
        is_inside(from, grid).then_some(from)
    }
}

fn is_inside(area: Area, grid: Grid) -> bool {
    !area.is_empty() && area.within(grid.width, grid.height) == area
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

    fn is_same(&self, area: Area, other: Rows, from: Area) -> bool {
        (0..area.height).all(|i| {
            let a = self.part(area.y + i, (area.x, area.x + area.width));
            a == other.part(from.y + i, (from.x, from.x + from.width))
        })
    }
}

/// Which tiles this is about
pub struct Tiles<A, B, C> {
    /// Something has changed there.
    pub is_new: A,
    /// Both sides have the same there, so it can come from there.
    pub is_known: B,
    /// It can go there.
    pub is_free: C,
}

/// One row or column of tiles in which something has changed. All of this is the same for both, so `first` and `last` are its
/// first and last rows, or columns.
struct Strip {
    /// Its other two sides
    sides: (usize, usize),
    first: usize,
    last: usize,
    old: Vec<u64>,
    new: Vec<u64>,
    /// What has found its place already
    is_done: Vec<bool>,
}

fn columns(old: Rows, new: Rows, grid: Grid, is_new: impl Fn(usize) -> bool) -> Vec<Strip> {
    let strip = |column: usize| {
        let mut rows = (0..grid.rows()).filter(|r| is_new(r * grid.columns() + column));
        let first = rows.next()?;
        // A single tile is sent faster than this finds out something.
        let last = rows.last()?;
        let left = column * TILE;
        let sides = (left, (left + TILE).min(grid.width));
        let (first, last) = (first * TILE, ((last + 1) * TILE).min(grid.height));
        let hashes =
            |of: Rows| -> Vec<u64> { (first..last).map(|y| hash(of.part(y, sides))).collect() };
        Some(Strip {
            sides,
            first,
            last,
            old: hashes(old),
            new: hashes(new),
            is_done: vec![false; last - first],
        })
    };
    (0..grid.columns()).filter_map(strip).collect()
}

fn rows(old: Rows, new: Rows, grid: Grid, is_new: impl Fn(usize) -> bool) -> Vec<Strip> {
    let strip = |row: usize| {
        let mut columns = (0..grid.columns()).filter(|c| is_new(row * grid.columns() + c));
        let first = columns.next()?;
        let last = columns.last()?;
        let top = row * TILE;
        let sides = (top, (top + TILE).min(grid.height));
        let (first, last) = (first * TILE, ((last + 1) * TILE).min(grid.width));
        let hashes = |of: Rows| -> Vec<u64> {
            // Row by row, as memory is read faster like that
            let mut all = vec![1_u64; last - first];
            for y in sides.0..sides.1 {
                for (hash, pixel) in all.iter_mut().zip(of.part(y, (first, last))) {
                    *hash = (hash.rotate_left(29) ^ u64::from(*pixel))
                        .wrapping_mul(0x9e37_79b9_7f4a_7c15);
                }
            }
            all
        };
        Some(Strip {
            sides,
            first,
            last,
            old: hashes(old),
            new: hashes(new),
            is_done: vec![false; last - first],
        })
    };
    (0..grid.rows()).filter_map(strip).collect()
}

/// How far each row that there is only once has moved
fn count(strip: &Strip, votes: &mut HashMap<i32, usize>) {
    let mut places: HashMap<u64, Option<usize>> = HashMap::new();
    for (y, hash) in strip.old.iter().enumerate() {
        let place = places.entry(*hash);
        place.and_modify(|p| *p = None).or_insert(Some(y));
    }
    for (y, hash) in strip.new.iter().enumerate() {
        if let Some(Some(before)) = places.get(hash) {
            *votes.entry(y as i32 - *before as i32).or_default() += 1;
        }
    }
}

/// The ways that most of it has moved, longest first
fn ways(strips: &[Strip]) -> Vec<i32> {
    let mut votes = HashMap::new();
    for strip in strips {
        count(strip, &mut votes);
    }
    // What didn't move at all has no part in this.
    votes.remove(&0);
    let mut votes: Vec<(i32, usize)> = votes.into_iter().filter(|v| v.1 >= LEAST).collect();
    votes.sort_by_key(|(by, count)| (std::cmp::Reverse(*count), by.abs(), *by));
    votes.iter().map(|v| v.0).collect()
}

/// Find what has moved. What can be found up or down isn't looked for at the sides.
pub fn find(
    old: Rows,
    new: Rows,
    grid: Grid,
    tiles: Tiles<impl Fn(usize) -> bool, impl Fn(usize) -> bool, impl Fn(usize) -> bool>,
) -> Vec<Move> {
    let mut moves = Vec::new();
    for is_down in [true, false] {
        let mut strips = match is_down {
            true => columns(old, new, grid, &tiles.is_new),
            false => rows(old, new, grid, &tiles.is_new),
        };
        for by in ways(&strips).into_iter().take(MOST_WAYS) {
            for strip in &mut strips {
                for (start, end) in runs(strip, by) {
                    let (side, length) = (strip.sides.0, strip.sides.1 - strip.sides.0);
                    let one = match is_down {
                        true => Move {
                            to: Area::new(side, start, length, end - start),
                            right: 0,
                            down: by,
                        },
                        false => Move {
                            to: Area::new(start, side, end - start, length),
                            right: by,
                            down: 0,
                        },
                    };
                    let Some(from) = one.from(grid) else { continue };
                    let is_right = grid.tiles(from).all(&tiles.is_known)
                        && grid.tiles(one.to).all(&tiles.is_free)
                        && new.is_same(one.to, old, from);
                    if is_right {
                        let done = start - strip.first..end - strip.first;
                        strip.is_done[done].fill(true);
                        add(&mut moves, one, is_down);
                    }
                }
            }
        }
        if !moves.is_empty() {
            break;
        }
    }
    moves
}

/// The one next to it often is a part of the same thing.
fn add(moves: &mut Vec<Move>, one: Move, is_down: bool) {
    let to = one.to;
    for other in moves.iter_mut().rev() {
        if (other.right, other.down) != (one.right, one.down) {
            continue;
        }
        let m = &mut other.to;
        if is_down && m.x + m.width == to.x && (m.y, m.height) == (to.y, to.height) {
            m.width += to.width;
            return;
        }
        if !is_down && m.y + m.height == to.y && (m.x, m.width) == (to.x, to.width) {
            m.height += to.height;
            return;
        }
    }
    moves.push(one);
}

/// What of a strip was `by` rows further up before, and isn't there already
fn runs(strip: &Strip, by: i32) -> Vec<(usize, usize)> {
    let is_moved = |i: usize| {
        let before = usize::try_from(i as i64 - i64::from(by)).ok();
        let before = before.and_then(|b| strip.old.get(b));
        !strip.is_done[i] && before == Some(&strip.new[i])
    };
    let mut runs = Vec::new();
    let mut start = None;
    for i in 0..=strip.last - strip.first {
        let is_moved = i < strip.new.len() && is_moved(i);
        match (start, is_moved) {
            (None, true) => start = Some(i),
            (Some(from), false) => {
                start = None;
                // What is there already doesn't have to move, such as if all of it is empty.
                let is_other = |i: &usize| strip.new[*i] != strip.old[*i];
                if (from..i).filter(is_other).count() >= LEAST / 2 && i - from >= LEAST {
                    runs.push((strip.first + from, strip.first + i));
                }
            }
            _ => {}
        }
    }
    runs
}

/// Do it. All is read before anything is written, so it doesn't matter if they are in each other's way. They have to come from
/// [`find`] or [`read`].
pub fn apply(pixels: &mut [u32], grid: Grid, moves: &[Move]) {
    let from = |one: &Move| Some((one.to, cut_out(pixels, grid.width, one.from(grid)?)));
    let parts: Vec<(Area, Vec<u32>)> = moves.iter().filter_map(from).collect();
    for (to, part) in parts {
        put_into(pixels, grid.width, to, &part);
    }
}

pub fn write(moves: &[Move], out: &mut Vec<u8>) {
    out.put_small(moves.len() as u32);
    for one in moves {
        for side in [one.to.x, one.to.y, one.to.width, one.to.height] {
            out.put_u16(side as u16);
        }
        out.put_u16(one.right as i16 as u16);
        out.put_u16(one.down as i16 as u16);
    }
}

/// Only those that are possible, and no more pixels than such a picture has
pub fn read(reader: &mut Reader, grid: Grid) -> Result<Vec<Move>, Broken> {
    let count = reader.small()?;
    if count > MOST_MOVES {
        return Err(Broken("too much moves"));
    }
    let mut left = grid.width * grid.height;
    let mut moves = Vec::new();
    for _ in 0..count {
        let mut side = || reader.u16().map(usize::from);
        let to = Area::new(side()?, side()?, side()?, side()?);
        let mut by = || reader.u16().map(|by| i32::from(by as i16));
        let (right, down) = (by()?, by()?);
        let one = Move { to, right, down };
        if !is_inside(to, grid) || one.from(grid).is_none() {
            return Err(Broken("something moves where nothing is"));
        }
        left = left
            .checked_sub(to.width * to.height)
            .ok_or(Broken("too much moves"))?;
        moves.push(one);
    }
    Ok(moves)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (usize, usize) = (200, 300);
    const GRID: Grid = Grid {
        width: SIZE.0,
        height: SIZE.1,
    };

    fn letter(x: usize, y: usize) -> u32 {
        ((x * 31 + y * 7919) % 65_521) as u32
    }

    fn draw(color: impl Fn(usize, usize) -> u32) -> Vec<u32> {
        let pixels = 0..SIZE.0 * SIZE.1;
        pixels.map(|i| color(i % SIZE.0, i / SIZE.0)).collect()
    }

    /// Lines of text between a header and a footer that stay
    fn page(scrolled: usize) -> Vec<u32> {
        draw(|x, y| match y {
            0..40 | 280.. => (y as u32) << 8,
            _ => letter(x, y + scrolled),
        })
    }

    fn rows_of(pixels: &[u32]) -> Rows<'_> {
        Rows {
            pixels,
            width: SIZE.0,
        }
    }

    fn moves(old: &[u32], new: &[u32]) -> Vec<Move> {
        let tiles = Tiles {
            is_new: |_| true,
            is_known: |_| true,
            is_free: |_| true,
        };
        find(rows_of(old), rows_of(new), GRID, tiles)
    }

    /// How many pixels are wrong after everything has moved
    fn wrong(old: &[u32], new: &[u32], moves: &[Move]) -> usize {
        let mut data = Vec::new();
        write(moves, &mut data);
        let moves = read(&mut Reader::new(&data), GRID).unwrap();
        let mut pixels = old.to_vec();
        apply(&mut pixels, GRID, &moves);
        pixels.iter().zip(new).filter(|(a, b)| a != b).count()
    }

    #[test]
    fn up_and_down() {
        for (before, after) in [(0, 30), (30, 0), (5, 100)] {
            let (old, new) = (page(before), page(after));
            let moves = moves(&old, &new);
            let down = before as i32 - after as i32;
            assert_eq!(moves.len(), 1, "{moves:?}");
            assert_eq!((moves[0].down, moves[0].to.width), (down, SIZE.0));
            let wrong = wrong(&old, &new, &moves);
            assert_eq!(wrong, SIZE.0 * down.unsigned_abs() as usize);
        }
    }

    #[test]
    fn to_the_sides() {
        let page = |by: usize| draw(|x, y| letter(x + by, y * 3));
        let (old, new) = (page(0), page(20));
        let moves = moves(&old, &new);
        assert_eq!(moves.len(), 1, "{moves:?}");
        assert_eq!((moves[0].right, moves[0].to.height), (-20, SIZE.1));
        assert_eq!(wrong(&old, &new, &moves), 20 * SIZE.1);
    }

    #[test]
    fn two_that_scroll_by_themselves() {
        let page = |left: usize, right: usize| {
            draw(|x, y| match x {
                0..128 => letter(x, y + left),
                _ => letter(x, y + right) + 1,
            })
        };
        let (old, new) = (page(50, 0), page(30, 40));
        let moves = moves(&old, &new);
        assert_eq!(moves.len(), 2, "{moves:?}");
        assert_eq!(wrong(&old, &new, &moves), 128 * 20 + 72 * 40);
    }

    #[test]
    fn two_that_swap_places() {
        let page = |first: usize, second: usize| {
            draw(|x, y| match y {
                0..128 => letter(x, y) + first as u32 * 100_000,
                128..256 => letter(x, y - 128) + second as u32 * 100_000,
                _ => 0,
            })
        };
        let (old, new) = (page(1, 2), page(2, 1));
        let moves = moves(&old, &new);
        assert_eq!(moves.len(), 2, "{moves:?}");
        assert_eq!(wrong(&old, &new, &moves), 0);
    }

    #[test]
    fn nothing_moves() {
        let old = page(0);
        assert!(moves(&old, &old).is_empty());
        // One color looks the same everywhere.
        assert!(moves(&vec![1; old.len()], &vec![2; old.len()]).is_empty());
    }

    #[test]
    fn only_from_what_is_known() {
        let (old, new) = (page(0), page(30));
        let tiles = Tiles {
            is_new: |_| true,
            is_known: |i| i % 4 != 1,
            is_free: |i| i % 4 != 2,
        };
        let moves = find(rows_of(&old), rows_of(&new), GRID, tiles);
        assert!(!moves.is_empty());
        for one in &moves {
            assert!(GRID.tiles(one.from(GRID).unwrap()).all(|i| i % 4 != 1));
            assert!(GRID.tiles(one.to).all(|i| i % 4 != 2));
        }
    }

    #[test]
    fn nothing_outside() {
        let grid = Grid {
            width: 100,
            height: 100,
        };
        let is_fine = |x, y, width, height, (right, down)| {
            let to = Area::new(x, y, width, height);
            let mut data = Vec::new();
            write(&[Move { to, right, down }], &mut data);
            read(&mut Reader::new(&data), grid).is_ok()
        };
        assert!(is_fine(0, 10, 100, 90, (0, 10)) && is_fine(0, 0, 100, 90, (0, -10)));
        assert!(is_fine(10, 0, 90, 5, (10, 0)) && is_fine(0, 0, 90, 5, (-10, 0)));
        assert!(!is_fine(0, 10, 100, 90, (0, 11)) && !is_fine(0, 0, 100, 90, (0, -11)));
        assert!(!is_fine(10, 0, 90, 5, (11, 0)) && !is_fine(0, 0, 90, 5, (-11, 0)));
        assert!(!is_fine(1, 0, 100, 1, (0, 0)) && !is_fine(0, 0, 0, 1, (0, 0)));
        // It would take forever.
        let one = Move {
            to: Area::new(0, 0, 100, 100),
            right: 0,
            down: 0,
        };
        let mut data = Vec::new();
        write(&[one; 2], &mut data);
        assert!(read(&mut Reader::new(&data), grid).is_err());
    }
}
