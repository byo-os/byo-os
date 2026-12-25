//! Programs that use D-Bus tell the desktop things in ways that all desktops know. This turns
//! them into the objects of `../DESKTOP.md`. See `DBUS.md`.

mod files;
mod markup;
mod menu;
mod notifications;
mod players;
mod settings;
mod tray;

use std::io::{self, Read};

use byo::parser::parse;
use byo::protocol::Command;
use byo::scanner::{Handler, Scanner};
use byo::{Prop, byo_write};
use tokio::sync::mpsc;
use zbus::Connection;
use zbus::fdo::{RequestNameFlags, RequestNameReply};

use byo_icons::out::SharedOut;
use files::Files;
use notifications::Notifications;
use players::Players;
use settings::Settings;
use tray::Tray;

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
            Ok(commands) => commands.into_iter().for_each(|c| {
                // Nobody listens any more if everything ends.
                let _ = self.0.send(c);
            }),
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
    let files = Files::new(out.clone());
    // First the objects, so that nobody finds a name without them.
    let server = connection.object_server();
    server
        .at(notifications::PATH, notifications.clone())
        .await?;
    server.at(tray::PATH, tray.clone()).await?;
    server.at(settings::PATH, settings.clone()).await?;
    server.at(settings::PATH, files.clone()).await?;
    for name in [notifications::NAME, tray::NAME, settings::NAME] {
        claim(&connection, name).await;
    }
    let watching = players.clone().watch(connection.clone());
    tokio::spawn(async move {
        if let Err(e) = watching.await {
            tracing::warn!("can't look for media players: {e}");
        }
    });
    out.batch(|em| em.observe("appearance"));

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
                if target.starts_with('f') {
                    files.event(&kind, &target, props);
                    continue;
                }
                let event = Event {
                    kind,
                    target: target.clone(),
                    props,
                };
                match target.starts_with('t') {
                    true => tray.event(&target, event),
                    false => players.event(&target, event),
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
