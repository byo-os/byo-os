//! Makes the files of pictures that were changed, one after the other, in a thread of its own. The originals are only read.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};

use byo_kit::icons::Picture;
use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;

use crate::library::File;
use crate::look::{self, Recipe};
use crate::{decode, exif};

/// Good enough that nobody sees a difference
const QUALITY: u8 = 92;

pub struct Job {
    pub file: File,
    pub recipe: Recipe,
    pub version: u32,
    /// The file to write
    pub to: PathBuf,
}

/// Which one is done, its version, and what went wrong
pub type Made = (File, u32, Result<(), String>);

pub fn start(tell: impl Fn(Made) + Send + 'static) -> Sender<Job> {
    let (sender, jobs) = mpsc::channel::<Job>();
    std::thread::spawn(move || {
        for job in jobs {
            let result = make(&job.file, &job.recipe, &job.to);
            tell((job.file, job.version, result));
        }
    });
    sender
}

fn make(from: &Path, recipe: &Recipe, to: &Path) -> Result<(), String> {
    let picture = look::finish(&decode::read(from)?, recipe);
    let mut data = jpeg(&picture)?;
    // When and where it was taken stays the same.
    if let Some((facts, true)) = exif::raw(from)
        && let Some(facts) = exif::for_copy(facts)
    {
        data = exif::put_into(data, &facts);
    }
    save(to, &data).map_err(|e| {
        tracing::error!("can't write {}: {e}", to.display());
        crate::trash::describe(&e)
    })
}

/// The whole file, or none
fn save(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let half = path.with_extension("part");
    std::fs::write(&half, data)?;
    std::fs::rename(&half, path)
}

/// JPEG has nothing transparent, so that is white.
fn jpeg(picture: &Picture) -> Result<Vec<u8>, String> {
    let mut colors = Vec::with_capacity(picture.rgba.len() / 4 * 3);
    for pixel in picture.rgba.chunks_exact(4) {
        let alpha = u32::from(pixel[3]);
        let mix = |c: u8| ((u32::from(c) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
        colors.extend(pixel[..3].iter().map(|c| mix(*c)));
    }
    let mut data = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut data, QUALITY);
    encoder
        .encode(
            &colors,
            picture.width,
            picture.height,
            ExtendedColorType::Rgb8,
        )
        .map_err(|e| {
            tracing::error!("can't write a JPEG: {e}");
            "The photo is too large.".to_owned()
        })?;
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::tests::Folder;

    #[test]
    fn a_turned_picture() {
        let folder = Folder::new("render");
        let picture = Picture {
            width: 16,
            height: 8,
            rgba: [250, 10, 10, 255].repeat(128),
        };
        let data = exif::put_into(jpeg(&picture).unwrap(), &exif::tests::sample());
        let from = folder.write("a.jpg", &data);
        let to = folder.0.join("edited/x/a.jpg");
        let mut recipe = Recipe::default();
        recipe.turn();
        let (sender, made) = mpsc::channel();
        let jobs = start(move |m| drop(sender.send(m)));
        let job = |file: &Path, to: &Path| Job {
            file: file.into(),
            recipe,
            version: 3,
            to: to.to_owned(),
        };
        jobs.send(job(&from, &to)).unwrap();
        let (file, version, result) = made.recv().unwrap();
        assert_eq!((&*file, version, result), (&*from, 3, Ok(())));
        let new = decode::read(&to).unwrap();
        assert!(new.width != 0 && new.rgba[0] > 200 && new.rgba[1] < 60);
        assert_eq!(exif::Facts::of(&to).taken, exif::Facts::of(&from).taken);
        // The original is as it was, and nothing else is left.
        assert_eq!(std::fs::read(&from).unwrap(), data);
        assert_eq!(std::fs::read_dir(to.parent().unwrap()).unwrap().count(), 1);
        jobs.send(job(Path::new("/no/such.jpg"), &to)).unwrap();
        assert!(made.recv().unwrap().2.is_err());
    }

    #[test]
    fn transparent_is_white() {
        let picture = Picture {
            width: 8,
            height: 8,
            rgba: [0, 0, 0, 0].repeat(64),
        };
        let data = jpeg(&picture).unwrap();
        let again = byo_kit::icons::decode(&data, u32::MAX).unwrap();
        assert!(again.rgba[0] > 250);
    }
}
