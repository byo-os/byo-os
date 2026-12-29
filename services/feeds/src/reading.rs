//! Reads what an app has drawn into the memory of a `buffer`, whatever format that has. See `BUFFERS.md` of the compositor.

use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt as _;

use byo_remote_frames::yuv::Matrix;
use byo_remote_frames::{Area, is_possible};

/// More would only be a mistake.
const LONGEST_ROW: u64 = 1 << 20;
const LARGEST_OFFSET: u64 = 1 << 36;

/// So many areas of damage, and it isn't worth it.
const MOST_AREAS: usize = 200;

/// The props of a buffer
pub type Props = BTreeMap<String, String>;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Format {
    /// Four bytes for each pixel
    Colors {
        /// Ten bits for each color
        is_ten: bool,
        /// Red is where blue is otherwise.
        is_swapped: bool,
        has_alpha: bool,
    },
    Nv12,
    Yuv420,
}

impl Format {
    fn of(name: &str) -> Option<Self> {
        let colors = |is_ten, is_swapped, has_alpha| Self::Colors {
            is_ten,
            is_swapped,
            has_alpha,
        };
        Some(match name {
            "argb8888" => colors(false, false, true),
            "xrgb8888" => colors(false, false, false),
            "abgr8888" => colors(false, true, true),
            "xbgr8888" => colors(false, true, false),
            "argb2101010" => colors(true, false, true),
            "xrgb2101010" => colors(true, false, false),
            "abgr2101010" => colors(true, true, true),
            "xbgr2101010" => colors(true, true, false),
            "nv12" => Self::Nv12,
            "yuv420" => Self::Yuv420,
            _ => return None,
        })
    }
}

/// Where the pixels of a buffer are in its memory
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub width: usize,
    pub height: usize,
    format: Format,
    /// The offset and stride of each plane
    planes: Vec<(u64, u64)>,
    colors: (&'static str, bool),
}

/// Numbers with spaces or commas between them
fn numbers(text: &str) -> Option<Vec<u64>> {
    let all = text.split([' ', ',']).filter(|n| !n.is_empty());
    all.take(8).map(|n| n.parse().ok()).collect()
}

