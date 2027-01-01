//! The icon of an app, in a file as the system wants it. Both kinds of files can have pictures as PNG in them, which is how we have them.

use std::path::Path;

use image::imageops::{self, FilterType};
use image::{ImageFormat, Rgba, Rgba32FImage, RgbaImage};

use crate::Result;
use crate::apps::{App, folders};

/// Our icons, in folders such as `48x48/byo`
const THEME: &str = "assets/nudge/icons/Nudge";

/// Pictures in an `.icns`, by their sizes. There are names for large pixels, too, which are also used on other screens.
const APPLE: [(&[u8; 4], u32); 7] = [
    (b"ic11", 32),
    (b"ic12", 64),
    (b"ic07", 128),
    (b"ic13", 256),
    (b"ic08", 256),
    (b"ic14", 512),
    (b"ic09", 512),
];

/// Those with one color, in folders such as `byo`
const SYMBOLS: &str = "assets/nudge/flat/icons/NudgeFlat/symbolic";

/// The folders for Android, with how many pixels one of its units has in them
const DENSITIES: [(&str, f32); 5] = [
    ("mdpi", 1.0),
    ("hdpi", 1.5),
    ("xhdpi", 2.0),
    ("xxhdpi", 3.0),
    ("xxxhdpi", 4.0),
];

/// How large an adaptive icon is, of which launchers cut off the edges in a shape of their own
const ADAPTIVE: f32 = 108.0;

/// Nothing is ever cut off in a circle with this radius.
const SAFE: f32 = 33.0;

/// Icons would look larger than others if they were larger than this.
const LARGEST: f32 = 52.0;

/// What is fainter than this is a shadow.
const SOLID: f32 = 0.16;

const WINDOWS: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

/// A picture of an app in this size. Without `./build.sh`, there are none.
fn picture(root: &Path, app: &App, size: u32) -> Option<Vec<u8>> {
    let groups = folders(&root.join(THEME).join(format!("{size}x{size}"))).ok()?;
    let name = format!("{}.png", app.icon);
    groups
        .iter()
        .find_map(|group| std::fs::read(group.join(&name)).ok())
}

fn ico(pictures: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let count = pictures.len() as u16;
    let mut all = Vec::new();
    for part in [0, 1, count] {
        all.extend(part.to_le_bytes());
    }
    let mut at = 6 + 16 * pictures.len();
    for (size, data) in pictures {
        // 0 is 256.
        let side = (size % 256) as u8;
        all.extend([side, side, 0, 0, 1, 0, 32, 0]);
        all.extend((data.len() as u32).to_le_bytes());
        all.extend((at as u32).to_le_bytes());
        at += data.len();
    }
    pictures.iter().for_each(|(_, data)| all.extend(data));
    all
}

fn icns(pictures: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let size: usize = pictures.iter().map(|(_, data)| 8 + data.len()).sum();
    let mut all = b"icns".to_vec();
    all.extend((8 + size as u32).to_be_bytes());
    for (kind, data) in pictures {
        all.extend(*kind);
        all.extend((8 + data.len() as u32).to_be_bytes());
        all.extend(data);
    }
    all
}

/// Write an `.ico` or `.icns`. Returns whether there is an icon.
pub fn write(root: &Path, app: &App, to: &Path) -> Result<bool> {
    let data = if to.extension().is_some_and(|e| e == "ico") {
        let all = WINDOWS.iter();
        let all: Vec<_> = all
            .filter_map(|s| Some((*s, picture(root, app, *s)?)))
            .collect();
        (!all.is_empty()).then(|| ico(&all))
    } else {
        let all = APPLE.iter();
        let all: Vec<_> = all
            .filter_map(|(kind, s)| Some((*kind, picture(root, app, *s)?)))
            .collect();
        (!all.is_empty()).then(|| icns(&all))
    };
    let Some(data) = data else {
        return Ok(false);
    };
    crate::write(to, data)?;
    Ok(true)
}

