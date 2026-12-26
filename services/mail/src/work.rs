//! The threads that talk to servers. Each account has one that does all jobs, one after the other, and one that
//! waits for new mail. What they find goes to the main loop, which has all that is kept.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use crate::compose::{Letter, build};
use crate::imap::{self, Progress};
use crate::net::{Server, Stopper, Trouble};
use crate::smtp::{self, Envelope, Failure};
use crate::store::Account;
use crate::sync::{Job, Said, run};

/// Servers end a connection if nobody says anything for a while, and don't always tell.
const OLD: Duration = Duration::from_secs(30);

/// Some networks forget about connections on which nothing happens for longer than that.
const IDLE: Duration = Duration::from_secs(5 * 60);

/// Smaller things are there before one could look at how far they are.
const LARGE: u64 = 1 << 20;

pub type Password = Arc<Zeroizing<String>>;

#[derive(Debug)]
pub enum Event {
    Said(Said),
    /// How far something large is
    Coming(u64, u64),
    /// The job is done, or not.
    Done(Result<(), Trouble>),
    /// Something has happened in the inbox.
    Changed,
}

/// Where events go. They are for the main loop, which may be gone already.
pub type Tell = Arc<dyn Fn(Event) + Send + Sync>;

pub struct Worker {
    jobs: Sender<Job>,
    wake: Sender<()>,
    stopper: Stopper,
    watcher: Stopper,
}

impl Worker {
    pub fn start(account: &Account, password: &Password, tell: Tell) -> Self {
        let (jobs, queue) = mpsc::channel();
        let (wake, naps) = mpsc::channel();
        let (stopper, watcher) = (Stopper::default(), Stopper::default());
        let login = Login {
            server: account.imap.clone(),
            name: account.login.clone(),
            password: password.clone(),
        };
        let (own, copy, tell_changes) = (stopper.clone(), login.clone(), tell.clone());
        thread::spawn(move || work(&login, &queue, &own, &tell));
        let own = watcher.clone();
        thread::spawn(move || watch(&copy, &naps, &own, &tell_changes));
        Self {
            jobs,
            wake,
            stopper,
            watcher,
        }
    }

    pub fn give(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// End what it does now. It will say that it didn't work.
    pub fn interrupt(&self) {
        self.stopper.interrupt();
    }

    /// The computer was asleep, so no connection is what it was.
    pub fn wake(&self) {
        self.stopper.interrupt();
        self.watcher.interrupt();
        let _ = self.wake.send(());
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stopper.stop();
        self.watcher.stop();
    }
}

#[derive(Clone)]
struct Login {
    server: Server,
    name: String,
    password: Password,
}

type Client = imap::Client<crate::net::Stream>;

impl Login {
    fn connect(&self, stopper: &Stopper) -> Result<Client, Trouble> {
        Client::connect(&self.server, &self.name, &self.password, stopper)
    }
}

/// Tells about large things only, and not all the time.
fn progress(tell: Tell) -> Progress {
    let mut last = Instant::now();
    Box::new(move |done, total| {
        if total > LARGE && (last.elapsed() > Duration::from_millis(200) || done == total) {
            last = Instant::now();
            tell(Event::Coming(done, total));
        }
    })
}

fn work(login: &Login, jobs: &Receiver<Job>, stopper: &Stopper, tell: &Tell) {
    let mut open: Option<(Client, Instant)> = None;
    while let Ok(job) = jobs.recv() {
        let result = do_job(login, &mut open, &job, stopper, tell);
        let is_fine = matches!(result, Ok(()) | Err(Trouble::Refused(_)));
        open = open.filter(|(client, _)| is_fine && !client.is_over());
        if stopper.is_stopped() {
            break;
        }
        tell(Event::Done(result));
    }
    if let Some((mut client, _)) = open {
        client.log_out();
    }
}

fn do_job(
    login: &Login,
    open: &mut Option<(Client, Instant)>,
    job: &Job,
    stopper: &Stopper,
    tell: &Tell,
) -> Result<(), Trouble> {
    if let Some((client, used)) = open
        && used.elapsed() > OLD
        && client.noop().is_err()
    {
        *open = None;
    }
    let (client, used) = match open {
        Some(open) => open,
        None => {
            let mut client = login.connect(stopper)?;
            client.progress = Some(progress(tell.clone()));
            open.insert((client, Instant::now()))
        }
    };
    let result = run(client, job, &mut |said| tell(Event::Said(said)));
    *used = Instant::now();
    result
}

/// Wait for new mail, as long as the server can tell.
fn watch(login: &Login, naps: &Receiver<()>, stopper: &Stopper, tell: &Tell) {
    let mut wait = Duration::from_secs(20);
    loop {
        let start = Instant::now();
        match idle(login, stopper, tell) {
            // Asking now and then has to do.
            Ok(()) => return,
            // The other thread finds out the same, and people are told about it once.
            Err(Trouble::Login(_) | Trouble::Certificate { .. }) => return,
            Err(_) => {}
        }
        if stopper.is_stopped() {
            return;
        }
        wait = match start.elapsed() > IDLE {
            true => Duration::from_secs(5),
            false => (wait * 2).min(Duration::from_secs(600)),
        };
        if naps.recv_timeout(wait) == Err(RecvTimeoutError::Disconnected) {
            return;
        }
    }
}

/// Returns if the server can't do it.
fn idle(login: &Login, stopper: &Stopper, tell: &Tell) -> Result<(), Trouble> {
    let mut client = login.connect(stopper)?;
    if !client.can("IDLE")? {
        client.log_out();
        return Ok(());
    }
    client.select("INBOX", false)?;
    client.set_wait(IDLE)?;
    // Something may have come before.
    tell(Event::Changed);
    loop {
        if client.idle()? {
            tell(Event::Changed);
        }
    }
}

/// How a mail gets to the server
pub struct Sending {
    /// Someone has thought better of it.
    pub is_cancelled: bool,
    pub stopper: Stopper,
}

/// Send one mail in a thread of its own. Returns at once.
pub fn send(
    account: &Account,
    password: &Password,
    letter: Letter,
    envelope: Envelope,
    on_progress: Progress,
    done: impl FnOnce(Result<Vec<u8>, Failure>) + Send + 'static,
) -> Sending {
    let stopper = Stopper::default();
    let (server, login) = (account.smtp.clone(), account.login.clone());
    let (password, own) = (password.clone(), stopper.clone());
    thread::spawn(move || {
        let data = build(&letter, &jiff::Zoned::now());
        let connected = smtp::Client::connect(&server, &login, &password, &own);
        let result = connected.map_err(Failure::from).and_then(|mut client| {
            client.progress = Some(on_progress);
            client.send(&envelope, &data)
        });
        done(result.map(|()| data));
    });
    Sending {
        is_cancelled: false,
        stopper,
    }
}

/// Find out whether one can log in at both servers. Says at which one it doesn't work.
pub fn check(account: &Account, password: &str) -> Result<(), (&'static str, Trouble)> {
    let stopper = Stopper::default();
    let imap = Client::connect(&account.imap, &account.login, password, &stopper);
    imap.map_err(|e| ("imap", e))?.log_out();
    let smtp = smtp::Client::connect(&account.smtp, &account.login, password, &stopper);
    smtp.map(|_| ()).map_err(|e| ("smtp", e))
}
