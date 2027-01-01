//! What is behind everything: a picture of someone, or our own, which is drawn here.

use std::path::Path;

use crate::icons::Picture;
use image::imageops::FilterType;

/// How a picture gets as large as the screen
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Fit {
    /// It fills the screen, and what doesn't fit is cut off.
    #[default]
    Cover,
    /// All of it can be seen, with a color around it.
    Contain,
    /// In the middle, with a pixel for each of the screen
    Center,
    /// Next to each other, again and again
    Tile,
    /// A painting: all of it can be seen, with a calm border that has a bit of its colors. It only fills the
    /// screen if hardly anything has to be cut off.
    Frame,
}

impl Fit {
    pub fn parse(name: &str) -> Self {
        match name {
            "contain" => Self::Contain,
            "center" => Self::Center,
            "tile" => Self::Tile,
            "frame" => Self::Frame,
            _ => Self::Cover,
        }
    }
}

/// Whether something dark can be seen better on it than something bright.
pub fn is_bright(rgba: &[u8]) -> bool {
    light(rgba) > 150.0
}

/// How bright it is on average, from 0 to 255
pub fn light(rgba: &[u8]) -> f32 {
    // Some pixels say enough.
    let some = rgba.as_chunks::<4>().0.iter().step_by(97);
    let count = some.len().max(1) as f32;
    let light = |[r, g, b, _]: &[u8; 4]| {
        0.299 * f32::from(*r) + 0.587 * f32::from(*g) + 0.114 * f32::from(*b)
    };
    some.map(light).sum::<f32>() / count
}

type Color = [f32; 3];

