//! Reading a whole picture to change it. What we can't read, the system does: `sips` on a Mac, and `ffmpeg` elsewhere.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use byo_kit::icons::{self, Picture};

const PATIENCE: Duration = Duration::from_secs(60);

/// Larger files are something else, or too much for the memory.
const MOST: u64 = 512 * 1024 * 1024;

pub fn read(path: &Path) -> Result<Picture, String> {
    let info = std::fs::metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "The file no longer exists.".to_owned(),
        _ => format!("The file can’t be read: {e}"),
    })?;
    if !info.is_file() {
        return Err("The item isn’t a file.".into());
    }
    if info.len() > MOST {
        return Err("The file is too large.".into());
    }
    let data = std::fs::read(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => {
            "You don’t have permission to open the file.".to_owned()
        }
        _ => format!("The file can’t be read: {e}"),
    })?;
    if let Some(picture) = icons::decode(&data, u32::MAX) {
        return Ok(picture);
    }
    drop(data);
    system::read(path)
}

/// Something of our own to write into, which goes away with this
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> std::io::Result<Self> {
        use std::os::unix::fs::DirBuilderExt as _;
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("byo-photos-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::DirBuilder::new().mode(0o700).create(&folder)?;
        Ok(Self(folder))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Run a program that writes the picture into a file, and read that.
fn convert(
    program: &str,
    args: impl FnOnce(&Path, &Path) -> Vec<OsString>,
    path: &Path,
) -> Result<Picture, String> {
    let failed = |e: std::io::Error| {
        tracing::warn!("can't convert {}: {e}", path.display());
        "The file can’t be converted.".to_owned()
    };
    let scratch = Scratch::new().map_err(failed)?;
    let to = scratch.0.join("picture");
    // A name that begins with a dash isn't an option then.
    let path = std::path::absolute(path).map_err(failed)?;
    let mut child = Command::new(program)
        .args(args(&path, &to))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(failed)?;
    let start = Instant::now();
    let is_done = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if start.elapsed() < PATIENCE => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let data = std::fs::read(&to).ok().filter(|_| is_done);
    let picture = data.and_then(|data| icons::decode(&data, u32::MAX));
    picture.ok_or_else(|| "This image format isn’t supported.".to_owned())
}

#[cfg(target_os = "macos")]
mod system {
    use super::*;

    pub fn read(path: &Path) -> Result<Picture, String> {
        // A JPEG keeps how the camera was held.
        let args = |path: &Path, to: &Path| {
            let options = ["-s", "format", "jpeg", "-s", "formatOptions", "best"];
            let mut all: Vec<OsString> = options.map(OsString::from).to_vec();
            all.extend([path.into(), "--out".into(), to.into()]);
            all
        };
        convert("/usr/bin/sips", args, path)
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use super::*;

    pub fn read(path: &Path) -> Result<Picture, String> {
        let args = |path: &Path, to: &Path| {
            let options = ["-v", "error", "-nostdin", "-i"];
            let mut all: Vec<OsString> = options.map(OsString::from).to_vec();
            all.push(path.into());
            let after = ["-frames:v", "1", "-c:v", "png", "-f", "image2pipe"];
            all.extend(after.map(OsString::from));
            all.push(to.into());
            all
        };
        convert("ffmpeg", args, path).map_err(|error| {
            let is_missing = Command::new("ffmpeg")
                .arg("-version")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_err();
            match is_missing {
                true => "Install FFmpeg to edit images of this format.".to_owned(),
                false => error,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::tests::Folder;

    #[test]
    fn a_picture() {
        let folder = Folder::new("decode");
        let picture = Picture {
            width: 2,
            height: 1,
            rgba: vec![1, 2, 3, 255, 4, 5, 6, 255],
        };
        let path = folder.write("a.png", &picture.to_png().unwrap());
        assert_eq!(read(&path), Ok(picture));
        let error = read(&folder.0.join("b.png")).unwrap_err();
        assert_eq!(error, "The file no longer exists.");
        assert!(read(&folder.0).is_err());
    }

    #[test]
    fn scratch_goes_away() {
        let scratch = Scratch::new().unwrap();
        let folder = scratch.0.clone();
        assert!(folder.is_dir());
        drop(scratch);
        assert!(!folder.exists());
    }
}
