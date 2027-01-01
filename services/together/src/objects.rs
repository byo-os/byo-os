//! The objects that an orchestrator says there are, ours or that of another device. What comes from another one can be
//! anything, so there is a limit to everything, and what is beyond it is left out.

use std::collections::BTreeMap;

use byo::{Command, Prop};
use byo_kit::props::{get, has, number};

/// What a limit is worth. Whoever sends more has a mistake, or wants to do harm.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub objects: usize,
    /// For each object
    pub props: usize,
    /// In bytes, for each prop
    pub value: usize,
}

/// For another device
pub const FAR: Limits = Limits {
    objects: 2000,
    props: 64,
    value: 256 * 1024,
};

/// For our own orchestrator
pub const HERE: Limits = Limits {
    objects: 100_000,
    props: 1000,
    value: usize::MAX,
};

const DEEPEST: usize = 64;
const LONGEST_NAME: usize = 256;

#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    pub kind: String,
    pub parent: Option<String>,
    pub props: Vec<Prop>,
    /// Another one each time that it comes with `+`, which stands for something new, and not only for a change
    pub shown: u64,
    /// In which order they came
    pub order: u64,
}

impl Object {
    pub fn get(&self, name: &str) -> Option<&str> {
        get(&self.props, name)
    }

    /// The same, but empty if there is none
    pub fn text(&self, name: &str) -> &str {
        self.get(name).unwrap_or_default()
    }

    pub fn has(&self, name: &str) -> bool {
        has(&self.props, name) && self.get(name) != Some("false")
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        number(&self.props, name)
    }
}

#[derive(Debug)]
pub struct Objects {
    all: BTreeMap<String, Object>,
    limits: Limits,
    next: u64,
}

fn is_name(name: &str, more: &[char]) -> bool {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || "_-.".contains(c) || more.contains(&c);
    (1..=LONGEST_NAME).contains(&name.len()) && name.chars().all(is_fine)
}

/// Whether it can be put into a command as the ID of an object. The parser has checked that already, but what is
/// written into commands without quotes is checked where it is used.
pub fn is_id(id: &str) -> bool {
    is_name(id, &[':']) && id.starts_with(|c: char| c.is_ascii_alphanumeric())
}

impl Objects {
    pub fn new(limits: Limits) -> Self {
        Self {
            all: BTreeMap::new(),
            limits,
            next: 0,
        }
    }

    pub fn get(&self, id: &str) -> Option<&Object> {
        self.all.get(id)
    }

    /// Those of a type, the oldest first
    pub fn of(&self, kind: &str) -> Vec<(&String, &Object)> {
        let mut all: Vec<_> = self.all.iter().filter(|(_, o)| o.kind == kind).collect();
        all.sort_by_key(|(_, o)| o.order);
        all
    }

    pub fn children(&self, parent: &str) -> Vec<(&String, &Object)> {
        let is_child = |o: &Object| o.parent.as_deref() == Some(parent);
        let mut all: Vec<_> = self.all.iter().filter(|(_, o)| is_child(o)).collect();
        all.sort_by_key(|(_, o)| o.order);
        all
    }

    /// Returns the IDs of all that have changed, come or gone. What isn't about objects is left out.
    pub fn apply(&mut self, commands: &[Command]) -> Vec<String> {
        let mut changed = Vec::new();
        let mut parents: Vec<Option<String>> = Vec::new();
        let mut last: Option<String> = None;
        for command in commands {
            match command {
                Command::Upsert { kind, id, props } => {
                    let parent = parents.last().cloned().flatten();
                    let is_new = self.put(kind, id, props, parent);
                    last = is_new.then(|| id.to_string());
                    changed.extend(last.clone());
                }
                Command::Patch { kind, id, props } => {
                    let is_there = self.patch(kind, id, props);
                    last = is_there.then(|| id.to_string());
                    changed.extend(last.clone().filter(|_| !props.is_empty()));
                }
                Command::Destroy { id, .. } => self.remove(id, &mut changed),
                Command::Push { slot } => {
                    let parent = match slot {
                        Some(_) => parents.last().cloned().flatten(),
                        None => last.take(),
                    };
                    parents.push(parent);
                }
                Command::Pop => drop(parents.pop()),
                _ => {}
            }
        }
        changed.sort();
        changed.dedup();
        changed
    }

    fn put(&mut self, kind: &str, id: &str, props: &[Prop], parent: Option<String>) -> bool {
        if !is_id(id) || !is_name(kind, &[]) {
            return false;
        }
        let is_known = self.all.contains_key(id);
        if !is_known && self.all.len() >= self.limits.objects {
            return false;
        }
        if parent.as_deref().is_some_and(|p| !self.can_be_in(id, p)) {
            return false;
        }
        self.next += 1;
        let order = self.all.get(id).map_or(self.next, |o| o.order);
        let old = self.all.get(id).and_then(|o| o.parent.clone());
        let mut object = Object {
            kind: kind.to_owned(),
            // At the top level, one that is there already stays where it is.
            parent: parent.or(old),
            props: Vec::new(),
            shown: self.next,
            order,
        };
        merge(&mut object.props, props, self.limits);
        self.all.insert(id.to_owned(), object);
        true
    }

