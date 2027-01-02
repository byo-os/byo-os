//! The map as one picture that the GPU has drawn, on a thread of its own.
//!
//! The main loop knows what the thread has, and tells it what is new, what isn't needed any more, and what the map should
//! look like. The names and pins in front of the picture are always those for the camera that it was drawn with. So
//! while one is drawn, no other one is wanted, and the next one has whatever has changed in the meantime.
//!
//! If anything goes wrong, all of this is thrown away, and the map is drawn as it is without a GPU.

use std::collections::{BTreeSet, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use byo::Prop;
use byo_kit::icons::Picture;
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::{get, number};

use crate::drawings::Drawing;
use crate::geo::{Camera, Point};
use crate::gpu::{Devices, Gpu, Shot};
use crate::handover::{Formats, Handover};
use crate::ids::Ids;
use crate::mesh::{self, Mesh};
use crate::paint::Part;
use crate::style::HOUSES_FROM;
use crate::tiles::{self, Tile};

/// The view that it is in
const VIEW: &str = "scene";
const PICTURE: &str = "scene-picture";
const BUFFER: &str = "scene-pixels";
/// How much the GPU may keep, in bytes, if there is only one map
const KEPT: usize = 192 << 20;
/// What each needs besides, so that empty ones are thrown away, too
const SMALL: usize = 1 << 10;
/// Houses that are so many pixels outside of the window can still be high enough to be seen.
const AROUND: f64 = 64.0;
/// If the compositor says nothing for this long, it doesn't need what it was given any more, or has never got it.
const PATIENCE: Duration = Duration::from_secs(1);
/// So many pictures in a row can't be read before we give up.
const TRIES: u32 = 4;

type At = (f64, f64);

/// What draws the map, from `BYO_MAPS_RENDERER`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Renderer {
    /// The GPU, if there is one
    Auto,
    /// Also if it is only software
    Gpu,
    Cpu,
}

impl Renderer {
    pub fn by_name(name: &str) -> Self {
        match name {
            "gpu" => Self::Gpu,
            "cpu" => Self::Cpu,
            _ => Self::Auto,
        }
    }
}

pub enum News {
    /// It works, so the map can be turned now.
    Ready,
    Drawn(Drawn),
    Failed(String),
}

/// A picture that is finished
pub struct Drawn {
    pub shot: Shot,
    /// Those of its `buffer`
    pub props: Vec<Prop>,
}

enum Order {
    Picture(Tile, Picture),
    Houses(Tile, Mesh),
    Route(Vec<Point>),
    Drawings(Vec<Drawing>),
    Forget(Tile, Part),
    Clear,
    /// The compositor can't use memory of the GPU.
    Copy,
}

#[derive(Default)]
struct Work {
    orders: Vec<Order>,
    shot: Option<Shot>,
    /// The compositor has read all frames up to this one.
    released: u64,
    /// Nobody needs the thread any more.
    is_over: bool,
}

type Shared = Arc<(Mutex<Work>, Condvar)>;

fn lock(shared: &Shared) -> MutexGuard<'_, Work> {
    shared.0.lock().expect("nobody panics with it")
}

/// The thread ends with this one.
#[derive(Default)]
struct Mine {
    shared: Shared,
}

impl std::ops::Deref for Mine {
    type Target = Shared;

    fn deref(&self) -> &Shared {
        &self.shared
    }
}

impl Drop for Mine {
    fn drop(&mut self) {
        // It may have failed.
        let mut work = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        work.is_over = true;
        self.shared.1.notify_one();
    }
}

/// Something that the thread has
struct Held {
    /// There is nothing to see on it otherwise.
    is_full: bool,
    size: usize,
    used: u64,
}

#[derive(Default)]
pub struct Stage {
    ids: Ids,
    /// How much it may keep, if there are other maps
    kept: Option<usize>,
    /// Whether the map is drawn like this
    is_on: bool,
    shared: Mine,
    begin: Option<Box<dyn FnOnce(Formats)>>,
    held: HashMap<(Tile, Part), Held>,
    time: u64,
    version: u64,
    /// What the last picture is of, or the one that is drawn now
    wanted: Option<Shot>,
    is_drawing: bool,
    /// The camera and the size of the window for what is on the screen
    shown: Option<(Camera, At)>,
    /// How many the compositor couldn't read, since the last one that it could
    failures: u32,
}

