//! What is in folders, and how it is described.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::{Duration, SystemTime};

use byo_kit::types::{self, FOLDER};
use notify::{RecursiveMode, Watcher};

use crate::Input;

/// Looking into files takes time, so this only happens in folders with fewer.
const MAX_LOOKS: usize = 1000;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_folder: bool,
    pub is_hidden: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub kind: &'static str,
}

impl Entry {
    /// In seconds since 1970, for those who only care whether it is another one.
    pub fn time(&self) -> u64 {
        let since = |t: SystemTime| t.duration_since(SystemTime::UNIX_EPOCH).ok();
        let since = self.modified.and_then(since);
        since.map_or(0, |d| d.as_secs())
    }

    /// Not a file, but what several are called together
    pub fn group(name: &str, path: PathBuf) -> Self {
        Self {
            name: name.to_owned(),
            path,
            is_folder: false,
            is_hidden: false,
            size: 0,
            modified: None,
            kind: types::UNKNOWN,
        }
    }

    /// `None` if it is gone.
    pub fn of(path: &Path) -> Option<Self> {
        let info = std::fs::metadata(path).ok()?;
        let name = path.file_name().map_or("/".into(), |n| n.to_string_lossy());
        Some(Self::new(
            name.into_owned(),
            path.to_owned(),
            Some(&info),
            true,
        ))
    }

    fn new(name: String, path: PathBuf, info: Option<&std::fs::Metadata>, may_look: bool) -> Self {
        let is_folder = info.is_some_and(std::fs::Metadata::is_dir);
        let is_file = info.is_some_and(std::fs::Metadata::is_file);
        let kind = match is_folder {
            true => FOLDER,
            false => types::by_name(&name).unwrap_or_else(|| match is_file && may_look {
                true => types::by_content(&start_of(&path, 512).unwrap_or(vec![0])),
                false => types::UNKNOWN,
            }),
        };
        Self {
            is_hidden: name.starts_with('.'),
            size: info.map_or(0, std::fs::Metadata::len),
            modified: info.and_then(|i| i.modified().ok()),
            name,
            path,
            is_folder,
            kind,
        }
    }
}

fn start_of(path: &Path, length: u64) -> io::Result<Vec<u8>> {
    let mut start = Vec::new();
    std::fs::File::open(path)?
        .take(length)
        .read_to_end(&mut start)?;
    Ok(start)
}

fn read(path: &Path) -> io::Result<Vec<Entry>> {
    let mut looks = 0;
    let entries = std::fs::read_dir(path)?.flatten().map(|entry| {
        let path = entry.path();
        // Links count as what they lead to, unless that is gone.
        let info = std::fs::metadata(&path).or_else(|_| entry.metadata()).ok();
        let name = entry.file_name().to_string_lossy().into_owned();
        looks += 1;
        Entry::new(name, path, info.as_ref(), looks <= MAX_LOOKS)
    });
    Ok(entries.collect())
}

/// What was read, or why it couldn't be.
pub type Content = Result<Vec<Rc<Entry>>, String>;

/// Folders that are shown somewhere. They are read in threads of their own, as disks can be slow
/// or gone.
pub struct Folders {
    known: HashMap<PathBuf, Known>,
    sender: Sender<Input>,
    watcher: Option<notify::RecommendedWatcher>,
}

#[derive(Default)]
struct Known {
    content: Option<Rc<Content>>,
    is_reading: bool,
    /// It has changed since then.
    is_old: bool,
}

