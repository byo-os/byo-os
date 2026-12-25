//! `com.canonical.dbusmenu`: the menus of tray icons, and the menu bars of many apps.

use std::collections::HashMap;
use std::io;

use byo::Prop;
use byo::emitter::Emitter;
use zbus::{Connection, OwnedVariant, Proxy, Variant};

use crate::notifications::number;
use byo_kit::out::{clean, flag, val};

const INTERFACE: &str = "com.canonical.dbusmenu";

/// Menus in menus in menus, and how many items there can be.
const DEEPEST: u32 = 8;
const MOST: usize = 1000;

/// An item with its own properties and those in it.
type Layout = (i32, HashMap<String, OwnedVariant>, Vec<OwnedVariant>);

#[derive(Debug, Default, PartialEq)]
pub struct Item {
    id: i32,
    props: Vec<Prop>,
    items: Vec<Item>,
}

impl Item {
    pub fn new(id: i32, props: Vec<Prop>, items: Vec<Item>) -> Self {
        Self { id, props, items }
    }

    /// Those of everything that is in it.
    pub fn ids(&self) -> std::collections::HashSet<i32> {
        let inside = self.items.iter();
        inside
            .flat_map(|i| i.ids().into_iter().chain([i.id]))
            .collect()
    }

    fn read((id, props, items): Layout, depth: u32, left: &mut usize) -> Option<Self> {
        let get = |name: &str| props.get(name).map(|v| -> &Variant<'static> { v });
        let text = |name: &str| get(name).and_then(|v| <&str>::try_from(v).ok());
        let is = |name: &str| get(name).and_then(|v| bool::try_from(v).ok());
        *left = left.checked_sub(1)?;
        if is("visible") == Some(false) {
            return None;
        }
        let mut result = Vec::new();
        if text("type") == Some("separator") {
            result.push(val("type", "separator"));
        } else {
            result.push(val(
                "label",
                label(&clean(text("label").unwrap_or_default(), 200)),
            ));
        }
        if is("enabled") == Some(false) {
            result.push(flag("disabled"));
        }
        match text("toggle-type") {
            Some("checkmark") => result.push(val("type", "checkbox")),
            Some("radio") => result.push(val("type", "radio")),
            _ => {}
        }
        if get("toggle-state").and_then(number) == Some(1) {
            result.push(flag("checked"));
        }
        let keys = get("shortcut").and_then(|v| v.try_clone().ok());
        let keys = keys.and_then(|v| Vec::<Vec<String>>::try_from(v).ok());
        if let Some(keys) = keys.and_then(|k| k.into_iter().next()) {
            let keys: Vec<_> = keys.iter().map(|k| key_name(k)).collect();
            result.push(val("shortcut", clean(&keys.join("+"), 50)));
        }
        let mut inside = Vec::new();
        if depth < DEEPEST {
            for item in items {
                let layout = Layout::try_from(item).ok();
                inside.extend(layout.and_then(|l| Self::read(l, depth + 1, left)));
            }
        }
        if text("children-display") == Some("submenu") {
            result.push(flag("submenu"));
        }
        Some(Self {
            id,
            props: result,
            items: inside,
        })
    }

    /// Write what is in it.
    pub fn write_items(&self, em: &mut Emitter<impl io::Write>, prefix: &str) -> io::Result<()> {
        for item in &self.items {
            let id = format!("{prefix}-m{}", item.id);
            em.upsert("menu-item", &id, &item.props)?;
            if !item.items.is_empty() {
                em.patch_with("menu-item", &id, &[], |em| item.write_items(em, prefix))?;
            }
        }
        Ok(())
    }

    /// Write it as the menu of an object.
    pub fn write(&self, em: &mut Emitter<impl io::Write>, owner: &str) -> io::Result<()> {
        em.patch_with("tray-item", owner, &[], |em| {
            em.upsert_with("menu", &format!("{owner}-menu"), &[], |em| {
                self.write_items(em, owner)
            })
        })
    }
}

/// An underscore marks the key for the next character. Two are one.
pub fn label(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '_' => result.extend(chars.next()),
            c => result.push(c),
        }
    }
    result
}

fn key_name(key: &str) -> String {
    match key {
        "Control" => "Ctrl".into(),
        key if key.chars().count() == 1 => key.to_uppercase(),
        key => key.to_owned(),
    }
}

pub struct Menu {
    proxy: Proxy<'static>,
}

impl Menu {
    pub async fn new(connection: &Connection, owner: &str, path: &str) -> zbus::Result<Self> {
        let (owner, path) = (owner.to_owned(), path.to_owned());
        let proxy = zbus::proxy::Builder::new(connection)
            .destination(owner)
            .path(path)
            .interface(INTERFACE)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await?;
        Ok(Self { proxy })
    }

    /// An item, or all with 0, is about to be shown.
    pub async fn open(&self, item: i32) {
        // Not all apps have it.
        let _: zbus::Result<bool> = self.proxy.call("AboutToShow", &item).await;
        self.send(item, "opened").await;
    }

    pub async fn send(&self, item: i32, event: &str) {
        let body = (item, event, Variant::from(0i32), 0u32);
        if let Err(e) = self.proxy.call_noreply("Event", &body).await {
            tracing::debug!("can't use a menu: {e}");
        }
    }

    pub async fn read(&self) -> zbus::Result<Item> {
        let body = (0i32, -1i32, Vec::<&str>::new());
        let (_, layout): (u32, Layout) = self.proxy.call("GetLayout", &body).await?;
        Ok(Item::read(layout, 0, &mut MOST.clone()).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(id: i32, props: &[(&str, Variant<'static>)], items: Vec<Layout>) -> Layout {
        let props = props.iter().map(|(name, value)| {
            let value = value.try_to_owned().unwrap();
            ((*name).to_owned(), value)
        });
        let items = items
            .into_iter()
            .map(|l| Variant::from(l).try_into_owned().unwrap());
        (id, props.collect(), items.collect())
    }

    #[test]
    fn menus_are_objects() {
        let quit = layout(7, &[("label", "_Quit __ now".into())], vec![]);
        let items = vec![
            layout(1, &[("type", "separator".into())], vec![]),
            layout(
                2,
                &[("label", "Hidden".into()), ("visible", false.into())],
                vec![],
            ),
            layout(
                3,
                &[
                    ("label", "Sync".into()),
                    ("toggle-type", "checkmark".into()),
                    ("toggle-state", 1i32.into()),
                    ("enabled", false.into()),
                    ("shortcut", vec![vec!["Control", "q"]].into()),
                ],
                vec![],
            ),
            layout(
                4,
                &[
                    ("label", "More".into()),
                    ("children-display", "submenu".into()),
                ],
                vec![quit],
            ),
        ];
        let item = Item::read(layout(0, &[], items), 0, &mut 100).unwrap();
        let mut out = Vec::new();
        item.write(&mut Emitter::new(&mut out), "t3").unwrap();
        let out = String::from_utf8(out).unwrap();
        let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(
            out,
            "@tray-item t3 { +menu t3-menu { +menu-item t3-m1 type=separator \
             +menu-item t3-m3 label=Sync disabled type=checkbox checked shortcut=Ctrl+Q \
             +menu-item t3-m4 label=More submenu \
             @menu-item t3-m4 { +menu-item t3-m7 label=\"Quit _ now\" } } }"
        );
        let two = vec![layout(1, &[], vec![]), layout(2, &[], vec![])];
        let item = Item::read(layout(0, &[], two), 0, &mut 2).unwrap();
        assert_eq!(item.items.len(), 1, "there can't be too many");
    }
}
