//! The object tree: the single source of truth for what every client has made.
//!
//! Each object holds its reduced props: the latest `+` merged with every later
//! `@`. Two kinds of children are kept strictly apart:
//!
//! - [`Object::children`] are what the object's *creator* put inside it,
//!   including `::name { ... }` slot blocks.
//! - [`Object::expansion`] is how a *daemon* renders the object.
//!
//! Neither is ever rewritten to look like the other. What an observer should
//! see (expansions in place of claimed objects, app content in the daemon's
//! slots) is computed from the tree by [`crate::view`], so it can't drift.
//!
//! Every mutation is recorded in [`Changes`], which tells the view what to
//! recompute and the router which processes to notify.

use std::collections::{HashMap, HashSet};

use indexmap::{IndexMap, IndexSet};

use byo::protocol::{ANON, Command, Prop};
use byo::tree::{PropValue, arrange_children, props_to_map};

use crate::device::{Device, said_by};
use crate::id::{QualifiedId, anonymous_expansion_id, anonymous_id};
use crate::process::ProcessId;

pub type Props = IndexMap<String, PropValue>;

/// Deepest nesting of objects through `children`. Trees are walked
/// recursively, here and in observers, so clients must not control the depth.
pub const MAX_DEPTH: usize = 256;

/// What an object is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// A regular object of the named type.
    Type(String),
    /// A `::name { ... }` block. Whether it provides content or is a placeholder
    /// for content depends on where it is; see [`ObjectTree::is_placeholder`].
    Slot(String),
}

impl Kind {
    pub fn as_type(&self) -> Option<&str> {
        match self {
            Kind::Type(name) => Some(name),
            Kind::Slot(_) => None,
        }
    }
}

/// A daemon's rendering of an object.
#[derive(Debug, Clone)]
pub struct Expansion {
    pub daemon: ProcessId,
    pub roots: Vec<QualifiedId>,
    /// What the daemon thinks that the object is on
    pub device: Device,
}

#[derive(Debug, Clone)]
pub struct Object {
    pub kind: Kind,
    pub props: Props,
    /// The process that created the object.
    pub owner: ProcessId,
    pub parent: Option<QualifiedId>,
    pub children: Vec<QualifiedId>,
    pub expansion: Option<Expansion>,
    /// The object whose expansion this one was written in, if any. Its slot
    /// placeholders refer to that object's content.
    pub scope: Option<QualifiedId>,
}

/// How an object's props were touched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Touch {
    /// All props were set (`+`).
    Replace,
    /// Only the named props were set or removed.
    Patch(IndexSet<String>),
}

/// An object that was removed from the tree.
#[derive(Debug, Clone)]
pub struct Removed {
    pub id: QualifiedId,
    pub kind: Kind,
    pub owner: ProcessId,
    /// The daemon that was rendering it.
    pub daemon: Option<ProcessId>,
}

/// Everything that happened to the tree since the last flush.
#[derive(Debug, Default)]
pub struct Changes {
    /// Objects whose children or expansion changed. `None` is the top level.
    pub structure: HashSet<Option<QualifiedId>>,
    /// Objects whose props were touched, even if the values are the same: an
    /// observer may have changed its own copy (e.g. a scroll position), so an
    /// explicit assignment must reach it.
    pub touched: IndexMap<QualifiedId, Touch>,
    pub created: Vec<QualifiedId>,
    pub removed: Vec<Removed>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.structure.is_empty() && self.touched.is_empty() && self.removed.is_empty()
    }

    /// Add what has happened after that.
    pub fn merge(&mut self, later: &Self) {
        self.structure.extend(later.structure.iter().cloned());
        for (id, touch) in &later.touched {
            self.touch(id, touch.clone());
        }
        self.created.extend(later.created.iter().cloned());
        self.removed.extend(later.removed.iter().cloned());
    }

    pub fn touch(&mut self, id: &QualifiedId, touch: Touch) {
        match (self.touched.get_mut(id), touch) {
            (Some(Touch::Patch(names)), Touch::Patch(more)) => names.extend(more),
            (Some(Touch::Replace), _) => {}
            (_, touch) => {
                self.touched.insert(id.clone(), touch);
            }
        }
    }
}

/// Who is sending a batch of commands, and what they may do.
#[derive(Debug, Clone, Copy)]
pub struct Author<'a> {
    pub pid: ProcessId,
    pub name: &'a str,
    /// May modify objects of other clients (services inside the orchestrator).
    pub privileged: bool,
}

impl Author<'_> {
    /// Qualify an ID, if the author may modify the object it names.
    pub fn own_id(&self, id: &str) -> Option<QualifiedId> {
        let qid = match id.split_once(':') {
            None => QualifiedId::new(self.name, id),
            Some(_) => QualifiedId::parse(id)?,
        };
        let valid = !qid.local_id().is_empty() && !qid.local_id().contains(':');
        (valid && (self.privileged || qid.client() == self.name)).then_some(qid)
    }
}

/// An open `{ ... }` block.
struct Block {
    /// The object the block belongs to; `None` if its contents are ignored.
    target: Option<QualifiedId>,
    /// Children mentioned so far, and whether they were just added.
    mentioned: Vec<(QualifiedId, bool)>,
    /// The name, if this is a slot block.
    slot: Option<String>,
    empty: bool,
}

