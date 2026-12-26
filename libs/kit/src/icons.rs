//! Icons, by name, from files, and as pixels.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, RwLock};

use image::ImageDecoder;
use resvg::{tiny_skia, usvg};

/// What symbols are drawn with. Nobody says which color is behind them, and this can be seen on
/// dark and light.
const GRAY: u8 = 145;

/// The same in Breeze, which has a color there that others should replace.
const BREEZE: (&str, &str) = ("#232629", "#919191");

/// Icons are shown small. This is enough for a scale of 2.
pub const SIZE: u32 = 64;

/// Pictures that belong to a message can be larger.
pub const LARGE: u32 = 256;

/// The largest file that is read.
const MAX_FILE: u64 = 32 * 1024 * 1024;

/// The longest side of a picture that is read.
const MAX_SIDE: u32 = 16384;

/// The theme that people have chosen, or that of the system until someone says so
static CHOSEN: RwLock<String> = RwLock::new(String::new());
const DEFAULT: &str = "Nudge";

/// Use what `icon-theme` of the `appearance` object says. Returns whether icons are different now.
pub fn set_theme(name: Option<&str>) -> bool {
    let name = name.filter(|n| !n.contains('/') && !n.starts_with('.'));
    let name = name.unwrap_or(DEFAULT);
    let old = chosen();
    if let Ok(mut chosen) = CHOSEN.write() {
        name.clone_into(&mut chosen);
    }
    old != name
}

fn chosen() -> String {
    let name = CHOSEN.read().map(|c| c.clone()).unwrap_or_default();
    if name.is_empty() {
        DEFAULT.to_owned()
    } else {
        name
    }
}

/// Themes to look in after that, the best first. All others are supposed to add to `hicolor`.
const THEMES: [&str; 5] = ["hicolor", "Adwaita", "Papirus", "breeze", "gnome"];

/// For files, it matters that they look alike. So these come first, and one theme is asked for
/// all names before the next.
const FILE_THEMES: [&str; 5] = ["Papirus", "breeze", "Adwaita", "gnome", "hicolor"];

/// Icons up to this size are made sharper, and how much. They are twice as large as they are shown.
const SHARPENED: u32 = 72;
const SHARPER: f32 = 0.7;

#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Picture {
    /// Rows of pixels with or without alpha, as in the hints of notifications.
    pub fn from_rows(
        [width, height, stride]: [i32; 3],
        has_alpha: bool,
        data: &[u8],
    ) -> Option<Self> {
        let [width, height, stride] = [width, height, stride].map(|n| usize::try_from(n).ok());
        let (width, height, stride) = (width?, height?, stride?);
        let channels = if has_alpha { 4 } else { 3 };
        let row = width.checked_mul(channels)?;
        // The last row doesn't have to be complete.
        let length = stride
            .checked_mul(height.checked_sub(1)?)?
            .checked_add(row)?;
        if row == 0 || row > stride || data.len() < length || width.max(height) > 8192 {
            return None;
        }
        let rows = data.chunks(stride).take(height);
        let rgba = rows
            .flat_map(|r| r[..row].chunks_exact(channels))
            .flat_map(|p| [p[0], p[1], p[2], p.get(3).copied().unwrap_or(255)])
            .collect();
        let picture = Self {
            width: width as u32,
            height: height as u32,
            rgba,
        };
        Some(picture.shrink(LARGE))
    }

    /// Alpha, red, green and blue, as in tray icons.
    pub fn from_argb(width: i32, height: i32, data: &[u8]) -> Option<Self> {
        let (width, height) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
        let length = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if length == 0 || data.len() < length || width.max(height) > 8192 {
            return None;
        }
        let pixels = data[..length].as_chunks::<4>().0.iter();
        let rgba = pixels.flat_map(|[a, r, g, b]| [*r, *g, *b, *a]).collect();
        let picture = Self {
            width,
            height,
            rgba,
        };
        Some(picture.shrink(SIZE))
    }

    pub fn shrink(self, size: u32) -> Self {
        if self.width.max(self.height) <= size {
            return self;
        }
        // Colors count as much as one sees of them. Otherwise those of transparent pixels would
        // leave a fringe.
        let pixels = self.rgba.as_chunks::<4>().0.iter();
        let pixels = pixels.flat_map(|pixel| {
            let [r, g, b, a] = pixel.map(|c| f32::from(c) / 255.0);
            [r * a, g * a, b * a, a]
        });
        let image = image::Rgba32FImage::from_raw(self.width, self.height, pixels.collect());
        let image = image.expect("the size was checked");
        let ratio = f64::from(size) / f64::from(self.width.max(self.height));
        let to = |n: u32| ((f64::from(n) * ratio).round() as u32).max(1);
        let (width, height) = (to(self.width), to(self.height));
        let filter = image::imageops::FilterType::Lanczos3;
        let mut image = image::imageops::resize(&image, width, height, filter);
        if size <= SHARPENED {
            image = sharpen(&image);
        }
        let rgba = image.pixels().flat_map(|pixel| {
            let [r, g, b, a] = pixel.0;
            let a = a.clamp(0.0, 1.0);
            let color = [r, g, b].map(|c| if a > 0.0 { c / a } else { 0.0 });
            [color[0], color[1], color[2], a].map(|c| (c * 255.0).round() as u8)
        });
        Self {
            width,
            height,
            rgba: rgba.collect(),
        }
    }
}

