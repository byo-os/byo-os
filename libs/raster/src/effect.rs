//! What the compositor draws on top of backgrounds: edges that a lamp shines on, soap bubbles, hard lines and ink. These
//! are the same calculations as in its shaders `relief.wgsl`, `edges.wgsl` and `splash.wgsl`, so a change there belongs
//! here, too.

use std::ops::Range;
use std::sync::OnceLock;

use glam::{Vec2, Vec3, Vec4, Vec4Swizzles, vec2, vec3};

use crate::color::from_srgb;
use crate::shape::{RoundBox, Shade, smoothstep};

/// Something drawn in many steps is kept, if it has no more pixels than this.
const MOST_KEPT: f32 = 262_144.0;

/// The edge of something raised or sunken, or that of a bubble
#[derive(Debug, Default)]
pub struct Relief {
    pub shape: RoundBox,
    /// Of the background, as light, not multiplied
    pub color: Vec4,
    /// How much the light leans to the pointer
    pub lean: Vec2,
    pub height: f32,
    pub edge: f32,
    pub bubble: f32,
    pub is_light: f32,
    pub is_matte: f32,
    pub film: f32,
    pub depth: f32,
    /// How wide the arms are if it is a cross, as a part of all of it, or else 0
    pub cross: f32,
    /// It takes a while to calculate, and hardly ever changes.
    pub kept: OnceLock<Vec<Vec4>>,
}

impl PartialEq for Relief {
    fn eq(&self, other: &Self) -> bool {
        let all = |r: &Self| {
            let numbers = [r.height, r.edge, r.bubble, r.is_light, r.is_matte, r.film];
            (r.shape, r.color, r.lean, numbers, (r.depth, r.cross))
        };
        all(self) == all(other)
    }
}

const LAMP: Vec3 = vec3(-0.460, -0.560, 0.690);
const KEY: Vec3 = vec3(-0.434, -0.567, 0.701);
const FILL: Vec3 = vec3(0.578, -0.072, 0.813);
const BOUNCE: Vec3 = vec3(0.434, 0.868, 0.241);
const KEY_LIGHT: f32 = 0.91;
const FILL_LIGHT: Vec3 = vec3(0.103, 0.098, 0.091);
const BOUNCE_LIGHT: Vec3 = vec3(0.353, 0.296, 0.219);
const SKY_LIGHT: Vec3 = vec3(0.266, 0.284, 0.309);
const GLOW: f32 = 0.29;
const NEAR: Vec2 = vec2(-0.160, -0.280);
const GLINT: f32 = 0.05;
const LINE: f32 = 0.09;
const LINE_COVER: f32 = 0.8;

fn curved(c: Vec3) -> Vec3 {
    c.max(Vec3::ZERO).powf(1.0 / 2.2)
}

fn light(c: Vec3) -> Vec3 {
    c.clamp(Vec3::ZERO, Vec3::ONE).powf(2.2)
}

fn darker(c: Vec3, amount: f32) -> Vec3 {
    let (high, low) = (c.max_element(), c.min_element());
    let bright = (high + low) * 0.5;
    let grey = 1.0 - ((high - low) * 4.0).clamp(0.0, 1.0);
    let goal = bright * (amount + 0.12 * grey * bright);
    let vivid = (1.0 - (2.0 * goal - 1.0).abs()) / (1.0 - (2.0 * bright - 1.0).abs()).max(0.001);
    let hue = goal + (c - bright) * vivid.min(3.0);
    hue * Vec3::ONE.lerp(vec3(0.92, 0.98, 1.13), grey)
}

fn light_on(normal: Vec3, key: Vec3, near: f32) -> Vec3 {
    Vec3::splat(KEY_LIGHT * near * normal.dot(key).max(0.0))
        + FILL_LIGHT * normal.dot(FILL).max(0.0)
        + BOUNCE_LIGHT * (normal.dot(BOUNCE) + 0.15).max(0.0) / 1.15
        + SKY_LIGHT * (0.5 + 0.5 * normal.z)
        + GLOW
}

fn hue_at(angle: f32, center: f32) -> f32 {
    let away = (((angle - center + 180.0) / 360.0).rem_euclid(1.0) * 360.0 - 180.0) / 40.0;
    (-away * away).exp()
}

