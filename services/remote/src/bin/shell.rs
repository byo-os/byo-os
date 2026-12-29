//! `byo-remote-shell` lets linked devices sign in on this computer, see `REMOTE.md`. It does nothing else, so that a mistake
//! in all that `byo-remote` does isn't one here.

use std::collections::BTreeSet;
use std::io;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use byo::Command;
use byo::tree::ObjectTree;
use byo_kit::folders;
use byo_kit::objects::is;
use byo_kit::out::{SharedOut, val};
use byo_peers::{Error, Peer};
use byo_remote::keys::{self, FEATURE, KEYS, SHELL};
use byo_remote::peers::{Peers, device_of};
use byo_remote::shell::Shell;

/// How often to look whether devices aren't linked any more
const LOOK: Duration = Duration::from_secs(60);

/// What is shown if the device of someone else signs in
const NOTE: &str = "signed-in";

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let out = SharedOut::new(io::stdout());
    let shell = match Shell::new(&folders::state().join("byo-os/shell")) {
        Ok(shell) => Arc::new(shell),
        Err(e) => {
            // Without it, there is no safe place for what sshd needs, and starting again changes nothing.
            tracing::error!("linked devices can't sign in here: {e}");
            byo_kit::input::read(|commands| answer(&out, &commands));
            return ExitCode::SUCCESS;
        }
    };
    let peers = Peers::new(out.clone());
    {
        let shell = shell.clone();
        peers.serve(KEYS, &[FEATURE], move |incoming| {
            let peer = incoming.peer().clone();
            if peer.feature != FEATURE {
                return incoming.refuse(Error::Denied);
            }
            let shell = shell.clone();
            thread::spawn(move || {
                let stream = incoming.accept();
                let done = stream.and_then(|s| keys::answer(s, |key| shell.welcome(&peer, key)));
                if let Err(e) = done {
                    tracing::info!("{} didn't ask for the key: {e}", peer.device);
                }
            });
        });
    }
    {
        let (shell, out) = (shell.clone(), out.clone());
        peers.serve(SHELL, &[FEATURE], move |incoming| {
            let peer = incoming.peer().clone();
            if peer.feature != FEATURE || incoming.has_datagrams() {
                return incoming.refuse(Error::Denied);
            }
            let Some(place) = shell.place(&peer.device) else {
                return incoming.refuse(Error::Busy);
            };
            let out = out.clone();
            thread::spawn(move || {
                let ended = incoming.accept().and_then(|stream| {
                    tell(&out, &peer);
                    place.run(stream)
                });
                if let Err(e) = ended {
                    tracing::warn!("{} can't sign in: {e}", peer.device);
                }
            });
        });
    }
    let linked = Arc::new(Mutex::new(ObjectTree::new()));
    {
        let linked = linked.clone();
        thread::spawn(move || {
            let mut before: Option<BTreeSet<String>> = None;
            loop {
                thread::sleep(LOOK);
                let now = devices(&linked.lock().unwrap_or_else(PoisonError::into_inner));
                // Both times, so that one isn't gone because `byo-devices` has just started.
                if let (Some(before), Some(now)) = (&before, &now)
                    && let Err(e) = shell.keep(|d| before.contains(d) || now.contains(d))
                {
                    tracing::error!("can't save which keys are left: {e}");
                }
                before = now;
            }
        });
    }
    out.batch(|em| em.observe("linked-device"));
    byo_kit::input::read(|commands| {
        for command in &commands {
            peers.hear(command);
        }
        let is_object = |c: &&Command| {
            matches!(
                c,
                Command::Upsert { .. } | Command::Patch { .. } | Command::Destroy { .. }
            )
        };
        let objects: Vec<Command> = commands.iter().filter(is_object).cloned().collect();
        let mut linked = linked.lock().unwrap_or_else(PoisonError::into_inner);
        linked.apply(&objects, str::to_owned, |_, _| ());
        drop(linked);
        answer(&out, &commands);
    });
    ExitCode::SUCCESS
}

/// All linked devices, or nothing if `byo-devices` doesn't say which there are
fn devices(tree: &ObjectTree) -> Option<BTreeSet<String>> {
    let all = tree.objects_of_type("linked-device");
    let is_known = all.iter().any(|d| is(d, "this"));
    let ids = all.iter().filter_map(|d| device_of(&d.id));
    is_known.then(|| ids.map(str::to_owned).collect())
}

fn answer(out: &SharedOut, commands: &[Command]) {
    for command in commands {
        if let Command::Event { kind, seq, id, .. } = command {
            out.batch(|em| em.ack(kind.as_str(), *seq, &[val("handled", "true")]));
            if kind.as_str() == "close" && id.rsplit(':').next() == Some(NOTE) {
                out.batch(|em| em.destroy("notification", NOTE));
            }
        }
    }
}

/// One's own devices do this all the time.
fn tell(out: &SharedOut, peer: &Peer) {
    if peer.own {
        return;
    }
    let name = byo_kit::out::clean(&peer.name, 60).replace('\n', " ");
    let props = [
        val("app", "Remote Apps"),
        val("app-id", "org.byo.RemoteApps"),
        val("summary", format!("“{name}” is signed in on this computer")),
        val(
            "body",
            "It can use a terminal and all of your files. You can change this in Devices.",
        ),
    ];
    out.batch(|em| em.upsert("notification", NOTE, &props));
}