/// Where something can be seen in a picture: its middle, and how large one of its pixels may be in units of Android
fn fit(picture: &Rgba32FImage) -> Option<(f32, f32, f32)> {
    let solid = || {
        let all = picture.enumerate_pixels();
        all.filter(|(_, _, p)| p[3] >= SOLID)
            .map(|(x, y, _)| (x as f32 + 0.5, y as f32 + 0.5))
    };
    let mut sides = [f32::MAX, f32::MAX, 0.0_f32, 0.0_f32];
    for (x, y) in solid() {
        sides = [
            sides[0].min(x),
            sides[1].min(y),
            sides[2].max(x),
            sides[3].max(y),
        ];
    }
    let [left, top, right, bottom] = sides;
    if right < left {
        return None;
    }
    let (x, y) = ((left + right) / 2.0, (top + bottom) / 2.0);
    let far = solid().map(|(a, b)| (a - x).hypot(b - y));
    let far = far.fold(0.0, f32::max) + 1.0;
    let side = (right - left).max(bottom - top) + 1.0;
    Some((x, y, (SAFE / far).min(LARGEST / side)))
}

/// The picture in the middle of a larger one without a background, as Android wants it
fn adaptive(picture: &Rgba32FImage, (x, y, scale): (f32, f32, f32), density: f32) -> RgbaImage {
    let scale = scale * density;
    let size = |n: u32| ((n as f32 * scale).round() as u32).max(1);
    // See-through pixels must not count with their color.
    let mut small = picture.clone();
    for Rgba([r, g, b, a]) in small.pixels_mut() {
        for c in [r, g, b] {
            *c *= *a;
        }
    }
    let (width, height) = (size(picture.width()), size(picture.height()));
    let small = imageops::resize(&small, width, height, FilterType::CatmullRom);
    let side = (ADAPTIVE * density).round();
    let (left, top) = (side / 2.0 - x * scale, side / 2.0 - y * scale);
    let (left, top) = (left.round() as i64, top.round() as i64);
    let small = RgbaImage::from_fn(width, height, |x, y| {
        let Rgba([r, g, b, a]) = *small.get_pixel(x, y);
        let alpha = a.clamp(0.0, 1.0);
        let byte = |n: f32| (n.clamp(0.0, 1.0) * 255.0).round() as u8;
        let color = |c: f32| if alpha > 0.0 { byte(c / alpha) } else { 0 };
        Rgba([color(r), color(g), color(b), byte(alpha)])
    });
    let mut all = RgbaImage::new(side as u32, side as u32);
    imageops::replace(&mut all, &small, left, top);
    all
}

/// `#rrggbb`
fn color_of(text: &str) -> Option<[f32; 3]> {
    let digits = text.strip_prefix('#').filter(|d| d.len() == 6)?;
    let number = u32::from_str_radix(digits, 16).ok()?;
    Some([16, 8, 0].map(|at| (number >> at & 0xff) as f32 / 255.0))
}

/// What is behind the picture: a pale color that goes with the app, or a strong one if the picture itself is so pale that one wouldn't see
/// it
fn background(picture: &Rgba32FImage, accent: Option<[f32; 3]>) -> String {
    let solid: Vec<[f32; 3]> = picture
        .pixels()
        .filter(|p| p[3] >= 0.5)
        .map(|p| [p[0], p[1], p[2]])
        .collect();
    // Without an accent, the color that the picture has most of. Gray says nothing.
    let mut sum = [0.0; 3];
    let mut weight = 0.01;
    for color in &solid {
        let strength =
            color.iter().copied().fold(0.0, f32::max) - color.iter().copied().fold(1.0, f32::min);
        weight += strength;
        for (sum, c) in sum.iter_mut().zip(color) {
            *sum += c * strength;
        }
    }
    let base = accent.unwrap_or(sum.map(|c| c / weight));
    let mixed = |much: f32| base.map(|c| 1.0 - much + c * much);
    let pale = mixed(0.16);
    let is_hidden = |color: &&[f32; 3]| {
        let far = color.iter().zip(pale).map(|(a, b)| (a - b) * (a - b));
        far.sum::<f32>() < 0.09
    };
    let hidden = solid.iter().filter(is_hidden).count();
    let color = if hidden * 2 > solid.len() {
        mixed(0.8)
    } else {
        pale
    };
    let [r, g, b] = color.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The value of an attribute, which is only good enough for our own files
fn attribute<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!(" {name}=\""))?;
    Some(rest.split_once('"')?.0)
}

