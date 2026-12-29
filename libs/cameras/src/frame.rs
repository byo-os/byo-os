//! A picture of a camera: how bright each pixel is, and then two kinds of colors for each four of them, as nearly all
//! cameras and videos have it (YUV 4:2:0, BT.601).

use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;

/// The color of gray
const NO_COLOR: u8 = 128;

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// Both are even.
    pub width: usize,
    pub height: usize,
    /// Black is 0 and white 255, instead of 16 and 235.
    pub is_full: bool,
    /// The brightness, then U, then V, without gaps
    pub pixels: Vec<u8>,
}

/// A part of something in pixels: left, top, width and height
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl Area {
    /// What is left of a picture with this size if someone zooms in. All numbers are even, as two pixels share a color.
    pub fn middle((width, height): (usize, usize), zoom: f64) -> Self {
        let part = |all: usize| {
            let part = (all as f64 / zoom.max(1.0) / 2.0).round() as usize * 2;
            part.clamp(2.min(all), all)
        };
        let (new_width, new_height) = (part(width), part(height));
        Self {
            x: (width - new_width) / 4 * 2,
            y: (height - new_height) / 4 * 2,
            width: new_width,
            height: new_height,
        }
    }
}

/// What becomes of a frame: a part of it, mirrored or not, in a size
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub area: Area,
    pub is_mirrored: bool,
    pub size: (usize, usize),
}

/// How many bytes such a picture has
pub fn length(width: usize, height: usize) -> usize {
    width * height + 2 * (width / 2) * (height / 2)
}

impl Frame {
    /// One color
    pub fn plain(width: usize, height: usize, [y, u, v]: [u8; 3]) -> Self {
        let mut frame = Self::empty(width, height, true);
        let (bright, colors) = frame.pixels.split_at_mut(width * height);
        let (us, vs) = colors.split_at_mut(colors.len() / 2);
        bright.fill(y);
        us.fill(u);
        vs.fill(v);
        frame
    }

    /// Sizes that aren't even lose a row or column.
    pub fn empty(width: usize, height: usize, is_full: bool) -> Self {
        let (width, height) = (width & !1, height & !1);
        Self {
            width,
            height,
            is_full,
            pixels: vec![NO_COLOR; length(width, height)],
        }
    }

    pub fn planes(&self) -> [&[u8]; 3] {
        let (y, colors) = self.pixels.split_at(self.width * self.height);
        let (u, v) = colors.split_at(colors.len() / 2);
        [y, u, v]
    }

    pub fn planes_mut(&mut self) -> [&mut [u8]; 3] {
        let (y, colors) = self.pixels.split_at_mut(self.width * self.height);
        let (u, v) = colors.split_at_mut(colors.len() / 2);
        [y, u, v]
    }

    /// All of it, as it is
    pub fn whole(&self) -> Shape {
        Shape {
            area: Area {
                x: 0,
                y: 0,
                width: self.width,
                height: self.height,
            },
            is_mirrored: false,
            size: (self.width, self.height),
        }
    }

    // -- From cameras ----------------------------------------------------------------------

    /// Three planes, each with the bytes from one row to the next. `None` if there is less than that, as with the next ones
    pub fn from_planes(
        (width, height): (usize, usize),
        is_full: bool,
        planes: [(&[u8], usize); 3],
    ) -> Option<Self> {
        let mut frame = Self::empty(width, height, is_full);
        let (width, height) = (frame.width, frame.height);
        let sizes = [
            (width, height),
            (width / 2, height / 2),
            (width / 2, height / 2),
        ];
        let all = frame.planes_mut().into_iter().zip(planes).zip(sizes);
        for ((to, (from, stride)), (width, height)) in all {
            copy(from, stride, to, width, height)?;
        }
        Some(frame)
    }

