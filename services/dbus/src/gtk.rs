//! `org.gtk.Menus` and `org.gtk.Actions`: how apps with GTK tell others about their menu bar,
//! and about everything that they can do, even if they have none.

use std::collections::HashMap;

use zbus::{Connection, OwnedVariant, Variant};

use crate::menu::{Item, label};
use byo_kit::out::{clean, flag, val};

const MENUS: &str = "org.gtk.Menus";
const ACTIONS: &str = "org.gtk.Actions";

/// Groups of menus, and items, of which there can't be more.
const MOST: usize = 1000;

/// Whether it can be used, the type of what it takes, and the state that it has.
type Described = (bool, zbus::Signature, Vec<OwnedVariant>);
/// Its group and number, and what is in it.
type MenuPart = (u32, u32, Vec<HashMap<String, OwnedVariant>>);

pub struct Action {
    is_enabled: bool,
    takes: String,
    state: Option<OwnedVariant>,
}

/// Everything that an app can do, such as `win.save`, and where that is
#[derive(Default)]
pub struct Actions(HashMap<String, (String, Action)>);

/// A value that is in a variant, maybe in more of them
fn inner(value: &OwnedVariant) -> &Variant<'static> {
    let mut value: &Variant<'static> = value;
    while let Variant::Variant(inside) = value {
        value = inside;
    }
    value
}

fn text(value: &OwnedVariant) -> Option<String> {
    <&str>::try_from(inner(value)).ok().map(str::to_owned)
}

impl Actions {
    pub async fn read(connection: &Connection, service: &str, paths: &[(&str, &str)]) -> Self {
        let mut all = HashMap::new();
        for (group, path) in paths {
            let call =
                connection.call_method(Some(service), *path, Some(ACTIONS), "DescribeAll", &());
            let answer = match call.await {
                Ok(answer) => answer,
                Err(e) => {
                    tracing::debug!("{service}{path} doesn't say what it can do: {e}");
                    continue;
                }
            };
            let Ok(found) = answer.body().deserialize::<HashMap<String, Described>>() else {
                continue;
            };
            for (name, (is_enabled, takes, state)) in found.into_iter().take(MOST) {
                let action = Action {
                    is_enabled,
                    takes: takes.to_string(),
                    state: state.into_iter().next(),
                };
                all.insert(format!("{group}.{name}"), ((*path).to_owned(), action));
            }
        }
        Self(all)
    }

    /// The names of those that can be used now, of those that can't, and of those that are on:
    /// `win.wrap`, or `win.sort::name` for one with several values.
    pub fn names(&self) -> [String; 3] {
        let is_good = |n: &&String| !n.contains(char::is_whitespace);
        let on = self.0.iter().filter_map(|(name, (_, action))| {
            let state = action.state.as_ref()?;
            match inner(state) {
                Variant::Bool(true) => Some(name.clone()),
                _ => Some(format!("{name}::{}", text(state)?)),
            }
        });
        let of = |is_enabled| {
            let these = self
                .0
                .iter()
                .filter(|(_, (_, a))| a.is_enabled == is_enabled);
            let mut names: Vec<_> = these.map(|(n, _)| n).filter(is_good).cloned().collect();
            names.sort();
            names.join(" ")
        };
        let mut on: Vec<_> = on.filter(|n| is_good(&n)).collect();
        on.sort();
        [of(true), of(false), on.join(" ")]
    }

    pub async fn activate(
        &self,
        connection: &Connection,
        service: &str,
        name: &str,
        target: Option<Variant<'_>>,
    ) {
        let Some((path, _)) = self.0.get(name) else {
            return;
        };
        let name = name.split_once('.').map_or(name, |(_, name)| name);
        let target: Vec<_> = target.into_iter().collect();
        let body = (name, target, HashMap::<&str, Variant>::new());
        let path = path.as_str();
        let call = connection.call_method(Some(service), path, Some(ACTIONS), "Activate", &body);
        if let Err(e) = call.await {
            tracing::debug!("{service} can't do {name}: {e}");
        }
    }

    /// What it takes, from text
    pub fn target<'a>(&self, name: &str, text: &'a str) -> Option<Variant<'a>> {
        let (_, action) = self.0.get(name)?;
        match action.takes.as_str() {
            "s" => Some(text.into()),
            "b" => text.parse::<bool>().ok().map(Into::into),
            "i" => text.parse::<i32>().ok().map(Into::into),
            "u" => text.parse::<u32>().ok().map(Into::into),
            "x" => text.parse::<i64>().ok().map(Into::into),
            "d" => text.parse::<f64>().ok().map(Into::into),
            _ => None,
        }
    }
}

