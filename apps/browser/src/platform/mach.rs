//! Mach ports, which are how the processes of Ladybird talk on macOS.
//!
//! A port is a queue in the kernel. One process can take messages out, with the right to receive, and others can have
//! rights to send. A message can take rights along, and also file descriptors, as rights to a "file port". Nobody can
//! open a port by a path: the hub gets its first ones by asking at a name that we have registered.
//!
//! These functions are in the library that every program has. Some aren't in the headers of Apple
//! (`fileport_makeport`), or are old (`bootstrap_register`), but Ladybird needs the same ones.

use std::ffi::{CStr, CString, c_char, c_int};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::Duration;

use super::message::{Buffer, Incoming, Outgoing, Payload, TRAILER, take_request};

const RIGHT_TO_RECEIVE: u32 = 1;
const MAKE_SEND: u32 = 20;
const MAKE_SEND_ONCE: u32 = 21;

const SEND: i32 = 1;
const RECEIVE: i32 = 2;
/// If there isn't enough space, the message stays where it is, and says how much it needs.
const KEEP_LARGE: i32 = 4;
const SEND_TIMEOUT: i32 = 0x10;
const RECEIVE_TIMEOUT: i32 = 0x100;
/// The kernel says who has sent it: 3 is the kind of trailer that has the process.
const WITH_SENDER: i32 = 3 << 24;

const SEND_INVALID_DEST: i32 = 0x1000_0003;
const SEND_TIMED_OUT: i32 = 0x1000_0004;
const RECEIVE_TIMED_OUT: i32 = 0x1000_4003;
const RECEIVE_TOO_LARGE: i32 = 0x1000_4004;
/// Bits in errors that say what else went wrong
const ERROR_DETAILS: i32 = 0x3e00;

/// What we want to hear about a port of ours
const NO_SENDERS: i32 = 70;
const LIMITS: i32 = 1;
/// How many messages can wait, which is the most that there is
const LONGEST_QUEUE: i32 = 1024;

/// How long to wait for space in the queue of the hub. It doesn't respond then.
const PATIENCE: Duration = Duration::from_secs(5);
const USUAL_SPACE: usize = 64 * 1024;

unsafe extern "C" {
    static mach_task_self_: u32;
    static bootstrap_port: u32;

    fn mach_msg(
        message: *mut u64,
        options: i32,
        send_size: u32,
        receive_size: u32,
        receive_from: u32,
        timeout: u32,
        notify: u32,
    ) -> i32;
    fn mach_msg_destroy(message: *mut u64);
    fn mach_port_allocate(task: u32, right: u32, name: *mut u32) -> i32;
    fn mach_port_insert_right(task: u32, name: u32, right: u32, kind: u32) -> i32;
    fn mach_port_deallocate(task: u32, name: u32) -> i32;
    fn mach_port_mod_refs(task: u32, name: u32, right: u32, difference: i32) -> i32;
    fn mach_port_set_attributes(
        task: u32,
        name: u32,
        what: i32,
        values: *mut i32,
        count: u32,
    ) -> i32;
    fn mach_port_request_notification(
        task: u32,
        name: u32,
        id: i32,
        sync: u32,
        notify: u32,
        notify_kind: u32,
        previous: *mut u32,
    ) -> i32;
    fn mach_error_string(error: i32) -> *const c_char;
    fn vm_deallocate(task: u32, address: usize, size: usize) -> i32;
    fn bootstrap_register(bootstrap: u32, name: *mut c_char, port: u32) -> i32;
    fn fileport_makeport(fd: c_int, port: *mut u32) -> c_int;
    fn fileport_makefd(port: u32) -> c_int;
}

/// This process
fn us() -> u32 {
    // SAFETY: It is set before `main`, and never changes.
    unsafe { mach_task_self_ }
}

fn error(code: i32) -> io::Error {
    // SAFETY: There is a string for every number, which stays forever.
    let text = unsafe { CStr::from_ptr(mach_error_string(code)) };
    io::Error::other(text.to_string_lossy().into_owned())
}

fn check(code: i32) -> io::Result<()> {
    match code {
        0 => Ok(()),
        code => Err(error(code)),
    }
}

