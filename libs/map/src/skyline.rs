//! All houses with walls that can be seen, in one picture that is in front of the map.
//!
//! A thread draws it into shared memory, and only what is wanted last. While the map moves, it does so with fewer
//! pixels, so that it keeps up. Until a new picture is there, the old one moves along with the ground.

use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use byo::Prop;
use byo::memory::Shared as Memory;
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::{get, number};
use memmap2::{MmapMut, MmapOptions};

use crate::canvas::place;
use crate::geo::Camera;
use crate::ids::Ids;
use crate::shapes::Shapes;
use crate::solid::{self, MARGIN, Quality, Scene};
use crate::tiles::{self, Tile};

/// The view that it is in. The canvas knows what is in front of it.
const VIEW: &str = "skyline";
const PICTURE: &str = "skyline-picture";
const BUFFER: &str = "skyline-pixels";
/// One is shown while the other one is drawn.
const PIECES: usize = 2;
/// After the map hasn't moved for this long, all pixels are drawn.
const REST: Duration = Duration::from_millis(120);
/// If the compositor says nothing for this long, it doesn't need what it was given any more, or has never got it.
const PATIENCE: Duration = Duration::from_secs(1);
/// So many pictures in a row can't be read before we give up. A single one may have been too late.
const TRIES: u32 = 3;
/// If a picture takes longer than this while the map moves, the next one has fewer pixels.
const LONGEST: Duration = Duration::from_millis(10);
const COARSEST: u32 = 5;

type At = (f64, f64);

/// What should be drawn
#[derive(Clone)]
pub struct Job {
    pub scene: Scene,
    pub data: Vec<(Tile, Arc<Shapes>)>,
}

impl Job {
    /// Nothing if there are no houses to draw. `data` has the shapes of a tile.
    pub fn new(scene: Scene, most: u8, data: impl Fn(Tile) -> Option<Arc<Shapes>>) -> Option<Self> {
        if scene.camera.zoom < solid::FROM {
            return None;
        }
        let (width, height) = scene.size;
        let wide = (width + 2.0 * MARGIN, height + 2.0 * MARGIN);
        let level = tiles::level(scene.camera.zoom, most);
        let visible = tiles::visible(&scene.camera, wide, level).into_iter();
        let mut sources: Vec<Tile> = visible.map(Tile::source).collect();
        sources.sort();
        sources.dedup();
        let data = sources.into_iter().filter_map(|tile| {
            let shapes = data(tile.wrapped())?;
            (!shapes.houses.is_empty()).then_some((tile, shapes))
        });
        let data: Vec<_> = data.collect();
        (!data.is_empty()).then_some(Self { scene, data })
    }
}

impl PartialEq for Job {
    fn eq(&self, other: &Self) -> bool {
        let is_same = |((a, one), (b, two)): (&(Tile, Arc<Shapes>), &(Tile, Arc<Shapes>))| {
            a == b && Arc::ptr_eq(one, two)
        };
        self.scene == other.scene
            && self.data.len() == other.data.len()
            && self.data.iter().zip(&other.data).all(is_same)
    }
}

/// One that is in shared memory now
pub struct Picture {
    scene: Scene,
    /// How large it is on the map
    extent: At,
    /// Those of its `buffer`
    props: Vec<Prop>,
}

#[derive(Default)]
struct Work {
    /// Nobody needs the thread any more.
    is_over: bool,
    job: Option<Job>,
    /// Nothing was drawn for it yet.
    is_new: bool,
    /// The compositor has read all frames up to this one.
    released: u64,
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

struct Shown {
    scene: Scene,
    extent: At,
    placed: Option<(f64, At)>,
}

/// Without a thread, nothing is ever drawn, as in tests.
#[derive(Default)]
pub struct Skyline {
    ids: Ids,
    shared: Mine,
    wanted: Option<Job>,
    new: Option<Picture>,
    shown: Option<Shown>,
    /// There is no shared memory, or the compositor can't read it, as it runs on another computer.
    is_broken: bool,
    /// How many it couldn't read, since the last one that it could
    failures: u32,
}

impl Skyline {
    /// Without a thread, for tests
    pub fn idle(ids: Ids) -> Self {
        Self {
            ids,
            ..Self::default()
        }
    }

