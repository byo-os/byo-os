//! Recording a video, in a thread of its own: the pictures that the window shows, and what a microphone hears. The rest is that of
//! the recorder of the screen, see `services/capture`.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use byo_cameras::frame::{Frame, Shape};
use byo_cameras::grab::Shot;
use byo_capture::encoder::Encoder;
use byo_capture::mixer::Mixer;
use byo_capture::mkv::{self, Pixels};
use byo_capture::sound::{self, Choice, Heard, Stream};
use byo_capture::videos;
use byo_kit::folders;
use byo_kit::tr;

/// How often to look what there is to do
const TICK: Duration = Duration::from_millis(100);

/// Sound can come this much later than it was heard.
const LATE: Duration = Duration::from_millis(250);

/// If the camera gives nothing for this long, the last picture is written again, so that a crash costs no more.
const AGAIN: Duration = Duration::from_secs(1);

/// How many pictures may wait for the encoder. If it is too slow, the next ones are left out.
const MOST: usize = 6;

#[derive(Debug, Clone)]
pub struct Options {
    pub microphone: Option<Choice>,
    /// The name of the file, without what comes after the dot
    pub title: String,
    pub folder: PathBuf,
    /// Where it is until it is done
    pub unfinished: PathBuf,
}

enum Message {
    Picture(Shot, Shape),
    Sound(Vec<f32>),
    SoundEnded(String),
    Stop,
}

/// What the thread says
#[derive(Debug, PartialEq)]
pub enum Said {
    /// The first picture is in it.
    Started,
    /// Something is missing, but it goes on.
    Warning(String),
    /// Where the video is. `None` if there was nothing in it
    Done(Result<Option<PathBuf>, String>),
}

pub struct Recorder {
    sender: Sender<Message>,
    waiting: Arc<AtomicUsize>,
}

/// Where what isn't done yet is
pub fn unfinished() -> PathBuf {
    folders::data().join("byo-os/camera")
}

impl Recorder {
    pub fn start(options: Options, tell: impl Fn(Said) + Send + 'static) -> io::Result<Self> {
        let (sender, messages) = channel();
        let waiting: Arc<AtomicUsize> = Arc::default();
        let (sounds, left) = (sender.clone(), waiting.clone());
        let run = move || {
            let result = record(&options, sounds, &messages, &left, &tell);
            tell(Said::Done(result));
        };
        std::thread::Builder::new()
            .name("recorder".into())
            .spawn(run)?;
        Ok(Self { sender, waiting })
    }

    // If the thread has ended, it has said why.

    pub fn picture(&self, shot: &Shot, shape: Shape) {
        if self.waiting.load(Ordering::Relaxed) >= MOST {
            return;
        }
        self.waiting.fetch_add(1, Ordering::Relaxed);
        let _ = self.sender.send(Message::Picture(shot.clone(), shape));
    }

    pub fn stop(&self) {
        let _ = self.sender.send(Message::Stop);
    }
}

struct Recording {
    encoder: Encoder,
    /// All pictures have the size of the first one.
    size: (usize, usize),
    start: Instant,
    last: Frame,
    /// When that was written, in milliseconds
    last_time: u64,
    mixer: Mixer,
    has_sound: bool,
}

fn record(
    options: &Options,
    sounds: Sender<Message>,
    messages: &Receiver<Message>,
    waiting: &AtomicUsize,
    tell: &impl Fn(Said),
) -> Result<Option<PathBuf>, String> {
    let folder = &options.unfinished;
    std::fs::create_dir_all(folder).map_err(|e| {
        tr!(
            "Can’t write to “{folder}”: {error}",
            folder = folder.display(),
            error = e
        )
    })?;
    let file = folder.join(format!("{}.mkv", options.title));
    // This can take a moment, and macOS may ask first.
    let stream = listen(options, sounds, tell);
    let first = loop {
        match messages.recv() {
            // Those that have waited for the microphone are too old.
            Ok(Message::Picture(..)) if waiting.fetch_sub(1, Ordering::Relaxed) > 1 => {}
            Ok(Message::Picture(shot, shape)) => break shot.frame.shaped(&shape),
            Ok(Message::SoundEnded(why)) => tell(sound_ended(&why)),
            Ok(Message::Sound(_)) => {}
            Ok(Message::Stop) | Err(_) => return Ok(None),
        }
    };
    let mut recording = Recording::begin(first, stream.as_ref(), &file)?;
    tell(Said::Started);
    let end = recording.go_on(messages, waiting, tell);
    drop(stream);
    // If it can't be written any more, ffmpeg knows why.
    let finished = recording.encoder.finish();
    let failed = |e: io::Error| tr!("The video couldn’t be saved: {error}", error = e);
    let problem = finished.and(end.map_err(failed)).err();
    match (
        videos::finish(&file, &options.folder, &options.title),
        problem,
    ) {
        (Ok(path), None) => Ok(Some(path)),
        // What there is until then can still be used.
        (Ok(path), Some(e)) => {
            tell(Said::Warning(tr!(
                "The recording ended early. {error}",
                error = e
            )));
            Ok(Some(path))
        }
        (Err(_), Some(e)) | (Err(e), None) => Err(e),
    }
}

fn sound_ended(why: &str) -> Said {
    Said::Warning(tr!("Sound is no longer being recorded. {why}", why))
}

/// Listen to the microphone, if one was chosen. A video without sound is better than none.
fn listen(options: &Options, sounds: Sender<Message>, tell: &impl Fn(Said)) -> Option<Stream> {
    let choice = options.microphone.as_ref()?;
    let hear = move |heard| {
        let message = match heard {
            Heard::Samples(samples) => Message::Sound(samples),
            Heard::Ended(why) => Message::SoundEnded(why),
        };
        let _ = sounds.send(message);
    };
    let stream = sound::start_stereo(choice, hear);
    let warn = |e: &String| {
        let text = tr!(
            "The video is being recorded without sound. {error}",
            error = e
        );
        tell(Said::Warning(text));
    };
    stream.inspect_err(warn).ok()
}

