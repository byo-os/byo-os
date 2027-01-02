//! Menus for the window that is active: those that every app has, and those that people have
//! written for an app that has none, or not the ones that they want. See `MENUS.md`.
//!
//! Whoever shows menu bars finds them like those that apps make themselves.

mod define;
mod keys;
mod standard;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::pipes::Io;
use byo::tree::{ObjectTree, PropValue};
use byo::{Command, Prop};
use byo_kit::bar::whole;
use byo_kit::device;
use byo_kit::objects::{Object, is, text};
use byo_kit::opening::asked_by;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::watch::Watch;
use byo_kit::{tr, tr_later, tr_now, trc};

use define::{Bars, Item};
use keys::Keys;
use standard::Standard;

const OBSERVED: [&str; 13] = [
    // Whether windows are those of the platform
    "native-widgets",
    // Whether the main screen is that of a phone
    "appearance",
    "key-bindings",
    "console",
    "window-info",
    "application",
    "action",
    "app-actions",
    // What apps have in Edit and Window themselves
    "menu",
    "menu-item",
    "space",
    "screen",
    "characters",
];

/// The app that knows what others are made of, and has a window about each
const LICENSES: &str = "org.byo.Licenses";

/// The app that has pages about how to use others
const HELP: &str = "org.byo.Help";

/// Until the focus is where it was before the menu was open
const PAUSE: Duration = Duration::from_millis(80);

enum Input {
    Commands(Vec<Command>),
    /// A definition isn't as it was.
    Changed,
    /// Nobody says anything any more.
    End,
}

/// What an item does
#[derive(Debug, Clone, PartialEq)]
enum Does {
    Press(Keys),
    /// The object that has the action, and what it is called
    Action(String, String),
    /// The same with what each seat has the focus in, and the object that knows it
    Focused(Vec<(String, String)>, String),
    /// An item of the app itself
    Item(String),
    /// Open the small window with characters.
    Characters(String),
    Command(String),
    /// An app with all that it has
    Quit(String),
    /// Show what the app of a window writes, or hide it.
    Console(String, String),
    /// Tell windows something.
    Window(Vec<String>, String),
    /// Start an app, or do one of its actions.
    Launch(String, Option<String>),
    /// An app that shows something about another, and the address of that
    Link(String, String),
}

struct Menus {
    out: SharedOut,
    tree: ObjectTree,
    bars: Bars,
    folders: Vec<PathBuf>,
    /// The commands of each menu that is there now
    shown: Vec<(&'static str, Vec<u8>)>,
    does: HashMap<String, Does>,
    requests: u64,
    /// The number of the keyboard of each seat
    keyboards: Vec<String>,
    pressed: Vec<(Instant, String, Keys)>,
}

/// Parts of the screen that a window can fill, with what they are called and their keys. See
/// `WINDOWS.md`. There is a line for each empty one.
const TILES: [(&str, &str, &str); 15] = [
    ("left", tr_later!("Left Half"), "Control+Alt+Left"),
    ("right", tr_later!("Right Half"), "Control+Alt+Right"),
    ("top", tr_later!("Top Half"), ""),
    ("bottom", tr_later!("Bottom Half"), ""),
    ("", "", ""),
    ("top-left", tr_later!("Top Left"), "Control+Alt+U"),
    ("top-right", tr_later!("Top Right"), "Control+Alt+I"),
    ("bottom-left", tr_later!("Bottom Left"), "Control+Alt+J"),
    ("bottom-right", tr_later!("Bottom Right"), "Control+Alt+K"),
    ("", "", ""),
    ("left-third", tr_later!("Left Third"), "Control+Alt+D"),
    ("center-third", tr_later!("Center Third"), "Control+Alt+F"),
    ("right-third", tr_later!("Right Third"), "Control+Alt+G"),
    (
        "left-two-thirds",
        tr_later!("Left Two Thirds"),
        "Control+Alt+E",
    ),
    (
        "right-two-thirds",
        tr_later!("Right Two Thirds"),
        "Control+Alt+T",
    ),
];

/// The name of one of our apps or services, such as `TaskManager` or `remote-host`, as people write it
fn words(name: &str) -> String {
    let mut words = String::new();
    for c in name.chars() {
        if c == '-' {
            words.push(' ');
            continue;
        }
        if words.is_empty() || words.ends_with(' ') {
            words.extend(c.to_uppercase());
            continue;
        }
        if c.is_uppercase() && words.ends_with(char::is_lowercase) {
            words.push(' ');
        }
        words.push(c);
    }
    words
}

/// A menu that is being made
struct Making<'a> {
    window: &'a Object,
    actions: Option<&'a Object>,
    does: &'a mut HashMap<String, Does>,
}

