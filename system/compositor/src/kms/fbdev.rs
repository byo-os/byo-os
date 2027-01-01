//! Screens through `/dev/fb0`, for drivers from before KMS, and for those of the firmware.
//!
//! There is one picture, which is always shown. Some have fewer colors than any that KMS has: 1, 2 or 4 bits for a pixel, also
//! with each bit in a plane of its own, as on a VGA card.

use std::io;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::path::Path;
use std::time::Instant;

use bevy::log::{info, warn};
use bevy::math::UVec2;
use byo_raster::IRect;

use super::console::call;
use super::head::{Clock, Hand, Head, Mode, depth_of};
use crate::software::output::{Fill, Format, Memory, Output};

const FBIOGET_VSCREENINFO: libc::c_ulong = 0x4600;
const FBIOPUT_VSCREENINFO: libc::c_ulong = 0x4601;
const FBIOGET_FSCREENINFO: libc::c_ulong = 0x4602;
const FBIOGETCMAP: libc::c_ulong = 0x4604;
const FBIOPUTCMAP: libc::c_ulong = 0x4605;
const FBIOBLANK: libc::c_ulong = 0x4611;

const PACKED_PIXELS: u32 = 0;
const VGA_PLANES: u32 = 4;
/// Ones are black.
const MONO01: u32 = 0;
/// Ones are white.
const MONO10: u32 = 1;
const PSEUDOCOLOR: u32 = 3;
const DIRECTCOLOR: u32 = 4;
const STATIC_PSEUDOCOLOR: u32 = 5;
const ACTIVATE_NOW: u32 = 0;
/// Also if nothing is different
const ACTIVATE_FORCE: u32 = 128;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Bits {
    offset: u32,
    length: u32,
    is_low_last: u32,
}

/// `fb_var_screeninfo`: what can be changed
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Shape {
    width: u32,
    height: u32,
    virtual_width: u32,
    virtual_height: u32,
    x: u32,
    y: u32,
    bits: u32,
    gray: u32,
    red: Bits,
    green: Bits,
    blue: Bits,
    alpha: Bits,
    nonstandard: u32,
    activate: u32,
    height_mm: u32,
    width_mm: u32,
    acceleration: u32,
    pixel_clock: u32,
    left: u32,
    right: u32,
    upper: u32,
    lower: u32,
    hsync: u32,
    vsync: u32,
    sync: u32,
    vmode: u32,
    rotate: u32,
    color_space: u32,
    reserved: [u32; 4],
}

