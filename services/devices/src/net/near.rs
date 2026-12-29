//! Someone whom we don't know sends something from the same network, or has a guest pass. Each stream has a connection of its own, so there is nothing
//! else that they could do with it.

use std::sync::{Arc, PoisonError};
use std::time::Duration;

use byo_link::TransportId;
use byo_peers::Error;
use byo_peers::wire::Answer;
use iroh::endpoint::{Connection, ConnectionError, SendStream};
use tokio::net::UnixStream;
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};

use super::door::write as answer;
use super::incoming::{self, PATIENCE, prove};
use super::outgoing::{header_frame, open_stream, wait_for_ok};
use super::{Inner, NEAR, Open, Places, Way, code, pump, slots};

/// How many of them can be connected at once
pub(super) const MOST: usize = 8;
const REACH: Duration = Duration::from_secs(20);
/// How long what was written last may take to arrive
const ENDING: Duration = Duration::from_secs(30);

/// Whether the other side is in our network. It takes a moment until it is known which way is used.
async fn is_near(connection: &Connection) -> bool {
    for _ in 0..20 {
        if let Some(route) = pump::route(connection) {
            return route.way == Way::Local;
        }
        sleep(Duration::from_millis(100)).await;
    }
    false
}

/// They have connected with us.
pub(super) async fn take(inner: Arc<Inner>, connection: Connection) {
    let Ok(_permit) = inner.strangers.clone().try_acquire_owned() else {
        return connection.close(code::BUSY.into(), b"");
    };
    let has_guests = inner
        .known
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .has_guests;
    if !(is_near(&connection).await || has_guests)
        || prove(&inner, &connection, false, true).await.is_none()
    {
        return connection.close(code::STRANGER.into(), b"");
    }
    let peer = TransportId(*connection.remote_id().as_bytes());
    if let Ok(Ok((send, recv))) = timeout(PATIENCE, connection.accept_bi()).await {
        incoming::stream(&inner, peer, &connection, None, None, send, recv).await;
        // They close it once they have everything.
        let _ = timeout(ENDING, connection.closed()).await;
    }
    connection.close(code::BYE.into(), b"");
}

/// We connect with them, for a program.
pub(super) async fn open(inner: &Arc<Inner>, mut socket: UnixStream, open: Open, places: Places) {
    let connection = match connect(inner, &open, places).await {
        Ok(connection) => connection,
        Err(error) => return drop(answer(&mut socket, &Answer::error(&error)).await),
    };
    match talk(&connection, socket, open).await {
        Ok(send) => drop(timeout(ENDING, send.stopped()).await),
        Err(Some((mut socket, error))) => drop(answer(&mut socket, &Answer::error(&error)).await),
        Err(None) => {}
    }
    connection.close(code::BYE.into(), b"");
}

async fn connect(inner: &Arc<Inner>, open: &Open, mut places: Places) -> Result<Connection, Error> {
    let mut endpoints = inner.endpoint.subscribe();
    let endpoint = timeout(REACH, endpoints.wait_for(Option::is_some)).await;
    let endpoint = endpoint.ok().and_then(Result::ok).and_then(|e| e.clone());
    let endpoint = endpoint.ok_or(Error::Offline)?;
    if places.relay.is_none() {
        places.addresses.retain(pump::is_local);
    }
    let address = slots::address(&open.to, &places).filter(|_| !places.is_empty());
    let address = address.ok_or(Error::Offline)?;
    let connection = match timeout(REACH, endpoint.connect(address, NEAR)).await {
        Ok(Ok(connection)) => connection,
        Ok(Err(e)) => return Err(error_of(slots::refusal(&e))),
        Err(_) => return Err(Error::Offline),
    };
    if prove(inner, &connection, true, true).await.is_none() {
        let error = error_of(connection.close_reason().as_ref());
        connection.close(code::STRANGER.into(), b"");
        return Err(error);
    }
    Ok(connection)
}

/// Whoever doesn't take anything refuses us right after the handshake.
fn error_of(why: Option<&ConnectionError>) -> Error {
    match why {
        Some(ConnectionError::ApplicationClosed(close))
            if close.error_code == code::BUSY.into() =>
        {
            Error::Busy
        }
        Some(ConnectionError::ApplicationClosed(_)) => Error::Denied,
        _ => Error::Offline,
    }
}

/// Returns the stream once all is written, and otherwise the socket and what to say there.
async fn talk(
    connection: &Connection,
    mut socket: UnixStream,
    open: Open,
) -> Result<SendStream, Option<(UnixStream, Error)>> {
    let begin = async {
        let (mut send, mut recv) = open_stream(connection).await?;
        header_frame(&mut send, &open.header).await?;
        wait_for_ok(&mut recv, &mut socket).await?;
        Ok::<_, Error>((send, recv))
    };
    let (mut send, mut recv) = match begin.await {
        Ok(both) => both,
        Err(error) => return Err(Some((socket, error))),
    };
    if answer(&mut socket, &Answer::ok(Some(open.peer)))
        .await
        .is_err()
    {
        return Err(None);
    }
    let (_holds, mut verdicts) = mpsc::unbounded_channel();
    incoming::carry(
        connection,
        &mut send,
        &mut recv,
        None,
        socket,
        &mut verdicts,
    )
    .await;
    Ok(send)
}
