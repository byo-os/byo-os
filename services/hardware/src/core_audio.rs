//! What CoreAudio of macOS says, and changing it. Only this talks to it.

use std::ffi::{c_char, c_void};
use std::mem::MaybeUninit;
use std::ptr::null;
use std::time::Duration;

use tokio::sync::mpsc::UnboundedSender;

use crate::Input;
use crate::sound::{App, Device, LISTENER, Order, Snapshot};

/// How often to look for what is new
const EVERY: Duration = Duration::from_secs(1);

/// The system itself
const SYSTEM: u32 = 1;

/// The names in the headers of CoreAudio, which are numbers made of four letters
const fn code(name: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*name)
}

const GLOBAL: u32 = code(b"glob");
const OUTPUT: u32 = code(b"outp");
const INPUT: u32 = code(b"inpt");

const DEVICES: u32 = code(b"dev#");
const DEFAULT_OUTPUT: u32 = code(b"dOut");
const DEFAULT_INPUT: u32 = code(b"dIn ");
/// Of processes that use sound, since macOS 14.2
const PROCESSES: u32 = code(b"prs#");
const PROCESS_ID: u32 = code(b"ppid");
const PROCESS_BUNDLE: u32 = code(b"pbid");
const PROCESS_PLAYS: u32 = code(b"piro");
const PROCESS_RECORDS: u32 = code(b"piri");
const NAME: u32 = code(b"lnam");
const STREAMS: u32 = code(b"stm#");
const HIDDEN: u32 = code(b"hidn");
const MUTE: u32 = code(b"mute");
/// The volume of all channels together, as in the menu bar of macOS
const MAIN_VOLUME: u32 = code(b"vmvc");
const VOLUME: u32 = code(b"volm");

const UTF8: u32 = 0x0800_0100;

#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectHasProperty(object: u32, address: *const Address) -> u8;
    fn AudioObjectIsPropertySettable(object: u32, address: *const Address, answer: *mut u8) -> i32;
    fn AudioObjectGetPropertyDataSize(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
    ) -> i32;
    fn AudioObjectGetPropertyData(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
    fn AudioObjectSetPropertyData(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: u32,
        data: *const c_void,
    ) -> i32;
}

// The volume of all channels together is from here.
#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringGetCString(text: *const c_void, to: *mut c_char, size: isize, encoding: u32) -> u8;
    fn CFRelease(object: *const c_void);
}

unsafe extern "C" {
    fn proc_pidpath(pid: i32, to: *mut c_void, size: u32) -> i32;
}

fn address(selector: u32, scope: u32, element: u32) -> Address {
    Address {
        selector,
        scope,
        element,
    }
}

/// Numbers that can have any bits
trait Plain: Copy {}
impl Plain for u32 {}
impl Plain for i32 {}
impl Plain for f32 {}
impl Plain for *const c_void {}

fn read<T: Plain>(object: u32, at: &Address) -> Option<T> {
    let mut size = size_of::<T>() as u32;
    let mut value = MaybeUninit::<T>::uninit();
    // SAFETY: No more than `size` bytes are written, and all of them if that is still the size.
    unsafe {
        let status =
            AudioObjectGetPropertyData(object, at, 0, null(), &mut size, value.as_mut_ptr().cast());
        (status == 0 && size as usize == size_of::<T>()).then(|| value.assume_init())
    }
}

/// How many bytes something has
fn size_of_property(object: u32, at: &Address) -> u32 {
    let mut size = 0;
    // SAFETY: Only the size is written.
    let status = unsafe { AudioObjectGetPropertyDataSize(object, at, 0, null(), &mut size) };
    if status == 0 { size } else { 0 }
}

/// A list of objects
fn list(object: u32, selector: u32) -> Vec<u32> {
    let at = address(selector, GLOBAL, 0);
    let mut size = size_of_property(object, &at);
    let mut all = vec![0u32; size as usize / size_of::<u32>()];
    if all.is_empty() {
        return all;
    }
    size = (all.len() * size_of::<u32>()) as u32;
    // SAFETY: There is space for `size` bytes. If there are less now, it says so.
    let status = unsafe {
        AudioObjectGetPropertyData(object, &at, 0, null(), &mut size, all.as_mut_ptr().cast())
    };
    all.truncate(if status == 0 {
        size as usize / size_of::<u32>()
    } else {
        0
    });
    all
}

fn text(object: u32, selector: u32) -> Option<String> {
    let string: *const c_void = read(object, &address(selector, GLOBAL, 0))?;
    if string.is_null() {
        return None;
    }
    let mut buffer = [0u8; 1024];
    // SAFETY: It is a `CFString` that belongs to us, and is written with a zero at its end.
    let is_there = unsafe {
        let is_there = CFStringGetCString(
            string,
            buffer.as_mut_ptr().cast(),
            buffer.len() as isize,
            UTF8,
        );
        CFRelease(string);
        is_there != 0
    };
    let end = buffer.iter().position(|b| *b == 0)?;
    is_there.then(|| String::from_utf8_lossy(&buffer[..end]).into_owned())
}

