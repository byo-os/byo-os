//! Which icons there are, for `?icons` and `?icon`.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use byo::Prop;
use byo_kit::files::Identity;
use byo_kit::icons;
use byo_kit::links;
use byo_kit::out::val;
use byo_kit::types;

/// Folders of themes that have something else
const OTHERS: [&str; 2] = ["cursors", "cursors_scalable"];

/// How many names for the same picture are told
const MOST_SAME: usize = 100;

/// The size that files are looked for in, if nobody has said one
const SIZE: u32 = 64;

/// What is known about a name
#[derive(Debug, Default, PartialEq)]
struct Entry {
    /// What it is for, such as `actions`
    groups: BTreeSet<String>,
    /// Where it is, as places in the list of themes
    themes: Vec<usize>,
}

/// All names of a set
#[derive(Debug, Default)]
pub struct List {
    entries: BTreeMap<String, Entry>,
    /// Those that have some of them, in the order that they are looked in
    pub themes: Vec<String>,
}

/// The name of an icon, by that of its file. Those with spaces can't be asked for.
fn name_of(file: &str) -> Option<&str> {
    let name = file.strip_suffix(".png").or(file.strip_suffix(".svg"))?;
    let is_bad = |c: char| c.is_whitespace() || c.is_control() || c == ':';
    (!name.is_empty() && !name.starts_with('.') && !name.contains(is_bad)).then_some(name)
}

/// The names of the icons that are in a folder
fn names_in(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files = entries.filter_map(|e| e.file_name().into_string().ok());
    let files = files.chain(links::names(folder).into_iter().map(|(name, _)| name));
    files
        .filter_map(|f| name_of(&f).map(str::to_owned))
        .collect()
}

impl List {
    /// `None` if there is no such set. Only the daemon knows about `apps`.
    pub fn of(set: &str, apps: Vec<String>) -> Option<Self> {
        let mut list = Self::default();
        match set {
            "sf" => {
                for theme in icons::themes_of_symbols() {
                    let folders = icons::symbols(&theme);
                    list.add(theme, folders.iter().map(|(f, _)| (f.as_path(), None)));
                }
            }
            "md" | "fluent" => {
                for theme in icons::themes_of_symbols() {
                    list.add_library(set, theme);
                }
            }
            "fd" => {
                for theme in icons::themes() {
                    list.add_theme(theme, |_| true);
                }
            }
            "mime" => return Some(Self::of_kinds()),
            "app" => list.entries = apps.into_iter().map(|a| (a, Entry::default())).collect(),
            _ => return None,
        }
        Some(list)
    }

    fn add_theme(&mut self, theme: String, is_right: impl Fn(&Path) -> bool) {
        let folders = icons::theme(&theme);
        let folders = folders.iter().map(|(folder, _)| folder.as_path());
        let folders = folders.filter(|f| is_right(f)).filter_map(|folder| {
            let context = icons::context_of(folder)?;
            (!OTHERS.contains(&&*context)).then_some((folder, Some(context)))
        });
        self.add(theme, folders);
    }

    /// The names of another library that a theme has something for: what means the same, or what only that has
    fn add_library(&mut self, set: &str, theme: String) {
        let folders = icons::symbols(&theme);
        let ours: HashSet<String> = folders.iter().flat_map(|(f, _)| names_in(f)).collect();
        let is_there = |name: &String| {
            let name = name.strip_prefix("sf:");
            name.is_some_and(|n| ours.contains(n))
        };
        let same = byo_symbols::names(set).filter(|(_, others)| others.iter().any(is_there));
        let mut names: HashSet<String> = same.map(|(name, _)| name.to_owned()).collect();
        // Any name says where the others are.
        let own = byo_symbols::file(&format!("{set}:x"));
        let own = own.as_deref().and_then(|f| Path::new(f).parent());
        for (folder, _) in &folders {
            names.extend(own.into_iter().flat_map(|own| names_in(&folder.join(own))));
        }
        if names.is_empty() {
            return;
        }
        let at = self.themes.len();
        for name in names {
            self.entries.entry(name).or_default().themes.push(at);
        }
        self.themes.push(theme);
    }

