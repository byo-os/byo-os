//! What others send us. Nothing gets on the disk unless someone has accepted the offer, and the list says which file it
//! belongs to. There is only one way for bytes to get there: [`Incoming::place`] and then [`Incoming::keep`].

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, BufRead as _, BufReader, Read, Write};
use std::os::unix::fs::{FileExt as _, PermissionsExt as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel, sync_channel};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use byo_kit::files::{names, store};
use byo_kit::folders::make_private;
use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use rustix::fs::{RenameFlags, renameat_with};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};

use super::{
    ARRIVED, Answer, CHUNK, DEEPEST, END, Entry, HASHES, Hash, Have, KEPT, Offer, Say, chunks_of,
    length_of, near, now, ranges,
};
use crate::door::{self, Peer, key_of, lock};
use crate::names::{Taken, is_possible};
use crate::outside::{HIDDEN, LARGEST, RESERVE, mark};

/// After so many bytes, what is there is written down, so that a crash costs no more than that.
const STEP: u64 = 64 << 20;
/// With more files than that, the whole disk is told to write at once.
const FEW: usize = 16;
/// All names of a list together. They are kept in memory.
const LONGEST_NAMES: usize = 256 << 20;
/// How many offers of one device can wait for an answer, or be on their way
const MOST_WAITING: usize = 10;
const MOST_OPEN: usize = 100;
/// The same for all together who are only nearby, as anyone can have any number of devices
const MOST_NEAR: usize = 5;
/// The same for all guests, as many can use one pass
const MOST_GUESTS: usize = 20;
/// Someone who was refused twice within an hour isn't asked about again in it.
const REFUSALS: usize = 2;
const HOUR: Duration = Duration::from_secs(3600);
/// The number of a file that isn't in the list
const NONE: u32 = u32::MAX;

/// What stays over a restart
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    offer: Offer,
    peer: Peer,
    decision: Option<Answer>,
    /// What both sides show, if the other one isn't a contact
    digits: String,
    /// Where the files go in the end
    to: PathBuf,
    /// What they are called there
    got: Vec<PathBuf>,
    changed: u64,
}

struct Got {
    /// Where it is in the folder that is being filled
    path: String,
    entry: Entry,
    /// How often it was another one
    version: u32,
    /// What is on the disk. That may be of another version.
    hashes: Vec<Option<Hash>>,
    is_there: Vec<bool>,
    missing: u32,
}

impl Got {
    fn new(path: String, entry: Entry) -> Self {
        let mut new = Self {
            path,
            version: 0,
            hashes: Vec::new(),
            is_there: Vec::new(),
            missing: 0,
            entry: Entry::default(),
        };
        new.renew(entry);
        new
    }

    /// The file has changed there, or it is new.
    fn renew(&mut self, entry: Entry) {
        let chunks = if entry.folder {
            0
        } else {
            chunks_of(entry.size)
        };
        self.hashes.resize(chunks as usize, None);
        self.is_there = vec![false; chunks as usize];
        self.missing = chunks;
        self.version += 1;
        // Neither is needed again, and there can be many.
        self.entry = Entry {
            path: Vec::new(),
            n: 0,
            ..entry
        };
    }

    /// Returns how many bytes that are.
    fn mark(&mut self, chunk: u32) -> u64 {
        match self.is_there.get_mut(chunk as usize) {
            Some(is_there) if !*is_there => {
                *is_there = true;
                self.missing -= 1;
                length_of(self.entry.size, chunk) as u64
            }
            _ => 0,
        }
    }

    fn is_same(&self, entry: &Entry) -> bool {
        let known = &self.entry;
        (known.size, &known.stamp, known.folder) == (entry.size, &entry.stamp, entry.folder)
    }

    /// Nothing of it is on the disk any more.
    fn lose(&mut self) {
        self.hashes.fill(None);
        self.is_there.fill(false);
        self.missing = self.is_there.len() as u32;
    }
}

enum Heard {
    /// The next message is there.
    Part,
    /// What people want is something else now.
    Changed,
    End,
}

#[derive(Default)]
struct State {
    saved: Saved,
    trouble: Option<Answer>,
    /// The stream that is about this offer now. All others are too late.
    session: u64,
    control: Option<Sender<Heard>>,
    files: Vec<Got>,
    known: HashMap<String, u32>,
    folders: HashMap<String, String>,
    taken: Taken,
    names: usize,
    /// By what the sender calls them in this session
    numbers: Vec<u32>,
    is_listed: bool,
    left_out: HashSet<u32>,
    total: u64,
    done: u64,
    journal: Option<File>,
    /// The folder that is being filled. Nothing that others send gets anywhere else.
    staging: Option<Arc<Dir>>,
    /// All was there, and has begun to be moved to where it belongs.
    is_moving: bool,
    /// Those that are where they belong already, by their names here
    moved: BTreeMap<String, PathBuf>,
}

pub struct Incoming {
    pub key: String,
    /// What we remember about it
    folder: PathBuf,
    state: Mutex<State>,
    /// Held while something is written, so that a new session knows that nothing old comes any more
    writing: RwLock<()>,
}

/// Where a chunk belongs
struct Place {
    file: u32,
    folder: Arc<Dir>,
    path: String,
    at: u64,
    is_there: bool,
}

/// What was written, but may not be on the disk yet
#[derive(Default)]
struct Batch {
    files: Vec<(u32, File)>,
    lines: String,
    bytes: u64,
}

/// What others show of it
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub key: String,
    pub peer: Peer,
    pub offer: Offer,
    pub answer: Answer,
    pub digits: String,
    pub is_connected: bool,
    pub done: u64,
    pub total: u64,
    pub left_out: usize,
    pub got: Vec<PathBuf>,
}

