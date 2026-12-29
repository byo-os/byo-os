//! The side that shows the pictures. All that comes there is hostile.

use std::collections::{BTreeMap, VecDeque};

use super::is_video_size;
use crate::bytes::Broken;
use crate::codec::{Codec, Coder, Output};
use crate::decoder::Decoder;
use crate::encoder::even;
use crate::wire::{MOST_FEEDS, ToFar, ToNear};
use crate::yuv::from_nv12;
use crate::{Area, MOST_PIXELS, is_newer};

const MOST_RUNS: usize = 4;

/// In milliseconds. A decoder may keep one picture until the next one comes, but not longer.
const PATIENCE: u64 = 400;
const FIRST_PATIENCE: u64 = 1_500;

/// What may wait for a decoder
const MOST_WAITING: usize = 120;
const MOST_BYTES: usize = 32 << 20;

/// So many feeds that aren't there any more are remembered, as something about them may come late.
const MOST_GONE: usize = 256;

/// What to show
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    /// There is one, or it has begun anew, and nothing of it is there yet.
    New(u32),
    Changed {
        feed: u32,
        areas: Vec<Area>,
    },
    Gone(u32),
}

struct Waiting {
    number: u32,
    after: u32,
    mask: Vec<u8>,
    bytes: usize,
    at: u64,
}

struct Run {
    number: u32,
    area: Area,
    /// Of the decoded pictures
    size: (usize, usize),
    coder: Box<dyn Coder>,
    waiting: VecDeque<Waiting>,
    /// The newest one that is decoded, but builds on a frame that isn't there yet
    held: Option<(Waiting, Vec<u8>)>,
    is_working: bool,
}

struct Feed {
    decoder: Decoder,
    has_alpha: bool,
    /// All of it was there once.
    is_whole: bool,
    run: Option<Run>,
    /// The last one that is over
    ended: Option<u32>,
}

impl Feed {
    fn is_over(&self, run: u32) -> bool {
        self.ended.is_some_and(|ended| !is_newer(run, ended))
    }

    fn end(&mut self, run: u32) {
        if !self.is_over(run) {
            self.ended = Some(run);
        }
        if self.run.as_ref().is_some_and(|r| !is_newer(r.number, run)) {
            self.run = None;
        }
    }

    /// What the decoder has. The error is that it doesn't work.
    fn decode(&mut self, now: u64) -> Result<(), ()> {
        let Some(run) = &mut self.run else {
            return Ok(());
        };
        while let Some(output) = run.coder.poll() {
            let (Output::Data(data), Some(waiting)) = (output, run.waiting.pop_front()) else {
                return Err(());
            };
            run.is_working = true;
            // Older ones that weren't shown aren't missed.
            run.held = Some((waiting, data));
        }
        let patience = match run.is_working {
            true => PATIENCE,
            false => FIRST_PATIENCE,
        };
        // The one after the oldest, as that is what pushes the oldest one out
        match run.waiting.get(1) {
            Some(next) if next.at + patience < now => Err(()),
            _ => Ok(()),
        }
    }

    /// Show the newest picture, if the frames before it are there.
    fn show(&mut self) -> Result<Vec<Area>, Broken> {
        let Some(run) = &mut self.run else {
            return Ok(Vec::new());
        };
        let can_show = |(w, _): &mut (Waiting, Vec<u8>)| self.decoder.can_show(w.after);
        let Some((waiting, data)) = run.held.take_if(can_show) else {
            return Ok(Vec::new());
        };
        let (width, height) = run.size;
        let pixels = from_nv12(&data, width, height).ok_or(Broken("the size of a picture"))?;
        let pixels = (&pixels[..], width);
        self.decoder
            .show(waiting.number, run.area, &waiting.mask, pixels)
    }
}

pub struct Near {
    codec: Box<dyn Codec>,
    can_decode: bool,
    feeds: BTreeMap<u32, Feed>,
    gone: VecDeque<u32>,
    news: Vec<News>,
    say: Vec<ToFar>,
    pong: Option<u64>,
}

