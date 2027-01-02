//! Icons, by name, from files, and as pixels.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, RwLock};

use byo::Prop;
use image::ImageDecoder;
use resvg::{tiny_skia, usvg};

use crate::links;
use crate::props::get;

/// What symbols are drawn with. Nobody says which color is behind them, and this can be seen on
/// dark and light.
const GRAY: u8 = 145;

/// Themes for KDE have a color with this name there, which others should replace.
const KDE_TEXT: &str = ".ColorScheme-Text";

/// Icons are shown small. This is enough for a scale of 2.
pub const SIZE: u32 = 64;

/// Pictures that belong to a message can be larger.
pub const LARGE: u32 = 256;

/// The largest file that is read.
const MAX_FILE: u64 = 32 * 1024 * 1024;

/// SVG can be drawn as large as anyone wants.
const MOST_DRAWN: u32 = 1024;

/// The longest side of a picture that is read.
const MAX_SIDE: u32 = 16384;

/// The theme that people have chosen, or that of the system until someone says so
static CHOSEN: RwLock<String> = RwLock::new(String::new());
const DEFAULT: &str = "Nudge";
/// Our own theme, which has everything
pub const USUAL: &str = DEFAULT;

/// The same for symbols, such as those in toolbars, which is a choice of its own
static SYMBOLS: RwLock<String> = RwLock::new(String::new());

/// The flat version of our icons
const FLAT: &str = "NudgeFlat";

/// Symbols of one color, that of the text around them
const MONOCHROME: &str = "NudgeMonochrome";

/// The symbols that the system itself has, which are in no files that we could ship
const SYSTEM: &str = "System";

/// Use what the `appearance` object says in `icon-theme` and `symbol-theme`, if it does. Returns whether icons are
/// different now.
pub fn follow(look: &[Prop]) -> bool {
    let set = |name: &str, chosen: &RwLock<String>| {
        let new = get(look, name).filter(|n| !n.contains('/') && !n.starts_with('.'));
        let old = name_in(chosen);
        if let (Some(new), Ok(mut chosen)) = (new, chosen.write()) {
            new.clone_into(&mut chosen);
        }
        old != name_in(chosen)
    };
    // Both have to be set, whatever the first one says.
    let is_new = [set("icon-theme", &CHOSEN), set("symbol-theme", &SYMBOLS)];
    is_new.contains(&true)
}

/// What the theme for apps and files is called that people have chosen
pub fn chosen() -> String {
    name_in(&CHOSEN)
}

/// What the theme for symbols is called that people have chosen
pub fn chosen_symbols() -> String {
    name_in(&SYMBOLS)
}

thread_local! {
    /// The names of other themes for this thread, see [`with_themes`]
    static INSTEAD: RefCell<[Option<String>; 2]> = const { RefCell::new([None, None]) };
}

/// Find icons in other themes than those that people have chosen, to show what these look like. The first one is for apps
/// and files, and the second for symbols. This is only so in `f`, and what that does in the same thread.
pub fn with_themes<T>(themes: &[Option<String>; 2], f: impl FnOnce() -> T) -> T {
    let is_name = |n: &&String| !n.contains('/') && !n.starts_with('.');
    let themes = themes
        .each_ref()
        .map(|t| t.as_ref().filter(is_name).cloned());
    let old = INSTEAD.replace(themes);
    let result = f();
    INSTEAD.set(old);
    result
}

fn name_in(chosen: &RwLock<String>) -> String {
    let at = usize::from(std::ptr::eq(chosen, &SYMBOLS));
    if let Some(name) = INSTEAD.with_borrow(|all| all[at].clone()) {
        return name;
    }
    let name = chosen.read().map(|c| c.clone()).unwrap_or_default();
    if name.is_empty() {
        DEFAULT.to_owned()
    } else {
        name
    }
}

/// What a theme says about itself in its `index.theme`
#[derive(Debug, Default, PartialEq)]
struct Index {
    /// Those that have what it doesn't, the best first
    inherits: Vec<String>,
}

impl Index {
    fn parse(text: &str) -> Self {
        // Other groups are about its folders.
        let lines = text.lines().skip_while(|l| l.trim() != "[Icon Theme]");
        let lines = lines.skip(1).take_while(|l| !l.starts_with('['));
        let mut index = Self::default();
        for (name, value) in lines.filter_map(|l| l.split_once('=')) {
            if name.trim() == "Inherits" {
                let names = value.split(',').map(str::trim);
                let is_name = |n: &&str| !n.is_empty() && !n.contains('/') && !n.starts_with('.');
                index.inherits = names.filter(is_name).map(str::to_owned).collect();
            }
        }
        index
    }

    fn of(theme: &str) -> Arc<Self> {
        static KNOWN: LazyLock<Mutex<HashMap<String, Arc<Index>>>> = LazyLock::new(Mutex::default);
        let mut known = KNOWN.lock().expect("nobody panics with it");
        let found = known.entry(theme.to_owned()).or_insert_with(|| {
            let mut roots = crate::types::data_folders().into_iter().rev();
            let read = |root: PathBuf| {
                let path = root.join("icons").join(theme).join("index.theme");
                std::fs::read_to_string(path).ok()
            };
            let text = roots.find_map(read).unwrap_or_default();
            Arc::new(Self::parse(&text))
        });
        found.clone()
    }
}

