//! Edit and Window, which are the same in every app: who can do what is in them. See "Edit and Window"
//! in `DESKTOP.md`.

use byo::Prop;
use byo::tree::ObjectTree;
use byo_kit::bar::{own_titles, whole};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, shorten};
use byo_kit::{tr, tr_later, tr_now, trc};

use crate::{Does, Making, Object, has_action, is, text};

/// Names, labels and keys of what is always in Edit. There is a line for each empty one.
const EDIT: [(&str, &str, &str); 9] = [
    ("undo", tr_later!("Undo"), "Ctrl+Z"),
    ("redo", tr_later!("Redo"), "Ctrl+Shift+Z"),
    ("", "", ""),
    ("cut", tr_later!("Cut"), "Ctrl+X"),
    ("copy", tr_later!("Copy"), "Ctrl+C"),
    ("paste", tr_later!("Paste"), "Ctrl+V"),
    (
        "paste-plain",
        tr_later!("Paste and Match Style"),
        "Ctrl+Shift+V",
    ),
    ("delete", tr_later!("Delete"), ""),
    ("select-all", tr_later!("Select All"), "Ctrl+A"),
];

/// Those that are only there if the app or the focus knows them
const FIND: [(&str, &str, &str); 4] = [
    ("find", tr_later!("Find…"), "Ctrl+F"),
    ("find-next", tr_later!("Find Next"), "Ctrl+G"),
    ("find-previous", tr_later!("Find Previous"), "Ctrl+Shift+G"),
    ("replace", tr_later!("Find and Replace…"), "Ctrl+Alt+F"),
];

/// The same, below those
const SPEECH: [(&str, &str, &str); 3] = [
    ("speak", tr_later!("Start Speaking"), ""),
    ("stop-speaking", tr_later!("Stop Speaking"), ""),
    ("dictate", tr_later!("Start Dictation"), ""),
];

/// The same in Window, for apps with tabs
const TABS: [(&str, &str, &str); 5] = [
    (
        "previous-tab",
        tr_later!("Show Previous Tab"),
        "Control+Shift+Tab",
    ),
    ("next-tab", tr_later!("Show Next Tab"), "Control+Tab"),
    ("all-tabs", tr_later!("Show All Tabs"), "Ctrl+Shift+\\"),
    ("detach-tab", tr_later!("Move Tab to New Window"), ""),
    ("merge-windows", tr_later!("Merge All Windows"), ""),
];

/// How long the title of a window can be in the menu
const TITLE: usize = 60;

/// What an item of the app says that is shown in the place of a standard one
const SHOWN: [&str; 5] = ["label", "shortcut", "type", "checked", "icon"];

fn client(id: &str) -> &str {
    id.split_once(':').map_or("", |(client, _)| client)
}

/// Whether this is a program that was started as an app, rather than one of our daemons
fn is_app(client: &str) -> bool {
    client.starts_with("app-") || client.starts_with("attached-")
}

/// What the app and whatever has the focus say about the standard menus
pub struct Standard<'a> {
    /// `app-actions` of what has the focus, for each seat
    focused: Vec<&'a Object>,
    /// Those of the app itself, and of its tabs
    beside: Vec<&'a Object>,
    /// Items of the app that take the place of standard ones
    own: Vec<&'a Object>,
    /// The titles in the menu bar of the app with what is added to ours
    edit: Option<&'a Object>,
    window: Option<&'a Object>,
    help: Option<&'a Object>,
    /// The app has an Edit that knows nothing about this.
    has_other_edit: bool,
    /// The same for Help
    has_other_help: bool,
}

