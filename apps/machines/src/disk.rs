//! Disks of machines, which are files in the format of QEMU, and the program `qemu-img` that makes and changes them.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use byo_kit::programs;
use byo_kit::tr;
use serde_json::Value;

/// Formats of others that a disk can be made from
const FORMATS: [&str; 6] = ["qcow2", "raw", "vdi", "vhdx", "vpc", "vmdk"];

/// An image isn't made of more files than that.
const MOST_FILES: usize = 300;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    pub id: String,
    pub name: String,
    /// In seconds since 1970
    pub time: i64,
}

/// What `qemu-img` says about a disk
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Info {
    pub format: String,
    /// How large it is for the machine, and here, in bytes
    pub size: u64,
    pub used: u64,
    pub snapshots: Vec<Snapshot>,
    /// Other files that belong to it
    pub others: Vec<String>,
}

impl Info {
    fn parse(text: &str) -> Option<Self> {
        let all: Value = serde_json::from_str(text).ok()?;
        let words = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let snapshot = |s: &Value| Snapshot {
            id: words(&s["id"]),
            name: words(&s["name"]),
            time: s["date-sec"].as_i64().unwrap_or(0),
        };
        let snapshots = all["snapshots"].as_array();
        let snapshots = snapshots.map(|all| all.iter().map(snapshot).collect());
        let more = &all["format-specific"]["data"];
        let mut others: Vec<_> = [&all["backing-filename"], &more["data-file"]]
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        let extents = more["extents"].as_array();
        let extents = extents.into_iter().flatten();
        others.extend(extents.map(|e| words(&e["filename"])));
        Some(Self {
            format: words(&all["format"]),
            size: all["virtual-size"].as_u64()?,
            used: all["actual-size"].as_u64().unwrap_or(0),
            snapshots: snapshots.unwrap_or_default(),
            others,
        })
    }

    /// An image can say that a part of it is in any other file, which the machine could read then. Only those next to it
    /// are fine, as some formats have several.
    fn is_safe(&self, path: &Path) -> bool {
        self.others.iter().all(|other| {
            let other = Path::new(other);
            let is_plain = !other
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir));
            let folder = other.parent().filter(|f| !f.as_os_str().is_empty());
            is_plain && folder.is_none_or(|f| Some(f) == path.parent())
        })
    }
}

/// Whether the disk of a machine is a whole one, as someone else may have made it: it may not be in several files.
pub fn check(path: &Path) -> Result<(), String> {
    let mut start = [0; 80];
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let file = File::open(path);
    let mut file = file.map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => tr!("The disk “{name}” is missing.", name),
        _ => tr!("Couldn’t open the disk “{name}”: {error}", name, error = e),
    })?;
    let is_read = file.read_exact(&mut start).is_ok();
    if !is_read || !start.starts_with(b"QFI\xfb") {
        return Err(tr!(
            "“{name}” isn’t a disk image in the QCOW2 format.",
            name
        ));
    }
    let has_other = start[8..16] != [0; 8];
    // Older versions have something else there.
    let is_new = start[7] >= 3;
    let has_data_file = is_new && start[79] & 4 != 0;
    if has_other || has_data_file {
        return Err(tr!(
            "The disk “{name}” depends on another file, which isn’t supported.",
            name
        ));
    }
    Ok(())
}

pub struct Tool(pub PathBuf);