impl Making<'_> {
    fn item(&mut self, page: &mut Page, id: &str, label: &str, more: &[Prop], does: Option<Does>) {
        let mut props = vec![val("label", label)];
        props.extend_from_slice(more);
        match does {
            Some(does) => drop(self.does.insert(id.to_owned(), does)),
            None => props.push(flag("disabled")),
        }
        page.put("menu-item", id, &props);
    }

    fn line(page: &mut Page, id: &str) {
        page.put("menu-item", id, &[val("type", "separator")]);
    }

    /// Those that someone has written
    fn defined(&mut self, page: &mut Page, prefix: &str, bar: &define::Bar, items: &[Item]) {
        for (i, item) in items.iter().enumerate() {
            let id = format!("{prefix}-{i}");
            if item.separator {
                Self::line(page, &id);
                continue;
            }
            if !item.items.is_empty() {
                let label = [val("label", bar.label(item))];
                page.put("menu-item", &id, &label);
                page.patch_with("menu-item", &id, |page| {
                    self.defined(page, &id, bar, &item.items);
                });
                continue;
            }
            let mut more = Vec::new();
            more.extend(item.shortcut.as_ref().map(|s| val("shortcut", &**s)));
            if let Some(action) = &item.action
                && let Some(actions) = self.actions
            {
                let is_on = text(actions, "checked").split(' ').any(|c| c == action);
                more.extend(is_on.then(|| flag("checked")));
            }
            let does = self.does(item);
            self.item(page, &id, bar.label(item), &more, does);
        }
    }

    /// `None` if it can't be done now.
    fn does(&self, item: &Item) -> Option<Does> {
        let window = || vec![text(self.window, "window").to_owned()];
        if let Some(command) = &item.command {
            return Some(Does::Command(command.clone()));
        }
        if let Some(message) = &item.window {
            return Some(Does::Window(window(), message.clone()));
        }
        if let Some(action) = &item.action {
            match self.actions {
                Some(actions) if has_action(actions, "names", action) => {
                    return Some(Does::Action(actions.id.clone(), action.clone()));
                }
                // This one makes no sense now.
                Some(actions) if has_action(actions, "disabled", action) => return None,
                // Not all apps say everything that they can do. There may be a key.
                _ => {}
            }
        }
        let keys = item.keys.as_ref().or(item.shortcut.as_ref())?;
        keys::parse(keys).map(Does::Press)
    }
}

fn has_action(actions: &Object, list: &str, name: &str) -> bool {
    let name = name.split("::").next().unwrap_or(name);
    text(actions, list).split(' ').any(|n| n == name)
}

impl Menus {
    fn new(out: SharedOut, folders: Vec<PathBuf>) -> Self {
        Self {
            out,
            tree: ObjectTree::new(),
            bars: Bars::read(&folders),
            folders,
            shown: Vec::new(),
            does: HashMap::new(),
            requests: 0,
            keyboards: Vec::new(),
            pressed: Vec::new(),
        }
    }

