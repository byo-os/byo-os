//! Timer virtual service — observes `timer` objects and fires events on expiry.
//!
//! Any process can create one-shot timers:
//! ```text
//! +timer my-fade delay=2000    — fires after 2000ms
//! +timer my-fade delay=2000    — upsert resets the countdown
//! -timer my-fade               — cancel
//! ```
//!
//! When a timer fires, the service sends `!fire seq qid` to the timer's
//! owner (routed via the standard `handle_event` path) and auto-destroys
//! the timer with `-timer qid`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use byo::byo_vec;
use byo::protocol::{Command, Prop};

#[cfg(not(target_os = "wasi"))]
use crate::{
    channel::{TrackedUnboundedReceiver, TrackedUnboundedSender},
    process::{ProcessId, WriteMsg},
    router::RouterMsg,
};

/// Main timer service loop. Runs as a tokio task.
///
/// Receives observer projections of `timer` objects via `write_rx`,
/// tracks deadlines, and fires events when timers expire.
#[cfg(not(target_os = "wasi"))]
pub async fn timer_service(
    pid: ProcessId,
    mut write_rx: TrackedUnboundedReceiver<WriteMsg>,
    router_tx: TrackedUnboundedSender<RouterMsg>,
) {
    // Subscribe as an observer for `timer` type objects.
    let _ = router_tx.send(RouterMsg::Byo {
        from: pid,
        commands: byo_vec! { #observe timer },
    });

    let mut timers = Timers::default();
    loop {
        let next = timers.next(Instant::now());
        tokio::select! {
            msg = write_rx.recv() => {
                match msg {
                    Some(WriteMsg::Byo(commands)) => timers.take(&commands),
                    None => break, // channel closed
                    _ => {} // Graphics/Passthrough — ignore
                }
            }
            _ = tokio::time::sleep(next.unwrap_or(Duration::from_secs(3600))) => {
                for commands in timers.expired(Instant::now()) {
                    let _ = router_tx.send(RouterMsg::Byo { from: pid, commands });
                }
            }
        }
    }
}

/// The timers that there are, without anything that waits for them
#[derive(Default)]
pub struct Timers {
    /// qid → deadline
    all: HashMap<String, Instant>,
    event_seq: u64,
}

impl Timers {
    /// What the orchestrator says about `timer` objects
    pub fn take(&mut self, commands: &[Command]) {
        process_observer_commands(commands, &mut self.all);
    }

    /// How long it is until the next one is over
    pub fn next(&self, now: Instant) -> Option<Duration> {
        let all = self.all.values();
        all.map(|d| d.saturating_duration_since(now)).min()
    }

    /// Tell whoever has made those that are over. They are gone then.
    pub fn expired(&mut self, now: Instant) -> Vec<Vec<Command>> {
        let over = self.all.extract_if(|_, deadline| *deadline <= now);
        let over: Vec<String> = over.map(|(qid, _)| qid).collect();
        let tell = over.iter().map(|qid| {
            let (seq, qid) = (self.event_seq, qid.as_str());
            self.event_seq += 1;
            byo_vec! {
                !fire {seq} {qid}
                -timer {qid}
            }
        });
        tell.collect()
    }
}

/// Process observer projection commands and update the timer map.
///
/// The orchestrator forwards `+timer`/`@timer`/`-timer` commands to us
/// because we observe the `timer` type.
fn process_observer_commands(commands: &[Command], timers: &mut HashMap<String, Instant>) {
    for cmd in commands {
        match cmd {
            Command::Upsert {
                kind, id, props, ..
            } if kind.as_ref() == "timer" => {
                let delay_ms = extract_delay(props);
                let deadline = Instant::now() + Duration::from_millis(delay_ms);
                timers.insert(id.to_string(), deadline);
            }
            Command::Patch {
                kind, id, props, ..
            } if kind.as_ref() == "timer" && props.iter().any(|p| p.key() == "delay") => {
                let delay_ms = extract_delay(props);
                let deadline = Instant::now() + Duration::from_millis(delay_ms);
                timers.insert(id.to_string(), deadline);
            }
            Command::Destroy { kind, id } if kind.as_ref() == "timer" => {
                timers.remove(id.as_ref());
            }
            _ => {}
        }
    }
}

/// Extract the `delay` prop value (in milliseconds), defaulting to 1000ms.
fn extract_delay(props: &[Prop]) -> u64 {
    for prop in props {
        if let Prop::Value { key, value } = prop
            && key.as_ref() == "delay"
            && let Ok(ms) = value.as_ref().parse::<u64>()
        {
            return ms;
        }
    }
    1000
}
