//! macOS: Mach ports, POSIX shared memory and `IOSurface`.

use std::cell::{Cell, RefCell};
use std::ffi::{CString, c_void};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use byo::Prop;
use byo::memory::Shared;
use memmap2::{Mmap, MmapMut, MmapOptions};

use super::mach::{self, Port, Received, Space};
use super::{Part, part};

/// Something that comes with a message, or goes with one
#[derive(Debug)]
pub enum Handle {
    /// It is ours.
    File(OwnedFd),
    /// It came from the engine: a file, or an `IOSurface`.
    Port(Port),
}

/// Pictures of pages are only a port, without anything in the message.
pub const SCHEMA: &str = "using Gfx::SharedImage = File;";

/// Where the hub is in a folder with the engine
pub const HUB: &str = "Ladybird.app/Contents/MacOS/ladybird-hub";
/// Where people put it themselves
pub const INSTALLED: &str = "/Applications";

/// Where the engine looks for programs that extensions may start
pub fn hosts() -> PathBuf {
    // It asks for this variable on a Mac, too, but has another folder without it.
    let set = std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty());
    let usual = || byo_kit::folders::home().join("Library/Application Support");
    let folder = set.map_or_else(usual, PathBuf::from);
    folder.join("Ladybird/NativeMessagingHosts")
}

/// Whether the engine expects ⌘ where others have Control
pub const HAS_MAC_KEYS: bool = true;

/// Whether something else has to say how a page scrolls on after fingers. If not, the engine does that by itself.
pub const HAS_MOMENTUM: bool = true;

/// How long it may take until the hub has started. The first time, macOS checks all of it.
const PATIENCE: Duration = Duration::from_secs(60);

/// Whether a process has ended, which can be asked without being its parent
struct Watch(OwnedFd);

impl Watch {
    /// It is an error if it has ended already.
    fn new(process: u32) -> io::Result<Self> {
        // SAFETY: Nobody else has the new descriptor, and only one change is read.
        unsafe {
            let queue = libc::kqueue();
            if queue < 0 {
                return Err(io::Error::last_os_error());
            }
            let queue = OwnedFd::from_raw_fd(queue);
            let mut change: libc::kevent = std::mem::zeroed();
            change.ident = process as usize;
            change.filter = libc::EVFILT_PROC;
            change.flags = libc::EV_ADD;
            change.fflags = libc::NOTE_EXIT;
            let no_events = std::ptr::null_mut();
            match libc::kevent(
                queue.as_raw_fd(),
                &raw const change,
                1,
                no_events,
                0,
                std::ptr::null(),
            ) {
                -1 => Err(io::Error::last_os_error()),
                _ => Ok(Self(queue)),
            }
        }
    }

    fn has_ended(&self) -> bool {
        // SAFETY: There is space for one event, and it doesn't wait.
        unsafe {
            let mut event: libc::kevent = std::mem::zeroed();
            let now: libc::timespec = std::mem::zeroed();
            let no_changes = std::ptr::null();
            libc::kevent(
                self.0.as_raw_fd(),
                no_changes,
                0,
                &raw mut event,
                1,
                &raw const now,
            ) > 0
        }
    }
}

/// Runs the hub, which asks for its ports at a name that it is told.
pub fn start(command: &mut Command) -> io::Result<(Child, Sender, Receiver)> {
    // A name can't be used again right after it was given up.
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!("org.byo.WebView.{}.{number}", std::process::id());
    let door = Port::new()?;
    let door_bell = door.sender()?;
    door.register(&name)?;

    let ours = Port::new()?;
    let to_us = ours.sender()?;
    ours.tell_when_alone()?;
    let theirs = Port::new()?;
    let to_them = theirs.sender()?;

    let child = command.arg(format!("--ui-mach-server={name}")).spawn()?;
    let receiver = Receiver {
        ours,
        process: child.id(),
        waiting: Some(Waiting {
            door,
            _door_bell: door_bell,
            theirs,
            to_us,
        }),
    };
    // What is sent before the hub has its ports stays in the queue.
    Ok((child, Sender(Mutex::new(Some(to_them))), receiver))
}

