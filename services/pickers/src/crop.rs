//! Which part of a picture someone wants, and how it is turned.
//!
//! There are two ways to say where something is, both in pixels of the picture and from its center: in the *picture*,
//! and *turned*, as one sees it. The part is a rectangle that isn't turned in the latter.

use byo_kit::icons::Picture;

/// How far one can turn it besides quarters, in degrees
pub const TILT: f64 = 45.0;

/// The smallest part, in pixels of the picture
const LEAST: f64 = 8.0;

/// So many samples are taken in each direction at most for a pixel, if it gets smaller.
const SAMPLES: usize = 16;

#[derive(Debug, Clone, PartialEq)]
pub struct Crop {
    /// Of the picture
    size: (f64, f64),
    /// Its left and right side are exchanged, before anything else is done to it.
    pub is_flipped: bool,
    /// Quarters to the right
    pub quarters: u8,
    /// And degrees
    pub tilt: f64,
    /// Width by height, if someone wants a certain one
    pub ratio: Option<f64>,
    /// The part that someone wants, which can be more than there is of it once it is turned
    wanted: Part,
}

/// The center in the picture, and the size
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    pub center: (f64, f64),
    pub width: f64,
    pub height: f64,
}

/// Which edges someone has grabbed: -1 for the left or the top, and 1 for the right or the bottom
pub type Edges = (i8, i8);

fn turn((x, y): (f64, f64), degrees: f64) -> (f64, f64) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    (x * cos - y * sin, x * sin + y * cos)
}

impl Crop {
    /// As much of a picture as there can be
    pub fn new(width: u32, height: u32, ratio: Option<f64>) -> Self {
        let size = (f64::from(width.max(1)), f64::from(height.max(1)));
        let mut crop = Self {
            size,
            is_flipped: false,
            quarters: 0,
            tilt: 0.0,
            ratio: ratio.filter(|r| r.is_finite() && *r > 0.0),
            wanted: Part {
                center: (0.0, 0.0),
                width: size.0,
                height: size.1,
            },
        };
        crop.take_all();
        crop
    }

    pub fn size(&self) -> (f64, f64) {
        self.size
    }

    /// How far it is turned to the right
    pub fn angle(&self) -> f64 {
        f64::from(self.quarters) * 90.0 + self.tilt
    }

    pub fn to_turned(&self, at: (f64, f64)) -> (f64, f64) {
        turn(at, self.angle())
    }

    pub fn to_picture(&self, at: (f64, f64)) -> (f64, f64) {
        turn(at, -self.angle())
    }

    /// How far a rectangle of this size reaches in the picture, in both directions from its center
    fn reach(&self, width: f64, height: f64) -> (f64, f64) {
        let (sin, cos) = self.angle().to_radians().sin_cos();
        let (sin, cos) = (sin.abs(), cos.abs());
        (
            (width * cos + height * sin) / 2.0,
            (width * sin + height * cos) / 2.0,
        )
    }

    /// The part that there is, which is always inside the picture
    pub fn part(&self) -> Part {
        let Part {
            center,
            width,
            height,
        } = self.wanted;
        let (x, y) = self.reach(width, height);
        let (most_x, most_y) = (self.size.0 / 2.0, self.size.1 / 2.0);
        let scale = (most_x / x).min(most_y / y).min(1.0);
        let inside = |at: f64, most: f64, reach: f64| {
            let space = (most - reach * scale).max(0.0);
            at.clamp(-space, space)
        };
        Part {
            center: (inside(center.0, most_x, x), inside(center.1, most_y, y)),
            width: width * scale,
            height: height * scale,
        }
    }

    /// What there is now is what someone wants.
    fn settle(&mut self) {
        self.wanted = self.part();
    }

    /// Have the largest part around the middle.
    pub fn take_all(&mut self) {
        let is_on_side = self.quarters % 2 == 1;
        let own = match is_on_side {
            true => self.size.1 / self.size.0,
            false => self.size.0 / self.size.1,
        };
        let height = (self.size.0 + self.size.1) * 2.0;
        self.wanted = Part {
            center: (0.0, 0.0),
            width: height * self.ratio.unwrap_or(own),
            height,
        };
        self.settle();
    }

