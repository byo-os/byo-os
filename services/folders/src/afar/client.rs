//! What other devices share with this one, as places in Files. For each device that is there, a thread keeps a stream open
//! that says what is shared, and another one for the files if anything is.

use std::collections::HashMap;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use byo_kit::out::SharedOut;
use byo_kit::tr;
use byo_peers::Backoff;
use byo_remote::place;
use byo_remote::sftp::Sftp;
use byo_remote::source::{Look, Source};
use byo_transfer::door::{self, Dial, Error, What, is_id, key_of, lock};
use byo_transfer::names::{clean, is_possible};

use super::{MOST_SHOWN, News, Shared, Shown, Want};
use crate::config::May;

pub const SCHEME: &str = "shared";
/// Its folders stay in Files for so long after a device is gone, as it is often back soon.
const PATIENCE: Duration = Duration::from_secs(60);
/// Nobody shares more folders than that.
const MOST: usize = 1000;

/// How a device is called in places, which can't have its own ID, as that is too long
pub fn key(device: &str) -> String {
    format!("d{}", key_of(&[device]))
}

/// The place of a folder that a device shares
pub fn place_of(device: &str, name: &str) -> String {
    place::of_scheme(SCHEME, &key(device), &format!("/{name}"))
}

pub fn source(out: SharedOut) -> Source {
    let look = Look {
        scheme: SCHEME,
        icon: byo_kit::types::folder_for("remote"),
        note: tr!("Shared folders"),
        // They go to the trash there as a whole.
        removes_folders: true,
    };
    Source::with(out, look)
}

/// A device that is there now
#[derive(Debug, Clone, PartialEq)]
pub struct Online {
    pub id: String,
    /// What people see
    pub name: String,
    /// In milliseconds
    pub latency: Option<u32>,
}

struct Device {
    now: Online,
    is_over: AtomicBool,
    shown: Mutex<Vec<String>>,
    stream: Mutex<Option<UnixStream>>,
}

impl Device {
    fn is_over(&self) -> bool {
        self.is_over.load(Ordering::SeqCst)
    }

    fn end(&self) {
        self.is_over.store(true, Ordering::SeqCst);
        if let Some(stream) = &*lock(&self.stream) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn say_shown(&self) {
        let shown = Shown(lock(&self.shown).clone());
        if let Some(stream) = &mut *lock(&self.stream) {
            let _ = door::write(stream, &shown);
        }
    }
}

type Tell = Box<dyn Fn(&str, Option<Vec<Shared>>) + Send + Sync>;

pub struct Afar {
    pub source: Source,
    dial: Arc<dyn Dial>,
    devices: Mutex<HashMap<String, Arc<Device>>>,
    /// Hears what each device shares, or nothing if nobody knows.
    tell: Tell,
}

/// What all of it together allows in Files. The other side checks it for each folder.
fn can(all: &[Shared]) -> &'static str {
    match all.iter().map(|s| s.may).max() {
        Some(May::Change) => "read write make move remove",
        Some(May::Add) => "read write make",
        _ => "read",
    }
}

impl Afar {
    pub fn new(source: Source, dial: Arc<dyn Dial>, tell: Tell) -> Arc<Self> {
        Arc::new(Self {
            source,
            dial,
            devices: Mutex::default(),
            tell,
        })
    }

    /// These devices are there now, and no others.
    pub fn set_online(self: &Arc<Self>, all: Vec<Online>) {
        let mut devices = lock(&self.devices);
        devices.retain(|id, device| {
            let stays = all.iter().any(|o| o.id == *id);
            if !stays {
                device.end();
            }
            stays
        });
        for now in all {
            devices.entry(now.id.clone()).or_insert_with(|| {
                let device = Arc::new(Device {
                    now,
                    is_over: AtomicBool::new(false),
                    shown: Mutex::default(),
                    stream: Mutex::default(),
                });
                let (afar, new) = (self.clone(), device.clone());
                thread::spawn(move || afar.run(&new));
                device
            });
        }
    }

    /// The places that someone looks at
    pub fn set_shown(&self, places: &[&str]) {
        let places = places.iter().filter_map(|p| place::split_scheme(SCHEME, p));
        let places: Vec<(&str, &str)> = places.collect();
        for device in lock(&self.devices).values() {
            let key = key(&device.now.id);
            let here = places.iter().filter(|(d, path)| *d == key && *path != "/");
            let here: Vec<String> = here
                .map(|(_, p)| (*p).to_owned())
                .take(MOST_SHOWN)
                .collect();
            let mut shown = lock(&device.shown);
            if *shown != here {
                *shown = here;
                drop(shown);
                let device = device.clone();
                thread::spawn(move || device.say_shown());
            }
        }
    }