impl Shape {
    /// The error is for `.release`.
    pub fn parse(props: &Props) -> Result<Self, &'static str> {
        let get = |name: &str| props.get(name).map(String::as_str);
        // Nobody else can read that as if it were ordinary memory.
        if get("modifier").is_some() {
            return Err("only shared memory");
        }
        let side = |name| get(name).and_then(|s| s.parse::<usize>().ok());
        let (width, height) = side("width").zip(side("height")).ok_or("no size")?;
        if !is_possible(width, height) {
            return Err("too large");
        }
        let format = Format::of(get("format").unwrap_or("argb8888")).ok_or("format")?;
        let half = |side: usize| side.div_ceil(2);
        // Bytes in a row, and how many rows
        let sizes = match format {
            Format::Colors { .. } => vec![(width * 4, height)],
            Format::Nv12 => vec![(width, height), (half(width) * 2, half(height))],
            Format::Yuv420 => vec![
                (width, height),
                (half(width), half(height)),
                (half(width), half(height)),
            ],
        };
        let list = |name| get(name).map_or(Some(Vec::new()), numbers);
        let strides = list("stride").ok_or("stride")?;
        let offsets = list("offset").ok_or("offset")?;
        let mut planes = Vec::new();
        let mut next = 0;
        for (i, (row, rows)) in sizes.into_iter().enumerate() {
            let stride = strides.get(i).copied().unwrap_or(row as u64);
            let offset = offsets.get(i).copied().unwrap_or(next);
            if stride < row as u64 || stride > LONGEST_ROW {
                return Err("stride");
            }
            if offset > LARGEST_OFFSET {
                return Err("offset");
            }
            next = offset + stride * rows as u64;
            planes.push((offset, stride));
        }
        let matrix = match get("color-matrix") {
            Some("bt601") => "bt601",
            Some("bt709") => "bt709",
            Some("bt2020") => "bt2020",
            // As the compositor does it
            _ if height < 720 => "bt601",
            _ => "bt709",
        };
        Ok(Self {
            width,
            height,
            format,
            planes,
            colors: (matrix, get("color-range") == Some("full")),
        })
    }

    pub fn has_alpha(&self) -> bool {
        matches!(
            self.format,
            Format::Colors {
                has_alpha: true,
                ..
            }
        )
    }

    /// It is a picture of a video, most likely.
    pub fn is_video(&self) -> bool {
        !matches!(self.format, Format::Colors { .. })
    }

    pub fn all(&self) -> Area {
        Area::new(0, 0, self.width, self.height)
    }

    /// What `damage` says, or all of it if that makes no sense
    pub fn damage(&self, text: &str) -> Vec<Area> {
        let all = vec![self.all()];
        let sides = text.split([' ', ',']).filter(|n| !n.is_empty());
        let sides: Option<Vec<f64>> = sides
            .take(MOST_AREAS * 4 + 1)
            .map(|n| n.parse().ok().filter(|n: &f64| n.is_finite()))
            .collect();
        let Some(sides) = sides.filter(|s| s.len() <= MOST_AREAS * 4) else {
            return all;
        };
        let (areas, rest) = sides.as_chunks::<4>();
        if !rest.is_empty() {
            return all;
        }
        let area = |[x, y, width, height]: &[f64; 4]| {
            // `as` keeps these in range, and what is negative becomes 0.
            let (left, top) = (x.floor() as usize, y.floor() as usize);
            let (right, bottom) = ((x + width).ceil() as usize, (y + height).ceil() as usize);
            let (right, bottom) = (right.min(self.width), bottom.min(self.height));
            let size = (right.saturating_sub(left), bottom.saturating_sub(top));
            Area::new(left, top, size.0, size.1)
        };
        let areas: Vec<Area> = areas.iter().map(area).filter(|a| !a.is_empty()).collect();
        let sum: usize = areas.iter().map(|a| a.width * a.height).sum();
        if sum >= self.width * self.height {
            return all;
        }
        areas
    }

    /// Read a part of it. `out` has all of the picture: blue, green, red and how opaque it is for each pixel, without gaps
    /// between the rows. `row` is only memory that is used again.
    pub fn read(
        &self,
        memory: &Memory,
        area: Area,
        row: &mut Vec<u8>,
        out: &mut [u8],
    ) -> io::Result<()> {
        let area = area.within(self.width, self.height);
        if area.is_empty() {
            return Ok(());
        }
        if out.len() < self.width * self.height * 4 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let Format::Colors {
            is_ten,
            is_swapped,
            has_alpha,
        } = self.format
        else {
            return self.read_yuv(memory, area, row, out);
        };
        let stride = self.plane(
            memory,
            0,
            (area.x * 4, area.y),
            (area.width * 4, area.height),
            row,
        )?;
        for y in 0..area.height {
            let from = &row[y * stride..y * stride + area.width * 4];
            let start = ((area.y + y) * self.width + area.x) * 4;
            let to = &mut out[start..start + area.width * 4];
            if !is_ten && !is_swapped {
                to.copy_from_slice(from);
                continue;
            }
            let pairs = to.as_chunks_mut::<4>().0.iter_mut();
            for (to, from) in pairs.zip(from.as_chunks::<4>().0) {
                *to = color(u32::from_le_bytes(*from), is_ten, is_swapped, has_alpha);
            }
        }
        Ok(())
    }

    /// Read some rows of a plane, from the first byte that is needed to the last one. Returns how far the rows are from each
    /// other in `out`.
    fn plane(
        &self,
        memory: &Memory,
        plane: usize,
        (x, y): (usize, usize),
        (width, height): (usize, usize),
        out: &mut Vec<u8>,
    ) -> io::Result<usize> {
        let (offset, stride) = self.planes[plane];
        let length = stride as usize * (height - 1) + width;
        out.resize(length, 0);
        memory.read(offset + y as u64 * stride + x as u64, out)?;
        Ok(stride as usize)
    }

    fn read_yuv(
        &self,
        memory: &Memory,
        area: Area,
        light: &mut Vec<u8>,
        out: &mut [u8],
    ) -> io::Result<()> {
        // Four pixels have one color.
        let (left, top) = (area.x / 2, area.y / 2);
        let right = (area.x + area.width).div_ceil(2);
        let bottom = (area.y + area.height).div_ceil(2);
        let size = (right - left, bottom - top);
        let light_stride = self.plane(
            memory,
            0,
            (area.x, area.y),
            (area.width, area.height),
            light,
        )?;
        let (mut blue, mut red) = (Vec::new(), Vec::new());
        let (stride, step) = match self.format {
            Format::Nv12 => {
                let stride =
                    self.plane(memory, 1, (left * 2, top), (size.0 * 2, size.1), &mut blue)?;
                (stride, 2)
            }
            _ => (self.plane(memory, 1, (left, top), size, &mut blue)?, 1),
        };
        let red_stride = match self.format {
            Format::Nv12 => 0,
            _ => self.plane(memory, 2, (left, top), size, &mut red)?,
        };
        let matrix = Matrix::of(self.colors.0, self.colors.1).unwrap_or(Matrix::BT709);
        for y in area.y..area.y + area.height {
            for x in area.x..area.x + area.width {
                let (column, line) = (x / 2 - left, y / 2 - top);
                let at = line * stride + column * step;
                let red = match step {
                    2 => blue[at + 1],
                    _ => red[line * red_stride + column],
                };
                let light = light[(y - area.y) * light_stride + x - area.x];
                let color = matrix.color(light, blue[at], red) | 0xff00_0000;
                let to = (y * self.width + x) * 4;
                out[to..to + 4].copy_from_slice(&color.to_le_bytes());
            }
        }
        Ok(())
    }
}