/// `fb_fix_screeninfo`: what the driver says
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Facts {
    id: [u8; 16],
    start: libc::c_ulong,
    length: u32,
    kind: u32,
    kind_more: u32,
    visual: u32,
    x_step: u16,
    y_step: u16,
    y_wrap: u16,
    stride: u32,
    registers: libc::c_ulong,
    registers_length: u32,
    acceleration: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

/// `fb_cmap`
#[repr(C)]
struct Colors {
    start: u32,
    length: u32,
    red: *mut u16,
    green: *mut u16,
    blue: *mut u16,
    alpha: *mut u16,
}

/// What the numbers in the memory mean
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kind {
    format: Format,
    /// Ones are black, and all others the other way around.
    is_negative: bool,
}

/// `None` if nobody here can draw that
fn kind_of(shape: &Shape, facts: &Facts) -> Option<Kind> {
    let at = |bits: &Bits| (bits.offset, bits.length);
    let of = (at(&shape.red), at(&shape.green), at(&shape.blue));
    let is_mono = matches!(facts.visual, MONO01 | MONO10);
    let has_palette = matches!(facts.visual, PSEUDOCOLOR | STATIC_PSEUDOCOLOR);
    let format = match (facts.kind, shape.bits) {
        (VGA_PLANES, 4) => Format::Planar4,
        (PACKED_PIXELS, 32) if of == ((16, 8), (8, 8), (0, 8)) => Format::Xrgb8888,
        (PACKED_PIXELS, 24) if of == ((16, 8), (8, 8), (0, 8)) => Format::Rgb888,
        (PACKED_PIXELS, 16) if of == ((11, 5), (5, 6), (0, 5)) => Format::Rgb565,
        (PACKED_PIXELS, 15 | 16) if of == ((10, 5), (5, 5), (0, 5)) => Format::Xrgb1555,
        (PACKED_PIXELS, 8) if has_palette => Format::Indexed8,
        (PACKED_PIXELS, 8) => Format::Gray8,
        (PACKED_PIXELS, bits @ (1 | 2 | 4)) => Format::Packed {
            bits: bits as u8,
            // `nonstandard` is what some use to say that the first pixel is in the lowest bits.
            is_high_first: shape.red.is_low_last == 0,
        },
        _ => return None,
    };
    Some(Kind {
        format,
        is_negative: is_mono && facts.visual == MONO01,
    })
}

/// How often there is a new picture, in 1000 seconds
fn refresh_of(shape: &Shape) -> u32 {
    let width = u64::from(shape.width + shape.left + shape.right + shape.hsync);
    let height = u64::from(shape.height + shape.upper + shape.lower + shape.vsync);
    // The clock is how long a pixel takes, in picoseconds.
    let time = u64::from(shape.pixel_clock) * width * height;
    let refresh = 1_000_000_000_000_000_u64.checked_div(time).unwrap_or(0);
    // Drivers of the firmware make it up.
    match refresh {
        20_000..=250_000 => refresh as u32,
        _ => 0,
    }
}

/// How a screen was when we got it
pub struct Kept {
    fd: RawFd,
    shape: Shape,
    /// Red, green and blue
    colors: Option<[Vec<u16>; 3]>,
}

impl Kept {
    pub fn fd(&self) -> RawFd {
        self.fd
    }

    pub fn put_back(mut self) {
        self.shape.activate = ACTIVATE_NOW | ACTIVATE_FORCE;
        let _ = call(self.fd, FBIOPUT_VSCREENINFO, &mut self.shape);
        if let Some(colors) = &mut self.colors {
            let _ = put_colors(self.fd, 0, colors);
        }
    }
}

fn put_colors(fd: RawFd, start: usize, [red, green, blue]: &mut [Vec<u16>; 3]) -> io::Result<()> {
    let mut colors = Colors {
        start: start as u32,
        length: red.len() as u32,
        red: red.as_mut_ptr(),
        green: green.as_mut_ptr(),
        blue: blue.as_mut_ptr(),
        alpha: std::ptr::null_mut(),
    };
    call(fd, FBIOPUTCMAP, &mut colors)
}

fn get_colors(fd: RawFd, length: usize) -> io::Result<[Vec<u16>; 3]> {
    let mut all = [(); 3].map(|()| vec![0_u16; length]);
    let [red, green, blue] = &mut all;
    let mut colors = Colors {
        start: 0,
        length: length as u32,
        red: red.as_mut_ptr(),
        green: green.as_mut_ptr(),
        blue: blue.as_mut_ptr(),
        alpha: std::ptr::null_mut(),
    };
    call(fd, FBIOGETCMAP, &mut colors)?;
    Ok(all)
}

/// The device before anything is done with it, so that someone can put it back later
pub struct Opened(OwnedFd);

impl Opened {
    /// It is only for root and the group `video`, and neither seatd nor logind know about it.
    pub fn new(path: &Path) -> io::Result<Self> {
        use std::os::unix::fs::OpenOptionsExt;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_CLOEXEC)
            .open(path)?;
        Ok(Self(file.into()))
    }

    pub fn kept(&self) -> io::Result<Kept> {
        let fd = self.0.as_raw_fd();
        let (mut shape, mut facts) = (Shape::default(), Facts::default());
        call(fd, FBIOGET_VSCREENINFO, &mut shape)?;
        call(fd, FBIOGET_FSCREENINFO, &mut facts)?;
        let has_colors = matches!(facts.visual, PSEUDOCOLOR | DIRECTCOLOR);
        let colors = has_colors.then(|| get_colors(fd, 1 << shape.bits.min(8)).ok());
        Ok(Kept {
            fd,
            shape,
            colors: colors.flatten(),
        })
    }
}

pub struct FbHead {
    fd: OwnedFd,
    shape: Shape,
    facts: Facts,
    kind: Kind,
    start: *mut u8,
    length: usize,
    modes: Vec<Mode>,
    formats: Vec<Format>,
    clock: Clock,
    is_lost: bool,
    is_away: bool,
    has_picture: bool,
    hand: Hand,
    colors: Vec<u32>,
    /// What belongs into planes, or the other way around, as that can't be written like other memory
    copy: Vec<u8>,
}