fn can_change(object: u32, at: &Address) -> bool {
    let mut answer = 0;
    // SAFETY: Only the answer is written.
    unsafe {
        AudioObjectHasProperty(object, at) != 0
            && AudioObjectIsPropertySettable(object, at, &mut answer) == 0
            && answer != 0
    }
}

fn write<T: Plain>(object: u32, at: &Address, value: T) {
    let size = size_of::<T>() as u32;
    // SAFETY: It reads `size` bytes, which are there.
    let status = unsafe {
        AudioObjectSetPropertyData(object, at, 0, null(), size, (&raw const value).cast())
    };
    if status != 0 {
        tracing::warn!("CoreAudio can't change that: {status}");
    }
}

fn scope(is_output: bool) -> u32 {
    if is_output { OUTPUT } else { INPUT }
}

/// What the volume of a device is changed with: one for all channels, or one for each
fn volumes(device: u32, is_output: bool) -> Vec<Address> {
    let scope = scope(is_output);
    let all = [(MAIN_VOLUME, 0), (VOLUME, 0)];
    let all = all.map(|(selector, element)| address(selector, scope, element));
    if let Some(one) = all.into_iter().find(|at| can_change(device, at)) {
        return vec![one];
    }
    let each = [1, 2].map(|channel| address(VOLUME, scope, channel));
    each.into_iter()
        .filter(|at| can_change(device, at))
        .collect()
}

fn device(id: u32, is_output: bool, chosen: Option<u32>) -> Option<Device> {
    // It has the other direction only.
    if size_of_property(id, &address(STREAMS, scope(is_output), 0)) == 0 {
        return None;
    }
    let volumes = volumes(id, is_output).into_iter();
    let volume = volumes
        .filter_map(|at| read::<f32>(id, &at))
        .reduce(f32::max);
    let mute = address(MUTE, scope(is_output), 0);
    let mute = can_change(id, &mute)
        .then(|| read::<u32>(id, &mute))
        .flatten();
    Some(Device {
        id,
        is_output,
        name: text(id, NAME)?,
        is_chosen: chosen == Some(id),
        volume,
        is_muted: mute.map(|m| m != 0),
    })
}

fn path_of(process: u32) -> Option<String> {
    let pid: i32 = read(process, &address(PROCESS_ID, GLOBAL, 0))?;
    let mut buffer = [0u8; 4096];
    // SAFETY: It writes at most as much as there is space for, and says how much that was.
    let length = unsafe { proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    let length = usize::try_from(length).ok().filter(|l| *l > 0)?;
    Some(String::from_utf8_lossy(buffer.get(..length)?).into_owned())
}

fn snapshot() -> Snapshot {
    let default = |selector| read::<u32>(SYSTEM, &address(selector, GLOBAL, 0));
    let chosen = [
        (true, default(DEFAULT_OUTPUT)),
        (false, default(DEFAULT_INPUT)),
    ];
    let mut now = Snapshot::default();
    for id in list(SYSTEM, DEVICES) {
        if read::<u32>(id, &address(HIDDEN, GLOBAL, 0)).is_some_and(|h| h != 0) {
            continue;
        }
        let both = chosen.into_iter();
        now.devices
            .extend(both.filter_map(|(is_output, chosen)| device(id, is_output, chosen)));
    }
    for id in list(SYSTEM, PROCESSES) {
        for (is_output, selector) in [(true, PROCESS_PLAYS), (false, PROCESS_RECORDS)] {
            if read::<u32>(id, &address(selector, GLOBAL, 0)).is_none_or(|r| r == 0) {
                continue;
            }
            now.apps.push(App {
                id,
                is_output,
                path: path_of(id).unwrap_or_default(),
                bundle: text(id, PROCESS_BUNDLE).unwrap_or_default(),
            });
        }
    }
    now
}

pub fn apply(order: Order) {
    match order {
        Order::Volume(id, is_output, volume) => {
            for at in volumes(id, is_output) {
                write(id, &at, volume);
            }
        }
        Order::Mute(id, is_output, is_muted) => {
            let at = address(MUTE, scope(is_output), 0);
            if can_change(id, &at) {
                write(id, &at, u32::from(is_muted));
            }
        }
        Order::Choose(id, is_output) => {
            let selector = if is_output {
                DEFAULT_OUTPUT
            } else {
                DEFAULT_INPUT
            };
            write(SYSTEM, &address(selector, GLOBAL, 0), id);
        }
    }
}

/// Say what there is, whenever that has changed.
pub fn listen(out: &UnboundedSender<Input>) {
    let _ = LISTENER.set(std::thread::current());
    let mut last = None;
    loop {
        let now = snapshot();
        if last.as_ref() != Some(&now) {
            if out.send(Input::Sound(Some(now.clone()))).is_err() {
                return;
            }
            last = Some(now);
        }
        std::thread::park_timeout(EVERY);
    }
}