    fn update(&mut self, input: Input, now: Instant) {
        let commands = match input {
            Input::Commands(commands) => commands,
            Input::End => return,
            Input::Changed => {
                self.bars = Bars::read(&self.folders);
                return;
            }
        };
        let mut objects = Vec::new();
        for command in commands {
            match command {
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => {
                    let handled = [val("handled", "true")];
                    self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                    if kind.as_str() == "activate" {
                        let id = id.split_once(':').map_or(&*id, |(_, id)| id);
                        let window = get(&props, "window").map(|w| val("window", w));
                        self.activate(id, &asked_by(&props), window, now);
                    }
                }
                Command::Response { props, .. } => {
                    if let Some(error) = get(&props, "error") {
                        tracing::warn!("that didn't work: {error}");
                    }
                }
                Command::Upsert { .. }
                | Command::Patch { .. }
                | Command::Destroy { .. }
                | Command::Push { .. }
                | Command::Pop => objects.push(command),
                _ => {}
            }
        }
        self.tree.apply(&objects, str::to_owned, |_, _| ());
    }

    /// `asked` says who wants it, and where the menu is. `window` is the one that it is about, which the app may want to
    /// know.
    fn activate(&mut self, id: &str, asked: &[Prop], window: Option<Prop>, now: Instant) {
        let seat = get(asked, "seat").unwrap_or_default();
        let Some(does) = self.does.get(id).cloned() else {
            return;
        };
        match does {
            Does::Press(keys) => self.pressed.push((now + PAUSE, seat.to_owned(), keys)),
            Does::Action(actions, name) => {
                let (name, target) = match name.split_once("::") {
                    Some((name, target)) => (name.to_owned(), Some(target.to_owned())),
                    None => (name, None),
                };
                let mut props = vec![val("name", name)];
                props.extend(target.map(|t| val("target", t)));
                props.extend((!seat.is_empty()).then(|| val("seat", seat)));
                let seq = self.seq();
                self.out
                    .batch(|em| em.event("activate-action", seq, &actions, &props));
            }
            Does::Focused(focused, name) => {
                // What someone has copied isn't for the field of someone else.
                let mut focused = focused.iter();
                let Some((seat, actions)) = focused.find(|(s, _)| seat.is_empty() || s == seat)
                else {
                    return;
                };
                let props = [val("name", name), val("seat", &**seat)];
                let seq = self.seq();
                self.out
                    .batch(|em| em.event("activate-action", seq, actions, &props));
            }
            Does::Item(item) => {
                let mut props: Vec<Prop> = window.into_iter().collect();
                props.extend_from_slice(asked);
                let seq = self.seq();
                self.out
                    .batch(|em| em.event("activate", seq, &item, &props));
            }
            Does::Characters(characters) => {
                let seat = (!seat.is_empty()).then(|| val("seat", seat));
                self.out
                    .batch(|em| em.message("pick", &characters, seat.as_slice()));
            }
            Does::Command(command) => {
                let command = format!("sh -c '{}'", command.replace('\'', "'\\''"));
                let props = [
                    val("command", command),
                    val("name", "menu"),
                    flag("foreign"),
                ];
                let seq = self.seq();
                let session = "orchestrator:session";
                self.out
                    .batch(|em| em.request("start", seq, session, &props));
            }
            Does::Window(windows, message) => {
                let seat = (!seat.is_empty()).then(|| val("seat", seat));
                // Such as `tile to=left`
                let mut words = message.split_whitespace();
                let kind = words.next().unwrap_or_default();
                let props = words
                    .filter_map(|w| w.split_once('='))
                    .map(|(k, v)| val(k, v));
                let props: Vec<_> = props.chain(seat).collect();
                self.out.batch(|em| {
                    let mut windows = windows.iter();
                    windows.try_for_each(|w| em.message(kind, w, &props))
                });
            }
            Does::Quit(app) => {
                let seq = self.seq();
                self.out
                    .batch(|em| em.request("quit", seq, &app, &[] as &[Prop]));
            }
            Does::Console(app, window) => {
                let seq = self.seq();
                let window = [val("window", window)];
                self.out
                    .batch(|em| em.request("console", seq, &app, &window));
            }
            Does::Launch(app, action) => {
                let mut props: Vec<Prop> = action.map(|a| val("action", a)).into_iter().collect();
                props.extend_from_slice(asked);
                let seq = self.seq();
                self.out.batch(|em| em.request("launch", seq, &app, &props));
            }
            Does::Link(app, url) => {
                let mut props = vec![val("url", url)];
                props.extend_from_slice(asked);
                let seq = self.seq();
                self.out.batch(|em| em.request("launch", seq, &app, &props));
            }
        }
    }

