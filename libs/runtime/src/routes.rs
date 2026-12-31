//! Logical navigation stacks. The application still owns the displayed content.
use byo::{
    Command, Prop,
    tree::{ObjectState, ObjectTree, PropValue},
};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// Private destinations live only in the app's logical history.
/// Whether it has a place in the history. Others are only a layout, as `CONTROLS.md` allows.
pub fn is_routed(view: &ObjectState) -> bool {
    view.props.contains_key("route")
}

pub fn is_private(view: &ObjectState) -> bool {
    if !is_routed(view) {
        return true;
    }
    match view.props.get("private") {
        Some(PropValue::Flag) => true,
        Some(PropValue::Str(value)) => value == "true",
        None => false,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: u64,
    pub route: String,
}

#[derive(Clone, Debug, Default)]
pub struct Routes {
    stacks: HashMap<String, Vec<Entry>>,
    next: u64,
}

impl Routes {
    pub fn stack(&self, name: &str) -> &[Entry] {
        self.stacks.get(name).map(Vec::as_slice).unwrap_or_default()
    }

    pub(crate) fn reconcile(
        &mut self,
        old: &ObjectTree,
        tree: &ObjectTree,
        overrides: &HashMap<String, String>,
    ) -> Result<HashMap<String, String>, String> {
        let mut names = HashSet::new();
        let mut operations = HashMap::new();
        for view in tree.objects_of_type("navigation-view") {
            let id = &view.id;
            if !is_routed(view) {
                if old
                    .get(id)
                    .is_some_and(|n| n.kind == view.kind && is_routed(n))
                {
                    return Err(format!("navigation-view {id} requires route"));
                }
                continue;
            }
            let prop = |key: &str| match view.props.get(key) {
                Some(PropValue::Str(s)) if !s.trim().is_empty() => Ok(s.as_str()),
                _ => Err(format!("navigation-view {id} requires {key}")),
            };
            let name = prop("name")?;
            let route = prop("route")?;
            if !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
            {
                return Err(format!("invalid navigator name {name}"));
            }
            if !names.insert(name) {
                return Err(format!("duplicate navigator name {name}"));
            }
            if let Some(prev) = old.get(id).filter(|n| n.kind == view.kind && is_routed(n))
                && (prev.props.get("name") != view.props.get("name")
                    || is_private(prev) != is_private(view))
            {
                return Err(format!(
                    "navigation-view {id} cannot change identity or privacy"
                ));
            }
            if let Some(PropValue::Str(s)) = view.props.get("private")
                && !matches!(s.as_str(), "true" | "false")
            {
                return Err(format!(
                    "navigation-view {id} expects a boolean private flag"
                ));
            }
            let default = if view.props.contains_key("history") {
                prop("history")?
            } else {
                "navigate"
            };
            if !matches!(default, "navigate" | "push" | "replace") {
                return Err(format!("invalid history default {default}"));
            }
            let stack = self.stacks.entry(name.into()).or_default();
            let explicit = overrides.get(id);
            if explicit.is_none() && stack.last().is_some_and(|e| e.route == route) {
                continue;
            }
            let op = explicit.map(String::as_str).unwrap_or(default);

            let mut append = true;
            match op {
                "push" => {}
                "replace" => {
                    stack.pop();
                }
                "reset" => stack.clear(),
                "pop" if stack.len() > 1 && stack[stack.len() - 2].route == route => {
                    stack.pop();
                    append = false;
                }
                "pop-to" | "navigate" => {
                    if let Some(index) = stack.iter().rposition(|e| e.route == route) {
                        stack.truncate(index + 1);
                        append = false;
                    } else if op == "pop-to" {
                        return Err(format!("no matching pop-to destination for {name}"));
                    }
                }
                "pop" => return Err(format!("no matching pop destination for {name}")),
                _ => return Err(format!("invalid navigation operation {op}")),
            }
            if append {
                self.next += 1;
                stack.push(Entry {
                    id: self.next,
                    route: route.into(),
                });
            }
            operations.insert(id.clone(), op.to_owned());
        }
        self.stacks.retain(|name, _| names.contains(name.as_str()));
        Ok(operations)
    }
}

// An operation belongs to one route write. Never store it on the object.
pub(crate) fn take_operations(
    commands: &mut Cow<'_, [Command]>,
) -> Result<HashMap<String, String>, String> {
    let mut ops = HashMap::new();
    for i in 0..commands.len() {
        let (Command::Patch { kind, id, props } | Command::Upsert { kind, id, props }) =
            &commands[i]
        else {
            continue;
        };
        if kind != "navigation-view" {
            continue;
        }
        if props.iter().any(|p| p.key() == "route") {
            ops.remove::<str>(id);
        }
        let Some(p) = props.iter().find(|p| p.key() == "operation") else {
            continue;
        };
        let Prop::Value { value, .. } = p else {
            return Err("expected operation value".into());
        };
        if !props
            .iter()
            .any(|p| matches!(p,Prop::Value{key,..} if key=="route"))
        {
            return Err("navigation operation requires a route".into());
        }
        ops.insert(id.to_string(), value.to_string());
        if let Command::Patch { props, .. } | Command::Upsert { props, .. } =
            &mut commands.to_mut()[i]
        {
            props.retain(|p| p.key() != "operation");
        }
    }
    Ok(ops)
}

/// A mount-local checkpoint contains no private routes or widget state.
#[cfg(feature = "bridge")]
pub(crate) struct Checkpoint(HashMap<String, Vec<Entry>>);

#[cfg(feature = "bridge")]
impl Routes {
    pub(crate) fn checkpoint(&self, tree: &ObjectTree) -> Option<Checkpoint> {
        let mut public = HashMap::new();
        for node in tree.objects_of_type("navigation-view") {
            if is_private(node) {
                continue;
            }
            let PropValue::Str(name) = &node.props["name"] else {
                continue;
            };
            let stack = self.stack(name);
            public.insert(
                name.clone(),
                stack[stack.len().saturating_sub(50)..].to_vec(),
            );
        }
        (!public.is_empty()).then_some(Checkpoint(public))
    }

    pub(crate) fn restore(&mut self, tree: &ObjectTree, saved: &Checkpoint) -> bool {
        let views = tree.objects_of_type("navigation-view");
        let public = views.iter().filter(|node| !is_private(node));
        if public.clone().count() != saved.0.len() {
            return false;
        }
        for view in public {
            let PropValue::Str(name) = &view.props["name"] else {
                return false;
            };
            let Some(stack) = saved.0.get(name) else {
                return false;
            };
            if stack.last().map(|e| &e.route) != self.stack(name).last().map(|e| &e.route) {
                return false;
            }
        }
        self.stacks.extend(saved.0.clone());
        true
    }
}