    /// `YUYV`: two pixels next to each other share their colors.
    pub fn from_yuyv(data: &[u8], stride: usize, (width, height): (usize, usize)) -> Option<Self> {
        let mut frame = Self::empty(width, height, false);
        let (width, height) = (frame.width, frame.height);
        if width == 0 || height == 0 || data.len() < stride * (height - 1) + width * 2 {
            return None;
        }
        let [ys, us, vs] = frame.planes_mut();
        for (row, to) in ys.chunks_exact_mut(width).enumerate() {
            let from = &data[row * stride..][..width * 2];
            for (to, from) in to.iter_mut().zip(from.as_chunks::<2>().0) {
                *to = from[0];
            }
            if row % 2 == 0 {
                let start = row / 2 * (width / 2);
                let us = us[start..].iter_mut().zip(&mut vs[start..]);
                for ((u, v), from) in us.zip(from.as_chunks::<4>().0) {
                    (*u, *v) = (from[1], from[3]);
                }
            }
        }
        Some(frame)
    }

    /// `NV12`: the brightness, and then both colors by turns
    pub fn from_nv12(data: &[u8], stride: usize, (width, height): (usize, usize)) -> Option<Self> {
        let mut frame = Self::empty(width, height, false);
        // What the camera has, also if we leave out a row
        let colors = data.get(stride * height..)?;
        let (width, height) = (frame.width, frame.height);
        if width == 0 || height == 0 || colors.len() < stride * (height / 2 - 1) + width {
            return None;
        }
        let [ys, us, vs] = frame.planes_mut();
        copy(data, stride, ys, width, height)?;
        let rows = us
            .chunks_exact_mut(width / 2)
            .zip(vs.chunks_exact_mut(width / 2));
        for (row, (us, vs)) in rows.enumerate() {
            let from = colors[row * stride..].as_chunks::<2>().0;
            for ((u, v), from) in us.iter_mut().zip(vs).zip(from) {
                (*u, *v) = (from[0], from[1]);
            }
        }
        Some(frame)
    }

    /// One of the pictures of `MJPG`. They often arrive broken, and the next one is soon there.
    pub fn from_jpeg(data: &[u8]) -> Option<Self> {
        let mut decoder = JpegDecoder::new(ZCursor::new(data));
        decoder.decode_headers().ok()?;
        let mut raw = decoder.raw_output();
        let layout = raw.layout()?;
        let count = raw.num_components()?;
        if count != 1 && count != 3 {
            return None;
        }
        let layout = &layout[..count];
        let mut planes: Vec<Vec<u8>> = layout.iter().map(|p| vec![0; p.byte_size]).collect();
        let mut places: Vec<&mut [u8]> = planes.iter_mut().map(Vec::as_mut_slice).collect();
        raw.decode_into_planes(&mut places).ok()?;
        let mut frame = Self::empty(layout[0].width, layout[0].height, true);
        let (width, height) = (frame.width, frame.height);
        let [ys, us, vs] = frame.planes_mut();
        copy(&planes[0], layout[0].stride, ys, width, height)?;
        // There may be more colors than we need: a row for each row, and so on.
        for (to, i) in [us, vs].into_iter().zip(1..count) {
            let of = &layout[i];
            let step = |all: usize, half: usize| if all >= half * 2 { 2 } else { 1 };
            let (right, down) = (step(of.width, width / 2), step(of.height, height / 2));
            if of.width < width / 2 * right || of.height < height / 2 * down {
                return None;
            }
            for (row, to) in to.chunks_exact_mut((width / 2).max(1)).enumerate() {
                let from = &planes[i][row * down * of.stride..];
                let from = from.iter().step_by(right);
                to.iter_mut().zip(from).for_each(|(to, from)| *to = *from);
            }
        }
        Some(frame)
    }