/// The parts of a menu, by group and number
#[derive(Default)]
pub struct Parts(HashMap<(u32, u32), Vec<HashMap<String, OwnedVariant>>>);

impl Parts {
    pub async fn read(connection: &Connection, service: &str, path: &str) -> zbus::Result<Self> {
        let mut all = Self::default();
        let mut known = Vec::new();
        let mut next = vec![0u32];
        while !next.is_empty() && known.len() < MOST {
            let call = connection.call_method(Some(service), path, Some(MENUS), "Start", &next);
            let answer = call.await?;
            let parts: Vec<MenuPart> = answer.body().deserialize()?;
            known.append(&mut next);
            for (group, number, items) in parts {
                for item in &items {
                    for link in [":section", ":submenu"] {
                        if let Some((group, _)) = item.get(link).and_then(at)
                            && !known.contains(&group)
                            && !next.contains(&group)
                        {
                            next.push(group);
                        }
                    }
                }
                all.0.insert((group, number), items);
            }
        }
        Ok(all)
    }

    /// It doesn't have to tell us about changes any more.
    pub async fn stop(&self, connection: &Connection, service: &str, path: &str) {
        let mut groups: Vec<u32> = self.0.keys().map(|(group, _)| *group).collect();
        groups.sort_unstable();
        groups.dedup();
        let call = connection.call_method(Some(service), path, Some(MENUS), "End", &groups);
        let _ = call.await;
    }

    /// The whole menu, and what its items do.
    pub fn menu(&self, actions: &Actions) -> (Item, HashMap<i32, (String, Option<OwnedVariant>)>) {
        let mut building = Building {
            parts: self,
            actions,
            does: HashMap::new(),
            last: 0,
        };
        let items = building.items((0, 0), 0);
        (Item::new(0, Vec::new(), items), building.does)
    }
}

fn at(link: &OwnedVariant) -> Option<(u32, u32)> {
    <(u32, u32)>::try_from(inner(link).try_clone().ok()?).ok()
}

struct Building<'a> {
    parts: &'a Parts,
    actions: &'a Actions,
    does: HashMap<i32, (String, Option<OwnedVariant>)>,
    last: i32,
}

impl Building<'_> {
    fn number(&mut self) -> i32 {
        self.last += 1;
        self.last
    }

    /// Those of a menu, with lines between its sections.
    fn items(&mut self, menu: (u32, u32), depth: u32) -> Vec<Item> {
        let mut all: Vec<Item> = Vec::new();
        let mut needs_line = false;
        let parts = self.parts;
        // It could be in itself.
        let found = parts.0.get(&menu).filter(|_| depth < 8);
        for item in found.into_iter().flatten() {
            if self.last as usize >= MOST {
                break;
            }
            let (new, is_section) = match item.get(":section").and_then(at) {
                Some(section) => (self.items(section, depth + 1), true),
                None => (self.item(item, depth).into_iter().collect(), false),
            };
            if new.is_empty() {
                continue;
            }
            if !all.is_empty() && (needs_line || is_section) {
                all.push(Item::new(
                    self.number(),
                    vec![val("type", "separator")],
                    vec![],
                ));
            }
            needs_line = is_section;
            all.extend(new);
        }
        all
    }

    fn item(&mut self, item: &HashMap<String, OwnedVariant>, depth: u32) -> Option<Item> {
        let of = |name: &str| item.get(name).and_then(text);
        let name = of("label").unwrap_or_default();
        let mut props = vec![val("label", label(&clean(&name, 200)))];
        if let Some(menu) = item.get(":submenu").and_then(at) {
            let id = self.number();
            let inside = self.items(menu, depth + 1);
            props.extend(inside.is_empty().then(|| flag("disabled")));
            return Some(Item::new(id, props, inside));
        }
        let action = of("action")?;
        let target = item.get("target");
        let known = self.actions.0.get(&action).map(|(_, action)| action);
        let is_enabled = known.is_some_and(|a| a.is_enabled);
        match of("hidden-when").as_deref() {
            Some("action-disabled") if !is_enabled => return None,
            Some("action-missing") if known.is_none() => return None,
            _ => {}
        }
        if !is_enabled {
            props.push(flag("disabled"));
        }
        let state = known.and_then(|a| a.state.as_ref()).map(inner);
        match (state, target.map(inner)) {
            (Some(state), Some(target)) => {
                props.push(val("type", "radio"));
                props.extend((state == target).then(|| flag("checked")));
            }
            (Some(Variant::Bool(is_on)), None) => {
                props.push(val("type", "checkbox"));
                props.extend(is_on.then(|| flag("checked")));
            }
            _ => {}
        }
        props.extend(of("accel").map(|a| val("shortcut", accelerator(&a))));
        let id = self.number();
        let target = target.and_then(|t| t.try_clone().ok());
        self.does.insert(id, (action, target));
        Some(Item::new(id, props, vec![]))
    }
}

