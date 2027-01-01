//! Looks for what is installed on this computer. That can be thousands of packages, so it is done in a thread, and comes
//! in parts.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use byo_kit::find::compare_names;
use byo_kit::tr;

use crate::catalog::{Origin, Package, Source, Text};
use crate::{alpine, brew, debian, holders, pacman, spdx, texts};

/// How many come at once
const PART: usize = 200;

/// The longest text that is read
pub const MOST: u64 = 4 << 20;

/// Folders of Homebrew, on a Mac with Apple silicon, on one with Intel, and on Linux
const HOMEBREW: [&str; 3] = ["opt/homebrew", "usr/local", "home/linuxbrew/.linuxbrew"];

/// Collects packages until there are enough to show them.
struct Parts<'a> {
    now: Vec<Package>,
    /// Returns whether to go on.
    send: &'a mut dyn FnMut(Vec<Package>) -> bool,
    is_over: bool,
}

impl Parts<'_> {
    fn add(&mut self, package: Package) {
        self.now.push(package);
        if self.now.len() >= PART {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if !self.now.is_empty() && !self.is_over {
            self.is_over = !(self.send)(std::mem::take(&mut self.now));
        }
    }
}

pub fn read(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MOST {
        return None;
    }
    let data = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&data).into_owned())
}

/// A file as the text of something, and the names in it. It is called what it looks like, if there is no `label`.
pub fn text_of(path: &Path, label: Option<&str>) -> Option<(Text, Vec<String>)> {
    let text = read(path).filter(|t| !t.trim().is_empty())?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let label = label.map_or_else(|| texts::label(&name, &text), str::to_owned);
    let found = Text {
        label,
        from: Origin::File(path.to_owned()),
        hash: texts::hash(&text),
    };
    Some((found, holders::of_text(&text)))
}

/// Files in a folder, by name. Without `is_all`, only those that are called as if they had a license in them.
fn files_in(folder: &Path, is_all: bool) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let is_it = |p: &PathBuf| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        (is_all || texts::is_license_file(&name)) && p.is_file()
    };
    let mut all: Vec<_> = entries.map(|e| e.path()).filter(is_it).collect();
    all.sort();
    all
}

/// Give a package the texts in files, and the names in these.
fn give_texts(package: &mut Package, files: Vec<PathBuf>) {
    let mut names = Vec::new();
    for file in files {
        let Some((mut text, found)) = text_of(&file, None) else {
            continue;
        };
        if package.texts.iter().any(|t| t.hash == text.hash) {
            continue;
        }
        if package.texts.iter().any(|t| t.label == text.label) {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            text.label = format!("{} ({name})", text.label);
        }
        package.texts.push(text);
        names.extend(found);
    }
    package.set_holders(names);
}

