//! The hub of Ladybird, which is the part of the browser without windows.
//!
//! It is a process of its own, started like by Ladybird's own user interface, with a socket for
//! [messages](crate::wire). It starts the others: those that draw pages, run scripts and use the network
//! are all in sandboxes. See `BROWSER.md`.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::record;
use crate::wire::{Kind, Reader, Schema, Unreadable, Value, Writer};

/// The version that the schema is for. `engine/fetch.sh` downloads it.
pub const VERSION: &str = "2026.52.0";
pub const SCHEMA: &str = include_str!("../engine/2026.52.0.schema");

/// Larger ones are in a file.
const LARGEST_INLINE: usize = 64 * 1024;
const HEADER: usize = 12;
const MOST_FILES: usize = 128;
const PAYLOAD: u8 = 0;
const FILES: u8 = 1;
const PAYLOAD_IN_FILE: u8 = 2;

/// How long an answer may take
const PATIENCE: Duration = Duration::from_secs(8);

/// Where the hub is, if it has the right version
pub fn find() -> Option<PathBuf> {
    let name = format!("ladybird-{VERSION}");
    let given = std::env::var_os("BYO_LADYBIRD").map(PathBuf::from);
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")));
    let places = given
        .into_iter()
        .chain(home.map(|data| data.join("byo").join(&name)))
        .chain([
            PathBuf::from("/usr/lib/byo").join(&name),
            PathBuf::from("/usr/local/lib/byo").join(&name),
        ])
        .chain([PathBuf::from("/opt/ladybird")]);
    places
        .map(|place| place.join("libexec/ladybird-hub"))
        .find(|hub| version(hub).as_deref() == Some(VERSION))
}

fn version(hub: &Path) -> Option<String> {
    let output = Command::new(hub).arg("--version").output().ok()?;
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .last()
        .map(str::to_owned)
}

/// What can go wrong
#[derive(Debug)]
pub enum Trouble {
    Io(io::Error),
    Unreadable(String),
    /// It has ended, for example as a browser with the same profile already runs.
    Ended,
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<Unreadable> for Trouble {
    fn from(Unreadable(why): Unreadable) -> Self {
        Self::Unreadable(why)
    }
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::Unreadable(why) => write!(f, "{why}"),
            Self::Ended => write!(f, "it has ended"),
        }
    }
}

/// The connection to it. It ends when this is dropped.
pub struct Hub {
    schema: Arc<Schema>,
    socket: Mutex<UnixStream>,
    answers: Mutex<Receiver<(String, Value)>>,
    child: Child,
}

impl Hub {
    /// Starts it. What it says goes to `tell`, and nothing once it has ended.
    pub fn start(
        hub: &Path,
        arguments: &[String],
        info: &Value,
        tell: impl FnMut(Option<(String, Value)>) + Send + 'static,
    ) -> Result<Self, Trouble> {
        let schema = Arc::new(Schema::parse(SCHEMA));
        let mut encoded = Writer::default();
        encoded.value(&schema, &Kind::Named("Hub::UIInfo".into()), info)?;
        let encoded: String = encoded
            .bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();

        let (ours, theirs) = UnixStream::pair()?;
        let their_fd = theirs.as_raw_fd();
        let mut command = Command::new(hub);
        command
            .args(arguments)
            .arg(format!("--ui-info={encoded}"))
            .arg(format!("--ui-pid={}", std::process::id()))
            .env("INHERITED_HANDLES", format!("ipc:socket:{their_fd}"))
            .stdin(std::process::Stdio::null())
            // Ours is for commands.
            .stdout(std::process::Stdio::from(io::stderr()));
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

        let (sender, answers) = mpsc::channel();
        let reading = ours.try_clone()?;
        let for_reading = schema.clone();
        std::thread::spawn(move || read(&reading, &for_reading, &sender, tell));
        Ok(Self {
            schema,
            socket: Mutex::new(ours),
            answers: Mutex::new(answers),
            child,
        })
    }

    /// Sends a message that has no answer. If it has ended, that is known from the other direction.
    pub fn send(&self, name: &str, values: Value) {
        if let Err(trouble) = self.try_send(name, &values) {
            tracing::warn!("could not send {name}: {trouble}");
        }
    }

