//! Pictures of what is in files.

use std::collections::HashSet;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

use byo_kit::icons::{self, Picture};
use byo_kit::types;
use md5::{Digest, Md5};

/// The largest picture that is read as a whole.
const MAX_FILE: u64 = 256 * 1024 * 1024;

/// How long another program may take.
const PATIENCE: Duration = Duration::from_secs(10);

/// The sizes that programs share their thumbnails in, and where.
const SHARED: [(u32, &str); 4] = [
    (128, "normal"),
    (256, "large"),
    (512, "x-large"),
    (1024, "xx-large"),
];

pub fn kind_of(path: &Path) -> &'static str {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if path.is_dir() {
        return types::FOLDER;
    }
    types::by_name(&name).unwrap_or_else(|| types::by_content(&start_of(path, 512)))
}

/// Whether only the name of a file is here. Reading it would wait until all of it is.
pub fn is_in_cloud(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        crate::mac::is_in_cloud(path)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

/// Say once for each file why there is no picture of it.
fn complain(path: &Path, reason: &str) {
    static TOLD: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Mutex::default);
    let mut told = TOLD.lock().expect("nobody panics with it");
    if told.len() > 10_000 {
        told.clear();
    }
    if told.insert(path.to_owned()) {
        tracing::warn!("no picture of {}: {reason}", path.display());
    }
}

pub fn start_of(path: &Path, length: u64) -> Vec<u8> {
    let mut start = Vec::new();
    // Reading from others, such as pipes, could take forever.
    if path.is_file()
        && !is_in_cloud(path)
        && let Ok(file) = std::fs::File::open(path)
    {
        let _ = file.take(length).read_to_end(&mut start);
    }
    start
}

/// A picture of a file that is at most `size` wide and high, from other programs if they have
/// made one already.
pub fn thumbnail(path: &Path, kind: &str, size: u32) -> Option<Picture> {
    let cache = Cache::of(path, size);
    if let Some(picture) = cache.as_ref().and_then(Cache::read) {
        return Some(picture.shrink(size));
    }
    let made = SHARED
        .iter()
        .find(|(s, _)| *s >= size)
        .map_or(size, |s| s.0);
    let picture = picture(path, kind, made, 1)?;
    // Small ones are quick to make.
    if let Some(cache) = cache.filter(|_| picture.width.max(picture.height) >= 128) {
        cache.write(&picture);
    }
    Some(picture.shrink(size))
}

/// The sizes of all pages of a document, or that of a picture, in pixels without zoom
pub fn pages(path: &Path, kind: &str) -> Vec<(u32, u32)> {
    if is_in_cloud(path) {
        return Vec::new();
    }
    if kind == "application/pdf" {
        #[cfg(target_os = "macos")]
        let pages = crate::mac::pages(path);
        #[cfg(not(target_os = "macos"))]
        let pages = output("pdfinfo", &["-f", "1", "-l", "100000"], path, &[])
            .map(|text| parse_pages(&String::from_utf8_lossy(&text)));
        return pages.unwrap_or_else(|reason| {
            complain(path, &reason);
            Vec::new()
        });
    }
    if !kind.starts_with("image/") {
        return Vec::new();
    }
    let is_small = std::fs::metadata(path).is_ok_and(|i| i.is_file() && i.len() <= MAX_FILE);
    let data = is_small.then(|| std::fs::read(path).ok()).flatten();
    let size = data.and_then(|d| icons::dimensions(&d));
    #[cfg(target_os = "macos")]
    let size = size.or_else(|| crate::mac::dimensions(path));
    size.into_iter().collect()
}

/// The size of a page in pixels, from that in points and how it is turned
pub fn size_of_page(width: f64, height: f64, angle: i32) -> (u32, u32) {
    let side = |points: f64| (points.clamp(1.0, 20_000.0) * 96.0 / 72.0).round() as u32;
    match angle.rem_euclid(180) {
        0 => (side(width), side(height)),
        _ => (side(height), side(width)),
    }
}

/// Where the points of a page go if it is turned to the right by some degrees. `y` goes up, and
/// the numbers are those of `CGAffineTransform`: x' = a x + c y + e and y' = b x + d y + f.
#[cfg(any(test, target_os = "macos"))]
pub fn turned(angle: i32, width: f64, height: f64) -> [f64; 6] {
    match angle.rem_euclid(360) {
        90 => [0.0, -1.0, 1.0, 0.0, 0.0, width],
        180 => [-1.0, 0.0, 0.0, -1.0, width, height],
        270 => [0.0, 1.0, -1.0, 0.0, height, 0.0],
        _ => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
    }
}