impl Folders {
    pub fn new(sender: Sender<Input>) -> Self {
        let changes = sender.clone();
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            let Ok(event) = event else {
                return;
            };
            if !event.kind.is_access() {
                for path in event.paths {
                    let _ = changes.send(Input::Changed(path));
                }
            }
        });
        if let Err(e) = &watcher {
            tracing::warn!("can't watch folders: {e}");
        }
        Self {
            known: HashMap::new(),
            sender,
            watcher: watcher.ok(),
        }
    }

    /// `None` until it is there. Then `Input::Read` comes.
    pub fn get(&mut self, path: &Path) -> Option<Rc<Content>> {
        if !self.known.contains_key(path) {
            self.known.insert(path.to_owned(), Known::default());
            if let Some(watcher) = &mut self.watcher
                && let Err(e) = watcher.watch(path, RecursiveMode::NonRecursive)
            {
                tracing::debug!("can't watch {}: {e}", path.display());
            }
            self.start_reading(path);
        }
        self.known[path].content.clone()
    }

    fn start_reading(&mut self, path: &Path) {
        let Some(known) = self.known.get_mut(path) else {
            return;
        };
        (known.is_old, known.is_reading) = (known.is_reading, true);
        if known.is_old {
            return;
        }
        let (sender, path) = (self.sender.clone(), path.to_owned());
        let is_again = known.content.is_some();
        std::thread::spawn(move || {
            // More changes often follow, as when many files are copied.
            if is_again {
                std::thread::sleep(Duration::from_millis(200));
            }
            let content = read(&path).map_err(|e| match e.kind() {
                io::ErrorKind::NotFound => "This folder doesn't exist".to_owned(),
                io::ErrorKind::PermissionDenied => "You aren't allowed to see this".to_owned(),
                io::ErrorKind::NotADirectory => "This isn't a folder".to_owned(),
                _ => format!("This folder can't be read: {e}"),
            });
            let _ = sender.send(Input::Read(path, content));
        });
    }

    /// Something in it, or the folder itself, isn't as it was. Read those that are known again.
    pub fn changed(&mut self, path: &Path) {
        for folder in [Some(path), path.parent()].into_iter().flatten() {
            self.start_reading(folder);
        }
    }

    /// Returns whether it is still of use, and new.
    pub fn read(&mut self, path: &Path, content: Result<Vec<Entry>, String>) -> bool {
        let Some(known) = self.known.get_mut(path) else {
            return false;
        };
        known.is_reading = false;
        let is_old = known.is_old;
        let content = content.map(|all| all.into_iter().map(Rc::new).collect());
        let is_new = known.content.as_deref() != Some(&content);
        if is_new {
            known.content = Some(Rc::new(content));
        }
        if is_old {
            self.start_reading(path);
        }
        is_new
    }

    /// Forget those that aren't shown any more.
    pub fn keep(&mut self, is_shown: impl Fn(&Path) -> bool) {
        let watcher = &mut self.watcher;
        self.known.retain(|path, _| {
            let keep = is_shown(path);
            if !keep && let Some(watcher) = watcher {
                let _ = watcher.unwatch(path);
            }
            keep
        });
    }
}