    fn run(&self, device: &Device) {
        let key = key(&device.now.id);
        let mut backoff = Backoff::new();
        while !device.is_over() {
            let (lasted, result) = self.session(device, &key);
            lock(&device.stream).take();
            self.source.lose(&key);
            if let Err(e) = result {
                tracing::debug!("no shared folders of {}: {e}", device.now.id);
                // It is asked again when it comes back. One that was reported as lost may be here all the time, and nothing
                // says when it is found. Asking for it costs nothing, as the answer is from this computer.
                if !e.can_pass() && e != Error::ReportedLost {
                    break;
                }
            }
            let pause = Instant::now() + backoff.ended(lasted);
            while !device.is_over() && Instant::now() < pause {
                thread::sleep(Duration::from_millis(200));
            }
        }
        if device.is_over() {
            thread::sleep(PATIENCE);
        }
        let is_back = {
            let devices = lock(&self.devices);
            let known = devices.get(&device.now.id);
            known.is_some_and(|k| !std::ptr::eq(&**k, device))
        };
        if !is_back {
            self.source.disconnect(&key);
            (self.tell)(&device.now.id, None);
        }
    }

    /// Returns for how long there was a connection, too. Looking for the device doesn't count, which can also take long.
    fn session(&self, device: &Device, key: &str) -> (Duration, Result<(), Error>) {
        match self.dial.open(&device.now.id, What::Shares) {
            Ok(stream) => {
                let since = Instant::now();
                let result = self.talk(device, key, stream);
                (since.elapsed(), result)
            }
            Err(e) => (Duration::ZERO, Err(e)),
        }
    }

    fn talk(&self, device: &Device, key: &str, mut stream: UnixStream) -> Result<(), Error> {
        door::write(&mut stream, &Want::News)?;
        *lock(&device.stream) = Some(stream.try_clone()?);
        if device.is_over() {
            return Ok(());
        }
        device.say_shown();
        let is_open = Arc::new(AtomicBool::new(true));
        let result = self.listen(device, key, &mut stream, &is_open);
        is_open.store(false, Ordering::SeqCst);
        let _ = stream.shutdown(Shutdown::Both);
        result
    }

    fn listen(
        &self,
        device: &Device,
        key: &str,
        stream: &mut UnixStream,
        is_open: &Arc<AtomicBool>,
    ) -> Result<(), Error> {
        let mut has_files = false;
        loop {
            match door::read(stream)? {
                News::Shares(mut all) => {
                    all.truncate(MOST);
                    all.retain(|s| {
                        is_id(&s.id) && is_possible(&s.name) && clean(&s.name) == s.name
                    });
                    if all.is_empty() {
                        self.source.disconnect(key);
                        has_files = false;
                    } else if !has_files {
                        let files = self.open_files(&device.now.id, stream, is_open)?;
                        let (name, latency) = (&device.now.name, device.now.latency);
                        self.source.connect(key, name, "/", files, latency);
                        has_files = true;
                    } else {
                        self.source.changed(key, &[]);
                    }
                    if has_files {
                        self.source.set_can(key, can(&all));
                    }
                    (self.tell)(&device.now.id, Some(all));
                }
                News::Changed(paths) => {
                    let paths = paths.iter().take(MOST_SHOWN);
                    let paths: Vec<String> = paths.filter_map(|p| place::clean(p)).collect();
                    if has_files && !paths.is_empty() {
                        self.source.changed(key, &paths);
                    }
                }
            }
        }
    }