    pub fn new(ids: Ids, tell: impl Fn(io::Result<Picture>) + Send + 'static) -> Self {
        let new = Self::idle(ids);
        let shared = new.shared.shared.clone();
        std::thread::spawn(move || work(&shared, tell));
        new
    }

    /// The `buffer` with its picture
    pub fn buffer(&self) -> String {
        self.ids.of(BUFFER)
    }

    /// The view that it is in, with what is shown now
    pub fn window(&self, page: &mut Page) {
        let mut props = vec![val("class", "absolute left-0 top-0 w-0 h-0")];
        let placed = self.shown.as_ref().and_then(|s| s.placed);
        props.extend(placed.into_iter().flat_map(|(scale, at)| place(scale, at)));
        page.put_with("view", &self.ids.of(VIEW), &props, |page| {
            if let Some(shown) = &self.shown {
                self.put_view(shown.extent, page);
            }
        });
    }

    fn put_view(&self, extent: At, page: &mut Page) {
        let props = [
            val("class", "absolute left-0 top-0 pointer-events-none"),
            val("width", extent.0.to_string()),
            val("height", extent.1.to_string()),
            val("background-image", format!("$buf({})", self.buffer())),
        ];
        page.put("view", &self.ids.of(PICTURE), &props);
    }

    /// Have this drawn, if it isn't what was wanted before.
    pub fn want(&mut self, job: Option<Job>) {
        let job = job.filter(|_| !self.is_broken);
        if self.wanted == job {
            return;
        }
        self.wanted = job.clone();
        let mut work = lock(&self.shared);
        work.is_new = job.is_some();
        work.job = job;
        self.shared.1.notify_one();
    }

    pub fn learn(&mut self, picture: io::Result<Picture>) {
        match picture {
            // It may be late.
            Ok(picture) => self.new = self.wanted.is_some().then_some(picture),
            Err(e) => self.give_up(&e.to_string()),
        }
    }

    /// The compositor has read a picture, or couldn't.
    pub fn release(&mut self, props: &[Prop]) {
        let error = get(props, "error");
        self.failures = if error.is_some() {
            self.failures + 1
        } else {
            0
        };
        if let Some(error) = error.filter(|_| self.failures >= TRIES) {
            return self.give_up(error);
        }
        let frame = number(props, "frame").unwrap_or(0.0) as u64;
        let mut work = lock(&self.shared);
        work.released = work.released.max(frame);
        work.is_new |= error.is_some() && work.job.is_some();
        self.shared.1.notify_one();
    }

    /// For tests
    pub fn wanted(&self) -> Option<&Job> {
        self.wanted.as_ref()
    }

    fn give_up(&mut self, error: &str) {
        tracing::warn!("can't show houses with walls: {error}");
        self.is_broken = true;
        self.want(None);
    }

