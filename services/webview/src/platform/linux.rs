//! Linux: a socket, `memfd` and `/proc`.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};

use byo::Prop;
use byo_kit::out::val;

use super::Part;

/// Something that comes with a message, or goes with one
pub type Handle = OwnedFd;

/// What the engine writes in another way than the schema says: nothing
pub const SCHEMA: &str = "";

/// Where the hub is in a folder with the engine
pub const HUB: &str = "libexec/ladybird-hub";
/// Where its own packages are
pub const INSTALLED: &str = "/opt/ladybird";

/// Where the engine looks for programs that extensions may start
pub fn hosts() -> PathBuf {
    byo_kit::folders::config().join("Ladybird/NativeMessagingHosts")
}

/// Whether the engine expects ⌘ where others have Control
pub const HAS_MAC_KEYS: bool = false;

/// Whether something else has to say how a page scrolls on after fingers. If not, the engine does that by itself.
pub const HAS_MOMENTUM: bool = false;

/// Larger ones are in a file.
const LARGEST_INLINE: usize = 64 * 1024;
const HEADER: usize = 12;
const MOST_FILES: usize = 128;
const PAYLOAD: u8 = 0;
const FILES: u8 = 1;
const PAYLOAD_IN_FILE: u8 = 2;

/// Runs the hub, which gets the other end of a socket.
pub fn start(command: &mut Command) -> io::Result<(Child, Sender, Receiver)> {
    let (ours, theirs) = UnixStream::pair()?;
    let their_fd = theirs.as_raw_fd();
    command.env("INHERITED_HANDLES", format!("ipc:socket:{their_fd}"));
    // SAFETY: Only async-signal-safe functions are called between fork and exec.
    unsafe {
        use std::os::unix::process::CommandExt;
        command.pre_exec(move || match libc::fcntl(their_fd, libc::F_SETFD, 0) {
            -1 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
    let child = command.spawn()?;
    drop(theirs);
    let reading = ours.try_clone()?;
    Ok((child, Sender(Mutex::new(ours)), Receiver(reading)))
}

/// Takes away the network of a program and all that it starts: it gets a network of its own, in which there is nobody.
/// If that isn't possible, it isn't started.
pub fn cut_off(command: &mut Command) {
    // SAFETY: These always work.
    let (user, group) = unsafe { (libc::getuid(), libc::getgid()) };
    // People stay who they are in there.
    let files = [
        (c"/proc/self/setgroups", "deny".to_owned()),
        (c"/proc/self/uid_map", format!("{user} {user} 1")),
        (c"/proc/self/gid_map", format!("{group} {group} 1")),
    ];
    // SAFETY: Only async-signal-safe functions are called between fork and exec, and nothing is allocated.
    unsafe {
        use std::os::unix::process::CommandExt;
        command.pre_exec(move || {
            if libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNET) == -1 {
                return Err(io::Error::last_os_error());
            }
            for (path, text) in &files {
                let file = libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
                if file == -1 {
                    return Err(io::Error::last_os_error());
                }
                let written = libc::write(file, text.as_ptr().cast(), text.len());
                let error = io::Error::last_os_error();
                libc::close(file);
                if written != text.len() as isize {
                    return Err(error);
                }
            }
            Ok(())
        });
    }
}

/// Whether [`cut_off`] works here. Some systems and containers don't allow it to ordinary programs.
pub fn can_cut_off() -> bool {
    let mut command = Command::new("true");
    cut_off(&mut command);
    command.status().is_ok_and(|status| status.success())
}

pub struct Sender(Mutex<UnixStream>);

impl Sender {
    pub fn send(&self, mut payload: Vec<u8>, mut files: Vec<Arc<Handle>>) -> io::Result<()> {
        let length = payload.len();
        let mut kind = PAYLOAD;
        if length > LARGEST_INLINE {
            files.push(Arc::new(in_file(&payload)?));
            payload.clear();
            kind = PAYLOAD_IN_FILE;
        }
        let mut fds: Vec<RawFd> = files.iter().map(AsRawFd::as_raw_fd).collect();
        let total = fds.len();
        let mut socket = self.0.lock().unwrap_or_else(|e| e.into_inner());
        while fds.len() > MOST_FILES {
            let rest = fds.split_off(MOST_FILES);
            write(&mut socket, &header(FILES, 0, MOST_FILES), &fds)?;
            fds = rest;
        }
        let mut bytes = header(kind, length, total).to_vec();
        bytes.extend(payload);
        write(&mut socket, &bytes, &fds)
    }

    /// The hub ends when it notices.
    pub fn close(&self) {
        let socket = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let _ = socket.shutdown(std::net::Shutdown::Both);
    }
}

pub struct Receiver(UnixStream);

impl Receiver {
    /// Calls that for each message, until the hub has ended.
    pub fn run(self, mut each: impl FnMut(&[u8], Vec<Handle>)) {
        let (mut bytes, mut files) = (Vec::new(), VecDeque::new());
        loop {
            match receive(&self.0, &mut bytes, &mut files) {
                Ok(0) => break,
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    tracing::warn!("the connection to the hub: {error}");
                    break;
                }
            }
            let mut at = 0;
            while let Some(header) = bytes.get(at..at + HEADER) {
                let number = |at: usize| {
                    u32::from_ne_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
                };
                let (kind, length, count) = (header[0], number(4) as usize, number(8) as usize);
                // These go with the next one.
                if kind == FILES {
                    at += HEADER;
                    continue;
                }
                let inline = if kind == PAYLOAD { length } else { 0 };
                if bytes.len() < at + HEADER + inline || files.len() < count {
                    break;
                }
                let mut its_files: Vec<OwnedFd> = files.drain(..count).collect();
                let from_file = match kind {
                    PAYLOAD_IN_FILE => its_files.pop().and_then(|file| from_file(file, length)),
                    _ => None,
                };
                let payload = from_file
                    .as_deref()
                    .unwrap_or(&bytes[at + HEADER..at + HEADER + inline]);
                each(payload, its_files);
                at += HEADER + inline;
            }
            bytes.drain(..at);
        }
    }
}

fn header(kind: u8, length: usize, files: usize) -> [u8; HEADER] {
    let mut header = [0; HEADER];
    header[0] = kind;
    header[4..8].copy_from_slice(&(length as u32).to_ne_bytes());
    header[8..].copy_from_slice(&(files as u32).to_ne_bytes());
    header
}

/// Large messages are in a file that nobody can change any more.
fn in_file(bytes: &[u8]) -> io::Result<OwnedFd> {
    let mut file = create(c"message")?;
    file.write_all(bytes)?;
    let seals = libc::F_SEAL_WRITE | libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL;
    // SAFETY: It only changes the seals of our own file.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_ADD_SEALS, seals) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(file.into())
}

/// Bytes, with descriptors at the first of them
fn write(socket: &mut UnixStream, bytes: &[u8], fds: &[RawFd]) -> io::Result<()> {
    if fds.is_empty() {
        return socket.write_all(bytes);
    }
    let size = size_of_val(fds) as u32;
    // SAFETY: The buffers live until the call is over, and there is space for the descriptors.
    let sent = unsafe {
        let mut control = vec![0_u64; (libc::CMSG_SPACE(size) as usize).div_ceil(8)];
        let mut part = libc::iovec {
            iov_base: bytes.as_ptr().cast_mut().cast(),
            iov_len: bytes.len(),
        };
        let mut message: libc::msghdr = std::mem::zeroed();
        message.msg_iov = &raw mut part;
        message.msg_iovlen = 1;
        message.msg_control = control.as_mut_ptr().cast();
        message.msg_controllen = libc::CMSG_SPACE(size) as usize;
        let first = libc::CMSG_FIRSTHDR(&raw const message);
        (*first).cmsg_level = libc::SOL_SOCKET;
        (*first).cmsg_type = libc::SCM_RIGHTS;
        (*first).cmsg_len = libc::CMSG_LEN(size) as usize;
        std::ptr::copy_nonoverlapping(fds.as_ptr(), libc::CMSG_DATA(first).cast(), fds.len());
        libc::sendmsg(socket.as_raw_fd(), &raw const message, libc::MSG_NOSIGNAL)
    };
    match sent {
        -1 => Err(io::Error::last_os_error()),
        sent => socket.write_all(&bytes[sent as usize..]),
    }
}

/// Reads what there is, with the descriptors
fn receive(
    socket: &UnixStream,
    bytes: &mut Vec<u8>,
    files: &mut VecDeque<OwnedFd>,
) -> io::Result<usize> {
    let mut buffer = [0_u8; LARGEST_INLINE];
    let size = (MOST_FILES * size_of::<RawFd>()) as u32;
    // SAFETY: The buffers live until the call is over, and each descriptor is taken once.
    unsafe {
        let mut control = vec![0_u64; (libc::CMSG_SPACE(size) as usize).div_ceil(8)];
        let mut part = libc::iovec {
            iov_base: buffer.as_mut_ptr().cast(),
            iov_len: buffer.len(),
        };
        let mut message: libc::msghdr = std::mem::zeroed();
        message.msg_iov = &raw mut part;
        message.msg_iovlen = 1;
        message.msg_control = control.as_mut_ptr().cast();
        message.msg_controllen = control.len() * 8;
        let read = libc::recvmsg(socket.as_raw_fd(), &raw mut message, libc::MSG_CMSG_CLOEXEC);
        if read == -1 {
            return Err(io::Error::last_os_error());
        }
        let mut header = libc::CMSG_FIRSTHDR(&raw const message);
        while !header.is_null() {
            if (*header).cmsg_level == libc::SOL_SOCKET && (*header).cmsg_type == libc::SCM_RIGHTS {
                let count = ((*header).cmsg_len - libc::CMSG_LEN(0) as usize) / size_of::<RawFd>();
                let data = libc::CMSG_DATA(header).cast::<RawFd>();
                files.extend(
                    (0..count).map(|at| OwnedFd::from_raw_fd(data.add(at).read_unaligned())),
                );
            }
            header = libc::CMSG_NXTHDR(&raw const message, header);
        }
        bytes.extend_from_slice(&buffer[..read as usize]);
        Ok(read as usize)
    }
}

fn from_file(file: OwnedFd, length: usize) -> Option<Vec<u8>> {
    let mut file = std::fs::File::from(file);
    // Whoever wrote it is at the end of it.
    io::Seek::rewind(&mut file).ok()?;
    let mut bytes = Vec::new();
    file.take(length as u64).read_to_end(&mut bytes).ok()?;
    (bytes.len() == length).then_some(bytes)
}

/// A new file in memory. The engine changes its seals.
fn create(name: &std::ffi::CStr) -> io::Result<File> {
    let flags = libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING;
    // SAFETY: The name ends with a zero, and nobody else has the new descriptor.
    unsafe {
        match libc::memfd_create(name.as_ptr(), flags) {
            -1 => Err(io::Error::last_os_error()),
            fd => Ok(File::from_raw_fd(fd)),
        }
    }
}

/// Memory with that in it, which the engine can map
pub fn memory(bytes: &[u8]) -> io::Result<Handle> {
    let mut file = create(c"byo-webview")?;
    file.write_all(bytes)?;
    Ok(file.into())
}

/// How something that we have opened is sent
pub fn handle(file: OwnedFd) -> Handle {
    file
}

/// All that is in a file that the engine sent, from its start
pub fn contents(handle: &Handle, limit: u64) -> Vec<u8> {
    let mut data = Vec::new();
    let path = format!("/proc/self/fd/{}", handle.as_raw_fd());
    if let Ok(file) = File::open(path) {
        let _ = file.take(limit).read_to_end(&mut data);
    }
    data
}

/// Pixels of 4 bytes without gaps. The compositor opens the memory of the engine itself.
pub struct Pixels {
    file: Arc<Handle>,
    length: usize,
}

impl Pixels {
    /// There is none if there is less memory than that needs.
    pub fn new(file: &Arc<Handle>, size: (i32, i32)) -> Option<Self> {
        let bytes = i64::from(size.0) * i64::from(size.1) * 4;
        // SAFETY: Descriptors stay open while they are borrowed.
        let length = unsafe {
            let mut stat: libc::stat = std::mem::zeroed();
            if libc::fstat(file.as_raw_fd(), &raw mut stat) == -1 {
                0
            } else {
                stat.st_size
            }
        };
        let is_right = size.0 > 0 && size.1 > 0 && length >= bytes;
        is_right.then(|| Self {
            file: file.clone(),
            length: bytes as usize,
        })
    }

    /// Only macOS has pictures that say themselves how large they are.
    pub fn of_surface(_: &Handle) -> Option<(Self, (i32, i32))> {
        None
    }

    /// Something in it is new. As nothing is copied, that doesn't matter.
    pub fn change(&self, _: Option<Part>) {}

    /// What says to the compositor where it is
    pub fn prop(&self) -> Option<Prop> {
        let (process, file) = (std::process::id(), self.file.as_raw_fd());
        Some(val("path", format!("/proc/{process}/fd/{file}")))
    }

    pub fn bytes(&self) -> Option<Vec<u8>> {
        let mut bytes = vec![0; self.length];
        let file = File::from(self.file.try_clone().ok()?);
        file.read_exact_at(&mut bytes, 0).ok()?;
        Some(bytes)
    }
}
