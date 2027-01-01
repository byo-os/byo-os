//! Sending an offer, and what is in it, until the other side has all of it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::{self, Read as _};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use byo_kit::files::store;
use byo_kit::tr;
use byo_peers::Backoff;
use serde::{Deserialize, Serialize};

use super::flight::Flight;
use super::list::{List, Trouble, scan};
use super::{
    Answer, END, Hash, Have, KEPT, Offer, PAGE, STREAMS, Say, chunks_of, near, now, ranges,
};
use crate::door::{self, Dial, Error, What, lock, new_id};

/// How often a file that changes all the time is tried
const TRIES: u32 = 3;
/// How often to begin again if the other side misses something that it should have
const PASSES: u32 = 6;
/// If the disk there is full, it isn't better soon.
const LONG_PAUSE: Duration = Duration::from_secs(300);
/// More than that isn't sent over a metered network without asking.
const LARGE: u64 = 50_000_000;

/// Whom something is for
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum To {
    Device(String),
    /// Any of their devices, but only one
    Person(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    /// See what there is to send.
    Preparing,
    Sending,
    Done,
    Refused,
    Cancelled,
    Failed,
}

impl Phase {
    pub fn is_over(self) -> bool {
        !matches!(self, Self::Preparing | Self::Sending)
    }
}

/// What it waits for
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waits {
    /// The device is offline.
    Device,
    /// Someone there has to accept it.
    Answer,
    /// It was paused there.
    There,
    /// The disk there is full.
    Room,
    /// Someone has to agree to use a metered network.
    Metered,
}

/// What stays over a restart
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Saved {
    offer: Offer,
    to: To,
    /// Who has it, once anyone does
    device: Option<String>,
    paths: Vec<PathBuf>,
    phase: Phase,
    is_paused: bool,
    /// Also over a metered network
    #[serde(default)]
    is_sure: bool,
    /// Whoever has asked for it shows how it is.
    #[serde(default)]
    is_quiet: bool,
    problem: String,
    began: u64,
}

struct State {
    saved: Saved,
    waits: Option<Waits>,
    /// What both sides show, if the other one isn't a contact
    digits: String,
    left_out: u64,
    /// Ends whatever waits for the other side.
    control: Option<Lines>,
}

/// The streams of one try. None of them is worth anything without the others, so they end together: the thread of one
/// that stays would wait for an answer that never comes.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Ends>>);

#[derive(Default)]
struct Ends {
    all: Vec<UnixStream>,
    is_over: bool,
}

impl Lines {
    /// One that comes after the end is closed at once.
    fn add(&self, stream: &UnixStream) -> io::Result<()> {
        let mut ends = lock(&self.0);
        if ends.is_over {
            let _ = stream.shutdown(Shutdown::Both);
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        ends.all.push(stream.try_clone()?);
        Ok(())
    }

    /// All but the first one, in which the other side may still say why
    fn close_files(&self) {
        let mut ends = lock(&self.0);
        let first = 1.min(ends.all.len());
        for stream in ends.all.split_off(first) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn close(&self) {
        let mut ends = lock(&self.0);
        ends.is_over = true;
        for stream in ends.all.drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

pub struct Outgoing {
    pub id: String,
    state: Mutex<State>,
    done: AtomicU64,
    total: AtomicU64,
    /// Nothing is sent any more.
    halt: AtomicBool,
    /// Held while the state is taken and written, see [`Outbox::save`]
    saving: Mutex<()>,
}

/// What others show of it
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub id: String,
    pub offer: Offer,
    pub to: To,
    pub device: Option<String>,
    pub phase: Phase,
    pub is_paused: bool,
    pub waits: Option<Waits>,
    pub is_quiet: bool,
    pub digits: String,
    /// The word of an [`Error`], or a sentence if it has failed
    pub problem: String,
    pub left_out: u64,
    pub done: u64,
    pub total: u64,
}

/// How a try has ended
#[derive(Debug, PartialEq)]
enum End {
    Finished,
    Refused,
    /// Its settings say no, or nobody answered: the word of [`Error`]
    Denied(String),
    /// Paused or cancelled here, or paused there
    Stopped,
    Full,
    Again(String),
    /// Trying again doesn't help.
    Failed(String),
}

impl Outgoing {
    fn new(saved: Saved) -> Self {
        Self {
            id: saved.offer.id.clone(),
            total: AtomicU64::new(saved.offer.bytes),
            done: AtomicU64::new(match saved.phase {
                Phase::Done => saved.offer.bytes,
                _ => 0,
            }),
            state: Mutex::new(State {
                saved,
                waits: None,
                digits: String::new(),
                left_out: 0,
                control: None,
            }),
            halt: AtomicBool::new(false),
            saving: Mutex::new(()),
        }
    }

    pub fn view(&self) -> View {
        let state = lock(&self.state);
        let saved = &state.saved;
        View {
            id: self.id.clone(),
            offer: saved.offer.clone(),
            to: saved.to.clone(),
            device: saved.device.clone(),
            phase: saved.phase,
            is_paused: saved.is_paused,
            waits: state.waits,
            is_quiet: saved.is_quiet,
            digits: state.digits.clone(),
            problem: saved.problem.clone(),
            left_out: state.left_out,
            done: self.done.load(Ordering::Relaxed),
            total: self.total.load(Ordering::Relaxed),
        }
    }

    /// Whatever is being sent now ends soon.
    fn stop(&self) {
        self.halt.store(true, Ordering::SeqCst);
        if let Some(control) = lock(&self.state).control.take() {
            control.close();
        }
    }

    fn is_halted(&self) -> bool {
        self.halt.load(Ordering::SeqCst)
    }
}

/// What is known about the network and the devices
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Around {
    /// The devices that can be reached now, and whose they are
    pub online: BTreeMap<String, String>,
    /// The ID that this device has for others who are only nearby, or nothing if there is none
    pub near: String,
    pub is_metered: bool,
}

pub struct Outbox {
    folder: PathBuf,
    dial: Arc<dyn Dial>,
    all: Mutex<BTreeMap<String, Arc<Outgoing>>>,
    around: Mutex<Around>,
    /// Something is different, so whoever waits looks again.
    news: Condvar,
    tell: Box<dyn Fn() + Send + Sync>,
}

impl Outbox {
    /// Go on with everything that wasn't over.
    pub fn open(
        folder: PathBuf,
        dial: Arc<dyn Dial>,
        tell: Box<dyn Fn() + Send + Sync>,
    ) -> Arc<Self> {
        let mut all = BTreeMap::new();
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let text = fs::read(entry.path()).unwrap_or_default();
            match serde_json::from_slice::<Saved>(&text) {
                Ok(saved) => {
                    let outgoing = Outgoing::new(saved);
                    all.insert(outgoing.id.clone(), Arc::new(outgoing));
                }
                Err(e) => tracing::warn!("can't read {}: {e}", entry.path().display()),
            }
        }
        let new = Arc::new(Self {
            folder,
            dial,
            all: Mutex::new(all),
            around: Mutex::default(),
            news: Condvar::new(),
            tell,
        });
        let open: Vec<_> = lock(&new.all).values().cloned().collect();
        for outgoing in open {
            if !outgoing.view().phase.is_over() {
                new.start(outgoing);
            }
        }
        new
    }

    pub fn views(&self) -> Vec<View> {
        let all: Vec<_> = lock(&self.all).values().cloned().collect();
        all.iter().map(|o| o.view()).collect()
    }

    fn find(&self, id: &str) -> Option<Arc<Outgoing>> {
        lock(&self.all).get(id).cloned()
    }

    pub fn set_around(&self, around: Around) {
        let mut now = lock(&self.around);
        if *now != around {
            *now = around;
            self.news.notify_all();
        }
    }

    /// Send something. Returns its ID.
    pub fn send(
        self: &Arc<Self>,
        to: To,
        paths: Vec<PathBuf>,
        note: String,
        text: Option<String>,
        url: Option<String>,
    ) -> String {
        let offer = Offer {
            note,
            text,
            url,
            ..Offer::default()
        };
        self.begin(to, paths, offer, false)
    }

    /// Send files that another program has a use for, there and here.
    pub fn send_for(
        self: &Arc<Self>,
        to: To,
        paths: Vec<PathBuf>,
        about: String,
        is_quiet: bool,
    ) -> String {
        let offer = Offer {
            about,
            ..Offer::default()
        };
        self.begin(to, paths, offer, is_quiet)
    }

    fn begin(
        self: &Arc<Self>,
        to: To,
        paths: Vec<PathBuf>,
        offer: Offer,
        is_quiet: bool,
    ) -> String {
        let id = new_id();
        let offer = Offer {
            id: id.clone(),
            ..offer
        };
        let outgoing = Arc::new(Outgoing::new(Saved {
            offer,
            to,
            device: None,
            paths,
            phase: Phase::Preparing,
            is_paused: false,
            is_sure: false,
            is_quiet,
            problem: String::new(),
            began: now(),
        }));
        lock(&self.all).insert(id.clone(), outgoing.clone());
        self.save(&outgoing);
        self.start(outgoing);
        id
    }

    fn start(self: &Arc<Self>, outgoing: Arc<Outgoing>) {
        let outbox = self.clone();
        thread::spawn(move || outbox.run(&outgoing));
    }

    fn save(&self, outgoing: &Outgoing) {
        // Otherwise, what another thread has read before could be written last, and something that was paused would go on after a restart.
        let _saving = lock(&outgoing.saving);
        let saved = lock(&outgoing.state).saved.clone();
        let path = self.folder.join(format!("{}.json", outgoing.id));
        let text = serde_json::to_vec(&saved).map_err(io::Error::from);
        if let Err(e) = text.and_then(|t| store(&path, t)) {
            tracing::warn!("can't remember what is being sent: {e}");
        }
    }

    #[cfg(test)]
    pub fn save_again(&self, id: &str) {
        self.save(&self.find(id).unwrap());
    }

    fn change(&self, outgoing: &Outgoing, f: impl FnOnce(&mut State)) {
        f(&mut lock(&outgoing.state));
        self.save(outgoing);
        // Taken so that nobody looks right before this and waits right after it.
        drop(lock(&self.around));
        self.news.notify_all();
        (self.tell)();
    }

    pub fn pause(&self, id: &str, is_paused: bool) {
        if let Some(outgoing) = self.find(id) {
            self.change(&outgoing, |state| {
                state.saved.is_paused = is_paused;
                // Whoever goes on although it waits for that agrees to it.
                state.saved.is_sure |= !is_paused && state.waits == Some(Waits::Metered);
            });
            if is_paused {
                outgoing.stop();
            }
        }
    }

    pub fn cancel(&self, id: &str) {
        if let Some(outgoing) = self.find(id) {
            self.change(&outgoing, |state| {
                if !state.saved.phase.is_over() {
                    state.saved.phase = Phase::Cancelled;
                }
            });
            outgoing.stop();
        }
    }

    /// Forget what is over for long enough, or what nobody can want any more. Their IDs are returned.
    pub fn clean(&self, time: u64) -> Vec<String> {
        let is_late = |v: &Arc<Outgoing>| {
            let state = lock(&v.state);
            let is_idle = state.saved.phase.is_over() || state.saved.is_paused;
            state.saved.began + KEPT.as_secs() < time && (is_idle || state.waits.is_some())
        };
        let old: Vec<_> = lock(&self.all)
            .values()
            .filter(|o| is_late(o))
            .cloned()
            .collect();
        let mut gone = Vec::new();
        for outgoing in old {
            if outgoing.view().phase.is_over() {
                lock(&self.all).remove(&outgoing.id);
                let _ = fs::remove_file(self.folder.join(format!("{}.json", outgoing.id)));
                gone.push(outgoing.id.clone());
            } else {
                self.change(&outgoing, |state| {
                    state.saved.phase = Phase::Failed;
                    state.saved.problem =
                        tr!("The other device wasn’t available for a week.").into();
                });
                outgoing.stop();
            }
        }
        gone
    }

    // -- One of them, in its thread -----------------------------------------------------------

    fn run(&self, outgoing: &Outgoing) {
        // A device that comes back is tried at once.
        let mut backoff = Backoff::new();
        let mut pause = Duration::ZERO;
        while let Some(device) = self.wait(outgoing, pause) {
            outgoing.halt.store(false, Ordering::SeqCst);
            // Someone may have stopped it right before that.
            let is_stopped = {
                let state = lock(&outgoing.state);
                state.saved.phase.is_over() || state.saved.is_paused
            };
            if is_stopped {
                continue;
            }
            let before = outgoing.done.load(Ordering::Relaxed);
            let end = self.try_once(outgoing, &device);
            if outgoing.done.load(Ordering::Relaxed) > before {
                backoff.reset();
            }
            lock(&outgoing.state).control = None;
            pause = backoff.ended(Duration::ZERO);
            tracing::debug!("a try to send {} has ended: {end:?}", outgoing.id);
            self.change(outgoing, |state| {
                state.waits = None;
                if state.saved.phase.is_over() {
                    return;
                }
                match &end {
                    End::Finished => state.saved.phase = Phase::Done,
                    End::Refused => state.saved.phase = Phase::Refused,
                    End::Denied(why) => {
                        state.saved.phase = Phase::Refused;
                        state.saved.problem.clone_from(why);
                    }
                    End::Stopped => {}
                    End::Full => state.waits = Some(Waits::Room),
                    End::Again(problem) => state.saved.problem.clone_from(problem),
                    End::Failed(problem) => {
                        state.saved.phase = Phase::Failed;
                        state.saved.problem.clone_from(problem);
                    }
                }
            });
            match end {
                End::Full => pause = LONG_PAUSE,
                // It was paused there, and goes on now.
                End::Stopped => pause = Duration::from_secs(1),
                _ => {}
            }
        }
        self.withdraw(outgoing);
    }

    /// Wait until something can be done. Returns the device to connect to, or `None` once it is over.
    fn wait(&self, outgoing: &Outgoing, pause: Duration) -> Option<String> {
        let begin = Instant::now();
        let mut was_offline = false;
        let mut around = lock(&self.around);
        loop {
            let mut state = lock(&outgoing.state);
            let saved = &state.saved;
            if saved.phase.is_over() {
                return None;
            }
            let device = find_device(saved, &around);
            let is_large = saved.phase == Phase::Sending && saved.offer.bytes > LARGE;
            let waits = match &device {
                _ if saved.is_paused => None,
                None => Some(Waits::Device),
                Some(_) if around.is_metered && is_large && !saved.is_sure => Some(Waits::Metered),
                Some(_) => None,
            };
            was_offline |= device.is_none();
            let left = pause.saturating_sub(begin.elapsed());
            if let Some(device) = device
                && waits.is_none()
                && !saved.is_paused
                && (left.is_zero() || was_offline)
            {
                state.waits = None;
                return Some(device);
            }
            let is_new = waits.is_some() && state.waits != waits;
            if is_new {
                state.waits = waits;
            }
            drop(state);
            if is_new {
                (self.tell)();
            }
            let patience = match waits {
                None if !left.is_zero() => left,
                _ => Duration::from_secs(60),
            };
            let woken = self.news.wait_timeout(around, patience);
            around = woken.expect("nobody panics with it").0;
        }
    }

    /// The other side may still wait for something that was cancelled. If it can't be reached now, it forgets it by itself.
    fn withdraw(&self, outgoing: &Outgoing) {
        let (phase, device) = {
            let state = lock(&outgoing.state);
            (state.saved.phase, state.saved.device.clone())
        };
        if let Some(device) = device.filter(|_| phase == Phase::Cancelled)
            && let Ok(mut stream) = self.dial.open(&device, What::Offers)
        {
            let _ = door::write(&mut stream, &Say::Withdraw(outgoing.id.clone()));
            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
            let _ = door::read::<Say>(&mut stream);
        }
    }

    fn try_once(&self, outgoing: &Outgoing, device: &str) -> End {
        let paths = lock(&outgoing.state).saved.paths.clone();
        let mut list = match scan(&paths, &|| !outgoing.is_halted()) {
            Ok(list) => list,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => return End::Stopped,
            Err(e) => return End::Failed(problem_of(&e, &paths)),
        };
        let offer = {
            let mut state = lock(&outgoing.state);
            // What was offered once stays so, as someone may be looking at it already.
            if state.saved.phase == Phase::Preparing {
                list.describe(&mut state.saved.offer);
                state.saved.phase = Phase::Sending;
            }
            state.left_out = list.left_out;
            state.saved.offer.clone()
        };
        if !offer.is_possible() {
            return End::Failed(tr!("There is nothing that can be sent.").into());
        }
        outgoing.total.store(list.bytes, Ordering::Relaxed);
        self.save(outgoing);
        (self.tell)();
        // Someone may have to agree to it now that it is known how much it is.
        let is_metered = lock(&self.around).is_metered;
        if is_metered && offer.bytes > LARGE && !lock(&outgoing.state).saved.is_sure {
            return End::Stopped;
        }
        let stream = match self.dial.open(device, What::Offers) {
            Ok(stream) => {
                // Whatever was in the way before isn't any more.
                lock(&outgoing.state).saved.problem.clear();
                stream
            }
            Err(e @ (Error::Denied | Error::Unanswered)) => {
                return End::Denied(e.word().to_owned());
            }
            Err(e) if e.can_pass() => return End::Again(String::new()),
            Err(e) => return End::Again(e.word().to_owned()),
        };
        let mut session = match Session::new(self, outgoing, device, stream) {
            Ok(session) => session,
            Err(e) => return End::Again(e.to_string()),
        };
        let end = session.offer(offer, &mut list);
        session.close();
        match end {
            Ok(()) => End::Finished,
            Err(_) if outgoing.is_halted() && !session.is_over_there => End::Stopped,
            Err(end) => end,
        }
    }
}

/// The device that something goes to, if it can be reached
fn find_device(saved: &Saved, around: &Around) -> Option<String> {
    let is_online = |d: &&String| around.online.contains_key(*d);
    match (&saved.device, &saved.to) {
        // Once one of them has it, it has to be that one.
        (Some(device), _) | (None, To::Device(device)) => Some(device).filter(is_online).cloned(),
        (None, To::Person(person)) => {
            let theirs = around.online.iter().find(|(_, p)| *p == person);
            theirs.map(|(device, _)| device.clone())
        }
    }
}

fn problem_of(error: &io::Error, paths: &[PathBuf]) -> String {
    let gone = paths.iter().find(|p| fs::metadata(p).is_err());
    let name = |p: &Path| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        crate::names::line(&name, 60)
    };
    match (error.kind(), gone) {
        (io::ErrorKind::NotFound, Some(path)) => {
            tr!("“{file}” doesn’t exist any more.", file = name(path))
        }
        (io::ErrorKind::PermissionDenied, Some(path)) => {
            tr!(
                "You don’t have permission to read “{file}”.",
                file = name(path)
            )
        }
        _ => tr!("The files can’t be read: {error}.", error),
    }
}

/// One connection to the other side about one offer
struct Session<'a> {
    outbox: &'a Outbox,
    outgoing: &'a Outgoing,
    device: &'a str,
    stream: UnixStream,
    lines: Lines,
    heard: Receiver<Say>,
    /// The other side has stopped it.
    is_over_there: bool,
}

impl From<io::Error> for End {
    fn from(error: io::Error) -> Self {
        Self::Again(error.to_string())
    }
}

type Step<T = ()> = Result<T, End>;

impl<'a> Session<'a> {
    fn new(
        outbox: &'a Outbox,
        outgoing: &'a Outgoing,
        device: &'a str,
        stream: UnixStream,
    ) -> io::Result<Self> {
        let (sender, heard) = channel();
        let mut from = stream.try_clone()?;
        let lines = Lines::default();
        lines.add(&stream)?;
        let all = lines.clone();
        // It has to notice at any time that nobody wants more. It ends with the stream, and everything else, too.
        thread::spawn(move || {
            while let Ok(say) = door::read::<Say>(&mut from) {
                if sender.send(say).is_err() {
                    break;
                }
            }
            all.close();
        });
        lock(&outgoing.state).control = Some(lines.clone());
        // Whoever has stopped it right before that has found nothing to end.
        if outgoing.is_halted() {
            lines.close();
        }
        Ok(Self {
            outbox,
            outgoing,
            device,
            stream,
            lines,
            heard,
            is_over_there: false,
        })
    }

    fn close(&mut self) {
        self.lines.close();
    }

    fn say(&mut self, say: &Say) -> Step {
        Ok(door::write(&mut self.stream, say)?)
    }

    /// The next message. Whatever ends it for good is an `Err`.
    fn hear(&mut self) -> Step<Say> {
        let say = self.heard.recv();
        let say = say.map_err(|_| End::Again("the connection was lost".into()))?;
        self.check(say)
    }

    fn check(&mut self, say: Say) -> Step<Say> {
        let end = match say {
            Say::Answer(Answer::Finished) => return Ok(say),
            Say::Answer(Answer::Refused) => End::Refused,
            Say::Answer(Answer::Full) => End::Full,
            Say::Answer(Answer::Failed) => {
                End::Failed(tr!("The files couldn’t be saved on the other device.").into())
            }
            Say::Answer(Answer::Paused) => {
                self.wait_for(Waits::There);
                // The stream ends as soon as someone goes on there.
                while self.heard.recv().is_ok() {}
                End::Stopped
            }
            say => return Ok(say),
        };
        self.is_over_there = true;
        Err(end)
    }

    fn wait_for(&self, waits: Waits) {
        lock(&self.outgoing.state).waits = Some(waits);
        (self.outbox.tell)();
    }

    /// Agree on digits with someone who isn't a contact.
    fn greet(&mut self) -> Step {
        let own = lock(&self.outbox.around).near.clone();
        if own.is_empty() {
            return Err(End::Again("this device can't be seen nearby".into()));
        }
        let secret = near::secret();
        self.say(&Say::Promise(near::promise(&own, self.device, &secret)))?;
        let theirs = match self.hear()? {
            Say::Secret(theirs) if near::is_secret(&theirs) => theirs,
            _ => return Err(End::Again("an odd answer".into())),
        };
        let digits = near::digits(&own, self.device, (&secret, &theirs));
        self.say(&Say::Reveal(secret))?;
        lock(&self.outgoing.state).digits = digits;
        Ok(())
    }

    /// `Ok` once all of it is there.
    fn offer(&mut self, offer: Offer, list: &mut List) -> Step {
        let most = offer.most_bytes();
        if near::is_near(self.device) {
            self.greet()?;
        }
        self.say(&Say::Offer(offer))?;
        loop {
            match self.hear()? {
                Say::Answer(Answer::Waiting) => {
                    self.is_theirs();
                    self.wait_for(Waits::Answer);
                }
                Say::Answer(Answer::Accepted) => break,
                Say::Answer(Answer::Finished) => {
                    // A text or link is there at once.
                    self.is_theirs();
                    return Ok(());
                }
                _ => return Err(End::Again("an odd answer".into())),
            }
        }
        self.is_theirs();
        lock(&self.outgoing.state).waits = None;
        (self.outbox.tell)();
        let mut lost = BTreeSet::new();
        let mut tries: BTreeMap<u32, u32> = BTreeMap::new();
        // What to say about the files, which is all of them at first
        let mut listed: Vec<u32> = (0..list.items.len() as u32).collect();
        let mut is_fresh = true;
        for _ in 0..PASSES {
            let changed = self.pass(list, &listed, is_fresh, &mut lost)?;
            listed.clear();
            is_fresh = false;
            for n in changed {
                let tries = tries.entry(n).or_default();
                *tries += 1;
                let item = &mut list.items[n as usize];
                let before = item.entry.size;
                if *tries < TRIES && item.renew().is_ok() {
                    list.bytes = list.bytes - before + item.entry.size;
                    if list.bytes <= most {
                        listed.push(n);
                        continue;
                    }
                }
                lost.insert(n);
            }
            if !listed.is_empty() {
                continue;
            }
            for some in lost.iter().copied().collect::<Vec<_>>().chunks(PAGE) {
                self.say(&Say::LeftOut(some.to_vec()))?;
            }
            lock(&self.outgoing.state).left_out = list.left_out + lost.len() as u64;
            self.say(&Say::Done)?;
            match self.hear()? {
                Say::Answer(Answer::Finished) => return Ok(()),
                // Something was lost on the way, or its disk.
                Say::Missing => {
                    listed = (0..list.items.len() as u32).collect();
                    is_fresh = true;
                }
                _ => return Err(End::Again("an odd answer".into())),
            }
        }
        Err(End::Again("files are still missing there".into()))
    }

    /// From now on, only this device can go on with it.
    fn is_theirs(&self) {
        let is_new = {
            let mut state = lock(&self.outgoing.state);
            let is_new = state.saved.device.is_none();
            state.saved.device = Some(self.device.to_owned());
            is_new
        };
        if is_new {
            self.outbox.save(self.outgoing);
        }
    }

    /// Say what there is, and send what is missing there. Returns the files that have changed meanwhile.
    fn pass(
        &mut self,
        list: &List,
        listed: &[u32],
        is_fresh: bool,
        lost: &mut BTreeSet<u32>,
    ) -> Step<BTreeSet<u32>> {
        let entry = |n: &u32| list.items[*n as usize].entry.clone();
        for (i, some) in listed.chunks(PAGE).enumerate() {
            let files = some.iter().map(entry).collect();
            let fresh = is_fresh && i == 0;
            self.say(&Say::Files { fresh, files })?;
        }
        self.say(&Say::Listed)?;
        let there = self.what_is_there(list)?;
        let mut work = VecDeque::new();
        let mut done = 0;
        for (n, item) in list.items.iter().enumerate() {
            let n = n as u32;
            if item.entry.folder || lost.contains(&n) {
                continue;
            }
            let before = there.whole.range(..=n).next_back();
            if before.is_some_and(|(_, last)| *last >= n) {
                done += item.entry.size;
                continue;
            }
            let parts = there.parts.get(&n);
            for chunk in 0..chunks_of(item.entry.size) {
                match parts.is_some_and(|p| p.contains(&chunk)) {
                    true => done += super::length_of(item.entry.size, chunk) as u64,
                    false => work.push_back((n, chunk)),
                }
            }
        }
        self.outgoing.done.store(done, Ordering::Relaxed);
        self.outgoing.total.store(list.bytes, Ordering::Relaxed);
        self.send_all(list, work, lost)
    }

    fn what_is_there(&mut self, list: &List) -> Step<There> {
        let mut there = There::default();
        let mut data = Vec::new();
        loop {
            let all = match self.hear()? {
                Say::Have(all) => all,
                Say::Ready => return Ok(there),
                // It has said that already.
                Say::Answer(Answer::Accepted) => continue,
                _ => return Err(End::Again("an odd answer".into())),
            };
            for have in all {
                match have {
                    Have::Whole(first, last) => drop(there.whole.insert(first, last)),
                    Have::Parts(n, parts) => {
                        let chunks = self.chunks(list, n);
                        let parts = parts.into_iter().flat_map(|(a, b)| a..=b.min(chunks));
                        there.parts.entry(n).or_default().extend(parts);
                    }
                    Have::Old(n, hashes) => {
                        let Some(item) = list.items.get(n as usize) else {
                            continue;
                        };
                        let chunks = self.chunks(list, n);
                        let mut same = Vec::new();
                        for (chunk, hash) in hashes {
                            if self.outgoing.is_halted() {
                                return Err(End::Stopped);
                            }
                            // Whatever goes wrong here is seen again when it is sent.
                            if chunk < chunks
                                && let Ok(ours) = item.read(chunk, &mut data)
                                && blake3::Hash::from_hex(&hash)
                                    .is_ok_and(|h| *h.as_bytes() == ours)
                            {
                                same.push(chunk);
                            }
                        }
                        self.say(&Say::Same(n, ranges(same.iter().copied())))?;
                        there.parts.entry(n).or_default().extend(same);
                    }
                }
            }
        }
    }

    fn chunks(&self, list: &List, n: u32) -> u32 {
        let item = list.items.get(n as usize);
        item.map_or(0, |i| chunks_of(i.entry.size))
    }

    fn send_all(
        &mut self,
        list: &List,
        work: VecDeque<(u32, u32)>,
        lost: &mut BTreeSet<u32>,
    ) -> Step<BTreeSet<u32>> {
        if work.is_empty() {
            return Ok(BTreeSet::new());
        }
        let size = |(n, chunk): &(u32, u32)| {
            super::length_of(list.items[*n as usize].entry.size, *chunk) as u64
        };
        let bytes: u64 = work.iter().map(size).sum();
        // One is enough for a few small files.
        let streams = (bytes / (super::CHUNK / 4) + 1).min(STREAMS as u64);
        let shared = Shared {
            list,
            work: Mutex::new(work),
            changed: Mutex::default(),
            unreadable: Mutex::default(),
            is_over: AtomicBool::new(false),
            lines: self.lines.clone(),
            flight: Flight::new(),
        };
        let (outbox, outgoing, device) = (self.outbox, self.outgoing, self.device);
        let together = &shared;
        let ends: Vec<io::Result<()>> = thread::scope(|scope| {
            let all: Vec<_> = (0..streams)
                .map(|n| scope.spawn(move || together.send(n as usize, outbox, outgoing, device)))
                .collect();
            all.into_iter()
                .map(|t| {
                    t.join()
                        .unwrap_or_else(|_| Err(io::Error::other("a thread has ended")))
                })
                .collect()
        });
        lost.extend(lock(&shared.unreadable).iter());
        if let Some(e) = ends.into_iter().find_map(Result::err) {
            // Why is what the other side has said last, if it has.
            while let Ok(say) = self.heard.recv_timeout(Duration::from_millis(300)) {
                self.check(say)?;
            }
            return Err(e.into());
        }
        let changed = shared.changed.into_inner();
        Ok(changed.expect("nobody panics with it"))
    }
}

#[derive(Default)]
struct There {
    /// From the first to the last
    whole: BTreeMap<u32, u32>,
    parts: BTreeMap<u32, BTreeSet<u32>>,
}

/// What several streams send together
struct Shared<'a> {
    list: &'a List,
    work: Mutex<VecDeque<(u32, u32)>>,
    changed: Mutex<BTreeSet<u32>>,
    unreadable: Mutex<BTreeSet<u32>>,
    /// One of them has failed.
    is_over: AtomicBool,
    lines: Lines,
    flight: Flight,
}