/// `<Primary><Shift>s` is Ctrl+Shift+S.
fn accelerator(text: &str) -> String {
    let mut rest = text;
    let mut parts = Vec::new();
    while let Some((name, after)) = rest.strip_prefix('<').and_then(|r| r.split_once('>')) {
        parts.push(match name.to_lowercase().as_str() {
            "primary" | "control" | "ctrl" | "ctl" => "Ctrl".to_owned(),
            "super" => "Meta".to_owned(),
            _ => name.to_owned(),
        });
        rest = after;
    }
    parts.push(match rest {
        "plus" => "+".into(),
        "minus" => "-".into(),
        "comma" => ",".into(),
        "question" => "?".into(),
        "Page_Up" => "PageUp".into(),
        "Page_Down" => "PageDown".into(),
        rest if rest.chars().count() == 1 => rest.to_uppercase(),
        rest => rest.to_owned(),
    });
    clean(&parts.join("+"), 50)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(value: Variant<'_>) -> OwnedVariant {
        value.try_into_owned().unwrap()
    }

    fn action(is_enabled: bool, state: Option<Variant<'_>>) -> (String, Action) {
        let action = Action {
            is_enabled,
            takes: "s".into(),
            state: state.map(owned),
        };
        ("/a".into(), action)
    }

    fn part(items: &[&[(&str, Variant<'static>)]]) -> Vec<HashMap<String, OwnedVariant>> {
        let of = |(k, v): &(&str, Variant<'static>)| ((*k).to_owned(), v.try_to_owned().unwrap());
        items.iter().map(|i| i.iter().map(of).collect()).collect()
    }

    #[test]
    fn menus_of_gtk() {
        let actions = Actions(HashMap::from([
            ("win.save".into(), action(false, None)),
            ("win.wrap".into(), action(true, Some(true.into()))),
            ("win.sort".into(), action(true, Some("name".into()))),
        ]));
        let [names, disabled, on] = actions.names();
        assert_eq!(names, "win.sort win.wrap");
        assert_eq!(disabled, "win.save");
        assert_eq!(on, "win.sort::name win.wrap");

        let parts = Parts(HashMap::from([
            (
                (0, 0),
                part(&[&[("label", "_File".into()), (":submenu", (1u32, 0u32).into())]]),
            ),
            (
                (1, 0),
                part(&[
                    &[(":section", (1u32, 1u32).into())],
                    &[(":section", (1u32, 2u32).into())],
                ]),
            ),
            (
                (1, 1),
                part(&[&[
                    ("label", "_Save".into()),
                    ("action", "win.save".into()),
                    ("accel", "<Primary><Shift>s".into()),
                ]]),
            ),
            (
                (1, 2),
                part(&[
                    &[("label", "Wrap".into()), ("action", "win.wrap".into())],
                    &[
                        ("label", "Name".into()),
                        ("action", "win.sort".into()),
                        ("target", "name".into()),
                    ],
                    &[
                        ("label", "Gone".into()),
                        ("action", "win.gone".into()),
                        ("hidden-when", "action-missing".into()),
                    ],
                ]),
            ),
        ]));
        let (menu, does) = parts.menu(&actions);
        let mut out = Vec::new();
        let mut em = byo::emitter::Emitter::new(&mut out);
        menu.write_items(&mut em, "b1").unwrap();
        let out = String::from_utf8(out).unwrap();
        let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(
            out,
            "+menu-item b1-m1 label=File @menu-item b1-m1 { \
             +menu-item b1-m2 label=Save disabled shortcut=Ctrl+Shift+S \
             +menu-item b1-m5 type=separator \
             +menu-item b1-m3 label=Wrap type=checkbox checked \
             +menu-item b1-m4 label=Name type=radio checked }"
        );
        assert_eq!(does[&4].0, "win.sort");
        assert!(does[&4].1.is_some());
    }

    #[test]
    fn accelerators() {
        assert_eq!(accelerator("<Control>plus"), "Ctrl++");
        assert_eq!(accelerator("F5"), "F5");
    }
}
