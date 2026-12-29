//! Which apps are installed here, how to start them, and which one opens a file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::encode;

type Entry = BTreeMap<String, String>;

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub comment: String,
    /// The name of its icon
    pub icon: String,
    /// It speaks our protocol.
    pub is_native: bool,
    /// It can be shown on another computer.
    pub is_possible: bool,
    needs_terminal: bool,
    pub is_hidden: bool,
    types: Vec<String>,
    command: String,
    folder: String,
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| "/".into(), PathBuf::from)
}

/// Where data of programs is, the most important first
pub fn data_folders() -> Vec<PathBuf> {
    let own = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let own = own.filter(|p| p.is_absolute());
    let own = own.unwrap_or_else(|| home().join(".local/share"));
    let all = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let all = match all.is_empty() {
        true => "/usr/local/share:/usr/share".to_owned(),
        false => all,
    };
    let all = std::env::split_paths(&all).filter(|p| p.is_absolute());
    let mut folders = vec![own];
    for folder in all.chain([home().join(".local/share/flatpak/exports/share")]) {
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders
}

/// The groups of a file such as `*.desktop` or `mimeapps.list`
fn groups(content: &str) -> BTreeMap<String, Entry> {
    let mut groups: BTreeMap<String, Entry> = BTreeMap::new();
    let mut current = String::new();
    for line in content.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            name.clone_into(&mut current);
        } else if let Some((key, value)) = line.split_once('=')
            && !line.starts_with('#')
        {
            let group = groups.entry(current.clone()).or_default();
            let entry = group.entry(key.trim().to_owned());
            entry.or_insert_with(|| value.trim().to_owned());
        }
    }
    groups
}

fn list(value: &str) -> impl Iterator<Item = &str> {
    value.split(';').map(str::trim).filter(|v| !v.is_empty())
}

/// `\s` and so on in a value
fn unescape(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        let next = if c == '\\' { chars.next() } else { None };
        match (c, next) {
            ('\\', Some('s')) => out.push(' '),
            ('\\', Some('n')) => out.push('\n'),
            ('\\', Some('t')) => out.push('\t'),
            ('\\', Some('\\')) => out.push('\\'),
            ('\\', Some(other)) => out.extend(['\\', other]),
            (c, _) => out.push(c),
        }
    }
    out
}

/// The words of a command, which can be in quotes
fn words(command: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match (c, quote) {
            (c, Some(q)) if c == q => quote = None,
            ('\\', None | Some('"')) => word.get_or_insert_default().push(chars.next()?),
            (c, Some(_)) => word.get_or_insert_default().push(c),
            ('"' | '\'', None) => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (c, None) if c.is_whitespace() => words.extend(word.take()),
            (c, None) => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    (quote.is_none() && !words.is_empty()).then_some(words)
}

impl App {
    fn parse(id: &str, content: &str, languages: &[String]) -> Option<Self> {
        let mut groups = groups(content);
        let entry = groups.remove("Desktop Entry")?;
        let get = |key: &str| entry.get(key).map(|v| unescape(v)).unwrap_or_default();
        let local = |key: &str| {
            let mut found = languages.iter().map(|l| get(&format!("{key}[{l}]")));
            found.find(|v| !v.is_empty()).unwrap_or_else(|| get(key))
        };
        let is = |key: &str| get(key) == "true";
        if get("Type") != "Application" || is("Hidden") || get("Exec").is_empty() {
            return None;
        }
        Some(Self {
            id: id.to_owned(),
            name: local("Name"),
            comment: local("Comment"),
            icon: get("Icon"),
            is_native: is("X-BYO-Protocol"),
            is_possible: is("X-BYO-Protocol"),
            needs_terminal: is("Terminal"),
            is_hidden: is("NoDisplay"),
            types: list(&get("MimeType")).map(str::to_owned).collect(),
            command: get("Exec"),
            folder: get("Path"),
        })
    }

    /// How to start it, with files to open
    fn words(&self, items: &[String]) -> Option<Vec<String>> {
        let mut all = Vec::new();
        for word in words(&self.command)? {
            match &*word {
                "%F" | "%U" => all.extend(items.iter().cloned()),
                "%f" | "%u" => all.extend(items.first().cloned()),
                // Icons, and what has been given up
                "%i" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" | "%k" => {}
                word => all.push(word.replace("%c", &self.name).replace("%%", "%")),
            }
        }
        (!all.is_empty()).then_some(all)
    }

    pub fn command(&self, items: &[String]) -> Option<Command> {
        let words = self.words(items)?;
        let mut command = Command::new(&words[0]);
        command.args(&words[1..]).current_dir(home());
        if Path::new(&self.folder).is_dir() {
            command.current_dir(&self.folder);
        }
        Some(command)
    }

    /// As it is told to the other computer
    pub fn line(&self, icon: Option<&Path>) -> String {
        let icon = icon.map(|i| i.to_string_lossy()).unwrap_or_default();
        let fields = [&*self.id, &self.name, &self.comment, &self.icon, &icon];
        let fields = fields.map(encode).join("\t");
        format!("app\t{fields}")
    }
}

/// Languages from the most to the least specific, such as `pt_BR` and `pt`
fn languages() -> Vec<String> {
    let names = ["LC_ALL", "LC_MESSAGES", "LANG"];
    let mut all = names.iter().filter_map(|n| std::env::var(n).ok());
    let first = all.find(|v| !v.is_empty()).unwrap_or_default();
    let first = first.split(['.', '@']).next().unwrap_or_default();
    let mut languages = vec![first.to_owned()];
    languages.extend(first.split_once('_').map(|(start, _)| start.to_owned()));
    languages.retain(|l| !matches!(&**l, "" | "C" | "POSIX"));
    languages
}

/// Whether there is such a program in one of the folders for them
pub fn has_program(name: &str) -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|folder| folder.join(name).is_file())
}

