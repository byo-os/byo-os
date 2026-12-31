//! `byo-devices-server [--settings <file>] [invite|backup <file>|check|status]` or `try <folder>`, see `SERVER.md`.

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use byo_devices_server::answers::{Answers, now};
use byo_devices_server::host;
use byo_devices_server::settings::{Accounts, Settings};
use byo_devices_server::store::Store;
use byo_kit::{folders, formats};
use tokio::signal::unix::{SignalKind, signal};

const SETTINGS: &str = "/etc/byo-devices-server.toml";
const USAGE: &str = "Usage: byo-devices-server [--settings <file>] [invite | backup <file> | check | status]\n       byo-devices-server try <folder>";

fn main() -> ExitCode {
    let mut words: Vec<String> = std::env::args().skip(1).collect();
    let mut settings = PathBuf::from(SETTINGS);
    if words.first().is_some_and(|w| w == "--settings") && words.len() >= 2 {
        settings = PathBuf::from(words.remove(1));
        words.remove(0);
    }
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    if let ["try", folder] = words[..] {
        return match std::path::absolute(folder) {
            Ok(folder) => match run(&Settings::trial(folder)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => fail(&e),
            },
            Err(e) => fail(&e.to_string()),
        };
    }
    let settings = match Settings::read(&settings) {
        Ok(settings) => settings,
        Err(e) => return fail(&e),
    };
    let result = match words[..] {
        [] => run(&settings),
        ["invite"] => invite(&settings),
        ["backup", file] => backup(&settings, file),
        ["check"] => check(&settings),
        ["status"] => status(&settings),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e),
    }
}

fn fail(why: &str) -> ExitCode {
    eprintln!("byo-devices-server: {why}");
    ExitCode::FAILURE
}

fn open(settings: &Settings) -> Result<Store, String> {
    folders::keep_private(&settings.folder)
        .map_err(|e| format!("{} can’t be used: {e}.", settings.folder.display()))?;
    let path = settings.folder.join("server.db");
    Store::open(&path).map_err(|e| format!("{} can’t be opened: {e}.", path.display()))
}

fn run(settings: &Settings) -> Result<(), String> {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let answers = Answers::new(open(settings)?, settings.clone())?.with_links()?;
    let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let host = host::start(settings, answers).await?;
        tracing::info!("ready at {}", settings.url());
        let mut end = signal(SignalKind::terminate()).map_err(|e| e.to_string())?;
        tokio::select! {
            _ = end.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        host.close().await;
        Ok(())
    })
}

/// A word that is good for one new account
fn invite(settings: &Settings) -> Result<(), String> {
    match settings.accounts {
        Accounts::Invited => {}
        Accounts::Open => {
            return Err("Everyone can have an account here, so nobody needs an invitation.".into());
        }
        Accounts::Closed => {
            return Err(
                "No new accounts are allowed. Change `accounts` in the settings first.".into(),
            );
        }
    }
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    let word: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    open(settings)?
        .add_ticket(&word, now())
        .map_err(|e| e.to_string())?;
    println!("Server:     {}\nInvitation: {word}", settings.host);
    Ok(())
}

fn backup(settings: &Settings, file: &str) -> Result<(), String> {
    let path = std::path::absolute(file).map_err(|e| e.to_string())?;
    if path.exists() {
        return Err(format!("{} exists already.", path.display()));
    }
    let text = path.to_str().ok_or("The name of the file can’t be used.")?;
    // It has the key of the server in it.
    byo_kit::files::store(&path, b"")
        .map_err(|e| format!("{} can’t be written: {e}.", path.display()))?;
    let result = open(settings)?
        .backup(text)
        .map_err(|e| format!("The backup failed: {e}."));
    if result.is_err() {
        let _ = std::fs::remove_file(&path);
    }
    result
}

fn check(settings: &Settings) -> Result<(), String> {
    match open(settings)?.check().map_err(|e| e.to_string())? {
        fine if fine == "ok" => {
            println!("The settings and the database are fine.");
            Ok(())
        }
        problems => Err(format!(
            "The database is damaged: {problems}. Use a backup."
        )),
    }
}

fn status(settings: &Settings) -> Result<(), String> {
    let counts = open(settings)?.counts().map_err(|e| e.to_string())?;
    let bytes = formats::bytes(u64::try_from(counts.bytes).unwrap_or(0));
    println!(
        "Accounts: {}\nDevices:  {}",
        counts.accounts, counts.devices
    );
    println!("Messages: {} ({bytes})", counts.messages);
    Ok(())
}
