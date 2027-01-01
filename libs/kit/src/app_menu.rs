//! Where the items of the menu with the name of the app go if its menus are in its windows. It isn't shown there, as its
//! items have other places on such desktops: “Quit” in File, “Settings” in Edit, “About” in Help. Apps don't have to know
//! about that, and platforms with a menu of the app show it as it is. The items stay those of whoever made them, and are only shown somewhere else.

use byo::tree::{ObjectState, ObjectTree};

use crate::bar;
use crate::objects::{is, text};
use crate::{tr, trc};

/// One of the menus of an app
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuTitle {
    pub id: String,
    pub label: String,
    /// It is what all apps have, with the name of the app. Windows don't show it, but what is in it.
    pub is_app: bool,
    /// Which of those that are the same everywhere it is, such as `edit`
    pub standard: String,
}

impl From<bar::Title<'_>> for MenuTitle {
    fn from(title: bar::Title) -> Self {
        Self {
            label: title.label.to_owned(),
            is_app: title.is_app,
            standard: text(title.object, "standard").to_owned(),
            id: title.id,
        }
    }
}

/// The menus of a window, and what is in that of the app
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Titles {
    pub titles: Vec<MenuTitle>,
    pub app_items: Vec<AppItem>,
}

impl Titles {
    fn has_standard(&self) -> bool {
        self.titles.iter().any(|t| t.is_app)
    }

    /// Those of the window `id` as they are now, if they were these before, or nothing if it should look as it did. `app` is the `app-id`, and `name` what the app is
    /// called, if it should have the standard ones before anyone has used it.
    pub fn next(&self, tree: &ObjectTree, id: &str, app: &str, name: &str) -> Option<Self> {
        let new = bar::titles_of(tree, id, app).into_iter();
        let mut new = Self {
            titles: new.map(MenuTitle::from).collect(),
            app_items: Vec::new(),
        };
        // Only the window that one uses has the standard ones. The others look as they did when they were that.
        if !new.has_standard() && self.has_standard() {
            return None;
        }
        if new.has_standard() || name.is_empty() {
            new.app_items = items(tree, &new.titles);
            return Some(new);
        }
        // Nobody has used it since windows have menus.
        let all = bar::titles_before(tree, id, app).into_iter();
        let mut all: Vec<_> = all.map(MenuTitle::from).collect();
        // While no window is active, the one of the app isn't there, but whoever makes the others makes that.
        let menus = tree.objects_of_type("menu");
        let maker = menus.iter().find(|m| text(m, "standard") == "edit");
        let maker = maker.and_then(|m| m.id.split_once(':'));
        if let Some((client, _)) = maker.filter(|_| all.iter().all(|t| !t.is_app)) {
            let app = MenuTitle {
                id: format!("{client}:app"),
                label: String::new(),
                is_app: true,
                standard: "app".to_owned(),
            };
            all.insert(0, app);
        }
        for title in all.iter_mut().filter(|t| t.is_app) {
            title.label = name.to_owned();
        }
        Some(Self {
            app_items: items_before(tree, &all),
            titles: all,
        })
    }

    /// As they are in a row, see [`in_row`]
    pub fn in_row(&self) -> Vec<Shown> {
        in_row(&self.titles, &self.app_items)
    }
}

/// Which of the places an item belongs to
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    About,
    Settings,
    Quit,
    /// It hides or shows windows.
    Windows,
    Other,
}

/// One of the items in the menu of the app
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppItem {
    pub id: String,
    pub role: Role,
}

/// A title as it is shown in a window
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// The menu, or nothing if there is none, and only what comes after its items
    pub id: String,
    pub label: String,
    /// Items of the menu of the app that come at the end, with a line before each group
    pub groups: Vec<Vec<String>>,
}

impl Shown {
    fn new(label: &str) -> Self {
        Self {
            id: String::new(),
            label: label.to_owned(),
            groups: Vec::new(),
        }
    }
}

/// How deep the menus of an app are looked through for something that it has itself
const DEPTH: u32 = 4;

