use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use byo_peers::testing::own_peer;

use super::incoming::Inbox;
use super::outgoing::{Around, Outbox, Phase, To, Waits, write_part};
use super::*;
use crate::door::{self, Dial, Error, Peer, What, lock};

pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new(name: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("byo-transfer-{name}-{}-{next}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn at(&self, path: &str) -> PathBuf {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// All files in a folder with what is in them, by their paths
fn tree(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut all = BTreeMap::new();
    let mut open = vec![folder.to_owned()];
    while let Some(here) = open.pop() {
        for entry in fs::read_dir(here).unwrap().flatten() {
            let path = entry.path();
            let name = path.strip_prefix(folder).unwrap().display().to_string();
            if path.is_symlink() {
                continue;
            } else if path.is_dir() {
                open.push(path);
                all.insert(name + "/", Vec::new());
            } else {
                all.insert(name, fs::read(path).unwrap());
            }
        }
    }
    all
}

fn noise(length: usize, seed: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 32) as u8
    };
    (0..length).map(|_| next()).collect()
}

/// Another device, which may be off, and to which connections can break
struct There {
    inbox: Mutex<Option<Arc<Inbox>>>,
    peer: Peer,
    /// After so many bytes in one direction, all is cut.
    budget: AtomicU64,
    /// All that was sent with files in it
    sent: AtomicU64,
    ends: Mutex<Vec<UnixStream>>,
    /// Why there are no streams to it
    refusal: Mutex<Option<Error>>,
    /// The next stream with files leads to nobody, and never ends by itself.
    is_deaf: AtomicBool,
    deaf: Mutex<Vec<UnixStream>>,
}

impl There {
    fn new(inbox: Inbox, peer: Peer) -> Arc<Self> {
        Arc::new(Self {
            inbox: Mutex::new(Some(Arc::new(inbox))),
            peer: Peer {
                feature: "send".into(),
                ..peer
            },
            budget: AtomicU64::new(u64::MAX),
            sent: AtomicU64::new(0),
            ends: Mutex::default(),
            refusal: Mutex::default(),
            is_deaf: AtomicBool::new(false),
            deaf: Mutex::default(),
        })
    }

    fn cut(&self) {
        for end in lock(&self.ends).drain(..) {
            let _ = end.shutdown(Shutdown::Both);
        }
    }

    fn inbox(&self) -> Arc<Inbox> {
        lock(&self.inbox).clone().unwrap()
    }
}

struct Line(Arc<There>);

impl Dial for Line {
    fn open(&self, _: &str, what: What) -> Result<UnixStream, Error> {
        let there = self.0.clone();
        if let Some(error) = lock(&there.refusal).clone() {
            return Err(error);
        }
        let inbox = lock(&there.inbox).clone().ok_or(Error::Offline)?;
        let (ours, near) = UnixStream::pair()?;
        if what == What::Files && there.is_deaf.swap(false, Ordering::SeqCst) {
            lock(&there.deaf).push(near);
            return Ok(ours);
        }
        let (far, theirs) = UnixStream::pair()?;
        {
            let mut ends = lock(&there.ends);
            ends.push(near.try_clone()?);
            ends.push(far.try_clone()?);
        }
        for (mut from, mut to, counts) in [
            (near.try_clone()?, far.try_clone()?, what == What::Files),
            (far, near, false),
        ] {
            let there = there.clone();
            thread::spawn(move || {
                let mut part = vec![0; 60_000];
                while let Ok(count @ 1..) = from.read(&mut part) {
                    if counts {
                        there.sent.fetch_add(count as u64, Ordering::SeqCst);
                    }
                    let left = there.budget.load(Ordering::SeqCst);
                    if left < count as u64 {
                        there.budget.store(u64::MAX, Ordering::SeqCst);
                        let _ = to.write_all(&part[..left as usize]);
                        there.cut();
                        return;
                    }
                    if left != u64::MAX {
                        there.budget.fetch_sub(count as u64, Ordering::SeqCst);
                    }
                    if to.write_all(&part[..count]).is_err() {
                        break;
                    }
                }
                let _ = to.shutdown(Shutdown::Write);
            });
        }
        thread::spawn(move || inbox.serve(&there.peer, theirs));
        Ok(ours)
    }
}