/// `Page    1 size: 595.28 x 841.89 pts (A4)`, and how it is turned in another line
#[cfg(any(test, not(target_os = "macos")))]
fn parse_pages(text: &str) -> Vec<(u32, u32)> {
    let mut pages: Vec<(u32, u32)> = Vec::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words[..] {
            ["Page", _, "size:", width, "x", height, ..] => {
                let side = |side: &str| side.parse::<f64>().unwrap_or(0.0);
                pages.push(size_of_page(side(width), side(height), 0));
            }
            ["Page", _, "rot:", "90" | "270"] => {
                if let Some(page) = pages.last_mut() {
                    *page = (page.1, page.0);
                }
            }
            _ => {}
        }
    }
    pages
}

/// The middle of it, as wide as it is high
pub fn square(picture: Picture) -> Picture {
    let (width, height) = (picture.width as usize, picture.height as usize);
    let side = width.min(height);
    if width == height || side == 0 {
        return picture;
    }
    let (left, top) = ((width - side) / 2, (height - side) / 2);
    let rows = picture.rgba.chunks_exact(width * 4).skip(top).take(side);
    let rgba = rows.flat_map(|row| &row[left * 4..(left + side) * 4]);
    Picture {
        width: side as u32,
        height: side as u32,
        rgba: rgba.copied().collect(),
    }
}

/// Turn it to the right, by 90, 180 or 270 degrees.
pub fn turn(picture: Picture, degrees: u32) -> Picture {
    let (width, height) = (picture.width as usize, picture.height as usize);
    let (new_width, new_height) = match degrees {
        90 | 270 => (height, width),
        180 => (width, height),
        _ => return picture,
    };
    let old = picture.rgba.as_chunks::<4>().0;
    let mut rgba = Vec::with_capacity(picture.rgba.len());
    for y in 0..new_height {
        for x in 0..new_width {
            let (x, y) = match degrees {
                90 => (y, height - 1 - x),
                180 => (width - 1 - x, height - 1 - y),
                _ => (width - 1 - y, x),
            };
            rgba.extend(old[y * width + x]);
        }
    }
    Picture {
        width: new_width as u32,
        height: new_height as u32,
        rgba,
    }
}

/// A picture of a file, or of one of its pages, without keeping it.
pub fn picture(path: &Path, kind: &str, size: u32, page: u32) -> Option<Picture> {
    let info = std::fs::metadata(path).ok().filter(|i| i.is_file())?;
    let made = match kind {
        _ if is_in_cloud(path) => Err("it is only in the cloud".to_owned()),
        "application/pdf" => page_of(path, size, page),
        _ if kind.starts_with("image/") => image(path, info.len(), size),
        _ if kind.starts_with("video/") => video(path, size),
        _ => return None,
    };
    made.inspect_err(|reason| complain(path, reason)).ok()
}

#[cfg(target_os = "macos")]
fn page_of(path: &Path, size: u32, page: u32) -> Result<Picture, String> {
    crate::mac::page(path, size, page)
}

#[cfg(not(target_os = "macos"))]
fn page_of(path: &Path, size: u32, page: u32) -> Result<Picture, String> {
    let (scale, page) = (size.to_string(), page.to_string());
    let args = [
        "-png",
        "-singlefile",
        "-f",
        &page,
        "-l",
        &page,
        "-scale-to",
        &scale,
    ];
    run("pdftoppm", &args, path, &[], size)
}

fn image(path: &Path, length: u64, size: u32) -> Result<Picture, String> {
    if length <= MAX_FILE {
        let data = std::fs::read(path).map_err(|e| format!("can't read it: {e}"))?;
        if let Some(picture) = icons::decode(&data, size) {
            return Ok(picture);
        }
    }
    #[cfg(target_os = "macos")]
    let result = crate::mac::picture(path, size)
        .or_else(|reason| frame_of(path, size, "0").map_err(|other| format!("{reason}, {other}")));
    #[cfg(not(target_os = "macos"))]
    let result = frame_of(path, size, "0");
    result
}

fn video(path: &Path, size: u32) -> Result<Picture, String> {
    // The first frame is often black, but there may be no other.
    let result = frame_of(path, size, "3").or_else(|_| frame_of(path, size, "0"));
    #[cfg(target_os = "macos")]
    let result = result.or_else(|reason| look(path, size).map_err(|e| format!("{reason}, {e}")));
    result
}

/// What ffmpeg finds in a video, or in pictures of rare kinds, some seconds from the start
fn frame_of(path: &Path, size: u32, skip: &str) -> Result<Picture, String> {
    let scale = format!("thumbnail=48,scale={size}:{size}:force_original_aspect_ratio=decrease");
    let before = ["-v", "error", "-nostdin", "-ss", skip, "-i"];
    let after = [
        "-frames:v",
        "1",
        "-vf",
        &scale,
        "-c:v",
        "png",
        "-f",
        "image2pipe",
        "-",
    ];
    run("ffmpeg", &before, path, &after, size)
}

