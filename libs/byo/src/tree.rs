//! Generic object tree for maintaining BYO/OS state.
//!
//! Provides [`ObjectTree`], a generic tree of named objects with parent-child
//! relationships and arbitrary key-value props. Used by the orchestrator for
//! state reduction (crash recovery, late-daemon replay) and can be used by
//! clients (apps, compositor, debug tools) to maintain local state trees.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Display;
use std::hash::Hash;

use indexmap::IndexMap;

use crate::protocol::{Command, Prop};

/// The kind of an object in the tree.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ObjectKind {
    /// A regular BYO object type (e.g. "view", "text", "button").
    Type(String),
    /// App-side slot: groups projected content for a named slot.
    /// Analogous to light DOM children with `slot="name"` in Web Components.
    SlotContent,
    /// Expansion-side slot: placeholder in a daemon's expansion template.
    /// Analogous to `<slot name="name">` in Web Components.
    Slot,
}

impl ObjectKind {
    /// Returns `true` if this is a regular type (not a slot).
    pub fn is_type(&self) -> bool {
        matches!(self, ObjectKind::Type(_))
    }

    /// Returns the type name if this is `Type`, or `None` for slots.
    pub fn as_type(&self) -> Option<&str> {
        match self {
            ObjectKind::Type(s) => Some(s),
            ObjectKind::SlotContent | ObjectKind::Slot => None,
        }
    }
}

impl std::fmt::Display for ObjectKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ObjectKind::Type(k) => f.write_str(k),
            ObjectKind::SlotContent => f.write_str("_slot_content"),
            ObjectKind::Slot => f.write_str("_slot"),
        }
    }
}

impl From<&str> for ObjectKind {
    fn from(s: &str) -> Self {
        ObjectKind::Type(s.to_string())
    }
}

impl From<String> for ObjectKind {
    fn from(s: String) -> Self {
        ObjectKind::Type(s)
    }
}

/// A stored property value (reduced from [`Prop`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PropValue {
    Str(String),
    Flag,
    /// The text of a `t`, see [`Prop::Refer`]
    Refer(String),
}

/// A single object in the tree.
#[derive(Debug, Clone)]
pub struct ObjectState<K = String, D = ()> {
    pub kind: ObjectKind,
    pub id: K,
    pub props: IndexMap<String, PropValue>,
    pub children: Vec<K>,
    pub parent: Option<K>,
    pub data: D,
    /// Cross-reference for slot nodes:
    /// - `SlotContent` → points to the corresponding `Slot` (expansion-side)
    /// - `Slot` → points to the corresponding `SlotContent` (app-side)
    pub slot_ref: Option<K>,
    /// Older ones have smaller numbers.
    number: u64,
}

/// A tree of objects with parent-child relationships.
#[derive(Debug)]
pub struct ObjectTree<K = String, D = ()> {
    objects: HashMap<K, ObjectState<K, D>>,
    /// Those of each type, by their numbers
    by_type: HashMap<String, BTreeMap<u64, K>>,
    next: u64,
}

impl<K: Eq + Hash + Clone + Display, D: Clone> Default for ObjectTree<K, D> {
    fn default() -> Self {
        Self {
            objects: HashMap::new(),
            by_type: HashMap::new(),
            next: 0,
        }
    }
}

impl<K: Eq + Hash + Clone + Display, D: Clone> ObjectTree<K, D> {
    /// Create an empty tree.
    pub fn new() -> Self {
        Self::default()
    }

    /// Upsert (full replace) an object. Replaces all props with the given set.
    /// Preserves children and parent relationships.
    pub fn upsert(
        &mut self,
        kind: ObjectKind,
        id: &K,
        props: &IndexMap<String, PropValue>,
        data: D,
    ) {
        let existing = self.objects.get(id);
        if existing.is_none_or(|o| o.kind != kind) {
            let number = existing.map_or(self.next, |o| o.number);
            self.forget_type(id);
            if let ObjectKind::Type(kind) = &kind {
                let same = self.by_type.entry(kind.clone()).or_default();
                same.insert(number, id.clone());
            }
        }
        if let Some(existing) = self.objects.get_mut(id) {
            existing.kind = kind;
            existing.props = props.clone();
            existing.data = data;
        } else {
            self.objects.insert(
                id.clone(),
                ObjectState {
                    kind,
                    id: id.clone(),
                    props: props.clone(),
                    children: Vec::new(),
                    parent: None,
                    data,
                    slot_ref: None,
                    number: self.next,
                },
            );
            self.next += 1;
        }
    }

    /// It has another type now, or is gone.
    fn forget_type(&mut self, id: &K) {
        if let Some(obj) = self.objects.get(id)
            && let ObjectKind::Type(kind) = &obj.kind
            && let Some(same) = self.by_type.get_mut(kind)
        {
            same.remove(&obj.number);
            if same.is_empty() {
                self.by_type.remove(kind);
            }
        }
    }

    fn remove(&mut self, id: &K) {
        self.forget_type(id);
        self.objects.remove(id);
    }

    /// Patch (merge) props onto an existing object.
    /// `set` adds/updates props, `remove` removes props.
    pub fn patch(&mut self, id: &K, set: &IndexMap<String, PropValue>, remove: &[&str]) {
        if let Some(obj) = self.objects.get_mut(id) {
            for (k, v) in set {
                obj.props.insert(k.clone(), v.clone());
            }
            for k in remove {
                obj.props.shift_remove(*k);
            }
        }
    }

