//! The pictures of a [`Run`](crate::plan::Run): one, or several tiles if it is large. This works out which of them have to be drawn again.
//! If a run only moves, none does.

use std::collections::HashMap;

use byo_host_win32::geometry::Affine;

use crate::plan::{Item, Rect, common, is_empty, union};

/// Up to this many pixels across and down, a run is one picture.
const WHOLE: i32 = 2048;
/// Otherwise, it has tiles of this size.
const TILE: i32 = 1024;
/// Tiles are drawn before one sees them if they are this close, in pixels.
const NEAR: i32 = 256;
/// Those that are there stay until they are this far away.
const AWAY: i32 = 1024;

/// Which one. The only one of a small run has one that no tile has.
pub type Key = [i32; 2];
const ONLY: Key = [i32::MIN, 0];

/// `x y width height` in pixels from the corner of the run
pub type Pixels = [i32; 4];

/// How a run was drawn
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    /// Its corner in the frame
    corner: [f32; 2],
    scale: f32,
    /// What is in it, each with its place from that corner
    pub items: Vec<Item>,
    pub tiles: HashMap<Key, Pixels>,
}

/// What to do now
#[derive(Clone, Debug, PartialEq)]
pub struct Next {
    pub drawn: Drawn,
    /// Where the corner goes in the frame, so that pixels of the picture are on those of the screen
    pub at: [f32; 2],
    pub draw: Vec<Key>,
    pub gone: Vec<Key>,
}

fn is_same(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.02
}

fn is_same_place(a: &Item, b: &Item) -> bool {
    let to = a.to.m.iter().zip(&b.to.m);
    to.into_iter().all(|(a, b)| (a - b).abs() < 1e-4)
        && is_same(a.to.x, b.to.x)
        && is_same(a.to.y, b.to.y)
        && a.extent.iter().zip(&b.extent).all(|(a, b)| is_same(*a, *b))
}

/// The pixels that something touches, as left, top, right and bottom
fn pixels([x, y, w, h]: Rect, scale: f32) -> [i32; 4] {
    // A bit of a pixel is only because of how numbers are rounded.
    let down = |v: f32| (v * scale + 0.01).floor() as i32;
    let up = |v: f32| (v * scale - 0.01).ceil() as i32;
    [down(x), down(y), up(x + w), up(y + h)]
}