    /// Returns whether it covers all of the map, so that flat houses aren't needed.
    pub fn draw(&mut self, camera: &Camera, size: At, page: &mut Page) -> bool {
        if self.wanted.is_none() {
            self.new = None;
            if self.shown.take().is_some() {
                page.remove("view", &self.ids.of(PICTURE));
                page.remove("buffer", &self.buffer());
            }
            return false;
        }
        if let Some(Picture {
            scene,
            extent,
            props,
        }) = self.new.take()
        {
            page.put("buffer", &self.buffer(), &props);
            if self.shown.as_ref().is_none_or(|s| s.extent != extent) {
                page.patch_with("view", &self.ids.of(VIEW), |page| {
                    self.put_view(extent, page)
                });
            }
            let placed = self.shown.take().and_then(|s| s.placed);
            self.shown = Some(Shown {
                scene,
                extent,
                placed,
            });
        }
        let Some(shown) = &mut self.shown else {
            return false;
        };
        let drawn = &shown.scene;
        let corner = drawn.camera.to_world((-MARGIN, -MARGIN), drawn.size);
        let scale = camera.scale() / drawn.camera.scale();
        let at = match scale == 1.0 && camera == &drawn.camera && size == drawn.size {
            // It has to be exact, or everything would be blurred.
            true => (-MARGIN, -MARGIN),
            false => camera.to_screen_near(corner, size),
        };
        if shown.placed != Some((scale, at)) {
            page.patch("view", &self.ids.of(VIEW), &place(scale, at));
            shown.placed = Some((scale, at));
        }
        let covers = |at: f64, extent: f64, size: f64| at <= 0.0 && at + extent * scale >= size;
        covers(at.0, shown.extent.0, size.0) && covers(at.1, shown.extent.1, size.1)
    }
}

/// How many pixels there are while the map moves: half as many in each direction as the display has, or fewer if that
/// takes too long
struct Pace {
    divider: u32,
}

impl Default for Pace {
    fn default() -> Self {
        Self { divider: 2 }
    }
}

impl Pace {
    fn learn(&mut self, took: Duration) {
        let finer = f64::from(self.divider) / f64::from(self.divider - 1);
        if took > LONGEST {
            self.divider = (self.divider + 1).min(COARSEST);
        } else if self.divider > 2 && took.mul_f64(finer * finer) < LONGEST.mul_f64(0.7) {
            self.divider -= 1;
        }
    }
}

/// Some shared memory, and the last frame that was in it
struct Piece {
    memory: Memory,
    pixels: MmapMut,
    frame: u64,
}

impl Piece {
    fn new(length: usize) -> io::Result<Self> {
        let memory = Memory::new(length as u64)?;
        // SAFETY: Nobody makes it smaller.
        let pixels = unsafe { MmapOptions::new().len(length).map_mut(memory.file())? };
        Ok(Self {
            memory,
            pixels,
            frame: 0,
        })
    }
}

/// One that the compositor doesn't read any more, and that is large enough
fn free(pieces: &mut Vec<Piece>, released: u64, length: usize) -> io::Result<&mut Piece> {
    let found = pieces.iter().position(|p| p.frame <= released);
    if let Some(i) = found
        && pieces[i].pixels.len() < length
    {
        pieces[i] = Piece::new(length)?;
    }
    let i = match found {
        Some(i) => i,
        None => {
            pieces.push(Piece::new(length)?);
            pieces.len() - 1
        }
    };
    Ok(&mut pieces[i])
}

fn work(shared: &Shared, tell: impl Fn(io::Result<Picture>)) {
    let mut pieces: Vec<Piece> = Vec::new();
    let mut pace = Pace::default();
    let mut frame = 0;
    // For which camera and window the last one was, and since when it needs more pixels, if it does
    let mut last = None;
    let mut rough: Option<Instant> = None;
    loop {
        let mut work = lock(shared);
        let (job, is_quick, released) = loop {
            if work.is_over {
                return;
            }
            let released = work.released;
            let job = work.job.clone();
            if job.is_none() {
                // The compositor may still have to open the others.
                pieces.retain(|p| p.frame > released);
                (last, rough) = (None, None);
            }
            let is_free = pieces.len() < PIECES || pieces.iter().any(|p| p.frame <= released);
            let Some(job) = job.filter(|_| is_free) else {
                if pieces.is_empty() {
                    work = shared.1.wait(work).expect("nobody panics with it");
                    continue;
                }
                let result = shared.1.wait_timeout(work, PATIENCE);
                let (new, result) = result.expect("nobody panics with it");
                work = new;
                if result.timed_out() {
                    pieces.clear();
                }
                continue;
            };
            if std::mem::take(&mut work.is_new) {
                let is_quick = last != Some((job.scene.camera, job.scene.size));
                break (job, is_quick, released);
            }
            work = match rough.map(|since| REST.saturating_sub(since.elapsed())) {
                Some(Duration::ZERO) => break (job, false, released),
                Some(left) => {
                    let result = shared.1.wait_timeout(work, left);
                    result.expect("nobody panics with it").0
                }
                None => shared.1.wait(work).expect("nobody panics with it"),
            };
        };
        drop(work);
        let best = Quality::best(job.scene.scale);
        let quality = if is_quick {
            Quality::quick(pace.divider)
        } else {
            best
        };
        let (width, height) = job.scene.pixels(best);
        let piece = match free(&mut pieces, released, width * height * 4) {
            Ok(piece) => piece,
            Err(e) => {
                tell(Err(e));
                lock(shared).job = None;
                continue;
            }
        };
        let start = Instant::now();
        solid::draw(&job.scene, &job.data, quality, &mut piece.pixels);
        if is_quick {
            pace.learn(start.elapsed());
        }
        rough = is_quick.then(Instant::now);
        last = Some((job.scene.camera, job.scene.size));
        frame += 1;
        piece.frame = frame;
        let (width, height) = job.scene.pixels(quality);
        tell(Ok(Picture {
            scene: job.scene,
            extent: job.scene.extent(quality),
            props: vec![
                piece.memory.prop(),
                val("width", width.to_string()),
                val("height", height.to_string()),
                val("stride", (width * 4).to_string()),
                val("format", "argb8888"),
                val("frame", frame.to_string()),
            ],
        }));
    }
}

#[cfg(test)]
mod tests {
    use byo::parser::parse;
    use byo::protocol::Command;
    use byo_kit::out::{SharedOut, test_out};