impl FbHead {
    pub fn new(opened: Opened) -> Result<Self, String> {
        let fd = opened.0;
        let (mut shape, mut facts) = (Shape::default(), Facts::default());
        let raw = fd.as_raw_fd();
        call(raw, FBIOGET_VSCREENINFO, &mut shape).map_err(|e| e.to_string())?;
        call(raw, FBIOGET_FSCREENINFO, &mut facts).map_err(|e| e.to_string())?;
        let mut new = Self {
            fd,
            shape,
            facts,
            kind: Kind {
                format: Format::Xrgb8888,
                is_negative: false,
            },
            start: std::ptr::null_mut(),
            length: 0,
            modes: Vec::new(),
            formats: Vec::new(),
            clock: Clock::Ready,
            is_lost: true,
            is_away: false,
            has_picture: false,
            hand: None,
            colors: Vec::new(),
            copy: Vec::new(),
        };
        let name = String::from_utf8_lossy(&facts.id);
        let name = name.trim_end_matches('\0').to_owned();
        // Some say nothing about the color of each bit until they are asked to show it that way.
        if (shape.x, shape.y) != (0, 0) {
            shape.x = 0;
            shape.y = 0;
            if let Ok(now) = new.try_shape(shape) {
                new.shape = now;
            }
        }
        new.map()?;
        new.find_modes();
        info!("{name}: {:?} with {:?}", new.mode(), new.kind);
        Ok(new)
    }

    /// Ask for it, and say what has become of it.
    fn try_shape(&mut self, mut shape: Shape) -> io::Result<Shape> {
        // The registers of the card may be as the firmware or someone else has left them, also if it looks the same to the driver.
        shape.activate = ACTIVATE_NOW | ACTIVATE_FORCE;
        call(self.fd.as_raw_fd(), FBIOPUT_VSCREENINFO, &mut shape)?;
        call(self.fd.as_raw_fd(), FBIOGET_VSCREENINFO, &mut shape)?;
        call(self.fd.as_raw_fd(), FBIOGET_FSCREENINFO, &mut self.facts)?;
        Ok(shape)
    }

    fn unmap(&mut self) {
        if !self.start.is_null() {
            // SAFETY: Nobody has it any more.
            unsafe { libc::munmap(self.start.cast(), self.length) };
            self.start = std::ptr::null_mut();
        }
    }

    /// Get the memory for what it shows now.
    fn map(&mut self) -> Result<(), String> {
        let (shape, facts) = (self.shape, self.facts);
        self.kind = kind_of(&shape, &facts).ok_or_else(|| {
            format!(
                "I can't draw {} bits with kind {} and visual {}",
                shape.bits, facts.kind, facts.visual
            )
        })?;
        self.unmap();
        if self.stride() == 0 || facts.length == 0 {
            return Err("it doesn't say where its picture is".to_owned());
        }
        // A driver may say less than it shows, and what is beyond would end us.
        let needed = self.facts.stride as usize * self.shape.height as usize;
        if needed > self.facts.length as usize {
            return Err("its memory is smaller than its picture".to_owned());
        }
        // SAFETY: A new part of memory, which the driver has for this.
        let start = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                self.facts.length as usize,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                self.fd.as_raw_fd(),
                0,
            )
        };
        if start == libc::MAP_FAILED {
            return Err(io::Error::last_os_error().to_string());
        }
        self.start = start.cast();
        self.length = self.facts.length as usize;
        self.copy = match self.kind.format {
            Format::Planar4 => {
                vga::begin()?;
                vec![0; self.facts.stride as usize * 4 * self.shape.height as usize]
            }
            _ if self.kind.is_negative => vec![0; needed],
            _ => Vec::new(),
        };
        Ok(())
    }

    /// Which there are, by what the driver would do if it were asked
    fn find_modes(&mut self) {
        const SIZES: [(u32, u32); 8] = [
            (320, 200),
            (640, 400),
            (640, 480),
            (800, 600),
            (1024, 768),
            (1152, 864),
            (1280, 1024),
            (1600, 1200),
        ];
        const TEST: u32 = 2;
        self.modes = vec![self.mode()];
        self.formats = vec![self.kind.format];
        let mut can = |shape: Shape| {
            let mut new = Shape {
                activate: TEST,
                ..shape
            };
            call(self.fd.as_raw_fd(), FBIOPUT_VSCREENINFO, &mut new).ok()?;
            let is_same =
                (new.width, new.height, new.bits) == (shape.width, shape.height, shape.bits);
            is_same.then_some(new)
        };
        let of_size = SIZES.map(|(width, height)| Shape {
            width,
            height,
            virtual_width: width,
            virtual_height: height,
            ..self.shape
        });
        let sizes: Vec<_> = of_size.into_iter().filter_map(&mut can).collect();
        for shape in sizes {
            let mode = Mode {
                size: UVec2::new(shape.width, shape.height),
                refresh: refresh_of(&shape),
            };
            if !self.modes.iter().any(|m| m.size == mode.size) {
                self.modes.push(mode);
            }
        }
        for format in [
            Format::Xrgb8888,
            Format::Rgb888,
            Format::Rgb565,
            Format::Xrgb1555,
            Format::Indexed8,
        ] {
            let Some(shape) = with_format(self.shape, format) else {
                continue;
            };
            let found = can(shape).filter(|new| {
                let same = |a: Bits, b: Bits| (a.offset, a.length) == (b.offset, b.length);
                format == Format::Indexed8
                    || same(new.red, shape.red) && same(new.green, shape.green)
            });
            if found.is_some() && !self.formats.contains(&format) {
                self.formats.push(format);
            }
        }
    }

    fn stride(&self) -> usize {
        match self.kind.format {
            Format::Planar4 => self.facts.stride as usize * 4,
            _ => self.facts.stride as usize,
        }
    }

    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: It is that long, and ours until it is given back.
        unsafe { std::slice::from_raw_parts_mut(self.start, self.length) }
    }

    fn send_colors(&mut self) -> io::Result<()> {
        let colors = if self.colors.is_empty() {
            if self.facts.visual != DIRECTCOLOR {
                return Ok(());
            }
            // Each number stands for itself.
            (0..256).map(|i| i * 0x1_0101).collect()
        } else {
            self.colors.clone()
        };
        let of = |shift: u32| -> Vec<u16> {
            let value = |c: &u32| (c >> shift & 0xff) as u16 * 0x101;
            colors.iter().map(value).collect()
        };
        put_colors(self.fd.as_raw_fd(), 0, &mut [of(16), of(8), of(0)])
    }
}