/// Documents of other programs, if the system can show them
pub fn document(path: &Path, size: u32) -> Option<Picture> {
    #[cfg(target_os = "macos")]
    {
        let result = look(path, size);
        // There are many that nobody can show.
        result
            .inspect_err(|e| tracing::debug!("no picture of {}: {e}", path.display()))
            .ok()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (path, size);
        None
    }
}

/// What Quick Look of macOS shows. It is a program of its own, as it runs parts of other apps,
/// which can take as long as they like.
#[cfg(target_os = "macos")]
fn look(path: &Path, size: u32) -> Result<Picture, String> {
    use std::os::unix::fs::DirBuilderExt as _;
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!("byo-look-{}-{number}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    let failed = |e: std::io::Error| format!("can't write: {e}");
    let mut builder = std::fs::DirBuilder::new();
    builder.mode(0o700).create(&folder).map_err(failed)?;
    let size_text = size.to_string();
    let to = folder.to_string_lossy();
    let done = output("qlmanage", &["-t", "-s", &size_text, "-o", &to], path, &[]);
    let made = std::fs::read_dir(&folder).ok();
    let made = made.and_then(|mut files| files.next()?.ok());
    let picture = made.and_then(|f| icons::decode(&std::fs::read(f.path()).ok()?, size));
    let _ = std::fs::remove_dir_all(&folder);
    done.and_then(|_| picture.ok_or("Quick Look doesn't show it".to_owned()))
}

/// Run a program that writes a PNG.
fn run(
    name: &str,
    before: &[&str],
    path: &Path,
    after: &[&str],
    size: u32,
) -> Result<Picture, String> {
    let data = output(name, before, path, after)?;
    icons::decode(&data, size).ok_or_else(|| format!("{name} can't read it"))
}

/// Where a program is. Apps that aren't started by a terminal don't find those of Homebrew on
/// macOS.
fn program(name: &str) -> PathBuf {
    let folders = ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"];
    let is_in_path = std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|p| p.join(name).is_file()));
    let mut others = folders.iter().map(|f| Path::new(f).join(name));
    match cfg!(target_os = "macos") && !is_in_path {
        true => others.find(|p| p.is_file()).unwrap_or_else(|| name.into()),
        false => name.into(),
    }
}