impl<'a> Standard<'a> {
    /// `active` can be a dialog of `window`.
    pub fn new(tree: &'a ObjectTree, active: &Object, window: &Object) -> Self {
        let windows = tree.objects_of_type("window-info");
        let target = text(window, "window");
        let clients = [client(text(active, "window")), client(target)];
        let titles = own_titles(tree, window);
        let title = |name: &str| titles.iter().find(|t| text(t, "standard") == name).copied();
        let (edit, bar_window) = (title("edit"), title("window"));
        let help = title("help");
        let own = [edit, bar_window].into_iter().flatten();
        let own = own.flat_map(|t| t.children.iter().filter_map(move |c| tree.get(c)));

        let has_window = |of: &str| windows.iter().any(|w| client(text(w, "window")) == of);
        let has_focus = |a: &Object| {
            let maker = client(&a.id);
            let of = whole(text(a, "for"), a);
            let of = client(&of);
            // An app says nothing about others, and something in a window that isn't active, or a
            // palette in front of it, isn't meant.
            (!is_app(maker) || clients.contains(&maker))
                && (clients.contains(&of) || !is(a, "over") && !has_window(of))
        };
        let actions = tree.objects_of_type("app-actions");
        let (mut focused, rest): (Vec<_>, Vec<_>) = actions
            .into_iter()
            .partition(|a| is(a, "for") && is(a, "seat"));
        focused.retain(|a| has_focus(a));

        let is_of_app = |a: &Object| {
            let of = if is(a, "for") { "for" } else { "window" };
            client(&whole(text(a, of), a)) == client(target)
        };
        let is_of_window = |a: &Object| whole(text(a, "window"), a) == target;
        let mut beside: Vec<_> = rest.iter().filter(|a| is_of_window(a)).copied().collect();
        // Those of the app itself come first.
        beside.sort_by_key(|a| is(a, "for"));
        // An app with a single window doesn't have to say which one its tabs are in.
        let mut listed = windows.iter().filter(|w| !is(w, "parent"));
        let is_only =
            listed.all(|w| w.id == window.id || client(text(w, "window")) != client(target));
        let mut lost = rest
            .iter()
            .filter(|a| !is(a, "window") && is(a, "for") && is_of_app(a));
        if is_only && let (Some(tabs), None) = (lost.next(), lost.next()) {
            beside.push(*tabs);
        }
        Self {
            focused,
            beside,
            own: own.filter(|i| is(i, "standard")).collect(),
            edit,
            window: bar_window,
            help,
            has_other_edit: edit.is_none() && titles.iter().any(|t| is_edit(text(t, "label"))),
            has_other_help: help.is_none() && titles.iter().any(|t| is_help(text(t, "label"))),
        }
    }

    /// Whether there should be an Edit. Apps that weren't made for us have their own, or none.
    pub fn has_edit(&self, is_native: bool) -> bool {
        !self.has_other_edit && (is_native || self.edit.is_some() || !self.focused.is_empty())
    }

    /// Whether there can be a Help of ours
    pub fn has_help(&self) -> bool {
        !self.has_other_help
    }

    fn own(&self, name: &str) -> Option<&'a Object> {
        self.own
            .iter()
            .find(|i| text(i, "standard") == name)
            .copied()
    }

    /// Whether anyone here has ever heard of it
    fn knows(&self, name: &str) -> bool {
        let mut actions = self.focused.iter().chain(&self.beside);
        self.own(name).is_some()
            || actions.any(|a| has_action(a, "names", name) || has_action(a, "disabled", name))
    }

    /// `None` if it can't be done now. The focus comes first, as with keys: what it has no use for
    /// goes to the app.
    fn does(&self, name: &str) -> Option<Does> {
        let can = |a: &&&Object| has_action(a, "names", name);
        let focused = self.focused.iter().filter(can);
        let focused: Vec<_> = focused
            .map(|a| (text(a, "seat").to_owned(), a.id.clone()))
            .collect();
        if !focused.is_empty() {
            return Some(Does::Focused(focused, name.to_owned()));
        }
        if let Some(actions) = self.beside.iter().find(can) {
            return Some(Does::Action(actions.id.clone(), name.to_owned()));
        }
        let own = self.own(name).filter(|i| !is(i, "disabled"))?;
        Some(Does::Item(own.id.clone()))
    }
}

