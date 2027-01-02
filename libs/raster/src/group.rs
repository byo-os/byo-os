//! Puts something that was drawn on its own on top of what is behind it, with effects. The same as `group.wesl` of the
//! compositor, so a change there belongs here, too.

use glam::{Affine2, Mat2, Mat3, Vec2, Vec3, Vec3Swizzles, Vec4, Vec4Swizzles, vec2};

use crate::curl::{Curl, Side};
use crate::paint::Surfaces;
use crate::pixmap::Pixmap;
use crate::shape::{RoundBox, bilinear, multiplied, nearest, smoothstep};
use crate::soften::in_blurred;

/// Places are in pixels from the upper left corner of what it covers.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// How large that is
    pub size: Vec2,
    /// Which picture it is, and where, as `min` and size
    pub content: Option<(u64, Vec2, Vec2)>,
    /// Where nothing of the content lets one see what is behind it
    pub opaque: Opaque,
    /// From there to the node, whose middle is at 0
    pub to_node: Affine2,
    /// The node, with its middle at 0
    pub node: RoundBox,
    /// How wide the arms are if its bubble is a cross, as a part of all of it, or else 0
    pub cross: f32,
    /// From a place to pixels of the content, if it is tilted in space, so that what is farther away is smaller. Nothing but
    /// the opacity counts then.
    pub tilt: Option<Mat3>,
    pub opacity: f32,
    pub clips_corners: bool,
    /// How much of it has come out of a slot, and whether it isn't bent on the way
    pub emerge: f32,
    pub is_emerge_flat: bool,
    /// It is a page that is turned.
    pub curl: Option<Curl>,
    pub backdrop: Option<Backdrop>,
    pub shadow: Option<DropShadow>,
    /// The color of lines around and in it, and how wide they are
    pub outer: (Vec4, f32),
    pub inner: (Vec4, f32),
    pub is_light: bool,
    /// How many pixels of the node a logical one is
    pub unit: f32,
}

impl Group {
    /// Where nobody sees what is behind it, as `min` and `max`
    pub(crate) fn covers(&self) -> Vec<(Vec2, Vec2)> {
        if !self.clips_corners || self.node.corners.is_zero() {
            return self.opaque.0.clone();
        }
        // One does see that in the corners that are cut off. If it is turned, it isn't worth the effort.
        if self.to_node.matrix2 != Mat2::IDENTITY {
            return Vec::new();
        }
        let to_node = self.to_node.translation;
        let inside: Vec<_> = self.node.inside().collect();
        let cut = |&(min, max): &(Vec2, Vec2)| {
            let parts = inside.iter();
            let parts = parts.map(move |(a, b)| (min.max(*a - to_node), max.min(*b - to_node)));
            parts
                .filter(|(a, b)| a.x < b.x && a.y < b.y)
                .collect::<Vec<_>>()
        };
        self.opaque.0.iter().flat_map(cut).collect()
    }
}

/// Rectangles, as `min` and `max`. These don't make something look different, so they are always equal.
#[derive(Clone, Debug, Default)]
pub struct Opaque(pub Vec<(Vec2, Vec2)>);

