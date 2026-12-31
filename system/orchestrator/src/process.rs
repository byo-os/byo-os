//! Processes as the router sees them: who they are, and what they are told.
//!
//! How they are started is in `process/host.rs`, or in [`crate::threads`] where there is no tokio.

use std::process::ExitStatus;
use std::sync::Arc;

use bytes::Bytes;

use byo::scanner::Handler;
use byo::{APC_START, KITTY_GFX_PROTOCOL_ID, PROTOCOL_ID, ST};

use crate::channel::TrackedUnboundedSender;
use crate::firewall::Access;
use crate::router::RouterMsg;

#[cfg(not(target_os = "wasi"))]
#[path = "process/host.rs"]
mod host;
#[cfg(not(target_os = "wasi"))]
pub use host::*;

/// Unique identifier for a managed process.
#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash)]
pub struct ProcessId(pub u32);

/// How a child process has ended.
#[derive(Debug)]
pub struct Exit {
    pub process: ProcessId,
    pub success: bool,
    /// For the log, e.g. `exit status: 1`.
    pub reason: String,
    pub code: Option<i32>,
    pub signal: Option<i32>,
    /// The system has kept what it had in memory, or given it to someone.
    pub has_core: bool,
}

impl Exit {
    pub fn new(process: ProcessId, status: std::io::Result<ExitStatus>) -> Self {
        #[cfg(unix)]
        let signal = |s: &ExitStatus| std::os::unix::process::ExitStatusExt::signal(s);
        #[cfg(unix)]
        let has_core = |s: &ExitStatus| std::os::unix::process::ExitStatusExt::core_dumped(s);
        #[cfg(not(unix))]
        let signal = |_: &ExitStatus| None;
        #[cfg(not(unix))]
        let has_core = |_: &ExitStatus| false;
        Self {
            process,
            code: status.as_ref().ok().and_then(ExitStatus::code),
            signal: status.as_ref().ok().and_then(signal),
            has_core: status.as_ref().is_ok_and(has_core),
            success: status.as_ref().is_ok_and(|s| s.success()),
            reason: status.map_or_else(|e| e.to_string(), |s| s.to_string()),
        }
    }
}

/// How a process is hosted/executed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessKind {
    /// Local child process (stdin/stdout pipes).
    Subprocess,
    /// A program that has connected to the socket by itself.
    Attached,
    /// In-process tokio task (e.g. timer service).
    InProcess,
}

/// Message sent to a process's stdin writer task.
///
/// BYO payloads use `Arc<Vec<Command>>` so fan-out to multiple observers is a
/// refcount bump instead of a deep copy. Serialization happens at the
/// boundary in `writer_task`.
#[derive(Debug, Clone)]
pub enum WriteMsg {
    /// Parsed BYO commands (serialized + APC-framed in `writer_task`).
    Byo(Arc<Vec<byo::protocol::Command>>),
    /// Raw graphics payload (will be APC-framed with `G` prefix).
    Graphics(Arc<Vec<u8>>),
    /// Raw bytes, no framing.
    Passthrough(Arc<Vec<u8>>),
}

/// A managed process (subprocess, in-process service, etc.).
pub struct Process {
    pub id: ProcessId,
    pub name: String,
    pub kind: ProcessKind,
    pub access: Access,
    pub tx: TrackedUnboundedSender<WriteMsg>,
}

impl WriteMsg {
    /// The bytes for the stdin of a process, instead of what is in `frame`
    pub fn write_to(&self, frame: &mut Vec<u8>) {
        frame.clear();
        match self {
            Self::Byo(commands) => {
                frame.extend_from_slice(APC_START);
                frame.push(PROTOCOL_ID);
                let mut em = byo::emitter::Emitter::new(&mut *frame);
                let _ = em.commands(commands);
                frame.extend_from_slice(b"\n");
                frame.extend_from_slice(ST);
            }
            Self::Graphics(payload) => {
                frame.reserve(APC_START.len() + 1 + payload.len() + ST.len());
                frame.extend_from_slice(APC_START);
                frame.push(KITTY_GFX_PROTOCOL_ID);
                frame.extend_from_slice(payload);
                frame.extend_from_slice(ST);
            }
            Self::Passthrough(data) => frame.extend_from_slice(data),
        }
    }
}

/// Gives what a process has written to the router, one complete payload after the other.
pub struct Collect<F> {
    process_id: ProcessId,
    tell: F,
}

impl<F: FnMut(RouterMsg)> Collect<F> {
    pub fn new(process_id: ProcessId, tell: F) -> Self {
        Self { process_id, tell }
    }
}

impl<F: FnMut(RouterMsg)> Handler for Collect<F> {
    fn on_byo(&mut self, payload: &[u8]) {
        let bytes = Bytes::copy_from_slice(payload);
        let commands = match byo::parser::parse_bytes(bytes) {
            Ok(cmds) => cmds,
            Err(e) => {
                tracing::warn!(
                    "parse error from pid={}: {e} (payload: {:?})",
                    self.process_id.0,
                    String::from_utf8_lossy(payload)
                );
                return;
            }
        };
        let msg = RouterMsg::Byo {
            from: self.process_id,
            commands,
        };
        (self.tell)(msg);
    }

    fn on_kitty_gfx(&mut self, payload: &[u8]) {
        let msg = RouterMsg::Graphics {
            from: self.process_id,
            raw: payload.to_vec(),
        };
        (self.tell)(msg);
    }

    fn on_passthrough(&mut self, data: &[u8]) {
        let msg = RouterMsg::Passthrough {
            from: self.process_id,
            raw: data.to_vec(),
        };
        (self.tell)(msg);
    }
}