/// One pixel as blue, green, red and how opaque it is
fn color(pixel: u32, is_ten: bool, is_swapped: bool, has_alpha: bool) -> [u8; 4] {
    let [mut blue, green, mut red, alpha] = match is_ten {
        true => {
            let part = |shift: u32| (pixel >> shift & 255) as u8;
            [part(2), part(12), part(22), (pixel >> 30) as u8 * 85]
        }
        false => pixel.to_le_bytes(),
    };
    if is_swapped {
        std::mem::swap(&mut blue, &mut red);
    }
    [blue, green, red, if has_alpha { alpha } else { 255 }]
}

/// The memory of an app. It is read like a file, as the app could make it smaller at any time, and mapped memory that isn't there
/// any more would be a crash.
pub enum Memory {
    File(File),
    /// macOS can't read memory with a name in any other way.
    #[cfg(target_os = "macos")]
    Mapped(memmap2::Mmap),
}

impl Memory {
    pub fn open(props: &Props) -> io::Result<Self> {
        if let Some(path) = props.get("path") {
            return Ok(Self::File(byo::memory::open(path)?));
        }
        let name = props.get("shm").ok_or(io::ErrorKind::NotFound)?;
        let name = std::ffi::CString::new(name.as_str())?;
        // SAFETY: It ends with 0, and nobody else has the new descriptor.
        let file: File = unsafe {
            let fd = libc::shm_open(name.as_ptr(), libc::O_RDONLY, 0o600);
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            std::os::fd::FromRawFd::from_raw_fd(fd)
        };
        #[cfg(target_os = "macos")]
        {
            // SAFETY: There, the size of such memory can't change any more once it has one.
            Ok(Self::Mapped(unsafe { memmap2::Mmap::map(&file)? }))
        }
        #[cfg(not(target_os = "macos"))]
        Ok(Self::File(file))
    }

