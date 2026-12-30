//! Pictures in shared memory: reading those that the compositor has made, and writing those that it shows.

use std::fs::File;
use std::io;

use byo::Prop;
use byo::memory::Shared;
use byo_kit::out::val;
use byo_kit::props::{get, has, number};
use memmap2::{Mmap, MmapMut, MmapOptions};

use crate::{Area, is_possible};

/// With more, it isn't worth saying where something is new.
const MOST_AREAS: usize = 200;

/// What the compositor has drawn
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// Bytes from one row to the next
    pub stride: usize,
    /// Where it is different from the one before. All of it if there is nothing.
    pub areas: Vec<Area>,
    memory: Mmap,
}

impl Picture {
    /// Has to be called soon, as the memory may be used for something else later.
    pub fn open(props: &[Prop]) -> io::Result<Self> {
        let wrong = |what: &str| io::Error::new(io::ErrorKind::InvalidData, what.to_owned());
        let size = |name| {
            number(props, name)
                .filter(|n| *n >= 1.0)
                .map(|n| n as usize)
        };
        let (width, height) = size("width")
            .zip(size("height"))
            .filter(|(w, h)| is_possible(*w, *h))
            .ok_or_else(|| wrong("the size of the picture"))?;
        let stride = size("stride").unwrap_or(width * 4);
        if stride < width * 4 {
            return Err(wrong("the stride"));
        }
        if !matches!(get(props, "format"), None | Some("xrgb8888" | "argb8888")) {
            return Err(wrong("the format"));
        }
        let length = stride * (height - 1) + width * 4;
        let file = open(props)?;
        // Reading beyond the end would be a crash.
        if file.metadata()?.len() < length as u64 {
            return Err(wrong("the memory is too small"));
        }
        // SAFETY: The compositor doesn't make it smaller. If it changes meanwhile, that is only wrong pixels.
        let memory = unsafe { MmapOptions::new().len(length).map(&file)? };
        let areas = match get(props, "damage") {
            Some(damage) => parse(damage).ok_or_else(|| wrong("the damage"))?,
            None => vec![Area::new(0, 0, width, height)],
        };
        Ok(Self {
            width,
            height,
            stride,
            areas,
            memory,
        })
    }

    /// Blue, green, red and something else for each pixel
    pub fn pixels(&self) -> &[u8] {
        &self.memory
    }
}

#[cfg(target_os = "wasi")]
fn open(_: &[Prop]) -> io::Result<File> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(not(target_os = "wasi"))]
fn open(props: &[Prop]) -> io::Result<File> {
    if let Some(path) = get(props, "path") {
        return byo::memory::open(path);
    }
    let name = get(props, "shm").ok_or(io::ErrorKind::NotFound)?;
    let name = std::ffi::CString::new(name)?;
    // SAFETY: It ends with 0, and nobody else has the new descriptor.
    unsafe {
        let fd = libc::shm_open(name.as_ptr(), libc::O_RDONLY, 0o600);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(std::os::fd::FromRawFd::from_raw_fd(fd))
    }
}

/// `x y width height` for each, with spaces or commas between them
fn parse(text: &str) -> Option<Vec<Area>> {
    let numbers = text
        .split([' ', ','])
        .filter(|n| !n.is_empty())
        .map(|n| n.parse::<f64>().ok().filter(|n| n.is_finite()));
    let numbers = numbers.collect::<Option<Vec<f64>>>()?;
    let (areas, rest) = numbers.as_chunks::<4>();
    let area = |[x, y, width, height]: &[f64; 4]| {
        let (left, top) = (x.floor().max(0.0), y.floor().max(0.0));
        let (right, bottom) = ((x + width).ceil(), (y + height).ceil());
        let side = |from: f64, to: f64| (to - from).max(0.0) as usize;
        let size = (side(left, right), side(top, bottom));
        Area::new(left as usize, top as usize, size.0, size.1)
    };
    rest.is_empty().then(|| areas.iter().map(area).collect())
}

struct Canvas {
    shared: Shared,
    memory: MmapMut,
    /// What is newer in the picture than here
    old: Vec<Area>,
    /// The compositor may read it until it has released this frame.
    frame: Option<u64>,
}

/// What a `buffer` shows
pub struct Frames {
    width: usize,
    height: usize,
    canvases: [Canvas; 2],
    frame: u64,
    /// What has changed since the last frame that was shown
    changed: Vec<Area>,
    has_alpha: bool,
}

impl Frames {
    pub fn new(width: usize, height: usize) -> io::Result<Self> {
        if !is_possible(width, height) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let all = Area::new(0, 0, width, height);
        let canvas = || -> io::Result<Canvas> {
            let length = width * height * 4;
            let shared = Shared::new(length as u64)?;
            // SAFETY: Nobody makes it smaller.
            let memory = unsafe { MmapOptions::new().len(length).map_mut(shared.file())? };
            Ok(Canvas {
                shared,
                memory,
                old: vec![all],
                frame: None,
            })
        };
        Ok(Self {
            width,
            height,
            canvases: [canvas()?, canvas()?],
            frame: 0,
            changed: vec![all],
            has_alpha: false,
        })
    }

    /// Whether what is below can be seen through it, as [`Encoder::set_alpha`](crate::encoder::Encoder::set_alpha) says
    pub fn set_alpha(&mut self, has_alpha: bool) {
        self.has_alpha = has_alpha;
    }

    /// Number the frames from here on, if they come after others of the same `buffer`. So nobody takes the `.release` of an
    /// older one for one of these.
    pub fn start_after(&mut self, frame: u64) {
        self.frame = frame;
    }

    /// The last frame that was shown
    pub fn last(&self) -> u64 {
        self.frame
    }