    use super::*;
    use crate::shapes::tests::{TILE, shapes};
    use crate::style::Theme;

    const SIZE: At = (400.0, 300.0);

    fn job(zoom: f64) -> Option<Job> {
        let shapes = Arc::new(shapes());
        job_of(zoom, &shapes)
    }

    /// The middle of the village
    fn job_of(zoom: f64, shapes: &Arc<Shapes>) -> Option<Job> {
        let count = f64::from(TILE.z).exp2();
        let scene = Scene {
            camera: Camera {
                x: (TILE.x as f64 + 0.11) / count,
                y: (TILE.y as f64 + 0.23) / count,
                zoom,
                ..Camera::default()
            },
            size: SIZE,
            middle: (200.0, 150.0),
            scale: 1.0,
            theme: Theme::default(),
            is_slanted: false,
        };
        Job::new(scene, 20, |t| (t == TILE).then(|| shapes.clone()))
    }

    fn picture(job: &Job, quality: Quality) -> Picture {
        Picture {
            scene: job.scene,
            extent: job.scene.extent(quality),
            props: vec![val("frame", "1")],
        }
    }

    fn draw(skyline: &mut Skyline, camera: &Camera, out: &SharedOut) -> bool {
        let mut page = Page::new(());
        let covers = skyline.draw(camera, SIZE, &mut page);
        page.send(out);
        covers
    }

    #[test]
    fn only_from_close() {
        assert!(job(15.4).is_none());
        let job = job(15.5).unwrap();
        assert_eq!(job.data.len(), 1);
        assert_eq!(job.data[0].0, TILE);
    }

    #[test]
    fn nothing_new() {
        let shapes = Arc::new(shapes());
        let mut skyline = Skyline::default();
        skyline.want(job_of(17.0, &shapes));
        assert!(std::mem::take(&mut lock(&skyline.shared).is_new));
        skyline.want(job_of(17.0, &shapes));
        assert!(!lock(&skyline.shared).is_new, "it is the same");
        skyline.want(job_of(17.1, &shapes));
        assert!(lock(&skyline.shared).is_new);
        skyline.want(None);
        assert!(lock(&skyline.shared).job.is_none());
    }

