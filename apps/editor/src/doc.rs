//! What is open, and how it gets from files and back.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use byo_kit::uri::{decode, encode};

use crate::rtf::{self, Base};
use crate::styles::Content;
use crate::text::{self, Encoding, Format, LineEnd};

/// A field has all of its text in each `!input`, and an object for each line. With more than this, typing
/// would be slow, and the text daemon wouldn't have it any more after a crash.
pub const MOST_BYTES: usize = 1 << 20;
pub const MOST_LINES: usize = 10_000;

/// Nothing larger is read at all.
const LARGEST: u64 = 64 << 20;

/// How many lines a list can show
pub const LISTED: usize = 400_000;

/// How to notice that someone else has changed a file
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

impl Stamp {
    fn new(data: &Metadata) -> Self {
        Self {
            modified: data.modified().ok(),
            len: data.len(),
        }
    }

    /// `None` if there is no such file.
    pub fn of(path: &Path) -> io::Result<Option<Self>> {
        match fs::metadata(path) {
            Ok(data) => Ok(Some(Self::new(&data))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Plain(Format),
    Rich(Base),
    /// Too large for a field, so one can only read it. These are the places where lines begin.
    Large(Vec<usize>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    /// Where it belongs, unless it is new
    pub path: Option<PathBuf>,
    pub name: String,
    /// Where to suggest saving it
    pub folder: Option<PathBuf>,
    pub kind: Kind,
    pub content: Content,
    /// What the file has, if that is known
    pub saved: Option<Content>,
    pub stamp: Option<Stamp>,
    /// Someone has removed the file.
    pub is_gone: bool,
    /// What the file has that wouldn't be there any more after saving
    pub loses: Vec<String>,
}

impl Document {
    pub fn new(name: String, is_rich: bool) -> Self {
        Self {
            path: None,
            name,
            folder: None,
            kind: match is_rich {
                true => Kind::Rich(Base::default()),
                false => Kind::Plain(Format::default()),
            },
            content: Content::default(),
            saved: Some(Content::default()),
            stamp: None,
            is_gone: false,
            loses: Vec::new(),
        }
    }

    /// The error is for people.
    pub fn open(path: &Path) -> Result<Self, String> {
        let problem = |e: io::Error| explain(&e);
        let data = fs::metadata(path).map_err(problem)?;
        if data.is_dir() {
            return Err("This is a folder.".into());
        }
        if !data.is_file() {
            return Err("This isn’t a regular file.".into());
        }
        if data.len() > LARGEST {
            return Err(format!(
                "The file size is {} MB. Text Editor can open files of up to {} MB.",
                data.len() >> 20,
                LARGEST >> 20
            ));
        }
        let mut bytes = Vec::new();
        let file = File::open(path).map_err(problem)?;
        // It may grow while it is read.
        file.take(LARGEST)
            .read_to_end(&mut bytes)
            .map_err(problem)?;
        let mut document = Self::read(&bytes)?;
        document.name = name_of(path);
        document.folder = path.parent().map(Path::to_owned);
        document.path = Some(path.to_owned());
        document.stamp = Some(Stamp::new(&data));
        Ok(document)
    }

    /// A text of another program, which isn't in a file yet
    pub fn of_text(name: String, text: &str) -> Result<Self, String> {
        let mut document = Self::read(text.as_bytes())?;
        document.name = name;
        document.saved = None;
        Ok(document)
    }

    fn read(bytes: &[u8]) -> Result<Self, String> {
        let mut document = Self::new(String::new(), false);
        if let Some(rich) = rtf::read(bytes) {
            document.content = Content::from_paragraphs(&rich.paragraphs);
            if is_large(&document.content.text) {
                return Err("The document has too much text to display with styles.".into());
            }
            document.kind = Kind::Rich(rich.base);
            document.loses = rich.loses;
        } else {
            let Some(decoded) = text::decode(bytes) else {
                return Err("This isn’t a text file.".into());
            };
            document.kind = match is_large(&decoded.text) {
                true => {
                    let breaks = decoded.text.match_indices('\n').map(|(i, _)| i + 1);
                    Kind::Large([0].into_iter().chain(breaks).collect())
                }
                false => Kind::Plain(decoded.format),
            };
            document.content = Content::plain(decoded.text);
            document.loses = decoded.loses;
        }
        document.saved = Some(document.content.clone());
        Ok(document)
    }

    pub fn is_rich(&self) -> bool {
        matches!(self.kind, Kind::Rich(_))
    }

    pub fn is_large(&self) -> bool {
        matches!(self.kind, Kind::Large(_))
    }

    /// Whether something would be lost if it was closed now
    pub fn is_changed(&self) -> bool {
        match self.path {
            _ if self.is_large() => false,
            None if self.content.text.is_empty() => false,
            _ => self.is_gone || self.saved.as_ref() != Some(&self.content),
        }
    }

    /// Nobody has done anything with it yet.
    pub fn is_untouched(&self) -> bool {
        self.path.is_none() && self.content.text.is_empty()
    }

    /// What goes into the file. The error is a character that can't be written there.
    pub fn bytes(&self) -> Result<Vec<u8>, char> {
        match &self.kind {
            Kind::Plain(format) => text::encode(&self.content.text, *format),
            Kind::Rich(base) => Ok(rtf::write(&self.content.to_paragraphs(), base)),
            Kind::Large(_) => Ok(self.content.text.clone().into_bytes()),
        }
    }

    /// Turn it into text of the other kind. It belongs into another file then.
    pub fn convert(&mut self) {
        let (kind, end) = match self.is_rich() {
            true => (Kind::Plain(Format::default()), "txt"),
            false => (Kind::Rich(Base::default()), "rtf"),
        };
        self.kind = kind;
        self.content = Content::plain(std::mem::take(&mut self.content.text));
        self.saved = None;
        self.loses.clear();
        self.stamp = None;
        self.is_gone = false;
        if self.path.take().is_some() {
            let stem = Path::new(&self.name).file_stem();
            let stem = stem.unwrap_or_default().to_string_lossy().into_owned();
            self.name = format!("{stem}.{end}");
        }
    }

    /// A name for a file that there isn't yet
    pub fn suggestion(&self) -> String {
        let end = if self.is_rich() { "rtf" } else { "txt" };
        match self.path.is_some() || self.name.contains('.') {
            true => self.name.clone(),
            false => format!("{}.{end}", self.name),
        }
    }

    // -- what isn't saved yet ---------------------------------------------------------------------

    /// All that is needed to go on after a crash
    pub fn to_draft(&self) -> Vec<u8> {
        let mut head = vec!["byo-editor 1".to_owned()];
        let mut add = |key: &str, value: &[u8]| head.push(format!("{key}={}", encode(value)));
        add("name", self.name.as_bytes());
        if let Some(path) = &self.path {
            add("path", path.as_os_str().as_encoded_bytes());
        }
        if let Some(folder) = &self.folder {
            add("folder", folder.as_os_str().as_encoded_bytes());
        }
        match &self.kind {
            Kind::Plain(format) => {
                add("encoding", format.encoding.name().as_bytes());
                add("line-end", format.line_end.name().as_bytes());
                add("mark", format.has_mark.to_string().as_bytes());
            }
            Kind::Rich(base) => {
                add("font", base.font.as_bytes());
                add("size", base.size.to_string().as_bytes());
                add("spans", self.content.spans.as_bytes());
                add("paragraphs", self.content.paragraphs.as_bytes());
            }
            Kind::Large(_) => {}
        }
        for lost in &self.loses {
            add("loses", lost.as_bytes());
        }
        if let Some(stamp) = &self.stamp {
            let since = stamp
                .modified
                .and_then(|m| m.duration_since(SystemTime::UNIX_EPOCH).ok());
            let since = since.unwrap_or_default();
            let time = format!("{} {} {}", since.as_secs(), since.subsec_nanos(), stamp.len);
            add("stamp", time.as_bytes());
        }
        head.push("\n".into());
        let mut all = head.join("\n").into_bytes();
        all.extend_from_slice(self.content.text.as_bytes());
        all
    }

    pub fn from_draft(draft: &str) -> Option<Self> {
        let (head, text) = draft.split_once("\n\n")?;
        let head = head.strip_prefix("byo-editor 1\n")?;
        let entries = || head.lines().filter_map(|l| l.split_once('='));
        let get = |key: &str| {
            let value = entries().find(|(k, _)| *k == key);
            value.map(|(_, value)| decode(value))
        };
        let mut document = Self::new(get("name")?, false);
        document.path = get("path").map(PathBuf::from);
        document.folder = get("folder").map(PathBuf::from);
        document.content = Content::plain(text);
        document.saved = None;
        let loses = entries().filter(|(key, _)| *key == "loses");
        document.loses = loses.map(|(_, value)| decode(value)).collect();
        document.kind = match get("font") {
            Some(font) => {
                document.content.spans = get("spans").unwrap_or_default();
                document.content.paragraphs = get("paragraphs").unwrap_or_default();
                let size = get("size").and_then(|s| s.parse().ok());
                Kind::Rich(Base {
                    font,
                    size: size.unwrap_or(Base::default().size),
                })
            }
            None => Kind::Plain(Format {
                encoding: Encoding::from_name(&get("encoding")?)?,
                line_end: LineEnd::from_name(&get("line-end")?)?,
                has_mark: get("mark").as_deref() == Some("true"),
            }),
        };
        document.stamp = get("stamp").and_then(|stamp| {
            let mut parts = stamp.split(' ');
            let seconds = parts.next()?.parse().ok()?;
            let nanos = parts.next()?.parse().ok().filter(|n| *n < 1_000_000_000)?;
            let since = std::time::Duration::new(seconds, nanos);
            Some(Stamp {
                modified: SystemTime::UNIX_EPOCH.checked_add(since),
                len: parts.next()?.parse().ok()?,
            })
        });
        Some(document)
    }
}

/// Whether a field would be too slow with it
fn is_large(text: &str) -> bool {
    text.len() > MOST_BYTES || text.matches('\n').count() >= MOST_LINES
}

pub fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Why something with a file didn't work
pub fn explain(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => "The file no longer exists.".into(),
        io::ErrorKind::PermissionDenied => "You don’t have permission to access this file.".into(),
        io::ErrorKind::StorageFull => "The disk is full.".into(),
        io::ErrorKind::ReadOnlyFilesystem => "The disk is read-only.".into(),
        _ => format!("{e}."),
    }
}

// -- writing --------------------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    /// The file isn't as it was when it was read.
    Changed,
    Other(String),
}

/// Write a file. Until all of it is written, there still is the old one. `expected` is how that should be, if
/// anyone cares.
pub fn save(path: &Path, bytes: &[u8], expected: Option<Stamp>) -> Result<Stamp, Problem> {
    let other = |e: io::Error| Problem::Other(explain(&e));
    let now = Stamp::of(path).map_err(other)?;
    if expected.is_some() && now.is_some() && now != expected {
        return Err(Problem::Changed);
    }
    // A link goes on leading there.
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    replace(&path, bytes).map_err(other)?;
    let data = fs::metadata(&path).map_err(other)?;
    Ok(Stamp::new(&data))
}

fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // `None` if there isn't anything yet, or only a link that leads nowhere
    let old = match fs::symlink_metadata(path) {
        Ok(data) if data.is_symlink() => return fs::write(path, bytes),
        Ok(data) => Some(data),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    // Someone who can't write to it shouldn't be able to replace it either.
    if old.is_some() {
        OpenOptions::new().write(true).open(path)?;
    }
    let new = path.with_file_name(format!(".{}-{}.new", name_of(path), std::process::id()));
    let mut file = match OpenOptions::new().write(true).create_new(true).open(&new) {
        Ok(file) => file,
        // One can change some files without being allowed to make others next to them.
        Err(e) if old.is_some() && e.kind() == io::ErrorKind::PermissionDenied => {
            return write_into(path, bytes);
        }
        Err(e) => return Err(e),
    };
    let result = (|| -> io::Result<bool> {
        if let Some(old) = &old {
            let data = file.metadata()?;
            // Another file couldn't have the same owner, or wouldn't be the one that other names lead to.
            if (data.uid(), data.gid()) != (old.uid(), old.gid()) || old.nlink() > 1 {
                return Ok(false);
            }
            file.set_permissions(old.permissions())?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&new, path)?;
        Ok(true)
    })();
    if !matches!(result, Ok(true)) {
        drop(fs::remove_file(&new));
    }
    match result {
        Ok(false) => write_into(path, bytes),
        result => result.map(drop),
    }
}

/// If this fails in the middle, there still is a draft.
fn write_into(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).truncate(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

// -- drafts ---------------------------------------------------------------------------------------

/// Where text is that nobody has saved yet
pub fn drafts_folder() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|d| d.is_absolute());
    let data = data.unwrap_or_else(|| byo_kit::folders::home().join(".local/share"));
    data.join("byo-os/editor/unsaved")
}

pub fn write_draft(path: &Path, document: &Document) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = path.with_extension("new");
    let mut options = OpenOptions::new();
    // Others on this computer have no business with it.
    let options = options.write(true).create(true).truncate(true).mode(0o600);
    let mut file = options.open(&new)?;
    file.write_all(&document.to_draft())?;
    file.sync_data()?;
    fs::rename(new, path)
}