impl Block {
    fn new(target: Option<QualifiedId>, slot: Option<String>) -> Self {
        Self {
            target,
            mentioned: Vec::new(),
            slot,
            empty: true,
        }
    }
}

#[derive(Debug, Default)]
pub struct ObjectTree {
    objects: HashMap<QualifiedId, Object>,
    /// Objects without a parent, in creation order.
    roots: Vec<QualifiedId>,
    next_anonymous: u64,
    /// What was in an expansion and is gone, more or less the oldest first. A daemon may draw a control once more
    /// before it knows that nobody has it any longer. That would be on the desktop then.
    drawn: IndexSet<QualifiedId>,
    /// Those of the type `screen`, and those that say what they are on
    screens: IndexSet<QualifiedId>,
    saying_device: HashSet<QualifiedId>,
    /// Those with references to texts, see [`crate::texts`]
    referring: HashSet<QualifiedId>,
}

/// How many of those are remembered. The next few moments count, so that is plenty.
const DRAWN: usize = 20_000;

impl ObjectTree {
    /// The object that `id` was drawn for, as a client sees it that has made that object, or
    /// something around it. `None` if it isn't in an expansion, or the client has made it.
    pub fn drawn_for(&self, id: &QualifiedId, client: ProcessId) -> Option<QualifiedId> {
        let mut drawn_for = None;
        let mut id = id.clone();
        loop {
            let object = self.objects.get(&id)?;
            if object.owner == client {
                return drawn_for;
            }
            id = match &object.scope {
                Some(source) => drawn_for.insert(source.clone()).clone(),
                None => object.parent.clone()?,
            };
        }
    }

    pub fn get(&self, id: &QualifiedId) -> Option<&Object> {
        self.objects.get(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&QualifiedId, &Object)> {
        self.objects.iter()
    }

    pub fn roots(&self) -> &[QualifiedId] {
        &self.roots
    }

    pub fn screens(&self) -> impl Iterator<Item = (&QualifiedId, &Object)> {
        let all = self.screens.iter();
        all.filter_map(|id| Some((id, self.objects.get(id)?)))
    }

    /// Those that say what they and all that is in them are on
    pub fn saying_device(&self) -> impl Iterator<Item = &Object> {
        self.saying_device.iter().filter_map(|id| self.get(id))
    }

    /// Those with a `$t(…)` in their props
    pub fn referring(&self) -> impl Iterator<Item = &QualifiedId> {
        self.referring.iter()
    }

    /// Note whether an object whose props have changed is one of these.
    fn note_props(&mut self, id: &QualifiedId) {
        let Some(object) = self.objects.get(id) else {
            return;
        };
        if object.kind.as_type() == Some("screen") {
            self.screens.insert(id.clone());
        }
        if said_by(object).is_some() {
            self.saying_device.insert(id.clone());
        } else {
            self.saying_device.remove(id);
        }
        if crate::texts::refers(&object.props) {
            self.referring.insert(id.clone());
        } else {
            self.referring.remove(id);
        }
    }

    /// Remember what a daemon was told that an object is on.
    pub fn set_device(&mut self, id: &QualifiedId, device: Device) {
        let object = self.objects.get_mut(id);
        if let Some(expansion) = object.and_then(|o| o.expansion.as_mut()) {
            expansion.device = device;
        }
    }

    /// The types of all objects that observers may see differently after these changes: those that
    /// changed, and all that is in something whose children did. What is somewhere else isn't among
    /// them, so whoever observes none of them has nothing to update.
    pub fn concerned<'a>(&'a self, changes: &'a Changes) -> HashSet<&'a str> {
        let removed = changes.removed.iter().map(|r| &r.kind);
        let touched = changes.touched.keys().filter_map(|id| self.objects.get(id));
        let mut kinds: HashSet<&str> = removed
            .chain(touched.map(|o| &o.kind))
            .filter_map(Kind::as_type)
            .collect();

        let region = self.region(changes, &[]);
        let region = region.into_iter().filter_map(|id| self.objects.get(id));
        kinds.extend(region.filter_map(|o| o.kind.as_type()));
        kinds
    }

    /// The objects at the top level that these changes are in
    pub fn tops(&self, changes: &Changes) -> HashSet<QualifiedId> {
        let ids = changes.structure.iter().flatten().chain(&changes.created);
        let ids = ids.chain(changes.touched.keys());
        let top = |id: &QualifiedId| {
            let mut id = self.objects.get_key_value(id)?.0;
            while let Some(parent) = &self.objects.get(id)?.parent {
                id = parent;
            }
            Some(id.clone())
        };
        ids.filter_map(top).collect()
    }

    /// All that is in something whose children have changed, or in one of `others`, as observers see it
    pub fn region<'a>(
        &'a self,
        changes: &'a Changes,
        others: &[&'a QualifiedId],
    ) -> HashSet<&'a QualifiedId> {
        let mut stack: Vec<&QualifiedId> = Vec::new();
        let changed = changes.structure.iter().flatten().chain(&changes.created);
        for id in changed.chain(others.iter().copied()) {
            let Some(obj) = self.objects.get(id) else {
                continue;
            };
            stack.push(id);
            // In an expansion, there may be content of the object that it is for.
            stack.extend(&obj.scope);
            // What is in a slot is shown somewhere in that expansion.
            if let Kind::Slot(_) = obj.kind {
                stack.extend(&obj.parent);
            }
        }
        let mut seen: HashSet<&QualifiedId> = HashSet::new();
        while let Some(id) = stack.pop() {
            let Some(obj) = self.objects.get(id).filter(|_| seen.insert(id)) else {
                continue;
            };
            match &obj.kind {
                Kind::Type(_) => {}
                Kind::Slot(_) => stack.extend(&obj.scope),
            }
            stack.extend(&obj.children);
            stack.extend(obj.expansion.iter().flat_map(|e| &e.roots));
        }
        seen
    }

