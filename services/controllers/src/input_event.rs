//! What `linux/input.h` and `linux/uinput.h` have: events, what a device has, and making devices.

use std::os::fd::RawFd;

pub const EV_SYN: u16 = 0;
pub const EV_KEY: u16 = 1;
pub const EV_ABS: u16 = 3;
pub const EV_FF: u16 = 0x15;
/// The kernel asks a device of ours for something.
pub const EV_UINPUT: u16 = 0x101;

pub const ABS_X: u16 = 0;
pub const ABS_Y: u16 = 1;
pub const ABS_Z: u16 = 2;
pub const ABS_RX: u16 = 3;
pub const ABS_RY: u16 = 4;
pub const ABS_RZ: u16 = 5;

/// How the kernel makes numbers for requests: a direction (1 writes, 2 reads), how many bytes, a group, and which one
pub const fn request(direction: u32, group: u8, number: u32, size: usize) -> libc::c_ulong {
    (direction << 30 | (size as u32) << 16 | (group as u32) << 8 | number) as libc::c_ulong
}

const fn read(number: u32, size: usize) -> libc::c_ulong {
    request(2, b'E', number, size)
}

/// As in the kernel, where `time` has two longs
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Raw {
    time: [libc::c_long; 2],
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

impl Raw {
    pub const SIZE: usize = size_of::<Self>();

    pub fn new(kind: u16, code: u16, value: i32) -> Self {
        Self {
            kind,
            code,
            value,
            ..Self::default()
        }
    }

    pub fn from_bytes(bytes: &[u8; Self::SIZE]) -> Self {
        // SAFETY: It is only made of numbers, and has no gaps.
        unsafe { std::ptr::read_unaligned(bytes.as_ptr().cast()) }
    }

    pub fn bytes(&self) -> [u8; Self::SIZE] {
        // SAFETY: as above
        unsafe { std::mem::transmute(*self) }
    }
}

/// `input_absinfo`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Axis {
    pub value: i32,
    pub min: i32,
    pub max: i32,
    pub fuzz: i32,
    pub flat: i32,
    pub resolution: i32,
}

impl Axis {
    /// From 0 to 1
    pub fn part(&self, value: i32) -> f32 {
        let length = (f64::from(self.max) - f64::from(self.min)).max(1.0);
        ((f64::from(value) - f64::from(self.min)) / length).clamp(0.0, 1.0) as f32
    }
}

/// `input_id`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Id {
    pub bus: u16,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
}

/// A set of numbers, one bit for each
#[derive(Debug, Clone)]
pub struct Bits([u8; 96]);

impl Bits {
    #[cfg(test)]
    pub fn of(numbers: &[u16]) -> Self {
        let mut bits = Self([0; 96]);
        for n in numbers {
            bits.0[usize::from(n / 8)] |= 1 << (n % 8);
        }
        bits
    }

    pub fn has(&self, number: u16) -> bool {
        let number = usize::from(number);
        let byte = self.0.get(number / 8).copied().unwrap_or(0);
        byte >> (number % 8) & 1 == 1
    }
}

fn read_bits(fd: RawFd, number: u32) -> Bits {
    let mut bits = Bits([0; 96]);
    // SAFETY: It writes at most as many bytes as are said.
    unsafe { libc::ioctl(fd, read(number, bits.0.len()) as _, bits.0.as_mut_ptr()) };
    bits
}

/// Which codes a device has of a kind
pub fn bits(fd: RawFd, kind: u16) -> Bits {
    read_bits(fd, 0x20 + u32::from(kind))
}

pub fn props(fd: RawFd) -> Bits {
    read_bits(fd, 0x09)
}

pub fn axis(fd: RawFd, code: u16) -> Axis {
    let mut axis = Axis::default();
    let number = 0x40 + u32::from(code);
    // SAFETY: as above
    unsafe { libc::ioctl(fd, read(number, size_of::<Axis>()) as _, &raw mut axis) };
    axis
}

pub fn id(fd: RawFd) -> Id {
    let mut id = Id::default();
    // SAFETY: as above
    unsafe { libc::ioctl(fd, read(0x02, size_of::<Id>()) as _, &raw mut id) };
    id
}

fn string(fd: RawFd, number: u32) -> String {
    let mut text = [0_u8; 256];
    // SAFETY: as above
    let count = unsafe { libc::ioctl(fd, read(number, text.len()) as _, text.as_mut_ptr()) };
    let text = &text[..usize::try_from(count).unwrap_or(0).min(text.len())];
    let text = text.split(|b| *b == 0).next().unwrap_or_default();
    String::from_utf8_lossy(text).trim().to_owned()
}

pub fn name(fd: RawFd) -> String {
    string(fd, 0x06)
}

/// Where it is connected
pub fn place(fd: RawFd) -> String {
    string(fd, 0x07)
}

pub fn serial(fd: RawFd) -> String {
    string(fd, 0x08)
}

pub fn grab(fd: RawFd, is_ours: bool) -> bool {
    let number = request(1, b'E', 0x90, size_of::<libc::c_int>());
    // SAFETY: It takes a number, not an address.
    unsafe { libc::ioctl(fd, number as _, libc::c_int::from(is_ours)) == 0 }
}

/// `ff_effect`, with the part for two motors. The largest part has an address in it, so it begins at 16.
#[repr(C, align(8))]
#[derive(Clone, Copy, Default)]
pub struct Effect {
    kind: u16,
    pub id: i16,
    direction: u16,
    trigger: [u16; 2],
    length: u16,
    delay: u16,
    gap: u16,
    pub strong: u16,
    pub weak: u16,
    rest: [u8; 28],
}

const _: () = assert!(size_of::<Effect>() == 48 || cfg!(target_pointer_width = "32"));

/// Returns the number of the effect, or nothing if it can't rumble. -1 is for a new one.
pub fn upload_rumble(fd: RawFd, id: i16, strong: u16, weak: u16, time: u16) -> Option<i16> {
    let mut effect = Effect {
        kind: 0x50,
        id,
        length: time,
        strong,
        weak,
        ..Effect::default()
    };
    let number = request(1, b'E', 0x80, size_of::<Effect>());
    // SAFETY: It reads the effect, and writes its number into it.
    let done = unsafe { libc::ioctl(fd, number as _, &raw mut effect) };
    (done >= 0).then_some(effect.id)
}
