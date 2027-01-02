//! What can be drawn, each as a function of where a pixel is. The mathematics are those of the shaders of Bevy, so that
//! edges, corners and shadows look the same.
//!
//! Most of such shapes is the same over long distances. Each says where, so that only its corners and edges cost anything.

use std::ops::Range;
use std::sync::{Arc, OnceLock};

use glam::{Vec2, Vec2Swizzles, Vec3, Vec4, vec2};

use crate::color::{from_srgb, to_srgb};
use crate::pixmap::Pixmap;

/// A function from a place to a color
pub(crate) trait Shade {
    /// The color at a place, from the upper left corner of the node, as light that is multiplied by its alpha
    fn at(&self, p: Vec2) -> Vec4;

    /// From where to where it is the same along a row
    fn same_along(&self, _y: f32) -> Range<f32> {
        0.0..0.0
    }

    /// Between which rows it is the same in all of them
    fn same_down(&self) -> Range<f32> {
        0.0..0.0
    }
}

pub(crate) fn multiplied(color: Vec4) -> Vec4 {
    let alpha = color.w.clamp(0.0, 1.0);
    (color.truncate() * alpha).extend(alpha)
}

pub(crate) fn smoothstep(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The radii of round corners: top left, top right, bottom right, bottom left
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corners(pub [Vec2; 4]);

impl Corners {
    pub fn all(radius: f32) -> Self {
        Self([Vec2::splat(radius); 4])
    }

    pub fn is_zero(&self) -> bool {
        self.0.iter().all(|r| r.min_element() <= 0.0)
    }

    fn most(&self) -> Vec2 {
        self.0.iter().fold(Vec2::ZERO, |a, b| a.max(*b))
    }

    #[inline(always)]
    fn of(&self, from_middle: Vec2) -> Vec2 {
        match (from_middle.y > 0.0, from_middle.x > 0.0) {
            (false, false) => self.0[0],
            (false, true) => self.0[1],
            (true, true) => self.0[2],
            (true, false) => self.0[3],
        }
    }
}

/// A box with round corners
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RoundBox {
    pub min: Vec2,
    pub max: Vec2,
    pub corners: Corners,
}

impl From<(Vec2, Vec2)> for RoundBox {
    /// A box without round corners
    fn from((min, max): (Vec2, Vec2)) -> Self {
        Self {
            min,
            max,
            corners: Corners::default(),
        }
    }
}

impl RoundBox {
    pub fn new(size: Vec2, corners: Corners) -> Self {
        Self {
            min: Vec2::ZERO,
            max: size,
            corners,
        }
    }

    pub fn size(&self) -> Vec2 {
        self.max - self.min
    }

    /// How far it is to the edge of a cross in this box, whose arms are as wide as a part of it, by how far it is to a box
    /// with its middle at 0. `at` is from the middle, too.
    pub(crate) fn distance_to_cross(
        half: Vec2,
        at: Vec2,
        part: f32,
        to_box: impl Fn(Vec2, Vec2) -> f32,
    ) -> f32 {
        let arm = half * part;
        let inner = arm - at.abs();
        if inner.min_element() > 0.0 {
            return -inner.length();
        }
        to_box(at, vec2(half.x, arm.y)).min(to_box(at, vec2(arm.x, half.y)))
    }

    /// What is inside of a border: left, top, right, bottom
    pub fn inset(&self, border: Vec4) -> Self {
        let (min, max) = (
            self.min + vec2(border.x, border.y),
            self.max - vec2(border.z, border.w),
        );
        let half = ((max - min) * 0.5).max(Vec2::ZERO);
        let c = self.corners.0;
        let less = |radius: Vec2, x: f32, y: f32| {
            let radius = (radius - vec2(x, y)).clamp(Vec2::ZERO, half);
            if radius.min_element() > 0.0 {
                radius
            } else {
                Vec2::ZERO
            }
        };
        Self {
            min,
            max,
            corners: Corners([
                less(c[0], border.x, border.y),
                less(c[1], border.z, border.y),
                less(c[2], border.z, border.w),
                less(c[3], border.x, border.w),
            ]),
        }
    }

    /// How far it is to the edge. That is less than 0 inside.
    #[inline(always)]
    pub fn distance(&self, p: Vec2) -> f32 {
        let half = (self.max - self.min) * 0.5;
        let at = p - (self.min + half);
        let to_corner = at.abs() - half;
        let radius = self.corners.of(at);
        let straight = to_corner.max_element();
        if radius.min_element() <= 0.0 {
            return straight;
        }
        let q = to_corner + radius;
        if q.x <= 0.0 || q.y <= 0.0 {
            return straight;
        }
        // Taubin's approximation of the distance to an ellipse
        let scaled = q / (radius * radius);
        let g = q.dot(scaled) - 1.0;
        g / (2.0 * scaled).length().max(1e-9)
    }

    /// Whether the edge that is the closest to a point is rather flat there than steep
    fn is_flat(&self, p: Vec2) -> bool {
        let to_edge = (p - self.min).min(self.max - p);
        let radius = self.corners.of(p - (self.min + self.max) * 0.5);
        let q = radius - to_edge;
        if radius.min_element() <= 0.0 || q.min_element() <= 0.0 {
            return to_edge.y <= to_edge.x;
        }
        // Where it is as steep as it is flat, both are equal.
        let line = (radius - 0.5).max(Vec2::splat(1e-3));
        let slope = q / (line * line);
        slope.y >= slope.x - 1e-5
    }

    /// How many pixels a point is from the edge, going straight up, down or sideways, whichever gets there first. That is less
    /// than 0 outside.
    ///
    /// Without smooth edges, a round line is as thin as it can be if each column has exactly one pixel of it where it is rather
    /// flat, and each row where it is steep, as with the circles of Bresenham. So these have to be counted in that direction,
    /// and not towards the middle: then, there would be two next to each other at many steps.
    pub(crate) fn steps_in(&self, p: Vec2) -> f32 {
        let to_edge = (p - self.min).min(self.max - p);
        let straight = to_edge.min_element();
        let radius = self.corners.of(p - (self.min + self.max) * 0.5);
        let q = radius - to_edge;
        if straight < 0.0 || radius.min_element() <= 0.0 || q.min_element() <= 0.0 {
            return straight;
        }
        // The line goes through the middle of its pixels. Corners may be ellipses, which are circles if they are stretched.
        let line = (radius - 0.5).max(Vec2::splat(1e-3));
        let (along, across, a, b) = match self.is_flat(p) {
            true => (q.x, q.y, line.x, line.y),
            false => (q.y, q.x, line.y, line.x),
        };
        let part = along / a;
        if part > 1.0 {
            return -1.0;
        }
        let depth = |part: f32| b * (1.0 - part * part).sqrt() + 0.5 - across;
        let own = depth(part);
        // Where both directions meet, the line can go on right above and right beside this pixel, which would be one too many.
        let is_between = (q.x - q.y).abs() < 0.01 && depth((along - 1.0) / a) < 1.0;
        match is_between && own >= 0.0 {
            true => own - 1.0,
            false => own,
        }
    }

    /// How much of a pixel is in it
    #[inline(always)]
    pub fn coverage(&self, p: Vec2) -> f32 {
        (0.5 - self.distance(p)).clamp(0.0, 1.0)
    }

    /// The part of a row in which only how far the top and the bottom are matters
    fn same_along(&self, y: f32) -> Range<f32> {
        let c = &self.corners.0;
        let side = |top: Vec2, bottom: Vec2| {
            let top = if y < self.min.y + top.y { top.x } else { 0.0 };
            let bottom = if y > self.max.y - bottom.y {
                bottom.x
            } else {
                0.0
            };
            top.max(bottom)
        };
        // At the edge, a pixel is closer to the side than to the top.
        let edge = (y - self.min.y).min(self.max.y - y).clamp(0.5, 1.0);
        let left = self.min.x + side(c[0], c[3]).max(edge);
        let right = self.max.x - side(c[1], c[2]).max(edge);
        left..right
    }

    fn same_down(&self) -> Range<f32> {
        let c = &self.corners.0;
        let top = c[0].y.max(c[1].y).max(1.0);
        let bottom = c[2].y.max(c[3].y).max(1.0);
        self.min.y + top..self.max.y - bottom
    }

    /// Rectangles that are completely in it, as `min` and `max`
    pub fn inside(&self) -> impl Iterator<Item = (Vec2, Vec2)> + use<> {
        let c = self.corners.0;
        let (top, bottom) = (c[0].y.max(c[1].y), c[2].y.max(c[3].y));
        let (left, right) = (c[0].x.max(c[3].x), c[1].x.max(c[2].x));
        let (min, max) = (self.min, self.max);
        let is_round = !self.corners.is_zero();
        // All of a corner that is in it, too: a square in a quarter of a circle
        const IN: f32 = 0.293;
        let all = [
            Some((min + vec2(0.0, top), max - vec2(0.0, bottom))),
            is_round.then_some((min + vec2(left, 0.0), max - vec2(right, 0.0))),
            is_round.then_some((
                min + vec2(left, top) * IN + 0.5,
                max - vec2(right, bottom) * IN - 0.5,
            )),
        ];
        let all = all.into_iter().flatten();
        all.filter(|(a, b)| a.x < b.x && a.y < b.y)
    }
}

/// A box of one color
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fill {
    pub shape: RoundBox,
    /// As light, not multiplied
    pub color: Vec4,
    /// Everything but the shape
    pub is_inverted: bool,
}

impl Shade for Fill {
    #[inline(always)]
    fn at(&self, p: Vec2) -> Vec4 {
        let distance = self.shape.distance(p);
        let distance = if self.is_inverted {
            -distance
        } else {
            distance
        };
        multiplied(self.color) * (0.5 - distance).clamp(0.0, 1.0)
    }

    fn same_along(&self, y: f32) -> Range<f32> {
        self.shape.same_along(y)
    }

    fn same_down(&self) -> Range<f32> {
        self.shape.same_down()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Border {
    pub shape: RoundBox,
    /// Left, top, right, bottom
    pub widths: Vec4,
    /// In the same order
    pub colors: [Vec4; 4],
}

impl Border {
    fn color(&self, p: Vec2) -> Vec4 {
        if self.colors.iter().all(|c| *c == self.colors[0]) {
            return self.colors[0];
        }
        let p = (p - self.shape.min).clamp(Vec2::splat(1e-4), self.shape.size());
        let far = self.shape.size() - p;
        let part = |distance: f32, width: f32| match width > 0.0 {
            true => distance / width,
            false => f32::INFINITY,
        };
        let sides = [
            part(p.x, self.widths.x),
            part(p.y, self.widths.y),
            part(far.x, self.widths.z),
            part(far.y, self.widths.w),
        ];
        let mut nearest = 0;
        for i in 1..4 {
            if sides[i] < sides[nearest] {
                nearest = i;
            }
        }
        self.colors[nearest]
    }
}

impl Shade for Border {
    fn at(&self, p: Vec2) -> Vec4 {
        let outer = self.shape.distance(p);
        let inner = self.shape.inset(self.widths).distance(p);
        let share = match outer < inner {
            true => (0.5 - outer.max(-inner)).clamp(0.0, 1.0),
            false => 0.0,
        };
        if share <= 0.0 {
            return Vec4::ZERO;
        }
        multiplied(self.color(p)) * share
    }

    fn same_along(&self, y: f32) -> Range<f32> {
        let outer = self.shape.same_along(y);
        let inner = self.shape.inset(self.widths).same_along(y);
        // Where two sides of different colors meet, there is a diagonal.
        let is_mixed = self.colors.iter().any(|c| *c != self.colors[0]);
        let y = y - self.shape.min.y;
        let is_edge = y < self.widths.y + 1.0 || y > self.shape.size().y - self.widths.w - 1.0;
        let more = if is_mixed && is_edge {
            self.widths.x.max(self.widths.z)
        } else {
            0.0
        };
        outer.start.max(inner.start) + more..outer.end.min(inner.end) - more
    }

    fn same_down(&self) -> Range<f32> {
        let outer = self.shape.same_down();
        let inner = self.shape.inset(self.widths).same_down();
        let more = self.widths.y.max(self.widths.w);
        outer.start.max(inner.start) + more..outer.end.min(inner.end) - more
    }
}

/// How many rows of a shadow are added up, as in Bevy
const SAMPLES: usize = 4;

/// The blurred shadow of a box
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub shape: RoundBox,
    /// Standard deviation
    pub blur: f32,
    pub color: Vec4,
}

fn erf(v: f32) -> f32 {
    let a = v.abs();
    let r = 1.0 + (0.278_393 + (0.230_389 + 0.078_108 * (a * a)) * a) * a;
    let r = r * r;
    let s = if v == 0.0 { 0.0 } else { v.signum() };
    s - s / (r * r)
}

impl Shadow {
    /// How far it reaches beyond its shape
    pub fn reach(&self) -> f32 {
        3.0 * self.blur
    }

    fn amount(&self, p: Vec2) -> f32 {
        let blur = self.blur.max(0.01);
        let half = self.shape.size() * 0.5;
        let p = p - (self.shape.min + half);
        let (low, high) = (p.y - half.y, p.y + half.y);
        let start = (-3.0 * blur).clamp(low, high);
        let end = (3.0 * blur).clamp(low, high);
        let step = (end - start) / SAMPLES as f32;
        let radius = self.shape.corners.of(p);
        let peak = 1.0 / ((2.0 * std::f32::consts::PI).sqrt() * blur);
        let mut y = start + step * 0.5;
        let mut sum = 0.0;
        for _ in 0..SAMPLES {
            let mut c = half.x;
            if radius.min_element() > 0.0 {
                let d = (half.y - radius.y - (p.y - y).abs()).min(0.0) / radius.y;
                c += radius.x * ((1.0 - d * d).max(0.0).sqrt() - 1.0);
            }
            let scale = std::f32::consts::FRAC_1_SQRT_2 / blur;
            let row = 0.5 * (erf((p.x + c) * scale) - erf((p.x - c) * scale));
            sum += row * (-(y * y) / (2.0 * blur * blur)).exp() * peak * step;
            y += step;
        }
        sum
    }
}

impl Shade for Shadow {
    fn at(&self, p: Vec2) -> Vec4 {
        multiplied(self.color) * self.amount(p).clamp(0.0, 1.0)
    }

    fn same_along(&self, _: f32) -> Range<f32> {
        // Beyond this, a side doesn't change anything that one could see.
        let edge = self.shape.corners.most().x + self.reach();
        self.shape.min.x + edge..self.shape.max.x - edge
    }

    fn same_down(&self) -> Range<f32> {
        let edge = self.shape.corners.most().y + self.reach();
        self.shape.min.y + edge..self.shape.max.y - edge
    }
}

/// In which colors those between two are
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mix {
    /// As light
    Linear,
    Srgb,
    #[default]
    Oklab,
}

/// Colors along a line
#[derive(Debug)]
pub struct Ramp {
    /// Where each color is, in pixels from where the line begins. They only go up.
    stops: Vec<(f32, Vec4)>,
    mix: Mix,
    repeats: bool,
    table: OnceLock<Vec<Vec4>>,
}

impl PartialEq for Ramp {
    fn eq(&self, other: &Self) -> bool {
        (self.mix, self.repeats) == (other.mix, other.repeats) && self.stops == other.stops
    }
}

impl Ramp {
    /// Colors are light, and not multiplied.
    pub fn new(stops: Vec<(f32, Vec4)>, mix: Mix) -> Self {
        Self {
            stops,
            mix,
            repeats: false,
            table: OnceLock::new(),
        }
    }

    fn ends(&self) -> (f32, f32) {
        let first = self.stops.first().map_or(0.0, |s| s.0);
        let last = self.stops.last().map_or(0.0, |s| s.0);
        (first, last)
    }

    fn mixed(&self, at: f32) -> Vec4 {
        let Some(next) = self.stops.iter().position(|s| s.0 > at) else {
            return self.stops.last().map_or(Vec4::ZERO, |s| s.1);
        };
        let Some(before) = next.checked_sub(1) else {
            return self.stops[0].1;
        };
        let ((from, a), (to, b)) = (self.stops[before], self.stops[next]);
        let part = (at - from) / (to - from).max(1e-6);
        let between = |f: fn(Vec3) -> Vec3, back: fn(Vec3) -> Vec3| {
            let color = f(a.truncate()).lerp(f(b.truncate()), part);
            back(color).max(Vec3::ZERO)
        };
        let color = match self.mix {
            Mix::Linear => a.truncate().lerp(b.truncate(), part),
            Mix::Srgb => between(|c| c.map(to_srgb), |c| c.map(from_srgb)),
            Mix::Oklab => between(oklab, from_oklab),
        };
        color.extend(a.w + (b.w - a.w) * part)
    }

    /// The color at a place, multiplied by its alpha
    fn at(&self, place: f32) -> Vec4 {
        let (first, last) = self.ends();
        let length = last - first;
        let table = self.table.get_or_init(|| {
            // Two for each pixel, so that one can't see steps, or where a hard edge is off
            let count = ((length * 2.0) as usize).clamp(64, 4096);
            let place = |i: usize| first + length * (i as f32 + 0.5) / count as f32;
            (0..count)
                .map(|i| multiplied(self.mixed(place(i))))
                .collect()
        });
        if length <= 0.0 {
            let end = if place < first {
                self.stops.first()
            } else {
                self.stops.last()
            };
            return end.map_or(Vec4::ZERO, |s| multiplied(s.1));
        }
        let part = (place - first) / length;
        let index = (part * table.len() as f32) as usize;
        match part <= 0.0 {
            true => multiplied(self.stops[0].1),
            false if index >= table.len() => {
                multiplied(self.stops.last().map_or(Vec4::ZERO, |s| s.1))
            }
            false => table[index],
        }
    }

    /// The color halfway, not multiplied
    pub fn middle(&self) -> Option<Vec4> {
        let (first, last) = self.ends();
        (!self.stops.is_empty()).then(|| self.mixed((first + last) / 2.0))
    }

    pub fn is_opaque(&self) -> bool {
        self.stops.iter().all(|s| s.1.w >= 1.0)
    }
}

fn oklab(c: Vec3) -> Vec3 {
    let l = (0.412_221_46 * c.x + 0.536_332_55 * c.y + 0.051_445_995 * c.z).cbrt();
    let m = (0.211_903_5 * c.x + 0.680_699_5 * c.y + 0.107_396_96 * c.z).cbrt();
    let s = (0.088_302_46 * c.x + 0.281_718_85 * c.y + 0.629_978_7 * c.z).cbrt();
    Vec3::new(
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    )
}

fn from_oklab(c: Vec3) -> Vec3 {
    let l = c.x + 0.396_337_78 * c.y + 0.215_803_76 * c.z;
    let m = c.x - 0.105_561_346 * c.y - 0.063_854_17 * c.z;
    let s = c.x - 0.089_484_18 * c.y - 1.291_485_5 * c.z;
    let (l, m, s) = (l * l * l, m * m * m, s * s * s);
    Vec3::new(
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    )
}

/// Where the colors of a gradient go, from the upper left corner of the node
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Linear {
        start: Vec2,
        direction: Vec2,
    },
    /// The ramp goes along the horizontal radius.
    Radial {
        center: Vec2,
        radius: Vec2,
    },
    /// The ramp is a turn, clockwise from this angle, which begins at the top.
    Conic {
        center: Vec2,
        start: f32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    pub shape: RoundBox,
    pub way: Way,
    pub ramp: Arc<Ramp>,
}

impl Gradient {
    fn place(&self, p: Vec2) -> f32 {
        use std::f32::consts::TAU;
        match self.way {
            Way::Linear { start, direction } => (p - start).dot(direction),
            Way::Radial { center, radius } => {
                let ratio = radius.x / radius.y.max(1e-6);
                ((p - center) * vec2(1.0, ratio)).length()
            }
            Way::Conic { center, start } => {
                let d = p - center;
                (d.x.atan2(-d.y) - start).rem_euclid(TAU)
            }
        }
    }

    fn is_along(&self, axis: Vec2) -> bool {
        matches!(self.way, Way::Linear { direction, .. } if direction.dot(axis).abs() < 1e-5)
    }
}

impl Shade for Gradient {
    #[inline(always)]
    fn at(&self, p: Vec2) -> Vec4 {
        let share = self.shape.coverage(p);
        if share <= 0.0 {
            return Vec4::ZERO;
        }
        self.ramp.at(self.place(p)) * share
    }

    fn same_along(&self, y: f32) -> Range<f32> {
        match self.is_along(Vec2::X) {
            true => self.shape.same_along(y),
            false => 0.0..0.0,
        }
    }

    fn same_down(&self) -> Range<f32> {
        match self.is_along(Vec2::Y) {
            true => self.shape.same_down(),
            false => 0.0..0.0,
        }
    }
}

/// A picture, or a part of one
#[derive(Clone, Debug)]
pub struct Picture {
    /// The node, whose round corners it has, too
    pub shape: RoundBox,
    /// Its colors aren't multiplied by alpha.
    pub image: Arc<Pixmap>,
    /// Where it is drawn, as `min` and `max`
    pub to: (Vec2, Vec2),
    /// Which of its pixels, in the same way. If they are the wrong way around, so is the picture.
    pub from: (Vec2, Vec2),
    /// All is multiplied with it, as light.
    pub tint: Vec4,
    /// Pixels stay squares if it is larger.
    pub is_sharp: bool,
    pub is_opaque: bool,
}

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.image, &other.image)
            && (self.shape, self.to, self.from, self.tint)
                == (other.shape, other.to, other.from, other.tint)
            && self.is_sharp == other.is_sharp
    }
}