fn meets(a: [i32; 4], b: [i32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

fn larger([left, top, right, bottom]: [i32; 4], by: i32) -> [i32; 4] {
    [
        left.saturating_sub(by),
        top.saturating_sub(by),
        right.saturating_add(by),
        bottom.saturating_add(by),
    ]
}

fn inside(a: [i32; 4], b: [i32; 4]) -> [i32; 4] {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

fn sized([left, top, right, bottom]: [i32; 4]) -> Pixels {
    [left, top, right - left, bottom - top]
}

fn edges([x, y, w, h]: Pixels) -> [i32; 4] {
    [x, y, x + w, y + h]
}

/// Put a corner onto a pixel of the window, if nothing is turned or scaled.
fn snapped(corner: [f32; 2], to_window: &Affine, scale: f32, round: fn(f32) -> f32) -> [f32; 2] {
    if !to_window.is_plain() {
        return corner;
    }
    let by = |v: f32, offset: f32| round((v + offset) * scale) / scale - offset;
    [by(corner[0], to_window.x), by(corner[1], to_window.y)]
}

/// Where the corner is now. Most of what was there before has the same place from it as then.
fn corner(before: Option<&Drawn>, items: &[Item], to_window: &Affine, scale: f32) -> [f32; 2] {
    let old: HashMap<_, _> = before
        .iter()
        .flat_map(|before| &before.items)
        .map(|item| ((item.id, item.portion), item.to))
        .collect();
    let mut found: Vec<([f32; 2], usize)> = Vec::new();
    for item in items {
        let Some(old) = old.get(&(item.id, item.portion)) else {
            continue;
        };
        let moved = [item.to.x - old.x, item.to.y - old.y];
        let is_it = |known: &[f32; 2]| is_same(known[0], moved[0]) && is_same(known[1], moved[1]);
        match found.iter().position(|(known, _)| is_it(known)) {
            Some(at) => found[at].1 += 1,
            // If everything goes its own way, it is drawn again anyway.
            None if found.len() < 8 => found.push((moved, 1)),
            None => {}
        }
    }
    let most = found.iter().rev().max_by_key(|(_, count)| *count);
    most.map_or_else(
        || {
            let all = items.iter().fold(None, |all, i| union(all, Some(i.extent)));
            let [x, y, ..] = all.unwrap_or_default();
            snapped([x, y], to_window, scale, |v| (v + 0.01).floor())
        },
        |(corner, _)| *corner,
    )
}

/// Where something is different, from the corner
fn damage(before: &Drawn, items: &[Item], is_changed: &dyn Fn(&Item) -> bool) -> Vec<Rect> {
    let old: HashMap<_, _> = before
        .items
        .iter()
        .enumerate()
        .map(|(i, item)| ((item.id, item.portion), (i, item)))
        .collect();
    let mut all = Vec::new();
    let mut kept = vec![false; before.items.len()];
    let mut last = None;
    for item in items {
        let Some((i, old)) = old.get(&(item.id, item.portion)) else {
            all.push(item.extent);
            continue;
        };
        kept[*i] = true;
        // It was behind something that is now behind it.
        let has_passed = last.is_some_and(|last| *i < last);
        last = last.max(Some(*i));
        if has_passed || is_changed(item) || !is_same_place(old, item) {
            all.extend([old.extent, item.extent]);
        }
    }
    let gone = before.items.iter().zip(kept).filter(|(_, kept)| !kept);
    all.extend(gone.map(|(item, _)| item.extent));
    all
}

/// The tiles that something has in `near`
fn cells(all: [i32; 4], near: [i32; 4]) -> Vec<(Key, Pixels)> {
    let [left, top, right, bottom] = inside(all, near);
    if right <= left || bottom <= top {
        return Vec::new();
    }
    if all[2].saturating_sub(all[0]) <= WHOLE && all[3].saturating_sub(all[1]) <= WHOLE {
        return vec![(ONLY, sized(all))];
    }
    let range = |from: i32, to: i32| from.div_euclid(TILE)..=(to - 1).div_euclid(TILE);
    range(top, bottom)
        .flat_map(|y| range(left, right).map(move |x| [x, y]))
        .map(|[x, y]| {
            let (left, top) = (x.saturating_mul(TILE), y.saturating_mul(TILE));
            let cell = [
                left,
                top,
                left.saturating_add(TILE),
                top.saturating_add(TILE),
            ];
            ([x, y], sized(inside(cell, all)))
        })
        .collect()
}

/// Go on from how a run was drawn before. `visible` is what one can see in the frame.
pub fn next(
    before: Option<&Drawn>,
    items: &[Item],
    to_window: &Affine,
    visible: Rect,
    scale: f32,
    is_changed: &dyn Fn(&Item) -> bool,
) -> Next {
    let before = before.filter(|before| before.scale == scale);
    let corner = corner(before, items, to_window, scale);
    let items: Vec<Item> = items
        .iter()
        .map(|item| {
            let mut item = item.clone();
            item.to.x -= corner[0];
            item.to.y -= corner[1];
            item.extent[0] -= corner[0];
            item.extent[1] -= corner[1];
            item
        })
        .collect();
    let none = Drawn::default();
    let before = before.unwrap_or(&none);
    let all = items.iter().fold(None, |all, i| union(all, Some(i.extent)));
    let mut tiles = HashMap::new();
    let mut draw = Vec::new();
    if let Some(all) = all.filter(|all| !is_empty(*all) && !is_empty(visible)) {
        let all = pixels(all, scale);
        let [x, y, w, h] = visible;
        let seen = pixels([x - corner[0], y - corner[1], w, h], scale);
        let damage: Vec<[i32; 4]> = damage(before, &items, is_changed)
            .into_iter()
            .map(|rect| pixels(rect, scale))
            .collect();
        let is_good = |key: &Key, place: &Pixels| {
            before.tiles.get(key) == Some(place)
                && !damage.iter().any(|rect| meets(*rect, edges(*place)))
        };
        for (key, place) in cells(all, larger(seen, NEAR)) {
            if !is_good(&key, &place) {
                draw.push(key);
            }
            tiles.insert(key, place);
        }
        for (key, place) in cells(all, larger(seen, AWAY)) {
            if is_good(&key, &place) {
                tiles.insert(key, place);
            }
        }
    }
    let gone = before.tiles.keys().filter(|key| !tiles.contains_key(*key));
    Next {
        at: snapped(corner, to_window, scale, f32::round),
        gone: gone.copied().collect(),
        drawn: Drawn {
            corner,
            scale,
            items,
            tiles,
        },
        draw,
    }
}

impl Drawn {
    /// What is in a tile, each with its place from the corner of that
    pub fn inside(&self, tile: Pixels) -> Vec<Item> {
        let [x, y, w, h] = tile.map(|v| v as f32 / self.scale);
        let all = self.items.iter();
        all.filter(|item| !is_empty(common(item.extent, [x, y, w, h])))
            .map(|item| {
                let mut item = item.clone();
                item.to.x -= x;
                item.to.y -= y;
                item
            })
            .collect()
    }

    /// Whether one of them is in it
    pub fn has_any(&self, items: &[Item]) -> bool {
        items.iter().any(|item| {
            let mut all = self.items.iter();
            all.any(|old| old.id == item.id && old.portion == item.portion)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{Id, Portion};

    fn item(id: Id, rect: Rect) -> Item {
        let to = Affine {
            x: rect[0],
            y: rect[1],
            ..Affine::IDENTITY
        };
        Item {
            id,
            portion: Portion::Whole,
            to,
            extent: rect,
        }
    }

    const SEEN: Rect = [0.0, 0.0, 800.0, 600.0];

    fn go(before: Option<&Drawn>, items: &[Item], scale: f32, changed: &[Id]) -> Next {
        let is_changed = |item: &Item| changed.contains(&item.id);
        next(before, items, &Affine::IDENTITY, SEEN, scale, &is_changed)
    }

    #[test]
    fn a_small_run_is_one_picture() {
        let items = [
            item(1, [10.0, 10.0, 100.0, 50.0]),
            item(2, [20.0, 80.0, 10.0, 10.0]),
        ];
        let first = go(None, &items, 1.5, &[]);
        assert_eq!(first.draw, [ONLY]);
        assert_eq!(first.at, [10.0, 10.0]);
        assert_eq!(first.drawn.tiles[&ONLY], [0, 0, 150, 120]);
        assert!(go(Some(&first.drawn), &items, 1.5, &[]).draw.is_empty());
        assert_eq!(go(Some(&first.drawn), &items, 1.5, &[2]).draw, [ONLY]);
        assert_eq!(go(Some(&first.drawn), &items, 2.0, &[]).draw, [ONLY]);
    }

    #[test]
    fn a_picture_begins_at_a_whole_pixel() {
        let to_window = Affine {
            x: 0.3,
            ..Affine::IDENTITY
        };
        let items = [item(1, [10.4, 0.0, 10.0, 10.0])];
        let first = next(None, &items, &to_window, SEEN, 1.0, &|_| false);
        assert!((first.at[0] - 9.7).abs() < 1e-3);
        assert!((first.drawn.items[0].to.x - 0.7).abs() < 1e-3);
        assert_eq!(first.drawn.tiles[&ONLY], [0, 0, 11, 10]);
    }

    #[test]
    fn moving_draws_nothing() {
        let first = go(None, &[item(1, [0.0, 0.0, 300.0, 500.0])], 1.0, &[]);
        let second = go(
            Some(&first.drawn),
            &[item(1, [0.0, -37.3, 300.0, 500.0])],
            1.0,
            &[],
        );
        assert!(second.draw.is_empty() && second.gone.is_empty());
        assert_eq!(second.at, [0.0, -37.0]);
    }

    #[test]
    fn what_most_do_counts() {
        let items = |x: f32| {
            [
                item(1, [x, 0.0, 10.0, 10.0]),
                item(2, [0.0, 2500.0, 10.0, 10.0]),
                item(3, [0.0, 50.0, 10.0, 10.0]),
            ]
        };
        let first = go(None, &items(0.0), 1.0, &[]);
        let second = go(Some(&first.drawn), &items(5.0), 1.0, &[]);
        assert_eq!(second.at, [0.0, 0.0]);
        assert_eq!(second.drawn.items[1], first.drawn.items[1]);
    }

    #[test]
    fn only_tiles_that_one_sees_are_drawn() {
        let long = |y: f32| [item(1, [0.0, y, 300.0, 10_000.0])];
        let first = go(None, &long(0.0), 1.0, &[]);
        assert_eq!(first.draw, [[0, 0]]);
        assert_eq!(first.drawn.tiles[&[0, 0]], [0, 0, 300, TILE]);
        let second = go(Some(&first.drawn), &long(-500.0), 1.0, &[]);
        assert_eq!(second.draw, [[0, 1]]);
        let third = go(Some(&second.drawn), &long(-5000.0), 1.0, &[]);
        assert_eq!(third.gone.len(), 2);
        let last = go(Some(&third.drawn), &long(-9800.0), 1.0, &[]);
        assert_eq!(last.drawn.tiles[&[0, 9]], [0, 9216, 300, 784]);
    }

    #[test]
    fn only_tiles_with_something_new_are_drawn() {
        let mut items: Vec<Item> = (0..30)
            .map(|i| item(i, [0.0, i as f32 * 100.0, 300.0, 100.0]))
            .collect();
        let seen = [0.0, 0.0, 300.0, 3000.0];
        let first = next(None, &items, &Affine::IDENTITY, seen, 1.0, &|_| false);
        assert_eq!(first.draw.len(), 3);
        let again = |items: &[Item], changed: Id| {
            let is_changed = |item: &Item| item.id == changed;
            let drawn = Some(&first.drawn);
            let mut draw = next(drawn, items, &Affine::IDENTITY, seen, 1.0, &is_changed).draw;
            draw.sort();
            draw
        };
        assert_eq!(again(&items, 2), [[0, 0]]);
        assert_eq!(again(&items, 10), [[0, 0], [0, 1]]);
        assert!(again(&items, 99).is_empty());
        // The first one goes, so another one says where the corner is.
        assert_eq!(again(&items[1..], 99), [[0, 0]]);
        items.swap(28, 29);
        assert_eq!(again(&items, 99), [[0, 2]]);
    }

    #[test]
    fn nothing_visible_needs_no_picture() {
        let first = go(None, &[item(1, [5000.0, 0.0, 10.0, 10.0])], 1.0, &[]);
        assert!(first.draw.is_empty() && first.drawn.tiles.is_empty());
        assert!(go(None, &[], 1.0, &[]).draw.is_empty());
    }

    #[test]
    fn tiles_only_draw_what_is_in_them() {
        let items = [
            item(1, [0.0, 0.0, 10.0, 10.0]),
            item(2, [0.0, 3000.0, 10.0, 10.0]),
        ];
        let seen = [0.0, 2900.0, 100.0, 200.0];
        let first = next(None, &items, &Affine::IDENTITY, seen, 1.0, &|_| false);
        let tile = first.drawn.tiles[&[0, 2]];
        let inside = first.drawn.inside(tile);
        assert_eq!(inside.len(), 1);
        assert_eq!((inside[0].id, inside[0].to.y), (2, 3000.0 - 2048.0));
    }
}
