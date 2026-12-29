//! The side that has the pictures.

use std::collections::{BTreeMap, VecDeque};

use super::is_video_size;
use crate::bytes::Broken;
use crate::codec::{Codec, Coder, Output, Setup};
use crate::encoder::{Encoder, Wanted, even};
use crate::rate::Rate;
use crate::wire::{Lane, MOST_FEEDS, ToFar, ToNear};
use crate::{Area, MOST_PIXELS, region};

/// Videos at the same time
const MOST_VIDEOS: usize = 2;

/// So many that can't be encoded or decoded, and there are no more.
const MOST_FAILURES: u8 = 2;

/// All times are in milliseconds. How often to look where a video is
const LOOK: u64 = 100;

/// A video that is still for so long is over.
const STILL: u64 = 500;

/// A video stays where it is for so long, and as fast as it is.
const STAY: u64 = 1_000;
const STEADY: u64 = 2_000;

/// How long an encoder may need for a picture, and for the first one
const PATIENCE: u64 = 300;
const FIRST_PATIENCE: u64 = 1_000;

/// More pictures would only wait in front of the encoder, or at the other side in front of the decoder.
const MOST_WAITING: usize = 2;
const MOST_QUEUE: u8 = 3;

/// With less than this many bits a second, a video is better at half the size.
const LITTLE: f64 = 1_200_000.0;

/// How many frames to make at once, before looking whether something is new
const ROUNDS: usize = 4;

/// What to do with the connection
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    /// In the lane that [`ToNear::lane`] says
    Send(ToNear),
    /// Nothing in this lane matters any more, also what is still waiting there. If all lanes are one stream, there is nothing
    /// to do.
    Reset(Lane),
}

struct Meta {
    number: u32,
    after: u32,
    mask: Vec<u8>,
    at: u64,
}

struct Video {
    run: u32,
    /// Which tiles, and which pixels
    tiles: Area,
    area: Area,
    setup: Setup,
    coder: Box<dyn Coder>,
    /// What the encoder has got, and hasn't given back yet
    waiting: VecDeque<Meta>,
    /// What is on its way
    packets: Vec<u32>,
    started: u64,
    pushed: Option<u64>,
    is_working: bool,
}

struct Feed {
    encoder: Encoder,
    has_alpha: bool,
    is_shown: bool,
    /// The other side knows its size.
    is_told: bool,
    /// The first frame, until the other side has it. Only then, there may be a video.
    first: Option<u32>,
    is_heard: bool,
    /// Its frames that are on their way
    packets: Vec<u32>,
    /// Whoever draws it says that it is a video.
    is_video: bool,
    video: Option<Video>,
    looked: u64,
    updated: u64,
}

pub struct Far {
    codec: Box<dyn Codec>,
    feeds: BTreeMap<u32, Feed>,
    next_feed: u32,
    next_packet: u32,
    next_run: u32,
    rate: Rate,
    /// For each [`ToNear::Gone`] that wasn't answered yet, what was on its way then. If it was thrown away, nobody answers it, and
    /// it would take up space forever.
    gone: Vec<(u32, Vec<u32>)>,
    /// What to send before anything else
    waiting: Vec<Out>,
    is_connected: bool,
    can_decode: bool,
    failures: u8,
    /// No other encoder before that
    wait_until: u64,
    /// The feed that had its turn last
    turn: u32,
    queue: u8,
}

impl Far {
    pub fn new(codec: Box<dyn Codec>) -> Self {
        Self {
            codec,
            feeds: BTreeMap::new(),
            next_feed: 1,
            next_packet: 0,
            next_run: 1,
            rate: Rate::default(),
            gone: Vec::new(),
            waiting: Vec::new(),
            is_connected: false,
            can_decode: false,
            failures: 0,
            wait_until: 0,
            turn: 0,
            queue: 0,
        }
    }

    // -- Pictures -----------------------------------------------------------------