/// Whether a theme for apps has symbols in the same style, in several colors
pub fn is_our_theme(theme: &str) -> bool {
    [DEFAULT, FLAT].contains(&theme)
}

/// Whether people have chosen symbols of one color, that of the text around them
pub fn is_monochrome() -> bool {
    let name = chosen_symbols();
    let is_symbolic = |(folder, _): &(PathBuf, u32)| folder.ends_with("symbolic");
    name == MONOCHROME || system_symbols().is_some() || symbols(&name).iter().any(is_symbolic)
}

/// The theme that symbols are from, if it isn't one of ours, but one of freedesktop.org. What it lacks is as in ours with one color.
fn system_symbols() -> Option<String> {
    Some(chosen_symbols()).filter(|name| !name.starts_with(DEFAULT) && symbols(name).is_empty())
}

/// Where such a theme has one of these names of an icon, such as `sf:plus fd:list-add`. Those that the program gives count more than
/// what we think is the same.
fn system_symbol(names: &str, size: u32) -> Option<PathBuf> {
    let themes: Vec<_> = chain_of(system_symbols()?)
        .iter()
        .map(|t| theme(t))
        .collect();
    let names = names.split(' ');
    let own = names.clone().filter_map(|n| n.strip_prefix("fd:"));
    let same: Vec<String> = names
        .filter(|n| n.starts_with("sf:"))
        .flat_map(byo_symbols::of)
        .collect();
    let same = same.iter().filter_map(|n| n.strip_prefix("fd:"));
    let is_symbol = |path: &PathBuf| {
        let name = path.file_stem().and_then(|n| n.to_str());
        name.is_some_and(|n| n.ends_with("-symbolic")) || is_action(path)
    };
    own.chain(same).find_map(|name| {
        let name = name.trim_end_matches("-symbolic");
        let names = [format!("{name}-symbolic"), name.to_owned()];
        themes.iter().find_map(|theme| {
            let mut files = names.iter().filter_map(|n| find_in(n, theme, size));
            files.find(is_symbol)
        })
    })
}

/// Whether a file of a theme is for what one can do
fn is_action(path: &Path) -> bool {
    path.parent().and_then(context_of).as_deref() == Some("actions")
}

/// The theme that people have chosen, and those that it builds on
fn chain() -> Vec<String> {
    chain_of(chosen())
}

fn chain_of(first: String) -> Vec<String> {
    const MOST: usize = 16;
    let mut all = vec![first];
    let mut at = 0;
    while at < all.len() && all.len() < MOST {
        // What comes after ours is in `THEMES`, as is `hicolor`.
        if all[at] != DEFAULT {
            for name in &Index::of(&all[at]).inherits {
                if name != "hicolor" && !all.contains(name) {
                    all.push(name.clone());
                }
            }
        }
        at += 1;
    }
    // Also if it couldn't be fetched
    if all[0] == FLAT && !all.iter().any(|t| t == DEFAULT) {
        all.push(DEFAULT.to_owned());
    }
    all
}

/// Whether the theme that people have chosen has an icon by this very name, or one that it builds on, except for ours
pub fn has_own(name: &str) -> bool {
    let all = chain();
    let mut own = all.iter().take_while(|t| *t != DEFAULT);
    !name.contains('/') && own.any(|t| find_in(name, &theme(t), SIZE).is_some())
}

/// Themes to look in after that, the best first. All others are supposed to add to `hicolor`.
const THEMES: [&str; 5] = ["hicolor", "Adwaita", "Papirus", "breeze", "gnome"];

/// For files, it matters that they look alike. So these come first, and one theme is asked for
/// all names before the next.
const FILE_THEMES: [&str; 5] = ["Papirus", "breeze", "Adwaita", "gnome", "hicolor"];

/// How large our symbols are that are made flat, at least
const FLATTENED: u32 = 128;