    /// The object whose content replaces a placeholder's fallback, if any.
    pub fn filled_by<'t>(&'t self, id: &QualifiedId, slot: &'t Object) -> Option<&'t QualifiedId> {
        let Kind::Slot(name) = &slot.kind else {
            return None;
        };
        let source = slot.scope.as_ref()?;
        let is_filled = !self.slot_content(source, name).is_empty();
        (is_filled && self.placeholder(source, name) == Some(id)).then_some(source)
    }

    // -- Applying commands ----------------------------------------------------

    /// Name the anonymous objects in a batch, so that from here on they behave
    /// like any other object.
    pub fn name_anonymous(&mut self, commands: &mut [Command]) {
        for cmd in commands {
            if let Command::Upsert { id, .. } = cmd
                && *id == ANON
            {
                *id = anonymous_id(self.next_anonymous).into();
                self.next_anonymous += 1;
            }
        }
    }

    /// Apply a client's object commands. Other commands are ignored.
    pub fn apply(&mut self, author: Author, commands: &[Command], changes: &mut Changes) {
        let mut blocks: Vec<Block> = Vec::new();
        // The object a following `{` belongs to.
        let mut last: Option<QualifiedId> = None;

        for cmd in commands {
            let ignored = blocks.last().is_some_and(|b| b.target.is_none());
            if !matches!(cmd, Command::Pop)
                && let Some(block) = blocks.last_mut()
            {
                block.empty = false;
            }
            match cmd {
                Command::Upsert { .. } | Command::Patch { .. } | Command::Destroy { .. }
                    if ignored =>
                {
                    last = None;
                }
                Command::Upsert { kind, id, props } => {
                    last = author.own_id(id);
                    let Some(qid) = last.clone() else {
                        tracing::warn!("{}: may not create or replace '{id}'", author.name);
                        continue;
                    };
                    let parent = blocks.last().and_then(|b| b.target.clone());
                    if parent.is_none() && self.drawn.contains(&qid) {
                        tracing::debug!("{}: '{id}' was in something that is gone", author.name);
                        last = None;
                        continue;
                    }
                    let scope = parent.as_ref().and_then(|p| self.own_scope(author, p));
                    let added = self.upsert(
                        &qid,
                        Kind::Type(kind.to_string()),
                        props_to_map(props),
                        author.pid,
                        parent.as_ref(),
                        scope.as_ref(),
                        changes,
                    );
                    match (added, blocks.last_mut()) {
                        (Some(new), Some(block)) => block.mentioned.push((qid, new)),
                        (Some(_), None) => {}
                        (None, _) => last = None,
                    }
                }
                Command::Patch { id, props, .. } => {
                    last = None;
                    let owned = author.own_id(id);
                    // An object of another client can still be named as the
                    // place to put one's own objects.
                    let Some(qid) = owned.clone().or_else(|| QualifiedId::parse(id)) else {
                        continue;
                    };
                    if !self.objects.contains_key(&qid) {
                        tracing::warn!("{}: @ on unknown object '{qid}'", author.name);
                        continue;
                    }
                    if owned.is_none() && self.is_closed(&qid) {
                        tracing::warn!("{}: may not put anything into '{qid}'", author.name);
                        continue;
                    }
                    if owned.is_some() {
                        self.patch(&qid, props, changes);
                    } else if !props.is_empty() {
                        tracing::warn!("{}: may not change props of '{qid}'", author.name);
                    }
                    if let Some(block) = blocks.last_mut()
                        && self.objects[&qid].parent == block.target
                    {
                        block.mentioned.push((qid.clone(), false));
                    }
                    last = Some(qid);
                }
                Command::Destroy { id, .. } => {
                    last = None;
                    match author.own_id(id) {
                        Some(qid) => self.remove(&qid, changes),
                        None => tracing::warn!("{}: may not destroy '{id}'", author.name),
                    }
                }
                Command::Push { slot: None } => {
                    blocks.push(Block::new(last.take(), None));
                }
                Command::Push { slot: Some(name) } => {
                    let parent = blocks.last().and_then(|b| b.target.clone());
                    let scope = parent.as_ref().and_then(|p| self.own_scope(author, p));
                    let is_control = |p: &QualifiedId| self.objects[p].expansion.is_some();
                    let is_placeholder =
                        scope.is_some() && !parent.as_ref().is_some_and(is_control);
                    // `::_ { ... }` is another way to write bare children, unless it is
                    // where a daemon wants those of someone else to be.
                    let target = match parent {
                        Some(parent) if **name != *"_" || is_placeholder => {
                            let qid = parent.slot(name);
                            // It belongs to the object, also if others put something into it.
                            let owner = self.objects.get(&parent).map(|o| o.owner);
                            self.upsert(
                                &qid,
                                Kind::Slot(name.to_string()),
                                Props::new(),
                                owner.unwrap_or(author.pid),
                                Some(&parent),
                                scope.as_ref(),
                                changes,
                            )
                            .map(|_| qid)
                        }
                        parent => parent,
                    };
                    blocks.push(Block::new(target, Some(name.to_string())));
                    last = None;
                }
                Command::Pop => {
                    let Some(block) = blocks.pop() else { continue };
                    last = None;
                    let Some(target) = block.target else { continue };
                    let Some(obj) = self.objects.get_mut(&target) else {
                        continue;
                    };
                    let is_own = author.privileged || target.client() == author.name;
                    let old = (!is_own).then(|| obj.children.clone());
                    let is_other = arrange_children(&mut obj.children, &block.mentioned);
                    if is_other && old.is_some_and(|old| !self.keep_order(&target, author, old)) {
                        tracing::warn!("{}: may not sort what is in '{target}'", author.name);
                    } else if is_other {
                        changes.structure.insert(Some(target.clone()));
                    }
                    // An explicitly empty slot block clears the slot.
                    if block.empty && block.slot.is_some() {
                        self.clear_slot(&target, author, changes);
                    }
                }
                _ => {}
            }
        }
    }