    /// Something that has pictures of this size. Another size is another feed. `None` if there are too many, or they are too
    /// large. All is black at first, or transparent.
    pub fn add(&mut self, width: usize, height: usize, has_alpha: bool) -> Option<u32> {
        let mut encoder = Encoder::new(width, height)?;
        let size = |feed: &Feed| feed.encoder.size().0 * feed.encoder.size().1;
        let pixels: usize = self.feeds.values().map(size).sum();
        if self.feeds.len() >= MOST_FEEDS || pixels + width * height > MOST_PIXELS {
            return None;
        }
        if has_alpha {
            encoder.set_alpha(true);
        }
        let feed = Feed {
            encoder,
            has_alpha,
            is_shown: true,
            is_told: false,
            first: None,
            is_heard: false,
            packets: Vec::new(),
            is_video: false,
            video: None,
            looked: 0,
            updated: 0,
        };
        let number = self.next_feed;
        self.next_feed = self.next_feed.wrapping_add(1);
        self.feeds.insert(number, feed);
        Some(number)
    }

    pub fn remove(&mut self, feed: u32) {
        self.stop(feed);
        let Some(old) = self.feeds.remove(&feed) else {
            return;
        };
        if old.is_told && self.is_connected {
            let packet = self.packet();
            self.gone.push((packet, old.packets));
            self.waiting.push(Out::Send(ToNear::Gone { packet, feed }));
            self.waiting.push(Out::Reset(Lane::Feed(feed)));
        }
    }

    /// Something was drawn there. See [`Encoder::update`].
    pub fn update(&mut self, feed: u32, pixels: &[u8], stride: usize, areas: &[Area], now: u64) {
        if let Some(feed) = self.feeds.get_mut(&feed) {
            feed.encoder.update(pixels, stride, areas, now);
            feed.updated = now;
        }
    }

    /// Nothing is sent for those that nobody sees.
    pub fn set_shown(&mut self, feed: u32, is_shown: bool) {
        if !is_shown {
            self.stop(feed);
        }
        if let Some(feed) = self.feeds.get_mut(&feed) {
            feed.is_shown = is_shown;
        }
    }

    /// Whoever draws it knows that it is a video or a game.
    pub fn set_video(&mut self, feed: u32, is_video: bool) {
        if let Some(feed) = self.feeds.get_mut(&feed) {
            feed.is_video = is_video;
        }
    }

    /// Whether all that was drawn is on its way, so that it makes sense to draw more
    pub fn is_flushed(&self, feed: u32) -> bool {
        let is_flushed = |feed: &Feed| {
            let has_picture = feed.video.is_some() && feed.encoder.has_new_picture();
            !feed.encoder.has_new() && !has_picture
        };
        self.is_connected && self.feeds.get(&feed).is_some_and(is_flushed)
    }

    /// For what is known about the connection from somewhere else
    pub fn rate(&mut self) -> &mut Rate {
        &mut self.rate
    }

    /// How many milliseconds something needs there and back, as far as is known
    pub fn delay(&self) -> f64 {
        self.rate.delay()
    }

    /// Whether the other side has all that was sent
    pub fn is_idle(&self) -> bool {
        self.rate.is_idle()
    }

    // -- The connection -----------------------------------------------------------

    /// There is a new one. Nothing is sent before the other side has said [`ToFar::Hello`].
    pub fn connected(&mut self) {
        self.disconnected();
        // It may be another way there, so this isn't trusted entirely.
        self.rate = Rate::with_speed(self.rate.speed() / 2.0);
    }

    pub fn disconnected(&mut self) {
        let all: Vec<u32> = self.feeds.keys().copied().collect();
        all.into_iter().for_each(|feed| self.stop(feed));
        self.is_connected = false;
        self.waiting.clear();
        self.gone.clear();
        self.queue = 0;
    }

    pub fn is_connected(&self) -> bool {
        self.is_connected
    }

    /// After an error, the connection has to end.
    pub fn hear(&mut self, message: ToFar, now: u64) -> Result<(), Broken> {
        match message {
            ToFar::Hello { .. } if self.is_connected => return Err(Broken("hello again")),
            ToFar::Hello { can_decode, feeds } => self.greet(can_decode, &feeds),
            _ if !self.is_connected => return Err(Broken("no hello")),
            ToFar::Got { packet, queue } => {
                self.rate.arrived_alone(packet, now);
                self.queue = queue;
                if let Some(at) = self.gone.iter().position(|g| g.0 == packet) {
                    for packet in self.gone.swap_remove(at).1 {
                        self.rate.forget(packet);
                    }
                    return Ok(());
                }
                for feed in self.feeds.values_mut() {
                    feed.packets.retain(|p| *p != packet);
                    if feed.first == Some(packet) {
                        feed.is_heard = true;
                    }
                    if let Some(video) = &mut feed.video {
                        video.packets.retain(|p| *p != packet);
                    }
                }
            }
            ToFar::Failed(run) => {
                let has_run = |f: &Feed| f.video.as_ref().is_some_and(|v| v.run == run);
                let feed = self.feeds.iter().find(|(_, f)| has_run(f)).map(|f| *f.0);
                if let Some(feed) = feed {
                    self.fail(feed, now);
                }
            }
            ToFar::Ping(number) => self.waiting.push(Out::Send(ToNear::Pong(number))),
        }
        Ok(())
    }

