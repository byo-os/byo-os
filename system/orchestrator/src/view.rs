//! What an observer sees of the object tree.
//!
//! An observer subscribes to some types and gets a tree of just those objects.
//! Claimed objects are replaced by their daemon's expansion, app content appears
//! in the slots of that expansion, and anything not observed is skipped, with its
//! children taking its place.
//!
//! [`View`] remembers which objects the observer has. After a change,
//! [`View::update`] works out what the observer should have now, but only around
//! the parts that changed, and returns commands for the difference. Since the
//! commands always lead from what it has to what it should have, an observer that
//! was there from the start ends up with the same tree as one that joins later.

use std::collections::{HashMap, HashSet};

use byo::parser::MAX_DEPTH;
use byo::protocol::{Command, Prop};

use crate::firewall::Access;
use crate::id::QualifiedId;
use crate::state::{Changes, Kind, Object, ObjectTree, Touch};
use crate::texts::{TEXT, is_text};

/// How many objects that an observer doesn't have can be around one that it has. This is recursive.
const MAX_HIDDEN: usize = 1024;

/// An object the observer has.
#[derive(Debug)]
struct Shown {
    kind: String,
    parent: Option<QualifiedId>,
    children: Vec<QualifiedId>,
}

/// Objects whose current props are already in the output, and whether they were
/// created there, with everything in them.
type Sent = HashMap<QualifiedId, bool>;

/// One observer's view of the tree.
#[derive(Debug, Default)]
pub struct View {
    types: HashSet<String>,
    shown: HashMap<QualifiedId, Shown>,
    roots: Vec<QualifiedId>,
    /// It has been built for the types that there are now.
    is_settled: bool,
    /// What says that it doesn't see the objects of some, such as `deny observe @shown to passwords`
    access: Option<Access>,
}

impl View {
    pub fn types(&self) -> &HashSet<String> {
        &self.types
    }

    pub fn observe(&mut self, name: &str) {
        self.types.insert(name.to_owned());
        self.is_settled = false;
    }

    pub fn unobserve(&mut self, name: &str) {
        self.types.remove(name);
        self.is_settled = false;
    }

    /// Other rules hold for it. Returns whether it may have to be built again.
    pub fn set_access(&mut self, access: &Access) -> bool {
        let new = access.has_hidden().then(|| access.clone());
        let is_other = new.is_some() || self.access.is_some();
        self.access = new;
        self.is_settled &= !is_other;
        is_other
    }

    /// Whether the rules keep an object from it, because of whose it is
    fn is_hidden(&self, id: &QualifiedId, object: &Object) -> bool {
        let kind = object.kind.as_type();
        let hides = |access: &Access| kind.is_some_and(|k| access.hides(k, id.client()));
        self.access.as_ref().is_some_and(hides)
    }

    /// Whether it has to be updated if these types are concerned, see [`ObjectTree::concerned`].
    pub fn concerns(&self, kinds: &HashSet<&str>) -> bool {
        !self.is_settled || self.types.iter().any(|t| kinds.contains(t.as_str()))
    }

    /// Commands that take away what the observer has of some types, with what is in it.
    pub fn forget(&mut self, types: &[String]) -> Vec<Command> {
        let shown = self.shown.iter().filter(|(_, s)| types.contains(&s.kind));
        let mut ids: Vec<_> = shown.map(|(id, _)| id.clone()).collect();
        ids.sort();
        let mut out = Vec::new();
        for id in ids {
            self.destroy(&id, &mut out);
        }
        out
    }

    /// Commands that build the whole view from nothing.
    pub fn reset(&mut self, tree: &ObjectTree) -> Vec<Command> {
        self.shown.clear();
        self.roots.clear();
        self.is_settled = true;
        let mut out = Vec::new();
        self.update_roots(tree, &mut Sent::new(), &mut out);
        out
    }

