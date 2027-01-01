//! What was moved to the trash, to undo it, and what that means for the tree.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use byo_kit::tr;
use byo_kit::trash;

use crate::tree::{Id, Tree};
use crate::{Input, draw};

/// Something that is in the trash, or was
#[derive(Debug, Clone, PartialEq)]
struct Step {
    path: PathBuf,
    trashed: PathBuf,
    /// If the trash isn't a part of what was read, it is still in memory.
    node: Option<Id>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    New,
    Undo,
    Redo,
}

/// What came of moving something
#[derive(Debug)]
pub struct Moved {
    what: What,
    path: PathBuf,
    /// Where it is in the trash, or why it isn't where it should be
    result: Result<PathBuf, String>,
}

#[cfg(test)]
impl Moved {
    /// As if a thread had moved something to the trash, or back
    pub fn test(is_back: bool, path: &Path, trashed: &Path) -> Self {
        Self {
            what: if is_back { What::Undo } else { What::New },
            path: path.to_owned(),
            result: Ok(trashed.to_owned()),
        }
    }
}

/// Something is at another place now.
#[derive(Debug, PartialEq)]
pub struct Done {
    pub from: PathBuf,
    pub to: PathBuf,
    /// It is where it was before.
    pub is_back: bool,
    pub name: String,
    pub node: Option<Id>,
}

/// The last ones are the next.
#[derive(Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    pub is_busy: bool,
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(OsStr::new("/"));
    name.to_string_lossy().into_owned()
}

impl History {
    pub fn can(&self, name: &str) -> bool {
        match name {
            "undo" => !self.undo.is_empty(),
            _ => !self.redo.is_empty(),
        }
    }

    pub fn label(&self, name: &str) -> &'static str {
        match (name, self.can(name)) {
            ("undo", true) => tr!("Undo Move to Trash"),
            ("undo", false) => tr!("Undo"),
            (_, true) => tr!("Redo Move to Trash"),
            (_, false) => tr!("Redo"),
        }
    }

    /// The numbers in the tree mean something else now.
    pub fn forget_nodes(&mut self) {
        for step in self.undo.iter_mut().chain(&mut self.redo) {
            step.node = None;
        }
    }

    /// Where the one that was moved last is in the tree
    pub fn remember(&mut self, is_back: bool, node: Id) {
        let steps = match is_back {
            true => &mut self.redo,
            false => &mut self.undo,
        };
        if let Some(step) = steps.last_mut() {
            step.node = Some(node);
        }
    }

    /// A disk can be slow, so this is done by a thread.
    fn start(
        &mut self,
        what: What,
        path: PathBuf,
        sender: &Sender<Input>,
        work: impl FnOnce(&Path) -> std::io::Result<PathBuf> + Send + 'static,
    ) {
        self.is_busy = true;
        let sender = sender.clone();
        std::thread::spawn(move || {
            let result = work(&path).map_err(|e| trash::describe(&e));
            // If nobody is there any more, nobody wants to know.
            let _ = sender.send(Input::Moved(Moved { what, path, result }));
        });
    }

    pub fn put_away(&mut self, path: PathBuf, sender: &Sender<Input>) {
        self.start(What::New, path, sender, trash::put);
    }

    pub fn undo(&mut self, sender: &Sender<Input>) {
        if let Some(step) = self.undo.last() {
            let (path, trashed) = (step.path.clone(), step.trashed.clone());
            self.start(What::Undo, path, sender, move |path| {
                trash::take_back(&trashed, path)?;
                Ok(trashed)
            });
        }
    }

    pub fn redo(&mut self, sender: &Sender<Input>) {
        if let Some(step) = self.redo.last() {
            let path = step.path.clone();
            self.start(What::Redo, path, sender, trash::put);
        }
    }

    /// Returns what is different now, or a title and a text about what went wrong.
    pub fn finish(&mut self, moved: Moved) -> Result<Done, (String, String)> {
        self.is_busy = false;
        let Moved { what, path, result } = moved;
        let name = name_of(&path);
        let trashed = match result {
            Ok(trashed) => trashed,
            Err(why) => {
                let name = draw::plain(&name);
                let title = match what {
                    What::Undo => tr!("Couldn’t restore “{name}”", name),
                    _ => tr!("Couldn’t move “{name}” to the Trash", name),
                };
                return Err((title, why));
            }
        };
        let step = match what {
            What::New => None,
            What::Undo => self.undo.pop(),
            What::Redo => self.redo.pop(),
        };
        let node = step.and_then(|s| s.node);
        let step = Step {
            path: path.clone(),
            trashed: trashed.clone(),
            node: None,
        };
        let is_back = what == What::Undo;
        match is_back {
            true => self.redo.push(step),
            false => self.undo.push(step),
        }
        if what == What::New {
            self.redo.clear();
        }
        let (from, to) = match is_back {
            true => (trashed, path),
            false => (path, trashed),
        };
        Ok(Done {
            from,
            to,
            is_back,
            name,
            node,
        })
    }
}