    fn seq(&mut self) -> u64 {
        self.requests += 1;
        self.requests - 1
    }

    /// Press what it is time for. Returns when the next is.
    fn press(&mut self, now: Instant) -> Option<Instant> {
        let is_due = |(at, ..): &(Instant, String, Keys)| *at <= now;
        let (due, later) = std::mem::take(&mut self.pressed)
            .into_iter()
            .partition(is_due);
        self.pressed = later;
        let due: Vec<_> = due;
        for (_, seat, keys) in due {
            let known = self.keyboards.iter().position(|s| *s == seat);
            let number = known.unwrap_or_else(|| {
                let id = format!("keys-{}", self.keyboards.len());
                let props = (!seat.is_empty()).then(|| val("seat", &*seat));
                self.out
                    .batch(|em| em.upsert("keyboard", &id, props.as_slice()));
                self.keyboards.push(seat);
                self.keyboards.len() - 1
            });
            let id = format!("keys-{number}");
            self.out.batch(|em| {
                keys.strokes().iter().try_for_each(|(is_down, props)| {
                    let kind = if *is_down { "keydown" } else { "keyup" };
                    em.message(kind, &id, props)
                })
            });
        }
        self.pressed.iter().map(|(at, ..)| *at).min()
    }

    /// Have the menus that the active window needs.
    fn draw(&mut self) {
        let mut does = HashMap::new();
        let new = self.menus(&mut does).unwrap_or_default();
        self.does = does;
        if new == self.shown {
            return;
        }
        let mut page = Page::new(());
        for (id, commands) in &self.shown {
            if !new.contains(&(id, commands.clone())) {
                page.remove("menu", id);
            }
        }
        for menu in &new {
            if !self.shown.contains(menu) {
                page.commands.extend(&menu.1);
            }
        }
        page.send(&self.out);
        self.shown = new;
    }

    /// One of our apps, if it is there
    fn app(&self, app_id: &str) -> Option<&Object> {
        let mut apps = self.tree.objects_of_type("application").into_iter();
        apps.find(|a| text(a, "app-id") == app_id)
    }

