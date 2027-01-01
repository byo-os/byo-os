//! Making a video of what is on the screen, in a thread of its own.
//!
//! It gets one picture after the other, and says when it wants the next one. So there are only as
//! many as the encoder can take, and the screen never waits for it.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use byo_capture::encoder::Encoder;
use byo_capture::mixer::Mixer;
use byo_capture::sound::{self, Choice, Heard, Stream};
use byo_capture::videos::finish;
use byo_capture::{mkv, names};
use byo_kit::icons::Picture;
use byo_kit::tr;

use crate::picture::{self, Shared};

/// How often to look what there is to do
const TICK: Duration = Duration::from_millis(100);

/// Sound can come this much later than it was heard.
const LATE: Duration = Duration::from_millis(250);

/// If nothing changes, the last picture is written again after this time. So a crash doesn't cost
/// more than that, and players don't have to wait for a picture.
const AGAIN: Duration = Duration::from_secs(1);

#[derive(Debug, Clone)]
pub struct Options {
    pub microphone: Option<Choice>,
    pub has_computer: bool,
    /// The name of the file, without what comes after the dot
    pub title: String,
    pub folder: PathBuf,
}

enum Message {
    Picture(Shared),
    Sound(usize, Vec<f32>),
    SoundEnded(String),
    Pause(bool),
    Stop,
    Discard,
}

/// What the thread says
#[derive(Debug)]
pub enum Said {
    /// It wants the next picture.
    Next,
    /// Something is missing, but it goes on.
    Warning(String),
    /// Where the video is, and its first picture. `None` if it was thrown away.
    Done(Result<Option<(PathBuf, Picture)>, String>),
}

pub struct Recorder {
    sender: Sender<Message>,
}

impl Recorder {
    pub fn start(options: Options, tell: impl Fn(Said) + Send + 'static) -> io::Result<Self> {
        let (sender, messages) = channel();
        let sounds = sender.clone();
        let run = move || {
            let result = Recording::run(&options, sounds, &messages, &tell);
            tell(Said::Done(result));
        };
        std::thread::Builder::new()
            .name("recorder".into())
            .spawn(run)?;
        Ok(Self { sender })
    }

    // If the thread has ended, it has said why.

    pub fn picture(&self, picture: Shared) {
        let _ = self.sender.send(Message::Picture(picture));
    }

    pub fn pause(&self, is_paused: bool) {
        let _ = self.sender.send(Message::Pause(is_paused));
    }

    pub fn stop(&self) {
        let _ = self.sender.send(Message::Stop);
    }

    pub fn discard(&self) {
        let _ = self.sender.send(Message::Discard);
    }
}

/// How long it has recorded, without the pauses
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    start: Instant,
    paused: Duration,
    since: Option<Instant>,
}

impl Clock {
    pub fn new(now: Instant) -> Self {
        Self {
            start: now,
            paused: Duration::ZERO,
            since: None,
        }
    }

    pub fn pause(&mut self, is_paused: bool, now: Instant) {
        match (is_paused, self.since) {
            (true, None) => self.since = Some(now),
            (false, Some(since)) => {
                self.paused += now.saturating_duration_since(since);
                self.since = None;
            }
            _ => {}
        }
    }

    pub fn is_paused(&self) -> bool {
        self.since.is_some()
    }

    pub fn at(&self, now: Instant) -> Duration {
        let now = self.since.unwrap_or(now);
        now.saturating_duration_since(self.start)
            .saturating_sub(self.paused)
    }
}

/// The pixels of a picture in one of another size, in case the screen has another one now. What
/// is too much is left out, and what is missing is black.
fn fit(pixels: Vec<u8>, (width, height): (u32, u32), (to_width, to_height): (u32, u32)) -> Vec<u8> {
    if (width, height) == (to_width, to_height) {
        return pixels;
    }
    let (row, to_row) = (width as usize * 4, to_width as usize * 4);
    let mut fitted = vec![0; to_row * to_height as usize];
    let rows = pixels
        .chunks_exact(row)
        .zip(fitted.chunks_exact_mut(to_row));
    for (from, to) in rows {
        let shared = row.min(to_row);
        to[..shared].copy_from_slice(&from[..shared]);
    }
    fitted
}

