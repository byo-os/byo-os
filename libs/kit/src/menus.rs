//! The menus of an app, from a table with their items. What the props mean is in `services/DESKTOP.md`, and how a menu bar is
//! shown in [`crate::bar`].

use byo::Prop;

use crate::bar::{standard, title};
use crate::keys::is_shortcut;
use crate::localized::Domain;
use crate::out::{flag, val};
use crate::page::{Page, Part};

/// What the menus of an app have: names, labels and shortcuts. One that is called `-` is a line. The labels are marked with
/// [`tr_later!`](crate::tr_later), and the titles of the menus with `trc_later!("menu", …)`. They are translated when they are drawn.
pub type Items<'a> = &'a [(&'a str, &'a str, &'a str)];

/// An item that is about to be drawn, which can be changed before
pub struct Item<'a> {
    pub name: &'a str,
    pub label: String,
    /// The name of the standard one whose place it takes, if there is one of that name in this menu
    pub standard: &'a str,
    pub props: Vec<Prop>,
    /// The items of its own menu, with their IDs
    pub inside: Vec<(String, Vec<Prop>)>,
}

impl Item<'_> {
    pub fn disable(&mut self, is_disabled: bool) {
        self.props.extend(is_disabled.then(|| flag("disabled")));
    }

    /// It is one that can be on or off.
    pub fn check(&mut self, is_on: bool) {
        self.mark("checkbox", is_on);
    }

    /// It is one of several, of which one is on.
    pub fn choose(&mut self, is_on: bool) {
        self.mark("radio", is_on);
    }

    pub fn mark(&mut self, kind: &str, is_on: bool) {
        self.props.push(val("type", kind));
        self.props.extend(is_on.then(|| flag("checked")));
    }
}

/// The menus of an app, as items for its `menu`. Their IDs are `menu-` and the name. `change` says what they are like
/// now.
pub fn draw<'a>(
    texts: Domain,
    all: &'a [(&'a str, Items<'a>)],
    change: impl Fn(&mut Item<'a>),
) -> Vec<Part> {
    let menus = all.iter().map(|(label, all)| {
        Part::new("menu-item", format!("title-{label}"), |id, page| {
            page.put_with("menu-item", id, &title(texts, label), |page| {
                items(texts, page, "menu", label, all, &change);
            });
        })
    });
    menus.collect()
}

/// The name of the item whose shortcut was pressed
pub fn pressed<'a>(all: &'a [(&'a str, Items<'a>)], key: &[Prop]) -> Option<&'a str> {
    let mut items = all.iter().flat_map(|(_, items)| items.iter());
    let is_pressed = |keys: &str| !keys.is_empty() && is_shortcut(keys, key);
    let found = items.find(|(_, _, keys)| is_pressed(keys))?;
    Some(found.0)
}

/// The items of one menu, whose IDs start with `start`
pub fn items<'a, I>(
    texts: Domain,
    page: &mut Page<I>,
    start: &str,
    title: &str,
    items: Items<'a>,
    change: impl Fn(&mut Item<'a>),
) {
    for (i, &(name, label, keys)) in items.iter().enumerate() {
        if name == "-" {
            let id = match start {
                "menu" => format!("line-{title}-{i}"),
                _ => format!("line-{start}-{title}-{i}"),
            };
            page.put("menu-item", &id, &[val("type", "separator")]);
            continue;
        }
        let mut item = Item {
            name,
            label: texts.of(label),
            standard: name,
            props: Vec::new(),
            inside: Vec::new(),
        };
        change(&mut item);
        let mut props = vec![val("label", &*item.label)];
        props.extend((!keys.is_empty()).then(|| val("shortcut", keys)));
        props.extend(standard(title, item.standard));
        props.extend(item.props);
        let id = format!("{start}-{name}");
        if item.inside.is_empty() {
            page.put("menu-item", &id, &props);
            continue;
        }
        page.put_with("menu-item", &id, &props, |page| {
            for (id, props) in &item.inside {
                page.put("menu-item", id, props);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MENUS: [(&str, Items); 2] = [
        (
            "Edit",
            &[
                ("copy", "Copy", "Ctrl+C"),
                ("-", "", ""),
                ("wrap", "Wrap Lines", ""),
            ],
        ),
        ("View", &[("zoom", "Zoom", "")]),
    ];

    #[test]
    fn a_table_becomes_menus() {
        let menus = draw(crate::here!(), &MENUS, |item| match item.name {
            "copy" => item.disable(true),
            "wrap" => item.check(true),
            "zoom" => item.inside = vec![("menu-zoom-1".into(), vec![val("label", "100%")])],
            _ => {}
        });
        let mut page = Page::new(());
        for menu in menus {
            menu.draw(&mut page);
        }
        let text = String::from_utf8(page.commands).unwrap();
        for wanted in [
            "+menu-item title-Edit label=Edit standard=edit {",
            "+menu-item menu-copy label=Copy shortcut=Ctrl+C standard=copy disabled",
            "+menu-item line-Edit-1 type=separator",
            "+menu-item menu-wrap label=\"Wrap Lines\" type=checkbox checked",
            "+menu-item menu-zoom-1 label=100%",
        ] {
            assert!(text.contains(wanted), "{wanted}: {text}");
        }
        let key = [val("key", "c"), val("code", "KeyC"), flag("mod-ctrl")];
        assert_eq!(pressed(&MENUS, &key), Some("copy"));
        assert_eq!(pressed(&MENUS, &key[..2]), None);
    }
}
