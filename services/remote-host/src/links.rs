//! Streams from and to linked devices. Everything here takes place in threads, and the agent hears what came of it.

use std::io;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

use byo_kit::out::clean;
use byo_peers::{Class, Error, Incoming, Peer};
use byo_remote::peers::{Peers, is_device};
use byo_remote::screens::{CONTROL, DISPLAY, PLAY, SCREEN, is_token};
use byo_remote_frames::messages::greet;
use serde_json::json;

use crate::agent::Input;
use crate::{door, places};

/// How long to look for another device each time
const REACHING: Duration = Duration::from_secs(20);

/// How long our app may take to start
const STARTING: Duration = Duration::from_secs(30);

/// Who has opened a stream
#[derive(Debug, Clone, PartialEq)]
pub struct Linked {
    pub device: String,
    /// What people call it, and whose it is
    pub name: String,
}

impl Linked {
    fn new(peer: &Peer) -> Option<Self> {
        let name = match (peer.own, peer.person_name.as_str()) {
            (true, _) | (_, "") => peer.name.clone(),
            (_, person) => format!("{person} ({})", peer.name),
        };
        let name = clean(&name.replace('\n', " "), 60).trim().to_owned();
        is_device(&peer.device).then(|| Self {
            device: peer.device.clone(),
            name: match name.is_empty() {
                true => "Another device".to_owned(),
                false => name,
            },
        })
    }
}

/// Another device should show something of this one.
pub struct Call {
    pub device: String,
    /// What the answer is called
    pub attempt: u64,
    pub pause: Duration,
    /// It is one more screen, instead of a copy of one.
    pub is_extra: bool,
}

pub type Caller = Box<dyn Fn(Call)>;

pub fn caller(peers: Peers, inputs: Sender<Input>) -> Caller {
    Box::new(move |call| {
        let (peers, inputs) = (peers.clone(), inputs.clone());
        thread::spawn(move || {
            thread::sleep(call.pause);
            let result = reach(&peers, &call, &inputs);
            let _ = inputs.send(Input::Called(call.attempt, result));
        });
    })
}

fn reach(peers: &Peers, call: &Call, inputs: &Sender<Input>) -> Result<UnixStream, Error> {
    let mode = if call.is_extra { "extend" } else { "mirror" };
    // Someone may have to confirm this device first, or allow it there.
    let asking = || drop(inputs.send(Input::Asking(call.attempt)));
    let mut stream = peers
        .pass(&call.device, PLAY, DISPLAY, asking)?
        .class(Class::Live)
        .args(json!({ "mode": mode }))
        .wait(REACHING)
        .open_asking(asking)?;
    greet(&mut stream)?;
    Ok(stream.into_socket())
}

/// Offer both services. `byo-devices` has asked people already, as far as they want that.
pub fn serve(peers: &Peers, inputs: &Sender<Input>) {
    let screens = inputs.clone();
    peers.serve(SCREEN, &[SCREEN, CONTROL], move |incoming| {
        let is_control = match incoming.peer().feature.as_str() {
            SCREEN => false,
            CONTROL => true,
            _ => return incoming.refuse(Error::Denied),
        };
        let token = incoming.args()["token"].as_str().filter(|t| is_token(t));
        let Some(token) = token.map(str::to_owned) else {
            return incoming.refuse(Error::Unknown);
        };
        accept(incoming, |mut stream, from| {
            if is_control {
                let _ = screens.send(Input::Control(stream, from, token));
            } else if greet(&mut stream).is_ok() {
                let _ = screens.send(Input::Looks(stream, from, token));
            }
        });
    });
    let displays = inputs.clone();
    peers.serve(DISPLAY, &[PLAY], move |incoming| {
        if incoming.peer().feature != PLAY {
            return incoming.refuse(Error::Denied);
        }
        let is_extra = match incoming.args()["mode"].as_str() {
            Some("mirror") => false,
            Some("extend") => true,
            _ => return incoming.refuse(Error::Unknown),
        };
        accept(incoming, |stream, from| {
            let _ = displays.send(Input::Arrived(stream, from, is_extra));
        });
    });
}

fn accept(incoming: Incoming, then: impl FnOnce(UnixStream, Linked)) {
    let from = Linked::new(incoming.peer()).filter(|_| !incoming.has_datagrams());
    let Some(from) = from else {
        return incoming.refuse(Error::Unknown);
    };
    match incoming.accept() {
        Ok(stream) => then(stream.into_socket(), from),
        Err(e) => tracing::info!("{} is gone already: {e}", from.device),
    }
}

/// Wait for our app at `path`, and connect it with another device. `over` is called when either has ended.
pub fn hand_over(
    path: &Path,
    device: UnixStream,
    over: impl FnOnce() + Send + 'static,
) -> io::Result<()> {
    let listener = places::listen(path)?;
    listener.set_nonblocking(true)?;
    let path = path.to_owned();
    thread::spawn(move || {
        let end = Instant::now() + STARTING;
        let app = loop {
            match listener.accept() {
                Ok((app, _)) => break Some(app),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < end => {
                    thread::sleep(Duration::from_millis(50));
                }
                Err(e) => {
                    tracing::warn!("nobody shows the screen: {e}");
                    break None;
                }
            }
        };
        let _ = std::fs::remove_file(&path);
        if let Some(app) = app
            && let Err(e) = connect(&app, &device)
        {
            tracing::info!("the connection has ended: {e}");
        }
        over();
    });
    Ok(())
}

fn connect(app: &UnixStream, device: &UnixStream) -> io::Result<()> {
    app.set_nonblocking(false)?;
    let (mut from, mut to) = (device.try_clone()?, app.try_clone()?);
    let (app, device) = (app.try_clone()?, device.try_clone()?);
    let back = thread::spawn(move || {
        let _ = door::copy(&mut from, &mut to);
        // What came last is still read there.
        let _ = to.shutdown(Shutdown::Write);
    });
    let result = door::copy(&mut &app, &mut &device);
    // The app is gone, so nobody looks.
    let _ = device.shutdown(Shutdown::Both);
    let _ = back.join();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_peers::testing::own_peer;
    use std::io::{Read as _, Write as _};
    use std::sync::mpsc::channel;

    #[test]
    fn names_of_devices() {
        let own = Linked::new(&own_peer("Lap\x1btop\n")).map(|l| l.name);
        // Its ID has the same characters, so it isn't one.
        assert_eq!(own, None);
        let mut peer = own_peer("Laptop");
        assert_eq!(Linked::new(&peer).unwrap().name, "Laptop");
        (peer.own, peer.person_name) = (false, "Ben".into());
        peer.name = "Big\nPC\x1b".into();
        assert_eq!(Linked::new(&peer).unwrap().name, "Ben (Big PC)");
    }

    #[test]
    fn an_app_and_a_device_are_connected() {
        let folder = std::env::temp_dir().join(format!("byo-hand-over-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("in");
        let ((mut far, near), (sender, over)) = (UnixStream::pair().unwrap(), channel());
        hand_over(&path, near, move || sender.send(()).unwrap()).unwrap();
        far.write_all(b"abc").unwrap();
        let mut app = UnixStream::connect(&path).unwrap();
        let mut data = [0; 3];
        app.read_exact(&mut data).unwrap();
        assert_eq!(&data, b"abc");
        app.write_all(b"def").unwrap();
        far.read_exact(&mut data).unwrap();
        assert_eq!(&data, b"def");
        // Nobody else gets in.
        assert!(UnixStream::connect(&path).is_err());
        drop(app);
        assert_eq!(far.read(&mut data).unwrap(), 0);
        over.recv_timeout(Duration::from_secs(10)).unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }
}
