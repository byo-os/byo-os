//! Threads that draw the map from the data of its tiles.
//!
//! The main loop says which tiles can be seen, and gives the data as soon as it is there. What can't be seen any
//! more before its turn has come is never drawn. Several tiles have the same data, and it stays here for as long
//! as it may be needed, also for the names.
//!
//! A program with several maps has one of these for each, and all of them share the threads.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use byo_kit::icons::Picture;

use crate::mesh::Mesh;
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
    /// The same for [`Part::Walls`]
    pub walls: Option<Mesh>,
}

struct Held {
    shapes: Arc<Shapes>,
    used: u64,
}

type Tell = Arc<dyn Fn(Painted) + Send + Sync>;

/// That of one map
#[derive(Default)]
struct Work {
    look: Look,
    /// Which part has them
    houses: Option<Part>,
    generation: u64,
    visible: Vec<Tile>,
    data: HashMap<Tile, Held>,
    /// What was drawn, or is being drawn
    done: HashSet<(Tile, Part)>,
    time: u64,
}

/// That of all maps
#[derive(Default)]
struct Queue {
    clients: BTreeMap<u64, (Work, Tell)>,
    last: u64,
    /// The map that had its turn last
    turn: u64,
}

impl Queue {
    fn join(&mut self, tell: Tell) -> u64 {
        self.last += 1;
        self.clients.insert(self.last, (Work::default(), tell));
        self.last
    }

