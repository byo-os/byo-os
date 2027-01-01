//! What is in folders, and how it is described.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::{Duration, SystemTime};

use byo_kit::files::split_once;
pub use byo_kit::find::compare_names;
use byo_kit::types::{self, FOLDER};
use byo_kit::watch::Watch;
use byo_kit::{formats, tr, trc};

use crate::Input;
use crate::facts::Facts;
use crate::place;
use crate::sources::{Asker, Sources, Who};
use crate::system;
use byo_kit::folders;
pub use byo_kit::folders::{home, special as special_folders};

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
    /// Where one can see what is in it, if a source can show that
    pub mount: Option<PathBuf>,
    /// Opening it goes there, as if it were a folder.
    pub opens: bool,
    pub facts: Facts,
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
            mount: None,
            opens: false,
            facts: Facts::default(),
        }
    }

    /// A folder about which nobody has said anything else yet
    pub fn folder(path: &Path) -> Self {
        Self {
            is_folder: true,
            kind: FOLDER,
            ..Self::group(&place::name_of(path), path.to_owned())
        }
    }

    /// `None` if it is gone.
    pub fn of(path: &Path) -> Option<Self> {
        let info = std::fs::metadata(path).ok()?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        // Only the root has none.
        let root = || Some(place::name_of(path)).filter(|n| !n.is_empty());
        let name = name.or_else(root).unwrap_or_else(|| "/".to_owned());
        Some(Self::new(name, path.to_owned(), Some(&info), true))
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
            is_hidden: name.starts_with('.') || info.is_some_and(system::is_hidden),
            size: info.map_or(0, std::fs::Metadata::len),
            modified: info.and_then(|i| i.modified().ok()),
            facts: info.map_or_else(Facts::default, |i| Facts::of(&path, i, may_look)),
            name,
            path,
            is_folder,
            kind,
            mount: None,
            opens: false,
        }
    }
}