    /// Set a parent-child relationship.
    ///
    /// Returns false and changes nothing if either object is missing, or if the
    /// child is the parent itself or one of its ancestors.
    pub fn set_parent(&mut self, child: &K, parent: &K) -> bool {
        if !self.objects.contains_key(child) {
            return false;
        }
        let mut ancestor = Some(parent);
        while let Some(id) = ancestor {
            if id == child {
                return false;
            }
            match self.objects.get(id) {
                Some(obj) => ancestor = obj.parent.as_ref(),
                None => return false,
            }
        }

        // Remove from old parent's children list if reparenting.
        if let Some(old_parent) = self.objects.get(child).and_then(|obj| obj.parent.clone())
            && old_parent != *parent
            && let Some(old_parent_obj) = self.objects.get_mut(&old_parent)
        {
            old_parent_obj.children.retain(|c| c != child);
        }

        if let Some(obj) = self.objects.get_mut(parent)
            && !obj.children.contains(child)
        {
            obj.children.push(child.clone());
        }
        if let Some(obj) = self.objects.get_mut(child) {
            obj.parent = Some(parent.clone());
        }
        true
    }

    /// Destroy an object and all its descendants recursively.
    pub fn destroy(&mut self, id: &K) {
        // Collect all descendants first to avoid borrow issues.
        let descendants = self.collect_descendants(id);

        // Remove from parent's children list.
        if let Some(obj) = self.objects.get(id)
            && let Some(ref parent_id) = obj.parent.clone()
            && let Some(parent) = self.objects.get_mut(parent_id)
        {
            parent.children.retain(|c| c != id);
        }

        // Clear reciprocal slot_ref pointers before removing objects.
        let mut to_clear = Vec::new();
        if let Some(obj) = self.objects.get(id)
            && let Some(ref target) = obj.slot_ref
        {
            to_clear.push(target.clone());
        }
        for desc in &descendants {
            if let Some(obj) = self.objects.get(desc)
                && let Some(ref target) = obj.slot_ref
            {
                to_clear.push(target.clone());
            }
        }
        for target in to_clear {
            if let Some(obj) = self.objects.get_mut(&target) {
                obj.slot_ref = None;
            }
        }

        // Remove the object and all descendants.
        for desc in &descendants {
            self.remove(desc);
        }
        self.remove(id);
    }

    /// Get an object by ID.
    pub fn get(&self, id: &K) -> Option<&ObjectState<K, D>> {
        self.objects.get(id)
    }

    /// Returns `true` if the object has children.
    pub fn has_children(&self, id: &K) -> bool {
        self.objects.get(id).is_some_and(|o| !o.children.is_empty())
    }

    /// Set the slot cross-reference between a `SlotContent` and a `Slot` node.
    pub fn set_slot_ref(&mut self, id: &K, target: &K) {
        if let Some(obj) = self.objects.get_mut(id) {
            obj.slot_ref = Some(target.clone());
        }
    }

    /// Get all objects of a given type, in the order in which they came.
    pub fn objects_of_type(&self, kind: &str) -> Vec<&ObjectState<K, D>> {
        let same = self
            .by_type
            .get(kind)
            .into_iter()
            .flat_map(BTreeMap::values);
        same.filter_map(|id| self.objects.get(id)).collect()
    }

    /// Get all root-level IDs (objects with no parent).
    pub fn roots(&self) -> Vec<&K> {
        self.objects
            .values()
            .filter(|o| o.parent.is_none())
            .map(|o| &o.id)
            .collect()
    }

    /// Iterate over all objects in the tree.
    pub fn values(&self) -> impl Iterator<Item = &ObjectState<K, D>> {
        self.objects.values()
    }

    /// Number of objects in the tree.
    pub fn len(&self) -> usize {
        self.objects.len()
    }

    /// Returns true if the tree is empty.
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    /// Collect info about all descendants (depth-first).
    ///
    /// Returns `(id, kind, data)` tuples for each descendant,
    /// useful for notification before a destroy cascades.
    pub fn descendants_info(&self, id: &K) -> Vec<(K, ObjectKind, D)> {
        self.collect_descendants(id)
            .into_iter()
            .filter_map(|id| {
                let obj = self.objects.get(&id)?;
                Some((id, obj.kind.clone(), obj.data.clone()))
            })
            .collect()
    }

    /// Remove all objects matching a predicate. Returns the removed IDs.
    ///
    /// Removes from parent children lists. Does NOT cascade to children
    /// of removed objects (use `destroy` for that).
    pub fn remove_where(&mut self, predicate: impl Fn(&ObjectState<K, D>) -> bool) -> Vec<K> {
        let matching: Vec<K> = self
            .objects
            .values()
            .filter(|o| predicate(o))
            .map(|o| o.id.clone())
            .collect();

        // Clear reciprocal slot_ref pointers before removing.
        let to_clear: Vec<K> = matching
            .iter()
            .filter_map(|id| self.objects.get(id).and_then(|o| o.slot_ref.clone()))
            .collect();
        for target in to_clear {
            if let Some(obj) = self.objects.get_mut(&target) {
                obj.slot_ref = None;
            }
        }

        for id in &matching {
            // Remove from parent's children list.
            if let Some(obj) = self.objects.get(id)
                && let Some(ref parent_id) = obj.parent.clone()
                && let Some(parent) = self.objects.get_mut(parent_id)
            {
                parent.children.retain(|c| c != id);
            }
            self.remove(id);
        }
        matching
    }

