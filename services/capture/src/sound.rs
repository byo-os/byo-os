//! What a microphone hears, or what the computer plays.
//!
//! On Linux, `pw-record` of PipeWire gives it to us, as it knows devices by the names that people
//! see, and can also record what is played. Without it, and on macOS, `cpal` does, which uses ALSA
//! and CoreAudio.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use byo_kit::programs;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample as _, SizedSample};
use serde_json::Value;

use crate::program;

/// What to say if there is no sound from a microphone on macOS, which gives no other sign.
pub const PERMISSION: &str = "macOS asks only once whether the app that started this one, such as \
    Terminal, may use the microphone. You can change this in System Settings > Privacy & Security > \
    Microphone.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub rate: u32,
    pub channels: u16,
}

const NO_MICROPHONE: &str = "No microphone found. Connect one and try again.";

/// Something that one can record from
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    /// What it is saved as, and stays the same
    pub id: String,
    /// For people
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// The microphone that the system uses
    Default,
    /// The `id` of an [`Input`]
    Input(String),
    /// What comes out of the loudspeakers
    Computer,
}

/// What a recording says while it goes on, from a thread of its own
#[derive(Debug, PartialEq)]
pub enum Heard {
    /// The channels of each moment follow each other. 1 is the loudest.
    Samples(Vec<f32>),
    /// There won't be more. Why, for people
    Ended(String),
}

/// It goes on until this is dropped.
pub struct Stream {
    pub format: Format,
    source: Source,
}

enum Source {
    Process(Child),
    /// It ends once nobody can send to it any more. Not all streams can go to another thread.
    Thread {
        _alive: Sender<()>,
    },
}

