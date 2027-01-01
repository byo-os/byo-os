//! Programs that use D-Bus tell the desktop things in ways that all desktops know. This turns
//! them into the objects of `../DESKTOP.md`. See `DBUS.md`.

mod apps;
mod files;
mod gtk;
mod jobs;
mod markup;
mod menu;
mod notifications;
mod players;
mod secrets;
mod settings;
mod signals;
mod tray;
mod windows;

use std::io::{self, Read};

use byo::parser::parse;
use byo::protocol::Command;
use byo::scanner::{Handler, Scanner};
use byo::{Prop, byo_write};
use tokio::sync::mpsc;
use zbus::Connection;
use zbus::fdo::{RequestNameFlags, RequestNameReply};

use byo_kit::out::SharedOut;
use files::Files;
use jobs::Jobs;
use notifications::Notifications;
use players::Players;
use secrets::Secrets;
use settings::Settings;
use tray::Tray;
use windows::Windows;

/// Something that happened to one of our objects.
pub struct Event {
    kind: String,
    target: String,
    props: Vec<Prop>,
}

pub fn prop<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.as_ref()),
        _ => None,
    })
}

/// Reads what the orchestrator says.
struct Input(mpsc::UnboundedSender<Command>);

impl Handler for Input {
    fn on_byo(&mut self, payload: &[u8]) {
        let commands = std::str::from_utf8(payload)
            .map_err(|e| e.to_string())
            .and_then(|p| parse(p).map_err(|e| e.to_string()));
        match commands {
            Ok(commands) => {
                byo_kit::formats::hear(&commands);
                commands.into_iter().for_each(|c| {
                    // Nobody listens any more if everything ends.
                    let _ = self.0.send(c);
                });
            }
            Err(e) => tracing::warn!("can't parse: {e}"),
        }
    }
}

fn read(commands: mpsc::UnboundedSender<Command>) {
    let mut scanner = Scanner::new();
    let mut input = Input(commands);
    let mut buffer = vec![0; 65536];
    loop {
        match io::stdin().read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => scanner.feed(&buffer[..count], &mut input),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => {
                tracing::error!("can't read from stdin: {e}");
                break;
            }
        }
    }
}

/// Take a name, unless another program already does the same.
async fn claim(connection: &Connection, name: &'static str) -> bool {
    let flags = RequestNameFlags::DO_NOT_QUEUE;
    match connection.request_name_with_flags(name, flags).await {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => true,
        Ok(_) | Err(zbus::Error::NameTaken) => {
            tracing::info!("another program is {name}");
            false
        }
        Err(e) => {
            tracing::warn!("can't be {name}: {e}");
            false
        }
    }
}