    /// Commands that bring the observer up to date after `changes`.
    pub fn update(&mut self, tree: &ObjectTree, changes: &Changes) -> Vec<Command> {
        let mut out = Vec::new();

        // Objects that were destroyed and are there again are new ones, which
        // must not inherit anything from the old. Every place that shows part of
        // the old subtree is about to be updated, so forgetting it is enough.
        for removed in &changes.removed {
            if tree.get(&removed.id).is_some() {
                self.destroy(&removed.id, &mut out);
            }
        }

        // Find the objects whose child list may be different. Go top-down: when
        // an object is placed, everything above it is then final, so it can't
        // end up inside itself along the way.
        let mut root_changed = false;
        let mut parents: Vec<(usize, Option<QualifiedId>)> = Vec::new();
        let mut visit = |id: &QualifiedId| match self.anchor(tree, id) {
            Anchor::Hidden => {}
            Anchor::Root => root_changed = true,
            Anchor::Object(depth, id) => parents.push((depth, Some(id))),
        };
        for id in &changes.structure {
            let Some(id) = id else { continue };
            if tree.get(id).is_none() {
                continue;
            }
            visit(id);
            // What an app puts in a control shows up in the control's slots.
            let mut content_of = Some(id);
            if let Some(obj) = tree.get(id)
                && let Kind::Slot(_) = obj.kind
            {
                content_of = obj.parent.as_ref();
            }
            for (slot, _) in content_of.map_or(Vec::new(), |id| tree.placeholders(id)) {
                visit(slot);
            }
        }
        if changes.structure.contains(&None) || root_changed {
            parents.push((0, None));
        }
        parents.sort();
        parents.dedup();

        let mut sent = Sent::new();
        let mut dropped: Vec<(Option<QualifiedId>, Vec<QualifiedId>)> = Vec::new();
        for (_, id) in &parents {
            let Some(id) = id else {
                let old = self.roots.clone();
                self.update_roots(tree, &mut sent, &mut out);
                dropped.push((None, not_in(old, &self.roots)));
                continue;
            };
            if let Some(shown) = self.shown.get(id)
                && !sent.get(id).is_some_and(|created| *created)
            {
                let old = shown.children.clone();
                self.update_children(tree, id, &old, changes, &mut sent, &mut out);
                let new = self.shown.get(id).map_or(&[][..], |s| &s.children);
                dropped.push((Some(id.clone()), not_in(old, new)));
            }
        }

        // Props that haven't been sent along with the above.
        for id in changes.touched.keys() {
            if self.shown.contains_key(id) && !sent.contains_key(id) {
                out.extend(self.props_command(tree, id, changes));
            }
        }

        // Whatever was not moved elsewhere is gone.
        for (parent, old) in dropped {
            for id in old {
                let still_there = match &parent {
                    None => self.roots.contains(&id),
                    // The parent itself may be gone by now.
                    Some(p) => self.shown.get(p).is_none_or(|s| s.children.contains(&id)),
                };
                if !still_there && self.shown.get(&id).is_some_and(|s| s.parent == parent) {
                    self.destroy(&id, &mut out);
                }
            }
        }
        out
    }

    /// Bring the top-level objects up to date. There is no way to say where a
    /// top-level object goes, so new ones are always last.
    fn update_roots(&mut self, tree: &ObjectTree, sent: &mut Sent, out: &mut Vec<Command>) {
        let mut target = Vec::new();
        for id in tree.roots() {
            if tree.get(id).is_some_and(|o| self.is_only_for_others(o)) {
                continue;
            }
            self.flatten(tree, id, 0, &mut target);
        }
        let wanted: HashSet<&QualifiedId> = target.iter().collect();
        self.roots.retain(|id| wanted.contains(id));
        for id in target {
            match self.shown.get(&id) {
                Some(shown) if shown.parent.is_none() => continue,
                // Nor is there a way to move an object to the top level.
                Some(_) => self.destroy(&id, out),
                None => {}
            }
            self.create(tree, &id, None, sent, out);
            self.roots.push(id);
        }
    }

    /// Bring the children of an object up to date.
    fn update_children(
        &mut self,
        tree: &ObjectTree,
        id: &QualifiedId,
        old: &[QualifiedId],
        changes: &Changes,
        sent: &mut Sent,
        out: &mut Vec<Command>,
    ) {
        let target = self.children(tree, id, self.level(id));
        if target == old {
            return;
        }
        let old_set: HashSet<&QualifiedId> = old.iter().collect();
        let target_set: HashSet<&QualifiedId> = target.iter().collect();
        let in_order = target
            .iter()
            .filter(|c| old_set.contains(c))
            .eq(old.iter().filter(|c| target_set.contains(c)));

        // Mention only as many existing children as it takes to show where the
        // new ones go. See `byo::tree::arrange_children` for the rules.
        let mut block = Vec::new();
        let mut mentioned: Option<&QualifiedId> = None;
        let mut previous: Option<&QualifiedId> = None;
        let mut leading = false;
        let last_old = target.iter().rposition(|c| old_set.contains(c));
        for (i, child) in target.iter().enumerate() {
            if old_set.contains(child) {
                if !in_order || leading {
                    block.push(self.mention(child));
                    mentioned = Some(child);
                    leading = false;
                }
            } else {
                let appending = last_old.is_none_or(|last| last < i);
                match previous {
                    // Nothing before it: it goes before the next one mentioned.
                    None => leading = !appending,
                    Some(p) if mentioned != Some(p) && !(appending && mentioned.is_none()) => {
                        block.push(self.mention(p));
                    }
                    _ => {}
                }
                self.place(tree, child, id, sent, &mut block);
                mentioned = Some(child);
            }
            previous = Some(child);
        }
        self.shown.get_mut(id).unwrap().children = target;

        if !block.is_empty() {
            let command = self
                .props_command(tree, id, changes)
                .unwrap_or_else(|| self.mention(id));
            sent.insert(id.clone(), false);
            out.push(command);
            out.push(Command::Push { slot: None });
            out.append(&mut block);
            out.push(Command::Pop);
        }
    }

