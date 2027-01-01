//! All that we know of: the files in `services/components/list`. They are a part of the program, so nobody can change what
//! is downloaded, or run as root. `services/COMPONENTS.md` says what is in them.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use toml::{Table, Value};

use super::{Component, Download, Manager, Package, added_program, program};
use crate::{folders, formats};
use crate::{tr, tr_later};

macro_rules! files {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_str!(concat!("../../../../services/components/list/", $name, ".toml")))),*]
    };
}

/// The name of each is the ID of what is in it, unless there are several.
const FILES: &[(&str, &str)] = files![
    "espeak-ng",
    "face-models",
    "ffmpeg",
    "firewalld",
    "fprintd",
    "git",
    "go-fonts",
    "input-dictionaries",
    "jujutsu",
    "ladybird",
    "language-model",
    "lexicon",
    "libfido2",
    "man",
    "mercurial",
    "mpv",
    "opensnitch",
    "openssh-server",
    "piper",
    "podman",
    "poppler",
    "qemu",
    "qemu-tools",
    "restic",
    "roboto",
    "sherpa-onnx",
    "speech-models",
    "speech-models-live",
    "speech-voices",
    "spelling",
    "syncthing",
    "transmission",
    "udisks",
    "wenquanyi",
    "whisper",
    "words",
    "xwayland",
];

/// What downloads something. `files` is for all that needs nothing else than files with checksums.
const SCRIPTS: &[(&str, &str)] = &[
    (
        "files",
        include_str!("../../../../services/components/scripts/files.sh"),
    ),
    (
        "piper",
        include_str!("../../../../services/components/scripts/piper.sh"),
    ),
    (
        "restic",
        include_str!("../../../../services/backup/restic.sh"),
    ),
    (
        "sherpa-onnx",
        include_str!("../../../../services/components/scripts/sherpa-onnx.sh"),
    ),
    (
        "spelling",
        include_str!("../../../../services/components/scripts/spelling.sh"),
    ),
    (
        "wenquanyi",
        include_str!("../../../../services/components/scripts/wenquanyi.sh"),
    ),
    (
        "lexicon",
        include_str!("../../../../services/components/scripts/lexicon.sh"),
    ),
    (
        "ladybird",
        include_str!("../../../../services/webview/engine/fetch.sh"),
    ),
    (
        "input-dictionaries",
        include_str!("../../../../libs/conversion/fetch.sh"),
    ),
    (
        "words",
        include_str!("../../../../services/components/scripts/words.sh"),
    ),
];

/// Kinds, and what they are called together
pub const KINDS: [(&str, &str); 5] = [
    ("program", tr_later!("Programs")),
    ("dictionary", tr_later!("Dictionaries")),
    ("voice", tr_later!("Voices")),
    // Translators: Language and speech models
    ("model", tr_later!("Models")),
    ("font", tr_later!("Fonts")),
];

/// Something in the list, and what the service has to know about it
#[derive(Debug, PartialEq)]
pub struct Entry {
    pub id: &'static str,
    pub component: Component,
    /// One of [`KINDS`]
    pub kind: &'static str,
    /// Our apps that need it, by their names, or other words for people
    pub used_by: &'static [&'static str],
    /// The systems that it is for. If it is empty, that is all of them.
    pub systems: &'static [&'static str],
    /// It is a part of the system, so we never remove it.
    pub is_kept: bool,
    /// It is there if one of these programs is,
    pub programs: &'static [&'static str],
    /// but not that of the system itself on these systems, as we can't use it there,
    pub not_of: &'static [&'static str],
    /// or one of these libraries,
    pub libraries: &'static [&'static str],
    /// or this file or folder in [`own_folder`], if it is a download.
    pub there: &'static str,
    /// What belongs to it there. A `*` at the end means anything, for those of older versions.
    pub files: &'static [&'static str],
}

/// Where our downloads are
pub fn own_folder() -> PathBuf {
    folders::data().join("byo")
}

/// Where a distribution or whoever runs the computer has put the same for everyone, with the same names in it. Nobody removes
/// anything there but them.
pub fn shared_folders() -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = vec!["/usr/local/lib/byo".into(), "/usr/lib/byo".into()];
    let data = crate::types::data_folders().into_iter().rev();
    let own = own_folder();
    for folder in data.map(|f| f.join("byo")).filter(|f| *f != own) {
        if !all.contains(&folder) {
            all.push(folder);
        }
    }
    all.retain(|f| f.is_dir());
    all
}

/// Our folder, and then those for everyone
pub fn all_folders() -> Vec<PathBuf> {
    let mut all = vec![own_folder()];
    all.extend(shared_folders());
    all
}

