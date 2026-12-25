//! Pictures of what is in files.

use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use byo_icons::icons::{self, Picture};
use byo_icons::types;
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

pub fn start_of(path: &Path, length: u64) -> Vec<u8> {
    let mut start = Vec::new();
    // Reading from others, such as pipes, could take forever.
    if path.is_file()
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
    let picture = picture(path, kind, made)?;
    // Small ones are quick to make.
    if let Some(cache) = cache.filter(|_| picture.width.max(picture.height) >= 128) {
        cache.write(&picture);
    }
    Some(picture.shrink(size))
}

/// A picture of a file, without keeping it.
pub fn picture(path: &Path, kind: &str, size: u32) -> Option<Picture> {
    let info = std::fs::metadata(path).ok().filter(|i| i.is_file())?;
    if kind == "application/pdf" {
        let size = size.to_string();
        let args = [
            "-png",
            "-singlefile",
            "-f",
            "1",
            "-l",
            "1",
            "-scale-to",
            &size,
        ];
        return run("pdftoppm", &args, path, &[], size.parse().ok()?);
    }
    if kind.starts_with("image/") {
        let data = (info.len() <= MAX_FILE).then(|| std::fs::read(path).ok());
        if let Some(picture) = data.flatten().and_then(|d| icons::decode(&d, size)) {
            return Some(picture);
        }
    } else if !kind.starts_with("video/") {
        return None;
    }
    // Everything that moves, and pictures of rare kinds. The first frame is often black.
    let scale = format!("thumbnail=48,scale={size}:{size}:force_original_aspect_ratio=decrease");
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
    let skip = if kind.starts_with("video/") { "3" } else { "0" };
    let quiet = ["-v", "error", "-nostdin", "-ss"];
    [skip, "0"].into_iter().find_map(|skip| {
        let before = [&quiet[..], &[skip, "-i"]].concat();
        run("ffmpeg", &before, path, &after, size)
    })
}

/// Run a program that writes a PNG.
fn run(name: &str, before: &[&str], path: &Path, after: &[&str], size: u32) -> Option<Picture> {
    // A name that begins with a dash or `http:` isn't an option or an address.
    let path = std::path::absolute(path).ok()?;
    let mut child = Command::new(name)
        .args(before)
        .arg(path)
        .args(after)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut output = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut data = Vec::new();
        output.by_ref().take(MAX_FILE).read_to_end(&mut data).ok()?;
        Some(data)
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(None) if start.elapsed() < PATIENCE => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(Some(_)) => break,
            _ => {
                tracing::warn!("{name} takes too long");
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    let data = reader.join().ok()??;
    icons::decode(&data, size)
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
    fn nothing_from_what_is_none() {
        assert_eq!(picture(Path::new("/"), "image/png", 64), None);
        assert_eq!(picture(Path::new("/dev/null"), "video/mp4", 64), None);
        assert!(start_of(Path::new("/dev/zero"), 10).is_empty());
    }
}