impl PartialEq for Opaque {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DropShadow {
    /// The blurred content, and where it is, as `min` and size
    pub image: u64,
    pub at: (Vec2, Vec2),
    /// As light, not multiplied
    pub color: Vec4,
    /// It is only on what is there already.
    pub is_atop: bool,
    /// If this is more than 0, it is bloom instead: so much of each color is replaced by the blurred ones.
    pub glow: f32,
}

/// What it does with what is behind it
#[derive(Clone, Debug, PartialEq)]
pub struct Backdrop {
    /// What is behind, and where that is, as `min` and size
    pub image: u64,
    pub at: (Vec2, Vec2),
    pub saturate: f32,
    /// It is inverted after all others.
    pub is_inverted: bool,
    pub refraction: f32,
    pub bevel: f32,
    pub ripple: f32,
    pub mirroring: Option<Mirroring>,
    pub glass: Option<Glass>,
}

/// An edge that mirrors what is around it
#[derive(Clone, Debug, PartialEq)]
pub struct Mirroring {
    /// What one sees in it. It is as large as the backdrop.
    pub image: u64,
    pub amount: f32,
    pub edge: f32,
    pub reach: f32,
    pub bubble: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Glass {
    pub light: f32,
    pub lines: f32,
    pub shadow: f32,
    pub tint: Vec4,
    /// Where it is on the screen, as the light comes from there
    pub origin: Vec2,
}

const LUMA: Vec3 = Vec3::new(0.2126, 0.7152, 0.0722);
const RIPPLE: f32 = 260.0;
const SHINE: Vec2 = Vec2::new(0.635, 0.773);

/// Everything that is the same for all pixels of it
pub(crate) struct Drawn<'a> {
    group: &'a Group,
    content: Option<(&'a Pixmap, Vec2, Vec2)>,
    /// A pixel of the content is one here.
    is_exact: bool,
    backdrop: Option<(&'a Backdrop, &'a Pixmap)>,
    reflection: Option<(&'a Mirroring, &'a Pixmap)>,
    shadow: Option<(&'a DropShadow, &'a Pixmap)>,
    /// How many of the node a pixel is
    scale: f32,
}

fn waves(at: Vec2) -> f32 {
    let bent = at + 9.0 * vec2((at.y / 17.0 + 1.0).sin(), (at.x / 23.0).sin());
    0.5 * (bent.x / 13.0 + bent.y / 29.0).sin()
        + 0.3 * (bent.y / 11.0 - bent.x / 37.0 + 2.0).sin()
        + 0.2 * ((bent.x - bent.y) / 8.0).sin()
}

fn band(at: f32, start: f32, end: f32) -> f32 {
    smoothstep(start - 0.004, start + 0.004, at) * (1.0 - smoothstep(end - 0.05, end, at))
}

fn edge(alpha: (f32, f32)) -> f32 {
    (2.0 * (alpha.1 - alpha.0)).min(1.0) * (1.0 - (2.0 * alpha.0).min(1.0))
}

impl Group {
    /// Only the content, with an opacity and round corners
    pub(crate) fn is_simple(&self) -> bool {
        self.backdrop.is_none()
            && self.shadow.is_none()
            && self.emerge >= 1.0
            && self.curl.is_none()
            && self.outer.0.w <= 0.0
            && self.inner.0.w <= 0.0
    }

    /// Where a part of the content is, as `min` and `max`
    pub fn place_of(&self, min: Vec2, max: Vec2) -> (Vec2, Vec2) {
        let Some(tilt) = self.tilt else {
            return (min, max);
        };
        let back = tilt.inverse();
        let corners = [min, vec2(max.x, min.y), max, vec2(min.x, max.y)];
        let corners = corners.map(|at| {
            let at = back * at.extend(1.0);
            at.xy() / at.z
        });
        let least = corners.into_iter().reduce(Vec2::min).unwrap_or_default();
        let most = corners.into_iter().reduce(Vec2::max).unwrap_or_default();
        // Pixels next to it have a bit of it.
        (least - 1.0, most + 1.0)
    }

    pub(crate) fn with<'a>(&'a self, surfaces: &'a Surfaces) -> Drawn<'a> {
        let content = self.content.and_then(|(id, min, size)| {
            let image = surfaces.get(&id)?;
            (image.size().min_element() > 0).then_some((image, min, size))
        });
        let is_exact = content.is_some_and(|(image, min, size)| {
            (image.size().as_vec2() - size).abs().max_element() < 0.01
                && (min - min.round()).abs().max_element() < 0.01
        });
        let backdrop = self.backdrop.as_ref();
        let of = |id: u64| surfaces.get(&id).filter(|i| i.size().min_element() > 0);
        Drawn {
            group: self,
            content,
            is_exact,
            backdrop: backdrop.and_then(|b| Some((b, of(b.image)?))),
            reflection: backdrop
                .and_then(|b| b.mirroring.as_ref())
                .and_then(|m| Some((m, of(m.image)?))),
            shadow: self.shadow.as_ref().and_then(|s| Some((s, of(s.image)?))),
            scale: self.to_node.matrix2.x_axis.length().max(0.0001),
        }
    }

    fn distance(&self, at: Vec2) -> f32 {
        if self.cross <= 0.0 {
            return self.node.distance(at);
        }
        RoundBox::distance_to_cross(self.node.max, at, self.cross, |at, half| {
            RoundBox {
                min: -half,
                max: half,
                ..self.node
            }
            .distance(at)
        })
    }

    fn slope(&self, at: Vec2) -> Vec2 {
        vec2(
            self.distance(at + vec2(0.5, 0.0)) - self.distance(at - vec2(0.5, 0.0)),
            self.distance(at + vec2(0.0, 0.5)) - self.distance(at - vec2(0.0, 0.5)),
        )
    }