    /// Red, green and blue, as from a file
    pub fn from_rgb(rgb: &[u8], (width, height): (usize, usize)) -> Option<Self> {
        if rgb.len() < width * height * 3 {
            return None;
        }
        let mut frame = Self::empty(width, height, true);
        let (own_width, own_height) = (frame.width, frame.height);
        let color = |x: usize, y: usize| {
            let at = (y * width + x) * 3;
            [rgb[at], rgb[at + 1], rgb[at + 2]].map(f32::from)
        };
        let [ys, us, vs] = frame.planes_mut();
        for (at, to) in ys.iter_mut().enumerate() {
            let [r, g, b] = color(at % own_width, at / own_width);
            *to = (0.299 * r + 0.587 * g + 0.114 * b).round() as u8;
        }
        let half = own_width / 2;
        for at in 0..half * (own_height / 2) {
            let (x, y) = (at % half * 2, at / half * 2);
            let four = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)].map(|(x, y)| color(x, y));
            let [r, g, b] = [0, 1, 2].map(|i| four.iter().map(|c| c[i]).sum::<f32>() / 4.0);
            us[at] = (128.0 - 0.168_736 * r - 0.331_264 * g + 0.5 * b).round() as u8;
            vs[at] = (128.0 + 0.5 * r - 0.418_688 * g - 0.081_312 * b).round() as u8;
        }
        Some(frame)
    }

    // -- What is done with it --------------------------------------------------------------

    /// Turned to the left by so many quarters
    pub fn turned(self, quarters: u32) -> Self {
        let quarters = quarters % 4;
        if quarters == 0 {
            return self;
        }
        let (width, height) = match quarters {
            2 => (self.width, self.height),
            _ => (self.height, self.width),
        };
        let mut turned = Self::empty(width, height, self.is_full);
        let all = self.planes().into_iter().zip(turned.planes_mut());
        for (i, (from, to)) in all.enumerate() {
            let half = if i == 0 { 1 } else { 2 };
            let (old_width, old_height) = (self.width / half, self.height / half);
            let width = width / half;
            for (at, to) in to.iter_mut().enumerate() {
                let (x, y) = (at % width, at / width);
                let (old_x, old_y) = match quarters {
                    1 => (old_width - 1 - y, x),
                    2 => (old_width - 1 - x, old_height - 1 - y),
                    _ => (y, old_height - 1 - x),
                };
                *to = from[old_y * old_width + old_x];
            }
        }
        turned
    }

    /// Mirrored, and only a part, in another size
    pub fn shaped(&self, shape: &Shape) -> Self {
        if *shape == self.whole() {
            return self.clone();
        }
        let mut shaped = Self::empty(shape.size.0, shape.size.1, self.is_full);
        let size = (shaped.width, shaped.height);
        self.shape_into(shape, size, &mut shaped.pixels);
        shaped
    }

    /// The same into memory that has [`length`] bytes for that size
    pub fn shape_into(&self, shape: &Shape, (width, height): (usize, usize), to: &mut [u8]) {
        let (ys, colors) = to.split_at_mut(width * height);
        let (us, vs) = colors.split_at_mut(colors.len() / 2);
        for (i, (from, to)) in self.planes().into_iter().zip([ys, us, vs]).enumerate() {
            let half = if i == 0 { 1 } else { 2 };
            let area = Area {
                x: shape.area.x / half,
                y: shape.area.y / half,
                width: shape.area.width / half,
                height: shape.area.height / half,
            };
            let size = (width / half, height / half);
            scale(from, self.width / half, area, shape.is_mirrored, to, size);
        }
    }

    /// Red, green and blue
    pub fn to_rgb(&self) -> Vec<u8> {
        let [ys, us, vs] = self.planes();
        let (width, half) = (self.width, self.width / 2);
        // In 1/65536
        let (white, red, green_u, green_v, blue, black) = match self.is_full {
            true => (65_536, 91_881, 22_554, 46_802, 116_130, 0),
            false => (76_309, 104_597, 25_675, 53_279, 132_201, 16),
        };
        let mut rgb = Vec::with_capacity(width * self.height * 3);
        for (at, y) in ys.iter().enumerate() {
            let (x, row) = (at % width, at / width);
            // The closest color counts most, so that edges aren't jagged.
            let beside = |at: usize, count: usize| {
                let near = at / 2;
                let far = match at % 2 {
                    0 => near.saturating_sub(1),
                    _ => (near + 1).min(count - 1),
                };
                (near, far)
            };
            let (left, right) = beside(x, half);
            let (up, down) = beside(row, self.height / 2);
            let color = |plane: &[u8]| {
                let of = |x: usize, y: usize| i32::from(plane[y * half + x]);
                let sum = 9 * of(left, up) + 3 * (of(right, up) + of(left, down)) + of(right, down);
                (sum + 8) / 16 - 128
            };
            let (u, v) = (color(us), color(vs));
            let y = (i32::from(*y) - black) * white + 32_768;
            let channel = |n: i32| (n >> 16).clamp(0, 255) as u8;
            rgb.push(channel(y + red * v));
            rgb.push(channel(y - green_u * u - green_v * v));
            rgb.push(channel(y + blue * u));
        }
        rgb
    }
}

