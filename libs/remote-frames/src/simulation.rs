//! Both sides of [`crate::feed`] with a connection between them that has a speed, delay, losses and cuts, and videos without a
//! program. Time only passes when a test says so.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::Area;
use crate::bytes::Reader;
use crate::codec::{Codec, Coder, NoVideo, Output, Setup};
use crate::feed::{Far, Near, News, Out};
use crate::messages::Message;
use crate::wire::{Lane, ToFar, ToNear};

// -- Videos -----------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Trouble {
    None,
    EncoderHangs,
    EncoderFails,
    DecoderHangs,
    DecoderFails,
}

/// Pictures aren't in what is "coded", but only their numbers. It is as long as it should be, though.
#[derive(Clone)]
struct Fake {
    clock: Arc<AtomicU64>,
    pictures: Arc<Mutex<HashMap<u32, Vec<u8>>>>,
    next: Arc<AtomicUsize>,
    /// How many encoders there were
    runs: Arc<AtomicUsize>,
    trouble: Trouble,
}

struct FakeEncoder {
    all: Fake,
    setup: Setup,
    ready: VecDeque<(u64, Vec<u8>)>,
    is_first: bool,
}

struct FakeDecoder {
    all: Fake,
    size: (usize, usize),
    last: Option<u32>,
    ready: VecDeque<Vec<u8>>,
    has_failed: bool,
}

fn to_nv12(pixels: &[u8], width: usize, height: usize) -> Vec<u8> {
    let at = |x: usize, y: usize| {
        let at = (y * width + x) * 4;
        [0, 1, 2].map(|i| i32::from(pixels[at + i]))
    };
    let light = |[b, g, r]: [i32; 3]| (16 + ((47 * r + 157 * g + 16 * b + 128) >> 8)) as u8;
    let mut out = Vec::new();
    for y in 0..height {
        out.extend((0..width).map(|x| light(at(x, y))));
    }
    for y in (0..height).step_by(2) {
        for x in (0..width).step_by(2) {
            let [b, g, r] = at(x, y);
            out.push((128 + ((-26 * r - 87 * g + 112 * b + 128) >> 8)) as u8);
            out.push((128 + ((112 * r - 102 * g - 10 * b + 128) >> 8)) as u8);
        }
    }
    out
}

impl Codec for Fake {
    fn encoder(&mut self, setup: &Setup) -> Option<Box<dyn Coder>> {
        self.runs.fetch_add(1, Ordering::Relaxed);
        Some(Box::new(FakeEncoder {
            all: self.clone(),
            setup: *setup,
            ready: VecDeque::new(),
            is_first: true,
        }))
    }

    fn decoder(&mut self, width: usize, height: usize) -> Option<Box<dyn Coder>> {
        Some(Box::new(FakeDecoder {
            all: self.clone(),
            size: (width, height),
            last: None,
            ready: VecDeque::new(),
            has_failed: false,
        }))
    }
}

impl Coder for FakeEncoder {
    fn push(&mut self, data: Vec<u8>) -> bool {
        let Setup {
            width,
            height,
            bits,
            rate,
            ..
        } = self.setup;
        assert_eq!(data.len(), width * height * 4);
        let number = self.all.next.fetch_add(1, Ordering::Relaxed) as u32;
        let picture = to_nv12(&data, width, height);
        self.all.pictures.lock().unwrap().insert(number, picture);
        let mut length = (bits / rate / 8) as usize;
        if self.is_first {
            length *= 2;
        }
        let mut coded = vec![u8::from(self.is_first)];
        coded.extend(number.to_le_bytes());
        coded.resize(length.max(5), 0);
        self.is_first = false;
        let ready = self.all.clock.load(Ordering::Relaxed) + 10;
        self.ready.push_back((ready, coded));
        true
    }

    fn poll(&mut self) -> Option<Output> {
        match self.all.trouble {
            Trouble::EncoderHangs => return None,
            Trouble::EncoderFails => return Some(Output::Failed),
            _ => {}
        }
        let now = self.all.clock.load(Ordering::Relaxed);
        let (_, coded) = self.ready.pop_front_if(|r| r.0 <= now)?;
        Some(Output::Data(coded))
    }
}

