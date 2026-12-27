//! Makes the list of what we ship from what cargo knows, the files in each package, and `also.toml`.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::cargo::{Metadata, Package};
use crate::data::{Group, Item, Program, Project, Shipped, VERSION};
use crate::{holders, spdx, texts};

/// What cargo doesn't know about, in the folder with all of our code
pub const BY_HAND: &str = "apps/licenses/also.toml";

/// The longest text that is read
const MOST: u64 = 2 << 20;

/// How deep in a package files are looked for
const DEEPEST: usize = 4;

/// Folders whose files don't get into programs
const NOT_BUILT: &[&str] = &[
    "tests", "test", "testdata", "benches", "bench", "examples", "docs", "doc", "scripts",
    "assets", "fuzz", "target", "ci",
];

/// What starts with this is in the documentation that comes with the compiler.
const RUST: &str = "$RUST/";

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ByHand {
    #[serde(default)]
    project: Project,
    #[serde(default)]
    entry: Vec<Entry>,
    #[serde(default, rename = "crate")]
    crates: Vec<Change>,
}

/// Something that isn't a package of cargo
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    license: String,
    group: Group,
    /// Our programs that have it in them or use it. `*` is all of them.
    #[serde(default, rename = "in")]
    programs: Vec<String>,
    #[serde(default)]
    authors: Vec<String>,
    #[serde(default)]
    homepage: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    note: String,
    /// Files in the folder with our code. If one is missing, such as because nobody has downloaded it, the entry is left out.
    #[serde(default)]
    texts: Vec<String>,
    /// Another file that has to be there
    needs: Option<String>,
    #[serde(default)]
    downloads: Vec<String>,
}

/// What a package of cargo says wrongly or not at all
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    name: String,
    license: Option<String>,
    #[serde(default)]
    note: String,
    /// Folders in it that nothing of ours has in it
    #[serde(default)]
    skip: Vec<String>,
}

impl ByHand {
    pub fn parse(text: &str) -> io::Result<Self> {
        toml::from_str(text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
    }
}

/// Texts that are kept only once
#[derive(Default)]
struct Texts {
    all: Vec<String>,
    places: HashMap<u64, usize>,
}

impl Texts {
    fn add(&mut self, text: &str) -> usize {
        *self.places.entry(texts::hash(text)).or_insert_with(|| {
            self.all.push(texts::tidy(text));
            self.all.len() - 1
        })
    }

    /// Add one to an item, unless it has it already.
    fn give(&mut self, item: &mut Item, label: String, file: &str, text: &str) {
        let place = self.add(text);
        if item.texts.iter().any(|(_, p)| *p == place) {
            return;
        }
        let is_taken = item.texts.iter().any(|(l, _)| *l == label);
        let label = if is_taken {
            format!("{label} ({file})")
        } else {
            label
        };
        item.texts.push((label, place));
    }

    /// The usual text for each license of an item that came without any
    fn give_usual(&mut self, item: &mut Item) {
        let ids = spdx::parse(&item.license).map_or_else(Vec::new, |e| e.ids());
        for name in ids.iter().flat_map(|id| texts::standard_names(id)) {
            let text = texts::standard(name).unwrap_or_default();
            self.give(item, format!("{name} (standard text)"), name, text);
        }
    }
}

fn read(path: &Path) -> io::Result<String> {
    if std::fs::metadata(path)?.len() > MOST {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the file is too large",
        ));
    }
    Ok(String::from_utf8_lossy(&std::fs::read(path)?).into_owned())
}