fn copy(from: &[u8], stride: usize, to: &mut [u8], width: usize, height: usize) -> Option<()> {
    if width == 0 || height == 0 || stride < width || from.len() < stride * (height - 1) + width {
        return None;
    }
    let rows = to.chunks_exact_mut(width).zip(from.chunks(stride));
    rows.for_each(|(to, from)| to.copy_from_slice(&from[..width]));
    Some(())
}

/// Where each new pixel comes from, along one side: the one before it, the one after it, and how much that counts, of 256
fn steps(start: usize, count: usize, new: usize) -> Vec<(usize, usize, u32)> {
    let ratio = count as f64 / new.max(1) as f64;
    let last = count.saturating_sub(1);
    let step = |i: usize| {
        let at = ((i as f64 + 0.5) * ratio - 0.5).clamp(0.0, last as f64);
        let before = at as usize;
        let share = ((at - before as f64) * 256.0) as u32;
        (start + before, start + (before + 1).min(last), share)
    };
    (0..new).map(step).collect()
}

fn scale(
    from: &[u8],
    stride: usize,
    area: Area,
    is_mirrored: bool,
    to: &mut [u8],
    (width, height): (usize, usize),
) {
    if width == 0 || height == 0 || area.width == 0 || area.height == 0 {
        return;
    }
    if (area.width, area.height) == (width, height) {
        for (row, to) in to.chunks_exact_mut(width).enumerate() {
            let from = &from[(area.y + row) * stride + area.x..][..width];
            match is_mirrored {
                true => to
                    .iter_mut()
                    .zip(from.iter().rev())
                    .for_each(|(t, f)| *t = *f),
                false => to.copy_from_slice(from),
            }
        }
        return;
    }
    let mut columns = steps(area.x, area.width, width);
    if is_mirrored {
        columns.reverse();
    }
    let rows = steps(area.y, area.height, height);
    for (to, (up, down, below)) in to.chunks_exact_mut(width).zip(rows) {
        let up = &from[up * stride..][..stride];
        let down = &from[down * stride..][..stride];
        for (to, (left, right, beside)) in to.iter_mut().zip(&columns) {
            let mix = |row: &[u8]| {
                u32::from(row[*left]) * (256 - beside) + u32::from(row[*right]) * beside
            };
            *to = ((mix(up) * (256 - below) + mix(down) * below) >> 16) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::jpeg::JpegEncoder;

    /// Brighter to the right, and then below
    fn numbered(width: usize, height: usize) -> Frame {
        let mut frame = Frame::empty(width, height, true);
        let ys = frame.planes_mut().into_iter().next().unwrap();
        ys.iter_mut().enumerate().for_each(|(i, y)| *y = i as u8);
        frame
    }

    #[test]
    fn the_middle() {
        let area = |x, y, width, height| Area {
            x,
            y,
            width,
            height,
        };
        assert_eq!(Area::middle((640, 480), 1.0), area(0, 0, 640, 480));
        assert_eq!(Area::middle((640, 480), 2.0), area(160, 120, 320, 240));
        assert_eq!(Area::middle((640, 480), 3.0), area(212, 160, 214, 160));
        assert_eq!(Area::middle((4, 2), 100.0), area(0, 0, 2, 2));
    }

    #[test]
    fn what_cameras_send() {
        // A gap at the end of each row
        let row = |y: u8| [y, 100, y + 1, 200, y + 2, 101, y + 3, 201, 9, 9];
        let data = [row(10), row(20)].concat();
        let frame = Frame::from_yuyv(&data, 10, (4, 2)).unwrap();
        assert_eq!(
            frame.pixels,
            [10, 11, 12, 13, 20, 21, 22, 23, 100, 101, 200, 201]
        );
        assert!(!frame.is_full);
        assert!(Frame::from_yuyv(&data[..17], 10, (4, 2)).is_none());

        let data = [1, 2, 0, 3, 4, 0, 5, 6, 0];
        let frame = Frame::from_nv12(&data, 3, (2, 2)).unwrap();
        assert_eq!(frame.pixels, [1, 2, 3, 4, 5, 6]);
        assert!(Frame::from_nv12(&data[..7], 3, (2, 2)).is_none());

        let planes = [(&data[..6], 3), (&data[6..7], 1), (&data[7..8], 1)];
        let frame = Frame::from_planes((3, 3), false, planes).unwrap();
        assert_eq!((frame.width, frame.height), (2, 2), "always even");
        assert_eq!(frame.pixels, [1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn one_jpeg_after_the_other() {
        let mut jpeg = Vec::new();
        let red = [200, 30, 30].repeat(34 * 18);
        JpegEncoder::new_with_quality(&mut jpeg, 95)
            .encode(&red, 34, 18, image::ExtendedColorType::Rgb8)
            .unwrap();
        let frame = Frame::from_jpeg(&jpeg).unwrap();
        assert_eq!((frame.width, frame.height, frame.is_full), (34, 18, true));
        let rgb = frame.to_rgb();
        assert_eq!(rgb.len(), red.len());
        assert!(
            rgb.iter().zip(&red).all(|(a, b)| a.abs_diff(*b) < 6),
            "{:?}",
            &rgb[..3]
        );
        assert!(Frame::from_jpeg(&jpeg[..20]).is_none());
        assert!(Frame::from_jpeg(b"nothing").is_none());
    }

    #[test]
    fn turning() {
        let frame = numbered(4, 2);
        // 0 1 2 3
        // 4 5 6 7
        let ys = |f: &Frame| f.planes()[0].to_vec();
        let left = frame.clone().turned(1);
        assert_eq!((left.width, left.height), (2, 4));
        assert_eq!(ys(&left), [3, 7, 2, 6, 1, 5, 0, 4]);
        assert_eq!(ys(&frame.clone().turned(2)), [7, 6, 5, 4, 3, 2, 1, 0]);
        assert_eq!(ys(&frame.clone().turned(3)), [4, 0, 5, 1, 6, 2, 7, 3]);
        assert_eq!(left.turned(3), frame);
    }

    #[test]
    fn parts_and_sizes() {
        let frame = numbered(4, 4);
        let mut shape = frame.whole();
        assert_eq!(frame.shaped(&shape), frame);
        shape.is_mirrored = true;
        assert_eq!(frame.shaped(&shape).planes()[0][..4], [3, 2, 1, 0]);
        shape.area = Area {
            x: 2,
            y: 2,
            width: 2,
            height: 2,
        };
        shape.size = (2, 2);
        assert_eq!(frame.shaped(&shape).planes()[0], [11, 10, 15, 14]);
        shape.size = (4, 4);
        shape.is_mirrored = false;
        let large = frame.shaped(&shape);
        assert_eq!((large.width, large.height), (4, 4));
        assert_eq!(large.planes()[0][0], 10);
        assert_eq!(large.planes()[0][15], 15);
        // One color stays that, in any size.
        let plain = Frame::plain(8, 6, [90, 40, 220]);
        let shape = Shape {
            size: (14, 10),
            ..plain.whole()
        };
        assert_eq!(plain.shaped(&shape), Frame::plain(14, 10, [90, 40, 220]));
    }

    #[test]
    fn colors() {
        let rgb = |is_full, yuv| {
            let mut frame = Frame::plain(2, 2, yuv);
            frame.is_full = is_full;
            let rgb = frame.to_rgb();
            [rgb[0], rgb[1], rgb[2]]
        };
        assert_eq!(rgb(true, [255, 128, 128]), [255; 3]);
        assert_eq!(rgb(false, [235, 128, 128]), [255; 3]);
        assert_eq!(rgb(false, [16, 128, 128]), [0; 3]);
        let red = rgb(true, [76, 85, 255]);
        assert!(red[0] > 250 && red[1] < 5 && red[2] < 5, "{red:?}");
        // There and back
        let color = [200, 90, 30];
        let back = Frame::from_rgb(&color.repeat(4), (2, 2)).unwrap().to_rgb();
        assert!(
            back.iter().zip(color).all(|(a, b)| a.abs_diff(b) < 3),
            "{back:?}"
        );
        assert!(Frame::from_rgb(&color, (2, 2)).is_none());
        let red = rgb(false, [81, 90, 240]);
        assert!(red[0] > 250 && red[1] < 5 && red[2] < 5, "{red:?}");
    }
}
