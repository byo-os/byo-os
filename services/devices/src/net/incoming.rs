//! Connections and streams that others have made.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use byo_link::TransportId;
use byo_link::channel::EXPORTER;
use byo_link::frame::{self, Header, Refusal, Reply};
use byo_peers::Error;
use byo_peers::wire::{self, Offer, Peer};
use iroh::endpoint::{Connection, Incoming, RecvStream, SendStream};
use serde_json::Value;
use tokio::net::UnixStream;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::time::timeout;

use super::door::read_frame;
use super::slots::{self, Busy, Link};
use super::{
    Asked, Channel, Event, Inner, KNOWN, NEAR, PAIRING, Verdict, Way, code, lock, near, pump,
};

/// How long someone has to show who they are, and to say what a stream is for
pub(super) const PATIENCE: Duration = Duration::from_secs(10);
/// How long the other side may take to read something short
const WRITING: Duration = Duration::from_secs(30);
/// How many streams one device can have open here
const STREAMS: usize = 64;
/// How many strangers can be connected for pairing
pub(super) const PAIRINGS: usize = 4;
/// How long pairing can take, as people have to compare something
const PAIRING_TIME: Duration = Duration::from_secs(600);
/// How many datagrams can wait for a program that is too slow
const DATAGRAMS: usize = 256;

/// What the stream begins with in which both show who they are. The other side only sees a stream once there is something.
const BEGIN: &[u8] = b"{\"v\":1}";

/// Reads frames, and can be given up while it waits.
struct Frames {
    reader: frame::Reader,
    buffer: Vec<u8>,
}

impl Frames {
    fn new() -> Self {
        Self {
            reader: frame::Reader::new(),
            buffer: vec![0; 16 * 1024],
        }
    }

    /// `None` at the end, whether it was a good one or not
    async fn next(&mut self, from: &mut RecvStream) -> Option<Vec<u8>> {
        loop {
            if let Some(data) = self.reader.next().ok()? {
                return Some(data);
            }
            let count = from.read(&mut self.buffer).await.ok()??;
            self.reader.push(&self.buffer[..count]);
        }
    }
}

pub(super) async fn write(to: &mut SendStream, json: &[u8]) -> io::Result<()> {
    let data = frame::encode_bytes(json).map_err(io::Error::other)?;
    match timeout(WRITING, to.write_all(&data)).await {
        Ok(result) => result.map_err(io::Error::other),
        Err(_) => Err(io::ErrorKind::TimedOut.into()),
    }
}

/// Something that only this one connection has
pub(super) fn binding(connection: &Connection) -> Option<[u8; 32]> {
    let mut binding = [0; 32];
    let result = connection.export_keying_material(&mut binding, EXPORTER, b"");
    result.is_ok().then_some(binding)
}

/// Both sides show who they are. Returns the number of the stream that they did it in, or nothing if one of them couldn't.
pub(super) async fn prove(
    inner: &Arc<Inner>,
    connection: &Connection,
    is_ours: bool,
    is_pairing: bool,
) -> Option<u64> {
    let binding = binding(connection)?;
    let (stream, held, mut verdicts) = inner.held();
    let mut channel = Some(Channel {
        stream,
        peer: TransportId(*connection.remote_id().as_bytes()),
        binding,
        is_ours,
        is_pairing,
        held,
    });
    let work = async {
        let (mut send, mut recv) = match is_ours {
            true => connection.open_bi().await.ok()?,
            false => connection.accept_bi().await.ok()?,
        };
        let mut frames = Frames::new();
        match is_ours {
            true => write(&mut send, BEGIN).await.ok()?,
            false => drop(frames.next(&mut recv).await?),
        }
        inner.tell(Event::Channel(channel.take()?));
        // The other side can be done before us, and say no more.
        let mut is_over = false;
        loop {
            tokio::select! {
                biased;
                verdict = verdicts.recv() => match verdict? {
                    Verdict::Proven => return Some(()),
                    Verdict::Frame(data) => write(&mut send, &data).await.ok()?,
                    _ => return None,
                },
                data = frames.next(&mut recv), if !is_over => match data {
                    Some(data) => inner.tell(Event::Said { stream, data }),
                    None => is_over = true,
                },
            }
        }
    };
    let is_proven = timeout(PATIENCE, work).await.ok().flatten().is_some();
    if !is_proven {
        inner.tell(Event::Ended { stream, why: None });
    }
    is_proven.then_some(stream)
}