impl Picture {
    /// How many of its pixels one of the node is
    pub(crate) fn pace(&self) -> Vec2 {
        (self.from.1 - self.from.0) / (self.to.1 - self.to.0).max(Vec2::splat(1e-6))
    }

    pub(crate) fn source(&self, p: Vec2) -> Vec2 {
        self.from.0 + (p - self.to.0) * self.pace()
    }
}

/// The pixel at a place. Beyond the edge, it is the last one.
#[inline(always)]
pub(crate) fn nearest(image: &Pixmap, at: Vec2) -> u32 {
    let size = image.size();
    let x = (at.x.max(0.0) as u32).min(size.x.saturating_sub(1));
    let y = (at.y.max(0.0) as u32).min(size.y.saturating_sub(1));
    let index = y as usize * size.x as usize + x as usize;
    image.pixels.get(index).copied().unwrap_or(0)
}

/// What is between the four pixels around a place, as GPUs do it
#[inline(always)]
pub(crate) fn bilinear(image: &Pixmap, at: Vec2) -> Vec4 {
    let light = crate::color::Light::get();
    let at = at - 0.5;
    let floor = at.floor();
    let part = at - floor;
    let pixel = |x: f32, y: f32| light.decode(nearest(image, floor + vec2(x, y) + 0.5));
    if part.abs_diff_eq(Vec2::ZERO, 0.004) {
        return pixel(0.0, 0.0);
    }
    let top = pixel(0.0, 0.0).lerp(pixel(1.0, 0.0), part.x);
    let bottom = pixel(0.0, 1.0).lerp(pixel(1.0, 1.0), part.x);
    top.lerp(bottom, part.y)
}