    fn greet(&mut self, can_decode: bool, feeds: &[(u32, u32)]) {
        self.is_connected = true;
        self.can_decode = can_decode;
        for (number, feed) in &mut self.feeds {
            let there = feeds.iter().find(|f| f.0 == *number);
            feed.first = None;
            feed.packets.clear();
            feed.is_told = match there {
                Some((_, last)) => feed.encoder.resume(*last),
                None => {
                    feed.encoder.start_over();
                    false
                }
            };
            feed.is_heard = feed.is_told;
        }
        for (number, _) in feeds {
            if !self.feeds.contains_key(number) {
                let packet = self.packet();
                let feed = *number;
                self.waiting.push(Out::Send(ToNear::Gone { packet, feed }));
            }
        }
    }

    // -- What to send -------------------------------------------------------------

    /// What to send now. If there is something, there may be more, so call it again right after.
    pub fn next(&mut self, now: u64) -> Vec<Out> {
        if !self.is_connected {
            return Vec::new();
        }
        for (number, feed) in &mut self.feeds {
            if feed.is_shown && !feed.is_told {
                feed.is_told = true;
                let (width, height) = feed.encoder.size();
                self.waiting.push(Out::Send(ToNear::Size {
                    feed: *number,
                    width: width as u32,
                    height: height as u32,
                    has_alpha: feed.has_alpha,
                }));
            }
        }
        self.look(now);
        let feeds: Vec<u32> = self.feeds.keys().copied().collect();
        for feed in feeds {
            if !self.send_video(feed, now) {
                self.fail(feed, now);
            }
        }
        for _ in 0..ROUNDS {
            if !self.rate.can_send() || !self.send_tiles(now) {
                break;
            }
        }
        std::mem::take(&mut self.waiting)
    }

    /// How many milliseconds from now to call [`Far::next`], even if nothing happens until then
    pub fn wait(&self, now: u64) -> Option<u64> {
        if !self.is_connected {
            return None;
        }
        if !self.waiting.is_empty() {
            return Some(0);
        }
        let mut wait = u64::MAX;
        for feed in self.feeds.values().filter(|f| f.is_shown) {
            if !feed.is_told || self.rate.can_send() && feed.encoder.has_new() {
                return Some(0);
            }
            if feed.video.is_some() {
                wait = wait.min(10);
            }
            if feed.updated + STEADY > now {
                wait = wait.min(LOOK);
            }
            if let Some(at) = feed.encoder.refines_at() {
                let least = if self.rate.is_calm() { 0 } else { 20 };
                wait = wait.min(at.saturating_sub(now).max(least));
            }
        }
        (wait < u64::MAX).then_some(wait)
    }

    fn packet(&mut self) -> u32 {
        let packet = self.next_packet;
        self.next_packet = self.next_packet.wrapping_add(1);
        packet
    }

    /// Returns whether there was something.
    fn send_tiles(&mut self, now: u64) -> bool {
        // Each has its turn, and what is new comes before what only gets better.
        let after = self.feeds.range(self.turn.saturating_add(1)..);
        let all = after.chain(self.feeds.range(..=self.turn));
        let all: Vec<(u32, &Feed)> = all
            .filter(|(_, f)| f.is_shown && f.is_told)
            .map(|(n, f)| (*n, f))
            .collect();
        let new = all.iter().find(|(_, f)| f.encoder.has_new());
        let better = |f: &Feed| f.encoder.refines_at().is_some_and(|at| at <= now);
        let is_calm = self.rate.is_calm();
        let found = new.or_else(|| all.iter().find(|(_, f)| is_calm && better(f)));
        let Some((number, is_new)) = found.map(|f| (f.0, new.is_some())) else {
            return false;
        };
        let has_video = all.iter().any(|(_, f)| f.video.is_some());
        let bytes = match has_video && !is_new {
            true => self.rate.bytes() / 4,
            false => self.rate.bytes(),
        };
        self.turn = number;
        let wanted = Wanted {
            coarseness: self.rate.coarseness(),
            bytes,
            now,
        };
        let packet = self.packet();
        let Some(feed) = self.feeds.get_mut(&number) else {
            return false;
        };
        // It may have changed back, so that there is nothing to say.
        if let Some(data) = feed.encoder.next(wanted) {
            feed.first.get_or_insert(packet);
            feed.packets.push(packet);
            self.rate.sent(packet, data.len(), now);
            self.waiting.push(Out::Send(ToNear::Frame {
                packet,
                feed: number,
                is_whole: !feed.encoder.has_new(),
                data,
            }));
        }
        true
    }