fn inbox(folder: &Folder) -> Inbox {
    let (state, to) = (folder.at("state/in"), folder.at("got"));
    fs::create_dir_all(&to).unwrap();
    let room = Box::new(|_: &Path| Some(u64::MAX));
    Inbox::open(state, to, Box::new(|p| p.own), room, Box::new(|| ()))
}

struct Both {
    folder: Folder,
    there: Arc<There>,
    outbox: Arc<Outbox>,
}

fn online() -> Around {
    Around {
        online: BTreeMap::from([("office".to_owned(), String::new())]),
        near: String::new(),
        is_metered: false,
    }
}

impl Both {
    fn new(peer: Peer) -> Self {
        let folder = Folder::new("send");
        let there = There::new(inbox(&folder), peer);
        let dial = Arc::new(Line(there.clone()));
        let outbox = Outbox::open(folder.at("state/out"), dial, Box::new(|| ()));
        outbox.set_around(online());
        Self {
            folder,
            there,
            outbox,
        }
    }

    fn send(&self, names: &[&str]) -> String {
        let paths = names.iter().map(|n| self.folder.at(n)).collect();
        let to = To::Device("office".into());
        self.outbox.send(to, paths, String::new(), None, None)
    }

    fn view(&self, id: &str) -> outgoing::View {
        let views = self.outbox.views();
        views.into_iter().find(|v| v.id == id).unwrap()
    }

