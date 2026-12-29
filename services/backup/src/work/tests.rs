//! With a real restic, and a real store. Without restic, these only say so.

use std::collections::BTreeSet;
use std::io::{Read as _, Write as _};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::unix::ffi::OsStrExt as _;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize};

use super::*;
use crate::hosting::Stored;
use crate::store::names::Kind as Files;
use crate::store::serve::serve;
use crate::store::shelf::{Shelf, Who};
use crate::testing::Folder;

/// Old versions of restic only know TCP. Returns the port that leads to a socket, for as long as the test runs.
pub(super) fn bridge(socket: &Path) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let socket = socket.to_owned();
    thread::spawn(move || {
        for near in listener.incoming().flatten() {
            let Ok(far) = UnixStream::connect(&socket) else {
                return;
            };
            thread::spawn(move || both(&near, &far));
        }
    });
    port
}

fn both(near: &TcpStream, far: &UnixStream) {
    thread::scope(|scope| {
        scope.spawn(|| {
            let _ = io::copy(&mut &*far, &mut &*near);
            let _ = near.shutdown(Shutdown::Both);
        });
        let _ = io::copy(&mut &*near, &mut &*far);
        let _ = far.shutdown(Shutdown::Both);
    });
}

fn engine(folder: &Path) -> Option<Engine> {
    let program = std::env::var_os("BYO_TEST_RESTIC").map(PathBuf::from);
    let engine = program.or_else(crate::engine::find);
    let engine = engine.and_then(|p| Engine::new(p, &folder.join("cache")).ok());
    if engine.is_none() {
        eprintln!("restic isn't installed, so this isn't tested");
    }
    engine
}

struct Test {
    folder: Folder,
    tools: Tools,
    place: Place,
    password: Password,
    memory: Memory,
}

impl Test {
    /// The disk is the folder `disk`, whose ID is its path.
    fn new(name: &str, dial: Dial) -> Option<Self> {
        let folder = Folder::new(name);
        let path = folder.path();
        for name in ["home/Documents", "home/.cache", "disk", "work"] {
            fs::create_dir_all(path.join(name)).unwrap();
        }
        fs::write(path.join("home/Documents/a.txt"), "one").unwrap();
        fs::write(path.join("home/.cache/a"), "not this").unwrap();
        let tools = Tools {
            engine: engine(path)?,
            dial,
            find_disk: |id| Some(PathBuf::from(id)).filter(|p| p.is_dir()),
            limit: Limit::default(),
            sockets: crate::door::folder().unwrap(),
            folder: path.join("work"),
        };
        let place = Place {
            id: "p".into(),
            name: "Disk".into(),
            kind: Kind::Disk,
            disk: path.join("disk").to_str().unwrap().into(),
            path: "Backups".into(),
            ..Place::default()
        };
        Some(Self {
            folder,
            tools,
            place,
            password: Password::new().unwrap(),
            memory: Memory::default(),
        })
    }

    fn home(&self) -> PathBuf {
        self.folder.path().join("home")
    }

    fn set_up(&mut self) {
        let id = self
            .tools
            .set_up(&self.place, &self.password, &unstoppable());
        self.place.repository = id.unwrap();
    }

    fn backup(&mut self) -> Result {
        let choice = crate::what::Choice {
            home: self.home(),
            ..Default::default()
        };
        let order = Order {
            place: self.place.clone(),
            password: self.password.clone(),
            memory: self.memory.clone(),
            host: "dev1".into(),
            stages: vec![vec![self.home().join("Documents")], vec![self.home()]],
            exclude: choice.patterns(),
            now: Now {
                time: now(),
                ..Now::default()
            },
            sealed: Some("c2VhbGVk".into()),
        };
        let (memory, result) = self.tools.backup(order, &unstoppable(), &|_| ());
        self.memory = memory;
        result
    }

    fn snapshots(&self) -> Vec<Found> {
        self.tools
            .snapshots(&self.place, &self.password, &unstoppable())
            .unwrap()
    }

    fn restore(&self, snapshot: &str, folder: &Path, name: &str) -> PathBuf {
        let to = self.folder.path().join("restored");
        let _ = fs::remove_dir_all(&to);
        fs::create_dir_all(&to).unwrap();
        let from = (snapshot, folder.to_str().unwrap(), name);
        let both = (&self.place, &self.password);
        self.tools
            .restore(both, from, &to, &unstoppable(), |_| ())
            .unwrap();
        to
    }
}

