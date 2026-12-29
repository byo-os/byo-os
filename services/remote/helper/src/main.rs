//! `byo-remote-helper`, which `byo-remote` runs over SSH. It isn't meant to be started by people.
//!
//! ```text
//! byo-remote-helper apps                             all apps that can be shown on another computer
//! byo-remote-helper opener <path>                    the app that opens a file
//! byo-remote-helper app <token> <client> <id> …      start an app, and connect it to stdin and stdout
//! byo-remote-helper run <token> <client> <command>   the same with a command
//! byo-remote-helper join <token>                     connect to it again
//! byo-remote-helper feeds <token>                    connect to what its buffers show
//! byo-remote-helper stop <token>                     end it
//! byo-remote-helper --version                        whether it runs here, and speaks the same as the other end
//! ```
//!
//! Arguments are as [`byo_remote_helper::encode`] writes them.

use std::io;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use byo_remote_helper::{ANSWER, VERSION, apps, decode, is_token, keeper};

/// Has the pictures of apps for another computer. It isn't a part of this program, as it can't have dependencies. Without it, apps
/// that draw by themselves have empty windows.
const FEEDS: &str = "byo-buffer-feeds";
/// Shows apps for Wayland and X11 to us.
const WAYLAND: &str = "byo-wayland";

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).map(|w| decode(&w)).collect();
    let words: Vec<&str> = words.iter().map(|w| &**w).collect();
    use_own_folder();
    let result = match words[..] {
        ["apps"] => {
            tell_apps();
            Ok(())
        }
        ["opener", path] => {
            tell_opener(Path::new(path));
            Ok(())
        }
        ["app", token, client, id, ref items @ ..] => start(token, client, id, items),
        ["run", token, client, command] => start(token, client, "", &[command]),
        ["join", token] => keeper::join(token),
        // This only returns if it doesn't work.
        ["feeds", token] if is_token(token) => {
            Err(Command::new(FEEDS).args(["join", token]).exec())
        }
        ["stop", token] => keeper::stop(token),
        ["--version"] => {
            println!("byo-remote-helper {VERSION}");
            Ok(())
        }
        // Only `keeper::start` uses this.
        ["keep", token, client, id, ref items @ ..] => keep(token, client, id, items),
        _ => {
            println!("byo-remote-helper {VERSION}");
            println!("Shows apps of this computer on another one with BYO/OS.");
            println!("Remote Apps there uses it over SSH. It isn’t started by hand.");
            return ExitCode::SUCCESS;
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("byo-remote-helper: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Our other programs are often next to this one, in a folder that SSH knows nothing about.
fn use_own_folder() {
    let own = std::env::current_exe().ok();
    let own = own.and_then(|p| Some(p.parent()?.to_owned()));
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut all: Vec<PathBuf> = std::env::split_paths(&path).collect();
    all.extend(own);
    if let Ok(path) = std::env::join_paths(all) {
        // SAFETY: There are no other threads yet.
        unsafe { std::env::set_var("PATH", path) };
    }
}

/// All apps, and which of them can be shown
fn find_apps(folders: &[PathBuf]) -> Vec<apps::App> {
    let mut all = apps::find(folders);
    if apps::has_program(FEEDS) && apps::has_program(WAYLAND) {
        apps::allow_others(&mut all);
    }
    all
}

/// The same command, with the program around it that sends what its buffers show, if there is one
fn with_feeds(token: &str, command: Command, is_native: bool) -> Command {
    if !apps::has_program(FEEDS) {
        return command;
    }
    let mut around = Command::new(FEEDS);
    around.args(["far", token]);
    if !is_native {
        around.arg("--wayland");
    }
    around.arg("--").arg(command.get_program());
    around.args(command.get_args());
    if let Some(folder) = command.get_current_dir() {
        around.current_dir(folder);
    }
    around
}

fn tell_apps() {
    let folders = apps::data_folders();
    let all = find_apps(&folders);
    println!("{ANSWER}");
    println!("version\t{VERSION}");
    let shown = all.iter().filter(|a| !a.is_hidden);
    println!(
        "others\t{}",
        shown.clone().filter(|a| !a.is_possible).count()
    );
    for app in shown.filter(|a| a.is_possible) {
        let icon = apps::icon_file(&app.icon, &folders);
        println!("{}", app.line(icon.as_deref()));
    }
    println!("end");
}

fn tell_opener(path: &Path) {
    let folders = apps::data_folders();
    let all = find_apps(&folders);
    println!("{ANSWER}");
    if let Some(app) = apps::opener(path, &all, &folders) {
        let icon = apps::icon_file(&app.icon, &folders);
        println!("{}", app.line(icon.as_deref()));
    }
    println!("end");
}

fn start(token: &str, client: &str, id: &str, items: &[&str]) -> io::Result<()> {
    let items: Vec<String> = items.iter().map(|i| byo_remote_helper::encode(i)).collect();
    // An empty argument stays one.
    if let Err(e) = keeper::start(token, client, id, &items) {
        eprintln!("byo-remote-helper: {e}");
    }
    // If there is none, this says so.
    keeper::join(token)
}

fn keep(token: &str, client: &str, id: &str, items: &[&str]) -> io::Result<()> {
    let command = match (id, items) {
        // People typed it for a shell, which is theirs.
        ("", [line]) => {
            let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
            let mut command = Command::new(shell);
            command.arg("-c").arg(line);
            with_feeds(token, command, true)
        }
        _ => {
            let all = find_apps(&apps::data_folders());
            let items: Vec<String> = items.iter().map(|i| (*i).to_owned()).collect();
            let app = all.iter().find(|a| a.id == id && a.is_possible);
            let command =
                app.and_then(|a| Some(with_feeds(token, a.command(&items)?, a.is_native)));
            command.ok_or_else(|| io::Error::other("there is no such app"))?
        }
    };
    keeper::keep_app(token, client, command)
}
