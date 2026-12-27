//! Threads that draw the map from the data of its tiles.
//!
//! The main loop says which tiles can be seen, and gives the data as soon as it is there. What can't be seen any
//! more before its turn has come is never drawn. Several tiles have the same data, and it stays here for as long
//! as it may be needed, also for the names.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use byo_kit::icons::Picture;

use crate::paint::{self, Look, Part};
use crate::shapes::Shapes;
use crate::style::HOUSES_FROM;
use crate::tiles::Tile;

/// How many tiles with data are kept, besides those that can be seen
const KEPT: usize = 40;
/// More threads than this don't help, as the pictures have to be sent one after the other.
const MOST: usize = 4;

/// Something was drawn.
pub struct Painted {
    pub tile: Tile,
    pub part: Part,
    pub generation: u64,
    /// There is none if there is nothing to see.
    pub picture: Option<Picture>,
}

struct Held {
    shapes: Arc<Shapes>,
    used: u64,
}

#[derive(Default)]
struct Work {
    look: Look,
    has_houses: bool,
    generation: u64,
    visible: Vec<Tile>,
    data: HashMap<Tile, Held>,
    /// What was drawn, or is being drawn
    done: HashSet<(Tile, Part)>,
    time: u64,
}

struct Job {
    tile: Tile,
    part: Part,
    shapes: Arc<Shapes>,
    look: Look,
    generation: u64,
}

impl Work {
    /// The ground of all tiles is first.
    fn next(&mut self) -> Option<Job> {
        let parts = [Part::Ground, Part::Houses].into_iter();
        let parts = parts.filter(|p| *p == Part::Ground || self.has_houses);
        let all = parts.flat_map(|part| self.visible.iter().map(move |tile| (*tile, part)));
        let (tile, part, shapes) = { all }.find_map(|(tile, part)| {
            let is_empty = part == Part::Houses && tile.z < HOUSES_FROM;
            if is_empty || self.done.contains(&(tile, part)) {
                return None;
            }
            Some((tile, part, self.data.get(&tile.source())?.shapes.clone()))
        })?;
        self.done.insert((tile, part));
        Some(Job {
            tile,
            part,
            shapes,
            look: self.look,
            generation: self.generation,
        })
    }
}

type Shared = Arc<(Mutex<Work>, Condvar)>;

fn lock(shared: &Shared) -> MutexGuard<'_, Work> {
    shared.0.lock().expect("nobody panics with it")
}

pub struct Painters {
    shared: Shared,
}

/// As many as there are processors, but not all of them, as the compositor needs one, too
pub fn count() -> usize {
    let all = std::thread::available_parallelism().map_or(2, usize::from);
    (all - 1).clamp(1, MOST)
}

impl Painters {
    /// With none, nothing is ever drawn, as in tests.
    pub fn new(count: usize, tell: impl Fn(Painted) + Clone + Send + 'static) -> Self {
        let shared = Shared::default();
        for _ in 0..count {
            let (shared, tell) = (shared.clone(), tell.clone());
            std::thread::spawn(move || work(&shared, tell));
        }
        Self { shared }
    }

    /// Returns the number that everything drawn from now on has.
    pub fn use_look(&self, look: Look) -> u64 {
        let mut work = lock(&self.shared);
        if work.look != look {
            work.look = look;
            work.generation += 1;
            work.done.clear();
            self.shared.1.notify_all();
        }
        work.generation
    }

    pub fn show_houses(&self, has_houses: bool) {
        let mut work = lock(&self.shared);
        if work.has_houses != has_houses {
            work.has_houses = has_houses;
            self.shared.1.notify_all();
        }
    }

    /// All data is from somewhere else now.
    pub fn clear(&self) {
        let mut work = lock(&self.shared);
        work.data.clear();
        work.done.clear();
        work.generation += 1;
    }

    pub fn put(&self, source: Tile, shapes: Arc<Shapes>) {
        let mut work = lock(&self.shared);
        let used = work.time;
        let old = work.data.insert(source, Held { shapes, used });
        // If it was only thrown away in the meantime, the pictures are still good.
        if old.is_some() {
            work.done.retain(|(tile, _)| tile.source() != source);
        }
        self.shared.1.notify_all();
    }

    pub fn get(&self, source: Tile) -> Option<Arc<Shapes>> {
        lock(&self.shared)
            .data
            .get(&source)
            .map(|h| h.shapes.clone())
    }