impl Coder for FakeDecoder {
    fn push(&mut self, data: Vec<u8>) -> bool {
        let number = u32::from_le_bytes(data[1..5].try_into().unwrap());
        // Each needs the one before it.
        let is_next = match self.last {
            None => data[0] == 1,
            Some(last) => number > last && data[0] == 0,
        };
        assert!(is_next, "{number} after {:?}", self.last);
        self.last = Some(number);
        let picture = self.all.pictures.lock().unwrap()[&number].clone();
        assert_eq!(picture.len(), self.size.0 * self.size.1 * 3 / 2);
        self.ready.push_back(picture);
        true
    }

    fn poll(&mut self) -> Option<Output> {
        match self.all.trouble {
            Trouble::DecoderHangs => return None,
            Trouble::DecoderFails if self.last.is_some() => {
                let is_first = !std::mem::replace(&mut self.has_failed, true);
                return is_first.then_some(Output::Failed);
            }
            _ => {}
        }
        // The last one stays inside until there is another one, as in the program `ffmpeg`.
        (self.ready.len() > 1).then(|| Output::Data(self.ready.pop_front().unwrap()))
    }
}

// -- The connection -----------------------------------------------------------------

struct Way {
    /// Bytes in a millisecond
    speed: f64,
    /// There and back, in milliseconds
    delay: u64,
    /// One of so many messages has to be sent again.
    loss: Option<u32>,
    /// Or one for each lane
    is_one_stream: bool,
}

/// A program with something to show
struct App {
    feed: u32,
    width: usize,
    height: usize,
    has_alpha: bool,
    pixels: Vec<u32>,
}

struct World {
    far: Far,
    near: Near,
    fake: Fake,
    way: Way,
    now: u64,
    next_at: u64,
    apps: Vec<App>,
    there: Vec<(u64, Lane, ToNear)>,
    lanes: BTreeMap<Lane, u64>,
    back: VecDeque<(u64, ToFar)>,
    free_at: f64,
    random: u32,
    bytes: usize,
    /// The longest that something had to wait for what was sent before it
    longest: f64,
    videos_shown: usize,
}

impl World {
    fn new(way: Way, trouble: Trouble) -> Self {
        let clock = Arc::new(AtomicU64::new(0));
        let fake = Fake {
            clock,
            pictures: Arc::default(),
            next: Arc::default(),
            runs: Arc::default(),
            trouble,
        };
        let mut world = Self {
            far: Far::new(Box::new(fake.clone())),
            near: Near::new(Box::new(fake.clone()), true),
            fake,
            way,
            now: 10_000,
            next_at: 0,
            apps: Vec::new(),
            there: Vec::new(),
            lanes: BTreeMap::new(),
            back: VecDeque::new(),
            free_at: 0.0,
            random: 1,
            bytes: 0,
            longest: 0.0,
            videos_shown: 0,
        };
        world.connect();
        world
    }

    fn random(&mut self, below: usize) -> usize {
        self.random = self
            .random
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        (self.random >> 8) as usize % below
    }

    fn connect(&mut self) {
        self.there.clear();
        self.back.clear();
        self.lanes.clear();
        self.free_at = self.now as f64;
        self.far.connected();
        let hello = self.near.connected();
        self.back
            .push_back((self.now + self.way.delay.div_ceil(2), hello));
    }

    fn run(&mut self, time: u64) {
        for _ in 0..time {
            self.step();
        }
    }

    fn step(&mut self) {
        self.now += 1;
        let now = self.now;
        self.fake.clock.store(now, Ordering::Relaxed);
        let mut is_news = false;
        while let Some((_, message)) = self.back.pop_front_if(|b| b.0 <= now) {
            self.far.hear(message, now).unwrap();
            is_news = true;
        }
        if is_news || self.next_at <= now {
            loop {
                let all = self.far.next(now);
                if all.is_empty() {
                    break;
                }
                all.into_iter().for_each(|out| self.send(out));
            }
            // At least now and then, as videos come out of encoders by themselves.
            let wait = self.far.wait(now).unwrap_or(50).min(50);
            self.next_at = now + wait.max(1);
        }
        let mut is_there = false;
        // In the order in which they arrive, and those of one lane as they were sent
        self.there.sort_by_key(|t| t.0);
        while self.there.first().is_some_and(|t| t.0 <= now) {
            let (_, _, message) = self.there.remove(0);
            let bytes = message.to_bytes();
            let kind = bytes[0];
            let message = ToNear::read(kind, Reader::new(&bytes[5..])).unwrap();
            self.near.hear(message, now).unwrap();
            is_there = true;
        }
        if is_there || self.near.has_video() {
            let before = self.near.has_video();
            for news in self.near.poll(now) {
                if matches!(news, News::Changed { .. }) && before {
                    self.videos_shown += 1;
                }
            }
            for message in self.near.say() {
                let at = now + self.way.delay / 2;
                self.back.push_back((at, message));
            }
        }
    }

