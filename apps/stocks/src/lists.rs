//! The lists that someone has made. They are in a file, and changes can be undone.

use std::path::PathBuf;
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::item::{Id, Item};
use byo_kit::{tr_later, tr_now};

/// How many changes can be undone
const MOST: usize = 50;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct List {
    pub name: String,
    pub items: Vec<Item>,
}

/// The name of the list that is there from the start, which is translated where it is shown
// Translators: Shares and funds that someone follows
const FIRST: &str = tr_later!("Watchlist");

impl List {
    pub fn title(&self) -> &str {
        match &*self.name {
            FIRST => tr_now!(FIRST),
            name => name,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct All {
    lists: Vec<List>,
    shown: usize,
}

impl Default for All {
    fn default() -> Self {
        let first = List {
            name: FIRST.into(),
            items: Vec::new(),
        };
        Self {
            lists: vec![first],
            shown: 0,
        }
    }
}

pub struct Lists {
    path: Option<PathBuf>,
    all: All,
    undo: Vec<All>,
    redo: Vec<All>,
}

impl Lists {
    pub fn load(path: PathBuf) -> Self {
        let all = match fs::read(&path) {
            Ok(data) => serde_json::from_slice::<All>(&data)
                .inspect_err(|e| {
                    // It isn't written over, as someone may want to look at it.
                    tracing::error!("can't read the lists: {e}");
                    let _ = fs::rename(&path, path.with_extension("broken"));
                })
                .ok(),
            Err(_) => None,
        };
        let mut all = all.filter(|a| !a.lists.is_empty()).unwrap_or_default();
        all.shown = all.shown.min(all.lists.len() - 1);
        Self {
            path: Some(path),
            all,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            path: None,
            all: All::default(),
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    fn save(&self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        byo_kit::files::store(path, serde_json::to_vec_pretty(&self.all)?)
    }

    fn change(&mut self, f: impl FnOnce(&mut All)) -> io::Result<()> {
        let old = self.all.clone();
        f(&mut self.all);
        if self.all == old {
            return Ok(());
        }
        self.redo.clear();
        self.undo.push(old);
        if self.undo.len() > MOST {
            self.undo.remove(0);
        }
        self.save()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.all.lists.iter().map(List::title)
    }

    pub fn count(&self) -> usize {
        self.all.lists.len()
    }

    /// Which one is shown
    pub fn at(&self) -> usize {
        self.all.shown
    }

    pub fn shown(&self) -> &List {
        &self.all.lists[self.all.shown]
    }

    pub fn items(&self) -> &[Item] {
        &self.shown().items
    }

    pub fn has(&self, id: &Id) -> bool {
        self.items().iter().any(|i| i.is(id))
    }

    /// Show another one, which isn't something to undo.
    pub fn go(&mut self, at: usize) -> io::Result<()> {
        if at >= self.count() || at == self.at() {
            return Ok(());
        }
        self.all.shown = at;
        self.save()
    }

    pub fn add(&mut self, item: Item) -> io::Result<()> {
        if self.has(&item.id()) {
            return Ok(());
        }
        self.change(|all| all.lists[all.shown].items.push(item))
    }

    pub fn remove(&mut self, id: &Id) -> io::Result<()> {
        self.change(|all| all.lists[all.shown].items.retain(|i| !i.is(id)))
    }

    /// Put the one at `from` to the place `to`.
    pub fn arrange(&mut self, from: usize, to: usize) -> io::Result<()> {
        if from.max(to) >= self.items().len() {
            return Ok(());
        }
        self.change(|all| {
            let items = &mut all.lists[all.shown].items;
            let item = items.remove(from);
            items.insert(to, item);
        })
    }

    /// Make another list, and show it.
    pub fn new_list(&mut self, name: &str) -> io::Result<()> {
        self.change(|all| {
            all.lists.push(List {
                name: name.to_owned(),
                items: Vec::new(),
            });
            all.shown = all.lists.len() - 1;
        })
    }

    pub fn rename(&mut self, name: &str) -> io::Result<()> {
        self.change(|all| name.clone_into(&mut all.lists[all.shown].name))
    }

    /// Delete the list that is shown. There is always one left.
    pub fn delete_list(&mut self) -> io::Result<()> {
        if self.count() < 2 {
            return Ok(());
        }
        self.change(|all| {
            all.lists.remove(all.shown);
            all.shown = all.shown.min(all.lists.len() - 1);
        })
    }

    pub fn can(&self, is_undo: bool) -> bool {
        let from = if is_undo { &self.undo } else { &self.redo };
        !from.is_empty()
    }

    /// Undo the last change, or do again what was undone.
    pub fn back(&mut self, is_undo: bool) -> io::Result<()> {
        let (from, to) = match is_undo {
            true => (&mut self.undo, &mut self.redo),
            false => (&mut self.redo, &mut self.undo),
        };
        let Some(all) = from.pop() else {
            return Ok(());
        };
        to.push(std::mem::replace(&mut self.all, all));
        self.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::Folder;
    use crate::item::Kind;

    fn item(symbol: &str) -> Item {
        Item {
            kind: Kind::Shares,
            symbol: symbol.into(),
            short: symbol.into(),
            name: symbol.into(),
            currency: "USD".into(),
        }
    }

    fn symbols(lists: &Lists) -> String {
        lists.items().iter().map(|i| &*i.symbol).collect()
    }

    #[test]
    fn changes() {
        let folder = Folder::new();
        let path = folder.0.join("lists.json");
        let mut lists = Lists::load(path.clone());
        for symbol in ["A", "B", "C", "A"] {
            lists.add(item(symbol)).unwrap();
        }
        assert_eq!(symbols(&lists), "ABC");
        lists.arrange(0, 2).unwrap();
        assert_eq!(symbols(&lists), "BCA");
        lists.remove(&item("C").id()).unwrap();
        assert_eq!(symbols(&lists), "BA");
        lists.back(true).unwrap();
        lists.back(true).unwrap();
        assert_eq!(symbols(&lists), "ABC");
        lists.back(false).unwrap();
        assert_eq!(symbols(&lists), "BCA");
        assert!(lists.can(true) && lists.can(false));
        lists.new_list("Other").unwrap();
        assert!(!lists.can(false) && lists.items().is_empty());
        assert_eq!(Lists::load(path.clone()).shown().name, "Other");
        lists.delete_list().unwrap();
        lists.delete_list().unwrap();
        assert_eq!((lists.count(), symbols(&lists).as_str()), (1, "BCA"));
        fs::write(&path, "{").unwrap();
        assert!(Lists::load(path).items().is_empty());
        assert!(folder.0.join("lists.broken").exists());
    }
}