/// The same size with other pixels
fn with_format(shape: Shape, format: Format) -> Option<Shape> {
    let bits = |offset, length| Bits {
        offset,
        length,
        is_low_last: 0,
    };
    let (red, green, blue) = match format {
        Format::Xrgb8888 | Format::Rgb888 => (bits(16, 8), bits(8, 8), bits(0, 8)),
        Format::Rgb565 => (bits(11, 5), bits(5, 6), bits(0, 5)),
        Format::Xrgb1555 => (bits(10, 5), bits(5, 5), bits(0, 5)),
        Format::Indexed8 | Format::Packed { .. } | Format::Planar4 => {
            (bits(0, 8), bits(0, 8), bits(0, 8))
        }
        Format::Gray8 => return None,
    };
    Some(Shape {
        bits: format.bits(),
        red,
        green,
        blue,
        alpha: Bits::default(),
        nonstandard: 0,
        gray: 0,
        ..shape
    })
}

impl Output for FbHead {
    fn format(&self) -> Format {
        self.kind.format
    }

    fn show(&mut self, size: UVec2, fill: &mut Fill) -> Result<(), String> {
        if self.is_away {
            return Ok(());
        }
        let mode = self.mode();
        if size != mode.size {
            return Err(format!("it has {mode}, not {size}"));
        }
        if self.is_lost {
            self.shape = self.try_shape(self.shape).map_err(|e| e.to_string())?;
            self.map()?;
            if let Err(e) = self.send_colors() {
                warn!("the screen doesn't take colors: {e}");
            }
            // It may have been turned off while nobody used the console.
            // SAFETY: It takes a number.
            unsafe { libc::ioctl(self.fd.as_raw_fd(), FBIOBLANK as _, 0) };
            (self.is_lost, self.has_picture) = (false, false);
        }
        let stride = self.stride();
        let age = usize::from(self.has_picture);
        if self.copy.is_empty() {
            let bytes = self.bytes();
            fill(Memory { bytes, stride, age });
        } else {
            let mut copy = std::mem::take(&mut self.copy);
            let bytes = &mut copy;
            let damage = fill(Memory { bytes, stride, age });
            match self.kind.is_negative {
                true => write_inverted(&copy, stride, &damage, self.bytes()),
                false => vga::write(&copy, stride, &damage, self.bytes()),
            }
            self.copy = copy;
        }
        self.has_picture = true;
        self.clock = Clock::Until(Instant::now() + mode.interval());
        Ok(())
    }

    fn is_ready(&self) -> Option<bool> {
        Some(!self.is_away && self.clock.left(Instant::now()).is_none())
    }

