//! What someone has installed for our apps, such as ffmpeg or a dictionary. The list of `byo_kit::component` says what each
//! is and which license it has, see `services/COMPONENTS.md`.

use byo_kit::tr;
use std::path::{Path, PathBuf};

use byo_kit::component::list::Entry;

use crate::data::{Group, Item, Shipped};
use crate::texts;

/// How deep in a download its licenses are looked for, and how many are shown
const DEEPEST: usize = 2;
const MOST: usize = 20;

/// Add those that are there. `folder` is where our downloads are, `byo` in that for data.
pub fn add(shipped: &mut Shipped, there: &[&Entry], folder: &Path) {
    for entry in there {
        let files = license_files(entry, folder);
        // The dictionaries for typing are made of several things, which are in the list already.
        let of = &entry.component;
        let mut known = shipped.items.iter();
        if known.any(|i| i.name == of.name || i.downloads.iter().any(|d| files.contains(d))) {
            continue;
        }
        let is_address = of.from.contains('.') && !of.from.contains(' ');
        let place = shipped.items.len();
        shipped.items.push(Item {
            name: of.shown_name().to_owned(),
            license: of.license.to_owned(),
            group: Group::Extra,
            homepage: match is_address {
                true => format!("https://{}", of.from),
                false => String::new(),
            },
            summary: {
                // Translators: {to} is such as “play videos”.
                tr!("Used to {to}.", to = of.shown_to())
            },
            note: of.shown_why().to_owned(),
            downloads: files,
            ..Item::default()
        });
        for program in &mut shipped.programs {
            if entry.used_by.contains(&program.label.as_str()) {
                program.items.push(place);
            }
        }
    }
}

/// Files with licenses in a download, from the folder for data
fn license_files(entry: &Entry, folder: &Path) -> Vec<String> {
    let names = entry.files.iter().filter(|f| !f.ends_with('*'));
    let mut left: Vec<(PathBuf, usize)> = names.map(|f| (PathBuf::from(f), 0)).collect();
    if !entry.there.is_empty() {
        left.push((PathBuf::from(entry.there), 0));
    }
    let mut found = Vec::new();
    while let Some((path, depth)) = left.pop() {
        let full = folder.join(&path);
        if full.is_dir() {
            if depth < DEEPEST {
                let inside = full.read_dir().into_iter().flatten().flatten();
                left.extend(inside.map(|e| (path.join(e.file_name()), depth + 1)));
            }
            continue;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let is_in_licenses = path.parent().is_some_and(|p| {
            p.iter()
                .any(|part| part == "licenses" || part == "licences")
        });
        if full.is_file() && (is_in_licenses || texts::is_license_file(&name)) {
            found.push(format!("byo/{}", path.display()));
        }
    }
    found.sort();
    found.dedup();
    found.truncate(MOST);
    found
}

#[cfg(test)]
mod tests {
    use byo_kit::component::list;

    use super::*;
    use crate::data::Program;

    #[test]
    fn what_is_installed() {
        let folder = std::env::temp_dir().join(format!("byo-licenses-own-{}", std::process::id()));
        let put = |file: &str| {
            let path = folder.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "a").unwrap();
        };
        put("dictionaries/de_DE.dic");
        put("dictionaries/licenses/de_DE/README.txt");
        put("dictionaries/licenses/fr/README.txt");
        put("input/licences/mozc.txt");
        let mut shipped = Shipped {
            programs: vec![Program {
                label: "Containers".into(),
                ..Program::default()
            }],
            items: vec![Item {
                downloads: vec!["byo/input/licences/mozc.txt".into()],
                ..Item::default()
            }],
            ..Shipped::default()
        };
        let there = ["podman", "spelling-de-DE", "input-dictionaries"];
        let there: Vec<_> = there.iter().map(|id| list::find(id).unwrap()).collect();
        add(&mut shipped, &there, &folder);
        std::fs::remove_dir_all(&folder).unwrap();
        let [_, podman, german] = &shipped.items[..] else {
            panic!("the dictionaries for typing are there already");
        };
        assert_eq!(podman.homepage, "https://podman.io");
        assert_eq!(podman.summary, "Used to run containers.");
        assert_eq!(shipped.programs[0].items, [1]);
        assert_eq!(
            german.downloads,
            ["byo/dictionaries/licenses/de_DE/README.txt"]
        );
    }
}