/// What an item with this name would be. Only for those that say nothing better.
fn role_of_label(label: &str) -> Role {
    let label = label.trim_end_matches(['…', '.']).to_lowercase();
    let first = label.split(' ').next().unwrap_or_default();
    match (first, label.as_str()) {
        _ if label == plain(tr!("Settings…")) => Role::Settings,
        ("about", _) => Role::About,
        ("quit", _) | (_, "exit") => Role::Quit,
        (_, "settings" | "preferences") => Role::Settings,
        _ => Role::Other,
    }
}

fn role(item: &ObjectState) -> Role {
    match bar::role(item) {
        Some("about") => return Role::About,
        Some("settings") => return Role::Settings,
        Some("quit") => return Role::Quit,
        _ => {}
    }
    let known = match text(item, "standard") {
        "" => item.id.rsplit(':').next().unwrap_or_default(),
        standard => standard,
    };
    match known {
        "app-hide" | "app-console" | "hide" => Role::Windows,
        _ => Role::Other,
    }
}

fn plain(label: &str) -> String {
    label.trim_end_matches(['…', '.']).to_lowercase()
}

/// What the app has in its own menus: the roles of these items, and their names
#[derive(Default)]
struct Own {
    roles: Vec<Role>,
    labels: Vec<String>,
}

impl Own {
    /// Look through a menu. `maker` is who made the standard ones, whose own items don't count: the titles of windows are
    /// there, too.
    fn look(&mut self, tree: &ObjectTree, menu: &ObjectState, maker: Option<&str>, depth: u32) {
        for item in bar::items(tree, menu) {
            let is_of = |maker: &str| item.id.split_once(':').is_some_and(|(of, _)| of == maker);
            let label = text(item, "label");
            if maker.is_some_and(is_of) || label.is_empty() {
                continue;
            }
            let role = match role(item) {
                Role::Other => role_of_label(label),
                role => role,
            };
            self.roles.push(role);
            self.labels.push(plain(label));
            if depth > 0 {
                self.look(tree, item, maker, depth - 1);
            }
        }
    }
}

/// What the app has in all `titles` but the one with its name, which `maker` has made
fn own(tree: &ObjectTree, titles: &[MenuTitle], maker: Option<&str>) -> Own {
    let mut own = Own::default();
    for title in titles.iter().filter(|t| !t.is_app) {
        let Some(menu) = tree.get(&title.id) else {
            continue;
        };
        // `byo-menus` may have written the other menus, too, for an app without any.
        let is_standard = menu.kind.as_type() == Some("menu");
        own.look(tree, menu, maker.filter(|_| is_standard), DEPTH);
    }
    own
}

/// The items of the menu of the app that the other `titles` don't have already
fn items(tree: &ObjectTree, titles: &[MenuTitle]) -> Vec<AppItem> {
    let Some(app) = titles.iter().find(|t| t.is_app) else {
        return Vec::new();
    };
    let maker = app.id.split_once(':').map(|(client, _)| client);
    let own = own(tree, titles, maker);
    let menu = tree.get(&app.id);
    let all = menu.map(|m| bar::items(tree, m)).unwrap_or_default();
    let mut found = Vec::new();
    for item in all {
        let label = text(item, "label");
        if label.is_empty() || is(item, "alternate") {
            continue;
        }
        let role = role(item);
        let is_there = match role {
            Role::Windows => false,
            Role::Other => own.labels.contains(&plain(label)),
            role => own.roles.contains(&role),
        };
        if !is_there {
            let id = item.id.clone();
            found.push(AppItem { id, role });
        }
    }
    found
}

/// What there will be once someone uses the window. `byo-menus` always has these.
fn items_before(tree: &ObjectTree, titles: &[MenuTitle]) -> Vec<AppItem> {
    let Some(app) = titles.iter().find(|t| t.is_app) else {
        return Vec::new();
    };
    let Some((maker, _)) = app.id.split_once(':') else {
        return Vec::new();
    };
    let own = own(tree, titles, Some(maker));
    let item = |name: &str, role| AppItem {
        id: format!("{maker}:{name}"),
        role,
    };
    let mut all = vec![
        item("app-hide", Role::Windows),
        item("app-quit", Role::Quit),
    ];
    all.retain(|i| i.role == Role::Windows || !own.roles.contains(&i.role));
    all
}

/// The IDs of those that belong to one of `roles`
fn of(items: &[AppItem], roles: &[Role]) -> Vec<String> {
    let all = items.iter().filter(|i| roles.contains(&i.role));
    all.map(|i| i.id.clone()).collect()
}

