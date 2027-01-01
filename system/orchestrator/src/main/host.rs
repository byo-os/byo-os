use std::path::PathBuf;

use tracing::{error, info};

use byo_orchestrator::channel::tracked_unbounded_channel;
use byo_orchestrator::config::{Config, ProcessConfig};
use byo_orchestrator::firewall::Access;
use byo_orchestrator::people;
use byo_orchestrator::permissions::Permissions;
use byo_orchestrator::process::{Process, ProcessId, ProcessKind, WriteMsg};
use byo_orchestrator::router::{Router, RouterMsg};
use byo_orchestrator::session::app_name;
use byo_orchestrator::supervisor::{End, Supervisor, Timing};
use byo_orchestrator::timer::timer_service;

#[tokio::main]
pub async fn main() {
    tracing_subscriber::fmt::init();

    info!("byo-orchestrator starting");

    // `byo-orchestrator [--safe] [command [args...]]`, or only arguments if a process takes them
    let mut cli_args: Vec<String> = std::env::args().skip(1).collect();
    let mut is_safe = std::env::var("BYO_SAFE").is_ok_and(|v| !matches!(v.as_str(), "" | "0"));
    if cli_args.first().is_some_and(|a| a == "--safe") {
        cli_args.remove(0);
        is_safe = true;
    }

    // Load config.
    let config_path = find_config();
    let mut config = match Config::load(&config_path) {
        Ok(c) => c,
        Err(e) => {
            error!("failed to load config: {e}");
            std::process::exit(1);
        }
    };

    if let Err(e) = config.add_folders(&extra_folders()) {
        error!("failed to load config: {e}");
        std::process::exit(1);
    }

    // Append CLI app as an additional process.
    let app_command = config.pass_arguments(cli_args);
    if let Some((command, extra_args)) = app_command.split_first() {
        let (command, extra_args) = (command.clone(), extra_args.to_vec());

        let name = app_name(&command);

        info!("adding CLI app '{name}': {command} {extra_args:?}");
        config.process.push(ProcessConfig {
            name,
            command,
            args: extra_args,
            // `restart` is off, as someone is there to start it again.
            ..Default::default()
        });
    }

    info!("loaded config with {} processes", config.process.len());

    // Central router channel — all process reader tasks send here.
    let (router_tx, mut router_rx) = tracked_unbounded_channel::<RouterMsg>("router", 1024, 512);

    let mut router = Router::new();
    match Permissions::default_file() {
        Some(file) => router.permissions.open(file),
        None => tracing::warn!("nobody knows where to keep what people allow"),
    }

    // Spawn the timer service (in-process, no subprocess).
    {
        let timer_pid = ProcessId(1);
        let (timer_write_tx, timer_write_rx) =
            tracked_unbounded_channel::<WriteMsg>("write-timer-service", 512, 256);
        router.add_process(Process {
            id: timer_pid,
            name: "timer-service".to_string(),
            kind: ProcessKind::InProcess,
            access: Access::all(),
            tx: timer_write_tx,
        });
        let timer_router_tx = router_tx.clone();
        tokio::spawn(timer_service(timer_pid, timer_write_rx, timer_router_tx));
        info!("spawned timer service (id={})", timer_pid.0);
    }

    let mut supervisor = Supervisor::new(config.process, Timing::default(), 2, router_tx);
    supervisor.guard(config.firewall);
    supervisor.listen_to_people(people::default_file(), is_safe);
    #[cfg(unix)]
    if let Some(profiles) = config.attach.profiles() {
        match byo_orchestrator::attach::Door::open_default() {
            Ok(door) => supervisor.attach_at(door, profiles),
            Err(e) => tracing::warn!("no programs can attach themselves: {e}"),
        }
    }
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

/// Folders with files that change the configuration, which `byo-session` says. What is in them counts as much as the configuration
/// itself, so they have to be as safe.
fn extra_folders() -> Vec<PathBuf> {
    let folders = std::env::var_os("BYO_CONFIG_FOLDERS").unwrap_or_default();
    let folders = std::env::split_paths(&folders);
    folders.filter(|f| f.is_absolute()).collect()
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
