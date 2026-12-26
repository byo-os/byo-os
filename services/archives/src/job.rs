//! Something that is being done: how far it is, and whether to go on.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use byo_kit::out::{SharedOut, val};

use crate::formats::Stop;
use crate::trouble::{Result, Trouble};

/// More often than that, nobody can see it.
const OFTEN: Duration = Duration::from_millis(250);

pub struct Job {
    pub stop: Stop,
    /// Somebody was asked, and wants it although it is strange.
    pub is_sure: bool,
    out: Option<(SharedOut, u64)>,
    done: u64,
    total: u64,
    said: Option<Instant>,
}

impl Job {
    /// `work` is the number that whoever asked has given to it.
    pub fn new(out: SharedOut, work: u64, stop: Stop, is_sure: bool) -> Self {
        Self {
            stop,
            is_sure,
            out: Some((out, work)),
            done: 0,
            total: 0,
            said: None,
        }
    }

    /// One that tells nobody
    pub fn quiet() -> Self {
        Self {
            stop: Stop::default(),
            is_sure: false,
            out: None,
            done: 0,
            total: 0,
            said: None,
        }
    }

    pub fn expect(&mut self, bytes: u64) {
        self.total += bytes;
    }

    pub fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub fn go_on(&mut self, bytes: u64) -> Result {
        if self.is_stopped() {
            return Err(Trouble::new("cancelled"));
        }
        self.done += bytes;
        let Some((out, work)) = &self.out else {
            return Ok(());
        };
        if self.said.is_none_or(|said| said.elapsed() > OFTEN) {
            self.said = Some(Instant::now());
            let mut props = vec![
                val("work", work.to_string()),
                val("done", self.done.to_string()),
            ];
            // Not all archives say how much is in them.
            if self.total >= self.done {
                props.push(val("total", self.total.to_string()));
            }
            out.batch(|em| em.upsert("file-progress", &format!("p{work}"), &props));
        }
        Ok(())
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if let (Some((out, work)), Some(_)) = (&self.out, self.said) {
            out.batch(|em| em.destroy("file-progress", &format!("p{work}")));
        }
    }
}