    /// Whether it is in a `lock`, or in something that is only for people. Only its owner and those
    /// who render it may put something there. Others could ask for the password, or move what
    /// people are about to click on.
    fn is_closed(&self, id: &QualifiedId) -> bool {
        self.is_in(
            id,
            |o| matches!(&o.kind, Kind::Type(kind) if kind == "lock"),
        ) || self.is_only_for_people(id)
    }

    /// Whether it is in something with `only-people`, or drawn for something there
    pub fn is_only_for_people(&self, id: &QualifiedId) -> bool {
        self.is_in(id, |o| o.props.contains_key("only-people"))
    }

    /// Whether someone at another device can press what is only for people, as somebody here has allowed them to make changes:
    /// there is an `elevation` for their seat that hasn't ended. Nothing with `only-people=here` is for them.
    pub fn is_open_to(&self, seat: &str, id: &QualifiedId, now: u64) -> bool {
        let text = |o: &Object, name: &str| match o.props.get(name) {
            Some(PropValue::Str(value)) => Some(value.to_string()),
            _ => None,
        };
        if self.is_in(id, |o| text(o, "only-people").as_deref() == Some("here")) {
            return false;
        }
        self.objects.values().any(|o| {
            let until = || text(o, "until")?.parse::<u64>().ok();
            matches!(&o.kind, Kind::Type(kind) if kind == "elevation")
                && text(o, "seat").as_deref() == Some(seat)
                && until().is_some_and(|until| now < until)
        })
    }

    fn is_in(&self, id: &QualifiedId, what: impl Fn(&Object) -> bool) -> bool {
        let mut next = Some(id);
        while let Some(object) = next.and_then(|id| self.objects.get(id)) {
            if what(object) {
                return true;
            }
            next = object.parent.as_ref().or(object.scope.as_ref());
        }
        false
    }

    /// The expansion that an object belongs to, if it is one of the author. What they put
    /// there later is part of it, too.
    fn own_scope(&self, author: Author, id: &QualifiedId) -> Option<QualifiedId> {
        let object = self.objects.get(id)?;
        let scope = object.scope.as_ref()?;
        let expansion = self.objects.get(scope)?.expansion.as_ref()?;
        (object.owner == author.pid && expansion.daemon == author.pid).then(|| scope.clone())
    }

    /// Remove what a `::name {}` or `::_ {}` block refers to: everything in a
    /// named slot, or the bare children of an object. In those of others, that is only what
    /// one has put there.
    fn clear_slot(&mut self, target: &QualifiedId, author: Author, changes: &mut Changes) {
        let is_own = author.privileged || target.client() == author.name;
        for child in self.objects[target].children.clone() {
            let object = &self.objects[&child];
            if matches!(object.kind, Kind::Type(_)) && (is_own || object.owner == author.pid) {
                self.remove(&child, changes);
            }
        }
    }

    /// Whether all that isn't the author's is in the same order as before in an object of someone else. If not, the
    /// old one is put back.
    fn keep_order(&mut self, id: &QualifiedId, author: Author, old: Vec<QualifiedId>) -> bool {
        let others = |all: &[QualifiedId]| -> Vec<QualifiedId> {
            let is_other =
                |id: &&QualifiedId| self.objects.get(*id).map(|o| o.owner) != Some(author.pid);
            all.iter().filter(is_other).cloned().collect()
        };
        let is_kept = others(&old) == others(&self.objects[id].children);
        if !is_kept && let Some(object) = self.objects.get_mut(id) {
            object.children = old;
        }
        is_kept
    }