/// A drawing with one color as Android has them. Ours are nothing but paths.
fn symbol(svg: &str) -> Option<String> {
    let size = attribute(svg, "viewBox")?.strip_prefix("0 0 ")?;
    let (width, _) = size.split_once(' ').filter(|(w, h)| w == h)?;
    let width: f32 = width.parse().ok()?;
    let tags = svg.split('<').skip(1).filter(|t| !t.starts_with('/'));
    let mut paths = String::new();
    for tag in tags.filter(|t| !t.starts_with("svg")) {
        let data = attribute(tag.strip_prefix("path")?, "d")?;
        paths += &format!(
            "        <path android:fillColor=\"#ff000000\" android:pathData=\"{data}\" />\n"
        );
    }
    // Also its corners are in the circle then.
    let side = SAFE * std::f32::consts::SQRT_2;
    let (scale, start) = (side / width, (ADAPTIVE - side) / 2.0);
    (!paths.is_empty()).then(|| {
        format!(
            "{XML}<vector {ANDROID}\n    android:width=\"{ADAPTIVE}dp\" android:height=\"{ADAPTIVE}dp\"\n    \
             android:viewportWidth=\"{ADAPTIVE}\" android:viewportHeight=\"{ADAPTIVE}\">\n    \
             <group android:scaleX=\"{scale:.4}\" android:scaleY=\"{scale:.4}\" \
             android:translateX=\"{start:.4}\" android:translateY=\"{start:.4}\">\n\
             {paths}    </group>\n</vector>\n"
        )
    })
}

const XML: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n";
const ANDROID: &str = "xmlns:android=\"http://schemas.android.com/apk/res/android\"";