    /// Where something is in the content that is seen at a place while it comes out of its slot, and how much it leans
    fn emerging(&self, p: Vec2) -> Option<(Vec2, f32)> {
        let half = self.node.size() * 0.5;
        let at = self.to_node.transform_point2(p);
        let height = 2.0 * half.y;
        let out = (self.emerge * height).max(0.001);
        let y = at.y + half.y;
        if y < 0.0 {
            return None;
        }
        let bend = 1.0 - smoothstep(0.0, 1.0, self.emerge);
        let lean = bend * (1.0 - (y / out).min(1.0));
        let bends = if self.is_emerge_flat { 0.0 } else { 1.0 };
        let width = 1.0 - 0.16 * bends * lean * (1.0 - (y / out).min(1.0));
        let below = out - y;
        let from_end = below * (1.0 + 0.6 * bends * bend * (below / out).max(0.0));
        let mut source = vec2(at.x / width, half.y - from_end);
        let edge = source.clamp(-half, half);
        let close = 0.15 + 0.85 * smoothstep(0.0, 0.9, self.emerge);
        source = edge + (source - edge) / close;
        let matrix = self.to_node.matrix2;
        let back = match matrix.determinant().abs() > 1e-6 {
            true => matrix.inverse(),
            false => glam::Mat2::IDENTITY,
        };
        Some((p + back * (source - at), lean))
    }
}

impl Drawn<'_> {
    #[inline(always)]
    fn content(&self, p: Vec2) -> Vec4 {
        let Some((image, min, size)) = self.content else {
            return Vec4::ZERO;
        };
        let at = p - min;
        if at.min_element() < 0.0 || at.x > size.x || at.y > size.y {
            return Vec4::ZERO;
        }
        match self.is_exact {
            true => crate::color::decode(nearest(image, at)),
            false => bilinear(image, in_blurred(at, size, image)),
        }
    }

    /// A page that is turned
    fn curled(&self, curl: &Curl, p: Vec2) -> Vec4 {
        let half = self.group.node.size() * 0.5;
        let back = self.group.to_node.inverse();
        let at = self.group.to_node.transform_point2(p);
        let seen = curl.at(at, half, self.scale);
        let color = |side: &Side| match side.covered > 0.0 {
            true => {
                let color = self.content(back.transform_point2(side.place)) * side.covered;
                (color.truncate() * seen.light).extend(color.w)
            }
            false => Vec4::ZERO,
        };
        let top = color(&seen.back);
        if top.w >= 1.0 {
            return top;
        }
        let below = color(&seen.front);
        let alpha = below.w + seen.shadow * (1.0 - below.w);
        let below = (below.truncate() * (1.0 - seen.shadow)).extend(alpha);
        top + below * (1.0 - top.w)
    }

    /// The least and the most alpha at a distance
    fn around(&self, p: Vec2, distance: f32) -> (f32, f32) {
        let mut result = (1.0_f32, 0.0_f32);
        for i in 0..8 {
            let (y, x) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
            let alpha = self.content(p + distance * vec2(x, y)).w;
            result = (result.0.min(alpha), result.1.max(alpha));
        }
        result
    }

    /// What one sees of the content if it is tilted
    fn tilted(&self, tilt: &Mat3, p: Vec2) -> Vec4 {
        let Some((image, _, size)) = self.content else {
            return Vec4::ZERO;
        };
        let at = *tilt * p.extend(1.0);
        if at.z <= 1e-6 {
            // It would be behind whoever looks at it.
            return Vec4::ZERO;
        }
        let (at, far) = (at.xy() / at.z, at.z);
        // How far one gets in the content with one pixel to the right, and one down
        let right = (tilt.x_axis.xy() - at * tilt.x_axis.z) / far;
        let down = (tilt.y_axis.xy() - at * tilt.y_axis.z) / far;
        // How many pixels away from it the edges are
        let pace = vec2(right.x.hypot(down.x), right.y.hypot(down.y)).max(Vec2::splat(1e-4));
        let inside = (at.min(size - at) / pace + 0.5).clamp(Vec2::ZERO, Vec2::ONE);
        let covered = inside.x * inside.y;
        if covered <= 0.0 {
            return Vec4::ZERO;
        }
        // Where it is smaller, a pixel is all that it covers.
        let count = |step: Vec2| step.length().ceil().clamp(1.0, 8.0);
        let (across, along) = (count(right), count(down));
        let mut sum = Vec4::ZERO;
        for y in 0..along as u32 {
            for x in 0..across as u32 {
                let part = vec2(x as f32 + 0.5, y as f32 + 0.5) / vec2(across, along) - 0.5;
                let at = at + right * part.x + down * part.y;
                sum += bilinear(image, at.clamp(Vec2::splat(0.5), size - 0.5));
            }
        }
        sum * covered / (across * along)
    }