/// A right to a port, which is given back when this is dropped
#[derive(Debug)]
pub struct Port {
    name: u32,
    is_receiver: bool,
}

impl Port {
    fn to_send(name: u32) -> Self {
        Self {
            name,
            is_receiver: false,
        }
    }

    /// A new port, with the right to receive
    pub fn new() -> io::Result<Self> {
        let mut port = Self {
            name: 0,
            is_receiver: true,
        };
        // SAFETY: The name is written to a variable of ours.
        check(unsafe { mach_port_allocate(us(), RIGHT_TO_RECEIVE, &raw mut port.name) })?;
        let mut limit = LONGEST_QUEUE;
        // If it fails, there is less space.
        // SAFETY: This takes one number.
        unsafe { mach_port_set_attributes(us(), port.name, LIMITS, &raw mut limit, 1) };
        Ok(port)
    }

    /// A right to send to it. For the kernel, it has the same name, but is counted on its own.
    pub fn sender(&self) -> io::Result<Self> {
        // SAFETY: We have the right to receive.
        check(unsafe { mach_port_insert_right(us(), self.name, self.name, MAKE_SEND) })?;
        Ok(Self::to_send(self.name))
    }

    /// Has the kernel send [`Received::Gone`] to it once nobody has a right to send any more. Someone has to have one
    /// already.
    pub fn tell_when_alone(&self) -> io::Result<()> {
        let mut previous = 0;
        // SAFETY: The port is ours, and nobody has asked for this before, so there is no previous one to give back.
        check(unsafe {
            mach_port_request_notification(
                us(),
                self.name,
                NO_SENDERS,
                0,
                self.name,
                MAKE_SEND_ONCE,
                &raw mut previous,
            )
        })
    }

    /// Lets others find it by a name, for as long as it exists.
    pub fn register(&self, name: &str) -> io::Result<()> {
        let name = CString::new(name)?;
        // The kind of name that this takes is an array of 128 bytes.
        if name.as_bytes_with_nul().len() > 128 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        // SAFETY: The name ends with 0, and is only read.
        check(unsafe { bootstrap_register(bootstrap_port, name.as_ptr().cast_mut(), self.name) })
    }

    /// One that stands for an open file
    pub fn of_file(file: &OwnedFd) -> io::Result<Self> {
        let mut name = 0;
        // SAFETY: The descriptor is open, and the name is written to a variable of ours.
        match unsafe { fileport_makeport(file.as_raw_fd(), &raw mut name) } {
            0 => Ok(Self::to_send(name)),
            _ => Err(io::Error::last_os_error()),
        }
    }

    /// The file that it stands for. It is an error if that is something else.
    pub fn file(&self) -> io::Result<OwnedFd> {
        // SAFETY: Nobody else has the new descriptor.
        unsafe {
            let fd = fileport_makefd(self.name);
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            let file = OwnedFd::from_raw_fd(fd);
            match libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) {
                -1 => Err(io::Error::last_os_error()),
                _ => Ok(file),
            }
        }
    }

    pub fn name(&self) -> u32 {
        self.name
    }

    /// For what someone else gives back
    fn into_name(self) -> u32 {
        std::mem::ManuallyDrop::new(self).name
    }
}

impl Drop for Port {
    fn drop(&mut self) {
        if self.name == 0 || self.name == u32::MAX {
            return;
        }
        // SAFETY: This is the only one with this right.
        unsafe {
            if self.is_receiver {
                mach_port_mod_refs(us(), self.name, RIGHT_TO_RECEIVE, -1);
            } else {
                mach_port_deallocate(us(), self.name);
            }
        }
    }
}

/// Returns what the kernel says. If the message couldn't be delivered, but is still there, what is in it is given back.
fn send(message: &mut Outgoing, payload: &[u8]) -> i32 {
    // SAFETY: The buffer has a whole message, and memory that it mentions is borrowed until the call is over.
    unsafe {
        let result = mach_msg(
            message.buffer.pointer(),
            SEND | SEND_TIMEOUT,
            message.size as u32,
            0,
            0,
            PATIENCE.as_millis() as u32,
            0,
        );
        // After other errors, it isn't known what is left of it, and giving back something twice would be worse.
        if matches!(result & !ERROR_DETAILS, SEND_TIMED_OUT) {
            message.forget(payload);
            mach_msg_destroy(message.buffer.pointer());
        }
        result
    }
}