    fn open_files(
        &self,
        device: &str,
        news: &UnixStream,
        is_open: &Arc<AtomicBool>,
    ) -> Result<Arc<Sftp>, Error> {
        let mut stream = self.dial.open(device, What::Shares)?;
        door::write(&mut stream, &Want::Files)?;
        let files = Arc::new(Sftp::start(stream.try_clone()?, stream.try_clone()?)?);
        // If one of them ends, so does the other, and both are opened again.
        let (watched, news, is_open) = (files.clone(), news.try_clone()?, is_open.clone());
        thread::spawn(move || {
            while is_open.load(Ordering::SeqCst) && !watched.is_over() {
                thread::sleep(Duration::from_millis(500));
            }
            let _ = news.shutdown(Shutdown::Both);
            let _ = stream.shutdown(Shutdown::Both);
        });
        Ok(files)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use byo_kit::out::{test_out, val};
    use byo_peers::testing::own_peer;

    use super::*;
    use crate::afar::notices;
    use crate::afar::used::Used;
    use crate::config::{Folders, With};
    use crate::tests::Folder;

    /// A device whose streams all go to `folders`
    struct Other {
        folders: Arc<Folders>,
        ends: Mutex<Vec<UnixStream>>,
    }

    impl Dial for Other {
        fn open(&self, _: &str, _: What) -> Result<UnixStream, Error> {
            let (ours, theirs) = UnixStream::pair()?;
            lock(&self.ends).push(theirs.try_clone()?);
            let folders = self.folders.clone();
            thread::spawn(move || {
                let used = Used::new(|_| ());
                notices::answer(&own_peer("Laptop"), &folders, &used, theirs);
            });
            Ok(ours)
        }
    }

    /// Finds a device only the third time, and takes a while each time.
    struct Far {
        tries: Mutex<u32>,
        ends: Mutex<Vec<UnixStream>>,
    }

    const WHILE: Duration = Duration::from_millis(50);

    impl Dial for Far {
        fn open(&self, _: &str, _: What) -> Result<UnixStream, Error> {
            thread::sleep(WHILE);
            let mut tries = lock(&self.tries);
            *tries += 1;
            if *tries < 3 {
                return Err(Error::ReportedLost);
            }
            let (ours, theirs) = UnixStream::pair()?;
            lock(&self.ends).push(theirs);
            Ok(ours)
        }
    }

    fn far() -> (Arc<Far>, Arc<Afar>) {
        let far = Arc::new(Far {
            tries: Mutex::default(),
            ends: Mutex::default(),
        });
        let afar = Afar::new(source(test_out().0), far.clone(), Box::new(|_, _| ()));
        (far, afar)
    }

    fn laptop() -> Online {
        Online {
            id: "laptop".into(),
            name: "Laptop".into(),
            latency: None,
        }
    }

    #[test]
    fn only_a_connection_counts_as_success() {
        let (far, afar) = far();
        let device = Device {
            now: laptop(),
            is_over: AtomicBool::new(false),
            shown: Mutex::default(),
            stream: Mutex::default(),
        };
        // It took a while to find out that it isn't there, which must not make the next pause a short one.
        for _ in 0..2 {
            let (lasted, result) = afar.session(&device, "dkey");
            assert!(lasted.is_zero() && result == Err(Error::ReportedLost));
        }
        let ending = {
            let far = far.clone();
            thread::spawn(move || {
                let begin = Instant::now();
                while lock(&far.ends).is_empty() {
                    assert!(begin.elapsed() < Duration::from_secs(10));
                    thread::sleep(Duration::from_millis(5));
                }
                thread::sleep(WHILE);
                lock(&far.ends).clear();
            })
        };
        let (lasted, _) = afar.session(&device, "dkey");
        assert!(lasted >= WHILE / 2, "{lasted:?}");
        ending.join().unwrap();
    }

    #[test]
    fn a_device_that_is_found_again() {
        let (far, afar) = far();
        afar.set_online(vec![laptop()]);
        let begin = Instant::now();
        while lock(&far.ends).is_empty() {
            assert!(begin.elapsed() < Duration::from_secs(20));
            thread::sleep(Duration::from_millis(20));
        }
        afar.set_online(Vec::new());
    }

    #[test]
    fn what_another_device_shares() {
        let folder = Folder::new("afar");
        let home = folder.at("home");
        fs::create_dir_all(home.join("Photos")).unwrap();
        let folders = Arc::new(Folders::open(folder.at("folders.toml"), home.clone()));
        let other = Arc::new(Other {
            folders: folders.clone(),
            ends: Mutex::default(),
        });
        let (out, take) = test_out();
        let known = Arc::new(Mutex::new(Vec::new()));
        let tell = {
            let known = known.clone();
            Box::new(move |_: &str, all: Option<Vec<Shared>>| {
                *lock(&known) = all.unwrap_or_default()
            })
        };
        let afar = Afar::new(source(out), other.clone(), tell);
        let mut said = String::new();
        let mut wait = |text: &str| {
            let begin = Instant::now();
            said.clear();
            while !said.contains(text) {
                assert!(
                    begin.elapsed() < Duration::from_secs(10),
                    "no {text}: {said}"
                );
                thread::sleep(Duration::from_millis(5));
                said.push_str(&take());
            }
        };
        let office = Online {
            id: "office".into(),
            name: "Office".into(),
            latency: Some(5),
        };
        afar.set_online(vec![office]);
        // Nothing is shared yet, so nothing is shown.
        let with = |may| With {
            to: "own".into(),
            may,
        };
        folders
            .share(&home.join("Photos"), None, with(May::View))
            .unwrap();
        wait("can=read");
        assert_eq!(lock(&known)[0].name, "Photos");
        let place = place_of("office", "Photos");
        fs::write(home.join("Photos/a"), "a").unwrap();
        let props = [val("place", place.clone())];
        afar.source
            .answer("list", 1, &props, afar.source.job(&props));
        wait("f 1 ");
        folders
            .share(&home.join("Photos"), None, with(May::Change))
            .unwrap();
        wait("move remove");
        // Someone looks at it, and something changes.
        afar.set_shown(&[&place]);
        let is_changed = Arc::new(AtomicBool::new(false));
        let changing = {
            let (is_changed, path) = (is_changed.clone(), home.join("Photos/b"));
            thread::spawn(move || {
                while !is_changed.load(Ordering::SeqCst) {
                    let _ = fs::write(&path, "b");
                    thread::sleep(Duration::from_millis(50));
                }
            })
        };
        wait(&format!("changed={place}"));
        is_changed.store(true, Ordering::SeqCst);
        changing.join().unwrap();
        // It comes back after a lost connection.
        for end in lock(&other.ends).drain(..) {
            let _ = end.shutdown(Shutdown::Both);
        }
        wait("+file-mount");
        let id = folders.all().folders[0].id.clone();
        folders.unshare(&id, None).unwrap();
        wait("-file-mount");
    }
}
