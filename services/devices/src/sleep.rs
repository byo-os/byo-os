//! logind says when the computer is about to sleep, so that other devices can hear it and don't wait for us. Without it, and
//! on a Mac, sleep is only noticed afterwards, see `clock.rs`.

/// Runs on a thread of its own. `tell` gets `true` before sleep, and has to be done when it returns, and `false` afterwards.
#[cfg(target_os = "linux")]
pub fn start(tell: impl Fn(bool) + Send + Sync + 'static) {
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let result = runtime
            .map_err(zbus::Error::from)
            .and_then(|r| r.block_on(run(tell)));
        if let Err(e) = result {
            tracing::info!("nobody says when the computer sleeps: {e}");
        }
    });
}

#[cfg(not(target_os = "linux"))]
pub fn start(_tell: impl Fn(bool) + Send + Sync + 'static) {}

#[cfg(target_os = "linux")]
async fn run(tell: impl Fn(bool)) -> zbus::Result<()> {
    use futures_util::StreamExt;
    use zbus::message::Type;
    use zbus::{Connection, MatchRule, MessageStream, OwnedFd};

    const LOGIND: &str = "org.freedesktop.login1";
    const PATH: &str = "/org/freedesktop/login1";
    const MANAGER: &str = "org.freedesktop.login1.Manager";

    /// While this is there, it waits with sleeping, but only for some seconds.
    async fn hold(connection: &Connection) -> zbus::Result<OwnedFd> {
        let body = ("sleep", "BYO/OS", "Tell other devices", "delay");
        let answer = connection
            .call_method(Some(LOGIND), PATH, Some(MANAGER), "Inhibit", &body)
            .await?;
        answer.body().deserialize()
    }

    let connection = Connection::system().await?;
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(LOGIND)
        .interface(MANAGER)
        .member("PrepareForSleep")
        .build()?;
    let mut signals = MessageStream::for_match_rule(rule, &connection, None).await?;
    let mut held = hold(&connection).await.ok();
    while let Some(Ok(signal)) = signals.next().await {
        let is_before = signal.body().deserialize::<bool>()?;
        tell(is_before);
        match is_before {
            true => drop(held.take()),
            false => held = hold(&connection).await.ok(),
        }
    }
    Ok(())
}
