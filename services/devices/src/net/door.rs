//! The socket for programs on this computer, see `byo_peers::wire`. Only programs of the same person can connect, and only
//! with a token that they have got from the orchestrator, so its firewall decides who may.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use byo_peers::Error;
use byo_peers::wire::{self, Answer, Hello, Offer, Refusal};
use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Semaphore, mpsc, oneshot};
use tokio::time::timeout;

use super::{Event, From, Inner, Knock, Knocked, lock, outgoing};
use crate::folder;

/// How long programs may take for what doesn't need any people
const PATIENCE: Duration = Duration::from_secs(20);
/// How long a service has to take a stream
const TAKING: Duration = Duration::from_secs(30);
/// How many can be connected without having said what they want
const STRANGERS: usize = 64;
/// How many streams can wait for one service
const OFFERS: usize = 64;

type Waiting = oneshot::Sender<Result<UnixStream, Error>>;

struct Served {
    number: u64,
    offers: mpsc::Sender<Offer>,
}

pub(crate) struct Door {
    path: PathBuf,
    /// Who gets a socket that comes with this token
    waiting: Mutex<HashMap<String, Waiting>>,
    services: Mutex<HashMap<String, Served>>,
}

/// A program that will connect with a token
pub struct Expected {
    pub token: String,
    socket: oneshot::Receiver<Result<UnixStream, Error>>,
}

impl Expected {
    pub(super) async fn socket(self) -> Result<UnixStream, Error> {
        match timeout(TAKING, self.socket).await {
            Ok(Ok(result)) => result,
            _ => Err(Error::Busy),
        }
    }
}