/// Where a file or folder of a download is: that of the user, or else the one for everyone. If there is none, it is where that of
/// the user would be.
pub fn place(path: impl AsRef<Path>) -> PathBuf {
    place_in(&all_folders(), path.as_ref())
}

fn place_in(folders: &[PathBuf], path: &Path) -> PathBuf {
    let mut all = folders.iter().map(|f| f.join(path));
    let found = all.find(|p| p.exists());
    found.unwrap_or_else(|| folders.first().map_or_else(PathBuf::new, |f| f.join(path)))
}

pub fn all() -> &'static [Entry] {
    static ALL: LazyLock<Vec<Entry>> = LazyLock::new(|| {
        let read = FILES.iter().filter_map(|(name, text)| {
            let read = read(name, text);
            read.inspect_err(|e| tracing::error!("{name}.toml: {e}"))
                .ok()
        });
        read.flatten().collect()
    });
    &ALL
}

pub fn find(id: &str) -> Option<&'static Entry> {
    all().iter().find(|e| e.id == id)
}

/// One that has to be in the list, for an [`Installer`](super::Installer)
///
/// ```ignore
/// pub static COMPONENT: LazyLock<&Component> = LazyLock::new(|| list::component("podman"));
/// Installer::new(&COMPONENT, APP);
/// ```
pub fn component(id: &str) -> &'static Component {
    match find(id) {
        Some(entry) => &entry.component,
        None => panic!("services/components/list has no {id}"),
    }
}

impl Entry {
    /// Whether it makes sense on this system
    pub fn is_for(&self, system: &str) -> bool {
        self.systems.is_empty() || self.systems.contains(&system)
    }

    pub fn is_there(&self) -> bool {
        all_folders().iter().any(|f| self.is_downloaded(f)) || self.path().is_some()
    }

    /// `folder` is one of [`all_folders`].
    pub fn is_downloaded(&self, folder: &Path) -> bool {
        !self.there.is_empty() && folder.join(self.there).exists()
    }

    /// One of its programs or libraries, wherever that is from, or the font, if the system comes with it
    pub fn path(&self) -> Option<PathBuf> {
        if self.kind == "font" && !self.there.is_empty() {
            return font_of_system(self.there);
        }
        let brew = self.component.packages.iter();
        let brew = brew.filter(|p| p.manager == Manager::Brew);
        let brew = brew.map(|p| p.name).next();
        let programs = self.programs.iter().find_map(|name| {
            match self.not_of.contains(&std::env::consts::OS) {
                true => added_program(name, brew),
                false => program(name),
            }
        });
        programs.or_else(|| self.libraries.iter().find_map(|name| library(name)))
    }
}

/// A font that a system comes with is in `byo` in one of its folders, such as `/usr/share/byo`, as it would be in [`own_folder`].
fn font_of_system(there: &str) -> Option<PathBuf> {
    let folders = folders::shared("XDG_DATA_DIRS", "/usr/local/share:/usr/share");
    let mut paths = folders.into_iter().map(|f| f.join("byo").join(there));
    paths.find(|p| p.exists())
}

/// Where a library is, in the folders that systems and Homebrew have for them
fn library(name: &str) -> Option<PathBuf> {
    let own = format!("/usr/lib/{}-linux-gnu", std::env::consts::ARCH);
    let folders = [
        own.as_str(),
        "/usr/lib",
        "/usr/lib64",
        "/usr/local/lib",
        "/usr/local/lib64",
        "/opt/homebrew/lib",
        "/opt/local/lib",
        "/run/current-system/sw/lib",
    ];
    let paths = folders.into_iter().map(|f| Path::new(f).join(name));
    paths.into_iter().find(|p| p.exists())
}

// -- Reading the files -----------------------------------------------------------

type Read<T> = Result<T, String>;

/// They stay for as long as the program runs, as if they were in its code.
fn leak(text: &str) -> &'static str {
    Box::leak(text.to_owned().into_boxed_str())
}

fn text(table: &Table, name: &str) -> Read<&'static str> {
    match table.get(name) {
        None => Ok(""),
        Some(Value::String(text)) => Ok(leak(text)),
        Some(_) => Err(format!("{name} has to be text")),
    }
}

fn list(table: &Table, name: &str) -> Read<&'static [&'static str]> {
    let all = match table.get(name) {
        None => return Ok(&[]),
        Some(Value::Array(all)) => all.iter().map(Value::as_str).collect::<Option<Vec<_>>>(),
        Some(_) => None,
    };
    let all = all.ok_or_else(|| format!("{name} has to be a list of texts"))?;
    let all: Vec<&'static str> = all.into_iter().map(leak).collect();
    Ok(all.leak())
}