    /// Walk up parent links to find the nearest ancestor whose type matches
    /// a predicate. The predicate receives the type name (slot nodes are skipped).
    pub fn nearest_ancestor_where(&self, id: &K, predicate: impl Fn(&str) -> bool) -> Option<K> {
        let obj = self.objects.get(id)?;
        let mut current = obj.parent.clone()?;
        loop {
            let ancestor = self.objects.get(&current)?;
            if let Some(kind) = ancestor.kind.as_type()
                && predicate(kind)
            {
                return Some(current);
            }
            current = ancestor.parent.clone()?;
        }
    }

    /// Apply parsed commands to the tree.
    ///
    /// Walks a `&[Command]` slice and calls upsert/patch/destroy/set_parent.
    /// Tracks parent stack for Push/Pop. Skips anonymous (`_`) objects; their
    /// named children attach to the nearest named ancestor.
    ///
    /// `make_key` converts bare `&str` IDs to `K`.
    /// `make_data` receives `(kind, id)` and returns per-object data.
    pub fn apply(
        &mut self,
        commands: &[Command],
        make_key: impl Fn(&str) -> K,
        mut make_data: impl FnMut(&str, &str) -> D,
    ) {
        // `None` entries are blocks with no named ancestor. They are still pushed
        // so that every Pop matches its Push. The children that each block mentions
        // say where new ones go, see `arrange_children`.
        let mut parent_stack: Vec<(Option<K>, Vec<(K, bool)>)> = Vec::new();
        let mut last_key: Option<K> = None;

        for cmd in commands {
            match cmd {
                Command::Upsert { kind, id, props } => {
                    if *id == "_" {
                        last_key = parent_stack.last().and_then(|b| b.0.clone());
                        continue;
                    }
                    let key = make_key(id);
                    let map = props_to_map(props);
                    let data = make_data(kind, id);
                    self.upsert(ObjectKind::Type(kind.to_string()), &key, &map, data);
                    self.put_into(&key, parent_stack.last_mut());
                    last_key = Some(key);
                }
                Command::Destroy { id, .. } => {
                    if *id == "_" {
                        continue;
                    }
                    let key = make_key(id);
                    self.destroy(&key);
                }
                Command::Push { slot } => {
                    if let Some(name) = slot {
                        // Slot push — create a slot content node.
                        let key = make_key(name);
                        let data = make_data("_slot_content", name);
                        self.upsert(ObjectKind::SlotContent, &key, &IndexMap::new(), data);
                        self.put_into(&key, parent_stack.last_mut());
                        parent_stack.push((Some(key.clone()), Vec::new()));
                        last_key = Some(key);
                    } else {
                        parent_stack.push((last_key.clone(), Vec::new()));
                    }
                }
                Command::Pop => {
                    let (parent, mentioned) = parent_stack.pop().unwrap_or_default();
                    if let Some(obj) = parent.as_ref().and_then(|p| self.objects.get_mut(p))
                        && mentioned.len() > 1
                    {
                        arrange_children(&mut obj.children, &mentioned);
                    }
                    last_key = parent;
                }
                Command::Patch { id, props, .. } => {
                    if *id == "_" {
                        continue;
                    }
                    let key = make_key(id);
                    let (set, remove) = props_to_patch(props);
                    let remove_refs: Vec<&str> = remove.iter().map(|s| s.as_str()).collect();
                    self.patch(&key, &set, &remove_refs);
                    if let Some((_, mentioned)) = parent_stack.last_mut() {
                        mentioned.push((key.clone(), false));
                    }
                    last_key = Some(key);
                }
                _ => {}
            }
        }
    }

    /// Put an object into the parent of a block, and remember that it was mentioned there.
    fn put_into(&mut self, key: &K, block: Option<&mut (Option<K>, Vec<(K, bool)>)>) {
        let Some((Some(parent), mentioned)) = block else {
            return;
        };
        let old = self.objects.get(key).and_then(|o| o.parent.as_ref());
        let is_added = old != Some(&*parent);
        if self.set_parent(key, parent) {
            // One that was added by this block stays one that was.
            let is_added = is_added || mentioned.iter().any(|(k, added)| *added && k == key);
            mentioned.push((key.clone(), is_added));
        }
    }

    /// Collect all descendant IDs (depth-first, parents before children).
    fn collect_descendants(&self, id: &K) -> Vec<K> {
        let mut result = Vec::new();
        let mut stack = vec![id];
        while let Some(id) = stack.pop() {
            if let Some(obj) = self.objects.get(id) {
                stack.extend(obj.children.iter().rev());
            }
            result.push(id.clone());
        }
        result.remove(0); // `id` itself
        result
    }
}

