//! Child processes with tokio, and programs that have attached themselves.

use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::process::Command as TokioCommand;
use tokio::sync::mpsc::UnboundedSender;

use byo::scanner::Scanner;

use super::{Collect, Exit, Process, ProcessId, ProcessKind, WriteMsg};
use crate::channel::{TrackedUnboundedReceiver, TrackedUnboundedSender, tracked_unbounded_channel};
use crate::config::ProcessConfig;
use crate::console::Terminal;
use crate::firewall::Access;
use crate::router::RouterMsg;
use crate::sandbox::Sandbox;

/// How long to wait for the rest of the output of a process that has ended.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(1);

/// Have Ctrl+C work in consoles. A shell that starts us in the background has us ignore it, and programs would inherit that.
#[cfg(unix)]
fn hear_signals(command: &mut TokioCommand) {
    // SAFETY: It can be called between fork and exec.
    unsafe {
        command.pre_exec(|| {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            libc::signal(libc::SIGQUIT, libc::SIG_DFL);
            Ok(())
        });
    }
}

/// Have a program and all that it starts wait for everything else. It can't have more again later, so one that someone wants
/// to use has to be started again.
#[cfg(unix)]
fn step_back(command: &mut TokioCommand) {
    // SAFETY: They can be called between fork and exec. If one doesn't work, the program only isn't as modest.
    unsafe {
        command.pre_exec(|| {
            libc::setpriority(libc::PRIO_PROCESS, 0, 15);
            #[cfg(target_os = "linux")]
            {
                // This process, and the class for when a disk has nothing else to do
                const WHO_PROCESS: libc::c_int = 1;
                const IDLE: libc::c_int = 3 << 13;
                libc::syscall(libc::SYS_ioprio_set, WHO_PROCESS, 0, IDLE);
            }
            Ok(())
        });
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
    #[cfg(unix)]
    hear_signals(&mut command);
    #[cfg(unix)]
    if config.is_background {
        step_back(&mut command);
    }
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
    let mut handler = Collect::new(process_id, move |msg| drop(router_tx.send(msg)));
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
    mut rx: TrackedUnboundedReceiver<WriteMsg>,
) {
    let mut frame = Vec::new();
    while let Some(msg) = rx.recv().await {
        msg.write_to(&mut frame);
        if stdin.write_all(&frame).await.is_err() {
            break;
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn those_in_the_background_step_back() {
        // Field 19 is how nice a process is, and the name before it has no spaces here.
        let nice = async |is_background: bool| {
            let mut command = TokioCommand::new("cat");
            command.arg("/proc/self/stat");
            if is_background {
                step_back(&mut command);
            }
            let out = command.output().await.unwrap().stdout;
            let fields = String::from_utf8(out).unwrap();
            fields.split(' ').nth(18).unwrap().parse::<i32>().unwrap()
        };
        assert_eq!(nice(true).await, 15);
        assert!(nice(false).await < 15);
    }
}
