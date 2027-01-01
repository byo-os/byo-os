//! Cameras that Linux itself has a driver for, which are nearly all with USB: Video4Linux, straight from `/dev/video*`.
//!
//! The kernel fills a few pieces of memory by turns, and says which one is ready. The numbers and structures are those of
//! `linux/videodev2.h`.

use byo_kit::tr;
use std::fs::File;
use std::io;
use std::mem::zeroed;
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::time::Instant;

use memmap2::{MmapOptions, MmapRaw};

use super::{Backend, Camera, Facing, Feed, LONGEST, WAIT, Wish};
use crate::frame::Frame;

pub struct V4l2;

// -- What the kernel wants -----------------------------------------------------------------

/// Not all of what is in these matters to us.
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct Capability {
    driver: [u8; 16],
    card: [u8; 32],
    bus: [u8; 32],
    version: u32,
    all: u32,
    /// Those of this one of its files
    own: u32,
    reserved: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct FormatInfo {
    index: u32,
    kind: u32,
    flags: u32,
    description: [u8; 32],
    format: u32,
    code: u32,
    reserved: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct SizeInfo {
    index: u32,
    format: u32,
    kind: u32,
    /// Width and height, or the smallest and largest width and its step, and the same for the height
    sizes: [u32; 6],
    reserved: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct IntervalInfo {
    index: u32,
    format: u32,
    width: u32,
    height: u32,
    kind: u32,
    /// The time for one picture as a fraction, or the shortest one, the longest one and the step
    times: [u32; 6],
    reserved: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct Picture {
    width: u32,
    height: u32,
    format: u32,
    field: u32,
    stride: u32,
    size: u32,
    color_space: u32,
    private: u32,
    flags: u32,
    encoding: u32,
    /// 1 if black is 0 and white 255, 2 if they are 16 and 235, or 0 for what is usual
    range: u32,
    transfer: u32,
}

/// In a union with others that have pointers in them, so it begins where these could
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct Format {
    kind: u32,
    _pointers: [usize; 0],
    picture: Picture,
    rest: [u32; (200 - size_of::<Picture>()) / 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct Speed {
    kind: u32,
    can: u32,
    mode: u32,
    time: [u32; 2],
    rest: [u32; 46],
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct Wanted {
    count: u32,
    kind: u32,
    memory: u32,
    can: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct Buffer {
    index: u32,
    kind: u32,
    used: u32,
    flags: u32,
    field: u32,
    time: libc::timeval,
    code: [u32; 4],
    sequence: u32,
    memory: u32,
    /// A union with a pointer. For us, it is where the memory is in the file.
    offset: Offset,
    length: u32,
    reserved: u32,
    request: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
union Offset {
    offset: u32,
    pointer: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct Control {
    id: u32,
    value: i32,
}

// These are a part of the numbers of requests, so a mistake would be a request that nobody knows.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<Capability>() == 104 && size_of::<FormatInfo>() == 64);
    assert!(size_of::<SizeInfo>() == 44 && size_of::<IntervalInfo>() == 52);
    assert!(size_of::<Format>() == 208 && size_of::<Speed>() == 204);
    assert!(size_of::<Wanted>() == 20 && size_of::<Buffer>() == 88);
};

/// The number of a request, as `_IOWR` and the others make it. On MIPS, PowerPC and SPARC, it would be another one.
const fn number(direction: u32, request: u32, size: usize) -> u32 {
    direction << 30 | (size as u32) << 16 | (b'V' as u32) << 8 | request
}

const WRITE: u32 = 1;
const READ: u32 = 2;
const BOTH: u32 = 3;

const CAPABILITIES: u32 = number(READ, 0, size_of::<Capability>());
const FORMATS: u32 = number(BOTH, 2, size_of::<FormatInfo>());
const SET_FORMAT: u32 = number(BOTH, 5, size_of::<Format>());
const WANT_BUFFERS: u32 = number(BOTH, 8, size_of::<Wanted>());
const ASK_BUFFER: u32 = number(BOTH, 9, size_of::<Buffer>());
const GIVE_BUFFER: u32 = number(BOTH, 15, size_of::<Buffer>());
const TAKE_BUFFER: u32 = number(BOTH, 17, size_of::<Buffer>());
const START: u32 = number(WRITE, 18, size_of::<i32>());
const STOP: u32 = number(WRITE, 19, size_of::<i32>());
const SET_SPEED: u32 = number(BOTH, 22, size_of::<Speed>());
const GET_CONTROL: u32 = number(BOTH, 27, size_of::<Control>());
const SIZES: u32 = number(BOTH, 74, size_of::<SizeInfo>());
const INTERVALS: u32 = number(BOTH, 75, size_of::<IntervalInfo>());

/// It gives pictures, and has them in memory that we can see.
const CAN_CAPTURE: u32 = 1;
const CAN_STREAM: u32 = 0x0400_0000;
/// `own` counts instead of `all`.
const HAS_OWN: u32 = 0x8000_0000;

const CAPTURE: u32 = 1;
const MAPPED: u32 = 1;
/// The picture is broken.
const IS_BROKEN: u32 = 0x40;
/// A single size or speed, and not a range
const DISCRETE: u32 = 1;

/// 0 for the front, 1 for the back, 2 for one that isn't built in
const WHERE: u32 = 0x009a_0900 + 34;
/// How far pictures have to be turned to the left, in degrees
const TURN: u32 = 0x009a_0900 + 35;

/// Kinds of pixels that we know
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pixels {
    Nv12,
    Yuv420,
    Yuyv,
    Jpeg,
}

const PIXELS: [(&[u8; 4], Pixels); 5] = [
    (b"NV12", Pixels::Nv12),
    (b"YU12", Pixels::Yuv420),
    (b"YUYV", Pixels::Yuyv),
    (b"MJPG", Pixels::Jpeg),
    (b"JPEG", Pixels::Jpeg),
];

/// Ask the kernel something. `T` has to be what this request is about.
fn ask<T>(file: &File, request: u32, data: &mut T) -> io::Result<()> {
    loop {
        // SAFETY: The size of what it reads and writes is in the number of the request, which was made from the same type.
        let result =
            unsafe { libc::ioctl(file.as_raw_fd(), request as _, std::ptr::from_mut(data)) };
        if result >= 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// One of the structures, with nothing in it
fn empty<T: Copy>() -> T {
    // SAFETY: It is only used for those above, which are numbers and may all be 0.
    unsafe { zeroed() }
}

fn control(file: &File, id: u32) -> Option<i32> {
    let mut control = Control { id, value: 0 };
    ask(file, GET_CONTROL, &mut control).ok()?;
    Some(control.value)
}

fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_owned()
}

// -- Which there are -----------------------------------------------------------------------

/// Something that a camera can do
#[derive(Debug, Clone, Copy, PartialEq)]
struct Mode {
    code: u32,
    pixels: Pixels,
    size: (u32, u32),
    /// The shortest time for a picture, as a fraction
    time: (u32, u32),
}

impl Mode {
    fn speed(&self) -> f64 {
        f64::from(self.time.1) / f64::from(self.time.0.max(1))
    }
}

/// Every one of a list that the kernel has
fn each<T: Copy>(file: &File, request: u32, mut set: impl FnMut(&mut T, u32)) -> Vec<T> {
    let mut all = Vec::new();
    // Drivers that never end would be broken.
    for index in 0..256 {
        let mut entry: T = empty();
        set(&mut entry, index);
        if ask(file, request, &mut entry).is_err() {
            break;
        }
        all.push(entry);
    }
    all
}

/// The formats that we know of a camera
fn formats(file: &File) -> Vec<(u32, Pixels)> {
    let formats = each(file, FORMATS, |f: &mut FormatInfo, index| {
        (f.index, f.kind) = (index, CAPTURE);
    });
    let known = formats.into_iter().filter_map(|f| {
        let code = f.format.to_le_bytes();
        let (_, pixels) = PIXELS.iter().find(|(name, _)| **name == code)?;
        Some((f.format, *pixels))
    });
    known.collect()
}

fn modes(file: &File, wish: Wish) -> Vec<Mode> {
    let mut modes = Vec::new();
    for (code, pixels) in formats(file) {
        let sizes = each(file, SIZES, |s: &mut SizeInfo, index| {
            (s.index, s.format) = (index, code);
        });
        for size in sizes {
            let [a, b, step_x, low, high, step_y] = size.sizes;
            let size = match size.kind {
                DISCRETE => (a, b),
                // As large as wanted, if it can
                _ => (
                    in_steps(wish.size.0, a, b, step_x),
                    in_steps(wish.size.1, low, high, step_y),
                ),
            };
            let times = each(file, INTERVALS, |t: &mut IntervalInfo, index| {
                (t.index, t.format) = (index, code);
                (t.width, t.height) = size;
            });
            // The first one of a range is the shortest. Those that say nothing about it have some speed.
            let times = times.iter().map(|t| (t.times[0], t.times[1]));
            let speed = |t: &(u32, u32)| f64::from(t.1) / f64::from(t.0.max(1));
            let time = times.max_by(|a, b| speed(a).total_cmp(&speed(b)));
            modes.push(Mode {
                code,
                pixels,
                size,
                time: time.unwrap_or((1, 30)),
            });
            if modes.len() > 1000 {
                return modes;
            }
        }
    }
    modes
}

/// The largest number up to `wanted` that is in a range with steps
fn in_steps(wanted: u32, low: u32, high: u32, step: u32) -> u32 {
    let wanted = wanted.clamp(low, high.max(low));
    low + (wanted - low) / step.max(1) * step.max(1)
}

/// The best one: as large as possible, but not more than wanted, and fast enough for something that moves
fn choose(modes: &[Mode], wish: Wish) -> Option<Mode> {
    let worth = |mode: &Mode| {
        let (width, height) = mode.size;
        let fits = width <= wish.size.0 && height <= wish.size.1;
        let area = i64::from(width) * i64::from(height);
        // If all are too large, the smallest one
        let area = if fits { area } else { -area };
        let is_smooth = mode.speed() >= 24.0;
        // What isn't compressed has more in it, and costs less.
        let is_exact = mode.pixels != Pixels::Jpeg;
        // More than what a screen shows is only more to do.
        let speed = (mode.speed().min(60.0) * 100.0) as i64;
        (fits, is_smooth, area, is_exact, -(speed - 3000).abs())
    };
    let modes = modes.iter().filter(|m| m.size.0 >= 2 && m.size.1 >= 2);
    modes.copied().max_by_key(worth)
}

/// `/dev/video3` and so on, in their order
fn files() -> Vec<String> {
    let entries = std::fs::read_dir("/dev").into_iter().flatten().flatten();
    let names = entries.filter_map(|e| e.file_name().into_string().ok());
    let numbers = names.filter_map(|n| n.strip_prefix("video")?.parse::<u32>().ok());
    let mut numbers: Vec<u32> = numbers.collect();
    numbers.sort_unstable();
    numbers.iter().map(|n| format!("/dev/video{n}")).collect()
}

fn open(path: &str) -> io::Result<File> {
    let mut options = File::options();
    options.read(true).write(true);
    options.custom_flags(libc::O_NONBLOCK).open(Path::new(path))
}

/// The camera behind a file. Many files are something else: another side of the same one, a tuner, or what decodes videos.
fn camera(path: &str) -> io::Result<Option<Camera>> {
    let file = open(path)?;
    let mut info: Capability = empty();
    if ask(&file, CAPABILITIES, &mut info).is_err() {
        return Ok(None);
    }
    let can = match info.all & HAS_OWN {
        0 => info.all,
        _ => info.own,
    };
    let needed = CAN_CAPTURE | CAN_STREAM;
    if can & needed != needed || formats(&file).is_empty() {
        return Ok(None);
    }
    let name = text(&info.card);
    Ok(Some(Camera {
        id: format!("{} {name}", text(&info.bus)),
        // Many say it twice, such as `Webcam: Webcam`.
        name: match name.split_once(": ") {
            Some((first, second)) if second.starts_with(first) || first.starts_with(second) => {
                first.to_owned()
            }
            _ => name,
        },
        facing: match control(&file, WHERE) {
            Some(0) => Facing::Front,
            Some(1) => Facing::Back,
            _ => Facing::Unknown,
        },
        turn: control(&file, TURN).map_or(0, |t| t.rem_euclid(360) as u32 / 90),
        device: path.to_owned(),
    }))
}

impl Backend for V4l2 {
    fn name(&self) -> &'static str {
        "v4l2"
    }

    fn list(&self) -> Result<Vec<Camera>, String> {
        let mut cameras: Vec<Camera> = Vec::new();
        let mut is_forbidden = false;
        for path in files() {
            match camera(&path) {
                Ok(Some(mut camera)) => {
                    // Two of the same in one device
                    let same = cameras.iter().filter(|c| c.name == camera.name).count();
                    if same > 0 {
                        camera.id += &format!(" {}", same + 1);
                        camera.name += &format!(" {}", same + 1);
                    }
                    cameras.push(camera);
                }
                Ok(None) => {}
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => is_forbidden = true,
                Err(e) => tracing::debug!("can't open {path}: {e}"),
            }
        }
        match cameras.is_empty() && is_forbidden {
            true => Err(
                tr!("Your account doesn’t have permission to use the camera. An administrator can add it to the group “video”.")
                    .to_owned(),
            ),
            false => Ok(cameras),
        }
    }

    fn open(&self, camera: &Camera, wish: Wish) -> Result<Box<dyn Feed>, String> {
        let failed = |e: io::Error| {
            tracing::warn!("can't use {}: {e}", camera.device);
            match e.raw_os_error() {
                Some(libc::EBUSY) => {
                    tr!("“{name}” is being used by another app.", name = camera.name)
                }
                _ => tr!(
                    "“{name}” couldn’t be turned on: {error}",
                    name = camera.name,
                    error = e
                ),
            }
        };
        let file = open(&camera.device).map_err(failed)?;
        let mode = choose(&modes(&file, wish), wish).ok_or_else(|| {
            tr!(
                "“{name}” doesn’t have a supported format.",
                name = camera.name
            )
        })?;
        Ok(Box::new(Stream::start(file, &mode).map_err(failed)?))
    }
}

/// Tell when a file for a camera comes or goes, or may be used now.
pub fn watch(tell: impl Fn() -> bool + Send + 'static) {
    use std::io::Read as _;
    use std::os::fd::FromRawFd as _;

    // SAFETY: The name ends with 0, and nobody else has the new descriptor.
    let events = unsafe {
        let fd = libc::inotify_init1(libc::IN_CLOEXEC);
        if fd < 0 {
            return;
        }
        let file = File::from_raw_fd(fd);
        let what = libc::IN_CREATE | libc::IN_DELETE | libc::IN_ATTRIB;
        if libc::inotify_add_watch(fd, c"/dev".as_ptr(), what) < 0 {
            return;
        }
        file
    };
    std::thread::spawn(move || {
        let mut events = events;
        let mut data = [0; 4096];
        while let Ok(count) = events.read(&mut data) {
            // Names are in there as they are.
            let has_one = data[..count].windows(5).any(|w| w == b"video");
            if has_one && !tell() {
                break;
            }
        }
    });
}

// -- One that is on ------------------------------------------------------------------------

struct Stream {
    file: File,
    memory: Vec<MmapRaw>,
    pixels: Pixels,
    size: (usize, usize),
    stride: usize,
    is_full: bool,
    /// When the last picture came
    last: Instant,
}

impl Stream {
    fn start(file: File, mode: &Mode) -> io::Result<Self> {
        let mut format: Format = empty();
        format.kind = CAPTURE;
        format.picture.width = mode.size.0;
        format.picture.height = mode.size.1;
        format.picture.format = mode.code;
        // Whole pictures, instead of every other row
        format.picture.field = 1;
        ask(&file, SET_FORMAT, &mut format)?;
        let picture = format.picture;
        if picture.format != mode.code {
            return Err(io::Error::other("it has chosen another format"));
        }
        let mut speed: Speed = empty();
        speed.kind = CAPTURE;
        speed.time = [mode.time.0, mode.time.1];
        // Not all can change that.
        if let Err(e) = ask(&file, SET_SPEED, &mut speed) {
            tracing::debug!("the speed of a camera stays: {e}");
        }
        let mut wanted: Wanted = empty();
        (wanted.count, wanted.kind, wanted.memory) = (4, CAPTURE, MAPPED);
        ask(&file, WANT_BUFFERS, &mut wanted)?;
        let mut memory = Vec::new();
        for index in 0..wanted.count {
            let mut buffer = Self::buffer(index);
            ask(&file, ASK_BUFFER, &mut buffer)?;
            // SAFETY: Whatever is in there is a number.
            let offset = unsafe { buffer.offset.offset };
            let mut options = MmapOptions::new();
            options.offset(offset.into()).len(buffer.length as usize);
            memory.push(options.map_raw(&file)?);
            ask(&file, GIVE_BUFFER, &mut buffer)?;
        }
        if memory.is_empty() {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        let mut kind = CAPTURE as i32;
        ask(&file, START, &mut kind)?;
        let least = match mode.pixels {
            Pixels::Yuyv => picture.width * 2,
            Pixels::Nv12 | Pixels::Yuv420 => picture.width,
            Pixels::Jpeg => 0,
        };
        Ok(Self {
            file,
            memory,
            pixels: mode.pixels,
            size: (picture.width as usize, picture.height as usize),
            stride: picture.stride.max(least) as usize,
            is_full: picture.range == 1,
            last: Instant::now(),
        })
    }

    fn buffer(index: u32) -> Buffer {
        let mut buffer: Buffer = empty();
        (buffer.index, buffer.kind, buffer.memory) = (index, CAPTURE, MAPPED);
        buffer
    }

    fn read(&self, data: &[u8]) -> Option<Frame> {
        let (width, height) = self.size;
        let mut frame = match self.pixels {
            Pixels::Jpeg => return Frame::from_jpeg(data),
            Pixels::Yuyv => Frame::from_yuyv(data, self.stride, self.size)?,
            Pixels::Nv12 => Frame::from_nv12(data, self.stride, self.size)?,
            Pixels::Yuv420 => {
                let (y, colors) = data.split_at_checked(self.stride * height)?;
                let half = self.stride / 2;
                let (u, v) = colors.split_at_checked(half * (height / 2))?;
                let planes = [(y, self.stride), (u, half), (v, half)];
                Frame::from_planes((width, height), false, planes)?
            }
        };
        frame.is_full = self.is_full;
        Some(frame)
    }

    /// Wait until there is something, or it takes too long.
    fn wait(&self) -> io::Result<bool> {
        let mut poll = libc::pollfd {
            fd: self.file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: It is one, and the descriptor is open.
        let count = unsafe { libc::poll(&raw mut poll, 1, WAIT.as_millis() as i32) };
        match count {
            0 => Ok(false),
            1.. => Ok(true),
            _ => match io::Error::last_os_error() {
                e if e.kind() == io::ErrorKind::Interrupted => Ok(false),
                e => Err(e),
            },
        }
    }

    fn take(&mut self) -> io::Result<Option<Frame>> {
        if !self.wait()? {
            return Ok(None);
        }
        let mut buffer = Self::buffer(0);
        match ask(&self.file, TAKE_BUFFER, &mut buffer) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
            other => other?,
        }
        // If we were slow, only the newest one counts.
        loop {
            let mut newer = Self::buffer(0);
            if ask(&self.file, TAKE_BUFFER, &mut newer).is_err() {
                break;
            }
            ask(&self.file, GIVE_BUFFER, &mut buffer)?;
            buffer = newer;
        }
        let memory = self.memory.get(buffer.index as usize);
        let frame = memory.and_then(|memory| {
            // Some drivers don't say how much it is.
            let used = match buffer.used as usize {
                0 => memory.len(),
                used => used.min(memory.len()),
            };
            // SAFETY: It is there as long as `self`, and the kernel doesn't write to it until it gets it back.
            let data = unsafe { std::slice::from_raw_parts(memory.as_ptr(), used) };
            self.read(data)
        });
        let frame = frame.filter(|_| buffer.flags & IS_BROKEN == 0);
        ask(&self.file, GIVE_BUFFER, &mut buffer)?;
        Ok(frame)
    }
}

impl Feed for Stream {
    fn next(&mut self) -> Result<Option<Frame>, String> {
        match self.take() {
            Ok(Some(frame)) => {
                self.last = Instant::now();
                Ok(Some(frame))
            }
            Ok(None) if self.last.elapsed() < LONGEST => Ok(None),
            Ok(None) => Err(tr!("The camera isn’t responding.").to_owned()),
            Err(e) => {
                tracing::warn!("a camera has ended: {e}");
                Err(tr!("The camera is no longer available.").to_owned())
            }
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // Closing it does the same, but only once nothing has the memory any more.
        let mut kind = CAPTURE as i32;
        let _ = ask(&self.file, STOP, &mut kind);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_of_requests() {
        // As in the headers of the kernel
        assert_eq!(CAPABILITIES, 0x8068_5600);
        assert_eq!(FORMATS, 0xc040_5602);
        assert_eq!(START, 0x4004_5612);
        assert_eq!(GET_CONTROL, 0xc008_561b);
        if cfg!(target_pointer_width = "64") {
            assert_eq!(SET_FORMAT, 0xc0d0_5605);
            assert_eq!(ASK_BUFFER, 0xc058_5609);
            assert_eq!(TAKE_BUFFER, 0xc058_5611);
        }
    }

    #[test]
    fn the_best_mode() {
        let mode = |pixels, size, speed| Mode {
            code: 0,
            pixels,
            size,
            time: (1, speed),
        };
        let full = Wish { size: (1920, 1080) };
        // Most webcams are fast enough only with JPEG.
        let usual = [
            mode(Pixels::Yuyv, (640, 480), 30),
            mode(Pixels::Yuyv, (1920, 1080), 5),
            mode(Pixels::Jpeg, (1280, 720), 30),
            mode(Pixels::Jpeg, (1920, 1080), 30),
            mode(Pixels::Jpeg, (3840, 2160), 30),
        ];
        assert_eq!(choose(&usual, full), Some(usual[3]));
        let small = Wish { size: (1280, 720) };
        assert_eq!(choose(&usual, small), Some(usual[2]));
        let tiny = Wish { size: (100, 100) };
        assert_eq!(choose(&usual, tiny), Some(usual[0]));
        let both = [
            mode(Pixels::Jpeg, (640, 480), 30),
            mode(Pixels::Nv12, (640, 480), 30),
            mode(Pixels::Nv12, (640, 480), 120),
        ];
        assert_eq!(choose(&both, full), Some(both[1]));
        assert_eq!(choose(&[], full), None);
    }

    #[test]
    fn ranges() {
        assert_eq!(in_steps(1920, 48, 4000, 16), 1920);
        assert_eq!(in_steps(1080, 32, 4000, 100), 1032);
        assert_eq!(in_steps(1080, 32, 720, 0), 720);
        assert_eq!(in_steps(10, 32, 720, 2), 32);
    }
}