impl Tool {
    /// `words` are always ours. Paths and names come after them, and are never taken for options, as paths are whole ones.
    fn command(&self, words: &[&str], rest: &[&OsStr]) -> Command {
        let mut command = Command::new(&self.0);
        command
            .args(words)
            .args(rest)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// This can work long, for example on a snapshot of a large disk.
    fn run(&self, words: &[&str], rest: &[&OsStr]) -> Result<String, String> {
        let output = self.command(words, rest).output();
        let output = output.map_err(|e| e.to_string())?;
        match output.status.success() {
            true => Ok(String::from_utf8_lossy(&output.stdout).into_owned()),
            false => Err(reason(&String::from_utf8_lossy(&output.stderr))),
        }
    }

    /// Also while the machine runs. Without a `format`, it finds out which one it is.
    pub fn info(&self, path: &Path, format: Option<&str>) -> Result<Info, String> {
        let mut words = vec!["info", "--output=json", "-U"];
        words.extend(format.into_iter().flat_map(|f| ["-f", f]));
        let mut command = self.command(&words, &[path.as_os_str()]);
        let done = programs::run(&mut command, Duration::from_secs(20));
        let done = done.map_err(|e| e.to_string())?;
        if !done.is_right() {
            return Err(reason(&done.errors));
        }
        let text = done.text();
        Info::parse(&text).ok_or_else(|| tr!("Unknown disk format").to_owned())
    }

    pub fn create(&self, path: &Path, gigabytes: u32) -> Result<(), String> {
        let size = format!("{gigabytes}G");
        let rest = [path.as_os_str(), OsStr::new(&size)];
        // On btrfs, a file that is written to everywhere would soon be in very many pieces. Others ignore this.
        let how = ["create", "-q", "-f", "qcow2", "-o", "nocow=on"];
        self.run(&how, &rest).map(drop)
    }

    pub fn grow(&self, path: &Path, gigabytes: u32) -> Result<(), String> {
        let size = format!("{gigabytes}G");
        let rest = [path.as_os_str(), OsStr::new(&size)];
        self.run(&["resize", "-q", "-f", "qcow2"], &rest).map(drop)
    }

    pub fn take_snapshot(&self, path: &Path, name: &str) -> Result<(), String> {
        self.snapshot("-c", name, path)
    }

    pub fn restore(&self, path: &Path, id: &str) -> Result<(), String> {
        self.snapshot("-a", id, path)
    }

    pub fn delete_snapshot(&self, path: &Path, name: &str) -> Result<(), String> {
        // It would take the first one.
        let info = self.info(path, Some("qcow2"))?;
        if info.snapshots.iter().filter(|s| s.name == name).count() > 1 {
            return Err(tr!(
                "Several snapshots have this name. Start the machine to delete one of them."
            )
            .to_owned());
        }
        self.snapshot("-d", name, path)
    }

    fn snapshot(&self, what: &str, name: &str, path: &Path) -> Result<(), String> {
        let words = ["snapshot", "-q", what, name];
        self.run(&words, &[path.as_os_str()]).map(drop)
    }

    /// The image, unless it or anything that it is made of needs files from elsewhere
    fn whole(&self, path: &Path) -> Result<Info, String> {
        let first = self.info(path, None)?;
        let mut rest = vec![(path.to_owned(), first.clone())];
        let mut count = 0;
        while let Some((path, info)) = rest.pop() {
            count += 1;
            if !info.is_safe(&path) || count > MOST_FILES {
                let why =
                    tr!("This image depends on files in other folders, which isn’t supported.");
                return Err(why.to_owned());
            }
            for other in &info.others {
                let other = path.parent().unwrap_or(Path::new("/")).join(other);
                if other != path {
                    let info = self.info(&other, None)?;
                    rest.push((other, info));
                }
            }
        }
        Ok(first)
    }

    /// Make a disk of our own from an image. `say` hears how far it is, in percent.
    pub fn import(
        &self,
        from: &Path,
        to: &Path,
        is_cancelled: &Arc<AtomicBool>,
        say: impl Fn(f64),
    ) -> Result<(), String> {
        let info = self.whole(from)?;
        if !FORMATS.contains(&&*info.format) {
            return Err(tr!(
                "Images in the format “{format}” aren’t supported.",
                format = info.format
            ));
        }
        let words = [
            "convert",
            "-p",
            "-f",
            &*info.format,
            "-O",
            "qcow2",
            "-o",
            "nocow=on",
        ];
        let mut command = self.command(&words, &[from.as_os_str(), to.as_os_str()]);
        let mut child = command.spawn().map_err(|e| e.to_string())?;
        // It writes little there, so nobody has to read it at the same time.
        let errors = child.stderr.take();
        let mut progress = child.stdout.take().expect("there is a pipe");
        let (mut buffer, mut line) = ([0; 256], String::new());
        while let Ok(count @ 1..) = progress.read(&mut buffer) {
            if is_cancelled.load(Ordering::Relaxed) {
                let _ = child.kill();
                break;
            }
            for byte in &buffer[..count] {
                match byte {
                    b'\r' | b'\n' => line.clear(),
                    b')' => {
                        say(percent(&line).unwrap_or(0.0));
                        line.clear();
                    }
                    byte if line.len() < 100 => line.push(char::from(*byte)),
                    _ => {}
                }
            }
        }
        let status = child.wait().map_err(|e| e.to_string())?;
        let mut why = String::new();
        if let Some(errors) = errors {
            let _ = errors.take(10_000).read_to_string(&mut why);
        }
        match status.success() {
            true => Ok(()),
            false => Err(reason(&why)),
        }
    }
}

/// How far it is, from `    (12.50/100%`
fn percent(line: &str) -> Option<f64> {
    let (done, _) = line.trim().strip_prefix('(')?.split_once('/')?;
    done.parse().ok().filter(|p| (0.0..=100.0).contains(p))
}

/// The last thing that a program has said, without its name
pub fn reason(text: &str) -> String {
    let line = text.lines().rfind(|l| !l.trim().is_empty());
    let line = line.unwrap_or(tr!("No reason was given.")).trim();
    let line = match line.split_once(": ") {
        Some((program, rest)) if program.starts_with("qemu-") || program.contains("/qemu-") => rest,
        _ => line,
    };
    byo_kit::page::cut(line, 300)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: &str = r#"{
        "snapshots": [
            { "vm-clock-nsec": 0, "name": "Fresh", "date-sec": 1766000000, "date-nsec": 0,
              "vm-clock-sec": 0, "id": "1", "vm-state-size": 0 }
        ],
        "virtual-size": 42949672960, "filename": "disk.qcow2", "cluster-size": 65536,
        "format": "qcow2", "actual-size": 200704,
        "format-specific": { "type": "qcow2", "data": { "compat": "1.1", "corrupt": false } },
        "dirty-flag": false
    }"#;

