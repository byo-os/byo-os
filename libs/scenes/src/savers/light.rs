//! Light that is added up in numbers without an end, so many weak points can make a bright one

use crate::draw::{Color, Sheet, rows};

pub struct Light {
    width: usize,
    all: Vec<[f32; 3]>,
}

impl Light {
    pub fn new((width, height): (u32, u32)) -> Self {
        let width = width.max(1) as usize;
        Self {
            width,
            all: vec![[0.0; 3]; width * height.max(1) as usize],
        }
    }

    pub fn fade(&mut self, keep: f32) {
        rows(&mut self.all, self.width, |_, row| {
            row.iter_mut().for_each(|p| *p = p.map(|c| c * keep));
        });
    }

    /// A point between pixels, which is part of four of them
    pub fn dot(&mut self, x: f32, y: f32, color: Color) {
        let (x, y) = (x - 0.5, y - 0.5);
        let height = self.all.len() / self.width;
        if !(x >= 0.0 && y >= 0.0 && x < self.width as f32 - 1.0 && y < height as f32 - 1.0) {
            return;
        }
        let (ix, iy) = (x as usize, y as usize);
        let (fx, fy) = (x - ix as f32, y - iy as f32);
        for (dx, dy, much) in [
            (0, 0, (1.0 - fx) * (1.0 - fy)),
            (1, 0, fx * (1.0 - fy)),
            (0, 1, (1.0 - fx) * fy),
            (1, 1, fx * fy),
        ] {
            let pixel = &mut self.all[(iy + dy) * self.width + ix + dx];
            *pixel = [0, 1, 2].map(|i| pixel[i] + color[i] * much);
        }
    }

    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), color: Color) {
        let long = (b.0 - a.0).hypot(b.1 - a.1);
        if !long.is_finite() || long > 4.0 * self.width as f32 + 9000.0 {
            return;
        }
        let steps = (long / 0.8).ceil().max(1.0);
        for i in 0..steps as usize {
            let t = i as f32 / steps;
            self.dot(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, color);
        }
    }

    /// A soft spot
    pub fn spot(&mut self, x: f32, y: f32, radius: f32, color: Color) {
        let height = (self.all.len() / self.width) as f32;
        let radius = radius.max(0.7);
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        let side = |from: f32, max: f32| from.clamp(0.0, max) as usize;
        let (left, right) = (
            side(x - radius, self.width as f32),
            side(x + radius + 1.0, self.width as f32),
        );
        for py in side(y - radius, height)..side(y + radius + 1.0, height) {
            for px in left..right {
                let (dx, dy) = (
                    (px as f32 + 0.5 - x) / radius,
                    (py as f32 + 0.5 - y) / radius,
                );
                let much = (1.0 - dx * dx - dy * dy).max(0.0);
                let much = much * much * much;
                let pixel = &mut self.all[py * self.width + px];
                *pixel = [0, 1, 2].map(|i| pixel[i] + color[i] * much);
            }
        }
    }

    pub fn at(&self, x: f32, y: f32) -> Color {
        let i = y.max(0.0) as usize * self.width + (x.max(0.0) as usize).min(self.width - 1);
        self.all.get(i).copied().unwrap_or_default()
    }

    /// What is very bright gets white, as in a photo.
    pub fn seen(color: Color) -> Color {
        let white = (color[0] + color[1] + color[2]) / 3.0;
        let more = (white - 1.0).max(0.0) * 0.5;
        color.map(|c| 1.0 - (-(c + more)).exp())
    }

    pub fn onto(&self, sheet: &mut Sheet) {
        sheet.shade(|x, y| Self::seen(self.at(x, y)));
    }
}