struct Recording {
    encoder: Encoder,
    size: (u32, u32),
    clock: Clock,
    last: Vec<u8>,
    /// When that was written, in milliseconds
    last_time: u64,
    mixer: Mixer,
    has_sound: bool,
    first: Picture,
}

/// How it ended
enum End {
    Kept,
    Discarded,
}

impl Recording {
    fn run(
        options: &Options,
        sounds: Sender<Message>,
        messages: &Receiver<Message>,
        tell: &impl Fn(Said),
    ) -> Result<Option<(PathBuf, Picture)>, String> {
        let folder = names::unfinished();
        std::fs::create_dir_all(&folder).map_err(|e| {
            tr!(
                "Can’t write to “{folder}”: {error}",
                folder = folder.display(),
                error = e
            )
        })?;
        let file = folder.join(format!("{}.mkv", options.title));
        // Whoever wants to record sound has to be asked first on macOS, which takes a moment.
        let streams = listen(options, &sounds, tell);
        drop(sounds);
        tell(Said::Next);
        let Some(mut recording) = Self::first(messages, &streams, &file)? else {
            return Ok(None);
        };
        tell(Said::Next);
        let end = recording.go_on(messages, tell);
        drop(streams);
        let Self { encoder, first, .. } = recording;
        if let Ok(End::Discarded) = end {
            encoder.abort();
            let _ = std::fs::remove_file(&file);
            return Ok(None);
        }
        // If it can't be written any more, ffmpeg knows why.
        let finished = encoder.finish();
        if let Err(e) =
            finished.and(end.map_err(|e| tr!("The video couldn’t be saved: {error}", error = e)))
        {
            // What there is until then can still be used.
            let path = finish(&file, &options.folder, &options.title).map_err(|_| e.clone())?;
            tell(Said::Warning(tr!(
                "The recording ended early. {error}",
                error = e
            )));
            return Ok(Some((path, first)));
        }
        let path = finish(&file, &options.folder, &options.title)?;
        Ok(Some((path, first)))
    }

    /// Begin once there is something to see, as only then it is known how large it is.
    fn first(
        messages: &Receiver<Message>,
        streams: &[Stream],
        file: &Path,
    ) -> Result<Option<Self>, String> {
        let shared = loop {
            match messages.recv() {
                Ok(Message::Picture(picture)) => break picture,
                Ok(Message::Stop | Message::Discard) | Err(_) => return Ok(None),
                Ok(_) => {}
            }
        };
        let size = (shared.width, shared.height);
        let pixels = (shared.pixels())
            .map_err(|e| tr!("The screen couldn’t be captured: {error}", error = e))?;
        let first = picture::from_bgra(&pixels, size.0, size.1, false);
        let encoder = Encoder::start(file)?;
        let rates: Vec<_> = streams.iter().map(|s| s.format.rate).collect();
        let mut recording = Self {
            encoder,
            size,
            clock: Clock::new(Instant::now()),
            last: pixels,
            last_time: 0,
            mixer: Mixer::new(&rates),
            has_sound: !streams.is_empty(),
            first: first.shrink(1024),
        };
        let header = mkv::header(size.0, size.1, recording.has_sound);
        let written = io::Write::write_all(&mut recording.encoder.input, &header);
        // If this fails, `ffmpeg` says why when it is finished.
        if written.and_then(|()| recording.write_last(0)).is_err() {
            recording.encoder.finish()?;
            return Err("ffmpeg quit unexpectedly".to_owned());
        }
        Ok(Some(recording))
    }

    fn write_last(&mut self, time: u64) -> io::Result<()> {
        self.last_time = time;
        mkv::block(&mut self.encoder.input, mkv::PICTURES, time, &self.last)
    }

    /// Write the sound until a moment.
    fn write_sound(&mut self, until: Duration) -> io::Result<()> {
        if !self.has_sound {
            return Ok(());
        }
        let rate = u128::from(mkv::RATE);
        let until = (until.as_millis() * rate / 1000) as u64;
        // A long time without any would need a lot of memory at once.
        while self.mixer.taken < until {
            let time = self.mixer.taken * 1000 / u64::from(mkv::RATE);
            let next = until.min(self.mixer.taken + u64::from(mkv::RATE));
            let samples = self.mixer.take(next);
            mkv::block(&mut self.encoder.input, mkv::SOUND, time, &samples)?;
        }
        Ok(())
    }