    /// Edit, Window and Help for whoever is behind all windows, while none of them is active
    fn desktop(&self, does: &mut HashMap<String, Does>) -> Option<Vec<(&'static str, Vec<u8>)>> {
        let bar = byo_kit::bar::desktop(&self.tree)?;
        let spaces = self.tree.objects_of_type("space");
        let here = spaces.iter().find(|s| is(s, "current"));
        let target = whole(text(bar, "window"), bar);
        // As if that were a window
        let mut desktop = bar.clone();
        desktop.children.clear();
        desktop.props = [
            ("window", target.clone()),
            ("space", here.map_or("", |s| text(s, "number")).to_owned()),
        ]
        .map(|(name, value)| (name.to_owned(), PropValue::Str(value)))
        .into_iter()
        .collect();
        let standard = Standard::new(&self.tree, &desktop, &desktop);
        let mut windows = self.tree.objects_of_type("window-info");
        windows.retain(|w| !is(w, "parent") && !is(w, "unlisted"));
        windows.sort_by(|a, b| a.id.cmp(&b.id));
        let mut making = Making {
            window: &desktop,
            actions: None,
            does,
        };
        let props = |name: &str, label: &str| {
            let window = val("window", &*target);
            [window, val("standard", name), val("label", label)]
        };
        let mut edit = Page::new(());
        let characters = self.tree.objects_of_type("characters");
        edit.put_with(
            "menu",
            "edit",
            &props("edit", trc!("menu", "Edit")),
            |page| {
                making.edit(page, &standard, characters.first().copied());
            },
        );
        let mut window = Page::new(());
        window.put_with(
            "menu",
            "window",
            &props("window", trc!("menu", "Window")),
            |page| {
                making.rest_of_window(page, &standard);
                making.windows(page, &windows, &spaces);
            },
        );
        let mut menus = vec![("edit", edit.commands), ("window", window.commands)];
        if let Some(app) = self.app(HELP) {
            let mut help = Page::new(());
            help.put_with(
                "menu",
                "help",
                &props("help", trc!("menu", "Help")),
                |page| {
                    let does = Does::Link(app.id.clone(), "help:welcome".to_owned());
                    making.help(page, &standard, "BYO/OS", does);
                },
            );
            menus.push(("help", help.commands));
        }
        Some(menus)
    }

