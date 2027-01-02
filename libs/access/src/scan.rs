//! Using everything with one or two buttons (Switch Control), or only with a pointer that stays still (Dwell Control).

use std::time::{Duration, Instant};

pub type Place = [f64; 4];

/// Things that are about as high as each other are a row.
pub fn rows(places: &[Place]) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = (0..places.len()).collect();
    let middle = |i: usize| places[i][1] + places[i][3] / 2.0;
    order.sort_by(|a, b| middle(*a).total_cmp(&middle(*b)));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for i in order {
        let fits = rows.last().and_then(|r| r.first()).is_some_and(|first| {
            let least = places[*first][3].min(places[i][3]);
            (middle(i) - middle(*first)).abs() <= least / 2.0
        });
        match rows.last_mut().filter(|_| fits) {
            Some(row) => row.push(i),
            None => rows.push(vec![i]),
        }
    }
    for row in &mut rows {
        row.sort_by(|a, b| places[*a][0].total_cmp(&places[*b][0]));
    }
    rows
}

/// What is shown now
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum At {
    Row(usize),
    /// A row, and something in it
    Item(usize, usize),
}

/// Goes through rows, and then through what is in one. Small lists have no rows.
#[derive(Debug, Clone)]
pub struct Scanner {
    rows: Vec<Vec<usize>>,
    at: At,
    /// How often it has gone around without anyone doing something
    rounds: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chosen {
    /// It goes on in a row.
    Inside,
    Item(usize),
}

impl Scanner {
    pub fn new(places: &[Place]) -> Option<Self> {
        let mut rows = rows(places);
        if rows.is_empty() {
            return None;
        }
        if places.len() <= 5 || rows.len() == 1 {
            rows = vec![rows.concat()];
        }
        let at = if rows.len() == 1 {
            At::Item(0, 0)
        } else {
            At::Row(0)
        };
        Some(Self {
            rows,
            at,
            rounds: 0,
        })
    }

    /// Those that are marked now
    pub fn marked(&self) -> &[usize] {
        match self.at {
            At::Row(row) => &self.rows[row],
            At::Item(row, i) => &self.rows[row][i..=i],
        }
    }

    pub fn is_row(&self) -> bool {
        matches!(self.at, At::Row(_))
    }

    /// Returns `false` once it has gone around so often that nobody seems to be there.
    pub fn next(&mut self, most_rounds: u32) -> bool {
        match &mut self.at {
            At::Row(row) => {
                *row += 1;
                if *row == self.rows.len() {
                    *row = 0;
                    self.rounds += 1;
                }
            }
            At::Item(row, i) => {
                *i += 1;
                if *i == self.rows[*row].len() {
                    *i = 0;
                    self.rounds += 1;
                    // Back to the rows after going through one of them twice
                    if self.rows.len() > 1 && self.rounds >= 2 {
                        self.at = At::Row(*row);
                        self.rounds = 0;
                    }
                }
            }
        }
        self.rounds < most_rounds
    }

    pub fn back(&mut self) {
        match &mut self.at {
            At::Row(row) => *row = (*row + self.rows.len() - 1) % self.rows.len(),
            At::Item(row, i) => *i = (*i + self.rows[*row].len() - 1) % self.rows[*row].len(),
        }
    }

    pub fn choose(&mut self) -> Chosen {
        self.rounds = 0;
        match self.at {
            At::Row(row) => match self.rows[row].as_slice() {
                [only] => Chosen::Item(*only),
                _ => {
                    self.at = At::Item(row, 0);
                    Chosen::Inside
                }
            },
            At::Item(row, i) => Chosen::Item(self.rows[row][i]),
        }
    }
}

/// Any place, for what has no buttons: a line goes over the screen, and then another one the other way
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crosshair {
    around: Place,
    /// Pixels per second
    speed: f64,
    began: Instant,
    x: Option<f64>,
}

impl Crosshair {
    pub fn new(around: Place, speed: f64, now: Instant) -> Self {
        Self {
            around,
            speed: speed.max(1.0),
            began: now,
            x: None,
        }
    }

    /// Where the line is, and whether it is the one that goes from left to right
    pub fn line(&self, now: Instant) -> (f64, bool) {
        let is_first = self.x.is_none();
        let side = self.around[if is_first { 2 } else { 3 }].max(1.0);
        let gone = now.saturating_duration_since(self.began).as_secs_f64() * self.speed;
        // There and back
        let gone = gone % (2.0 * side);
        let at = if gone > side { 2.0 * side - gone } else { gone };
        (self.around[usize::from(!is_first)] + at, is_first)
    }