/// Nothing else may be in a table, as it would be a mistake in a name.
fn only(table: &Table, names: &[&str]) -> Read<()> {
    match table.keys().find(|k| !names.contains(&k.as_str())) {
        Some(odd) => Err(format!("{odd} means nothing")),
        None => Ok(()),
    }
}

fn read(name: &str, content: &str) -> Read<Vec<Entry>> {
    let table: Table = content
        .parse()
        .map_err(|e: toml::de::Error| e.to_string())?;
    let Some(Value::Array(several)) = table.get("component") else {
        return Ok(vec![entry(leak(name), &table)?]);
    };
    let mut all = Vec::new();
    for table in several {
        let table = table.as_table().ok_or("component has to be a table")?;
        all.push(entry(text(table, "id")?, table)?);
    }
    Ok(all)
}

fn entry(id: &'static str, table: &Table) -> Read<Entry> {
    only(
        table,
        &[
            "id",
            "name",
            "to",
            "why",
            "from",
            "license",
            "size",
            "kind",
            "used-by",
            "systems",
            "keep",
            "programs",
            "not-of",
            "libraries",
            "there",
            "files",
            "download",
            "packages",
        ],
    )
    .map_err(|e| format!("{id}: {e}"))?;
    if id.is_empty() {
        return Err("one has no id".to_owned());
    }
    let kind = match text(table, "kind")? {
        "" => "program",
        kind if KINDS.iter().any(|(k, _)| *k == kind) => kind,
        kind => return Err(format!("{id}: there is no kind {kind}")),
    };
    let mut of = Entry {
        id,
        component: Component {
            name: text(table, "name")?,
            to: text(table, "to")?,
            why: text(table, "why")?,
            from: text(table, "from")?,
            license: text(table, "license")?,
            size: text(table, "size")?,
            download: None,
            packages: packages(table)?,
        },
        kind,
        used_by: list(table, "used-by")?,
        systems: list(table, "systems")?,
        is_kept: table
            .get("keep")
            .and_then(Value::as_bool)
            .unwrap_or_default(),
        programs: list(table, "programs")?,
        not_of: list(table, "not-of")?,
        libraries: list(table, "libraries")?,
        there: text(table, "there")?,
        files: list(table, "files")?,
    };
    if let Some(Value::Table(download)) = table.get("download") {
        read_download(download, &mut of).map_err(|e| format!("{id}: {e}"))?;
    }
    let mut paths = of.files.iter().map(|f| f.strip_suffix('*').unwrap_or(f));
    if !paths.all(is_plain) || !(of.there.is_empty() || is_plain(of.there)) {
        return Err(format!("{id}: a path in files or there isn't a plain one"));
    }
    Ok(of)
}

/// Whether it is surely in our folder, and not that folder itself
fn is_plain(path: &str) -> bool {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || "/._-".contains(c);
    let is_part = |p: &str| !p.is_empty() && !p.starts_with('.');
    // What is before a `*` can be the start of a name, but there has to be one.
    path.chars().all(is_fine) && path.split('/').all(is_part)
}

/// In this order, the first that is there counts.
fn packages(table: &Table) -> Read<&'static [Package]> {
    let Some(table) = table.get("packages").and_then(Value::as_table) else {
        return Ok(&[]);
    };
    only(table, &Manager::ALL.map(Manager::key))?;
    let mut all = Vec::new();
    for manager in Manager::ALL {
        let package = match table.get(manager.key()) {
            None => continue,
            Some(Value::String(name)) => Package::new(manager, leak(name)),
            Some(Value::Table(more)) => {
                only(more, &["name", "arm", "note"])?;
                let arm = match cfg!(target_arch = "aarch64") {
                    true => text(more, "arm")?,
                    false => "",
                };
                let name = match arm {
                    "" => text(more, "name")?,
                    arm => arm,
                };
                Package {
                    manager,
                    name,
                    note: text(more, "note")?,
                }
            }
            Some(_) => return Err(format!("{} has to be a name", manager.key())),
        };
        // It is an argument of a program that runs as root.
        let is_fine = |c: char| c.is_ascii_alphanumeric() || "+._-".contains(c);
        let is_name = package
            .name
            .starts_with(|c: char| c.is_ascii_alphanumeric());
        if !is_name || !package.name.chars().all(is_fine) {
            return Err(format!("“{}” isn't the name of a package", package.name));
        }
        all.push(package);
    }
    Ok(all.leak())
}

