//! Which files an agent may have without anyone being asked.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

/// Larger files aren't text that anyone works with.
const LARGEST: u64 = 16 << 20;

/// Files and folders that say what programs do or may do. An agent that changes them could give itself more
/// rights, or have something run later.
const RULES: [&str; 15] = [
    ".git",
    ".hg",
    ".husky",
    ".vscode",
    ".idea",
    ".zed",
    ".cursor",
    ".claude",
    ".codex",
    ".agents",
    ".gemini",
    ".grok",
    ".envrc",
    ".mcp.json",
    ".github",
];

#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    /// In the folder of the session, at this path without any links in it
    Inside(PathBuf),
    /// In it as well, but it is one of the [`RULES`].
    Rule(PathBuf),
    /// Somewhere else
    Outside(PathBuf),
}

impl Place {
    pub fn path(&self) -> &Path {
        match self {
            Self::Inside(path) | Self::Rule(path) | Self::Outside(path) => path,
        }
    }
}

/// Where a path really is, through all links. What isn't there yet is added to the closest folder that is.
pub fn resolve(path: &Path) -> io::Result<PathBuf> {
    if !path.is_absolute() {
        return Err(io::Error::other("the path isn’t absolute"));
    }
    let mut missing = Vec::new();
    let mut here = path;
    loop {
        match here.canonicalize() {
            Ok(found) => {
                // `join` with nothing would add a slash at the end.
                let names = missing.iter().rev();
                return Ok(names.fold(found, |path, name| path.join(name)));
            }
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            Err(_) => {}
        }
        // A link to nothing: whoever writes to it would make a file elsewhere.
        if here.symlink_metadata().is_ok_and(|m| m.is_symlink()) {
            return Err(io::Error::other(
                "it is a link to something that isn’t there",
            ));
        }
        let Some(Component::Normal(name)) = here.components().next_back() else {
            return Err(io::Error::other("the folder isn’t there"));
        };
        missing.push(name.to_owned());
        here = here.parent().unwrap_or(Path::new("/"));
    }
}

/// `folder` is that of the session.
pub fn place(folder: &Path, path: &Path) -> io::Result<Place> {
    let folder = folder.canonicalize()?;
    let path = resolve(path)?;
    let Ok(inside) = path.strip_prefix(&folder) else {
        return Ok(Place::Outside(path));
    };
    let is_rule = |part: Component| {
        let name = part.as_os_str().to_string_lossy().to_lowercase();
        // macOS and some disks don't tell large letters from small ones.
        RULES.contains(&name.as_str())
    };
    Ok(match inside.components().any(is_rule) {
        true => Place::Rule(path),
        false => Place::Inside(path),
    })
}

fn open(options: &mut fs::OpenOptions, path: &Path) -> io::Result<File> {
    // The path was looked at already, so a link there now is a new one.
    let options = options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let file = options.open(path)?;
    match file.metadata()?.is_file() {
        true => Ok(file),
        false => Err(io::Error::other("it isn’t a file")),
    }
}

/// The text of a file, or some of its lines. `line` is the first one, from 1.
pub fn read(path: &Path, line: Option<u64>, limit: Option<u64>) -> io::Result<String> {
    let mut data = Vec::new();
    let file = open(File::options().read(true), path)?;
    file.take(LARGEST + 1).read_to_end(&mut data)?;
    if data.len() as u64 > LARGEST {
        return Err(io::Error::other("the file is too large"));
    }
    let text = String::from_utf8(data).map_err(|_| io::Error::other("it isn’t text"))?;
    if line.is_none() && limit.is_none() {
        return Ok(text);
    }
    let count = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    let lines = text
        .split_inclusive('\n')
        .skip(count(line.unwrap_or(1).saturating_sub(1)));
    Ok(lines.take(limit.map_or(usize::MAX, count)).collect())
}

/// Write a file so that there is either the old or the new one, whatever happens.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(folder)?;
    let old = match path.symlink_metadata() {
        Ok(old) if !old.is_file() => return Err(io::Error::other("it isn’t a file")),
        Ok(old) => Some(old),
        Err(_) => None,
    };
    if old.as_ref().is_some_and(|o| o.permissions().readonly()) {
        return Err(io::Error::other("it can only be read"));
    }
    // One with several names has to stay the same file.
    if old.as_ref().is_some_and(|o| o.nlink() > 1) {
        return open(File::options().write(true).truncate(true), path)?.write_all(text.as_bytes());
    }
    let new = folder.join(format!(
        ".{}.{}.new",
        name.to_string_lossy(),
        std::process::id()
    ));
    let mode = old.map(|o| o.permissions().mode() & 0o7777);
    let result = File::options()
        .write(true)
        .create_new(true)
        .open(&new)
        .and_then(|mut file| {
            if let Some(mode) = mode {
                file.set_permissions(fs::Permissions::from_mode(mode))?;
            }
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&new, path));
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
}

