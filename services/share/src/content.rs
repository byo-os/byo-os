//! What someone shares, and which of it a target can take.

use std::io::Read;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use byo::Prop;
use byo_kit::out::clean;
use byo_kit::page::{cut, shorten};
use byo_kit::props::get;
use byo_kit::types::{self, FOLDER, TEXT, UNKNOWN};
use byo_kit::uri;

/// How a target says that it takes links
pub const LINK: &str = "text/uri-list";

/// Larger files aren't text that someone wants to have in a note.
const MOST_TEXT: u64 = 1024 * 1024;

/// Larger ones keep the name that they have, as they would have to be copied for another.
const MOST_NAMED: u64 = 100_000_000;

/// How long files that we have made for others stay
const KEPT: Duration = Duration::from_secs(24 * 60 * 60);

/// Addresses that do something here instead of being a place for others
const NOT_SHARED: [&str; 4] = ["javascript", "data", "blob", "about"];

#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub path: PathBuf,
    /// Its type, and those that it is one of
    pub kinds: Vec<String>,
    pub size: u64,
}

impl File {
    fn new(path: PathBuf) -> Option<Self> {
        let known = std::fs::metadata(&path).ok()?;
        let kind = match known.is_dir() {
            true => FOLDER,
            false => kind_of(&path),
        };
        Some(Self {
            kinds: types::with_parents(kind),
            size: known.len(),
            path,
        })
    }

    pub fn kind(&self) -> &str {
        self.kinds.first().map_or(UNKNOWN, String::as_str)
    }

    pub fn is_folder(&self) -> bool {
        self.kind() == FOLDER
    }

    pub fn name(&self) -> String {
        let name = self.path.file_name().unwrap_or(self.path.as_os_str());
        name.to_string_lossy().into_owned()
    }

    fn fits(&self, wanted: &[String]) -> bool {
        wanted.iter().any(|wanted| match wanted.as_str() {
            // That is what is in it, see `Fit::file_as_text`.
            TEXT => false,
            "*/*" => !self.is_folder(),
            wanted => match wanted.strip_suffix('*') {
                Some(start) => self.kinds.iter().any(|k| k.starts_with(start)),
                None => self.kinds.iter().any(|k| byo::mime::is_same(k, wanted)),
            },
        })
    }

    fn is_short_text(&self) -> bool {
        self.size <= MOST_TEXT && self.kinds.iter().any(|k| k == TEXT)
    }
}

fn kind_of(path: &Path) -> &'static str {
    let name = path.file_name().and_then(|n| n.to_str());
    name.and_then(types::by_name).unwrap_or_else(|| {
        let mut start = Vec::new();
        let file = std::fs::File::open(path);
        let read = file.and_then(|f| f.take(4096).read_to_end(&mut start));
        read.map_or(UNKNOWN, |_| types::by_content(&start))
    })
}