    #[track_caller]
    fn wait(&self, id: &str, is_right: impl Fn(&outgoing::View) -> bool) {
        let begin = Instant::now();
        while !is_right(&self.view(id)) {
            let view = self.view(id);
            assert!(begin.elapsed() < Duration::from_secs(30), "{view:?}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[track_caller]
    fn is_done(&self, id: &str) {
        self.wait(id, |v| v.phase == Phase::Done);
    }

    fn got(&self) -> BTreeMap<String, Vec<u8>> {
        tree(&self.folder.at("got"))
    }
}

#[test]
fn files_and_folders() {
    let both = Both::new(own_peer("Laptop"));
    let large = noise(9_000_000, 1);
    fs::write(both.folder.at("from/Photos/large.bin"), &large).unwrap();
    fs::write(both.folder.at("from/Photos/a/b.txt"), "small").unwrap();
    fs::write(both.folder.at("from/Photos/empty"), "").unwrap();
    fs::create_dir_all(both.folder.at("from/Photos/nothing in it")).unwrap();
    fs::write(both.folder.at("from/plan.txt"), "1.").unwrap();
    std::os::unix::fs::symlink("/etc", both.folder.at("from/Photos/link")).unwrap();
    let id = both.send(&["from/Photos", "from/plan.txt"]);
    both.is_done(&id);
    let wanted = tree(&both.folder.at("from"));
    assert!(both.got() == wanted);
    assert_eq!(both.view(&id).left_out, 1);
    // The same again gets other names, and replaces nothing.
    let id = both.send(&["from/plan.txt"]);
    both.is_done(&id);
    assert_eq!(both.got()["plan 2.txt"], b"1.");
    let views = both.there.inbox().views();
    assert!(views.iter().all(|v| v.answer == Answer::Finished));
    assert!(
        views
            .iter()
            .any(|v| v.got == [both.folder.at("got/plan 2.txt")])
    );
}

#[test]
fn a_device_that_was_reported_as_lost() {
    let both = Both::new(own_peer("Laptop"));
    fs::write(both.folder.at("from/plan.txt"), "1.").unwrap();
    *lock(&both.there.refusal) = Some(Error::ReportedLost);
    let id = both.send(&["from/plan.txt"]);
    both.wait(&id, |v| Error::of(&v.problem) == Error::ReportedLost);
    assert_eq!(both.view(&id).phase, Phase::Sending);
    // Someone has found it.
    *lock(&both.there.refusal) = None;
    both.is_done(&id);
    assert_eq!(both.view(&id).problem, "");
}

#[test]
fn cut_anywhere() {
    let both = Both::new(own_peer("Laptop"));
    let sizes = [6_000_000, 0, 1, 4_194_304, 70_000, 70_000];
    let mut bytes = 0;
    for (i, size) in sizes.into_iter().enumerate() {
        let path = both.folder.at(&format!("from/All/{i}.bin"));
        fs::write(path, noise(size, i as u64)).unwrap();
        bytes += size as u64;
    }
    let wanted = tree(&both.folder.at("from/All"));
    for round in 0..40u64 {
        both.there.sent.store(0, Ordering::SeqCst);
        // Some right at the start, in each of the messages, and others somewhere in the files
        let after = match round {
            0..15 => round * 60,
            _ => (round * 7_919_191) % bytes,
        };
        both.there.budget.store(after, Ordering::SeqCst);
        let id = both.send(&["from/All"]);
        both.is_done(&id);
        let got = both.folder.at("got/All");
        assert!(tree(&got) == wanted, "{round}");
        // What was there isn't sent again, except for what each stream was at, and what was in between.
        let most = bytes + STREAMS as u64 * (CHUNK + 1_000_000);
        let sent = both.there.sent.load(Ordering::SeqCst);
        assert!(sent <= most, "{round}: {sent} of {bytes}");
        fs::remove_dir_all(got).unwrap();
        both.there.budget.store(u64::MAX, Ordering::SeqCst);
        assert_eq!(both.got().len(), 0, "{round}");
    }
}

#[test]
fn a_restart_of_either_side() {
    let mut both = Both::new(own_peer("Laptop"));
    let data = noise(30_000_000, 3);
    fs::write(both.folder.at("from/a.bin"), &data).unwrap();
    both.there.budget.store(17_000_000, Ordering::SeqCst);
    let id = both.send(&["from/a.bin"]);
    // Everything is off after that.
    while both.there.budget.load(Ordering::SeqCst) != u64::MAX {
        thread::sleep(Duration::from_millis(1));
    }
    both.outbox.pause(&id, true);
    *lock(&both.there.inbox) = None;
    both.there.cut();
    thread::sleep(Duration::from_millis(200));
    *lock(&both.there.inbox) = Some(Arc::new(inbox(&both.folder)));
    let views = both.there.inbox().views();
    assert_eq!((views.len(), views[0].answer), (1, Answer::Accepted));
    let dial = Arc::new(Line(both.there.clone()));
    let old = std::mem::replace(
        &mut both.outbox,
        Outbox::open(both.folder.at("state/out"), dial, Box::new(|| ())),
    );
    both.outbox.set_around(online());
    assert!(both.view(&id).is_paused);
    let before = both.there.sent.swap(0, Ordering::SeqCst);
    both.outbox.pause(&id, false);
    both.is_done(&id);
    assert!(both.got()["a.bin"] == data);
    let again = both.there.sent.load(Ordering::SeqCst);
    assert!(
        before + again < 30_000_000 + 5 * CHUNK,
        "{before} and {again}"
    );
    drop(old);
}

/// What is in the file is always the newest, also if the thread that sends saves something at the same time.
#[test]
fn a_pause_is_remembered() {
    let both = Both::new(own_peer("Laptop"));
    fs::write(both.folder.at("from/a.txt"), "x").unwrap();
    both.outbox.set_around(outgoing::Around::default());
    let id = both.send(&["from/a.txt"]);
    let path = both.folder.at(&format!("state/out/{id}.json"));
    for round in 0..300 {
        let is_paused = round % 2 == 0;
        thread::scope(|scope| {
            scope.spawn(|| both.outbox.save_again(&id));
            scope.spawn(|| both.outbox.pause(&id, is_paused));
        });
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["is_paused"], is_paused, "{round}");
    }
}

#[test]
fn only_what_was_accepted() {
    let friend = Peer {
        device: "ana-laptop".into(),
        person: "ana".into(),
        group: "friends".into(),
        ..Peer::default()
    };
    let both = Both::new(friend);
    fs::write(both.folder.at("from/a.sh"), "x").unwrap();
    let id = both.send(&["from/a.sh"]);
    both.wait(&id, |v| v.waits == Some(Waits::Answer));
    assert!(both.got().is_empty());
    let inbox = both.there.inbox();
    let view = inbox.views().remove(0);
    assert_eq!(
        (view.answer, view.offer.top[0].name.as_str()),
        (Answer::Waiting, "a.sh")
    );
    inbox.accept(&view.key);
    both.is_done(&id);
    assert_eq!(both.got()["a.sh"], b"x");
    // The next two aren't wanted, and nobody hears of the one after that.
    for _ in 0..2 {
        let id = both.send(&["from/a.sh"]);
        both.wait(&id, |v| v.waits == Some(Waits::Answer));
        let open = inbox
            .views()
            .into_iter()
            .find(|v| v.answer == Answer::Waiting);
        inbox.refuse(&open.unwrap().key);
        both.wait(&id, |v| v.phase == Phase::Refused);
    }
    let count = inbox.views().len();
    let id = both.send(&["from/a.sh"]);
    both.wait(&id, |v| v.phase == Phase::Refused);
    assert_eq!((inbox.views().len(), both.got().len()), (count, 1));
}

/// Say things to an inbox that we never would.
fn hostile(says: &[Say], part: Option<(u32, u32, &[u8])>) -> (Folder, Inbox) {
    let folder = Folder::new("hostile");
    let inbox = inbox(&folder);
    let peer = Peer {
        feature: "send".into(),
        ..own_peer("Laptop")
    };
    thread::scope(|scope| {
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        let (inbox, peer) = (&inbox, &peer);
        scope.spawn(move || inbox.serve(peer, theirs));
        for say in says {
            let _ = door::write(&mut ours, say);
        }
        // Until it has dealt with them
        let _ = ours.set_read_timeout(Some(Duration::from_millis(300)));
        while door::read::<Say>(&mut ours).is_ok() {}
        if let (Some((n, chunk, data)), Some(Say::Offer(offer))) = (part, says.first()) {
            let (mut ours, theirs) = UnixStream::pair().unwrap();
            scope.spawn(move || inbox.serve(peer, theirs));
            let _ = door::write(&mut ours, &Say::Data(offer.id.clone()));
            let _ = write_part(&mut ours, (n, chunk), data, blake3::hash(data).as_bytes());
            let _ = write_part(&mut ours, (END, 0), &[], &[0; 32]);
            let _ = ours.read(&mut [0]);
        }
        let _ = door::write(&mut ours, &Say::Done);
        let _ = ours.set_read_timeout(Some(Duration::from_millis(300)));
        while door::read::<Say>(&mut ours).is_ok() {}
        let _ = ours.shutdown(Shutdown::Both);
    });
    (folder, inbox)
}

fn offer(items: u64, bytes: u64) -> Say {
    let top = Top {
        name: "a".into(),
        folder: false,
    };
    Say::Offer(Offer {
        id: door::new_id(),
        items,
        bytes,
        top: vec![top],
        ..Offer::default()
    })
}

fn listed(path: &[&str], size: u64) -> [Say; 2] {
    let file = Entry {
        path: path.iter().map(|p| (*p).to_owned()).collect(),
        size,
        stamp: "1".into(),
        ..Entry::default()
    };
    let files = Say::Files {
        fresh: true,
        files: vec![file],
    };
    [files, Say::Listed]
}

#[test]
fn others_can_say_anything() {
    let nothing = |folder: &Folder| {
        let got = tree(&folder.at("got"));
        let files: Vec<_> = got.keys().filter(|k| !k.ends_with('/')).collect();
        assert!(files.is_empty(), "{files:?}");
    };
    // It works if all is right.
    let [files, end] = listed(&["a"], 2);
    let (folder, _) = hostile(&[offer(1, 2), files, end], Some((0, 0, b"hi")));
    assert_eq!(tree(&folder.at("got"))["a"], b"hi");
    // Files without a list, for another file, another part, or with another length
    let (folder, _) = hostile(&[offer(1, 2)], Some((0, 0, b"hi")));
    nothing(&folder);
    for part in [
        (1, 0, &b"hi"[..]),
        (0, 1, b"hi"),
        (0, 0, b"hii"),
        (0, 0, b""),
    ] {
        let [files, end] = listed(&["a"], 2);
        let (folder, _) = hostile(&[offer(1, 2), files, end], Some(part));
        nothing(&folder);
    }
    for path in [
        &["..", "x"][..],
        &["a/b"],
        &["/etc/x"],
        &[""],
        &[],
        &["a", "."],
    ] {
        let [files, end] = listed(path, 2);
        let (folder, _) = hostile(&[offer(1, 2), files, end], Some((0, 0, b"hi")));
        nothing(&folder);
        assert!(!folder.at("x").exists());
    }
    // Much more than what was offered
    let [files, end] = listed(&["a"], 100_000_000);
    let (folder, _) = hostile(
        &[offer(1, 2), files, end],
        Some((0, 0, &[0; CHUNK as usize])),
    );
    nothing(&folder);
    // Something else than an offer, or one that can't be
    let (_, inbox) = hostile(&[Say::Done], None);
    assert!(inbox.views().is_empty());
    let (_, inbox) = hostile(&[offer(MOST_ITEMS + 1, 2)], None);
    assert!(inbox.views().is_empty());
    let odd = Say::Offer(Offer {
        id: "../../x".into(),
        items: 1,
        ..Offer::default()
    });
    let (_, inbox) = hostile(&[odd], None);
    assert!(inbox.views().is_empty());
}

#[test]
fn a_file_that_changes() {
    let both = Both::new(own_peer("Laptop"));
    let mut data = noise(3 * CHUNK as usize, 5);
    let path = both.folder.at("from/a.bin");
    fs::write(&path, &data).unwrap();
    both.there
        .budget
        .store(2 * CHUNK + 100_000, Ordering::SeqCst);
    let id = both.send(&["from/a.bin"]);
    while both.there.budget.load(Ordering::SeqCst) != u64::MAX {
        thread::sleep(Duration::from_millis(1));
    }
    both.outbox.pause(&id, true);
    thread::sleep(Duration::from_millis(200));
    both.there.sent.store(0, Ordering::SeqCst);
    // Only its end is another one, and it is shorter.
    data.truncate(2 * CHUNK as usize + 10);
    data[2 * CHUNK as usize] ^= 1;
    fs::write(&path, &data).unwrap();
    both.outbox.pause(&id, false);
    both.is_done(&id);
    assert!(both.got()["a.bin"] == data);
    // One that is gone doesn't hold up others.
    fs::write(both.folder.at("from/b/1"), "1").unwrap();
    fs::write(both.folder.at("from/b/2"), "2").unwrap();
    let list = list::scan(&[both.folder.at("from/b")], &|| true).unwrap();
    fs::remove_file(both.folder.at("from/b/1")).unwrap();
    let mut data = Vec::new();
    assert_eq!(
        list.items[1].read(0, &mut data),
        Err(list::Trouble::Unreadable)
    );
    fs::write(both.folder.at("from/b/2"), "3").unwrap();
    assert_eq!(
        list.items[2].read(0, &mut data),
        Err(list::Trouble::Changed)
    );
}

/// All streams of a try end together, also one that nobody has noticed yet.
#[test]
fn a_stream_that_is_left_over() {
    let both = Both::new(own_peer("Laptop"));
    let path = both.folder.at("from/a.bin");
    fs::write(&path, noise(3 * CHUNK as usize, 5)).unwrap();
    for is_paused in [false, true] {
        both.there.is_deaf.store(true, Ordering::SeqCst);
        let id = both.send(&["from/a.bin"]);
        while both.there.is_deaf.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(1));
        }
        thread::sleep(Duration::from_millis(100));
        match is_paused {
            true => {
                both.outbox.pause(&id, true);
                both.outbox.pause(&id, false);
            }
            false => both.there.cut(),
        }
        both.is_done(&id);
    }
}