impl Stage {
    /// It starts as soon as [`Stage::begin`] is called.
    pub fn new(
        ids: Ids,
        renderer: Renderer,
        devices: &Devices,
        tell: impl Fn(News) + Send + 'static,
    ) -> Self {
        if renderer == Renderer::Cpu {
            return Self::off(ids);
        }
        let devices = devices.clone();
        let shared = Shared::default();
        let own = shared.clone();
        let begin = move |formats: Formats| {
            std::thread::spawn(move || {
                let allows_software = renderer == Renderer::Gpu;
                // Drivers aren't ours, and what they say can be a surprise.
                let work = || work(&own, &formats, allows_software, &devices, &tell);
                let result = catch_unwind(AssertUnwindSafe(work));
                let result = result.unwrap_or_else(|_| Err("it has panicked".into()));
                if let Err(error) = result {
                    tell(News::Failed(error));
                }
            });
        };
        Self {
            ids,
            is_on: true,
            shared: Mine { shared },
            begin: Some(Box::new(begin)),
            ..Self::default()
        }
    }

    /// Nothing is drawn like this, or not yet.
    pub fn off(ids: Ids) -> Self {
        Self {
            ids,
            ..Self::default()
        }
    }

    /// One that never draws, for tests
    pub fn idle() -> Self {
        Self {
            is_on: true,
            ..Self::default()
        }
    }

    /// What it may keep, from 0 to 1, as there can be other maps
    pub fn use_share(&mut self, share: f64) {
        self.kept = Some((KEPT as f64 * share) as usize);
    }

    /// The `buffer` with its picture
    pub fn buffer(&self) -> String {
        self.ids.of(BUFFER)
    }

    /// The view that it is in, with what is shown now
    pub fn window(&self, page: &mut Page) {
        let class = "absolute left-0 top-0 w-0 h-0";
        page.view(&self.ids.of(VIEW), class, |page| {
            if let Some((_, size)) = self.shown() {
                self.put_view(size, page);
            }
        });
    }

    fn put_view(&self, size: At, page: &mut Page) {
        let props = [
            val("class", "absolute left-0 top-0 pointer-events-none"),
            val("width", size.0.to_string()),
            val("height", size.1.to_string()),
            val("background-image", format!("$buf({})", self.buffer())),
        ];
        page.put("view", &self.ids.of(PICTURE), &props);
    }

    pub fn is_on(&self) -> bool {
        self.is_on
    }

    /// A picture comes soon.
    pub fn is_drawing(&self) -> bool {
        self.is_drawing
    }

    /// Whether it still has to know what the GPU of the compositor can use
    pub fn waits(&self) -> bool {
        self.begin.is_some()
    }

    pub fn begin(&mut self, formats: Formats) {
        if let Some(begin) = self.begin.take() {
            begin(formats);
        }
    }

    fn order(&self, order: Order) {
        if !self.is_on {
            return;
        }
        lock(&self.shared).orders.push(order);
        self.shared.1.notify_one();
    }

    fn put(&mut self, tile: Tile, part: Part, size: Option<usize>) {
        let held = Held {
            is_full: size.is_some(),
            size: size.unwrap_or(0),
            used: self.time,
        };
        self.held.insert((tile, part), held);
        self.version += 1;
    }

    /// There may be none for a tile.
    pub fn put_picture(&mut self, tile: Tile, picture: Option<Picture>) {
        // With the smaller ones for far away
        let size = picture.as_ref().map(|p| p.rgba.len() * 4 / 3);
        self.put(tile, Part::Ground, size);
        self.order(match picture {
            Some(picture) => Order::Picture(tile, picture),
            None => Order::Forget(tile, Part::Ground),
        });
    }

    pub fn put_houses(&mut self, tile: Tile, mesh: Mesh) {
        let size = mesh.corners.len() * mesh::CORNER as usize
            + mesh.triangles.len() * 12
            + mesh.sides.len() * mesh::SIDE as usize;
        self.put(tile, Part::Walls, (size > 0).then_some(size));
        self.order(Order::Houses(tile, mesh));
    }