/// All that were left behind, the oldest first
pub fn read_drafts(folder: &Path) -> Vec<(PathBuf, Document)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let paths = entries.map(|e| e.path());
    let paths = paths.filter(|p| p.extension().is_some_and(|e| e == "draft"));
    let mut all: Vec<_> = paths
        .filter_map(|path| {
            let time = fs::metadata(&path).and_then(|m| m.modified()).ok();
            let text = fs::read_to_string(&path).ok()?;
            let document = Document::from_draft(&text);
            if document.is_none() {
                tracing::warn!("can't read the draft {}", path.display());
            }
            Some((time, path, document?))
        })
        .collect();
    all.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    all.into_iter().map(|(_, path, doc)| (path, doc)).collect()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let name = format!("byo-editor-doc-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        drop(fs::remove_dir_all(&folder));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn saving_keeps_what_a_file_is() {
        let folder = folder("saving");
        let (file, link) = (folder.join("a.sh"), folder.join("link"));
        fs::write(&file, "one\r\n").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o750)).unwrap();
        std::os::unix::fs::symlink("a.sh", &link).unwrap();
        let mut document = Document::open(&link).unwrap();
        assert!(!document.is_changed());
        document.content.text.push_str("two\n");
        assert!(document.is_changed());
        let bytes = document.bytes().unwrap();
        let stamp = save(&link, &bytes, document.stamp).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"one\r\ntwo\r\n");
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o750);

        // Someone else was faster.
        fs::write(&file, "three").unwrap();
        assert_eq!(save(&link, &bytes, Some(stamp)), Err(Problem::Changed));
        assert_eq!(fs::read(&file).unwrap(), b"three");
        save(&link, &bytes, None).unwrap();

        // Both names stay the same file.
        let other = folder.join("other");
        fs::hard_link(&file, &other).unwrap();
        save(&file, b"four", None).unwrap();
        assert_eq!(fs::read(&other).unwrap(), b"four");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 3, "nothing is left");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_can_be_opened() {
        let folder = folder("opening");
        let of = |name: &str, bytes: &[u8]| {
            let path = folder.join(name);
            fs::write(&path, bytes).unwrap();
            Document::open(&path)
        };
        assert!(of("a.txt", b"a").unwrap().kind == Kind::Plain(Format::default()));
        assert!(of("b.txt", b"{\\rtf1 {\\b a}}").unwrap().is_rich());
        assert!(of("c.txt", b"\0\x01\x02").is_err());
        let large = of("d.log", "line\n".repeat(MOST_LINES).as_bytes()).unwrap();
        let Kind::Large(lines) = &large.kind else {
            panic!("it is large");
        };
        assert_eq!((lines.len(), lines[1]), (MOST_LINES + 1, 5));
        assert!(!large.is_changed());
        assert!(Document::open(&folder).is_err());
        assert!(Document::open(&folder.join("nothing")).is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn drafts() {
        let mut document = Document::new("Untitled = 2".into(), false);
        document.content.text = "\n\nä\n".into();
        document.kind = Kind::Plain(Format {
            encoding: Encoding::Western,
            has_mark: false,
            line_end: LineEnd::CrLf,
        });
        document.loses = vec!["a".into(), "b, c".into()];
        document.saved = None;
        let folder = folder("drafts");
        write_draft(&folder.join("1.draft"), &document).unwrap();
        let mut rich = Document::new("x.rtf".into(), true);
        rich.path = Some("/a b/x.rtf".into());
        rich.content.text = "a".into();
        rich.content.spans = "0-1 link=https://a.org/=".into();
        rich.saved = None;
        rich.stamp = Some(Stamp {
            modified: Some(SystemTime::UNIX_EPOCH + std::time::Duration::new(5, 6)),
            len: 7,
        });
        write_draft(&folder.join("2.draft"), &rich).unwrap();
        fs::write(folder.join("3.draft"), "nonsense").unwrap();
        fs::write(folder.join("4.new"), "").unwrap();
        let all = read_drafts(&folder);
        assert_eq!(all.len(), 2);
        assert!(all.iter().any(|(_, d)| *d == document), "{all:?}");
        assert!(all.iter().any(|(_, d)| *d == rich), "{all:?}");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn converting() {
        let mut document = Document::new("Untitled".into(), false);
        assert_eq!(document.suggestion(), "Untitled.txt");
        document.path = Some("/a/notes.old.txt".into());
        document.name = "notes.old.txt".into();
        document.content.text = "a".into();
        document.convert();
        assert!(document.is_rich() && document.path.is_none() && document.is_changed());
        assert_eq!(document.suggestion(), "notes.old.rtf");
    }
}
