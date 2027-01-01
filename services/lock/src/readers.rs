//! What tells by itself that someone is there, such as a fingerprint reader. Each runs on a thread of its own.

use crate::ways::{Key, Looks, Way};

/// What one of them says
#[derive(Debug, Clone, PartialEq)]
pub enum Read {
    /// It waits for someone now.
    Waits,
    /// The camera with this name is being turned on. It is off after any of those that end it.
    Camera(String),
    /// What to do, for people, such as to move a finger
    Hint(String),
    Right,
    Wrong,
    /// It doesn't look any longer, as nobody was there.
    Nobody,
    /// It doesn't work, or isn't there. Why, for people
    Ended(String),
    // Only while it is set up
    /// So much of 100 is done.
    Step(u8),
    /// The security key wants its own PIN. Whether that was wrong
    NeedsPin(bool),
    Fingers,
    Key(Key),
    Face(Looks),
}

/// It stops reading once this is dropped.
pub struct Reader(Option<Box<dyn FnOnce() + Send>>);

impl Reader {
    pub fn new(stop: impl FnOnce() + Send + 'static) -> Self {
        Self(Some(Box::new(stop)))
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(stop) = self.0.take() {
            stop();
        }
    }
}

/// Who hears what is read
pub type Tell = Box<dyn Fn(Read) + Send + Sync>;

/// Something to start
pub enum Task {
    Verify(Way, crate::ways::Ways),
    /// Show one more finger to the reader, by its name for fprintd.
    AddFinger(String),
    /// Make a new security key known, which isn't one of these, with its PIN.
    AddKey(Vec<Key>, Option<crate::talk::Secret>),
    LearnFace,
}

impl std::fmt::Debug for Task {
    /// Without what is secret
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Verify(way, _) => write!(f, "Verify {way:?}"),
            Self::AddFinger(name) => write!(f, "AddFinger {name}"),
            Self::AddKey(keys, pin) => {
                let has_pin = pin.is_some();
                write!(f, "AddKey {} {has_pin}", keys.len())
            }
            Self::LearnFace => write!(f, "LearnFace"),
        }
    }
}

pub fn start(task: Task, user: &str, tell: Tell) -> Option<Reader> {
    match task {
        Task::Verify(Way::Fingerprint, _) => Some(crate::fingers::start(
            user,
            crate::fingers::Want::Verify,
            tell,
        )),
        Task::Verify(Way::Key, ways) => crate::tokens::wait(ways.keys, tell),
        Task::Verify(Way::Face, ways) => Some(crate::face::look(ways.face?, tell)),
        Task::Verify(..) => None,
        Task::AddFinger(finger) => Some(crate::fingers::start(
            user,
            crate::fingers::Want::Add(finger),
            tell,
        )),
        Task::AddKey(known, pin) => crate::tokens::add(known, pin, tell),
        Task::LearnFace => Some(crate::face::learn(tell)),
    }
}