/// Lines in small icons are hardly as wide as a pixel, so they need more contrast to be seen.
fn sharpen(image: &image::Rgba32FImage) -> image::Rgba32FImage {
    let at = |x: u32, y: u32, dx: i32, dy: i32| {
        let x = x.saturating_add_signed(dx).min(image.width() - 1);
        let y = y.saturating_add_signed(dy).min(image.height() - 1);
        image.get_pixel(x, y).0
    };
    image::Rgba32FImage::from_fn(image.width(), image.height(), |x, y| {
        // How much it differs from what is around it
        let mut around = [0.0; 4];
        for (dx, dy) in (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy))) {
            let weight = [0.25, 0.125, 0.0625][(i32::abs(dx) + i32::abs(dy)) as usize];
            let pixel = at(x, y, dx, dy);
            (0..4).for_each(|i| around[i] += pixel[i] * weight);
        }
        let pixel = at(x, y, 0, 0);
        image::Rgba([0, 1, 2, 3].map(|i| pixel[i] + (pixel[i] - around[i]) * SHARPER))
    })
}

impl From<image::DynamicImage> for Picture {
    fn from(image: image::DynamicImage) -> Self {
        let image = image.into_rgba8();
        Self {
            width: image.width(),
            height: image.height(),
            rgba: image.into_raw(),
        }
    }
}

/// The icon for a kind of file, or for a folder with a certain name. There always is one.
pub fn of_file(names: &[String], size: u32) -> Picture {
    let is_right = |folder: &Path| {
        let folder = folder.to_string_lossy();
        !folder.contains("symbolic") && ["mime", "places"].iter().any(|p| folder.contains(p))
    };
    let chosen = chosen();
    let themes = std::iter::once(chosen.as_str()).chain(FILE_THEMES);
    let mut themes = themes.map(|t| {
        let mut all = theme(t).as_ref().clone();
        all.retain(|(folder, _)| is_right(folder));
        all
    });
    let mut names = names.iter().filter(|n| !n.contains('/')).peekable();
    let is_folder = names.peek().is_some_and(|n| n.contains("folder"));
    let names: Vec<_> = names.collect();
    let found = themes.find_map(|theme| {
        let path = names.iter().find_map(|name| find_in(name, &theme))?;
        read(&path, size).ok()
    });
    found.unwrap_or_else(|| own_icon(is_folder, &names, size))
}