#[test]
fn texts_and_links() {
    let both = Both::new(own_peer("Laptop"));
    let to = To::Person(String::new());
    let text = Some("Hi\nAna".to_owned());
    let url = Some("https://example.org".to_owned());
    let id = both
        .outbox
        .send(to, Vec::new(), String::new(), text.clone(), url);
    both.is_done(&id);
    let view = both.there.inbox().views().remove(0);
    assert_eq!((view.offer.text, view.answer), (text, Answer::Finished));
    assert_eq!(both.view(&id).device.as_deref(), Some("office"));
}

#[test]
fn pausing_and_cancelling() {
    let both = Both::new(own_peer("Laptop"));
    fs::write(both.folder.at("from/a.bin"), noise(5_000_000, 9)).unwrap();
    both.outbox.set_around(Around::default());
    let id = both.send(&["from/a.bin"]);
    both.wait(&id, |v| v.waits == Some(Waits::Device));
    both.outbox.pause(&id, true);
    both.outbox.set_around(online());
    thread::sleep(Duration::from_millis(50));
    assert_eq!(both.view(&id).phase, Phase::Preparing);
    // Cut before anything of it is there, so that it can be paused on the other side
    both.there.budget.store(1000, Ordering::SeqCst);
    both.outbox.pause(&id, false);
    while both.there.inbox().views().is_empty() {
        thread::sleep(Duration::from_millis(1));
    }
    let key = both.there.inbox().views()[0].key.clone();
    both.there.inbox().pause(&key, true);
    if both.view(&id).phase != Phase::Done {
        both.wait(&id, |v| {
            v.waits == Some(Waits::There) || v.phase == Phase::Done
        });
        both.there.inbox().pause(&key, false);
    }
    both.is_done(&id);
    // Cancelled while someone is asked
    let friend = Peer {
        device: "ana".into(),
        ..Peer::default()
    };
    let both = Both::new(friend);
    fs::write(both.folder.at("from/a.bin"), "1").unwrap();
    let id = both.send(&["from/a.bin"]);
    both.wait(&id, |v| v.waits == Some(Waits::Answer));
    both.outbox.cancel(&id);
    let begin = Instant::now();
    while both.there.inbox().views()[0].answer != Answer::Refused {
        assert!(begin.elapsed() < Duration::from_secs(10));
        thread::sleep(Duration::from_millis(5));
    }
    // After a week, nothing of it is left.
    let late = now() + KEPT.as_secs() + 10;
    thread::sleep(Duration::from_millis(100));
    assert_eq!(both.outbox.clean(late), [id]);
    assert_eq!(both.there.inbox().clean(late).len(), 1);
    assert_eq!(tree(&both.folder.at("state")).len(), 2);
}

