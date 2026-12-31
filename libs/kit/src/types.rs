//! What kind of file something is, as a MIME type, and which icon it gets.
//!
//! This goes by the shared MIME database of freedesktop.org, or by a short table without it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const FOLDER: &str = "inode/directory";

/// What folders are for, as in `inode/directory;role=music`, and their icons. The parameter is ours. Whoever doesn't
/// know it sees a folder.
const ROLES: [(&str, &str); 14] = [
    ("home", "user-home"),
    ("desktop", "user-desktop"),
    ("documents", "folder-documents"),
    ("downloads", "folder-download"),
    ("pictures", "folder-pictures"),
    ("music", "folder-music"),
    ("videos", "folder-videos"),
    ("public", "folder-publicshare"),
    ("templates", "folder-templates"),
    ("trash", "user-trash"),
    ("trash-full", "user-trash-full"),
    ("computer", "folder-root"),
    ("remote", "folder-remote"),
    ("drive", "drive-harddisk"),
];
pub const TEXT: &str = "text/plain";
pub const UNKNOWN: &str = "application/octet-stream";
pub const PROGRAM: &str = "application/x-executable";

/// For systems without a database.
const COMMON: &[(&str, &str)] = &[
    ("image/png", "png"),
    ("image/jpeg", "jpg jpeg"),
    ("image/gif", "gif"),
    ("image/webp", "webp"),
    ("image/svg+xml", "svg"),
    ("image/bmp", "bmp"),
    ("image/tiff", "tif tiff"),
    ("image/avif", "avif"),
    ("image/heif", "heic heif"),
    ("audio/mpeg", "mp3"),
    ("audio/flac", "flac"),
    ("audio/ogg", "ogg oga opus"),
    ("audio/x-wav", "wav"),
    ("audio/mp4", "m4a"),
    ("video/mp4", "mp4 m4v"),
    ("video/x-matroska", "mkv"),
    ("video/webm", "webm"),
    ("video/quicktime", "mov"),
    ("video/x-msvideo", "avi"),
    ("application/pdf", "pdf"),
    ("application/zip", "zip"),
    ("application/x-compressed-tar", "tar.gz tgz"),
    ("application/x-tar", "tar"),
    ("application/gzip", "gz"),
    ("application/x-7z-compressed", "7z"),
    ("application/json", "json"),
    ("application/xml", "xml"),
    ("application/toml", "toml"),
    ("application/yaml", "yaml yml"),
    ("application/x-shellscript", "sh"),
    ("application/x-desktop", "desktop"),
    ("text/plain", "txt log conf cfg ini"),
    ("text/markdown", "md markdown"),
    ("text/html", "html htm"),
    ("text/css", "css"),
    ("text/csv", "csv"),
    ("text/javascript", "js mjs"),
    ("text/x-python", "py"),
    ("text/rust", "rs"),
    ("text/x-csrc", "c h"),
    ("text/x-c++src", "cpp cc hpp"),
    ("text/x-go", "go"),
    ("text/x-java", "java"),
    ("font/ttf", "ttf"),
    ("font/otf", "otf"),
    ("font/collection", "ttc"),
    ("font/woff2", "woff2"),
    ("model/gltf-binary", "glb"),
    ("model/gltf+json", "gltf"),
    ("model/stl", "stl"),
    ("model/obj", "obj"),
    ("application/vnd.rar", "rar"),
    ("application/x-bzip2-compressed-tar", "tar.bz2 tbz2"),
    ("application/x-xz-compressed-tar", "tar.xz txz"),
    ("application/x-zstd-compressed-tar", "tar.zst"),
    ("application/x-bzip2", "bz2"),
    ("application/x-xz", "xz"),
    ("application/zstd", "zst"),
    ("application/vnd.ms-cab-compressed", "cab"),
];

#[derive(Default)]
struct Database {
    /// Whole names, and what comes after a dot, in small letters.
    names: HashMap<String, (u32, String)>,
    ends: HashMap<String, (u32, String)>,
    /// Patterns with a star at the end.
    starts: Vec<(String, u32, String)>,
    /// Icons for whole groups of types.
    generic: HashMap<String, String>,
}

