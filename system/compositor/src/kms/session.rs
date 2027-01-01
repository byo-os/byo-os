//! Who lets us use screens, keyboards and so on, and when: seatd or logind, through libseat, or nobody, as we are root.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{CString, c_char, c_int, c_void};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use bevy::log::{info, warn};

use super::console::{Console, Guard, Wish};
use super::library::Library;

/// What has happened to us
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Someone wants to see something else. Nothing may be used any more, and then they wait for [`Session::leave`].
    Away,
    Back,
}

/// Shared with libinput, which opens devices by itself
pub type Session = Rc<dyn Keeper>;

pub trait Keeper {
    /// Such as `seat0`
    fn seat(&self) -> String;
    fn open(&self, path: &Path) -> io::Result<OwnedFd>;
    fn close(&self, fd: OwnedFd);
    /// There is something to [`read`](Self::read) if this can be read.
    fn fd(&self) -> Option<RawFd>;
    fn read(&self) -> Vec<Change>;
    /// After [`Change::Away`]
    fn leave(&self);
    fn switch_to(&self, console: i32) -> io::Result<()>;
    fn is_active(&self) -> bool;
}

/// Ask seatd or logind, or else take the console. Call this while there is only one thread.
///
/// The guard puts back what has to be at the end. It keeps `screen` for that, if there is one.
pub fn start(screen: Option<super::fbdev::Kept>) -> io::Result<(Session, Option<Guard>)> {
    let wants_none = std::env::var("BYO_SEAT").is_ok_and(|v| v == "direct");
    let seat = match wants_none {
        true => Err("BYO_SEAT=direct".to_owned()),
        false => Seat::start(),
    };
    match seat {
        Ok(seat) => {
            let guard = screen.map(|s| Guard::start(None, Some(s))).transpose()?;
            Ok((Rc::new(seat), guard))
        }
        Err(e) => {
            // The log of Bevy doesn't exist yet.
            eprintln!("byo-compositor: no libseat ({e}), so I open the devices myself");
            let console = Console::open()?;
            let guard = Guard::start(console.as_ref(), screen)?;
            let is_active = match &console {
                Some(console) => console.take()?,
                None => true,
            };
            let direct = Direct {
                console: console.map(RefCell::new),
                is_active: Cell::new(is_active),
            };
            Ok((Rc::new(direct), Some(guard)))
        }
    }
}

fn open_as_we_are(path: &Path) -> io::Result<OwnedFd> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_CLOEXEC | libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(path)?;
    Ok(file.into())
}

/// We have the rights ourselves, and the console, if there is one.
struct Direct {
    console: Option<RefCell<Console>>,
    is_active: Cell<bool>,
}

impl Keeper for Direct {
    fn seat(&self) -> String {
        "seat0".to_owned()
    }

    fn open(&self, path: &Path) -> io::Result<OwnedFd> {
        open_as_we_are(path)
    }

    fn close(&self, fd: OwnedFd) {
        drop(fd);
    }

    fn fd(&self) -> Option<RawFd> {
        Some(self.console.as_ref()?.borrow().fd())
    }

    fn read(&self) -> Vec<Change> {
        let Some(console) = &self.console else {
            return Vec::new();
        };
        let wishes = console.borrow_mut().read();
        let change = |wish| match wish {
            Wish::Leave => Change::Away,
            Wish::Enter => {
                console.borrow().enter();
                self.is_active.set(true);
                Change::Back
            }
        };
        wishes.into_iter().map(change).collect()
    }

    fn leave(&self) {
        self.is_active.set(false);
        if let Some(console) = &self.console {
            console.borrow().leave();
        }
    }

    fn switch_to(&self, number: i32) -> io::Result<()> {
        match &self.console {
            Some(console) => console.borrow().switch_to(number),
            None => Ok(()),
        }
    }

    fn is_active(&self) -> bool {
        self.is_active.get()
    }
}

/// How long seatd or logind may take to say that we are on the screen
const PATIENCE: Duration = Duration::from_secs(5);

type Listener = extern "C" fn(seat: *mut c_void, data: *mut c_void);

#[repr(C)]
struct Listeners {
    enable: Listener,
    disable: Listener,
}

static LISTENERS: Listeners = Listeners {
    enable: on_enable,
    disable: on_disable,
};

/// What libseat has said since we asked last
#[derive(Default)]
struct Told(RefCell<Vec<Change>>);

extern "C" fn on_enable(_: *mut c_void, data: *mut c_void) {
    // SAFETY: `data` is the `Told` of the seat, which lives longer than that.
    let told = unsafe { &*data.cast::<Told>() };
    told.0.borrow_mut().push(Change::Back);
}

extern "C" fn on_disable(_: *mut c_void, data: *mut c_void) {
    // SAFETY: as above
    let told = unsafe { &*data.cast::<Told>() };
    told.0.borrow_mut().push(Change::Away);
}

type Plain = unsafe extern "C" fn(*mut c_void) -> c_int;

/// The functions of libseat, which is only loaded here, so that the compositor starts without it, too
struct Functions {
    open_seat: unsafe extern "C" fn(*const Listeners, *mut c_void) -> *mut c_void,
    close_seat: Plain,
    disable_seat: Plain,
    open_device: unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_int) -> c_int,
    close_device: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    seat_name: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    switch_session: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    get_fd: Plain,
    dispatch: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
}

