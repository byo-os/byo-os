//! The images that clients have uploaded, for compositors that start again or join late.
//!
//! Large ones are in shared memory: observers of `G` are only told where, with the
//! transmission medium for files that kitty graphics have (`t=f`). So there is one copy of
//! each, and nothing has to go through the pipe again.

use std::collections::VecDeque;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::kitty_gfx::{self, Action, DeleteTarget, KittyGfxCommand, Transmission};
use byo::memory::path_of;
use indexmap::IndexMap;

use crate::process::ProcessId;

/// Smaller ones go through the pipe. Each file needs one of the few file descriptors, of which
/// macOS only gives 256 to a program. Files also have names there, which takes longer.
const SMALL: usize = if cfg!(target_os = "macos") {
    1024 * 1024
} else {
    64 * 1024
};

/// How many files there can be.
const MAX_FILES: usize = if cfg!(target_os = "macos") { 64 } else { 512 };

/// How much is kept for each client. Beyond that, its oldest images are forgotten.
const MAX_KEPT: usize = 256 * 1024 * 1024;

/// How much an observer may have been told about without having read it.
const MAX_UNREAD: usize = 256 * 1024 * 1024;

/// How much base64 goes into one sequence. It has to be a multiple of 4.
const PART: usize = 4 * 1024 * 1024;

type Payload = Arc<Vec<u8>>;

/// The control data of a payload, before the `;`.
fn control(payload: &[u8]) -> &[u8] {
    payload.split(|b| *b == b';').next().unwrap_or_default()
}

/// What a payload says, without its data.
pub fn command(payload: &[u8]) -> Option<KittyGfxCommand> {
    kitty_gfx::parse(control(payload)).ok()
}

pub fn is_upload(command: &KittyGfxCommand) -> bool {
    matches!(command.action, Action::Transmit | Action::TransmitDisplay)
}

/// Whether it says where the data is, rather than having it. Only we may do that.
pub fn is_reference(command: &KittyGfxCommand) -> bool {
    command.transmission != Transmission::Direct
}

/// Whether it is what an observer says about something that it got.
fn is_answer(payload: &[u8]) -> bool {
    let mut pairs = control(payload).split(|b| *b == b',');
    payload.contains(&b';')
        && pairs.all(|p| [b"i=", b"I=", b"p="].iter().any(|k| p.starts_with(*k)))
}

/// One image, as it was uploaded.
#[derive(Debug)]
pub struct Upload {
    pub id: u32,
    number: Option<u32>,
    data: Data,
}

#[derive(Debug)]
enum Data {
    /// What the client has sent.
    Parts(Vec<Payload>),
    File {
        file: std::fs::File,
        length: usize,
        /// The control data, without what says how it is sent.
        control: Vec<(String, String)>,
    },
}

impl Upload {
    /// `can_share` is whether there can be another file.
    pub fn new(id: u32, parts: Vec<Vec<u8>>, can_share: bool) -> Self {
        let number = parts.first().and_then(|p| command(p)?.image_number);
        let size: usize = parts.iter().map(Vec::len).sum();
        let shared = (can_share && size >= SMALL).then(|| share(&parts));
        let data = shared.flatten().unwrap_or_else(|| {
            let parts = parts.into_iter().map(Arc::new).collect();
            Data::Parts(parts)
        });
        Self { id, number, data }
    }

    fn is_file(&self) -> bool {
        matches!(self.data, Data::File { .. })
    }

    fn size(&self) -> usize {
        match &self.data {
            Data::Parts(parts) => parts.iter().map(|p| p.len()).sum(),
            Data::File { length, .. } => *length,
        }
    }

