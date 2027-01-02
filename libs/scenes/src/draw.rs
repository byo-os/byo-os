//! Colors, and a sheet of pixels to draw on. Everything is in sRGB, from 0 to 1.

use std::sync::Mutex;

use tiny_skia::{
    BlendMode, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point,
    RadialGradient, Rect, Shader, SpreadMode, Stroke, Transform,
};
pub use tiny_skia::{LineCap, Path};

pub type Color = [f32; 3];

/// `0xrrggbb`
pub const fn hex(rgb: u32) -> Color {
    [
        ((rgb >> 16) & 0xff) as f32 / 255.0,
        ((rgb >> 8) & 0xff) as f32 / 255.0,
        (rgb & 0xff) as f32 / 255.0,
    ]
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

pub fn add(a: Color, b: Color, much: f32) -> Color {
    [0, 1, 2].map(|i| a[i] + b[i] * much)
}

pub fn scale(a: Color, by: f32) -> Color {
    a.map(|c| c * by)
}

/// The hue is from 0 to 1, as are the others.
pub fn hsv(hue: f32, saturation: f32, value: f32) -> Color {
    let part = |shift: f32| {
        let k = (shift + hue.rem_euclid(1.0) * 6.0) % 6.0;
        value - value * saturation * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [part(5.0), part(3.0), part(1.0)]
}

/// Between several colors, evenly spaced. `t` is from 0 to 1.
pub fn ramp(colors: &[Color], t: f32) -> Color {
    let Some(last) = colors.len().checked_sub(1).filter(|l| *l > 0) else {
        return colors.first().copied().unwrap_or([0.0; 3]);
    };
    let at = t.clamp(0.0, 1.0) * last as f32;
    let i = (at as usize).min(last - 1);
    mix(colors[i], colors[i + 1], at - i as f32)
}

pub fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn byte(c: f32) -> u8 {
    (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// How many threads draw at once
fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().min(8))
}

/// Gives each row of something to a function, on several threads.
pub fn rows<T: Send>(all: &mut [T], width: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    if width == 0 || all.is_empty() {
        return;
    }
    let count = all.len() / width;
    // Starting a thread takes longer than a small picture.
    let most = count.div_ceil(16).min(all.len().div_ceil(8000));
    let parts = threads().min(most).max(1);
    if parts == 1 {
        return all
            .chunks_exact_mut(width)
            .enumerate()
            .for_each(|(y, row)| f(y, row));
    }
    // Some rows take longer than others, so whoever is done gets the next few.
    const FEW: usize = 8;
    let left = Mutex::new(all.chunks_mut(FEW * width).enumerate());
    let next = || left.lock().ok()?.next();
    let work = || {
        while let Some((i, part)) = next() {
            let part = part.chunks_exact_mut(width).enumerate();
            part.for_each(|(y, row)| f(i * FEW + y, row));
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..parts {
            scope.spawn(work);
        }
        work();
    });
}

/// What something is filled with
#[derive(Clone)]
pub struct Ink<'a>(pub Paint<'a>);

fn stops(stops: &[(f32, Color, f32)]) -> Vec<GradientStop> {
    let stop =
        |(at, color, alpha): &(f32, Color, f32)| GradientStop::new(*at, skia(*color, *alpha));
    stops.iter().map(stop).collect()
}

fn skia(color: Color, alpha: f32) -> tiny_skia::Color {
    let [r, g, b] = color.map(|c| c.clamp(0.0, 1.0));
    tiny_skia::Color::from_rgba(r, g, b, alpha.clamp(0.0, 1.0)).unwrap_or(tiny_skia::Color::BLACK)
}

impl Ink<'_> {
    fn of(shader: Shader<'static>) -> Ink<'static> {
        Ink(Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        })
    }

    pub fn plain(color: Color, alpha: f32) -> Ink<'static> {
        Self::of(Shader::SolidColor(skia(color, alpha)))
    }

    /// From one point to another. Each stop is where it is from 0 to 1, a color, and how opaque that is.
    pub fn linear(from: (f32, f32), to: (f32, f32), all: &[(f32, Color, f32)]) -> Ink<'static> {
        let (a, b) = (Point::from_xy(from.0, from.1), Point::from_xy(to.0, to.1));
        let made = LinearGradient::new(a, b, stops(all), SpreadMode::Pad, Transform::identity());
        Self::of(made.unwrap_or(Shader::SolidColor(skia(all[0].1, all[0].2))))
    }

    /// From the middle to the rim
    pub fn radial(at: (f32, f32), radius: f32, all: &[(f32, Color, f32)]) -> Ink<'static> {
        let at = Point::from_xy(at.0, at.1);
        let radius = radius.max(0.01);
        let made = RadialGradient::new(
            at,
            0.0,
            at,
            radius,
            stops(all),
            SpreadMode::Pad,
            Transform::identity(),
        );
        Self::of(made.unwrap_or(Shader::SolidColor(skia(all[0].1, all[0].2))))
    }

    /// Like light: what is below only gets brighter.
    pub fn lit(mut self) -> Self {
        self.0.blend_mode = BlendMode::Plus;
        self
    }

    /// Every pixel is either drawn or not, as on old screens.
    pub fn sharp(mut self) -> Self {
        self.0.anti_alias = false;
        self
    }
}