/// Files with licenses in a folder and those in it, as paths from there. Those further outside come first.
fn license_files(folder: &Path, skip: &[String]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut open = vec![(PathBuf::new(), 0)];
    while let Some((inside, depth)) = open.pop() {
        let Ok(entries) = std::fs::read_dir(folder.join(&inside)) else {
            continue;
        };
        // One with all licenses that anything in the package has, as reuse.software wants it
        let is_for_licenses = inside.ends_with("LICENSES");
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = inside.join(&name);
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                let is_skipped = name.starts_with('.')
                    || NOT_BUILT.contains(&&*name)
                    || skip.iter().any(|s| Path::new(s) == path);
                if depth < DEEPEST && !is_skipped {
                    open.push((path, depth + 1));
                }
            } else if kind.is_file() && (is_for_licenses || texts::is_license_file(&name)) {
                found.push(path);
            }
        }
    }
    found.sort_by_key(|p| (p.components().count(), p.clone()));
    found
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn item_of(package: &Package, change: Option<&Change>, all: &mut Texts) -> Item {
    let folder = package.manifest_path.parent().unwrap_or(Path::new(""));
    let text = |t: &Option<String>| one_line(t.as_deref().unwrap_or_default());
    let license = change.and_then(|c| c.license.clone());
    let license = license.or_else(|| package.license.clone());
    let link = package.homepage.as_ref().or(package.repository.as_ref());
    let mut item = Item {
        name: package.name.clone(),
        version: package.version.clone(),
        license: spdx::written(&license.unwrap_or_default()),
        authors: package
            .authors
            .iter()
            .flat_map(|a| holders::clean(a))
            .collect(),
        homepage: link.cloned().unwrap_or_default(),
        summary: text(&package.description),
        note: change.map(|c| c.note.clone()).unwrap_or_default(),
        ..Item::default()
    };
    let mut files = license_files(folder, change.map_or(&[][..], |c| &c.skip[..]));
    files.extend(package.license_file.iter().cloned());
    let mut has_license = false;
    for file in files {
        let Ok(text) = read(&folder.join(&file)) else {
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let label = texts::label(&name, &text);
        let inside = file.parent().filter(|p| !p.as_os_str().is_empty());
        let label = match inside {
            Some(inside) if file.is_relative() => format!("{label} ({})", inside.display()),
            _ => label,
        };
        let is_note = ["notice", "copyright"]
            .iter()
            .any(|s| name.to_lowercase().starts_with(s));
        has_license |= inside.is_none_or(|_| file.is_absolute()) && !is_note;
        all.give(&mut item, label, &file.to_string_lossy(), &text);
    }
    if !has_license {
        all.give_usual(&mut item);
    }
    item
}

/// What a program is called, and its `app-id`, from the file that launchers read
fn name_of(package: &Package) -> (String, String) {
    let folder = package.manifest_path.parent().unwrap_or(Path::new(""));
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let is_it = |p: &PathBuf| p.extension().is_some_and(|e| e == "desktop");
    let file = entries.map(|e| e.path()).find(is_it);
    let text = file.and_then(|f| read(&f).ok()).unwrap_or_default();
    // What follows is about its actions.
    let main = text.split("\n[").next().unwrap_or_default();
    let field = |name: &str| {
        let found = main
            .lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix('='));
        found.map(|v| v.trim().to_owned())
    };
    let label = field("Name").unwrap_or_else(|| {
        let name = package.name.strip_prefix("byo-").unwrap_or(&package.name);
        let name = name.replace('-', " ");
        let mut chars = name.chars();
        let first = chars.next().map(|c| c.to_uppercase().to_string());
        first.unwrap_or_default() + chars.as_str()
    });
    (label, field("StartupWMClass").unwrap_or_default())
}