/// Order a parent's children after a `{ ... }` block, so that the ones mentioned
/// in it end up in the order they were mentioned. This lets a block insert
/// (`+view new @view existing`) and reorder as well as append.
///
/// - `children` is the current list, with the children added by the block in it.
/// - `mentioned` lists the children named in the block, and whether each was
///   added by it. Names that are not in `children` are ignored.
///
/// Children that were already there keep their places as a group; those not
/// mentioned don't move at all. Added children go right after the child mentioned
/// before them, else right before the next one mentioned that was already there,
/// else at the end.
///
/// Returns whether the order changed.
pub fn arrange_children<K: Eq + Hash + Clone>(
    children: &mut Vec<K>,
    mentioned: &[(K, bool)],
) -> bool {
    use std::collections::HashSet;

    let present: HashSet<&K> = children.iter().collect();
    let mut seen = HashSet::new();
    let mentioned: Vec<&(K, bool)> = mentioned
        .iter()
        .filter(|(k, _)| present.contains(k) && seen.insert(k))
        .collect();
    let added: HashSet<&K> = mentioned.iter().filter(|m| m.1).map(|m| &m.0).collect();
    let kept: HashSet<&K> = mentioned.iter().filter(|m| !m.1).map(|m| &m.0).collect();

    // Put the children that were already there in order.
    let mut kept_in_order = mentioned.iter().filter(|m| !m.1).map(|m| &m.0);
    let base = children.iter().filter(|c| !added.contains(c)).map(|c| {
        if kept.contains(c) {
            kept_in_order.next().expect("as many as in `kept`")
        } else {
            c
        }
    });

    // Attach the added ones to their neighbours.
    let first_kept = mentioned.iter().position(|m| !m.1);
    let leading: Vec<&K> = mentioned[..first_kept.unwrap_or(mentioned.len())]
        .iter()
        .map(|m| &m.0)
        .collect();
    let mut followers: HashMap<&K, Vec<&K>> = HashMap::new();
    let mut anchor = None;
    for (key, is_added) in mentioned.iter().skip(first_kept.unwrap_or(mentioned.len())) {
        if *is_added {
            followers
                .entry(anchor.expect("starts at a kept child"))
                .or_default()
                .push(key);
        } else {
            anchor = Some(key);
        }
    }
    let first_kept = first_kept.map(|i| &mentioned[i].0);
    let mut out: Vec<K> = Vec::with_capacity(children.len());
    for child in base {
        if Some(child) == first_kept {
            out.extend(leading.iter().map(|k| (*k).clone()));
        }
        out.push(child.clone());
        out.extend(
            followers
                .get(child)
                .into_iter()
                .flatten()
                .map(|k| (*k).clone()),
        );
    }
    if first_kept.is_none() {
        out.extend(leading.into_iter().cloned());
    }

    let changed = out != *children;
    *children = out;
    changed
}

/// Convert parsed props to a storage map.
///
/// [`Prop::Remove`] is a no-op in upsert context.
pub fn props_to_map(props: &[Prop]) -> IndexMap<String, PropValue> {
    let mut map = IndexMap::with_capacity(props.len());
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
            Prop::Remove { .. } => {} // Remove is a no-op in upsert context.
        }
    }
    map
}

/// Convert a prop map back to a `Vec<Prop>` (inverse of `props_to_map`).
pub fn map_to_props(map: &IndexMap<String, PropValue>) -> Vec<Prop> {
    map.iter()
        .map(|(key, value)| match value {
            PropValue::Str(s) => Prop::val(key.as_str(), s.as_str()),
            PropValue::Flag => Prop::flag(key.as_str()),
            PropValue::Refer(id) => Prop::refer(key.as_str(), id.as_str()),
        })
        .collect()
}