/// Something has another path now. `node` is what it was, if it isn't in the tree. Returns what it is there, or
/// `None` if that isn't known.
pub fn relocate(tree: &mut Tree, from: &Path, to: &Path, node: Option<Id>) -> Option<Id> {
    let node = node.filter(|id| !tree.is_there(*id));
    let id = tree.find(from).or(node)?;
    tree.detach(id);
    if let Some(name) = to.file_name() {
        tree.rename(id, name.as_bytes());
    }
    if let Some(folder) = to.parent().and_then(|p| tree.folder_at(p)) {
        tree.attach(id, folder);
    }
    Some(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::Kind;
    use crate::tree::tests::{add, file};
    use crate::tree::{Entry, ROOT};

    fn moved(what: What, path: &str, trashed: &str) -> Moved {
        Moved {
            what,
            path: path.into(),
            result: Ok(trashed.into()),
        }
    }

    #[test]
    fn undo_and_redo() {
        let mut history = History::default();
        assert_eq!(history.label("undo"), "Undo");
        let done = history.finish(moved(What::New, "/a/x", "/t/x 2"));
        let done = done.unwrap();
        assert_eq!((done.is_back, &*done.name), (false, "x"));
        assert_eq!(done.to, Path::new("/t/x 2"));
        history.remember(false, 7);
        assert!(history.can("undo") && !history.can("redo"));
        let done = history.finish(moved(What::Undo, "/a/x", "/t/x 2"));
        let done = done.unwrap();
        assert!(done.is_back && done.node == Some(7) && done.to == Path::new("/a/x"));
        assert!(!history.can("undo"));
        assert_eq!(history.label("redo"), "Redo Move to Trash");
        // Something new, and nothing can be done once more.
        history.finish(moved(What::New, "/a/y", "/t/y")).unwrap();
        assert!(!history.can("redo"));
        let failed = Moved {
            what: What::Undo,
            path: "/a/y".into(),
            result: Err("Why.".into()),
        };
        let (title, text) = history.finish(failed).unwrap_err();
        assert_eq!((&*title, &*text), ("Couldn’t restore “y”", "Why."));
        assert!(history.can("undo"), "one can try again");
    }

    #[test]
    fn in_the_tree() {
        let mut tree = Tree::new("/x".into());
        let folders = add(&mut tree, ROOT, &[("a", Entry::folder())]);
        add(&mut tree, folders[0], &[("f", file(Kind::Data, 10))]);
        let (from, inside) = (Path::new("/x/a/f"), Path::new("/x/.Trash/f 2"));
        // The trash is a part of it.
        let id = relocate(&mut tree, from, inside, None).unwrap();
        assert_eq!(tree.find(inside), Some(id));
        assert_eq!(tree.sums(ROOT).allocated, 10);
        assert_eq!(tree.sums(folders[0]).files, 0);
        relocate(&mut tree, inside, from, None).unwrap();
        assert_eq!(tree.find(from), Some(id));
        // Or it isn't.
        let outside = Path::new("/home/f");
        relocate(&mut tree, from, outside, None).unwrap();
        assert_eq!(tree.sums(ROOT).allocated, 0);
        assert_eq!(relocate(&mut tree, outside, from, None), None);
        relocate(&mut tree, outside, from, Some(id)).unwrap();
        assert_eq!(tree.sums(folders[0]).allocated, 10);
    }
}
