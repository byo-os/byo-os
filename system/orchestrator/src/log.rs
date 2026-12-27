//! What services write for people. It goes to the log of the orchestrator, as if they wrote there themselves, and
//! the end of it is kept, so that one can see why one has crashed.
//!
//! Unlike the consoles of apps (`console.rs`), this can only be read after a crash. See "Consoles" in `SESSION.md`.

use std::collections::VecDeque;
use std::io;
use std::sync::{Mutex, MutexGuard, PoisonError};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::Prop;

/// How much of it is kept
const PAST: usize = 64 * 1024;

#[derive(Default)]
struct Past {
    data: VecDeque<u8>,
    /// How much was forgotten
    start: u64,
}

#[derive(Default)]
pub struct Log(Mutex<Past>);

impl Log {
    /// Also returns where the program has to write to.
    #[cfg(unix)]
    pub fn open() -> io::Result<(std::sync::Arc<Self>, crate::console::Terminal)> {
        let (reader, writer) = io::pipe()?;
        let log = std::sync::Arc::new(Self::default());
        let kept = log.clone();
        // It ends once nobody can write there any more.
        std::thread::Builder::new()
            .name("log".into())
            .spawn(move || kept.read(reader))?;
        Ok((log, writer.into()))
    }

    #[cfg(not(unix))]
    pub fn open() -> io::Result<(std::sync::Arc<Self>, crate::console::Terminal)> {
        Err(io::ErrorKind::Unsupported.into())
    }

    #[cfg(unix)]
    fn read(&self, mut from: impl io::Read) {
        use std::io::Write;
        let mut buffer = vec![0; 16384];
        loop {
            let data = match from.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => &buffer[..count],
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            let _ = io::stderr().write_all(data);
            self.add(data);
        }
    }

    fn past(&self) -> MutexGuard<'_, Past> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn add(&self, data: &[u8]) {
        let mut past = self.past();
        past.data.extend(data);
        let more = past.data.len().saturating_sub(PAST);
        past.data.drain(..more);
        past.start += more as u64;
    }

    /// Add where the program was when it crashed, once anyone knows that.
    #[cfg(unix)]
    pub fn trace(self: std::sync::Arc<Self>, pid: u32) {
        std::thread::spawn(move || {
            if let Some(stack) = crate::trace::of_process(pid, || ()) {
                self.add(format!("\nCrash location:\n{stack}\n").as_bytes());
            }
        });
    }

    #[cfg(not(unix))]
    pub fn trace(self: std::sync::Arc<Self>, _pid: u32) {}

    /// What comes after so many bytes, as in the answers of consoles, or else how the program ended
    pub fn answer(&self, from: u64, ended: &str) -> Vec<Prop> {
        let past = self.past();
        let end = past.start + past.data.len() as u64;
        if from >= end {
            return vec![Prop::val("ended", ended.to_owned())];
        }
        let at = (from.max(past.start) - past.start) as usize;
        let data: Vec<u8> = past.data.iter().skip(at).copied().collect();
        vec![
            Prop::val("data", BASE64.encode(data)),
            Prop::val("next", end.to_string()),
            Prop::flag("read-only"),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(props: &[Prop], name: &str) -> String {
        let found = props.iter().find_map(|p| match p {
            Prop::Value { key, value } if *key == name => Some(value.to_string()),
            _ => None,
        });
        found.unwrap_or_default()
    }

    #[test]
    fn only_the_end_is_kept() {
        let log = Log::default();
        assert_eq!(value(&log.answer(0, "signal: 6"), "ended"), "signal: 6");
        log.add(b"first\n");
        let props = log.answer(0, "x");
        assert_eq!(BASE64.decode(value(&props, "data")).unwrap(), b"first\n");
        assert_eq!(value(&props, "next"), "6");
        log.add(&vec![b'x'; PAST]);
        let props = log.answer(0, "x");
        assert_eq!(BASE64.decode(value(&props, "data")).unwrap().len(), PAST);
        let next = (PAST + 6) as u64;
        assert_eq!(value(&props, "next"), next.to_string());
        assert_eq!(value(&log.answer(next, "x"), "ended"), "x");
    }
}