    fn send(&mut self, out: Out) {
        let message = match out {
            Out::Send(message) => message,
            Out::Reset(lane) => {
                if !self.way.is_one_stream {
                    self.there.retain(|t| t.1 != lane);
                }
                return;
            }
        };
        let lane = match self.way.is_one_stream {
            true => Lane::Control,
            false => message.lane(),
        };
        let bytes = message.to_bytes().len();
        self.bytes += bytes;
        let start = self.free_at.max(self.now as f64);
        self.free_at = start + bytes as f64 / self.way.speed;
        self.longest = self.longest.max(self.free_at - self.now as f64);
        let mut at = self.free_at.ceil() as u64 + self.way.delay.div_ceil(2);
        if let Some(loss) = self.way.loss
            && self.random(loss as usize) == 0
        {
            at += self.way.delay;
        }
        let last = self.lanes.entry(lane).or_default();
        at = at.max(*last);
        *last = at;
        self.there.push((at, lane, message));
    }

    // -- Apps ---------------------------------------------------------------------

    fn open(&mut self, width: usize, height: usize, has_alpha: bool) -> usize {
        let feed = self.far.add(width, height, has_alpha).unwrap();
        let nothing = if has_alpha { 0 } else { 0xff00_0000 };
        self.apps.push(App {
            feed,
            width,
            height,
            has_alpha,
            pixels: vec![nothing; width * height],
        });
        self.apps.len() - 1
    }

    fn draw(&mut self, app: usize, area: Area, color: impl Fn(usize, usize) -> u32) {
        let app = &mut self.apps[app];
        let area = area.within(app.width, app.height);
        for y in area.y..area.y + area.height {
            for x in area.x..area.x + area.width {
                let color = color(x, y);
                app.pixels[y * app.width + x] = match app.has_alpha {
                    true => color,
                    false => color | 0xff00_0000,
                };
            }
        }
        let bytes: Vec<u8> = app.pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
        let stride = app.width * 4;
        self.far.update(app.feed, &bytes, stride, &[area], self.now);
        self.next_at = 0;
    }

    /// How many pixels are wrong there
    fn wrong(&self, app: usize, area: Area) -> usize {
        let app = &self.apps[app];
        let Some((pixels, width, height)) = self.near.picture(app.feed) else {
            return usize::MAX;
        };
        assert_eq!((width, height), (app.width, app.height));
        let area = area.within(width, height);
        let rows = area.y..area.y + area.height;
        let places = rows.flat_map(|y| (area.x..area.x + area.width).map(move |x| y * width + x));
        places
            .filter(|i| pixels[*i] ^ 0xff00_0000 != app.pixels[*i])
            .count()
    }

    /// To find out why a test fails
    fn first_wrong(&self, app: usize) -> String {
        let app = &self.apps[app];
        let Some((pixels, width, height)) = self.near.picture(app.feed) else {
            return "there is no picture".to_owned();
        };
        let there = pixels.iter().map(|p| p ^ 0xff00_0000);
        let mut pairs = app.pixels.iter().zip(there).enumerate();
        let first = pairs.find(|(_, (here, there))| **here != *there);
        first.map_or_else(String::new, |(i, (here, there))| {
            let (x, y) = (i % width, i / width);
            let alpha = app.has_alpha;
            format!("{here:08x} is {there:08x} at {x}, {y} of {width}x{height}, alpha {alpha}")
        })
    }

    fn check(&self, what: &str) {
        for app in 0..self.apps.len() {
            let wrong = self.wrong(app, ALL);
            assert_eq!(wrong, 0, "{what}, {app}: {}", self.first_wrong(app));
            assert!(self.near.is_whole(self.apps[app].feed));
        }
        assert!(self.far.videos().is_empty(), "{what}");
        assert!(self.far.is_idle(), "{what}: something is still on its way");
    }
}

const ALL: Area = Area {
    x: 0,
    y: 0,
    width: usize::MAX,
    height: usize::MAX,
};