/// Without any theme, there still are folders and sheets of paper.
fn own_icon(is_folder: bool, names: &[&String], size: u32) -> Picture {
    let is = |part: &str| names.iter().any(|n| n.contains(part));
    let color = match () {
        () if is("image") => "#22c55e",
        () if is("video") => "#a855f7",
        () if is("audio") => "#ec4899",
        () if is("font") => "#f97316",
        () if is("model") => "#14b8a6",
        () if is("package") || is("zip") || is("compressed") => "#eab308",
        () if is("pdf") => "#ef4444",
        () if is("text") || is("json") || is("xml") => "#3b82f6",
        () => "#71717a",
    };
    let shape = match is_folder {
        true => "<path d='M4 14a5 5 0 0 1 5-5h14l6 6h26a5 5 0 0 1 5 5v5H4z' fill='#2f7fd6'/>\
                 <rect x='4' y='20' width='56' height='36' rx='5' fill='#5aa7f2'/>"
            .to_owned(),
        false => format!(
            "<path d='M12 8a5 5 0 0 1 5-5h22l13 13v40a5 5 0 0 1-5 5H17a5 5 0 0 1-5-5z' \
             fill='#e4e4e7'/><path d='M39 3l13 13H43a4 4 0 0 1-4-4z' fill='#a1a1aa'/>\
             <rect x='20' y='28' width='24' height='4' rx='2' fill='{color}'/>\
             <rect x='20' y='37' width='24' height='4' rx='2' fill='{color}'/>\
             <rect x='20' y='46' width='15' height='4' rx='2' fill='{color}'/>"
        ),
    };
    let svg =
        format!("<svg xmlns='http://www.w3.org/2000/svg' width='64' height='64'>{shape}</svg>");
    draw(svg.as_bytes(), size, false).expect("it is valid")
}

/// Draw a file that is a picture. SVG is made as large as asked for, others at most.
pub fn decode(data: &[u8], size: u32) -> Option<Picture> {
    let start = String::from_utf8_lossy(&data[..data.len().min(1024)]).into_owned();
    if start.contains("<svg") || data.starts_with(&[0x1f, 0x8b]) {
        return draw(data, size, false).ok();
    }
    Some(decode_pixels(data).ok()?.shrink(size))
}

/// How wide and high a picture in a file is, without reading all of it
pub fn dimensions(data: &[u8]) -> Option<(u32, u32)> {
    let start = String::from_utf8_lossy(&data[..data.len().min(1024)]).into_owned();
    if start.contains("<svg") || data.starts_with(&[0x1f, 0x8b]) {
        let size = usvg::Tree::from_data(data, &usvg::Options::default(), &Default::default());
        let size = size.ok()?.size().to_int_size();
        return Some((size.width(), size.height()));
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(data));
    let mut decoder = reader.with_guessed_format().ok()?.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    use image::metadata::Orientation as O;
    Some(match decoder.orientation().ok()? {
        O::Rotate90 | O::Rotate270 | O::Rotate90FlipH | O::Rotate270FlipH => (height, width),
        _ => (width, height),
    })
}

/// A name, a path or a `file:` URI, and maybe where the app has its own icons.
pub fn load(icon: &str, own: Option<&Path>, size: u32) -> Option<Picture> {
    let path = match icon.strip_prefix("file://") {
        Some(uri) => PathBuf::from(crate::uri::decode(uri)),
        None if icon.starts_with('/') => icon.into(),
        None => find(icon, own)?,
    };
    match read(&path, size) {
        Ok(picture) => Some(picture),
        Err(e) => {
            tracing::debug!("can't read {}: {e}", path.display());
            None
        }
    }
}