/// There is nothing for this that the engine, which has a sandbox of its own, could be started in.
pub fn cut_off(_: &mut Command) {}

pub fn can_cut_off() -> bool {
    false
}

pub struct Sender(Mutex<Option<Port>>);

impl Sender {
    pub fn send(&self, payload: Vec<u8>, files: Vec<Arc<Handle>>) -> io::Result<()> {
        // These are only needed until it was sent.
        let mut made = Vec::new();
        let mut names = Vec::with_capacity(files.len());
        for file in &files {
            match &**file {
                Handle::Port(port) => names.push(port.name()),
                Handle::File(file) => {
                    let port = Port::of_file(file)?;
                    names.push(port.name());
                    made.push(port);
                }
            }
        }
        let port = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match &*port {
            Some(port) => mach::send_data(port, &payload, &names),
            None => Err(io::ErrorKind::NotConnected.into()),
        }
    }

    /// The hub ends when it notices that nobody can send any more.
    pub fn close(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// What there is until the hub has asked for its ports
struct Waiting {
    door: Port,
    /// Someone always has to be able to send to it.
    _door_bell: Port,
    theirs: Port,
    to_us: Port,
}

pub struct Receiver {
    ours: Port,
    process: u32,
    waiting: Option<Waiting>,
}

impl Receiver {
    /// Gives the hub its ports.
    fn meet(&mut self) -> io::Result<()> {
        let Some(waiting) = self.waiting.take() else {
            return Ok(());
        };
        let watch = Watch::new(self.process)?;
        let until = Instant::now() + PATIENCE;
        loop {
            // It can also end without asking, for example if another one has the same profile.
            if watch.has_ended() {
                return Err(io::Error::other("it has ended before it was connected"));
            }
            if Instant::now() > until {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let request = mach::receive_request(&waiting.door, Duration::from_millis(200))?;
            // Anyone can ask who knows the name.
            if let Some((process, reply)) = request
                && process == self.process
            {
                return mach::answer(reply, waiting.theirs, waiting.to_us);
            }
        }
    }

    /// Calls that for each message, until the hub has ended.
    pub fn run(mut self, mut each: impl FnMut(&[u8], Vec<Handle>)) {
        if let Err(error) = self.meet() {
            tracing::warn!("the hub: {error}");
            return;
        }
        let mut space = Space::default();
        loop {
            match mach::receive(&self.ours, &mut space) {
                Ok(Received::Data(payload, ports)) => {
                    each(&payload, ports.into_iter().map(Handle::Port).collect())
                }
                Ok(Received::Notice) => {}
                Ok(Received::Gone) => break,
                Err(error) => {
                    tracing::warn!("the connection to the hub: {error}");
                    break;
                }
            }
        }
    }
}

/// Memory with that in it, which the engine can map. It refuses files that are on a disk, so this has to be shared
/// memory, and as others get it as a descriptor, the name goes away at once.
pub fn memory(bytes: &[u8]) -> io::Result<Handle> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = CString::new(format!("/byo-b{:x}-{number:x}", std::process::id()))?;
    let flags = libc::O_RDWR | libc::O_CREAT | libc::O_EXCL;
    // SAFETY: The name ends with 0, and nobody else has the new descriptor.
    let file = unsafe {
        // From before a crash
        libc::shm_unlink(name.as_ptr());
        let fd = libc::shm_open(name.as_ptr(), flags, 0o600);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        libc::shm_unlink(name.as_ptr());
        File::from_raw_fd(fd)
    };
    let length = bytes.len().max(1);
    file.set_len(length as u64)?;
    // SAFETY: Nobody else has it yet.
    let mut map = unsafe { MmapOptions::new().len(length).map_mut(&file)? };
    map[..bytes.len()].copy_from_slice(bytes);
    Ok(Handle::File(file.into()))
}

/// How something that we have opened is sent
pub fn handle(file: OwnedFd) -> Handle {
    Handle::File(file)
}

impl Handle {
    fn open(&self) -> io::Result<File> {
        match self {
            Self::File(file) => Ok(file.try_clone()?.into()),
            Self::Port(port) => Ok(port.file()?.into()),
        }
    }
}

/// All that is in a file that the engine sent, from its start
pub fn contents(handle: &Handle, limit: u64) -> Vec<u8> {
    let Ok(file) = handle.open() else {
        return Vec::new();
    };
    let mut data = Vec::new();
    let mut part = vec![0; 64 * 1024];
    // Wherever the engine is in it, as both share that.
    while let Ok(count @ 1..) = file.read_at(&mut part, data.len() as u64) {
        data.extend_from_slice(&part[..count]);
        if data.len() as u64 >= limit {
            data.truncate(limit as usize);
            break;
        }
    }
    data
}

/// `IOSurface`: memory of the GPU that processes can share. This is one that the engine has made.
struct Surface(*const c_void);

#[link(name = "IOSurface", kind = "framework")]
unsafe extern "C" {
    fn IOSurfaceLookupFromMachPort(port: u32) -> *const c_void;
    fn IOSurfaceGetWidth(surface: *const c_void) -> usize;
    fn IOSurfaceGetHeight(surface: *const c_void) -> usize;
    fn IOSurfaceGetBytesPerRow(surface: *const c_void) -> usize;
    fn IOSurfaceGetAllocSize(surface: *const c_void) -> usize;
    fn IOSurfaceGetPixelFormat(surface: *const c_void) -> u32;
    fn IOSurfaceGetBaseAddress(surface: *const c_void) -> *const u8;
    fn IOSurfaceLock(surface: *const c_void, options: u32, seed: *mut u32) -> i32;
    fn IOSurfaceUnlock(surface: *const c_void, options: u32, seed: *mut u32) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: *const c_void);
}

const READ_ONLY: u32 = 1;
/// Blue, green, red and alpha, a byte each
const BGRA: u32 = u32::from_be_bytes(*b"BGRA");

impl Surface {
    fn new(port: &Port) -> Option<Self> {
        // SAFETY: There is none if the port is something else. Otherwise it is ours to release.
        let surface = unsafe { IOSurfaceLookupFromMachPort(port.name()) };
        let surface = (!surface.is_null()).then_some(Self(surface))?;
        // SAFETY: It is a surface.
        let format = unsafe { IOSurfaceGetPixelFormat(surface.0) };
        if format != BGRA {
            tracing::warn!("pages have colors in an unknown format: {format:#x}");
            return None;
        }
        Some(surface)
    }