fn noise(seed: usize) -> u32 {
    let mixed = (seed as u32).wrapping_mul(0x9e37_79b1);
    (mixed ^ mixed >> 15).wrapping_mul(0x85eb_ca77) >> 8
}

fn text(x: usize, y: usize) -> u32 {
    let is_ink = y % 16 < 11 && noise(x / 2 + y / 16 * 1000 + y % 16 * 77).is_multiple_of(3);
    if is_ink { 0x222222 } else { 0xffffff }
}

fn photo(x: usize, y: usize) -> u32 {
    let grain = noise(y * 1000 + x) % 9;
    let (red, green) = (
        (x / 2) as u32 % 240 + grain,
        (y / 2) as u32 % 200 + 40 + grain,
    );
    red << 16 | green << 8 | (90 + grain)
}

/// Something with a shadow around it
fn faded(color: u32, alpha: u32) -> u32 {
    let part = |shift: u32| ((color >> shift & 255) * alpha / 255) << shift;
    alpha << 24 | part(16) | part(8) | part(0)
}

const FAST: Way = Way {
    speed: 2500.0,
    delay: 40,
    loss: None,
    is_one_stream: false,
};

// -- Tests ----------------------------------------------------------------------------

#[test]
fn it_always_gets_exact() {
    for seed in 0..10 {
        let way = Way {
            speed: [150.0, 1250.0, 12_500.0][seed % 3],
            delay: [2, 60, 200][seed / 2 % 3],
            loss: (seed % 2 == 1).then_some(12),
            is_one_stream: seed % 4 == 0,
        };
        let mut world = World::new(way, Trouble::None);
        world.random = seed as u32 * 7919 + 1;
        world.open(330, 260, false);
        world.open(200, 131, true);
        for step in 0..60 {
            let app = world.random(world.apps.len());
            let area = Area::new(
                world.random(300),
                world.random(200),
                1 + world.random(330),
                1 + world.random(260),
            );
            let shift = world.random(90);
            match world.random(12) {
                0..=2 => world.draw(app, area, |x, y| text(x, y + shift)),
                3 | 4 => world.draw(app, ALL, |x, y| text(x + shift, y)),
                5 => world.draw(app, area, |_, _| faded(0x336699, shift as u32 * 2)),
                6 => world.draw(app, area, |x, y| faded(photo(x, y), 100)),
                // Something that moves for a while
                7..=9 => {
                    let app = 0;
                    for frame in 0..world.random(40) {
                        world.draw(app, Area::new(0, 0, 320, 230), |x, y| {
                            photo(x * 3 + frame * 11, y + step)
                        });
                        world.run(33);
                    }
                }
                10 => {
                    let time = world.random(300) as u64;
                    world.run(time);
                    world.connect();
                }
                _ => {
                    // Another size is something else.
                    let old = world.apps.pop().unwrap();
                    world.far.remove(old.feed);
                    let (width, height) = (1 + world.random(330), 1 + world.random(260));
                    let has_alpha = world.random(2) == 0;
                    if world.apps.is_empty() {
                        world.open(330, 260, false);
                    } else {
                        world.open(width, height, has_alpha);
                    }
                }
            }
            let time = world.random(120) as u64;
            world.run(time);
        }
        world.run(12_000);
        world.check(&format!("{seed}"));
    }
}

#[test]
fn what_is_removed_takes_no_space() {
    for is_one_stream in [false, true] {
        let mut world = World::new(
            Way {
                speed: 150.0,
                is_one_stream,
                ..FAST
            },
            Trouble::None,
        );
        world.open(64, 64, false);
        for _ in 0..20 {
            let app = world.open(330, 260, false);
            world.draw(app, ALL, photo);
            // Its frames are on their way.
            world.run(60);
            let old = world.apps.pop().unwrap();
            world.far.remove(old.feed);
        }
        world.run(1000);
        world.check("all of them are gone");
        // Nothing more is said then.
        let bytes = world.bytes;
        world.run(1000);
        assert_eq!(world.bytes, bytes);
    }
}

