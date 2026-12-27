//! What a screen looked like last, small, for the list.

use std::fs::File;
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};

use byo_kit::icons::Picture;

use crate::computers;

const MOST: (usize, usize) = (400, 250);

#[derive(Debug, Clone, PartialEq)]
pub struct Thumb {
    pub width: usize,
    pub height: usize,
    /// Red, green, blue and alpha
    rgba: Vec<u8>,
}

impl Thumb {
    /// Make it from a screen, whose pixels have red, green and blue in the lower 24 bits.
    pub fn of(size: (usize, usize), pixel: impl Fn(usize) -> u32) -> Option<Self> {
        if size.0 == 0 || size.1 == 0 {
            return None;
        }
        let scale = (MOST.0 as f64 / size.0 as f64)
            .min(MOST.1 as f64 / size.1 as f64)
            .min(1.0);
        let small = |side: usize| ((side as f64 * scale) as usize).max(1);
        let (width, height) = (small(size.0), small(size.1));
        let mut rgba = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            let rows = part(y, height, size.1);
            for x in 0..width {
                let mut sum = [0_u32; 3];
                let mut count = 0_u32;
                let columns = part(x, width, size.0);
                for row in rows.clone() {
                    for column in columns.clone() {
                        let pixel = pixel(row * size.0 + column);
                        for (sum, shift) in sum.iter_mut().zip([16, 8, 0]) {
                            *sum += pixel >> shift & 0xff;
                        }
                        count += 1;
                    }
                }
                rgba.extend(sum.map(|s| (s / count.max(1)) as u8));
                rgba.push(255);
            }
        }
        Some(Self {
            width,
            height,
            rgba,
        })
    }

    pub fn picture(&self) -> Picture {
        Picture {
            width: self.width as u32,
            height: self.height as u32,
            rgba: self.rgba.clone(),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let mut data = Vec::new();
        let mut encoder = png::Encoder::new(&mut data, self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(io::Error::other)?;
        writer
            .write_image_data(&self.rgba)
            .map_err(io::Error::other)?;
        writer.finish().map_err(io::Error::other)?;
        computers::write(path, &data)
    }

    /// Only what we have written ourselves
    pub fn load(path: &Path) -> Option<Self> {
        let decoder = png::Decoder::new(BufReader::new(File::open(path).ok()?));
        let mut reader = decoder.read_info().ok()?;
        let (width, height) = reader.info().size();
        let (width, height) = (width as usize, height as usize);
        let is_ours = reader.info().color_type == png::ColorType::Rgba
            && reader.info().bit_depth == png::BitDepth::Eight
            && width <= MOST.0
            && height <= MOST.1;
        if !is_ours {
            return None;
        }
        let mut rgba = vec![0; width * height * 4];
        reader.next_frame(&mut rgba).ok()?;
        Some(Self {
            width,
            height,
            rgba,
        })
    }
}

/// Which pixels become this one. There is always at least one.
fn part(at: usize, small: usize, large: usize) -> std::ops::Range<usize> {
    let start = at * large / small;
    start..((at + 1) * large / small).max(start + 1).min(large)
}

pub fn path(folder: &Path, id: &str) -> PathBuf {
    folder.join("screens").join(format!("{id}.png"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_and_saved() {
        // The left half is red, and the right one blue.
        let color = |at: usize| {
            if at % 1000 < 500 {
                0xff_0000
            } else {
                0x00_00ff
            }
        };
        let thumb = Thumb::of((1000, 500), color).unwrap();
        assert_eq!((thumb.width, thumb.height), (400, 200));
        assert_eq!(thumb.rgba[..4], [255, 0, 0, 255]);
        assert_eq!(thumb.rgba[399 * 4..400 * 4], [0, 0, 255, 255]);

        let folder = std::env::temp_dir().join(format!("byo-rd-thumb-{}", std::process::id()));
        let path = path(&folder, "c1");
        thumb.save(&path).unwrap();
        assert_eq!(Thumb::load(&path), Some(thumb));
        std::fs::write(&path, b"no picture").unwrap();
        assert_eq!(Thumb::load(&path), None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn odd_sizes() {
        assert!(Thumb::of((0, 5), |_| 0).is_none());
        let thumb = Thumb::of((3, 9000), |_| 0).unwrap();
        assert_eq!((thumb.width, thumb.height), (1, 250));
        assert_eq!(Thumb::of((2, 1), |_| 0).unwrap().rgba.len(), 8);
    }
}