    /// As it was at first, but still with the same ratio
    pub fn reset(&mut self) {
        self.is_flipped = false;
        self.quarters = 0;
        self.tilt = 0.0;
        self.take_all();
    }

    pub fn set_ratio(&mut self, ratio: Option<f64>) {
        self.ratio = ratio.filter(|r| r.is_finite() && *r > 0.0);
        let Some(ratio) = self.ratio else {
            return;
        };
        let part = self.part();
        let width = part.width.max(part.height * ratio);
        self.wanted = Part {
            center: part.center,
            width,
            height: width / ratio,
        };
        self.settle();
    }

    /// How large the part can be if it is turned less isn't forgotten.
    pub fn set_tilt(&mut self, degrees: f64) {
        self.tilt = degrees.clamp(-TILT, TILT);
    }

    pub fn turn(&mut self, to_right: bool) {
        // Before it turns, as less of it may fit afterwards.
        let Part { width, height, .. } = self.part();
        self.quarters = (self.quarters + if to_right { 1 } else { 3 }) % 4;
        match self.ratio {
            // The same shape shows something else then.
            Some(_) if (width - height).abs() > 0.5 => {
                let center = self.wanted.center;
                self.take_all();
                self.wanted.center = center;
                self.settle();
            }
            Some(_) => {}
            None => (self.wanted.width, self.wanted.height) = (height, width),
        }
    }

    /// As in a mirror at the side, or below it. The part shows the same, but mirrored.
    pub fn flip(&mut self, is_vertical: bool) {
        self.is_flipped = !self.is_flipped;
        self.quarters = (4 - self.quarters) % 4;
        self.tilt = -self.tilt;
        self.wanted.center.0 = -self.wanted.center.0;
        if is_vertical {
            self.quarters = (self.quarters + 2) % 4;
        }
    }

    /// Move the picture below the part, by a way as one sees it.
    pub fn pan(&mut self, by: (f64, f64)) {
        self.settle();
        let (x, y) = self.to_picture(by);
        let center = &mut self.wanted.center;
        *center = (center.0 - x, center.1 - y);
        self.settle();
    }

    /// Make it larger, so that there is less of it in the part. What is `at` some way from the middle of the part stays
    /// there.
    pub fn zoom(&mut self, by: f64, at: (f64, f64)) {
        if !(by.is_finite() && by > 0.0) {
            return;
        }
        self.settle();
        let part = self.wanted;
        // Not closer than a few pixels
        let by = by.min((part.width.min(part.height) / LEAST).max(1.0));
        let (x, y) = self.to_picture((at.0 * (1.0 - 1.0 / by), at.1 * (1.0 - 1.0 / by)));
        self.wanted = Part {
            center: (part.center.0 + x, part.center.1 + y),
            width: part.width / by,
            height: part.height / by,
        };
        self.settle();
    }

    /// How much larger it is than when all of it is seen. 1 is all.
    pub fn zoomed(&self) -> f64 {
        let mut all = self.clone();
        let part = self.part();
        all.ratio = Some(part.width / part.height);
        all.take_all();
        all.part().width / part.width
    }

    fn holds(&self, part: Part) -> bool {
        const SLACK: f64 = 1e-6;
        let (x, y) = self.reach(part.width, part.height);
        part.center.0.abs() + x <= self.size.0 / 2.0 + SLACK
            && part.center.1.abs() + y <= self.size.1 / 2.0 + SLACK
    }