#[test]
fn where_nothing_was_drawn() {
    let mut world = World::new(FAST, Trouble::None);
    // One that nobody ever draws into, and one with only a bit in it
    for has_alpha in [false, true] {
        world.open(150, 100, has_alpha);
        let app = world.open(150, 100, has_alpha);
        world.draw(app, Area::new(10, 10, 60, 60), |x, y| {
            faded(text(x, y), 200)
        });
    }
    world.run(1000);
    world.check("a bit");
    world.connect();
    world.run(1000);
    world.check("after a cut");
    world.near = Near::new(Box::new(world.fake.clone()), true);
    world.connect();
    world.run(1000);
    world.check("someone new");
}

/// Draw a video for so many milliseconds, 30 pictures a second.
fn play(world: &mut World, area: Area, time: u64) {
    for frame in 0..time as usize / 33 {
        world.draw(0, area, |x, y| photo(x * 3 + frame * 11, y + frame * 5));
        world.run(33);
    }
}

#[test]
fn a_video_next_to_text() {
    for is_one_stream in [false, true] {
        let way = Way {
            speed: 300.0,
            is_one_stream,
            ..FAST
        };
        let mut world = World::new(way, Trouble::None);
        world.open(640, 448, false);
        world.draw(0, ALL, text);
        world.run(3000);
        world.check("text");
        let movie = Area::new(128, 64, 384, 256);
        play(&mut world, movie, 3000);
        let videos = world.far.videos();
        assert_eq!(videos.len(), 1);
        assert_eq!(videos[0].1, movie);
        let before = world.videos_shown;
        play(&mut world, movie, 2000);
        assert!(world.videos_shown > before + 15, "{}", world.videos_shown);
        assert_eq!(world.far.videos(), videos, "it doesn't jump");
        // The text around it is exact all the time.
        assert_eq!(world.wrong(0, Area::new(0, 0, 128, 448)), 0);
        assert_eq!(world.wrong(0, Area::new(0, 320, 640, 128)), 0);
        // It isn't exactly the same, but close.
        let (pixels, width, _) = world.near.picture(1).unwrap();
        let [_, _, red, _] = pixels[100 * width + 200].to_le_bytes();
        assert!(red > 0);
        world.run(3000);
        world.check("the end of the video");
    }
}

#[test]
fn what_someone_types_while_a_video_plays() {
    let way = Way {
        // 1 Mbit/s
        speed: 125.0,
        delay: 200,
        ..FAST
    };
    let mut world = World::new(way, Trouble::None);
    world.open(512, 320, false);
    world.draw(0, ALL, |_, _| 0xffffff);
    world.run(2000);
    let movie = Area::new(0, 64, 512, 256);
    play(&mut world, movie, 20_000);
    assert!(!world.far.videos().is_empty());
    world.longest = 0.0;
    let mut slowest = 0;
    for letter in 0..10 {
        let place = Area::new(20 + letter * 12, 20, 10, 14);
        world.draw(0, place, |x, y| if (x + y) % 3 == 0 { 0 } else { 0xffffff });
        let start = world.now;
        while world.wrong(0, place) > 0 {
            play(&mut world, movie, 33);
            assert!(world.now < start + 2000, "it never comes");
        }
        slowest = slowest.max(world.now - start);
        play(&mut world, movie, 200);
    }
    assert!(slowest < 500, "{slowest} ms");
    assert!(world.longest < 300.0, "{} ms wait", world.longest);
}

#[test]
fn videos_that_do_not_work() {
    use Trouble::{DecoderFails, DecoderHangs, EncoderFails, EncoderHangs};
    for trouble in [EncoderHangs, EncoderFails, DecoderHangs, DecoderFails] {
        let mut world = World::new(
            Way {
                speed: 300.0,
                ..FAST
            },
            trouble,
        );
        world.open(400, 320, false);
        play(&mut world, Area::new(0, 0, 400, 320), 12_000);
        assert!(world.far.videos().is_empty(), "{trouble:?}");
        assert_eq!(world.fake.runs.load(Ordering::Relaxed), 2, "{trouble:?}");
        world.run(3000);
        world.check(&format!("{trouble:?}"));
    }
}

#[test]
fn without_any_videos() {
    let mut world = World::new(FAST, Trouble::None);
    world.far = Far::new(Box::new(NoVideo));
    world.connect();
    world.open(400, 320, false);
    play(&mut world, ALL, 2000);
    assert!(world.far.videos().is_empty());
    world.run(2000);
    world.check("tiles");
}