    // -- Videos -------------------------------------------------------------------

    /// Returns `false` if the encoder doesn't work.
    fn send_video(&mut self, number: u32, now: u64) -> bool {
        let is_free = self.rate.can_send();
        let Some(feed) = self.feeds.get_mut(&number) else {
            return true;
        };
        let Some(video) = &mut feed.video else {
            return true;
        };
        while let Some(output) = video.coder.poll() {
            let (Output::Data(data), Some(meta)) = (output, video.waiting.pop_front()) else {
                return false;
            };
            video.is_working = true;
            let packet = self.next_packet;
            self.next_packet = self.next_packet.wrapping_add(1);
            self.rate.sent(packet, data.len(), now);
            video.packets.push(packet);
            self.waiting.push(Out::Send(ToNear::Picture {
                packet,
                run: video.run,
                number: meta.number,
                after: meta.after,
                mask: meta.mask,
                data,
            }));
        }
        let patience = match video.is_working {
            true => PATIENCE,
            false => FIRST_PATIENCE,
        };
        if video.waiting.front().is_some_and(|m| m.at + patience < now) {
            return false;
        }
        // Whether to leave one out is decided here. Once it is encoded, all others need it.
        let pause = 1000 / u64::from(video.setup.rate.max(1));
        let is_slow = self.queue > MOST_QUEUE && video.pushed.is_some_and(|p| p + 200 > now);
        let is_time = video.pushed.is_none_or(|p| p + pause * 9 / 10 <= now);
        if !is_free || !is_time || is_slow || video.waiting.len() >= MOST_WAITING {
            return true;
        }
        let Some(picture) = feed.encoder.picture() else {
            return true;
        };
        video.pushed = Some(now);
        video.waiting.push_back(Meta {
            number: picture.number,
            after: picture.after,
            mask: picture.mask,
            at: now,
        });
        video.coder.push(picture.pixels)
    }

    fn count(&self) -> usize {
        self.feeds.values().filter(|f| f.video.is_some()).count()
    }

    /// See where videos begin and end.
    fn look(&mut self, now: u64) {
        let is_possible = self.can_decode && self.failures < MOST_FAILURES;
        let is_due = |f: &Feed| f.is_shown && f.is_heard && f.looked + LOOK <= now;
        let due: Vec<u32> = self
            .feeds
            .iter()
            .filter(|(_, f)| is_due(f) && (f.video.is_some() || f.updated + STEADY > now))
            .map(|(number, _)| *number)
            .collect();
        for number in due.into_iter().filter(|_| is_possible) {
            let Some(feed) = self.feeds.get_mut(&number) else {
                continue;
            };
            feed.looked = now;
            let busy = feed.encoder.busy(now);
            let found = region::find(&busy.tiles, busy.columns);
            let Some(video) = &feed.video else {
                let is_much = busy.needs > self.rate.speed() * 1000.0 * 0.4;
                let may_start = self.count() < MOST_VIDEOS && self.wait_until <= now;
                if let Some(tiles) = found
                    && may_start
                    && (is_much || self.feeds.get(&number).is_some_and(|f| f.is_video))
                {
                    self.start(number, tiles, busy.rate, now);
                }
                continue;
            };
            let (tiles, started, setup) = (video.tiles, video.started, video.setup);
            let changed = feed.encoder.video_changed().unwrap_or(0).max(started);
            if changed + STILL < now || started + STILL < now && feed.encoder.video_share() < 40 {
                self.stop(number);
                continue;
            }
            let elsewhere = found.filter(|f| !region::is_mostly_in(*f, tiles));
            if let Some(tiles) = elsewhere
                && started + STAY < now
            {
                self.stop(number);
                self.start(number, tiles, busy.rate, now);
                continue;
            }
            let size = (setup.width, setup.height);
            let mut wanted = self.setup(size, f64::from(setup.rate));
            if wanted.is_half != setup.is_half {
                wanted = self.setup(size, busy.rate * 1.1);
            }
            let share = f64::from(wanted.bits) / f64::from(setup.bits);
            if started + STEADY < now && !(0.75..=1.25).contains(&share) {
                // A new run in the same place. The tiles stay as they are until its first picture.
                self.end_run(number);
                self.begin_run(number, tiles, wanted, now);
            }
        }
        if !is_possible {
            let all: Vec<u32> = self.feeds.keys().copied().collect();
            all.into_iter().for_each(|feed| self.stop(feed));
        }
    }

