//! Our files, which nobody else can read: what someone has shares of is private.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use byo_kit::folders;

fn folder(variable: &str, usual: &str) -> PathBuf {
    let set = std::env::var_os(variable).map(PathBuf::from);
    let set = set.filter(|f| f.is_absolute());
    let base = set.unwrap_or_else(|| folders::home().join(usual));
    base.join("byo-os/stocks")
}

pub fn data() -> PathBuf {
    folder("XDG_DATA_HOME", ".local/share")
}

pub fn cache() -> PathBuf {
    folder("XDG_CACHE_HOME", ".cache")
}

/// Write a file so that it is either the old or the new one.
pub fn write(path: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    let new = PathBuf::from(new);
    // One that is left from a crash could have other permissions.
    let _ = fs::remove_file(&new);
    let result = (|| {
        let mut options = OpenOptions::new();
        let mut file = options
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&new)?;
        file.write_all(content)?;
        file.sync_all()?;
        fs::rename(&new, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
}

/// The key for Alpha Vantage, which is empty if there is none
pub struct Key {
    path: Option<PathBuf>,
    pub now: String,
}

/// What a key can look like
pub fn is_key(text: &str) -> bool {
    (8..=64).contains(&text.len()) && text.chars().all(|c| c.is_ascii_alphanumeric())
}

impl Key {
    pub fn load(path: PathBuf) -> Self {
        let now = fs::read_to_string(&path).unwrap_or_default();
        let now = now.trim();
        Self {
            now: if is_key(now) {
                now.to_owned()
            } else {
                String::new()
            },
            path: Some(path),
        }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            path: None,
            now: String::new(),
        }
    }

    /// Use another one, or none if it is empty.
    pub fn set(&mut self, key: &str) -> io::Result<()> {
        if let Some(path) = &self.path {
            match key {
                "" => match fs::remove_file(path) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                },
                key => write(path, key.as_bytes())?,
            }
        }
        key.clone_into(&mut self.now);
        Ok(())
    }
}

#[cfg(test)]
pub mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// A folder that goes when this does
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("byo-stocks-test-{}-{n}", std::process::id());
            Self(std::env::temp_dir().join(name))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn keys() {
        let folder = Folder::new();
        let path = folder.0.join("a/key");
        let mut key = Key::load(path.clone());
        assert_eq!(key.now, "");
        key.set("ABCDEF123456").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(Key::load(path.clone()).now, "ABCDEF123456");
        key.set("").unwrap();
        key.set("").unwrap();
        assert!(!path.exists() && key.now.is_empty());
        assert!(!is_key("a&b=cdefgh") && !is_key("short"));
    }
}
