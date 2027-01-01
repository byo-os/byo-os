//! Parts of pictures in the sizes and places that the models want

use crate::Face;

/// Red, green and blue for each pixel, without gaps
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    rgb: Vec<u8>,
}

impl Picture {
    /// `None` if there are too few numbers for that size, or none
    pub fn new(rgb: Vec<u8>, (width, height): (usize, usize)) -> Option<Self> {
        let is_fine = width > 0 && height > 0 && rgb.len() == width * height * 3;
        is_fine.then_some(Self { width, height, rgb })
    }

    fn pixel(&self, x: i64, y: i64) -> [f32; 3] {
        // It is black around it.
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
            return [0.0; 3];
        }
        let at = (y as usize * self.width + x as usize) * 3;
        [0, 1, 2].map(|i| f32::from(self.rgb[at + i]))
    }

    /// The color between pixels, whose middles are at whole numbers
    fn between(&self, x: f32, y: f32) -> [f32; 3] {
        let (left, top) = (x.floor(), y.floor());
        let (right, down) = (x - left, y - top);
        let at = |dx: i64, dy: i64| self.pixel(left as i64 + dx, top as i64 + dy);
        let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
        [0, 1, 2].map(|i| {
            let above = a[i] + (b[i] - a[i]) * right;
            let below = c[i] + (d[i] - c[i]) * right;
            above + (below - above) * down
        })
    }

    /// A new one, whose pixels are from where `from` says
    pub fn sampled(
        &self,
        (width, height): (usize, usize),
        from: impl Fn(f32, f32) -> (f32, f32),
    ) -> Self {
        let places = (0..height).flat_map(|y| (0..width).map(move |x| (x as f32, y as f32)));
        let colors = places.flat_map(|(x, y)| {
            let (x, y) = from(x, y);
            self.between(x, y).map(|c| c.round() as u8)
        });
        Self {
            width,
            height,
            rgb: colors.collect(),
        }
    }

    /// As much as fits of a face and what is around it, in a square of that size. Parts are pulled to fill it, as the models were made
    /// with such pictures.
    pub fn around(&self, face: &Face, times: f32, side: usize) -> Self {
        let (most_x, most_y) = (self.width as f32 - 1.0, self.height as f32 - 1.0);
        let (w, h) = (face.width.max(1.0), face.height.max(1.0));
        let times = times.min(most_y / h).min(most_x / w);
        let (w, h) = (w * times / 2.0, h * times / 2.0);
        let (x, y) = (face.x + face.width / 2.0, face.y + face.height / 2.0);
        let left = (x - w).trunc().clamp(0.0, most_x);
        let top = (y - h).trunc().clamp(0.0, most_y);
        let right = (x + w).trunc().clamp(left, most_x);
        let bottom = (y + h).trunc().clamp(top, most_y);
        let step_x = (right - left + 1.0) / side as f32;
        let step_y = (bottom - top + 1.0) / side as f32;
        self.sampled((side, side), |x, y| {
            let x = left + (x + 0.5) * step_x - 0.5;
            let y = top + (y + 0.5) * step_y - 0.5;
            (x.clamp(left, right), y.clamp(top, bottom))
        })
    }

    /// All of one color, then all of the next, in this order
    pub fn planes(&self, order: [usize; 3]) -> Vec<f32> {
        let plane = |i: usize| self.rgb.chunks_exact(3).map(move |p| f32::from(p[i]));
        order.into_iter().flat_map(plane).collect()
    }
}

/// Turns, moves and resizes: `x' = a x - b y + c` and `y' = b x + a y + d`
#[derive(Debug, Clone, Copy)]
pub struct Placing {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
}

impl Placing {
    /// Where something was before
    pub fn back(&self, x: f32, y: f32) -> (f32, f32) {
        let size = self.a * self.a + self.b * self.b;
        let (x, y) = (x - self.c, y - self.d);
        (
            (self.a * x + self.b * y) / size,
            (self.a * y - self.b * x) / size,
        )
    }
}

/// What gets some points as close to others as it can. `None` if they are all at the same place
pub fn placing(from: &[[f32; 2]; 5], to: &[[f32; 2]; 5]) -> Option<Placing> {
    let middle = |all: &[[f32; 2]; 5]| [0, 1].map(|i| all.iter().map(|p| p[i]).sum::<f32>() / 5.0);
    let (m, n) = (middle(from), middle(to));
    let (mut a, mut b, mut size) = (0.0, 0.0, 0.0);
    for (p, q) in from.iter().zip(to) {
        let (px, py) = (p[0] - m[0], p[1] - m[1]);
        let (qx, qy) = (q[0] - n[0], q[1] - n[1]);
        a += px * qx + py * qy;
        b += px * qy - py * qx;
        size += px * px + py * py;
    }
    if !(size.is_finite() && size > 1e-3) || a * a + b * b <= 0.0 {
        return None;
    }
    let (a, b) = (a / size, b / size);
    Some(Placing {
        a,
        b,
        c: n[0] - a * m[0] + b * m[1],
        d: n[1] - b * m[0] - a * m[1],
    })
}