impl Recording {
    fn begin(first: Frame, stream: Option<&Stream>, file: &Path) -> Result<Self, String> {
        let size = (first.width, first.height);
        let pixels = Pixels::Yuv420 {
            is_full: first.is_full,
        };
        let has_sound = stream.is_some();
        let rates: Vec<_> = stream.iter().map(|s| s.format.rate).collect();
        let mut recording = Self {
            encoder: Encoder::start(file)?,
            size,
            start: Instant::now(),
            last: first,
            last_time: 0,
            mixer: Mixer::new(&rates),
            has_sound,
        };
        let header = mkv::header_of(pixels, size.0 as u32, size.1 as u32, has_sound);
        let written = recording.encoder.input.write_all(&header);
        // If this fails, `ffmpeg` says why when it is finished.
        if written.and_then(|()| recording.write_last(0)).is_err() {
            recording.encoder.finish()?;
            return Err("ffmpeg quit unexpectedly".to_owned());
        }
        Ok(recording)
    }

    fn write_last(&mut self, time: u64) -> io::Result<()> {
        self.last_time = time;
        let input = &mut self.encoder.input;
        mkv::block(input, mkv::PICTURES, time, &self.last.pixels)
    }

    /// Write the sound until a moment.
    fn write_sound(&mut self, until: Duration) -> io::Result<()> {
        if !self.has_sound {
            return Ok(());
        }
        let rate = u64::from(mkv::RATE);
        let until = until.as_millis() as u64 * rate / 1000;
        while self.mixer.taken < until {
            let time = self.mixer.taken * 1000 / rate;
            let next = until.min(self.mixer.taken + rate);
            let samples = self.mixer.take(next);
            mkv::block(&mut self.encoder.input, mkv::SOUND, time, &samples)?;
        }
        Ok(())
    }

    fn go_on(
        &mut self,
        messages: &Receiver<Message>,
        waiting: &AtomicUsize,
        tell: &impl Fn(Said),
    ) -> io::Result<()> {
        loop {
            match messages.recv_timeout(TICK) {
                Ok(Message::Picture(shot, shape)) => {
                    waiting.fetch_sub(1, Ordering::Relaxed);
                    let shape = Shape {
                        size: self.size,
                        ..shape
                    };
                    let is_full = self.last.is_full;
                    self.last = shot.frame.shaped(&shape);
                    // It is said once for all of them, and doesn't change while a camera is on.
                    self.last.is_full = is_full;
                    let time = shot.time.saturating_duration_since(self.start);
                    // Players want each one later than the one before.
                    self.write_last((time.as_millis() as u64).max(self.last_time + 1))?;
                }
                Ok(Message::Sound(samples)) => self.mixer.push(0, &samples),
                Ok(Message::SoundEnded(why)) => tell(sound_ended(&why)),
                Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = self.start.elapsed();
            self.write_sound(now.saturating_sub(LATE))?;
            if now.as_millis() as u64 >= self.last_time + AGAIN.as_millis() as u64 {
                self.write_last(now.as_millis() as u64)?;
            }
        }
        let now = self.start.elapsed();
        self.write_sound(now)?;
        // It ends with a picture, so that it is as long as it was recorded.
        self.write_last((now.as_millis() as u64).max(self.last_time + 1))
    }
}

#[cfg(test)]
mod tests {
    use byo_capture::encoder;

    use super::*;

    /// A real video, if there is an `ffmpeg`
    #[test]
    fn a_short_video() {
        if !encoder::is_there() {
            return;
        }
        let folder =
            std::env::temp_dir().join(format!("byo-camera-recorded-{}", std::process::id()));
        let options = Options {
            microphone: None,
            title: "Video".into(),
            folder: folder.join("Camera"),
            unfinished: folder.join("unfinished"),
        };
        let (sender, messages) = channel();
        let frame = Arc::new(Frame::plain(64, 48, [90, 100, 150]));
        // Someone zooms in, which doesn't change the size.
        let mut shape = frame.whole();
        for part in [64, 32, 20] {
            shape.area.width = part;
            let shot = Shot {
                frame: frame.clone(),
                time: Instant::now(),
            };
            sender.send(Message::Picture(shot, shape)).unwrap();
        }
        sender.send(Message::Stop).unwrap();
        let said = std::cell::RefCell::new(Vec::new());
        let tell = |s| said.borrow_mut().push(s);
        // The first two aren't left out here.
        let waiting = AtomicUsize::new(1);
        let path = record(&options, sender, &messages, &waiting, &tell);
        let path = path.unwrap().unwrap();
        assert_eq!(path, folder.join("Camera/Video.mp4"));
        assert!(std::fs::metadata(&path).unwrap().len() > 500);
        assert_eq!(said.into_inner(), [Said::Started]);
        let left = std::fs::read_dir(&options.unfinished).unwrap().count();
        assert_eq!(left, 0);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn nothing_to_see() {
        let folder = std::env::temp_dir().join(format!("byo-camera-none-{}", std::process::id()));
        let options = Options {
            microphone: None,
            title: "Video".into(),
            folder: folder.clone(),
            unfinished: folder.clone(),
        };
        let (sender, messages) = channel();
        sender.send(Message::Stop).unwrap();
        let waiting = AtomicUsize::new(0);
        let done = record(&options, sender, &messages, &waiting, &|_| ());
        assert_eq!(done, Ok(None));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