/// An icon by a name that says which set it is from: `sf:arrow.left` for symbols, `fd:go-previous`
/// for those of icon themes, or `mime:image/png` for kinds of files. There can be several of
/// `mime:`. Without a prefix, it is in a theme or a symbol. See `ICONS.md`.
pub fn by_name(name: &str, size: u32) -> Option<Picture> {
    let in_theme = |name: &str| {
        let is_name = !name.contains('/') && !name.starts_with("file:");
        load(name, None, size).filter(|_| is_name)
    };
    match name.split_once(':') {
        Some(("sf", name)) => symbol(name, size),
        Some(("fd", name)) => in_theme(name),
        Some(("mime", _)) => {
            let names = name.split(' ').filter_map(|n| n.strip_prefix("mime:"));
            let names = names.flat_map(|kind| match kind.contains('/') {
                true => crate::types::icons_of(kind),
                false => vec![kind.to_owned()],
            });
            Some(of_file(&names.collect::<Vec<_>>(), size))
        }
        Some(_) => None,
        None => in_theme(name).or_else(|| symbol(name, size)),
    }
}

/// A picture for one of the names of SF Symbols, in `symbols/<theme>/<size>` of the data folders
fn symbol(name: &str, size: u32) -> Option<Picture> {
    if name.is_empty() || name.contains('/') || name.starts_with('.') {
        return None;
    }
    let themes = [chosen(), DEFAULT.to_owned()];
    let roots = || crate::types::data_folders().into_iter().rev();
    let all = themes
        .iter()
        .flat_map(|t| roots().map(move |r| r.join("symbols").join(t)));
    all.into_iter().find_map(|folder| {
        // The smallest that is large enough, or else the largest
        let sizes = std::fs::read_dir(&folder).ok()?.flatten();
        let mut sizes: Vec<u32> = sizes
            .filter_map(|f| f.file_name().to_str()?.parse().ok())
            .collect();
        sizes.sort_by_key(|s| (*s < size, s.abs_diff(size)));
        let files = sizes
            .iter()
            .map(|s| folder.join(s.to_string()).join(format!("{name}.png")));
        files.into_iter().find_map(|f| read(&f, size).ok())
    })
}

fn read(path: &Path, size: u32) -> Result<Picture, Box<dyn std::error::Error>> {
    let info = std::fs::metadata(path)?;
    if !info.is_file() || info.len() > MAX_FILE {
        return Err("not a small file".into());
    }
    let data = std::fs::read(path)?;
    if path.extension().is_none_or(|e| e != "svg") {
        return Ok(decode_pixels(&data)?.shrink(size));
    }
    let data = match std::str::from_utf8(&data) {
        Ok(text) if text.contains("ColorScheme-Text") => text.replace(BREEZE.0, BREEZE.1).into(),
        _ => data,
    };
    // These have a single color, which should be that of the text around them.
    let is_symbolic = path.to_string_lossy().contains("symbolic");
    draw(&data, size.min(SIZE), is_symbolic)
}

fn decode_pixels(data: &[u8]) -> Result<Picture, Box<dyn std::error::Error>> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data));
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    let mut decoder = reader.with_guessed_format()?.into_decoder()?;
    // Cameras save how they were held.
    let turned = decoder.orientation()?;
    let mut image = image::DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(turned);
    Ok(image.into())
}

fn draw(data: &[u8], size: u32, is_symbolic: bool) -> Result<Picture, Box<dyn std::error::Error>> {
    let tree = usvg::Tree::from_data(data, &usvg::Options::default(), &Default::default())?;
    let scale = size as f32 / tree.size().width().max(tree.size().height());
    let side = |length: f32| (length * scale).round().max(1.0) as u32;
    let (width, height) = (side(tree.size().width()), side(tree.size().height()));
    let mut pixels = tiny_skia::Pixmap::new(width, height).ok_or("too large")?;
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixels.as_mut());
    let rgba = pixels.pixels().iter().flat_map(|pixel| {
        let c = pixel.demultiply();
        match is_symbolic {
            true => [GRAY, GRAY, GRAY, c.alpha()],
            false => [c.red(), c.green(), c.blue(), c.alpha()],
        }
    });
    Ok(Picture {
        width,
        height,
        rgba: rgba.collect(),
    })
}