    /// Drag an edge or a corner of what the part was, by a way as one sees it. The opposite side stays where it is.
    pub fn drag(&mut self, from: Part, (edge_x, edge_y): Edges, by: (f64, f64)) {
        let after = |share: f64| {
            let grow = |edge: i8, by: f64| f64::from(edge) * by * share;
            let mut width = (from.width + grow(edge_x, by.0)).max(LEAST);
            let mut height = (from.height + grow(edge_y, by.1)).max(LEAST);
            if let Some(ratio) = self.ratio {
                match (edge_x, edge_y) {
                    (0, _) => width = height * ratio,
                    (_, 0) => height = width / ratio,
                    // The one that has changed more counts.
                    _ if width / from.width > height / from.height => height = width / ratio,
                    _ => width = height * ratio,
                }
            }
            let moved = (
                f64::from(edge_x) * (width - from.width) / 2.0,
                f64::from(edge_y) * (height - from.height) / 2.0,
            );
            let (x, y) = self.to_picture(moved);
            Part {
                center: (from.center.0 + x, from.center.1 + y),
                width,
                height,
            }
        };
        // As far as it can go
        let (mut fits, mut most) = (0.0, 1.0);
        if self.holds(after(1.0)) {
            fits = 1.0;
        } else {
            for _ in 0..24 {
                let middle = (fits + most) / 2.0;
                match self.holds(after(middle)) {
                    true => fits = middle,
                    false => most = middle,
                }
            }
        }
        self.wanted = after(fits);
    }

    /// How large the result is: exactly as someone wants it, or as large as it is in the picture, but at most `most`.
    pub fn result(&self, exact: Option<(u32, u32)>, most: Option<u32>) -> (u32, u32) {
        if let Some((width, height)) = exact {
            return (width.max(1), height.max(1));
        }
        let part = self.part();
        let longer = part.width.max(part.height);
        let scale = most.map_or(1.0, |m| (f64::from(m.max(1)) / longer).min(1.0));
        let side = |length: f64| (length * scale).round().max(1.0) as u32;
        (side(part.width), side(part.height))
    }

    /// Make the picture of the part. The picture isn't flipped yet.
    pub fn render(&self, picture: &Picture, (width, height): (u32, u32)) -> Picture {
        let part = self.part();
        // Someone may have seen a smaller version of it.
        let scale = f64::from(picture.width) / self.size.0;
        let step = (
            part.width / f64::from(width) * scale,
            part.height / f64::from(height) * scale,
        );
        // A bit more than one pixel is one, or it would get blurred by nothing but rounding.
        let samples = |step: f64| ((step - 0.01).ceil() as usize).clamp(1, SAMPLES);
        let (across, down) = (samples(step.0), samples(step.1));
        let share = 1.0 / (across * down) as f64;
        let middle = (part.center.0 * scale, part.center.1 * scale);
        let half = (
            f64::from(picture.width) / 2.0,
            f64::from(picture.height) / 2.0,
        );
        let (sin, cos) = (-self.angle()).to_radians().sin_cos();
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            for x in 0..width {
                let mut sum = [0.0; 4];
                for i in 0..across * down {
                    let inside = |i: usize, all: usize| (i as f64 + 0.5) / all as f64;
                    let dx = f64::from(x) + inside(i % across, across) - f64::from(width) / 2.0;
                    let dy = f64::from(y) + inside(i / across, down) - f64::from(height) / 2.0;
                    let (dx, dy) = (dx * step.0, dy * step.1);
                    let px = middle.0 + dx * cos - dy * sin;
                    let py = middle.1 + dx * sin + dy * cos;
                    let px = if self.is_flipped { -px } else { px };
                    let color = sample(picture, px + half.0, py + half.1);
                    (0..4).for_each(|c| sum[c] += color[c] * share);
                }
                let [r, g, b, a] = sum;
                let color = [r, g, b].map(|c| if a > 0.0 { c / a * 255.0 } else { 0.0 });
                rgba.extend(color.map(|c| c.round().clamp(0.0, 255.0) as u8));
                rgba.push(a.round().clamp(0.0, 255.0) as u8);
            }
        }
        Picture {
            width,
            height,
            rgba,
        }
    }
}