/// What the app has in a menu besides that. Whoever shows it looks there.
fn rest(page: &mut Page, id: &str, title: Option<&Object>) {
    let Some(title) = title else {
        return;
    };
    Making::line(page, &format!("{id}-line"));
    let props = [val("type", "items"), val("from", &*title.id)];
    page.put("menu-item", id, &props);
}

/// Apps that weren't made for us may only know English.
pub fn is_edit(label: &str) -> bool {
    label == "Edit" || label == trc!("menu", "Edit")
}

fn is_help(label: &str) -> bool {
    label == "Help" || label == trc!("menu", "Help")
}

impl Making<'_> {
    fn standard(
        &mut self,
        page: &mut Page,
        id: &str,
        (name, label, keys): (&str, &'static str, &str),
        standard: &Standard,
    ) {
        let does = standard.does(name);
        // The words of the app are for what it does itself, such as “Copy link”.
        let is_own = matches!(does, None | Some(Does::Item(_)));
        let own = standard.own(name).filter(|_| is_own);
        let (label, more) = match own {
            Some(own) => {
                let more = SHOWN[1..].iter().filter_map(|p| match text(own, p) {
                    "" if is(own, p) => Some(flag(p)),
                    "" => None,
                    value => Some(val(p, value)),
                });
                (text(own, SHOWN[0]), more.collect())
            }
            None if keys.is_empty() => (tr_now!(label), Vec::new()),
            None => (tr_now!(label), vec![val("shortcut", keys)]),
        };
        self.item(page, id, label, &more, does);
    }

    pub fn edit(&mut self, page: &mut Page, standard: &Standard, characters: Option<&Object>) {
        for (i, item) in EDIT.into_iter().enumerate() {
            match item.0 {
                "" => Self::line(page, &format!("edit-line-{i}")),
                name => self.standard(page, &format!("edit-{name}"), item, standard),
            }
        }
        Self::line(page, "edit-line-find");
        for item in FIND.into_iter().filter(|i| standard.knows(i.0)) {
            self.standard(page, &format!("edit-{}", item.0), item, standard);
        }
        Self::line(page, "edit-line-speech");
        for item in SPEECH.into_iter().filter(|i| standard.knows(i.0)) {
            self.standard(page, &format!("edit-{}", item.0), item, standard);
        }
        rest(page, "edit-more", standard.edit);
        if let Some(characters) = characters {
            Self::line(page, "edit-line-characters");
            let keys = [val("shortcut", "Control+Meta+Space")];
            let does = Does::Characters(characters.id.clone());
            let label = tr!("Emoji & Symbols");
            self.item(page, "edit-characters", label, &keys, Some(does));
        }
    }

    /// What can be done with tabs, if there are some
    pub fn tabs(&mut self, page: &mut Page, standard: &Standard) {
        Self::line(page, "window-line-tabs");
        for item in TABS.into_iter().filter(|i| standard.knows(i.0)) {
            self.standard(page, &format!("window-{}", item.0), item, standard);
        }
    }

    pub fn rest_of_window(&mut self, page: &mut Page, standard: &Standard) {
        rest(page, "window-more", standard.window);
    }

    /// The page about an app, or about all of it, and what the app has there itself
    pub fn help(&mut self, page: &mut Page, standard: &Standard, name: &str, does: Does) {
        // Translators: {app} is the name of an app, whose page of help this opens
        let label = tr!("{app} Help", app = name);
        self.item(page, "help-app", &label, &[], Some(does));
        rest(page, "help-more", standard.help);
    }

    /// Other desktops. Windows that fill the screen have one for themselves.
    pub fn spaces(&mut self, page: &mut Page, spaces: &[&Object]) {
        let desktops = spaces.iter().filter(|s| !is(s, "window"));
        let mut desktops: Vec<_> = desktops.copied().collect();
        if desktops.is_empty() {
            return;
        }
        desktops.sort_by_key(|s| number(s, "order"));
        let here = text(self.window, "space");
        // Several screens can have one of the same name. This is about the one that the window is on.
        let its = desktops.iter().find(|s| text(s, "number") == here);
        let screen = its
            .map(|s| text(s, "screen").to_owned())
            .unwrap_or_default();
        let on_it: Vec<_> = (desktops.iter())
            .filter(|s| text(s, "screen") == screen)
            .map(|s| text(s, "name").to_owned())
            .collect();
        desktops.retain(|s| {
            text(s, "screen") == screen || !on_it.iter().any(|name| name == text(s, "name"))
        });
        let is_full = text(self.window, "mode") == "fullscreen";
        let target = text(self.window, "window").to_owned();
        let to = |space: &str| {
            let message = format!("to-space to={space}");
            (!is_full).then(|| Does::Window(vec![target.clone()], message))
        };
        page.put_with(
            "menu-item",
            "window-space",
            &[val("label", tr!("Move to Space"))],
            |page| {
                for space in desktops {
                    let number = text(space, "number");
                    let mut props = vec![val("type", "radio")];
                    props.extend((number == here).then(|| flag("checked")));
                    let id = format!("window-space-{number}");
                    self.item(page, &id, text(space, "name"), &props, to(number));
                }
                Self::line(page, "window-space-line");
                self.item(page, "window-space-new", tr!("New Space"), &[], to("new"));
            },
        );
    }

    /// Other screens, if there are some
    pub fn screens(&mut self, page: &mut Page, screens: &[&Object]) {
        // It only says that if there are several.
        let here = text(self.window, "screen");
        if here.is_empty() {
            return;
        }
        let target = text(self.window, "window").to_owned();
        for screen in screens.iter().filter(|s| s.id != here) {
            let message = format!("to-screen to={}", screen.id);
            let does = Does::Window(vec![target.clone()], message);
            let key = screen.id.rsplit(':').next().unwrap_or_default();
            let label = tr!("Move to {screen}", screen = text(screen, "name"));
            self.item(
                page,
                &format!("window-screen-{key}"),
                &label,
                &[],
                Some(does),
            );
        }
    }

    /// All windows of the app, wherever they are
    pub fn windows(&mut self, page: &mut Page, all: &[&Object], spaces: &[&Object]) {
        let here = text(self.window, "space");
        let is_near = |w: &&&Object| !is(w, "minimized") && text(w, "space") == here;
        let mut near: Vec<_> = all.iter().filter(is_near).copied().collect();
        // The last one is in front then, as it was.
        near.sort_by_key(|w| (w.id == self.window.id, number(w, "order")));
        let near: Vec<_> = near.iter().map(|w| text(w, "window").to_owned()).collect();
        let does = (!near.is_empty()).then(|| Does::Window(near, "activate".into()));
        Self::line(page, "window-line-front");
        self.item(page, "window-front", tr!("Bring All to Front"), &[], does);
        Self::line(page, "window-line");
        for (i, other) in all.iter().enumerate() {
            let mut props: Vec<Prop> = vec![val("type", "radio")];
            props.extend((other.id == self.window.id).then(|| flag("checked")));
            let title = shorten(text(other, "title"), TITLE);
            let title = if title.is_empty() {
                // Translators: Stands in for the title of a window without one
                tr!("Window").to_owned()
            } else {
                title
            };
            let space = text(other, "space");
            let elsewhere = spaces
                .iter()
                .find(|s| space != here && !is(s, "shown") && text(s, "number") == space);
            let label = match elsewhere {
                _ if is(other, "minimized") => tr!("{title} (minimized)", title),
                Some(space) => format!("{title} ({})", text(space, "name")),
                None => title,
            };
            let to = vec![text(other, "window").to_owned()];
            let does = Does::Window(to, "activate".into());
            self.item(page, &format!("window-to-{i}"), &label, &props, Some(does));
        }
    }
}

fn number(object: &Object, name: &str) -> i64 {
    text(object, name).parse().unwrap_or(0)
}
