//! Streams that we open to others.

use std::sync::Arc;
use std::time::Duration;

use byo_link::TransportId;
use byo_link::frame::{self, Header, Refusal, Reply};
use byo_peers::Error;
use byo_peers::wire::{self, Answer};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use serde_json::Value;
use tokio::net::UnixStream;
use tokio::sync::mpsc;
use tokio::time::timeout;

use super::door::{read_frame, write as answer};
use super::incoming::{self, DATAGRAMS_FLAG, Flow, prove, refusal};
use super::{Event, Inner, Open, Places, Verdict, code};
use super::{near, slots};

/// How long to wait if there are too many streams already
const FREE: Duration = Duration::from_secs(5);
/// How many connections something is asked on, if each is replaced before there was an answer
const TRIES: usize = 3;
/// How long the other side has for the first answer, and for the one after that, as someone may have to be asked
const ANSWER: Duration = Duration::from_secs(40);
const ASKING: Duration = Duration::from_secs(140);
const REACH: Duration = Duration::from_secs(20);

/// For a program
pub(super) async fn open(inner: &Arc<Inner>, mut socket: UnixStream, mut open: Open) {
    if let Some(places) = open.near.take() {
        return near::open(inner, socket, open, places).await;
    }
    let (_holds, own) = mpsc::unbounded_channel();
    let mut verdicts = open.held.take().unwrap_or(own);
    // Two that connect to each other at once have two connections for a moment. What was asked on the one that goes away is
    // asked again on the other one, which can be replaced as well if both have just lost each other.
    let mut replaced = None;
    for tries in 1..=TRIES {
        let is_last = tries == TRIES;
        match open_once(inner, socket, &open, &mut verdicts, replaced, is_last).await {
            Some((number, there)) => (replaced, socket) = (Some(number), there),
            None => return,
        }
    }
}

/// Gives the number of the connection and the socket back if another one has taken its place before there was an answer, and the program hasn't heard
/// anything. `replaced` is one where that has happened.
async fn open_once(
    inner: &Arc<Inner>,
    mut socket: UnixStream,
    open: &Open,
    verdicts: &mut mpsc::UnboundedReceiver<Verdict>,
    replaced: Option<u64>,
    is_last: bool,
) -> Option<(u64, UnixStream)> {
    // The other one can take a moment, also for those that don't want to wait for a device.
    let wait = match replaced {
        Some(_) => open.wait.max(FREE),
        None => open.wait,
    };
    let link = async {
        match slots::find(inner, &open.to) {
            None => Err(Error::Unknown),
            Some(slot) => slot
                .wait(wait, replaced)
                .await
                .ok_or(match slot.is_asleep() {
                    true => Error::Asleep,
                    false => Error::Offline,
                }),
        }
    };
    let link = tokio::select! {
        link = link => link,
        () = incoming::let_go(verdicts) => Err(Error::Lost),
    };
    let link = match link {
        Ok(link) => link,
        Err(error) => {
            let _ = answer(&mut socket, &Answer::error(&error)).await;
            return None;
        }
    };
    let _busy = slots::Busy::new(&link);
    let result = async {
        let (mut send, mut recv) = open_stream(&link.connection).await?;
        // The other side can send datagrams as soon as it has the header.
        let flow = open
            .has_datagrams
            .then(|| Flow::new(&link, send.id().into()));
        let mut header = open.header.clone();
        if open.has_datagrams {
            header.args.insert(DATAGRAMS_FLAG.into(), Value::Bool(true));
        }
        header_frame(&mut send, &header).await?;
        wait_for_ok(&mut recv, &mut socket).await?;
        Ok::<_, Error>((send, recv, flow))
    };
    let result = tokio::select! {
        result = result => result.map_err(|e| (e, true)),
        () = incoming::let_go(verdicts) => Err((Error::Lost, false)),
    };
    let (mut send, mut recv, flow) = match result {
        Ok(all) => all,
        Err((Error::Lost, true)) if !is_last && slots::is_replaced(inner, &open.to, &link) => {
            return Some((link.number, socket));
        }
        Err((error, _)) => {
            let _ = answer(&mut socket, &Answer::error(&error)).await;
            return None;
        }
    };
    if answer(&mut socket, &Answer::ok(Some(open.peer.clone())))
        .await
        .is_err()
    {
        return None;
    }
    let connection = &link.connection;
    incoming::carry(connection, &mut send, &mut recv, flow, socket, verdicts).await;
    None
}

