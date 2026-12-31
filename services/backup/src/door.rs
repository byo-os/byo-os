//! The socket that restic uses for a store on another device. Each of its connections gets a stream to there. If the network is
//! gone for a while, restic only notices that an answer takes long.

use std::io::{self, Read as _, Write as _};
use std::net::Shutdown;
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use std::{fs, thread};

use byo_kit::folders;
use byo_peers::Backoff;

use crate::engine::Stop;
use crate::link::Error;

/// How long to try for one connection. restic tries again after 5 minutes without news by itself.
const PATIENCE: Duration = Duration::from_secs(240);

/// restic has only a few.
const MOST: usize = 16;

/// Opens a stream to the store. It can take long.
pub type Dial = Arc<dyn Fn() -> Result<UnixStream, Error> + Send + Sync>;

/// Our folder for sockets, which can't have long paths. Nobody else can look into it.
pub fn folder() -> io::Result<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let runtime = runtime.filter(|r| r.is_absolute() && r.is_dir());
    let user = rustix::process::getuid().as_raw();
    let all = match runtime {
        Some(runtime) => runtime.join("byo-backup"),
        None => PathBuf::from(format!("/tmp/byo-backup-{user}")),
    };
    folders::keep_private(&all)?;
    let about = fs::symlink_metadata(&all)?;
    if !about.is_dir() || about.uid() != user || about.mode() & 0o077 != 0 {
        return Err(io::Error::other(
            "the folder for sockets belongs to someone else",
        ));
    }
    // What those that have crashed left there
    for entry in all.read_dir()?.flatten() {
        let id = entry.file_name().to_str().and_then(|n| n.parse().ok());
        let id = id.and_then(rustix::process::Pid::from_raw);
        let is_gone = id.is_none_or(|id| {
            rustix::process::test_kill_process(id) == Err(rustix::io::Errno::SRCH)
        });
        if is_gone {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    let own = all.join(std::process::id().to_string());
    folders::keep_private(&own)?;
    Ok(own)
}

/// How much may be sent. It fills up again with time.
#[derive(Debug)]
struct Bucket {
    level: f64,
    at: Instant,
}

impl Bucket {
    /// Take so many bytes out. Returns how long to wait before sending them.
    fn take(&mut self, bytes: usize, rate: u64, now: Instant) -> Duration {
        if rate == 0 {
            self.level = 0.0;
            self.at = now;
            return Duration::ZERO;
        }
        let rate = rate as f64;
        let passed = now.saturating_duration_since(self.at).as_secs_f64();
        self.at = now;
        // At most what a quarter of a second allows, so that others hardly notice
        self.level = (self.level + passed * rate).min(rate / 4.0) - bytes as f64;
        Duration::from_secs_f64((-self.level / rate).max(0.0))
    }
}

/// How fast all of our streams together may send
#[derive(Clone)]
pub struct Limit(Arc<(AtomicU64, Mutex<Bucket>)>);

impl Default for Limit {
    fn default() -> Self {
        let bucket = Bucket {
            level: 0.0,
            at: Instant::now(),
        };
        Self(Arc::new((AtomicU64::new(0), Mutex::new(bucket))))
    }
}

impl Limit {
    /// In bytes per second, or 0 for any. It counts at once, also for what is being sent.
    pub fn set(&self, rate: u64) {
        self.0.0.store(rate, Ordering::Relaxed);
    }

    fn wait(&self, bytes: usize) {
        let rate = self.0.0.load(Ordering::Relaxed);
        let mut bucket = self.0.1.lock().unwrap_or_else(PoisonError::into_inner);
        let pause = bucket.take(bytes, rate, Instant::now());
        drop(bucket);
        // It may be changed meanwhile.
        thread::sleep(pause.min(Duration::from_secs(5)));
    }

    /// So that a slow one is slow all the time, and not only on average
    fn chunk(&self) -> usize {
        match self.0.0.load(Ordering::Relaxed) {
            0 => 64 * 1024,
            rate => (rate / 10).clamp(512, 64 * 1024) as usize,
        }
    }
}

struct Inner {
    dial: Dial,
    limit: Limit,
    /// Ends the restic that uses it.
    stop: Stop,
    is_closed: AtomicBool,
    /// Why there is no stream right now
    trouble: Mutex<Option<Error>>,
    count: AtomicUsize,
}

impl Inner {
    fn trouble(&self) -> MutexGuard<'_, Option<Error>> {
        self.trouble.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_over(&self) -> bool {
        self.is_closed.load(Ordering::Relaxed) || self.stop.load(Ordering::Relaxed)
    }

    fn dial(&self) -> Option<UnixStream> {
        let start = Instant::now();
        let mut backoff = Backoff::new();
        while !self.is_over() && start.elapsed() < PATIENCE {
            let pause = Instant::now() + backoff.ended(Duration::ZERO);
            while Instant::now() < pause && !self.is_over() {
                thread::sleep(Duration::from_millis(50));
            }
            match (self.dial)() {
                Ok(stream) => {
                    *self.trouble() = None;
                    return Some(stream);
                }
                Err(e) => {
                    let is_final = !e.can_pass();
                    *self.trouble() = Some(e);
                    if is_final {
                        // restic would go on trying for a quarter of an hour.
                        self.stop.store(true, Ordering::Relaxed);
                        return None;
                    }
                }
            }
        }
        None
    }

    fn connect(&self, own: &UnixStream) -> io::Result<()> {
        let Some(far) = self.dial() else {
            return Ok(());
        };
        let (mut own_reads, mut far_writes) = (own.try_clone()?, far.try_clone()?);
        thread::scope(|scope| {
            scope.spawn(move || {
                let mut buffer = vec![0; 64 * 1024];
                loop {
                    let chunk = self.limit.chunk();
                    match own_reads.read(&mut buffer[..chunk]) {
                        Ok(0) | Err(_) => break,
                        Ok(count) => {
                            self.limit.wait(count);
                            if far_writes.write_all(&buffer[..count]).is_err() {
                                break;
                            }
                        }
                    }
                }
                let _ = far_writes.shutdown(Shutdown::Write);
            });
            let _ = io::copy(&mut &far, &mut &*own);
            // The store never ends a connection by itself, so it is lost. restic then asks again with a new one.
            let _ = own.shutdown(Shutdown::Both);
            let _ = far.shutdown(Shutdown::Both);
        });
        Ok(())
    }
}

/// It is there for one run of restic.
pub struct Door {
    path: PathBuf,
    inner: Arc<Inner>,
}

impl Door {
    pub fn open(folder: &Path, dial: Dial, limit: Limit, stop: Stop) -> io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = folder.join(format!("{}.sock", NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        let inner = Arc::new(Inner {
            dial,
            limit,
            stop,
            is_closed: AtomicBool::new(false),
            trouble: Mutex::default(),
            count: AtomicUsize::new(0),
        });
        let heard = inner.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                if heard.is_closed.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(stream) = stream else {
                    thread::sleep(Duration::from_millis(100));
                    continue;
                };
                if heard.count.fetch_add(1, Ordering::Relaxed) >= MOST {
                    heard.count.fetch_sub(1, Ordering::Relaxed);
                    continue;
                }
                let inner = heard.clone();
                thread::spawn(move || {
                    if let Err(e) = inner.connect(&stream) {
                        tracing::debug!("a connection of restic has ended: {e}");
                    }
                    inner.count.fetch_sub(1, Ordering::Relaxed);
                });
            }
        });
        Ok(Self { path, inner })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What is wrong with the way to the store, if anything is
    pub fn trouble(&self) -> Option<Error> {
        self.inner.trouble().clone()
    }

    /// The same for another thread
    pub fn watch(&self) -> impl Fn() -> Option<Error> + Send + 'static {
        let inner = self.inner.clone();
        move || inner.trouble().clone()
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.inner.is_closed.store(true, Ordering::Relaxed);
        // It waits for the next one.
        let _ = UnixStream::connect(&self.path);
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::unstoppable;

    #[test]
    fn slower_and_faster() {
        let start = Instant::now();
        let mut bucket = Bucket {
            level: 0.0,
            at: start,
        };
        assert_eq!(bucket.take(1 << 30, 0, start), Duration::ZERO);
        assert_eq!(bucket.take(500, 1000, start), Duration::from_millis(500));
        let later = start + Duration::from_millis(500);
        assert_eq!(bucket.take(1000, 1000, later), Duration::from_secs(1));
        // A long break doesn't allow a flood.
        let later = start + Duration::from_secs(1000);
        assert_eq!(bucket.take(250, 1000, later), Duration::ZERO);
        assert_eq!(bucket.take(100, 1000, later), Duration::from_millis(100));
        // The clock can't go back, but threads can be late.
        assert!(bucket.take(0, 1000, start) <= Duration::from_millis(100));
    }

    /// A store that says what it has heard
    fn echo() -> UnixStream {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        thread::spawn(move || {
            let mut reader = theirs.try_clone().unwrap();
            let _ = io::copy(&mut reader, &mut theirs);
        });
        ours
    }

    fn say(door: &Door, text: &[u8]) -> Vec<u8> {
        let mut stream = UnixStream::connect(door.path()).unwrap();
        // The echo can fill a small socket buffer before the request is sent.
        let mut answer = Vec::new();
        thread::scope(|scope| {
            let mut writer = stream.try_clone().unwrap();
            scope.spawn(move || {
                writer.write_all(text).unwrap();
                writer.shutdown(Shutdown::Write).unwrap();
            });
            let _ = stream.read_to_end(&mut answer);
        });
        answer
    }

    #[test]
    fn through_a_door() {
        let folder = crate::testing::Folder::new("door");
        let tries = Arc::new(AtomicUsize::new(0));
        let count = tries.clone();
        // It is offline for a moment.
        let dial: Dial = Arc::new(move || match count.fetch_add(1, Ordering::Relaxed) {
            0 | 1 => Err(Error::Offline),
            _ => Ok(echo()),
        });
        let door = Door::open(folder.path(), dial, Limit::default(), unstoppable()).unwrap();
        let text = vec![7; 300_000];
        assert_eq!(say(&door, &text), text);
        assert_eq!(door.trouble(), None);
        assert_eq!(tries.load(Ordering::Relaxed), 3);
        let path = door.path().to_owned();
        drop(door);
        assert!(!path.exists());
    }

    #[test]
    fn a_no_is_a_no() {
        let folder = crate::testing::Folder::new("door-no");
        let stop = unstoppable();
        let dial: Dial = Arc::new(|| Err(Error::Denied));
        let door = Door::open(folder.path(), dial, Limit::default(), stop.clone()).unwrap();
        assert!(say(&door, b"abc").is_empty());
        assert_eq!(door.trouble(), Some(Error::Denied));
        assert!(stop.load(Ordering::Relaxed));
    }
}