/// How much one sees of what was light in them
const LIGHT: f32 = 0.3;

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

    /// As a file. `None` if the pixels aren't as many as they should be.
    pub fn to_png(&self) -> Option<Vec<u8>> {
        let mut data = Vec::new();
        let kind = image::ExtendedColorType::Rgba8;
        if self.rgba.len() as u64 != u64::from(self.width) * u64::from(self.height) * 4 {
            return None;
        }
        let encoder = image::codecs::png::PngEncoder::new(&mut data);
        image::ImageEncoder::write_image(encoder, &self.rgba, self.width, self.height, kind)
            .ok()?;
        Some(data)
    }

    /// Whether it only has the gray of symbols that should have the color of the text around them
    pub fn is_one_color(&self) -> bool {
        let mut seen = self.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 0);
        seen.clone().next().is_some() && seen.all(|p| p[..3] == [GRAY; 3])
    }

    /// The same shape in one color
    pub fn painted(mut self, color: [u8; 3]) -> Self {
        for pixel in self.rgba.as_chunks_mut::<4>().0 {
            pixel[..3].copy_from_slice(&color);
        }
        self
    }

    /// A flat symbol from one of ours, which look as if they were lit. Those of a single bold color, such as arrows, become
    /// their shape. In others, what is light can be seen less than what is dark, so there still is a clock with hands.
    fn in_one_color(mut self) -> Self {
        let color = |p: &[u8; 4]| [p[0], p[1], p[2]].map(|c| f32::from(c) / 255.0);
        let light = |[r, g, b]: [f32; 3]| 0.299 * r + 0.587 * g + 0.114 * b;
        // How far a color is from gray, and where to
        let away = |c: [f32; 3]| c.map(|n| n - c.iter().sum::<f32>() / 3.0);
        let length = |c: [f32; 3]| c.iter().map(|n| n * n).sum::<f32>().sqrt().max(1e-3);
        let pixels = self.rgba.as_chunks::<4>().0;
        // Without shadows
        let solid: Vec<_> = pixels.iter().filter(|p| p[3] > 153).map(color).collect();
        let mut sum = [0.0; 3];
        for c in &solid {
            away(*c).iter().zip(&mut sum).for_each(|(n, s)| *s += n);
        }
        let is_bold = |c: &&[f32; 3]| {
            let (most, least) = (
                c.iter().copied().fold(0.0, f32::max),
                c.iter().copied().fold(1.0, f32::min),
            );
            let own = away(**c);
            let along: f32 = own.iter().zip(sum).map(|(a, b)| a * b).sum();
            most - least > most * 0.42 && along > 0.85 * length(own) * length(sum)
        };
        let is_single = solid.iter().filter(is_bold).count() as f32 > solid.len() as f32 * 0.93;
        let mut lights: Vec<f32> = solid.iter().map(|c| light(*c)).collect();
        lights.sort_by(f32::total_cmp);
        let at = |share: f32| lights.get((lights.len() as f32 * share) as usize).copied();
        let (dark, bright) = (at(0.08).unwrap_or(0.0), at(0.92).unwrap_or(0.0));
        let is_even = is_single || bright - dark < 0.12;
        for pixel in self.rgba.as_chunks_mut::<4>().0 {
            let old = *pixel;
            let shape = ((f32::from(old[3]) / 255.0 - 0.35) / 0.3).clamp(0.0, 1.0);
            let much = match is_even {
                true => 0.0,
                false => ((light(color(&old)) - dark) / (bright - dark) - 0.45) / 0.25,
            };
            let alpha = shape * (1.0 - (1.0 - LIGHT) * much.clamp(0.0, 1.0));
            *pixel = [GRAY, GRAY, GRAY, (alpha * 255.0).round() as u8];
        }
        self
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
    let found = files_of_kind(names, size).find_map(|path| {
        // It has a box for everything that has something in it, but few archives are packages.
        let own =
            (is_archive(names) && is_ours(&path)).then(|| colored_symbol("sf:doc.zipper", size));
        own.flatten().or_else(|| read(&path, size).ok())
    });
    found.unwrap_or_else(|| {
        let names: Vec<_> = names.iter().filter(|n| !n.contains('/')).collect();
        let is_folder = names.first().is_some_and(|n| n.contains("folder"));
        own_icon(is_folder, &names, size)
    })
}

/// Whether a file is of Nudge
fn is_ours(path: &Path) -> bool {
    path.iter().any(|part| part == DEFAULT)
}

/// Whether these names of an icon are for files such as `.zip` and `.tar.gz`
fn is_archive(names: &[String]) -> bool {
    const KINDS: [&str; 11] = [
        "zip",
        "gzip",
        "bzip",
        "bzip2",
        "xz",
        "zstd",
        "7z",
        "rar",
        "tar",
        "compress",
        "compressed",
    ];
    let first = names.iter().find(|n| !n.contains('/'));
    first.is_some_and(|name| {
        name.starts_with("application-") && name.split(['-', '.']).any(|p| KINDS.contains(&p))
    })
}

/// Whether a folder of a theme has icons of files
pub fn is_for_files(folder: &Path) -> bool {
    let folder = folder.to_string_lossy();
    !folder.contains("symbolic") && ["mime", "places"].iter().any(|p| folder.contains(p))
}

/// The icon in each theme that has one, the best theme first
fn files_of_kind(names: &[String], size: u32) -> impl Iterator<Item = PathBuf> {
    let names: Vec<_> = names.iter().filter(|n| !n.contains('/')).collect();
    themes_for_files().into_iter().filter_map(move |name| {
        let mut all = theme(&name).as_ref().clone();
        all.retain(|(folder, _)| is_for_files(folder));
        names.iter().find_map(|name| find_in(name, &all, size))
    })
}

fn with_chosen(others: &[&str]) -> Vec<String> {
    let mut all = chain();
    for other in others {
        if !all.iter().any(|t| t == other) {
            all.push((*other).to_owned());
        }
    }
    all
}

/// The themes that icons are looked for in, in this order
pub fn themes() -> Vec<String> {
    with_chosen(&THEMES)
}

/// The same for icons of files
pub fn themes_for_files() -> Vec<String> {
    with_chosen(&FILE_THEMES)
}

/// The same for symbols
pub fn themes_of_symbols() -> Vec<String> {
    let mut all = Vec::new();
    all.extend(system_symbols().is_none().then(chosen_symbols));
    // What another theme lacks should have one color, too.
    for (name, counts) in [(MONOCHROME, is_monochrome()), (DEFAULT, true)] {
        if counts && !all.iter().any(|t| t == name) {
            all.push(name.to_owned());
        }
    }
    all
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
        Some(uri) if cfg!(windows) => crate::uri::to_path(uri)?,
        Some(uri) => PathBuf::from(crate::uri::decode(uri)),
        None if Path::new(icon).is_absolute() => icon.into(),
        None => find(icon, own, size)?,
    };
    match read(&path, size) {
        Ok(picture) => Some(picture),
        Err(e) => {
            tracing::debug!("can't read {}: {e}", path.display());
            None
        }
    }
}