    fn is_lost(&self) -> bool {
        self.is_lost
    }

    fn set_palette(&mut self, first: usize, colors: &[u32]) -> Result<(), String> {
        if self.colors.len() < first + colors.len() {
            self.colors.resize(first + colors.len(), 0);
        }
        self.colors[first..first + colors.len()].copy_from_slice(colors);
        if self.is_away || self.is_lost {
            return Ok(());
        }
        self.send_colors().map_err(|e| e.to_string())
    }

    fn pointer(&self) -> Hand {
        self.hand.clone()
    }
}

impl Head for FbHead {
    fn name(&self) -> &str {
        "FB-1"
    }

    fn millimeters(&self) -> Option<UVec2> {
        // Most don't know, and say something anyway.
        None
    }

    fn modes(&self) -> &[Mode] {
        &self.modes
    }

    fn mode(&self) -> Mode {
        Mode {
            size: UVec2::new(self.shape.width, self.shape.height),
            refresh: refresh_of(&self.shape),
        }
    }

    fn formats(&self) -> &[Format] {
        &self.formats
    }

    fn change(&mut self, mode: Mode, format: Format) -> Result<(), String> {
        let wanted = mode
            .find(&self.modes)
            .ok_or_else(|| format!("the screen can't show {mode}"))?;
        let size = self.modes[wanted].size;
        if (size, format) == (self.mode().size, self.kind.format) {
            return Ok(());
        }
        let old = self.shape;
        let mut new = match format == self.kind.format {
            true => old,
            false => with_format(old, format).ok_or("the screen doesn't have these colors")?,
        };
        (new.width, new.height) = size.into();
        (new.virtual_width, new.virtual_height) = size.into();
        let now = self.try_shape(new).map_err(|e| e.to_string())?;
        self.shape = now;
        let is_right = (now.width, now.height) == (size.x, size.y);
        let result = match is_right {
            true => self.map(),
            false => Err(format!(
                "the screen shows {}x{} instead",
                now.width, now.height
            )),
        };
        if result.is_ok() && depth_of(self.kind.format) == depth_of(format) {
            self.colors.clear();
            self.is_lost = true;
            return Ok(());
        }
        self.shape = self.try_shape(old).map_err(|e| e.to_string())?;
        self.map()?;
        self.is_lost = true;
        Err(result
            .err()
            .unwrap_or_else(|| "the screen has other colors then".to_owned()))
    }

    fn clock(&self) -> Clock {
        self.clock
    }

    fn set_pointer(&mut self, hand: Hand) {
        self.hand = hand;
    }

    fn leave(&mut self) {
        self.is_away = true;
    }

    fn enter(&mut self) {
        self.is_away = false;
        self.is_lost = true;
    }
}

impl Drop for FbHead {
    fn drop(&mut self) {
        self.unmap();
    }
}

/// Copy what is new, with zeros instead of ones.
fn write_inverted(from: &[u8], stride: usize, damage: &[IRect], to: &mut [u8]) {
    for rect in damage {
        let (start, end) = (rect.x0 as usize / 8, (rect.x1 as usize).div_ceil(8));
        for y in rect.y0 as usize..rect.y1 as usize {
            let row = y * stride + start..y * stride + end;
            let pixels = from[row.clone()].iter();
            for (from, to) in pixels.zip(&mut to[row]) {
                *to = !from;
            }
        }
    }
}

/// The planes of a VGA card: the processor sees one of them at a time, and a register says which.
mod vga {
    use byo_raster::IRect;

    /// Ask for the right to use the registers.
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    pub fn begin() -> Result<(), String> {
        // SAFETY: It only gives rights, and only to root.
        match unsafe { libc::ioperm(0x3c0, 0x20, 1) } {
            0 => Ok(()),
            _ => Err("only root may use the registers of a VGA card".to_owned()),
        }
    }

    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    fn set(port: u16, register: u8, value: u8) {
        // SAFETY: `begin` has got the right, and these registers only decide where bytes go.
        unsafe {
            std::arch::asm!(
                "out dx, ax",
                in("dx") port,
                in("ax") u16::from(value) << 8 | u16::from(register),
                options(nomem, nostack, preserves_flags)
            );
        }
    }

    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    pub fn begin() -> Result<(), String> {
        Err("there are only VGA cards in PCs".to_owned())
    }

    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    fn set(_port: u16, _register: u8, _value: u8) {}

    const SEQUENCER: u16 = 0x3c4;
    const GRAPHICS: u16 = 0x3ce;