/// What people call a kind of files
pub fn describe_kind(kind: &str) -> String {
    let (group, rest) = kind.split_once('/').unwrap_or((kind, ""));
    let short = rest.trim_start_matches("x-").split(['+', '.']).next();
    let short = short.unwrap_or_default().to_uppercase();
    let what = match (group, rest) {
        _ if kind == FOLDER => return "Folder".to_owned(),
        _ if kind == types::UNKNOWN => return "File".to_owned(),
        ("text", "plain") => return "Text".to_owned(),
        ("application", "pdf") => return "PDF document".to_owned(),
        ("application", "x-executable" | "x-pie-executable") => return "Program".to_owned(),
        ("application", "x-desktop") => return "Starts an app".to_owned(),
        ("application", r) if r.contains("wordprocessing") || r.ends_with("msword") => {
            return "Text document".to_owned();
        }
        ("application", r) if r.contains("opendocument.text") => return "Text document".to_owned(),
        ("application", r) if r.contains("spreadsheet") || r.contains("excel") => {
            return "Table".to_owned();
        }
        ("application", r) if r.contains("presentation") || r.contains("powerpoint") => {
            return "Slides".to_owned();
        }
        ("application", r)
            if ["zip", "tar", "7z", "rar", "compress"]
                .iter()
                .any(|a| r.contains(a)) =>
        {
            return "Archive".to_owned();
        }
        ("image", _) => "picture",
        ("video", _) => "video",
        ("audio", _) => "music",
        ("font", _) => "font",
        ("text", _) => "text",
        _ => "file",
    };
    // Long ones are names of companies and so on.
    match short.len() <= 10 && !short.is_empty() {
        true => format!("{short} {what}"),
        false => format!("{}{}", what[..1].to_uppercase(), &what[1..]),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Sort {
    #[default]
    Name,
    Size,
    Modified,
    Kind,
}

impl Sort {
    pub fn parse(name: &str) -> Self {
        match name {
            "size" => Self::Size,
            "modified" => Self::Modified,
            "kind" => Self::Kind,
            _ => Self::Name,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Size => "size",
            Self::Modified => "modified",
            Self::Kind => "kind",
        }
    }
}

/// Folders come first in any case.
pub fn compare(a: &Entry, b: &Entry, sort: Sort, is_down: bool) -> Ordering {
    let by_name = || compare_names(&a.name, &b.name);
    let order = match sort {
        Sort::Name => by_name(),
        Sort::Size if a.is_folder => by_name(),
        Sort::Size => a.size.cmp(&b.size).then_with(by_name),
        Sort::Modified => a.modified.cmp(&b.modified).then_with(by_name),
        Sort::Kind => a.kind.cmp(b.kind).then_with(by_name),
    };
    let order = if is_down { order.reverse() } else { order };
    b.is_folder.cmp(&a.is_folder).then(order)
}

/// As people would sort them: `a2` before `A10`.
pub fn compare_names(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        let (Some(&c), Some(&d)) = (x.peek(), y.peek()) else {
            let order = x.peek().is_some().cmp(&y.peek().is_some());
            return order.then_with(|| a.cmp(b));
        };
        let order = if c.is_ascii_digit() && d.is_ascii_digit() {
            let number = |chars: &mut std::iter::Peekable<std::str::Chars>| {
                let digits = std::iter::from_fn(|| chars.next_if(char::is_ascii_digit));
                let digits: String = digits.collect();
                digits.trim_start_matches('0').to_owned()
            };
            let (m, n) = (number(&mut x), number(&mut y));
            m.len().cmp(&n.len()).then(m.cmp(&n))
        } else {
            x.next();
            y.next();
            c.to_lowercase().cmp(d.to_lowercase())
        };
        if order.is_ne() {
            return order;
        }
    }
}

/// Whether a name is like a pattern with `*` and `?`. Large and small letters are the same.
pub fn matches(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    let name: Vec<char> = name.to_lowercase().chars().collect();
    let (mut p, mut n) = (0, 0);
    // Where the last star is, and up to where it goes for now.
    let mut star = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(c) if *c == '?' || *c == name[n] => (p, n) = (p + 1, n + 1),
            _ => {
                let Some((at, end)) = star else {
                    return false;
                };
                star = Some((at, end + 1));
                (p, n) = (at + 1, end + 1);
            }
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

pub fn describe_size(size: u64) -> String {
    let mut size = size as f64;
    for unit in ["bytes", "KB", "MB", "GB", "TB"] {
        if size < 999.5 {
            return match unit == "bytes" || size >= 99.5 {
                true => format!("{size:.0} {unit}"),
                false => format!("{size:.1} {unit}"),
            };
        }
        size /= 1000.0;
    }
    format!("{size:.0} PB")
}

pub fn describe_time(time: Option<SystemTime>, now: &jiff::Zoned) -> String {
    let time = time.and_then(|t| jiff::Timestamp::try_from(t).ok());
    let Some(time) = time.map(|t| t.to_zoned(now.time_zone().clone())) else {
        return String::new();
    };
    let day = time.date();
    if day == now.date() {
        return time.strftime("Today %H:%M").to_string();
    }
    if Some(day) == now.date().yesterday().ok() {
        return time.strftime("Yesterday %H:%M").to_string();
    }
    match day.year() == now.year() {
        true => time.strftime("%-d %b %H:%M").to_string(),
        false => time.strftime("%-d %b %Y").to_string(),
    }
}

/// Places that people go to often.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub label: String,
    pub path: PathBuf,
    /// Names of icons, the best first.
    pub icons: Vec<String>,
    /// People can remove it.
    pub can_go: bool,
}

pub fn home() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    home.filter(|h| h.is_absolute())
        .unwrap_or_else(|| "/".into())
}

