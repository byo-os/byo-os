//! Moving the focus in a direction, as with the controller of a console: to what is closest there, and seeing more of what scrolls on
//! the way. Nothing here knows about seats or objects, only about places.

use bevy::math::{Rect, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Up,
    Down,
    Left,
    Right,
}

/// How much of what scrolls is scrolled at once if there is nothing to go to
const STEP: f32 = 0.4;

/// Something that could get the focus
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate<T> {
    pub id: T,
    pub at: Rect,
    /// How many of the scrolling views around what has the focus it isn't in, and one more if it is in another window. What is in
    /// the closest one comes first.
    pub outside: usize,
}

/// A scrolling view around what has the focus, from the inside out
#[derive(Debug, Clone, PartialEq)]
pub struct Around<T> {
    pub id: T,
    /// What can be seen of it
    pub view: Rect,
    /// How much further it can be scrolled up, down, to the left and to the right
    pub rest: [f32; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step<T> {
    Focus(T),
    Scroll(T, Vec2),
}

impl Way {
    pub fn of_key(key: &str) -> Option<Self> {
        Some(match key {
            "ArrowUp" => Self::Up,
            "ArrowDown" => Self::Down,
            "ArrowLeft" => Self::Left,
            "ArrowRight" => Self::Right,
            _ => return None,
        })
    }

    fn index(self) -> usize {
        self as usize
    }

    /// Turned so that this way is to the right, and the other one down
    fn turned(self, at: Rect) -> Rect {
        let turn = |p: Vec2| match self {
            Self::Up => Vec2::new(-p.y, p.x),
            Self::Down => Vec2::new(p.y, p.x),
            Self::Left => Vec2::new(-p.x, p.y),
            Self::Right => p,
        };
        Rect::from_corners(turn(at.min), turn(at.max))
    }

    fn vector(self) -> Vec2 {
        match self {
            Self::Up => -Vec2::Y,
            Self::Down => Vec2::Y,
            Self::Left => -Vec2::X,
            Self::Right => Vec2::X,
        }
    }
}

/// How far something is that way, and nothing if it isn't there. What is right next to it comes before what is closer, but off to
/// the side.
fn far(from: Rect, to: Rect) -> Option<f32> {
    // Something large can have smaller things in it, and next to it, which overlap a bit.
    let is_beyond = to.center().x > from.center().x + 1.0
        && (to.min.x >= from.max.x - from.width() * 0.3 || to.min.x > from.center().x)
        && to.max.x > from.max.x - 1.0;
    if !is_beyond {
        return None;
    }
    let along = (to.min.x - from.max.x).max(0.0);
    let aside = (to.min.y - from.max.y).max(from.min.y - to.max.y).max(0.0);
    // Of several that are next to it, the one that is more in line with it, or starts where it does
    let middle = (to.center().y - from.center().y).abs();
    let start = (to.min.y - from.min.y).abs();
    Some(along + aside * 3.0 + middle.min(start) * 0.2)
}

/// Whether it is rather above or below than at the side. In another window, such as the bar at the top, one wouldn't look for it there.
fn is_off(way: Way, from: Rect, to: Rect) -> bool {
    let along = (to.min.x - from.max.x).max(0.0);
    let aside = (to.min.y - from.max.y).max(from.min.y - to.max.y);
    matches!(way, Way::Left | Way::Right) && aside > along
}

/// Where to go from `from`, which is what has the focus.
pub fn go<T: Clone>(
    way: Way,
    from: Rect,
    all: &[Candidate<T>],
    around: &[Around<T>],
) -> Option<Step<T>> {
    for level in 0..=around.len() + 1 {
        let view = around.get(level);
        let mut start = from;
        // If someone has scrolled it away, go on with what can be seen.
        if let Some(view) = view.filter(|v| v.view.intersect(from).is_empty()) {
            let (min, max) = (view.view.min, view.view.max);
            start = match way {
                Way::Up => Rect::from_corners(Vec2::new(min.x, max.y), max),
                Way::Down => Rect::from_corners(min, Vec2::new(max.x, min.y)),
                Way::Left => Rect::from_corners(Vec2::new(max.x, min.y), max),
                Way::Right => Rect::from_corners(min, Vec2::new(min.x, max.y)),
            };
        }
        // What covers the screen, such as the desktop, has bars and so on in front of it. Those are toward the edges of it.
        let middle = Rect::from_center_size(start.center(), Vec2::ZERO);
        let start = way.turned(start);
        let best = all
            .iter()
            .filter(|c| c.outside == level)
            .filter_map(|c| {
                let to = way.turned(c.at);
                let is_on_it = level > around.len() && start.contains(to.center());
                let start = if is_on_it { way.turned(middle) } else { start };
                let is_there = level <= around.len() || !is_off(way, start, to);
                is_there.then(|| Some((far(start, to)?, c))).flatten()
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some(view) = view else {
            match best {
                Some((_, c)) => return Some(Step::Focus(c.id.clone())),
                None => continue,
            }
        };
        let size = match way {
            Way::Up | Way::Down => view.view.height(),
            Way::Left | Way::Right => view.view.width(),
        };
        let can_scroll = view.rest[way.index()].min(size * STEP);
        match best {
            // There is something to read in between.
            Some((_, c)) if can_scroll > 1.0 => {
                let seen = way.turned(view.view);
                let gap = way.turned(c.at).min.x - seen.max.x;
                return Some(match gap > size * STEP {
                    true => Step::Scroll(view.id.clone(), way.vector() * can_scroll),
                    false => Step::Focus(c.id.clone()),
                });
            }
            Some((_, c)) => return Some(Step::Focus(c.id.clone())),
            None if can_scroll > 1.0 => {
                return Some(Step::Scroll(view.id.clone(), way.vector() * can_scroll));
            }
            None => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, x + w, y + h)
    }

    fn all(places: &[Rect]) -> Vec<Candidate<usize>> {
        let all = places.iter().enumerate();
        all.map(|(id, at)| Candidate {
            id,
            at: *at,
            outside: 0,
        })
        .collect()
    }

    fn goes(way: Way, from: usize, places: &[Rect]) -> Option<usize> {
        match go(way, places[from], &all(places), &[]) {
            Some(Step::Focus(id)) => Some(id),
            _ => None,
        }
    }

    #[test]
    fn a_grid() {
        let places: Vec<Rect> = (0..9)
            .map(|i| at((i % 3) as f32 * 100.0, (i / 3) as f32 * 50.0, 90.0, 40.0))
            .collect();
        assert_eq!(goes(Way::Right, 4, &places), Some(5));
        assert_eq!(goes(Way::Left, 4, &places), Some(3));
        assert_eq!(goes(Way::Up, 4, &places), Some(1));
        assert_eq!(goes(Way::Down, 4, &places), Some(7));
        assert_eq!(goes(Way::Right, 5, &places), None);
    }

    #[test]
    fn a_wide_one_below_small_ones() {
        // Two buttons, a field that is as wide as both and more, and another button below
        let places = [
            at(300.0, 0.0, 60.0, 30.0),
            at(370.0, 0.0, 60.0, 30.0),
            at(0.0, 50.0, 430.0, 30.0),
            at(0.0, 100.0, 60.0, 30.0),
        ];
        assert_eq!(goes(Way::Down, 0, &places), Some(2));
        assert_eq!(goes(Way::Down, 2, &places), Some(3));
        assert_eq!(goes(Way::Up, 3, &places), Some(2));
        assert_eq!(goes(Way::Right, 0, &places), Some(1));
    }

    #[test]
    fn something_in_something() {
        // A row with a button at its end
        let places = [at(0.0, 0.0, 400.0, 50.0), at(350.0, 10.0, 40.0, 30.0)];
        assert_eq!(goes(Way::Right, 0, &places), None);
        let places = [at(0.0, 0.0, 400.0, 50.0), at(380.0, 10.0, 40.0, 30.0)];
        assert_eq!(goes(Way::Right, 0, &places), Some(1));
        assert_eq!(goes(Way::Left, 1, &places), None);
    }

    #[test]
    fn a_bar_in_another_window() {
        // A row, the clock in the bar above it, and another window next to it
        let mut places = all(&[
            at(20.0, 100.0, 500.0, 50.0),
            at(450.0, 0.0, 100.0, 30.0),
            at(800.0, 100.0, 90.0, 30.0),
        ]);
        places[1].outside = 1;
        places[2].outside = 1;
        let next = |way, places: &[Candidate<usize>]| go(way, places[0].at, places, &[]);
        assert_eq!(next(Way::Right, &places), Some(Step::Focus(2)));
        assert_eq!(next(Way::Right, &places[..2]), None);
        assert_eq!(next(Way::Up, &places), Some(Step::Focus(1)));
    }

    #[test]
    fn out_of_what_fills_the_screen() {
        // The desktop, a bar at the top with two things in it, and a dock
        let mut places = all(&[
            at(0.0, 0.0, 1000.0, 600.0),
            at(10.0, 0.0, 30.0, 25.0),
            at(900.0, 0.0, 50.0, 25.0),
            at(450.0, 540.0, 50.0, 50.0),
        ]);
        places[1..].iter_mut().for_each(|p| p.outside = 1);
        let next = |way| go(way, places[0].at, &places, &[]);
        assert_eq!(next(Way::Down), Some(Step::Focus(3)));
        assert_eq!(next(Way::Up), Some(Step::Focus(2)));
        assert_eq!(next(Way::Left), Some(Step::Focus(1)));
    }

    #[test]
    fn what_scrolls() {
        let view = |down| Around {
            id: 9,
            view: at(0.0, 0.0, 200.0, 300.0),
            rest: [0.0, down, 0.0, 0.0],
        };
        let mut places = all(&[
            at(0.0, 250.0, 200.0, 40.0),
            at(0.0, 320.0, 200.0, 40.0),
            at(0.0, 310.0, 50.0, 40.0),
        ]);
        places[2].outside = 1;
        let from = places[0].at;
        // First what is in it, although something else is closer
        let next = |places: &[_], down| go(Way::Down, from, places, &[view(down)]);
        assert_eq!(next(&places, 500.0), Some(Step::Focus(1)));
        // A long text comes before it.
        places[1].at = at(0.0, 900.0, 200.0, 40.0);
        let scrolls = Some(Step::Scroll(9, Vec2::new(0.0, 120.0)));
        assert_eq!(next(&places, 500.0), scrolls);
        places.remove(1);
        assert_eq!(
            next(&places, 50.0),
            Some(Step::Scroll(9, Vec2::new(0.0, 50.0)))
        );
        assert_eq!(next(&places, 0.0), Some(Step::Focus(2)));
    }

    #[test]
    fn what_was_scrolled_away() {
        let places = all(&[
            at(0.0, -500.0, 200.0, 40.0),
            at(0.0, -100.0, 200.0, 40.0),
            at(0.0, 20.0, 200.0, 40.0),
        ]);
        let view = Around {
            id: 9,
            view: at(0.0, 0.0, 200.0, 300.0),
            rest: [500.0, 500.0, 0.0, 0.0],
        };
        let step = go(Way::Down, places[0].at, &places, &[view]);
        assert_eq!(step, Some(Step::Focus(2)));
    }
}
