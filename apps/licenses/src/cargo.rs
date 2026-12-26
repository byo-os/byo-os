//! What `cargo metadata` says about our programs, and which packages are in each.

use std::collections::{BTreeSet, HashMap};
use std::io;
use std::path::PathBuf;

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct Metadata {
    pub packages: Vec<Package>,
    pub workspace_members: Vec<String>,
    resolve: Option<Resolve>,
}

#[derive(Debug, Deserialize)]
pub struct Package {
    pub id: String,
    pub name: String,
    pub version: String,
    pub license: Option<String>,
    pub license_file: Option<PathBuf>,
    pub description: Option<String>,
    pub homepage: Option<String>,
    pub repository: Option<String>,
    #[serde(default)]
    pub authors: Vec<String>,
    pub manifest_path: PathBuf,
    targets: Vec<Target>,
}

#[derive(Debug, Deserialize)]
struct Target {
    kind: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Debug, Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dependency>,
}

#[derive(Debug, Deserialize)]
struct Dependency {
    pkg: String,
    dep_kinds: Vec<Use>,
}

#[derive(Debug, Deserialize)]
struct Use {
    /// `dev` or `build`, and nothing for what is in the program
    kind: Option<String>,
}

impl Package {
    fn has(&self, kind: &str) -> bool {
        self.targets
            .iter()
            .any(|t| t.kind.iter().any(|k| k == kind))
    }

    pub fn is_program(&self) -> bool {
        self.has("bin")
    }
}

impl Metadata {
    pub fn parse(data: &[u8]) -> io::Result<Self> {
        Ok(serde_json::from_slice(data)?)
    }

    /// The places of our programs, each with those of the packages by others that it has in it. Macros aren't there, nor
    /// is what they need: they only run while something is built.
    pub fn programs(&self) -> Vec<(usize, BTreeSet<usize>)> {
        let places: HashMap<&str, usize> = self
            .packages
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id.as_str(), i))
            .collect();
        let nodes = self.resolve.iter().flat_map(|r| &r.nodes);
        let nodes: HashMap<&str, &Node> = nodes.map(|n| (n.id.as_str(), n)).collect();
        let ours: BTreeSet<usize> = self
            .workspace_members
            .iter()
            .filter_map(|id| places.get(id.as_str()).copied())
            .collect();
        let programs = ours.iter().filter(|i| self.packages[**i].is_program());
        let programs = programs.map(|program| {
            let mut found = BTreeSet::from([*program]);
            let mut open = vec![*program];
            while let Some(at) = open.pop() {
                let node = nodes.get(self.packages[at].id.as_str());
                let all = node.iter().flat_map(|n| &n.deps);
                let inside = all.filter(|d| d.dep_kinds.iter().any(|u| u.kind.is_none()));
                for place in inside.filter_map(|d| places.get(d.pkg.as_str())) {
                    if !self.packages[*place].has("proc-macro") && found.insert(*place) {
                        open.push(*place);
                    }
                }
            }
            (*program, found.difference(&ours).copied().collect())
        });
        programs.collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// `ROOT` is where the packages are.
    pub(crate) const SAMPLE: &str = include_str!("samples/metadata.json");

    #[test]
    fn what_is_in_a_program() {
        let all = Metadata::parse(SAMPLE.as_bytes()).unwrap();
        let programs = all.programs();
        let name = |i: &usize| all.packages[*i].name.as_str();
        let names: Vec<_> = programs
            .iter()
            .map(|(p, inside)| (name(p), inside.iter().map(name).collect::<Vec<_>>()))
            .collect();
        // Not `macros`, `only-tests` and `only-build`, nor what only those need, and not our own library.
        assert_eq!(
            names,
            [("byo-one", vec!["left", "deeper"]), ("byo-two", vec![])]
        );
        assert!(Metadata::parse(b"[]").is_err());
    }
}
