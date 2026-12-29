//! `byo-transfer` sends files, texts and links to connected devices, and receives them. See `TRANSFER.md`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use std::{io, thread};

use byo::Command;
use byo_kit::folders;
use byo_kit::out::{SharedOut, val};
use byo_kit::props::get;
use byo_transfer::desk::Desk;
use byo_transfer::door::{Doors, LINK, Peer, What, serve};
use byo_transfer::links::{Links, Server};
use byo_transfer::localsend::{self, Local};
use byo_transfer::outside::room;
use byo_transfer::send::incoming::Inbox;
use byo_transfer::send::outgoing::{Around, Outbox, To};
use byo_transfer::send::{Answer, now};
use byo_transfer::service::{Act, Id, Input, Service, Work};

/// How often to look how far everything is, while something happens
const LOOK: Duration = Duration::from_millis(500);
/// And while nothing does. Whatever changes says so.
const REST: Duration = Duration::from_secs(60);
const CLEAN: Duration = Duration::from_secs(3600);

type Job = Box<dyn FnOnce() + Send>;

struct Real {
    outbox: Arc<Outbox>,
    inbox: Arc<Inbox>,
    links: Option<Arc<Links>>,
    local: Option<Arc<Local>>,
    /// One after the other, as people have wanted them
    jobs: Sender<Job>,
}

impl Real {
    fn later(&self, job: impl FnOnce() + Send + 'static) {
        let _ = self.jobs.send(Box::new(job));
    }
}

impl Work for Real {
    fn send(
        &self,
        to: To,
        paths: Vec<PathBuf>,
        note: String,
        text: Option<String>,
        url: Option<String>,
    ) -> String {
        self.outbox.send(to, paths, note, text, url)
    }

    fn send_for(&self, to: To, paths: Vec<PathBuf>, about: String, is_quiet: bool) -> String {
        self.outbox.send_for(to, paths, about, is_quiet)
    }

    fn act(&self, id: &Id, act: Act) {
        let (outbox, inbox, id) = (self.outbox.clone(), self.inbox.clone(), id.clone());
        self.later(move || match (&id, act) {
            (Id::Out(id), Act::Pause) => outbox.pause(id, true),
            (Id::Out(id), Act::Resume) => outbox.pause(id, false),
            (Id::Out(id), Act::Cancel) => outbox.cancel(id),
            (Id::Out(_), Act::Accept | Act::Refuse) => {}
            (Id::In(key), Act::Pause) => inbox.pause(key, true),
            (Id::In(key), Act::Resume) => inbox.pause(key, false),
            (Id::In(key), Act::Accept) => inbox.accept(key),
            (Id::In(key), Act::Cancel | Act::Refuse) => inbox.refuse(key),
        });
    }

    fn set_around(&self, around: Around) {
        self.inbox.set_near(around.near.clone());
        self.outbox.set_around(around);
    }

    fn set_folder(&self, folder: PathBuf) {
        if let Some(links) = &self.links {
            links.set_folder(folder.clone());
        }
        if let Some(local) = &self.local {
            local.inbox.set_folder(folder.clone());
        }
        self.inbox.set_folder(folder);
    }
}