    fn patch(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let limits = self.limits;
        match self.all.get_mut(id) {
            Some(object) if object.kind == kind => {
                merge(&mut object.props, props, limits);
                true
            }
            _ => false,
        }
    }

    fn can_be_in(&self, id: &str, parent: &str) -> bool {
        let mut at = Some(parent);
        for _ in 0..DEEPEST {
            match at {
                Some(at) if at == id => return false,
                Some(name) => at = self.all.get(name).and_then(|o| o.parent.as_deref()),
                None => return true,
            }
        }
        false
    }

    fn remove(&mut self, id: &str, changed: &mut Vec<String>) {
        let mut gone = vec![id.to_owned()];
        while let Some(id) = gone.pop() {
            if self.all.remove(&id).is_some() {
                gone.extend(
                    self.children(&id)
                        .into_iter()
                        .map(|(child, _)| child.clone()),
                );
                changed.push(id);
            }
        }
    }
}

fn merge(old: &mut Vec<Prop>, new: &[Prop], limits: Limits) {
    for prop in new {
        let is_too_long = match prop {
            Prop::Value { value, .. } => value.len() > limits.value,
            _ => false,
        };
        let at = old.iter().position(|p| p.key() == prop.key());
        match (prop, at) {
            (Prop::Remove { .. } | Prop::Refer { .. }, Some(at)) => drop(old.remove(at)),
            (Prop::Remove { .. } | Prop::Refer { .. }, None) => {}
            _ if is_too_long => {}
            (_, Some(at)) => old[at] = prop.clone(),
            (_, None) if old.len() < limits.props => old.push(prop.clone()),
            _ => {}
        }
    }
}

/// The props that turn what is shown into something else, for `@`
pub fn difference(old: &[Prop], new: &[Prop]) -> Vec<Prop> {
    let gone = old.iter().filter(|o| !has(new, o.key()));
    let gone = gone.map(|o| Prop::remove(o.key().to_owned()));
    let changed = new.iter().filter(|n| !old.contains(n)).cloned();
    gone.chain(changed).collect()
}

/// The part of an ID after the name of the program
pub fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

/// The name of the program in an ID
pub fn owner(id: &str) -> &str {
    id.split_once(':').map_or("", |(owner, _)| owner)
}

#[cfg(test)]
mod tests {
    use byo::parser::parse;

    use super::*;

    fn apply(objects: &mut Objects, text: &str) -> Vec<String> {
        objects.apply(&parse(text).unwrap())
    }

    #[test]
    fn objects_come_and_go() {
        let mut all = Objects::new(FAR);
        let text =
            "+notification a:n summary=Hi default { +action a:x label=Yes +action a:y label=No }";
        assert_eq!(apply(&mut all, text), ["a:n", "a:x", "a:y"]);
        let children: Vec<_> = all.children("a:n").into_iter().map(|c| c.0).collect();
        assert_eq!(children, ["a:x", "a:y"]);
        let shown = all.get("a:n").unwrap().shown;
        assert_eq!(
            apply(&mut all, "@notification a:n ~default summary=Ho"),
            ["a:n"]
        );
        let object = all.get("a:n").unwrap();
        assert!(!object.has("default") && object.text("summary") == "Ho");
        assert_eq!(object.shown, shown);
        apply(&mut all, "+notification a:n summary=Ho");
        assert_ne!(all.get("a:n").unwrap().shown, shown);
        assert_eq!(all.children("a:n").len(), 2);
        assert_eq!(apply(&mut all, "-notification a:n"), ["a:n", "a:x", "a:y"]);
        assert!(all.of("action").is_empty());
        assert!(apply(&mut all, "@notification a:n summary=x -action a:z").is_empty());
    }

    #[test]
    fn there_are_limits() {
        let limits = Limits {
            objects: 3,
            props: 2,
            value: 4,
        };
        let mut all = Objects::new(limits);
        apply(&mut all, "+a x:1 a=12345 b=1 c=2 d=3 +a x:2 +a x:3 +a x:4");
        assert_eq!(all.of("a").len(), 3);
        let props = &all.get("x:1").unwrap().props;
        assert_eq!(props, &[Prop::val("b", "1"), Prop::val("c", "2")]);
        // Nothing gets into itself, however it is written.
        apply(&mut all, "@a x:1 { +a x:2 { +a x:1 } }");
        apply(&mut all, "-a x:1");
        assert_eq!(all.of("a").len(), 1);
    }

    #[test]
    fn differences() {
        let old = [Prop::val("a", "1"), Prop::flag("b"), Prop::val("c", "2")];
        let new = [Prop::val("a", "1"), Prop::val("c", "3"), Prop::flag("d")];
        let changed = difference(&old, &new);
        assert_eq!(
            changed,
            [Prop::remove("b"), Prop::val("c", "3"), Prop::flag("d")]
        );
        assert!(difference(&new, &new).is_empty());
        assert!(is_id("devices:ab-1") && !is_id("a b") && !is_id("") && !is_id("a\n-x"));
    }
}
