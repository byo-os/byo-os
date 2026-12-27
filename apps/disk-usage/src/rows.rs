//! What is in the list: the folders that are open, with what is in them.

use std::cmp::Ordering;
use std::collections::HashSet;

use byo_kit::find::compare_names;

use crate::tree::{Id, Measure, ROOT, Tree};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Name,
    Size,
    Files,
}

impl Sort {
    pub fn name(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Size => "size",
            Self::Files => "files",
        }
    }

    /// The share is that of the size.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "name" => Some(Self::Name),
            "size" | "share" => Some(Self::Size),
            "files" => Some(Self::Files),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Order {
    pub sort: Sort,
    pub is_down: bool,
    pub measure: Measure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub id: Id,
    pub depth: u16,
}

/// What is in a folder, in the order of the list
fn sorted(tree: &Tree, folder: Id, order: Order) -> Vec<Id> {
    let by_size = |a: &Id, b: &Id| {
        tree.size(*a, order.measure)
            .cmp(&tree.size(*b, order.measure))
    };
    let by_name = |a: &Id, b: &Id| {
        let text = |id: Id| String::from_utf8_lossy(tree.name(id));
        compare_names(&text(*a), &text(*b))
    };
    let mut all: Vec<Id> = tree.children(folder).collect();
    all.sort_by(|a, b| {
        let first = match order.sort {
            Sort::Name => Ordering::Equal,
            Sort::Size => by_size(a, b),
            Sort::Files => {
                let files = |id: &Id| tree.sums(*id).files;
                files(a).cmp(&files(b)).then_with(|| by_size(a, b))
            }
        };
        let first = if order.is_down {
            first.reverse()
        } else {
            first
        };
        // Equal ones go by their names from A to Z, whichever way the others go.
        first.then_with(|| match order.sort == Sort::Name && order.is_down {
            true => by_name(b, a),
            false => by_name(a, b),
        })
    });
    all
}

pub fn rows(tree: &Tree, open: &HashSet<Id>, order: Order) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut waiting = vec![Row { id: ROOT, depth: 0 }];
    while let Some(row) = waiting.pop() {
        rows.push(row);
        if open.contains(&row.id) {
            let depth = row.depth.saturating_add(1);
            let inside = sorted(tree, row.id, order).into_iter().rev();
            waiting.extend(inside.map(|id| Row { id, depth }));
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::Kind;
    use crate::tree::Entry;
    use crate::tree::tests::{add, file};

    #[test]
    fn in_order() {
        let mut tree = Tree::new("/x".into());
        let one = |size| file(Kind::Other, size);
        let all = [
            ("b2", one(5)),
            ("b10", one(5)),
            ("a", Entry::folder()),
            ("c", one(9)),
        ];
        let folders = add(&mut tree, ROOT, &all);
        add(&mut tree, folders[0], &[("in", one(3)), ("too", one(4))]);
        let names = |open: &[Id], sort, is_down| {
            let order = Order {
                sort,
                is_down,
                measure: Measure::Allocated,
            };
            let rows = rows(&tree, &open.iter().copied().collect(), order);
            let names = rows
                .iter()
                .map(|r| format!("{}{}", r.depth, tree.title(r.id)));
            names.collect::<Vec<_>>().join(" ")
        };
        let a = folders[0];
        assert_eq!(names(&[], Sort::Size, true), "0x");
        assert_eq!(names(&[ROOT], Sort::Size, true), "0x 1c 1a 1b2 1b10");
        assert_eq!(
            names(&[ROOT, a], Sort::Name, false),
            "0x 1a 2in 2too 1b2 1b10 1c"
        );
        assert_eq!(
            names(&[ROOT, a], Sort::Name, true),
            "0x 1c 1b10 1b2 1a 2too 2in"
        );
        assert_eq!(names(&[ROOT], Sort::Files, true), "0x 1a 1c 1b2 1b10");
        // What isn't shown stays open.
        assert_eq!(names(&[a], Sort::Size, true), "0x");
    }
}