/// `root` is the folder with our code, and `rust` that with the documentation of the compiler. Also returns what is
/// missing.
pub fn collect(
    root: &Path,
    metadata: &Metadata,
    by_hand: &ByHand,
    rust: Option<&Path>,
) -> (Shipped, Vec<String>) {
    let mut all = Texts::default();
    let mut missing = Vec::new();
    let mut items = Vec::new();
    let mut places = HashMap::new();
    let mut programs = Vec::new();
    for (at, inside) in metadata.programs() {
        let mut own = Vec::new();
        for other in inside {
            let place = *places.entry(other).or_insert_with(|| {
                let package = &metadata.packages[other];
                let change = by_hand.crates.iter().find(|c| c.name == package.name);
                items.push(item_of(package, change, &mut all));
                items.len() - 1
            });
            own.push(place);
        }
        let package = &metadata.packages[at];
        let (label, app_id) = name_of(package);
        programs.push(Program {
            name: package.name.clone(),
            label,
            app_id,
            version: package.version.clone(),
            items: own,
        });
    }
    for item in &items {
        if item.license.is_empty() {
            missing.push(format!("{} doesn’t say which license it has", item.name));
        }
    }
    for change in &by_hand.crates {
        if !metadata.packages.iter().any(|p| p.name == change.name) {
            missing.push(format!(
                "{BY_HAND} is about {}, which isn’t used",
                change.name
            ));
        }
    }
    for entry in &by_hand.entry {
        let absent = entry.texts.iter().chain(&entry.needs);
        let mut absent = absent.filter(|t| !t.starts_with(RUST) && !root.join(t).is_file());
        if let Some(file) = absent.next() {
            missing.push(format!("{} is left out, as {file} isn’t there", entry.name));
            continue;
        }
        let mut item = Item {
            name: entry.name.clone(),
            version: entry.version.clone(),
            license: entry.license.clone(),
            group: entry.group,
            authors: entry.authors.clone(),
            homepage: entry.homepage.clone(),
            summary: one_line(&entry.summary),
            note: one_line(&entry.note),
            downloads: entry.downloads.clone(),
            ..Item::default()
        };
        for file in &entry.texts {
            let path = match file.strip_prefix(RUST) {
                Some(file) => rust.map(|r| r.join(file)),
                None => Some(root.join(file)),
            };
            let Some(text) = path.and_then(|p| read(&p).ok()) else {
                continue;
            };
            let name = file.rsplit('/').next().unwrap_or(file);
            all.give(&mut item, texts::label(name, &text), name, &text);
        }
        if item.texts.is_empty() && item.downloads.is_empty() {
            all.give_usual(&mut item);
        }
        let place = items.len();
        items.push(item);
        for name in &entry.programs {
            let mut is_known = false;
            for program in programs
                .iter_mut()
                .filter(|p| name == "*" || p.name == *name)
            {
                program.items.push(place);
                is_known = true;
            }
            if !is_known {
                missing.push(format!("{} is in {name}, which isn’t there", entry.name));
            }
        }
    }
    let shipped = Shipped {
        version: VERSION,
        project: by_hand.project.clone(),
        programs,
        items,
        texts: all.all,
    };
    (shipped, missing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cargo::tests::SAMPLE;

    const TOML: &str = r#"
[project]
copyright = "Copyright 2026 Someone"
[[crate]]
name = "left"
note = "It was changed."
skip = ["src/unused"]
[[entry]]
name = "A font"
license = "OFL-1.1"
group = "art"
in = ["byo-two"]
texts = ["font.txt"]
[[entry]]
name = "Not here"
group = "data"
texts = ["none.txt"]
[[entry]]
name = "For all"
license = "ISC"
group = "code"
in = ["*"]
texts = ["$RUST/none.txt"]
"#;

    #[test]
    fn all_of_it() {
        let root =
            std::env::temp_dir().join(format!("byo-licenses-collect-{}", std::process::id()));
        let put = |file: &str, text: &str| {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let mit = texts::standard("MIT").unwrap();
        put(
            "left/LICENSE-MIT",
            &format!("Copyright 2020 Ana Lima\n\n{mit}"),
        );
        put(
            "left/LICENSE-APACHE",
            texts::standard("Apache-2.0").unwrap(),
        );
        put("left/src/part/COPYING", "Another text");
        put("left/src/unused/COPYING", "Unused");
        put("left/tests/LICENSE", "Unused");
        put("left/src/license.rs", "Unused");
        put("deeper/NOTICE", "Made by Bo Ek");
        put("font.txt", texts::standard("OFL-1.1").unwrap());
        put(
            "byo-two/byo-two.desktop",
            "[Desktop Entry]\nName=The Second\nStartupWMClass=org.byo.Two\n\n[Desktop Action x]\nName=X\n",
        );
        // As a JSON string has it on every system
        let place = serde_json::to_string(root.to_str().unwrap()).unwrap();
        let sample = SAMPLE.replace("ROOT", place.trim_matches('"'));
        let metadata = Metadata::parse(sample.as_bytes()).unwrap();
        let by_hand = ByHand::parse(TOML).unwrap();
        let (shipped, missing) = collect(&root, &metadata, &by_hand, None);
        std::fs::remove_dir_all(&root).unwrap();

        assert_eq!(missing, ["Not here is left out, as none.txt isn’t there"]);
        assert_eq!(shipped.project.copyright, "Copyright 2026 Someone");
        let names: Vec<_> = shipped.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["left", "deeper", "A font", "For all"]);
        let labels = |at: usize| -> Vec<_> {
            let texts = shipped.items[at].texts.iter();
            texts.map(|(l, _)| l.as_str()).collect()
        };
        assert_eq!(labels(0), ["Apache-2.0", "MIT", "COPYING (src/part)"]);
        assert_eq!(labels(1), ["NOTICE", "MIT (standard text)"]);
        assert_eq!(labels(3), ["ISC (standard text)"]);
        let left = &shipped.items[0];
        assert_eq!(left.authors, ["Ana Lima"]);
        assert_eq!(left.homepage, "https://example.org/left");
        assert_eq!(left.summary, "Something to the left of others.");
        assert_eq!(left.note, "It was changed.");
        let [one, two] = &shipped.programs[..] else {
            panic!("there are two");
        };
        assert_eq!(
            (one.label.as_str(), &one.items[..]),
            ("One", &[0, 1, 3][..])
        );
        assert_eq!(
            (two.label.as_str(), &two.items[..]),
            ("The Second", &[2, 3][..])
        );
        assert_eq!(two.app_id, "org.byo.Two");
    }

    #[test]
    fn mistakes_are_found() {
        assert!(
            ByHand::parse("[[entry]]\nname = \"a\"\ngroup = \"art\"\nlicence = \"MIT\"").is_err()
        );
        assert!(ByHand::parse("[[entry]]\nname = \"a\"\ngroup = \"nothing\"").is_err());
    }

    #[test]
    fn our_own_file() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let by_hand = std::fs::read_to_string(root.join(BY_HAND)).unwrap();
        let by_hand = ByHand::parse(&by_hand).unwrap();
        assert!(!by_hand.entry.is_empty());
        for entry in &by_hand.entry {
            let name = &entry.name;
            assert!(
                !entry.note.is_empty() || !entry.license.is_empty(),
                "{name}"
            );
            if !entry.license.is_empty() {
                assert!(
                    spdx::parse(&entry.license).is_some(),
                    "{name}: {}",
                    entry.license
                );
            }
        }
        // Dictionaries and so on are downloads, but what is in the repository has to be found.
        let is_here = |e: &&Entry| e.needs.is_none();
        for file in by_hand.entry.iter().filter(is_here).flat_map(|e| &e.texts) {
            assert!(
                file.starts_with(RUST) || root.join(file).is_file(),
                "{file}"
            );
        }
    }
}