/// A symbol of the system, of which only the shape counts
fn of_system(names: &str, size: u32) -> Option<Picture> {
    #[cfg(target_vendor = "apple")]
    let picture = decode(&crate::sf_symbols::draw(names, size)?, size);
    #[cfg(not(target_vendor = "apple"))]
    let picture = decode(crate::windows_symbols::draw(names)?.as_bytes(), size);
    Some(picture?.painted([GRAY; 3]))
}

/// An icon by a name that says which set it is from: `sf:arrow.left`, `md:arrow_back` and `fluent:Back` for symbols, `fd:go-previous`
/// for those of icon themes, or `mime:image/png` for kinds of files. There can be several of
/// `mime:`, and others after one for a symbol (see [`byo_symbols::spelled_out`]), which only count if symbols are from a theme that doesn't know these. Without a
/// prefix, it is in a theme or a symbol. See `ICONS.md`.
pub fn by_name(name: &str, size: u32) -> Option<Picture> {
    let in_theme = |name: &str| {
        let is_name = !name.contains('/') && !name.starts_with("file:");
        if is_name && let Some(symbol) = instead(name, size) {
            return Some(symbol);
        }
        load(name, None, size).filter(|_| is_name)
    };
    match name.split_once(':') {
        Some(_) if byo_symbols::is_symbol(name) => {
            if chosen_symbols() == SYSTEM
                && let Some(picture) = of_system(name, size)
            {
                return Some(picture);
            }
            let file = system_symbol(name, size);
            let system = file.and_then(|file| read(&file, size).ok());
            system.or_else(|| symbol(&same_symbols(name), size))
        }
        Some(("fd", name)) => in_theme(name),
        Some(("emoji", text)) => emoji(text, size),
        Some(("mime", _)) => Some(of_file(&kinds_in(name), size)),
        Some(_) => None,
        None => in_theme(name).or_else(|| symbol(&format!("sf:{name}"), size)),
    }
}

/// Our icons for actions are symbols, too. So where people have chosen others for these, this is the one that means the
/// same there.
fn instead(name: &str, size: u32) -> Option<Picture> {
    let system = system_symbol(&format!("fd:{name}"), size).filter(|f| is_action(f));
    if let Some(picture) = system.and_then(|file| read(&file, size).ok()) {
        return Some(picture);
    }
    let symbols = chosen_symbols();
    let path = find(name, None, size)?;
    let is_of = |theme: &str| path.iter().any(|part| part == theme);
    if !is_action(&path) || !(is_of(DEFAULT) || is_of(FLAT)) || is_of(&symbols) {
        return None;
    }
    let name = path.file_stem()?.to_str()?;
    let same = byo_symbols::of(&format!("fd:{name}"));
    let mut same = same.iter().filter(|n| n.starts_with("sf:"));
    same.find_map(|n| symbol(n, size)).or_else(|| {
        let from = if is_monochrome() { DEFAULT } else { &symbols };
        let file = find_in(name, &theme(from), size.max(FLATTENED))?;
        drawn(&file, size)
    })
}

/// An emoji as a picture, which is how Nudge has them. It isn't there without that font. Of two
/// with a `+` between them, the second is around the first, such as a web around a globe.
/// `here` is the globe that shows where someone is.
fn emoji(text: &str, size: u32) -> Option<Picture> {
    let fonts = crate::types::data_folders()
        .into_iter()
        .rev()
        .flat_map(|f| {
            ["fonts/NudgeEmoji.ttf", "fonts/byo-os-nudge/NudgeEmoji.ttf"].map(|n| f.join(n))
        });
    let data = fonts.into_iter().find_map(|f| std::fs::read(f).ok())?;
    let face = ttf_parser::Face::parse(&data, 0).ok()?;
    let draw = |text: &str| {
        let text = match text {
            "here" => globe(jiff::Zoned::now().offset().seconds()),
            text => text,
        };
        let glyph = face.glyph_index(text.chars().next()?)?;
        let image = face.glyph_raster_image(glyph, u16::MAX)?;
        decode(image.data, LARGE)
    };
    let picture = match text.split_once('+') {
        Some((below, above)) => wrap(draw(below)?, &draw(above)?),
        None => draw(text)?,
    };
    Some(picture.shrink(size))
}

/// The side of the world with a time zone, by how many seconds it is ahead of UTC
fn globe(offset: i32) -> &'static str {
    match offset {
        ..-5400 => "🌎",
        // From the Azores to the Gulf
        -5400..=14400 => "🌍",
        _ => "🌏",
    }
}