/// Folders of the user with a meaning, as in `user-dirs.dirs`.
pub fn special_folders() -> Vec<(PathBuf, &'static str)> {
    const ALL: [(&str, &str, &str); 7] = [
        ("DESKTOP", "Desktop", "user-desktop"),
        ("DOCUMENTS", "Documents", "folder-documents"),
        ("DOWNLOAD", "Downloads", "folder-download"),
        ("PICTURES", "Pictures", "folder-pictures"),
        ("MUSIC", "Music", "folder-music"),
        ("VIDEOS", "Videos", "folder-videos"),
        ("PUBLICSHARE", "Public", "folder-publicshare"),
    ];
    let home = home();
    let config = config_folder();
    let names = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    let folders = ALL.map(|(key, default, icon)| {
        let start = format!("XDG_{key}_DIR=\"");
        let set = names.lines().find_map(|l| l.trim().strip_prefix(&start));
        let set = set.and_then(|l| l.strip_suffix('"'));
        let path = match set.map(|s| (s, s.strip_prefix("$HOME/"))) {
            Some((_, Some(inside))) => home.join(inside),
            Some((path, _)) if path.starts_with('/') => path.into(),
            _ => home.join(default),
        };
        (path, icon)
    });
    // Those that people don't want are set to the home folder.
    folders.into_iter().filter(|(p, _)| *p != home).collect()
}

fn config_folder() -> PathBuf {
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let config = config.filter(|c| c.is_absolute());
    config.unwrap_or_else(|| home().join(".config"))
}

/// The places that people have chosen. GTK apps have the same ones in their dialogs.
#[derive(Debug, Default, PartialEq)]
pub struct Bookmarks {
    shown: Vec<(PathBuf, String)>,
    /// Those of `user-dirs.dirs` that someone doesn't want at the side. Only we know about these.
    hidden: Vec<PathBuf>,
}

impl Bookmarks {
    fn files() -> [PathBuf; 2] {
        let config = config_folder();
        [
            config.join("gtk-3.0/bookmarks"),
            config.join("byo-os/hidden-places"),
        ]
    }

    pub fn read() -> Self {
        let [shown, hidden] = Self::files();
        let read = |path| std::fs::read_to_string(path).unwrap_or_default();
        Self::parse(&read(shown), &read(hidden))
    }

    fn parse(shown: &str, hidden: &str) -> Self {
        let shown = shown.lines().filter_map(|line| {
            let (uri, label) = line.split_once(' ').unwrap_or((line, ""));
            // Those on other computers aren't folders here.
            let path = byo_kit::uri::to_paths(uri).pop()?;
            let label = match label {
                "" => path.file_name()?.to_string_lossy().into_owned(),
                label => label.to_owned(),
            };
            Some((path, label))
        });
        Self {
            shown: shown.collect(),
            hidden: hidden.lines().map(PathBuf::from).collect(),
        }
    }

    /// Change the files so that a folder is at the side, or isn't.
    pub fn set(path: &Path, is_shown: bool) -> io::Result<()> {
        let [shown_file, hidden_file] = Self::files();
        let is_special = special_folders().iter().any(|(p, _)| p == path);
        let file = if is_special { hidden_file } else { shown_file };
        let old = match std::fs::read_to_string(&file) {
            Ok(old) => old,
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e),
        };
        let new = changed_lines(&old, path, is_special, is_shown);
        if new == old {
            return Ok(());
        }
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        // Nobody should find only half of it.
        let next = file.with_extension("new");
        std::fs::write(&next, new)?;
        std::fs::rename(next, file)
    }
}

/// The lines that we don't know stay as they are.
fn changed_lines(old: &str, path: &Path, is_special: bool, is_shown: bool) -> String {
    let line = match is_special {
        true => path.to_string_lossy().into_owned(),
        false => byo_kit::uri::of_paths(&[path]).trim_end().to_owned(),
    };
    let is_it = |l: &str| match is_special {
        true => l == line,
        false => {
            let uri = l.split(' ').next().unwrap_or_default();
            byo_kit::uri::to_paths(uri)
                .first()
                .is_some_and(|p| p == path)
        }
    };
    let mut lines: Vec<&str> = old
        .lines()
        .filter(|l| is_shown && !is_special || !is_it(l))
        .collect();
    // The file with hidden ones is the other way around.
    if is_shown != is_special && !lines.iter().any(|l| is_it(l)) {
        lines.push(&line);
    }
    lines.iter().map(|l| format!("{l}\n")).collect()
}