impl Near {
    /// `can_decode` is whether `codec` has decoders.
    pub fn new(codec: Box<dyn Codec>, can_decode: bool) -> Self {
        Self {
            codec,
            can_decode,
            feeds: BTreeMap::new(),
            gone: VecDeque::new(),
            news: Vec::new(),
            say: Vec::new(),
            pong: None,
        }
    }

    /// There is a new connection, and this is the first message for it. What is shown stays.
    pub fn connected(&mut self) -> ToFar {
        self.say.clear();
        let last = |(number, feed): (&u32, &mut Feed)| {
            feed.run = None;
            (*number, feed.decoder.resume())
        };
        ToFar::Hello {
            can_decode: self.can_decode,
            feeds: self.feeds.iter_mut().map(last).collect(),
        }
    }

    /// Nobody needs this one any more.
    pub fn remove(&mut self, feed: u32) {
        self.feeds.remove(&feed);
        self.forget(feed);
    }

    fn forget(&mut self, feed: u32) {
        if !self.gone.contains(&feed) {
            self.gone.push_back(feed);
        }
        if self.gone.len() > MOST_GONE {
            self.gone.pop_front();
        }
    }

    /// The pixels of a feed as [`Decoder::pixels`] has them, and its width and height
    pub fn picture(&self, feed: u32) -> Option<(&[u32], usize, usize)> {
        let decoder = &self.feeds.get(&feed)?.decoder;
        let (width, height) = decoder.size();
        Some((decoder.pixels(), width, height))
    }

    pub fn has_alpha(&self, feed: u32) -> bool {
        self.feeds.get(&feed).is_some_and(|f| f.has_alpha)
    }

    /// Whether every part of it was there at least once
    pub fn is_whole(&self, feed: u32) -> bool {
        self.feeds.get(&feed).is_some_and(|f| f.is_whole)
    }

    /// The last [`ToFar::Ping`] that was answered
    pub fn pong(&self) -> Option<u64> {
        self.pong
    }

    /// After an error, the connection has to end. There can be a new one.
    pub fn hear(&mut self, message: ToNear, now: u64) -> Result<(), Broken> {
        match message {
            ToNear::Size {
                feed,
                width,
                height,
                has_alpha,
            } => self.begin(feed, (width as usize, height as usize), has_alpha),
            ToNear::Frame {
                packet,
                feed,
                is_whole,
                data,
            } => {
                self.say.push(ToFar::Got { packet, queue: 0 });
                self.frame(feed, is_whole, &data)
            }
            ToNear::Gone { packet, feed } => {
                self.say.push(ToFar::Got { packet, queue: 0 });
                if self.feeds.remove(&feed).is_some() {
                    self.news.push(News::Gone(feed));
                }
                self.forget(feed);
                Ok(())
            }
            ToNear::Begin { run, feed, area } => self.begin_run(run, feed, area),
            ToNear::Picture {
                packet,
                run,
                number,
                after,
                mask,
                data,
            } => {
                let waiting = Waiting {
                    number,
                    after,
                    mask,
                    bytes: data.len(),
                    at: now,
                };
                let queue = self.push(run, waiting, data);
                self.say.push(ToFar::Got { packet, queue });
                Ok(())
            }
            ToNear::End { run, feed } => {
                if let Some(feed) = self.feeds.get_mut(&feed) {
                    feed.end(run);
                }
                Ok(())
            }
            ToNear::Pong(number) => {
                self.pong = Some(number);
                Ok(())
            }
        }
    }