    /// What is in the folders of a theme, each with what it is for
    fn add<'a>(
        &mut self,
        theme: String,
        folders: impl Iterator<Item = (&'a Path, Option<String>)>,
    ) {
        let at = self.themes.len();
        let mut is_there = false;
        for (folder, group) in folders {
            for name in names_in(folder) {
                is_there = true;
                let entry = self.entries.entry(name).or_default();
                if entry.themes.last() != Some(&at) {
                    entry.themes.push(at);
                }
                if let Some(group) = group.as_ref().filter(|g| !entry.groups.contains(*g)) {
                    entry.groups.insert(group.clone());
                }
            }
        }
        if is_there {
            self.themes.push(theme);
        }
    }

    /// Kinds of files, and folders with a meaning
    fn of_kinds() -> Self {
        let mut files = Self::default();
        for theme in icons::themes_for_files() {
            files.add_theme(theme, icons::is_for_files);
        }
        let mut entries = BTreeMap::new();
        for kind in types::all().into_iter().chain([types::FOLDER]) {
            let names = types::icons_of(kind);
            let found = names.iter().filter_map(|n| files.entries.get(n));
            let themes: BTreeSet<_> = found.flat_map(|e| e.themes.iter().copied()).collect();
            let group = kind.split('/').next().unwrap_or(kind).to_owned();
            let entry = Entry {
                groups: [group].into(),
                themes: themes.into_iter().collect(),
            };
            entries.insert(kind.to_owned(), entry);
        }
        for (name, entry) in files.entries {
            if let Some(kind) = types::folder_with(&name)
                && entry.groups.contains("places")
            {
                entries.insert(kind, entry);
            }
        }
        Self {
            entries,
            themes: files.themes,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// One for each icon: its name, what it is for and which themes have it, with tabs between
    pub fn lines(&self) -> String {
        let line = |(name, entry): (&String, &Entry)| {
            let groups: Vec<&str> = entry.groups.iter().map(String::as_str).collect();
            let themes: Vec<String> = entry.themes.iter().map(usize::to_string).collect();
            format!("{name}\t{}\t{}", groups.join(" "), themes.join(" "))
        };
        self.entries.iter().map(line).collect::<Vec<_>>().join("\n")
    }
}

/// The names of other symbols that are the same picture
fn same_as(file: &Path) -> Vec<String> {
    // Those are links.
    let (Some(folder), Ok(own)) = (file.parent(), Identity::of(file)) else {
        return Vec::new();
    };
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let paths = entries.map(|e| e.path());
    let paths = paths.chain(
        links::names(folder)
            .into_iter()
            .map(|(n, _)| folder.join(n)),
    );
    let is_it = |path: &Path| {
        let real = links::file(path).and_then(|p| Identity::of(&p).ok());
        real.is_some_and(|other| own.is(&other))
    };
    let others = paths.filter(|p| p != file && is_it(p));
    let names = others.filter_map(|p| Some(name_of(p.file_name()?.to_str()?)?.to_owned()));
    let mut names: Vec<_> = names.collect();
    names.sort();
    names.truncate(MOST_SAME);
    names
}

/// The answer to `?icon`: where the first of the names that there is comes from
pub fn about(name: &str) -> Vec<Prop> {
    let mut names = name.split_whitespace();
    let Some((name, file)) = names.find_map(|n| Some((n, icons::file_of(n, SIZE)?))) else {
        return vec![val("error", "no-such-icon")];
    };
    let mut answer = vec![val("name", name), val("file", file.to_string_lossy())];
    let found = file.file_name().and_then(|f| name_of(f.to_str()?));
    let Some(found) = found else {
        return answer;
    };
    answer.push(val("found", found));
    let is_symbol = byo_symbols::is_symbol(name);
    let themes = match is_symbol {
        true => icons::themes_of_symbols(),
        false => icons::themes(),
    };
    // Symbols that only one library has are in a folder of their own.
    let own = byo_symbols::file(name);
    let library = own
        .as_deref()
        .and_then(|f| f.rsplit_once('/'))
        .map(|(l, _)| l);
    let library = library.filter(|l| file.parent().is_some_and(|f| f.ends_with(l)));
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    for theme in &themes {
        let folders = match is_symbol {
            true => icons::symbols(theme),
            false => icons::theme(theme).as_ref().clone(),
        };
        if folders.iter().any(|(f, _)| file.starts_with(f)) {
            answer.push(val("theme", theme.as_str()));
        }
        for (folder, size) in folders {
            let folder = library.map_or(folder.clone(), |l| folder.join(l));
            let paths = ["png", "svg"].map(|end| folder.join(format!("{found}.{end}")));
            for path in paths.iter().filter_map(|p| links::file(p)) {
                if seen.insert(path.clone()) {
                    files.push(format!("{size} {theme}\t{}", path.display()));
                }
            }
        }
    }
    answer.push(val("files", files.join("\n")));
    if is_symbol {
        answer.push(val("same", same_as(&file).join(" ")));
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Files in a folder that is removed in the end
    struct Folder(std::path::PathBuf);

    impl Folder {
        fn new(name: &str, files: &[&str]) -> Self {
            let folder =
                std::env::temp_dir().join(format!("byo-icons-{name}-{}", std::process::id()));
            for file in files {
                let path = folder.join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, "").unwrap();
            }
            Self(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn names() {
        assert_eq!(name_of("a-b.png"), Some("a-b"));
        assert_eq!(name_of("a.b.fill.png"), Some("a.b.fill"));
        for bad in ["a b.png", "a.icon", ".png", "a\tb.svg", "a:b.svg"] {
            assert_eq!(name_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn lists() {
        let files = ["a/x.png", "a/y.svg", "a/index.theme", "b/x.svg", "c/x.png"];
        let folder = Folder::new("lists", &files);
        let [a, b, c, none] = ["a", "b", "c", "none"].map(|f| folder.0.join(f));
        let mut list = List::default();
        let group = |name: &str| Some(name.to_owned());
        let first = [
            (a.as_path(), group("actions")),
            (b.as_path(), group("apps")),
        ];
        list.add("One".into(), first.into_iter());
        list.add("Empty".into(), [(none.as_path(), None)].into_iter());
        list.add("Two".into(), [(c.as_path(), None)].into_iter());
        assert_eq!(list.themes, ["One", "Two"]);
        assert_eq!(list.lines(), "x\tactions apps\t0 1\ny\tactions\t0");
    }

    #[test]
    fn kinds_of_files_are_there_without_any_theme() {
        let list = List::of("mime", Vec::new()).unwrap();
        let lines = list.lines();
        assert!(lines.contains("image/png\timage\t"), "{lines}");
        assert!(lines.contains("inode/directory\tinode\t"));
        assert!(List::of("what", Vec::new()).is_none());
        let apps = List::of("app", vec!["gimp".into()]).unwrap();
        assert_eq!(apps.lines(), "gimp\t\t");
    }

    #[test]
    fn links_are_the_same_picture() {
        let folder = Folder::new("links", &["arrow.png", "other.png"]);
        let arrow = folder.0.join("arrow.png");
        std::os::unix::fs::symlink("arrow.png", folder.0.join("arrow.fill.png")).unwrap();
        assert_eq!(same_as(&arrow), ["arrow.fill"]);
        assert_eq!(same_as(&folder.0.join("arrow.fill.png")), ["arrow"]);
        assert!(same_as(&folder.0.join("none.png")).is_empty());
    }
}