    fn size(&self) -> Option<(i32, i32)> {
        // SAFETY: It is a surface.
        let (width, height) = unsafe { (IOSurfaceGetWidth(self.0), IOSurfaceGetHeight(self.0)) };
        let size = (i32::try_from(width).ok()?, i32::try_from(height).ok()?);
        (size.0 > 0 && size.1 > 0).then_some(size)
    }

    /// Calls that with all of it, and how many bytes there are from one row to the next.
    fn read(&self, with: impl FnOnce(&[u8], usize)) -> io::Result<()> {
        // SAFETY: While it is locked, the memory stays where it is, and what the GPU has drawn is there.
        unsafe {
            if IOSurfaceLock(self.0, READ_ONLY, std::ptr::null_mut()) != 0 {
                return Err(io::Error::other("a picture of a page can't be read"));
            }
            let start = IOSurfaceGetBaseAddress(self.0);
            if !start.is_null() {
                let length = IOSurfaceGetAllocSize(self.0);
                let stride = IOSurfaceGetBytesPerRow(self.0);
                with(std::slice::from_raw_parts(start, length), stride);
            }
            IOSurfaceUnlock(self.0, READ_ONLY, std::ptr::null_mut());
        }
        Ok(())
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: Nobody else uses this reference.
        unsafe { CFRelease(self.0) };
    }
}

enum Source {
    Surface(Surface),
    /// A small picture that was drawn by the processor, without gaps
    Memory(Mmap),
}

/// What the compositor gets, as it can only open what has a name
struct Copied {
    shared: Shared,
    map: MmapMut,
}

/// Pixels of 4 bytes. There is a copy for each, which is made when it is shown. As the engine only draws into it again
/// once the compositor has read the copy, nobody writes to the copy while it is read, either.
pub struct Pixels {
    source: Source,
    size: (i32, i32),
    copy: RefCell<Option<Copied>>,
    /// What is still old in the copy
    changed: Cell<Option<Part>>,
}

impl Pixels {
    fn with(source: Source, size: (i32, i32)) -> Self {
        Self {
            source,
            size,
            copy: RefCell::default(),
            changed: Cell::new(Some((0, 0, size.0, size.1))),
        }
    }

