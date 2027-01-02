//! `byo-devices` connects the devices of a person, and those of friends and family. See `CONNECTED.md`.
//!
//! `byo-devices confirm <device>` is for devices without a screen: whoever is there says that a new device is really theirs. `byo-devices manage`
//! has devices do something that let us manage them.

use std::io::{self, BufRead, IsTerminal};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use byo::Command;
use byo_devices::net::Net;
use byo_devices::service::{Input, Outside, Service};
use byo_devices::store::Store;
use byo_devices::{folder, here, sleep, system, tasks};
use byo_kit::out::{SharedOut, val};
use byo_kit::props::has;
use byo_kit::web::Curl;
use byo_kit::{component, files, folders, live};
use byo_kit::{tr, trn};
use byo_peers::wire::{Answer, Hello, LONGEST, read_message, write_message};
use zeroize::Zeroizing;

const SECOND: Duration = Duration::from_secs(1);
/// How often to see whether the other session has ended
const AGAIN: Duration = Duration::from_secs(5);
/// The request of the installer, which takes the account along
const HAND_OVER: &str = "hand-over";
/// A file that says so, next to the others
const MOVED: &str = "moved";

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    byo_kit::formats::begin();
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let result = match words[..] {
        [] => run(),
        ["confirm", device] => confirm(device),
        ["manage", devices, task] => manage(devices, task, ""),
        ["manage", devices, task, app] => manage(devices, task, app),
        _ => {
            eprintln!("Usage: byo-devices [confirm <device>]");
            eprintln!("       byo-devices manage <device>[,<device>…] <task> [<app>]");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("byo-devices: {e}");
            ExitCode::FAILURE
        }
    }
}

/// One of our programs, next to this one or wherever programs are
fn program(name: &str) -> PathBuf {
    let own = std::env::current_exe().ok();
    let next = own.map(|own| own.with_file_name(name));
    let next = next.filter(|p| component::is_program(p));
    next.or_else(|| component::program(name))
        .unwrap_or_else(|| name.into())
}

fn run() -> Result<(), String> {
    let (sender, inputs) = channel();
    let out = SharedOut::new(io::stdout());
    {
        let sender = sender.clone();
        thread::spawn(move || {
            byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
            let _ = sender.send(Input::End);
        });
    }
    byo_kit::formats::observe(&out);
    listen_for_sleep(&sender);
    while let Some(store) = open(&out, &inputs).map_err(|e| e.to_string())? {
        let Some(seq) = serve(&out, &sender, &inputs, store)? else {
            return Ok(());
        };
        // All of it is written now, and nothing changes it any more.
        let left = leave(&state(), true);
        let error = left.err().map(|e| {
            tracing::error!("the account can't be handed over: {e}");
            val("error", "failed")
        });
        let answer: Vec<_> = error.into_iter().collect();
        out.batch(|em| em.response(HAND_OVER, seq, &answer));
    }
    Ok(())
}

