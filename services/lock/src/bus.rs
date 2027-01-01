//! logind, which says when the computer is about to sleep, and when something else wants the screen to be locked, such as
//! `loginctl lock-session`.

use futures_util::StreamExt;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use zbus::message::Type;
use zbus::{Connection, MatchRule, MessageStream, OwnedFd, OwnedObjectPath};

const LOGIND: &str = "org.freedesktop.login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const PATH: &str = "/org/freedesktop/login1";
const SESSION: &str = "org.freedesktop.login1.Session";

#[derive(Debug, PartialEq)]
pub enum Event {
    Lock,
    /// Only those who may do everything can ask for that.
    Unlock,
    /// It waits until it hears that it may.
    Sleep,
    /// It has slept, so it is another time now.
    Wake,
}

/// Whether a signal is really from whoever has this name. zbus doesn't look, and anyone on the computer can send something to us that only
/// says so.
pub async fn is_from(connection: &Connection, signal: &zbus::Message, name: &str) -> bool {
    const BUS: &str = "org.freedesktop.DBus";
    let header = signal.header();
    let Some(sender) = header.sender() else {
        return false;
    };
    let path = "/org/freedesktop/DBus";
    let owner = connection
        .call_method(Some(BUS), path, Some(BUS), "GetNameOwner", &(name,))
        .await;
    let owner = owner.and_then(|a| a.body().deserialize::<String>());
    owner.is_ok_and(|owner| owner == sender.as_str())
}

pub enum Tell {
    IsLocked(bool),
    /// The computer may sleep now.
    MaySleep,
}

/// Runs on a thread of its own. Without logind, nothing happens.
pub fn start(tell: impl Fn(Event) + Send + 'static) -> UnboundedSender<Tell> {
    let (sender, told) = unbounded_channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let result = runtime
            .map_err(zbus::Error::from)
            .and_then(|r| r.block_on(async { run(Connection::system().await?, tell, told).await }));
        if let Err(e) = result {
            tracing::info!("nobody says when the computer sleeps: {e}");
        }
    });
    sender
}

/// While this is there, it waits with sleeping, but only for some seconds.
async fn hold(connection: &Connection) -> zbus::Result<OwnedFd> {
    let body = ("sleep", "BYO/OS", "Lock the screen before sleep", "delay");
    let answer = connection
        .call_method(Some(LOGIND), PATH, Some(MANAGER), "Inhibit", &body)
        .await?;
    answer.body().deserialize()
}

async fn session(connection: &Connection) -> zbus::Result<OwnedObjectPath> {
    let id = std::env::var("XDG_SESSION_ID").unwrap_or_default();
    let answer = match id.is_empty() {
        false => {
            connection
                .call_method(Some(LOGIND), PATH, Some(MANAGER), "GetSession", &(id,))
                .await?
        }
        true => {
            let own = (std::process::id(),);
            connection
                .call_method(Some(LOGIND), PATH, Some(MANAGER), "GetSessionByPID", &own)
                .await?
        }
    };
    answer.body().deserialize()
}

async fn run(
    connection: Connection,
    tell: impl Fn(Event),
    mut told: UnboundedReceiver<Tell>,
) -> zbus::Result<()> {
    let rule = |interface: &'static str| {
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(LOGIND)
            .interface(interface);
        rule.build()
    };
    let mut manager = MessageStream::for_match_rule(rule(MANAGER)?, &connection, None).await?;
    let mut sessions = MessageStream::for_match_rule(rule(SESSION)?, &connection, None).await?;
    let session = session(&connection).await;
    if let Err(e) = &session {
        tracing::info!("this isn't a session of logind: {e}");
    }
    let session = session.ok();
    let mut held = hold(&connection).await.ok();
    loop {
        tokio::select! {
            Some(Ok(signal)) = manager.next() => {
                if signal.header().member().is_none_or(|m| m.as_str() != "PrepareForSleep") {
                    continue;
                }
                if !is_from(&connection, &signal, LOGIND).await {
                    continue;
                }
                match signal.body().deserialize::<bool>() {
                    Ok(true) => tell(Event::Sleep),
                    Err(_) => {}
                    Ok(false) => {
                        held = hold(&connection).await.ok();
                        tell(Event::Wake);
                    }
                }
            }
            Some(Ok(signal)) = sessions.next() => {
                let header = signal.header();
                if header.path().map(|p| p.as_str()) != session.as_ref().map(|s| s.as_str()) {
                    continue;
                }
                if !is_from(&connection, &signal, LOGIND).await {
                    tracing::warn!("someone says that they are logind");
                    continue;
                }
                match header.member().map(|m| m.as_str()) {
                    Some("Lock") => tell(Event::Lock),
                    Some("Unlock") => tell(Event::Unlock),
                    _ => {}
                }
            }
            next = told.recv() => match next {
                Some(Tell::MaySleep) => held = None,
                Some(Tell::IsLocked(is_locked)) => {
                    if let Some(session) = &session {
                        let body = (is_locked,);
                        let hint = connection.call_method(Some(LOGIND), session, Some(SESSION), "SetLockedHint", &body);
                        if let Err(e) = hint.await {
                            tracing::info!("logind doesn't know that the screen is locked: {e}");
                        }
                    }
                }
                None => return Ok(()),
            },
            else => return Ok(()),
        }
        let _ = &held;
    }
}

#[cfg(test)]
pub mod tests;