impl Shade for Picture {
    #[inline(always)]
    fn at(&self, p: Vec2) -> Vec4 {
        let is_in = p.cmpge(self.to.0).all() && p.cmplt(self.to.1).all();
        if !is_in {
            return Vec4::ZERO;
        }
        let at = self.source(p);
        let pace = self.pace().abs();
        let color = if self.is_sharp {
            crate::color::decode(nearest(&self.image, at))
        } else if pace.max_element() > 1.5 {
            // Several pixels become one, which would flicker if some were left out.
            let count = pace.ceil().clamp(Vec2::ONE, Vec2::splat(8.0));
            let mut sum = Vec4::ZERO;
            for y in 0..count.y as u32 {
                for x in 0..count.x as u32 {
                    let offset = (vec2(x as f32, y as f32) + 0.5) / count - 0.5;
                    let color = bilinear(&self.image, at + offset * pace);
                    sum += multiplied(color);
                }
            }
            let mean = sum / (count.x * count.y);
            (mean.truncate() / mean.w.max(1e-6)).extend(mean.w)
        } else {
            bilinear(&self.image, at)
        };
        let share = match self.shape.corners.is_zero() {
            true => 1.0,
            false => self.shape.coverage(p),
        };
        multiplied(color * self.tint) * share
    }
}

