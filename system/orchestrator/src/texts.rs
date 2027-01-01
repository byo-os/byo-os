//! Texts that props refer to with `$t(id)`, see `services/localization/LOCALIZATION.md`.
//!
//! A `t` is drawn by a daemon like any other object that one has claimed, and the text that is in there is what
//! references stand for. They stay in the tree as they are, and nobody else ever sees one.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use indexmap::IndexSet;

use byo::protocol::{Command, Prop};
use byo::tree::PropValue;
use byo::vars::may_be_text;

use crate::id::QualifiedId;
use crate::state::{Changes, Object, ObjectTree, Props, Touch};

/// The type of these objects
pub const TEXT: &str = "t";

/// What each text was when observers last heard of it
#[derive(Debug, Default)]
pub struct Texts(HashMap<QualifiedId, String>);

pub fn is_text(object: &Object) -> bool {
    object.kind.as_type() == Some(TEXT)
}

pub fn refers(props: &Props) -> bool {
    props.values().any(|v| matches!(v, PropValue::Refer(_)))
}

/// What props refer to, of those that are in `texts`
pub fn refers_to_any(props: &Props, texts: &HashSet<QualifiedId>) -> bool {
    props.values().any(|v| is_about(v, texts))
}

fn is_about(value: &PropValue, texts: &HashSet<QualifiedId>) -> bool {
    matches!(value, PropValue::Refer(id) if QualifiedId::parse(id).is_some_and(|id| texts.contains(&id)))
}

/// Have references name objects of the client itself. Those of others are empty, as nobody can read what others
/// show, and in other props they are only text.
pub fn own(client: &str, props: &mut [Prop]) {
    for prop in props {
        let Prop::Refer { key, id } = prop else {
            continue;
        };
        if !may_be_text(key) {
            *prop = Prop::val(key.clone(), format!("$t({id})"));
            continue;
        }
        let id = crate::id::qualify(client, id);
        let is_own = id.split_once(':').is_some_and(|(owner, _)| owner == client);
        *prop = match is_own {
            true => Prop::refer(key.clone(), id),
            false => Prop::val(key.clone(), ""),
        };
    }
}

/// The source with its arguments, for as long as there is nobody who translates it
fn plain(props: &Props) -> String {
    let get = |name: &str| match props.get(name) {
        Some(PropValue::Str(value)) => Some(&**value),
        _ => None,
    };
    let plural = get("plural").filter(|_| get("arg-count") != Some("1"));
    let message = plural.or(get("message")).unwrap_or_default();
    let mut text = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(start) = rest.find('{') {
        text.push_str(&rest[..start]);
        rest = &rest[start..];
        let name = rest.find('}').map(|end| &rest[1..end]);
        match name.and_then(|name| Some((name, get(&format!("arg-{name}"))?))) {
            Some((name, value)) => {
                text.push_str(value);
                rest = &rest[name.len() + 2..];
            }
            None => {
                text.push('{');
                rest = &rest[1..];
            }
        }
    }
    text + rest
}

impl ObjectTree {
    /// What a `t` says now
    pub fn text(&self, id: &QualifiedId) -> Option<Cow<'_, str>> {
        let object = self.get(id).filter(|o| is_text(o))?;
        let drawn = object.expansion.as_ref().and_then(|expansion| {
            let root = self.get(expansion.roots.first()?)?;
            match root.props.get("content")? {
                PropValue::Str(text) => Some(text),
                _ => None,
            }
        });
        Some(match drawn {
            Some(text) => Cow::Borrowed(text),
            None => Cow::Owned(plain(&object.props)),
        })
    }

    fn resolve(&self, key: &str, id: &str) -> Prop {
        let text = QualifiedId::parse(id).and_then(|id| self.text(&id));
        Prop::val(key, text.unwrap_or_default().into_owned())
    }

    /// A prop as others get it, with the text instead of a reference
    pub fn said_one(&self, key: &str, value: &PropValue) -> Prop {
        match value {
            PropValue::Str(text) => Prop::val(key, text.as_str()),
            PropValue::Flag => Prop::flag(key),
            PropValue::Refer(id) => self.resolve(key, id),
        }
    }

    pub fn said(&self, props: &Props) -> Vec<Prop> {
        props.iter().map(|(k, v)| self.said_one(k, v)).collect()
    }

    pub fn say(&self, props: &mut [Prop]) {
        for prop in props {
            if let Prop::Refer { key, id } = prop {
                *prop = self.resolve(key, id);
            }
        }
    }

    /// The same for an event, a request or a message
    pub fn said_in<'a>(&self, command: &'a Command) -> Cow<'a, Command> {
        let (Command::Event { props, .. }
        | Command::Request { props, .. }
        | Command::Message { props, .. }) = command
        else {
            return Cow::Borrowed(command);
        };
        if !props.iter().any(|p| matches!(p, Prop::Refer { .. })) {
            return Cow::Borrowed(command);
        }
        let mut command = command.clone();
        if let Command::Event { props, .. }
        | Command::Request { props, .. }
        | Command::Message { props, .. } = &mut command
        {
            self.say(props);
        }
        Cow::Owned(command)
    }
}