#[test]
fn metered_and_full() {
    let folder = Folder::new("full");
    let little = Box::new(|_: &Path| Some(1_000_000_100));
    let (state, to) = (folder.at("state/in"), folder.at("got"));
    let inbox = Inbox::open(state, to, Box::new(|_| true), little, Box::new(|| ()));
    let there = There::new(inbox, own_peer("Laptop"));
    let dial = Arc::new(Line(there.clone()));
    let outbox = Outbox::open(folder.at("state/out"), dial, Box::new(|| ()));
    let both = Both {
        folder,
        there,
        outbox,
    };
    both.outbox.set_around(online());
    fs::write(both.folder.at("from/a"), [0; 200]).unwrap();
    let id = both.send(&["from/a"]);
    both.wait(&id, |v| v.waits == Some(Waits::Room));
    let around = Around {
        is_metered: true,
        ..online()
    };
    both.outbox.set_around(around);
    let file = fs::File::create(both.folder.at("from/large")).unwrap();
    file.set_len(60_000_000).unwrap();
    let id = both.send(&["from/large"]);
    both.wait(&id, |v| v.waits == Some(Waits::Metered));
    both.outbox.pause(&id, false);
    both.wait(&id, |v| v.waits == Some(Waits::Room));
}

#[test]
fn many_small_files_and_a_long_way() {
    let both = Both::new(own_peer("Laptop"));
    for i in 0..3000 {
        let path = both.folder.at(&format!("from/Many/{}/{i}", i % 10));
        fs::write(path, format!("{i}")).unwrap();
    }
    let begin = Instant::now();
    let id = both.send(&["from/Many"]);
    both.is_done(&id);
    // One round trip for each would take minutes over the internet.
    assert!(begin.elapsed() < Duration::from_secs(20));
    assert_eq!(both.got().len(), 3000 + 11);
}