    /// Replace a daemon's rendering of `source` with the body of an `.expand`.
    ///
    /// The body describes the complete rendering, so afterwards the structure
    /// matches it exactly. Objects that were already there are updated in place,
    /// and only props that differ count as changed.
    pub fn apply_expansion(
        &mut self,
        source: &QualifiedId,
        author: Author,
        body: &[Command],
        changes: &mut Changes,
    ) {
        if !self.objects.contains_key(source) {
            return;
        }
        let old = self.expansion_objects(source);
        let old: Vec<QualifiedId> = old.into_iter().cloned().collect();
        let mut seen: HashSet<QualifiedId> = HashSet::new();
        let mut anonymous = 0;
        // The outermost block stands for the expansion itself.
        let mut blocks = vec![Block::new(Some(source.clone()), None)];
        let mut last: Option<QualifiedId> = None;

        // Expansions list their roots separately from the source's children.
        let previous = self.objects.get_mut(source).unwrap().expansion.take();
        self.objects.get_mut(source).unwrap().expansion = Some(Expansion {
            daemon: author.pid,
            roots: previous
                .as_ref()
                .map(|e| e.roots.clone())
                .unwrap_or_default(),
            device: previous.as_ref().and_then(|e| e.device),
        });
        if previous.is_none_or(|e| e.daemon != author.pid) {
            changes.structure.insert(Some(source.clone()));
            changes
                .structure
                .insert(self.objects[source].parent.clone());
        }

        for cmd in body {
            let at_root = blocks.len() == 1;
            let parent = blocks.last().and_then(|b| b.target.clone());
            match cmd {
                Command::Upsert { kind, id, props } => {
                    let qid = if *id == ANON {
                        let id = anonymous_expansion_id(source, anonymous);
                        anonymous += 1;
                        Some(QualifiedId::new(author.name, &id))
                    } else {
                        author.own_id(id)
                    };
                    last = None;
                    let (Some(qid), Some(parent)) = (qid, parent) else {
                        tracing::warn!("{}: ignoring '{id}' in expansion", author.name);
                        continue;
                    };
                    if self.write_expanded(
                        &qid,
                        Kind::Type(kind.to_string()),
                        props_to_map(props),
                        author.pid,
                        &parent,
                        source,
                        changes,
                    ) {
                        seen.insert(qid.clone());
                        blocks
                            .last_mut()
                            .unwrap()
                            .mentioned
                            .push((qid.clone(), false));
                        last = Some(qid);
                    }
                }
                Command::Push { slot: None } => blocks.push(Block::new(last.take(), None)),
                Command::Push { slot: Some(name) } => {
                    let slot = parent.and_then(|parent| {
                        let qid = if at_root {
                            let id = anonymous_expansion_id(source, 0);
                            QualifiedId::new(author.name, &format!("{id}-root")).slot(name)
                        } else {
                            parent.slot(name)
                        };
                        self.write_expanded(
                            &qid,
                            Kind::Slot(name.to_string()),
                            Props::new(),
                            author.pid,
                            &parent,
                            source,
                            changes,
                        )
                        .then_some(qid)
                    });
                    if let Some(qid) = &slot {
                        seen.insert(qid.clone());
                        blocks
                            .last_mut()
                            .unwrap()
                            .mentioned
                            .push((qid.clone(), false));
                    }
                    blocks.push(Block::new(slot, Some(name.to_string())));
                    last = None;
                }
                Command::Pop => {
                    last = None;
                    if blocks.len() > 1
                        && let Some(block) = blocks.pop()
                    {
                        self.set_expanded_children(source, block, changes);
                    }
                }
                _ => tracing::warn!("{}: ignoring {cmd:?} in expansion", author.name),
            }
        }
        while let Some(block) = blocks.pop() {
            self.set_expanded_children(source, block, changes);
        }

        // Objects without children in the body lose the ones they had.
        for id in old {
            if !seen.contains(&id) {
                self.remove(&id, changes);
            }
        }
    }

    /// Create or update one object of an expansion. Returns false if refused.
    #[allow(clippy::too_many_arguments)]
    fn write_expanded(
        &mut self,
        id: &QualifiedId,
        kind: Kind,
        props: Props,
        owner: ProcessId,
        parent: &QualifiedId,
        source: &QualifiedId,
        changes: &mut Changes,
    ) -> bool {
        if let Some(obj) = self.objects.get_mut(id)
            && obj.kind == kind
            && obj.parent.as_ref() == Some(parent)
            && obj.scope.as_ref() == Some(source)
        {
            let changed: IndexSet<String> = props
                .iter()
                .filter(|(k, v)| obj.props.get(*k) != Some(*v))
                .map(|(k, _)| k.clone())
                .chain(
                    obj.props
                        .keys()
                        .filter(|k| !props.contains_key(*k))
                        .cloned(),
                )
                .collect();
            obj.props = props;
            if !changed.is_empty() {
                changes.touch(id, Touch::Patch(changed));
                self.note_props(id);
            }
            return true;
        }
        if let Some(obj) = self.objects.get(id)
            && obj.scope.as_ref() != Some(source)
        {
            tracing::warn!("expansion of {source} reuses {id}, which is already in use");
        }
        self.upsert(id, kind, props, owner, Some(parent), Some(source), changes)
            .is_some()
    }

