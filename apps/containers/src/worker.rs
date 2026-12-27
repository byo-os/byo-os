//! Looks again and again at what an engine has, in a thread of its own.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use crate::Page;
use crate::backend::{Backend, Error, Result};
use crate::model::{Container, Details, Image, Info, Network, Sample, Usage, Volume};

/// How often it looks at containers
const PAUSE: Duration = Duration::from_secs(2);

/// Everything else changes less often: every so many times.
const RARELY: u32 = 5;

pub enum Ask {
    /// The one to look at, and a number that comes back with all news about it
    Engine(u64, Option<Arc<dyn Backend>>),
    Page(Page),
    /// The container that someone looks at
    Open(Option<String>),
    /// Something has changed.
    Again,
}

pub struct Polled {
    pub generation: u64,
    pub what: What,
}

#[derive(Debug)]
pub enum What {
    Containers(Result<Vec<Container>>),
    Info(Info),
    Images(Vec<Image>),
    Volumes(Vec<Volume>),
    Networks(Vec<Network>),
    /// By name
    VolumeSizes(HashMap<String, u64>),
    Usage(HashMap<String, Usage>),
    Details(Box<Details>),
}

struct Worker<F> {
    say: F,
    generation: u64,
    backend: Option<Arc<dyn Backend>>,
    page: Page,
    open: Option<String>,
    samples: HashMap<String, Sample>,
    /// How large volumes are is being measured.
    is_measuring: Arc<AtomicBool>,
}

/// Until nobody asks any more
pub fn run(asks: &Receiver<Ask>, say: impl Fn(Polled) + Clone + Send + 'static) {
    let mut worker = Worker {
        say,
        generation: 0,
        backend: None,
        page: Page::Containers,
        open: None,
        samples: HashMap::new(),
        is_measuring: Arc::default(),
    };
    let mut count = 0;
    loop {
        let first = match worker.backend {
            Some(_) => asks.recv_timeout(PAUSE),
            None => asks.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let first = match first {
            Ok(ask) => Some(ask),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let is_asked = first.is_some();
        for ask in first.into_iter().chain(asks.try_iter()) {
            worker.hear(ask);
        }
        count += 1;
        if is_asked || count >= RARELY {
            count = 0;
        }
        worker.look(count == 0);
    }
}

impl<F: Fn(Polled) + Clone + Send + 'static> Worker<F> {
    fn hear(&mut self, ask: Ask) {
        match ask {
            Ask::Engine(generation, backend) => {
                (self.generation, self.backend) = (generation, backend);
                self.samples.clear();
                self.open = None;
            }
            Ask::Page(page) => {
                self.page = page;
                self.measure();
            }
            Ask::Open(id) => self.open = id,
            Ask::Again => self.measure(),
        }
    }

    fn tell(&self, what: What) {
        let generation = self.generation;
        (self.say)(Polled { generation, what });
    }

    fn look(&mut self, at_all: bool) {
        let Some(backend) = self.backend.clone() else {
            return;
        };
        let containers = backend.containers();
        let up: Vec<String> = match &containers {
            Ok(all) => {
                let up = all.iter().filter(|c| c.state.is_up());
                up.map(|c| c.id.clone()).collect()
            }
            Err(_) => Vec::new(),
        };
        let is_right = containers.is_ok();
        self.tell(What::Containers(containers));
        if !is_right {
            return;
        }
        if at_all {
            self.things(&*backend);
        }
        if let Some(id) = &self.open {
            match backend.details(id) {
                Ok(details) => self.tell(What::Details(Box::new(details))),
                Err(e) => tracing::debug!("no details: {e}"),
            }
        }
        if self.page == Page::Containers {
            let new = backend.samples(&up);
            let usage = new.iter().map(|(id, sample)| {
                let usage = Usage::between(self.samples.get(id), sample);
                (id.clone(), usage)
            });
            let usage = usage.collect();
            self.samples = new;
            self.tell(What::Usage(usage));
        }
    }

    fn things(&self, backend: &dyn Backend) {
        let warn = |e: Error| tracing::warn!("can't list something: {e}");
        match backend.images() {
            Ok(images) => self.tell(What::Images(images)),
            Err(e) => warn(e),
        }
        match backend.volumes() {
            Ok(volumes) => self.tell(What::Volumes(volumes)),
            Err(e) => warn(e),
        }
        match backend.networks() {
            Ok(networks) => self.tell(What::Networks(networks)),
            Err(e) => warn(e),
        }
        if self.page == Page::Engine {
            match backend.info() {
                Ok(info) => self.tell(What::Info(info)),
                Err(e) => warn(e),
            }
        }
    }

    /// This can take a minute, so nothing else waits for it.
    fn measure(&self) {
        let Some(backend) = self.backend.clone().filter(|_| self.page == Page::Volumes) else {
            return;
        };
        let flag = self.is_measuring.clone();
        if flag.swap(true, Ordering::SeqCst) {
            return;
        }
        let (say, generation) = (self.say.clone(), self.generation);
        std::thread::spawn(move || {
            match backend.sizes() {
                Ok(sizes) => say(Polled {
                    generation,
                    what: What::VolumeSizes(sizes.volumes),
                }),
                Err(e) => tracing::warn!("can't measure volumes: {e}"),
            }
            flag.store(false, Ordering::SeqCst);
        });
    }
}
