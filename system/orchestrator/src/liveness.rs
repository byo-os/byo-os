//! Finds out which processes don't respond.
//!
//! A process that hasn't answered anything for a while is sent `!ping`, which it answers
//! with `!ack` like any other event. If it has done that before, but doesn't any more,
//! it is stuck. Nothing is known about those that never do.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::process::ProcessId;

/// The event that is sent.
pub const PING: &str = "ping";

/// If it wasn't checked for so long, although that happens every second, the orchestrator
/// itself was stopped.
const AWAY: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// How long a process may be silent until it is asked.
    pub quiet: Duration,
    /// How long it then has to answer.
    pub answer: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            quiet: Duration::from_secs(5),
            answer: Duration::from_secs(10),
        }
    }
}

pub struct Health {
    last_answer: Instant,
    /// When the last ping was sent that is without an answer.
    asked: Option<Instant>,
    knows_ping: bool,
    stuck: bool,
}

#[derive(Default)]
pub struct Liveness {
    pub timing: Timing,
    processes: HashMap<ProcessId, Health>,
    last_check: Option<Instant>,
    /// Processes that got stuck, or that respond again.
    changes: Vec<(ProcessId, bool)>,
}

impl Liveness {
    /// A process has answered something.
    pub fn answered(&mut self, process: ProcessId, is_ping: bool, now: Instant) {
        let health = self.watch(process, now);
        health.last_answer = now;
        if is_ping {
            health.asked = None;
            health.knows_ping = true;
        }
        if std::mem::take(&mut health.stuck) {
            self.changes.push((process, false));
        }
    }

    /// Keep an eye on a process. Those that never take part in the protocol, such as
    /// scripts that just draw something, must not be sent anything unexpected.
    pub fn watch(&mut self, process: ProcessId, now: Instant) -> &mut Health {
        self.processes.entry(process).or_insert(Health {
            last_answer: now,
            asked: None,
            knows_ping: false,
            stuck: false,
        })
    }

    pub fn forget(&mut self, process: ProcessId) {
        self.processes.remove(&process);
        self.changes.retain(|(id, _)| *id != process);
    }

    /// To be called regularly. Returns the processes to ping.
    pub fn check(&mut self, now: Instant) -> Vec<ProcessId> {
        // If the orchestrator itself was stopped, there may be answers that it has yet
        // to read.
        let was_away = self
            .last_check
            .replace(now)
            .is_some_and(|last| now.duration_since(last) >= AWAY);
        let mut to_ping = Vec::new();
        for (id, health) in &mut self.processes {
            match &mut health.asked {
                Some(asked) if was_away => *asked = now,
                Some(asked) => {
                    let silent = now.duration_since((*asked).max(health.last_answer));
                    if health.knows_ping && !health.stuck && silent >= self.timing.answer {
                        health.stuck = true;
                        self.changes.push((*id, true));
                    }
                }
                None if now.duration_since(health.last_answer) >= self.timing.quiet => {
                    health.asked = Some(now);
                    to_ping.push(*id);
                }
                None => {}
            }
        }
        to_ping
    }

    /// Which processes got stuck (`true`) or respond again since the last call.
    pub fn take_changes(&mut self) -> Vec<(ProcessId, bool)> {
        std::mem::take(&mut self.changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: ProcessId = ProcessId(1);

    /// A process that was asked at 5 s, and answered if it `knows_ping`.
    fn asked(knows_ping: bool) -> (Liveness, impl Fn(u64) -> Instant) {
        let start = Instant::now();
        let at = move |secs| start + Duration::from_secs(secs);
        let mut liveness = Liveness::default();
        liveness.watch(ID, start);
        for t in 0..5 {
            assert_eq!(liveness.check(at(t)), []);
        }
        assert_eq!(liveness.check(at(5)), [ID]);
        if knows_ping {
            liveness.answered(ID, true, at(5));
        }
        (liveness, at)
    }

    #[test]
    fn stuck_processes_are_found_and_may_come_back() {
        let (mut liveness, at) = asked(true);
        // Asked again after 5 s, it has 10 s to answer.
        for t in 6..20 {
            assert_eq!(liveness.check(at(t)).len(), usize::from(t == 10));
        }
        assert_eq!(liveness.take_changes(), []);
        liveness.check(at(20));
        liveness.check(at(21));
        assert_eq!(liveness.take_changes(), [(ID, true)]);
        liveness.answered(ID, true, at(22));
        assert_eq!(liveness.take_changes(), [(ID, false)]);
    }

    #[test]
    fn processes_that_dont_know_pings_are_left_alone() {
        let (mut liveness, at) = asked(false);
        for t in 6..60 {
            assert_eq!(liveness.check(at(t)), []);
        }
        assert_eq!(liveness.take_changes(), []);
    }

    #[test]
    fn other_answers_count() {
        let (mut liveness, at) = asked(true);
        for t in 6..60 {
            liveness.check(at(t));
            liveness.answered(ID, false, at(t));
        }
        assert_eq!(liveness.take_changes(), []);
    }

    #[test]
    fn time_that_the_orchestrator_was_stopped_doesnt_count() {
        let (mut liveness, at) = asked(true);
        for t in 6..12 {
            liveness.check(at(t));
        }
        liveness.check(at(1000));
        assert_eq!(liveness.take_changes(), []);
    }
}
