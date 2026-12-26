//! Recording into a file, in a thread of its own, so that nothing is lost while the window is
//! busy.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use byo_capture::sound::{self, Choice, Heard};

use crate::library;
use crate::wav::{Format, Writer};
use crate::wave::Meter;

/// How many bars of the wave there are for a second
pub const BARS: u32 = 10;

/// A crash costs no more than this.
const SYNC: Duration = Duration::from_secs(1);

/// There is always some noise. If there is none for so long, the microphone isn't allowed.
const SILENT: f64 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    /// One channel, 16 bits
    Voice,
    /// Two channels, 24 bits
    Music,
}

impl Quality {
    pub fn from_name(name: &str) -> Self {
        match name {
            "music" => Self::Music,
            _ => Self::Voice,
        }
    }

    fn format(self, rate: u32) -> Format {
        let (channels, bits) = match self {
            Self::Voice => (1, 16),
            Self::Music => (2, 24),
        };
        Format {
            rate,
            channels,
            bits,
        }
    }
}

enum Message {
    /// With two channels
    Sound(Vec<f32>),
    Ended(String),
    Pause(bool),
    Stop,
}

/// What the thread says
#[derive(Debug)]
pub enum Said {
    /// The device is there, and it has begun.
    Started,
    /// How loud it was since the last time, and how long the recording is
    Heard(Vec<f32>, f64),
    /// Nothing at all comes from the microphone.
    Silent,
    /// Where it is, and why it has ended if nobody wanted that
    Done(Option<PathBuf>, Option<String>),
}

pub struct Recorder {
    sender: Sender<Message>,
}

impl Recorder {
    pub fn start(
        folder: PathBuf,
        title: String,
        choice: Choice,
        quality: Quality,
        tell: impl Fn(Said) + Send + 'static,
    ) -> io::Result<Self> {
        let (sender, messages) = channel();
        let sounds = sender.clone();
        let run = move || {
            let (path, problem) =
                match run(&folder, &title, &choice, quality, sounds, &messages, &tell) {
                    Ok(done) => done,
                    Err(e) => (None, Some(e)),
                };
            tell(Said::Done(path, problem));
        };
        std::thread::Builder::new()
            .name("recorder".into())
            .spawn(run)?;
        Ok(Self { sender })
    }

    // If the thread has ended, it has said why.

    pub fn pause(&self, is_paused: bool) {
        let _ = self.sender.send(Message::Pause(is_paused));
    }

    pub fn stop(&self) {
        let _ = self.sender.send(Message::Stop);
    }
}

fn run(
    folder: &Path,
    title: &str,
    choice: &Choice,
    quality: Quality,
    sounds: Sender<Message>,
    messages: &Receiver<Message>,
    tell: &impl Fn(Said),
) -> Result<(Option<PathBuf>, Option<String>), String> {
    // How many channels there are is known only once it has started.
    let (is_known, known) = channel::<u16>();
    let mut channels = None;
    let hear = move |heard| {
        let channels = *channels.get_or_insert_with(|| known.recv().unwrap_or(2));
        let message = match heard {
            Heard::Samples(samples) => Message::Sound(sound::to_stereo(&samples, channels)),
            Heard::Ended(why) => Message::Ended(why),
        };
        let _ = sounds.send(message);
    };
    let stream = sound::start(choice, hear)?;
    let _ = is_known.send(stream.format.channels);
    let failed = |e: io::Error| format!("Can't write to {}: {e}", folder.display());
    let part = library::new_file(folder, title).map_err(failed)?;
    let format = quality.format(stream.format.rate);
    let mut writer = Writer::create(&part, format).map_err(failed)?;
    tell(Said::Started);
    let result = write(&mut writer, format, messages, tell);
    drop(stream);
    // Whatever has happened, what there is by now belongs to the person.
    let problem = match result.and_then(|why| writer.sync().map(|()| why)) {
        Ok(why) => why,
        Err(e) => Some(failed(e)),
    };
    let has_sound = writer.seconds() > 0.0;
    drop(writer);
    if !has_sound {
        let _ = std::fs::remove_file(&part);
        return Ok((None, problem));
    }
    let path = library::finish(&part).map_err(failed)?;
    Ok((Some(path), problem))
}