fn is_called(title: &MenuTitle, name: &str) -> bool {
    let translated = match name {
        "file" => trc!("menu", "File"),
        "edit" => trc!("menu", "Edit"),
        "view" => trc!("menu", "View"),
        "window" => trc!("menu", "Window"),
        "help" => trc!("menu", "Help"),
        "tools" => trc!("menu", "Tools"),
        _ => name,
    };
    // Those of other programs are often in English, whatever the language is.
    title.standard == name || title.label.eq_ignore_ascii_case(name) || title.label == translated
}

/// The titles of a row, with the items of the menu of the app at the end of the others
fn in_row(titles: &[MenuTitle], items: &[AppItem]) -> Vec<Shown> {
    let own: Vec<_> = titles.iter().filter(|t| !t.is_app).collect();
    let named = |name: &str| own.iter().position(|t| is_called(t, name));
    let shown = |t: &&MenuTitle| Shown {
        id: t.id.clone(),
        label: t.label.clone(),
        groups: Vec::new(),
    };
    let mut row: Vec<Shown> = own.iter().map(shown).collect();
    let (edit, window, help, tools) = (
        named("edit"),
        named("window"),
        named("help"),
        named("tools"),
    );
    let quit = of(items, &[Role::Quit]);
    let settings = of(items, &[Role::Settings]);
    let mut others = of(items, &[Role::Other]);
    let windows = of(items, &[Role::Windows]);

    // The first menu is that for the app and its files, whatever it is called.
    let is_common = |t: &&MenuTitle| {
        let common = ["edit", "view", "window", "help", "tools"];
        common.iter().any(|name| is_called(t, name))
    };
    let first = own.first().filter(|t| !is_common(t)).map(|_| 0);
    let mut file = named("file").or(first);
    let needs_file = !quit.is_empty() || edit.is_none() && !settings.is_empty();
    // Those that come later are moved by one if it has to be made.
    let mut moved = 0;
    if file.is_none() && needs_file {
        row.insert(0, Shown::new(trc!("menu", "File")));
        (file, moved) = (Some(0), 1);
    }
    let mut add = |at: Option<usize>, group: Vec<String>| {
        if let Some(menu) = at
            .and_then(|at| row.get_mut(at))
            .filter(|_| !group.is_empty())
        {
            menu.groups.push(group);
        }
    };
    let after = |at: Option<usize>| at.map(|at| at + moved);
    add(after(edit).or(file), settings);
    add(file, quit);
    match window {
        Some(_) => add(after(window), windows),
        None => others.extend(windows),
    }
    let about = of(items, &[Role::About]);
    if help.is_some() {
        add(after(help), about);
    } else if !about.is_empty() {
        let mut made = Shown::new(trc!("menu", "Help"));
        made.groups.push(about);
        row.push(made);
    }
    if others.is_empty() {
        return row;
    }
    match after(tools) {
        Some(at) => row[at].groups.push(others),
        None => {
            let end = row.len()
                - usize::from(row.last().is_some_and(|t| t.label == trc!("menu", "Help")));
            let mut made = Shown::new(trc!("menu", "Tools"));
            made.groups.push(others);
            row.insert(after(window).or(after(help)).unwrap_or(end), made);
        }
    }
    row
}