/// Whether nobody has to be asked before something of this device is received. If that isn't clear, someone is.
fn is_allowed(doors: &Doors, peer: &Peer) -> bool {
    if peer.own {
        return true;
    }
    let to = val("to", format!("device:{}", peer.device));
    let answer = doors.ask("grants", LINK, &[to]).unwrap_or_default();
    let grants = get(&answer, "grants").unwrap_or_default();
    let grants: serde_json::Value = serde_json::from_str(grants).unwrap_or_default();
    let its = grants.as_array().into_iter().flatten();
    let mut its = its.filter(|g| g["feature"] == "send").peekable();
    its.peek().is_some() && its.all(|g| g["answer"] == "always")
}

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = channel();
    let out = SharedOut::new(io::stdout());
    let doors = Arc::new(Doors::new(out.clone()));
    let state = folders::state().join("byo-os/transfer");
    for part in ["out", "in"] {
        if let Err(e) = folders::make_private(&state.join(part)) {
            tracing::error!("can't make {}: {e}", state.display());
            return ExitCode::FAILURE;
        }
    }
    let (news, changed) = channel();
    let tell = |news: &Sender<()>| -> Box<dyn Fn() + Send + Sync> {
        let news = news.clone();
        Box::new(move || {
            let _ = news.send(());
        })
    };
    // Before anything that asks others, as it hears their answers.
    {
        let (sender, doors) = (sender.clone(), doors.clone());
        thread::spawn(move || {
            byo_kit::input::read(|commands| {
                let mut rest = Vec::new();
                for command in commands {
                    match command {
                        Command::Response { seq, props, .. } => doors.answer(seq, props),
                        other => rest.push(other),
                    }
                }
                if !rest.is_empty() {
                    let _ = sender.send(Input::Commands(rest));
                }
            });
            let _ = sender.send(Input::End);
        });
    }
    let allows = {
        let doors = doors.clone();
        Box::new(move |peer: &Peer| is_allowed(&doors, peer))
    };
    let inbox = Arc::new(Inbox::open(
        state.join("in"),
        folders::home().join("Downloads"),
        allows,
        Box::new(room),
        tell(&news),
    ));
    let outbox = Outbox::open(state.join("out"), doors.clone(), tell(&news));
    let _ = news.send(());
    let links = {
        let sender = sender.clone();
        let tell = move || drop(sender.send(Input::Look));
        make_links(&state, doors.clone(), Box::new(tell))
    };
    let links = links
        .inspect_err(|e| tracing::error!("there are no links: {e}"))
        .ok();
    let local = {
        let sender = sender.clone();
        let tell = move || drop(sender.send(Input::Look));
        Local::new(&state.join("localsend"), Box::new(room), Arc::new(tell))
    };
    let local = local
        .inspect_err(|e| tracing::error!("there is no LocalSend: {e}"))
        .ok();
    {
        let inbox = inbox.clone();
        serve(doors, What::Offers, move |peer, stream| {
            inbox.serve(&peer, stream)
        });
    }
    {
        let (sender, outbox, inbox) = (sender.clone(), outbox.clone(), inbox.clone());
        thread::spawn(move || look(&changed, &sender, &outbox, &inbox));
    }
    let (jobs, todo) = channel::<Job>();
    thread::spawn(move || todo.into_iter().for_each(|job| job()));
    let work = Real {
        outbox,
        inbox,
        links: links.clone(),
        local: local.clone(),
        jobs,
    };
    let mut service = Service::new(out.clone(), work);
    if let Some(links) = links {
        service.add(Box::new(Desk::new(out.clone(), links)));
    }
    if let Some(local) = local {
        service.add(Box::new(localsend::desk::Desk::new(out, local)));
    }
    loop {
        match inputs.recv_timeout(Duration::from_secs(1)) {
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return ExitCode::SUCCESS,
            Ok(input) => service.hear(input, Instant::now()),
            Err(RecvTimeoutError::Timeout) => service.tick(Instant::now()),
        }
    }
}

fn make_links(
    state: &Path,
    doors: Arc<Doors>,
    tell: Box<dyn Fn() + Send + Sync>,
) -> io::Result<Arc<Links>> {
    let shelf = Server::new(doors, state.join("sealed"))?;
    let to = folders::home().join("Downloads");
    Links::open(
        state.join("links"),
        to,
        Box::new(shelf),
        Box::new(room),
        tell,
    )
}

/// Tell the main loop how far everything is, whenever that is something new.
fn look(changed: &Receiver<()>, sender: &Sender<Input>, outbox: &Outbox, inbox: &Inbox) {
    let mut last = None;
    let mut cleaned: Option<Instant> = None;
    loop {
        if cleaned.is_none_or(|c| c.elapsed() > CLEAN) {
            cleaned = Some(Instant::now());
            outbox.clean(now());
            inbox.clean(now());
        }
        let views = (outbox.views(), inbox.views());
        let is_busy = views
            .0
            .iter()
            .any(|v| !v.phase.is_over() && v.waits.is_none())
            || views
                .1
                .iter()
                .any(|v| v.answer == Answer::Accepted && v.is_connected);
        if last.as_ref() != Some(&views) {
            last = Some(views.clone());
            if sender.send(Input::Views(views.0, views.1)).is_err() {
                return;
            }
        }
        let pause = if is_busy { LOOK } else { REST };
        if matches!(
            changed.recv_timeout(pause),
            Err(RecvTimeoutError::Disconnected)
        ) {
            return;
        }
        // Many things can change at once, but nobody can read that quickly.
        thread::sleep(Duration::from_millis(50));
        while changed.try_recv().is_ok() {}
    }
}
