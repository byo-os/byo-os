//! Copies in other formats, for others. `ffmpeg` makes those that aren't WAV.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use byo_capture::program;

pub const MISSING: &str = match cfg!(target_os = "macos") {
    true => "This format needs ffmpeg, which isn't installed. In a terminal: brew install ffmpeg",
    false => {
        "This format needs ffmpeg, which isn't installed. Get it with your package manager, or \
         save it as WAV."
    }
};

/// What it can be saved as, and how
const FORMATS: [(&str, &[&str]); 4] = [
    ("m4a", &["-c:a", "aac", "-b:a", "192k", "-f", "ipod"]),
    ("mp3", &["-c:a", "libmp3lame", "-q:a", "2", "-f", "mp3"]),
    ("flac", &["-c:a", "flac", "-f", "flac"]),
    ("opus", &["-c:a", "libopus", "-b:a", "128k", "-f", "opus"]),
];

pub const FILTERS: &str =
    "WAV, as it was recorded:*.wav;AAC:*.m4a;MP3:*.mp3;FLAC:*.flac;Opus:*.opus";

/// Write a copy, whose name says what kind it is. The error is for people.
pub fn export(from: &Path, to: &Path) -> Result<(), String> {
    let kind = to.extension().unwrap_or_default().to_string_lossy();
    let kind = kind.to_lowercase();
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let new: PathBuf = to.with_file_name(format!(".{name}.{}.part", std::process::id()));
    let result = match FORMATS.iter().find(|(name, _)| *name == kind) {
        Some((_, options)) => convert(from, &new, options),
        None if kind == "wav" => std::fs::copy(from, &new)
            .map(drop)
            .map_err(|e| e.to_string()),
        None => Err(format!("“.{kind}” isn't one of the formats here")),
    };
    let result = result.and_then(|()| std::fs::rename(&new, to).map_err(|e| e.to_string()));
    result.inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

fn convert(from: &Path, to: &Path, options: &[&str]) -> Result<(), String> {
    let program = program::find("ffmpeg").ok_or(MISSING)?;
    let output = Command::new(program)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(from)
        .args(options)
        .arg(to)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("ffmpeg doesn't start: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let errors = String::from_utf8_lossy(&output.stderr);
    let last = errors.lines().rfind(|l| !l.trim().is_empty());
    Err(last.unwrap_or("ffmpeg has failed").trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy() {
        let folder = std::env::temp_dir().join(format!("byo-export-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let from = folder.join("a.wav");
        std::fs::write(&from, "sound").unwrap();
        export(&from, &folder.join("b.WAV")).unwrap();
        assert_eq!(std::fs::read(folder.join("b.WAV")).unwrap(), b"sound");
        let error = export(&from, &folder.join("b.xyz")).unwrap_err();
        assert!(error.contains("xyz"), "{error}");
        // It isn't a recording, or there is no `ffmpeg`. Nothing is left either way.
        assert!(export(&from, &folder.join("b.flac")).is_err());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn all_formats_are_offered() {
        for (name, _) in FORMATS {
            assert!(FILTERS.contains(&format!("*.{name}")), "{name}");
        }
    }
}