impl Shared<'_> {
    fn send(&self, n: usize, outbox: &Outbox, outgoing: &Outgoing, device: &str) -> io::Result<()> {
        // The others are only of use if there is a lot to send at once.
        let is_needless = || {
            let is_empty = || lock(&self.work).is_empty();
            outgoing.is_halted() || self.is_over.load(Ordering::Relaxed) || is_empty()
        };
        if !self.flight.joins(n, is_needless) {
            return Ok(());
        }
        let result = self.send_some(outbox, outgoing, device);
        if result.is_err() {
            self.is_over.store(true, Ordering::Relaxed);
            self.lines.close_files();
        }
        result
    }

    fn send_some(&self, outbox: &Outbox, outgoing: &Outgoing, device: &str) -> io::Result<()> {
        let mut stream = outbox.dial.open(device, What::Files)?;
        self.lines.add(&stream)?;
        stream.set_write_timeout(Some(Duration::from_secs(60)))?;
        door::write(&mut stream, &Say::Data(outgoing.id.clone()))?;
        // A slow disk there can take a while.
        stream.set_read_timeout(Some(Duration::from_secs(300)))?;
        let mut answers = stream.try_clone()?;
        let (sent, on_the_way) = channel::<(u64, Instant)>();
        thread::scope(|scope| {
            // Answers are read all the time, as neither side may wait for the other one to read.
            let landing = scope.spawn(move || -> io::Result<()> {
                let mut answer = || {
                    answers.read_exact(&mut [0]).inspect_err(|_| {
                        // Whoever waits for room has to know that there won't be any.
                        self.is_over.store(true, Ordering::Relaxed);
                    })
                };
                for (bytes, began) in on_the_way {
                    answer()?;
                    outgoing.done.fetch_add(bytes, Ordering::Relaxed);
                    self.flight.lands(bytes, began.elapsed());
                }
                // It is on the disk there once this comes.
                answer()
            });
            let result = self.send_parts(&mut stream, outgoing, sent);
            if result.is_err() {
                let _ = stream.shutdown(Shutdown::Both);
            }
            let landed = landing.join();
            result?;
            landed.unwrap_or_else(|_| Err(io::Error::other("a thread has ended")))
        })
    }

    fn send_parts(
        &self,
        stream: &mut UnixStream,
        outgoing: &Outgoing,
        sent: Sender<(u64, Instant)>,
    ) -> io::Result<()> {
        let is_over = || outgoing.is_halted() || self.is_over.load(Ordering::Relaxed);
        let mut data = Vec::new();
        loop {
            if is_over() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let Some((n, chunk)) = lock(&self.work).pop_front() else {
                break;
            };
            if lock(&self.changed).contains(&n) || lock(&self.unreadable).contains(&n) {
                continue;
            }
            match self.list.items[n as usize].read(chunk, &mut data) {
                Ok(hash) => {
                    let bytes = data.len() as u64;
                    let is_lost = || sent.send((bytes, Instant::now())).is_err();
                    if !self.flight.takes_off(bytes, is_over) || is_lost() {
                        return Err(io::ErrorKind::Interrupted.into());
                    }
                    write_part(stream, (n, chunk), &data, &hash)?;
                }
                Err(Trouble::Changed) => drop(lock(&self.changed).insert(n)),
                Err(Trouble::Unreadable) => drop(lock(&self.unreadable).insert(n)),
            }
        }
        write_part(stream, (END, 0), &[], &[0; 32])
    }
}

/// Which file, which part of it, how long that is, the data, and its checksum. Only the numbers are there at the end.
pub fn write_part(
    to: &mut impl io::Write,
    (n, chunk): (u32, u32),
    data: &[u8],
    hash: &Hash,
) -> io::Result<()> {
    let numbers = [n, chunk, data.len() as u32];
    let mut part = Vec::with_capacity(data.len() + 44);
    numbers.iter().for_each(|n| part.extend(n.to_be_bytes()));
    if n != END {
        part.extend(data);
        part.extend(hash);
    }
    to.write_all(&part)?;
    to.flush()
}
