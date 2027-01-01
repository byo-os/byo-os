//! What an engine for containers can do, whichever it is. All of it can take long, so it is only used in threads of its own.

use std::collections::HashMap;
use std::fmt;
use std::io::{self, Read};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use byo::pty::Size;

use crate::form::New;
use crate::model::{Container, Details, Image, Info, Network, Sample, Sizes, Volume};
use byo_kit::tr;

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// It doesn't run.
    Gone,
    /// This person may not use it.
    Forbidden,
    /// It says no, or something else is wrong.
    Refused(String),
    /// It was stopped by someone.
    Stopped,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(why: impl Into<String>) -> Self {
        Self::Refused(why.into())
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => Self::Gone,
            io::ErrorKind::PermissionDenied => Self::Forbidden,
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
                Self::new(tr!("The engine isn’t responding."))
            }
            _ => Self::new(tr!(
                "The connection to the engine was lost: {error}",
                error = e
            )),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gone => f.write_str(tr!("The engine isn’t running.")),
            Self::Forbidden => f.write_str(tr!("You don’t have permission to use the engine.")),
            Self::Refused(why) => write!(f, "{why}"),
            Self::Stopped => f.write_str(tr!("Stopped")),
        }
    }
}

/// What not every engine has
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Can {
    pub pause: bool,
    pub compose: bool,
    /// Restart containers by itself
    pub restart_policy: bool,
    /// Show when lines were written
    pub times: bool,
    /// Volumes without a name can go together with their container.
    pub anonymous: bool,
}

impl Can {
    pub const NOTHING: Self = Self {
        pause: false,
        compose: false,
        restart_policy: false,
        times: false,
        anonymous: false,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Start,
    Stop,
    Restart,
    Pause,
    Resume,
    /// Without waiting for it to end
    Kill,
    Delete {
        with_volumes: bool,
    },
}

/// Something that takes long, and that someone may want to stop
#[derive(Clone, Default)]
pub struct Stop(Arc<Mutex<Stopping>>);

#[derive(Default)]
struct Stopping {
    is_over: bool,
    how: Option<Box<dyn FnOnce() + Send>>,
}

impl Stop {
    /// What ends it. If someone wanted that already, it happens at once.
    pub fn with(&self, how: impl FnOnce() + Send + 'static) {
        let mut own = self.0.lock().expect("nobody panics with it");
        if own.is_over {
            drop(own);
            how();
        } else {
            own.how = Some(Box::new(how));
        }
    }

    pub fn stop(&self) {
        let how = {
            let mut own = self.0.lock().expect("nobody panics with it");
            own.is_over = true;
            own.how.take()
        };
        if let Some(how) = how {
            how();
        }
    }

    pub fn is_over(&self) -> bool {
        self.0.lock().expect("nobody panics with it").is_over
    }
}

/// How much was read that nobody has shown yet. Whoever reads waits if it is too much.
#[derive(Clone, Default)]
pub struct Flow(Arc<(Mutex<usize>, Condvar)>);

impl Flow {
    const MOST: usize = 512 * 1024;

    pub fn wait_and_add(&self, count: usize) {
        let (used, changed) = &*self.0;
        let used = used.lock().expect("nobody panics with it");
        let mut used = changed
            .wait_while(used, |used| *used >= Self::MOST)
            .expect("nobody panics with it");
        *used += count;
    }

    pub fn shown(&self, count: usize) {
        let (used, changed) = &*self.0;
        let mut used = used.lock().expect("nobody panics with it");
        *used = used.saturating_sub(count);
        changed.notify_all();
    }

    /// Nobody waits any more.
    pub fn end(&self) {
        self.shown(usize::MAX);
    }
}

/// What comes from a terminal in a container
#[derive(Debug, PartialEq)]
pub enum Output {
    Data(Vec<u8>),
    /// Why, if it wasn't because someone has left it
    Ended(Option<String>),
}

/// Returns whether anyone still wants it.
pub type Tell = Box<dyn Fn(Output) -> bool + Send + Sync>;

/// A program in a container, with a terminal. It ends when this is dropped.
pub trait Shell: Send {
    fn write(&self, data: Vec<u8>);
    fn resize(&self, size: Size);
    /// So much of its output can be seen now.
    fn shown(&self, count: usize);
}

/// How far a download is, in bytes. `all` is 0 if nobody knows.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Progress {
    pub done: u64,
    pub all: u64,
}

pub trait Backend: Send + Sync {
    fn can(&self) -> Can;
    fn info(&self) -> Result<Info>;
    fn containers(&self) -> Result<Vec<Container>>;
    fn images(&self) -> Result<Vec<Image>>;
    fn volumes(&self) -> Result<Vec<Volume>>;
    fn networks(&self) -> Result<Vec<Network>>;
    /// How large everything is, which can take a minute
    fn sizes(&self) -> Result<Sizes>;
    fn details(&self, id: &str) -> Result<Details>;
    /// What those with these IDs use now. Some may be missing.
    fn samples(&self, ids: &[String]) -> HashMap<String, Sample>;

    fn change(&self, id: &str, change: Change) -> Result<()>;
    /// By its ID, with all of its names
    fn delete_image(&self, image: &Image) -> Result<()>;
    fn create_volume(&self, name: &str) -> Result<()>;
    fn delete_volume(&self, name: &str) -> Result<()>;
    fn create_network(&self, name: &str) -> Result<()>;
    fn delete_network(&self, id: &str) -> Result<()>;
    fn delete_cache(&self) -> Result<()>;

    /// Create a container and start it. If that doesn't work, nothing of it is left.
    fn run(&self, new: &New) -> Result<()>;
    /// The ports that an image says it has something at, such as `80/tcp`
    fn exposed(&self, image: &str) -> Vec<String>;
    fn pull(&self, name: &str, tell: &mut dyn FnMut(Progress), stop: &Stop) -> Result<()>;
    /// The last `lines` and all that come after them, as they were written
    fn logs(
        &self,
        id: &str,
        lines: usize,
        with_times: bool,
        stop: &Stop,
    ) -> Result<Box<dyn Read + Send>>;
    fn shell(&self, id: &str, size: Size, tell: Tell) -> Result<Box<dyn Shell>>;

    /// What programs for Docker need to know to find it, as `DOCKER_HOST`
    fn docker_host(&self) -> Option<String> {
        None
    }
}

/// What starts in every container that has any shell at all
pub const SHELL: [&str; 3] = [
    "/bin/sh",
    "-c",
    "if command -v bash >/dev/null 2>&1; then exec bash; else exec sh; fi",
];

/// Stopping a container gives its programs ten seconds, and there can be several.
pub const PATIENCE: Duration = Duration::from_secs(90);

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn stopping() {
        let count = Arc::new(AtomicUsize::new(0));
        let add = || {
            let count = count.clone();
            move || {
                count.fetch_add(1, Ordering::SeqCst);
            }
        };
        let stop = Stop::default();
        stop.with(add());
        stop.clone().stop();
        stop.stop();
        assert_eq!(count.load(Ordering::SeqCst), 1);
        // It was too late.
        stop.with(add());
        assert_eq!(count.load(Ordering::SeqCst), 2);
        assert!(stop.is_over());
    }

    #[test]
    fn whoever_reads_too_fast_waits() {
        let flow = Flow::default();
        flow.wait_and_add(Flow::MOST);
        let other = flow.clone();
        let thread = std::thread::spawn(move || other.wait_and_add(1));
        flow.shown(Flow::MOST);
        thread.join().unwrap();
    }
}