/// A box or a border in which each pixel has either all of its color or nothing
pub(crate) struct Hard<'a, S>(pub &'a S);

impl Shade for Hard<'_, Fill> {
    fn at(&self, p: Vec2) -> Vec4 {
        let is_in = self.0.shape.steps_in(p) >= 0.0;
        match is_in != self.0.is_inverted {
            true => multiplied(self.0.color),
            false => Vec4::ZERO,
        }
    }

    fn same_along(&self, y: f32) -> Range<f32> {
        self.0.same_along(y)
    }

    fn same_down(&self) -> Range<f32> {
        self.0.same_down()
    }
}

impl Shade for Hard<'_, Border> {
    fn at(&self, p: Vec2) -> Vec4 {
        let widths = self.0.widths;
        let depth = self.0.shape.steps_in(p);
        let is_line = depth >= 0.0
            && match widths.min_element() == widths.max_element() {
                true => depth < widths.x,
                false => self.0.shape.inset(widths).steps_in(p) < 0.0,
            };
        match is_line {
            true => multiplied(self.0.color(p)),
            false => Vec4::ZERO,
        }
    }

    fn same_along(&self, y: f32) -> Range<f32> {
        self.0.same_along(y)
    }

    fn same_down(&self) -> Range<f32> {
        self.0.same_down()
    }
}

