//! What the numbers in a picture stand for, and how they become light on a screen. See `COLOR.md`.
//!
//! Everything is drawn as light in the primaries of sRGB, where 1 is white, as bright as anything of the desktop. Colors that
//! sRGB doesn't have are below 0 there in one or two parts, and what is brighter than white is above 1.

use std::sync::OnceLock;

use bevy::math::{Mat3, Mat4, Vec2, Vec3};
use half::f16;

/// How bright white is in pictures that say how bright they are, in cd/m². BT.2408 has this for PQ and HLG.
const WHITE: f32 = 203.0;

/// The brightest thing in a picture that doesn't say it, which is so for most
const PEAK: f32 = 1000.0;

/// What 1 is in scRGB
const SCRGB: f32 = 80.0;

/// The most that PQ can say
const PQ: f32 = 10_000.0;

type Primaries = [Vec2; 3];

const SRGB: Primaries = [
    Vec2::new(0.64, 0.33),
    Vec2::new(0.30, 0.60),
    Vec2::new(0.15, 0.06),
];
const DISPLAY_P3: Primaries = [
    Vec2::new(0.68, 0.32),
    Vec2::new(0.265, 0.69),
    Vec2::new(0.15, 0.06),
];
const BT2020: Primaries = [
    Vec2::new(0.708, 0.292),
    Vec2::new(0.170, 0.797),
    Vec2::new(0.131, 0.046),
];
const D65: Vec2 = Vec2::new(0.3127, 0.3290);

/// The matrix from light in these primaries to XYZ, all with a white of D65
fn to_xyz(primaries: &Primaries) -> Mat3 {
    let xyz = |at: Vec2| Vec3::new(at.x / at.y, 1.0, (1.0 - at.x - at.y) / at.y);
    let all = Mat3::from_cols(xyz(primaries[0]), xyz(primaries[1]), xyz(primaries[2]));
    all * Mat3::from_diagonal(all.inverse() * xyz(D65))
}

fn to_srgb(primaries: &Primaries) -> Mat3 {
    to_xyz(&SRGB).inverse() * to_xyz(primaries)
}

/// The `color` of a `buffer`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Space {
    /// Also what nobody knows
    #[default]
    Srgb,
    DisplayP3,
    Pq,
    Hlg,
    /// Light as we draw it
    Linear,
}

impl Space {
    pub fn parse(name: Option<&str>) -> Self {
        match name {
            Some("display-p3") => Self::DisplayP3,
            Some("bt2020-pq") => Self::Pq,
            Some("bt2020-hlg") => Self::Hlg,
            Some("scrgb-linear") => Self::Linear,
            _ => Self::Srgb,
        }
    }

    /// Whether videos in it have their YUV of BT.2020 if they don't say anything else
    pub fn is_bt2020(self) -> bool {
        matches!(self, Self::Pq | Self::Hlg)
    }
}

/// How a picture becomes light on the screen, as in `convert.wgsl`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Toning {
    /// 0 for sRGB, which is left as it is, 1 for its curve, 2 for PQ, 3 for HLG, 4 for light
    pub curve: u32,
    pub primaries: Mat4,
    /// What 1 of the curve is, where 1 is white
    pub light: f32,
    /// How bright the brightest thing in it is, and how bright it can be on the screen
    pub peak: f32,
    pub limit: f32,
    /// What the light of a scene is raised to on this screen, for HLG
    pub gamma: f32,
}

impl Toning {
    /// `white` and `peak` are in cd/m², if a program has said them. `limit` is how bright something can be on the
    /// screen, as a multiple of white.
    pub fn new(space: Space, white: Option<f32>, peak: Option<f32>, limit: f32) -> Self {
        let usable = |v: &f32| v.is_finite() && *v >= 1.0;
        let (white, peak) = (white.filter(usable), peak.filter(usable));
        let limit = limit.max(1.0);
        let primaries = match space {
            Space::Srgb | Space::Linear => Mat3::IDENTITY,
            Space::DisplayP3 => to_srgb(&DISPLAY_P3),
            Space::Pq | Space::Hlg => to_srgb(&BT2020),
        };
        let nits = peak.unwrap_or(PEAK).min(PQ);
        let (curve, light, peak, gamma) = match space {
            Space::Srgb => (0, 1.0, 1.0, 1.0),
            Space::DisplayP3 => (1, 1.0, 1.0, 1.0),
            Space::Pq => {
                let white = white.unwrap_or(WHITE);
                (2, PQ / white, nits / white, 1.0)
            }
            Space::Hlg => {
                // The brighter the display, the more contrast it has, as BT.2100 says.
                let gamma = 1.2 + 0.42 * (nits / PEAK).log10();
                let white = white.unwrap_or(WHITE);
                (3, nits / white, nits / white, gamma.clamp(1.0, 1.5))
            }
            Space::Linear => {
                let white = white.unwrap_or(SCRGB);
                // Anything can be in it, so without a peak, it isn't changed below what the screen can do.
                let peak = peak.map_or(limit, |peak| peak / white);
                (4, SCRGB / white, peak, 1.0)
            }
        };
        Self {
            curve,
            primaries: Mat4::from_mat3(primaries),
            light,
            peak: peak.max(1.0),
            limit,
            gamma,
        }
    }

