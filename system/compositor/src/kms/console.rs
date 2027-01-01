//! The virtual terminal that we are on: nobody else draws there or gets its keys while we have it, and it is put back as
//! it was at the end, also after a crash.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicI32, Ordering};

use super::fbdev::Kept;

const KDSETMODE: libc::c_ulong = 0x4B3A;
const KDGETMODE: libc::c_ulong = 0x4B3B;
const KDGKBMODE: libc::c_ulong = 0x4B44;
const KDSKBMODE: libc::c_ulong = 0x4B45;
const KD_TEXT: libc::c_int = 0;
const KD_GRAPHICS: libc::c_int = 1;
const K_UNICODE: libc::c_int = 3;
/// The console gets no keys at all, so nobody types into a shell behind us.
const K_OFF: libc::c_int = 4;
const VT_SETMODE: libc::c_ulong = 0x5602;
const VT_GETSTATE: libc::c_ulong = 0x5603;
const VT_RELDISP: libc::c_ulong = 0x5605;
const VT_ACTIVATE: libc::c_ulong = 0x5606;
const VT_AUTO: libc::c_char = 0;
/// The kernel asks us before it switches to another one.
const VT_PROCESS: libc::c_char = 1;
const VT_ACKACQ: libc::c_int = 2;
const TIOCGDEV: libc::c_ulong = 0x8004_5432;

#[repr(C)]
#[derive(Default)]
struct VtMode {
    mode: libc::c_char,
    waitv: libc::c_char,
    relsig: libc::c_short,
    acqsig: libc::c_short,
    frsig: libc::c_short,
}

#[repr(C)]
#[derive(Default)]
struct VtState {
    active: libc::c_ushort,
    signal: libc::c_ushort,
    state: libc::c_ushort,
}

/// An ioctl whose argument is a number
fn set(fd: RawFd, request: libc::c_ulong, value: libc::c_int) -> io::Result<()> {
    // SAFETY: These take a number, and write nowhere.
    match unsafe { libc::ioctl(fd, request as _, libc::c_long::from(value)) } {
        -1 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// An ioctl whose argument is where something is
pub(super) fn call<T>(fd: RawFd, request: libc::c_ulong, value: &mut T) -> io::Result<()> {
    // SAFETY: `T` is what the kernel has for this request, which is up to those who call this.
    match unsafe { libc::ioctl(fd, request as _, std::ptr::from_mut(value)) } {
        -1 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// What the kernel wants
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    /// Someone wants to see another console. It waits for [`Console::leave`].
    Leave,
    /// It is ours again.
    Enter,
}

/// Where the handler of signals puts what has come
static SIGNALS: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_signal(signal: libc::c_int) {
    let byte = [u8::from(signal == libc::SIGUSR2)];
    // SAFETY: `write` may be called from a handler, and this one only reads `byte`.
    unsafe {
        let errno = *libc::__errno_location();
        libc::write(
            SIGNALS.load(Ordering::Relaxed),
            byte.as_ptr().cast(),
            byte.len(),
        );
        *libc::__errno_location() = errno;
    }
}

pub struct Console {
    tty: File,
    number: u16,
    signals: File,
    keys: libc::c_int,
}

/// Two ends of a pipe: for reading and for writing
pub(super) fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut ends = [0; 2];
    // SAFETY: It writes two numbers, which are new files that nobody else has.
    unsafe {
        if libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok((OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])))
    }
}

/// Which console that is, if it is one
fn number_of(fd: RawFd) -> Option<u16> {
    let mut device: libc::c_uint = 0;
    call(fd, TIOCGDEV, &mut device).ok()?;
    let (major, minor) = (device >> 8 & 0xfff, device & 0xff);
    (major == 4 && (1..64).contains(&minor)).then_some(minor as u16)
}

fn open(path: &str) -> io::Result<File> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY | libc::O_CLOEXEC)
        .open(path)
}

fn active(fd: RawFd) -> io::Result<u16> {
    let mut state = VtState::default();
    call(fd, VT_GETSTATE, &mut state)?;
    Ok(state.active)
}

impl Console {
    /// The one that we were started on, or else the one that one sees. `None` if the kernel has no consoles.
    pub fn open() -> io::Result<Option<Self>> {
        let named = std::env::var("XDG_VTNR").ok().and_then(|n| n.parse().ok());
        let own = || {
            let tty = open("/dev/tty").ok()?;
            number_of(tty.as_raw_fd())
        };
        let of_log = || number_of(libc::STDERR_FILENO);
        let number = named.or_else(own).or_else(of_log);
        let number = match number {
            Some(number) => number,
            None => match open("/dev/tty0").and_then(|tty| active(tty.as_raw_fd())) {
                Ok(number) => number,
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return Err(e),
                Err(_) => return Ok(None),
            },
        };
        let tty = open(&format!("/dev/tty{number}"))?;
        let fd = tty.as_raw_fd();
        let mut keys = 0;
        call(fd, KDGKBMODE, &mut keys)?;
        // One that was left that way by someone who has crashed would never get any keys again.
        let keys = if keys == K_OFF { K_UNICODE } else { keys };
        let (signals, sender) = pipe()?;
        let sender = std::os::fd::IntoRawFd::into_raw_fd(sender);
        SIGNALS.store(sender, Ordering::Relaxed);
        Ok(Some(Self {
            tty,
            number,
            signals: signals.into(),
            keys,
        }))
    }