fn nobody() -> Dial {
    Arc::new(|_, _| Err(Error::Offline))
}

#[test]
fn on_a_disk() {
    let Some(mut test) = Test::new("disk", nobody()) else {
        return;
    };
    let documents = test.home().join("Documents");
    let odd = std::ffi::OsStr::from_bytes(b"x[1]*?\\ \n\xff");
    // Not every file system takes any name.
    let has_odd = fs::write(documents.join(odd), "odd").is_ok();
    fs::write(documents.join("x[1]*?.txt"), "stars").unwrap();
    fs::write(documents.join("x1ab.txt"), "no stars").unwrap();
    test.set_up();
    test.backup().unwrap();
    let past = &test.memory.past;
    assert!(past.is_whole && past.last_good > 0 && past.count == 1);
    assert_eq!(test.memory.snapshots.len(), 2);
    fs::write(documents.join("a.txt"), "two").unwrap();
    // Times of snapshots are only known to the second here.
    thread::sleep(Duration::from_millis(1100));
    test.backup().unwrap();
    let all = test.snapshots();
    assert_eq!(all.len(), 3);
    assert!(all[0].is_partial && !all[1].is_partial);

    // The files as they were
    let both = (&test.place, &test.password);
    let stop = unstoppable();
    let list = |folder: &Path| {
        test.tools
            .list(both, &all[1].id, folder.to_str().unwrap(), &stop)
    };
    let names: Vec<_> = list(&test.home())
        .unwrap()
        .iter()
        .map(|n| n.name().to_owned())
        .collect();
    assert_eq!(names, ["Documents"]);
    assert!(matches!(
        list(Path::new("/nothing")),
        Err(Problem::Engine(_))
    ));
    let to = test.restore(&all[1].id, &documents, "a.txt");
    assert_eq!(fs::read_to_string(to.join("a.txt")).unwrap(), "one");
    let to = test.restore(&all[2].id, &documents, "x[1]*?.txt");
    assert_eq!(to.read_dir().unwrap().count(), 1);
    assert_eq!(fs::read_to_string(to.join("x[1]*?.txt")).unwrap(), "stars");
    let to = test
        .restore(&all[2].id, &test.home(), "Documents")
        .join("Documents");
    let count = |folder: &Path| folder.read_dir().unwrap().count();
    assert_eq!(count(&to), count(&documents));
    assert!(!has_odd || fs::read_to_string(to.join(odd)).unwrap() == "odd");
    let pattern = format!("{}/*", crate::engine::escape(documents.to_str().unwrap()));
    let found = test.tools.search(both, "dev1", &pattern, &stop).unwrap();
    assert_eq!(found.len(), 3);
    assert_eq!(
        test.tools.sealed_here(&test.place).as_deref(),
        Some("c2VhbGVk")
    );

    // It isn't connected, but its folder is there: nothing may be made in there.
    let disk = test.folder.path().join("disk");
    fs::rename(&disk, test.folder.path().join("away")).unwrap();
    assert_eq!(test.backup(), Err(Problem::Away));
    fs::create_dir(&disk).unwrap();
    assert_eq!(test.backup(), Err(Problem::Away));
    assert_eq!(count(&disk), 0);
    // Another disk that looks the same
    let id = std::mem::take(&mut test.place.repository);
    test.set_up();
    assert_ne!(std::mem::replace(&mut test.place.repository, id), "");
    assert_eq!(test.backup(), Err(Problem::Other));
}

#[test]
fn care_and_damage() {
    let Some(mut test) = Test::new("care", nobody()) else {
        return;
    };
    test.set_up();
    test.backup().unwrap();
    // All of it is due.
    let long_ago = |past: &mut plan::Past| {
        (past.since, past.count, past.read) = (1, 20, 0);
        (past.forgotten, past.pruned, past.checked, past.tested) = (0, 0, 0, 0);
    };
    long_ago(&mut test.memory.past);
    test.backup().unwrap();
    let past = &test.memory.past;
    assert!(past.forgotten > 0 && past.pruned > 0 && past.checked > 0 && past.tested > 0);
    assert_eq!(past.read, 21);
    // One snapshot is gone, and a pack has changed.
    let folder = test.folder.path().join("disk/Backups");
    let first = folder.join("snapshots").join(&test.snapshots()[0].id);
    fs::remove_file(first).unwrap();
    for entry in fs::read_dir(folder.join("data")).unwrap().flatten() {
        for pack in fs::read_dir(entry.path()).unwrap().flatten() {
            let mut data = fs::read(pack.path()).unwrap();
            data[0] ^= 1;
            let _ = fs::remove_file(pack.path());
            fs::write(pack.path(), data).unwrap();
        }
    }
    long_ago(&mut test.memory.past);
    fs::write(test.home().join("new"), "new").unwrap();
    assert!(test.backup().is_err());
    assert_eq!(test.memory.lost, 1);
}