/// Until the other side has taken the stream. The program hears if someone is asked there.
pub(super) async fn wait_for_ok(
    recv: &mut RecvStream,
    socket: &mut UnixStream,
) -> Result<(), Error> {
    let mut patience = ANSWER;
    loop {
        match next_reply(recv, patience).await? {
            Reply::Ok => return Ok(()),
            Reply::Error(why) => return Err(error_of(&why)),
            Reply::Asking => {
                patience = ASKING;
                let written = answer(socket, &Answer::asking()).await;
                written.map_err(|_| Error::Lost)?;
            }
        }
    }
}

pub(super) async fn header_frame(send: &mut SendStream, header: &Header) -> Result<(), Error> {
    let data = frame::encode(header).map_err(|e| Error::Failed(e.to_string()))?;
    let _ = send.set_priority(header.class.priority());
    send.write_all(&data).await.map_err(|_| Error::Lost)
}

async fn next_reply(recv: &mut RecvStream, patience: Duration) -> Result<Reply, Error> {
    let data = timeout(patience, read_frame(recv, wire::LONGEST)).await;
    match data {
        Ok(Ok(Some(data))) => Reply::parse(&data).map_err(|_| Error::Lost),
        _ => Err(Error::Lost),
    }
}

fn error_of(why: &Refusal) -> Error {
    match why {
        Refusal::Denied => Error::Denied,
        Refusal::Unknown => Error::Unknown,
        Refusal::Locked => Error::Locked,
        Refusal::Busy => Error::Busy,
        Refusal::Offline => Error::Offline,
        Refusal::Asleep => Error::Asleep,
        Refusal::Other(word) => Error::of(word),
    }
}

pub(super) async fn open_stream(
    connection: &Connection,
) -> Result<(SendStream, RecvStream), Error> {
    match timeout(FREE, connection.open_bi()).await {
        Ok(Ok(both)) => Ok(both),
        Ok(Err(_)) => Err(Error::Lost),
        Err(_) => Err(Error::Busy),
    }
}

/// A stream of ours that we handle ourselves, to a device that is connected
pub(super) async fn talk(
    inner: Arc<Inner>,
    stream: u64,
    to: TransportId,
    binding: [u8; 32],
    header: Header,
    mut verdicts: mpsc::UnboundedReceiver<Verdict>,
) {
    let link = slots::find(&inner, &to).and_then(|s| s.link());
    let link = link.filter(|l| l.binding == binding);
    let result = match link {
        Some(link) => begin(&inner, stream, &link.connection, &header, &mut verdicts).await,
        None => Err(Error::Offline),
    };
    let why = result.err().map(|e| refusal(&e));
    inner.tell(Event::Ended { stream, why });
}

async fn begin(
    inner: &Arc<Inner>,
    stream: u64,
    connection: &Connection,
    header: &Header,
    verdicts: &mut mpsc::UnboundedReceiver<Verdict>,
) -> Result<(), Error> {
    let (mut send, mut recv) = open_stream(connection).await?;
    header_frame(&mut send, header).await?;
    let mut patience = ANSWER;
    loop {
        match next_reply(&mut recv, patience).await? {
            Reply::Asking => patience = ASKING,
            Reply::Ok => break,
            Reply::Error(why) => return Err(error_of(&why)),
        }
    }
    inner.tell(Event::Started(stream));
    incoming::talk(inner, stream, &mut send, &mut recv, verdicts).await;
    Ok(())
}

/// The same with a device that may not know us
pub(super) async fn pair(
    inner: Arc<Inner>,
    stream: u64,
    to: TransportId,
    places: Places,
    alpn: &'static [u8],
    header: Header,
    mut verdicts: mpsc::UnboundedReceiver<Verdict>,
) {
    let result = async {
        let mut endpoints = inner.endpoint.subscribe();
        // Right after the start, it isn't there yet.
        let endpoint = timeout(REACH, endpoints.wait_for(Option::is_some)).await;
        let endpoint = endpoint.ok().and_then(Result::ok).and_then(|e| e.clone());
        let endpoint = endpoint.ok_or(Error::Offline)?;
        let address = slots::address(&to, &places).ok_or(Error::Unknown)?;
        let connection = timeout(REACH, endpoint.connect(address, alpn)).await;
        let connection = connection.map_err(|_| Error::Offline)?;
        let connection = connection.map_err(|_| Error::Offline)?;
        let result = match prove(&inner, &connection, true, true).await {
            Some(_) => begin(&inner, stream, &connection, &header, &mut verdicts).await,
            None => Err(Error::Denied),
        };
        connection.close(code::BYE.into(), b"");
        result
    };
    let why = result.await.err().map(|e| refusal(&e));
    inner.tell(Event::Ended { stream, why });
}