/// Convert parsed props to patch operations (set + remove).
pub fn props_to_patch(props: &[Prop]) -> (IndexMap<String, PropValue>, Vec<String>) {
    let mut set = IndexMap::new();
    let mut remove: Vec<String> = Vec::new();
    for prop in props {
        // The last mention of a key counts.
        let key = prop.key();
        set.shift_remove(key);
        remove.retain(|k| k != key);
        match prop {
            Prop::Value { key, value } => {
                set.insert((**key).to_owned(), PropValue::Str((**value).to_owned()));
            }
            Prop::Boolean { key } => {
                set.insert((**key).to_owned(), PropValue::Flag);
            }
            Prop::Refer { key, id } => {
                set.insert((**key).to_owned(), PropValue::Refer((**id).to_owned()));
            }
            Prop::Remove { key } => {
                remove.push((**key).to_owned());
            }
        }
    }
    (set, remove)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(pairs: &[(&str, &str)]) -> IndexMap<String, PropValue> {
        let mut m = IndexMap::new();
        for (k, v) in pairs {
            m.insert(k.to_string(), PropValue::Str(v.to_string()));
        }
        m
    }

    fn flags(names: &[&str]) -> IndexMap<String, PropValue> {
        let mut m = IndexMap::new();
        for name in names {
            m.insert(name.to_string(), PropValue::Flag);
        }
        m
    }

    // Use String keys and u32 data for simple generic tests.
    type TestTree = ObjectTree<String, u32>;

    fn key(s: &str) -> String {
        s.to_string()
    }

    #[test]
    fn arrange_children_rules() {
        // Uppercase children are added by the block.
        let arrange = |before: &str, mentioned: &str| {
            let added = mentioned.chars().filter(|c| c.is_uppercase());
            let mut children: Vec<char> = before.chars().chain(added).collect();
            let mentioned: Vec<_> = mentioned.chars().map(|c| (c, c.is_uppercase())).collect();
            arrange_children(&mut children, &mentioned);
            String::from_iter(children)
        };
        assert_eq!(arrange("abc", ""), "abc");
        assert_eq!(arrange("abc", "X"), "abcX");
        assert_eq!(arrange("abc", "XY"), "abcXY");
        assert_eq!(arrange("abc", "aX"), "aXbc");
        assert_eq!(arrange("abc", "XYa"), "XYabc");
        assert_eq!(arrange("abc", "Xb"), "aXbc");
        assert_eq!(arrange("abc", "aXbYcZ"), "aXbYcZ");
        assert_eq!(arrange("abcd", "db"), "adcb");
        assert_eq!(arrange("abcd", "dXbY"), "adXcbY");
        assert_eq!(arrange("abc", "b"), "abc");
        assert_eq!(arrange("abc", "zbXb"), "abXc");
        assert_eq!(arrange("", "X"), "X");
    }

    #[test]
    fn upsert_creates_object() {
        let mut tree = TestTree::new();
        let id = key("sidebar");
        let p = props(&[("class", "w-64")]);
        tree.upsert("view".into(), &id, &p, 1);

        let obj = tree.get(&id).unwrap();
        assert_eq!(obj.kind, ObjectKind::Type("view".into()));
        assert_eq!(obj.props.len(), 1);
        assert_eq!(obj.props["class"], PropValue::Str("w-64".into()));
    }

    #[test]
    fn upsert_replaces_props() {
        let mut tree = TestTree::new();
        let id = key("sidebar");

        tree.upsert(
            "view".into(),
            &id,
            &props(&[("class", "w-64"), ("order", "0")]),
            1,
        );
        tree.upsert("view".into(), &id, &props(&[("class", "w-32")]), 1);

        let obj = tree.get(&id).unwrap();
        assert_eq!(obj.props.len(), 1);
        assert_eq!(obj.props["class"], PropValue::Str("w-32".into()));
        assert!(!obj.props.contains_key("order"));
    }

    #[test]
    fn upsert_preserves_children() {
        let mut tree = TestTree::new();
        let parent = key("root");
        let child = key("child");

        tree.upsert("view".into(), &parent, &IndexMap::new(), 1);
        tree.upsert("view".into(), &child, &IndexMap::new(), 1);
        tree.set_parent(&child, &parent);

        // Re-upsert parent — children should be preserved.
        tree.upsert("view".into(), &parent, &props(&[("class", "new")]), 1);
        let obj = tree.get(&parent).unwrap();
        assert_eq!(obj.children.len(), 1);
        assert_eq!(obj.children[0], child);
    }

    #[test]
    fn patch_merges_props() {
        let mut tree = TestTree::new();
        let id = key("sidebar");

        tree.upsert(
            "view".into(),
            &id,
            &props(&[("class", "w-64"), ("order", "0")]),
            1,
        );
        tree.patch(&id, &props(&[("order", "1")]), &[]);

        let obj = tree.get(&id).unwrap();
        assert_eq!(obj.props["class"], PropValue::Str("w-64".into()));
        assert_eq!(obj.props["order"], PropValue::Str("1".into()));
    }

    #[test]
    fn patch_removes_props() {
        let mut tree = TestTree::new();
        let id = key("sidebar");

        tree.upsert(
            "view".into(),
            &id,
            &props(&[("class", "w-64"), ("tooltip", "hi")]),
            1,
        );
        tree.patch(&id, &IndexMap::new(), &["tooltip"]);

        let obj = tree.get(&id).unwrap();
        assert!(!obj.props.contains_key("tooltip"));
        assert_eq!(obj.props["class"], PropValue::Str("w-64".into()));
    }

    #[test]
    fn patch_adds_flags() {
        let mut tree = TestTree::new();
        let id = key("sidebar");

        tree.upsert("view".into(), &id, &IndexMap::new(), 1);
        tree.patch(&id, &flags(&["hidden"]), &[]);

        let obj = tree.get(&id).unwrap();
        assert_eq!(obj.props["hidden"], PropValue::Flag);
    }

    #[test]
    fn destroy_removes_object() {
        let mut tree = TestTree::new();
        let id = key("sidebar");
        tree.upsert("view".into(), &id, &IndexMap::new(), 1);
        assert_eq!(tree.len(), 1);

        tree.destroy(&id);
        assert_eq!(tree.len(), 0);
        assert!(tree.get(&id).is_none());
    }

    #[test]
    fn destroy_recursive() {
        let mut tree = TestTree::new();
        let root = key("root");
        let child = key("child");
        let grandchild = key("grandchild");

        tree.upsert("view".into(), &root, &IndexMap::new(), 1);
        tree.upsert("view".into(), &child, &IndexMap::new(), 1);
        tree.upsert("view".into(), &grandchild, &IndexMap::new(), 1);
        tree.set_parent(&child, &root);
        tree.set_parent(&grandchild, &child);

        tree.destroy(&root);
        assert!(tree.is_empty());
    }

    #[test]
    fn destroy_removes_from_parent() {
        let mut tree = TestTree::new();
        let parent = key("parent");
        let child1 = key("child1");
        let child2 = key("child2");

        tree.upsert("view".into(), &parent, &IndexMap::new(), 1);
        tree.upsert("view".into(), &child1, &IndexMap::new(), 1);
        tree.upsert("view".into(), &child2, &IndexMap::new(), 1);
        tree.set_parent(&child1, &parent);
        tree.set_parent(&child2, &parent);

        tree.destroy(&child1);
        let p = tree.get(&parent).unwrap();
        assert_eq!(p.children.len(), 1);
        assert_eq!(p.children[0], child2);
    }

    #[test]
    fn remove_where_filters_by_data() {
        let mut tree = TestTree::new();
        tree.upsert("view".into(), &key("a"), &IndexMap::new(), 1);
        tree.upsert("view".into(), &key("b"), &IndexMap::new(), 1);
        tree.upsert("view".into(), &key("c"), &IndexMap::new(), 2);

        let removed = tree.remove_where(|obj| obj.data == 1);
        assert_eq!(removed.len(), 2);
        assert_eq!(tree.len(), 1);
        assert!(tree.get(&key("c")).is_some());
    }

    #[test]
    fn objects_of_type() {
        let mut tree = TestTree::new();
        tree.upsert("view".into(), &key("a"), &IndexMap::new(), 1);
        tree.upsert("button".into(), &key("b"), &IndexMap::new(), 1);
        tree.upsert("view".into(), &key("c"), &IndexMap::new(), 1);

        let views = tree.objects_of_type("view");
        assert_eq!(views.len(), 2);

        let buttons = tree.objects_of_type("button");
        assert_eq!(buttons.len(), 1);
    }

    #[test]
    fn set_parent_relationship() {
        let mut tree = TestTree::new();
        let parent = key("root");
        let child = key("child");
        tree.upsert("view".into(), &parent, &IndexMap::new(), 1);
        tree.upsert("view".into(), &child, &IndexMap::new(), 1);
        tree.set_parent(&child, &parent);

        let p = tree.get(&parent).unwrap();
        assert_eq!(p.children, vec![child.clone()]);
        let c = tree.get(&child).unwrap();
        assert_eq!(c.parent, Some(parent));
    }

    #[test]
    fn set_parent_idempotent() {
        let mut tree = TestTree::new();
        let parent = key("root");
        let child = key("child");
        tree.upsert("view".into(), &parent, &IndexMap::new(), 1);
        tree.upsert("view".into(), &child, &IndexMap::new(), 1);
        tree.set_parent(&child, &parent);
        tree.set_parent(&child, &parent);

        let p = tree.get(&parent).unwrap();
        assert_eq!(p.children.len(), 1);
    }

    #[test]
    fn set_parent_reparent_removes_from_old() {
        let mut tree = TestTree::new();
        let a = key("a");
        let b = key("b");
        let c = key("c");
        tree.upsert("view".into(), &a, &IndexMap::new(), 1);
        tree.upsert("view".into(), &b, &IndexMap::new(), 1);
        tree.upsert("view".into(), &c, &IndexMap::new(), 1);

        tree.set_parent(&c, &a);
        assert_eq!(tree.get(&a).unwrap().children, vec![c.clone()]);

        // Move c to b.
        tree.set_parent(&c, &b);
        assert_eq!(tree.get(&b).unwrap().children, vec![c.clone()]);
        assert_eq!(tree.get(&c).unwrap().parent, Some(b));

        // a should no longer have c as a child.
        assert!(tree.get(&a).unwrap().children.is_empty());
    }

    #[test]
    fn destroy_after_reparent_does_not_cascade() {
        let mut tree = TestTree::new();
        let a = key("a");
        let b = key("b");
        let c = key("c");
        tree.upsert("view".into(), &a, &IndexMap::new(), 1);
        tree.upsert("view".into(), &b, &IndexMap::new(), 1);
        tree.upsert("view".into(), &c, &IndexMap::new(), 1);

        tree.set_parent(&c, &a);
        tree.set_parent(&c, &b);

        // Destroying a should NOT cascade to c (now under b).
        tree.destroy(&a);
        assert!(tree.get(&a).is_none());
        assert!(tree.get(&b).is_some());
        assert!(
            tree.get(&c).is_some(),
            "c should survive — it was reparented to b"
        );
    }

    #[test]
    fn descendants_info_collects_all() {
        let mut tree = TestTree::new();
        let root = key("save");
        let child = key("save-root");
        let grandchild = key("save-label");

        tree.upsert("button".into(), &root, &IndexMap::new(), 1);
        tree.upsert("view".into(), &child, &IndexMap::new(), 2);
        tree.upsert("text".into(), &grandchild, &IndexMap::new(), 2);
        tree.set_parent(&child, &root);
        tree.set_parent(&grandchild, &child);

        let info = tree.descendants_info(&root);
        assert_eq!(info.len(), 2);
        assert_eq!(info[0].0, child);
        assert_eq!(info[0].1, ObjectKind::Type("view".into()));
        assert_eq!(info[0].2, 2);
        assert_eq!(info[1].0, grandchild);
        assert_eq!(info[1].1, ObjectKind::Type("text".into()));
        assert_eq!(info[1].2, 2);
    }

    #[test]
    fn nearest_ancestor_where_found() {
        let mut tree = TestTree::new();
        tree.upsert("view".into(), &key("root"), &IndexMap::new(), 1);
        tree.upsert("button".into(), &key("btn"), &IndexMap::new(), 1);
        tree.upsert("text".into(), &key("label"), &IndexMap::new(), 1);
        tree.set_parent(&key("btn"), &key("root"));
        tree.set_parent(&key("label"), &key("btn"));

        let ancestor = tree.nearest_ancestor_where(&key("label"), |kind| kind == "view");
        assert_eq!(ancestor, Some(key("root")));
    }

    #[test]
    fn nearest_ancestor_where_not_found() {
        let mut tree = TestTree::new();
        tree.upsert("button".into(), &key("btn"), &IndexMap::new(), 1);
        tree.upsert("text".into(), &key("label"), &IndexMap::new(), 1);
        tree.set_parent(&key("label"), &key("btn"));

        let ancestor = tree.nearest_ancestor_where(&key("label"), |kind| kind == "view");
        assert_eq!(ancestor, None);
    }

    #[test]
    fn roots_returns_parentless() {
        let mut tree = TestTree::new();
        tree.upsert("view".into(), &key("a"), &IndexMap::new(), 1);
        tree.upsert("view".into(), &key("b"), &IndexMap::new(), 1);
        tree.upsert("view".into(), &key("c"), &IndexMap::new(), 1);
        tree.set_parent(&key("c"), &key("a"));

        let roots = tree.roots();
        assert_eq!(roots.len(), 2);
    }

    #[test]
    fn apply_basic() {
        let mut tree = TestTree::new();
        let commands =
            crate::parser::parse("+view root class=w-64 { +text label content=Hello }").unwrap();
        tree.apply(&commands, |id| id.to_string(), |_, _| 0);

        assert_eq!(tree.len(), 2);
        let root = tree.get(&key("root")).unwrap();
        assert_eq!(root.kind, ObjectKind::Type("view".into()));
        assert_eq!(root.props["class"], PropValue::Str("w-64".into()));
        assert_eq!(root.children, vec![key("label")]);

        let label = tree.get(&key("label")).unwrap();
        assert_eq!(label.kind, ObjectKind::Type("text".into()));
        assert_eq!(label.parent, Some(key("root")));
    }

    #[test]
    fn apply_puts_new_ones_where_they_are_mentioned() {
        let mut tree = TestTree::new();
        let mut children = |text: &str| {
            let commands = crate::parser::parse(text).unwrap();
            tree.apply(&commands, |id| id.to_string(), |_, _| 0);
            tree.get(&key("p")).unwrap().children.join(" ")
        };
        assert_eq!(children("+view p { +view a +view b }"), "a b");
        assert_eq!(children("@view p { +view c }"), "a b c");
        assert_eq!(children("@view p { +view n @view a }"), "n a b c");
        assert_eq!(
            children("@view p { @view a +view m { +view x } }"),
            "n a m b c"
        );
        assert_eq!(children("@view p { @view c @view n }"), "c a m b n");
        assert_eq!(children("@view p { +view a -view m +view b }"), "c a b n");
    }

    #[test]
    fn apply_destroy() {
        let mut tree = TestTree::new();
        let commands = crate::parser::parse("+view root +view child").unwrap();
        tree.apply(&commands, |id| id.to_string(), |_, _| 0);
        assert_eq!(tree.len(), 2);

        let commands = crate::parser::parse("-view root").unwrap();
        tree.apply(&commands, |id| id.to_string(), |_, _| 0);
        assert_eq!(tree.len(), 1);
    }

    #[test]
    fn apply_patch() {
        let mut tree = TestTree::new();
        let commands = crate::parser::parse("+view sidebar class=w-64").unwrap();
        tree.apply(&commands, |id| id.to_string(), |_, _| 0);

        let commands = crate::parser::parse("@view sidebar hidden ~class").unwrap();
        tree.apply(&commands, |id| id.to_string(), |_, _| 0);

        let obj = tree.get(&key("sidebar")).unwrap();
        assert_eq!(obj.props["hidden"], PropValue::Flag);
        assert!(!obj.props.contains_key("class"));
    }

    #[test]
    fn apply_skips_anonymous() {
        let mut tree = TestTree::new();
        let commands = crate::parser::parse("+view _ +view named").unwrap();
        tree.apply(&commands, |id| id.to_string(), |_, _| 0);

        assert_eq!(tree.len(), 1);
        assert!(tree.get(&key("named")).is_some());
    }

    #[test]
    fn props_to_map_basic() {
        let props = vec![
            Prop::val("class", "w-64"),
            Prop::val("order", "0"),
            Prop::flag("hidden"),
        ];
        let map = props_to_map(&props);
        assert_eq!(map.len(), 3);
        assert_eq!(map["class"], PropValue::Str("w-64".into()));
        assert_eq!(map["order"], PropValue::Str("0".into()));
        assert_eq!(map["hidden"], PropValue::Flag);
    }

    #[test]
    fn props_to_patch_basic() {
        let props = vec![
            Prop::val("order", "1"),
            Prop::flag("hidden"),
            Prop::remove("tooltip"),
        ];
        let (set, remove) = props_to_patch(&props);
        assert_eq!(set.len(), 2);
        assert_eq!(remove, vec!["tooltip"]);
    }

    #[test]
    fn props_to_patch_last_mention_counts() {
        let props = [
            Prop::remove("a"),
            Prop::val("a", "1"),
            Prop::val("b", "1"),
            Prop::remove("b"),
        ];
        let (set, remove) = props_to_patch(&props);
        assert_eq!(set.keys().collect::<Vec<_>>(), ["a"]);
        assert_eq!(remove, ["b"]);
    }

    #[test]
    fn remove_where_removes_from_parent_children() {
        let mut tree = TestTree::new();
        tree.upsert("view".into(), &key("parent"), &IndexMap::new(), 1);
        tree.upsert("view".into(), &key("child"), &IndexMap::new(), 2);
        tree.set_parent(&key("child"), &key("parent"));

        tree.remove_where(|obj| obj.data == 2);
        let p = tree.get(&key("parent")).unwrap();
        assert!(p.children.is_empty());
    }

    #[test]
    fn has_children_works() {
        let mut tree = TestTree::new();
        tree.upsert("view".into(), &key("parent"), &IndexMap::new(), 1);
        tree.upsert("view".into(), &key("child"), &IndexMap::new(), 1);
        assert!(!tree.has_children(&key("parent")));

        tree.set_parent(&key("child"), &key("parent"));
        assert!(tree.has_children(&key("parent")));
        assert!(!tree.has_children(&key("child")));
    }

    #[test]
    fn apply_anonymous_parent_keeps_nesting() {
        let mut tree: ObjectTree = ObjectTree::new();
        let cmds = crate::parser::parse(
            "+view _ { +view a } +view root { +view x +view _ { +view inner } +view y }",
        )
        .unwrap();
        tree.apply(&cmds, |s| s.to_owned(), |_, _| ());
        let parent = |id: &str| tree.get(&id.to_owned()).unwrap().parent.clone();
        assert_eq!(parent("a"), None);
        for id in ["x", "inner", "y"] {
            assert_eq!(parent(id).as_deref(), Some("root"), "{id}");
        }
    }

    #[test]
    fn apply_with_slot_push() {
        let mut tree = TestTree::new();
        let commands = crate::parser::parse("+view dialog { ::header { +text title } }").unwrap();
        tree.apply(&commands, |id| id.to_string(), |_, _| 0);

        // dialog, header (slot), title
        assert_eq!(tree.len(), 3);

        let dialog = tree.get(&key("dialog")).unwrap();
        assert_eq!(dialog.kind, ObjectKind::Type("view".into()));
        assert_eq!(dialog.children, vec![key("header")]);

        let header = tree.get(&key("header")).unwrap();
        assert_eq!(header.kind, ObjectKind::SlotContent);
        assert_eq!(header.parent, Some(key("dialog")));
        assert_eq!(header.children, vec![key("title")]);

        let title = tree.get(&key("title")).unwrap();
        assert_eq!(title.kind, ObjectKind::Type("text".into()));
        assert_eq!(title.parent, Some(key("header")));
    }

    #[test]
    fn destroy_clears_reciprocal_slot_ref() {
        let mut tree = TestTree::new();
        tree.upsert(
            ObjectKind::Type("view".into()),
            &key("source"),
            &IndexMap::new(),
            0,
        );

        // App-side slot content
        tree.upsert(
            ObjectKind::SlotContent,
            &key("app-slot"),
            &IndexMap::new(),
            0,
        );
        tree.set_parent(&key("app-slot"), &key("source"));

        // Expansion-side slot placeholder
        tree.upsert(ObjectKind::Slot, &key("exp-slot"), &IndexMap::new(), 1);
        tree.set_parent(&key("exp-slot"), &key("source"));

        // Wire cross-references
        tree.set_slot_ref(&key("app-slot"), &key("exp-slot"));
        tree.set_slot_ref(&key("exp-slot"), &key("app-slot"));

        assert!(tree.get(&key("app-slot")).unwrap().slot_ref.is_some());
        assert!(tree.get(&key("exp-slot")).unwrap().slot_ref.is_some());

        // Destroy the expansion slot — should clear the app slot's ref.
        tree.destroy(&key("exp-slot"));
        assert!(tree.get(&key("exp-slot")).is_none());
        assert_eq!(tree.get(&key("app-slot")).unwrap().slot_ref, None);
    }

    #[test]
    fn remove_where_clears_reciprocal_slot_ref() {
        let mut tree = TestTree::new();
        tree.upsert(
            ObjectKind::SlotContent,
            &key("content"),
            &IndexMap::new(),
            1,
        );
        tree.upsert(ObjectKind::Slot, &key("slot"), &IndexMap::new(), 2);
        tree.set_slot_ref(&key("content"), &key("slot"));
        tree.set_slot_ref(&key("slot"), &key("content"));

        // Remove all daemon-owned objects (data == 2).
        tree.remove_where(|obj| obj.data == 2);
        assert!(tree.get(&key("slot")).is_none());
        assert_eq!(tree.get(&key("content")).unwrap().slot_ref, None);
    }

    #[test]
    fn objects_of_a_type_are_in_order() {
        let mut tree = TestTree::new();
        let ids: Vec<String> = (0..20).map(|i| format!("v{i}")).collect();
        for id in &ids {
            tree.upsert("view".into(), id, &props(&[]), 0);
        }
        let of = |tree: &TestTree, kind: &str| -> Vec<String> {
            let all = tree.objects_of_type(kind).into_iter();
            all.map(|o| o.id.clone()).collect()
        };
        assert_eq!(of(&tree, "view"), ids);
        // One that becomes something else and back is where it was.
        tree.upsert("text".into(), &key("v3"), &props(&[]), 0);
        assert_eq!(
            (of(&tree, "view").len(), of(&tree, "text")),
            (19, vec![key("v3")])
        );
        tree.upsert("view".into(), &key("v3"), &props(&[]), 0);
        assert_eq!(of(&tree, "view"), ids);
        tree.set_parent(&key("v1"), &key("v0"));
        tree.destroy(&key("v0"));
        tree.remove_where(|o| o.id == "v2");
        assert_eq!(of(&tree, "view"), ids[3..]);
        assert!(of(&tree, "text").is_empty());
    }
}