pub struct Sheet {
    pub map: Pixmap,
}

impl Sheet {
    pub fn new(width: u32, height: u32) -> Self {
        let map = Pixmap::new(width.max(1), height.max(1)).expect("it has a size");
        let mut sheet = Self { map };
        sheet.clear([0.0; 3]);
        sheet
    }

    pub fn width(&self) -> f32 {
        self.map.width() as f32
    }

    pub fn height(&self) -> f32 {
        self.map.height() as f32
    }

    pub fn size(&self) -> (f32, f32) {
        (self.width(), self.height())
    }

    pub fn clear(&mut self, color: Color) {
        self.map.fill(skia(color, 1.0));
    }

    /// Calls a function for each pixel, with the middle of that. Steps in soft colors are hidden with noise.
    pub fn shade(&mut self, f: impl Fn(f32, f32) -> Color + Sync) {
        let width = self.map.width() as usize;
        rows(self.map.data_mut(), width * 4, |y, row| {
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let color = f(x as f32 + 0.5, y as f32 + 0.5);
                let noise = (crate::noise::at(x as i32, y as i32, 7) - 0.5) / 255.0;
                let [r, g, b] = color.map(|c| byte(c + noise));
                *pixel = [r, g, b, 255];
            }
        });
    }

    /// The same, but it gets the color that is there, and returns the new one.
    pub fn change(&mut self, f: impl Fn(f32, f32, Color) -> Color + Sync) {
        let width = self.map.width() as usize;
        rows(self.map.data_mut(), width * 4, |y, row| {
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let old = [0, 1, 2].map(|i| f32::from(pixel[i]) / 255.0);
                let [r, g, b] = f(x as f32 + 0.5, y as f32 + 0.5, old).map(byte);
                *pixel = [r, g, b, 255];
            }
        });
    }

    /// Everything gets a bit closer to a color, which is how trails fade away. `much` is from 0 to 255.
    pub fn fade(&mut self, much: u8) {
        let width = self.map.width() as usize;
        rows(self.map.data_mut(), width * 4, |_, row| {
            for pixel in row.as_chunks_mut::<4>().0 {
                for c in &mut pixel[..3] {
                    // With only a factor, dark ones would stay forever.
                    let less = (u16::from(*c) * u16::from(much)).div_ceil(255) as u8;
                    *c = c.saturating_sub(less);
                }
            }
        });
    }

    pub fn fill(&mut self, path: &Path, ink: &Ink) {
        let all = Transform::identity();
        self.map
            .fill_path(path, &ink.0, FillRule::Winding, all, None);
    }

    /// The same for something that is somewhere else, turned and larger.
    pub fn place(&mut self, path: &Path, ink: &Ink, to: Transform) {
        self.map
            .fill_path(path, &ink.0, FillRule::Winding, to, None);
    }

    pub fn stroke(&mut self, path: &Path, ink: &Ink, width: f32) {
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: tiny_skia::LineJoin::Round,
            ..Stroke::default()
        };
        let all = Transform::identity();
        self.map.stroke_path(path, &ink.0, &stroke, all, None);
    }

    pub fn circle(&mut self, x: f32, y: f32, radius: f32, ink: &Ink) {
        if let Some(path) = PathBuilder::from_circle(x, y, radius.max(0.05)) {
            self.fill(&path, ink);
        }
    }

    pub fn rect(&mut self, x: f32, y: f32, width: f32, height: f32, ink: &Ink) {
        if let Some(rect) = Rect::from_xywh(x, y, width.max(0.01), height.max(0.01)) {
            let all = Transform::identity();
            self.map.fill_rect(rect, &ink.0, all, None);
        }
    }

    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, ink: &Ink) {
        if let Some(path) = open(&[a, b]) {
            self.stroke(&path, ink, width);
        }
    }

    /// A light that gets weaker to all sides
    pub fn glow(&mut self, x: f32, y: f32, radius: f32, color: Color, much: f32) {
        let soft = [
            (0.0, color, much),
            (0.25, color, much * 0.45),
            (0.55, color, much * 0.12),
            (1.0, color, 0.0),
        ];
        let ink = Ink::radial((x, y), radius, &soft).lit();
        self.rect(x - radius, y - radius, radius * 2.0, radius * 2.0, &ink);
    }

    pub fn into_rgba(self) -> Vec<u8> {
        self.map.take()
    }
}