    /// These can be seen now. The first ones are the most important. Returns whose data isn't here any more.
    pub fn want(&self, visible: Vec<Tile>) -> Vec<Tile> {
        let mut work = lock(&self.shared);
        if work.visible == visible {
            return Vec::new();
        }
        work.time += 1;
        let time = work.time;
        for tile in &visible {
            if let Some(held) = work.data.get_mut(&tile.source()) {
                held.used = time;
            }
        }
        work.visible = visible;
        self.shared.1.notify_all();
        let many = work.data.len().saturating_sub(KEPT);
        if many == 0 {
            return Vec::new();
        }
        let old = work.data.iter().filter(|(_, held)| held.used < time);
        let mut old: Vec<(u64, Tile)> = old.map(|(tile, held)| (held.used, *tile)).collect();
        old.sort();
        let gone: Vec<Tile> = old.into_iter().take(many).map(|(_, tile)| tile).collect();
        gone.iter().for_each(|tile| drop(work.data.remove(tile)));
        gone
    }

    /// Its picture isn't in memory any more.
    pub fn forget(&self, tile: Tile, part: Part) {
        lock(&self.shared).done.remove(&(tile, part));
    }

    #[cfg(test)]
    pub fn wanted(&self) -> Vec<Tile> {
        lock(&self.shared).visible.clone()
    }
}

fn work(shared: &Shared, tell: impl Fn(Painted)) {
    loop {
        let mut work = lock(shared);
        let job = loop {
            match work.next() {
                Some(job) => break job,
                None => work = shared.1.wait(work).expect("nobody panics with it"),
            }
        };
        drop(work);
        let picture = paint::draw(job.part, &job.shapes, job.tile, job.look);
        tell(Painted {
            tile: job.tile,
            part: job.part,
            generation: job.generation,
            picture,
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    fn tile(z: u8, x: i64) -> Tile {
        Tile { z, x, y: 0 }
    }

    fn take(painters: &Painters) -> Option<(Tile, Part)> {
        lock(&painters.shared).next().map(|j| (j.tile, j.part))
    }

    #[test]
    fn what_comes_next() {
        let painters = Painters::new(0, |_| ());
        painters.show_houses(true);
        painters.want(vec![tile(16, 0), tile(16, 9), tile(16, 1)]);
        assert_eq!(take(&painters), None, "there is no data yet");
        painters.put(tile(14, 0), Arc::default());
        assert_eq!(take(&painters), Some((tile(16, 0), Part::Ground)));
        assert_eq!(take(&painters), Some((tile(16, 1), Part::Ground)));
        assert_eq!(take(&painters), Some((tile(16, 0), Part::Houses)));
        painters.show_houses(false);
        assert_eq!(take(&painters), None);

        painters.forget(tile(16, 1), Part::Ground);
        assert_eq!(take(&painters), Some((tile(16, 1), Part::Ground)));
        // Newer data
        painters.put(tile(14, 0), Arc::default());
        assert_eq!(take(&painters), Some((tile(16, 0), Part::Ground)));
        let look = Look {
            scale: 2.0,
            ..Look::default()
        };
        let old = painters.use_look(Look::default());
        assert_ne!(painters.use_look(look), old);
        assert_eq!(take(&painters), Some((tile(16, 0), Part::Ground)));
    }

    #[test]
    fn not_too_much_data() {
        let painters = Painters::new(0, |_| ());
        painters.want(vec![tile(5, 1000)]);
        for x in 0..KEPT as i64 + 5 {
            painters.put(tile(4, x), Arc::default());
        }
        let gone = painters.want(vec![tile(5, 0)]);
        assert_eq!(gone, (1..6).map(|x| tile(4, x)).collect::<Vec<_>>());
        assert!(painters.get(tile(4, 0)).is_some(), "it can be seen");
        assert!(painters.get(tile(4, 1)).is_none());
    }

    #[test]
    fn threads() {
        let (sender, painted) = mpsc::channel();
        let painters = Painters::new(2, move |p| drop(sender.send(p)));
        painters.want(vec![tile(3, 0), tile(3, 1)]);
        painters.put(tile(2, 0), Arc::default());
        for _ in 0..2 {
            let one = painted.recv().unwrap();
            assert_eq!(one.part, Part::Ground);
            assert_eq!(one.picture.unwrap().width, 1, "there is nothing on it");
        }
    }
}
