//! Process spawning and I/O management.
//!
//! Each child process gets a reader task (stdout → router) and a writer
//! task (router → stdin). Communication uses raw bytes; the scanner splits
//! them into BYO payloads, graphics payloads, and passthrough.

use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::process::Command as TokioCommand;
use tokio::sync::mpsc::UnboundedSender;

use bytes::Bytes;

use byo::scanner::{Handler, Scanner};
use byo::{APC_START, KITTY_GFX_PROTOCOL_ID, PROTOCOL_ID, ST};

use crate::channel::{TrackedUnboundedSender, tracked_unbounded_channel};
use crate::config::ProcessConfig;
use crate::console::Terminal;
use crate::firewall::Access;
use crate::router::RouterMsg;
use crate::sandbox::Sandbox;

/// How long to keep reading the output of a child that has exited.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(1);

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
    fn new(process: ProcessId, status: std::io::Result<ExitStatus>) -> Self {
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

/// Scanner handler that collects complete payloads and sends them to the
/// router channel.
struct CollectHandler {
    process_id: ProcessId,
    router_tx: TrackedUnboundedSender<RouterMsg>,
}

impl Handler for CollectHandler {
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
        let _ = self.router_tx.send(msg);
    }

    fn on_kitty_gfx(&mut self, payload: &[u8]) {
        let msg = RouterMsg::Graphics {
            from: self.process_id,
            raw: payload.to_vec(),
        };
        let _ = self.router_tx.send(msg);
    }

    fn on_passthrough(&mut self, data: &[u8]) {
        let msg = RouterMsg::Passthrough {
            from: self.process_id,
            raw: data.to_vec(),
        };
        let _ = self.router_tx.send(msg);
    }
}