/// What a package doesn't say itself: look at its texts, or add the usual one.
fn complete(package: &mut Package) {
    if package.license.is_empty() {
        let mut ids: Vec<&str> = Vec::new();
        for text in &package.texts {
            let Origin::File(path) = &text.from else {
                continue;
            };
            for id in read(path).map(|t| texts::guess(&t)).unwrap_or_default() {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        if !ids.is_empty() {
            package.set_license(&ids.join(" AND "), true);
        }
    }
    if package.texts.is_empty() {
        package.add_usual_texts();
    }
}

fn read_debian(root: &Path, parts: &mut Parts) {
    // Images without a package manager have a file for each.
    let mut files = vec![root.join("var/lib/dpkg/status")];
    let single = std::fs::read_dir(root.join("var/lib/dpkg/status.d"));
    files.extend(single.into_iter().flatten().flatten().map(|e| e.path()));
    let mut known = HashSet::new();
    for found in files
        .iter()
        .filter_map(|f| read_large(f))
        .flat_map(|t| debian::status(&t))
    {
        // The same one can be there for several architectures.
        if parts.is_over || !known.insert((found.name.clone(), found.version.clone())) {
            continue;
        }
        let mut package = Package::new(Source::Debian, &found.name);
        package.version = found.version;
        package.summary = found.summary;
        package.homepage = found.homepage;
        let name = found.name.split(':').next().unwrap_or_default();
        let file = root.join("usr/share/doc").join(name).join("copyright");
        if let Some(text) = read(&file) {
            let copyright = debian::copyright(&text);
            package.set_license(&copyright.license, copyright.is_guess);
            package.set_holders(copyright.holders);
            if package.homepage.is_empty() {
                package.homepage = copyright.homepage;
            }
            package.texts.push(Text {
                label: tr!("Copyright").to_owned(),
                from: Origin::File(file),
                hash: texts::hash(&text),
            });
            for name in debian::common(&text) {
                let path = root.join(debian::COMMON).join(&name);
                if let Some((text, _)) = text_of(&path, Some(&name)) {
                    package.texts.push(text);
                }
            }
        }
        parts.add(package);
    }
}

/// Lists of packages can be longer than texts.
fn read_large(path: &Path) -> Option<String> {
    let is_fine = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() < 256 << 20);
    let data = std::fs::read(path).ok().filter(|_| is_fine)?;
    Some(String::from_utf8_lossy(&data).into_owned())
}

fn folders_in(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<_> = entries.map(|e| e.path()).filter(|p| p.is_dir()).collect();
    all.sort();
    all
}

fn read_homebrew(prefix: &Path, parts: &mut Parts) {
    for folder in folders_in(&prefix.join("Cellar")) {
        if parts.is_over {
            return;
        }
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        // The one that is used, or else the newest
        let versions = folders_in(&folder);
        let used = prefix.join("opt").join(&*name).canonicalize().ok();
        let used = used.filter(|u| versions.iter().any(|v| v.file_name() == u.file_name()));
        let newest = || {
            let mut all = versions.iter().filter(|v| {
                let name = v.file_name().unwrap_or_default().to_string_lossy();
                !name.starts_with('.')
            });
            let first = all.next()?;
            Some(all.fold(first, |best, v| {
                let name = |p: &Path| {
                    p.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                };
                match compare_names(&name(v), &name(best)).is_gt() {
                    true => v,
                    false => best,
                }
            }))
        };
        let version = used.and_then(|u| Some(folder.join(u.file_name()?)));
        let Some(version) = version.or_else(|| newest().cloned()) else {
            continue;
        };
        let formula = read(&version.join(".brew").join(format!("{name}.rb")));
        let formula = formula.map(|t| brew::formula(&t)).unwrap_or_default();
        let sbom = || brew::sbom(&read(&version.join("sbom.spdx.json"))?, &name);
        let license = match formula.license.is_empty() {
            true => sbom().unwrap_or_default(),
            false => formula.license,
        };
        let mut package = Package::new(Source::Homebrew, &name);
        let number = version.file_name().unwrap_or_default();
        package.version = number.to_string_lossy().into_owned();
        package.homepage = formula.homepage;
        package.summary = formula.summary;
        package.set_license(&spdx::written(&license), false);
        give_texts(&mut package, files_in(&version, false));
        complete(&mut package);
        parts.add(package);
    }
}

fn add_simple(root: &Path, source: Source, found: pacman::Installed, parts: &mut Parts) {
    let mut package = Package::new(source, &found.name);
    package.version = found.version;
    package.homepage = found.homepage;
    package.summary = found.summary;
    package.set_license(&found.license, false);
    let folder = root.join("usr/share/licenses").join(&found.name);
    give_texts(&mut package, files_in(&folder, true));
    if package.texts.is_empty() {
        // Those that many have are only there once.
        for id in package.ids.clone() {
            let plain = id.split(" WITH ").next().unwrap_or(&id);
            let path = root.join(format!("usr/share/licenses/spdx/{plain}.txt"));
            if let Some((text, _)) = text_of(&path, Some(plain)) {
                package.texts.push(text);
            }
        }
    }
    complete(&mut package);
    parts.add(package);
}

/// Everything that is installed below `root`, which is `/` except in tests. `send` returns whether to go on.
pub fn look(root: &Path, send: &mut dyn FnMut(Vec<Package>) -> bool) {
    let mut parts = Parts {
        now: Vec::new(),
        send,
        is_over: false,
    };
    read_debian(root, &mut parts);
    parts.flush();
    for prefix in HOMEBREW {
        read_homebrew(&root.join(prefix), &mut parts);
        parts.flush();
    }
    for folder in folders_in(&root.join("var/lib/pacman/local")) {
        let found = read(&folder.join("desc")).and_then(|t| pacman::desc(&t));
        if let Some(found) = found.filter(|_| !parts.is_over) {
            add_simple(root, Source::Pacman, found, &mut parts);
        }
    }
    let apk = read_large(&root.join("lib/apk/db/installed")).unwrap_or_default();
    for found in alpine::installed(&apk) {
        if !parts.is_over {
            add_simple(root, Source::Alpine, found, &mut parts);
        }
    }
    parts.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("byo-licenses-{name}-{}", std::process::id()));
        for (file, text) in files {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        root
    }

    fn all_in(root: &Path) -> Vec<Package> {
        let mut all = Vec::new();
        look(root, &mut |part| {
            all.extend(part);
            true
        });
        std::fs::remove_dir_all(root).unwrap();
        all
    }

    #[test]
    fn debian_packages() {
        let status = "Package: a\nStatus: install ok installed\nVersion: 1\nDescription: One\n\n\
                      Package: b\nStatus: install ok installed\nVersion: 2\n";
        let copyright = "Format: x\nSource: https://example.org/a\n\nFiles: *\nCopyright: 2015 Ana Lima\n\
                         License: GPL-3+\n See /usr/share/common-licenses/GPL-3.\n";
        let root = folder(
            "debian",
            &[
                ("var/lib/dpkg/status", status),
                ("usr/share/doc/a/copyright", copyright),
                ("usr/share/common-licenses/GPL-3", "The text"),
            ],
        );
        let all = all_in(&root);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].license, "GPL-3.0-or-later");
        assert_eq!(all[0].holders, ["Ana Lima"]);
        assert_eq!(all[0].homepage, "https://example.org/a");
        let labels: Vec<_> = all[0].texts.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["Copyright", "GPL-3"]);
        assert!(all[1].license.is_empty() && all[1].texts.is_empty());
    }

    #[test]
    fn homebrew() {
        let formula = "class Jq < Formula\n  desc \"JSON\"\n  homepage \"https://example.org\"\n  license \"MIT\"\nend\n";
        let sbom = r#"{"packages":[{"name":"b","licenseConcluded":"ISC"}]}"#;
        let mit = format!(
            "Copyright 2012 Ana Lima\n{}",
            texts::standard("MIT").unwrap()
        );
        let root = folder(
            "homebrew",
            &[
                ("opt/homebrew/Cellar/jq/1.9/.brew/jq.rb", "class Old\nend\n"),
                ("opt/homebrew/Cellar/jq/1.10/.brew/jq.rb", formula),
                ("opt/homebrew/Cellar/jq/1.10/COPYING", &mit),
                ("opt/homebrew/Cellar/jq/1.10/bin/jq", ""),
                ("opt/homebrew/Cellar/b/2/sbom.spdx.json", sbom),
                ("opt/homebrew/Cellar/c/3/LICENSE", &mit),
            ],
        );
        let all = all_in(&root);
        let names: Vec<_> = all
            .iter()
            .map(|p| (p.name.as_str(), p.version.as_str()))
            .collect();
        assert_eq!(names, [("b", "2"), ("c", "3"), ("jq", "1.10")]);
        assert_eq!(all[0].license, "ISC");
        assert_eq!(all[0].texts[0].label, "ISC (standard text)");
        assert!(all[1].is_guess && all[1].license == "MIT");
        assert!(!all[2].is_guess && all[2].license == "MIT");
        assert_eq!(all[2].summary, "JSON");
        assert_eq!(all[2].holders, ["Ana Lima"]);
        assert_eq!(all[2].texts[0].hash, all[1].texts[0].hash);
    }

    #[test]
    fn others() {
        let root = folder(
            "others",
            &[
                (
                    "var/lib/pacman/local/bash-5-1/desc",
                    "%NAME%\nbash\n\n%VERSION%\n5-1\n\n%LICENSE%\nMIT\n",
                ),
                ("usr/share/licenses/spdx/MIT.txt", "The text"),
                ("lib/apk/db/installed", "P:musl\nV:1\nL:Zlib\n"),
                (
                    "usr/share/licenses/musl/COPYRIGHT",
                    "Copyright 2005 Ana Lima",
                ),
            ],
        );
        let all = all_in(&root);
        assert_eq!(all[0].source, Source::Pacman);
        assert_eq!(all[0].texts[0].label, "MIT");
        assert_eq!(all[1].source, Source::Alpine);
        assert_eq!(all[1].holders, ["Ana Lima"]);
        assert_eq!(all.len(), 2);
    }
}