pub fn places() -> Vec<Place> {
    let bookmarks = Bookmarks::read();
    let place = |label: &str, path: PathBuf, icon: &str| Place {
        can_go: false,
        label: label.to_owned(),
        path,
        icons: vec![icon.to_owned(), "folder".to_owned()],
    };
    let mut all = vec![place("Home", home(), "user-home")];
    let special = special_folders().into_iter();
    for (path, icon) in special.filter(|(p, _)| p.is_dir() && !bookmarks.hidden.contains(p)) {
        let label = path.file_name().unwrap_or_default().to_string_lossy();
        all.push(Place {
            can_go: true,
            ..place(&label, path.clone(), icon)
        });
    }
    for (path, label) in bookmarks.shown {
        let is_there = all.iter().any(|p| p.path == path);
        if !is_there && path.is_dir() {
            all.push(Place {
                can_go: true,
                ..place(&label, path, "folder")
            });
        }
    }
    let trash = crate::ops::trash_files();
    if trash.is_dir() || std::fs::create_dir_all(&trash).is_ok() {
        all.push(place("Trash", trash, "user-trash"));
    }
    all.push(place("Computer", "/".into(), "folder-root"));
    let user = std::env::var("USER").unwrap_or_default();
    let roots = ["/run/media", "/media"].map(|r| Path::new(r).join(&user));
    for root in roots.into_iter().chain(["/Volumes".into()]) {
        let disks = std::fs::read_dir(root).into_iter().flatten().flatten();
        for path in disks.map(|d| d.path()).filter(|p| p.is_dir()) {
            let label = path.file_name().unwrap_or_default().to_string_lossy();
            all.push(place(&label, path.clone(), "drive-harddisk"));
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_order() {
        let mut names = ["b", "A10", "a2", "a02", "a", "Z", "ä"];
        names.sort_by(|a, b| compare_names(a, b));
        assert_eq!(names, ["a", "a02", "a2", "A10", "b", "Z", "ä"]);
    }

    #[test]
    fn places_that_people_choose() {
        let old = "file:///a%20b My notes\nsftp://x/y\nfile:///c\n";
        let all = Bookmarks::parse(old, "");
        let own = |p: &str, l: &str| (PathBuf::from(p), l.to_owned());
        assert_eq!(all.shown, [own("/a b", "My notes"), own("/c", "c")]);
        let new = changed_lines(old, "/a b".as_ref(), false, false);
        assert_eq!(new, "sftp://x/y\nfile:///c\n");
        let new = changed_lines(&new, "/a b".as_ref(), false, true);
        assert_eq!(new, "sftp://x/y\nfile:///c\nfile:///a%20b\n");
        assert_eq!(changed_lines(&new, "/c".as_ref(), false, true), new);
        let hidden = changed_lines("/x\n", "/m".as_ref(), true, false);
        assert_eq!(hidden, "/x\n/m\n");
        assert_eq!(changed_lines(&hidden, "/m".as_ref(), true, true), "/x\n");
    }

    #[test]
    fn kinds() {
        for (kind, name) in [
            (FOLDER, "Folder"),
            ("image/svg+xml", "SVG picture"),
            ("application/x-xz-compressed-tar", "Archive"),
            ("text/x-python", "PYTHON text"),
            ("application/vnd.oasis.opendocument.text", "Text document"),
            ("application/x-some-very-long-name", "File"),
        ] {
            assert_eq!(describe_kind(kind), name);
        }
    }

    #[test]
    fn patterns() {
        assert!(matches("*.PNG", "a.b.png"));
        assert!(matches("*", ""));
        assert!(matches("a?c*", "abcdef"));
        assert!(matches("*a*b", "xaxxab"));
        assert!(!matches("*.png", "png"));
        assert!(!matches("a?c", "ac"));
    }

    #[test]
    fn descriptions() {
        assert_eq!(describe_size(0), "0 bytes");
        assert_eq!(describe_size(999), "999 bytes");
        assert_eq!(describe_size(1500), "1.5 KB");
        assert_eq!(describe_size(999_999), "1.0 MB");
        let now: jiff::Zoned = "2026-12-25T12:00[UTC]".parse().unwrap();
        let time = |t: &str| {
            let time: jiff::Timestamp = t.parse().unwrap();
            describe_time(Some(time.into()), &now)
        };
        assert_eq!(time("2026-12-25T01:02:00Z"), "Today 01:02");
        assert_eq!(time("2026-12-24T01:02:00Z"), "Yesterday 01:02");
        assert_eq!(time("2026-11-04T01:02:00Z"), "4 Nov 01:02");
        assert_eq!(time("2025-11-04T01:02:00Z"), "4 Nov 2025");
    }
}