/// A color as `#rrggbb`
pub fn parse_color(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#').filter(|h| h.len() == 6)?;
    let part = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

/// A picture as large as the screen. `None` if the file can't be shown.
pub fn of_file(path: &Path, size: (u32, u32), fit: Fit, back: [u8; 3]) -> Option<Picture> {
    let reader = image::ImageReader::open(path).ok()?;
    let mut decoder = reader.with_guessed_format().ok()?.into_decoder().ok()?;
    // Photos are often stored on their side.
    let turned = image::ImageDecoder::orientation(&mut decoder).ok();
    let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
    if let Some(turned) = turned {
        image.apply_orientation(turned);
    }
    let (width, height) = size;
    let (fit, back) = match fit {
        Fit::Frame if fills(&image, size) => (Fit::Cover, back),
        Fit::Frame => (Fit::Frame, tinted(back, &image)),
        fit => (fit, back),
    };
    let image = match fit {
        Fit::Cover => image.resize_to_fill(width, height, FilterType::Lanczos3),
        Fit::Contain => image.resize(width, height, FilterType::Lanczos3),
        Fit::Center | Fit::Tile => image,
        Fit::Frame => {
            let (width, height) = framed((image.width(), image.height()), size);
            image.resize(width, height, FilterType::Lanczos3)
        }
    }
    .to_rgba8();
    let [r, g, b] = back;
    let mut all = image::RgbaImage::from_pixel(width, height, image::Rgba([r, g, b, 255]));
    if fit == Fit::Tile {
        image::imageops::tile(&mut all, &image);
    } else {
        let middle = |all: u32, own: u32| (i64::from(all) - i64::from(own)) / 2;
        let at = (middle(width, image.width()), middle(height, image.height()));
        image::imageops::overlay(&mut all, &image, at.0, at.1);
    }
    // Nothing is behind it.
    all.pixels_mut().for_each(|p| p.0[3] = 255);
    Some(image::DynamicImage::from(all).into())
}

/// What a setting says: a file, or one of those that are drawn by code, such as `drawn:bloom`
#[cfg(feature = "scenes")]
pub fn of(
    path: &Path,
    size: (u32, u32),
    fit: Fit,
    back: [u8; 3],
    is_light: bool,
) -> Option<Picture> {
    let drawn = path.to_str().and_then(byo_scenes::walls::of_path);
    match drawn {
        Some(wall) => Some(Picture {
            width: size.0,
            height: size.1,
            rgba: wall.draw(size, is_light),
        }),
        None => of_file(path, size, fit, back),
    }
}

/// How much of the screen a painting with a border has at most in each direction
const FRAMED: f64 = 0.8;
/// How much larger it gets than it is. With more, one would see its pixels.
const LARGER: f64 = 1.5;

/// Whether a painting has almost the shape of the screen, and enough pixels for it
fn fills(image: &image::DynamicImage, (width, height): (u32, u32)) -> bool {
    let ratio = |w: u32, h: u32| f64::from(w) / f64::from(h.max(1));
    let shape = ratio(image.width(), image.height()) / ratio(width, height).max(0.01);
    (0.88..=1.14).contains(&shape) && f64::from(image.width()) * LARGER >= f64::from(width)
}

/// How large a painting of a size is with a border around it
fn framed((width, height): (u32, u32), screen: (u32, u32)) -> (u32, u32) {
    let share = |all: u32, own: u32| f64::from(all) * FRAMED / f64::from(own.max(1));
    let scale = share(screen.0, width).min(share(screen.1, height));
    let scale = scale.min(LARGER);
    let side = |own: u32| (f64::from(own) * scale).round().max(1.0) as u32;
    (side(width), side(height))
}

/// The color of a border, with some of what the picture has on average
fn tinted(back: [u8; 3], image: &image::DynamicImage) -> [u8; 3] {
    let own = image.thumbnail_exact(1, 1).to_rgb8().get_pixel(0, 0).0;
    let one = |i: usize| (f32::from(back[i]) * 0.8 + f32::from(own[i]) * 0.2).round() as u8;
    [one(0), one(1), one(2)]
}

/// Where a cloud of color is, how large, and which color. From 0 to 1 of the screen.
type Cloud = ([f32; 2], f32, Color);

const DARK: (Color, [Cloud; 5]) = (
    [0.055, 0.055, 0.10],
    [
        ([0.12, 0.18], 0.55, [0.20, 0.16, 0.48]),
        ([0.85, 0.10], 0.50, [0.05, 0.27, 0.42]),
        ([0.95, 0.90], 0.60, [0.36, 0.10, 0.34]),
        ([0.35, 1.00], 0.55, [0.04, 0.22, 0.34]),
        ([0.55, 0.50], 0.35, [0.13, 0.11, 0.30]),
    ],
);

const LIGHT: (Color, [Cloud; 5]) = (
    [0.90, 0.92, 0.97],
    [
        ([0.10, 0.15], 0.55, [0.77, 0.78, 0.99]),
        ([0.88, 0.08], 0.50, [0.68, 0.90, 0.97]),
        ([0.95, 0.92], 0.60, [0.99, 0.78, 0.88]),
        ([0.30, 1.00], 0.55, [0.76, 0.95, 0.90]),
        ([0.55, 0.45], 0.35, [0.96, 0.94, 1.00]),
    ],
);

/// Bubbles: where, and how large
const BUBBLES: [([f32; 2], f32); 9] = [
    ([0.80, 0.34], 0.150),
    ([0.655, 0.215], 0.052),
    ([0.90, 0.63], 0.070),
    ([0.70, 0.56], 0.030),
    ([0.17, 0.74], 0.115),
    ([0.29, 0.60], 0.036),
    ([0.075, 0.52], 0.024),
    ([0.46, 0.17], 0.020),
    ([0.53, 0.83], 0.044),
];

fn mix(a: Color, b: Color, t: f32) -> Color {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// All colors of the rainbow, softly
fn film(angle: f32) -> Color {
    [0.0, 2.1, 4.2].map(|shift| 0.62 + 0.38 * (angle + shift).cos())
}

/// Our own picture: soft colors and soap bubbles, as everything else has them.
pub fn own((width, height): (u32, u32), is_light: bool) -> Picture {
    let (back, clouds) = if is_light { LIGHT } else { DARK };
    let (w, h) = (width as f32, height as f32);
    let ratio = w / h.max(1.0);
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let (u, v) = (x as f32 / w, y as f32 / h);
            let mut color = back;
            for ([cx, cy], size, cloud) in clouds {
                let far = ((u - cx).powi(2) + (v - cy).powi(2)) / (size * size);
                color = mix(color, cloud, (-2.2 * far).exp() * 0.9);
            }
            for ([cx, cy], radius) in BUBBLES {
                let (dx, dy) = ((u - cx) * ratio, v - cy);
                let far = (dx * dx + dy * dy).sqrt();
                if far < radius + 0.002 {
                    color = bubble(color, dx, dy, far, radius, h, is_light);
                }
            }
            // Without noise, there would be steps in such soft colors.
            let noise = (noise(x, y) - 0.5) / 255.0;
            rgba.extend(color.map(|c| ((c + noise).clamp(0.0, 1.0) * 255.0).round() as u8));
            rgba.push(255);
        }
    }
    Picture {
        width,
        height,
        rgba,
    }
}