/// The pixels of a thin line around a box, counted once around it, clockwise from the upper left. Each column has one where the
/// line is flat, and each row where it is steep, see [`RoundBox::steps_in`], so a side is only a range of these.
pub(crate) struct Around {
    shape: RoundBox,
    /// The middle of the first pixel
    first: Vec2,
    /// Columns at the top, rows at the right, columns at the bottom, and rows at the left
    sides: [Range<i32>; 4],
    pub count: i32,
}

impl Around {
    /// `place` is how far the box is from whole pixels.
    pub fn new(shape: RoundBox, place: Vec2) -> Self {
        let phase = (Vec2::splat(0.5) - place - shape.min).rem_euclid(Vec2::ONE);
        // Right at an edge, it is the next one.
        let phase = Vec2::select(phase.cmplt(Vec2::splat(1e-3)), phase + 1.0, phase);
        let mut new = Self {
            shape,
            first: shape.min + phase,
            sides: [0..0, 0..0, 0..0, 0..0],
            count: 0,
        };
        let size = (shape.size() - phase).ceil().max(Vec2::ZERO).as_ivec2();
        for side in 0..4 {
            let all = if side % 2 == 0 { size.x } else { size.y };
            let start = (0..all).find(|i| new.has(side, *i));
            let end = (0..all).rev().find(|i| new.has(side, *i));
            new.sides[side] = start.zip(end).map_or(0..0, |(a, b)| a..b + 1);
        }
        new.count = new.sides.iter().map(|s| s.end - s.start).sum();
        new
    }

