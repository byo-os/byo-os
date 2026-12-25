use std::path::PathBuf;

use tracing::{error, info};

use byo_orchestrator::channel::tracked_unbounded_channel;
use byo_orchestrator::config::{Config, ProcessConfig};
use byo_orchestrator::process::{Process, ProcessId, ProcessKind, WriteMsg};
use byo_orchestrator::router::{Router, RouterMsg};
use byo_orchestrator::supervisor::{End, Supervisor, Timing};
use byo_orchestrator::timer::timer_service;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();

    info!("byo-orchestrator starting");

    // Parse CLI: `byo-orchestrator [command [args...]]`
    let cli_args: Vec<String> = std::env::args().skip(1).collect();
    let app_command = if !cli_args.is_empty() {
        Some(cli_args)
    } else {
        None
    };

    // Load config.
    let config_path = find_config();
    let mut config = match Config::load(&config_path) {
        Ok(c) => c,
        Err(e) => {
            error!("failed to load config: {e}");
            std::process::exit(1);
        }
    };

    // Append CLI app as an additional process.
    if let Some(args) = app_command {
        let command = args[0].clone();
        let extra_args = args[1..].to_vec();

        // Derive a process name from the command (basename without extension).
        // Must be a valid BYO ID: starts with a letter, [a-zA-Z][a-zA-Z0-9_-]*.
        // Uses "app" prefix to avoid collisions with system process names.
        let raw_stem = std::path::Path::new(&command)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("app");
        let name = format!("app-{}", sanitize_id(raw_stem));

        info!("adding CLI app '{name}': {command} {extra_args:?}");
        config.process.push(ProcessConfig {
            name,
            command,
            args: extra_args,
            // Someone is there to start it again.
            restart: false,
            essential: false,
        });
    }

    info!("loaded config with {} processes", config.process.len());

    // Central router channel — all process reader tasks send here.
    let (router_tx, mut router_rx) = tracked_unbounded_channel::<RouterMsg>("router", 1024, 512);

    let mut router = Router::new();

    // Spawn the timer service (in-process, no subprocess).
    {
        let timer_pid = ProcessId(1);
        let (timer_write_tx, timer_write_rx) =
            tracked_unbounded_channel::<WriteMsg>("write-timer-service", 512, 256);
        router.add_process(Process {
            id: timer_pid,
            name: "timer-service".to_string(),
            kind: ProcessKind::InProcess,
            tx: timer_write_tx,
        });
        let timer_router_tx = router_tx.clone();
        tokio::spawn(timer_service(timer_pid, timer_write_rx, timer_router_tx));
        info!("spawned timer service (id={})", timer_pid.0);
    }

    let supervisor = Supervisor::new(config.process, Timing::default(), 2, router_tx);
    let end = supervisor
        .run(&mut router, &mut router_rx, told_to_stop())
        .await;

    info!("byo-orchestrator exiting");
    if end == End::Broken {
        std::process::exit(1);
    }
}

/// Wait for a signal that asks to end, e.g. from Ctrl+C.
async fn told_to_stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let listen = |kind| signal(kind).expect("can't listen for signals");
        let mut interrupt = listen(SignalKind::interrupt());
        let mut terminate = listen(SignalKind::terminate());
        let mut hangup = listen(SignalKind::hangup());
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
            _ = hangup.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
    info!("told to stop");
}

/// Find the config file path. Checks:
/// 1. `BYO_CONFIG` environment variable
/// 2. `config/system.toml` relative to the executable
/// 3. `config/system.toml` relative to the current directory
/// 4. Compile-time manifest directory (dev builds)
fn find_config() -> PathBuf {
    if let Ok(path) = std::env::var("BYO_CONFIG") {
        return PathBuf::from(path);
    }

    if let Ok(exe) = std::env::current_exe() {
        let exe_dir = exe.parent().unwrap_or(std::path::Path::new("."));
        let candidate = exe_dir.join("config/system.toml");
        if candidate.exists() {
            return candidate;
        }
    }

    let candidate = PathBuf::from("config/system.toml");
    if candidate.exists() {
        return candidate;
    }

    // Compile-time fallback: relative to the crate's source directory.
    let candidate = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("config/system.toml");
    if candidate.exists() {
        return candidate;
    }

    PathBuf::from("config/system.toml")
}

/// Sanitize a raw string into valid BYO ID characters (`[a-zA-Z0-9_-]`).
///
/// Keeps only alphanumeric, underscore, and hyphen characters.
/// The caller is responsible for ensuring the final ID starts with a letter
/// (e.g. by prepending a prefix like `"app-"`).
fn sanitize_id(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect()
}