    #[test]
    fn it_moves_along() {
        let (out, take) = test_out();
        let mut skyline = Skyline::default();
        let job = job(17.0).unwrap();
        let mut camera = job.scene.camera;
        skyline.want(Some(job.clone()));
        assert!(!draw(&mut skyline, &camera, &out), "there is none yet");
        assert_eq!(take(), "");
        skyline.learn(Ok(picture(&job, Quality::best(1.0))));
        assert!(draw(&mut skyline, &camera, &out));
        let text = take();
        assert!(text.contains("+buffer skyline-pixels frame=1"), "{text}");
        assert!(text.contains("translate-x=-64.00"), "{text}");
        assert!(draw(&mut skyline, &camera, &out));
        assert_eq!(take(), "", "nothing has changed");

        camera = camera.moved((10.0, 0.0));
        assert!(draw(&mut skyline, &camera, &out));
        let text = take();
        assert!(text.contains("translate-x=-54.00"), "{text}");
        assert!(!text.contains("buffer"), "{text}");
        camera = camera.moved((100.0, 0.0));
        assert!(
            !draw(&mut skyline, &camera, &out),
            "it is too far to the side"
        );
        take();

        skyline.want(None);
        assert!(!draw(&mut skyline, &camera, &out));
        let text = take();
        assert!(text.contains("-buffer skyline-pixels"), "{text}");
        // Another one was on its way.
        skyline.learn(Ok(picture(&job, Quality::best(1.0))));
        draw(&mut skyline, &camera, &out);
        assert_eq!(take(), "");
    }

    #[test]
    fn a_slow_computer() {
        let mut pace = Pace::default();
        pace.learn(Duration::from_millis(5));
        assert_eq!(pace.divider, 2);
        for _ in 0..9 {
            pace.learn(Duration::from_millis(30));
        }
        assert_eq!(pace.divider, COARSEST);
        pace.learn(Duration::from_millis(9));
        assert_eq!(pace.divider, COARSEST, "the next one would take too long");
        for _ in 0..9 {
            pace.learn(Duration::from_millis(1));
        }
        assert_eq!(pace.divider, 2);
    }

    #[test]
    fn a_compositor_that_cant_read_it() {
        let mut skyline = Skyline::default();
        skyline.want(job(17.0));
        let read = |skyline: &mut Skyline, text: &str| {
            for command in parse(text).unwrap() {
                if let Command::Message { props, .. } = command {
                    skyline.release(&props);
                }
            }
        };
        let wrong = ".release skyline-pixels frame=1 error=gone";
        read(&mut skyline, wrong);
        read(&mut skyline, ".release skyline-pixels frame=2");
        assert_eq!(lock(&skyline.shared).released, 2);
        read(&mut skyline, &[wrong; 2].join(" "));
        assert!(!skyline.is_broken);
        read(&mut skyline, wrong);
        assert!(skyline.is_broken && skyline.wanted.is_none());
        skyline.want(job(17.0));
        assert!(skyline.wanted.is_none());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn first_quick_then_sharp() {
        let (tell, heard) = std::sync::mpsc::channel();
        let mut skyline = Skyline::new(Ids::default(), move |picture| drop(tell.send(picture)));
        let job = job(17.0).unwrap();
        skyline.want(Some(job.clone()));
        let next = || {
            let picture = heard.recv_timeout(Duration::from_secs(20)).unwrap();
            let picture = picture.unwrap();
            let of = |name| number(&picture.props, name).unwrap();
            let (width, frame) = (of("width"), of("frame"));
            (width, frame, picture.props)
        };
        let (width, frame, _) = next();
        assert_eq!((width, frame), (264.0, 1.0));
        let (width, frame, props) = next();
        assert_eq!((width, frame), (528.0, 2.0));
        let pixels = std::fs::read(get(&props, "path").unwrap()).unwrap();
        assert_eq!(pixels.len(), 528 * 428 * 4);
        assert!(pixels.chunks(4).any(|p| p[3] == 255));
        let rest = heard.recv_timeout(REST * 3);
        assert!(rest.is_err(), "nothing is drawn while nothing changes");
    }
}