/// Apps for Wayland and X11 can be shown, too, if there is what they need.
pub fn allow_others(apps: &mut [App]) {
    for app in apps {
        app.is_possible |= !app.needs_terminal;
    }
}

/// All apps in these folders. If two have the same name, the first one counts.
pub fn find(folders: &[PathBuf]) -> Vec<App> {
    let languages = languages();
    let mut found: BTreeMap<String, Option<App>> = BTreeMap::new();
    for folder in folders {
        let files = std::fs::read_dir(folder.join("applications"));
        for file in files.into_iter().flatten().flatten() {
            let path = file.path();
            let name = file.file_name();
            let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".desktop")) else {
                continue;
            };
            if found.contains_key(id) {
                continue;
            }
            let content = std::fs::read(&path).unwrap_or_default();
            let app = App::parse(id, &String::from_utf8_lossy(&content), &languages);
            found.insert(id.to_owned(), app);
        }
    }
    let mut all: Vec<App> = found.into_values().flatten().collect();
    all.sort_by_key(|a| (a.name.to_lowercase(), a.id.clone()));
    all
}

/// The file of an icon, large enough to be looked at
pub fn icon_file(name: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    if name.starts_with('/') {
        return Some(PathBuf::from(name)).filter(|p| p.is_file());
    }
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let sizes = [
        "256x256", "128x128", "scalable", "512x512", "96x96", "64x64", "48x48",
    ];
    let of = |folder: &PathBuf| {
        let themed = sizes.iter().flat_map(|size| {
            let theme = folder.join("icons/hicolor").join(size).join("apps");
            [
                theme.join(format!("{name}.png")),
                theme.join(format!("{name}.svg")),
            ]
        });
        let plain = ["png", "svg"].map(|end| folder.join(format!("pixmaps/{name}.{end}")));
        themed.chain(plain).find(|p| p.is_file())
    };
    folders.iter().find_map(of)
}