/// Put a picture around a ball, with its center near the top, with a shadow and a bit lighter.
fn wrap(mut below: Picture, above: &Picture) -> Picture {
    const LIGHTER: f32 = 0.45;
    const SHADOW: (f32, [f32; 3]) = (0.42, [10.0, 30.0, 70.0]);
    /// How far around the ball it reaches from its center, and where that is
    const REACH: f32 = 2.04;
    const TILT: f32 = -0.87;
    const TURN: f32 = 0.26;

    let (wide, high) = (above.width as f32, above.height as f32);
    // What is at a place on the ball, between the pixels. Colors count as much as they can be
    // seen.
    let at = |x: f32, y: f32| {
        let mut sum = [0.0; 4];
        let far = x * x + y * y;
        if far > 1.0 {
            return sum;
        }
        let z = (1.0 - far).sqrt();
        let (x, z) = (
            x * TURN.cos() - z * TURN.sin(),
            x * TURN.sin() + z * TURN.cos(),
        );
        let (y, z) = (
            y * TILT.cos() - z * TILT.sin(),
            y * TILT.sin() + z * TILT.cos(),
        );
        let away = z.clamp(-1.0, 1.0).acos() / REACH / x.hypot(y).max(1e-6);
        let x = (x * away + 1.0) * wide / 2.0 - 0.5;
        let y = (y * away + 1.0) * high / 2.0 - 0.5;
        for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            let (px, py) = (x.floor() + dx, y.floor() + dy);
            if px < 0.0 || py < 0.0 || px >= wide || py >= high {
                continue;
            }
            let share = (1.0 - (x - px).abs()) * (1.0 - (y - py).abs());
            let i = (py as usize * above.width as usize + px as usize) * 4;
            let alpha = f32::from(above.rgba[i + 3]) / 255.0 * share;
            for c in 0..3 {
                let color = f32::from(above.rgba[i + c]);
                sum[c] += (color + (255.0 - color) * LIGHTER) * alpha;
            }
            sum[3] += alpha;
        }
        sum
    };
    // Where the ball is in the picture, without the shadow that it has itself
    let row = below.width as usize;
    let solid = below.rgba.as_chunks::<4>().0.iter().enumerate();
    let solid = solid
        .filter(|(_, p)| p[3] > 250)
        .map(|(i, _)| (i % row, i / row));
    let edges = solid.fold(None, |edges, (x, y)| {
        let (l, t, r, b) = edges.unwrap_or((x, y, x, y));
        Some((l.min(x), t.min(y), r.max(x), b.max(y)))
    });
    let Some((left, top, right, bottom)) = edges else {
        return below;
    };
    let center = (
        (left + right + 1) as f32 / 2.0,
        (top + bottom + 1) as f32 / 2.0,
    );
    let radius = (
        (right - left + 1) as f32 / 2.0,
        (bottom - top + 1) as f32 / 2.0,
    );
    for (i, pixel) in below.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (mut color, mut shade) = ([0.0; 4], 0.0);
        // The edges of what gets thinner at the sides need more than one place.
        for step in 0..9 {
            let x = (i % row) as f32 + ((step % 3) as f32 + 0.5) / 3.0;
            let y = (i / row) as f32 + ((step / 3) as f32 + 0.5) / 3.0;
            let (x, y) = ((x - center.0) / radius.0, (y - center.1) / radius.1);
            let dark = 0.62 + 0.38 * ((1.0 - x * x - y * y).max(0.0).sqrt() * 1.5).min(1.0);
            let here = at(x, y);
            for c in 0..3 {
                color[c] += here[c] * dark / 9.0;
            }
            color[3] += here[3] / 9.0;
            shade += at(x - 0.03, y - 0.035)[3] * SHADOW.0 / 9.0;
        }
        for c in 0..3 {
            let dim = f32::from(pixel[c]) * (1.0 - shade) + SHADOW.1[c] * shade;
            pixel[c] = (dim * (1.0 - color[3]) + color[c]).round() as u8;
        }
    }
    below
}

/// What the icons can be called for all the `mime:` in a name
fn kinds_in(name: &str) -> Vec<String> {
    let kinds = name.split(' ').filter_map(|n| n.strip_prefix("mime:"));
    kinds.flat_map(crate::types::icons_of).collect()
}

/// The file that [`by_name`] reads. `None` if there is no such icon, or if it isn't from a file.
pub fn file_of(name: &str, size: u32) -> Option<PathBuf> {
    let symbol = |name: &str| symbol_files(name, size).iter().find_map(|f| links::file(f));
    let file = match name.split_once(':') {
        Some(_) if byo_symbols::is_symbol(name) => {
            system_symbol(name, size).or_else(|| symbol(&same_symbols(name)))
        }
        Some(("fd", name)) => find(name, None, size),
        Some(("mime", _)) => files_of_kind(&kinds_in(name), size).next(),
        Some(_) => None,
        None => find(name, None, size).or_else(|| symbol(&format!("sf:{name}"))),
    };
    links::file(&file?)
}

/// Of names such as `md:arrow_back sf:arrow.left fd:go-previous`, those of symbols that mean the same as the first. After one of SF
/// Symbols, others are only for when there isn't that one.
fn same_symbols(names: &str) -> String {
    let most = if names.starts_with("sf:") {
        1
    } else {
        usize::MAX
    };
    let names = names.split(' ').take_while(|n| byo_symbols::is_symbol(n));
    names.take(most).collect::<Vec<_>>().join(" ")
}

/// A picture for one of the names of a symbol, in the colors that people have chosen
fn symbol(name: &str, size: u32) -> Option<Picture> {
    if !is_monochrome() {
        return colored_symbol(name, size);
    }
    // What is a line and what is an area can be told better in a large one.
    let mut files = symbol_files(name, size.max(FLATTENED)).into_iter();
    files.find_map(|file| drawn(&file, size))
}