    fn menus(&self, does: &mut HashMap<String, Does>) -> Option<Vec<(&'static str, Vec<u8>)>> {
        let windows = self.tree.objects_of_type("window-info");
        let Some(active) = byo_kit::bar::active(&self.tree) else {
            return self.desktop(does);
        };
        // A dialog has those of the window that it is about, also if that is one of a dialog.
        let window = byo_kit::bar::owner(&self.tree, active);
        let standard = Standard::new(&self.tree, active, window);
        let app_id = text(window, "app-id");
        let target = text(window, "window");
        let same = |o: &&Object| !app_id.is_empty() && text(o, "app-id") == app_id;
        let mut actions = self.tree.objects_of_type("app-actions");
        // Those are about something in a window.
        actions.retain(|a| !is(a, "for"));
        let of_window = actions
            .iter()
            .find(|a| whole(text(a, "window"), a) == target);
        let of_app = || actions.iter().find(|a| !is(a, "window") && same(a));
        let actions = of_window.or_else(of_app).copied();
        let app = byo_kit::apps::find(self.tree.objects_of_type("application"), window);
        // The window daemon has these keys. With others, there are none for this.
        let styles = self.tree.objects_of_type("key-bindings");
        let is_mac = styles.first().is_some_and(|s| text(s, "style") == "mac");
        let keys =
            |keys| -> Vec<Prop> { is_mac.then(|| val("shortcut", keys)).into_iter().collect() };
        let bar = self.bars.find(app_id);

        let platforms = self.tree.objects_of_type("native-widgets");
        let has = |what: &str| {
            let mut types = platforms
                .iter()
                .flat_map(|p| text(p, "types").split_whitespace());
            types.any(|t| t == what)
        };
        let is_alone = has("window");
        // Only on a Mac, apps can be hidden.
        let can_hide = !is_alone || has("app-menu");

        let mut siblings: Vec<&Object> = windows.iter().filter(|w| same(w)).copied().collect();
        siblings.retain(|w| !is(w, "parent"));
        siblings.sort_by(|a, b| a.id.cmp(&b.id));
        let all: Vec<String> = match siblings.is_empty() {
            true => vec![target.to_owned()],
            false => siblings
                .iter()
                .map(|w| text(w, "window").to_owned())
                .collect(),
        };
        let mut making = Making {
            window,
            actions,
            does,
        };
        let one = || vec![target.to_owned()];
        let tell = |message: &str| Some(Does::Window(one(), message.to_owned()));
        let mut menus = Vec::new();
        let mut menu = |id, props: &[Prop], f: &mut dyn FnMut(&mut Page)| {
            let mut page = Page::new(());
            let window = val("window", target);
            let props: Vec<_> = [window].iter().chain(props).cloned().collect();
            page.put_with("menu", id, &props, f);
            menus.push((id, page.commands));
        };

        // Windows programs have the names of their files.
        let id = app_id.strip_suffix(".exe").unwrap_or(app_id);
        // Windows of services aren't apps that anyone has installed.
        let own = id.strip_prefix("org.byo.").or(id.strip_prefix("byo-"));
        let fallback = match own {
            Some(own) => words(own),
            None => id.rsplit('.').next().unwrap_or_default().to_owned(),
        };
        let name = app.map_or(&*fallback, |a| text(a, "name"));
        let name = if name.is_empty() {
            text(window, "title")
        } else {
            name
        };
        let props = [val("standard", "app"), val("label", name)];
        // Those that weren't made for us have such a window themselves, if they want one.
        let licenses = self.app(LICENSES);
        // What the launcher doesn't show isn't much of an app.
        let is_ours =
            |a: &&Object| is(a, "native") && !is(a, "hidden") && !text(a, "app-id").is_empty();
        let has_about = |a: &Object| {
            let children = a.children.iter().filter_map(|c| self.tree.get(c));
            let mut actions = children.filter(|c| c.kind.as_type() == Some("action"));
            actions.any(|c| text(c, "name") == "about")
        };
        let about = app.filter(|a| is_ours(a) && !has_about(a));
        let explained = app.filter(|a| is_ours(a) && text(a, "app-id") != HELP);
        menu("app", &props, &mut |page| {
            if let (Some(app), Some(licenses)) = (about, licenses) {
                let url = format!("about:{}", text(app, "app-id"));
                let does = Does::Link(licenses.id.clone(), url);
                let label = tr!("About {app}", app = name);
                making.item(page, "app-about", &label, &[], Some(does));
                Making::line(page, "app-about-line");
            }
            let mut has_some = false;
            if let Some(app) = app {
                let children = app.children.iter().filter_map(|c| self.tree.get(c));
                let children = children.filter(|c| c.kind.as_type() == Some("action"));
                for (i, action) in children.enumerate() {
                    let does = Does::Launch(app.id.clone(), Some(text(action, "name").into()));
                    let id = format!("app-start-{i}");
                    // All of ours have that key.
                    let name = text(action, "name");
                    let has_key = is_ours(&app) && name == "settings";
                    let mut props = Vec::new();
                    props.extend(has_key.then(|| val("shortcut", "Ctrl+,")));
                    // Whoever shows menus leaves out what is the same in others.
                    props.extend(match name {
                        "settings" | "preferences" => Some(val("standard", "settings")),
                        "about" => Some(val("standard", "about")),
                        _ => None,
                    });
                    making.item(page, &id, text(action, "label"), &props, Some(does));
                    has_some = true;
                }
            }
            if let Some(bar) = bar.filter(|b| !b.app.is_empty()) {
                making.defined(page, "app-own", bar, &bar.app);
                has_some = true;
            }
            if has_some {
                Making::line(page, "app-line");
            }
            if let Some(app) = app.filter(|a| is(a, "console")) {
                let consoles = self.tree.objects_of_type("console");
                let is_shown = consoles.iter().any(|c| text(c, "app") == app.id);
                let mut props = vec![val("type", "checkbox")];
                props.extend(is_shown.then(|| flag("checked")));
                let does = Does::Console(app.id.clone(), target.to_owned());
                making.item(page, "app-console", tr!("Console"), &props, Some(does));
                Making::line(page, "app-line-2");
            }
            if can_hide {
                let does = Does::Window(all.clone(), "minimize".into());
                let label = tr!("Hide {app}", app = name);
                making.item(page, "app-hide", &label, &keys("Super+H"), Some(does));
            }
            let quit = actions.filter(|a| has_action(a, "names", "app.quit"));
            let quit = match (quit, app) {
                (Some(actions), _) => Does::Action(actions.id.clone(), "app.quit".into()),
                (None, Some(app)) => Does::Quit(app.id.clone()),
                (None, None) => Does::Window(all.clone(), "close".into()),
            };
            let label = tr!("Quit {app}", app = name);
            let quits = match is_alone && !is_mac {
                true => vec![val("shortcut", "Ctrl+Q")],
                false => keys("Super+Q"),
            };
            making.item(page, "app-quit", &label, &quits, Some(quit));
        });
        if let Some(bar) = bar.filter(|b| !b.menu.is_empty()) {
            let priority = if bar.replace { "1" } else { "-1" };
            menu("bar", &[val("priority", priority)], &mut |page| {
                making.defined(page, "bar", bar, &bar.menu);
            });
        }
        let is_native = app.is_some_and(|a| is(a, "native"));
        // It is in the tree, too, once everyone has got it.
        let is_ours = |b: &&define::Bar| b.menu.iter().any(|i| standard::is_edit(&i.label));
        let has_other = bar.filter(is_ours).is_some_and(|b| b.replace);
        if standard.has_edit(is_native) && !has_other {
            let characters = self.tree.objects_of_type("characters");
            let props = [val("standard", "edit"), val("label", trc!("menu", "Edit"))];
            menu("edit", &props, &mut |page| {
                making.edit(page, &standard, characters.first().copied());
            });
        }
        let screens = self.tree.objects_of_type("screen");
        let is_of_phone = |s: &&Object| device::is_small(text(s, "device"));
        let mut spaces = self.tree.objects_of_type("space");
        // That of a phone is no other desktop. Windows go there with the item for its screen.
        spaces.retain(|space| {
            let on = text(space, "screen");
            !screens
                .iter()
                .filter(|s| is_of_phone(s))
                .any(|s| s.id == on)
        });
        let listed = siblings.iter().filter(|w| !is(w, "unlisted")).copied();
        let mut listed: Vec<&Object> = listed.collect();
        if listed.is_empty() {
            listed.push(window);
        }
        let props = [
            val("standard", "window"),
            val("label", trc!("menu", "Window")),
        ];
        // A window that doesn't say where it is is on the main screen.
        let looks = self.tree.objects_of_type("appearance");
        let is_phone = match is(window, "screen") {
            true => device::is_small(text(window, "device")),
            false => looks.iter().any(|a| device::is_small(text(a, "device"))),
        };
        menu("window", &props, &mut |page| {
            let mode = text(window, "mode");
            let (is_full, is_max) = (mode == "fullscreen", mode == "maximized");
            let on = |is_on: bool| -> Vec<Prop> {
                let mut props = vec![val("type", "checkbox")];
                props.extend(is_on.then(|| flag("checked")));
                props
            };
            let shows = |keys| [val("shortcut", keys)];
            // On a phone, they are all as large as the screen.
            if !is_phone {
                let minimize = tell("minimize");
                making.item(
                    page,
                    "window-min",
                    tr!("Minimize"),
                    &keys("Super+M"),
                    minimize,
                );
                let zoom = tell("zoom");
                making.item(
                    page,
                    "window-max",
                    trc!("window", "Zoom"),
                    &on(is_max),
                    zoom,
                );
            }
            // Where windows can go is up to the platform if they are its own.
            if !is_phone && !is_alone {
                let fill = tell("maximize").filter(|_| !is_max);
                let shortcut = shows("Control+Alt+Enter");
                making.item(page, "window-fill", trc!("window", "Fill"), &shortcut, fill);
                let center = tell("tile to=center");
                let shortcut = shows("Control+Alt+C");
                making.item(
                    page,
                    "window-center",
                    trc!("window", "Center"),
                    &shortcut,
                    center,
                );
                let label = [val("label", tr!("Move & Resize"))];
                page.put_with("menu-item", "window-tile", &label, |page| {
                    for (i, (to, label, keys)) in TILES.iter().enumerate() {
                        if to.is_empty() {
                            Making::line(page, &format!("window-tile-line{i}"));
                            continue;
                        }
                        let mut props = Vec::new();
                        props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                        props.extend((mode == *to).then(|| flag("checked")));
                        let does = tell(&format!("tile to={to}"));
                        making.item(
                            page,
                            &format!("window-tile-{to}"),
                            tr_now!(label),
                            &props,
                            does,
                        );
                    }
                    Making::line(page, "window-restore-line");
                    let restore = tell("unmaximize").filter(|_| !matches!(mode, "" | "floating"));
                    let shortcut = shows("Control+Alt+Backspace");
                    making.item(
                        page,
                        "window-restore",
                        tr!("Return to Previous Size"),
                        &shortcut,
                        restore,
                    );
                });
            }
            if !is_phone {
                let mut props = on(is_full);
                props.extend(keys("Control+Super+F"));
                // That of Windows, GNOME and KDE. On our own desktop, apps from elsewhere may want it.
                props.extend((is_alone && !is_mac).then(|| val("shortcut", "F11")));
                let full = tell(if is_full {
                    "unfullscreen"
                } else {
                    "fullscreen"
                });
                making.item(page, "window-full", tr!("Full Screen"), &props, full);
            }
            if is_alone {
                // There are only screens that stand for windows.
            } else if !is_phone {
                making.spaces(page, &spaces);
                making.screens(page, &screens);
            } else {
                let others: Vec<_> = screens
                    .iter()
                    .filter(|s| !is_of_phone(s))
                    .copied()
                    .collect();
                making.screens(page, &others);
            }
            making.item(page, "window-close", tr!("Close"), &[], tell("close"));
            making.tabs(page, &standard);
            making.rest_of_window(page, &standard);
            making.windows(page, &listed, &spaces);
        });
        let explained = explained.filter(|_| standard.has_help());
        if let (Some(app), Some(help)) = (explained, self.app(HELP)) {
            let props = [val("standard", "help"), val("label", trc!("menu", "Help"))];
            menu("help", &props, &mut |page| {
                let url = format!("help:{}", text(app, "app-id"));
                let does = Does::Link(help.id.clone(), url);
                making.help(page, &standard, name, does);
            });
        }
        Some(menus)
    }
}

