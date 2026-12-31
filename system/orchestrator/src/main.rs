//! `byo-orchestrator`: in a browser, it has threads instead of tokio, and the compositor is whoever has started it.

#[cfg(not(target_os = "wasi"))]
#[path = "main/host.rs"]
mod host;

#[cfg(not(target_os = "wasi"))]
fn main() {
    host::main();
}

#[cfg(target_os = "wasi")]
fn main() {
    use std::io::{stderr, stdin, stdout};
    let log = tracing_subscriber::fmt().with_writer(stderr).without_time();
    log.with_ansi(false)
        .with_max_level(tracing::Level::WARN)
        .init();
    let config = std::env::var("BYO_CONFIG").unwrap_or_else(|_| "/etc/byo-os/system.toml".into());
    let config = byo_orchestrator::config::Config::load(config.as_ref());
    let end = config.map_err(|e| e.to_string());
    let end = end.and_then(|config| byo_orchestrator::threads::run(config, &[], stdin(), stdout()));
    match end {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("byo-orchestrator: {e}");
            std::process::exit(1);
        }
    }
}