fn wrong(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

fn hex(text: &str) -> Option<Hash> {
    blake3::Hash::from_hex(text).ok().map(|h| *h.as_bytes())
}

impl State {
    fn answer(&self) -> Answer {
        let decision = self.saved.decision.unwrap_or(Answer::Waiting);
        self.trouble.unwrap_or(decision)
    }

    fn write(&mut self, line: &str) -> io::Result<()> {
        match &mut self.journal {
            Some(journal) => journal.write_all(line.as_bytes()),
            None => Err(wrong("there is no journal")),
        }
    }

    /// The folder for something, which is made up of names that nobody else has here
    fn folder_of(&mut self, path: &[String]) -> String {
        let mut here = String::new();
        for end in 1..path.len() {
            let there = path[..end].join("/");
            here = match self.folders.get(&there) {
                Some(known) => known.clone(),
                None => {
                    let name = self.taken.take(&here, &path[end - 1]);
                    let new = join(&here, &name);
                    self.folders.insert(there, new.clone());
                    new
                }
            };
        }
        here
    }

    fn add(&mut self, entry: Entry) -> io::Result<()> {
        let is_fine = !entry.path.is_empty()
            && entry.path.len() <= DEEPEST
            && entry.path.iter().all(|p| is_possible(p))
            && entry.size <= LARGEST
            && entry.stamp.len() <= 64
            && u64::from(entry.n) < self.saved.offer.most_items();
        if !is_fine {
            return Err(wrong("this can’t be a file"));
        }
        let n = entry.n as usize;
        let there = entry.path.join("/");
        let index = match self.known.get(&there) {
            Some(index) => *index,
            None => {
                self.names += there.len();
                if self.names > LONGEST_NAMES || self.files.len() as u32 == NONE {
                    return Err(wrong("the list is too long"));
                }
                NONE
            }
        };
        let known = self.files.get(index as usize);
        if known.is_none_or(|k| !k.is_same(&entry)) {
            let known = known.map(|k| k.path.clone());
            let path = match known {
                Some(path) => path,
                // It may be there already, as something is in it.
                None if entry.folder && self.folders.contains_key(&there) => {
                    self.folders[&there].clone()
                }
                None => {
                    let folder = self.folder_of(&entry.path);
                    let name = entry.path.last().map_or("", |n| n.as_str());
                    let path = join(&folder, &self.taken.take(&folder, name));
                    if entry.folder {
                        self.folders.insert(there.clone(), path.clone());
                    }
                    path
                }
            };
            let line = serde_json::to_string(&(&there, &path, &entry))?;
            self.write(&format!("f {line}\n"))?;
            self.know(there, path, entry);
        }
        let index = match index {
            NONE => self.files.len() as u32 - 1,
            index => index,
        };
        if self.numbers.len() <= n {
            self.numbers.resize(n + 1, NONE);
        }
        self.numbers[n] = index;
        Ok(())
    }

    fn know(&mut self, there: String, path: String, entry: Entry) {
        match self.known.get(&there).map(|i| *i as usize) {
            Some(index) => self.files[index].renew(entry),
            None => {
                self.known.insert(there, self.files.len() as u32);
                self.files.push(Got::new(path, entry));
            }
        }
    }

    /// Those in the list, by the numbers of the sender
    fn listed(&self) -> impl Iterator<Item = (u32, u32, &Got)> {
        let all = self.numbers.iter().enumerate();
        all.filter_map(|(n, index)| Some((n as u32, *index, self.files.get(*index as usize)?)))
    }

    /// The list is complete. Returns how many bytes are still to come.
    fn count(&mut self) -> io::Result<u64> {
        let (mut items, mut total, mut done) = (0u64, 0u64, 0u64);
        let mut seen = HashSet::new();
        for (_, index, got) in self.listed() {
            if !seen.insert(index) {
                return Err(wrong("something is in the list twice"));
            }
            items += 1;
            if got.entry.folder {
                continue;
            }
            total = total.saturating_add(got.entry.size);
            let there = got.is_there.iter().enumerate().filter(|(_, is)| **is);
            done += there
                .map(|(c, _)| length_of(got.entry.size, c as u32) as u64)
                .sum::<u64>();
        }
        let offer = &self.saved.offer;
        if items > offer.most_items() || total > offer.most_bytes() {
            return Err(wrong("this is more than what was offered"));
        }
        (self.total, self.done) = (total, done);
        Ok(total - done)
    }

    /// What is there, in parts that fit into a message
    fn have(&self) -> Vec<Vec<Have>> {
        let whole = self.listed().filter(|(_, _, g)| g.missing == 0);
        let whole = ranges(whole.map(|(n, ..)| n));
        let mut all: Vec<Have> = whole.into_iter().map(|(a, b)| Have::Whole(a, b)).collect();
        for (n, _, got) in self.listed().filter(|(_, _, g)| g.missing > 0) {
            let numbers = |of: &dyn Fn(usize) -> bool| -> Vec<u32> {
                let all = (0..got.is_there.len()).filter(|c| of(*c));
                all.map(|c| c as u32).collect()
            };
            let there = ranges(numbers(&|c| got.is_there[c]));
            all.extend(there.chunks(HASHES).map(|r| Have::Parts(n, r.to_vec())));
            let old = numbers(&|c| !got.is_there[c] && got.hashes[c].is_some());
            let old = old.chunks(HASHES).map(|some| {
                let hash = |c: &u32| Some((*c, to_hex(&got.hashes[*c as usize]?)));
                Have::Old(n, some.iter().filter_map(hash).collect())
            });
            all.extend(old);
        }
        let mut pages: Vec<Vec<Have>> = Vec::new();
        let mut size = usize::MAX;
        for have in all {
            let more = match &have {
                Have::Whole(..) => 1,
                Have::Parts(_, parts) => 1 + parts.len(),
                Have::Old(_, hashes) => 1 + hashes.len(),
            };
            if size.saturating_add(more) > 2 * HASHES {
                pages.push(Vec::new());
                size = 0;
            }
            size += more;
            if let Some(page) = pages.last_mut() {
                page.push(have);
            }
        }
        pages
    }
}

fn to_hex(hash: &Hash) -> String {
    blake3::Hash::from_bytes(*hash).to_hex().to_string()
}

fn join(folder: &str, name: &str) -> String {
    match folder {
        "" => name.to_owned(),
        folder => format!("{folder}/{name}"),
    }
}

impl Incoming {
    fn new(folder: PathBuf, key: String, saved: Saved) -> Self {
        let state = State {
            total: saved.offer.bytes,
            done: match saved.decision {
                Some(Answer::Finished) => saved.offer.bytes,
                _ => 0,
            },
            saved,
            ..State::default()
        };
        Self {
            key,
            folder,
            state: Mutex::new(state),
            writing: RwLock::default(),
        }
    }

    /// One from before a restart
    fn load(folder: PathBuf, key: String) -> io::Result<Self> {
        let saved: Saved = serde_json::from_slice(&fs::read(folder.join("offer.json"))?)?;
        let new = Self::new(folder, key, saved);
        new.read_journal()?;
        Ok(new)
    }

    fn save(&self, state: &mut State) -> io::Result<()> {
        state.saved.changed = now();
        let text = match state.saved.decision {
            // Only how it has ended, for a sender that hasn't heard it.
            Some(Answer::Finished | Answer::Refused) => serde_json::to_vec(&Saved {
                offer: Offer {
                    id: state.saved.offer.id.clone(),
                    ..Offer::default()
                },
                peer: state.saved.peer.clone(),
                decision: state.saved.decision,
                changed: state.saved.changed,
                ..Saved::default()
            })?,
            _ => serde_json::to_vec(&state.saved)?,
        };
        store(&self.folder.join("offer.json"), text)
    }

    fn read_journal(&self) -> io::Result<()> {
        let path = self.folder.join("journal");
        let mut state = lock(&self.state);
        let file = match File::open(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            file => file?,
        };
        let mut from = BufReader::new(file);
        let (mut line, mut right) = (String::new(), 0);
        loop {
            line.clear();
            // What was written last may not be complete.
            let count = from.read_line(&mut line).unwrap_or(0);
            let whole = line.strip_suffix('\n');
            if whole.and_then(|l| state.remember(l)).is_none() {
                break;
            }
            right += count as u64;
        }
        let journal = File::options().append(true).open(&path)?;
        journal.set_len(right)?;
        state.journal = Some(journal);
        Ok(())
    }

    fn staging(state: &State, key: &str) -> PathBuf {
        state.saved.to.join(format!("{HIDDEN}{key}"))
    }

    pub fn view(&self) -> View {
        let state = lock(&self.state);
        View {
            key: self.key.clone(),
            peer: state.saved.peer.clone(),
            offer: state.saved.offer.clone(),
            answer: state.answer(),
            digits: state.saved.digits.clone(),
            is_connected: state.control.is_some(),
            done: state.done,
            total: state.total,
            left_out: state.left_out.len(),
            got: state.saved.got.clone(),
        }
    }

    fn decide(&self, answer: Answer) {
        // Whoever is writing something would make folders again that are removed here.
        let _quiet = self.writing.write().expect("nobody panics with it");
        let mut state = lock(&self.state);
        let now = state.saved.decision;
        // What is over is over.
        if matches!(now, Some(Answer::Finished | Answer::Refused)) {
            return;
        }
        state.saved.decision = Some(answer);
        state.trouble = None;
        if let Err(e) = self.save(&mut state) {
            tracing::warn!("can't remember what was decided: {e}");
        }
        if answer == Answer::Refused {
            self.clean(&mut state);
        }
        if let Some(control) = &state.control {
            let _ = control.send(Heard::Changed);
        }
    }

    /// Nothing of it is needed any more, except for how it has ended.
    fn clean(&self, state: &mut State) {
        let _ = fs::remove_dir_all(Self::staging(state, &self.key));
        let _ = fs::remove_file(self.folder.join("journal"));
        state.journal = None;
        state.staging = None;
        state.files = Vec::new();
        state.known = HashMap::new();
        state.numbers = Vec::new();
        state.is_listed = false;
    }

    // -- A session ----------------------------------------------------------------------------

    /// A new stream is about this offer. Returns its number.
    fn begin(&self, control: Sender<Heard>) -> u64 {
        let _quiet = self.writing.write().expect("nobody panics with it");
        let mut state = lock(&self.state);
        state.session += 1;
        state.trouble = None;
        state.is_listed = false;
        if let Some(old) = state.control.replace(control) {
            let _ = old.send(Heard::End);
        }
        state.session
    }

    fn end(&self, session: u64) {
        let mut state = lock(&self.state);
        if state.session == session {
            state.control = None;
            state.is_listed = false;
        }
    }

    fn list(&self, fresh: bool, files: Vec<Entry>) -> io::Result<()> {
        let mut state = lock(&self.state);
        if state.journal.is_none() {
            let path = self.folder.join("journal");
            // Its folder is private.
            let journal = File::options().append(true).create(true).open(path)?;
            state.journal = Some(journal);
        }
        state.is_listed = false;
        if fresh {
            state.numbers.clear();
            state.left_out.clear();
        }
        files.into_iter().try_for_each(|entry| state.add(entry))
    }

    /// The list is complete, so what is in it can come, if there is room for it.
    fn listed(&self, room: Option<u64>) -> io::Result<Vec<Vec<Have>>> {
        let mut state = lock(&self.state);
        let missing = state.count()?;
        if room.is_some_and(|room| room < missing.saturating_add(RESERVE)) {
            state.trouble = Some(Answer::Full);
            return Ok(Vec::new());
        }
        let staging = Self::staging(&state, &self.key).join("files");
        if !state.is_moving && !staging.exists() && state.done > 0 {
            // Someone has deleted it.
            state.files.iter_mut().for_each(Got::lose);
            state.count()?;
        }
        make_private(&staging)?;
        state.staging = Some(Arc::new(Dir::open_ambient_dir(
            &staging,
            ambient_authority(),
        )?));
        if let Some(journal) = &state.journal {
            journal.sync_data()?;
        }
        state.is_listed = true;
        Ok(state.have())
    }

    /// Parts of a file that has changed are right as they are.
    fn same(&self, n: u32, parts: &[(u32, u32)]) -> io::Result<()> {
        let mut state = lock(&self.state);
        let index = state.numbers.get(n as usize).copied().unwrap_or(NONE);
        let state = &mut *state;
        let got = state.files.get_mut(index as usize);
        let got = got.ok_or_else(|| wrong("there is no such file"))?;
        let mut lines = String::new();
        let mut bytes = 0;
        for (first, last) in parts {
            let last = (*last).min(got.hashes.len() as u32);
            for chunk in *first..=last {
                if let Some(Some(hash)) = got.hashes.get(chunk as usize) {
                    let hash = to_hex(hash);
                    let _ = writeln!(lines, "c {index} {} {chunk} {hash}", got.version);
                    bytes += got.mark(chunk);
                }
            }
        }
        state.done += bytes;
        state.write(&lines)
    }

    /// Where a chunk goes. Anything that wasn't agreed on is an error.
    fn place(&self, session: u64, n: u32, chunk: u32, length: usize) -> io::Result<Place> {
        let state = lock(&self.state);
        if state.answer() != Answer::Accepted || state.session != session || !state.is_listed {
            return Err(wrong("nobody has asked for this"));
        }
        let index = state.numbers.get(n as usize).copied().unwrap_or(NONE);
        let got = state.files.get(index as usize);
        let got = got.ok_or_else(|| wrong("there is no such file"))?;
        let is_there = got.is_there.get(chunk as usize);
        let is_there = *is_there.ok_or_else(|| wrong("there is no such part"))?;
        if length != length_of(got.entry.size, chunk) {
            return Err(wrong("the part has another length"));
        }
        let folder = state.staging.clone();
        Ok(Place {
            file: index,
            folder: folder.ok_or_else(|| wrong("nobody has asked for this"))?,
            path: got.path.clone(),
            at: u64::from(chunk) * CHUNK,
            is_there,
        })
    }

    fn keep(
        &self,
        (session, n, chunk): (u64, u32, u32),
        data: &[u8],
        hash: Hash,
        batch: &mut Batch,
    ) -> io::Result<()> {
        let _writing = self.writing.read().expect("nobody panics with it");
        let place = self.place(session, n, chunk, data.len())?;
        if place.is_there {
            return Ok(());
        }
        if batch
            .files
            .last()
            .is_none_or(|(file, _)| *file != place.file)
        {
            if let Some((above, _)) = place.path.rsplit_once('/') {
                place.folder.create_dir_all(above)?;
            }
            let mut options = OpenOptions::new();
            options.write(true).create(true).truncate(false);
            let file = place.folder.open_with(&place.path, &options)?;
            batch.files.push((place.file, file.into_std()));
        }
        if let Some((_, file)) = batch.files.last() {
            file.write_all_at(data, place.at)?;
        }
        let mut state = lock(&self.state);
        if let Some(got) = state.files.get_mut(place.file as usize) {
            let bytes = got.mark(chunk);
            if let Some(known) = got.hashes.get_mut(chunk as usize) {
                *known = Some(hash);
            }
            let (file, version, hash) = (place.file, got.version, to_hex(&hash));
            let _ = writeln!(batch.lines, "c {file} {version} {chunk} {hash}");
            batch.bytes += bytes;
            state.done += bytes;
        }
        Ok(())
    }

    /// Have the disk write everything, and only then say that it is there.
    fn sync(&self, batch: &mut Batch) -> io::Result<()> {
        if batch.lines.is_empty() {
            return Ok(());
        }
        let is_done = batch.files.len() > FEW && sync_disk(&batch.files[0].1);
        if !is_done {
            batch.files.iter().try_for_each(|(_, f)| f.sync_data())?;
        }
        let mut state = lock(&self.state);
        state.write(&batch.lines)?;
        if let Some(journal) = &state.journal {
            journal.sync_data()?;
        }
        *batch = Batch::default();
        Ok(())
    }

    fn leave_out(&self, numbers: &[u32]) {
        let mut state = lock(&self.state);
        for n in numbers {
            let index = state.numbers.get(*n as usize).copied();
            if let Some(index) = index.filter(|i| *i != NONE) {
                state.left_out.insert(index);
            }
        }
    }

    /// All should be there now. If it is, it gets to its place, and otherwise this is `false`.
    fn finish(&self) -> io::Result<bool> {
        let _quiet = self.writing.write().expect("nobody panics with it");
        let mut state = lock(&self.state);
        let state = &mut *state;
        if !state.is_listed || state.answer() != Answer::Accepted {
            return Err(wrong("nobody has asked for this"));
        }
        let is_wanted = |index: u32| !state.left_out.contains(&index);
        let wanted = state.listed().filter(|(_, index, _)| is_wanted(*index));
        let wanted: Vec<(u32, &Got)> = wanted.map(|(_, index, got)| (index, got)).collect();
        if wanted.iter().any(|(_, got)| got.missing > 0) {
            return Ok(false);
        }
        let Some(from) = state.staging.clone() else {
            return Err(wrong("nobody has asked for this"));
        };
        let to = Dir::open_ambient_dir(&state.saved.to, ambient_authority())?;
        let is_ours = state.saved.peer.own;
        // What is still to be moved, and whether there are files in it
        let mut tops: BTreeMap<String, bool> = BTreeMap::new();
        for (_, got) in &wanted {
            let has_files = tops.entry(top_of(&got.path).to_owned()).or_default();
            *has_files |= !got.entry.folder;
        }
        tops.retain(|top, has_files| {
            // It was moved right before a crash if all of it was there, but is gone.
            let is_gone = state.is_moving && *has_files && from.symlink_metadata(top).is_err();
            !is_gone && !state.moved.contains_key(top)
        });
        for (_, got) in &wanted {
            if !tops.contains_key(top_of(&got.path)) {
                continue;
            }
            match got.entry.folder {
                true => from.create_dir_all(&got.path)?,
                false => complete(&from, &got.path, &got.entry, is_ours)?,
            }
        }
        // What isn't wanted any more, but was sent before
        let wanted: HashSet<u32> = wanted.iter().map(|(index, _)| *index).collect();
        for (index, got) in state.files.iter().enumerate() {
            if !got.entry.folder && !wanted.contains(&(index as u32)) {
                let _ = from.remove_file(&got.path);
            }
        }
        state.is_moving = true;
        state.write("p \n")?;
        for top in tops.into_keys() {
            let to = state.saved.to.join(publish(&from, &to, &top)?);
            let line = serde_json::to_string(&(&top, &to))?;
            state.moved.insert(top, to);
            state.write(&format!("m {line}\n"))?;
        }
        state.saved.got = state.moved.values().cloned().collect();
        state.saved.decision = Some(Answer::Finished);
        self.save(state)?;
        self.clean(state);
        state.done = state.total;
        Ok(true)
    }

    fn fail(&self, error: &io::Error) {
        let is_full = matches!(
            error.kind(),
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
        );
        // The other one has said something odd, or is gone. Only the disk is our own trouble.
        let is_theirs = matches!(
            error.kind(),
            io::ErrorKind::InvalidData
                | io::ErrorKind::UnexpectedEof
                | io::ErrorKind::BrokenPipe
                | io::ErrorKind::ConnectionReset
                | io::ErrorKind::ConnectionAborted
                | io::ErrorKind::NotConnected
                | io::ErrorKind::WouldBlock
                | io::ErrorKind::TimedOut
                | io::ErrorKind::Other
        );
        if is_theirs {
            return;
        }
        let mut state = lock(&self.state);
        state.trouble = Some(if is_full {
            Answer::Full
        } else {
            Answer::Failed
        });
        if let Some(control) = &state.control {
            let _ = control.send(Heard::Changed);
        }
    }
}

impl State {
    /// Take a line of the journal. `None` if it makes no sense.
    fn remember(&mut self, line: &str) -> Option<()> {
        match line.split_once(' ')? {
            ("f", rest) => {
                let (there, path, entry): (String, String, Entry) =
                    serde_json::from_str(rest).ok()?;
                self.names += there.len();
                let mut folder = "";
                for (at, _) in path.match_indices('/').chain([(path.len(), "")]) {
                    let name = path[..at].rsplit('/').next()?;
                    self.taken.again(folder, name);
                    folder = &path[..at];
                }
                // The folders above have the same names here as there, in the same order.
                let ends = |text: &str| -> Vec<usize> {
                    text.match_indices('/').map(|(at, _)| at).collect()
                };
                for (a, b) in ends(&there).into_iter().zip(ends(&path)) {
                    self.folders.insert(there[..a].into(), path[..b].into());
                }
                if entry.folder {
                    self.folders.insert(there.clone(), path.clone());
                }
                self.know(there, path, entry);
            }
            ("c", rest) => {
                let mut words = rest.split(' ');
                let index: usize = words.next()?.parse().ok()?;
                let version: u32 = words.next()?.parse().ok()?;
                let chunk: u32 = words.next()?.parse().ok()?;
                let hash = hex(words.next()?)?;
                let got = self.files.get_mut(index)?;
                // The file can be shorter now than it was.
                if let Some(known) = got.hashes.get_mut(chunk as usize) {
                    *known = Some(hash);
                    if got.version == version {
                        got.mark(chunk);
                    }
                }
            }
            ("p", _) => self.is_moving = true,
            ("m", rest) => {
                let (top, to) = serde_json::from_str(rest).ok()?;
                self.moved.insert(top, to);
            }
            _ => return None,
        }
        Some(())
    }
}

fn top_of(path: &str) -> &str {
    path.split('/').next().unwrap_or(path)
}

#[cfg(target_os = "linux")]
fn sync_disk(file: &File) -> bool {
    rustix::fs::syncfs(file).is_ok()
}

#[cfg(not(target_os = "linux"))]
fn sync_disk(_: &File) -> bool {
    false
}

/// Give a file its size, time and permissions once all of it is there.
fn complete(folder: &Dir, path: &str, entry: &Entry, is_ours: bool) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true);
    let file = folder.open_with(path, &options)?.into_std();
    // It was longer if it has changed since.
    file.set_len(entry.size)?;
    // Others could have someone start a program that way.
    if entry.run && is_ours {
        let mode = file.metadata()?.permissions().mode();
        let _ = file.set_permissions(fs::Permissions::from_mode(mode | (mode & 0o444) >> 2));
    }
    if !is_ours {
        mark(&file);
    }
    if let Some(time) = UNIX_EPOCH.checked_add(Duration::from_secs(entry.modified)) {
        // Not all disks can keep every time.
        let _ = file.set_modified(time);
    }
    Ok(())
}