/// Behind a button, all menus are in one, and the items of the app are at the end of that.
pub fn in_button(all: &Titles) -> (Vec<Shown>, Vec<Vec<String>>) {
    let (titles, items) = (&all.titles, &all.app_items);
    let own = titles.iter().filter(|t| !t.is_app);
    let shown = own.map(|t| Shown {
        id: t.id.clone(),
        label: t.label.clone(),
        groups: Vec::new(),
    });
    let mut groups = vec![
        of(items, &[Role::Other]),
        of(items, &[Role::Windows]),
        of(items, &[Role::About]),
    ];
    groups[0].extend(of(items, &[Role::Settings]));
    groups[2].extend(of(items, &[Role::Quit]));
    groups.retain(|g| !g.is_empty());
    (shown.collect(), groups)
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;

    const APP: &str = "+menu m:app standard=app label=Notes {
        +menu-item m:app-about label='About Notes'
        +menu-item m:app-about-line type=separator
        +menu-item m:app-start-0 label='New Note'
        +menu-item m:app-start-1 label=Settings… shortcut='Ctrl+,'
        +menu-item m:app-line type=separator
        +menu-item m:app-console label=Console type=checkbox
        +menu-item m:app-hide label='Hide Notes'
        +menu-item m:app-quit label='Quit Notes' shortcut=Super+Q
    }";

    fn title(id: &str, label: &str) -> MenuTitle {
        let standard = match id.strip_prefix("m:") {
            Some(name) => name.to_owned(),
            None => String::new(),
        };
        MenuTitle {
            is_app: standard == "app",
            id: id.to_owned(),
            label: label.to_owned(),
            standard,
        }
    }

    /// The titles, each with the items that were added to it, without who made them
    fn row(others: &str, titles: &[(&str, &str)]) -> Vec<String> {
        let mut tree = ObjectTree::new();
        let commands = parse(&format!("{APP} {others}")).unwrap();
        tree.apply(&commands, str::to_owned, |_, _| ());
        let mut all = vec![title("m:app", "Notes")];
        all.extend(titles.iter().map(|(id, label)| title(id, label)));
        let row = in_row(&all, &items(&tree, &all));
        let line = |t: &Shown| {
            let groups = t.groups.iter().map(|g| g.join("+"));
            let all: Vec<_> = std::iter::once(t.label.clone()).chain(groups).collect();
            all.join(" | ").replace("m:app-", "")
        };
        row.iter().map(line).collect()
    }

    #[test]
    fn each_item_has_its_place() {
        let all = [
            ("a:file", "File"),
            ("m:edit", "Edit"),
            ("a:view", "View"),
            ("m:window", "Window"),
            ("m:help", "Help"),
        ];
        let expected = [
            "File | quit",
            "Edit | start-1",
            "View",
            "Tools | start-0",
            "Window | console+hide",
            "Help | about",
        ];
        assert_eq!(row("", &all), expected);
        // The first one is that of the app, also with another name.
        let game = row("", &[("a:game", "Game"), ("m:window", "Window")]);
        let expected = [
            "Game | start-1 | quit",
            "Tools | start-0",
            "Window | console+hide",
            "Help | about",
        ];
        assert_eq!(game, expected);
    }

    #[test]
    fn missing_menus_are_made() {
        let expected = [
            "File | start-1 | quit",
            "Tools | start-0+console+hide",
            "Help | about",
        ];
        assert_eq!(row("", &[]), expected);
        let some = row("", &[("m:edit", "Edit"), ("a:tools", "Tools")]);
        let expected = [
            "File | quit",
            "Edit | start-1",
            "Tools | start-0+console+hide",
            "Help | about",
        ];
        assert_eq!(some, expected);
    }

    #[test]
    fn nothing_is_there_twice() {
        let own = "+menu a:bar window=w {
                +menu-item a:file label=File {
                    +menu-item a:n label='New Note…'
                    +menu-item a:x label=Exit
                }
                +menu-item a:t label=Tools { +menu-item a:s label=Preferences… }
                +menu-item a:h label=Help { +menu-item a:about label='About This' }
            }";
        let titles = [("a:file", "File"), ("a:t", "Tools"), ("a:h", "Help")];
        let expected = ["File", "Tools | console+hide", "Help"];
        assert_eq!(row(own, &titles), expected);
        // Windows in the standard menu can be called anything.
        let windows = "+menu m:window { +menu-item m:window-1 label='About Cats' }";
        let all = row(windows, &[("a:file", "File"), ("m:window", "Window")]);
        assert_eq!(all.last().unwrap(), "Help | about");
    }

    #[test]
    fn behind_a_button() {
        let item = |name: &str, role| AppItem {
            id: format!("m:{name}"),
            role,
        };
        let app_items = vec![
            item("about", Role::About),
            item("new", Role::Other),
            item("settings", Role::Settings),
            item("quit", Role::Quit),
        ];
        let titles = vec![title("m:app", "Notes"), title("a:file", "File")];
        let (menus, groups) = in_button(&Titles { titles, app_items });
        assert_eq!(menus.len(), 1);
        assert_eq!(groups, [["m:new", "m:settings"], ["m:about", "m:quit"]]);
    }
}
