//! The menu bar of the window that is active. See "Menu bars" in `services/DESKTOP.md`.

use byo::Prop;
use byo::tree::ObjectTree;

use crate::localized::Domain;
use crate::objects::{Object, is, text};
use crate::out::val;

/// Items of the standard Edit menu that apps can have themselves, see `DESKTOP.md`
const EDIT: [&str; 15] = [
    "undo",
    "redo",
    "cut",
    "copy",
    "paste",
    "paste-plain",
    "delete",
    "select-all",
    "find",
    "find-next",
    "find-previous",
    "replace",
    "speak",
    "stop-speaking",
    "dictate",
];

/// The same for the tabs in the menu Window
const TABS: [&str; 5] = [
    "previous-tab",
    "next-tab",
    "all-tabs",
    "detach-tab",
    "merge-windows",
];

/// What the menu with the name of the app has. Apps can have these in File, too, which is where one sees them if there
/// is no such menu, and nowhere else.
const APP: [&str; 3] = ["about", "settings", "quit"];

/// The props of a title in the menu bar of an app. Edit, Window and Help are the standard ones, which the
/// items of the app are added to. `label` is in English, and was marked with [`trc_later!("menu", …)`](crate::trc_later) by the
/// program whose texts are in `texts`.
pub fn title(texts: Domain, label: &str) -> Vec<Prop> {
    let mut props = vec![val("label", texts.say(Some("menu"), label, &[]))];
    if let "Edit" | "Window" | "Help" = label {
        props.push(val("standard", label.to_lowercase()));
    }
    props
}

/// The prop of an item in the menu `title` that takes the place of a standard one with that name, or is in the menu of
/// the app anyway
pub fn standard(title: &str, name: &str) -> Option<Prop> {
    let names = match title {
        _ if APP.contains(&name) => &APP[..],
        "Edit" => &EDIT[..],
        "Window" => &TABS[..],
        _ => &[],
    };
    names.contains(&name).then(|| val("standard", name))
}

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

/// The whole IDs in a prop that is a list of them
fn all<'a>(ids: &'a str, of: &'a Object) -> impl Iterator<Item = String> + 'a {
    ids.split_whitespace().map(|id| whole(id, of))
}

/// The active window. If the desktop itself asks something, it is the one below that.
pub fn active(tree: &ObjectTree) -> Option<&Object> {
    let windows = tree.objects_of_type("window-info");
    let active = *windows.iter().find(|w| is(w, "active"))?;
    if !is(active, "over") {
        return Some(active);
    }
    let is_below = |w: &&Object| {
        !is(w, "unlisted")
            && !is(w, "minimized")
            && ["space", "screen"]
                .iter()
                .all(|p| text(w, p) == text(active, p))
    };
    let order = |w: &&Object| text(w, "order").parse::<i64>().unwrap_or(0);
    windows.into_iter().filter(is_below).max_by_key(order)
}

/// The window whose menus are shown: the active one, or that which it is a dialog of
pub fn window(tree: &ObjectTree) -> Option<&Object> {
    active(tree).map(|w| owner(tree, w))
}

/// The window that `window` is a dialog of, or itself
pub fn owner<'a>(tree: &'a ObjectTree, mut window: &'a Object) -> &'a Object {
    let windows = tree.objects_of_type("window-info");
    // There could be a circle.
    for _ in 0..8 {
        let parent = text(window, "parent");
        let found = windows.iter().find(|w| text(w, "window") == parent);
        match found {
            Some(found) if !parent.is_empty() => window = found,
            _ => break,
        }
    }
    window
}

/// The menu bar of whoever is behind all windows, which is shown while none of them is active
pub fn desktop(tree: &ObjectTree) -> Option<&Object> {
    let menus = tree.objects_of_type("menu").into_iter();
    menus
        .filter(|m| is(m, "desktop") && is(m, "window"))
        .min_by(|a, b| a.id.cmp(&b.id))
}

/// The menus of the window `target` of an app, also those that aren't shown
fn menus<'a>(tree: &'a ObjectTree, target: &str, app: &str) -> Vec<&'a Object> {
    let mut menus = tree.objects_of_type("menu");
    menus.sort_by(|a, b| a.id.cmp(&b.id));
    let of_window = |m: &Object| all(text(m, "window"), m).any(|id| id == target);
    let client = target.split_once(':').map(|(client, _)| client);
    let of_app = |m: &Object| {
        let is_same = !app.is_empty() && text(m, "app-id").eq_ignore_ascii_case(app);
        // One that only says that it is a menu bar is for all windows of the program that made it.
        let is_own = is(m, "bar") && !is(m, "app-id");
        let is_theirs = || m.id.split_once(':').map(|(of, _)| of) == client;
        !is(m, "window") && (is_same || is_own && is_theirs())
    };
    menus.retain(|m| of_window(m) || of_app(m));
    // Only one of them is shown, or there would be two that are called File.
    let priority = |m: &Object| text(m, "priority").parse::<i32>().unwrap_or(0);
    menus.sort_by_key(|m| (priority(m), of_window(m)));
    menus
}