/// Move something from the folder that was filled to where it belongs, without replacing anything. Returns its name there.
pub(crate) fn publish(from: &Dir, to: &Dir, name: &str) -> io::Result<OsString> {
    let is_folder = from.symlink_metadata(name)?.is_dir();
    for new in names(name, is_folder) {
        match renameat_with(from, name, to, &*new, RenameFlags::NOREPLACE) {
            Ok(()) => return Ok(new),
            Err(Errno::EXIST) => {}
            // Not every kind of disk can do that.
            Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => {
                if to.symlink_metadata(&new).is_err() {
                    from.rename(name, to, &new)?;
                    return Ok(new);
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

type Allows = Box<dyn Fn(&Peer) -> bool + Send + Sync>;
type Room = Box<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

/// All that others send us
pub struct Inbox {
    folder: PathBuf,
    /// Where files go
    to: Mutex<PathBuf>,
    all: Mutex<BTreeMap<String, Arc<Incoming>>>,
    refusals: Mutex<HashMap<String, Vec<Instant>>>,
    /// Whether nobody has to be asked. That can take long.
    allows: Allows,
    room: Room,
    /// The ID that this device has for others who are only nearby
    near: Mutex<String>,
    /// Called when something is new that doesn't happen all the time
    tell: Box<dyn Fn() + Send + Sync>,
}

/// Who is asked about: a person, or a device without one
fn who(peer: &Peer) -> &str {
    match &*peer.person {
        "" => &peer.device,
        person => person,
    }
}

impl Inbox {
    pub fn open(
        folder: PathBuf,
        to: PathBuf,
        allows: Allows,
        room: Room,
        tell: Box<dyn Fn() + Send + Sync>,
    ) -> Self {
        let mut all = BTreeMap::new();
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let key = entry.file_name().to_string_lossy().into_owned();
            match Incoming::load(entry.path(), key.clone()) {
                Ok(incoming) => drop(all.insert(key, Arc::new(incoming))),
                Err(e) => tracing::warn!("can't read what is known about a transfer: {e}"),
            }
        }
        Self {
            folder,
            to: Mutex::new(to),
            all: Mutex::new(all),
            refusals: Mutex::default(),
            allows,
            room,
            near: Mutex::default(),
            tell,
        }
    }

    pub fn set_near(&self, own: String) {
        *lock(&self.near) = own;
    }

    pub fn set_folder(&self, to: PathBuf) {
        *lock(&self.to) = to;
    }

    pub fn views(&self) -> Vec<View> {
        let all: Vec<_> = lock(&self.all).values().cloned().collect();
        all.iter().map(|i| i.view()).collect()
    }

    fn find(&self, key: &str) -> Option<Arc<Incoming>> {
        lock(&self.all).get(key).cloned()
    }

    /// What people have answered
    pub fn accept(&self, key: &str) {
        if let Some(incoming) = self.find(key) {
            incoming.decide(Answer::Accepted);
        }
    }

    pub fn refuse(&self, key: &str) {
        let Some(incoming) = self.find(key) else {
            return;
        };
        let view = incoming.view();
        if view.answer == Answer::Waiting {
            let mut refusals = lock(&self.refusals);
            let times = refusals.entry(who(&view.peer).to_owned()).or_default();
            times.push(Instant::now());
        }
        incoming.decide(Answer::Refused);
    }

    pub fn pause(&self, key: &str, is_paused: bool) {
        let Some(incoming) = self.find(key) else {
            return;
        };
        match (incoming.view().answer, is_paused) {
            (Answer::Paused, false) => incoming.decide(Answer::Accepted),
            (Answer::Accepted | Answer::Full | Answer::Failed, true) => {
                incoming.decide(Answer::Paused);
            }
            _ => {}
        }
    }

    /// Forget what is over, and what nobody has gone on with for too long. Their keys are returned.
    pub fn clean(&self, time: u64) -> Vec<String> {
        let mut all = lock(&self.all);
        let is_old = |incoming: &Incoming| {
            let state = lock(&incoming.state);
            state.control.is_none() && state.saved.changed + KEPT.as_secs() < time
        };
        let old = all.iter().filter(|(_, i)| is_old(i));
        let old: Vec<String> = old.map(|(key, _)| key.clone()).collect();
        for key in &old {
            if let Some(incoming) = all.remove(key) {
                incoming.clean(&mut lock(&incoming.state));
                let _ = fs::remove_dir_all(&incoming.folder);
            }
        }
        old
    }

    // -- Streams ------------------------------------------------------------------------------

    /// Do what another device wants in a stream, until that ends.
    pub fn serve(&self, peer: &Peer, mut stream: UnixStream) {
        // `byo-devices` only lets it reach us like that, but this is the only thing that counts here.
        if peer.feature != "send" {
            return;
        }
        let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
        let result = match door::read(&mut stream) {
            Ok(Say::Offer(offer)) if near::is_guest(peer) => match offer.about.is_empty() {
                true => self.offered(
                    &near::unknown(peer, near::GUEST),
                    offer,
                    String::new(),
                    stream,
                ),
                // Programs only show what is from contacts.
                false => Err(wrong("guests can’t send files for a program")),
            },
            Ok(Say::Offer(offer)) if !near::is_stranger(peer) => {
                self.offered(peer, offer, String::new(), stream)
            }
            // A guest may have found us as someone nearby. Then it shows digits, so we do, too.
            Ok(Say::Promise(promise)) if near::is_stranger(peer) || near::is_guest(peer) => {
                self.greeted(peer, &promise, stream)
            }
            Ok(Say::Data(id)) => self.data(peer, &id, stream),
            Ok(Say::Withdraw(id)) => {
                self.withdrawn(peer, &id);
                door::write(&mut stream, &Say::Answer(Answer::Refused))
            }
            Ok(_) => Err(wrong("there is no offer")),
            Err(e) => Err(e),
        };
        if let Err(e) = result {
            tracing::info!("a transfer from {} was interrupted: {e}", peer.device);
        }
    }

    /// Agree on digits with someone who isn't a contact. Only then do they say what they have.
    fn greeted(&self, peer: &Peer, promise: &str, mut stream: UnixStream) -> io::Result<()> {
        let own = lock(&self.near).clone();
        // Without its key in it, the digits would say nothing.
        if own.is_empty() || !near::is_near(&peer.device) {
            return Err(wrong("nobody can compare anything"));
        }
        let peer = &near::unknown(peer, near::GROUP);
        let secret = near::secret();
        door::write(&mut stream, &Say::Secret(secret.clone()))?;
        let theirs = match door::read(&mut stream)? {
            Say::Reveal(theirs) if near::is_secret(&theirs) => theirs,
            _ => return Err(wrong("there is no secret")),
        };
        if near::promise(&peer.device, &own, &theirs) != promise {
            return Err(wrong("this isn’t what was promised"));
        }
        let digits = near::digits(&peer.device, &own, (&theirs, &secret));
        match door::read(&mut stream)? {
            // Programs only show what is from contacts.
            Say::Offer(offer) if offer.about.is_empty() => {
                self.offered(peer, offer, digits, stream)
            }
            _ => Err(wrong("there is no offer")),
        }
    }

    fn withdrawn(&self, peer: &Peer, id: &str) {
        if let Some(incoming) = self.find(&key_of(&[&peer.device, id])) {
            incoming.decide(Answer::Refused);
            (self.tell)();
        }
    }

    /// `None` if nobody should even hear of it
    fn new_offer(
        &self,
        peer: &Peer,
        offer: Offer,
        digits: String,
    ) -> io::Result<Option<Arc<Incoming>>> {
        let key = key_of(&[&peer.device, &offer.id]);
        if let Some(known) = self.find(&key) {
            let mut state = lock(&known.state);
            // Nobody has seen another one than the first. Those that aren't accepted yet can still change.
            if state.saved.decision == Some(Answer::Waiting) && state.saved.offer != offer {
                return Ok(None);
            }
            state.saved.peer = peer.clone();
            // The other side shows those of this connection, too. Once someone has compared them, the key counts.
            let is_new =
                state.saved.decision == Some(Answer::Waiting) && state.saved.digits != digits;
            if is_new {
                state.saved.digits = digits;
            }
            drop(state);
            if is_new {
                (self.tell)();
            }
            return Ok(Some(known));
        }
        if !peer.own {
            let mut refusals = lock(&self.refusals);
            let times = refusals.entry(who(peer).to_owned()).or_default();
            times.retain(|t| t.elapsed() < HOUR);
            if times.len() >= REFUSALS {
                return Ok(None);
            }
        }
        let views = self.views();
        let theirs = views.iter().filter(|v| v.peer.device == peer.device);
        let is_over = |v: &&View| matches!(v.answer, Answer::Finished | Answer::Refused);
        let (over, open): (Vec<_>, Vec<_>) = theirs.partition(is_over);
        let waiting = open.iter().filter(|v| v.answer == Answer::Waiting).count();
        if waiting >= MOST_WAITING || open.len() >= MOST_OPEN || over.len() >= 100 * MOST_OPEN {
            return Ok(None);
        }
        let is_near = near::is_stranger(peer);
        let strangers = views
            .iter()
            .filter(|v| near::is_stranger(&v.peer) && v.answer == Answer::Waiting);
        if is_near && strangers.count() >= MOST_NEAR {
            return Ok(None);
        }
        let is_guest = near::is_guest(peer);
        let guests = views
            .iter()
            .filter(|v| near::is_guest(&v.peer) && v.answer == Answer::Waiting);
        if is_guest && guests.count() >= MOST_GUESTS {
            return Ok(None);
        }
        let to = lock(&self.to).clone();
        // What a program has a use for has no question and no notification of ours, so nothing of it comes unseen.
        let is_allowed = !is_near && !is_guest && offer.about.is_empty() && (self.allows)(peer);
        let folder = self.folder.join(&key);
        make_private(&folder)?;
        let saved = Saved {
            offer,
            peer: peer.clone(),
            digits,
            decision: Some(match is_allowed {
                true => Answer::Accepted,
                false => Answer::Waiting,
            }),
            to,
            ..Saved::default()
        };
        let new = Arc::new(Incoming::new(folder, key.clone(), saved));
        new.save(&mut lock(&new.state))?;
        // The same offer could have come twice at once.
        let new = lock(&self.all).entry(key).or_insert(new).clone();
        (self.tell)();
        Ok(Some(new))
    }

    fn offered(
        &self,
        peer: &Peer,
        offer: Offer,
        digits: String,
        mut stream: UnixStream,
    ) -> io::Result<()> {
        if !offer.is_possible() {
            return Err(wrong("the offer makes no sense"));
        }
        let Some(incoming) = self.new_offer(peer, offer, digits)? else {
            return door::write(&mut stream, &Say::Answer(Answer::Refused));
        };
        stream.set_read_timeout(None)?;
        let (sender, heard) = channel();
        let session = incoming.begin(sender.clone());
        // Only a few are read before they are dealt with, or a list could fill the memory.
        let (more, parts) = sync_channel::<Say>(2);
        let reader = {
            let mut stream = stream.try_clone()?;
            thread::spawn(move || {
                while let Ok(say) = door::read::<Say>(&mut stream) {
                    let is_heard = more.send(say).is_ok();
                    if !is_heard || sender.send(Heard::Part).is_err() {
                        return;
                    }
                }
                let _ = sender.send(Heard::End);
            })
        };
        let result = (|| -> io::Result<()> {
            let mut said = None;
            loop {
                let answer = self.look(&incoming)?;
                if said == Some(Answer::Paused) && answer == Answer::Accepted {
                    // What was on its way could be mixed up with what comes now, so it begins with another stream.
                    return Ok(());
                }
                if said != Some(answer) {
                    door::write(&mut stream, &Say::Answer(answer))?;
                    said = Some(answer);
                    (self.tell)();
                }
                if !matches!(answer, Answer::Waiting | Answer::Accepted | Answer::Paused) {
                    return Ok(());
                }
                let say = match heard.recv() {
                    Ok(Heard::Part) => parts.recv().map_err(io::Error::other)?,
                    Ok(Heard::Changed) => continue,
                    Ok(Heard::End) | Err(_) => return Ok(()),
                };
                match (say, answer) {
                    (Say::Withdraw(_), _) => {
                        incoming.decide(Answer::Refused);
                    }
                    // It couldn't know yet.
                    (_, Answer::Paused) => {}
                    (say, Answer::Accepted) => self.go_on(&incoming, say, &mut stream)?,
                    _ => return Err(wrong("nobody has accepted this")),
                }
            }
        })();
        incoming.end(session);
        (self.tell)();
        if let Err(e) = &result {
            incoming.fail(e);
            let answer = incoming.view().answer;
            if matches!(answer, Answer::Full | Answer::Failed) {
                let _ = door::write(&mut stream, &Say::Answer(answer));
            }
        }
        let _ = stream.shutdown(std::net::Shutdown::Both);
        // So that the reader doesn't wait for us
        drop(parts);
        let _ = reader.join();
        result
    }

    /// How it is with an offer now. A text or a link is there as soon as it is accepted.
    fn look(&self, incoming: &Incoming) -> io::Result<Answer> {
        let mut state = lock(&incoming.state);
        let answer = state.answer();
        if answer == Answer::Accepted && state.saved.offer.items == 0 {
            state.saved.decision = Some(Answer::Finished);
            incoming.save(&mut state)?;
            return Ok(Answer::Finished);
        }
        if answer == Answer::Accepted && state.numbers.is_empty() {
            // Better now than after half of it
            fs::create_dir_all(&state.saved.to)?;
            let need = state.saved.offer.bytes.saturating_sub(state.done);
            let room = (self.room)(&state.saved.to);
            if room.is_some_and(|room| room < need.saturating_add(RESERVE))
                && state.files.is_empty()
            {
                state.trouble = Some(Answer::Full);
            }
        }
        Ok(state.answer())
    }

    fn go_on(&self, incoming: &Incoming, say: Say, stream: &mut UnixStream) -> io::Result<()> {
        match say {
            Say::Files { fresh, files } => incoming.list(fresh, files),
            Say::Listed => {
                let to = lock(&incoming.state).saved.to.clone();
                for page in incoming.listed((self.room)(&to))? {
                    door::write(stream, &Say::Have(page))?;
                }
                match incoming.view().answer {
                    Answer::Accepted => door::write(stream, &Say::Ready),
                    _ => Ok(()),
                }
            }
            Say::Same(n, parts) => incoming.same(n, &parts),
            Say::LeftOut(numbers) => {
                incoming.leave_out(&numbers);
                Ok(())
            }
            Say::Done => match incoming.finish()? {
                true => Ok(()),
                false => door::write(stream, &Say::Missing),
            },
            _ => Err(wrong("this makes no sense here")),
        }
    }

    /// A stream with files. The sender says when there is no more, and hears back once all of it is on the disk.
    fn data(&self, peer: &Peer, id: &str, mut stream: UnixStream) -> io::Result<()> {
        let incoming = self.find(&key_of(&[&peer.device, id]));
        let incoming = incoming.ok_or_else(|| wrong("there is no such offer"))?;
        let session = lock(&incoming.state).session;
        let mut batch = Batch::default();
        let result = receive(&incoming, session, &mut stream, &mut batch);
        // Also if the stream has ended in the middle: what is there doesn't have to come again.
        let synced = incoming.sync(&mut batch);
        let result = result.and(synced);
        match &result {
            Ok(()) => stream.write_all(&[ARRIVED])?,
            Err(e) => {
                tracing::debug!("a stream with files has ended: {e}");
                incoming.fail(e);
            }
        }
        result
    }
}

fn receive(
    incoming: &Incoming,
    session: u64,
    stream: &mut UnixStream,
    batch: &mut Batch,
) -> io::Result<()> {
    let mut data = Vec::new();
    loop {
        let Some((n, chunk, length)) = read_head(stream)? else {
            return Ok(());
        };
        // Before anything of it is read
        incoming.place(session, n, chunk, length)?;
        data.resize(length, 0);
        stream.read_exact(&mut data)?;
        let mut hash = [0; 32];
        stream.read_exact(&mut hash)?;
        if *blake3::hash(&data).as_bytes() != hash {
            return Err(wrong("a part is damaged"));
        }
        incoming.keep((session, n, chunk), &data, hash, batch)?;
        stream.write_all(&[ARRIVED])?;
        if batch.bytes >= STEP || batch.files.len() > 500 {
            incoming.sync(batch)?;
        }
    }
}

/// What a part belongs to and how long it is, or `None` at the end
fn read_head(stream: &mut impl Read) -> io::Result<Option<(u32, u32, usize)>> {
    let mut head = [[0; 4]; 3];
    for number in &mut head {
        stream.read_exact(number)?;
    }
    let [n, chunk, length] = head.map(u32::from_be_bytes);
    if n == END {
        return Ok(None);
    }
    if u64::from(length) > CHUNK {
        return Err(wrong("the part is too long"));
    }
    Ok(Some((n, chunk, length as usize)))
}