/// The type of a file by its name, from the shared MIME database
fn type_of(path: &Path, folders: &[PathBuf]) -> Option<String> {
    if path.is_dir() {
        return Some("inode/directory".into());
    }
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    let mut best: Option<(usize, String)> = None;
    for folder in folders {
        let globs = std::fs::read_to_string(folder.join("mime/globs2")).unwrap_or_default();
        for line in globs.lines().filter(|l| !l.starts_with('#')) {
            let mut fields = line.split(':');
            let (Some(_), Some(kind), Some(glob)) = (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let glob = glob.to_lowercase();
            let fits = match glob.strip_prefix('*') {
                Some(end) => !end.contains(['*', '[', '?']) && name.ends_with(end),
                None => glob == name,
            };
            // `*.tar.gz` says more than `*.gz`.
            if fits && best.as_ref().is_none_or(|(length, _)| glob.len() > *length) {
                best = Some((glob.len(), kind.to_owned()));
            }
        }
    }
    best.map(|(_, kind)| kind)
}

/// The apps that people have chosen for a type, the first one first
fn chosen(kind: &str, folders: &[PathBuf]) -> Vec<String> {
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let config = config.unwrap_or_else(|| home().join(".config"));
    let apps = folders.iter().map(|f| f.join("applications"));
    let mut all = Vec::new();
    for folder in std::iter::once(config).chain(apps) {
        let content = std::fs::read_to_string(folder.join("mimeapps.list")).unwrap_or_default();
        let groups = groups(&content);
        for group in ["Default Applications", "Added Associations"] {
            let found = groups.get(group).and_then(|g| g.get(kind));
            let found = found.map(|v| list(v).map(str::to_owned).collect::<Vec<_>>());
            all.extend(found.into_iter().flatten());
        }
    }
    all
}

/// The app that opens a file, of those that can be shown on another computer
pub fn opener<'a>(path: &Path, apps: &'a [App], folders: &[PathBuf]) -> Option<&'a App> {
    let kind = type_of(path, folders)?;
    let native = || apps.iter().filter(|a| a.is_native);
    let possible = || apps.iter().filter(|a| a.is_possible);
    let chosen = chosen(&kind, folders).into_iter().find_map(|name| {
        let id = name.strip_suffix(".desktop").unwrap_or(&name).to_owned();
        possible().find(|a| a.id == id)
    });
    // All that is text can be opened as such.
    let group = kind.split_once('/').map_or("", |(group, _)| group);
    let general = if group == "text" { "text/plain" } else { "" };
    let takes = |wanted: &str| native().find(|a| a.types.iter().any(|t| t == wanted));
    let other = || possible().find(|a| !a.is_hidden && a.types.contains(&kind));
    chosen
        .or_else(|| takes(&kind))
        .or_else(|| takes(general))
        .or_else(other)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("byo-helper-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            Self(path)
        }

        fn write(&self, path: &str, content: &str) {
            let path = self.0.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const NOTES: &str = "[Desktop Entry]\nType=Application\nName=Notes\nName[de]=Notizen\n\
        Exec=byo-notes --title \"a \\\\\"b\\\\\"\" %F\nIcon=org.byo.Notes\nMimeType=text/plain;text/markdown;\n\
        X-BYO-Protocol=true\n[Desktop Action new]\nName=New\nExec=x\n";

    #[test]
    fn entries() {
        let app = App::parse("byo-notes", NOTES, &["de".into()]).unwrap();
        assert_eq!((&*app.name, app.is_native), ("Notizen", true));
        let words = app.words(&["/a b".into(), "/c".into()]).unwrap();
        assert_eq!(words, ["byo-notes", "--title", "a \"b\"", "/a b", "/c"]);
        assert_eq!(
            app.line(Some(Path::new("/x/i.png"))),
            "app\tbyo-notes\tNotizen\t\torg.byo.Notes\t/x/i.png"
        );
        let hidden = NOTES.replace("[Desktop Action new]", "Hidden=true");
        assert_eq!(App::parse("a", &hidden, &[]), None);
        assert_eq!(words_of("a 'b c' \"\" d\\ e"), ["a", "b c", "", "d e"]);
        assert_eq!(super::words("a 'b"), None);
    }

    fn words_of(command: &str) -> Vec<String> {
        words(command).unwrap()
    }

    #[test]
    fn apps_in_folders() {
        let (own, all) = (Folder::new("own"), Folder::new("all"));
        own.write("applications/a.desktop", &NOTES.replace("Notes", "Zebra"));
        all.write("applications/a.desktop", NOTES);
        all.write("applications/b.desktop", NOTES);
        all.write("applications/c.txt", NOTES);
        all.write("icons/hicolor/48x48/apps/org.byo.Notes.png", "");
        all.write("mime/globs2", "50:text/markdown:*.md\n50:application/gzip:*.gz\n50:application/x-compressed-tar:*.tar.gz\n50:text/x-rust:*.rs\n");
        all.write(
            "applications/mimeapps.list",
            "[Default Applications]\ntext/markdown=c.desktop;b.desktop;\n",
        );
        let folders = [own.0.clone(), all.0.clone()];
        let mut apps = find(&folders);
        let ids: Vec<_> = apps.iter().map(|a| &*a.id).collect();
        assert_eq!(ids, ["b", "a"]);
        let icon = icon_file("org.byo.Notes", &folders).unwrap();
        assert!(icon.ends_with("48x48/apps/org.byo.Notes.png"));
        assert_eq!(icon_file("../x", &folders), None);
        let kind = |name: &str| type_of(Path::new(name), &folders);
        assert_eq!(kind("/x/a.tar.gz").unwrap(), "application/x-compressed-tar");
        assert_eq!(kind("/x/A.MD").unwrap(), "text/markdown");
        assert_eq!(kind("/x/a"), None);
        let opens = |name: &str| opener(Path::new(name), &apps, &folders).map(|a| &*a.id);
        assert_eq!(opens("/x/a.md"), Some("b"));
        assert_eq!(opens("/x/a.rs"), Some("b"));
        assert_eq!(opens("/x/a.gz"), None);
        // Others only count if they can be shown, and don't need a terminal.
        apps[0].is_native = false;
        apps[0].is_possible = false;
        apps[1].needs_terminal = true;
        allow_others(&mut apps);
        assert_eq!((apps[0].is_possible, apps[1].is_possible), (true, true));
        apps[1].is_possible = false;
        allow_others(&mut apps);
        assert!(!apps[1].is_possible);
    }
}