/// A line through points
pub fn open(points: &[(f32, f32)]) -> Option<Path> {
    let mut path = PathBuilder::new();
    let (first, rest) = points.split_first()?;
    path.move_to(first.0, first.1);
    rest.iter().for_each(|p| path.line_to(p.0, p.1));
    path.finish()
}

/// What is inside of points
pub fn polygon(points: &[(f32, f32)]) -> Option<Path> {
    let mut path = PathBuilder::new();
    let (first, rest) = points.split_first()?;
    path.move_to(first.0, first.1);
    rest.iter().for_each(|p| path.line_to(p.0, p.1));
    path.close();
    path.finish()
}

/// A soft curve through points, which can come back to where it began
pub fn curve(points: &[(f32, f32)], is_closed: bool) -> Option<Path> {
    let mut path = PathBuilder::new();
    let count = points.len();
    if count < 2 {
        return None;
    }
    let at = |i: isize| match is_closed {
        true => points[i.rem_euclid(count as isize) as usize],
        false => points[i.clamp(0, count as isize - 1) as usize],
    };
    path.move_to(points[0].0, points[0].1);
    let last = if is_closed { count } else { count - 1 } as isize;
    for i in 0..last {
        let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        path.cubic_to(
            b.0 + (c.0 - a.0) / 6.0,
            b.1 + (c.1 - a.1) / 6.0,
            c.0 - (d.0 - b.0) / 6.0,
            c.1 - (d.1 - b.1) / 6.0,
            c.0,
            c.1,
        );
    }
    if is_closed {
        path.close();
    }
    path.finish()
}

/// Everything below a soft curve that goes from left to right
pub fn below(points: &[(f32, f32)], bottom: f32) -> Option<Path> {
    let line = curve(points, false)?;
    let mut path = PathBuilder::new();
    let (first, last) = (points.first()?, points.last()?);
    path.move_to(first.0, bottom);
    path.line_to(first.0, first.1);
    for part in line.segments() {
        if let tiny_skia::PathSegment::CubicTo(a, b, c) = part {
            path.cubic_to(a.x, a.y, b.x, b.y, c.x, c.y);
        }
    }
    path.line_to(last.0, bottom);
    path.close();
    path.finish()
}

/// A rectangle with round corners
pub fn rounded(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Option<Path> {
    let r = radius.min(width / 2.0).min(height / 2.0).max(0.0);
    let c = r * 0.5523;
    let (right, bottom) = (x + width, y + height);
    let mut path = PathBuilder::new();
    path.move_to(x + r, y);
    path.line_to(right - r, y);
    path.cubic_to(right - r + c, y, right, y + r - c, right, y + r);
    path.line_to(right, bottom - r);
    path.cubic_to(
        right,
        bottom - r + c,
        right - r + c,
        bottom,
        right - r,
        bottom,
    );
    path.line_to(x + r, bottom);
    path.cubic_to(x + r - c, bottom, x, bottom - r + c, x, bottom - r);
    path.line_to(x, y + r);
    path.cubic_to(x, y + r - c, x + r - c, y, x + r, y);
    path.close();
    path.finish()
}

/// Something that is moved, turned (in radians) and made larger
pub fn put(x: f32, y: f32, turn: f32, scale: f32) -> Transform {
    let (sin, cos) = turn.sin_cos();
    Transform::from_row(cos * scale, sin * scale, -sin * scale, cos * scale, x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        assert_eq!(hex(0xff8000).map(byte), [255, 128, 0]);
        assert_eq!(hsv(0.0, 1.0, 1.0), [1.0, 0.0, 0.0]);
        assert_eq!(hsv(1.0 / 3.0, 1.0, 1.0).map(byte), [0, 255, 0]);
        let all = [[0.0; 3], [1.0; 3], [0.0; 3]];
        assert_eq!(ramp(&all, 0.5), [1.0; 3]);
        assert_eq!(ramp(&all, 2.0), [0.0; 3]);
        assert_eq!(ramp(&all[..1], 0.3), [0.0; 3]);
    }

    #[test]
    fn all_rows_are_there() {
        let mut all = vec![0; 7 * 333];
        rows(&mut all, 7, |y, row| row.fill(y));
        assert!(all.chunks(7).enumerate().all(|(y, row)| row == [y; 7]));
    }

    #[test]
    fn trails_go_away_completely() {
        let mut sheet = Sheet::new(2, 1);
        sheet.clear([1.0, 0.1, 0.0]);
        (0..400).for_each(|_| sheet.fade(6));
        assert_eq!(sheet.map.data(), [0, 0, 0, 255, 0, 0, 0, 255]);
    }
}