    #[test]
    fn what_it_says() {
        let info = Info::parse(INFO).unwrap();
        assert_eq!((info.size >> 30, info.used), (40, 200_704));
        assert_eq!(
            (&*info.snapshots[0].name, &*info.snapshots[0].id),
            ("Fresh", "1")
        );
        assert!(info.is_safe(Path::new("/a/disk.qcow2")));
        assert_eq!(Info::parse("no"), None);
        assert_eq!(percent("    (12.50/100%"), Some(12.5));
        assert_eq!(percent("(nan/100%"), None);
        assert_eq!(
            reason("a\nqemu-img: Could not open 'x': No\n\n"),
            "Could not open 'x': No"
        );
    }

    #[test]
    fn other_files() {
        let with = |other: &str| Info {
            others: vec![other.into()],
            ..Info::default()
        };
        let is_safe = |other: &str| with(other).is_safe(Path::new("/images/a.vmdk"));
        assert!(is_safe("a-flat.vmdk") && is_safe("/images/a-s001.vmdk"));
        assert!(!is_safe("/etc/passwd") && !is_safe("../b.vmdk"));
        assert!(!is_safe("/images/../etc/passwd"));
        let backed = INFO.replace(
            "\"dirty-flag\"",
            "\"backing-filename\": \"/etc/passwd\", \"x\"",
        );
        assert!(!Info::parse(&backed).unwrap().is_safe(Path::new("/a/b")));
    }

    #[test]
    fn disks_are_whole() {
        let path = std::env::temp_dir().join(format!("byo-machines-disk-{}", std::process::id()));
        let check_with = |change: &dyn Fn(&mut [u8; 100])| {
            let mut data = [0; 100];
            data[..4].copy_from_slice(b"QFI\xfb");
            data[7] = 3;
            change(&mut data);
            std::fs::write(&path, data).unwrap();
            check(&path)
        };
        assert_eq!(check_with(&|_| ()), Ok(()));
        assert!(check_with(&|data| data[0] = 0).is_err());
        assert!(
            check_with(&|data| data[15] = 104).is_err(),
            "it has another one below it"
        );
        assert!(
            check_with(&|data| data[79] = 4).is_err(),
            "its data is elsewhere"
        );
        std::fs::remove_file(&path).unwrap();
        assert!(check(&path).unwrap_err().contains("missing"));
    }
}
