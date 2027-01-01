//! Videos that are being recorded, and what becomes of them: one that `ffmpeg` still writes is a `.mkv` in a folder of its own,
//! which can be used up to its last seconds if anything crashes. Then it becomes an `.mp4` where it belongs.

use byo_kit::tr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::{encoder, names};

/// What a video is called that is complete, but isn't in its place yet
const COMPLETE: &str = "video";

/// Make the file for people from what was recorded, and put it where it belongs.
///
/// There is only ever one that counts, so a crash in between doesn't leave two of them.
pub fn finish(file: &Path, folder: &Path, title: &str) -> Result<PathBuf, String> {
    let video = file.with_extension(COMPLETE);
    encoder::convert(file, &video)?;
    let _ = std::fs::remove_file(file);
    place(&video, folder, title)
}

fn place(video: &Path, folder: &Path, title: &str) -> Result<PathBuf, String> {
    names::place(video, folder, title, "mp4").map_err(|e| {
        tr!(
            "Can’t write to “{folder}”: {error}",
            folder = folder.display(),
            error = e
        )
    })
}

/// What is left from before a crash. Look for it before anything new is recorded, which would
/// be found as well.
pub fn unfinished(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files = entries.map(|e| e.path());
    let is_ours = |p: &PathBuf| p.extension().is_some_and(|e| e == "mkv" || e == COMPLETE);
    let mut files: Vec<_> = files.filter(is_ours).collect();
    // If there are both of one, the first makes the second anew, and that is gone then.
    files.sort();
    files
}

/// Finish these. Returns where they are now.
pub fn recover(files: Vec<PathBuf>, to: &Path) -> Vec<PathBuf> {
    let recovered = files.into_iter().filter_map(|file| {
        // The encoder goes on for a moment after that.
        wait_for(&file)?;
        let title = file.file_stem()?.to_string_lossy().into_owned();
        let result = match file.extension().is_some_and(|e| e == COMPLETE) {
            true => place(&file, to, &title),
            false => finish(&file, to, &title),
        };
        result
            .inspect_err(|e| tracing::warn!("{} can't be recovered: {e}", file.display()))
            .ok()
    });
    recovered.collect()
}

/// Wait until nobody writes to a file any more. `None` if someone still does after a minute.
fn wait_for(file: &Path) -> Option<()> {
    let quiet = Duration::from_secs(10);
    for _ in 0..12 {
        let changed = std::fs::metadata(file).ok()?.modified().ok()?;
        let since = SystemTime::now()
            .duration_since(changed)
            .unwrap_or_default();
        if since >= quiet {
            return Some(());
        }
        std::thread::sleep(Duration::from_secs(5));
    }
    None
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;
    use crate::encoder::Encoder;
    use crate::mkv;

    /// A real video, if there is an `ffmpeg`
    #[test]
    fn a_short_video() {
        if !encoder::is_there() {
            return;
        }
        let folder = std::env::temp_dir().join(format!("byo-capture-video-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("Test.mkv");
        let mut encoder = Encoder::start(&file).unwrap();
        let write = |encoder: &mut Encoder| -> io::Result<()> {
            io::Write::write_all(&mut encoder.input, &mkv::header(65, 33, true))?;
            for time in [0, 40, 900] {
                let pixels = [time as u8, 100, 200, 255].repeat(65 * 33);
                mkv::block(&mut encoder.input, mkv::PICTURES, time, &pixels)?;
                mkv::block(&mut encoder.input, mkv::SOUND, time, &[0; 4 * 480])?;
            }
            Ok(())
        };
        let written = write(&mut encoder);
        encoder.finish().unwrap();
        written.unwrap();
        let path = finish(&file, &folder, "Test").unwrap();
        assert_eq!(path, folder.join("Test.mp4"));
        assert!(std::fs::metadata(&path).unwrap().len() > 1000);
        let left = std::fs::read_dir(&folder).unwrap().count();
        assert_eq!(left, 1, "one recording is one file");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn what_a_crash_leaves() {
        let folder = std::env::temp_dir().join(format!("byo-capture-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let to = folder.join("Desktop");
        std::fs::create_dir_all(&to).unwrap();
        for name in ["B.video", "A.video", "A.mkv", "C.mp4", "D.part"] {
            std::fs::write(folder.join(name), name).unwrap();
        }
        let found = unfinished(&folder);
        let expected = ["A.mkv", "A.video", "B.video"].map(|n| folder.join(n));
        assert_eq!(found, expected);
        // One that is complete only has to be moved, and isn't there twice afterwards.
        let old = SystemTime::now() - Duration::from_secs(60);
        let video = folder.join("B.video");
        let file = std::fs::File::options().write(true).open(&video).unwrap();
        file.set_modified(old).unwrap();
        assert_eq!(recover(vec![video.clone()], &to), [to.join("B.mp4")]);
        assert!(!video.exists());
        // Gone, as the one before it has replaced it
        assert!(recover(vec![video], &to).is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