    fn read(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        match self {
            Self::File(file) => file.read_exact_at(out, offset),
            #[cfg(target_os = "macos")]
            Self::Mapped(memory) => {
                let start = usize::try_from(offset).unwrap_or(usize::MAX);
                let part = start.checked_add(out.len());
                let part = part.and_then(|end| memory.get(start..end));
                out.copy_from_slice(part.ok_or(io::ErrorKind::UnexpectedEof)?);
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn props(all: &[(&str, &str)]) -> Props {
        all.iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn memory(data: &[u8]) -> Memory {
        let mut file = byo::memory::anonymous().unwrap();
        file.write_all(data).unwrap();
        Memory::File(file)
    }

    fn read(shape: &Shape, data: &[u8], area: Area) -> io::Result<Vec<u8>> {
        let mut out = vec![0; shape.width * shape.height * 4];
        shape.read(&memory(data), area, &mut Vec::new(), &mut out)?;
        Ok(out)
    }

    #[test]
    fn a_part_with_gaps() {
        let shape = [
            ("width", "2"),
            ("height", "2"),
            ("stride", "12"),
            ("offset", "4"),
        ];
        let shape = Shape::parse(&props(&shape)).unwrap();
        let data: Vec<u8> = (0..32).collect();
        let all = read(&shape, &data, shape.all()).unwrap();
        assert_eq!(
            all,
            [4, 5, 6, 7, 8, 9, 10, 11, 16, 17, 18, 19, 20, 21, 22, 23]
        );
        let one = read(&shape, &data, Area::new(1, 1, 9, 9)).unwrap();
        assert_eq!(one[12..], [20, 21, 22, 23]);
        assert_eq!(one[..12], [0; 12]);
        // The memory ends too early.
        assert!(read(&shape, &data[..20], shape.all()).is_err());
    }

    #[test]
    fn formats() {
        let one = |format: &str, pixel: u32| {
            let shape = [("width", "1"), ("height", "1"), ("format", format)];
            let shape = Shape::parse(&props(&shape)).unwrap();
            read(&shape, &pixel.to_le_bytes(), shape.all()).unwrap()
        };
        assert_eq!(one("argb8888", 0x8011_2233), [0x33, 0x22, 0x11, 0x80]);
        assert_eq!(one("abgr8888", 0x8011_2233), [0x11, 0x22, 0x33, 0x80]);
        assert_eq!(one("xbgr8888", 0x8011_2233), [0x11, 0x22, 0x33, 0xff]);
        // All of red, half of green, nothing of blue
        let ten = 3 << 30 | 1023 << 20 | 512 << 10;
        assert_eq!(one("argb2101010", ten), [0, 128, 255, 255]);
        assert_eq!(one("abgr2101010", ten), [255, 128, 0, 255]);
    }

    #[test]
    fn videos() {
        // White at the left, black at the right, without colors. The width is odd.
        let mut data = vec![235, 235, 16, 235, 235, 16];
        data.extend([128; 4]);
        for format in ["nv12", "yuv420"] {
            let shape = [("width", "3"), ("height", "2"), ("format", format)];
            let shape = Shape::parse(&props(&shape)).unwrap();
            assert!(shape.is_video() && !shape.has_alpha());
            let all = read(&shape, &data, shape.all()).unwrap();
            assert!(all[..3].iter().all(|c| *c > 250), "{format}: {all:?}");
            assert!(all[8..11].iter().all(|c| *c < 5), "{format}: {all:?}");
            let part = read(&shape, &data, Area::new(1, 1, 2, 1)).unwrap();
            assert_eq!(part[16..], all[16..]);
        }
    }

    #[test]
    fn what_makes_no_sense() {
        let good = [("width", "10"), ("height", "10"), ("format", "nv12")];
        assert!(Shape::parse(&props(&good)).is_ok());
        for wrong in [
            ("width", "0"),
            ("width", "-1"),
            ("height", "99999999"),
            ("format", "rgb"),
            ("stride", "9"),
            ("stride", "18446744073709551615"),
            ("offset", "0 18446744073709551615"),
            ("offset", "x"),
            ("modifier", "0"),
        ] {
            let mut props = props(&good);
            props.insert(wrong.0.into(), wrong.1.into());
            assert!(Shape::parse(&props).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn damage() {
        let shape = Shape::parse(&props(&[("width", "100"), ("height", "100")])).unwrap();
        let expected = [Area::new(0, 5, 10, 10), Area::new(95, 95, 5, 5)];
        assert_eq!(shape.damage("-5 5 15 10, 95 95 50 1e99 7 7 0 0"), expected);
        for all in ["1 2 3", "a", "0 0 90 90 0 0 90 90", "nan 0 1 1"] {
            assert_eq!(shape.damage(all), [shape.all()], "{all}");
        }
    }
}