/// Spawn a child process and start reader/writer tasks.
///
/// Returns the `Process` handle (with the write channel), if it uses the protocol, and spawns:
/// - A reader task that reads the child's stdout, runs it through `Scanner`,
///   and sends `RouterMsg`s to `router_tx`.
/// - A writer task that receives `WriteMsg`s and writes to the child's stdin
///   with appropriate APC framing.
///
/// `environment` are variables that it gets besides those of the orchestrator.
///
/// `terminal` is where it writes what is for people, instead of the log.
///
/// `sandbox` is made for this program, so it is started from where that says.
///
/// `exit_tx` is told when the process has ended. Also returns the ID that the system
/// has for the process, which leads a process group of its own.
#[allow(clippy::too_many_arguments)]
pub fn spawn_process(
    id: ProcessId,
    config: &ProcessConfig,
    access: Access,
    terminal: Option<Terminal>,
    environment: impl Iterator<Item = (String, String)>,
    sandbox: Option<&Sandbox>,
    router_tx: TrackedUnboundedSender<RouterMsg>,
    exit_tx: UnboundedSender<Exit>,
) -> std::io::Result<(Option<Process>, Option<u32>)> {
    let name = config.name.clone();
    // Commands like "cargo run -p byo-compositor" work without separate args.
    let parts = shlex::split(&config.command).unwrap_or_default();
    let Some((program, inline_args)) = parts.split_first() else {
        return Err(std::io::ErrorKind::InvalidInput.into());
    };
    let mut command = match sandbox {
        Some(sandbox) => {
            let mut command = TokioCommand::new(&sandbox.program);
            command.args(&sandbox.arguments);
            command
        }
        None => TokioCommand::new(program),
    };
    // So that [`signal`] also reaches what it starts, e.g. `cargo run`.
    #[cfg(unix)]
    command.process_group(0);
    command
        .args(inline_args)
        .args(&config.args)
        .envs(environment)
        .envs(&config.env)
        .env("BYO_CLIENT", &name);
    if let Some(folder) = &config.folder {
        command.current_dir(folder);
    }
    if let Some(sandbox) = sandbox {
        sandbox.apply(&mut command);
    }
    if config.foreign {
        match terminal {
            Some(terminal) => {
                command
                    .env("TERM", "xterm-256color")
                    .env("COLORTERM", "truecolor")
                    .stdin(terminal.try_clone()?)
                    .stdout(terminal.try_clone()?)
                    .stderr(terminal);
            }
            None => {
                command.stdin(Stdio::null()).stdout(std::io::stderr());
            }
        }
        let mut child = command.spawn()?;
        let system_id = child.id();
        tokio::spawn(async move {
            let _ = exit_tx.send(Exit::new(id, child.wait().await));
        });
        return Ok((None, system_id));
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(terminal.map_or_else(Stdio::inherit, Stdio::from))
        .spawn()?;

    let system_id = child.id();
    let stdout = child.stdout.take().expect("child stdout piped");
    let stdin = child.stdin.take().expect("child stdin piped");

    let (write_tx, write_rx) =
        tracked_unbounded_channel::<WriteMsg>(format!("write-{name}"), 512, 256);

    // Reader task: child stdout → Scanner → RouterMsg.
    let mut reader = tokio::spawn(reader_task(id, stdout, router_tx.clone()));

    // Writer task: WriteMsg → child stdin.
    tokio::spawn(async move {
        writer_task(stdin, write_rx).await;
    });

    // Monitor task: detect the end of output or child exit → send Disconnected,
    // after everything the child has written.
    tokio::spawn(async move {
        tokio::select! {
            _ = &mut reader => {}
            _ = child.wait() => {
                // The rest is in the pipe, unless a grandchild keeps it open.
                let _ = tokio::time::timeout(DRAIN_TIMEOUT, &mut reader).await;
                reader.abort();
            }
        }
        let _ = router_tx.send(RouterMsg::Disconnected { process: id });
        let _ = exit_tx.send(Exit::new(id, child.wait().await));
    });

    let process = Process {
        id,
        name,
        kind: ProcessKind::Subprocess,
        access,
        tx: write_tx,
    };
    Ok((Some(process), system_id))
}

/// A program that is at the other end of a socket. It is gone when that is closed.
#[cfg(unix)]
pub fn attach_process(
    id: ProcessId,
    name: String,
    stream: tokio::net::UnixStream,
    access: Access,
    router_tx: TrackedUnboundedSender<RouterMsg>,
) -> Process {
    let (read, write) = stream.into_split();
    let (tx, rx) = tracked_unbounded_channel::<WriteMsg>(format!("write-{name}"), 512, 256);
    tokio::spawn(writer_task(write, rx));
    tokio::spawn(async move {
        reader_task(id, read, router_tx.clone()).await;
        let _ = router_tx.send(RouterMsg::Disconnected { process: id });
    });
    Process {
        id,
        name,
        kind: ProcessKind::Attached,
        access,
        tx,
    }
}

/// End a process and those that it has started: by asking them to, or by `force`.
/// It must not have been waited for yet.
#[cfg(unix)]
pub fn signal(system_id: u32, force: bool) {
    let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
    // SAFETY: This has no requirements. The group belongs to the child.
    unsafe { libc::killpg(system_id as libc::pid_t, signal) };
}

#[cfg(not(unix))]
pub fn signal(_system_id: u32, _force: bool) {}

async fn reader_task(
    process_id: ProcessId,
    mut stdout: impl AsyncRead + Unpin,
    router_tx: TrackedUnboundedSender<RouterMsg>,
) {
    let mut scanner = Scanner::new();
    let mut handler = CollectHandler {
        process_id,
        router_tx,
    };
    // As much as a pipe usually holds
    let mut buf = vec![0u8; 64 * 1024];

    loop {
        match stdout.read(&mut buf).await {
            Ok(0) => break, // EOF
            Ok(n) => {
                scanner.feed(&buf[..n], &mut handler);
            }
            Err(_) => break,
        }
    }
}

async fn writer_task(
    mut stdin: impl AsyncWrite + Unpin,
    mut rx: crate::channel::TrackedUnboundedReceiver<WriteMsg>,
) {
    let mut frame = Vec::new();
    while let Some(msg) = rx.recv().await {
        let result = match &msg {
            WriteMsg::Byo(commands) => {
                frame.clear();
                frame.extend_from_slice(APC_START);
                frame.push(PROTOCOL_ID);
                let mut em = byo::emitter::Emitter::new(&mut frame);
                let _ = em.commands(commands);
                frame.extend_from_slice(b"\n");
                frame.extend_from_slice(ST);
                stdin.write_all(&frame).await
            }
            WriteMsg::Graphics(payload) => {
                frame.clear();
                frame.reserve(APC_START.len() + 1 + payload.len() + ST.len());
                frame.extend_from_slice(APC_START);
                frame.push(KITTY_GFX_PROTOCOL_ID);
                frame.extend_from_slice(payload);
                frame.extend_from_slice(ST);
                stdin.write_all(&frame).await
            }
            WriteMsg::Passthrough(data) => stdin.write_all(data).await,
        };
        if result.is_err() {
            break;
        }
    }
}