impl Drop for Stream {
    fn drop(&mut self) {
        if let Source::Process(child) = &mut self.source {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

// -- PipeWire --------------------------------------------------------------------------

/// Which inputs there are. This asks other programs, so it can take a moment.
pub fn inputs() -> Vec<Input> {
    let dump = pipewire().and_then(|_| program::find("pw-dump"));
    match dump.and_then(|dump| objects(&dump)) {
        Some(objects) => of_dump(&objects),
        None => devices(),
    }
}

/// All that PipeWire has. `None` if it isn't running
fn objects(dump: &std::path::Path) -> Option<Value> {
    let mut command = Command::new(dump);
    let done = programs::run(command.arg("--no-colors"), Duration::from_secs(5));
    serde_json::from_slice(&done.ok()?.output).ok()
}

fn pipewire() -> Option<std::path::PathBuf> {
    program::find("pw-record").filter(|_| cfg!(target_os = "linux"))
}

/// The inputs in what `pw-dump` writes
fn of_dump(objects: &Value) -> Vec<Input> {
    let objects = objects.as_array().map(Vec::as_slice).unwrap_or_default();
    let entries = objects.iter().filter_map(|o| o["metadata"].as_array());
    let mut entries = entries.flatten();
    let default = entries.find(|e| e["key"] == "default.audio.source");
    let default = default.and_then(|e| e["value"]["name"].as_str());
    let inputs = objects.iter().filter_map(|object| {
        let props = &object["info"]["props"];
        let class = props["media.class"].as_str()?;
        if !class.starts_with("Audio/Source") {
            return None;
        }
        let id = props["node.name"].as_str()?;
        let titles = ["node.description", "node.nick"];
        let name = titles.iter().find_map(|t| props[*t].as_str());
        Some(Input {
            id: id.to_owned(),
            name: name.unwrap_or(id).to_owned(),
            is_default: default == Some(id),
        })
    });
    let mut inputs: Vec<_> = inputs.collect();
    inputs.sort_by(|a, b| a.name.cmp(&b.name));
    inputs
}

fn start_process(
    program: &std::path::Path,
    from: &Choice,
    tell: impl FnMut(Heard) + Send + 'static,
) -> std::io::Result<Stream> {
    let format = Format {
        rate: 48_000,
        channels: 2,
    };
    let mut command = Command::new(program);
    command.args(["--rate", "48000", "--channels", "2", "--format", "f32"]);
    command.args(["--latency", "20ms"]);
    match from {
        Choice::Default => {}
        Choice::Input(id) => {
            command.args(["--target", id]);
        }
        Choice::Computer => {
            command.args(["-P", "{ stream.capture.sink=true }"]);
        }
    }
    let mut child = command
        .arg("-")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let output = child.stdout.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
    let what = match from {
        Choice::Computer => "Computer audio",
        _ => "The microphone",
    };
    std::thread::Builder::new()
        .name("sound".into())
        .spawn(move || read_samples(output, what, tell))?;
    Ok(Stream {
        format,
        source: Source::Process(child),
    })
}

/// Which bytes come first in a number
#[derive(Clone, Copy, PartialEq, Debug)]
enum Order {
    Little,
    Big,
}

/// Newer versions write a header first, as in files for NeXT, and older ones only samples. Returns
/// the order, and how much of `start` belongs to a header. `None` if more is needed to know that.
fn header(start: &[u8]) -> Option<(Order, usize)> {
    let word: [u8; 4] = start.get(..4)?.try_into().ok()?;
    let order = match &word {
        b".snd" => Order::Big,
        b"dns." => Order::Little,
        _ => return Some((Order::Little, 0)),
    };
    let length: [u8; 4] = start.get(4..8)?.try_into().ok()?;
    let length = match order {
        Order::Big => u32::from_be_bytes(length),
        Order::Little => u32::from_le_bytes(length),
    };
    Some((order, length.clamp(24, 4096) as usize))
}

/// `what` is what they are from, for people.
fn read_samples(mut output: impl Read, what: &str, mut tell: impl FnMut(Heard)) {
    let mut bytes = Vec::new();
    let mut order = None;
    let mut has_sound = false;
    let mut buffer = vec![0; 16 * 1024];
    loop {
        let count = match output.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        bytes.extend_from_slice(&buffer[..count]);
        let order = match order {
            Some(order) => order,
            None => match header(&bytes) {
                Some((found, length)) if bytes.len() >= length => {
                    bytes.drain(..length);
                    order = Some(found);
                    found
                }
                _ => continue,
            },
        };
        // Whole moments, with both channels
        let whole = bytes.len() - bytes.len() % 8;
        if whole == 0 {
            continue;
        }
        let samples = bytes[..whole].as_chunks::<4>().0.iter();
        let samples = samples.map(|b| match order {
            Order::Little => f32::from_le_bytes(*b),
            Order::Big => f32::from_be_bytes(*b),
        });
        let samples = samples
            .map(|s| if s.is_finite() { s } else { 0.0 })
            .collect();
        bytes.drain(..whole);
        has_sound = true;
        tell(Heard::Samples(samples));
    }
    tell(Heard::Ended(match has_sound {
        true => format!("{what} is no longer available"),
        false => format!("{what} can’t be recorded. Sound may not be working on this computer."),
    }));
}

// -- Other systems ---------------------------------------------------------------------

fn devices() -> Vec<Input> {
    let host = cpal::default_host();
    let default = host.default_input_device().and_then(|d| d.id().ok());
    let Ok(devices) = host.input_devices() else {
        return Vec::new();
    };
    let inputs = devices.filter_map(|device| {
        let id = device.id().ok()?;
        let name = device.description().ok()?.name().to_owned();
        Some(Input {
            is_default: Some(&id) == default.as_ref(),
            id: id.to_string(),
            name,
        })
    });
    inputs.collect()
}

fn device(from: &Choice) -> Result<cpal::Device, String> {
    let host = cpal::default_host();
    let device = match from {
        Choice::Default => host.default_input_device(),
        Choice::Input(id) => {
            let id = id
                .parse()
                .map_err(|_| "This input device is no longer available")?;
            host.device_by_id(&id)
        }
        // CoreAudio can record what an output plays.
        Choice::Computer if cfg!(target_os = "macos") => host.default_output_device(),
        Choice::Computer => return Err("Recording computer audio requires PipeWire".into()),
    };
    device.ok_or_else(|| match from {
        Choice::Default => NO_MICROPHONE.to_owned(),
        _ => "This input device is no longer available".to_owned(),
    })
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    heard: Sender<Heard>,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: SizedSample + 'static,
    f32: FromSample<T>,
{
    let failed = heard.clone();
    device.build_input_stream(
        config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            let samples = data.iter().map(|s| f32::from_sample(*s)).collect();
            let _ = heard.send(Heard::Samples(samples));
        },
        move |error| {
            // It goes on by itself after a gap.
            if !matches!(error, cpal::StreamError::BufferUnderrun) {
                let _ = failed.send(Heard::Ended(error.to_string()));
            }
        },
        None,
    )
}

/// Open a device through CPAL after a host has configured its audio session.
pub fn start_device(
    from: &Choice,
    mut tell: impl FnMut(Heard) + Send + 'static,
) -> Result<Stream, String> {
    let (alive, ends) = channel::<()>();
    let (is_ready, ready) = channel();
    let from = from.clone();
    let run = move || {
        let (sender, heard) = channel();
        let start = || -> Result<(cpal::Stream, Format), String> {
            let device = device(&from)?;
            let config = match from {
                Choice::Computer => device.default_output_config(),
                _ => device.default_input_config(),
            };
            let config = config.map_err(|e| format!("This input device can’t be used: {e}"))?;
            let format = Format {
                rate: config.sample_rate(),
                channels: config.channels(),
            };
            if format.channels == 0 || format.rate == 0 {
                return Err(NO_MICROPHONE.to_owned());
            }
            let (kind, config) = (config.sample_format(), config.config());
            let stream = match kind {
                cpal::SampleFormat::I16 => build::<i16>(&device, &config, sender),
                cpal::SampleFormat::I32 => build::<i32>(&device, &config, sender),
                cpal::SampleFormat::U8 => build::<u8>(&device, &config, sender),
                cpal::SampleFormat::F32 => build::<f32>(&device, &config, sender),
                other => return Err(format!("The audio format {other} isn’t supported")),
            };
            let stream = stream.map_err(|e| e.to_string())?;
            stream.play().map_err(|e| e.to_string())?;
            Ok((stream, format))
        };
        let stream = match start() {
            Ok((stream, format)) => {
                let _ = is_ready.send(Ok(format));
                stream
            }
            Err(e) => return drop(is_ready.send(Err(e))),
        };
        // Until whoever wants to hear it is gone
        while !matches!(
            ends.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ) {
            if let Ok(heard) = heard.recv_timeout(Duration::from_millis(100)) {
                tell(heard);
            }
        }
        drop(stream);
    };
    std::thread::Builder::new()
        .name("sound".into())
        .spawn(run)
        .map_err(|e| e.to_string())?;
    // It waits for the answer that macOS asks people for only once there are samples.
    let format = ready
        .recv_timeout(Duration::from_secs(10))
        .map_err(|_| "The microphone isn’t responding".to_owned())??;
    Ok(Stream::from_worker(format, alive))
}

/// Why it can't begin, from what PipeWire has. `pw-record` itself would only end without a word.
fn obstacle(objects: &Value, from: &Choice) -> Option<&'static str> {
    let needs_microphone = *from != Choice::Computer;
    (needs_microphone && of_dump(objects).is_empty()).then_some(NO_MICROPHONE)
}

/// Embedded hosts can arrange access to their audio session before CPAL
/// queries its format. The callback must run on a worker after start returns
/// or concurrently with it, since the consumer needs the stream format.
pub type Listener = Box<dyn FnMut(Heard) + Send>;
pub type Backend = fn(&Choice, Listener) -> Result<Stream, String>;
static BACKEND: std::sync::OnceLock<Backend> = std::sync::OnceLock::new();

pub fn install(backend: Backend) {
    let _ = BACKEND.set(backend);
}

impl Stream {
    /// Dropping the stream disconnects the worker's lifetime channel.
    pub fn from_worker(format: Format, alive: Sender<()>) -> Self {
        Self {
            format,
            source: Source::Thread { _alive: alive },
        }
    }
}

/// Begin to record. What is heard goes to `tell`. The error is for people.
pub fn start(from: &Choice, tell: impl FnMut(Heard) + Send + 'static) -> Result<Stream, String> {
    if let Some(backend) = BACKEND.get() {
        return backend(from, Box::new(tell));
    }
    let Some(program) = pipewire() else {
        return start_device(from, tell);
    };
    if let Some(dump) = program::find("pw-dump") {
        let Some(objects) = objects(&dump) else {
            // It is installed, but something else may do the sound here.
            return start_device(from, tell)
                .map_err(|_| "Sound isn’t available because PipeWire isn’t running".to_owned());
        };
        if let Some(why) = obstacle(&objects, from) {
            return Err(why.to_owned());
        }
    }
    start_process(&program, from, tell)
        .map_err(|e| format!("PipeWire couldn’t start recording: {e}"))
}

/// The same with two channels, however many the device has
pub fn start_stereo(
    from: &Choice,
    mut tell: impl FnMut(Heard) + Send + 'static,
) -> Result<Stream, String> {
    // How many there are is known only once it has started.
    let (is_known, known) = channel::<u16>();
    let mut channels = None;
    let hear = move |heard| match heard {
        Heard::Samples(samples) => {
            let channels = *channels.get_or_insert_with(|| known.recv().unwrap_or(2));
            tell(Heard::Samples(to_stereo(&samples, channels)));
        }
        ended => tell(ended),
    };
    let stream = start(from, hear)?;
    let _ = is_known.send(stream.format.channels);
    Ok(stream)
}

/// Turn what was heard into two channels, from however many there are.
pub fn to_stereo(samples: &[f32], channels: u16) -> Vec<f32> {
    match channels {
        0 => Vec::new(),
        1 => samples.iter().flat_map(|s| [*s, *s]).collect(),
        2 => samples.to_vec(),
        // The first two are at the front.
        more => samples
            .chunks_exact(more.into())
            .flat_map(|all| [all[0], all[1]])
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_of_pipewire() {
        let source = |name: &str, title: &str| {
            serde_json::json!({"info": {"props": {
                "media.class": "Audio/Source", "node.name": name, "node.description": title}}})
        };
        let sink = serde_json::json!({"info": {"props": {
            "media.class": "Audio/Sink", "node.name": "out"}}});
        let default = serde_json::json!({"metadata": [
            {"key": "default.audio.source", "value": {"name": "b"}}]});
        let found = of_dump(&serde_json::json!([
            source("b", "Zoom"),
            sink,
            default,
            source("a", "Built-in")
        ]));
        let found: Vec<_> = found
            .iter()
            .map(|i| (&*i.id, &*i.name, i.is_default))
            .collect();
        assert_eq!(found, [("a", "Built-in", false), ("b", "Zoom", true)]);
        assert!(of_dump(&Value::Null).is_empty());
    }

    fn heard(data: Vec<u8>) -> Vec<f32> {
        let mut all = Vec::new();
        let mut has_ended = false;
        // One byte after the other is the worst that a pipe can do.
        struct Slow(std::vec::IntoIter<u8>);
        impl Read for Slow {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                Ok(self.0.next().map_or(0, |b| {
                    buffer[0] = b;
                    1
                }))
            }
        }
        read_samples(Slow(data.into_iter()), "It", |heard| match heard {
            Heard::Samples(samples) => all.extend(samples),
            Heard::Ended(_) => has_ended = true,
        });
        assert!(has_ended);
        all
    }

    #[test]
    fn samples_with_and_without_a_header() {
        let samples = [0.5_f32, -0.25, 1.0, 0.0];
        let little: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        assert_eq!(heard(little.clone()), samples);
        // A half moment at the end is left out.
        assert_eq!(heard([&little[..], &[1, 2, 3, 4]].concat()), samples);
        let mut big = b".snd".to_vec();
        big.extend(28_u32.to_be_bytes());
        big.extend([0; 20]);
        big.extend(samples.iter().flat_map(|s| s.to_be_bytes()));
        assert_eq!(heard(big), samples);
        let mut other = b"dns.".to_vec();
        other.extend(24_u32.to_le_bytes());
        other.extend([0; 16]);
        other.extend(little);
        assert_eq!(heard(other), samples);
    }

    #[test]
    fn why_there_is_no_sound() {
        let why = |data: &[u8]| {
            let mut why = String::new();
            read_samples(data, "The microphone", |heard| {
                if let Heard::Ended(text) = heard {
                    why = text;
                }
            });
            why
        };
        assert!(why(&[]).contains("can’t be recorded"));
        assert!(why(&[0; 16]).contains("no longer available"));
        let none = serde_json::json!([]);
        assert_eq!(obstacle(&none, &Choice::Default), Some(NO_MICROPHONE));
        assert_eq!(obstacle(&none, &Choice::Computer), None);
        let one = serde_json::json!([{"info": {"props": {
            "media.class": "Audio/Source", "node.name": "a"}}}]);
        assert_eq!(obstacle(&one, &Choice::Default), None);
    }

    #[test]
    fn two_channels() {
        assert_eq!(to_stereo(&[1.0, 2.0], 1), [1.0, 1.0, 2.0, 2.0]);
        assert_eq!(to_stereo(&[1.0, 2.0], 2), [1.0, 2.0]);
        assert_eq!(to_stereo(&[1.0, 2.0, 3.0, 4.0], 4), [1.0, 2.0]);
        assert!(to_stereo(&[1.0], 0).is_empty());
    }
}