async fn run(connection: Connection) -> zbus::Result<()> {
    let out = SharedOut::new(io::stdout());
    let (sender, mut commands) = mpsc::unbounded_channel();
    std::thread::spawn(move || read(sender));

    let notifications = Notifications::new(out.clone());
    let tray = Tray::new(out.clone());
    let players = Players::new(out.clone());
    let settings = Settings::default();
    let jobs = Jobs::new(out.clone());
    let windows = Windows::new(out.clone(), connection.clone());
    let files = Files::new(out.clone(), windows.clone());
    let secrets = Secrets::new(out.clone());
    // Those who show menu bars
    let mut shown_by = Vec::new();
    // First the objects, so that nobody finds a name without them.
    let server = connection.object_server();
    server
        .at(notifications::PATH, notifications.clone())
        .await?;
    server.at(tray::PATH, tray.clone()).await?;
    server.at(settings::PATH, settings.clone()).await?;
    server.at(settings::PATH, files.clone()).await?;
    server.at(windows::PATH, windows.clone()).await?;
    server.at(jobs::PATH, jobs.clone()).await?;
    secrets::serve(&connection, &secrets).await?;
    for name in [notifications::NAME, tray::NAME, settings::NAME, jobs::NAME] {
        claim(&connection, name).await;
    }
    let watching = players.clone().watch(connection.clone());
    tokio::spawn(async move {
        if let Err(e) = watching.await {
            tracing::warn!("can't look for media players: {e}");
        }
    });
    tokio::spawn(jobs.clone().watch(connection.clone()));
    byo_kit::formats::observe(&out);
    out.batch(|em| {
        em.observe_many(&["appearance", "toolkit-theme", "menu-bar", "window-bus"])?;
        em.observe_many(&["vaults", "vault"])?;
        em.upsert("app-bus", apps::ID, &[])
    });

    let closed = connection.closed();
    tokio::pin!(closed);
    loop {
        let command = tokio::select! {
            command = commands.recv() => command,
            () = &mut closed => {
                tracing::info!("D-Bus has ended");
                None
            }
        };
        let Some(command) = command else {
            return Ok(());
        };
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let kind = kind.as_str().to_owned();
                out.batch(|em| byo_write!(em, !ack {&kind} {seq} handled=true));
                let target = id.to_string();
                if target.starts_with('n') {
                    let (notifications, connection) = (notifications.clone(), connection.clone());
                    notifications
                        .event(&connection, &kind, &target, &props)
                        .await;
                    continue;
                }
                if target.starts_with('j') {
                    jobs.event(&connection, &kind, &target).await;
                    continue;
                }
                if target.starts_with('f') {
                    files.event(&kind, &target, props);
                    continue;
                }
                let event = Event {
                    kind,
                    target: target.clone(),
                    props,
                };
                match target.chars().next() {
                    Some('t') => tray.event(&target, event),
                    Some('b') => windows.event(&target, event),
                    _ => players.event(&target, event),
                }
            }
            Command::Request {
                kind, seq, props, ..
            } => match kind.as_str() {
                "tell-app" => apps::request(out.clone(), connection.clone(), seq, props),
                kind => {
                    let error = [Prop::val("error", "unhandled")];
                    out.batch(|em| em.response(kind, seq, &error));
                }
            },
            Command::Response { seq, props, .. } => secrets.answer(seq, props),
            Command::Upsert { kind, id, props } if kind == "vaults" || kind == "vault" => {
                secrets.change(&kind, &id, Some(&props), false);
                if kind == "vaults" {
                    claim(&connection, secrets::NAME).await;
                }
            }
            Command::Patch { kind, id, props } if kind == "vaults" || kind == "vault" => {
                secrets.change(&kind, &id, Some(&props), true);
            }
            Command::Destroy { kind, id } if kind == "vaults" || kind == "vault" => {
                secrets.change(&kind, &id, None, false);
                if kind == "vaults" {
                    let _ = connection.release_name(secrets::NAME).await;
                }
            }
            Command::Upsert { kind, id, props } if kind == "appearance" => {
                settings.change(&connection, &id, Some(&props), false).await;
            }
            Command::Patch { kind, id, props } if kind == "appearance" => {
                settings.change(&connection, &id, Some(&props), true).await;
            }
            Command::Destroy { kind, id } if kind == "appearance" => {
                settings.change(&connection, &id, None, false).await;
            }
            Command::Upsert { kind, props, .. } if kind == "toolkit-theme" => {
                settings.set_theme(&connection, &props).await;
            }
            Command::Upsert { kind, id, props } if kind == "window-bus" => {
                windows.change(&id, Some(&props));
            }
            Command::Destroy { kind, id } if kind == "window-bus" => windows.change(&id, None),
            // Apps don't show their menu bar themselves if there is the registrar.
            Command::Upsert { kind, id, .. } if kind == "menu-bar" => {
                if shown_by.is_empty() {
                    claim(&connection, windows::NAME).await;
                }
                shown_by.retain(|s| *s != id);
                shown_by.push(id);
            }
            Command::Destroy { kind, id } if kind == "menu-bar" => {
                shown_by.retain(|s| *s != id);
                if shown_by.is_empty() {
                    let _ = connection.release_name(windows::NAME).await;
                }
            }
            _ => {}
        }
    }
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let connection = match Connection::session().await {
        Ok(connection) => connection,
        Err(e) => {
            // Not everyone has it, and nothing else needs it.
            tracing::info!("there is no D-Bus: {e}");
            return;
        }
    };
    if let Err(e) = run(connection).await {
        tracing::error!("{e}");
        std::process::exit(1);
    }
}