    /// With all data in it. If it is sent `again`, it is only uploaded and not also put
    /// into a tty, as what else was in there is gone.
    fn inline(&self, again: bool) -> Vec<Payload> {
        match &self.data {
            Data::Parts(parts) if again => {
                let mut parts = parts.clone();
                if let Some(first) = parts.first_mut() {
                    let mut new = join(&pairs(first), &[("a", "t")]).into_bytes();
                    new.extend_from_slice(&first[control(first).len()..]);
                    *first = Arc::new(new);
                }
                parts
            }
            Data::Parts(parts) => parts.clone(),
            Data::File {
                file,
                length,
                control,
            } => {
                let data = match read(file, *length) {
                    Ok(data) => BASE64.encode(data),
                    Err(e) => {
                        tracing::warn!("can't read image {}: {e}", self.id);
                        return Vec::new();
                    }
                };
                let mut chunks = data.as_bytes().chunks(PART).enumerate().peekable();
                let mut parts = Vec::new();
                while let Some((i, chunk)) = chunks.next() {
                    let more = if chunks.peek().is_some() { "1" } else { "0" };
                    let mut part = match (i, again) {
                        (0, true) => join(control, &[("a", "t"), ("m", more)]),
                        (0, false) => join(control, &[("m", more)]),
                        _ => format!("m={more}"),
                    }
                    .into_bytes();
                    part.push(b';');
                    part.extend_from_slice(chunk);
                    parts.push(Arc::new(part));
                }
                parts
            }
        }
    }

    /// Where it is, if it is in shared memory. The observer has to answer that.
    fn reference(&self, again: bool) -> Option<Payload> {
        let Data::File { file, control, .. } = &self.data else {
            return None;
        };
        let changes: &[_] = if again {
            &[("a", "t"), ("t", "f")]
        } else {
            &[("t", "f")]
        };
        let control = join(control, changes);
        let path = BASE64.encode(path_of(file));
        Some(Arc::new(format!("{control};{path}").into_bytes()))
    }
}

/// The keys and values of the control data.
fn pairs(payload: &[u8]) -> Vec<(String, String)> {
    let control = String::from_utf8_lossy(control(payload));
    let pairs = control.split(',').filter_map(|pair| pair.split_once('='));
    pairs
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect()
}

fn join(pairs: &[(String, String)], changes: &[(&str, &str)]) -> String {
    let kept = pairs.iter().map(|(k, v)| (k.as_str(), v.as_str()));
    let kept = kept.filter(|(k, _)| changes.iter().all(|(c, _)| c != k));
    let all = kept.chain(changes.iter().copied());
    let all: Vec<_> = all.map(|(k, v)| format!("{k}={v}")).collect();
    all.join(",")
}