/// What a program writes about a file
fn output(name: &str, before: &[&str], path: &Path, after: &[&str]) -> Result<Vec<u8>, String> {
    let failed = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::NotFound => format!("{name} isn't installed"),
        _ => format!("can't run {name}: {e}"),
    };
    // A name that begins with a dash or `http:` isn't an option or an address.
    let path = std::path::absolute(path).map_err(failed)?;
    let mut child = Command::new(program(name))
        .args(before)
        .arg(path)
        .args(after)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(failed)?;
    let mut output = child.stdout.take().ok_or("it has no output")?;
    let reader = std::thread::spawn(move || {
        let mut data = Vec::new();
        output.by_ref().take(MAX_FILE).read_to_end(&mut data)?;
        std::io::Result::Ok(data)
    });
    let start = Instant::now();
    let mut is_late = false;
    loop {
        match child.try_wait() {
            Ok(None) if start.elapsed() < PATIENCE => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(Some(_)) => break,
            _ => {
                is_late = true;
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    let data = reader.join().map_err(|_| format!("{name} failed"))?;
    match is_late {
        true => Err(format!("{name} takes too long")),
        false => data.map_err(failed),
    }
}

/// Where a thumbnail is, as in the thumbnail specification of freedesktop.org.
struct Cache {
    path: PathBuf,
    uri: String,
    modified: u64,
}

impl Cache {
    fn of(path: &Path, size: u32) -> Option<Self> {
        let folder = SHARED.iter().find(|(s, _)| *s >= size)?.1;
        let modified = std::fs::metadata(path).ok()?.modified().ok()?;
        let modified = modified.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        let root = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
        let root = root.filter(|r| r.is_absolute());
        let home = || Some(PathBuf::from(std::env::var_os("HOME")?).join(".cache"));
        let root = root.or_else(home)?.join("thumbnails");
        // No pictures of these pictures
        if path.starts_with(&root) {
            return None;
        }
        let uri = uri_of(path);
        let name: String = Md5::digest(&uri)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Some(Self {
            path: root.join(folder).join(format!("{name}.png")),
            uri,
            modified: modified.as_secs(),
        })
    }

    fn read(&self) -> Option<Picture> {
        let file = BufReader::new(std::fs::File::open(&self.path).ok()?);
        let reader = png::Decoder::new(file).read_info().ok()?;
        let text = &reader.info().uncompressed_latin1_text;
        let time = text.iter().find(|t| t.keyword == "Thumb::MTime")?;
        // It is of an older version of the file, or of another one.
        if time.text.split('.').next()?.parse() != Ok(self.modified) {
            return None;
        }
        icons::decode(&std::fs::read(&self.path).ok()?, 1024)
    }

    fn write(&self, picture: &Picture) {
        let write = || -> Result<(), Box<dyn std::error::Error>> {
            let folder = self.path.parent().ok_or("it is in a folder")?;
            std::fs::create_dir_all(folder)?;
            // Others never see one that isn't complete.
            let temporary = folder.join(format!(".byo-{}-{:p}", std::process::id(), self));
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let file = std::io::BufWriter::new(options.open(&temporary)?);
            let mut encoder = png::Encoder::new(file, picture.width, picture.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.add_text_chunk("Thumb::URI".into(), self.uri.clone())?;
            encoder.add_text_chunk("Thumb::MTime".into(), self.modified.to_string())?;
            let mut writer = encoder.write_header()?;
            writer.write_image_data(&picture.rgba)?;
            writer.finish()?;
            std::fs::rename(&temporary, &self.path)?;
            Ok(())
        };
        if let Err(e) = write() {
            tracing::debug!("can't keep a thumbnail: {e}");
        }
    }
}

fn uri_of(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut uri = "file://".to_owned();
    for byte in path.as_os_str().as_bytes() {
        // As GLib writes them, so that the names are the same.
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => uri.push(char::from(*byte)),
            b if b"-_.~/!$&'()*+,;=:@".contains(b) => uri.push(char::from(*byte)),
            b => uri += &format!("%{b:02X}"),
        }
    }
    uri
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris() {
        assert_eq!(
            uri_of(Path::new("/a b/ü#(1).png")),
            "file:///a%20b/%C3%BC%23(1).png"
        );
    }

    #[test]
    fn shared_thumbnails() {
        let folder = std::env::temp_dir().join(format!("byo-preview-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let picture = Picture {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
        };
        let mut cache = Cache {
            path: folder.join("large/x.png"),
            uri: "file:///x".into(),
            modified: 42,
        };
        assert_eq!(cache.read(), None);
        cache.write(&picture);
        assert_eq!(cache.read(), Some(picture));
        // The file has changed since then.
        cache.modified = 43;
        assert_eq!(cache.read(), None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn sizes_of_pages() {
        let text = "Pages:   2\nPage    1 size: 72 x 144 pts\nPage    1 rot:  0\n\
                    Page    2 size: 720 x 540 pts (letter)\nPage    2 rot:  90\n";
        assert_eq!(parse_pages(text), [(96, 192), (720, 960)]);
    }

    #[test]
    fn turned_pages() {
        assert_eq!(size_of_page(72.0, 144.0, -90), (192, 96));
        // Where the corner at the bottom left ends up, and the one at the top left
        let at = |angle, x: f64, y: f64| {
            let [a, b, c, d, e, f] = turned(angle, 200.0, 100.0);
            (a * x + c * y + e, b * x + d * y + f)
        };
        assert_eq!(
            (at(0, 0.0, 0.0), at(0, 0.0, 100.0)),
            ((0.0, 0.0), (0.0, 100.0))
        );
        assert_eq!(
            (at(90, 0.0, 0.0), at(90, 0.0, 100.0)),
            ((0.0, 200.0), (100.0, 200.0))
        );
        assert_eq!(
            (at(180, 0.0, 0.0), at(180, 0.0, 100.0)),
            ((200.0, 100.0), (200.0, 0.0))
        );
        assert_eq!(
            (at(-90, 0.0, 0.0), at(270, 0.0, 100.0)),
            ((100.0, 0.0), (0.0, 0.0))
        );
    }

    #[test]
    fn turning() {
        let picture = || Picture {
            width: 3,
            height: 1,
            rgba: [1, 2, 3].iter().flat_map(|c| [*c; 4]).collect(),
        };
        let colors = |degrees| {
            let turned = turn(picture(), degrees);
            let first: Vec<u8> = turned.rgba.iter().step_by(4).copied().collect();
            (turned.width, first)
        };
        assert_eq!(colors(0), (3, vec![1, 2, 3]));
        assert_eq!(colors(90), (1, vec![1, 2, 3]));
        assert_eq!(colors(180), (3, vec![3, 2, 1]));
        assert_eq!(colors(270), (1, vec![3, 2, 1]));
    }

    #[test]
    fn nothing_from_what_is_none() {
        assert_eq!(picture(Path::new("/"), "image/png", 64, 1), None);
        assert_eq!(picture(Path::new("/dev/null"), "video/mp4", 64, 1), None);
        assert!(start_of(Path::new("/dev/zero"), 10).is_empty());
    }
}
