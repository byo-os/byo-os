//! The line of a route, as a few straight pieces, which are all that views can draw.

use crate::geo::{Camera, Point};

/// More pieces than this don't make it look better.
const MOST: usize = 500;
/// How far a piece may be from the real line, in pixels
const CLOSE: f64 = 0.7;
/// How often to try with twice that, until it is more than any window has
const ROUNDS: usize = 16;

type At = (f64, f64);

/// A straight piece: its middle, how long it is, and how it is turned in degrees
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub middle: At,
    pub length: f64,
    pub turn: f64,
}

fn between(from: At, to: At, at: At) -> f64 {
    let (x, y) = (to.0 - from.0, to.1 - from.1);
    let length = x * x + y * y;
    let along = match length > 0.0 {
        true => (((at.0 - from.0) * x + (at.1 - from.1) * y) / length).clamp(0.0, 1.0),
        false => 0.0,
    };
    (at.0 - from.0 - along * x).hypot(at.1 - from.1 - along * y)
}

/// Only the points that matter (Douglas and Peucker). Nothing if there would be more than `most`
/// pieces: with a line that has corners everywhere, finding all of them takes very long.
fn simplify(line: &[At], close: f64, most: usize) -> Option<Vec<At>> {
    let last = line.len().checked_sub(1)?;
    let mut stays = vec![false; line.len()];
    stays[0] = true;
    stays[last] = true;
    let mut count = 1;
    let mut parts = vec![(0, last)];
    while let Some((start, end)) = parts.pop() {
        if count > most {
            return None;
        }
        let far = |i: usize| (i, between(line[start], line[end], line[i]));
        let farthest = (start + 1..end).map(far);
        let farthest = farthest.max_by(|(_, a), (_, b)| a.total_cmp(b));
        if let Some((i, _)) = farthest.filter(|(_, far)| *far > close) {
            stays[i] = true;
            count += 1;
            parts.extend([(start, i), (i, end)]);
        }
    }
    let line = line.iter().zip(stays);
    Some(
        line.filter(|(_, stays)| *stays)
            .map(|(at, _)| *at)
            .collect(),
    )
}

/// The same for all parts of a line, with at most `most` pieces together
fn simplify_all(parts: &[Vec<At>], close: f64, most: usize) -> Option<Vec<Vec<At>>> {
    let mut rest = most;
    let one = |part: &Vec<At>| {
        let simple = simplify(part, close, rest)?;
        rest = rest.checked_sub(simple.len() - 1)?;
        Some(simple)
    };
    parts.iter().map(one).collect()
}

/// Whether some of it may be in what is around the window
fn is_near(from: At, to: At, size: At) -> bool {
    let near = |a: f64, b: f64, size: f64| a.max(b) > -size && a.min(b) < 2.0 * size;
    near(from.0, to.0, size.0) && near(from.1, to.1, size.1)
}

/// The pieces of a line for what can be seen, and as much around it, in pixels of the window
pub fn pieces(line: &[Point], camera: &Camera, size: At) -> Vec<Piece> {
    let Some(first) = line.first() else {
        return Vec::new();
    };
    // The copy of the world that is the closest
    let by = (camera.x - first.x).round();
    let mut parts: Vec<Vec<At>> = Vec::new();
    let mut before: Option<At> = None;
    let mut goes_on = false;
    for point in line {
        let point = Point {
            x: point.x + by,
            ..*point
        };
        let at = camera.to_screen(point, size);
        let Some(last) = before else {
            before = Some(at);
            continue;
        };
        if (at.0 - last.0).hypot(at.1 - last.1) < CLOSE {
            continue;
        }
        before = Some(at);
        if !is_near(last, at, size) {
            goes_on = false;
            continue;
        }
        match parts.last_mut().filter(|_| goes_on) {
            Some(part) => part.push(at),
            None => parts.push(vec![last, at]),
        }
        goes_on = true;
    }
    // Twice as far each time, until there are few enough
    let farther = std::iter::successors(Some(CLOSE), |close| Some(close * 2.0));
    let simple = farther
        .take(ROUNDS)
        .find_map(|close| simplify_all(&parts, close, MOST));
    // Only a line that comes and goes all the time has more parts than that.
    let simple = simple.unwrap_or(parts);
    let pairs = simple.iter().flat_map(|p| p.windows(2));
    pairs.take(MOST).map(|p| piece(p[0], p[1])).collect()
}

fn piece(from: At, to: At) -> Piece {
    let (x, y) = (to.0 - from.0, to.1 - from.1);
    Piece {
        middle: ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0),
        length: x.hypot(y),
        turn: y.atan2(x).to_degrees(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: At = (256.0, 256.0);

    fn camera() -> Camera {
        // One pixel is 1/1024.
        Camera {
            x: 0.5,
            y: 0.5,
            zoom: 2.0,
            ..Camera::default()
        }
    }

    fn at(x: f64, y: f64) -> Point {
        camera().to_world((x, y), SIZE)
    }

    #[test]
    fn straight() {
        let line: Vec<Point> = (0..=100).map(|i| at(f64::from(i), 50.0)).collect();
        let pieces = pieces(&line, &camera(), SIZE);
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].middle, (50.0, 50.0));
        assert_eq!((pieces[0].length, pieces[0].turn), (100.0, 0.0));
        assert!(super::pieces(&[], &camera(), SIZE).is_empty());
    }

    #[test]
    fn corners() {
        let line = [at(0.0, 0.0), at(50.0, 0.2), at(100.0, 0.0), at(100.0, 80.0)];
        let pieces = pieces(&line, &camera(), SIZE);
        assert_eq!(pieces.len(), 2);
        assert_eq!((pieces[1].middle, pieces[1].turn), ((100.0, 40.0), 90.0));
    }

    #[test]
    fn only_what_is_near() {
        // Away and back again
        let line = [
            at(0.0, 0.0),
            at(50.0, 0.0),
            at(50.0, 2000.0),
            at(900.0, 2000.0),
            at(900.0, 100.0),
            at(100.0, 100.0),
        ];
        let pieces = pieces(&line, &camera(), SIZE);
        assert_eq!(pieces.len(), 3, "{pieces:?}");
    }

    #[test]
    fn not_too_many() {
        let zigzag = |i: u32| at(f64::from(i) / 40.0, f64::from(i % 2) * 90.0);
        let line: Vec<Point> = (0..10_000).map(zigzag).collect();
        let pieces = pieces(&line, &camera(), SIZE);
        assert!(!pieces.is_empty() && pieces.len() <= MOST);
        // It isn't cut off: the last piece ends where the line does.
        let last = pieces[pieces.len() - 1];
        let (y, x) = last.turn.to_radians().sin_cos();
        let end = (
            last.middle.0 + x * last.length / 2.0,
            last.middle.1 + y * last.length / 2.0,
        );
        let away = (end.0 - 9999.0 / 40.0).hypot(end.1 - 90.0);
        assert!(away < 1.0, "{end:?}");
    }
}
