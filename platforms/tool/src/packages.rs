//! Our crates: where they are, and which programs they have.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use toml::{Table, Value};

use crate::Result;
use crate::apps::{folders, name_of};

pub struct Package {
    pub name: String,
    pub folder: PathBuf,
    /// Without those that are only examples
    pub programs: Vec<String>,
}

pub struct Packages {
    all: Vec<Package>,
    /// The `Cargo.toml` with all of them
    pub workspace: Table,
}

fn text<'a>(table: &'a Table, group: &str, key: &str) -> Option<&'a str> {
    table.get(group)?.get(key)?.as_str()
}

fn programs(folder: &Path, name: &str, manifest: &Table) -> Vec<String> {
    let own = manifest.get("bin").and_then(Value::as_array);
    let own = own.map(Vec::as_slice).unwrap_or_default();
    let paths: Vec<&str> = own.iter().filter_map(|b| b.get("path")?.as_str()).collect();
    let names = own.iter().filter_map(|b| b.get("name")?.as_str());
    let mut found: Vec<String> = names.map(str::to_owned).collect();
    // What cargo finds by itself
    let is_free = |path: &str| folder.join(path).is_file() && !paths.contains(&path);
    if is_free("src/main.rs") {
        found.push(name.to_owned());
    }
    let more = folders(&folder.join("src/bin")).unwrap_or_default();
    for file in more.iter().map(|f| name_of(f)) {
        if let Some(stem) = file.strip_suffix(".rs")
            && is_free(&format!("src/bin/{file}"))
        {
            found.push(stem.to_owned());
        }
    }
    found.sort();
    found.dedup();
    found
}

impl Packages {
    pub fn read(root: &Path) -> Result<Self> {
        let workspace: Table = crate::parse(&root.join("Cargo.toml"))?;
        let members = workspace.get("workspace").and_then(|w| w.get("members"));
        let members = members.and_then(Value::as_array);
        let mut all = Vec::new();
        for member in members.into_iter().flatten().filter_map(Value::as_str) {
            let folder = root.join(member);
            let manifest: Table = crate::parse(&folder.join("Cargo.toml"))?;
            let name = text(&manifest, "package", "name").unwrap_or_default();
            all.push(Package {
                name: name.to_owned(),
                programs: programs(&folder, name, &manifest),
                folder,
            });
        }
        Ok(Self { all, workspace })
    }

    /// The crates of ours that these are made of, including themselves, by name
    pub fn parts(&self, names: impl IntoIterator<Item = String>) -> Result<BTreeSet<String>> {
        let mut found = BTreeSet::new();
        let mut left: Vec<String> = names.into_iter().collect();
        while let Some(name) = left.pop() {
            let Some(package) = self.all.iter().find(|p| p.name == name) else {
                continue;
            };
            if !found.insert(name) {
                continue;
            }
            let manifest: Table = crate::parse(&package.folder.join("Cargo.toml"))?;
            // Those for one system are in tables of their own.
            let systems = manifest.get("target").and_then(Value::as_table);
            let tables = systems.into_iter().flat_map(|t| t.values());
            let tables = tables.filter_map(Value::as_table).chain([&manifest]);
            let needed = tables.filter_map(|t| t.get("dependencies")?.as_table());
            left.extend(needed.flat_map(|t| t.keys().cloned()));
        }
        Ok(found)
    }

    pub fn find(&self, name: &str) -> Result<&Package> {
        let found = self.all.iter().find(|p| p.name == name);
        found.ok_or_else(|| format!("There is no crate “{name}” in Cargo.toml yet."))
    }
}