    pub fn set_route(&mut self, line: Vec<Point>) {
        self.version += 1;
        self.order(Order::Route(line));
    }

    /// Lines and areas of an app
    pub fn set_drawings(&mut self, all: Vec<Drawing>) {
        self.version += 1;
        self.order(Order::Drawings(all));
    }

    /// Everything is for something else now.
    pub fn clear(&mut self) {
        self.held.clear();
        self.version += 1;
        self.order(Order::Clear);
    }

    /// They have other colors soon. Until then, those that can be seen stay.
    pub fn clear_unseen(&mut self) {
        let time = self.time;
        let gone = self.held.extract_if(|_, held| held.used < time);
        let gone: Vec<_> = gone.map(|(key, _)| key).collect();
        for (tile, part) in gone {
            self.order(Order::Forget(tile, part));
        }
    }

    /// Those that haven't been seen for the longest time, if there are too many
    pub fn forget(&mut self) -> Vec<(Tile, Part)> {
        let mut size: usize = self.held.values().map(|h| h.size + SMALL).sum();
        let kept = self.kept.unwrap_or(KEPT);
        if size <= kept {
            return Vec::new();
        }
        let old = self.held.iter().filter(|(_, held)| held.used < self.time);
        let mut old: Vec<_> = old.map(|(key, held)| (held.used, *key)).collect();
        old.sort_by_key(|(used, (tile, _))| (*used, *tile));
        let mut gone = Vec::new();
        for (_, key) in old {
            // Some more, so that this isn't needed for each new one
            if size <= kept / 4 * 3 {
                break;
            }
            size -= self.held.remove(&key).map_or(0, |h| h.size + SMALL);
            self.order(Order::Forget(key.0, key.1));
            gone.push(key);
        }
        gone
    }

    fn is_full(&self, tile: Tile, part: Part) -> bool {
        let held = self.held.get(&(tile.wrapped(), part));
        held.is_some_and(|h| h.is_full)
    }

    /// Have the map drawn, if it wouldn't look the same as what there is, and no other one is drawn now. Which tiles there
    /// are is filled in here. `most` is the highest level.
    pub fn want(&mut self, mut shot: Shot, most: u8, has_houses: bool) {
        if !self.is_on || self.is_drawing {
            return;
        }
        self.time += 1;
        let (camera, size) = (shot.camera, shot.size);
        let visible = tiles::seen(&camera, size, 0.0, most);
        let ground = tiles::shown(&visible, |t| self.is_full(t, Part::Ground));
        let around = match has_houses {
            true => tiles::seen(&camera, size, AROUND, most),
            false => Vec::new(),
        };
        let around = around.into_iter().filter(|t| t.z >= HOUSES_FROM);
        let mut walls: BTreeSet<Tile> = around.map(Tile::source).collect();
        let used = visible.iter().chain(&ground).map(|t| (*t, Part::Ground));
        for (tile, part) in used.chain(walls.iter().map(|t| (*t, Part::Walls))) {
            if let Some(held) = self.held.get_mut(&(tile.wrapped(), part)) {
                held.used = self.time;
            }
        }
        walls.retain(|t| self.is_full(*t, Part::Walls));
        // They are sorted, so larger ones are behind those that are more exact.
        shot.ground = ground.into_iter().collect();
        shot.walls = walls.into_iter().collect();
        shot.version = self.version;
        if self.wanted.as_ref() == Some(&shot) {
            return;
        }
        self.wanted = Some(shot.clone());
        self.is_drawing = true;
        lock(&self.shared).shot = Some(shot);
        self.shared.1.notify_one();
    }

    /// The same, for tests
    pub fn wanted(&self) -> Option<&Shot> {
        self.wanted.as_ref()
    }

    /// Show a new picture. What is in front of it has to be sent together with that.
    pub fn show(&mut self, drawn: &Drawn, page: &mut Page) {
        self.is_drawing = false;
        page.put("buffer", &self.buffer(), &drawn.props);
        let Shot { camera, size, .. } = drawn.shot;
        if self.shown.is_none_or(|(_, old)| old != size) {
            page.patch_with("view", &self.ids.of(VIEW), |page| self.put_view(size, page));
        }
        self.shown = Some((camera, size));
    }

