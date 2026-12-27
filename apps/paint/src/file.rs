//! Pictures in files.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use byo_kit::icons;
use image::codecs::bmp::BmpEncoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::codecs::webp::WebPEncoder;
use image::{ExtendedColorType, ImageEncoder, ImageResult};

use crate::pixels::{Color, Image, can_be};

/// Nothing larger is read.
const LARGEST: u64 = 512 << 20;

/// What we can write
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Bmp,
    WebP,
}

impl Format {
    /// By what a file is called
    pub fn of(path: &Path) -> Option<Self> {
        let end = path.extension()?.to_str()?.to_lowercase();
        Some(match &*end {
            "png" => Self::Png,
            "jpg" | "jpeg" | "jpe" | "jfif" => Self::Jpeg,
            "bmp" | "dib" => Self::Bmp,
            "webp" => Self::WebP,
            _ => return None,
        })
    }

    /// By what is in it
    pub fn of_data(data: &[u8]) -> Option<Self> {
        match data {
            [0x89, b'P', b'N', b'G', ..] => Some(Self::Png),
            [0xff, 0xd8, 0xff, ..] => Some(Self::Jpeg),
            [b'B', b'M', ..] => Some(Self::Bmp),
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'E',
                b'B',
                b'P',
                ..,
            ] => Some(Self::WebP),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Bmp => "BMP",
            Self::WebP => "WebP",
        }
    }

    pub fn by_label(label: &str) -> Option<Self> {
        let all = [Self::Png, Self::Jpeg, Self::Bmp, Self::WebP];
        all.into_iter().find(|format| format.label() == label)
    }

    fn ending(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Bmp => "bmp",
            Self::WebP => "webp",
        }
    }

    pub fn has_alpha(self) -> bool {
        matches!(self, Self::Png | Self::WebP)
    }
}

/// How to notice that someone else has changed a file
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

impl Stamp {
    fn new(data: &Metadata) -> Self {
        Self {
            modified: data.modified().ok(),
            len: data.len(),
        }
    }