#[test]
fn only_what_is_new_after_a_cut() {
    let mut world = World::new(FAST, Trouble::None);
    world.open(640, 480, false);
    world.open(300, 200, true);
    world.draw(0, ALL, text);
    world.draw(1, ALL, |x, y| faded(text(x, y), 200));
    world.run(3000);
    world.check("before");
    let all = world.bytes;
    // Some of it is on its way.
    world.draw(0, Area::new(10, 10, 100, 100), |x, _| x as u32);
    world.run(10);
    world.connect();
    world.draw(1, Area::new(10, 10, 9, 9), |_, _| 0);
    world.run(2000);
    world.check("after");
    assert!(world.bytes - all < all / 4, "{} {all}", world.bytes);
    // Someone else, who has nothing
    world.near = Near::new(Box::new(world.fake.clone()), true);
    world.connect();
    world.run(3000);
    world.check("again");
}

#[test]
fn what_nobody_sees() {
    let mut world = World::new(FAST, Trouble::None);
    let app = world.open(300, 200, false);
    let feed = world.apps[app].feed;
    world.run(500);
    world.far.set_shown(feed, false);
    let before = world.bytes;
    world.draw(app, ALL, text);
    assert!(!world.far.is_flushed(feed));
    world.run(1000);
    assert_eq!(world.bytes, before);
    world.far.set_shown(feed, true);
    world.next_at = 0;
    world.run(1000);
    assert!(world.far.is_flushed(feed));
    world.check("shown again");
    world.far.remove(feed);
    world.run(200);
    assert!(world.near.picture(feed).is_none());
}

#[test]
fn not_too_many() {
    let mut far = Far::new(Box::new(NoVideo));
    assert!(far.add(0, 5, false).is_none() && far.add(1 << 20, 1, false).is_none());
    for _ in 0..64 {
        assert!(far.add(1, 1, true).is_some());
    }
    assert!(far.add(1, 1, true).is_none());
    far.remove(5);
    assert!(far.add(6000, 6000, true).is_none());

    let mut near = Near::new(Box::new(NoVideo), false);
    let size = |feed, width, height| ToNear::Size {
        feed,
        width,
        height,
        has_alpha: false,
    };
    assert!(near.hear(size(1, 5000, 5000), 0).is_ok());
    assert!(near.hear(size(2, 5000, 5000), 0).is_err());
    assert!(near.hear(size(3, u32::MAX, u32::MAX), 0).is_err());
    // The same one again needs no more than before.
    assert!(near.hear(size(1, 6000, 6000), 0).is_ok());
}

/// Whatever comes, in whatever order, there is an error at most.
#[test]
fn nonsense() {
    let mut random = 5_u32;
    let mut next = |below: u32| {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (random >> 8) % below
    };
    let mut near = Near::new(Box::new(NoVideo), true);
    let mut far = Far::new(Box::new(NoVideo));
    far.add(100, 100, false);
    far.connected();
    for now in 0..20_000 {
        let (feed, run) = (next(4), next(6));
        let some: Vec<u8> = (0..next(40)).map(|_| next(256) as u8).collect();
        let message = match next(7) {
            0 => ToNear::Size {
                feed,
                width: next(200),
                height: next(200),
                has_alpha: next(2) == 0,
            },
            1 | 2 => ToNear::Frame {
                packet: next(9),
                feed,
                is_whole: true,
                data: some,
            },
            3 => ToNear::Begin {
                run,
                feed,
                area: Area::new(
                    next(3) as usize * 64,
                    next(3) as usize * 64,
                    next(200) as usize,
                    next(200) as usize,
                ),
            },
            4 => ToNear::Picture {
                packet: next(9),
                run,
                number: next(5),
                after: next(5),
                mask: some.clone(),
                data: some,
            },
            5 => ToNear::End { run, feed },
            _ if next(20) == 0 => ToNear::Gone {
                packet: next(99),
                feed: feed + next(1000),
            },
            _ => ToNear::Pong(1),
        };
        let _ = near.hear(message, now);
        near.poll(now);
        near.say();
        if next(50) == 0 {
            near.connected();
            far.connected();
        }
        let message = match next(5) {
            0 => ToFar::Hello {
                can_decode: true,
                feeds: vec![(next(3), next(9)), (next(3), next(9))],
            },
            1 => ToFar::Failed(next(9)),
            2 => ToFar::Ping(3),
            _ => ToFar::Got {
                packet: next(99),
                queue: next(256) as u8,
            },
        };
        let _ = far.hear(message, now);
        far.next(now);
    }
}