/// The same as `Entry::is_hidden`, for one that isn't shown
pub fn is_hidden(path: &Path) -> bool {
    let has_mark = || std::fs::metadata(path).is_ok_and(|i| system::is_hidden(&i));
    // Only files of Windows can have a mark for that.
    place::name_of(path).starts_with('.') || cfg!(windows) && place::is_local(path) && has_mark()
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

/// Files that fit a text are shown as if they were in a folder. No real one can have that path, in
/// which slashes of the text are something else.
pub fn search_path(folder: &Path, text: &str) -> PathBuf {
    let mut path = OsString::from(format!("\0?{}\0", text.replace('/', "\x01")));
    path.push(folder);
    path.into()
}

/// What is searched for, and in which folder
pub fn search_of(path: &Path) -> Option<(String, &Path)> {
    let (before, rest) = split_once(path.as_os_str(), 0)?;
    let (text, folder) = split_once(rest, 0)?;
    let text = text.to_string_lossy();
    let text = text.strip_prefix('?').filter(|_| before.is_empty())?;
    Some((text.replace('\x01', "/"), Path::new(folder)))
}

/// What was read, or why it couldn't be.
pub type Content = Result<Vec<Rc<Entry>>, String>;

/// Folders that are shown somewhere. They are read in threads of their own, as disks can be slow
/// or gone.
pub struct Folders {
    known: HashMap<PathBuf, Known>,
    sender: Sender<Input>,
    watcher: Option<Watch>,
    sources: Sources,
    /// Opening an archive goes into it.
    pub browses: bool,
}

#[derive(Default)]
struct Known {
    content: Option<Rc<Content>>,
    is_reading: bool,
    /// It has changed since then.
    is_old: bool,
    /// It couldn't be read, and is tried again soon.
    is_awaited: bool,
}

impl Folders {
    pub fn new(sender: Sender<Input>, sources: Sources) -> Self {
        let changes = sender.clone();
        let watcher = Watch::new(move |paths| {
            for path in paths {
                let _ = changes.send(Input::Changed(path));
            }
        });
        Self {
            known: HashMap::new(),
            sender,
            watcher,
            sources,
            browses: false,
        }
    }

    /// How long until a folder that is gone is looked for again
    const AGAIN: Duration = Duration::from_secs(2);

    /// Look for one that couldn't be read. It can be back, as another folder that has to be watched again.
    pub fn try_again(&mut self, path: &Path) {
        if let Some(known) = self.known.get_mut(path) {
            known.is_awaited = false;
            self.watch_again(path);
            self.start_reading(path);
        }
    }

    fn watch_again(&mut self, path: &Path) {
        if let Some(watcher) = &mut self.watcher {
            watcher.forget(path);
            watcher.folder(path);
        }
    }

    /// `None` until it is there. Then `Input::Read` comes.
    pub fn get(&mut self, path: &Path) -> Option<Rc<Content>> {
        if !self.known.contains_key(path) {
            self.known.insert(path.to_owned(), Known::default());
            if search_of(path).is_none()
                && place::is_local(path)
                && let Some(watcher) = &mut self.watcher
            {
                watcher.folder(path);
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
        // Reading a large one takes long, and something may be written into it for a while.
        let count = known
            .content
            .as_ref()
            .map_or(0, |c| c.as_ref().as_ref().map_or(0, Vec::len));
        let pause = Duration::from_millis(200 + (count as u64 / 4).min(1300));
        if let Some((text, _)) = search_of(&path) {
            let _ = sender.send(match text.trim().is_empty() {
                true => Input::Read(path, Ok(Vec::new())),
                false => Input::Search(path, is_again),
            });
            return;
        }
        if crate::devices::device_in(&path).is_some() {
            // Nobody has to be asked. What there is to say about it comes with `say`.
            known.is_reading = false;
            return;
        }
        if !place::is_local(&path) {
            return self.ask_for(path, is_again);
        }
        std::thread::spawn(move || {
            // More changes often follow, as when many files are copied.
            if is_again {
                std::thread::sleep(pause);
            }
            let content = read(&path).map_err(|e| match e.kind() {
                io::ErrorKind::NotFound => tr!("This folder doesn’t exist").to_owned(),
                io::ErrorKind::PermissionDenied => {
                    tr!("You don’t have permission to open this folder").to_owned()
                }
                io::ErrorKind::NotADirectory => tr!("This isn’t a folder").to_owned(),
                _ => tr!("This folder can’t be opened: {error}", error = e),
            });
            let _ = sender.send(Input::Read(path, content));
        });
    }

    /// Have a source say what is in a folder. It can take long, so what is there first comes first.
    fn ask_for(&self, path: PathBuf, is_again: bool) {
        let (sender, sources) = (self.sender.clone(), self.sources.clone());
        std::thread::spawn(move || {
            let mut always = |_: Option<crate::ops::Progress>| true;
            let mut asker = Asker::new(&sources, Who::Viewers, "", &mut always);
            let content = asker.list(&path, |part| {
                if !is_again {
                    let _ = sender.send(Input::Part(path.clone(), part.to_vec()));
                }
            });
            let content = content.map_err(|e| e.text());
            let _ = sender.send(Input::Read(path, content));
        });
    }

    /// What was found may not be there any more, or be called something else.
    pub fn search_again(&mut self) {
        let all = self.known.keys().filter(|p| search_of(p).is_some());
        for path in all.cloned().collect::<Vec<_>>() {
            self.start_reading(&path);
        }
    }

    /// Something in it, or the folder itself, isn't as it was. Read those that are known again.
    pub fn changed(&mut self, path: &Path) {
        // On Linux, it is the folder itself that is watched, not whatever has that path.
        if cfg!(target_os = "linux") && self.known.contains_key(path) && place::is_local(path) {
            self.watch_again(path);
        }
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
        if content.is_err()
            && place::is_local(path)
            && search_of(path).is_none()
            && !std::mem::replace(&mut known.is_awaited, true)
        {
            let (sender, path) = (self.sender.clone(), path.to_owned());
            std::thread::spawn(move || {
                std::thread::sleep(Self::AGAIN);
                let _ = sender.send(Input::Again(path));
            });
        }
        let is_new = self.put(path, content);
        if is_old {
            self.start_reading(path);
        }
        is_new
    }

    /// Say something about a place instead of showing files. If it has some, they stay. Returns whether that is new.
    pub fn say(&mut self, path: &Path, text: &str) -> bool {
        let content = self.known.get(path).and_then(|k| k.content.as_deref());
        let has_files = matches!(content, Some(Ok(_)));
        !has_files && self.put(path, Err(text.to_owned()))
    }

    /// The first of what is in a folder. The rest comes later.
    pub fn read_part(&mut self, path: &Path, entries: Vec<Entry>) -> bool {
        self.known.contains_key(path) && self.put(path, Ok(entries))
    }

    fn put(&mut self, path: &Path, content: Result<Vec<Entry>, String>) -> bool {
        let content: Content = content.map(|all| {
            let all = all.into_iter().map(|e| Rc::new(self.marked(e)));
            all.collect()
        });
        let Some(known) = self.known.get_mut(path) else {
            return false;
        };
        let is_new = known.content.as_deref() != Some(&content);
        if is_new {
            known.content = Some(Rc::new(content));
        }
        is_new
    }

    /// With where one can see what is in it
    fn marked(&self, mut entry: Entry) -> Entry {
        let mount = (!entry.is_folder).then(|| self.sources.mount_for(entry.kind, &entry.path));
        entry.mount = mount.flatten();
        // In an archive, there is nothing next to it that it could be extracted to.
        entry.opens = entry.mount.is_some() && (self.browses || !place::is_local(&entry.path));
        entry
    }

    /// Other sources are there, or files open in another way. Returns the folders that are
    /// different because of that.
    pub fn mark_again(&mut self) -> Vec<PathBuf> {
        let mut changed = Vec::new();
        for path in self.known.keys().cloned().collect::<Vec<_>>() {
            match self.known[&path].content.as_deref() {
                Some(Ok(entries)) => {
                    let entries = entries.iter().map(|e| Entry::clone(e)).collect();
                    if self.put(&path, Ok(entries)) {
                        changed.push(path);
                    }
                }
                Some(Err(_)) if !place::is_local(&path) => self.start_reading(&path),
                _ => {}
            }
        }
        changed
    }

    /// Files at some places of sources aren't as they were.
    pub fn refresh(&mut self, places: &[PathBuf]) {
        let is_in = |p: &&PathBuf| !place::is_local(p) && places.iter().any(|o| p.starts_with(o));
        let all: Vec<PathBuf> = self.known.keys().filter(is_in).cloned().collect();
        for path in all {
            self.start_reading(&path);
        }
    }

    /// Those that sources show
    pub fn places(&self) -> HashSet<PathBuf> {
        let all = self.known.keys().filter(|p| !place::is_local(p));
        all.cloned().collect()
    }

    /// Forget those that aren't shown any more.
    pub fn keep(&mut self, is_shown: impl Fn(&Path) -> bool) {
        let watcher = &mut self.watcher;
        self.known.retain(|path, _| {
            let keep = is_shown(path);
            if !keep
                && place::is_local(path)
                && let Some(watcher) = watcher
            {
                watcher.forget(path);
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
    // Names of companies and so on are too long.
    let is_short = short.len() <= 10 && !short.is_empty();
    match (group, rest) {
        _ if kind == FOLDER => return tr!("Folder").to_owned(),
        _ if kind == types::UNKNOWN => return tr!("File").to_owned(),
        ("text", "plain") => return tr!("Plain text").to_owned(),
        ("application", "pdf") => return tr!("PDF document").to_owned(),
        ("application", "x-executable" | "x-pie-executable") => {
            return tr!("Executable file").to_owned();
        }
        ("application", "x-desktop") => return tr!("Application").to_owned(),
        ("application", r) if r.contains("wordprocessing") || r.ends_with("msword") => {
            return tr!("Text document").to_owned();
        }
        ("application", r) if r.contains("opendocument.text") => {
            return tr!("Text document").to_owned();
        }
        ("application", r) if r.contains("spreadsheet") || r.contains("excel") => {
            return tr!("Spreadsheet").to_owned();
        }
        ("application", r) if r.contains("presentation") || r.contains("powerpoint") => {
            return tr!("Presentation").to_owned();
        }
        ("application", r)
            if ["zip", "tar", "7z", "rar", "compress"]
                .iter()
                .any(|a| r.contains(a)) =>
        {
            return trc!("file", "Archive").to_owned();
        }
        // Translators: {format} is something like PNG or MP4
        ("image", _) if is_short => tr!("{format} image", format = short),
        ("video", _) if is_short => tr!("{format} video", format = short),
        ("audio", _) if is_short => tr!("{format} audio", format = short),
        ("font", _) if is_short => tr!("{format} font", format = short),
        ("text", _) if is_short => tr!("{format} text file", format = short),
        _ if is_short => tr!("{format} file", format = short),
        ("image", _) => tr!("Image").to_owned(),
        ("video", _) => tr!("Video").to_owned(),
        ("audio", _) => tr!("Audio").to_owned(),
        ("font", _) => tr!("Font").to_owned(),
        ("text", _) => tr!("Text file").to_owned(),
        _ => tr!("File").to_owned(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Sort {
    #[default]
    Name,
    Size,
    Modified,
    Kind,
    /// Where it is, for what was found
    Place,
}

impl Sort {
    pub fn parse(name: &str) -> Self {
        match name {
            "size" => Self::Size,
            "modified" => Self::Modified,
            "kind" => Self::Kind,
            "place" => Self::Place,
            _ => Self::Name,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Size => "size",
            Self::Modified => "modified",
            Self::Kind => "kind",
            Self::Place => "place",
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
        Sort::Place => a.path.parent().cmp(&b.path.parent()).then_with(by_name),
    };
    let order = if is_down { order.reverse() } else { order };
    b.is_folder.cmp(&a.is_folder).then(order)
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

pub fn describe_time(time: Option<SystemTime>, now: &jiff::Zoned) -> String {
    let time = time.and_then(|t| jiff::Timestamp::try_from(t).ok());
    let Some(time) = time.map(|t| t.to_zoned(now.time_zone().clone())) else {
        return String::new();
    };
    let day = time.date();
    if day == now.date() {
        return tr!("Today at {time}", time = formats::time(&time, "%H:%M"));
    }
    if Some(day) == now.date().yesterday().ok() {
        return tr!("Yesterday at {time}", time = formats::time(&time, "%H:%M"));
    }
    match day.year() == now.year() {
        true => formats::time(&time, "%-d %b %H:%M"),
        false => formats::time(&time, "%-d %b %Y"),
    }
}

/// Places that people go to often.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub label: String,
    pub path: PathBuf,
    /// The type that its icon is of
    pub kind: String,
    /// People can remove it.
    pub can_go: bool,
    pub about: About,
}

/// What something at the side is
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum About {
    #[default]
    Folder,
    /// Only the title of those below it
    Heading,
    /// A linked device. `kind` has the names of its symbol then.
    Device {
        /// Why it can't be opened now, if that is so
        away: Option<&'static str>,
    },
}

impl Place {
    pub fn heading(label: &str) -> Self {
        Self {
            label: label.to_owned(),
            path: PathBuf::new(),
            kind: String::new(),
            can_go: false,
            about: About::Heading,
        }
    }

    /// The names of its icon
    pub fn icon(&self) -> String {
        match self.about {
            About::Device { .. } => self.kind.clone(),
            _ => format!("mime:{}", self.kind),
        }
    }

    /// Whether it leads anywhere now
    pub fn opens(&self) -> bool {
        match self.about {
            About::Folder => true,
            About::Heading => false,
            About::Device { away } => away.is_none(),
        }
    }

    /// Whether it is from a source or a device, and not a folder of this computer
    pub fn is_elsewhere(&self) -> bool {
        self.about != About::Folder || !place::is_local(&self.path)
    }
}

/// The places that people have chosen. GTK apps have the same ones in their dialogs.
#[derive(Debug, Default, PartialEq)]
pub struct Bookmarks {
    shown: Vec<(PathBuf, String)>,
    /// Those of `default_places` that someone doesn't want at the side. Only we know about these.
    hidden: Vec<PathBuf>,
}

impl Bookmarks {
    fn files() -> [PathBuf; 2] {
        let config = folders::config();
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

    /// Whether something is missing that is there at first
    pub fn has_hidden(&self) -> bool {
        !self.hidden.is_empty()
    }

    /// Have all of these at the side again.
    pub fn restore() -> io::Result<()> {
        let [_, hidden] = Self::files();
        match std::fs::remove_file(hidden) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// The default places without those that someone has removed, and their own ones in the middle
    fn arrange(self, [folders, rest]: [Vec<Place>; 2]) -> Vec<Place> {
        let is_default = |path: &Path| folders.iter().chain(&rest).any(|p| p.path == path);
        let own = self.shown.into_iter().filter(|(path, _)| !is_default(path));
        let own: Vec<Place> = own
            .map(|(path, label)| place(&label, path, "folder"))
            .collect();
        let hidden = self.hidden;
        let mut all: Vec<Place> = folders.into_iter().chain(own).chain(rest).collect();
        all.retain(|p| !hidden.contains(&p.path));
        all
    }

    /// Change the files so that a folder is at the side, or isn't.
    pub fn set(path: &Path, is_shown: bool) -> io::Result<()> {
        let [shown_file, hidden_file] = Self::files();
        let is_special = special_folders().iter().any(|(p, _)| p == path)
            || default_places().iter().flatten().any(|p| p.path == path);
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
        // Others read and change it, too.
        byo_kit::files::write(&file, new)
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

fn place(label: &str, path: PathBuf, role: &str) -> Place {
    Place {
        label: label.to_owned(),
        path,
        kind: byo_kit::types::folder_for(role),
        can_go: true,
        about: About::Folder,
    }
}

/// What is at the side until someone changes that: the folders of the user, and what comes after
/// the ones they have chosen themselves
fn default_places() -> [Vec<Place>; 2] {
    let name = |path: &Path| {
        let name = path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    };
    let mut folders = vec![place(tr!("Home"), home(), "home")];
    let special = special_folders().into_iter().filter(|(p, _)| p.is_dir());
    folders.extend(special.map(|(path, role)| place(&name(&path), path, role)));

    let mut rest = Vec::new();
    if let Some(trash) = crate::ops::trash_files()
        && (trash.is_dir() || std::fs::create_dir_all(&trash).is_ok())
    {
        rest.push(place(tr!("Trash"), trash, "trash"));
    }
    rest.extend(system::root().map(|root| place(tr!("Computer"), root, "computer")));
    for path in system::disks() {
        let name = match path.file_name() {
            Some(_) => name(&path),
            // The root of a drive
            None => place::name_of(&path),
        };
        rest.push(place(&name, path, "drive"));
    }
    [folders, rest]
}

pub fn places() -> Vec<Place> {
    let mut bookmarks = Bookmarks::read();
    bookmarks.shown.retain(|(path, _)| path.is_dir());
    bookmarks.arrange(default_places())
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
    fn default_places_can_go() {
        let folders = || {
            vec![
                place("Home", "/h".into(), "home"),
                place("Music", "/h/m".into(), "music"),
            ]
        };
        let rest = || vec![place("Trash", "/t".into(), "trash")];
        let paths = |shown: &str, hidden: &str| {
            let all = Bookmarks::parse(shown, hidden).arrange([folders(), rest()]);
            let paths = all.iter().map(|p| p.path.to_string_lossy().into_owned());
            paths.collect::<Vec<_>>().join(" ")
        };
        assert_eq!(paths("", ""), "/h /h/m /t");
        assert_eq!(paths("file:///own\n", ""), "/h /h/m /own /t");
        // Something new of a later version isn't in the file, so it is there.
        assert_eq!(paths("file:///own\n", "/h\n/t\n"), "/h/m /own");
        // Another program has it, too, but it is still the one that was removed.
        assert_eq!(paths("file:///h/m\n", "/h/m\n"), "/h /t");
        assert!(Bookmarks::parse("", "/h\n").has_hidden());
        let back = changed_lines("/h\n/t\n", "/h".as_ref(), true, true);
        assert_eq!(paths("", &back), "/h /h/m");
    }

    #[test]
    fn kinds() {
        for (kind, name) in [
            (FOLDER, "Folder"),
            ("image/svg+xml", "SVG image"),
            ("application/x-xz-compressed-tar", "Archive"),
            ("text/x-python", "PYTHON text file"),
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
        let now: jiff::Zoned = "2026-12-25T12:00[UTC]".parse().unwrap();
        let time = |t: &str| {
            let time: jiff::Timestamp = t.parse().unwrap();
            describe_time(Some(time.into()), &now)
        };
        assert_eq!(time("2026-12-25T01:02:00Z"), "Today at 01:02");
        assert_eq!(time("2026-12-24T01:02:00Z"), "Yesterday at 01:02");
        assert_eq!(time("2026-11-04T01:02:00Z"), "4 Nov 01:02");
        assert_eq!(time("2025-11-04T01:02:00Z"), "4 Nov 2025");
    }
}