#[test]
fn numbers_of_chunks() {
    assert_eq!((chunks_of(0), length_of(0, 0)), (1, 0));
    assert_eq!((chunks_of(CHUNK), length_of(CHUNK, 0)), (1, CHUNK as usize));
    assert_eq!((chunks_of(CHUNK + 1), length_of(CHUNK + 1, 1)), (2, 1));
    assert_eq!(ranges([0, 1, 2, 5, 7, 8]), [(0, 2), (5, 5), (7, 8)]);
    let none: [(u32, u32); 0] = [];
    assert_eq!(ranges([]), none);
}

/// Someone nearby who isn't a contact. Both show the same digits, and someone is always asked.
#[test]
fn someone_nearby() {
    let peer = Peer {
        device: "near-laptop".into(),
        name: "Laptop".into(),
        group: near::GROUP.into(),
        // Nobody should believe that.
        own: true,
        ..Peer::default()
    };
    let both = Both::new(peer);
    let around = Around {
        online: BTreeMap::from([("near-phone".to_owned(), String::new())]),
        near: "near-laptop".into(),
        is_metered: false,
    };
    both.outbox.set_around(around);
    both.there.inbox().set_near("near-phone".into());
    fs::write(both.folder.at("from/a.txt"), "hello").unwrap();
    let paths = vec![both.folder.at("from/a.txt")];
    let to = To::Device("near-phone".into());
    let id = both.outbox.send(to, paths, String::new(), None, None);
    both.wait(&id, |v| v.waits == Some(Waits::Answer));
    let there = both.there.inbox().views().remove(0);
    assert_eq!(there.answer, Answer::Waiting);
    assert_eq!(
        (there.digits.len(), &there.digits),
        (7, &both.view(&id).digits)
    );
    both.there.inbox().accept(&there.key);
    both.is_done(&id);
    assert_eq!(both.got()["a.txt"], b"hello");
    // One who doesn't know its own ID can't compare anything, so nothing is taken.
    both.there.inbox().set_near(String::new());
    let (ours, theirs) = UnixStream::pair().unwrap();
    let mut ours = ours;
    door::write(&mut ours, &Say::Promise(near::secret())).unwrap();
    let mut peer = both.there.peer.clone();
    both.there.inbox().serve(&peer, theirs);
    assert!(door::read::<Say>(&mut ours).is_err());
    // An offer without digits isn't taken either, and those of contacts are never strangers.
    let (mut ours, theirs) = UnixStream::pair().unwrap();
    let offer = Offer {
        id: door::new_id(),
        text: Some("a".into()),
        ..Offer::default()
    };
    door::write(&mut ours, &Say::Offer(offer)).unwrap();
    peer.group = String::new();
    both.there.inbox().serve(&peer, theirs);
    assert_eq!(both.there.inbox().views().len(), 1);
}

