//! Words that a finger draws over the keys without leaving them.
//!
//! Each word has a path: straight lines from the middle of one key to the next one. What was drawn is compared with those of all
//! words that begin and end close to where it does. That is how SHARK² (Kristensson and Zhai, 2004) works: points at the same
//! distances along both paths, compared where they are and as shapes, and how common a word is decides between similar ones.

use crate::{Guess, How, Words};

type Point = (f64, f64);

/// Points of each path
const POINTS: usize = 40;
/// How far the ends can be from the keys, in sizes of a key
const ENDS: f64 = 1.35;
/// How far off fingers usually are, where they are and as a shape
const PLACE: f64 = 0.55;
const SHAPE: f64 = 0.42;
/// How much it counts that a word is common
const COMMON: f32 = 0.55;

fn length(path: &[Point]) -> f64 {
    path.windows(2).map(|p| far(p[0], p[1])).sum()
}

fn far(a: Point, b: Point) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Points at the same distances from each other
fn even(path: &[Point]) -> [Point; POINTS] {
    let mut all = [path.first().copied().unwrap_or_default(); POINTS];
    let step = length(path) / (POINTS - 1) as f64;
    if step <= 0.0 {
        return all;
    }
    let (mut at, mut gone) = (0, 0.0);
    for (i, point) in all.iter_mut().enumerate() {
        let wanted = step * i as f64;
        while at + 2 < path.len() && gone + far(path[at], path[at + 1]) < wanted {
            gone += far(path[at], path[at + 1]);
            at += 1;
        }
        let (a, b) = (path[at], path[at + 1]);
        let part = ((wanted - gone) / far(a, b).max(1e-9)).clamp(0.0, 1.0);
        *point = (a.0 + (b.0 - a.0) * part, a.1 + (b.1 - a.1) * part);
    }
    all
}

/// The same shape around 0, as large as all others
fn shape(path: &[Point; POINTS], size: f64) -> [Point; POINTS] {
    let count = POINTS as f64;
    let middle = path
        .iter()
        .fold((0.0, 0.0), |m, p| (m.0 + p.0 / count, m.1 + p.1 / count));
    let spread = path.iter().map(|p| far(*p, middle)).fold(0.0, f64::max);
    // Small ones stay small, or trembling would be a shape.
    let scale = 1.0 / spread.max(size);
    path.map(|p| ((p.0 - middle.0) * scale, (p.1 - middle.1) * scale))
}

/// How far apart two are on average. Corners count more, as fingers go there on purpose.
fn apart(a: &[Point; POINTS], b: &[Point; POINTS]) -> f64 {
    a.iter().zip(b).map(|(a, b)| far(*a, *b)).sum::<f64>() / POINTS as f64
}

impl Words {
    /// The words that were probably drawn. `center` says where a letter is, and `key` how wide one is.
    pub fn guess_path(
        &self,
        path: &[Point],
        center: &dyn Fn(char) -> Option<Point>,
        key: f64,
        count: usize,
    ) -> Vec<Guess> {
        let (Some(first), Some(last)) = (path.first(), path.last()) else {
            return Vec::new();
        };
        let drawn_length = length(path);
        let drawn = even(path);
        let drawn_shape = shape(&drawn, key);
        // Cheaper than looking for each letter of each word
        let mut centers = std::collections::HashMap::new();
        for letter in &self.letters {
            centers.extend(center(*letter).map(|at| (*letter, at)));
        }
        let is_near = |letter: &char, at: &Point| {
            let center = centers.get(letter);
            center.is_some_and(|c| far(*c, *at) <= ENDS * key)
        };
        let mut found: Vec<(f32, usize)> = Vec::new();
        for (letter, range) in self.next(0..self.len(), 0) {
            if !is_near(&letter, first) {
                continue;
            }
            for index in range {
                let word = self.key(index);
                if word.len() < 2 || !word.last().is_some_and(|c| is_near(c, last)) {
                    continue;
                }
                let mut ideal: Vec<Point> = Vec::with_capacity(word.len());
                for letter in word {
                    match centers.get(letter) {
                        Some(at) if ideal.last() != Some(at) => ideal.push(*at),
                        Some(_) => {}
                        None => break,
                    }
                }
                if word.iter().any(|c| !centers.contains_key(c)) || ideal.len() < 2 {
                    continue;
                }
                let more = length(&ideal) - drawn_length;
                // Fingers cut corners, and make loops, but not that much.
                if more > 1.5 * key + 0.35 * drawn_length || -more > 2.0 * key + 0.45 * drawn_length
                {
                    continue;
                }
                let ideal = even(&ideal);
                let place = apart(&drawn, &ideal) / key / PLACE;
                if place > 4.5 {
                    continue;
                }
                let form = apart(&drawn_shape, &shape(&ideal, key)) / SHAPE * 3.0;
                let bad = (place * place + form * form) / 2.0;
                found.push((self.weight(index) * COMMON - 2.2 * bad as f32, index));
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.truncate(count);
        let guess = |(score, index): (f32, usize)| Guess {
            text: self.text(index).to_owned(),
            score,
            how: How::Corrected,
        };
        found.into_iter().map(guess).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::english;

    fn center(letter: char) -> Option<Point> {
        let rows = [("qwertyuiop", 0.5), ("asdfghjkl", 1.0), ("zxcvbnm", 2.0)];
        let mut rows = rows.iter().enumerate();
        rows.find_map(|(y, (row, left))| {
            let x = row.find(letter)?;
            Some(((x as f64 + left) * 39.0, (y as f64 + 0.5) * 54.0))
        })
    }

    /// What a hand draws: with rounded corners, many points, and always a bit off
    pub fn draw(word: &str, off: f64) -> Vec<Point> {
        let corners: Vec<Point> = word.chars().filter_map(center).collect();
        let mut path = Vec::new();
        for pair in corners.windows(2) {
            for i in 0..12 {
                let part = f64::from(i) / 12.0;
                let x = pair[0].0 + (pair[1].0 - pair[0].0) * part;
                let y = pair[0].1 + (pair[1].1 - pair[0].1) * part;
                path.push((x + off * (x / 17.0).sin(), y + off * (y / 11.0).cos()));
            }
        }
        path.extend(corners.last());
        // Rounded
        let round = |i: usize| {
            let part = &path[i.saturating_sub(3)..(i + 4).min(path.len())];
            let count = part.len() as f64;
            part.iter()
                .fold((0.0, 0.0), |s, p| (s.0 + p.0 / count, s.1 + p.1 / count))
        };
        (0..path.len()).map(round).collect()
    }

    #[test]
    fn words_that_are_drawn() {
        let words = english();
        for word in [
            "hello", "world", "because", "this", "that", "there", "home", "quite", "work",
        ] {
            for off in [0.0, 6.0, 10.0] {
                let found = words.guess_path(&draw(word, off), &center, 39.0, 3);
                let texts: Vec<&str> = found.iter().map(|g| g.text.as_str()).collect();
                assert_eq!(texts.first(), Some(&word), "{word} {off}: {texts:?}");
            }
        }
        assert!(words.guess_path(&[], &center, 39.0, 3).is_empty());
    }

    #[test]
    fn points_are_even() {
        let path = even(&[(0.0, 0.0), (10.0, 0.0), (10.0, 29.0)]);
        assert_eq!(path[0], (0.0, 0.0));
        assert!(far(path[POINTS - 1], (10.0, 29.0)) < 1e-6);
        assert!((far(path[3], path[4]) - 1.0).abs() < 1e-6);
    }
}
