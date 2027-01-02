//! What takes a while, such as asking servers and reading pictures, on a few threads of its own. What comes out of it is told to
//! the main loop.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};

use byo_feeds::{Answer, Found, Problem};
use byo_kit::icons::{self, Picture};

use crate::book::Hit;
use crate::catalog;
use crate::epub;
use crate::library::Entry;

const THREADS: usize = 4;

/// Pictures are made smaller than that, so that they don't take too much memory. That is enough for a sharp display.
const LARGEST_PICTURE: u32 = 1600;

pub enum Done {
    /// What a server said about a feed, by its ID
    Feed(String, Result<Answer, Problem>),
    /// What is at an address that someone wants to add
    Found(u64, Result<Found, Problem>),
    /// The icon of a feed, as a file
    Icon(String, Option<Vec<u8>>),
    /// The whole text of an article, by the IDs of the feed and the article, as HTML
    Full(String, String, Result<String, Problem>),
    /// A picture and how large it is really
    Picture(String, Option<(Picture, (u32, u32))>),
    /// All books in the folder
    Books(Vec<Entry>),
    /// A file that someone has opened
    Book(u64, Result<crate::book::Opened, epub::Trouble>),
    /// What a website with free books has found, by the number of the search
    FreeBooks(u64, Result<Vec<catalog::Hit>, catalog::Problem>),
    /// One of these, and where it is now
    FreeBook(catalog::Hit, Result<PathBuf, catalog::Problem>),
    /// Where a text is in a book, by the number of the search
    Search(u64, Vec<Hit>),
}

type Job = Box<dyn FnOnce() -> Done + Send>;

/// Who does it. Tests keep the jobs instead.
pub trait Workers {
    fn add(&self, job: Job);
}

pub struct Threads(mpsc::Sender<Job>);

impl Threads {
    pub fn new(tell: impl Fn(Done) + Send + Clone + 'static) -> Self {
        let (sender, jobs) = mpsc::channel::<Job>();
        let jobs = Arc::new(Mutex::new(jobs));
        for _ in 0..THREADS {
            let (jobs, tell) = (jobs.clone(), tell.clone());
            std::thread::spawn(move || {
                loop {
                    let job = jobs.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok(job) = job else { break };
                    // Files of others can have anything in them, and one that breaks something shouldn't end all of it.
                    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)) {
                        Ok(done) => tell(done),
                        Err(_) => tracing::error!("something couldn't be read"),
                    }
                }
            });
        }
        Self(sender)
    }
}

impl Workers for Threads {
    fn add(&self, job: Job) {
        // They only end with the program.
        let _ = self.0.send(job);
    }
}

/// Read a picture from a file of a book or a server.
pub fn decode(data: &[u8], most: u32) -> Option<(Picture, (u32, u32))> {
    let size = icons::dimensions(data)?;
    // Some are small as a file, and fill all of the memory.
    if u64::from(size.0) * u64::from(size.1) > 100_000_000 || size.0 == 0 || size.1 == 0 {
        return None;
    }
    let picture = icons::decode(
        data,
        most.min(LARGEST_PICTURE).min(size.0.max(size.1).max(64)),
    )?;
    Some((picture, size))
}