/// A size as people write it
pub fn in_words(size: u64) -> String {
    let mut size = size as f64;
    for unit in ["bytes", "KB", "MB", "GB"] {
        if size < 1000.0 {
            let digits = usize::from(unit != "bytes" && size < 10.0);
            return format!("{size:.digits$} {unit}");
        }
        size /= 1000.0;
    }
    format!("{size:.1} TB")
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Content {
    pub title: String,
    pub text: Option<String>,
    pub url: Option<String>,
    pub files: Vec<File>,
}

/// What of it a target gets
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Fit {
    pub files: bool,
    pub text: bool,
    pub url: bool,
    /// The address is at the end of the text, as it takes no links.
    pub url_in_text: bool,
    /// It gets what is in the file.
    pub file_as_text: bool,
}

impl Fit {
    pub fn is_any(self) -> bool {
        self != Self::default()
    }
}

/// What is given to someone
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Given {
    pub title: String,
    pub text: Option<String>,
    pub url: Option<String>,
    pub paths: Vec<PathBuf>,
}

/// An address that means the same to others, or a file
fn read_url(url: &str) -> Option<(&str, bool)> {
    let url = url.trim();
    let (scheme, rest) = url.split_once(':')?;
    let is_fine = |c: char| c.is_ascii_alphanumeric() || "+-.".contains(c);
    let scheme = scheme.to_ascii_lowercase();
    let is_scheme = scheme.starts_with(|c: char| c.is_ascii_alphabetic());
    let is_right = is_scheme && scheme.chars().all(is_fine) && !rest.is_empty();
    let is_clean = !url.contains(|c: char| c.is_control() || c.is_whitespace());
    (is_right && is_clean && !NOT_SHARED.contains(&&*scheme)).then_some((url, scheme == "file"))
}

impl Content {
    /// `folder` is where to put text that should be a file.
    pub fn read(props: &[Prop], folder: &Path) -> Self {
        let text = |name| get(props, name).filter(|t| !t.trim().is_empty());
        let mut paths: Vec<PathBuf> = text("paths")
            .unwrap_or_default()
            .lines()
            .filter(|p| p.starts_with('/'))
            .map(PathBuf::from)
            .collect();
        let url = text("url").and_then(read_url);
        if let Some((url, true)) = url {
            paths.extend(uri::to_paths(url));
        }
        let mut shared = text("text").map(str::to_owned);
        if let (None, Some(name), [path]) = (&shared, text("name"), &mut paths[..]) {
            match named(folder, name, path) {
                Ok(new) => *path = new,
                Err(e) => tracing::warn!("can't copy {}: {e}", path.display()),
            }
        }
        if let (Some(content), Some(name)) = (&shared, text("name")) {
            match write(folder, name, content) {
                Ok(path) => {
                    paths.push(path);
                    shared = None;
                }
                // It is still a text then.
                Err(e) => tracing::warn!("can't write “{name}”: {e}"),
            }
        }
        let mut files: Vec<File> = paths.into_iter().filter_map(File::new).collect();
        if let ([file], Some(kind)) = (&mut files[..], text("type"))
            && !file.is_folder()
        {
            file.kinds = types::with_parents(kind);
        }
        Self {
            title: clean(text("title").unwrap_or_default(), 200),
            text: shared,
            url: url.filter(|u| !u.1).map(|u| u.0.to_owned()),
            files,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_none() && self.url.is_none() && self.files.is_empty()
    }

    pub fn paths(&self) -> Vec<PathBuf> {
        self.files.iter().map(|f| f.path.clone()).collect()
    }

    pub fn has_folder(&self) -> bool {
        self.files.iter().any(File::is_folder)
    }

    /// What to call it, in a line
    pub fn name(&self) -> String {
        let first = |text: &String| {
            let line = text.lines().find(|l| !l.trim().is_empty());
            cut(line.unwrap_or_default().trim(), 60)
        };
        match (&self.files[..], &self.text, &self.url) {
            _ if !self.title.trim().is_empty() => self.title.replace('\n', " "),
            ([file], ..) => shorten(&file.name(), 60),
            ([_, _, ..], ..) => format!("{} files", self.files.len()),
            (_, Some(text), _) => first(text),
            (_, _, Some(url)) => host_of(url).to_owned(),
            _ => "No content".to_owned(),
        }
    }

    /// The rest of what there is to know about it
    pub fn note(&self) -> String {
        let size: u64 = self.files.iter().map(|f| f.size).sum();
        let mut parts = Vec::new();
        match &self.files[..] {
            [] => {}
            [file] if file.is_folder() => parts.push("Folder".to_owned()),
            [file] => {
                if !self.title.trim().is_empty() {
                    parts.push(shorten(&file.name(), 40));
                }
                parts.push(in_words(size));
            }
            files if self.has_folder() => parts.push(format!("{} files", files.len())),
            files => {
                parts.push(format!("{} files", files.len()));
                parts.push(in_words(size));
            }
        }
        parts.extend(self.url.as_ref().map(|u| cut(u, 90)));
        if let Some(text) = &self.text {
            let words = text.split_whitespace().take(40).collect::<Vec<_>>();
            parts.push(cut(&words.join(" "), 90));
        }
        parts.join(" · ")
    }

    /// What of it something gets that takes these types
    pub fn fit(&self, wanted: &[String]) -> Fit {
        let takes = |names: &[&str]| wanted.iter().any(|w| names.contains(&w.as_str()));
        let takes_text = takes(&[TEXT, "text/*"]);
        let takes_links = takes(&[LINK]);
        let files = !self.files.is_empty() && self.files.iter().all(|f| f.fits(wanted));
        let is_text_file = matches!(&self.files[..], [file] if file.is_short_text());
        Fit {
            files,
            text: takes_text && self.text.is_some(),
            url: takes_links && self.url.is_some(),
            url_in_text: takes_text && !takes_links && self.url.is_some(),
            file_as_text: takes_text && !files && self.text.is_none() && is_text_file,
        }
    }

    /// That itself. It only fails if a file can't be read.
    pub fn give(&self, wanted: &[String]) -> std::io::Result<Given> {
        let fit = self.fit(wanted);
        let mut text = self.text.clone().filter(|_| fit.text);
        if let Some(file) = self.files.first().filter(|_| fit.file_as_text) {
            text = Some(std::fs::read_to_string(&file.path)?);
        }
        if let Some(url) = self.url.as_ref().filter(|_| fit.url_in_text) {
            text = Some(match text {
                Some(text) if text.contains(url.as_str()) => text,
                Some(text) => format!("{}\n{url}", text.trim_end()),
                None => url.clone(),
            });
        }
        Ok(Given {
            title: self.title.clone(),
            text,
            url: self.url.clone().filter(|_| fit.url),
            paths: match fit.files {
                true => self.paths(),
                false => Vec::new(),
            },
        })
    }
}

pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit('@').next().unwrap_or(host);
    host.strip_prefix("www.").unwrap_or(host)
}

/// A name that a file can have
pub fn file_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| if c == '/' || c.is_control() { '-' } else { c })
        .take(80)
        .collect();
    let name = name.trim().trim_start_matches('.');
    match name.is_empty() {
        true => "Shared".to_owned(),
        false => name.to_owned(),
    }
}