impl Texts {
    /// Find the texts that aren't what they were, and note in `changes` that props which refer to them aren't
    /// either. Returns the objects with those.
    pub fn update(&mut self, tree: &ObjectTree, changes: &mut Changes) -> IndexSet<QualifiedId> {
        let mut concerned: HashSet<QualifiedId> = HashSet::new();
        let ids = changes.structure.iter().flatten().chain(&changes.created);
        for id in ids.chain(changes.touched.keys()) {
            let Some(object) = tree.get(id) else { continue };
            if is_text(object) {
                concerned.insert(id.clone());
            } else if let Some(scope) = &object.scope
                && tree.get(scope).is_some_and(is_text)
            {
                // The daemon has changed what it had drawn, such as for another language.
                concerned.insert(scope.clone());
            }
        }
        let removed = changes.removed.iter().map(|r| &r.id);
        concerned.extend(removed.filter(|id| self.0.contains_key(*id)).cloned());
        concerned.retain(|id| {
            let new = tree.text(id);
            if self.0.get(id).map(String::as_str) == new.as_deref() {
                return false;
            }
            match new {
                Some(text) => self.0.insert(id.clone(), text.into_owned()),
                None => self.0.remove(id),
            };
            true
        });
        if concerned.is_empty() {
            return IndexSet::new();
        }

        let mut found: Vec<&QualifiedId> = tree.referring().collect();
        found.retain(|id| {
            tree.get(id)
                .is_some_and(|o| refers_to_any(&o.props, &concerned))
        });
        found.sort();
        for id in &found {
            let Some(object) = tree.get(id) else { continue };
            let props = object.props.iter();
            let names = props.filter(|(_, v)| is_about(v, &concerned));
            let names = names.map(|(name, _)| name.clone()).collect();
            changes.touch(id, Touch::Patch(names));
        }
        found.into_iter().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use byo::tree::props_to_map;

    use super::*;

    #[test]
    fn sources_have_their_arguments() {
        let of = |props: &[(&str, &str)]| {
            let props: Vec<Prop> = props.iter().map(|(k, v)| Prop::val(*k, *v)).collect();
            plain(&props_to_map(&props))
        };
        assert_eq!(of(&[("message", "Save")]), "Save");
        let count = |n| {
            let message = ("message", "{count} note of {all}");
            of(&[
                message,
                ("plural", "{count} notes of {all}"),
                ("arg-count", n),
            ])
        };
        assert_eq!(count("1"), "1 note of {all}");
        assert_eq!(count("2"), "2 notes of {all}");
        // What is put in isn't looked at again.
        let twice = [("message", "{a}{b} {"), ("arg-a", "{b}"), ("arg-b", "é")];
        assert_eq!(of(&twice), "{b}é {");
    }

    #[test]
    fn only_own_texts_count() {
        let mut props = [
            Prop::refer("label", "a"),
            Prop::refer("title", "other:a"),
            Prop::refer("class", "a"),
        ];
        own("app", &mut props);
        assert_eq!(props[0], Prop::refer("label", "app:a"));
        assert_eq!(props[1], Prop::val("title", ""));
        assert_eq!(props[2], Prop::val("class", "$t(a)"));
    }
}