    /// Its picture, if there is nothing to do but to copy the pixels, where it is, how large, and its opacity
    pub fn pixels(&self) -> Option<(&Pixmap, Vec2, Vec2, f32)> {
        let is_as_it_is = self.is_exact && self.group.tilt.is_none() && !self.group.clips_corners;
        let (image, min, size) = self.content.filter(|_| is_as_it_is)?;
        Some((image, min, size, self.group.opacity))
    }

    /// With an opacity and round corners only
    #[inline(always)]
    pub fn simple(&self, p: Vec2) -> Vec4 {
        if let Some(tilt) = &self.group.tilt {
            return self.tilted(tilt, p) * self.group.opacity;
        }
        let mut color = self.content(p) * self.group.opacity;
        if self.group.clips_corners && color.w > 0.0 {
            let at = self.group.to_node.transform_point2(p);
            color *= (0.5 - self.group.distance(at) / self.scale).clamp(0.0, 1.0);
        }
        color
    }

    fn in_bubble(&self, p: Vec2, at: Vec2, distance: f32, color: Vec4) -> Vec4 {
        let (Some((look, image)), Some((backdrop, _))) = (self.reflection, self.backdrop) else {
            return color;
        };
        let to_node = self.group.to_node.matrix2;
        let half = self.group.node.size() * 0.5;
        let is_light = f32::from(u8::from(self.group.is_light));
        let radius = look.edge;
        let depth = (-distance).max(0.0) / radius;
        let least = half.min_element();
        let turn = (at.abs() - half + (1.5 * radius).min(least)).max(Vec2::splat(0.0001));
        let side = vec2(at.x.signum(), at.y.signum());
        let slope = to_node.transpose() * (side * turn);
        let outwards = slope / slope.length().max(0.0001);
        let rim = p + outwards * ((-distance).max(0.0) / self.scale + 1.0);
        let large = smoothstep(1.0, 1.5, least / radius);
        let step = 0.11 / radius + (0.03 + (0.008 - 0.03) * large) * depth;
        let (mut seen, mut near) = (Vec3::ZERO, 0.0);
        for i in 0..9 {
            let sample = (depth + (i as f32 - 4.0) * step).clamp(0.0, 1.0);
            let far = look.reach * (0.15 * sample / (sample + 0.05) + 0.857 * sample * sample);
            let place = rim + outwards * far.min(look.reach) - backdrop.at.0;
            let color = bilinear(image, in_blurred(place, backdrop.at.1, image));
            seen += color.truncate() / 9.0;
            near += (1.0 - far / look.reach).clamp(0.0, 1.0) / 9.0;
        }
        let gray = Vec3::splat(seen.dot(LUMA));
        let image = gray.lerp(seen, 1.2).max(Vec3::ZERO);
        let (high, low) = (image.max_element(), image.min_element());
        let vivid = (high - low) / high.max(0.05);
        let fresnel = (1.0 - depth.min(1.0)).powf(1.1 - 0.3 * large);
        let colorful = 0.2 + 0.8 * vivid;
        let strongest = look.amount
            * fresnel
            * (colorful + (1.0 - colorful) * 0.8 * large)
            * smoothstep(0.0, 0.3, near);
        let most = strongest.min(2.0 - is_light) * (1.0 - 0.78 * is_light);
        let own = smoothstep(0.2, 0.7, color.truncate().dot(LUMA));
        let bright = own + (is_light - own) * large;
        let hue = Vec3::ONE.lerp(image / high.max(0.02), smoothstep(0.0, 0.15, high));
        let pastel = hue * (0.6 + 0.4 * high.min(1.0).sqrt());
        let color_seen = (image / high.max(0.05)).lerp(pastel, large);
        let tint = Vec3::ONE.lerp(color_seen, look.bubble * most.min(1.0) * bright);
        let added = image * 0.2 * look.bubble * most * (1.0 - bright) * color.w;
        (color.truncate() * tint + added).extend(color.w)
    }