/// Folders with icons, and their size.
type Folders = Vec<(PathBuf, u32)>;

fn find(name: &str, own: Option<&Path>) -> Option<PathBuf> {
    static FOLDERS: OnceLock<Folders> = OnceLock::new();
    if name.is_empty() || name.contains('/') || name.starts_with('.') {
        return None;
    }
    let own = own.map(own_folders).unwrap_or_default();
    let shared = FOLDERS.get_or_init(shared_folders);
    let chosen = theme(&chosen());
    // The start of a name is the name of something more general.
    let mut names = vec![name];
    let base = name.trim_end_matches("-symbolic");
    names.extend(base.match_indices('-').rev().map(|(i, _)| &base[..i]));
    names.insert(1, base);
    names.into_iter().find_map(|name| {
        find_in(name, &own)
            .or_else(|| find_in(name, &chosen))
            .or_else(|| find_in(name, shared))
            .or_else(|| {
                let symbolic = format!("{name}-symbolic");
                find_in(&symbolic, shared)
            })
    })
}

fn find_in(name: &str, folders: &Folders) -> Option<PathBuf> {
    let files = folders.iter().flat_map(|(folder, size)| {
        ["svg", "png"].map(|end| (folder.join(format!("{name}.{end}")), *size))
    });
    let files = files.filter(|(path, _)| path.is_file());
    // The smallest that is large enough, or else the largest.
    let rank = |(_, size): &(PathBuf, u32)| match *size {
        size if size >= SIZE => (0, size),
        size => (1, SIZE - size),
    };
    Some(files.min_by_key(rank)?.0)
}

/// The folders of a theme, wherever they are
fn theme(name: &str) -> Arc<Folders> {
    static KNOWN: LazyLock<Mutex<HashMap<String, Arc<Folders>>>> = LazyLock::new(Mutex::default);
    let mut known = KNOWN.lock().expect("nobody panics with it");
    let found = known.entry(name.to_owned()).or_insert_with(|| {
        // Those of the person come last in the list, and count most.
        let roots = crate::types::data_folders().into_iter().rev();
        let all = roots.flat_map(|r| folders_of(&r.join("icons").join(name)));
        Arc::new(all.collect())
    });
    found.clone()
}

fn shared_folders() -> Folders {
    let all = THEMES.iter().flat_map(|t| theme(t).as_ref().clone());
    let roots = crate::types::data_folders().into_iter().rev();
    all.chain(roots.map(|r| (r.join("pixmaps"), 48))).collect()
}

/// Apps have them in a folder, or in one that is like those of all.
fn own_folders(path: &Path) -> Folders {
    let mut all = vec![(path.to_owned(), 48)];
    all.extend(folders_of(path));
    all.extend(folders_of(&path.join("hicolor")));
    all
}

/// Themes have folders like `48x48/apps`, `scalable/apps` or `apps/48`.
fn folders_of(theme: &Path) -> Folders {
    let inside = |path: &Path| {
        let entries = std::fs::read_dir(path).into_iter().flatten().flatten();
        entries.map(|e| e.path()).filter(|p| p.is_dir())
    };
    let mut all = Vec::new();
    for outer in inside(theme) {
        for inner in inside(&outer) {
            let size = [&outer, &inner].into_iter().find_map(|p| size_of(p));
            all.push((inner, size.unwrap_or(16)));
        }
    }
    // The order that they are read in can be any.
    all.sort();
    all
}