fn database() -> &'static Database {
    static DATABASE: OnceLock<Database> = OnceLock::new();
    DATABASE.get_or_init(|| {
        let mut all = Database::default();
        for (kind, ends) in COMMON {
            for end in ends.split(' ') {
                all.add(0, kind, &format!("*.{end}"));
            }
        }
        for root in data_folders().iter().rev() {
            let read = |name| std::fs::read_to_string(root.join("mime").join(name));
            all.read(
                &read("globs2").unwrap_or_default(),
                &read("generic-icons").unwrap_or_default(),
            );
        }
        all
    })
}

/// Where programs put data for others, the most important last: folders of the system, the one that belongs to our programs, and
/// that of the user
pub fn data_folders() -> Vec<PathBuf> {
    let var = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
    let shared = var("XDG_DATA_DIRS").unwrap_or("/usr/local/share:/usr/share".into());
    let program = std::env::current_exe().and_then(|p| p.canonicalize());
    let own = program.ok().and_then(|p| share_of(&p));
    let own = own.filter(|f| f.is_dir());
    all_data_folders(&shared, own, crate::folders::data())
}

/// Next to the folder of a program: `/usr/share` for `/usr/bin`, and `target/share` for `target/debug`. So all is found wherever it
/// was installed.
fn share_of(program: &Path) -> Option<PathBuf> {
    Some(program.ancestors().nth(2)?.join("share"))
}

fn all_data_folders(shared: &str, own: Option<PathBuf>, user: PathBuf) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = shared.split(':').rev().map(PathBuf::from).collect();
    // If it is one of those of the system, someone has chosen its place.
    let own = own.filter(|f| !roots.contains(f));
    roots.extend(own);
    roots.push(user);
    roots
}

impl Database {
    fn read(&mut self, globs: &str, generic: &str) {
        for line in globs.lines().filter(|l| !l.starts_with('#')) {
            let mut parts = line.splitn(4, ':');
            let (Some(weight), Some(kind), Some(glob)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            self.add(weight.parse().unwrap_or(50), kind, glob);
        }
        for line in generic.lines() {
            if let Some((kind, icon)) = line.split_once(':') {
                let icon = icon.to_owned();
                self.generic.entry(kind.to_owned()).or_insert(icon);
            }
        }
    }

    fn add(&mut self, weight: u32, kind: &str, glob: &str) {
        let glob = glob.to_lowercase();
        let is_plain = |text: &str| !text.contains(['*', '?', '[']);
        let map = match glob.strip_prefix("*.") {
            Some(end) if is_plain(end) => self.ends.entry(end.to_owned()),
            _ if is_plain(&glob) => self.names.entry(glob),
            _ => {
                if let Some(start) = glob.strip_suffix('*').filter(|s| is_plain(s)) {
                    self.starts
                        .push((start.to_owned(), weight, kind.to_owned()));
                }
                return;
            }
        };
        let best = map.or_insert_with(|| (weight, kind.to_owned()));
        if best.0 < weight {
            *best = (weight, kind.to_owned());
        }
    }

    fn find(&self, name: &str) -> Option<&str> {
        let name = name.to_lowercase();
        if let Some((_, kind)) = self.names.get(&name) {
            return Some(kind);
        }
        // The longest end is the most precise, as in `a.tar.gz`.
        let mut ends = name.match_indices('.').map(|(i, _)| &name[i + 1..]);
        if let Some((_, kind)) = ends.find_map(|end| self.ends.get(end)) {
            return Some(kind);
        }
        let starts = self.starts.iter().filter(|(s, ..)| name.starts_with(s));
        starts.max_by_key(|s| s.1).map(|(.., kind)| kind.as_str())
    }
}

/// What a file is, by its name.
pub fn by_name(name: &str) -> Option<&'static str> {
    database().find(name)
}

/// All types that files can have by their names, sorted
pub fn all() -> Vec<&'static str> {
    let all = database();
    let named = all.names.values().chain(all.ends.values());
    let named = named.map(|(_, kind)| kind.as_str());
    let mut kinds: Vec<_> = named
        .chain(all.starts.iter().map(|(.., kind)| kind.as_str()))
        .collect();
    kinds.sort_unstable();
    kinds.dedup();
    kinds
}