/// Sends one of Ladybird's messages. The rights to send to `ports` are copied.
pub fn send_data(to: &Port, payload: &[u8], ports: &[u32]) -> io::Result<()> {
    check(send(&mut Outgoing::data(to.name, payload, ports), payload))
}

/// Something that was received
pub enum Received {
    Data(Vec<u8>, Vec<Port>),
    /// The other side has ended.
    Gone,
    Notice,
}

/// Where messages are put. It grows if one is large.
pub struct Space(Buffer);

impl Default for Space {
    fn default() -> Self {
        Self(Buffer::new(USUAL_SPACE))
    }
}

/// Waits for the next message.
pub fn receive(from: &Port, space: &mut Space) -> io::Result<Received> {
    if space.0.space() > USUAL_SPACE {
        *space = Space::default();
    }
    loop {
        let size = space.0.space() as u32;
        let options = RECEIVE | KEEP_LARGE;
        // SAFETY: There is as much space as this says.
        let result = unsafe { mach_msg(space.0.pointer(), options, 0, size, from.name, 0, 0) };
        match result {
            0 => break,
            RECEIVE_TOO_LARGE => {
                let needed = space.0.message_size() + TRAILER;
                space.0 = Buffer::new(needed.max(space.0.space() * 2));
            }
            code => return Err(error(code)),
        }
    }
    match Incoming::read(&space.0) {
        Incoming::Data(payload, names) => {
            let ports = names.into_iter().map(Port::to_send).collect();
            let bytes = match payload {
                Payload::Inline(bytes) => bytes,
                Payload::Mapped(_, 0) => Vec::new(),
                Payload::Mapped(address, size) => {
                    // SAFETY: The kernel has mapped it for this message, and nobody else unmaps it.
                    unsafe {
                        let bytes = std::slice::from_raw_parts(address as *const u8, size).to_vec();
                        vm_deallocate(us(), address as usize, size);
                        bytes
                    }
                }
            };
            Ok(Received::Data(bytes, ports))
        }
        Incoming::Gone => Ok(Received::Gone),
        Incoming::Notice => Ok(Received::Notice),
        Incoming::Unknown => {
            // SAFETY: Nothing in it was taken.
            unsafe { mach_msg_destroy(space.0.pointer()) };
            Err(io::Error::other("a message that isn't one of the engine"))
        }
    }
}

/// Waits for someone to ask for ports, and returns which process it is, and where to answer. There is nothing if it takes
/// longer, or if it was something else.
pub fn receive_request(from: &Port, patience: Duration) -> io::Result<Option<(u32, Port)>> {
    let mut buffer = Buffer::for_request();
    let options = RECEIVE | RECEIVE_TIMEOUT | WITH_SENDER;
    let (size, wait) = (buffer.space() as u32, patience.as_millis() as u32);
    // SAFETY: There is as much space as this says.
    match unsafe { mach_msg(buffer.pointer(), options, 0, size, from.name, wait, 0) } {
        0 => {}
        // One that is too large is already gone.
        RECEIVE_TIMED_OUT | RECEIVE_TOO_LARGE => return Ok(None),
        code => return Err(error(code)),
    }
    let found = take_request(&mut buffer);
    // SAFETY: This gives back everything except for the port that was taken out.
    unsafe { mach_msg_destroy(buffer.pointer()) };
    Ok(found.map(|(process, reply)| (process, Port::to_send(reply))))
}

/// Answers it with the port to receive from, and the one to send to.
pub fn answer(to: Port, receiver: Port, sender: Port) -> io::Result<()> {
    let mut message = Outgoing::ports(to.into_name(), receiver.into_name(), sender.into_name());
    let result = send(&mut message, &[]);
    if result == SEND_INVALID_DEST {
        // It has ended in the meantime.
        // SAFETY: The kernel hasn't touched anything in it.
        unsafe { mach_msg_destroy(message.buffer.pointer()) };
    }
    check(result)
}
