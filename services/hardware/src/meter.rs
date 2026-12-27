//! How loud something is right now, from `pw-record` of PipeWire.
//!
//! Only the loudest moment since the last question is kept. Nothing of the sound itself leaves this, or is
//! written anywhere.

use std::collections::HashMap;
use std::io::{self, Read};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// What ours are called, so that they aren't taken for apps that record something
pub const NAME: &str = "byo-levels";

/// It ends if nobody has asked for that long.
const PATIENCE: Duration = Duration::from_secs(3);

/// So many at once are enough.
const MOST: usize = 24;

/// That is enough for something that one only looks at.
const RATE: &str = "16000";

#[derive(Default)]
struct Heard {
    /// The bits of an `f32`
    peak: AtomicU32,
    has_ended: AtomicBool,
}

impl Heard {
    fn add(&self, peak: f32) {
        // Numbers that aren't negative are in the same order as their bits.
        self.peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
    }

    fn take(&self) -> f32 {
        f32::from_bits(self.peak.swap(0, Ordering::Relaxed))
    }
}

struct Meter {
    child: Child,
    heard: Arc<Heard>,
    asked: Instant,
}

impl Drop for Meter {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// By the ID of what they listen to
#[derive(Default)]
pub struct Meters(HashMap<u64, Meter>);

impl Meters {
    /// The loudest since the last time, from 0 to 1. `None` if it can't be heard
    pub fn level(&mut self, id: u64, serial: i64, is_loudspeaker: bool) -> Option<f64> {
        if !self.0.contains_key(&id) {
            if self.0.len() >= MOST {
                return None;
            }
            match start(serial, is_loudspeaker) {
                Ok(meter) => drop(self.0.insert(id, meter)),
                Err(e) => {
                    tracing::warn!("can't run pw-record: {e}");
                    return None;
                }
            }
        }
        let meter = self.0.get_mut(&id)?;
        meter.asked = Instant::now();
        let has_ended = meter.heard.has_ended.load(Ordering::Relaxed);
        (!has_ended).then(|| f64::from(meter.heard.take()).min(1.0))
    }

    pub fn keep(&mut self, is_there: impl Fn(u64) -> bool) {
        self.0.retain(|id, _| is_there(*id));
    }

    /// End those that nobody wants any more.
    pub fn tidy(&mut self) {
        self.0.retain(|_, meter| meter.asked.elapsed() < PATIENCE);
    }

    pub fn stop_all(&mut self) {
        self.0.clear();
    }
}

/// What `pw-record` needs to listen to only this. If that is gone, it must not take the default microphone instead.
fn arguments(serial: i64, is_loudspeaker: bool) -> Vec<String> {
    let props = format!(
        "{{ node.name={NAME} stream.monitor=true node.dont-reconnect=true node.dont-fallback=true \
         node.dont-move=true state.restore-target=false state.restore-props=false{} }}",
        if is_loudspeaker {
            " stream.capture.sink=true"
        } else {
            ""
        }
    );
    let serial = serial.to_string();
    let all = [
        "--target",
        &serial,
        "--rate",
        RATE,
        "--channels",
        "2",
        "--format",
        "f32",
        "--latency",
        "30ms",
        "-P",
        &props,
        "-",
    ];
    all.map(str::to_owned).to_vec()
}

fn start(serial: i64, is_loudspeaker: bool) -> io::Result<Meter> {
    let mut child = Command::new("pw-record")
        .args(arguments(serial, is_loudspeaker))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let output = child.stdout.take().expect("it is piped");
    let heard = Arc::new(Heard::default());
    let meter = Meter {
        child,
        heard: heard.clone(),
        asked: Instant::now(),
    };
    std::thread::Builder::new()
        .name("level".into())
        .spawn(move || {
            listen(output, |peak| heard.add(peak));
            heard.has_ended.store(true, Ordering::Relaxed);
        })?;
    Ok(meter)
}

/// How long the header is that newer versions write first, as in files for NeXT, and whether the numbers after it
/// have their largest byte first. `None` if more is needed to know that.
fn header(start: &[u8]) -> Option<(usize, bool)> {
    let word = start.get(..4)?;
    let is_big = match word {
        b".snd" => true,
        b"dns." => false,
        _ => return Some((0, false)),
    };
    let length: [u8; 4] = start.get(4..8)?.try_into().ok()?;
    let length = match is_big {
        true => u32::from_be_bytes(length),
        false => u32::from_le_bytes(length),
    };
    Some((length.clamp(24, 4096) as usize, is_big))
}

/// Say the loudest of each piece, until there is no more.
fn listen(mut output: impl Read, tell: impl Fn(f32)) {
    let mut bytes = Vec::new();
    let mut is_big = None;
    let mut buffer = [0; 4096];
    loop {
        let count = match output.read(&mut buffer) {
            Ok(0) => return,
            Ok(count) => count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        bytes.extend_from_slice(&buffer[..count]);
        let is_big = match is_big {
            Some(is_big) => is_big,
            None => match header(&bytes) {
                Some((length, order)) if bytes.len() >= length => {
                    bytes.drain(..length);
                    is_big = Some(order);
                    order
                }
                _ => continue,
            },
        };
        let whole = bytes.len() - bytes.len() % 4;
        let samples = bytes[..whole].chunks_exact(4).map(|b| {
            let b = [b[0], b[1], b[2], b[3]];
            match is_big {
                true => f32::from_be_bytes(b),
                false => f32::from_le_bytes(b),
            }
        });
        let samples = samples.filter(|s| s.is_finite()).map(f32::abs);
        tell(samples.fold(0.0, f32::max));
        bytes.drain(..whole);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loudest(data: &[u8]) -> f32 {
        let heard = Heard::default();
        listen(data, |peak| heard.add(peak));
        heard.take()
    }

    #[test]
    fn peaks() {
        let samples = [0.25_f32, -0.75, 0.5, f32::NAN];
        let little: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        assert_eq!(loudest(&little), 0.75);
        // The last one isn't whole.
        assert_eq!(loudest(&little[..7]), 0.25);
        assert_eq!(loudest(&[]), 0.0);
        let mut big = b".snd".to_vec();
        big.extend(28_u32.to_be_bytes());
        big.extend([255; 20]);
        big.extend(samples.iter().flat_map(|s| s.to_be_bytes()));
        assert_eq!(loudest(&big), 0.75);
    }

    #[test]
    fn only_since_the_last_question() {
        let heard = Heard::default();
        heard.add(0.5);
        heard.add(0.25);
        assert_eq!(heard.take(), 0.5);
        assert_eq!(heard.take(), 0.0);
    }

    #[test]
    fn never_another_microphone() {
        let all = arguments(1002, false).join(" ");
        assert!(all.contains("--target 1002") && all.contains("node.dont-fallback=true"));
        assert!(
            all.ends_with("} -") && !all.contains("capture.sink"),
            "{all}"
        );
        assert!(
            arguments(7, true)
                .join(" ")
                .contains("stream.capture.sink=true }")
        );
    }
}