/// A store in this process, and the way to it
struct Store {
    shelf: Arc<Shelf>,
    /// After so many bytes, a stream ends, as if the network was gone. Then all is well again.
    cut: Arc<AtomicUsize>,
    is_offline: Arc<AtomicBool>,
    damaged: Arc<Mutex<Vec<String>>>,
}

impl Store {
    fn new(folder: &Folder, quota: u64) -> (Self, Dial) {
        let free = |_: &Path| Some((u64::MAX / 2, u64::MAX / 2));
        let shelf = Shelf::open(&folder.path().join("store"), quota, now(), Box::new(free));
        let store = Self {
            shelf: Arc::new(shelf.unwrap()),
            cut: Arc::new(AtomicUsize::new(usize::MAX)),
            is_offline: Arc::default(),
            damaged: Arc::default(),
        };
        let (shelf, cut) = (store.shelf.clone(), store.cut.clone());
        let (is_offline, damaged) = (store.is_offline.clone(), store.damaged.clone());
        let dial: Dial = Arc::new(move |device: &str, want: &Want| {
            assert_eq!(device, "friend");
            if is_offline.load(Ordering::Relaxed) {
                return Err(Error::Offline);
            }
            let (ours, theirs) = UnixStream::pair()?;
            let who = match want {
                Want::Info => {
                    let info = Info {
                        damaged: damaged.lock().unwrap().clone(),
                        stores: vec![Stored::default()],
                        ..Info::default()
                    };
                    (&theirs).write_all(&serde_json::to_vec(&info).unwrap())?;
                    return Ok(ours);
                }
                Want::Keep => {
                    thread::spawn(move || {
                        let mut text = String::new();
                        (&theirs).read_to_string(&mut text).unwrap();
                        (&theirs).write_all(b"ok").unwrap();
                    });
                    return Ok(ours);
                }
                Want::Sealed(_) => return Ok(ours),
                Want::Space => {
                    (&theirs).write_all(b"ok")?;
                    return Ok(ours);
                }
                Want::Files(of) => Who {
                    device: if of.is_empty() { "laptop" } else { of }.to_owned(),
                    write: of.is_empty(),
                },
            };
            let shelf = shelf.clone();
            let left = cut.clone();
            thread::spawn(move || {
                let far = Cut {
                    stream: theirs,
                    left,
                };
                let _ = serve(&shelf, &who, far);
            });
            Ok(ours)
        });
        (store, dial)
    }
}

/// A stream that is lost after some bytes
struct Cut {
    stream: UnixStream,
    left: Arc<AtomicUsize>,
}

impl io::Read for Cut {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = (&self.stream).read(buffer)?;
        let left = self.left.load(Ordering::Relaxed);
        if left == usize::MAX {
            return Ok(count);
        }
        if left <= count {
            self.left.store(usize::MAX, Ordering::Relaxed);
            return Err(io::ErrorKind::ConnectionReset.into());
        }
        self.left.store(left - count, Ordering::Relaxed);
        Ok(count)
    }
}