fn over(top: Vec3, amount: f32, below: Vec4) -> Vec4 {
    (light(top) * amount).extend(amount) + below * (1.0 - amount)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The colors that the edge goes through, which are the same everywhere
struct Paints {
    shadow: Vec3,
    line: Vec3,
    body: Vec3,
    highlight: Vec3,
    lamp: Vec3,
    key: Vec3,
    face: Vec3,
    face_light: Vec3,
    rest: f32,
}

impl Relief {
    /// How far it is to the edge, with the same radius in both directions
    fn distance(&self, at: Vec2) -> f32 {
        let half = self.shape.size() * 0.5;
        let to_box = |at, half| self.distance_to_box(at, half);
        match self.cross > 0.0 {
            true => RoundBox::distance_to_cross(half, at, self.cross, to_box),
            false => to_box(at, half),
        }
    }

    fn distance_to_box(&self, at: Vec2, half: Vec2) -> f32 {
        let c = &self.shape.corners.0;
        let radius = match (at.y > 0.0, at.x > 0.0) {
            (false, false) => c[0].x,
            (false, true) => c[1].x,
            (true, true) => c[2].x,
            (true, false) => c[3].x,
        };
        let radius = radius.min(half.min_element());
        let corner = at.abs() - half + radius;
        corner.max_element().min(0.0) + corner.max(Vec2::ZERO).length() - radius
    }

    fn outwards(&self, at: Vec2) -> Vec2 {
        vec2(
            self.distance(at + vec2(0.5, 0.0)) - self.distance(at - vec2(0.5, 0.0)),
            self.distance(at + vec2(0.0, 0.5)) - self.distance(at - vec2(0.0, 0.5)),
        )
    }

    fn painted(facing: f32, shadow: Vec3, body: Vec3, bright: Vec3) -> Vec3 {
        let t = ((facing + 0.5) / 1.5).clamp(0.0, 1.0);
        let dark = shadow.lerp(body, ((t - 0.05) / 0.55).clamp(0.0, 1.0));
        dark.lerp(bright, ((t - 0.6) / 0.4).clamp(0.0, 1.0))
    }

    fn paints(&self) -> Paints {
        let color = self.color.truncate();
        let srgb = curved(color);
        let lighter = light(srgb.lerp(Vec3::ONE, 0.3));
        let shadow = light(darker(srgb, 0.62));
        let body = (color - 0.168 * (lighter - color)).max(Vec3::ZERO);
        let highlight = body.lerp(lighter, 0.35);
        let lamp = (LAMP + self.lean.extend(0.0)).normalize();
        let key = (KEY + self.lean.extend(0.0)).normalize();
        Paints {
            shadow,
            line: light(darker(srgb, 0.42)),
            body,
            highlight,
            lamp,
            key,
            face: Self::painted(lamp.z, shadow, body, highlight),
            face_light: light_on(Vec3::Z, key, 1.0),
            rest: Vec3::Z.dot((LAMP + Vec3::Z).normalize()).max(0.0),
        }
    }

    fn lit(&self, at: Vec2, paints: &Paints) -> Vec4 {
        let half = self.shape.size() * 0.5;
        let (color, alpha) = (self.color.truncate(), self.color.w);
        let sign = match self.height {
            h if h > 0.0 => 1.0,
            h if h < 0.0 => -1.0,
            _ => 0.0,
        };
        let strength = self.height.abs().clamp(0.0, 1.0) * sign;
        let outwards = self.outwards(at);
        let inside = -self.distance(at) / self.edge;
        let steep = (1.0 - (inside - LINE) / (1.0 - LINE)).clamp(0.0, 1.0);
        let deep = if strength < 0.0 { 0.6 } else { 1.0 };
        let slope = outwards / outwards.length().max(0.0001) * steep * strength * deep;
        let normal = slope.extend((1.0 - slope.dot(slope)).max(0.0).sqrt());

        let p = paints;
        let paint = Self::painted(normal.dot(p.lamp), p.shadow, p.body, p.highlight);
        let paint =
            (paint + color - p.face).lerp(p.line, 0.85 * smoothstep(0.62, 1.0, 1.0 - normal.z));
        let near = 1.0 + (at / half).dot(NEAR) * strength;
        let mut seen = paint.max(Vec3::ZERO) * light_on(normal, p.key, near) / p.face_light;
        if steep > 0.0 {
            let glint = normal.dot((p.lamp + Vec3::Z).normalize()).max(0.0);
            seen += GLINT * (glint.powi(60) - p.rest.powi(60)).max(0.0) * steep;
        }
        if strength > 0.0 && inside < LINE {
            seen = seen.lerp((p.line + p.shadow) * 0.5, LINE_COVER * strength);
        }
        let seen = seen.min(Vec3::ONE);
        let left = seen / color.max(Vec3::splat(0.001));
        let kept = left.min_element().clamp(0.0, 1.0);
        let added = (seen - color * kept).max(Vec3::ZERO) * alpha;
        added.extend(1.0 - kept) * smoothstep(0.0, 0.2, alpha)
    }

    fn raised(&self, at: Vec2, distance: f32, paints: &Paints) -> Vec4 {
        if distance < -self.edge - 1.0 {
            return self.lit(at, paints);
        }
        let mut sum = Vec4::ZERO;
        for i in 0..16 {
            let offset = vec2((i % 4) as f32, (i / 4) as f32) * 0.25 - 0.375;
            sum += self.lit(at + offset, paints);
        }
        sum / 16.0
    }

    fn film(&self, at: Vec2) -> Vec4 {
        let r = (1.0 + self.distance(at) / self.depth).clamp(0.0, 1.0);
        let base = mix(0.02, 0.05 + 0.10 * r * r, self.is_light);
        let mut seen = over(vec3(0.78, 0.89, 0.98), base, Vec4::ZERO);
        let falloff = ((r - 0.55) / 0.45).clamp(0.0, 1.0);
        if falloff <= 0.0 {
            return seen;
        }
        let outwards = self.outwards(at);
        let angle = (-outwards.y).atan2(outwards.x + 0.00001).to_degrees();
        let swirl = angle + (self.lean.x - self.lean.y) * 60.0;
        let hues = [
            (30.0, vec3(1.0, 0.706, 0.863)),
            (100.0, Vec3::ONE),
            (150.0, vec3(0.749, 0.910, 1.0)),
            (215.0, vec3(0.784, 0.706, 1.0)),
            (290.0, vec3(0.561, 0.910, 0.878)),
            (340.0, vec3(1.0, 0.910, 0.659)),
        ];
        let (mut all, mut sum) = (Vec3::ZERO, 0.0);
        for (center, color) in hues {
            let amount = hue_at(swirl, center);
            all += amount * color;
            sum += amount;
        }
        let all = all / sum;
        let deep = (all * vec3(0.90, 0.92, 1.0)).powf(2.2);
        let film = deep.lerp(all, self.is_light);
        let power = mix(3.6, 3.0, self.is_light) * mix(1.0, 2.0, self.is_matte);
        let amount = self.film * mix(0.42, 0.95, self.is_light) * falloff.powf(power);
        seen = over(film, amount, seen);
        let line = film.lerp(vec3(0.42, 0.56, 0.86), self.is_light);
        let wide = (0.7 / self.depth).max(0.04);
        let amount = mix(0.5, 1.0, self.film) * 0.40 * smoothstep(1.0 - wide, 1.0, r);
        seen = over(line, amount, seen);
        let turned = angle - self.lean.x * 20.0;
        let rim = self.film * falloff.powf(mix(4.0, 8.0, self.is_matte));
        let (lamp, back) = (hue_at(turned, 130.0), hue_at(turned, 310.0));
        let amount = rim * mix(0.2, 0.6, self.is_light) * (lamp + 0.35 * back);
        over(Vec3::ONE, amount, seen)
    }

    fn look(&self, p: Vec2, paints: &Paints) -> Vec4 {
        let at = p - self.shape.min - self.shape.size() * 0.5;
        let distance = self.distance(at);
        let coverage = (0.5 - distance).clamp(0.0, 1.0);
        if coverage <= 0.0 {
            return Vec4::ZERO;
        }
        let below = match self.height != 0.0 {
            true => self.raised(at, distance, paints),
            false => Vec4::ZERO,
        };
        // Nobody else draws the background of a cross.
        let below = match self.cross > 0.0 {
            true => {
                below
                    + (self.color.truncate() * self.color.w).extend(self.color.w) * (1.0 - below.w)
            }
            false => below,
        };
        if self.bubble <= 0.0 {
            return below * coverage;
        }
        let mut film = Vec4::ZERO;
        if distance < -self.depth {
            film = self.film(at);
        } else {
            for i in 0..4 {
                let offset = vec2((i % 2) as f32, (i / 2) as f32) * 0.5 - 0.25;
                film += self.film(at + offset) * 0.25;
            }
        }
        film *= self.bubble;
        (film + below * (1.0 - film.w)) * coverage
    }
}

impl Shade for Relief {
    fn at(&self, p: Vec2) -> Vec4 {
        let size = self.shape.size().ceil();
        // What is between two pixels of the node is as one of them, as nothing of it is that fine.
        if size.element_product() > MOST_KEPT || size.min_element() < 1.0 {
            return self.look(p, &self.paints());
        }
        let width = size.x as usize;
        let kept = self.kept.get_or_init(|| {
            let paints = self.paints();
            let count = width * size.y as usize;
            let place = |i: usize| vec2((i % width) as f32 + 0.5, (i / width) as f32 + 0.5);
            (0..count).map(|i| self.look(place(i), &paints)).collect()
        });
        if p.min_element() < 0.0 {
            return Vec4::ZERO;
        }
        let (x, y) = (p.x as usize, p.y as usize);
        match x < width {
            true => kept.get(y * width + x).copied().unwrap_or(Vec4::ZERO),
            false => Vec4::ZERO,
        }
    }

    fn same_along(&self, _: f32) -> Range<f32> {
        // Without relief, there is the same in all of the middle.
        0.0..0.0
    }
}

/// So many colors can be in a pattern.
pub const MOST_LINES: usize = 16;

/// Hard lines around something, and a pattern in it
#[derive(Clone, Debug, PartialEq)]
pub struct Edges {
    pub shape: RoundBox,
    /// Left, top, right, bottom
    pub border: Vec4,
    /// The color of the top and left of each, that of the bottom and right, and whether it is dotted. Light, not multiplied
    pub rings: Vec<(Vec4, Vec4, bool)>,
    /// A bit for each ring that has the opposite color of what is behind it, whatever its own one is
    pub inverted: u32,
    /// sRGB, and where they are
    pub lines: Vec<(Vec4, f32)>,
    /// Two colors, in sRGB, as checks of this size
    pub checks: Option<(Vec4, Vec4, f32)>,
    pub direction: Vec2,
    pub width: f32,
    pub shift: f32,
    /// Its pixels are those of the screen.
    pub is_plain: bool,
    /// How much of it one pixel of the screen is, if they aren't
    pub pace: f32,
}

const SLACK: f32 = 0.01;

impl Edges {
    fn round_corner(&self, start: Vec2, end: Vec2, border: Vec4) -> Vec3 {
        let half = (start + end) * 0.5;
        let at = start - half;
        let c = &self.shape.corners.0;
        let outer = match (at.y > 0.0, at.x > 0.0) {
            (false, false) => c[0].x,
            (false, true) => c[1].x,
            (true, true) => c[2].x,
            (true, false) => c[3].x,
        };
        let outer = outer - if at.x > 0.0 { border.z } else { border.x };
        let radius = outer.min(half.min_element());
        let corner = at.abs() - half + radius;
        if radius <= 0.0 || corner.min_element() <= 0.0 {
            return Vec3::ZERO;
        }
        corner.extend(radius)
    }

    fn line(&self, distance: f32) -> Vec4 {
        let (Some(first), Some(last)) = (self.lines.first(), self.lines.last()) else {
            return Vec4::ZERO;
        };
        let period = (last.1 - first.1).max(0.001);
        let along = distance - first.1;
        let at = first.1 + along - (along / period).floor() * period;
        for pair in self.lines.windows(2) {
            let ((a, from), (b, to)) = (pair[0], pair[1]);
            if at < to {
                return a.lerp(b, ((at - from) / (to - from).max(0.001)).clamp(0.0, 1.0));
            }
        }
        last.0
    }

    fn pattern(&self, start: Vec2, end: Vec2, border: Vec4, soft: f32) -> Vec4 {
        let is_outside = start.min_element() < 0.0 || end.min_element() < 0.0;
        if is_outside || (self.checks.is_none() && self.lines.len() < 2) {
            return Vec4::ZERO;
        }
        let color = match self.checks {
            Some((one, other, size)) => {
                let cell = (start / size.max(0.001)).as_uvec2();
                if (cell.x + cell.y) % 2 == 0 {
                    one
                } else {
                    other
                }
            }
            None => {
                let size = start + end;
                let reach = self.direction.abs().dot(size);
                self.line((start - size * 0.5).dot(self.direction) + reach * 0.5 + self.shift)
            }
        };
        let corner = self.round_corner(start, end, border);
        let share = match corner.z > 0.0 {
            true => ((corner.z - corner.truncate().length()) / soft + 0.5).clamp(0.0, 1.0),
            false => 1.0,
        };
        let color = color.truncate().map(from_srgb).extend(color.w);
        crate::shape::multiplied(color) * share
    }

    /// What is at a point, or of the rings that invert what is behind them, how much of it they are
    fn look(&self, start: Vec2, end: Vec2, soft: f32, inverts: bool) -> Vec4 {
        let border = self.border.round();
        let (near, far) = (border.xy(), vec2(border.z, border.w));
        let below = match inverts {
            true => Vec4::ZERO,
            false => self.pattern(start - near, end - far, border, soft),
        };
        let depth_of_all = self.rings.len() as f32 * self.width;
        let wide = 2.5 * self.width;
        let has_frame = border.max_element() > wide;
        let most = depth_of_all.min(wide);
        let around = border.map(|b| if b > most || has_frame { 0.0 } else { b });
        let from_start = start - around.xy();
        let from_end = end - vec2(around.z, around.w);
        let (first, last) = (from_start.min_element(), from_end.min_element());
        let mut lit = if first < last { 1.0 } else { 0.0 };
        let mut depth = first.min(last);
        let corner = self.round_corner(from_start, from_end, around);
        if corner.z > 0.0 {
            depth = corner.z - corner.truncate().length();
            lit = ((last - first) * std::f32::consts::FRAC_1_SQRT_2 / soft + 0.5).clamp(0.0, 1.0);
        }
        let reach = 0.5 * soft;
        if depth <= -reach || depth - reach >= depth_of_all {
            return below;
        }
        let cell = (from_start.max(Vec2::ZERO) / self.width).as_uvec2();
        let is_gap = (cell.x + cell.y) % 2 == 1;
        let mut sum = Vec4::ZERO;
        let nearest = ((depth - reach).max(0.0) / self.width) as usize;
        for (i, (bright, dark, is_dotted)) in self.rings.iter().enumerate().skip(nearest).take(2) {
            if *is_dotted && is_gap || (self.inverted >> i & 1 == 1) != inverts {
                continue;
            }
            let inside = (depth - i as f32 * self.width) / soft + 0.5;
            let share = inside.clamp(0.0, 1.0) - (inside - self.width / soft).clamp(0.0, 1.0);
            let multiplied = crate::shape::multiplied;
            sum += match inverts {
                true => Vec4::splat(share),
                false => multiplied(*dark).lerp(multiplied(*bright), lit) * share,
            };
        }
        sum + below * (1.0 - sum.w)
    }
}

impl Edges {
    /// Whether a point has the opposite color of what is behind it
    pub(crate) fn inverts(&self, p: Vec2) -> bool {
        self.seen(p, true).w >= 0.5
    }

    /// Whether there is nothing in it but rings that invert what is behind them
    pub(crate) fn only_inverts(&self) -> bool {
        let all = (1_u64 << self.rings.len().min(32)) - 1;
        self.is_plain && self.reach().is_some() && u64::from(self.inverted) & all == all
    }

    /// How far it goes in from each side, if there is nothing in the middle
    pub(crate) fn reach(&self) -> Option<f32> {
        let is_empty = self.lines.len() < 2 && self.checks.is_none();
        is_empty.then(|| self.border.max_element().round() + self.rings.len() as f32 * self.width)
    }

    fn seen(&self, p: Vec2, inverts: bool) -> Vec4 {
        let (at, size) = (p - self.shape.min, self.shape.size());
        if self.is_plain {
            let start = (at + SLACK).floor().max(Vec2::ZERO) + 0.5;
            let end = (size - at - SLACK).ceil().max(Vec2::ONE) - 0.5;
            return self.look(start, end, 1.0, inverts);
        }
        let mut sum = Vec4::ZERO;
        for i in 0..16 {
            let offset = vec2((i % 4) as f32, (i / 4) as f32) * 0.25 - 0.375;
            let point = (at + offset * self.pace).clamp(Vec2::ZERO, size);
            sum += self.look(point, size - point, SLACK, inverts);
        }
        sum / 16.0
    }
}

impl Shade for Edges {
    fn at(&self, p: Vec2) -> Vec4 {
        self.seen(p, false)
    }

    fn same_along(&self, y: f32) -> Range<f32> {
        let has_dots = self.rings.iter().any(|r| r.2);
        let is_even = self.lines.is_empty() || self.direction.x.abs() < 1e-5;
        if has_dots || self.checks.is_some() || !is_even {
            return 0.0..0.0;
        }
        let y = (y - self.shape.min.y).min(self.shape.max.y - y);
        let radii = self.shape.corners.0.iter();
        let radius = radii.fold(0.0_f32, |all, r| all.max(r.x));
        let lines = self.rings.len() as f32 * self.width;
        let sides = self.border.max_element() + lines + 2.0;
        // In the corners, rows are different up to their diagonal.
        let sides = sides.max(if y < radius + lines { radius } else { 0.0 });
        self.shape.min.x + sides..self.shape.max.x - sides
    }
}

/// Ink that spreads from a point
#[derive(Clone, Debug, PartialEq)]
pub struct Splash {
    pub shape: RoundBox,
    /// As light, not multiplied
    pub color: Vec4,
    pub at: Vec2,
    pub radius: f32,
}

impl Shade for Splash {
    fn at(&self, p: Vec2) -> Vec4 {
        let soft = (0.08 * self.radius).max(1.0);
        let away = (p - self.shape.min - self.at).length();
        let ink = ((self.radius + soft - away) / soft).clamp(0.0, 1.0);
        crate::shape::multiplied(self.color) * ink * self.shape.coverage(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::Corners;

    fn relief(height: f32) -> Relief {
        Relief {
            shape: RoundBox::new(vec2(80.0, 30.0), Corners::all(8.0)),
            color: Vec4::new(0.1, 0.3, 0.8, 1.0),
            height,
            edge: 3.0,
            depth: 15.0,
            film: 1.0,
            ..Relief::default()
        }
    }

    #[test]
    fn a_cross_has_nothing_in_its_corners() {
        let cross = Relief {
            shape: RoundBox::new(Vec2::splat(40.0), Corners::all(3.0)),
            color: Vec4::new(1.0, 0.0, 0.0, 1.0),
            bubble: 1.0,
            depth: 7.0,
            cross: 0.35,
            ..Relief::default()
        };
        let covers = |x, y| cross.at(vec2(x, y)).w;
        for (x, y) in [(5.5, 5.5), (34.5, 5.5), (5.5, 34.5), (34.5, 34.5)] {
            assert_eq!(covers(x, y), 0.0);
        }
        for (x, y) in [(20.5, 3.5), (20.5, 20.5), (3.5, 20.5), (36.5, 20.5)] {
            assert!(covers(x, y) > 0.99, "{x} {y}");
        }
    }

    #[test]
    fn the_lamp_is_at_the_upper_left() {
        let bright = |r: &Relief, p: Vec2| {
            let c = r.at(p);
            (c + Vec4::new(0.1, 0.3, 0.8, 1.0) * (1.0 - c.w))
                .xyz()
                .dot(Vec3::ONE)
        };
        let (up, down) = (vec2(40.5, 1.5), vec2(40.5, 28.5));
        let raised = relief(2.0);
        assert!(bright(&raised, up) > bright(&raised, down));
        let sunken = relief(-2.0);
        assert!(bright(&sunken, up) < bright(&sunken, down));
        // The face keeps its color.
        assert!(raised.at(vec2(40.5, 15.5)).length() < 0.1);
        assert_eq!(raised.at(vec2(0.5, 0.5)), Vec4::ZERO);
    }

    #[test]
    fn rings_are_hard() {
        let edges = Edges {
            shape: RoundBox::new(vec2(20.0, 10.0), Corners::default()),
            border: Vec4::ZERO,
            rings: vec![(Vec4::ONE, Vec4::new(0.0, 0.0, 0.0, 1.0), false)],
            inverted: 0,
            lines: Vec::new(),
            checks: None,
            direction: Vec2::Y,
            width: 1.0,
            shift: 0.0,
            is_plain: true,
            pace: 1.0,
        };
        assert_eq!(edges.at(vec2(0.5, 5.5)), Vec4::ONE);
        assert_eq!(edges.at(vec2(10.5, 0.5)), Vec4::ONE);
        assert_eq!(edges.at(vec2(10.5, 9.5)), Vec4::new(0.0, 0.0, 0.0, 1.0));
        assert_eq!(edges.at(vec2(10.5, 1.5)), Vec4::ZERO);
    }
}