    fn in_glass(&self, glass: &Glass, behind: Vec4, p: Vec2, depth: f32) -> Vec4 {
        let black = Vec4::new(0.0, 0.0, 0.0, 1.0);
        let unit = self.group.unit;
        let color = behind.lerp(glass.tint.truncate().extend(1.0), glass.tint.w);
        let window = p + glass.origin;
        let at = ((window.x + 0.45 * window.y) / (1040.0 * unit)).rem_euclid(1.0);
        let light = 0.8 * band(at, 0.02, 0.12)
            + 0.5 * band(at, 0.14, 0.19)
            + band(at, 0.29, 0.47)
            + 0.6 * band(at, 0.50, 0.56)
            + 0.8 * band(at, 0.68, 0.88);
        let dark = (glass.light * 0.16 * (1.0 - light)).min(0.6);
        let color = (color.truncate() * (1.0 - dark)).extend(color.w);
        let line = unit.round().max(1.0);
        let outer = (line - depth + 0.5).clamp(0.0, 1.0);
        let inner = (2.0 * line - depth + 0.5).clamp(0.0, 1.0) - outer;
        let bright = (glass.light * 0.2 * light).min(0.6) + glass.lines * 0.6 * inner;
        let color = color.lerp(Vec4::ONE, bright.min(1.0));
        color.lerp(black, glass.lines * 0.62 * outer)
    }

    fn with_backdrop(&self, backdrop: &Backdrop, image: &Pixmap, p: Vec2, over: Vec4) -> Vec4 {
        let group = self.group;
        let black = Vec4::new(0.0, 0.0, 0.0, 1.0);
        let to_node = group.to_node.matrix2;
        let at = group.to_node.transform_point2(p);
        let distance = group.distance(at);
        let coverage = (0.5 - distance / self.scale).clamp(0.0, 1.0);
        let mut color = over;
        let sample = |image: &Pixmap, at: Vec2| {
            bilinear(image, in_blurred(at - backdrop.at.0, backdrop.at.1, image))
        };
        if coverage > 0.0 && (color.w < 1.0 || self.reflection.is_some()) {
            let mut seen = p;
            let rise = (1.0 + distance / backdrop.bevel).clamp(0.0, 1.0);
            if rise > 0.0 && backdrop.refraction != 0.0 {
                let outwards = to_node.transpose() * group.slope(at);
                let bend = backdrop.refraction * (1.0 - (1.0 - rise * rise).max(0.0).sqrt());
                seen -= outwards / outwards.length().max(0.0001) * bend;
            }
            let mut shine = 0.0;
            if backdrop.ripple > 0.0 {
                let at = at / group.unit;
                let here = waves(at);
                let slope = vec2(waves(at + Vec2::X) - here, waves(at + Vec2::Y) - here);
                seen += to_node.transpose() * slope * RIPPLE * backdrop.ripple * group.unit;
                shine = backdrop.ripple * slope.dot(SHINE);
            }
            let mut behind = sample(image, seen);
            if backdrop.saturate != 1.0 {
                let gray = Vec3::splat(behind.truncate().dot(LUMA));
                let color = gray + (behind.truncate() - gray) * backdrop.saturate;
                behind = color.max(Vec3::ZERO).extend(behind.w);
            }
            behind = (behind.truncate() * (1.0 + 3.0 * shine).max(0.0)).extend(behind.w);
            if backdrop.is_inverted {
                let pixel = crate::color::encode(behind);
                behind = crate::color::decode(crate::color::inverted(pixel, false));
            }
            if let Some((look, _)) = self.reflection
                && look.bubble == 0.0
            {
                let steep = 1.0 + distance / look.edge;
                if steep > 0.0 && distance < 0.5 {
                    let outwards = to_node.transpose() * group.slope(at);
                    let outwards = outwards / outwards.length().max(0.0001);
                    let far = (1.0 - steep.min(1.0)) * look.edge * look.reach / self.scale;
                    let from_edge = (-distance).max(0.0) / self.scale;
                    let place = p + outwards * (from_edge + far.min(look.edge / self.scale));
                    let mirrored = sample(image, place).truncate() * color.w;
                    let away = smoothstep(0.0, 1.0, outwards.dot(SHINE));
                    let amount = look.amount * steep.min(1.0) * away;
                    color = color.truncate().lerp(mirrored, amount).extend(color.w);
                }
            }
            if let Some(glass) = backdrop.glass.as_ref().filter(|g| g.light > 0.0) {
                behind = self.in_glass(glass, behind, p, -distance / self.scale);
            }
            color += behind * coverage * (1.0 - color.w);
        }
        if let Some(glass) = backdrop.glass.as_ref().filter(|g| g.shadow > 0.0)
            && coverage < 1.0
        {
            let reach = glass.shadow * self.scale;
            let distance = group.distance(at - vec2(0.0, 0.25 * reach));
            let left = (1.0 - distance / reach).clamp(0.0, 1.0);
            color += black * 0.42 * left * left * (1.0 - coverage) * (1.0 - color.w);
        }
        if self.reflection.is_some_and(|(look, _)| look.bubble > 0.0) && distance < 0.5 {
            color = self.in_bubble(p, at, distance, color);
        }
        color
    }

