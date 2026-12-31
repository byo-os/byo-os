//! AVAudioSession owns the route, CPAL owns the RemoteIO stream.
use byo_capture::sound::{self, Choice, Listener, Stream};

unsafe extern "C" {
    fn apple_microphone_begin() -> i32;
    fn apple_microphone_end();
}

struct Session;

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: paired with one successful begin. The session is process-wide.
        unsafe { apple_microphone_end() };
    }
}

pub fn open(from: &Choice, mut tell: Listener) -> Result<Stream, String> {
    if *from == Choice::Computer {
        return Err("System audio capture isn’t available on this device.".into());
    }
    // SAFETY: synchronous permission request on the caller's recording worker.
    match unsafe { apple_microphone_begin() } {
        1 => {}
        0 => {
            return Err(
                "Allow microphone access in Settings > Privacy & Security > Microphone.".into(),
            );
        }
        #[cfg(target_abi = "sim")]
        2 => return fixture(tell),
        _ => {
            return Err(
                "Couldn’t activate the microphone. Check the audio input and try again.".into(),
            );
        }
    }
    // The worker drops the listener after it drops the CPAL stream, including
    // on startup failure. Keep the category active until then.
    let session = Session;
    sound::start_device(from, move |message| {
        let _keep_alive = &session;
        tell(message);
    })
}

// A deterministic input clock for simulator integration tests. Exercise the
// real meter, encoder and library without touching the computer's microphone.
#[cfg(target_abi = "sim")]
fn fixture(mut tell: Listener) -> Result<Stream, String> {
    use sound::{Format, Heard};
    use std::{sync::mpsc, time::Duration};
    let (alive, end) = mpsc::channel();
    std::thread::Builder::new()
        .name("audio-fixture".into())
        .spawn(move || {
            let mut step = 0;
            while end.recv_timeout(Duration::from_millis(50))
                == Err(mpsc::RecvTimeoutError::Timeout)
            {
                let mut samples = vec![0.0; 800];
                // Vary sparse impulses to make the meter and waveform testable.
                samples[0] = ((step * 13) % 29 + 1) as f32 / 32.0;
                step = (step + 1) % 29;
                tell(Heard::Samples(samples));
            }
        })
        .map_err(|error| error.to_string())?;
    Ok(Stream::from_worker(
        Format {
            rate: 16000,
            channels: 1,
        },
        alive,
    ))
}
