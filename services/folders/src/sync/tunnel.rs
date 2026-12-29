//! Syncthing only connects to this computer. What it sends there goes to the other device over a stream of `byo-devices`, and
//! there to the Syncthing of that one.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use byo_transfer::door::{self, Dial, What, lock};

use super::{First, Which};

/// How many connections one device can have. Syncthing uses up to three.
const MOST: usize = 12;

struct Cable {
    number: u64,
    device: String,
    which: Which,
    stream: UnixStream,
}

/// All connections that there are now
#[derive(Default)]
pub struct Cables {
    all: Mutex<Vec<Cable>>,
    next: AtomicU64,
}

impl Cables {
    /// End all that shouldn't be there any more. Syncthing would wait for minutes otherwise.
    pub fn cut(&self, is_wrong: impl Fn(&str, Which) -> bool) {
        for cable in lock(&self.all).iter() {
            if is_wrong(&cable.device, cable.which) {
                let _ = cable.stream.shutdown(Shutdown::Both);
            }
        }
    }

    pub fn has(&self, device: &str, which: Which) -> bool {
        let all = lock(&self.all);
        all.iter().any(|c| c.device == device && c.which == which)
    }

    /// Carry everything in both directions until one side ends. `budget` is how many bytes may still come from the other
    /// device.
    pub fn join(
        &self,
        (device, which): (&str, Which),
        stream: UnixStream,
        local: TcpStream,
        budget: Option<Arc<AtomicU64>>,
    ) -> io::Result<()> {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        {
            let mut all = lock(&self.all);
            if all.iter().filter(|c| c.device == device).count() >= MOST {
                return Err(io::Error::other("there are too many connections"));
            }
            all.push(Cable {
                number,
                device: device.to_owned(),
                which,
                stream: stream.try_clone()?,
            });
        }
        let result = carry(&stream, &local, budget);
        lock(&self.all).retain(|c| c.number != number);
        result
    }
}

fn carry(stream: &UnixStream, local: &TcpStream, budget: Option<Arc<AtomicU64>>) -> io::Result<()> {
    let _ = local.set_nodelay(true);
    let (from, to) = (local.try_clone()?, stream.try_clone()?);
    let (mut back, mut there) = (stream.try_clone()?, local.try_clone()?);
    thread::scope(|scope| {
        scope.spawn(move || copy(from, to, None));
        copy(&mut back, &mut there, budget.as_deref());
        let _ = stream.shutdown(Shutdown::Both);
        let _ = local.shutdown(Shutdown::Both);
    });
    Ok(())
}

trait End {
    fn end(&self);
}

impl End for UnixStream {
    fn end(&self) {
        let _ = self.shutdown(Shutdown::Both);
    }
}

impl End for TcpStream {
    fn end(&self) {
        let _ = self.shutdown(Shutdown::Both);
    }
}

impl<T: End> End for &mut T {
    fn end(&self) {
        (**self).end();
    }
}

fn copy(mut from: impl Read + End, mut to: impl Write + End, budget: Option<&AtomicU64>) {
    let mut part = vec![0; 64 * 1024];
    while let Ok(count @ 1..) = from.read(&mut part) {
        if let Some(budget) = budget {
            let take = |left: u64| left.checked_sub(count as u64);
            let order = Ordering::SeqCst;
            if budget.try_update(order, order, take).is_err() {
                // Whoever sends more than was agreed on doesn't get to send anything.
                budget.store(0, order);
                break;
            }
        }
        if to.write_all(&part[..count]).is_err() {
            break;
        }
    }
    from.end();
    to.end();
}

/// A port on this computer that leads to another device
pub struct Door {
    pub port: u16,
    is_over: Arc<AtomicBool>,
}

impl Door {
    pub fn open(
        dial: Arc<dyn Dial>,
        cables: Arc<Cables>,
        device: String,
        which: Which,
        what: What,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let is_over = Arc::new(AtomicBool::new(false));
        let over = is_over.clone();
        thread::spawn(move || {
            for local in listener.incoming() {
                if over.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(local) = local else {
                    thread::sleep(Duration::from_millis(100));
                    continue;
                };
                let (dial, cables, device) = (dial.clone(), cables.clone(), device.clone());
                // Who connects doesn't matter: only the right Syncthing has the key that the other one expects.
                thread::spawn(move || {
                    // If the device isn't there, the connection ends at once, and Syncthing tries again later.
                    let result = dial.open(&device, what).map_err(io::Error::from);
                    let result = result.and_then(|mut stream| {
                        door::write(&mut stream, &First::Tunnel(which))?;
                        cables.join((&device, which), stream, local, None)
                    });
                    if let Err(e) = result {
                        tracing::debug!("no connection for Syncthing to {device}: {e}");
                    }
                });
            }
        });
        Ok(Self { port, is_over })
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::SeqCst);
        // It only looks when someone comes.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

/// The other end: lead a stream to our own Syncthing.
pub fn receive(
    cables: &Cables,
    who: (&str, Which),
    stream: UnixStream,
    port: u16,
    budget: Option<Arc<AtomicU64>>,
) -> io::Result<()> {
    let local = TcpStream::connect(("127.0.0.1", port))?;
    cables.join(who, stream, local, budget)
}

#[cfg(test)]
mod tests {
    use byo_transfer::door::Error;

    use super::*;

    /// The other device: an echo behind a port
    struct Echo {
        port: u16,
        cables: Arc<Cables>,
        budget: Arc<AtomicU64>,
    }

    impl Dial for Echo {
        fn open(&self, _: &str, _: What) -> Result<UnixStream, Error> {
            let (ours, mut theirs) = UnixStream::pair()?;
            let (port, cables, budget) = (self.port, self.cables.clone(), self.budget.clone());
            thread::spawn(move || {
                let first: First = door::read(&mut theirs).unwrap();
                assert_eq!(first, First::Tunnel(Which::Own));
                let _ = receive(&cables, ("a", Which::Own), theirs, port, Some(budget));
            });
            Ok(ours)
        }
    }

    #[test]
    fn there_and_back() {
        let echo = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = echo.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in echo.incoming().flatten() {
                thread::spawn(move || {
                    let mut to = stream.try_clone().unwrap();
                    let _ = io::copy(&mut &stream, &mut to);
                });
            }
        });
        let there = Arc::new(Cables::default());
        let budget = Arc::new(AtomicU64::new(300_000));
        let dial = Arc::new(Echo {
            port,
            cables: there.clone(),
            budget: budget.clone(),
        });
        let here = Arc::new(Cables::default());
        let door = Door::open(dial, here.clone(), "a".into(), Which::Own, What::Sync).unwrap();
        let connect = || {
            let stream = TcpStream::connect(("127.0.0.1", door.port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            stream
        };
        let mut one = connect();
        one.write_all(&[7; 100_000]).unwrap();
        let mut back = vec![0; 100_000];
        one.read_exact(&mut back).unwrap();
        assert!(back.iter().all(|b| *b == 7));
        // Cut on one side, it ends on the other.
        here.cut(|device, _| device == "b");
        one.write_all(b"x").unwrap();
        one.read_exact(&mut back[..1]).unwrap();
        here.cut(|device, _| device == "a");
        assert!(matches!(one.read(&mut back), Ok(0) | Err(_)));
        // More than what was agreed on
        let mut two = connect();
        let mut sent = 0;
        while two.write_all(&[1; 10_000]).is_ok() && sent < 100 {
            sent += 1;
            thread::sleep(Duration::from_millis(2));
        }
        assert!(sent < 100);
        assert_eq!(budget.load(Ordering::SeqCst), 0);
    }
}