    /// Returns the place once both are chosen.
    pub fn choose(&mut self, now: Instant) -> Option<(f64, f64)> {
        let (at, _) = self.line(now);
        let Some(x) = self.x else {
            self.x = Some(at);
            self.began = now;
            return None;
        };
        Some((x, at))
    }

    pub fn chosen(&self) -> Option<f64> {
        self.x
    }
}

/// Clicks where the pointer stays for a while. After that, it has to go somewhere else first.
#[derive(Debug, Clone, Default)]
pub struct Dwell {
    since: Option<(f64, f64, Instant)>,
    is_done: bool,
}

/// It hasn't meant anything by staying so short.
const MEANT: Duration = Duration::from_millis(150);

impl Dwell {
    pub fn moved(&mut self, x: f64, y: f64, radius: f64, now: Instant) {
        let is_same = self
            .since
            .is_some_and(|(a, b, _)| (a - x).hypot(b - y) <= radius);
        if !is_same {
            self.since = Some((x, y, now));
            self.is_done = false;
        }
    }

    pub fn stop(&mut self) {
        self.is_done = true;
    }

    /// How much of the time is over, for showing it, or nothing
    pub fn progress(&self, takes: Duration, now: Instant) -> Option<f64> {
        let (.., since) = self.since.filter(|_| !self.is_done)?;
        let held = now.saturating_duration_since(since).checked_sub(MEANT)?;
        let rest = takes.saturating_sub(MEANT).as_secs_f64().max(0.01);
        Some((held.as_secs_f64() / rest).min(1.0))
    }

    /// Where to click, once
    pub fn click(&mut self, takes: Duration, now: Instant) -> Option<(f64, f64)> {
        let is_over = self.progress(takes, now).is_some_and(|p| p >= 1.0);
        let (x, y, _) = self.since.filter(|_| is_over)?;
        self.is_done = true;
        Some((x, y))
    }

    pub fn next(&self, takes: Duration) -> Option<Instant> {
        self.since
            .filter(|_| !self.is_done)
            .map(|(.., at)| at + takes.max(MEANT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_from_places() {
        let places = [
            [200.0, 12.0, 40.0, 20.0],
            [0.0, 10.0, 40.0, 24.0],
            [0.0, 60.0, 300.0, 200.0],
            [310.0, 150.0, 40.0, 20.0],
        ];
        assert_eq!(rows(&places), [vec![1, 0], vec![2, 3]]);
    }

    #[test]
    fn scanning() {
        let places: Vec<Place> = (0..9)
            .map(|i| [f64::from(i % 3) * 50.0, f64::from(i / 3) * 50.0, 40.0, 40.0])
            .collect();
        let mut scan = Scanner::new(&places).unwrap();
        assert_eq!(scan.marked(), [0, 1, 2]);
        scan.next(3);
        assert_eq!(scan.choose(), Chosen::Inside);
        scan.next(3);
        assert_eq!(scan.marked(), [4]);
        assert_eq!(scan.choose(), Chosen::Item(4));
        // Going through a row without choosing anything leads out of it.
        for _ in 0..5 {
            scan.next(3);
        }
        assert!(scan.is_row());
        assert!((0..20).any(|_| !scan.next(3)));
        assert!(Scanner::new(&[]).is_none());
        assert!(!Scanner::new(&places[..4]).unwrap().is_row());
    }

    #[test]
    fn lines() {
        let start = Instant::now();
        let at = |s: f64| start + Duration::from_secs_f64(s);
        let mut lines = Crosshair::new([100.0, 0.0, 1000.0, 500.0], 500.0, start);
        assert!((lines.line(at(1.0)).0 - 600.0).abs() < 1e-6);
        assert!((lines.line(at(3.0)).0 - 600.0).abs() < 1e-6);
        assert_eq!(lines.choose(at(1.0)), None);
        let (x, y) = lines.choose(at(1.5)).unwrap();
        assert!((x - 600.0).abs() < 1e-6 && (y - 250.0).abs() < 1e-6);
    }

    #[test]
    fn dwelling() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let takes = Duration::from_millis(1000);
        let mut dwell = Dwell::default();
        dwell.moved(10.0, 10.0, 8.0, at(0));
        dwell.moved(13.0, 12.0, 8.0, at(500));
        assert_eq!(dwell.click(takes, at(900)), None);
        assert_eq!(dwell.click(takes, at(1000)), Some((10.0, 10.0)));
        dwell.moved(11.0, 10.0, 8.0, at(1100));
        assert_eq!(dwell.click(takes, at(5000)), None);
        dwell.moved(100.0, 10.0, 8.0, at(5100));
        assert_eq!(dwell.progress(takes, at(5200)), None);
        assert!(dwell.click(takes, at(6100)).is_some());
    }
}