    fn begin(
        &mut self,
        number: u32,
        (width, height): (usize, usize),
        has_alpha: bool,
    ) -> Result<(), Broken> {
        if self.gone.contains(&number) {
            return Ok(());
        }
        let ended = self.feeds.remove(&number).and_then(|f| f.ended);
        let size = |feed: &Feed| feed.decoder.size().0 * feed.decoder.size().1;
        let pixels: usize = self.feeds.values().map(size).sum();
        // The decoder looks at the size, too, but that is where memory is needed already.
        let is_possible = crate::is_possible(width, height);
        if !is_possible || self.feeds.len() >= MOST_FEEDS || pixels + width * height > MOST_PIXELS {
            return Err(Broken("too many pictures"));
        }
        let mut decoder = Decoder::new(width, height)?;
        if has_alpha {
            decoder.set_alpha(true);
        }
        let feed = Feed {
            decoder,
            has_alpha,
            is_whole: false,
            run: None,
            ended,
        };
        self.feeds.insert(number, feed);
        self.news.push(News::New(number));
        Ok(())
    }

    fn frame(&mut self, number: u32, is_whole: bool, data: &[u8]) -> Result<(), Broken> {
        // It may just be gone.
        let Some(feed) = self.feeds.get_mut(&number) else {
            return Ok(());
        };
        match feed.decoder.decode(data) {
            Ok(changed) => {
                feed.is_whole |= is_whole;
                self.news.push(News::Changed {
                    feed: number,
                    areas: changed.areas,
                });
                Ok(())
            }
            Err(e) => {
                // It has to begin anew, so the next connection doesn't mention it.
                self.feeds.remove(&number);
                Err(e)
            }
        }
    }

    fn begin_run(&mut self, run: u32, number: u32, area: Area) -> Result<(), Broken> {
        let count = self.feeds.values().filter(|f| f.run.is_some()).count();
        let Some(feed) = self.feeds.get_mut(&number) else {
            return Ok(());
        };
        if feed.is_over(run) {
            return Ok(());
        }
        let size = (even(area.width), even(area.height));
        if !feed.decoder.is_place(area) || !is_video_size(size.0, size.1) {
            return Err(Broken("the video isn't in the picture"));
        }
        let is_one_more = feed.run.is_none();
        feed.run = None;
        let coder = match count < MOST_RUNS || !is_one_more {
            true => self.codec.decoder(size.0, size.1),
            false => None,
        };
        let Some(coder) = coder else {
            feed.end(run);
            self.say.push(ToFar::Failed(run));
            return Ok(());
        };
        feed.run = Some(Run {
            number: run,
            area,
            size,
            coder,
            waiting: VecDeque::new(),
            held: None,
            is_working: false,
        });
        Ok(())
    }

    /// Returns how many wait there.
    fn push(&mut self, run: u32, waiting: Waiting, data: Vec<u8>) -> u8 {
        let has_run = |f: &&mut Feed| f.run.as_ref().is_some_and(|r| r.number == run);
        let Some(feed) = self.feeds.values_mut().find(has_run) else {
            return 0;
        };
        let Some(there) = &mut feed.run else { return 0 };
        there.waiting.push_back(waiting);
        let count = there.waiting.len();
        let bytes: usize = there.waiting.iter().map(|w| w.bytes).sum();
        if count > MOST_WAITING || bytes > MOST_BYTES || !there.coder.push(data) {
            feed.end(run);
            self.say.push(ToFar::Failed(run));
            return 0;
        }
        count.min(255) as u8
    }

    /// What is new since the last time. While there [is a video](Near::has_video), this has to be called often.
    pub fn poll(&mut self, now: u64) -> Vec<News> {
        for (number, feed) in &mut self.feeds {
            let Some(run) = feed.run.as_ref().map(|r| r.number) else {
                continue;
            };
            let decoded = feed.decode(now);
            match (decoded, feed.show()) {
                (Ok(()), Ok(areas)) if areas.is_empty() => {}
                (Ok(()), Ok(areas)) => self.news.push(News::Changed {
                    feed: *number,
                    areas,
                }),
                _ => {
                    feed.end(run);
                    self.say.push(ToFar::Failed(run));
                }
            }
        }
        std::mem::take(&mut self.news)
    }

    pub fn has_video(&self) -> bool {
        self.feeds.values().any(|f| f.run.is_some())
    }

    /// What to tell the other side
    pub fn say(&mut self) -> Vec<ToFar> {
        std::mem::take(&mut self.say)
    }
}