fn size_of(folder: &Path) -> Option<u32> {
    let name = folder.file_name()?.to_str()?;
    if matches!(name, "scalable" | "symbolic") {
        return Some(SIZE);
    }
    let (size, scale) = name.split_once('@').unwrap_or((name, "1"));
    let size: u32 = size.split('x').next()?.parse().ok()?;
    let scale: u32 = scale.trim_end_matches('x').parse().ok()?;
    size.checked_mul(scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixels_in_rows() {
        let rgb = [1, 2, 3, 0, 4, 5, 6];
        let picture = Picture::from_rows([1, 2, 4], false, &rgb).unwrap();
        assert_eq!(picture.rgba, [1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(Picture::from_rows([1, 3, 4], false, &rgb), None);
        assert_eq!(Picture::from_rows([-1, 2, 4], false, &rgb), None);
        assert_eq!(
            Picture::from_rows([i32::MAX, i32::MAX, i32::MAX], true, &rgb),
            None
        );
        assert_eq!(Picture::from_rows([1, 0, 4], false, &rgb), None);
    }

    #[test]
    fn pixels_of_tray_icons() {
        let picture = Picture::from_argb(1, 1, &[9, 1, 2, 3]).unwrap();
        assert_eq!(picture.rgba, [1, 2, 3, 9]);
        assert_eq!(Picture::from_argb(2, 1, &[9, 1, 2, 3]), None);
        let large = Picture::from_argb(128, 64, &[255; 128 * 64 * 4]).unwrap();
        assert_eq!((large.width, large.height), (64, 32));
    }

    #[test]
    fn own_icons() {
        let name = |n: &str| own_icon(n == "folder", &[&n.to_owned()], 64);
        let (folder, image, text) = (name("folder"), name("image-png"), name("text-plain"));
        assert_eq!((folder.width, folder.height), (64, 64));
        assert!(folder != image && image != text);
    }

    #[test]
    fn icons_by_name() {
        let root = std::env::temp_dir().join(format!("byo-kit-{}", std::process::id()));
        let svg = |color| {
            format!(
                "<svg xmlns='http://www.w3.org/2000/svg' width='8' height='4'>\
                 <rect width='8' height='4' fill='{color}'/></svg>"
            )
        };
        for (path, color) in [
            ("16x16/apps/a.svg", "red"),
            ("scalable/apps/a.svg", "lime"),
            ("symbolic/status/mail-new-symbolic.svg", "black"),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, svg(color)).unwrap();
        }
        let load = |name: &str| load(name, Some(&root), SIZE);
        let picture = load("a").unwrap();
        assert_eq!((picture.width, picture.height), (64, 32));
        assert_eq!(picture.rgba[..4], [0, 255, 0, 255], "the larger one");
        assert_eq!(load("a-very-special-one"), Some(picture.clone()));
        assert_eq!(
            load("mail-new-symbolic").unwrap().rgba[..4],
            [GRAY, GRAY, GRAY, 255]
        );
        let uri = format!("file://{}/scalable/%61pps/a.svg", root.display());
        assert_eq!(load(&uri), Some(picture));
        assert_eq!(load("../a"), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn small_icons_are_sharp_and_have_no_fringe() {
        // Red on the left. What is transparent is white, which nobody should see.
        let pixels = (0..64 * 64).flat_map(|i| match i % 64 < 32 {
            true => [255, 0, 0, 255],
            false => [255, 255, 255, 0],
        });
        let picture = Picture {
            width: 64,
            height: 64,
            rgba: pixels.collect(),
        };
        let small = picture.clone().shrink(20);
        assert_eq!((small.width, small.height), (20, 20));
        for [r, g, _, a] in small.rgba.as_chunks::<4>().0 {
            assert!(*a < 8 || (*r > 250 && *g < 5), "{r} {g} {a}");
        }
        let row: Vec<u8> = small.rgba[3..80].iter().step_by(4).copied().collect();
        assert!(
            row[..9].iter().all(|a| *a > 240) && row[11..].iter().all(|a| *a < 15),
            "{row:?}"
        );
        assert_eq!(picture.clone().shrink(64), picture, "it fits already");
    }
}
