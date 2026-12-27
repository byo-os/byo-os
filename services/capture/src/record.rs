//! Making a video of what is on the screen, in a thread of its own.
//!
//! It gets one picture after the other, and says when it wants the next one. So there are only as
//! many as the encoder can take, and the screen never waits for it.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use byo_capture::sound::{self, Choice, Heard, Stream};
use byo_kit::icons::Picture;

use crate::encoder::{self, Encoder};
use crate::mixer::Mixer;
use crate::picture::{self, Shared};
use crate::{mkv, names};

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
        std::fs::create_dir_all(&folder)
            .map_err(|e| format!("Can’t write to “{}”: {e}", folder.display()))?;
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
        if let Err(e) = finished.and(end.map_err(|e| format!("The video couldn’t be saved: {e}")))
        {
            // What there is until then can still be used.
            let path = finish(&file, &options.folder, &options.title).map_err(|_| e.clone())?;
            tell(Said::Warning(format!("The recording ended early. {e}")));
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
        let pixels =
            (shared.pixels()).map_err(|e| format!("The screen couldn’t be captured: {e}"))?;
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
                    tell(Said::Warning(format!(
                        "Sound is no longer being recorded. {why}"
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
                    Choice::Computer => "Computer audio isn’t being recorded.",
                    _ => "The microphone isn’t being recorded.",
                };
                tell(Said::Warning(format!("{what} {e}")));
            }
        }
    }
    streams
}

/// What a video is called that is complete, but isn't in its place yet
const COMPLETE: &str = "video";

/// Make the file for people from what was recorded, and put it where it belongs.
///
/// There is only ever one that counts, so a crash in between doesn't leave two of them.
fn finish(file: &Path, folder: &Path, title: &str) -> Result<PathBuf, String> {
    let video = file.with_extension(COMPLETE);
    encoder::convert(file, &video)?;
    let _ = std::fs::remove_file(file);
    place(&video, folder, title)
}

fn place(video: &Path, folder: &Path, title: &str) -> Result<PathBuf, String> {
    names::place(video, folder, title, "mp4")
        .map_err(|e| format!("Can’t write to “{}”: {e}", folder.display()))
}

/// What is left from before a crash. Look for it before anything new is recorded, which would
/// be found as well.
pub fn unfinished(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files = entries.map(|e| e.path());
    let is_ours = |p: &PathBuf| p.extension().is_some_and(|e| e == "mkv" || e == COMPLETE);
    let mut files: Vec<_> = files.filter(is_ours).collect();
    // If there are both of one, the first makes the second anew, and that is gone then.
    files.sort();
    files
}

/// Finish these. Returns where they are now.
pub fn recover(files: Vec<PathBuf>, to: &Path) -> Vec<PathBuf> {
    let recovered = files.into_iter().filter_map(|file| {
        // The encoder goes on for a moment after that.
        wait_for(&file)?;
        let title = file.file_stem()?.to_string_lossy().into_owned();
        let result = match file.extension().is_some_and(|e| e == COMPLETE) {
            true => place(&file, to, &title),
            false => finish(&file, to, &title),
        };
        result
            .inspect_err(|e| tracing::warn!("{} can't be recovered: {e}", file.display()))
            .ok()
    });
    recovered.collect()
}

/// Wait until nobody writes to a file any more. `None` if someone still does after a minute.
fn wait_for(file: &Path) -> Option<()> {
    let quiet = Duration::from_secs(10);
    for _ in 0..12 {
        let changed = std::fs::metadata(file).ok()?.modified().ok()?;
        let since = SystemTime::now()
            .duration_since(changed)
            .unwrap_or_default();
        if since >= quiet {
            return Some(());
        }
        std::thread::sleep(Duration::from_secs(5));
    }
    None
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

    /// A real video, if there is an `ffmpeg`
    #[test]
    fn a_short_video() {
        if !encoder::is_there() {
            return;
        }
        let folder = std::env::temp_dir().join(format!("byo-capture-video-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("Test.mkv");
        let mut encoder = Encoder::start(&file).unwrap();
        let write = |encoder: &mut Encoder| -> io::Result<()> {
            io::Write::write_all(&mut encoder.input, &mkv::header(65, 33, true))?;
            for time in [0, 40, 900] {
                let pixels = [time as u8, 100, 200, 255].repeat(65 * 33);
                mkv::block(&mut encoder.input, mkv::PICTURES, time, &pixels)?;
                mkv::block(&mut encoder.input, mkv::SOUND, time, &[0; 4 * 480])?;
            }
            Ok(())
        };
        let written = write(&mut encoder);
        encoder.finish().unwrap();
        written.unwrap();
        let path = finish(&file, &folder, "Test").unwrap();
        assert_eq!(path, folder.join("Test.mp4"));
        assert!(std::fs::metadata(&path).unwrap().len() > 1000);
        let left = std::fs::read_dir(&folder).unwrap().count();
        assert_eq!(left, 1, "one recording is one file");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn what_a_crash_leaves() {
        let folder = std::env::temp_dir().join(format!("byo-capture-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let to = folder.join("Desktop");
        std::fs::create_dir_all(&to).unwrap();
        for name in ["B.video", "A.video", "A.mkv", "C.mp4", "D.part"] {
            std::fs::write(folder.join(name), name).unwrap();
        }
        let found = unfinished(&folder);
        let expected = ["A.mkv", "A.video", "B.video"].map(|n| folder.join(n));
        assert_eq!(found, expected);
        // One that is complete only has to be moved, and isn't there twice afterwards.
        let old = SystemTime::now() - Duration::from_secs(60);
        let video = folder.join("B.video");
        let file = std::fs::File::options().write(true).open(&video).unwrap();
        file.set_modified(old).unwrap();
        assert_eq!(recover(vec![video.clone()], &to), [to.join("B.mp4")]);
        assert!(!video.exists());
        // Gone, as the one before it has replaced it
        assert!(recover(vec![video], &to).is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