    /// The side that a point belongs to
    fn side(&self, p: Vec2) -> usize {
        let (from_start, from_end) = (p - self.shape.min, self.shape.max - p);
        match (self.shape.is_flat(p), from_start.cmple(from_end)) {
            (true, near) if near.y => 0,
            (true, _) => 2,
            (false, near) if near.x => 3,
            (false, _) => 1,
        }
    }

    /// Whether the line has a pixel of this side in a column or row
    fn has(&self, side: usize, i: i32) -> bool {
        let is_row = side % 2 == 1;
        let turned = |v: Vec2| if is_row { v.yx() } else { v };
        let (min, max) = (turned(self.shape.min), turned(self.shape.max));
        let first = turned(self.first);
        let along = first.x + i as f32;
        let is_end = side == 1 || side == 2;
        // About where it is, if it isn't straight there
        let edge = turned(vec2(
            if is_end {
                self.shape.max.x
            } else {
                self.shape.min.x
            },
            if is_end {
                self.shape.max.y
            } else {
                self.shape.min.y
            },
        ));
        let corner = turned(vec2(along, edge.y));
        let radius = turned(
            self.shape
                .corners
                .of(corner - (self.shape.min + self.shape.max) * 0.5),
        );
        let q = radius.x - (along - min.x).min(max.x - along);
        let depth = match q > 0.0 && radius.min_element() > 0.0 {
            true => {
                let line = (radius - 0.5).max(Vec2::splat(1e-3));
                radius.y - 0.5 - line.y * (1.0 - (q / line.x).powi(2)).max(0.0).sqrt()
            }
            false => 0.0,
        };
        let across = if is_end { max.y - depth } else { min.y + depth };
        let near = (across - first.y).round();
        (-1..=1).any(|by| {
            let p = turned(vec2(along, first.y + near + by as f32));
            (0.0..1.0).contains(&self.shape.steps_in(p)) && self.side(p) == side
        })
    }