/// The color between the pixels around a point, multiplied by its alpha
fn sample(picture: &Picture, x: f64, y: f64) -> [f64; 4] {
    let (x, y) = (x - 0.5, y - 0.5);
    let (left, top) = (x.floor(), y.floor());
    let (part_x, part_y) = (x - left, y - top);
    let mut sum = [0.0; 4];
    for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        let share = (if dx > 0.0 { part_x } else { 1.0 - part_x })
            * (if dy > 0.0 { part_y } else { 1.0 - part_y });
        if share <= 0.0 {
            continue;
        }
        let at = |at: f64, all: u32| (at.max(0.0) as usize).min(all as usize - 1);
        let i = (at(top + dy, picture.height) * picture.width as usize
            + at(left + dx, picture.width))
            * 4;
        let alpha = f64::from(picture.rgba[i + 3]) * share;
        (0..3).for_each(|c| sum[c] += f64::from(picture.rgba[i + c]) / 255.0 * alpha);
        sum[3] += alpha;
    }
    sum
}

/// The left and the right exchanged
pub fn mirrored(picture: &Picture) -> Picture {
    let rows = picture
        .rgba
        .as_chunks::<4>()
        .0
        .chunks(picture.width as usize);
    Picture {
        width: picture.width,
        height: picture.height,
        rgba: rows
            .flat_map(|row| row.iter().rev())
            .flatten()
            .copied()
            .collect(),
    }
}

/// Cut off what is outside the largest circle, or oval.
pub fn cut_round(picture: &mut Picture) {
    let (width, height) = (f64::from(picture.width), f64::from(picture.height));
    let row = picture.width as usize;
    let radius = width.min(height) / 2.0;
    for (i, pixel) in picture.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = ((i % row) as f64 + 0.5) / width * 2.0 - 1.0;
        let y = ((i / row) as f64 + 0.5) / height * 2.0 - 1.0;
        let inside = ((1.0 - x.hypot(y)) * radius + 0.5).clamp(0.0, 1.0);
        pixel[3] = (f64::from(pixel[3]) * inside).round() as u8;
    }
}