    /// What is on the screen now
    pub fn shown(&self) -> Option<(Camera, At)> {
        self.shown.filter(|_| self.is_on)
    }

    /// The compositor has read a picture, or couldn't. Returns an error if it never can.
    pub fn release(&mut self, props: &[Prop]) -> Result<(), String> {
        let frame = number(props, "frame").unwrap_or(0.0) as u64;
        {
            let mut work = lock(&self.shared);
            work.released = work.released.max(frame);
        }
        self.shared.1.notify_one();
        let Some(error) = get(props, "error") else {
            self.failures = 0;
            return Ok(());
        };
        tracing::warn!("the compositor can't read the map: {error}");
        self.failures += 1;
        if self.failures >= TRIES {
            return Err(error.to_owned());
        }
        self.order(Order::Copy);
        self.version += 1;
        Ok(())
    }

    /// Without a GPU from now on
    pub fn stop(&mut self, page: &mut Page) {
        if self.shown.is_some() {
            page.remove("view", &self.ids.of(PICTURE));
            page.remove("buffer", &self.buffer());
        }
        *self = Self {
            ids: std::mem::take(&mut self.ids),
            kept: self.kept,
            ..Self::default()
        };
    }
}

/// What to do next, once there is something, and which frames the compositor doesn't need any more
type Next = (Vec<Order>, Option<Shot>, u64);

/// There is none if it is over.
fn next(shared: &Shared, handover: &mut Handover) -> Option<Next> {
    let mut work = lock(shared);
    while !work.is_over {
        let released = work.released;
        let is_free = handover.has_space(released);
        if !work.orders.is_empty() || (work.shot.is_some() && is_free) {
            let shot = work.shot.take_if(|_| is_free);
            return Some((std::mem::take(&mut work.orders), shot, released));
        }
        if work.shot.is_none() {
            work = shared.1.wait(work).expect("nobody panics with it");
            continue;
        }
        let result = shared.1.wait_timeout(work, PATIENCE);
        let (new, result) = result.expect("nobody panics with it");
        work = new;
        if result.timed_out() {
            handover.forget_all();
        }
    }
    None
}

