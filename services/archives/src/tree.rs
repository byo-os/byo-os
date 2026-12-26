//! What is in an archive as folders with files. Archives are only lists, in which folders can be
//! missing, and things can be there twice.

use std::collections::HashMap;

use crate::formats::{MAX_ENTRIES, Raw, Raws, What, too_many};
use crate::trouble::Result;

pub const ROOT: usize = 0;

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Folder,
    /// The number of its content
    File(usize),
    /// Where it leads to, or the number of the content that says it
    Link(std::result::Result<String, usize>),
}

#[derive(Debug, Clone)]
pub struct Node {
    pub name: String,
    pub kind: Kind,
    pub children: Vec<usize>,
    pub size: Option<u64>,
    pub time: Option<u64>,
    pub mode: u32,
    pub is_locked: bool,
}

#[derive(Debug)]
pub struct Tree {
    pub nodes: Vec<Node>,
    /// How many things can't be shown, or belong somewhere else
    pub left_out: u64,
}

struct Builder {
    tree: Tree,
    by_name: HashMap<(usize, String), usize>,
}

impl Builder {
    /// `None` if it is something other than a folder.
    fn folder(&mut self, parent: usize, name: &str) -> Option<usize> {
        if let Some(node) = self.by_name.get(&(parent, name.to_owned())) {
            return (self.tree.nodes[*node].kind == Kind::Folder).then_some(*node);
        }
        Some(self.add(parent, name.to_owned(), Kind::Folder))
    }

    fn add(&mut self, parent: usize, name: String, kind: Kind) -> usize {
        let number = self.tree.nodes.len();
        self.tree.nodes.push(Node {
            name: name.clone(),
            kind,
            children: Vec::new(),
            size: None,
            time: None,
            mode: 0,
            is_locked: false,
        });
        self.tree.nodes[parent].children.push(number);
        self.by_name.insert((parent, name), number);
        number
    }

    fn find(&self, parts: &[String]) -> Option<usize> {
        parts.iter().try_fold(ROOT, |at, part| {
            self.by_name.get(&(at, part.clone())).copied()
        })
    }

    /// `None` if there is no place for it.
    fn put(&mut self, index: usize, raw: Raw) -> Option<()> {
        let mut parts = raw.parts;
        let Some(name) = parts.pop() else {
            // The archive itself
            return Some(());
        };
        let mut parent = ROOT;
        for part in &parts {
            parent = self.folder(parent, part)?;
        }
        let (kind, size) = match raw.what {
            What::Folder => {
                let node = self.folder(parent, &name)?;
                let node = &mut self.tree.nodes[node];
                (node.time, node.mode) = (raw.time, raw.mode);
                return Some(());
            }
            What::File => (Kind::File(index), raw.size),
            What::Link(target) => (Kind::Link(target.ok_or(index)), None),
            What::Same(other) => {
                let other = &self.tree.nodes[self.find(&other)?];
                let Kind::File(index) = other.kind else {
                    return None;
                };
                (Kind::File(index), other.size)
            }
        };
        // If there are several, the last one is the newest, as if they were extracted one by one.
        let node = match self.by_name.get(&(parent, name.clone())) {
            Some(node) if self.tree.nodes[*node].kind == Kind::Folder => return None,
            Some(node) => *node,
            None => self.add(parent, name, Kind::Folder),
        };
        let node = &mut self.tree.nodes[node];
        (node.kind, node.size, node.time) = (kind, size, raw.time);
        (node.mode, node.is_locked) = (raw.mode, raw.is_locked);
        Some(())
    }
}

impl Tree {
    pub fn new(raws: Raws) -> Result<Self> {
        let root = Node {
            name: String::new(),
            kind: Kind::Folder,
            children: Vec::new(),
            size: None,
            time: None,
            mode: 0,
            is_locked: false,
        };
        let tree = Self {
            nodes: vec![root],
            left_out: 0,
        };
        let by_name = HashMap::new();
        let mut builder = Builder { tree, by_name };
        for (index, raw) in raws.into_iter().enumerate() {
            if raw.and_then(|raw| builder.put(index, raw)).is_none() {
                builder.tree.left_out += 1;
            }
            // Few files in very many folders
            if builder.tree.nodes.len() > MAX_ENTRIES {
                return Err(too_many());
            }
        }
        Ok(builder.tree)
    }

    pub fn child(&self, node: usize, name: &str) -> Option<usize> {
        let mut children = self.nodes[node].children.iter().copied();
        children.find(|c| self.nodes[*c].name == name)
    }

    /// `node`, and all that is in it, folders before what is in them
    pub fn all_in(&self, node: usize) -> impl Iterator<Item = &Node> {
        let mut left = vec![node];
        std::iter::from_fn(move || {
            let node = &self.nodes[left.pop()?];
            left.extend(&node.children);
            Some(node)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(name: &str, what: What) -> Option<Raw> {
        Some(Raw {
            parts: name.split('/').map(str::to_owned).collect(),
            what,
            size: Some(name.len() as u64),
            time: None,
            mode: 0,
            is_locked: false,
        })
    }

    #[test]
    fn folders_that_nobody_mentioned() {
        let tree = Tree::new(vec![
            raw("a/b/c.txt", What::File),
            raw("a", What::Folder),
            None,
            raw("d.txt", What::File),
        ])
        .unwrap();
        let names = |node: usize| {
            let children = tree.nodes[node].children.iter();
            let names = children.map(|c| &*tree.nodes[*c].name);
            names.collect::<Vec<_>>()
        };
        assert_eq!(names(ROOT), ["a", "d.txt"]);
        let a = tree.child(ROOT, "a").unwrap();
        assert_eq!(names(a), ["b"]);
        assert_eq!(tree.left_out, 1);
        assert_eq!(tree.all_in(ROOT).count(), 5);
    }

    #[test]
    fn the_same_name_twice() {
        let same = What::Same(vec!["a".to_owned()]);
        let tree = Tree::new(vec![
            raw("a", What::File),
            raw("a", What::File),
            // Something can't be in a file, nor be a file and a folder.
            raw("a/b", What::File),
            raw("a", What::Folder),
            raw("c", same),
            raw("d", What::Same(vec!["nothing".to_owned()])),
        ])
        .unwrap();
        assert_eq!(tree.nodes[ROOT].children.len(), 2);
        for name in ["a", "c"] {
            let node = tree.child(ROOT, name).unwrap();
            assert_eq!(tree.nodes[node].kind, Kind::File(1));
        }
        assert_eq!(tree.left_out, 3);
    }
}