/// `16:9`, `1.5` or `free`
pub fn parse_ratio(text: &str) -> Option<f64> {
    let ratio = match text.split_once([':', '/', 'x']) {
        Some((width, height)) => {
            width.trim().parse::<f64>().ok()? / height.trim().parse::<f64>().ok()?
        }
        None => text.trim().parse().ok()?,
    };
    (ratio.is_finite() && (0.01..=100.0).contains(&ratio)).then_some(ratio)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-3
    }

    #[track_caller]
    fn is_inside(crop: &Crop) {
        assert!(crop.holds(crop.part()), "{crop:?}: {:?}", crop.part());
    }

    #[test]
    fn as_much_as_fits() {
        let part = Crop::new(400, 200, None).part();
        assert!(near(part.width, 400.0) && near(part.height, 200.0));
        let part = Crop::new(400, 200, Some(1.0)).part();
        assert!(near(part.width, 200.0) && near(part.height, 200.0));
        let part = Crop::new(100, 400, Some(2.0)).part();
        assert!(near(part.width, 100.0) && near(part.height, 50.0));
    }

    #[test]
    fn never_outside() {
        let mut crop = Crop::new(400, 300, Some(1.5));
        for tilt in [-45.0, -20.0, 0.0, 3.0, 45.0, 99.0] {
            crop.set_tilt(tilt);
            is_inside(&crop);
            crop.zoom(1.7, (30.0, -20.0));
            is_inside(&crop);
            crop.pan((500.0, -500.0));
            is_inside(&crop);
            crop.turn(tilt > 0.0);
            is_inside(&crop);
            crop.flip(tilt < 0.0);
            is_inside(&crop);
            crop.drag(crop.part(), (1, -1), (900.0, -900.0));
            is_inside(&crop);
            let part = crop.part();
            assert!(near(part.width / part.height, 1.5));
        }
        crop.zoom(1e9, (0.0, 0.0));
        assert!(crop.part().height >= LEAST - 0.001);
        crop.zoom(1e-9, (0.0, 0.0));
        is_inside(&crop);
        crop.zoom(f64::NAN, (0.0, 0.0));
        is_inside(&crop);
    }

    #[test]
    fn turning_back_brings_back_all() {
        let mut crop = Crop::new(400, 300, None);
        crop.set_tilt(30.0);
        assert!(crop.part().width < 350.0);
        crop.set_tilt(0.0);
        assert!(near(crop.part().width, 400.0));
        crop.turn(true);
        assert!(near(crop.part().width, 300.0) && near(crop.part().height, 400.0));
        assert!(near(crop.zoomed(), 1.0));
        crop.zoom(2.0, (0.0, 0.0));
        assert!(near(crop.zoomed(), 2.0));
        crop.reset();
        assert_eq!(crop, Crop::new(400, 300, None));
    }

    #[test]
    fn a_point_stays_where_it_is() {
        let mut crop = Crop::new(1000, 800, None);
        crop.set_tilt(10.0);
        crop.zoom(3.0, (0.0, 0.0));
        let at = (40.0, 25.0);
        let below = |crop: &Crop, (x, y): (f64, f64)| {
            let (x, y) = crop.to_picture((x, y));
            let center = crop.part().center;
            (center.0 + x, center.1 + y)
        };
        let before = below(&crop, at);
        crop.zoom(2.0, at);
        // It is as far away on the screen, but that is half as many pixels.
        let after = below(&crop, (20.0, 12.5));
        assert!(near(before.0, after.0) && near(before.1, after.1));
    }

    #[test]
    fn dragging_edges() {
        let mut crop = Crop::new(400, 300, None);
        crop.zoom(2.0, (0.0, 0.0));
        let from = crop.part();
        crop.drag(from, (-1, 0), (-50.0, 10.0));
        let part = crop.part();
        assert!(near(part.width, 250.0) && near(part.height, 150.0));
        assert!(
            near(part.center.0 + part.width / 2.0, 100.0),
            "the right stays"
        );
        // Only until the edge of the picture
        crop.drag(from, (-1, 0), (-5000.0, 0.0));
        assert!((crop.part().width - 300.0).abs() < 0.1);
        crop.drag(from, (1, 1), (-5000.0, -5000.0));
        assert!(near(crop.part().width, LEAST));
    }

    /// One color for each pixel: 1 2 / 3 4
    fn four() -> Picture {
        Picture {
            width: 2,
            height: 2,
            rgba: [10, 20, 30, 40]
                .iter()
                .flat_map(|c| [*c, 0, 0, 255])
                .collect(),
        }
    }

    fn reds(picture: &Picture) -> Vec<u8> {
        picture.rgba.iter().step_by(4).copied().collect()
    }

    #[test]
    fn pictures_of_it() {
        let mut crop = Crop::new(2, 2, None);
        let render = |crop: &Crop| reds(&crop.render(&four(), crop.result(None, None)));
        assert_eq!(render(&crop), [10, 20, 30, 40]);
        crop.turn(true);
        assert_eq!(render(&crop), [30, 10, 40, 20]);
        crop.turn(false);
        crop.flip(false);
        assert_eq!(render(&crop), [20, 10, 40, 30]);
        crop.flip(false);
        crop.flip(true);
        assert_eq!(render(&crop), [30, 40, 10, 20]);
        // After a quarter, too
        crop.reset();
        crop.turn(true);
        crop.flip(false);
        assert_eq!(render(&crop), [10, 30, 20, 40]);
        crop.reset();
        assert_eq!(reds(&crop.render(&four(), (1, 1))), [25]);
        assert_eq!(reds(&mirrored(&four())), [20, 10, 40, 30]);
        assert_eq!(crop.result(None, Some(1)), (1, 1));
        assert_eq!(crop.result(Some((64, 32)), Some(1)), (64, 32));
    }

    #[test]
    fn round_ones() {
        let mut picture = Picture {
            width: 20,
            height: 20,
            rgba: vec![255; 1600],
        };
        cut_round(&mut picture);
        assert_eq!(picture.rgba[3], 0);
        assert_eq!(picture.rgba[(10 * 20 + 10) * 4 + 3], 255);
        assert!(picture.rgba[10 * 4 + 3] > 240);
    }

    #[test]
    fn ratios() {
        assert_eq!(parse_ratio("16:9"), Some(16.0 / 9.0));
        assert_eq!(parse_ratio("1.5"), Some(1.5));
        for wrong in ["free", "1:0", "0:1", "-1", "NaN", "", ":"] {
            assert_eq!(parse_ratio(wrong), None, "{wrong}");
        }
    }
}