/// The items of a menu. One with `type=items` stands for all in the menu or item that `from` names.
pub fn items<'a>(tree: &'a ObjectTree, menu: &Object) -> Vec<&'a Object> {
    let of = |menu: &Object| -> Vec<&'a Object> {
        let items = menu.children.iter().filter_map(|c| tree.get(c));
        let is_item = |i: &&Object| i.kind.as_type() == Some("menu-item");
        items.filter(is_item).collect()
    };
    let mut all = Vec::new();
    for item in of(menu) {
        if text(item, "type") != "items" {
            all.push(item);
            continue;
        }
        let from = tree.get(&whole(text(item, "from"), item));
        let others = from.map(of).unwrap_or_default().into_iter();
        // What has taken the place of a standard one is there already.
        let is_there = |i: &Object| is(i, "standard") && role(i).is_none();
        all.extend(others.filter(|i| !is_there(i) && text(i, "type") != "items"));
    }
    all
}

/// Which of `about`, `settings` and `quit` an item is. The names of `byo-menus` and of `standard` count first, then keys
/// that mean the same everywhere.
pub fn role(item: &Object) -> Option<&'static str> {
    let name = match text(item, "standard") {
        "" => item.id.rsplit(':').next().unwrap_or_default(),
        standard => standard,
    };
    let name = name.strip_prefix("app-").unwrap_or(name);
    let known = APP.into_iter().find(|own| *own == name);
    known.or(match text(item, "shortcut") {
        "Ctrl+," | "Super+," => Some("settings"),
        "Ctrl+Q" | "Super+Q" => Some("quit"),
        _ => None,
    })
}

/// The menu with the name of the app that is shown next to `menu`, if that is one of the same menu bar or in one
fn app_menu<'a>(tree: &'a ObjectTree, menu: &Object) -> Option<&'a Object> {
    let mut top = tree.get(&menu.id)?;
    while let Some(outer) = top.parent.as_ref().and_then(|p| tree.get(p)) {
        top = outer;
    }
    if top.kind.as_type() != Some("menu") {
        return None;
    }
    let client = |id: &str| id.split_once(':').map(|(client, _)| client.to_owned());
    // The desktop has one, too.
    let is_beside = |app: &&Object| {
        let target = whole(text(app, "window"), app);
        match is(top, "window") {
            true => all(text(top, "window"), top).any(|id| id == target),
            // The other one is for the window that is active, whoever has made this one.
            false if is(top, "app-id") => text(app, "window") != "all",
            false => is(top, "bar") && client(&top.id) == client(&target),
        }
    };
    let mut menus = tree.objects_of_type("menu").into_iter();
    menus.find(|m| text(m, "standard") == "app" && m.id != top.id && is_beside(m))
}

/// The items of a menu that are shown while the menu with the name of the app is next to it: without Settings, Quit and
/// About, if that has them.
pub fn items_beside_app<'a>(tree: &'a ObjectTree, menu: &Object) -> Vec<&'a Object> {
    let mut all = items(tree, menu);
    let Some(app) = app_menu(tree, menu) else {
        return all;
    };
    let theirs: Vec<_> = items(tree, app).into_iter().filter_map(role).collect();
    let is_there = |i: &Object| role(i).is_some_and(|r| theirs.contains(&r));
    all.retain(|i| !i.children.is_empty() || !is_there(i));
    all
}

/// The titles that a menu bar for `window` has of its own, or one that was written for it
pub fn own_titles<'a>(tree: &'a ObjectTree, window: &Object) -> Vec<&'a Object> {
    own(
        tree,
        menus(tree, text(window, "window"), text(window, "app-id")),
    )
}

fn own<'a>(tree: &'a ObjectTree, mut menus: Vec<&'a Object>) -> Vec<&'a Object> {
    menus.retain(|m| !is(m, "standard"));
    let mut items = menus.last().map(|m| items(tree, m)).unwrap_or_default();
    items.retain(|i| !text(i, "label").is_empty());
    items
}

/// The menus of the window that is active, or of the desktop
pub fn titles(tree: &ObjectTree) -> Vec<Title<'_>> {
    match (window(tree), desktop(tree)) {
        (Some(window), _) => titles_of(tree, text(window, "window"), text(window, "app-id")),
        (None, Some(bar)) => titles_of(tree, &whole(text(bar, "window"), bar), ""),
        (None, None) => Vec::new(),
    }
}