    /// Copy what is new of `planes`, which are one after the other in each row.
    pub fn write(planes: &[u8], stride: usize, damage: &[IRect], to: &mut [u8]) {
        // Bytes go into memory as they are, without the help that there is for lines and text.
        for (register, value) in [(0, 0), (1, 0), (3, 0), (5, 0), (8, 0xff)] {
            set(GRAPHICS, register, value);
        }
        let own = stride / 4;
        for plane in 0..4_usize {
            set(SEQUENCER, 2, 1 << plane);
            for rect in damage {
                let (start, end) = (rect.x0 as usize / 8, (rect.x1 as usize).div_ceil(8));
                for y in rect.y0 as usize..rect.y1 as usize {
                    let from = y * stride + plane * own;
                    to[y * own + start..y * own + end]
                        .copy_from_slice(&planes[from + start..from + end]);
                }
            }
        }
        set(SEQUENCER, 2, 0xf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(bits: u32, red: (u32, u32), green: (u32, u32), blue: (u32, u32)) -> Shape {
        let of = |(offset, length)| Bits {
            offset,
            length,
            is_low_last: 0,
        };
        Shape {
            width: 640,
            height: 480,
            bits,
            red: of(red),
            green: of(green),
            blue: of(blue),
            ..Shape::default()
        }
    }

    #[test]
    fn as_large_as_in_the_kernel() {
        assert_eq!(size_of::<Shape>(), 160);
        #[cfg(target_pointer_width = "64")]
        assert_eq!((size_of::<Facts>(), size_of::<Colors>()), (80, 40));
    }

    #[test]
    fn what_the_memory_means() {
        let facts = |kind, visual| Facts {
            kind,
            visual,
            ..Facts::default()
        };
        const TRUECOLOR: u32 = 2;
        let format = |shape: Shape, facts: Facts| kind_of(&shape, &facts).map(|k| k.format);
        let full = shape(32, (16, 8), (8, 8), (0, 8));
        assert_eq!(format(full, facts(0, TRUECOLOR)), Some(Format::Xrgb8888));
        let high = shape(16, (11, 5), (5, 6), (0, 5));
        assert_eq!(format(high, facts(0, TRUECOLOR)), Some(Format::Rgb565));
        let fewer = shape(16, (10, 5), (5, 5), (0, 5));
        assert_eq!(format(fewer, facts(0, TRUECOLOR)), Some(Format::Xrgb1555));
        let numbers = shape(8, (0, 8), (0, 8), (0, 8));
        assert_eq!(
            format(numbers, facts(0, PSEUDOCOLOR)),
            Some(Format::Indexed8)
        );
        let vga = shape(4, (0, 6), (0, 6), (0, 6));
        assert_eq!(
            format(vga, facts(VGA_PLANES, PSEUDOCOLOR)),
            Some(Format::Planar4)
        );
        // Red and blue the other way around
        let other = shape(32, (0, 8), (8, 8), (16, 8));
        assert_eq!(format(other, facts(0, TRUECOLOR)), None);
        let mono = shape(1, (0, 1), (0, 1), (0, 1));
        assert!(kind_of(&mono, &facts(0, MONO01)).unwrap().is_negative);
        assert!(!kind_of(&mono, &facts(0, MONO10)).unwrap().is_negative);
        for format in [Format::Xrgb8888, Format::Rgb565, Format::Xrgb1555] {
            let asked = with_format(mono, format).unwrap();
            assert_eq!(
                kind_of(&asked, &facts(0, TRUECOLOR)).unwrap().format,
                format
            );
        }
    }

    #[test]
    fn refresh_rates() {
        // 640x480 with 60 Hz, as in the kernel
        let mut vga = shape(4, (0, 6), (0, 6), (0, 6));
        (vga.pixel_clock, vga.left, vga.right) = (39_721, 48, 16);
        (vga.upper, vga.lower, vga.hsync, vga.vsync) = (39, 8, 96, 2);
        assert_eq!(refresh_of(&vga) / 1000, 59);
        vga.pixel_clock = 0;
        assert_eq!(refresh_of(&vga), 0);
    }

    #[test]
    fn ones_that_are_black() {
        let mut to = vec![0; 8];
        let damage = [IRect::new(0, 0, 3, 1), IRect::new(4, 0, 12, 2)];
        write_inverted(&[0xf0; 8], 4, &damage, &mut to);
        assert_eq!(to, [0x0f, 0x0f, 0, 0, 0x0f, 0x0f, 0, 0]);
    }
}