/// Put an upload into shared memory.
fn share(parts: &[Vec<u8>]) -> Option<Data> {
    let mut encoded = Vec::with_capacity(parts.iter().map(Vec::len).sum());
    let mut all: Vec<(String, String)> = Vec::new();
    for part in parts {
        let length = control(part).len();
        encoded.extend_from_slice(part.get(length + 1..).unwrap_or_default());
        // Some only say how large it is at the end.
        for (key, value) in pairs(part) {
            if all.iter().all(|(k, _)| *k != key) {
                all.push((key, value));
            }
        }
    }
    all.retain(|(key, _)| !matches!(key.as_str(), "m" | "q" | "t"));
    // The observer says what is wrong with it if it isn't valid.
    let data = BASE64.decode(&encoded).ok()?;
    drop(encoded);
    let file = match memory(&data) {
        Ok(file) => file,
        Err(e) => {
            tracing::debug!("no shared memory for an image: {e}");
            return None;
        }
    };
    Some(Data::File {
        file,
        length: data.len(),
        control: all,
    })
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn memory(data: &[u8]) -> std::io::Result<std::fs::File> {
    use std::io::Write as _;
    use std::os::fd::{AsRawFd as _, FromRawFd as _};
    let flags = libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING;
    // SAFETY: The name ends with 0.
    let fd = unsafe { libc::memfd_create(c"byo-image".as_ptr(), flags) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: It is new, so nobody else owns it.
    let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
    file.write_all(data)?;
    // Several can read it, and none of them should change it for the others.
    let seals = libc::F_SEAL_WRITE | libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL;
    // SAFETY: The descriptor is open.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_ADD_SEALS, seals) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(file)
}

/// Files with names are in a folder that only we may open. They go away with us, see
/// `byo::memory`.
#[cfg(target_os = "macos")]
fn memory(data: &[u8]) -> std::io::Result<std::fs::File> {
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt as _;
    let mut file = byo::memory::anonymous()?;
    file.write_all(data)?;
    // Several can read it, and none of them should change it for the others.
    file.set_permissions(std::fs::Permissions::from_mode(0o400))?;
    Ok(file)
}

/// Images are kept as they were sent there.
#[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
fn memory(_: &[u8]) -> std::io::Result<std::fs::File> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(unix)]
fn read(file: &std::fs::File, length: usize) -> std::io::Result<Vec<u8>> {
    let mut data = vec![0; length];
    std::os::unix::fs::FileExt::read_exact_at(file, &mut data, 0)?;
    Ok(data)
}

#[cfg(not(unix))]
fn read(_: &std::fs::File, _: usize) -> std::io::Result<Vec<u8>> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// An observer of `G`.
#[derive(Default)]
struct Reader {
    /// It can't open our memory, because it is on another machine for example.
    is_remote: bool,
    /// What it hasn't answered yet. The memory has to stay until then.
    unread: VecDeque<Arc<Upload>>,
}

#[derive(Default)]
pub struct Images {
    /// By global ID, the oldest first.
    kept: IndexMap<u32, (ProcessId, Arc<Upload>)>,
    readers: IndexMap<ProcessId, Reader>,
}

impl Images {
    pub fn add(&mut self, owner: ProcessId, id: u32, parts: Vec<Vec<u8>>) -> Arc<Upload> {
        self.kept.shift_remove(&id);
        let kept = self.kept.values().map(|(_, upload)| upload);
        let unread = self.readers.values().flat_map(|r| &r.unread);
        let files = kept.chain(unread).filter(|u| u.is_file()).count();
        let upload = Arc::new(Upload::new(id, parts, files < MAX_FILES));
        self.kept.insert(id, (owner, Arc::clone(&upload)));

        let of_owner = self.kept.iter().filter(|(_, (o, _))| *o == owner);
        let of_owner: Vec<_> = of_owner.map(|(id, (_, u))| (*id, u.size())).collect();
        let mut size: usize = of_owner.iter().map(|(_, size)| size).sum();
        for (id, its_size) in of_owner {
            if size <= MAX_KEPT {
                break;
            }
            tracing::debug!("image {id} won't survive a crash of the compositor");
            self.kept.shift_remove(&id);
            size -= its_size;
        }
        upload
    }

    /// Images that are deleted with it are forgotten.
    pub fn delete(&mut self, command: &KittyGfxCommand) {
        match command.delete {
            Some(DeleteTarget::ById {
                id,
                placement: None,
                free: true,
            }) => {
                self.kept.shift_remove(&id);
            }
            Some(DeleteTarget::ByNumber { number, free: true })
                if command.placement_id.is_none() =>
            {
                let mut ids = self.kept.iter().rev();
                let id = ids.find(|(_, (_, u))| u.number == Some(number));
                if let Some(id) = id.map(|(id, _)| *id) {
                    self.kept.shift_remove(&id);
                }
            }
            _ => {}
        }
    }

    pub fn remove_process(&mut self, process: ProcessId) {
        self.kept.retain(|_, (owner, _)| *owner != process);
        self.readers.shift_remove(&process);
    }

    /// What to send to an observer.
    pub fn payloads(&mut self, to: ProcessId, upload: &Arc<Upload>, again: bool) -> Vec<Payload> {
        let reader = self.readers.entry(to).or_default();
        let unread: usize = reader.unread.iter().map(|u| u.size()).sum();
        if reader.is_remote || unread + upload.size() > MAX_UNREAD {
            return upload.inline(again);
        }
        match upload.reference(again) {
            Some(reference) => {
                reader.unread.push_back(Arc::clone(upload));
                vec![reference]
            }
            None => upload.inline(again),
        }
    }

    /// What an observer that is new has to get.
    pub fn for_new(&mut self, observer: ProcessId) -> Vec<Arc<Upload>> {
        self.readers.shift_remove(&observer);
        self.others(observer)
    }

    fn others(&self, observer: ProcessId) -> Vec<Arc<Upload>> {
        let others = self.kept.values().filter(|(owner, _)| *owner != observer);
        others.map(|(_, upload)| Arc::clone(upload)).collect()
    }

    /// Whether a payload from an observer was an answer. If it couldn't open our memory,
    /// this also has everything that it has to get once more, and whether that was there
    /// before.
    pub fn answer(&mut self, from: ProcessId, payload: &[u8]) -> Option<Vec<(Arc<Upload>, bool)>> {
        if !is_answer(payload) {
            return None;
        }
        let id = command(payload)?.image_id;
        let reader = self.readers.entry(from).or_default();
        let Some(at) = reader.unread.iter().position(|u| Some(u.id) == id) else {
            return Some(Vec::new());
        };
        let message = &payload[control(payload).len() + 1..];
        let can_open = !message.starts_with(b"EBADF") && !message.starts_with(b"ENOTSUP");
        if can_open {
            reader.unread.remove(at);
            return Some(Vec::new());
        }
        tracing::info!(
            "pid={} can't open our memory, so it gets images inline",
            from.0
        );
        reader.is_remote = true;
        let unread = std::mem::take(&mut reader.unread);
        // Those that were deleted or replaced in the meantime aren't needed.
        let files = self.others(from).into_iter().filter(|u| u.is_file());
        let again = files.map(|upload| {
            let is_new = unread.iter().any(|u| Arc::ptr_eq(u, &upload));
            (upload, !is_new)
        });
        let again = again.collect();
        Some(again)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(payload: &[u8]) -> String {
        String::from_utf8(payload.to_vec()).unwrap()
    }

    #[test]
    fn answers() {
        assert!(is_answer(b"i=5;OK"));
        assert!(is_answer(b"i=5,p=1;ENOENT: image not found"));
        assert!(!is_answer(b"i=5"));
        assert!(!is_answer(b"i=5,m=0;AAAA"));
        assert!(!is_answer(b";AAAA"));
    }

    #[test]
    fn small_ones_are_sent_as_they_are() {
        let parts = vec![b"i=1,f=100,m=1;AAAA".to_vec(), b"m=0;AAAA".to_vec()];
        let upload = Upload::new(1, parts.clone(), true);
        assert!(upload.reference(false).is_none());
        let sent: Vec<_> = upload.inline(false).iter().map(|p| p.to_vec()).collect();
        assert_eq!(sent, parts);
        let again = upload.inline(true);
        assert_eq!(text(&again[0]), "i=1,f=100,m=1,a=t;AAAA");
        assert_eq!(text(&again[1]), "m=0;AAAA");
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn large_ones_are_in_shared_memory() {
        let data: Vec<u8> = (0..4_000_000_u32).map(|i| (i % 251) as u8).collect();
        let encoded = BASE64.encode(&data);
        let (a, b) = encoded.split_at(1 << 20);
        let parts = vec![
            format!("a=T,i=1,I=7,q=2,f=32,m=1;{a}").into_bytes(),
            format!("m=0,s=1000,v=1000;{b}").into_bytes(),
        ];
        let upload = Upload::new(1, parts.clone(), true);
        assert_eq!((upload.number, upload.size()), (Some(7), data.len()));

        let reference = text(&upload.reference(false).unwrap());
        let (control, path) = reference.split_once(';').unwrap();
        assert_eq!(control, "a=T,i=1,I=7,f=32,s=1000,v=1000,t=f");
        let path = String::from_utf8(BASE64.decode(path).unwrap()).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), data);
        assert!(std::fs::write(&path, b"x").is_err(), "it can't be changed");
        assert!(text(&upload.reference(true).unwrap()).contains("a=t,"));

        let inline = upload.inline(true);
        assert_eq!(inline.len(), 2);
        assert!(text(&inline[0]).starts_with("i=1,I=7,f=32,s=1000,v=1000,a=t,m=1;"));
        let joined: String = inline.iter().map(|p| text(p)).collect();
        let joined: String = joined.split("m=").skip(1).map(|p| &p[2..]).collect();
        assert_eq!(BASE64.decode(joined).unwrap(), data);

        assert!(Upload::new(1, parts, false).reference(false).is_none());
    }

    #[test]
    fn the_oldest_are_forgotten() {
        let mut images = Images::default();
        // It isn't valid, so it is kept as it is.
        let part = |id: u32| {
            let mut part = format!("i={id};").into_bytes();
            part.resize(MAX_KEPT / 3, b'-');
            vec![part]
        };
        for id in 1..=4 {
            images.add(ProcessId(1), id, part(id));
        }
        images.add(ProcessId(2), 5, part(5));
        assert!(images.kept.keys().eq(&[2, 3, 4, 5]));
    }
}