/// A symbol in a file. With one color, those that have several are made flat.
fn drawn(file: &Path, size: u32) -> Option<Picture> {
    if !is_monochrome() || !is_ours(file) {
        return read(file, size).ok();
    }
    let picture = read(file, u32::MAX).ok()?.in_one_color().shrink(size);
    // That it is one color shouldn't depend on rounding.
    Some(picture.painted([GRAY; 3]))
}

/// The picture in `symbols/<theme>/<size>` of the data folders
fn colored_symbol(name: &str, size: u32) -> Option<Picture> {
    let mut files = symbol_files(name, size).into_iter();
    files.find_map(|f| read(&f, size).ok())
}

/// Where a symbol with these names can be, such as `md:arrow_back sf:arrow.left`, the best place first. Any of them in one theme is
/// better than the first one in the next.
fn symbol_files(names: &str, size: u32) -> Vec<PathBuf> {
    let names: Vec<String> = names
        .split(' ')
        .filter_map(byo_symbols::file)
        .flat_map(|name| ["svg", "png"].map(|end| format!("{name}.{end}")))
        .collect();
    if names.is_empty() {
        return Vec::new();
    }
    let themes = themes_of_symbols();
    let all = themes.iter().flat_map(|theme| {
        let mut folders = symbols(theme);
        // The smallest that is large enough, or else the largest, in each place
        for sizes in folders.chunk_by_mut(|(a, _), (b, _)| a.parent() == b.parent()) {
            sizes.sort_by_key(|(_, s)| (*s < size, s.abs_diff(size)));
        }
        folders
    });
    all.flat_map(|(folder, _)| names.iter().map(move |name| folder.join(name)))
        .collect()
}

/// The folders with the symbols of a theme, and their sizes: those of pixels, `symbolic` for SVG in one color, and
/// `scalable` for others
pub fn symbols(theme: &str) -> Folders {
    let roots = crate::types::data_folders().into_iter().rev();
    let folders = roots.flat_map(|root| {
        let folder = root.join("symbols").join(theme);
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let folders = entries.map(|e| e.path()).filter(|p| p.is_dir());
        folders.filter_map(|p| size_of(&p).map(|size| (p, size)))
    });
    folders.collect()
}

fn read(path: &Path, size: u32) -> Result<Picture, Box<dyn std::error::Error>> {
    let path = &links::file(path).ok_or("no such file")?;
    let info = std::fs::metadata(path)?;
    if !info.is_file() || info.len() > MAX_FILE {
        return Err("not a small file".into());
    }
    let data = std::fs::read(path)?;
    if path.extension().is_none_or(|e| e != "svg") {
        return Ok(decode_pixels(&data)?.shrink(size));
    }
    let data = match std::str::from_utf8(&data) {
        Ok(text) => with_gray_text(text).map_or(data, String::into_bytes),
        _ => data,
    };
    // These have a single color, which should be that of the text around them.
    let is_symbolic = path.to_string_lossy().contains("symbolic");
    draw(&data, size.min(MOST_DRAWN), is_symbolic)
}

/// The text of an SVG for KDE, with gray instead of the color of text. `None` if it doesn't have that.
fn with_gray_text(svg: &str) -> Option<String> {
    let rule = svg.find(KDE_TEXT)?;
    let color = rule + svg[rule..].find("color:")? + "color:".len();
    let end = color + svg[color..].find([';', '}'])?;
    let old = svg[color..end].trim();
    if !old.starts_with('#') {
        return None;
    }
    // Older ones also have it where it is used.
    Some(svg.replace(old, &format!("#{GRAY:02x}{GRAY:02x}{GRAY:02x}")))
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

/// A drawing of someone else, an SVG with `size` pixels at its longer side. It can't have pictures in it, as it could say
/// which files there are otherwise.
pub fn drawing(svg: &str, size: u32) -> Option<Picture> {
    let resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    };
    let options = usvg::Options::default();
    let tree = usvg::Tree::from_data(svg.as_bytes(), &options, &resolvers).ok()?;
    draw_tree(&tree, size, false).ok()
}

fn draw(data: &[u8], size: u32, is_symbolic: bool) -> Result<Picture, Box<dyn std::error::Error>> {
    let tree = usvg::Tree::from_data(data, &usvg::Options::default(), &Default::default())?;
    draw_tree(&tree, size, is_symbolic)
}