    /// Make the children of an object in an expansion exactly those in `block`,
    /// apart from any that other clients have put there.
    fn set_expanded_children(&mut self, source: &QualifiedId, block: Block, changes: &mut Changes) {
        let Some(target) = block.target else { return };
        let mut new: Vec<QualifiedId> = Vec::new();
        let mut seen: HashSet<QualifiedId> = HashSet::new();
        for (id, _) in block.mentioned {
            // A later mention may have moved it elsewhere.
            if self
                .objects
                .get(&id)
                .is_some_and(|o| o.parent.as_ref() == Some(&target))
                && seen.insert(id.clone())
            {
                new.push(id);
            }
        }
        let Some(obj) = self.objects.get(&target) else {
            return;
        };
        let current = if target == *source {
            &obj.expansion.as_ref().unwrap().roots
        } else {
            &obj.children
        };
        for id in current {
            if self.objects[id].scope.as_ref() != Some(source) {
                new.push(id.clone());
            }
        }
        if *current != new {
            changes.structure.insert(Some(target.clone()));
            let obj = self.objects.get_mut(&target).unwrap();
            // Dropped children are removed at the end, unless they moved.
            if target == *source {
                obj.expansion.as_mut().unwrap().roots = new;
            } else {
                obj.children = new;
            }
        }
    }

    /// All objects written in the expansion of `source`.
    fn expansion_objects(&self, source: &QualifiedId) -> Vec<&QualifiedId> {
        let mut out = Vec::new();
        let mut stack: Vec<&QualifiedId> = match &self.objects[source].expansion {
            Some(e) => e.roots.iter().rev().collect(),
            None => return out,
        };
        while let Some(id) = stack.pop() {
            let obj = &self.objects[id];
            if obj.scope.as_ref() == Some(source) {
                out.push(id);
                stack.extend(obj.children.iter().rev());
            }
        }
        out
    }

    /// Whether it is a `lock` that wasn't opened
    fn is_locking(&self, id: &QualifiedId) -> bool {
        let object = self.objects.get(id);
        object.is_some_and(|o| {
            let is_lock = o.kind.as_type() == Some("lock") && o.parent.is_none();
            is_lock && !o.props.contains_key("open")
        })
    }

    /// Someone has made a `lock`, so those that are left of a process that crashed aren't needed any more.
    fn replace_locks(&mut self, new: &QualifiedId, owner: ProcessId, changes: &mut Changes) {
        let old = self.roots.iter().filter(|id| {
            let object = &self.objects[*id];
            let is_lock = object.kind.as_type() == Some("lock");
            is_lock && object.owner != owner && id.client() == new.client()
        });
        for id in old.cloned().collect::<Vec<_>>() {
            self.remove(&id, changes);
        }
    }

    /// Drop everything a process has made and rendered.
    pub fn remove_process(&mut self, pid: ProcessId, changes: &mut Changes) {
        // Roots first, in a stable order.
        let mut ids: Vec<(usize, QualifiedId)> = self
            .objects
            .iter()
            .filter(|(_, o)| o.owner == pid)
            .map(|(id, _)| (self.depth(id), id.clone()))
            .collect();
        ids.sort();
        let clients: HashSet<String> = ids.iter().map(|(_, id)| id.client().to_owned()).collect();
        for (_, id) in ids {
            if self.is_locking(&id) {
                // Only whoever makes it unlocks the screen, also for a compositor that starts before the next one is there.
                for child in self.objects[&id].children.clone() {
                    self.remove(&child, changes);
                }
                continue;
            }
            self.remove(&id, changes);
        }
        // The next one of that name knows nothing about them.
        self.drawn.retain(|id| !clients.contains(id.client()));
        for (id, obj) in &mut self.objects {
            if obj.expansion.as_ref().is_some_and(|e| e.daemon == pid) {
                obj.expansion = None;
                // The object may be shown itself now, in its parent.
                changes.structure.insert(Some(id.clone()));
                changes.structure.insert(obj.parent.clone());
            }
        }
    }

    // -- Primitive mutations --------------------------------------------------