    /// `None` if there is no such file.
    pub fn of(path: &Path) -> io::Result<Option<Self>> {
        match fs::metadata(path) {
            Ok(data) => Ok(Some(Self::new(&data))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// A picture that was read
#[derive(Debug)]
pub struct Opened {
    pub path: PathBuf,
    pub image: Image,
    /// What to write it as again. `None` if we can't, or if only a part of it would be left.
    pub format: Option<Format>,
    pub stamp: Stamp,
}

#[derive(Debug)]
pub enum Problem {
    /// The file isn't as it was when it was read.
    Changed,
    Other(String),
}

pub fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn explain(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => "The file no longer exists.".into(),
        io::ErrorKind::PermissionDenied => "You don’t have permission to access this file.".into(),
        io::ErrorKind::StorageFull => "The disk is full.".into(),
        io::ErrorKind::ReadOnlyFilesystem => "The disk is read-only.".into(),
        _ => format!("{e}."),
    }
}

/// What is in a file, or on the clipboard
pub fn decode(data: &[u8]) -> Result<Image, String> {
    let unknown = || "It isn’t an image that Paint can open.".to_owned();
    let (width, height) = icons::dimensions(data).ok_or_else(unknown)?;
    if Format::of_data(data).is_none() && is_drawing(data) {
        return Err(unknown());
    }
    if !can_be(width, height) {
        return Err(format!(
            "The image is too large: {width} × {height} pixels."
        ));
    }
    let picture = icons::decode(data, u32::MAX).ok_or("The image is damaged.")?;
    let image = Image::from_bytes(picture.width, picture.height, &picture.rgba);
    image.ok_or_else(|| "The image is damaged.".to_owned())
}

/// SVG has no pixels.
fn is_drawing(data: &[u8]) -> bool {
    let start = String::from_utf8_lossy(&data[..data.len().min(1024)]);
    start.contains("<svg") || data.starts_with(&[0x1f, 0x8b])
}

/// Whether there is more than the one picture that we show
fn is_animated(data: &[u8]) -> bool {
    match Format::of_data(data) {
        Some(Format::WebP) => {
            let is_extended = data.get(12..16).is_some_and(|name| name == b"VP8X");
            is_extended && data.get(20).is_some_and(|flags| flags & 2 != 0)
        }
        Some(Format::Png) => {
            // What says so comes before the picture.
            let start = &data[..data.len().min(1 << 16)];
            let place = |name: &[u8; 4]| start.windows(4).position(|w| w == name);
            place(b"acTL").is_some_and(|at| place(b"IDAT").is_none_or(|data| at < data))
        }
        _ => false,
    }
}

pub fn open(path: &Path) -> Result<Opened, String> {
    let other = |e: io::Error| explain(&e);
    let data = fs::metadata(path).map_err(other)?;
    // Others could have no end.
    if !data.is_file() {
        return Err("It isn’t a file.".into());
    }
    if data.len() > LARGEST {
        return Err("The file is too large.".into());
    }
    let mut file = File::open(path).map_err(other)?;
    let stamp = Stamp::new(&file.metadata().map_err(other)?);
    let mut bytes = Vec::new();
    let mut limited = (&mut file).take(LARGEST);
    limited.read_to_end(&mut bytes).map_err(other)?;
    let image = decode(&bytes)?;
    Ok(Opened {
        path: path.to_owned(),
        image,
        format: Format::of_data(&bytes).filter(|_| !is_animated(&bytes)),
        stamp,
    })
}

/// `behind` is what one sees through holes in formats that can't have any. `quality` is for JPEG, up to 100.
pub fn encode(
    image: &Image,
    format: Format,
    quality: u8,
    behind: Color,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let (width, height) = (image.width, image.height);
    let result: ImageResult<()> = if format.has_alpha() && !image.is_opaque() {
        write(
            &mut out,
            image.bytes(),
            (width, height),
            format,
            quality,
            ExtendedColorType::Rgba8,
        )
    } else {
        let flat = |pixel: &Color| {
            let [r, g, b, _] = crate::pixels::mix(behind, *pixel, 255);
            [r, g, b]
        };
        let bytes: Vec<u8> = image.pixels.iter().flat_map(flat).collect();
        write(
            &mut out,
            &bytes,
            (width, height),
            format,
            quality,
            ExtendedColorType::Rgb8,
        )
    };
    result.map_err(|e| {
        format!(
            "The image couldn’t be converted to {}: {e}.",
            format.label()
        )
    })?;
    Ok(out)
}

fn write(
    out: &mut Vec<u8>,
    bytes: &[u8],
    (width, height): (u32, u32),
    format: Format,
    quality: u8,
    kind: ExtendedColorType,
) -> ImageResult<()> {
    match format {
        Format::Png => {
            let (level, filter) = (CompressionType::Default, FilterType::Adaptive);
            let encoder = PngEncoder::new_with_quality(out, level, filter);
            encoder.write_image(bytes, width, height, kind)
        }
        Format::Jpeg => {
            let encoder = JpegEncoder::new_with_quality(out, quality.clamp(1, 100));
            encoder.write_image(bytes, width, height, kind)
        }
        Format::Bmp => BmpEncoder::new(out).encode(bytes, width, height, kind),
        Format::WebP => WebPEncoder::new_lossless(out).encode(bytes, width, height, kind),
    }
}

/// Write it, unless it isn't as `expected` any more.
pub fn save(path: &Path, bytes: &[u8], expected: Option<Stamp>) -> Result<Stamp, Problem> {
    let other = |e: io::Error| Problem::Other(explain(&e));
    let now = Stamp::of(path).map_err(other)?;
    if expected.is_some() && now.is_some() && now != expected {
        return Err(Problem::Changed);
    }
    // A link goes on leading there.
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    replace(&path, bytes).map_err(other)?;
    let data = fs::metadata(&path).map_err(other)?;
    Ok(Stamp::new(&data))
}

/// First next to it, so that there always is a whole one.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // `None` if there isn't anything yet, or only a link that leads nowhere
    let old = match fs::symlink_metadata(path) {
        Ok(data) if data.is_symlink() => return fs::write(path, bytes),
        Ok(data) => Some(data),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    // Someone who can't write to it shouldn't be able to replace it either.
    if old.is_some() {
        OpenOptions::new().write(true).open(path)?;
    }
    let new = path.with_file_name(format!(".{}-{}.new", name_of(path), std::process::id()));
    let mut file = match OpenOptions::new().write(true).create_new(true).open(&new) {
        Ok(file) => file,
        // One can change some files without being allowed to make others next to them.
        Err(e) if old.is_some() && e.kind() == io::ErrorKind::PermissionDenied => {
            return write_into(path, bytes);
        }
        Err(e) => return Err(e),
    };
    let result = (|| -> io::Result<bool> {
        if let Some(old) = &old {
            let data = file.metadata()?;
            // Another file couldn't have the same owner, or wouldn't be the one that other names lead to.
            if (data.uid(), data.gid()) != (old.uid(), old.gid()) || old.nlink() > 1 {
                return Ok(false);
            }
            file.set_permissions(old.permissions())?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&new, path)?;
        Ok(true)
    })();
    if !matches!(result, Ok(true)) {
        drop(fs::remove_file(&new));
    }
    match result {
        Ok(false) => write_into(path, bytes),
        result => result.map(drop),
    }
}

fn write_into(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).truncate(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// What to call it when it is saved: with an ending that says which format it is.
pub fn suggestion(name: &str, format: Option<Format>) -> String {
    if format.is_some() && Format::of(Path::new(name)).is_some() {
        return name.to_owned();
    }
    let stem = Path::new(name).file_stem().map(|s| s.to_string_lossy());
    let is_file = Path::new(name).extension().is_some();
    match stem.filter(|_| is_file) {
        Some(stem) => format!("{stem}.png"),
        None => format!("{name}.png"),
    }
}

/// Where to put what someone wants to have there, and as what. Without an ending that we know, it gets that of `other`.
pub fn target(path: PathBuf, other: Format) -> (PathBuf, Format) {
    match Format::of(&path) {
        Some(format) => (path, format),
        None => {
            let mut name = path.into_os_string();
            name.push(".");
            name.push(other.ending());
            (name.into(), other)
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::pixels::{BLACK, CLEAR, WHITE};

    /// A folder that is removed afterwards
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let path = format!("byo-paint-{name}-{}", std::process::id());
            let path = std::env::temp_dir().join(path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            drop(fs::remove_dir_all(&self.0));
        }
    }

    fn image() -> Image {
        let mut image = Image::new(8, 6, WHITE);
        image.pixels[3] = BLACK;
        image
    }

    #[test]
    fn there_and_back() {
        for format in [Format::Png, Format::Bmp, Format::WebP, Format::Jpeg] {
            let data = encode(&image(), format, 100, WHITE).unwrap();
            assert_eq!(Format::of_data(&data), Some(format));
            assert!(!is_animated(&data));
            let back = decode(&data).unwrap();
            assert_eq!((back.width, back.height), (8, 6));
            if format != Format::Jpeg {
                assert_eq!(back, image(), "{format:?}");
            }
        }
        assert!(decode(b"no").is_err());
        assert!(decode(b"<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'/>").is_err());
    }

    #[test]
    fn holes() {
        let image = Image::new(8, 8, CLEAR);
        for format in [Format::Png, Format::WebP] {
            let data = encode(&image, format, 90, BLACK).unwrap();
            assert!(!decode(&data).unwrap().is_opaque());
        }
        // Others have a color there.
        let data = encode(&image, Format::Bmp, 90, BLACK).unwrap();
        assert_eq!(decode(&data).unwrap(), Image::new(8, 8, BLACK));
    }

    #[test]
    fn saving() {
        let folder = Folder::new("saving");
        let path = folder.0.join("a.png");
        let data = encode(&image(), Format::Png, 90, WHITE).unwrap();
        let stamp = save(&path, &data, None).unwrap();
        let opened = open(&path).unwrap();
        assert_eq!((opened.stamp, opened.format), (stamp, Some(Format::Png)));
        assert_eq!(opened.image, image());
        assert!(save(&path, &data, Some(stamp)).is_ok());
        // Someone else has changed it.
        fs::write(&path, b"other").unwrap();
        assert!(matches!(
            save(&path, &data, Some(stamp)),
            Err(Problem::Changed)
        ));
        assert!(open(&path).is_err() && open(&folder.0).is_err());
        assert_eq!(
            open(&folder.0.join("b")).unwrap_err(),
            "The file no longer exists."
        );
        // Nothing else is left behind.
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
    }

    #[test]
    fn names() {
        let png = Some(Format::Png);
        assert_eq!(Format::by_label("PNG"), png);
        assert_eq!(suggestion("Untitled", png), "Untitled.png");
        assert_eq!(suggestion("a.jpg", Some(Format::Jpeg)), "a.jpg");
        assert_eq!(suggestion("moving.gif", None), "moving.png");
        assert_eq!(suggestion("moving.webp", None), "moving.png");
        let target = |name: &str| target(name.into(), Format::Bmp);
        assert_eq!(target("/a/b.JPG"), ("/a/b.JPG".into(), Format::Jpeg));
        assert_eq!(target("/a/b.c"), ("/a/b.c.bmp".into(), Format::Bmp));
        assert_eq!(target("/a/b"), ("/a/b.bmp".into(), Format::Bmp));
    }

    #[test]
    fn more_than_one_picture() {
        let mut webp = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x02\0\0\0".to_vec();
        assert!(is_animated(&webp));
        webp[20] = 0x10;
        assert!(!is_animated(&webp));
        assert!(is_animated(b"\x89PNG\r\n....acTL....IDAT"));
        assert!(!is_animated(b"\x89PNG\r\n....IDATacTL"));
    }
}