/// Patterns for the names of files of a type, which can also be a group such as `image/*`.
pub fn patterns_of(kind: &str) -> Vec<String> {
    let is_it = |k: &str| match kind.strip_suffix('*') {
        Some(start) => k.starts_with(start),
        None => k == kind,
    };
    let all = database();
    let ends = all.ends.iter().filter(|(_, (_, k))| is_it(k));
    let names = all.names.iter().filter(|(_, (_, k))| is_it(k));
    let mut patterns: Vec<_> = ends.map(|(end, _)| format!("*.{end}")).collect();
    patterns.extend(names.map(|(name, _)| name.clone()));
    patterns.sort();
    patterns
}

/// What a file is, by how it starts.
pub fn by_content(start: &[u8]) -> &'static str {
    let starts: [(&[u8], &'static str); 18] = [
        (b"\x89PNG", "image/png"),
        (b"\xff\xd8\xff", "image/jpeg"),
        (b"GIF8", "image/gif"),
        (b"%PDF-", "application/pdf"),
        (b"\x7fELF", PROGRAM),
        (b"\xcf\xfa\xed\xfe", PROGRAM),
        (b"PK\x03\x04", "application/zip"),
        (b"\x1f\x8b", "application/gzip"),
        (b"7z\xbc\xaf\x27\x1c", "application/x-7z-compressed"),
        (b"Rar!\x1a\x07", "application/vnd.rar"),
        (b"BZh", "application/x-bzip2"),
        (b"MSCF\0\0\0\0", "application/vnd.ms-cab-compressed"),
        (b"\xfd7zXZ", "application/x-xz"),
        (b"\x28\xb5\x2f\xfd", "application/zstd"),
        (b"OggS", "audio/ogg"),
        (b"fLaC", "audio/flac"),
        (b"SQLite format 3", "application/vnd.sqlite3"),
        (b"#!", "application/x-shellscript"),
    ];
    if let Some((_, kind)) = starts.iter().find(|(s, _)| start.starts_with(s)) {
        return kind;
    }
    match is_text(start) {
        true => TEXT,
        false => UNKNOWN,
    }
}

/// Whether the start of a file is text. The last character may be cut off.
pub fn is_text(start: &[u8]) -> bool {
    let is_valid = match std::str::from_utf8(start) {
        Ok(_) => true,
        Err(e) => e.error_len().is_none() && start.len() - e.valid_up_to() < 4,
    };
    let is_control = |b: &u8| *b < 32 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0c | 0x1b);
    is_valid && !start.iter().any(is_control)
}

/// A type and those that it is one of, such as `text/plain` for the source of a program.
pub fn with_parents(kind: &str) -> Vec<String> {
    static PARENTS: OnceLock<HashMap<String, Vec<String>>> = OnceLock::new();
    let parents = PARENTS.get_or_init(|| {
        let mut parents: HashMap<String, Vec<String>> = HashMap::new();
        for root in data_folders() {
            let lines = std::fs::read_to_string(root.join("mime/subclasses")).unwrap_or_default();
            for (kind, parent) in lines.lines().filter_map(|l| l.split_once(' ')) {
                let all = parents.entry(kind.to_owned()).or_default();
                all.push(parent.to_owned());
            }
        }
        parents
    });
    let mut all = vec![kind.to_owned()];
    let mut at = 0;
    while let Some(kind) = all.get(at) {
        let more = parents.get(kind).cloned().unwrap_or_default();
        for parent in more {
            if !all.contains(&parent) {
                all.push(parent);
            }
        }
        at += 1;
    }
    if kind.starts_with("text/") && !all.iter().any(|k| k == TEXT) {
        all.push(TEXT.to_owned());
    }
    all
}

/// The type of a folder that is for something, such as `music`
pub fn folder_for(role: &str) -> String {
    format!("{FOLDER};role={role}")
}

/// The type of a folder with this icon, if it says more than that it is one
pub fn folder_with(icon: &str) -> Option<String> {
    let role = ROLES
        .iter()
        .find(|(_, i)| *i == icon)
        .map(|(role, _)| *role);
    role.or_else(|| icon.strip_prefix("folder-"))
        .map(folder_for)
}