    /// Which one it is at a point. Lines that are thicker have the same ones side by side.
    pub fn index(&self, p: Vec2) -> i32 {
        let side = self.side(p);
        let at = (p - self.first).round().as_ivec2();
        let range = &self.sides[side];
        let at = if side % 2 == 0 { at.x } else { at.y };
        let at = at.clamp(range.start, (range.end - 1).max(range.start));
        let before: i32 = self.sides[..side].iter().map(|s| s.end - s.start).sum();
        before
            + match side < 2 {
                true => at - range.start,
                false => range.end - 1 - at,
            }
    }
}

/// A letter
#[derive(Clone, Debug, PartialEq)]
pub enum Mask {
    /// How much of each pixel it covers
    Alpha { width: u32, alpha: Vec<u8> },
    /// The same for red, green and blue, as their strips of a pixel are at different places. `width` is in whole pixels.
    Thirds { width: u32, parts: Vec<u8> },
    /// It has colors itself, such as an emoji. They are multiplied by alpha.
    Color(Pixmap),
}

impl Mask {
    pub fn size(&self) -> Vec2 {
        match self {
            Self::Alpha { width, alpha } => {
                let height = alpha.len() as u32 / (*width).max(1);
                vec2(*width as f32, height as f32)
            }
            Self::Thirds { width, parts, .. } => {
                let height = parts.len() as u32 / (*width * 3).max(1);
                vec2(*width as f32, height as f32)
            }
            Self::Color(pixels) => pixels.size().as_vec2(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Glyph {
    pub mask: Arc<Mask>,
    /// Its upper left corner
    pub at: Vec2,
    /// As light, not multiplied
    pub color: Vec4,
    /// How much its edges are changed so that they don't look too thin or thick, see [`letter_light`]
    pub contrast: f32,
}

/// How light a letter is for people, how light what is behind it probably is, and how much contrast it gets.
///
/// Edges are mixed as light, which is right for shapes, but makes dark strokes on something light that are thinner than a pixel
/// faint, and light ones on something dark heavy. With a contrast of 1, dark ones look as where sRGB is mixed, as most
/// systems do. Light ones only get half of that. `Letters` of our `bevy_ui_render` is the same.
pub fn letter_light(color: Vec4, contrast: f32) -> Option<(f32, f32, f32)> {
    let luminance = color.truncate().dot(glam::vec3(0.2126, 0.7152, 0.0722));
    let own = luminance.clamp(0.0, 1.0).powf(1.0 / 2.2);
    let t = ((own - 0.4) / 0.3).clamp(0.0, 1.0);
    let light = t * t * (3.0 - 2.0 * t);
    let behind = 1.0 - light;
    // Both the same would be a division by zero.
    let is_known = (own - behind).abs() >= 0.02 && contrast > 0.0;
    is_known.then_some((own, behind, contrast * (1.0 - 0.5 * light)))
}

/// What becomes of each share of a pixel that a letter covers
pub(crate) fn corrected(color: Vec4, contrast: f32) -> [u8; 256] {
    let Some((own, behind, contrast)) = letter_light(color, contrast) else {
        return std::array::from_fn(|i| i as u8);
    };
    let (from, to) = (behind.powf(2.2), own.powf(2.2));
    std::array::from_fn(|i| {
        let share = i as f32 / 255.0;
        let light = (behind + (own - behind) * share).powf(2.2);
        let new = share + ((light - from) / (to - from) - share) * contrast;
        (new.clamp(0.0, 1.0) * 255.0).round() as u8
    })
}

impl Glyph {
    /// Whether most of the pixel at this point is part of it
    pub(crate) fn covers(&self, at: Vec2) -> bool {
        let Mask::Alpha { width, alpha } = &*self.mask else {
            return false;
        };
        let at = (at - self.at).floor().as_ivec2();
        let is_in = at.x >= 0 && at.y >= 0 && at.x < *width as i32;
        let index = || at.y as usize * *width as usize + at.x as usize;
        is_in && alpha.get(index()).is_some_and(|a| *a >= 128)
    }
}

impl PartialEq for Glyph {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.mask, &other.mask)
            && (self.at, self.color, self.contrast) == (other.at, other.color, other.contrast)
    }
}

/// Letters
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Glyphs(pub Vec<Glyph>);

impl Glyphs {
    /// What they are in
    pub fn area(&self) -> (Vec2, Vec2) {
        let none = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
        let all = self.0.iter().fold(none, |(min, max), g| {
            (min.min(g.at), max.max(g.at + g.mask.size()))
        });
        if all.0.x > all.1.x {
            (Vec2::ZERO, Vec2::ZERO)
        } else {
            all
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a shape says about where it is the same has to be right.
    fn check(shade: &dyn Shade, size: Vec2) {
        for y in 0..size.y as i32 {
            let y = y as f32 + 0.5;
            let same = shade.same_along(y);
            let all = (0..size.x as i32).map(|x| x as f32 + 0.5);
            let inside: Vec<Vec4> = all
                .clone()
                .filter(|x| same.contains(x))
                .map(|x| shade.at(vec2(x, y)))
                .collect();
            let is_same = inside.iter().all(|c| c.abs_diff_eq(inside[0], 0.003));
            assert!(is_same, "row {y}");
            let down = shade.same_down();
            if down.contains(&y) {
                let middle = ((down.start + down.end) / 2.0).floor() + 0.5;
                for x in all {
                    let (a, b) = (shade.at(vec2(x, y)), shade.at(vec2(x, middle)));
                    assert!(a.abs_diff_eq(b, 0.003), "{x} {y}");
                }
            }
        }
    }

    fn shape() -> RoundBox {
        let radii = [vec2(8.0, 8.0), vec2(3.0, 6.0), Vec2::ZERO, vec2(20.0, 12.0)];
        RoundBox::new(vec2(64.0, 48.0), Corners(radii))
    }

    #[test]
    fn what_is_the_same_is_known() {
        let size = vec2(64.0, 48.0);
        let color = Vec4::new(0.2, 0.5, 1.0, 0.8);
        check(
            &Fill {
                shape: shape(),
                color,
                is_inverted: false,
            },
            size,
        );
        let other = Vec4::ONE;
        for colors in [[color; 4], [color, other, color, other]] {
            check(
                &Border {
                    shape: shape(),
                    widths: Vec4::new(1.0, 3.0, 2.0, 0.0),
                    colors,
                },
                size,
            );
        }
        check(
            &Shadow {
                shape: shape(),
                blur: 3.0,
                color,
            },
            size,
        );
        let ramp = Ramp::new(vec![(0.0, color), (48.0, other)], Mix::Oklab);
        let ramp = Arc::new(ramp);
        for direction in [Vec2::Y, Vec2::X, vec2(0.6, 0.8)] {
            check(
                &Gradient {
                    shape: shape(),
                    way: Way::Linear {
                        start: Vec2::ZERO,
                        direction,
                    },
                    ramp: ramp.clone(),
                },
                size,
            );
        }
    }

    #[test]
    fn corners_are_round() {
        let all = RoundBox::new(Vec2::splat(20.0), Corners::all(10.0));
        // About as much as a circle has
        let middles = (0..400).map(|i| vec2((i % 20) as f32 + 0.5, (i / 20) as f32 + 0.5));
        let area: f32 = middles.map(|p| all.coverage(p)).sum();
        assert!((area - 314.16).abs() < 2.0, "{area}");
        for (min, max) in shape().inside() {
            for p in [
                min + 0.5,
                max - 0.5,
                vec2(min.x + 0.5, max.y - 0.5),
                vec2(max.x - 0.5, min.y + 0.5),
            ] {
                assert!(shape().coverage(p) > 0.99, "{p} {min} {max}");
            }
        }
    }

    #[test]
    fn oklab_and_back() {
        let color = Vec3::new(0.1, 0.7, 0.4);
        assert!(from_oklab(oklab(color)).abs_diff_eq(color, 1e-4));
        let white = oklab(Vec3::ONE);
        assert!(white.abs_diff_eq(Vec3::X, 1e-4), "{white}");
    }

    #[test]
    fn ramps_go_on_after_their_ends() {
        let (a, b) = (Vec4::new(1.0, 0.0, 0.0, 1.0), Vec4::new(0.0, 0.0, 1.0, 1.0));
        let ramp = Ramp::new(vec![(10.0, a), (20.0, b)], Mix::Linear);
        assert_eq!((ramp.at(-5.0), ramp.at(50.0)), (a, b));
        assert!(ramp.at(15.0).abs_diff_eq(a.lerp(b, 0.5), 0.02));
        // Two at the same place are a hard edge.
        let hard = Ramp::new(vec![(0.0, a), (5.0, a), (5.0, b), (10.0, b)], Mix::Oklab);
        assert!(hard.at(4.5).abs_diff_eq(a, 1e-3));
        assert!(hard.at(5.5).abs_diff_eq(b, 1e-3));
    }
}