impl Functions {
    fn load() -> Result<Self, String> {
        let library = Library::open(c"libseat.so.1")?;
        // SAFETY: These are the types in its header.
        unsafe {
            Ok(Self {
                open_seat: library.find(c"libseat_open_seat")?,
                close_seat: library.find(c"libseat_close_seat")?,
                disable_seat: library.find(c"libseat_disable_seat")?,
                open_device: library.find(c"libseat_open_device")?,
                close_device: library.find(c"libseat_close_device")?,
                seat_name: library.find(c"libseat_seat_name")?,
                switch_session: library.find(c"libseat_switch_session")?,
                get_fd: library.find(c"libseat_get_fd")?,
                dispatch: library.find(c"libseat_dispatch")?,
            })
        }
    }
}

struct Seat {
    functions: Functions,
    seat: *mut c_void,
    told: Box<Told>,
    /// The number that libseat has for each device
    devices: RefCell<HashMap<RawFd, c_int>>,
    is_active: Cell<bool>,
}

impl Seat {
    fn start() -> Result<Self, String> {
        const BACKEND: &str = "LIBSEAT_BACKEND";
        if std::env::var_os(BACKEND).is_some() {
            return Self::start_with_any();
        }
        // It would also try to do all of it in a process of its own, but then there are two that can put the console back.
        let mut wrong = String::new();
        for backend in ["seatd", "logind"] {
            // SAFETY: There are no other threads yet.
            unsafe { std::env::set_var(BACKEND, backend) };
            let seat = Self::start_with_any();
            // SAFETY: as above
            unsafe { std::env::remove_var(BACKEND) };
            match seat {
                Ok(seat) => return Ok(seat),
                Err(e) => wrong = e,
            }
        }
        Err(wrong)
    }

    fn start_with_any() -> Result<Self, String> {
        let functions = Functions::load()?;
        let told = Box::<Told>::default();
        let data = std::ptr::from_ref(&*told).cast_mut().cast();
        // SAFETY: Both live as long as the seat.
        let seat = unsafe { (functions.open_seat)(&raw const LISTENERS, data) };
        if seat.is_null() {
            return Err(io::Error::last_os_error().to_string());
        }
        let seat = Self {
            functions,
            seat,
            told,
            devices: RefCell::default(),
            is_active: Cell::new(false),
        };
        let started = Instant::now();
        while !seat.is_active.get() && started.elapsed() < PATIENCE {
            // SAFETY: The seat is open.
            if unsafe { (seat.functions.dispatch)(seat.seat, 100) } == -1 {
                return Err(io::Error::last_os_error().to_string());
            }
            seat.take();
        }
        // If it isn't now, we are on a console that nobody sees yet.
        Ok(seat)
    }

    fn take(&self) -> Vec<Change> {
        let changes = self.told.0.take();
        if changes.contains(&Change::Back) {
            self.is_active.set(true);
        }
        changes
    }
}

impl Keeper for Seat {
    fn seat(&self) -> String {
        // SAFETY: It is text that ends with 0, and stays as long as the seat.
        unsafe {
            let name = (self.functions.seat_name)(self.seat);
            match name.is_null() {
                true => "seat0".to_owned(),
                false => std::ffi::CStr::from_ptr(name)
                    .to_string_lossy()
                    .into_owned(),
            }
        }
    }

    fn open(&self, path: &Path) -> io::Result<OwnedFd> {
        let path = CString::new(path.as_os_str().as_bytes())?;
        let mut fd = -1;
        // SAFETY: It reads the path, and writes a number.
        let id = unsafe { (self.functions.open_device)(self.seat, path.as_ptr(), &mut fd) };
        if id == -1 || fd < 0 {
            return Err(io::Error::last_os_error());
        }
        self.devices.borrow_mut().insert(fd, id);
        // SAFETY: libseat leaves it to us to close it.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    fn close(&self, fd: OwnedFd) {
        if let Some(id) = self.devices.borrow_mut().remove(&fd.as_raw_fd()) {
            // SAFETY: It is one that it has given us.
            unsafe { (self.functions.close_device)(self.seat, id) };
        }
    }

    fn fd(&self) -> Option<RawFd> {
        // SAFETY: The seat is open.
        let fd = unsafe { (self.functions.get_fd)(self.seat) };
        (fd >= 0).then_some(fd)
    }

    fn read(&self) -> Vec<Change> {
        // SAFETY: as above
        if unsafe { (self.functions.dispatch)(self.seat, 0) } == -1 {
            warn!("libseat: {}", io::Error::last_os_error());
        }
        self.take()
    }

    fn leave(&self) {
        self.is_active.set(false);
        // SAFETY: as above
        unsafe { (self.functions.disable_seat)(self.seat) };
    }

    fn switch_to(&self, console: i32) -> io::Result<()> {
        // SAFETY: as above
        match unsafe { (self.functions.switch_session)(self.seat, console) } {
            -1 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    }

    fn is_active(&self) -> bool {
        self.is_active.get()
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        info!("the seat is free again");
        // SAFETY: Nobody uses it any more.
        unsafe { (self.functions.close_seat)(self.seat) };
    }
}