    /// Create or fully replace an object.
    ///
    /// With a parent, the object is put (or kept) inside it. Without one, an
    /// existing object stays where it is and a new one goes at the top level.
    ///
    /// Returns whether it is new to its parent, or `None` if refused.
    #[allow(clippy::too_many_arguments)]
    fn upsert(
        &mut self,
        id: &QualifiedId,
        kind: Kind,
        props: Props,
        owner: ProcessId,
        parent: Option<&QualifiedId>,
        scope: Option<&QualifiedId>,
        changes: &mut Changes,
    ) -> Option<bool> {
        if let Some(parent) = parent
            && !self.can_contain(parent, id)
        {
            tracing::warn!("refusing to put {id} inside {parent}");
            return None;
        }

        let is_lock = kind.as_type() == Some("lock");

        // An object can't change type: replace it, in the same place.
        let mut place: Option<(Option<QualifiedId>, usize)> = None;
        let mut scope = scope.cloned();
        if let Some(obj) = self.objects.get(id)
            && obj.kind != kind
        {
            // Mostly it is a mistake: two things in a program have the same ID, and the first one is gone.
            // Daemons do so on purpose, once they know what the platform has.
            let is_native = kind.as_type() == Some("native");
            if is_native {
                tracing::debug!("{id} is now made by the platform");
            } else {
                tracing::warn!("{id} was a {:?}, and is now a {kind:?}", obj.kind);
            }
            if parent.is_none() || parent == obj.parent.as_ref() {
                let old_parent = obj.parent.clone();
                let index = self.siblings(id).iter().position(|s| s == id);
                place = Some((old_parent, index.unwrap_or(0)));
                scope = scope.or(self.objects[id].scope.clone());
            }
            self.remove(id, changes);
        }

        if let Some(obj) = self.objects.get_mut(id) {
            let is_slot = matches!(kind, Kind::Slot(_));
            obj.props = props;
            obj.owner = owner;
            if !is_slot {
                changes.touch(id, Touch::Replace);
            }
            let scope_changed = obj.scope != scope && scope.is_some();
            let moved = parent.is_some() && obj.parent.as_ref() != parent;
            if moved || scope_changed {
                self.detach(id, changes);
                self.objects.get_mut(id).unwrap().scope = scope;
                self.attach(id, parent, usize::MAX, changes);
            }
            self.note_props(id);
            if is_lock {
                self.replace_locks(id, owner, changes);
            }
            return Some(moved);
        }

        self.objects.insert(
            id.clone(),
            Object {
                kind,
                props,
                owner,
                parent: None,
                children: Vec::new(),
                expansion: None,
                scope,
            },
        );
        // Keeping the order would move thousands of others, for each item of a list that comes back.
        self.drawn.swap_remove(id);
        self.note_props(id);
        changes.created.push(id.clone());
        if is_lock {
            self.replace_locks(id, owner, changes);
        }
        match place {
            Some((old_parent, index)) => {
                self.attach(id, old_parent.as_ref(), index, changes);
                Some(false)
            }
            None => {
                self.attach(id, parent, usize::MAX, changes);
                Some(true)
            }
        }
    }

    fn patch(&mut self, id: &QualifiedId, props: &[Prop], changes: &mut Changes) {
        let obj = self.objects.get_mut(id).unwrap();
        apply_patch(&mut obj.props, props);
        if !props.is_empty() {
            let names = props.iter().map(|p| p.key().to_string()).collect();
            changes.touch(id, Touch::Patch(names));
            self.note_props(id);
        }
    }

    /// Remove an object with everything inside it.
    fn remove(&mut self, id: &QualifiedId, changes: &mut Changes) {
        if !self.objects.contains_key(id) {
            return;
        }
        self.detach(id, changes);
        let mut stack = vec![id.clone()];
        while let Some(id) = stack.pop() {
            let Some(obj) = self.objects.remove(&id) else {
                continue;
            };
            stack.extend(obj.children.into_iter().rev());
            let daemon = obj.expansion.as_ref().map(|e| e.daemon);
            stack.extend(obj.expansion.into_iter().flat_map(|e| e.roots).rev());
            changes.touched.shift_remove(&id);
            self.screens.shift_remove(&id);
            self.saying_device.remove(&id);
            self.referring.remove(&id);
            if obj.scope.is_some() && matches!(obj.kind, Kind::Type(_)) {
                self.drawn.insert(id.clone());
            }
            changes.removed.push(Removed {
                id,
                kind: obj.kind,
                owner: obj.owner,
                daemon,
            });
        }
        if self.drawn.len() > DRAWN {
            self.drawn.drain(..DRAWN / 2);
        }
    }

    /// The list an object is in: a parent's children, an expansion, or the top level.
    fn siblings(&mut self, id: &QualifiedId) -> &mut Vec<QualifiedId> {
        let obj = &self.objects[id];
        let Some(parent) = obj.parent.clone() else {
            return &mut self.roots;
        };
        let in_expansion = obj.scope.as_ref() == Some(&parent);
        let parent = self.objects.get_mut(&parent).unwrap();
        match &mut parent.expansion {
            Some(expansion) if in_expansion => &mut expansion.roots,
            _ => &mut parent.children,
        }
    }

    fn detach(&mut self, id: &QualifiedId, changes: &mut Changes) {
        self.siblings(id).retain(|s| s != id);
        let parent = self.objects.get_mut(id).unwrap().parent.take();
        changes.structure.insert(parent);
    }

    fn attach(
        &mut self,
        id: &QualifiedId,
        parent: Option<&QualifiedId>,
        index: usize,
        changes: &mut Changes,
    ) {
        self.objects.get_mut(id).unwrap().parent = parent.cloned();
        let siblings = self.siblings(id);
        let index = index.min(siblings.len());
        siblings.insert(index, id.clone());
        changes.structure.insert(parent.cloned());
    }

    pub fn depth(&self, id: &QualifiedId) -> usize {
        let mut depth = 0;
        let mut next = self.objects.get(id).and_then(|o| o.parent.as_ref());
        while let Some(id) = next {
            depth += 1;
            next = self.objects[id].parent.as_ref();
        }
        depth
    }

    /// Whether `child` may go inside `parent` without making a cycle or
    /// exceeding [`MAX_DEPTH`].
    fn can_contain(&self, parent: &QualifiedId, child: &QualifiedId) -> bool {
        if !self.objects.contains_key(parent) {
            return false;
        }
        let existing = self.objects.get(child);
        if existing.is_some_and(|c| c.parent.as_ref() == Some(parent)) {
            return true;
        }
        let mut next = Some(parent);
        while let Some(id) = next {
            if id == child {
                return false;
            }
            next = self.objects[id].parent.as_ref();
        }
        let height = existing.map_or(0, |_| self.height(child));
        self.depth(parent) + 1 + height < MAX_DEPTH
    }