/// Where files are that only exist to be shared
pub fn folder() -> PathBuf {
    let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let cache = cache.filter(|c| c.is_absolute());
    let cache = cache.unwrap_or_else(|| byo_kit::folders::home().join(".cache"));
    cache.join("byo-os/share")
}

/// A copy of a file that has this name. It isn't a link, as someone may change it.
fn named(folder: &Path, name: &str, path: &Path) -> std::io::Result<PathBuf> {
    let known = std::fs::metadata(path)?;
    let is_right = path.file_name().is_some_and(|n| n == name);
    if is_right || !known.is_file() || known.len() > MOST_NAMED {
        return Ok(path.to_owned());
    }
    let new = place(folder, name)?;
    std::fs::copy(path, &new)?;
    Ok(new)
}

/// Write text into a new file of this name.
pub fn write(folder: &Path, name: &str, text: &str) -> std::io::Result<PathBuf> {
    let path = place(folder, name)?;
    std::fs::write(&path, text)?;
    Ok(path)
}

/// Where a file of this name can be, in a folder of its own that only this user can read
fn place(folder: &Path, name: &str) -> std::io::Result<PathBuf> {
    let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let time = time.unwrap_or_default().as_nanos();
    let own = folder.join(format!("{time}-{}", std::process::id()));
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&own)?;
    Ok(own.join(file_name(name)))
}

/// Remove files that nobody can still need.
pub fn tidy(folder: &Path) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let time = entry.metadata().and_then(|m| m.modified()).ok();
        let age = time.and_then(|t| t.elapsed().ok());
        if age.is_some_and(|a| a > KEPT)
            && let Err(e) = std::fs::remove_dir_all(entry.path())
        {
            tracing::warn!("can't remove {}: {e}", entry.path().display());
        }
    }
}