fn work(
    shared: &Shared,
    formats: &Formats,
    allows_software: bool,
    devices: &Devices,
    tell: &impl Fn(News),
) -> Result<(), String> {
    let device = devices.get(allows_software, |adapter| formats.is_same(adapter))?;
    let mut gpu = Gpu::new(device)?;
    let mut handover = Handover::new(&gpu, formats);
    tell(News::Ready);
    while let Some((orders, shot, released)) = next(shared, &mut handover) {
        for order in orders {
            match order {
                Order::Picture(tile, picture) => gpu.put_picture(tile, &picture),
                Order::Houses(tile, mesh) => gpu.put_houses(tile, &mesh),
                Order::Route(line) => gpu.put_route(&line),
                Order::Drawings(all) => gpu.put_drawings(&all),
                Order::Forget(tile, Part::Ground) => gpu.forget_picture(tile),
                Order::Forget(tile, _) => gpu.forget_houses(tile),
                Order::Clear => gpu.clear(),
                Order::Copy if handover.shares_memory() => handover.copy_from_now_on(),
                Order::Copy => {}
            }
        }
        let Some(shot) = shot else {
            // What was put there is sent to the GPU now, and not all at once later.
            gpu.queue.submit(None);
            gpu.check()?;
            continue;
        };
        let (commands, picture) = gpu.draw(&shot);
        let props = handover.send(&gpu, commands, &picture, released)?;
        tell(News::Drawn(Drawn { shot, props }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use byo_kit::out::flag;

    use super::*;
    use crate::style::Theme;

    const SIZE: At = (512.0, 256.0);

    fn want(stage: &mut Stage, camera: Camera) {
        let shot = Shot {
            camera,
            size: SIZE,
            scale: 1.0,
            theme: Theme::default(),
            accent: [0; 3],
            has_heights: true,
            is_slanted: false,
            ground: Vec::new(),
            walls: Vec::new(),
            version: 0,
        };
        stage.want(shot, 20, true);
    }

    fn camera(zoom: f64) -> Camera {
        Camera {
            x: 0.5,
            y: 0.5,
            zoom,
            ..Camera::default()
        }
    }

    /// What the thread would get now
    fn take(stage: &Stage) -> Option<Shot> {
        lock(&stage.shared).shot.take()
    }

    fn show(stage: &mut Stage, shot: Shot) {
        let props = Vec::new();
        stage.show(&Drawn { shot, props }, &mut Page::new(()));
    }

    fn picture() -> Option<Picture> {
        Some(Picture {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        })
    }

    #[test]
    fn nothing_is_drawn_twice() {
        let mut stage = Stage::idle();
        want(&mut stage, camera(3.0));
        let shot = take(&stage).unwrap();
        assert!(shot.ground.is_empty());
        // Everything until it is there is in the next one.
        want(&mut stage, camera(3.1));
        want(&mut stage, camera(3.2));
        assert!(take(&stage).is_none());
        show(&mut stage, shot);
        assert_eq!(stage.shown(), Some((camera(3.0), SIZE)));
        want(&mut stage, camera(3.2));
        let shot = take(&stage).unwrap();
        assert_eq!(shot.camera, camera(3.2));
        show(&mut stage, shot);
        want(&mut stage, camera(3.2));
        assert!(take(&stage).is_none(), "nothing has changed");
        assert!(!stage.is_drawing());

        let tile = Tile { z: 3, x: 4, y: 4 };
        stage.put_picture(tile, picture());
        want(&mut stage, camera(3.2));
        let shot = take(&stage).unwrap();
        assert_eq!(shot.ground, [tile]);
        show(&mut stage, shot);
        want(&mut stage, camera(3.2));
        assert!(take(&stage).is_none());
        stage.set_route(vec![Point { x: 0.5, y: 0.5 }; 2]);
        want(&mut stage, camera(3.2));
        assert!(take(&stage).is_some());
    }

    #[test]
    fn houses_are_there_once() {
        let mut stage = Stage::idle();
        let near = camera(17.0);
        let source = tiles::seen(&near, SIZE, 0.0, 20)[0].source();
        let mesh = Mesh {
            corners: vec![[0; 4]; 3],
            triangles: vec![[0, 1, 2]],
            sides: vec![[0; 8]; 3],
        };
        stage.put_houses(source, mesh);
        stage.put_houses(Tile { z: 14, x: 0, y: 0 }, Mesh::default());
        want(&mut stage, near);
        assert_eq!(take(&stage).unwrap().walls, [source]);
        let mut stage = Stage::idle();
        want(&mut stage, camera(14.0));
        assert!(take(&stage).unwrap().walls.is_empty());
    }

    #[test]
    fn too_many_pictures() {
        let mut stage = Stage::idle();
        for x in 0..4 {
            let mut picture = picture().unwrap();
            picture.rgba = vec![0; KEPT / 4];
            stage.put_picture(Tile { z: 3, x, y: 0 }, Some(picture));
            want(&mut stage, camera(3.0));
            let shot = take(&stage).unwrap();
            show(&mut stage, shot);
        }
        let gone = stage.forget();
        let first = |x| (Tile { z: 3, x, y: 0 }, Part::Ground);
        assert_eq!(gone, [first(0), first(1)]);
        assert!(stage.forget().is_empty());
    }

    #[test]
    fn what_the_compositor_cannot_read() {
        let mut stage = Stage::idle();
        let error = [val("frame", "3"), val("error", "not-found")];
        assert!(stage.release(&error).is_ok());
        assert!(matches!(lock(&stage.shared).orders[..], [Order::Copy]));
        assert_eq!(lock(&stage.shared).released, 3);
        assert!(stage.release(&[val("frame", "4"), flag("tap")]).is_ok());
        for _ in 1..TRIES {
            assert!(stage.release(&error).is_ok());
        }
        assert!(stage.release(&error).is_err());
        assert_eq!(lock(&stage.shared).released, 4);
    }
}
