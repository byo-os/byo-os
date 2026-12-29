//! Two devices with real Syncthings, connected through our tunnels. Without Syncthing, there is nothing to test.

use std::collections::HashMap;
use std::fs;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use byo_peers::testing::own_peer;
use byo_transfer::door::{Dial, Error, Peer, What, lock};
use byo_transfer::outside::room;

use super::Which;
use super::model::State;
use super::process::Program;
use crate::afar::Shared;
use crate::config::{Folders, Kept, May, With};
use crate::manager::{self, Do, Handle, Known, Tell};
use crate::tests::Folder;

/// What `byo-devices` does otherwise: streams go to the other device, which hears who they are from.
struct Wire {
    from: Peer,
    to: Arc<Mutex<HashMap<String, Handle>>>,
}

impl Dial for Wire {
    fn open(&self, device: &str, what: What) -> Result<UnixStream, Error> {
        let to = lock(&self.to).get(device).cloned().ok_or(Error::Offline)?;
        let (ours, theirs) = UnixStream::pair()?;
        let from = self.from.clone();
        thread::spawn(move || to.answer(&from, what, theirs));
        Ok(ours)
    }
}

struct Side {
    folders: Arc<Folders>,
    handle: Handle,
    thread: Option<JoinHandle<()>>,
    told: Receiver<Tell>,
    home: PathBuf,
}

impl Side {
    fn new(name: &str, folder: &Folder, all: &Arc<Mutex<HashMap<String, Handle>>>) -> Self {
        let home = folder
            .at(&format!("{name}/home/x"))
            .parent()
            .unwrap()
            .to_owned();
        let list = folder.at(&format!("{name}/folders.toml"));
        let folders = Arc::new(Folders::open(list, home.clone()));
        let wire = Arc::new(Wire {
            from: own_peer(name),
            to: all.clone(),
        });
        let (sender, told) = channel();
        let state = folder.at(&format!("{name}/state"));
        let tell = Box::new(move |tell| drop(sender.send(tell)));
        let (handle, thread) = manager::start(folders.clone(), wire, state, tell);
        lock(all).insert(name.to_lowercase(), handle.clone());
        Self {
            folders,
            handle,
            thread: Some(thread),
            told,
            home,
        }
    }

    fn knows(&self, name: &str) {
        let known = Known {
            peer: own_peer(name),
            is_online: true,
        };
        self.handle.tell(Do::Devices(vec![known]));
    }
}

impl Drop for Side {
    fn drop(&mut self) {
        self.handle.tell(Do::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn wait(what: &str, is_so: impl Fn() -> bool) {
    let begin = Instant::now();
    while !is_so() {
        assert!(
            begin.elapsed() < Duration::from_secs(90),
            "{what} doesn't happen"
        );
        thread::sleep(Duration::from_millis(100));
    }
}

/// Syncthing stops if less than 2 GB are free.
fn roomy() -> Option<PathBuf> {
    let all = [std::env::temp_dir(), "/dev/shm".into()];
    all.into_iter()
        .find(|f| room(f).is_some_and(|r| r > 4_000_000_000))
}

#[test]
fn two_devices() {
    let (Some(program), Some(base)) = (Program::find(), roomy()) else {
        eprintln!("skipped: this needs Syncthing and 4 GB on a disk");
        return;
    };
    assert!(program.is_enough(Which::Own));
    let folder = Folder::within(&base, "sync");
    let all = Arc::default();
    let (one, two) = (
        Side::new("One", &folder, &all),
        Side::new("Two", &folder, &all),
    );
    let photos = one.home.join("Photos");
    fs::create_dir_all(photos.join("code/.git")).unwrap();
    fs::write(photos.join("a.txt"), "hello").unwrap();
    fs::write(photos.join("code/main.rs"), "x").unwrap();
    let with = With {
        to: "own".into(),
        may: May::Change,
    };
    let id = one.folders.share(&photos, None, with).unwrap();
    let copy = two.home.join("Copy");
    fs::create_dir_all(&copy).unwrap();
    let kept = Kept {
        id: id.clone(),
        name: "Photos".into(),
        path: copy.clone(),
        from: "one".into(),
        own: true,
        may: May::Change,
        which: None,
        paused: false,
    };
    two.folders.change(|all| all.kept.push(kept)).unwrap();
    one.knows("Two");
    two.knows("One");
    let shared = Shared {
        id: id.clone(),
        name: "Photos".into(),
        may: May::Change,
        keep: true,
    };
    two.handle
        .tell(Do::Shares("one".into(), Some(vec![shared])));

    let reads = |path: &Path, text: &str| fs::read_to_string(path).is_ok_and(|t| t == text);
    wait("the first copy", || reads(&copy.join("a.txt"), "hello"));
    wait("the state", || {
        two.told.try_iter().any(|tell| match tell {
            Tell::Seen(seen) => seen.get(&id).is_some_and(|s| s.state == State::Current),
            _ => false,
        })
    });
    // Repositories are left out as a whole.
    assert!(!copy.join("code").exists());
    // And back
    fs::write(copy.join("b.txt"), "from two").unwrap();
    wait("a change there", || {
        reads(&photos.join("b.txt"), "from two")
    });

    // Nobody shares it any more. What is there stays, and nothing new comes.
    one.folders.unshare(&id, None).unwrap();
    two.handle.tell(Do::Shares("one".into(), Some(Vec::new())));
    wait("the end", || {
        !copy.join(".stfolder").exists() && !copy.join(".stignore").exists()
    });
    assert!(reads(&copy.join("a.txt"), "hello"));
}