/// Names of icons, the most precise first. Of the parameters of a type, only the `role` of a folder counts.
pub fn icons_of(kind: &str) -> Vec<String> {
    let mut parts = kind.split(';').map(str::trim);
    let kind = parts.next().unwrap_or_default();
    if kind == FOLDER {
        let role = parts.find_map(|p| p.strip_prefix("role="));
        let icon = role.map(|role| match ROLES.iter().find(|(r, _)| *r == role) {
            Some((_, icon)) => (*icon).to_owned(),
            None => format!("folder-{role}"),
        });
        let usual = ["folder", "inode-directory"].map(str::to_owned);
        return icon.into_iter().chain(usual).collect();
    }
    let mut names = vec![kind.replace('/', "-")];
    names.extend(database().generic.get(kind).cloned());
    let group = kind.split('/').next().unwrap_or(kind);
    names.push(match kind {
        PROGRAM => "application-x-executable".into(),
        _ if group == "application" || group == "inode" => "unknown".into(),
        _ => format!("{group}-x-generic"),
    });
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_data_is() {
        let of = |program: &str| share_of(Path::new(program));
        let all = |own| all_data_folders("/usr/local/share:/usr/share", own, "/home/ana/d".into());
        let paths = |all: &[&str]| all.iter().map(PathBuf::from).collect::<Vec<_>>();
        let usual = ["/usr/share", "/usr/local/share", "/home/ana/d"];
        assert_eq!(all(of("/usr/bin/byo-icons")), paths(&usual));
        let own = [
            "/usr/share",
            "/usr/local/share",
            "/opt/byo/share",
            "/home/ana/d",
        ];
        assert_eq!(all(of("/opt/byo/bin/byo-icons")), paths(&own));
        assert_eq!(all(None), paths(&usual));
    }

    #[test]
    fn by_names() {
        let mut all = Database::default();
        all.read(
            "# comment\n50:image/png:*.png\n40:image/apng:*.png\n50:application/gzip:*.gz\n\
             50:application/x-compressed-tar:*.tar.gz\n50:text/x-makefile:makefile\n\
             10:text/x-readme:readme*\n50:text/x-c++src:*.C:cs\n",
            "text/x-makefile:text-x-script\n",
        );
        assert_eq!(all.find("Photo.PNG"), Some("image/png"));
        assert_eq!(all.find("a.b.tar.gz"), Some("application/x-compressed-tar"));
        assert_eq!(all.find("a.gz"), Some("application/gzip"));
        assert_eq!(all.find("Makefile"), Some("text/x-makefile"));
        assert_eq!(all.find("README.now"), Some("text/x-readme"));
        assert_eq!(all.find("nothing"), None);
        assert_eq!(all.generic["text/x-makefile"], "text-x-script");
    }

    #[test]
    fn folders_for_something() {
        let all = |kind: &str| icons_of(kind).join(" ");
        assert_eq!(all(FOLDER), "folder inode-directory");
        assert_eq!(
            all("inode/directory;role=downloads"),
            "folder-download folder inode-directory"
        );
        assert_eq!(
            all(&folder_for("games")),
            "folder-games folder inode-directory"
        );
        assert_eq!(
            folder_with("user-trash").as_deref(),
            Some("inode/directory;role=trash")
        );
        assert_eq!(
            folder_with("folder-games").as_deref(),
            Some("inode/directory;role=games")
        );
        assert_eq!(folder_with("folder"), None);
        assert_eq!(all("text/plain;charset=utf-8"), all("text/plain"));
    }

    #[test]
    fn patterns() {
        assert!(patterns_of("image/png").contains(&"*.png".to_owned()));
        let pictures = patterns_of("image/*");
        assert!(pictures.contains(&"*.jpg".to_owned()) && !pictures.contains(&"*.mp4".to_owned()));
        assert!(patterns_of("x/y").is_empty());
        let all = all();
        assert!(all.contains(&"image/png") && all.is_sorted_by(|a, b| a < b));
    }

    #[test]
    fn by_contents() {
        assert_eq!(by_content(b"\x89PNG\r\n"), "image/png");
        assert_eq!(by_content("héllo".as_bytes()), TEXT);
        assert_eq!(by_content(&"é".as_bytes()[..1]), TEXT, "cut off");
        assert_eq!(by_content(b"\0\x01"), UNKNOWN);
        assert_eq!(by_content(b""), TEXT);
    }

    #[test]
    fn icon_names() {
        assert_eq!(icons_of(FOLDER)[0], "folder");
        let names = icons_of("audio/x-very-new");
        assert_eq!(names[0], "audio-x-very-new");
        assert_eq!(names.last().unwrap(), "audio-x-generic");
    }
}