    /// Something in `pixels` is new. Returns the props of the `buffer`, unless the compositor still reads all that there is.
    /// Then this has to be called again once something is released.
    pub fn show(&mut self, pixels: &[u32], areas: &[Area]) -> Option<Vec<Prop>> {
        for canvas in &mut self.canvases {
            add(&mut canvas.old, areas, self.width, self.height);
        }
        add(&mut self.changed, areas, self.width, self.height);
        if self.changed.is_empty() {
            return None;
        }
        let canvas = self.canvases.iter_mut().find(|c| c.frame.is_none())?;
        for area in canvas.old.drain(..) {
            for y in area.y..area.y + area.height {
                let start = y * self.width + area.x;
                let from = &pixels[start..start + area.width];
                let to = &mut canvas.memory[start * 4..(start + area.width) * 4];
                for (to, from) in to.as_chunks_mut::<4>().0.iter_mut().zip(from) {
                    // Opaque is 0 there, and 255 here.
                    *to = (from ^ 0xff00_0000).to_le_bytes();
                }
            }
        }
        self.frame += 1;
        canvas.frame = Some(self.frame);
        let format = match self.has_alpha {
            true => "argb8888",
            false => "xrgb8888",
        };
        let damage = std::mem::take(&mut self.changed);
        let damage = damage
            .iter()
            .map(|a| format!("{} {} {} {}", a.x, a.y, a.width, a.height));
        Some(vec![
            canvas.shared.prop(),
            val("width", self.width.to_string()),
            val("height", self.height.to_string()),
            val("stride", (self.width * 4).to_string()),
            val("format", format),
            val("frame", self.frame.to_string()),
            val("damage", damage.collect::<Vec<_>>().join(" ")),
        ])
    }

    /// `.release` of the buffer. Returns whether there is something that couldn't be shown before.
    pub fn released(&mut self, props: &[Prop]) -> bool {
        if has(props, "error") {
            tracing::warn!(
                "the compositor can't read what is shown: {:?}",
                get(props, "error")
            );
        }
        let frame = number(props, "frame").map_or(self.frame, |f| f as u64);
        for canvas in &mut self.canvases {
            canvas.frame = canvas.frame.filter(|f| *f > frame);
        }
        !self.changed.is_empty()
    }
}

/// Only all of it if there are many.
fn add(old: &mut Vec<Area>, new: &[Area], width: usize, height: usize) {
    let new = new.iter().map(|a| a.within(width, height));
    old.extend(new.filter(|a| !a.is_empty()));
    if old.len() > MOST_AREAS {
        old.clear();
        old.push(Area::new(0, 0, width, height));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places() {
        let areas = parse("0 0 64 64, 1.5 2 3 4 5 6 7 8").unwrap();
        let expected = [(0, 0, 64, 64), (1, 2, 4, 4), (5, 6, 7, 8)];
        assert_eq!(areas, expected.map(|(x, y, w, h)| Area::new(x, y, w, h)));
        assert_eq!(parse("-5 0 10 1"), Some(vec![Area::new(0, 0, 5, 1)]));
        assert!(parse("1 2 3").is_none() && parse("a b c d").is_none());
        assert_eq!(parse(""), Some(Vec::new()));
    }

    #[test]
    fn two_by_turns() {
        let mut frames = Frames::new(4, 2).unwrap();
        let mut pixels = vec![0x010203; 8];
        let first = frames.show(&pixels, &[]).unwrap();
        assert_eq!(get(&first, "damage"), Some("0 0 4 2"));
        pixels[5] = 0x0a0b0c;
        let second = frames.show(&pixels, &[Area::new(1, 1, 1, 1)]).unwrap();
        assert_eq!(get(&second, "damage"), Some("1 1 1 1"));
        // Everything in it is right, not only what is new.
        let back = Picture::open(&second).unwrap();
        assert_eq!(back.pixels()[..4], [3, 2, 1, 255]);
        assert_eq!(back.pixels()[20..24], [12, 11, 10, 255]);
        assert_eq!(back.areas, [Area::new(1, 1, 1, 1)]);
        // Both are being read now.
        pixels[0] = 7;
        assert!(frames.show(&pixels, &[Area::new(0, 0, 1, 1)]).is_none());
        assert!(frames.released(&[val("frame", "1")]));
        let third = frames.show(&pixels, &[]).unwrap();
        assert_eq!(get(&third, "damage"), Some("0 0 1 1"));
        let back = Picture::open(&third).unwrap();
        assert_eq!((back.pixels()[0], back.pixels()[20]), (7, 12));
        assert!(!frames.released(&[val("frame", "3")]));
        assert!(frames.show(&pixels, &[]).is_none());
    }

    #[test]
    fn transparent_ones() {
        let mut frames = Frames::new(2, 1).unwrap();
        frames.set_alpha(true);
        let shown = frames.show(&[0xff00_0000, 0x0000_00ff], &[]).unwrap();
        assert_eq!(get(&shown, "format"), Some("argb8888"));
        let back = Picture::open(&shown).unwrap();
        assert_eq!(back.pixels()[..8], [0, 0, 0, 0, 255, 0, 0, 255]);
    }

    #[test]
    fn pictures_that_are_wrong() {
        let frames = Frames::new(4, 2).unwrap();
        let place = frames.canvases[0].shared.prop();
        let open = |width: &'static str, stride: &'static str| {
            let props = [
                place.clone(),
                val("width", width),
                val("height", "2"),
                val("stride", stride),
            ];
            Picture::open(&props).map(|p| p.stride)
        };
        assert_eq!(open("4", "16").unwrap(), 16);
        assert!(open("4", "12").is_err() && open("4", "999").is_err());
        assert!(open("99999999", "16").is_err() && open("0", "16").is_err());
    }
}