    /// One map after the other, so that none waits for all of another one
    fn next(&mut self) -> Option<(Job, Tell)> {
        let after = self.clients.range(self.turn + 1..);
        let all = after.chain(self.clients.range(..=self.turn));
        let turns: Vec<u64> = all.map(|(id, _)| *id).collect();
        turns.into_iter().find_map(|id| {
            let (work, tell) = self.clients.get_mut(&id)?;
            let job = work.next()?;
            self.turn = id;
            Some((job, tell.clone()))
        })
    }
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
        let parts = [Some(Part::Ground), self.houses].into_iter().flatten();
        let all = parts.flat_map(|part| self.visible.iter().map(move |tile| (*tile, part)));
        let (tile, part, shapes) = { all }.find_map(|(tile, part)| {
            if part != Part::Ground && tile.z < HOUSES_FROM {
                return None;
            }
            let source = tile.source();
            // There is one mesh for all tiles that are made from the same data.
            let tile = if part == Part::Walls { source } else { tile };
            if self.done.contains(&(tile, part)) {
                return None;
            }
            Some((tile, part, self.data.get(&source)?.shapes.clone()))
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

type Shared = Arc<(Mutex<Queue>, Condvar)>;

fn lock(shared: &Shared) -> MutexGuard<'_, Queue> {
    shared.0.lock().expect("nobody panics with it")
}

pub struct Painters {
    shared: Shared,
    id: u64,
}

/// As many as there are processors, but not all of them, as the compositor needs one, too
pub fn count() -> usize {
    let all = std::thread::available_parallelism().map_or(2, usize::from);
    (all - 1).clamp(1, MOST)
}

impl Painters {
    /// With none, nothing is ever drawn, as in tests.
    pub fn new(count: usize, tell: impl Fn(Painted) + Send + Sync + 'static) -> Self {
        let shared = Shared::default();
        for _ in 0..count {
            let shared = shared.clone();
            std::thread::spawn(move || work(&shared));
        }
        let id = lock(&shared).join(Arc::new(tell));
        Self { shared, id }
    }

    /// For another map of the same program
    pub fn another(&self, tell: impl Fn(Painted) + Send + Sync + 'static) -> Self {
        let id = lock(&self.shared).join(Arc::new(tell));
        Self {
            shared: self.shared.clone(),
            id,
        }
    }

    fn change<T>(&self, change: impl FnOnce(&mut Work) -> T) -> T {
        let mut queue = lock(&self.shared);
        let (work, _) = queue.clients.get_mut(&self.id).expect("it has joined");
        change(work)
    }

    /// Returns the number that everything drawn from now on has.
    pub fn use_look(&self, look: Look) -> u64 {
        self.change(|work| {
            if work.look != look {
                work.look = look;
                work.generation += 1;
                work.done.clear();
                self.shared.1.notify_all();
            }
            work.generation
        })
    }

    /// `part` says how, if at all.
    pub fn show_houses(&self, part: Option<Part>) {
        self.change(|work| {
            if work.houses != part {
                work.houses = part;
                self.shared.1.notify_all();
            }
        });
    }

    /// All data is from somewhere else now.
    pub fn clear(&self) {
        self.change(|work| {
            work.data.clear();
            work.done.clear();
            work.generation += 1;
        });
    }

    pub fn put(&self, source: Tile, shapes: Arc<Shapes>) {
        self.change(|work| {
            let used = work.time;
            let old = work.data.insert(source, Held { shapes, used });
            // If it was only thrown away in the meantime, the pictures are still good.
            if old.is_some() {
                work.done.retain(|(tile, part)| match part {
                    Part::Walls => *tile != source,
                    _ => tile.source() != source,
                });
            }
        });
        self.shared.1.notify_all();
    }

    pub fn get(&self, source: Tile) -> Option<Arc<Shapes>> {
        self.change(|work| work.data.get(&source).map(|h| h.shapes.clone()))
    }

    /// These can be seen now. The first ones are the most important. Returns whose data isn't here any more.
    pub fn want(&self, visible: Vec<Tile>) -> Vec<Tile> {
        self.change(|work| {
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
        })
    }

    /// None of the pictures is in memory any more.
    pub fn forget_all(&self) {
        self.change(|work| work.done.clear());
        self.shared.1.notify_all();
    }

    /// Its picture isn't in memory any more.
    pub fn forget(&self, tile: Tile, part: Part) {
        self.change(|work| work.done.remove(&(tile, part)));
    }

    /// For tests
    pub fn wanted(&self) -> Vec<Tile> {
        self.change(|work| work.visible.clone())
    }
}

impl Drop for Painters {
    fn drop(&mut self) {
        let mut queue = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        queue.clients.remove(&self.id);
    }
}

fn work(shared: &Shared) {
    loop {
        let mut queue = lock(shared);
        let (job, tell) = loop {
            match queue.next() {
                Some(next) => break next,
                None => queue = shared.1.wait(queue).expect("nobody panics with it"),
            }
        };
        drop(queue);
        let is_mesh = job.part == Part::Walls;
        let picture = match is_mesh {
            true => None,
            false => paint::draw(job.part, &job.shapes, job.tile, job.look),
        };
        tell(Painted {
            tile: job.tile,
            part: job.part,
            generation: job.generation,
            picture,
            walls: is_mesh.then(|| Mesh::new(&job.shapes.houses)),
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
        lock(&painters.shared).next().map(|(j, _)| (j.tile, j.part))
    }

    #[test]
    fn what_comes_next() {
        let painters = Painters::new(0, |_| ());
        painters.show_houses(Some(Part::Houses));
        painters.want(vec![tile(16, 0), tile(16, 9), tile(16, 1)]);
        assert_eq!(take(&painters), None, "there is no data yet");
        painters.put(tile(14, 0), Arc::default());
        assert_eq!(take(&painters), Some((tile(16, 0), Part::Ground)));
        assert_eq!(take(&painters), Some((tile(16, 1), Part::Ground)));
        assert_eq!(take(&painters), Some((tile(16, 0), Part::Houses)));
        painters.show_houses(None);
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
    fn one_mesh_for_all_with_the_same_data() {
        let painters = Painters::new(0, |_| ());
        painters.show_houses(Some(Part::Walls));
        painters.want(vec![tile(16, 0), tile(16, 1), tile(14, 0)]);
        painters.put(tile(14, 0), Arc::default());
        let all: Vec<_> = std::iter::from_fn(|| take(&painters)).collect();
        let ground = [tile(16, 0), tile(16, 1)].map(|t| (t, Part::Ground));
        assert_eq!(all, [ground[0], ground[1], (tile(14, 0), Part::Walls)]);
        painters.put(tile(14, 0), Arc::default());
        assert_eq!(std::iter::from_fn(|| take(&painters)).count(), 3);
        painters.forget_all();
        assert_eq!(std::iter::from_fn(|| take(&painters)).count(), 3);
    }

    #[test]
    fn several_maps() {
        let one = Painters::new(0, |_| ());
        let other = one.another(|_| ());
        for (painters, x) in [(&one, 0), (&other, 8)] {
            painters.want(vec![tile(16, x), tile(16, x + 1)]);
            painters.put(tile(14, x / 4), Arc::default());
        }
        let all: Vec<_> = std::iter::from_fn(|| take(&one))
            .map(|(t, _)| t.x)
            .collect();
        assert_eq!(all, [0, 8, 1, 9], "each has its turn");
        assert!(one.get(tile(14, 2)).is_none());
        drop(other);
        one.forget_all();
        assert_eq!(std::iter::from_fn(|| take(&one)).count(), 2);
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
