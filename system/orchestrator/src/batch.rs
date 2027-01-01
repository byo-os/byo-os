//! Batches that wait for daemons, and the output held back behind them.

use std::collections::{HashSet, VecDeque};
use std::time::Instant;

use byo::protocol::Command;

use crate::device::Device;
use crate::id::QualifiedId;
use crate::process::ProcessId;
use crate::router::RouterMsg;
use crate::state::Changes;

/// Maximum nesting of expansions within expansions.
pub const MAX_EXPANSION_DEPTH: u32 = 64;

/// A `?expand` request that has been sent to a daemon.
#[derive(Debug, Clone)]
pub struct PendingExpand {
    pub daemon: ProcessId,
    pub seq: u64,
    /// The object to expand, and its type.
    pub source: QualifiedId,
    pub kind: String,
    /// 0 for objects of the batch itself, 1 for those in its expansions, etc.
    pub depth: u32,
    /// The object takes the place of an earlier one with the same ID.
    pub replaced: bool,
    /// Images in the props, which the expansion may refer to by the same IDs.
    pub images: HashSet<u32>,
    pub sent_at: Instant,
    /// What the daemon was told that it is on
    pub device: Device,
    /// The answer is in the tree already.
    pub is_applied: bool,
}

/// Commands from a client that take effect together, once every daemon has said
/// how it renders the controls in them.
#[derive(Debug, Default)]
pub struct PendingBatch {
    /// The sender, whose further output is held back. `None` for expansions
    /// that no client is waiting for, such as when a daemon claims a type.
    pub from: Option<ProcessId>,
    /// The value of the router's counter when the batch was sent.
    pub claims_epoch: u64,
    pub commands: Vec<Command>,
    pub waiting: Vec<PendingExpand>,
    /// Answers received so far.
    pub received: Vec<(PendingExpand, Vec<Command>)>,
    /// What daemons have sent since that is about their expansions in `received`, in order. The numbers
    /// also go up from one batch to the next, as they don't finish in the order in which they began.
    pub then: Vec<(u64, RouterMsg)>,
    /// Its commands are in the tree already, but some objects turned out to be on another device than their daemons
    /// thought. These are asked again before anyone hears of it.
    pub is_applied: bool,
    /// Objects that refer to texts of the same batch. Their daemons are asked once it is known what those say.
    pub referring: Vec<QualifiedId>,
    /// What nobody has heard of yet
    pub changes: Changes,
    /// Which commands were delivered before the others
    pub early: Vec<bool>,
    /// How often daemons were asked again
    pub rounds: u8,
}

/// Whether that is something that a process has said
pub fn is_from(msg: &RouterMsg, process: ProcessId) -> bool {
    matches!(msg, RouterMsg::Byo { from, .. } if *from == process)
}

impl PendingBatch {
    /// Have something wait for it, in its place among what waits already.
    pub fn have_wait(&mut self, number: u64, msg: RouterMsg) {
        let at = self.then.partition_point(|(n, _)| *n < number);
        self.then.insert(at, (number, msg));
    }

    /// Whether something waits for it that a process has said before that
    pub fn holds_earlier(&self, process: ProcessId, number: u64) -> bool {
        let mut then = self.then.iter();
        then.any(|(n, msg)| *n < number && is_from(msg, process))
    }
}

/// Per-process output queue for ordering guarantees.
///
/// While a batch is pending expansion, all subsequent output from that
/// process is held until the expansion completes.
#[derive(Debug, Default)]
pub struct OutputQueue {
    blocked: bool,
    queue: VecDeque<RouterMsg>,
}

impl OutputQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_blocked(&self) -> bool {
        self.blocked
    }

    pub fn block(&mut self) {
        self.blocked = true;
    }

    pub fn unblock(&mut self) {
        self.blocked = false;
    }

    pub fn push(&mut self, msg: RouterMsg) {
        self.queue.push_back(msg);
    }

    pub fn drain(&mut self) -> Vec<RouterMsg> {
        self.queue.drain(..).collect()
    }
}
