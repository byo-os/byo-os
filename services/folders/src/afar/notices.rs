//! Telling others what is shared with them, and when something is different in what they look at. SFTP can't do that.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

use byo_kit::watch::Watch;
use byo_transfer::door::{self, Peer};

use super::server::{is_hidden, real_folder};
use super::used::Used;
use super::{MOST_SHOWN, News, Shared, Shown};
use crate::config::Folders;
use crate::sync::plan::can_keep;

/// Many changes at once are one for the others.
const PAUSE: Duration = Duration::from_millis(300);

enum Heard {
    /// Something else is shared now.
    Folders,
    Shown(Vec<String>),
    /// Nobody knows which if there are none.
    Files(Vec<PathBuf>),
    End,
}

/// What someone can see now
fn shared(folders: &Folders, peer: &Peer) -> Vec<Shared> {
    let all = folders.of(peer).into_iter();
    let all = all.filter(|(f, _)| folders.root(&f.path).is_some());
    all.map(|(f, may)| Shared {
        keep: can_keep(&f, may),
        id: f.id,
        name: f.name,
        may,
    })
    .collect()
}

pub fn serve(peer: &Peer, folders: &Folders, mut stream: UnixStream) -> io::Result<()> {
    let (sender, heard) = channel();
    let listener = sender.clone();
    folders.listen(move || listener.send(Heard::Folders).is_ok());
    let files = sender.clone();
    let mut watch = Watch::new(move |paths| {
        let _ = files.send(Heard::Files(paths));
    });
    let mut from = stream.try_clone()?;
    let reader = thread::spawn(move || {
        while let Ok(Shown(paths)) = door::read(&mut from) {
            if sender.send(Heard::Shown(paths)).is_err() {
                return;
            }
        }
        let _ = sender.send(Heard::End);
    });
    // What is looked at, as the other side calls it, and where it is
    let mut shown: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut said = None;
    let mut changed: BTreeSet<String> = BTreeSet::new();
    let mut since: Option<Instant> = None;
    let result = loop {
        let now = shared(folders, peer);
        if said.as_ref() != Some(&now) {
            if let Err(e) = door::write(&mut stream, &News::Shares(now.clone())) {
                break Err(e);
            }
            // It could lead elsewhere now, or not be theirs any more.
            shown.retain(|path, real| real_folder(folders, peer, path).as_ref() == Some(real));
            said = Some(now);
        }
        let wait = match since {
            Some(since) => PAUSE.saturating_sub(since.elapsed()),
            None => Duration::from_secs(60),
        };
        match heard.recv_timeout(wait) {
            Ok(Heard::Folders) => {}
            Ok(Heard::Shown(paths)) => {
                let mut new = BTreeMap::new();
                for path in paths.into_iter().take(MOST_SHOWN) {
                    if let Some(real) = real_folder(folders, peer, &path) {
                        new.insert(path, real);
                    }
                }
                if let Some(watch) = &mut watch {
                    let before: BTreeSet<_> = shown.values().cloned().collect();
                    let after: BTreeSet<_> = new.values().cloned().collect();
                    before.difference(&after).for_each(|p| watch.forget(p));
                    after.difference(&before).for_each(|p| watch.folder(p));
                }
                shown = new;
            }
            Ok(Heard::Files(paths)) => {
                let is_in = |real: &PathBuf| {
                    let mut seen = paths.iter().filter(|p| !is_hidden(p));
                    paths.is_empty() || seen.any(|p| p.parent() == Some(real) || p == real)
                };
                let here = shown.iter().filter(|(_, real)| is_in(real));
                changed.extend(here.map(|(path, _)| path.clone()));
                if !changed.is_empty() {
                    since.get_or_insert_with(Instant::now);
                }
            }
            Ok(Heard::End) | Err(RecvTimeoutError::Disconnected) => break Ok(()),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if since.is_some_and(|s| s.elapsed() >= PAUSE) {
            since = None;
            let changed = std::mem::take(&mut changed).into_iter().collect();
            if let Err(e) = door::write(&mut stream, &News::Changed(changed)) {
                break Err(e);
            }
        }
    };
    let _ = stream.shutdown(Shutdown::Both);
    drop(heard);
    let _ = reader.join();
    result
}

/// A stream of the service `folder` that someone has opened
pub fn answer(peer: &Peer, folders: &Arc<Folders>, used: &Used, mut stream: UnixStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    let want = door::read(&mut stream);
    let _ = stream.set_read_timeout(None);
    let result = match want {
        Ok(super::Want::Files) => super::server::serve(peer, folders, used, stream),
        Ok(super::Want::News) => serve(peer, folders, stream),
        Err(e) => Err(e),
    };
    if let Err(e) = result {
        tracing::debug!("a stream for shared folders has ended: {e}");
    }
}