    fn length(&self) -> usize {
        self.size.0 as usize * self.size.1 as usize * 4
    }

    /// There is none if there is less memory than that needs.
    pub fn new(handle: &Arc<Handle>, size: (i32, i32)) -> Option<Self> {
        let length = i64::from(size.0) * i64::from(size.1) * 4;
        let file = handle.open().ok()?;
        let metadata = file.metadata().ok()?;
        // Shared memory can't get smaller, which would end this process, but files can.
        let is_right = size.0 > 0 && size.1 > 0 && !metadata.is_file();
        if !is_right || (metadata.len() as i64) < length {
            return None;
        }
        // SAFETY: See above.
        let map = unsafe { MmapOptions::new().len(length as usize).map(&file).ok()? };
        Some(Self::with(Source::Memory(map), size))
    }

    /// Also returns how large it is.
    pub fn of_surface(handle: &Handle) -> Option<(Self, (i32, i32))> {
        let Handle::Port(port) = handle else {
            return None;
        };
        let surface = Surface::new(port)?;
        let size = surface.size()?;
        Some((Self::with(Source::Surface(surface), size), size))
    }

    /// Something in it is new, or all of it.
    pub fn change(&self, changed: Option<Part>) {
        let new = changed.unwrap_or((0, 0, self.size.0, self.size.1));
        let all = self.changed.get().map_or(new, |old| part::both(old, new));
        self.changed.set(Some(all));
    }

    fn copy(&self, to: &mut [u8], changed: Part) -> io::Result<()> {
        match &self.source {
            Source::Surface(surface) => surface.read(|from, stride| {
                part::copy(from, stride, to, self.size, changed);
            }),
            Source::Memory(map) => {
                part::copy(map, self.size.0 as usize * 4, to, self.size, changed);
                Ok(())
            }
        }
    }

    fn share(&self) -> io::Result<Prop> {
        let mut copy = self.copy.borrow_mut();
        let copy = match &mut *copy {
            Some(copy) => copy,
            none => {
                let shared = Shared::new(self.length() as u64)?;
                // SAFETY: Nobody makes it smaller.
                let map = unsafe {
                    MmapOptions::new()
                        .len(self.length())
                        .map_mut(shared.file())?
                };
                none.insert(Copied { shared, map })
            }
        };
        if let Some(changed) = self.changed.get() {
            self.copy(&mut copy.map, changed)?;
            self.changed.set(None);
        }
        Ok(copy.shared.prop())
    }

    /// What says to the compositor where it is, with all that is new
    pub fn prop(&self) -> Option<Prop> {
        self.share()
            .map_err(|error| tracing::warn!("a picture can't be shared: {error}"))
            .ok()
    }

    pub fn bytes(&self) -> Option<Vec<u8>> {
        let mut bytes = vec![0; self.length()];
        self.copy(&mut bytes, (0, 0, self.size.0, self.size.1))
            .ok()?;
        Some(bytes)
    }
}