impl Door {
    pub fn new(folder: &Path) -> Self {
        Self {
            path: folder.join("door"),
            waiting: Mutex::default(),
            services: Mutex::default(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn expect(&self) -> Option<Expected> {
        let token = folder::token()?;
        let (sender, socket) = oneshot::channel();
        let mut waiting = lock(&self.waiting);
        // Those that nobody waits for any more
        waiting.retain(|_, w| !w.is_closed());
        waiting.insert(token.clone(), sender);
        Some(Expected { token, socket })
    }

    /// Give a stream to whoever has the service.
    pub async fn offer(&self, service: &str, offer: Offer) -> Result<UnixStream, Error> {
        let expected = self.expect().ok_or(Error::Busy)?;
        let offer = Offer {
            stream: expected.token.clone(),
            ..offer
        };
        {
            let services = lock(&self.services);
            let served = services.get(service).ok_or(Error::Unknown)?;
            served.offers.try_send(offer).map_err(|_| Error::Busy)?;
        }
        expected.socket().await
    }

    fn take(&self, token: &str) -> Option<Waiting> {
        lock(&self.waiting).remove(token)
    }
}

/// One that is left from a crash is replaced. The lock on our files says that there is no other `byo-devices`.
pub(super) fn listen(door: &Door) -> io::Result<UnixListener> {
    let _ = std::fs::remove_file(&door.path);
    UnixListener::bind(&door.path)
}

pub(super) async fn run(inner: Arc<Inner>, listener: UnixListener) {
    let own = rustix::process::getuid().as_raw();
    let strangers = Arc::new(Semaphore::new(STRANGERS));
    loop {
        let mut socket = match listener.accept().await {
            Ok((socket, _)) => socket,
            Err(e) => {
                tracing::warn!("a program can't connect: {e}");
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
        };
        let Ok(from) = socket.peer_cred() else {
            continue;
        };
        let from = From {
            user: from.uid(),
            process: from.pid(),
        };
        if from.user != own && from.user != 0 {
            continue;
        }
        let Ok(permit) = strangers.clone().try_acquire_owned() else {
            continue;
        };
        let inner = inner.clone();
        tokio::spawn(async move {
            let hello = timeout(PATIENCE, read::<Hello>(&mut socket)).await;
            drop(permit);
            if let Ok(Ok(Some(hello))) = hello {
                hear(&inner, socket, hello, from).await;
            }
        });
    }
}

async fn hear(inner: &Arc<Inner>, mut socket: UnixStream, hello: Hello, from: From) {
    if let Some(waiting) = inner.door.take(&hello.token) {
        if waiting.is_closed() {
            let _ = write(&mut socket, &Answer::error(&Error::Lost)).await;
        } else if write(&mut socket, &Answer::ok(None)).await.is_ok() {
            let _ = waiting.send(Ok(socket));
        }
        return;
    }
    let (sender, mut answers) = mpsc::unbounded_channel();
    inner.tell(Event::Knock(Knock {
        hello,
        from,
        answer: sender,
    }));
    while let Some(answer) = answers.recv().await {
        match answer {
            Knocked::Asking => {
                if write(&mut socket, &Answer::asking()).await.is_err() {
                    return;
                }
            }
            Knocked::No(error) => {
                let _ = write(&mut socket, &Answer::error(&error)).await;
                return;
            }
            Knocked::Open(open) => return outgoing::open(inner, socket, *open).await,
            Knocked::Serve(service) => return serve(inner, socket, service).await,
            Knocked::Done => {
                let _ = write(&mut socket, &Answer::ok(None)).await;
                return;
            }
            Knocked::Said { text, error } => {
                let answer = Answer {
                    ok: error.is_none(),
                    error,
                    text: Some(text),
                    ..Answer::default()
                };
                let _ = write(&mut socket, &answer).await;
                return;
            }
        }
    }
    // Without an answer, there is no reason to let anyone in.
    let _ = write(&mut socket, &Answer::error(&Error::NotAllowed)).await;
}

/// Tell a program about each stream of its service for as long as it is connected.
async fn serve(inner: &Arc<Inner>, mut socket: UnixStream, service: String) {
    if write(&mut socket, &Answer::ok(None)).await.is_err() {
        return;
    }
    let number = inner.number();
    let (offers, mut offered) = mpsc::channel(OFFERS);
    // This ends the one before.
    lock(&inner.door.services).insert(service.clone(), Served { number, offers });
    inner.tell(Event::Serving {
        service: service.clone(),
        is_there: true,
    });
    let (mut from, mut to) = socket.into_split();
    let refusals = async {
        while let Ok(Some(refusal)) = read::<Refusal>(&mut from).await {
            if let Some(waiting) = inner.door.take(&refusal.refuse) {
                let _ = waiting.send(Err(Error::of(&refusal.error)));
            }
        }
    };
    let offers = async {
        while let Some(offer) = offered.recv().await {
            let Ok(data) = wire::encode(&offer) else {
                continue;
            };
            let written = timeout(PATIENCE, to.write_all(&data)).await;
            if !matches!(written, Ok(Ok(()))) {
                break;
            }
        }
    };
    tokio::select! {
        () = refusals => {}
        () = offers => {}
    }
    let is_last = {
        let mut services = lock(&inner.door.services);
        let is_ours = services.get(&service).is_some_and(|s| s.number == number);
        if is_ours {
            services.remove(&service);
        }
        is_ours
    };
    if is_last {
        inner.tell(Event::Serving {
            service,
            is_there: false,
        });
    }
}

pub(super) async fn write(socket: &mut UnixStream, answer: &Answer) -> io::Result<()> {
    let data = wire::encode(answer)?;
    match timeout(PATIENCE, socket.write_all(&data)).await {
        Ok(result) => result,
        Err(_) => Err(io::ErrorKind::TimedOut.into()),
    }
}

async fn read<T: DeserializeOwned>(from: &mut (impl AsyncRead + Unpin)) -> io::Result<Option<T>> {
    let Some(data) = read_frame(from, wire::LONGEST).await? else {
        return Ok(None);
    };
    Ok(Some(serde_json::from_slice(&data)?))
}

/// The data of one frame. `None` if it ends before that.
pub(super) async fn read_frame(
    from: &mut (impl AsyncRead + Unpin),
    longest: usize,
) -> io::Result<Option<Vec<u8>>> {
    let mut length = [0; 4];
    match from.read_exact(&mut length).await {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let length = u32::from_be_bytes(length) as usize;
    if length > longest {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // It grows with what really comes, whatever the length says.
    let mut data = Vec::new();
    from.take(length as u64).read_to_end(&mut data).await?;
    match data.len() == length {
        true => Ok(Some(data)),
        false => Err(io::ErrorKind::UnexpectedEof.into()),
    }
}
