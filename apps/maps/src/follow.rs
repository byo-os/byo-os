//! Where someone is on a route, and what comes next there.

use crate::geo::Place;
use crate::web::Route;

/// A degree to the north, in meters
const DEGREE: f64 = 111_195.0;
/// A turn counts as done this far before it, as nobody knows it more exactly.
const DONE: f64 = 10.0;
/// If a route comes by twice, this is how much further away the right one may be.
const SAME: f64 = 20.0;

/// A route, with how far everything is from its start in meters
pub struct Way {
    line: Vec<Place>,
    along: Vec<f64>,
    steps: Vec<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position {
    /// From the start
    pub along: f64,
    /// From the route
    pub away: f64,
    /// The step that comes next, and how far it is there
    pub next: usize,
    pub rest: f64,
}

/// How far it is to the east and north. Only right for what is close, as all of this is.
fn between(from: Place, to: Place) -> (f64, f64) {
    let wide = (to.lon - from.lon + 540.0).rem_euclid(360.0) - 180.0;
    (
        wide * DEGREE * from.lat.to_radians().cos(),
        (to.lat - from.lat) * DEGREE,
    )
}

fn sums(lengths: impl Iterator<Item = f64>) -> Vec<f64> {
    let next = |sum: &mut f64, length: f64| {
        *sum += length;
        Some(*sum)
    };
    std::iter::once(0.0)
        .chain(lengths.scan(0.0, next))
        .collect()
}

impl Way {
    pub fn new(route: &Route) -> Self {
        let line = route.line.clone();
        let along = sums(line.windows(2).map(|p| {
            let (x, y) = between(p[0], p[1]);
            x.hypot(y)
        }));
        // The server measures a bit differently.
        let mut steps = sums(route.steps.iter().map(|s| s.length));
        let all = steps.pop().unwrap_or(0.0);
        let times = along.last().unwrap_or(&0.0) / all.max(1.0);
        steps.iter_mut().for_each(|s| *s *= times);
        Self { line, along, steps }
    }

    /// `last` is how far someone was before.
    pub fn locate(&self, place: Place, last: Option<f64>) -> Option<Position> {
        let pieces = self.line.windows(2).zip(self.along.windows(2));
        let near: Vec<(f64, f64)> = pieces
            .map(|(line, along)| {
                let (x, y) = between(place, line[0]);
                let (to_x, to_y) = between(line[0], line[1]);
                let length = to_x * to_x + to_y * to_y;
                let part = match length > 0.0 {
                    true => (-(x * to_x + y * to_y) / length).clamp(0.0, 1.0),
                    false => 0.0,
                };
                let away = (x + part * to_x).hypot(y + part * to_y);
                (away, along[0] + part * (along[1] - along[0]))
            })
            .collect();
        let best = near.iter().map(|(away, _)| *away).min_by(f64::total_cmp)?;
        let same = near.into_iter().filter(|(away, _)| *away <= best + SAME);
        let far = |(away, along): &(f64, f64)| match last {
            Some(last) => (along - last).abs(),
            None => *away,
        };
        let (away, along) = same.min_by(|a, b| far(a).total_cmp(&far(b)))?;
        let next = self.steps.iter().position(|s| *s > along + DONE);
        let next = next.unwrap_or(self.steps.len().checked_sub(1)?);
        Some(Position {
            along,
            away,
            next,
            rest: (self.steps[next] - along).max(0.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::Step;

    fn place(lat: f64, lon: f64) -> Place {
        Place { lat, lon }
    }

    fn way(line: &[(f64, f64)], lengths: &[f64]) -> Way {
        let step = |length: &f64| Step {
            text: String::new(),
            icon: "",
            length: *length,
            place: place(0.0, 0.0),
            leg: 0,
        };
        Way::new(&Route {
            length: 0.0,
            time: 0.0,
            via: String::new(),
            line: line.iter().map(|(lat, lon)| place(*lat, *lon)).collect(),
            steps: lengths.iter().map(step).collect(),
        })
    }

    #[test]
    fn what_comes_next() {
        // 1112 m to the east, then as far to the north. The server says 1000 each.
        let way = way(
            &[(0.0, 0.0), (0.0, 0.01), (0.01, 0.01)],
            &[1000.0, 1000.0, 0.0],
        );
        let at = way.locate(place(0.0001, 0.005), None).unwrap();
        assert_eq!(at.next, 1);
        assert!((at.away - 11.1).abs() < 0.1, "{at:?}");
        assert!((at.rest - 556.0).abs() < 1.0, "{at:?}");
        // Almost at the corner, what comes after it matters.
        let at = way.locate(place(0.0, 0.00995), Some(at.along)).unwrap();
        assert_eq!(at.next, 2);
        let at = way.locate(place(0.02, 0.01), None).unwrap();
        assert!(at.next == 2 && at.rest < 1e-6, "{at:?}");
        assert!((at.away - 1112.0).abs() < 1.0, "it is behind the end");
    }

    #[test]
    fn there_and_back() {
        let way = way(
            &[(0.0, 0.0), (0.0, 0.01), (0.0, 0.0)],
            &[1112.0, 1112.0, 0.0],
        );
        let there = way.locate(place(0.0, 0.004), Some(400.0)).unwrap();
        assert_eq!(there.next, 1);
        let back = way.locate(place(0.0, 0.004), Some(1700.0)).unwrap();
        assert_eq!(back.next, 2);
    }

    #[test]
    fn nothing_to_follow() {
        assert_eq!(way(&[], &[]).locate(place(0.0, 0.0), None), None);
        assert_eq!(
            way(&[(0.0, 0.0), (0.0, 0.1)], &[]).locate(place(0.0, 0.0), None),
            None
        );
    }
}