    fn go_on(&mut self, messages: &Receiver<Message>, tell: &impl Fn(Said)) -> io::Result<End> {
        loop {
            match messages.recv_timeout(TICK) {
                Ok(Message::Picture(picture)) => {
                    let time = self.clock.at(Instant::now()).as_millis() as u64;
                    // One that is gone already only means that there is one less.
                    if let Ok(pixels) = picture.pixels() {
                        self.last = fit(pixels, (picture.width, picture.height), self.size);
                        if !self.clock.is_paused() {
                            // Players want each one later than the one before.
                            self.write_last(time.max(self.last_time + 1))?;
                        }
                    }
                    tell(Said::Next);
                }
                Ok(Message::Sound(source, samples)) if !self.clock.is_paused() => {
                    self.mixer.push(source, &samples);
                }
                Ok(Message::Sound(..)) => {}
                Ok(Message::SoundEnded(why)) => {
                    tell(Said::Warning(tr!(
                        "Sound is no longer being recorded. {why}",
                        why
                    )));
                }
                Ok(Message::Pause(is_paused)) => {
                    self.clock.pause(is_paused, Instant::now());
                    self.mixer.clear();
                }
                Ok(Message::Discard) => return Ok(End::Discarded),
                Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if self.clock.is_paused() {
                continue;
            }
            let now = self.clock.at(Instant::now());
            self.write_sound(now.saturating_sub(LATE))?;
            if now.as_millis() as u64 >= self.last_time + AGAIN.as_millis() as u64 {
                self.write_last(now.as_millis() as u64)?;
            }
        }
        let now = self.clock.at(Instant::now());
        self.write_sound(now)?;
        // It ends with a picture, so that it is as long as it was recorded.
        self.write_last((now.as_millis() as u64).max(self.last_time + 1))?;
        Ok(End::Kept)
    }
}

/// Start to listen to all that was chosen. What doesn't work is left out.
fn listen(options: &Options, sounds: &Sender<Message>, tell: &impl Fn(Said)) -> Vec<Stream> {
    let computer = options.has_computer.then_some(Choice::Computer);
    let chosen = options.microphone.iter().cloned().chain(computer);
    let mut streams: Vec<Stream> = Vec::new();
    for choice in chosen {
        let index = streams.len();
        let sender = sounds.clone();
        // Each device has as many channels as it likes, which is known only once it has started.
        let (is_known, known) = channel::<u16>();
        let mut channels = None;
        let hear = move |heard| {
            let channels = *channels.get_or_insert_with(|| known.recv().unwrap_or(2));
            let message = match heard {
                Heard::Samples(s) => Message::Sound(index, sound::to_stereo(&s, channels)),
                Heard::Ended(why) => Message::SoundEnded(why),
            };
            let _ = sender.send(message);
        };
        match sound::start(&choice, hear) {
            Ok(stream) => {
                let _ = is_known.send(stream.format.channels);
                streams.push(stream);
            }
            Err(e) => {
                let what = match choice {
                    Choice::Computer => tr!("Computer audio isn’t being recorded."),
                    _ => tr!("The microphone isn’t being recorded."),
                };
                tell(Said::Warning(format!("{what} {e}")));
            }
        }
    }
    streams
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_dont_count() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut clock = Clock::new(start);
        assert_eq!(clock.at(at(2)), Duration::from_secs(2));
        clock.pause(true, at(3));
        clock.pause(true, at(4));
        assert!(clock.is_paused());
        assert_eq!(clock.at(at(10)), Duration::from_secs(3));
        clock.pause(false, at(10));
        clock.pause(false, at(11));
        assert_eq!(clock.at(at(12)), Duration::from_secs(5));
    }

    #[test]
    fn another_size() {
        let pixels = vec![1; 4 * 2 * 2];
        assert_eq!(fit(pixels.clone(), (2, 2), (2, 2)), pixels);
        let fitted = fit(pixels.clone(), (2, 2), (1, 3));
        assert_eq!(fitted, [1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0]);
        let fitted = fit(pixels, (2, 2), (3, 1));
        assert_eq!(fitted, [1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0]);
    }
}