    /// `light_of` of `convert.wgsl`
    fn light_of(&self, color: Vec3) -> Vec3 {
        let light = match self.curve {
            1 => decode(color),
            2 => {
                let part = color.powf(1.0 / 78.84375);
                let most = (part - 0.8359375).max(Vec3::ZERO);
                (most / (18.851_563 - 18.6875 * part)).powf(1.0 / 0.159_301_76)
            }
            3 => {
                let one = |v: f32| match v {
                    v if v <= 0.5 => v * v / 3.0,
                    v => (((v - 0.559_910_7) / 0.178_832_77).exp() + 0.284_668_92) / 12.0,
                };
                let light = Vec3::new(one(color.x), one(color.y), one(color.z));
                let seen = light.dot(Vec3::new(0.2627, 0.678, 0.0593));
                light * seen.max(0.000001).powf(self.gamma - 1.0)
            }
            _ => color,
        };
        self.primaries.transform_vector3(light * self.light)
    }

    /// The same as `shown` of `convert.wgsl`, for a screen without HDR: the numbers of sRGB for those of a picture
    pub fn shown(&self, color: Vec3) -> Vec3 {
        // Only light can be more than 1, or less than 0.
        let color = match self.curve {
            4 => color,
            _ => color.clamp(Vec3::ZERO, Vec3::ONE),
        };
        let light = self.light_of(color);
        let (high, knee) = (light.max_element(), self.limit * 0.5);
        let toned = if self.peak <= self.limit || high <= knee {
            light
        } else {
            let at = (high - knee) / (self.limit - knee);
            let end = (self.peak - knee) / (self.limit - knee);
            let part = (at * (1.0 + at / (end * end)) / (1.0 + at)).min(1.0);
            light * (knee + (self.limit - knee) * part) / high
        };
        let encoded = |v: f32| bevy::color::Srgba::gamma_function_inverse(v.clamp(0.0, 1.0));
        Vec3::new(encoded(toned.x), encoded(toned.y), encoded(toned.z))
    }
}

/// `color(display-p3 …)` as light: what its numbers stand for, which are encoded as in sRGB
pub fn from_display_p3(encoded: Vec3) -> Vec3 {
    to_srgb(&DISPLAY_P3) * decode(encoded)
}

/// The curve of sRGB, which goes on beyond 0 and 1 on both sides
pub fn decode(encoded: Vec3) -> Vec3 {
    let one = |v: f32| bevy::color::Srgba::gamma_function(v.abs()).copysign(v);
    Vec3::new(one(encoded.x), one(encoded.y), one(encoded.z))
}

/// What is brighter than `most` keeps its color, but gets whiter the brighter it is. The same as `limited` in
/// `reduce.wgsl` and `turn.wgsl`.
fn limited(color: Vec3, most: f32) -> Vec3 {
    let high = color.max_element();
    if high <= most {
        return color;
    }
    (color / high).lerp(Vec3::ONE, 1.0 - most / high) * most
}

fn encode(light: f32) -> u8 {
    let light = light.clamp(0.0, 1.0);
    (bevy::color::Srgba::gamma_function_inverse(light) * 255.0).round() as u8
}

/// The bits of 1. All below them are numbers from 0 to that.
const ONE: u16 = 0x3c00;