    /// Nobody else draws here from now on. Returns whether one sees it.
    pub fn take(&self) -> io::Result<bool> {
        let fd = self.tty.as_raw_fd();
        for signal in [libc::SIGUSR1, libc::SIGUSR2] {
            // SAFETY: The handler only does what handlers may do.
            unsafe {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = on_signal as *const () as usize;
                action.sa_flags = libc::SA_RESTART;
                libc::sigaction(signal, &action, std::ptr::null_mut());
            }
        }
        set(fd, KDSKBMODE, K_OFF)?;
        set(fd, KDSETMODE, KD_GRAPHICS)?;
        let mut mode = VtMode {
            mode: VT_PROCESS,
            relsig: libc::SIGUSR1 as _,
            acqsig: libc::SIGUSR2 as _,
            ..VtMode::default()
        };
        call(fd, VT_SETMODE, &mut mode)?;
        Ok(active(fd)? == self.number)
    }

    pub fn fd(&self) -> RawFd {
        self.signals.as_raw_fd()
    }

    pub fn read(&mut self) -> Vec<Wish> {
        let mut bytes = [0; 32];
        let count = self.signals.read(&mut bytes).unwrap_or(0);
        let wish = |byte: &u8| match byte {
            0 => Wish::Leave,
            _ => Wish::Enter,
        };
        bytes[..count].iter().map(wish).collect()
    }

    /// We don't use the screen and the keyboard any more, so others can.
    pub fn leave(&self) {
        let _ = set(self.tty.as_raw_fd(), VT_RELDISP, 1);
    }

    pub fn enter(&self) {
        let _ = set(self.tty.as_raw_fd(), VT_RELDISP, VT_ACKACQ);
    }

    pub fn switch_to(&self, number: i32) -> io::Result<()> {
        set(self.tty.as_raw_fd(), VT_ACTIVATE, number)
    }
}

/// As it was: with text, and with keys for whoever reads from it
fn put_back(tty: RawFd, keys: libc::c_int) -> io::Result<()> {
    let mut mode = VtMode {
        mode: VT_AUTO,
        ..VtMode::default()
    };
    set(tty, KDSKBMODE, keys)?;
    call(tty, VT_SETMODE, &mut mode)?;
    let mut old = 0;
    // With text already, it would not be drawn again.
    if call(tty, KDGETMODE, &mut old).is_ok() && old == KD_TEXT {
        set(tty, KDSETMODE, KD_GRAPHICS)?;
    }
    set(tty, KDSETMODE, KD_TEXT)
}

/// A process that waits until this one is gone, and then puts the console back. So that also happens after a crash, or if
/// someone ends us with SIGKILL.
pub struct Guard {
    /// It reads from this, which ends with us.
    _alive: OwnedFd,
}

impl Guard {
    /// Call this while there are no other threads, and before the screen is opened, as that should be closed once we are gone.
    pub fn start(console: Option<&Console>, screen: Option<Kept>) -> io::Result<Self> {
        let (waits, alive) = pipe()?;
        // SAFETY: There is only this thread, so the child can go on like any other program.
        match unsafe { libc::fork() } {
            -1 => Err(io::Error::last_os_error()),
            0 => {
                let tty = console.map(|c| (c.number, c.keys));
                watch(waits.as_raw_fd(), tty, screen);
                // SAFETY: Nothing of the parent may run here, such as what it does at its end.
                unsafe { libc::_exit(0) }
            }
            _ => Ok(Self { _alive: alive }),
        }
    }
}

fn watch(waits: RawFd, tty: Option<(u16, libc::c_int)>, screen: Option<Kept>) {
    // SAFETY: These only change this process, and close files that it doesn't use.
    unsafe {
        // What ends all others, such as Ctrl+C, must not end this one.
        libc::setsid();
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGPIPE] {
            libc::signal(signal, libc::SIG_IGN);
        }
        libc::prctl(libc::PR_SET_NAME, c"byo-console".as_ptr());
        let used = [Some(waits), screen.as_ref().map(Kept::fd)];
        // Also our stdin and stdout, as whoever is at the other end should hear that we are gone.
        for fd in (0..1024).filter(|fd| !used.contains(&Some(*fd))) {
            libc::close(fd);
        }
        let mut poll = libc::pollfd {
            fd: waits,
            events: libc::POLLIN,
            revents: 0,
        };
        while libc::poll(&mut poll, 1, -1) == -1
            && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted
        {}
    }
    if let Some(screen) = screen {
        screen.put_back();
    }
    let Some((number, keys)) = tty else {
        return;
    };
    // If the whole session has ended with us, the kernel has taken the console from all who had it open. So it is only opened
    // now, and again if that has happened in between.
    for _ in 0..10 {
        let tty = open(&format!("/dev/tty{number}"));
        if tty.is_ok_and(|tty| put_back(tty.as_raw_fd(), keys).is_ok()) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Wakes whoever waits for a file, from any thread
pub struct Bell(File);

impl Bell {
    pub fn new() -> io::Result<Self> {
        // SAFETY: It returns a new file, or -1.
        let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        match fd {
            -1 => Err(io::Error::last_os_error()),
            // SAFETY: Nobody else has it.
            fd => Ok(Self(unsafe { File::from_raw_fd(fd) })),
        }
    }

    pub fn ring(&self) {
        let _ = (&self.0).write_all(&1_u64.to_ne_bytes());
    }

    /// Nobody has to wake for what has been before.
    pub fn clear(&self) {
        let _ = (&self.0).read(&mut [0; 8]);
    }

    pub fn fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }
}