/// A connection that someone wants to make
pub(super) async fn connection(
    inner: Arc<Inner>,
    incoming: Incoming,
    own: TransportId,
    permit: OwnedSemaphorePermit,
) {
    let Ok(accepting) = incoming.accept() else {
        return;
    };
    let Ok(Ok(connection)) = timeout(PATIENCE, accepting).await else {
        return;
    };
    let peer = TransportId(*connection.remote_id().as_bytes());
    if connection.alpn() == NEAR {
        drop(permit);
        return near::take(inner, connection).await;
    }
    if connection.alpn() == PAIRING {
        drop(permit);
        return pairing(inner, connection).await;
    }
    let slot = slots::find(&inner, &peer).filter(|_| connection.alpn() == KNOWN);
    let Some(slot) = slot else {
        return connection.close(code::STRANGER.into(), b"");
    };
    if prove(&inner, &connection, false, false).await.is_none() {
        tracing::debug!(%peer, "couldn't show who it is, or isn't known");
        return connection.close(code::STRANGER.into(), b"");
    }
    drop(permit);
    slots::settle(&inner, &slot, connection, own, false);
}

/// Someone who may be a stranger gets exactly one stream.
async fn pairing(inner: Arc<Inner>, connection: Connection) {
    let Ok(_permit) = inner.pairings.clone().try_acquire_owned() else {
        return connection.close(code::BUSY.into(), b"");
    };
    let Some(channel) = prove(&inner, &connection, false, true).await else {
        return connection.close(code::STRANGER.into(), b"");
    };
    let peer = TransportId(*connection.remote_id().as_bytes());
    let work = async {
        if let Ok((send, recv)) = connection.accept_bi().await {
            stream(&inner, peer, &connection, None, Some(channel), send, recv).await;
        }
    };
    let _ = timeout(PAIRING_TIME, work).await;
    connection.close(code::BYE.into(), b"");
}

/// Take the streams of a connection until it ends.
pub(super) fn serve(inner: &Arc<Inner>, peer: TransportId, link: Arc<Link>) {
    {
        let (inner, link) = (inner.clone(), link.clone());
        tokio::spawn(async move {
            let permits = Arc::new(Semaphore::new(STREAMS));
            while let Ok((mut send, recv)) = link.connection.accept_bi().await {
                let Ok(permit) = permits.clone().try_acquire_owned() else {
                    // It is short enough that this doesn't wait.
                    let _ = write(&mut send, &Reply::Error(Refusal::Busy).to_json()).await;
                    continue;
                };
                let (inner, link) = (inner.clone(), link.clone());
                tokio::spawn(async move {
                    let _busy = Busy::new(&link);
                    let connection = link.connection.clone();
                    stream(&inner, peer, &connection, Some(&link), None, send, recv).await;
                    drop(permit);
                });
            }
        });
    }
    {
        let link = link.clone();
        tokio::spawn(async move {
            while let Ok(data) = link.connection.read_datagram().await {
                let Some((flow, length)) = pump::number(&data) else {
                    continue;
                };
                let to = lock(&link.flows).get(&flow).cloned();
                if let Some(to) = to {
                    let _ = to.try_send(data.slice(length..));
                }
            }
        });
    }
    let inner = inner.clone();
    tokio::spawn(async move {
        let mut last = None;
        let mut look = tokio::time::interval(Duration::from_secs(2));
        loop {
            tokio::select! {
                _ = link.connection.closed() => return,
                _ = look.tick() => {}
            }
            let Some(route) = pump::route(&link.connection) else {
                continue;
            };
            if last.is_none_or(|l| pump::is_other_route(&l, &route)) {
                last = Some(route);
                inner.tell(Event::Route { peer, route });
            }
        }
    });
}

/// Datagrams for a stream, for as long as this lives
pub(super) struct Flow<'a> {
    link: &'a Link,
    number: u64,
}

impl<'a> Flow<'a> {
    pub fn new(link: &'a Link, number: u64) -> (Self, mpsc::Receiver<bytes::Bytes>) {
        let (sender, datagrams) = mpsc::channel(DATAGRAMS);
        lock(&link.flows).insert(number, sender);
        (Self { link, number }, datagrams)
    }
}

impl Drop for Flow<'_> {
    fn drop(&mut self) {
        lock(&self.link.flows).remove(&self.number);
    }
}

pub(super) fn class_of(class: frame::Class) -> wire::Class {
    match class {
        frame::Class::Input => wire::Class::Input,
        frame::Class::Live => wire::Class::Live,
        frame::Class::Normal => wire::Class::Normal,
        frame::Class::Bulk => wire::Class::Bulk,
    }
}

pub(super) fn refusal(error: &Error) -> Refusal {
    match error {
        Error::Denied | Error::NotAllowed => Refusal::Denied,
        Error::Unknown => Refusal::Unknown,
        Error::Locked => Refusal::Locked,
        Error::Offline => Refusal::Offline,
        Error::Asleep => Refusal::Asleep,
        Error::Unanswered | Error::Unconfirmed => Refusal::Other(error.word().into()),
        _ => Refusal::Busy,
    }
}

/// In the arguments of a header: the stream is made of frames.
pub(crate) const DATAGRAMS_FLAG: &str = "datagrams";

