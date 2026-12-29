//! Where a video is in a picture: one rectangle of tiles that are like photos and change all the time.

use std::collections::VecDeque;

use crate::Area;

/// In tiles, so 256×192 pixels
const LEAST_WIDTH: usize = 4;
const LEAST_HEIGHT: usize = 3;

/// So much of it has to be video, in percent.
const LEAST_FULL: usize = 70;

/// The largest one, counted in tiles. `is_busy` has all tiles row by row.
pub fn find(is_busy: &[bool], columns: usize) -> Option<Area> {
    if columns == 0 {
        return None;
    }
    let mut is_seen = vec![false; is_busy.len()];
    let mut best: Option<Vec<usize>> = None;
    for start in 0..is_busy.len() {
        if !is_busy[start] || is_seen[start] {
            continue;
        }
        let part = connected(start, is_busy, columns, &mut is_seen);
        if best.as_ref().is_none_or(|b| b.len() < part.len()) {
            best = Some(part);
        }
    }
    let best = best?;
    let mut is_part = vec![false; is_busy.len()];
    best.iter().for_each(|i| is_part[*i] = true);
    let (left, right) = ends(best.iter().map(|i| i % columns))?;
    let (top, bottom) = ends(best.iter().map(|i| i / columns))?;
    let area = Area::new(left, top, right - left, bottom - top);
    trim(area, |x, y| is_part[y * columns + x])
}

/// The smallest, and one after the largest
fn ends(all: impl Iterator<Item = usize> + Clone) -> Option<(usize, usize)> {
    Some((all.clone().min()?, all.max()? + 1))
}

fn connected(start: usize, is_busy: &[bool], columns: usize, is_seen: &mut [bool]) -> Vec<usize> {
    let mut all = Vec::new();
    let mut next = VecDeque::from([start]);
    is_seen[start] = true;
    while let Some(at) = next.pop_front() {
        all.push(at);
        let x = at % columns;
        let around = [
            (x > 0).then(|| at - 1),
            (x + 1 < columns).then_some(at + 1),
            at.checked_sub(columns),
            Some(at + columns),
        ];
        for other in around.into_iter().flatten() {
            if is_busy.get(other) == Some(&true) && !is_seen[other] {
                is_seen[other] = true;
                next.push_back(other);
            }
        }
    }
    all
}

/// Take away the sides that have the least, until it is full enough.
fn trim(mut area: Area, is_part: impl Fn(usize, usize) -> bool) -> Option<Area> {
    let count = |a: Area| {
        let rows = a.y..a.y + a.height;
        rows.map(|y| (a.x..a.x + a.width).filter(|x| is_part(*x, y)).count())
            .sum::<usize>()
    };
    loop {
        if area.width < LEAST_WIDTH || area.height < LEAST_HEIGHT {
            return None;
        }
        if count(area) * 100 >= area.width * area.height * LEAST_FULL {
            return Some(area);
        }
        let Area {
            x,
            y,
            width,
            height,
        } = area;
        // Each side, and what is left without it
        let sides = [
            (
                Area::new(x, y, width, 1),
                Area::new(x, y + 1, width, height - 1),
            ),
            (
                Area::new(x, y + height - 1, width, 1),
                Area::new(x, y, width, height - 1),
            ),
            (
                Area::new(x, y, 1, height),
                Area::new(x + 1, y, width - 1, height),
            ),
            (
                Area::new(x + width - 1, y, 1, height),
                Area::new(x, y, width - 1, height),
            ),
        ];
        let share = |side: Area| count(side) * 1000 / (side.width * side.height);
        let worst = sides.into_iter().min_by_key(|(side, _)| share(*side));
        area = worst?.1;
    }
}

/// Whether more than 60 % of `part` is in `whole`
pub fn is_mostly_in(part: Area, whole: Area) -> bool {
    let overlap = |a: (usize, usize), b: (usize, usize)| {
        let end = (a.0 + a.1).min(b.0 + b.1);
        end.saturating_sub(a.0.max(b.0))
    };
    let both = overlap((part.x, part.width), (whole.x, whole.width))
        * overlap((part.y, part.height), (whole.y, whole.height));
    both * 10 > part.width * part.height * 6
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(rows: &[&str]) -> Option<Area> {
        let columns = rows[0].len();
        let all: Vec<bool> = rows.concat().bytes().map(|b| b == b'#').collect();
        find(&all, columns)
    }

    #[test]
    fn the_largest_one() {
        let rows = [
            "##........", //
            "##..#####.",
            "....#####.",
            "....##.##.",
            "....#####.",
        ];
        assert_eq!(map(&rows), Some(Area::new(4, 1, 5, 4)));
        assert_eq!(map(&["###", "###", "###"]), None);
        assert_eq!(map(&["....", "....", "...."]), None);
        assert_eq!(find(&[], 0), None);
    }

    #[test]
    fn without_most_of_what_sticks_out() {
        // A thin line of tiles that something else changes at the same time
        let rows = [
            "#.........", //
            "#.........",
            "#.........",
            "#.........",
            "######....",
            "######....",
            "######....",
            "######....",
        ];
        assert_eq!(map(&rows), Some(Area::new(0, 2, 6, 6)));
    }

    #[test]
    fn parts_of_others() {
        let one = Area::new(2, 2, 10, 8);
        assert!(is_mostly_in(one, one) && is_mostly_in(Area::new(3, 3, 4, 3), one));
        assert!(is_mostly_in(Area::new(2, 3, 10, 8), one));
        assert!(!is_mostly_in(Area::new(8, 2, 10, 8), one));
        assert!(!is_mostly_in(Area::new(50, 50, 1, 1), one));
    }
}