fn draw_tree(
    tree: &usvg::Tree,
    size: u32,
    is_symbolic: bool,
) -> Result<Picture, Box<dyn std::error::Error>> {
    let scale = size as f32 / tree.size().width().max(tree.size().height());
    let side = |length: f32| (length * scale).round().max(1.0) as u32;
    let (width, height) = (side(tree.size().width()), side(tree.size().height()));
    let mut pixels = tiny_skia::Pixmap::new(width, height).ok_or("too large")?;
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(tree, transform, &mut pixels.as_mut());
    // Such as one that is only text, which isn't drawn. Something else is better than nothing.
    if pixels.pixels().iter().all(|pixel| pixel.alpha() == 0) {
        return Err("nothing in it can be drawn".into());
    }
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
pub type Folders = Vec<(PathBuf, u32)>;

/// The names of our apps, which few themes have, and what is nearly the same in all others
const APPS: [(&str, &str); 42] = [
    (
        "org.byo.AccessibilityInspector",
        "preferences-desktop-accessibility",
    ),
    ("org.byo.Agents", "applications-development"),
    ("org.byo.AudioRecorder", "audio-input-microphone"),
    ("org.byo.Camera", "camera-photo"),
    ("org.byo.CharacterMap", "accessories-character-map"),
    ("org.byo.Chat", "internet-chat"),
    ("org.byo.Clipboard", "edit-paste"),
    ("org.byo.ColorMeter", "applications-graphics"),
    // Of the panel with colors
    ("org.byo.ColorPicker", "applications-graphics"),
    ("org.byo.ConfigEditor", "preferences-other"),
    ("org.byo.Trackpad", "input-touchpad"),
    ("org.byo.Contacts", "x-office-address-book"),
    ("org.byo.Containers", "package-x-generic"),
    ("org.byo.DeviceInfo", "computer"),
    ("org.byo.Backups", "document-open-recent"),
    ("org.byo.Devices", "computer-laptop"),
    ("org.byo.Dictionary", "accessories-dictionary"),
    ("org.byo.DiskUtility", "drive-harddisk"),
    ("org.byo.Feedback", "tools-report-bug"),
    ("org.byo.Mail", "internet-mail"),
    ("org.byo.Maps", "applications-internet"),
    ("org.byo.Minefield", "applications-games"),
    ("org.byo.Mixer", "multimedia-volume-control"),
    ("org.byo.Notes", "accessories-text-editor"),
    ("org.byo.Paint", "applications-graphics"),
    ("org.byo.Passwords", "dialog-password"),
    ("org.byo.Photos", "multimedia-photo-manager"),
    ("org.byo.Podcasts", "audio-headphones"),
    ("org.byo.Reader", "application-epub+zip"),
    ("org.byo.Reminders", "appointment-soon"),
    ("org.byo.RemoteApps", "network-server"),
    (
        "org.byo.RemoteDesktop",
        "preferences-desktop-remote-desktop",
    ),
    ("org.byo.Rules", "security-high"),
    ("org.byo.Screenshot", "applets-screenshooter"),
    ("org.byo.Solitaire", "applications-games"),
    ("org.byo.Stocks", "x-office-spreadsheet"),
    ("org.byo.Torrents", "folder-download"),
    ("org.byo.Translate", "preferences-desktop-locale"),
    ("org.byo.Translations", "preferences-desktop-locale"),
    ("org.byo.VideoEditor", "video-x-generic"),
    ("org.byo.Viewer", "image-x-generic"),
    ("org.byo.Weather", "weather-few-clouds"),
];

fn find(name: &str, own: Option<&Path>, size: u32) -> Option<PathBuf> {
    static FOLDERS: OnceLock<Folders> = OnceLock::new();
    if name.is_empty() || name.contains('/') || name.starts_with('.') {
        return None;
    }
    let own = own.map(own_folders).unwrap_or_default();
    let shared = FOLDERS.get_or_init(shared_folders);
    let chosen: Vec<_> = chain().iter().map(|t| theme(t)).collect();
    // The start of a name is the name of something more general.
    let mut names = vec![name];
    let base = name.trim_end_matches("-symbolic");
    names.extend(base.match_indices('-').rev().map(|(i, _)| &base[..i]));
    names.insert(1, base);
    // Only if there is nothing with its own name
    let usual = APPS.iter().filter(|(app, _)| *app == name);
    names.extend(usual.map(|(_, icon)| *icon));
    names.into_iter().find_map(|name| {
        find_in(name, &own, size)
            .or_else(|| chosen.iter().find_map(|t| find_in(name, t, size)))
            .or_else(|| find_in(name, shared, size))
            .or_else(|| {
                let symbolic = format!("{name}-symbolic");
                find_in(&symbolic, shared, size)
            })
    })
}

fn find_in(name: &str, folders: &Folders, size: u32) -> Option<PathBuf> {
    let wanted = size.max(SIZE);
    let files = folders.iter().flat_map(|(folder, size)| {
        ["svg", "png"].map(|end| {
            // What isn't made for a small size can be drawn in any.
            let size = match end == "svg" && *size >= SIZE {
                true => wanted.max(*size),
                false => *size,
            };
            (folder.join(format!("{name}.{end}")), size)
        })
    });
    let files = files.filter(|(path, _)| links::file(path).is_some());
    // The smallest that is large enough, or else the largest.
    let rank = |(_, size): &(PathBuf, u32)| match *size {
        size if size >= wanted => (0, size),
        size => (1, wanted - size),
    };
    Some(files.min_by_key(rank)?.0)
}

/// The folders of a theme, wherever they are
pub fn theme(name: &str) -> Arc<Folders> {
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

/// What the icons in a folder of a theme are for, such as `actions` for `48x48/actions` and for
/// `actions/48`
pub fn context_of(folder: &Path) -> Option<String> {
    let mut parts = [Some(folder), folder.parent()].into_iter().flatten();
    let part = parts.find(|p| size_of(p).is_none())?;
    let name = part.file_name()?.to_str()?.to_lowercase();
    Some(if name == "mimes" {
        "mimetypes".into()
    } else {
        name
    })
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
    fn text_of_kde() {
        let svg = ".ColorScheme-Text {\n color:#eff0f1;\n } <path fill=\"#eff0f1\"/>";
        let gray = ".ColorScheme-Text {\n color:#919191;\n } <path fill=\"#919191\"/>";
        assert_eq!(with_gray_text(svg).unwrap(), gray);
        assert_eq!(with_gray_text("<svg/>"), None);
    }

    #[test]
    fn what_themes_say() {
        let text = "[Icon Theme]\nName=A\nInherits=B, C,../d\n\n[16x16/apps]\nInherits=E\n";
        assert_eq!(Index::parse(text).inherits, ["B", "C"]);
        assert_eq!(Index::parse("Inherits=B"), Index::default());
    }

    #[test]
    fn flat_symbols() {
        // The left half in one color and the right in another, and a shadow below
        let picture = |left: [u8; 3], right: [u8; 3]| {
            let pixel = |i: u32| {
                let [r, g, b] = if i % 16 < 8 { left } else { right };
                [r, g, b, if i / 16 < 12 { 255 } else { 60 }]
            };
            let rgba = (0..256).flat_map(pixel).collect();
            let (width, height) = (16, 16);
            Picture {
                width,
                height,
                rgba,
            }
            .in_one_color()
        };
        let alpha = |p: &Picture, x: usize, y: usize| p.rgba[(y * 16 + x) * 4 + 3];
        let arrow = picture([0x3b, 0x82, 0xf6], [0x25, 0x63, 0xeb]);
        assert!(arrow.is_one_color());
        assert_eq!(
            [(2, 2), (12, 2), (2, 14)].map(|(x, y)| alpha(&arrow, x, y)),
            [255, 255, 0]
        );
        let page = picture([240, 240, 245], [40, 60, 90]);
        assert_eq!(
            [2, 12].map(|x| alpha(&page, x, 2)),
            [77, 255],
            "what is light is fainter"
        );
        let red = arrow.painted([255, 0, 0]);
        assert!(!red.is_one_color() && red.rgba[..4] == [255, 0, 0, 255]);
        let nothing = Picture {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        };
        assert!(!nothing.clone().is_one_color() && nothing.clone().in_one_color().rgba[3] == 0);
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
    fn large_ones_are_from_large_files() {
        let root = std::env::temp_dir().join(format!("byo-kit-large-{}", std::process::id()));
        for path in ["16x16/apps/a.svg", "64x64/apps/a.png", "256x256/apps/a.png"] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let folders = folders_of(&root);
        let find = |size| find_in("a", &folders, size).unwrap();
        assert_eq!(find(32), root.join("64x64/apps/a.png"));
        assert_eq!(find(65), root.join("256x256/apps/a.png"));
        std::fs::create_dir_all(root.join("scalable/apps")).unwrap();
        std::fs::write(root.join("scalable/apps/a.svg"), "").unwrap();
        let find = |size| find_in("a", &folders_of(&root), size).unwrap();
        assert_eq!(find(32), root.join("64x64/apps/a.png"));
        assert_eq!(find(128), root.join("scalable/apps/a.svg"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn what_folders_are_for() {
        let context = |path: &str| context_of(Path::new(path)).unwrap();
        assert_eq!(context("/x/Nudge/48x48/actions"), "actions");
        assert_eq!(context("/x/breeze/mimetypes/22"), "mimetypes");
        assert_eq!(context("/x/hicolor/symbolic/apps"), "apps");
        assert_eq!(context("/x/hicolor/48x48@2x/Mimes"), "mimetypes");
    }

    #[test]
    fn icons_with_nothing_but_text() {
        let icon = |body: &str| {
            let of = r#"xmlns="http://www.w3.org/2000/svg" width="48" height="48""#;
            decode(format!("<svg {of}>{body}</svg>").as_bytes(), 48)
        };
        assert!(icon("<text y='20'>X</text>").is_none());
        assert!(icon("<rect width='9' height='9'/>").is_some());
    }

    #[test]
    fn png() {
        let mut picture = Picture {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 255, 128],
        };
        assert_eq!(decode(&picture.to_png().unwrap(), 2), Some(picture.clone()));
        picture.rgba.pop();
        assert_eq!(picture.to_png(), None);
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

    #[test]
    fn archives() {
        let names = |n: &str| is_archive(&[n.to_owned(), "package-x-generic".to_owned()]);
        assert!(names("application-zip") && names("application-x-compressed-tar"));
        assert!(!names("application-vnd.debian.binary-package") && !names("text-x-tar"));
    }

    #[test]
    fn sides_of_the_world() {
        let of = |hours: f32| globe((hours * 3600.0) as i32);
        assert_eq!([-10.0, -8.0, -3.0, -2.5].map(of), ["🌎"; 4]);
        assert_eq!([-1.0, 0.0, 2.0, 4.0].map(of), ["🌍"; 4]);
        assert_eq!([5.5, 8.0, 9.0, 12.75].map(of), ["🌏"; 4]);
    }

    #[test]
    fn a_picture_on_another() {
        let picture = |n: u32, color: [u8; 4]| Picture {
            width: n,
            height: n,
            rgba: color.repeat((n * n) as usize),
        };
        let mut below = picture(24, [0, 0, 200, 255]);
        below.rgba[3] = 0;
        let clear = wrap(below.clone(), &picture(8, [9, 9, 9, 0]));
        assert_eq!(clear.rgba, below.rgba);
        let both = wrap(below.clone(), &picture(8, [255, 255, 255, 255]));
        let middle = (12 * 24 + 12) * 4;
        assert_eq!(both.rgba[middle..middle + 4], [255, 255, 255, 255]);
        // It is only on the ball, and what was clear stays so.
        assert_eq!(both.rgba[..8], below.rgba[..8]);
    }
}
