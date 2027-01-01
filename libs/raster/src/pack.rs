//! Pixels as screens want them in memory, if they have fewer than 24 bits.
//!
//! A [`Layout`] says how many bits a pixel has and where they are: one after the other, in planes as on VGA with 16 colors,
//! with every fourth pixel in the same plane as in its mode X, or with rows in two or four banks as on CGA and Hercules.

use crate::pixmap::Pixmap;
use crate::region::IRect;

/// Where the bits of a pixel are
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Planes {
    /// All together
    #[default]
    One,
    /// Each bit in a plane of its own, the lowest one first, such as the 16 colors of VGA and EGA, or the Amiga
    Bits,
    /// Every fourth pixel is in the same plane, as in mode X of VGA
    Columns,
}

/// How pixels are in memory
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// 1, 2, 4, 8, 16, 24 or 32
    pub bits: u8,
    /// With less than 8 bits, the first pixel has the lowest ones of a byte, and not the highest.
    pub is_low_first: bool,
    /// With more than 8 bits, the highest byte comes first.
    pub is_big_endian: bool,
    pub planes: Planes,
    /// So many rows in a row are in different banks: 1, 2 or 4
    pub banks: u8,
    /// How many bytes after each other these begin
    pub bank_size: usize,
    /// From one row to the next one in the same bank, in bytes
    pub stride: usize,
    /// Each plane begins that many bytes after the one before.
    pub plane_size: usize,
    /// All bits are the other way around, such as where 1 is black
    pub is_inverted: bool,
}

impl Layout {
    /// One pixel after the other, in rows that begin at whole multiples of `align` bytes
    pub fn packed(bits: u8, width: u32, align: usize) -> Self {
        let bytes = (width as usize * usize::from(bits)).div_ceil(8);
        Self {
            bits,
            is_low_first: false,
            is_big_endian: false,
            planes: Planes::One,
            banks: 1,
            bank_size: 0,
            stride: bytes.next_multiple_of(align.max(1)),
            plane_size: 0,
            is_inverted: false,
        }
    }

    /// 4 planes of one bit each: VGA and EGA with 16 colors, where each is at the same address
    pub fn planar(width: u32, height: u32) -> Self {
        let stride = (width as usize).div_ceil(8);
        Self {
            planes: Planes::Bits,
            stride,
            plane_size: stride * height as usize,
            ..Self::packed(4, width, 1)
        }
    }

    /// 256 colors with every fourth pixel in the same plane, as in mode X
    pub fn mode_x(width: u32, height: u32) -> Self {
        let stride = (width as usize).div_ceil(4);
        Self {
            planes: Planes::Columns,
            stride,
            plane_size: stride * height as usize,
            ..Self::packed(8, width, 1)
        }
    }

    /// CGA with 1 or 2 bits: all even rows, and then the others
    pub fn cga(bits: u8, width: u32) -> Self {
        Self {
            banks: 2,
            bank_size: 0x2000,
            ..Self::packed(bits, width, 1)
        }
    }

    /// Hercules: 720 × 348 in black and white, in four banks
    pub fn hercules() -> Self {
        Self {
            banks: 4,
            bank_size: 0x2000,
            ..Self::packed(1, 720, 1)
        }
    }

    /// How many bytes a picture needs
    pub fn size(&self, height: u32) -> usize {
        let banks = usize::from(self.banks.max(1));
        let rows = (height as usize).div_ceil(banks);
        let one = (banks - 1) * self.bank_size + rows * self.stride;
        match self.planes {
            Planes::One => one,
            Planes::Bits => usize::from(self.bits.max(1) - 1) * self.plane_size + one,
            Planes::Columns => 3 * self.plane_size + one,
        }
    }

    /// The bytes of a row, without planes
    fn row(&self, y: usize) -> usize {
        let banks = usize::from(self.banks.max(1));
        (y % banks) * self.bank_size + (y / banks) * self.stride
    }

    /// Put `part` of a picture into memory. `value` says which number each color has there, see [`bits565`] for an example.
    /// What is outside of the memory is left out. With less than 8 bits, whole bytes are written.
    pub fn write(&self, from: &Pixmap, part: IRect, to: &mut [u8], value: impl Fn(u32) -> u32) {
        let part = part.intersect(&from.rect());
        if part.is_empty() {
            return;
        }
        let bits = usize::from(self.bits.clamp(1, 32));
        let flip = match self.is_inverted {
            true => (1_u64 << bits) as u32 - 1,
            false => 0,
        };
        // Most pixels are like the one before.
        let mut last = (!0, 0);
        let mut value = |color: u32| {
            if last.0 != color || last.0 == !0 {
                last = (color, value(color) ^ flip);
            }
            last.1
        };
        let (width, left, right) = (from.size().x as usize, part.x0 as usize, part.x1 as usize);
        for y in part.y0 as usize..part.y1 as usize {
            let (pixels, row) = (from.row(y as u32), self.row(y));
            match self.planes {
                Planes::Columns => {
                    for (x, pixel) in pixels[left..right].iter().enumerate() {
                        let x = left + x;
                        let at = (x % 4) * self.plane_size + row + x / 4;
                        if let Some(byte) = to.get_mut(at) {
                            *byte = value(*pixel) as u8;
                        }
                    }
                }
                Planes::Bits => {
                    for byte in left / 8..right.div_ceil(8) {
                        let mut planes = [0_u8; 8];
                        for bit in 0..8 {
                            let x = byte * 8 + bit;
                            let value = if x < width { value(pixels[x]) } else { flip };
                            let place = if self.is_low_first { bit } else { 7 - bit };
                            for (i, plane) in planes.iter_mut().enumerate() {
                                *plane |= ((value >> i & 1) as u8) << place;
                            }
                        }
                        for (i, plane) in planes.iter().take(bits).enumerate() {
                            if let Some(to) = to.get_mut(i * self.plane_size + row + byte) {
                                *to = *plane;
                            }
                        }
                    }
                }
                Planes::One if bits < 8 => {
                    let each = 8 / bits;
                    for byte in left / each..right.div_ceil(each) {
                        let mut all = 0_u32;
                        for i in 0..each {
                            let x = byte * each + i;
                            let value = if x < width { value(pixels[x]) } else { flip };
                            let place = if self.is_low_first { i } else { each - 1 - i };
                            all |= (value & ((1 << bits) - 1)) << (place * bits);
                        }
                        if let Some(to) = to.get_mut(row + byte) {
                            *to = all as u8;
                        }
                    }
                }
                Planes::One => {
                    let bytes = bits / 8;
                    let start = row + left * bytes;
                    let Some(to) = to.get_mut(start..) else {
                        continue;
                    };
                    for (to, pixel) in to.chunks_exact_mut(bytes).zip(&pixels[left..right]) {
                        let value = value(*pixel);
                        match self.is_big_endian {
                            true => to.copy_from_slice(&value.to_be_bytes()[4 - bytes..]),
                            false => to.copy_from_slice(&value.to_le_bytes()[..bytes]),
                        }
                    }
                }
            }
        }
    }
}