    /// Put an object inside `parent`: move it if the observer has it, else create it.
    fn place(
        &mut self,
        tree: &ObjectTree,
        id: &QualifiedId,
        parent: &QualifiedId,
        sent: &mut Sent,
        out: &mut Vec<Command>,
    ) {
        let Some(shown) = self.shown.get_mut(id) else {
            return self.create(tree, id, Some(parent), sent, out);
        };
        let old_parent = shown.parent.replace(parent.clone());
        let siblings = match &old_parent {
            Some(p) => self.shown.get_mut(p).map(|s| &mut s.children),
            None => Some(&mut self.roots),
        };
        if let Some(siblings) = siblings {
            siblings.retain(|s| s != id);
        }
        // The children are updated separately, if they changed.
        sent.insert(id.clone(), false);
        out.push(upsert(tree, id, tree.get(id).expect("shown objects exist")));
    }

    fn create(
        &mut self,
        tree: &ObjectTree,
        id: &QualifiedId,
        parent: Option<&QualifiedId>,
        sent: &mut Sent,
        out: &mut Vec<Command>,
    ) {
        let obj = tree.get(id).expect("only existing objects are shown");
        out.push(upsert(tree, id, obj));
        sent.insert(id.clone(), true);
        let level = parent.map_or(0, |p| self.level(p) + 1);
        let children = self.children(tree, id, level);
        self.shown.insert(
            id.clone(),
            Shown {
                kind: obj.kind.as_type().unwrap_or_default().to_owned(),
                parent: parent.cloned(),
                children: children.clone(),
            },
        );
        if !children.is_empty() {
            out.push(Command::Push { slot: None });
            for child in &children {
                self.place(tree, child, id, sent, out);
            }
            out.push(Command::Pop);
        }
    }

    /// Destroy an object the observer has, and forget everything inside it.
    fn destroy(&mut self, id: &QualifiedId, out: &mut Vec<Command>) {
        let Some(shown) = self.shown.get(id) else {
            return;
        };
        out.push(Command::Destroy {
            kind: shown.kind.as_str().into(),
            id: id.as_str().into(),
        });
        match shown.parent.clone() {
            Some(p) => {
                if let Some(p) = self.shown.get_mut(&p) {
                    p.children.retain(|c| c != id);
                }
            }
            None => self.roots.retain(|c| c != id),
        }
        let mut stack = vec![id.clone()];
        while let Some(id) = stack.pop() {
            if let Some(shown) = self.shown.remove(&id) {
                stack.extend(shown.children);
            }
        }
    }

    /// Name an object without changing it.
    fn mention(&self, id: &QualifiedId) -> Command {
        Command::Patch {
            kind: self.shown[id].kind.as_str().into(),
            id: id.as_str().into(),
            props: Vec::new(),
        }
    }

    /// The command that passes on how an object's props were touched.
    fn props_command(
        &self,
        tree: &ObjectTree,
        id: &QualifiedId,
        changes: &Changes,
    ) -> Option<Command> {
        let obj = tree.get(id)?;
        match changes.touched.get(id)? {
            Touch::Replace => Some(upsert(tree, id, obj)),
            Touch::Patch(names) => Some(Command::Patch {
                kind: self.shown[id].kind.as_str().into(),
                id: id.as_str().into(),
                props: names
                    .iter()
                    .map(|name| match obj.props.get(name) {
                        Some(value) => tree.said_one(name, value),
                        None => Prop::remove(name.as_str()),
                    })
                    .collect(),
            }),
        }
    }

    // -- Mapping the tree to what is shown ------------------------------------

    /// How many objects are around one that the observer has
    fn level(&self, id: &QualifiedId) -> usize {
        let up = |id: &QualifiedId| self.shown.get(id).and_then(|s| s.parent.as_ref());
        let around = std::iter::successors(up(id), |id| up(id));
        around.take(MAX_DEPTH).count()
    }

