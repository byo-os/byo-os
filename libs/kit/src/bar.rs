//! The menu bar of the window that is active. See "Menu bars" in `services/DESKTOP.md`.

use byo::tree::ObjectTree;

use crate::objects::{Object, is, text};

/// A menu in the bar
pub struct Title<'a> {
    pub id: String,
    pub label: &'a str,
    /// What all apps have, with the name of the app
    pub is_app: bool,
    /// What it stands for: a `menu`, or an item of one
    pub object: &'a Object,
}

/// An ID in a prop is that of the client who wrote it if it doesn't say whose it is.
pub fn whole(id: &str, of: &Object) -> String {
    match of.id.split_once(':') {
        Some((client, _)) if !id.contains(':') => format!("{client}:{id}"),
        _ => id.to_owned(),
    }
}

/// The window whose menus are shown: the active one, or that which it is a dialog of.
pub fn window(tree: &ObjectTree) -> Option<&Object> {
    let windows = tree.objects_of_type("window-info");
    let mut window = *windows.iter().find(|w| is(w, "active"))?;
    // There could be a circle.
    for _ in 0..8 {
        let parent = text(window, "parent");
        let found = windows.iter().find(|w| text(w, "window") == parent);
        match found {
            Some(found) if !parent.is_empty() => window = found,
            _ => break,
        }
    }
    Some(window)
}

pub fn titles(tree: &ObjectTree) -> Vec<Title<'_>> {
    let Some(window) = window(tree) else {
        return Vec::new();
    };
    let (target, app) = (text(window, "window"), text(window, "app-id"));
    let mut menus = tree.objects_of_type("menu");
    menus.sort_by(|a, b| a.id.cmp(&b.id));
    let of_window = |m: &Object| is(m, "window") && whole(text(m, "window"), m) == target;
    let of_app = |m: &Object| {
        !is(m, "window") && !app.is_empty() && text(m, "app-id").eq_ignore_ascii_case(app)
    };
    menus.retain(|m| of_window(m) || of_app(m));

    let standard = |name: &str| {
        let menu = menus.iter().find(|m| text(m, "standard") == name)?;
        Some(Title {
            id: menu.id.clone(),
            label: text(menu, "label"),
            is_app: name == "app",
            object: menu,
        })
    };
    // Only one of the others is shown, or there would be two that are called File.
    let priority = |m: &Object| text(m, "priority").parse::<i32>().unwrap_or(0);
    let others = menus.iter().filter(|m| !is(m, "standard"));
    let bar = others.max_by_key(|m| (priority(m), of_window(m)));
    let items = bar.into_iter().flat_map(|bar| {
        let items = bar.children.iter().filter_map(|c| tree.get(c));
        let items = items.filter(|i| i.kind.as_type() == Some("menu-item"));
        items.filter(|i| !text(i, "label").is_empty())
    });
    let items = items.map(|item| Title {
        id: item.id.clone(),
        label: text(item, "label"),
        is_app: false,
        object: item,
    });
    let all = standard("app").into_iter().chain(items);
    all.chain(standard("window")).collect()
}