/// A color with as many bits of red, green and blue, where blue has the lowest ones
pub fn bits(color: u32, (red, green, blue): (u8, u8, u8)) -> u32 {
    let [b, g, r, _] = color.to_le_bytes();
    let of = |v: u8, bits: u8| (u32::from(v) * ((1 << bits) - 1) + 127) / 255;
    (of(r, red) << green | of(g, green)) << blue | of(b, blue)
}

pub fn bits565(color: u32) -> u32 {
    bits(color, (5, 6, 5))
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::UVec2;

    /// 11 × 5 pixels with the numbers 0 to 15
    fn picture() -> Pixmap {
        let pixels = (0..55).map(|i| i * 7 % 16).collect();
        Pixmap::from_pixels(UVec2::new(11, 5), pixels)
    }

    fn written(layout: &Layout) -> Vec<u8> {
        let picture = picture();
        let mut to = vec![0; layout.size(5)];
        layout.write(&picture, picture.rect(), &mut to, |v| v);
        // Writing only parts gives the same.
        let mut parts = vec![0; to.len()];
        for x in 0..11 {
            layout.write(&picture, IRect::new(x, 0, x + 1, 5), &mut parts, |v| v);
        }
        assert_eq!(to, parts, "{layout:?}");
        to
    }

    #[test]
    fn packed() {
        let row = [0, 7, 14, 5, 12, 3, 10, 1, 8, 15, 6];
        assert_eq!(picture().row(0), row);
        let four = Layout::packed(4, 11, 4);
        assert_eq!(four.stride, 8);
        assert_eq!(
            written(&four)[..8],
            [0x07, 0xe5, 0xc3, 0xa1, 0x8f, 0x60, 0, 0]
        );
        let low = Layout {
            is_low_first: true,
            ..four
        };
        assert_eq!(written(&low)[..6], [0x70, 0x5e, 0x3c, 0x1a, 0xf8, 0x06]);
        // Only the lowest bit
        let one = Layout::packed(1, 11, 1);
        assert_eq!(written(&one)[..2], [0b0101_0101, 0b0100_0000]);
        let inverted = Layout {
            is_inverted: true,
            ..one
        };
        assert_eq!(written(&inverted)[..2], [0b1010_1010, 0b1011_1111]);
        assert_eq!(
            written(&Layout::packed(8, 11, 1))[..11],
            row.map(|v| v as u8)
        );
    }

    #[test]
    fn planes() {
        let layout = Layout::planar(11, 5);
        let to = written(&layout);
        assert_eq!(to.len(), 4 * 2 * 5);
        for (x, v) in picture().row(3).iter().enumerate() {
            let bit = |plane: usize| to[plane * 10 + 3 * 2 + x / 8] >> (7 - x % 8) & 1;
            let all = (0..4)
                .map(|plane| u32::from(bit(plane)) << plane)
                .sum::<u32>();
            assert_eq!(all, *v);
        }
        let layout = Layout::mode_x(11, 5);
        let to = written(&layout);
        for (x, v) in picture().row(2).iter().enumerate() {
            assert_eq!(u32::from(to[x % 4 * layout.plane_size + 2 * 3 + x / 4]), *v);
        }
    }

    #[test]
    fn banks() {
        let layout = Layout::cga(2, 320);
        assert_eq!((layout.stride, layout.size(200)), (80, 0x2000 + 8000));
        assert_eq!(layout.row(3), 0x2000 + 80);
        assert_eq!(Layout::hercules().row(6), 0x4000 + 90);
        assert!(Layout::hercules().size(348) <= 0x8000);
    }

    #[test]
    fn colors() {
        assert_eq!(bits565(0xffff_ffff), 0xffff);
        assert_eq!(bits565(0xffff_0000), 0xf800);
        assert_eq!(bits(0xff00_ff00, (5, 5, 5)), 0x03e0);
        let layout = Layout {
            is_big_endian: true,
            ..Layout::packed(16, 1, 1)
        };
        let red = Pixmap::from_pixels(UVec2::ONE, vec![0xffff_0000]);
        let mut to = [0; 2];
        layout.write(&red, red.rect(), &mut to, bits565);
        assert_eq!(to, [0xf8, 0]);
    }
}