/// Write until someone stops it. Returns why it has ended otherwise.
fn write(
    writer: &mut Writer,
    format: Format,
    messages: &Receiver<Message>,
    tell: &impl Fn(Said),
) -> io::Result<Option<String>> {
    let mut meter = Meter::new(format.rate, format.channels, BARS);
    let mut is_paused = false;
    let mut synced = Instant::now();
    // Until there was any
    let mut is_silent = true;
    loop {
        match messages.recv_timeout(SYNC) {
            Ok(Message::Sound(_)) if is_paused => {}
            Ok(Message::Sound(samples)) => {
                let samples = with_channels(samples, format.channels);
                writer.write(&samples)?;
                is_silent = is_silent && samples.iter().all(|s| *s == 0.0);
                let bars = meter.push(&samples);
                if !bars.is_empty() {
                    let before = writer.seconds() - bars.len() as f64 / f64::from(BARS);
                    if is_silent && before < SILENT && writer.seconds() >= SILENT {
                        tell(Said::Silent);
                    }
                    tell(Said::Heard(bars, writer.seconds()));
                }
            }
            Ok(Message::Ended(why)) => return Ok(Some(why)),
            Ok(Message::Pause(paused)) => is_paused = paused,
            Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => return Ok(None),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if synced.elapsed() >= SYNC {
            writer.sync()?;
            synced = Instant::now();
        }
    }
}

/// From two channels to those that the file has
fn with_channels(samples: Vec<f32>, channels: u16) -> Vec<f32> {
    match channels {
        1 => {
            let moments = samples.as_chunks::<2>().0.iter();
            moments
                .map(|[left, right]| f32::midpoint(*left, *right))
                .collect()
        }
        _ => samples,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::wav;

    #[test]
    fn what_is_heard_is_written() {
        let path = std::env::temp_dir().join(format!("byo-record-{}.wav", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let format = Quality::Voice.format(1000);
        let mut writer = Writer::create(&path, format).unwrap();
        let (sender, messages) = channel();
        let send = |message| sender.send(message).unwrap();
        send(Message::Sound(vec![0.0; 2 * 3000]));
        send(Message::Pause(true));
        send(Message::Sound(vec![0.5; 2 * 1000]));
        send(Message::Pause(false));
        send(Message::Sound([1.0, 0.0].repeat(1000)));
        send(Message::Ended("it was unplugged".into()));
        let said = RefCell::new(Vec::new());
        let why = write(&mut writer, format, &messages, &|s| {
            said.borrow_mut().push(s);
        });
        assert_eq!(why.unwrap().as_deref(), Some("it was unplugged"));
        writer.sync().unwrap();
        assert_eq!(
            wav::info(&path).unwrap().seconds(),
            4.0,
            "without the pause"
        );
        let peaks = wav::peaks(&path, 4).unwrap();
        assert!(
            (peaks[3] - 0.5).abs() < 0.001 && peaks[2] == 0.0,
            "{peaks:?}"
        );
        let said = said.into_inner();
        assert!(matches!(&said[0], Said::Silent), "{said:?}");
        assert!(
            matches!(&said[1], Said::Heard(bars, 3.0) if bars.len() == 30),
            "{said:?}"
        );
        assert!(
            matches!(&said[2], Said::Heard(bars, 4.0) if bars[0] == 0.5),
            "{said:?}"
        );
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn qualities() {
        assert_eq!(Quality::from_name("music").format(48_000).bits, 24);
        assert_eq!(Quality::from_name("?"), Quality::Voice);
        assert_eq!(with_channels(vec![1.0, 0.0], 2), [1.0, 0.0]);
    }
}