#[cfg(test)]
mod tests {
    use byo_kit::out::val;

    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("byo-share-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn file(&self, name: &str, content: &str) -> String {
            let path = self.0.join(name);
            std::fs::write(&path, content).unwrap();
            path.to_string_lossy().into_owned()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            drop(std::fs::remove_dir_all(&self.0));
        }
    }

    fn wanted(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn links_and_text() {
        let folder = Folder::new("links");
        let props = [val("url", "https://www.a.org/x?y"), val("text", "Look")];
        let content = Content::read(&props, &folder.0);
        assert_eq!(content.name(), "Look");
        let given = content.give(&wanted(&[TEXT])).unwrap();
        assert_eq!(given.text.as_deref(), Some("Look\nhttps://www.a.org/x?y"));
        assert_eq!(given.url, None);
        let given = content.give(&wanted(&[TEXT, LINK])).unwrap();
        assert_eq!(given.text.as_deref(), Some("Look"));
        assert!(given.url.is_some());
        assert!(!content.fit(&wanted(&["image/*", "*/*"])).is_any());
        for bad in ["javascript:alert(1)", "nothing", "data:,x", "https://a b"] {
            assert!(Content::read(&[val("url", bad)], &folder.0).is_empty());
        }
        let content = Content::read(&[val("url", "https://www.a.org/x?y")], &folder.0);
        assert_eq!(content.name(), "a.org");
    }

    #[test]
    fn files() {
        let folder = Folder::new("files");
        let (text, picture) = (folder.file("a.txt", "Hi"), folder.file("b.png", "x"));
        let read = |paths: &str| Content::read(&[val("paths", paths)], &folder.0);
        let both = read(&format!("{text}\n{picture}\n/no/such/file\nb.png"));
        assert_eq!((both.files.len(), both.name().as_str()), (2, "2 files"));
        assert!(!both.fit(&wanted(&["image/*"])).is_any());
        assert!(both.fit(&wanted(&["image/*", "text/*"])).files);
        // What only takes text gets what is in it, and doesn't have to be able to read files.
        let one = read(&text);
        let given = one.give(&wanted(&[TEXT])).unwrap();
        assert_eq!((given.text.as_deref(), given.paths.len()), (Some("Hi"), 0));
        let given = one.give(&wanted(&["*/*"])).unwrap();
        assert_eq!((given.text, given.paths.len()), (None, 1));
        let folder_itself = read(&folder.0.to_string_lossy());
        assert!(!folder_itself.fit(&wanted(&["*/*"])).is_any());
        assert!(folder_itself.fit(&wanted(&[FOLDER])).files);
    }

    #[test]
    fn text_that_should_be_a_file() {
        let folder = Folder::new("made");
        let props = [
            val("text", "BEGIN:VCARD"),
            val("name", "../Ana/Bo.vcf"),
            val("type", "text/vcard"),
        ];
        let content = Content::read(&props, &folder.0);
        assert_eq!(content.text, None);
        let path = &content.files[0].path;
        assert!(path.starts_with(&folder.0) && !path.to_string_lossy().contains(".."));
        assert_eq!(std::fs::read_to_string(path).unwrap(), "BEGIN:VCARD");
        assert!(content.fit(&wanted(&["text/vcard"])).files);
        // It isn't old enough.
        tidy(&folder.0);
        assert!(path.exists());
    }

    #[test]
    fn files_with_another_name() {
        let folder = Folder::new("named");
        let path = folder.file("123.png", "x");
        let props = [val("paths", &*path), val("name", "Plan.png")];
        let content = Content::read(&props, &folder.0.join("made"));
        assert_eq!(
            (content.name(), content.files.len()),
            ("Plan.png".into(), 1)
        );
        assert_eq!(std::fs::read(&content.files[0].path).unwrap(), b"x");
        // It has that name already.
        let props = [val("paths", &*path), val("name", "123.png")];
        let content = Content::read(&props, &folder.0.join("made"));
        assert_eq!(content.files[0].path, Path::new(&path));
    }

    #[test]
    fn sizes() {
        assert_eq!(in_words(12), "12 bytes");
        assert_eq!(in_words(1234), "1.2 KB");
        assert_eq!(in_words(56_000_000), "56 MB");
    }
}