pub(super) async fn stream(
    inner: &Arc<Inner>,
    peer: TransportId,
    connection: &Connection,
    link: Option<&Link>,
    pairing: Option<u64>,
    mut send: SendStream,
    mut recv: RecvStream,
) {
    let head = timeout(PATIENCE, read_frame(&mut recv, wire::LONGEST)).await;
    let Ok(Ok(Some(head))) = head else {
        let _ = send.reset(code::BYE.into());
        return;
    };
    let Ok(mut header) = Header::parse(&head) else {
        let _ = write(&mut send, &Reply::Error(Refusal::Unknown).to_json()).await;
        return;
    };
    let _ = send.set_priority(header.class.priority());
    let has_datagrams = header.args.remove(DATAGRAMS_FLAG) == Some(Value::Bool(true));
    let mut offer = Offer {
        stream: String::new(),
        peer: Peer::default(),
        class: class_of(header.class),
        args: Value::Object(header.args.clone()),
        datagrams: has_datagrams,
    };
    let (number, held, mut verdicts) = inner.held();
    inner.tell(Event::Asked(Asked {
        stream: number,
        peer,
        header,
        pairing,
        is_visit: connection.alpn() == NEAR,
        binding: link.map(|l| l.binding),
        is_local: pump::route(connection).is_some_and(|r| r.way == Way::Local),
        held,
    }));
    let taken = loop {
        let verdict = tokio::select! {
            verdict = verdicts.recv() => verdict,
            // Nobody waits for the answer any more.
            _ = send.stopped() => break Err(None),
        };
        match verdict {
            Some(Verdict::Asking) => {
                if write(&mut send, &Reply::Asking.to_json()).await.is_err() {
                    break Err(None);
                }
            }
            Some(Verdict::Give { service, peer }) => {
                offer.peer = peer;
                let socket = inner.door.offer(&service, offer).await;
                break socket.map(Some).map_err(|e| Some(refusal(&e)));
            }
            Some(Verdict::Pipe(expected)) => {
                break expected
                    .socket()
                    .await
                    .map(Some)
                    .map_err(|e| Some(refusal(&e)));
            }
            Some(Verdict::Talk) => break Ok(None),
            Some(Verdict::No(why)) => break Err(Some(why)),
            _ => break Err(Some(Refusal::Denied)),
        }
    };
    let why = match taken {
        Ok(socket) => {
            // Datagrams can come as soon as the other side has the answer.
            let flow = link
                .filter(|_| has_datagrams)
                .map(|l| Flow::new(l, send.id().into()));
            if write(&mut send, &Reply::Ok.to_json()).await.is_ok() {
                match socket {
                    None => talk(inner, number, &mut send, &mut recv, &mut verdicts).await,
                    Some(socket) => {
                        carry(
                            connection,
                            &mut send,
                            &mut recv,
                            flow,
                            socket,
                            &mut verdicts,
                        )
                        .await;
                    }
                }
            }
            None
        }
        Err(why) => {
            if let Some(why) = &why {
                let _ = write(&mut send, &Reply::Error(why.clone()).to_json()).await;
                let _ = send.finish();
            }
            why
        }
    };
    inner.tell(Event::Ended {
        stream: number,
        why,
    });
}

/// Connect a stream with a program until both have finished, or the one who holds it lets go.
pub(super) async fn carry(
    connection: &Connection,
    send: &mut SendStream,
    recv: &mut RecvStream,
    datagrams: Option<(Flow<'_>, mpsc::Receiver<bytes::Bytes>)>,
    socket: UnixStream,
    verdicts: &mut mpsc::UnboundedReceiver<Verdict>,
) {
    let work = async {
        match datagrams {
            Some((_guard, datagrams)) => {
                pump::frames(connection, send, recv, datagrams, socket).await
            }
            None => pump::bytes(send, recv, socket).await,
        }
    };
    let is_done = tokio::select! {
        result = work => result.is_ok(),
        () = let_go(verdicts) => false,
    };
    if !is_done {
        let _ = send.reset(code::BYE.into());
        let _ = recv.stop(code::BYE.into());
    }
}

pub(super) async fn let_go(verdicts: &mut mpsc::UnboundedReceiver<Verdict>) {
    while verdicts.recv().await.is_some() {}
}

/// A stream whose frames go to the thread that decides
pub(super) async fn talk(
    inner: &Inner,
    number: u64,
    send: &mut SendStream,
    recv: &mut RecvStream,
    verdicts: &mut mpsc::UnboundedReceiver<Verdict>,
) {
    let mut frames = Frames::new();
    loop {
        tokio::select! {
            data = frames.next(recv) => match data {
                Some(data) => inner.tell(Event::Said { stream: number, data }),
                None => break,
            },
            verdict = verdicts.recv() => match verdict {
                Some(Verdict::Frame(data)) => {
                    if write(send, &data).await.is_err() {
                        break;
                    }
                }
                Some(_) => {}
                None => break,
            },
        }
    }
    // What was said last still has to arrive.
    if send.finish().is_ok() {
        let _ = timeout(Duration::from_secs(2), send.stopped()).await;
    }
}
