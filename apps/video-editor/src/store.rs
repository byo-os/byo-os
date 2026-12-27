//! Projects as files. The one that someone works on is saved all the time, so nothing is lost in a crash.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use byo_kit::folders;
use serde_json::{Value, json};

use crate::project::Project;
use crate::time::Time;

/// How files of projects end
pub const ENDING: &str = "byovideo";

/// Projects are lists of clips. What is larger isn't one.
const MOST: u64 = 32 << 20;

/// What someone was working on
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Draft {
    pub project: Project,
    /// Where it was saved, if it was
    pub file: Option<PathBuf>,
    pub position: Time,
}

pub fn folder() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|d| d.is_absolute());
    let data = data.unwrap_or_else(|| folders::home().join(".local/share"));
    data.join("byo-os/video-editor")
}

pub fn is_project(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ENDING))
}

fn draft_file(folder: &Path) -> PathBuf {
    folder.join("draft.json")
}

/// Write a file so that there is always either the old or the new one.
fn write(path: &Path, content: &Value) -> io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("/"));
    std::fs::create_dir_all(folder)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let new = path.with_file_name(format!(".{name}.{}.new", std::process::id()));
    let text = serde_json::to_string_pretty(content)?;
    let result = std::fs::File::create(&new).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        std::fs::rename(&new, path)
    });
    result.inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

fn read(path: &Path) -> Result<Value, String> {
    let info = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !info.is_file() || info.len() > MOST {
        return Err("This isn’t a Video Editor project.".to_owned());
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|_| "This isn’t a Video Editor project.".to_owned())
}

pub fn save(path: &Path, project: &Project) -> Result<(), String> {
    write(path, &project.to_json()).map_err(|e| e.to_string())
}

pub fn open(path: &Path) -> Result<Project, String> {
    Project::from_json(&read(path)?)
}

/// Keep what someone is working on.
pub fn keep(folder: &Path, draft: &Draft) -> Result<(), String> {
    let all = json!({
        "project": draft.project.to_json(),
        "file": draft.file.as_ref().map(|f| f.to_string_lossy()),
        "position": draft.position.0,
    });
    write(&draft_file(folder), &all).map_err(|e| e.to_string())
}

/// What someone was working on the last time
pub fn kept(folder: &Path) -> Draft {
    let Ok(all) = read(&draft_file(folder)) else {
        return Draft::default();
    };
    let project = Project::from_json(&all["project"]).unwrap_or_default();
    let file = all["file"].as_str().map(PathBuf::from);
    Draft {
        project,
        file: file.filter(|f| f.is_absolute()),
        position: Time(all["position"].as_i64().unwrap_or(0).max(0)),
    }
}

/// Where a file can be written without replacing another one
pub fn free(path: PathBuf) -> PathBuf {
    let is_there = |p: &Path| std::fs::symlink_metadata(p).is_ok();
    if !is_there(&path) {
        return path;
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let kind = path.extension().unwrap_or_default().to_string_lossy();
    let mut others = (2_u32..).map(|n| path.with_file_name(format!("{stem} {n}.{kind}")));
    let other = others.find(|p| !is_there(p));
    other.unwrap_or_else(|| path.clone())
}

/// The name that someone has chosen, with the right ending. If that makes it another one, nobody was asked whether
/// it may be replaced, so it is one that there isn't yet.
pub fn with_ending(path: &Path, ending: &str, known: &[&str]) -> PathBuf {
    let has = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    if has == ending {
        return path.to_owned();
    }
    // A name can have a dot in it.
    let new = match known.contains(&&*has) {
        true => path.with_extension(ending),
        false => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            path.with_file_name(format!("{name}.{ending}"))
        }
    };
    free(new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::two;

    fn test_folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("byo-video-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn nothing_is_lost() {
        let folder = test_folder("draft");
        assert_eq!(kept(&folder), Draft::default());
        let draft = Draft {
            project: two().0,
            file: Some("/x/ä.byovideo".into()),
            position: Time(77),
        };
        keep(&folder, &draft).unwrap();
        keep(&folder, &draft).unwrap();
        assert_eq!(kept(&folder), draft);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        std::fs::write(folder.join("draft.json"), "{\"project\"").unwrap();
        assert_eq!(kept(&folder), Draft::default());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn projects() {
        let folder = test_folder("projects");
        let path = folder.join("a.byovideo");
        assert!(is_project(&path) && !is_project(Path::new("/a.mp4")));
        let (project, _) = two();
        save(&path, &project).unwrap();
        assert_eq!(open(&path), Ok(project));
        assert!(open(&folder).is_err());
        std::fs::write(&path, "hello").unwrap();
        assert!(open(&path).unwrap_err().contains("project"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn names_of_results() {
        let folder = test_folder("names");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.mp4"), "").unwrap();
        let name = |name: &str| {
            let path = with_ending(&folder.join(name), "mp4", &["mov", "mp4"]);
            path.file_name().unwrap().to_string_lossy().into_owned()
        };
        // They were asked about this one.
        assert_eq!(name("a.mp4"), "a.mp4");
        assert_eq!(name("a.mov"), "a 2.mp4");
        assert_eq!(name("a"), "a 2.mp4");
        assert_eq!(name("1.5 times"), "1.5 times.mp4");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