/// Read definitions again when someone changes them.
fn watch(folders: &[PathBuf], sender: Sender<Input>) -> Option<Watch> {
    let mut watch = Watch::new(move |_| drop(sender.send(Input::Changed)))?;
    // So that one can start to write some without starting anything again.
    if let Some(own) = folders.first() {
        let _ = std::fs::create_dir_all(own);
    }
    folders.iter().for_each(|f| watch.folder(f));
    Some(watch)
}

/// Until the input ends
pub fn run(io: Io, _args: Vec<String>) -> i32 {
    let folders = define::folders();
    let (sender, inputs) = mpsc::channel();
    let _watcher = watch(&folders, sender.clone());
    let mut menus = Menus::new(SharedOut::new(io.output), folders);
    menus.out.batch(|em| em.observe_many(&OBSERVED));
    byo_kit::formats::observe(&menus.out);
    std::thread::spawn(move || {
        // Nobody listens any more if everything ends.
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)));
        });
        drop(sender.send(Input::End));
    });
    loop {
        let next = menus.press(Instant::now());
        let wait = next.map_or(Duration::from_secs(3600), |at| {
            at.saturating_duration_since(Instant::now())
        });
        match inputs.recv_timeout(wait) {
            Ok(input) => {
                for input in std::iter::once(input).chain(inputs.try_iter()) {
                    if matches!(input, Input::End) {
                        return 0;
                    }
                    menus.update(input, Instant::now());
                }
                menus.draw();
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return 0,
        }
    }
}

#[cfg(test)]
mod tests;
