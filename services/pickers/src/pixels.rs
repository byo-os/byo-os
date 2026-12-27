//! Pictures as files: reading what others have made, and writing our own.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use byo_kit::icons::{self, Picture};
use image::ExtendedColorType::{Rgb8, Rgba8};
use image::ImageEncoder as _;

/// The largest file that is read
const MOST: u64 = 512 * 1024 * 1024;

/// Drawings have no pixels of their own, so they are made about as large as a screen.
const DRAWING: u32 = 3000;

const QUALITY: u8 = 92;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Format {
    Png,
    Jpeg,
    Webp,
}

impl Format {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim_start_matches("image/") {
            "png" => Some(Self::Png),
            "jpeg" | "jpg" => Some(Self::Jpeg),
            "webp" => Some(Self::Webp),
            _ => None,
        }
    }

    /// That of a file with this name, if we can write it
    pub fn of(path: &Path) -> Option<Self> {
        Self::parse(&path.extension()?.to_str()?.to_ascii_lowercase())
    }

    pub fn ending(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
        }
    }
}

pub fn is_opaque(picture: &Picture) -> bool {
    picture.rgba.iter().skip(3).step_by(4).all(|a| *a == 255)
}

/// Without alpha, on white
pub fn flat(picture: &Picture) -> Vec<u8> {
    let pixels = picture.rgba.as_chunks::<4>().0.iter();
    let on_white = pixels.flat_map(|[r, g, b, a]| {
        let a = u32::from(*a);
        [*r, *g, *b].map(|c| ((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8)
    });
    on_white.collect()
}

pub fn jpeg(picture: &Picture, quality: u8) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, quality)
        .write_image(&flat(picture), picture.width, picture.height, Rgb8)
        .map_err(|e| e.to_string())?;
    Ok(data)
}

pub fn encode(picture: &Picture, format: Format) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    let (width, height) = (picture.width, picture.height);
    let done = match format {
        Format::Png => image::codecs::png::PngEncoder::new(&mut data).write_image(
            &picture.rgba,
            width,
            height,
            Rgba8,
        ),
        Format::Webp => image::codecs::webp::WebPEncoder::new_lossless(&mut data).write_image(
            &picture.rgba,
            width,
            height,
            Rgba8,
        ),
        Format::Jpeg => return jpeg(picture, QUALITY),
    };
    done.map_err(|e| e.to_string())?;
    Ok(data)
}

/// A picture as it is in a file, at most `size` wide and high. Problems are said so that people understand them.
pub fn read(path: &Path, size: u32) -> Result<Picture, String> {
    let info = std::fs::metadata(path).map_err(|_| "The file doesn’t exist".to_owned())?;
    // Reading from others, such as pipes, could take forever.
    if !info.is_file() || info.len() > MOST {
        return Err("This file isn’t an image, or is too large".into());
    }
    let data = std::fs::read(path).map_err(|e| format!("The image can’t be opened: {e}"))?;
    let is_drawing = {
        let start = String::from_utf8_lossy(&data[..data.len().min(1024)]);
        start.contains("<svg") || data.starts_with(&[0x1f, 0x8b])
    };
    let size = if is_drawing { size.min(DRAWING) } else { size };
    // Broken files can do anything to a decoder.
    let decoded = std::panic::catch_unwind(|| icons::decode(&data, size));
    if let Ok(Some(picture)) = decoded {
        return Ok(picture);
    }
    converted(path)
        .and_then(|data| icons::decode(&data, size))
        .ok_or_else(|| "This image format isn’t supported".into())
}

/// A PNG that another program has made of what we can't read, such as HEIC
fn converted(path: &Path) -> Option<Vec<u8>> {
    let path = std::path::absolute(path).ok()?;
    if cfg!(target_os = "macos") {
        let to = temporary("png");
        let mut command = Command::new("/usr/bin/sips");
        command.args(["-s", "format", "png"]).arg(path);
        let done = command.arg("--out").arg(&to);
        let done = done.stdout(Stdio::null()).stderr(Stdio::null()).status();
        let data = std::fs::read(&to).ok();
        let _ = std::fs::remove_file(&to);
        return data.filter(|_| done.is_ok_and(|s| s.success()));
    }
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-c:v", "png", "-f", "image2pipe", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}

/// Where results are that apps haven't taken yet. Only this person can look into it.
pub fn private_folder() -> PathBuf {
    let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let cache = cache.filter(|c| c.is_absolute());
    let cache = cache.unwrap_or_else(|| byo_kit::folders::home().join(".cache"));
    let folder = cache.join("byo-os/pickers");
    use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
    let mut builder = std::fs::DirBuilder::new();
    let made = builder.recursive(true).mode(0o700).create(&folder);
    let only_us = std::fs::Permissions::from_mode(0o700);
    if let Err(e) = made.and_then(|()| std::fs::set_permissions(&folder, only_us)) {
        tracing::warn!("can't make {}: {e}", folder.display());
    }
    folder
}

/// A name in it that nobody has used
pub fn temporary(ending: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    let time = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
    let name = format!(
        "{}-{}-{next}.{ending}",
        time.as_millis(),
        std::process::id()
    );
    private_folder().join(name)
}

/// Remove what nobody has fetched for a day.
pub fn tidy() {
    const DAY: std::time::Duration = std::time::Duration::from_secs(86_400);
    let entries = std::fs::read_dir(private_folder()).into_iter().flatten();
    for entry in entries.flatten() {
        let changed = entry.metadata().and_then(|i| i.modified()).ok();
        let age = changed.and_then(|c| c.elapsed().ok());
        if age.is_some_and(|a| a > DAY) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let picture = Picture {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 255, 0],
        };
        assert!(!is_opaque(&picture));
        assert_eq!(flat(&picture), [255, 0, 0, 255, 255, 255]);
        for format in [Format::Png, Format::Webp] {
            let data = encode(&picture, format).unwrap();
            let again = icons::decode(&data, 10).unwrap();
            assert_eq!(
                (again.width, again.rgba[..4].to_vec()),
                (2, vec![255, 0, 0, 255])
            );
            assert_eq!(Format::parse(format.mime()), Some(format));
        }
        assert!(
            encode(&picture, Format::Jpeg)
                .unwrap()
                .starts_with(&[0xff, 0xd8])
        );
        assert_eq!(Format::of(Path::new("/a.JPG")), Some(Format::Jpeg));
        assert_eq!(Format::of(Path::new("/a.heic")), None);
        assert!(read(Path::new("/dev/zero"), 10).is_err());
    }
}
