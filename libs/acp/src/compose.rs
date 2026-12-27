//! What someone writes to an agent: text, files that are mentioned in it with `@`, and what is attached.

use std::cmp::Reverse;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use byo_kit::out::base64;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// So many files of a folder can be found.
const MOST_FILES: usize = 20_000;

/// Larger pictures are only mentioned.
const LARGEST_PICTURE: u64 = 5 << 20;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Attachment {
    File(#[serde(with = "crate::news::lossy")] PathBuf),
    /// One that was pasted: its type, and what is in it
    Picture(String, #[serde(with = "crate::news::bytes")] Vec<u8>),
}

impl Attachment {
    pub fn name(&self) -> String {
        match self {
            Self::File(path) => crate::paths::show(path),
            Self::Picture(..) => "Pasted image".to_owned(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub text: String,
    pub with: Vec<Attachment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    /// `/`, for what the agent offers
    Command,
    /// `@`
    File,
}

/// What someone is about to write: from the sign up to the caret, in characters
pub fn token(text: &str, caret: usize) -> Option<(Sign, Range<usize>, String)> {
    let before: Vec<char> = text.chars().take(caret).collect();
    let is_end = |c: &char| c.is_whitespace();
    let start = before.iter().rposition(is_end).map_or(0, |i| i + 1);
    let word: String = before[start..].iter().collect();
    let range = start..before.len();
    if let Some(name) = word.strip_prefix('@') {
        return Some((Sign::File, range, name.to_owned()));
    }
    let name = word.strip_prefix('/').filter(|_| start == 0)?;
    Some((Sign::Command, range, name.to_owned()))
}

/// How a file is written in the text
pub fn mention(path: &str) -> String {
    match path.contains(char::is_whitespace) {
        true => format!("@\"{path}\" "),
        false => format!("@{path} "),
    }
}

/// The files in the folder that are mentioned in the text. Those that aren't there are just words.
fn mentioned(text: &str, folder: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    let mut before = ' ';
    for (at, c) in text.char_indices() {
        let last = std::mem::replace(&mut before, c);
        if c != '@' || last.is_alphanumeric() {
            continue;
        }
        let rest = &text[at + 1..];
        let names = match rest.strip_prefix('"') {
            Some(rest) => [rest.split('"').next().unwrap_or_default(); 2],
            None => {
                let word = rest.split(char::is_whitespace).next().unwrap_or_default();
                // Signs after it usually belong to the sentence.
                [
                    word,
                    word.trim_end_matches(['.', ',', ':', ';', '?', '!', ')']),
                ]
            }
        };
        let is_name = |n: &&str| !n.is_empty() && !Path::new(n).is_absolute();
        let mut paths = names.into_iter().filter(is_name).map(|n| folder.join(n));
        if let Some(path) = paths.find(|p| p.exists() && !all.contains(p)) {
            all.push(path);
        }
    }
    all
}

/// The types of pictures that agents know
pub fn picture_type(data: &[u8]) -> Option<&'static str> {
    Some(match data {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xff, 0xd8, 0xff, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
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
        ] => "image/webp",
        _ => return None,
    })
}

fn link(path: &Path) -> Value {
    let name = path.file_name().unwrap_or(path.as_os_str());
    json!({
        "type": "resource_link",
        "uri": byo_kit::uri::of_paths(&[path]).trim(),
        "name": name.to_string_lossy(),
    })
}

fn picture(path: &Path) -> Option<Value> {
    let is_right = |m: &std::fs::Metadata| m.is_file() && m.len() <= LARGEST_PICTURE;
    path.metadata().ok().filter(is_right)?;
    let data = std::fs::read(path).ok()?;
    let kind = picture_type(&data)?;
    Some(json!({"type": "image", "mimeType": kind, "data": base64(&data)}))
}

impl Message {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.with.is_empty()
    }

    /// The `ContentBlock`s of it
    pub fn blocks(&self, folder: &Path, takes_pictures: bool) -> Vec<Value> {
        let mut all = Vec::new();
        if !self.text.trim().is_empty() {
            all.push(json!({"type": "text", "text": self.text.trim()}));
        }
        all.extend(mentioned(&self.text, folder).iter().map(|p| link(p)));
        all.extend(self.with.iter().filter_map(|a| {
            match a {
                Attachment::File(path) => {
                    let picture = takes_pictures.then(|| picture(path)).flatten();
                    Some(picture.unwrap_or_else(|| link(path)))
                }
                Attachment::Picture(kind, data) => takes_pictures
                    .then(|| json!({"type": "image", "mimeType": kind, "data": base64(data)})),
            }
        }));
        all
    }
}

fn from_git(folder: &Path) -> Option<Vec<String>> {
    let output = Command::new(crate::agents::find("git")?)
        // Settings of the folder could make it start other programs.
        .args([
            "-c",
            "core.fsmonitor=false",
            "ls-files",
            "-coz",
            "--exclude-standard",
        ])
        .current_dir(folder)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let names = output.stdout.split(|b| *b == 0).filter(|n| !n.is_empty());
    let names = names.map(|n| String::from_utf8_lossy(n).into_owned());
    Some(names.take(MOST_FILES).collect())
}

fn from_disk(folder: &Path) -> Vec<String> {
    const SKIPPED: [&str; 4] = ["node_modules", "target", "build", "dist"];
    let mut all = Vec::new();
    // Those that are less deep come first.
    let mut folders = std::collections::VecDeque::from([PathBuf::new()]);
    let mut left = 5 * MOST_FILES;
    while let Some(place) = folders.pop_front() {
        let Ok(entries) = std::fs::read_dir(folder.join(&place)) else {
            continue;
        };
        for entry in entries.flatten() {
            left = left.saturating_sub(1);
            if all.len() >= MOST_FILES || left == 0 {
                return all;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let path = place.join(&*name);
            // Links to folders aren't followed, as they can go around in circles.
            match entry.file_type() {
                _ if name.starts_with('.') => {}
                Ok(kind) if kind.is_dir() && !SKIPPED.contains(&&*name) => folders.push_back(path),
                Ok(kind) if !kind.is_dir() => all.push(path.to_string_lossy().into_owned()),
                _ => {}
            }
        }
    }
    all
}

/// The files in a folder, without those that git ignores. This can take a while.
pub fn files(folder: &Path) -> Vec<String> {
    from_git(folder).unwrap_or_else(|| from_disk(folder))
}

/// Those that fit best to what was written
pub fn best<'a>(files: &'a [String], query: &str, most: usize) -> Vec<&'a str> {
    let rank = |path: &'a String| {
        let name = path.rsplit('/').next().unwrap_or(path);
        let rank = match query.is_empty() {
            true => 0,
            false => byo_kit::find::rank(&[name, path], query)?,
        };
        // The best ones have the highest rank.
        Some((
            Reverse(rank),
            path.matches('/').count(),
            path.len(),
            path.as_str(),
        ))
    };
    let mut all: Vec<_> = files.iter().filter_map(rank).collect();
    all.sort_unstable();
    all.into_iter().take(most).map(|(.., path)| path).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::testing::Folder;

    #[test]
    fn what_is_being_written() {
        let is = |sign, range, name: &str| Some((sign, range, name.to_owned()));
        assert_eq!(token("/he", 3), is(Sign::Command, 0..3, "he"));
        assert_eq!(token("see /he", 7), None);
        assert_eq!(token("é @src/m more", 8), is(Sign::File, 2..8, "src/m"));
        assert_eq!(token("ana@x.org", 9), None);
        assert_eq!(token("@a b", 4), None);
        assert_eq!(token("", 0), None);
    }

    #[test]
    fn blocks() {
        let folder = Folder::new();
        std::fs::write(folder.join("a b.txt"), "x").unwrap();
        std::fs::write(folder.join("c.rs"), "x").unwrap();
        std::fs::write(folder.join("d.png"), b"\x89PNG....").unwrap();
        let message = Message {
            text: format!(
                "Look at {}and @c.rs, not @nothing or x@c.rs",
                mention("a b.txt")
            ),
            with: vec![Attachment::File(folder.join("d.png"))],
        };
        let kinds = |pictures| {
            let blocks = message.blocks(&folder, pictures);
            let kind = |b: &Value| b["type"].as_str().unwrap().to_owned();
            blocks.iter().map(kind).collect::<Vec<_>>()
        };
        assert_eq!(
            kinds(true),
            ["text", "resource_link", "resource_link", "image"]
        );
        assert_eq!(
            kinds(false),
            ["text", "resource_link", "resource_link", "resource_link"]
        );
        let uri = message.blocks(&folder, true)[1]["uri"].clone();
        let uri = uri.as_str().unwrap();
        assert!(
            uri.starts_with("file:///") && uri.ends_with("a%20b.txt"),
            "{uri}"
        );
    }

    #[test]
    fn finding_files() {
        let folder = Folder::new();
        std::fs::create_dir_all(folder.join("src/deep")).unwrap();
        std::fs::create_dir_all(folder.join("node_modules")).unwrap();
        for name in [
            "src/main.rs",
            "src/deep/main.rs",
            "README.md",
            ".hidden",
            "node_modules/x",
        ] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        let files = from_disk(&folder);
        assert_eq!(files.len(), 3);
        assert_eq!(best(&files, "main", 9), ["src/main.rs", "src/deep/main.rs"]);
        assert_eq!(best(&files, "", 1), ["README.md"]);
    }
}