    /// The children an observed object should have, at a level.
    fn children(&self, tree: &ObjectTree, id: &QualifiedId, level: usize) -> Vec<QualifiedId> {
        let mut out = Vec::new();
        // What daemons draw around things adds up, but observers can't read more.
        if level + 1 >= MAX_DEPTH {
            tracing::warn!("{id} is too deep, so what is in it isn't shown");
            return out;
        }
        for child in &tree
            .get(id)
            .expect("only existing objects are shown")
            .children
        {
            self.flatten(tree, child, 0, &mut out);
        }
        out
    }

    /// Collect the topmost observed objects that `id` stands for.
    fn flatten(
        &self,
        tree: &ObjectTree,
        id: &QualifiedId,
        level: usize,
        out: &mut Vec<QualifiedId>,
    ) {
        let Some(obj) = tree.get(id).filter(|_| level < MAX_HIDDEN) else {
            return;
        };
        if self.is_hidden(id, obj) {
            return;
        }
        match &obj.kind {
            Kind::Slot(name) if tree.is_placeholder(obj) => {
                if let Some(source) = tree.filled_by(id, obj) {
                    for child in tree.slot_content(source, name) {
                        self.flatten(tree, child, level + 1, out);
                    }
                    return;
                }
            }
            Kind::Type(_) if let Some(expansion) = &obj.expansion => {
                for root in &expansion.roots {
                    self.flatten(tree, root, level + 1, out);
                }
                return;
            }
            Kind::Type(name) if self.types.contains(name) => {
                out.push(id.clone());
                return;
            }
            _ => {}
        }
        for child in &obj.children {
            self.flatten(tree, child, level + 1, out);
        }
    }

    /// A `t` at the top level isn't shown. What a daemon draws for it is what others refer to.
    fn is_only_for_others(&self, root: &Object) -> bool {
        is_text(root) && !self.types.contains(TEXT)
    }

    /// Find the observed object under which a change to `id`'s children shows.
    fn anchor(&self, tree: &ObjectTree, id: &QualifiedId) -> Anchor {
        let mut found: Option<QualifiedId> = None;
        let mut depth = 0;
        let mut id = id.clone();
        loop {
            let obj = tree.get(&id).expect("parents exist");
            if self.is_hidden(&id, obj) {
                return Anchor::Hidden;
            }
            if found.is_none()
                && obj.expansion.is_none()
                && obj.kind.as_type().is_some_and(|k| self.types.contains(k))
            {
                found = Some(id.clone());
                depth = 0;
            }
            depth += 1;
            let Some(parent_id) = &obj.parent else {
                if self.is_only_for_others(obj) {
                    return Anchor::Hidden;
                }
                break;
            };
            let parent = tree.get(parent_id).expect("parents exist");

            let in_expansion = obj.scope.as_ref() == Some(parent_id);
            if parent.expansion.is_some() && !in_expansion {
                // Content for a slot, which is wherever the daemon put it.
                let name = match &obj.kind {
                    Kind::Slot(name) => name,
                    Kind::Type(_) => "_",
                };
                match tree.placeholder(parent_id, name) {
                    Some(slot) => id = slot.clone(),
                    None => return Anchor::Hidden,
                }
                // Look at the placeholder's surroundings, not the placeholder:
                // it is filled with the content we came from.
                continue;
            }
            if let Kind::Slot(_) = parent.kind
                && tree.is_placeholder(parent)
                && tree.filled_by(parent_id, parent).is_some()
            {
                return Anchor::Hidden; // Unused fallback.
            }
            id = parent_id.clone();
        }
        match found {
            Some(id) => Anchor::Object(depth, id),
            None => Anchor::Root,
        }
    }
}

enum Anchor {
    Hidden,
    Root,
    /// The object, and how deep it is.
    Object(usize, QualifiedId),
}

/// Those of `old` that aren't in `new`
fn not_in(old: Vec<QualifiedId>, new: &[QualifiedId]) -> Vec<QualifiedId> {
    if old == new {
        return Vec::new();
    }
    let new: HashSet<&QualifiedId> = new.iter().collect();
    old.into_iter().filter(|id| !new.contains(id)).collect()
}

fn upsert(tree: &ObjectTree, id: &QualifiedId, obj: &Object) -> Command {
    Command::Upsert {
        kind: obj.kind.as_type().unwrap_or_default().into(),
        id: id.as_str().into(),
        props: tree.said(&obj.props),
    }
}