    fn height(&self, id: &QualifiedId) -> usize {
        let mut max = 0;
        let mut stack = vec![(id, 0)];
        while let Some((id, h)) = stack.pop() {
            max = max.max(h);
            let obj = &self.objects[id];
            let expansion = obj.expansion.iter().flat_map(|e| &e.roots);
            stack.extend(obj.children.iter().chain(expansion).map(|c| (c, h + 1)));
        }
        max
    }

    // -- Slots ----------------------------------------------------------------

    /// Whether a slot block marks where content goes, rather than providing it.
    ///
    /// A block written in an expansion is a placeholder for the content of the
    /// object being expanded, unless it is directly inside another expanded
    /// object, in which case it provides content for that one.
    pub fn is_placeholder(&self, slot: &Object) -> bool {
        slot.scope.is_some()
            && slot.parent.as_ref().is_none_or(|p| {
                slot.scope.as_ref() == Some(p) || self.objects[p].expansion.is_none()
            })
    }

    /// The placeholders in the expansion of `source`, in document order.
    pub fn placeholders(&self, source: &QualifiedId) -> Vec<(&QualifiedId, &str)> {
        if self
            .objects
            .get(source)
            .is_none_or(|o| o.expansion.is_none())
        {
            return Vec::new();
        }
        self.expansion_objects(source)
            .into_iter()
            .filter_map(|id| {
                let obj = &self.objects[id];
                match &obj.kind {
                    Kind::Slot(name) if self.is_placeholder(obj) => Some((id, name.as_str())),
                    _ => None,
                }
            })
            .collect()
    }

    /// Where the content of `source` for the named slot is shown. If a daemon
    /// uses a name twice, only the first placeholder gets the content.
    pub fn placeholder(&self, source: &QualifiedId, name: &str) -> Option<&QualifiedId> {
        self.placeholders(source)
            .into_iter()
            .find(|(_, n)| *n == name)
            .map(|(id, _)| id)
    }

    /// What the creator of `source` put in the named slot. `_` is the default
    /// slot, which takes everything outside of slot blocks.
    pub fn slot_content(&self, source: &QualifiedId, name: &str) -> Vec<&QualifiedId> {
        let mut out = Vec::new();
        for id in &self.objects[source].children {
            let child = &self.objects[id];
            match &child.kind {
                Kind::Type(_) if name == "_" => out.push(id),
                Kind::Slot(n) if n == name => out.extend(&child.children),
                _ => {}
            }
        }
        out
    }
}

/// Apply `@` props in order, so that the last mention of a name wins.
pub fn apply_patch(map: &mut Props, props: &[Prop]) {
    for prop in props {
        match prop {
            Prop::Value { key, value } => {
                map.insert((**key).to_owned(), PropValue::Str((**value).to_owned()));
            }
            Prop::Boolean { key } => {
                map.insert((**key).to_owned(), PropValue::Flag);
            }
            Prop::Refer { key, id } => {
                map.insert((**key).to_owned(), PropValue::Refer((**id).to_owned()));
            }
            Prop::Remove { key } => {
                map.shift_remove(&**key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: Author = Author {
        pid: ProcessId(1),
        name: "app",
        privileged: false,
    };
    const DAEMON: Author = Author {
        pid: ProcessId(2),
        name: "daemon",
        privileged: false,
    };

    fn commands(text: &str) -> Vec<Command> {
        byo::parser::parse(text).unwrap()
    }

    #[test]
    fn only_what_is_around_a_change_is_concerned() {
        let mut tree = ObjectTree::default();
        let first = "+view a { +text b } +dialog d { +picture p ::end { +link l } } +clipboard c";
        tree.apply(APP, &commands(first), &mut Changes::default());
        let dialog = QualifiedId::new("app", "d");
        let body = commands("+box one { ::_ {} ::end {} } +frame two");
        tree.apply_expansion(&dialog, DAEMON, &body, &mut Changes::default());

        let after = |tree: &mut ObjectTree, text| {
            let mut changes = Changes::default();
            tree.apply(APP, &commands(text), &mut changes);
            let mut kinds: Vec<_> = tree.concerned(&changes).into_iter().collect();
            kinds.sort();
            kinds.join(" ")
        };
        assert_eq!(after(&mut tree, "@clipboard c types=x"), "clipboard");
        assert_eq!(after(&mut tree, "+menu m"), "menu");
        assert_eq!(after(&mut tree, "-menu m"), "menu");
        assert_eq!(after(&mut tree, "@view a { +text e }"), "text view");
        assert_eq!(after(&mut tree, "-text b"), "text view");
        // It is drawn by the daemon, but has to be moved with the rest.
        let around = "box dialog frame link picture";
        let more = "@dialog d { ::end { +link k } }";
        assert_eq!(after(&mut tree, more), around);

        // The content comes along if only its place in the expansion changes.
        let mut changes = Changes::default();
        let body = commands("+box one +frame two { ::_ {} ::end {} }");
        tree.apply_expansion(&dialog, DAEMON, &body, &mut changes);
        let kinds = tree.concerned(&changes);
        assert!(kinds.contains("picture") && kinds.contains("link"));
        assert!(!kinds.contains("clipboard") && !kinds.contains("view"));
    }
}