/// Connect devices until we end, or until the account goes to another system. Then, this returns the number of the request.
fn serve(
    out: &SharedOut,
    sender: &Sender<Input>,
    inputs: &Receiver<Input>,
    store: Store,
) -> Result<Option<u64>, String> {
    let folder = folder::private().map_err(|e| e.to_string())?;
    let events = sender.clone();
    let net = Net::start(&folder, move |event| drop(events.send(Input::Net(event))));
    let lock = program("byo-lock");
    let outside = Outside {
        net: net.map_err(|e| tr!("there can’t be any connections: {error}", error = e))?,
        inputs: sender.clone(),
        info: system::info(),
        folder,
        pipe: program("byo-devices-pipe"),
        web: Arc::new(Curl),
        password: Arc::new(move |typed| here::check_password(&lock, typed)),
        is_here: Arc::new(here::is_here),
        offered: tasks::available(),
        tasks: Arc::new(tasks::run),
        is_administrator: here::is_administrator(),
        is_findable: true,
        bind: None,
    };
    let mut service = Service::new(out.clone(), store, outside).map_err(|e| e.to_string())?;
    let mut last = Instant::now();
    loop {
        match inputs.recv_timeout(SECOND) {
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return Ok(None),
            Ok(Input::Commands(mut commands)) => {
                let wanted = take_hand_over(&mut commands);
                service.hear(Input::Commands(commands));
                match wanted {
                    Some((seq, true)) if live::is_live() => {
                        service.end();
                        return Ok(Some(seq));
                    }
                    Some((seq, is_over)) => {
                        // It never was anywhere else.
                        let error = is_over.then(|| val("error", "denied"));
                        let answer: Vec<_> = error.into_iter().collect();
                        out.batch(|em| em.response(HAND_OVER, seq, &answer));
                    }
                    None => {}
                }
            }
            Ok(input) => service.hear(input),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if last.elapsed() >= SECOND {
            last = Instant::now();
            service.tick();
        }
    }
}

// -- To the system that is being installed ---------------------------------------------------------------------------

/// Where the keys and the account are
fn state() -> PathBuf {
    folders::state().join("byo-os/devices")
}

/// Say that the account is used by another system now, or that it isn't. Two with the same keys would contradict each other.
fn leave(folder: &Path, is_over: bool) -> io::Result<()> {
    let note = folder.join(MOVED);
    match is_over {
        true => files::store(&note, b""),
        false => match std::fs::remove_file(note) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    }
}

/// The number of `?hand-over`, and whether the account goes, or comes back because that has failed
fn take_hand_over(commands: &mut Vec<Command>) -> Option<(u64, bool)> {
    let at = commands
        .iter()
        .position(|c| matches!(c, Command::Request { kind, .. } if kind.as_str() == HAND_OVER))?;
    match commands.remove(at) {
        Command::Request { seq, props, .. } => Some((seq, !has(&props, "back"))),
        _ => None,
    }
}

fn listen_for_sleep(sender: &Sender<Input>) {
    let sender = std::sync::Mutex::new(sender.clone());
    sleep::start(move |is_before| {
        let (done, is_done) = channel();
        let sent = sender.lock().map(|s| s.send(Input::Sleep(is_before, done)));
        if matches!(sent, Ok(Ok(()))) && is_before {
            let _ = is_done.recv_timeout(Duration::from_secs(3));
        }
    });
}

/// There is only one for each person, also if they are logged in twice. The others wait until that one ends, as they do if the
/// account was taken along to another system. `None` if we end first.
fn open(out: &SharedOut, inputs: &Receiver<Input>) -> io::Result<Option<Store>> {
    let folder = state();
    let config = folders::config();
    let mut is_told = false;
    loop {
        let has_moved = folder.join(MOVED).exists();
        if !has_moved && let Some(store) = Store::open(&folder, &config)? {
            return Ok(Some(store));
        }
        if !is_told {
            is_told = true;
            tracing::info!("another session or system of this person has the connections");
            out.batch(|em| em.upsert("link", "link", &[]));
        }
        let until = Instant::now() + AGAIN;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match inputs.recv_timeout(left) {
                Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return Ok(None),
                Ok(Input::Commands(mut commands)) => {
                    let wanted = take_hand_over(&mut commands);
                    not_ready(out, &commands);
                    if let Some((seq, is_over)) = wanted {
                        let is_fine = has_moved && (is_over || leave(&folder, false).is_ok());
                        let error = (!is_fine).then(|| val("error", "not-ready"));
                        let answer: Vec<_> = error.into_iter().collect();
                        out.batch(|em| em.response(HAND_OVER, seq, &answer));
                        break;
                    }
                }
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

fn not_ready(out: &SharedOut, commands: &[Command]) {
    for command in commands {
        match command {
            Command::Event { kind, seq, .. } => {
                let handled = [val("handled", (kind.as_str() == "ping").to_string())];
                out.batch(|em| em.ack(kind.as_str(), *seq, &handled));
            }
            Command::Request { kind, seq, .. } => {
                let error = [val("error", "not-ready")];
                out.batch(|em| em.response(kind.as_str(), *seq, &error));
            }
            _ => {}
        }
    }
}

// -- The command ----------------------------------------------------------------------------------------------------

fn confirm(device: &str) -> Result<(), String> {
    let user = rustix::process::getuid().as_raw();
    let own = match user {
        0 => {
            let of = std::env::var("SUDO_UID").ok().and_then(|u| u.parse().ok());
            of.ok_or(tr!(
                "run this with sudo as the person that the account belongs to"
            ))?
        }
        user => user,
    };
    let mut args = serde_json::Map::new();
    if user != 0 {
        let password = ask_password()?;
        args.insert("password".into(), password.as_str().into());
    }
    let hello = Hello {
        device: device.to_owned(),
        service: "confirm".into(),
        args: args.into(),
        ..Hello::default()
    };
    let mut socket = connect(own)?;
    let fail = |e: io::Error| {
        tr!(
            "the service for connected devices doesn’t answer: {error}",
            error = e
        )
    };
    write_message(&mut socket, &hello).map_err(fail)?;
    let answer: Option<Answer> = read_message(&mut socket, LONGEST).map_err(fail)?;
    let answer = answer.ok_or(tr!("the service for connected devices has ended"))?;
    if answer.ok {
        println!("{}", tr!("Confirmed."));
        return Ok(());
    }
    Err(match answer.error.as_deref() {
        Some("unknown") => tr!("There is no device with that ID or name that waits for this, or there are several. Use its ID.").into(),
        _ => tr!("This isn’t allowed. Use a terminal at this computer itself, not one over the network, and check the password.").into(),
    })
}

/// All devices at once, so that one question is enough for them
fn manage(devices: &str, task: &str, app: &str) -> Result<(), String> {
    let devices: Vec<&str> = devices.split(',').map(str::trim).collect();
    let devices: Vec<&str> = devices.into_iter().filter(|d| !d.is_empty()).collect();
    let results: Vec<_> = thread::scope(|scope| {
        let begun: Vec<_> = devices
            .iter()
            .map(|device| scope.spawn(move || manage_one(device, task, app)))
            .collect();
        begun
            .into_iter()
            .map(thread::ScopedJoinHandle::join)
            .collect()
    });
    let mut failed = 0;
    for (device, result) in devices.iter().zip(results) {
        let result = result.unwrap_or_else(|_| Err(tr!("Something went wrong.").into()));
        if devices.len() > 1 {
            println!("{device}:");
        }
        match result {
            Ok(text) if text.is_empty() => println!("{}", tr!("Done.")),
            Ok(text) => println!("{text}"),
            Err(why) => {
                failed += 1;
                eprintln!("{why}");
            }
        }
    }
    match failed {
        0 if devices.is_empty() => Err(tr!("no device was given").into()),
        0 => Ok(()),
        _ => Err(trn!(
            "{count} device failed",
            "{count} devices failed",
            failed
        )),
    }
}

fn manage_one(device: &str, task: &str, app: &str) -> Result<String, String> {
    let hello = Hello {
        device: device.to_owned(),
        service: "manage".into(),
        args: serde_json::json!({ "task": task, "app": app }),
        ..Hello::default()
    };
    let mut socket = connect(rustix::process::getuid().as_raw())?;
    // Updates can take long, and `byo-devices` has a limit of its own.
    socket.set_read_timeout(None).map_err(|e| e.to_string())?;
    let fail = |e: io::Error| {
        tr!(
            "the service for connected devices doesn’t answer: {error}",
            error = e
        )
    };
    write_message(&mut socket, &hello).map_err(fail)?;
    loop {
        let answer: Option<Answer> = read_message(&mut socket, LONGEST).map_err(fail)?;
        let answer = answer.ok_or(tr!("the service for connected devices has ended"))?;
        if answer.asking {
            eprintln!(
                "{}",
                tr!("Enter your passphrase for remote access in the window that has opened.")
            );
            continue;
        }
        let text = answer.text.unwrap_or_default();
        let Some(error) = answer.error else {
            return Ok(text);
        };
        let why = match &*error {
            "not-managed" => {
                tr!(
                    "It doesn’t let you do this, or there is no device with that ID or name, or several."
                )
            }
            "wrong" => tr!("There is no such task, or it needs the ID of an app."),
            "offline" => tr!("It isn’t connected."),
            "no-passphrase" => tr!("Choose a passphrase for remote access in Settings first."),
            "busy" => tr!("It is busy with something else."),
            "cancelled" | "unanswered" => tr!("Nobody has entered the passphrase."),
            "interrupted" => tr!("The connection was lost."),
            "lost" => tr!("It was reported as lost."),
            "timeout" => tr!("It takes too long."),
            _ => tr!("It didn’t work."),
        };
        return Err(match text.is_empty() {
            true => why.to_owned(),
            false => format!("{why}\n{text}"),
        });
    }
}

fn connect(own: u32) -> Result<UnixStream, String> {
    let mut folders = vec![
        PathBuf::from(format!("/run/user/{own}/byo-devices")),
        PathBuf::from(format!("/tmp/byo-devices-{own}")),
    ];
    if rustix::process::getuid().as_raw() == own {
        folders.splice(0..0, folder::private().ok());
    }
    let mut sockets = folders
        .iter()
        .filter(|f| belongs_to(f, own))
        .map(|f| UnixStream::connect(f.join("door")));
    let socket = sockets
        .find_map(Result::ok)
        .ok_or(tr!("byo-devices isn’t running for this person."))?;
    let patience = Some(Duration::from_secs(60));
    socket
        .set_read_timeout(patience)
        .map_err(|e| e.to_string())?;
    Ok(socket)
}

fn belongs_to(folder: &std::path::Path, own: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(folder).is_ok_and(|m| m.is_dir() && m.uid() == own)
}

/// Without showing it
fn ask_password() -> Result<Zeroizing<String>, String> {
    use rustix::termios::{LocalModes, OptionalActions, tcgetattr, tcsetattr};

    let stdin = io::stdin();
    if !stdin.is_terminal() {
        return Err(tr!("The password can only be typed in a terminal.").into());
    }
    let before = tcgetattr(&stdin).map_err(|e| e.to_string())?;
    let mut hidden = before.clone();
    hidden.local_modes.remove(LocalModes::ECHO);
    eprint!("{} ", tr!("Password of this computer:"));
    tcsetattr(&stdin, OptionalActions::Now, &hidden).map_err(|e| e.to_string())?;
    let mut line = Zeroizing::new(String::new());
    let result = stdin.lock().read_line(&mut line);
    let _ = tcsetattr(&stdin, OptionalActions::Now, &before);
    eprintln!();
    result.map_err(|e| e.to_string())?;
    Ok(Zeroizing::new(line.trim_end_matches('\n').to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_go_and_come_back() {
        let request = |props: &[byo::Prop]| Command::Request {
            kind: byo::protocol::RequestKind::Other(HAND_OVER.into()),
            seq: 7,
            targets: Vec::new(),
            props: props.to_vec(),
        };
        let mut all = vec![request(&[])];
        assert_eq!(take_hand_over(&mut all), Some((7, true)));
        assert!(all.is_empty());
        let back = byo_kit::out::flag("back");
        assert_eq!(
            take_hand_over(&mut vec![request(&[back])]),
            Some((7, false))
        );
        assert_eq!(take_hand_over(&mut all), None);

        let folder = std::env::temp_dir().join(format!("byo-devices-moved-{}", std::process::id()));
        leave(&folder, true).unwrap();
        assert!(folder.join(MOVED).exists());
        // Both also work twice.
        leave(&folder, false).unwrap();
        leave(&folder, false).unwrap();
        assert!(!folder.join(MOVED).exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
