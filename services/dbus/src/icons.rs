//! Icons, by name, from files, and as pixels.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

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

/// Themes to look in, the best first. All others are supposed to add to `hicolor`.
const THEMES: [&str; 5] = ["hicolor", "Adwaita", "Papirus", "breeze", "gnome"];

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

    fn shrink(self, size: u32) -> Self {
        if self.width.max(self.height) <= size {
            return self;
        }
        let image = image::RgbaImage::from_raw(self.width, self.height, self.rgba);
        let image = image.expect("the size was checked");
        image::DynamicImage::from(image)
            .thumbnail(size, size)
            .into()
    }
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

/// A name, a path or a `file:` URI, and maybe where the app has its own icons.
pub fn load(icon: &str, own: Option<&Path>, size: u32) -> Option<Picture> {
    let path = match icon.strip_prefix("file://") {
        Some(uri) => PathBuf::from(decode_uri(uri)),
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

fn read(path: &Path, size: u32) -> Result<Picture, Box<dyn std::error::Error>> {
    let info = std::fs::metadata(path)?;
    if !info.is_file() || info.len() > MAX_FILE {
        return Err("not a small file".into());
    }
    let data = std::fs::read(path)?;
    if path.extension().is_none_or(|e| e != "svg") {
        let mut reader = image::ImageReader::new(std::io::Cursor::new(&data));
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        reader.limits(limits);
        let image = reader.with_guessed_format()?.decode()?;
        return Ok(Picture::from(image).shrink(size));
    }
    let data = match std::str::from_utf8(&data) {
        Ok(text) if text.contains("ColorScheme-Text") => text.replace(BREEZE.0, BREEZE.1).into(),
        _ => data,
    };
    let tree = usvg::Tree::from_data(&data, &usvg::Options::default(), &Default::default())?;
    let scale = size.min(SIZE) as f32 / tree.size().width().max(tree.size().height());
    let side = |length: f32| (length * scale).round().max(1.0) as u32;
    let (width, height) = (side(tree.size().width()), side(tree.size().height()));
    let mut pixels = tiny_skia::Pixmap::new(width, height).ok_or("too large")?;
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixels.as_mut());
    // These have a single color, which should be that of the text around them.
    let is_symbolic = path.to_string_lossy().contains("symbolic");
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

fn decode_uri(uri: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = uri.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let code = (*first == b'%').then(|| std::str::from_utf8(after.get(..2)?).ok());
        let code = code.flatten().and_then(|c| u8::from_str_radix(c, 16).ok());
        rest = if code.is_some() { &after[2..] } else { after };
        bytes.push(code.unwrap_or(*first));
    }
    String::from_utf8_lossy(&bytes).into_owned()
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
    // The start of a name is the name of something more general.
    let mut names = vec![name];
    let base = name.trim_end_matches("-symbolic");
    names.extend(base.match_indices('-').rev().map(|(i, _)| &base[..i]));
    names.insert(1, base);
    names.into_iter().find_map(|name| {
        find_in(name, &own)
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

fn shared_folders() -> Folders {
    let var = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
    let home = var("HOME").unwrap_or_default();
    let mut roots = vec![var("XDG_DATA_HOME").unwrap_or(format!("{home}/.local/share"))];
    let shared = var("XDG_DATA_DIRS").unwrap_or("/usr/local/share:/usr/share".into());
    roots.extend(shared.split(':').map(str::to_owned));
    let mut all = Folders::new();
    for theme in THEMES {
        for root in &roots {
            all.extend(folders_of(&Path::new(root).join("icons").join(theme)));
        }
    }
    all.extend(roots.iter().map(|r| (Path::new(r).join("pixmaps"), 48)));
    all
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
    fn icons_by_name() {
        let root = std::env::temp_dir().join(format!("byo-icons-{}", std::process::id()));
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
}