/// Someone with a guest pass is asked about each time, but has no digits, as its key is known.
#[test]
fn a_guest() {
    let peer = Peer {
        device: "near-laptop".into(),
        name: "Laptop".into(),
        group: near::GUEST.into(),
        ask: true,
        // Nobody should believe that.
        own: true,
        person: "ana".into(),
        ..Peer::default()
    };
    let both = Both::new(peer);
    fs::write(both.folder.at("from/a.txt"), "hello").unwrap();
    let id = both.send(&["from/a.txt"]);
    both.wait(&id, |v| v.waits == Some(Waits::Answer));
    let there = both.there.inbox().views().remove(0);
    assert_eq!((there.answer, &*there.digits), (Answer::Waiting, ""));
    assert!(!there.peer.own && there.peer.person.is_empty());
    both.there.inbox().accept(&there.key);
    both.is_done(&id);
    assert_eq!(both.got()["a.txt"], b"hello");
    // Not for a program
    let (mut ours, theirs) = UnixStream::pair().unwrap();
    let offer = Offer {
        id: door::new_id(),
        text: Some("a".into()),
        about: "dana-7/0".into(),
        ..Offer::default()
    };
    door::write(&mut ours, &Say::Offer(offer)).unwrap();
    both.there.inbox().serve(&both.there.peer, theirs);
    assert_eq!(both.there.inbox().views().len(), 1);
}

/// Even from own devices, nothing comes unseen that has no notification of ours.
#[test]
fn for_a_program() {
    let both = Both::new(own_peer("Laptop"));
    fs::write(both.folder.at("from/a.png"), "png").unwrap();
    let paths = vec![both.folder.at("from/a.png")];
    let to = To::Device("office".into());
    let id = both.outbox.send_for(to, paths, "dana-7/0".into(), true);
    both.wait(&id, |v| v.waits == Some(Waits::Answer));
    let there = both.there.inbox().views().remove(0);
    assert_eq!(
        (there.answer, &*there.offer.about),
        (Answer::Waiting, "dana-7/0")
    );
    both.there.inbox().accept(&there.key);
    both.is_done(&id);
    assert_eq!(both.got()["a.png"], b"png");
}