fn bubble(
    below: Color,
    dx: f32,
    dy: f32,
    far: f32,
    radius: f32,
    height: f32,
    is_light: bool,
) -> Color {
    let r = (far / radius).min(1.0);
    let inside = ((radius - far) * height + 0.5).clamp(0.0, 1.0);
    // The film is the strongest at the rim. In the middle, one looks right through it.
    let rim = r.powi(7);
    let color = film(dy.atan2(dx) * 2.0 + r * 3.0 + radius * 40.0);
    let much = if is_light { 0.55 } else { 0.42 };
    let mut out = mix(below, color, rim * much * inside);
    // Light from the upper left, and what of it leaves on the other side
    let side = (-(dx + dy) / radius / std::f32::consts::SQRT_2).clamp(-1.0, 1.0);
    let lit =
        side.max(0.0).powi(2) * r.powi(3) * 0.30 + (-side).max(0.0).powi(3) * r.powi(5) * 0.18;
    out = mix(
        out,
        [1.0; 3],
        lit * inside * if is_light { 1.4 } else { 0.8 },
    );
    out
}

/// From 0 to 1, always the same for a place
fn noise(x: u32, y: u32) -> f32 {
    let mut n = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    ((n ^ (n >> 12)) & 0xFFFF) as f32 / 65535.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_large_as_the_screen() {
        let path = std::env::temp_dir().join(format!("byo-wallpaper-{}.png", std::process::id()));
        // Red on the left, blue on the right
        let image = image::RgbImage::from_fn(40, 10, |x, _| match x < 20 {
            true => image::Rgb([255, 0, 0]),
            false => image::Rgb([0, 0, 255]),
        });
        image.save(&path).unwrap();
        let at = |fit, x: u32, y: u32| {
            let picture = of_file(&path, (20, 20), fit, [0, 255, 0]).unwrap();
            assert_eq!((picture.width, picture.height), (20, 20));
            let i = (y * 20 + x) as usize * 4;
            [0, 1, 2].map(|c| picture.rgba[i + c] > 128)
        };
        let (red, green, blue) = (
            [true, false, false],
            [false, true, false],
            [false, false, true],
        );
        assert_eq!((at(Fit::Cover, 1, 1), at(Fit::Cover, 18, 18)), (red, blue));
        assert_eq!(
            (at(Fit::Contain, 1, 1), at(Fit::Contain, 1, 10)),
            (green, red)
        );
        assert_eq!(
            (at(Fit::Center, 1, 0), at(Fit::Center, 18, 10)),
            (green, blue)
        );
        assert_eq!(at(Fit::Tile, 1, 19), red);
        std::fs::write(&path, "nothing").unwrap();
        assert!(of_file(&path, (20, 20), Fit::Cover, [0; 3]).is_none());
        std::fs::remove_file(path).unwrap();
        assert_eq!(parse_color("#ff8000"), Some([255, 128, 0]));
        assert_eq!(parse_color("red"), None);
    }

    #[test]
    fn paintings_have_a_border() {
        assert_eq!(Fit::parse("frame"), Fit::Frame);
        // It isn't made much larger than it is.
        assert_eq!(framed((100, 50), (1000, 1000)), (150, 75));
        assert_eq!(framed((4000, 3000), (2000, 1000)), (1067, 800));
        let path = std::env::temp_dir().join(format!("byo-painting-{}.png", std::process::id()));
        let save = |width, height| {
            let red = image::RgbImage::from_pixel(width, height, image::Rgb([200, 0, 0]));
            red.save(&path).unwrap();
        };
        let at = |x: usize, y: usize| {
            let picture = of_file(&path, (40, 20), Fit::Frame, [100; 3]).unwrap();
            assert_eq!((picture.width, picture.height), (40, 20));
            [0, 1, 2].map(|c| picture.rgba[(y * 40 + x) * 4 + c])
        };
        save(20, 20);
        assert_eq!((at(0, 0), at(20, 10)), ([120, 80, 80], [200, 0, 0]));
        // Almost as wide as the screen
        save(38, 20);
        assert_eq!(at(0, 0), [200, 0, 0]);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn our_own_is_dark_or_light() {
        let bright = |is_light| {
            let picture = own((64, 36), is_light);
            assert_eq!(picture.rgba.len(), 64 * 36 * 4);
            assert_eq!(is_bright(&picture.rgba), is_light);
            let sum: usize = picture.rgba.iter().map(|c| usize::from(*c)).sum();
            sum / picture.rgba.len()
        };
        assert!(bright(false) < 110 && bright(true) > 200);
    }
}
