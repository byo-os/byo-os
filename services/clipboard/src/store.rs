//! The history on a disk, if someone has chosen that. Each is a file of its own, which only that person can
//! read: a line of JSON that says what it is, and then its forms one after the other.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::history::{Entry, Form, Source};

const END: &str = "clip";

/// More than settings allow
const MOST: u64 = 1 << 30;

pub fn folder() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|d| d.is_absolute());
    let data = data.unwrap_or_else(|| byo_kit::folders::home().join(".local/share"));
    data.join("byo-os/clipboard")
}

fn path_of(folder: &Path, id: u64) -> PathBuf {
    folder.join(format!("{id}.{END}"))
}

pub fn save(folder: &Path, entry: &Entry) -> io::Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    let forms: Vec<_> = entry
        .forms
        .iter()
        .map(|f| json!([f.kind, f.data.len()]))
        .collect();
    let head = json!({
        "app": entry.source.app,
        "icon": entry.source.icon,
        "time": entry.time,
        "pinned": entry.is_pinned,
        "forms": forms,
    });
    // Nobody sees a file that is only half there.
    let new = folder.join(format!("{}.new", entry.id));
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    let mut file = options.open(&new)?;
    writeln!(file, "{head}")?;
    for form in &entry.forms {
        file.write_all(&form.data)?;
    }
    file.sync_all()?;
    fs::rename(new, path_of(folder, entry.id))
}

pub fn remove(folder: &Path, id: u64) {
    if let Err(e) = fs::remove_file(path_of(folder, id))
        && e.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!("can't remove what was copied: {e}");
    }
}

fn files(folder: &Path) -> impl Iterator<Item = PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|e| e.path()).filter(|p| {
        let end = p.extension().unwrap_or_default();
        end == END || end == "new"
    })
}

/// Forget all of it.
pub fn clear(folder: &Path) {
    keep(folder, &[]);
}

/// Forget all but these.
pub fn keep(folder: &Path, ids: &[u64]) {
    let is_kept = |p: &PathBuf| ids.iter().any(|id| *p == path_of(folder, *id));
    for path in files(folder).filter(|p| !is_kept(p)) {
        if let Err(e) = fs::remove_file(&path) {
            tracing::warn!("can't remove {}: {e}", path.display());
        }
    }
}

pub fn load(folder: &Path) -> Vec<Entry> {
    let read = |path: PathBuf| {
        let entry = read(&path);
        if entry.is_none() {
            tracing::warn!("{} makes no sense", path.display());
        }
        entry
    };
    let whole = files(folder).filter(|p| p.extension().is_some_and(|e| e == END));
    whole.filter_map(read).collect()
}

fn read(path: &Path) -> Option<Entry> {
    let id = path.file_stem()?.to_str()?.parse().ok()?;
    if fs::metadata(path).ok()?.len() > MOST {
        return None;
    }
    let all = fs::read(path).ok()?;
    let line = all.iter().position(|b| *b == b'\n')?;
    let head: Value = serde_json::from_slice(&all[..line]).ok()?;
    let mut rest = &all[line + 1..];
    let mut forms = Vec::new();
    for form in head["forms"].as_array()? {
        let length = usize::try_from(form[1].as_u64()?).ok()?;
        let (data, after) = rest.split_at_checked(length)?;
        rest = after;
        forms.push(Form {
            kind: form[0].as_str()?.to_owned(),
            data: data.to_owned(),
        });
    }
    let text = |name: &str| head[name].as_str().unwrap_or_default().to_owned();
    let source = Source {
        app: text("app"),
        icon: text("icon"),
    };
    let mut entry = Entry::new(forms, source, head["time"].as_i64()?)?;
    entry.id = id;
    entry.is_pinned = head["pinned"].as_bool().unwrap_or(false);
    Some(entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt as _;

    #[test]
    fn it_is_there_again() {
        let folder = std::env::temp_dir().join(format!("byo-clipboard-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let form = |kind: &str, data: &[u8]| Form {
            kind: kind.to_owned(),
            data: data.to_owned(),
        };
        let forms = vec![form("text/plain", b"a\nb"), form("text/html", b"<b>\0")];
        let source = Source {
            app: "Notes".into(),
            icon: "apps:n".into(),
        };
        let mut entry = Entry::new(forms, source, 12).unwrap();
        entry.id = 5;
        entry.is_pinned = true;
        save(&folder, &entry).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().mode() & 0o777;
        assert_eq!((mode(&folder), mode(&path_of(&folder, 5))), (0o700, 0o600));
        // One that is damaged
        fs::write(
            folder.join("6.clip"),
            "{\"time\":1,\"forms\":[[\"text/plain\",9]]}\nx",
        )
        .unwrap();
        let all = load(&folder);
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].id, all[0].time, all[0].is_pinned), (5, 12, true));
        assert_eq!(
            (&all[0].forms, &all[0].source),
            (&entry.forms, &entry.source)
        );
        remove(&folder, 5);
        remove(&folder, 5);
        assert!(load(&folder).is_empty());
        save(&folder, &entry).unwrap();
        keep(&folder, &[5]);
        assert_eq!(load(&folder).len(), 1);
        clear(&folder);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        fs::remove_dir_all(&folder).unwrap();
    }
}