/// Write `@mipmap/app_icon` into the folder for resources of an app for Android. Returns whether there is an icon.
pub fn write_adaptive(root: &Path, app: &App, to: &Path) -> Result<bool> {
    let Some(data) = [512, 256, 128].iter().find_map(|s| picture(root, app, *s)) else {
        return Ok(false);
    };
    let wrong = |e| format!("The icon {} can’t be read: {e}", app.icon);
    let picture = image::load_from_memory_with_format(&data, ImageFormat::Png).map_err(wrong)?;
    let picture = picture.into_rgba32f();
    let Some(place) = fit(&picture) else {
        return Ok(false);
    };
    for (name, density) in DENSITIES {
        let mut data = std::io::Cursor::new(Vec::new());
        let all = adaptive(&picture, place, density);
        all.write_to(&mut data, ImageFormat::Png).map_err(wrong)?;
        let file = to.join(format!("mipmap-{name}/app_picture.png"));
        crate::write(&file, data.into_inner())?;
    }
    let color = background(&picture, color_of(&app.accent));
    let colors = format!(
        "{XML}<resources>\n    <color name=\"app_background\">{color}</color>\n</resources>\n"
    );
    crate::write(&to.join("values/colors.xml"), colors)?;
    let name = format!("{}-symbolic.svg", app.icon);
    let groups = folders(&root.join(SYMBOLS)).unwrap_or_default();
    let found = groups
        .iter()
        .find_map(|group| std::fs::read_to_string(group.join(&name)).ok());
    let mut layers = String::from(
        "    <background android:drawable=\"@color/app_background\" />\n    \
         <foreground android:drawable=\"@mipmap/app_picture\" />\n",
    );
    if let Some(symbol) = found.and_then(|svg| symbol(&svg)) {
        crate::write(&to.join("drawable/app_symbol.xml"), symbol)?;
        layers += "    <monochrome android:drawable=\"@drawable/app_symbol\" />\n";
    }
    let icon = format!("{XML}<adaptive-icon {ANDROID}>\n{layers}</adaptive-icon>\n");
    crate::write(&to.join("mipmap-anydpi/app_icon.xml"), icon)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tall one at the edge of its picture, with a faint shadow
    fn tall() -> Rgba32FImage {
        Rgba32FImage::from_fn(256, 256, |x, y| match (x, y) {
            (0..40, 10..250) => Rgba([1.0, 0.0, 0.0, 1.0]),
            (_, 250..) => Rgba([1.0, 0.0, 0.0, 0.1]),
            _ => Rgba([0.0; 4]),
        })
    }

    #[test]
    fn nothing_is_cut_off_by_a_launcher() {
        let square = Rgba32FImage::from_pixel(200, 200, Rgba([1.0, 0.0, 0.0, 1.0]));
        for picture in [tall(), square] {
            let place = fit(&picture).unwrap();
            for (_, density) in DENSITIES {
                let icon = adaptive(&picture, place, density);
                assert_eq!(icon.width(), (ADAPTIVE * density) as u32);
                let middle = ADAPTIVE * density / 2.0;
                let solid = icon.enumerate_pixels().filter(|(_, _, p)| p[3] > 128);
                let far =
                    solid.map(|(x, y, _)| (x as f32 + 0.5 - middle).hypot(y as f32 + 0.5 - middle));
                let far = far.fold(0.0, f32::max) / density;
                // Nor is it smaller than it has to be.
                assert!((SAFE * 0.75..=SAFE + 1.0).contains(&far), "{far}");
            }
        }
        assert!(fit(&Rgba32FImage::new(9, 9)).is_none());
    }

    #[test]
    fn colors_dont_change_at_edges() {
        let picture = tall();
        let icon = adaptive(&picture, fit(&picture).unwrap(), 1.5);
        let seen = icon.pixels().filter(|p| p[3] > 30);
        for pixel in seen {
            assert!(pixel[0] > 250 && pixel[1] < 5, "{pixel:?}");
        }
    }

    #[test]
    fn a_background_shows_the_icon() {
        let pale = Rgba32FImage::from_pixel(4, 4, Rgba([0.97, 0.95, 0.9, 1.0]));
        assert_eq!(background(&tall(), color_of("#0000ff")), "#d6d6ff");
        assert_eq!(background(&pale, color_of("#0000ff")), "#3333ff");
    }

    #[test]
    fn symbols() {
        let svg = "<svg xmlns=\"x\" viewBox=\"0 0 24 24\" fill=\"currentColor\"><path d=\"M1 2Z\"/></svg>";
        let found = symbol(svg).unwrap();
        assert!(
            found.contains("android:pathData=\"M1 2Z\"") && found.contains("scaleX=\"1.9445\"")
        );
        // Others aren't drawn wrongly, but not at all.
        assert!(symbol(&svg.replace("<path d=\"M1 2Z\"/>", "<circle r=\"2\"/>")).is_none());
        assert!(symbol("nothing").is_none());
    }

    #[test]
    fn files() {
        let ico = ico(&[(16, vec![1, 2]), (256, vec![3])]);
        assert_eq!(ico[..6], [0, 0, 1, 0, 2, 0]);
        assert_eq!(
            ico[6..22],
            [16, 16, 0, 0, 1, 0, 32, 0, 2, 0, 0, 0, 38, 0, 0, 0]
        );
        assert_eq!(
            ico[22..38],
            [0, 0, 0, 0, 1, 0, 32, 0, 1, 0, 0, 0, 40, 0, 0, 0]
        );
        assert_eq!(ico[38..], [1, 2, 3]);
        let icns = icns(&[(b"ic07", vec![9])]);
        assert_eq!(icns, *b"icns\0\0\0\x11ic07\0\0\0\x09\x09");
    }
}
