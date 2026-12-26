//! Work that takes time, or that someone else does.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::content::file_name;

/// How often to say how far something is
const SAID: Duration = Duration::from_millis(250);

/// How long `shortcuts` may take to say what there is
#[cfg(target_os = "macos")]
const LISTING: Duration = Duration::from_secs(10);

/// Something to save
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    File(PathBuf),
    Text(String),
}

impl Source {
    pub fn size(&self) -> u64 {
        match self {
            Self::File(path) => std::fs::metadata(path).map_or(0, |m| m.len()),
            Self::Text(text) => text.len() as u64,
        }
    }

    fn read(&self) -> io::Result<Box<dyn Read + '_>> {
        Ok(match self {
            Self::File(path) => Box::new(File::open(path)?),
            Self::Text(text) => Box::new(text.as_bytes()),
        })
    }
}

/// A name that isn't taken in a folder
fn free(folder: &Path, name: &str) -> PathBuf {
    let path = folder.join(name);
    if std::fs::symlink_metadata(&path).is_err() {
        return path;
    }
    let (start, end) = match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    };
    let names = (2..).map(|n| folder.join(format!("{start} {n}{end}")));
    let mut free = names.filter(|p| std::fs::symlink_metadata(p).is_err());
    free.next().expect("there are enough numbers")
}

fn is_same(a: &Path, b: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().ok();
    real(a).is_some_and(|a| Some(a) == real(b))
}

/// Write something to a place, which is only there once all of it is. `tell` gets how much more there is.
fn write(source: &Source, to: &Path, tell: &mut dyn FnMut(u64)) -> io::Result<()> {
    if let Source::File(from) = source
        && is_same(from, to)
    {
        // It is there already.
        return Ok(());
    }
    let mut from = source.read()?;
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let folder = to.parent().unwrap_or(Path::new("/"));
    let part = free(folder, &format!(".{name}.part"));
    let copied = (|| {
        let mut out = File::create_new(&part)?;
        let mut buffer = vec![0; 256 * 1024];
        loop {
            let count = match from.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => count,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            out.write_all(&buffer[..count])?;
            tell(count as u64);
        }
        out.sync_all()?;
        std::fs::rename(&part, to)
    })();
    if copied.is_err() {
        drop(std::fs::remove_file(&part));
    }
    copied
}

/// Save a file at a place, or several in a folder, where nothing is replaced. `tell` gets how much is done.
pub fn save(
    sources: &[(String, Source)],
    to: &Path,
    is_folder: bool,
    tell: &dyn Fn(u64),
) -> io::Result<()> {
    let mut done = 0;
    let mut said = Instant::now();
    for (name, source) in sources {
        let to = match is_folder {
            true => free(to, &file_name(name)),
            false => to.to_owned(),
        };
        write(source, &to, &mut |more| {
            done += more;
            if said.elapsed() > SAID {
                said = Instant::now();
                tell(done);
            }
        })?;
    }
    Ok(())
}

/// A picture that stays where it is can be the wallpaper as it is. Others are copied.
pub fn keep_picture(path: &Path, folder: &Path) -> io::Result<PathBuf> {
    let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let cache = cache.unwrap_or_else(|| byo_kit::folders::home().join(".cache"));
    let short = [std::env::temp_dir(), "/tmp".into(), "/run".into(), cache];
    if !short.iter().any(|s| path.starts_with(s)) {
        return Ok(path.to_owned());
    }
    std::fs::create_dir_all(folder)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let to = free(folder, &file_name(&name));
    write(&Source::File(path.to_owned()), &to, &mut |_| ())?;
    Ok(to)
}

/// The names of Apple's Shortcuts of this person
#[cfg(target_os = "macos")]
pub fn shortcuts() -> Vec<String> {
    let mut command = Command::new("/usr/bin/shortcuts");
    let command = command.arg("list").stdin(Stdio::null());
    let Ok(mut child) = command.stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else {
        return Vec::new();
    };
    let out = child.stdout.take();
    let reading = std::thread::spawn(move || {
        let mut text = String::new();
        let read = out.map(|o| o.take(1024 * 1024).read_to_string(&mut text));
        read.is_some_and(|r| r.is_ok()).then_some(text)
    });
    let since = Instant::now();
    while matches!(child.try_wait(), Ok(None)) {
        if since.elapsed() > LISTING {
            drop(child.kill());
            drop(child.wait());
            return Vec::new();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let text = reading.join().ok().flatten().unwrap_or_default();
    // It would be an option otherwise.
    let names = text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('-'));
    names.map(str::to_owned).collect()
}

#[cfg(not(target_os = "macos"))]
pub fn shortcuts() -> Vec<String> {
    Vec::new()
}

/// `byo-share --feed file -- program arguments…`: become the program, with the file as its stdin. Programs that the
/// orchestrator starts for us have none, and there is no shell that could do it.
pub fn feed(arguments: &[String]) -> io::Error {
    use std::os::unix::process::CommandExt;
    let [file, dashes, program, rest @ ..] = arguments else {
        return io::Error::other("there is no program");
    };
    if dashes != "--" {
        return io::Error::other("there is no `--`");
    }
    let input = match File::open(file) {
        Ok(input) => input,
        Err(e) => return e,
    };
    // It is open, and nobody else needs it.
    if let Some(folder) = Path::new(file).parent() {
        drop(std::fs::remove_file(file));
        drop(std::fs::remove_dir(folder));
    }
    Command::new(program)
        .args(rest)
        .stdin(Stdio::from(input))
        .exec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let name = format!("byo-share-jobs-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn saving() {
        let folder = folder("saving");
        let text = |text: &str| Source::Text(text.into());
        let one = [("a.txt".to_owned(), text("new"))];
        let to = folder.join("b.txt");
        std::fs::write(&to, "old").unwrap();
        save(&one, &to, false, &|_| ()).unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "new");
        // Nothing is replaced, and nothing gets out of the folder.
        let several = [
            ("b.txt".to_owned(), text("2")),
            ("../b.txt".to_owned(), text("3")),
            ("copy".to_owned(), Source::File(to.clone())),
        ];
        save(&several, &folder, true, &|_| ()).unwrap();
        // A file that is saved where it is stays as it is.
        save(
            &[("b.txt".into(), Source::File(to.clone()))],
            &to,
            false,
            &|_| (),
        )
        .unwrap();
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
        assert_eq!(
            (read("b.txt"), read("b 2.txt"), read("copy")),
            ("new".into(), "2".into(), "new".into())
        );
        let gone = Source::File(folder.join("gone"));
        assert!(save(&[("x".into(), gone)], &folder, true, &|_| ()).is_err());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 4);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn pictures_that_would_be_gone() {
        let folder = folder("pictures");
        let picture = folder.join("a.png");
        std::fs::write(&picture, "x").unwrap();
        let kept = keep_picture(&picture, &folder.join("kept")).unwrap();
        assert_eq!(kept, folder.join("kept/a.png"));
        assert!(kept.exists());
        let other = Path::new("/home/ana/a.png");
        assert_eq!(keep_picture(other, &folder).unwrap(), other);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