/// As people write it, with `~` for the home folder
pub fn show(path: &Path) -> String {
    let home = byo_kit::folders::home();
    match path.strip_prefix(&home) {
        Ok(rest) if home != Path::new("/") => match rest.as_os_str().is_empty() {
            true => "~".to_owned(),
            false => format!("~/{}", rest.display()),
        },
        _ => path.display().to_string(),
    }
}

/// The other way around
pub fn from_text(text: &str) -> PathBuf {
    let text = text.trim();
    match (text, text.strip_prefix("~/")) {
        ("~", _) => byo_kit::folders::home(),
        (_, Some(rest)) => byo_kit::folders::home().join(rest),
        _ => text.into(),
    }
}

/// A folder for a test, which is gone with it
#[doc(hidden)]
pub mod testing {
    use std::ops::Deref;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    pub struct Folder(PathBuf);

    impl Folder {
        pub fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let next = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("byo-agents-{}-{next}", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&path).unwrap();
            Self(path.canonicalize().unwrap())
        }
    }

    impl Deref for Folder {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::testing::Folder;
    use super::*;

    #[test]
    fn inside_and_outside() {
        let all = Folder::new();
        let work = all.join("work");
        fs::create_dir_all(work.join("src")).unwrap();
        fs::create_dir_all(all.join("work-2")).unwrap();
        fs::write(all.join("secret"), "x").unwrap();
        fs::write(work.join("src/a.rs"), "x").unwrap();
        let at = |path: &str| place(&work, &work.join(path));
        let inside = |path: &str| Place::Inside(work.join(path));
        assert_eq!(at("src/a.rs").unwrap(), inside("src/a.rs"));
        assert_eq!(at("src/../src/a.rs").unwrap(), inside("src/a.rs"));
        assert_eq!(at("new/deep/b.rs").unwrap(), inside("new/deep/b.rs"));
        let secret = Place::Outside(all.join("secret"));
        assert_eq!(at("../secret").unwrap(), secret);
        // Not the same folder, though it starts with the same letters
        let other = Place::Outside(all.join("work-2/a"));
        assert_eq!(at("../work-2/a").unwrap(), other);
        assert!(at("new/../../secret").is_err());
        assert!(place(&work, Path::new("src/a.rs")).is_err());
    }

    #[test]
    fn links() {
        let all = Folder::new();
        let work = all.join("work");
        fs::create_dir_all(&work).unwrap();
        fs::write(all.join("secret"), "x").unwrap();
        symlink(all.join("secret"), work.join("file")).unwrap();
        symlink(&*all, work.join("folder")).unwrap();
        symlink(all.join("nothing"), work.join("dead")).unwrap();
        let at = |path: &str| place(&work, &work.join(path));
        let secret = Place::Outside(all.join("secret"));
        assert_eq!(at("file").unwrap(), secret);
        assert_eq!(at("folder/secret").unwrap(), secret);
        let new = Place::Outside(all.join("new"));
        assert_eq!(at("folder/new").unwrap(), new);
        assert!(at("dead").is_err());
        assert!(at("dead/more").is_err());
        // The folder itself can be one.
        symlink(&work, all.join("link")).unwrap();
        let path = all.join("link/a");
        let found = place(&all.join("link"), &path).unwrap();
        assert_eq!(found, Place::Inside(work.join("a")));
        // One that takes the place of a file after it was looked at
        assert!(read(&work.join("file"), None, None).is_err());
    }

    #[test]
    fn rules() {
        let work = Folder::new();
        fs::create_dir_all(work.join(".git/hooks")).unwrap();
        let is_rule = |path: &str| matches!(place(&work, &work.join(path)), Ok(Place::Rule(_)));
        for path in [
            ".git/hooks/pre-commit",
            ".GIT/config",
            "a/.claude/settings.json",
            ".github/workflows/ci.yml",
            ".mcp.json",
        ] {
            assert!(is_rule(path), "{path}");
        }
        assert!(!is_rule(".gitignore") && !is_rule("src/git"));
    }

    #[test]
    fn reading_and_writing() {
        let work = Folder::new();
        let path = work.join("a/b.txt");
        write(&path, "one\ntwo\nthree\n").unwrap();
        assert_eq!(read(&path, None, None).unwrap(), "one\ntwo\nthree\n");
        assert_eq!(read(&path, Some(2), Some(1)).unwrap(), "two\n");
        assert_eq!(read(&path, None, Some(2)).unwrap(), "one\ntwo\n");
        assert_eq!(read(&path, Some(9), None).unwrap(), "");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        write(&path, "new").unwrap();
        let mode = path.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(
            (read(&path, None, None).unwrap().as_str(), mode),
            ("new", 0o755)
        );
        assert_eq!(fs::read_dir(work.join("a")).unwrap().count(), 1);
        fs::hard_link(&path, work.join("other")).unwrap();
        write(&path, "both").unwrap();
        assert_eq!(read(&work.join("other"), None, None).unwrap(), "both");
        assert!(write(&work.join("a"), "x").is_err());
        assert!(read(&work, None, None).is_err());
        fs::write(work.join("data"), [0xff, 0]).unwrap();
        assert!(read(&work.join("data"), None, None).is_err());
    }
}