    fn try_send(&self, name: &str, values: &Value) -> Result<(), Trouble> {
        let Some(message) = self.schema.server.message(name) else {
            return Err(Trouble::Unreadable("there is no such message".into()));
        };
        let mut written = Writer::message(&self.schema, &self.schema.server, message, values)?;
        let length = written.bytes.len();
        let mut kind = PAYLOAD;
        if length > LARGEST_INLINE {
            written.files.push(Arc::new(in_file(&written.bytes)?));
            written.bytes.clear();
            kind = PAYLOAD_IN_FILE;
        }
        let mut fds: Vec<RawFd> = written.files.iter().map(AsRawFd::as_raw_fd).collect();
        let total = fds.len();
        let mut socket = self.socket.lock().unwrap_or_else(|e| e.into_inner());
        while fds.len() > MOST_FILES {
            let rest = fds.split_off(MOST_FILES);
            write(&mut socket, &header(FILES, 0, MOST_FILES), &fds)?;
            fds = rest;
        }
        let mut bytes = header(kind, length, total).to_vec();
        bytes.extend(written.bytes);
        write(&mut socket, &bytes, &fds)?;
        Ok(())
    }

    /// Asks something, and waits for the answer. Not for use where messages arrive.
    pub fn ask(&self, name: &str, values: Value) -> Result<Value, Trouble> {
        let answers = self.answers.lock().unwrap_or_else(|e| e.into_inner());
        while answers.try_recv().is_ok() {}
        self.try_send(name, &values)?;
        let wanted = format!("{name}.answer");
        loop {
            match answers.recv_timeout(PATIENCE) {
                Ok((name, value)) if name == wanted => return Ok(value),
                Ok(_) => {}
                Err(_) => return Err(Trouble::Ended),
            }
        }
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        let socket = self.socket.lock().unwrap_or_else(|e| e.into_inner());
        let _ = socket.shutdown(std::net::Shutdown::Both);
        drop(socket);
        // It saves cookies and so on first.
        for _ in 0..40 {
            match self.child.try_wait() {
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                _ => return,
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn header(kind: u8, length: usize, files: usize) -> [u8; HEADER] {
    let mut header = [0; HEADER];
    header[0] = kind;
    header[4..8].copy_from_slice(&(length as u32).to_ne_bytes());
    header[8..].copy_from_slice(&(files as u32).to_ne_bytes());
    header
}

/// A file without a name
pub fn memory(name: &std::ffi::CStr, flags: libc::c_uint) -> io::Result<std::fs::File> {
    // SAFETY: The name ends with a zero, and nobody else has the new descriptor.
    unsafe {
        match libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC | flags) {
            -1 => Err(io::Error::last_os_error()),
            fd => Ok(std::fs::File::from_raw_fd(fd)),
        }
    }
}

/// Large messages are in a file that nobody can change any more.
fn in_file(bytes: &[u8]) -> io::Result<OwnedFd> {
    let mut file = memory(c"message", libc::MFD_ALLOW_SEALING)?;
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

fn read(
    socket: &UnixStream,
    schema: &Schema,
    answers: &Sender<(String, Value)>,
    mut tell: impl FnMut(Option<(String, Value)>),
) {
    let (mut bytes, mut files) = (Vec::new(), VecDeque::new());
    loop {
        match receive(socket, &mut bytes, &mut files) {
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
            match Reader::new(payload, its_files).message(schema, &[&schema.client, &schema.server])
            {
                Ok((name, value)) if name.ends_with(".answer") => {
                    let _ = answers.send((name.to_owned(), value));
                }
                Ok((name, value)) => tell(Some((name.to_owned(), value))),
                Err(Unreadable(why)) => tracing::warn!("the hub sent what can't be read: {why}"),
            }
            at += HEADER + inline;
        }
        bytes.drain(..at);
    }
    tell(None);
}

fn from_file(file: OwnedFd, length: usize) -> Option<Vec<u8>> {
    let mut file = std::fs::File::from(file);
    // Whoever wrote it is at the end of it.
    io::Seek::rewind(&mut file).ok()?;
    let mut bytes = Vec::new();
    file.take(length as u64).read_to_end(&mut bytes).ok()?;
    (bytes.len() == length).then_some(bytes)
}

/// What the hub has to know from the start
pub fn info(is_dark: bool, shortcuts: &[&str]) -> Value {
    let languages = std::env::var("LANG").unwrap_or_default();
    let language = languages
        .split('.')
        .next()
        .unwrap_or_default()
        .replace('_', "-");
    let languages: Vec<Value> = match language.as_str() {
        "" | "C" | "POSIX" => vec!["en-US".into()],
        language => vec![language.into()],
    };
    record! {
        browser_shortcuts: shortcuts.iter().map(|&s| s.into()).collect::<Vec<Value>>(),
        interface_color_scheme: if is_dark { "Dark" } else { "Light" },
        supports_selection_clipboard: true,
        supports_private_browsing_windows: true,
        supports_client_side_window_decorations: true,
        preferred_languages: languages,
    }
}
