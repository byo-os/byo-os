//! logind, which says when the computer is about to sleep. Text that was copied goes to the other devices before that.

use futures_util::StreamExt;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use zbus::message::Type;
use zbus::{Connection, MatchRule, MessageStream, OwnedFd};

const LOGIND: &str = "org.freedesktop.login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const PATH: &str = "/org/freedesktop/login1";

/// Runs on a thread of its own. Without logind, nothing happens. Whoever gets the sender says with it that the computer may
/// sleep now.
pub fn start(tell: impl Fn() + Send + 'static) -> UnboundedSender<()> {
    let (sender, told) = unbounded_channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let result = runtime
            .map_err(zbus::Error::from)
            .and_then(|r| r.block_on(run(tell, told)));
        if let Err(e) = result {
            tracing::info!("nobody says when the computer sleeps: {e}");
        }
    });
    sender
}

/// While this is there, it waits with sleeping, but only for some seconds.
async fn hold(connection: &Connection) -> zbus::Result<OwnedFd> {
    let why = "Send what was copied to other devices before sleep";
    let body = ("sleep", "BYO/OS", why, "delay");
    let answer = connection
        .call_method(Some(LOGIND), PATH, Some(MANAGER), "Inhibit", &body)
        .await?;
    answer.body().deserialize()
}

async fn run(tell: impl Fn(), mut told: UnboundedReceiver<()>) -> zbus::Result<()> {
    let connection = Connection::system().await?;
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(LOGIND)
        .interface(MANAGER)
        .member("PrepareForSleep")
        .build()?;
    let mut signals = MessageStream::for_match_rule(rule, &connection, None).await?;
    let mut held = hold(&connection).await.ok();
    loop {
        tokio::select! {
            Some(Ok(signal)) = signals.next() => {
                match signal.body().deserialize::<bool>()? {
                    true => tell(),
                    false => held = hold(&connection).await.ok(),
                }
            }
            next = told.recv() => match next {
                Some(()) => held = None,
                None => return Ok(()),
            },
            else => return Ok(()),
        }
        let _ = &held;
    }
}