/// Pixels of `Rgba16Float` with light, as those of `Rgba8UnormSrgb`. For pictures that others get, which are SDR.
pub fn to_sdr(data: &[u8]) -> Vec<u8> {
    // Nearly all pixels are SDR already, and this is so for millions of them.
    static SHADES: OnceLock<Vec<u8>> = OnceLock::new();
    let shades = SHADES.get_or_init(|| {
        let all = 0..=ONE;
        all.map(|bits| encode(f16::from_bits(bits).to_f32()))
            .collect()
    });
    let mut out = Vec::with_capacity(data.len() / 2);
    for pixel in data.as_chunks::<8>().0 {
        let bits = |i: usize| u16::from_le_bytes([pixel[i * 2], pixel[i * 2 + 1]]);
        let colors = [bits(0), bits(1), bits(2)];
        match colors.iter().all(|c| *c <= ONE) {
            true => out.extend(colors.map(|c| shades[usize::from(c)])),
            false => {
                let light = colors.map(|c| match f16::from_bits(c).to_f32() {
                    v if v.is_nan() => 0.0,
                    v => v.clamp(-1e4, 1e4),
                });
                out.extend(limited(Vec3::from(light), 1.0).to_array().map(encode));
            }
        }
        let alpha = f16::from_bits(bits(3)).to_f32().clamp(0.0, 1.0);
        out.push((alpha * 255.0).round() as u8);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Vec3, b: [f32; 3]) {
        assert!((a - Vec3::from(b)).abs().max_element() < 2e-3, "{a} {b:?}");
    }

    #[test]
    fn white_is_white_everywhere() {
        for primaries in [&SRGB, &DISPLAY_P3, &BT2020] {
            near(to_srgb(primaries) * Vec3::ONE, [1.0; 3]);
        }
        near(from_display_p3(Vec3::ONE), [1.0; 3]);
        // The green of P3 and the red of BT.2020 aren't in sRGB.
        near(from_display_p3(Vec3::Y), [-0.2249, 1.0421, -0.0786]);
        near(to_srgb(&BT2020) * Vec3::X, [1.6605, -0.1246, -0.0182]);
    }

    #[test]
    fn what_programs_say_about_light() {
        let new = |space, white, peak| Toning::new(space, white, peak, 2.0);
        let plain = new(Space::parse(Some("odd")), None, None);
        assert_eq!((plain.curve, plain.primaries), (0, Mat4::IDENTITY));
        let pq = new(Space::Pq, None, None);
        assert!((pq.light * 203.0 - 10_000.0).abs() < 0.1);
        assert!((pq.peak * 203.0 - 1000.0).abs() < 0.1);
        // Nonsense is as if nothing were said.
        assert_eq!(new(Space::Pq, Some(0.0), Some(f32::NAN)), pq);
        assert_eq!(new(Space::Hlg, None, None).gamma, 1.2);
        assert!(new(Space::Hlg, None, Some(4000.0)).gamma > 1.4);
        let linear = new(Space::Linear, None, None);
        assert_eq!((linear.light, linear.peak), (1.0, 2.0));
        let windows = new(Space::Linear, Some(160.0), Some(640.0));
        assert_eq!((windows.light, windows.peak), (0.5, 4.0));
        assert_eq!(Toning::new(Space::Pq, None, None, 0.0).limit, 1.0);
    }

    #[test]
    fn brighter_than_white_gets_white() {
        let same = Vec3::new(1.0, -0.2, 0.5);
        assert_eq!(limited(same, 1.0), same);
        let red = limited(Vec3::new(1.001, 0.0, 0.0), 1.0);
        near(red, [1.0, 0.001, 0.001]);
        let bright = limited(Vec3::new(10.0, 0.0, 0.0), 1.0);
        near(bright, [1.0, 0.9, 0.9]);
        near(limited(Vec3::splat(8.0), 2.0), [2.0; 3]);
    }

    #[test]
    fn pictures_for_others() {
        let pixel = |color: [f32; 4]| color.map(|v| f16::from_f32(v).to_le_bytes()).concat();
        // All numbers of SDR come back.
        for n in 0..=255_u8 {
            let light = bevy::color::Srgba::gamma_function(f32::from(n) / 255.0);
            let data = pixel([light, light, 1.0, 1.0]);
            assert_eq!(to_sdr(&data), [n, n, 255, 255]);
        }
        assert_eq!(to_sdr(&pixel([5.0, 5.0, 5.0, 0.5])), [255, 255, 255, 128]);
        assert_eq!(to_sdr(&pixel([-0.5, 0.0, f32::NAN, 1.0])), [0, 0, 0, 255]);
    }
}