/// The menus of the window `target` of an app
pub fn titles_of<'a>(tree: &'a ObjectTree, target: &str, app: &str) -> Vec<Title<'a>> {
    let menus = menus(tree, target, app);
    let standard = menus.clone();
    arranged(tree, menus, &standard)
}

/// What `titles_of` will be once someone uses the window, as only that one has the standard ones. The names of these
/// are the same for all, except for the first one, which is that of the app.
pub fn titles_before<'a>(tree: &'a ObjectTree, target: &str, app: &str) -> Vec<Title<'a>> {
    let mut all = tree.objects_of_type("menu");
    all.retain(|m| is(m, "standard"));
    all.sort_by(|a, b| a.id.cmp(&b.id));
    arranged(tree, menus(tree, target, app), &all)
}

fn arranged<'a>(
    tree: &'a ObjectTree,
    menus: Vec<&'a Object>,
    all: &[&'a Object],
) -> Vec<Title<'a>> {
    let standard = |name: &str| {
        let menu = all.iter().find(|m| text(m, "standard") == name)?;
        Some(Title {
            id: menu.id.clone(),
            label: text(menu, "label"),
            is_app: name == "app",
            object: menu,
        })
    };
    let own = own(tree, menus).into_iter();
    let mut own: Vec<Title> = own
        .map(|item| Title {
            id: item.id.clone(),
            label: text(item, "label"),
            is_app: false,
            object: item,
        })
        .collect();
    let is_for = |title: &Title, name: &str| text(title.object, "standard") == name;
    // The items of the app are in the standard menus then.
    let last = standard("window");
    if last.is_some() {
        own.retain(|t| !is_for(t, "window"));
    }
    let help = standard("help");
    if help.is_some() {
        own.retain(|t| !is_for(t, "help"));
    }
    if let Some(edit) = standard("edit") {
        match own.iter().position(|t| is_for(t, "edit")) {
            Some(at) => own[at] = edit,
            // After File, or whatever the first one is called
            None => own.insert(own.len().min(1), edit),
        }
    }
    let first = standard("app").into_iter();
    first.chain(own).chain(last).chain(help).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;

    fn tree(text: &str) -> ObjectTree {
        let mut tree = ObjectTree::new();
        let window = "+window-info w:1 window=a:w app-id=x active";
        let commands = parse(&format!("{window} {text}")).unwrap();
        tree.apply(&commands, str::to_owned, |_, _| ());
        tree
    }

    const OWN: &str = "+menu a:bar window=w {
        +menu-item a:file label=File
        +menu-item a:view label=View
        +menu-item a:edit label=Edit standard=edit {
            +menu-item a:copy label='Copy color' standard=copy
            +menu-item a:mix label=Mix
        }
        +menu-item a:window label=Window standard=window { +menu-item a:float label=Float }
    }";

    #[test]
    fn questions_of_the_desktop_have_no_menus() {
        let shown = |windows: &str| window(&tree(windows)).map(|w| w.id.clone());
        let two = "+window-info w:1 window=a:w order=10 +window-info w:2 window=b:w order=20";
        let ask = "+window-info w:3 window=controls:ask order=100030 active unlisted over";
        assert_eq!(shown(&format!("{two} {ask}")).as_deref(), Some("w:2"));
        assert_eq!(
            shown(&format!("{two} minimized {ask}")).as_deref(),
            Some("w:1")
        );
    }

    #[test]
    fn menus_for_several_windows() {
        let ids = |menus: &str, window: &str| -> Vec<String> {
            let tree = tree(menus);
            let titles = titles_of(&tree, window, "x");
            titles.iter().map(|t| t.id.clone()).collect()
        };
        let some = "+menu a:bar window=\"w v\" { +menu-item a:file label=File }";
        assert_eq!(ids(some, "a:w"), ["a:file"]);
        assert_eq!(ids(some, "a:v"), ["a:file"]);
        assert!(ids(some, "a:u").is_empty());
        let all = "+menu a:bar bar { +menu-item a:file label=File }";
        assert_eq!(ids(all, "a:u"), ["a:file"]);
        assert!(ids(all, "b:u").is_empty());
        // Others that aren't menu bars
        assert!(ids("+menu a:tray { +menu-item a:quit label=Quit }", "a:w").is_empty());
        // A window can have one of its own.
        let both = format!("{all} +menu a:bar2 window=v {{ +menu-item a:game label=Game }}");
        assert_eq!(ids(&both, "a:v"), ["a:game"]);
        assert_eq!(ids(&both, "a:w"), ["a:file"]);
    }

    #[test]
    fn settings_are_there_once() {
        let file = "{ +menu-item a:file label=File {
                +menu-item a:new label=New
                +menu-item a:prefs label=Settings… shortcut='Ctrl+,'
                +menu-item a:end label=Exit standard=quit
                +menu-item a:about label=About { +menu-item a:deep label=Deep }
            } }";
        let app = "+menu m:app window=a:w standard=app label=X {
                +menu-item m:app-about label='About X'
                +menu-item m:app-start-0 label=Settings… standard=settings
                +menu-item m:app-quit label='Quit X'
            }";
        let labels = |all: &str, id: &str| -> Vec<String> {
            let tree = tree(all);
            let items = items_beside_app(&tree, tree.get(&id.to_owned()).unwrap());
            items.iter().map(|i| text(i, "label").to_owned()).collect()
        };
        let all = ["New", "Settings…", "Exit", "About"];
        // Without a menu of the app, or with that of another window, nothing is missing.
        assert_eq!(
            labels(&format!("+menu a:bar window=w {file}"), "a:file"),
            all
        );
        let other = format!("+menu a:bar window=v {file} {app}");
        assert_eq!(labels(&other, "a:file"), all);
        let desktop = "+menu desk:app window=all standard=app label=Desktop";
        for bar in ["window=w", "bar", "app-id=x"] {
            let both = format!("{desktop} +menu a:bar {bar} {file} {app}");
            assert_eq!(labels(&both, "a:file"), ["New", "About"], "{bar}");
            assert_eq!(labels(&both, "m:app"), ["About X", "Settings…", "Quit X"]);
        }
        // What an icon in the panel opens has nothing to do with it.
        let tray = format!("+menu a:tray {file} {app}");
        assert_eq!(labels(&tray, "a:file"), all);
        // One without Settings doesn't hide them.
        let bare = "+menu m:app window=a:w standard=app { +menu-item m:app-quit label=Quit }";
        let bare = format!("+menu a:bar window=w {file} {bare}");
        assert_eq!(labels(&bare, "a:file"), ["New", "Settings…", "About"]);
        assert_eq!(
            standard("File", "settings"),
            Some(val("standard", "settings"))
        );
        assert_eq!(standard("File", "copy"), None);
    }

    #[test]
    fn standard_menus_take_the_place_of_own_ones() {
        let labels = |tree: &ObjectTree| -> Vec<String> {
            titles(tree).iter().map(|t| t.id.clone()).collect()
        };
        // Nobody has the standard ones, so they are as the app made them.
        let own = ["a:file", "a:view", "a:edit", "a:window"];
        assert_eq!(labels(&tree(OWN)), own);
        let standard = "+menu m:edit window=a:w standard=edit label=Edit {
                +menu-item m:paste label=Paste
                +menu-item m:more type=items from=a:edit
            }
            +menu m:window window=a:w standard=window label=Window
            +menu m:app window=a:w standard=app label=X";
        let all = tree(&format!("{OWN} {standard}"));
        let expected = ["m:app", "a:file", "a:view", "m:edit", "m:window"];
        assert_eq!(labels(&all), expected);
        let edit = items(&all, all.get(&"m:edit".to_owned()).unwrap());
        let edit: Vec<_> = edit.iter().map(|i| text(i, "label")).collect();
        assert_eq!(edit, ["Paste", "Mix"]);
        // Without an active window, there are those of the desktop.
        let behind = "+menu d:bar window=all desktop { +menu-item d:go label=Go }
            +menu m:window window=d:all standard=window label=Window";
        let mut all = tree(&format!("{OWN} {behind}"));
        assert_eq!(labels(&all), ["a:file", "a:view", "a:edit", "a:window"]);
        let gone = parse("@window-info w:1 ~active").unwrap();
        all.apply(&gone, str::to_owned, |_, _| ());
        assert_eq!(labels(&all), ["d:go", "m:window"]);
        // Help comes last, and has the items of the app in it.
        let own_help = "+menu-item a:help label=Help standard=help";
        let bar = OWN.replace(
            "+menu-item a:view",
            &format!("{own_help} +menu-item a:view"),
        );
        let without = tree(&format!("{bar} {standard}"));
        assert!(labels(&without).contains(&"a:help".to_owned()));
        let help = "+menu m:help window=a:w standard=help label=Help";
        let with = tree(&format!("{bar} {standard} {help}"));
        assert_eq!(labels(&with)[4..], ["m:window", "m:help"]);
        // One that says nothing about it
        let other = "+menu a:bar window=w { +menu-item a:f label=Game +menu-item a:v label=View }";
        let other = tree(&format!("{other} {standard}"));
        assert_eq!(
            labels(&other),
            ["m:app", "a:f", "m:edit", "a:v", "m:window"]
        );
    }
}