    /// How to encode something of this size right now
    fn setup(&self, (width, height): (usize, usize), rate: f64) -> Setup {
        let others = self.count().max(1) as f64;
        let bits = self.rate.speed() * 8000.0 * 0.7 / others;
        let is_half = bits < LITTLE;
        let rate = rate.clamp(10.0, if is_half { 15.0 } else { 60.0 });
        let pixels = (width * height) as f64 / if is_half { 4.0 } else { 1.0 };
        // More than this wouldn't look better.
        let most = (pixels * rate * 0.12).max(300_000.0);
        let most = if is_half { most.min(700_000.0) } else { most };
        Setup {
            width,
            height,
            is_half,
            rate: rate.round() as u32,
            bits: bits.clamp(100_000.0, most) as u32,
        }
    }

    fn start(&mut self, number: u32, tiles: Area, rate: f64, now: u64) {
        let Some(feed) = self.feeds.get_mut(&number) else {
            return;
        };
        let Some(area) = feed.encoder.begin_video(tiles) else {
            return;
        };
        let (width, height) = (even(area.width), even(area.height));
        let setup = self.setup((width, height), rate * 1.1);
        if is_video_size(width, height) {
            self.begin_run(number, tiles, setup, now);
        } else if let Some(feed) = self.feeds.get_mut(&number) {
            feed.encoder.end_video();
        }
    }

    /// The encoder has to know already where the video is.
    fn begin_run(&mut self, number: u32, tiles: Area, setup: Setup, now: u64) {
        let coder = self.codec.encoder(&setup);
        let Some(feed) = self.feeds.get_mut(&number) else {
            return;
        };
        let (Some(coder), Some(area)) = (coder, feed.encoder.video()) else {
            feed.encoder.end_video();
            self.wait_until = now + STEADY;
            return;
        };
        let run = self.next_run;
        self.next_run = self.next_run.wrapping_add(1);
        feed.video = Some(Video {
            run,
            tiles,
            area,
            setup,
            coder,
            waiting: VecDeque::new(),
            packets: Vec::new(),
            started: now,
            pushed: None,
            is_working: false,
        });
        self.waiting.push(Out::Send(ToNear::Begin {
            run,
            feed: number,
            area,
        }));
    }

    /// Its tiles stay with the video.
    fn end_run(&mut self, number: u32) {
        let video = self.feeds.get_mut(&number).and_then(|f| f.video.take());
        let Some(video) = video else { return };
        for packet in video.packets {
            self.rate.forget(packet);
        }
        if self.is_connected {
            let run = video.run;
            self.waiting.push(Out::Reset(Lane::Run(run)));
            self.waiting
                .push(Out::Send(ToNear::End { run, feed: number }));
        }
    }

    fn stop(&mut self, number: u32) {
        self.end_run(number);
        if let Some(feed) = self.feeds.get_mut(&number) {
            feed.encoder.end_video();
        }
    }

    fn fail(&mut self, number: u32, now: u64) {
        self.failures = self.failures.saturating_add(1);
        self.wait_until = now + STEADY;
        tracing::debug!("a video doesn't work, so there are tiles instead");
        self.stop(number);
    }

    /// Where videos are right now, as feeds and pixels
    pub fn videos(&self) -> Vec<(u32, Area)> {
        let area = |(number, feed): (&u32, &Feed)| Some((*number, feed.video.as_ref()?.area));
        self.feeds.iter().filter_map(area).collect()
    }
}