impl io::Write for Cut {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        (&self.stream).write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn at_a_friend(name: &str, quota: u64) -> Option<(Test, Store, Folder)> {
    let folder = Folder::new(name);
    let (store, dial) = Store::new(&folder, quota);
    let mut test = Test::new(name, dial)?;
    test.place = Place {
        kind: Kind::Device,
        device: "friend".into(),
        person: "ben".into(),
        disk: String::new(),
        path: String::new(),
        ..test.place
    };
    Some((test, store, folder))
}

#[test]
fn at_a_store_with_a_bad_network() {
    let Some((mut test, store, folder)) = at_a_friend("bad-network", 1 << 30) else {
        return;
    };
    // The first try is lost before anything is there.
    store.is_offline.store(true, Ordering::Relaxed);
    let result = test
        .tools
        .set_up(&test.place, &test.password, &unstoppable());
    assert_eq!(result, Err(Problem::Link(Error::Offline)));
    store.is_offline.store(false, Ordering::Relaxed);
    test.set_up();
    let mut data = vec![0; 20_000_000];
    getrandom::fill(&mut data).unwrap();
    fs::write(test.home().join("Documents/large"), &data).unwrap();
    // In the middle of a pack
    store.cut.store(3_000_000, Ordering::Relaxed);
    test.backup().unwrap();
    assert_eq!(store.cut.load(Ordering::Relaxed), usize::MAX);
    let to = test.restore(
        &test.snapshots()[1].id,
        &test.home().join("Documents"),
        "large",
    );
    assert!(fs::read(to.join("large")).unwrap() == data);

    // Who made it isn't in there, and neither is the password.
    let mut folders = vec![folder.path().join("store")];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            if entry.path().is_dir() {
                folders.push(entry.path());
                continue;
            }
            let text = fs::read(entry.path()).unwrap();
            if entry.path().parent().is_some_and(|p| p.ends_with("keys")) {
                let key: serde_json::Value = serde_json::from_slice(&text).unwrap();
                assert_eq!(
                    (&key["username"], &key["hostname"]),
                    (&"byo".into(), &"byo".into())
                );
            }
            let password = test.password.text().as_bytes();
            assert!(!text.windows(password.len()).any(|w| w == password));
        }
    }

    // Someone who may only read can do nothing else.
    let other = Place {
        of: "laptop".into(),
        read_only: true,
        ..test.place.clone()
    };
    let stop = unstoppable();
    assert_eq!(
        test.tools
            .snapshots(&other, &test.password, &stop)
            .unwrap()
            .len(),
        2
    );
    let wrong = Password::new().unwrap();
    let result = test.tools.snapshots(&other, &wrong, &stop);
    assert_eq!(result, Err(Problem::Engine(Trouble::WrongPassword)));
}

#[test]
fn someone_deletes_everything() {
    let Some((mut test, store, _folder)) = at_a_friend("attack", 1 << 30) else {
        return;
    };
    test.set_up();
    test.backup().unwrap();
    let before: BTreeSet<String> = test.memory.snapshots.keys().cloned().collect();
    store.shelf.look(now() + 100_000);
    // With the password, on this computer
    let stop = unstoppable();
    let reached = test
        .tools
        .reach(&test.place, &test.password, &stop)
        .unwrap();
    let ids: Vec<String> = before.iter().cloned().collect();
    test.tools
        .engine
        .forget(&reached.repo, &ids, &stop)
        .unwrap();
    test.tools.engine.prune(&reached.repo, true, &stop).unwrap();
    drop(reached);
    assert!(test.snapshots().is_empty());
    test.backup().unwrap();
    assert_eq!(test.memory.lost, 2);
    // The friend brings it back.
    store.shelf.undo("laptop", 1).unwrap();
    let after = test.snapshots();
    assert!(before.iter().all(|id| after.iter().any(|f| f.id == *id)));
    let to = test.restore(&ids[0], &test.home().join("Documents"), "a.txt");
    assert_eq!(fs::read_to_string(to.join("a.txt")).unwrap(), "one");
}

#[test]
fn a_store_that_is_full() {
    let Some((mut test, store, _folder)) = at_a_friend("full", 2_000_000) else {
        return;
    };
    test.set_up();
    let mut data = vec![0; 30_000_000];
    getrandom::fill(&mut data).unwrap();
    fs::write(test.home().join("large"), &data).unwrap();
    // Newer versions know at once that trying again makes no sense. Older ones try for a quarter of an hour.
    if test.tools.engine.version < crate::engine::Version(0, 18, 1) {
        return;
    }
    assert_eq!(test.backup(), Err(Problem::Engine(Trouble::Full)));
    // The first step fits, and is there.
    assert_eq!(test.memory.past.stage, 1);
    fs::remove_file(test.home().join("large")).unwrap();
    assert!(
        store
            .shelf
            .list(
                &Who {
                    device: "laptop".into(),
                    write: false
                },
                Files::Locks
            )
            .is_empty()
    );
}