fn read_download(table: &Table, of: &mut Entry) -> Read<()> {
    only(table, &["script", "arguments", "systems", "to", "files"])?;
    let mut systems = Vec::new();
    for both in list(table, "systems")? {
        let both = both.split_once(' ');
        systems.push(both.ok_or("systems are such as “linux x86_64”")?);
    }
    let (script, arguments) = match table.get("files") {
        None => (text(table, "script")?, list(table, "arguments")?),
        Some(Value::Array(files)) => {
            let to = text(table, "to")?;
            let (arguments, bytes) = file_arguments(to, files)?;
            of.there = to;
            of.files = vec![to].leak();
            if of.component.size.is_empty() {
                of.component.size = leak(&formats::bytes(bytes));
            }
            ("files", arguments)
        }
        Some(_) => return Err("files has to be a list".to_owned()),
    };
    let found = SCRIPTS.iter().find(|(name, _)| *name == script);
    let (_, script) = found.ok_or_else(|| format!("there is no script {script}"))?;
    of.component.download = Some(Download {
        script,
        arguments,
        systems: systems.leak(),
    });
    Ok(())
}

/// What `files.sh` gets, and how many bytes that is
fn file_arguments(to: &'static str, files: &[Value]) -> Read<(&'static [&'static str], u64)> {
    let mut all = Vec::new();
    let mut sum = 0;
    for file in files {
        let file = file.as_table().ok_or("a file has to be a table")?;
        only(file, &["url", "sha256", "bytes", "name"])?;
        let [url, sha256, name] = [
            text(file, "url")?,
            text(file, "sha256")?,
            text(file, "name")?,
        ];
        let bytes = file.get("bytes").and_then(Value::as_integer);
        let bytes = bytes.and_then(|b| u64::try_from(b).ok());
        let is_sum = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
        if !is_sum || !url.starts_with("https://") || !is_plain(name) {
            return Err(tr!(
                "“{name}” needs an https URL, a SHA-256 and a name",
                name
            ));
        }
        sum += bytes.ok_or_else(|| format!("“{name}” has no bytes"))?;
        all.extend([sha256, url, name]);
    }
    if !is_plain(to) || files.is_empty() {
        return Err("a download needs files, and a folder in “to”".to_owned());
    }
    let mut arguments = vec![to, leak(&sum.to_string())];
    arguments.extend(all);
    let arguments: &'static [&'static str] = arguments.leak();
    Ok((arguments, sum))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_files_are_fine() {
        let folder = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../services/components/list"
        );
        let mut there: Vec<String> = Path::new(folder)
            .read_dir()
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "toml"))
            .map(|p| p.file_stem().unwrap().to_string_lossy().into_owned())
            .collect();
        there.sort();
        let mut known: Vec<_> = FILES.iter().map(|(name, _)| (*name).to_owned()).collect();
        known.sort();
        assert_eq!(there, known, "FILES has to have all of them");
        for (name, content) in FILES {
            if let Err(e) = read(name, content) {
                panic!("{name}.toml: {e}");
            }
        }
    }

    #[test]
    fn what_is_in_them() {
        for (i, entry) in all().iter().enumerate() {
            let Entry { id, component, .. } = entry;
            assert!(
                all()[..i].iter().all(|e| e.id != *id),
                "{id} is there twice"
            );
            for text in [
                component.name,
                component.to,
                component.from,
                component.license,
            ] {
                assert!(!text.is_empty(), "{id} doesn't say enough");
            }
            assert!(!entry.used_by.is_empty(), "nothing uses {id}");
            let can_be_found = !entry.programs.is_empty()
                || !entry.libraries.is_empty()
                || !entry.there.is_empty();
            assert!(can_be_found, "nobody can say whether {id} is there");
            if component.download.is_some() {
                assert!(!entry.files.is_empty(), "{id} can't be removed");
                assert!(!component.size.is_empty(), "{id} has no size");
            } else {
                assert!(!component.packages.is_empty(), "{id} can't be installed");
            }
        }
        assert_eq!(component("podman").name, "Podman");
        assert!(find("nothing").is_none());
    }

    #[test]
    fn those_of_scripts_fit_them() {
        let (_, ladybird) = SCRIPTS.iter().find(|(n, _)| *n == "ladybird").unwrap();
        let version = ladybird.lines().find_map(|l| l.strip_prefix("version="));
        let folder = format!("ladybird-{}", version.unwrap());
        assert_eq!(find("ladybird").unwrap().there, folder);
        let (_, sherpa) = SCRIPTS.iter().find(|(n, _)| *n == "sherpa-onnx").unwrap();
        let version = sherpa.lines().find_map(|l| l.strip_prefix("version="));
        let folder = format!("sherpa-onnx/{}", version.unwrap());
        assert_eq!(find("sherpa-onnx").unwrap().there, folder);
        for entry in all().iter().filter(|e| e.id.starts_with("spelling-")) {
            let arguments = entry.component.download.as_ref().unwrap().arguments;
            let id = &entry.id["spelling-".len()..];
            assert_eq!(arguments[0].replace('_', "-"), id);
            arguments[1].parse::<u64>().unwrap();
            let files: Vec<_> = arguments[2..].chunks(2).collect();
            assert!(files.len() > 2, "{id} has no license");
            for file in &files {
                let [sum, path] = file else {
                    panic!("{id} lacks a path");
                };
                assert!(sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()));
                assert!(is_plain(path), "{path}");
            }
            assert!(files[0][1].ends_with(".aff") && files[1][1].ends_with(".dic"));
        }
    }

    #[test]
    fn dictionaries_to_look_words_up_in() {
        let is_one = |e: &&Entry| e.there.starts_with("lexicon/");
        let mut count = 0;
        for entry in all().iter().filter(is_one) {
            count += 1;
            let arguments = entry.component.download.as_ref().unwrap().arguments;
            // `byo-dictionary` and the app know it by the name of its folder.
            assert_eq!(entry.there, format!("lexicon/{}", entry.id));
            assert_eq!(arguments[0], entry.id);
            arguments[1].parse::<u64>().unwrap();
            assert!(["files", "zip", "tar"].contains(&arguments[2]));
            // They are written into a file as they are.
            assert!(!arguments.iter().any(|a| a.contains(['"', '\\', '\n'])));
            let files = &arguments[8..];
            assert!(!files.is_empty() && files.len().is_multiple_of(2));
            for file in files.chunks(2) {
                assert_eq!(file[0].len(), 64, "{}", entry.id);
                assert!(file[1].starts_with("https://"), "{}", entry.id);
            }
        }
        assert!(count > 40);
    }

    const VOICE: &str = r#"
        name = "Amy"
        to = "speak"
        from = "example.org"
        license = "MIT"
        kind = "voice"
        used-by = ["Speech"]
        [download]
        to = "voices/amy"
        files = [
            { url = "https://example.org/a", sha256 = "SUM", bytes = 1200000, name = "amy.onnx" },
            { url = "https://example.org/b", sha256 = "SUM", bytes = 100000, name = "LICENSE" },
        ]
    "#;

    fn voice() -> String {
        VOICE.replace("SUM", &"a1".repeat(32))
    }

    #[test]
    fn plain_files() {
        let read_one = |text: &str| read("amy", text).map(|mut all| all.remove(0));
        let amy = read_one(&voice()).unwrap();
        assert_eq!(
            (amy.id, amy.kind, amy.there),
            ("amy", "voice", "voices/amy")
        );
        assert_eq!(
            (amy.files, amy.component.size),
            (&["voices/amy"][..], "1.3 MB")
        );
        let download = amy.component.download.unwrap();
        assert_eq!(download.arguments[..2], ["voices/amy", "1300000"]);
        assert_eq!(
            download.arguments[3..5],
            ["https://example.org/a", "amy.onnx"]
        );
        assert!(download.script.contains("files.sh"));
        for (from, to) in [
            ("https://example.org/a", "http://example.org/a"),
            ("a1a1", "a1"),
            ("voices/amy", "../amy"),
            ("voices/amy", "/amy"),
            ("amy.onnx", "a b"),
            ("kind", "kinds"),
            ("\"voice\"", "\"noise\""),
        ] {
            assert!(read_one(&voice().replacen(from, to, 1)).is_err(), "{to}");
        }
    }

    #[test]
    fn packages_are_only_names() {
        let packages = |text: &str| {
            let table: Table = format!("[packages]\n{text}").parse().unwrap();
            super::packages(&table).map(|all| all.iter().map(|p| p.name).collect::<Vec<_>>())
        };
        // The order is ours, not that in the file.
        assert_eq!(
            packages("brew = 'b'\napt = 'a-1.0'").unwrap(),
            ["a-1.0", "b"]
        );
        let arm = packages("apt = { name = 'x86', arm = 'arm' }").unwrap();
        assert_eq!(
            arm,
            [if cfg!(target_arch = "aarch64") {
                "arm"
            } else {
                "x86"
            }]
        );
        for bad in [
            "apt = '--yes'",
            "apt = 'a b'",
            "apt = ''",
            "yum = 'a'",
            "apt = 1",
        ] {
            assert!(packages(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn what_can_be_in_a_path() {
        assert!(is_plain("ladybird-") && !is_plain("") && !is_plain("a//b") && !is_plain(".."));
    }
}