    /// How much of the shadow is at a place, if it is only on what is there already
    pub fn atop(&self, p: Vec2) -> Option<Vec4> {
        let (shadow, _) = self.shadow.filter(|(s, _)| s.is_atop)?;
        let amount = self.shadow_at(p) * self.group.opacity;
        Some(shadow.color.truncate().extend(amount))
    }

    fn shadow_at(&self, p: Vec2) -> f32 {
        let Some((shadow, image)) = self.shadow else {
            return 0.0;
        };
        let at = p - shadow.at.0;
        let size = shadow.at.1;
        if at.min_element() < 0.0 || at.x > size.x || at.y > size.y {
            return 0.0;
        }
        shadow.color.w * bilinear(image, in_blurred(at, size, image)).w
    }

    /// The color at a place, which is multiplied by its alpha
    pub fn at(&self, p: Vec2) -> Vec4 {
        let group = self.group;
        if group.emerge <= 0.0 || group.opacity <= 0.0 {
            return Vec4::ZERO;
        }
        let mut color;
        if let Some(curl) = &group.curl {
            color = self.curled(curl, p);
        } else if group.emerge < 1.0 {
            let Some((place, lean)) = group.emerging(p) else {
                return Vec4::ZERO;
            };
            color = self.content(place);
            let distance = group.distance(group.to_node.transform_point2(place));
            let gloss = (-((lean - 0.42) / 0.13).powi(2)).exp() * smoothstep(0.0, 0.42, lean);
            let strength = if group.is_light { 0.3 } else { 0.06 };
            let flat = if group.is_emerge_flat { 0.0 } else { 1.0 };
            let light = flat * strength * gloss * (0.5 - distance).clamp(0.0, 1.0);
            let rgb = color.truncate() * (1.0 - 0.6 * lean) + light * color.w;
            color = rgb.min(Vec3::splat(color.w)).extend(color.w);
            let is_shadow = smoothstep(1.0, 2.0, distance);
            color *= 1.0 + (smoothstep(0.0, 0.8, group.emerge) - 1.0) * is_shadow;
        } else {
            color = self.content(p);
        }
        if group.clips_corners {
            let at = group.to_node.transform_point2(p);
            color *= (0.5 - group.distance(at) / self.scale).clamp(0.0, 1.0);
        }
        let (inner, width) = group.inner;
        if inner.w > 0.0 && color.w > 0.0 {
            let line = inner.w * color.w * edge(self.around(p, width));
            color = color
                .xyz()
                .lerp(inner.xyz() * color.w, line)
                .extend(color.w);
        }
        if let Some((backdrop, image)) = self.backdrop {
            color = self.with_backdrop(backdrop, image, p, color);
        }
        let (outer, width) = group.outer;
        if outer.w > 0.0 && color.w < 1.0 {
            let line = outer.w * edge(self.around(p, width));
            color += outer.truncate().extend(1.0) * line * (1.0 - color.w);
        }
        if let Some((shadow, _)) = self.shadow
            && !shadow.is_atop
            && color.w < 1.0
        {
            let amount = self.shadow_at(p);
            color += multiplied(shadow.color.truncate().extend(amount)) * (1.0 - color.w);
        }
        if let Some((shadow, image)) = self.shadow
            && shadow.glow > 0.0
        {
            let (at, size) = (p - shadow.at.0, shadow.at.1);
            if at.min_element() >= 0.0 && at.x <= size.x && at.y <= size.y {
                let blurred = bilinear(image, in_blurred(at, size, image)).truncate();
                color = color.truncate().lerp(blurred, shadow.glow).extend(color.w);
            }
        }
        color * group.opacity
    }
}
