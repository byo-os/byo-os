//! A dock with apps and windows, and a screen to find apps. It is an ordinary client: apps are
//! `application` objects of `byo-apps`, and windows `window-info` objects of `byo-windows`.
//! Any other program can do the same, instead of this one or as well.

#[path = "../../panel/src/apart.rs"]
mod apart;
mod continuing;
mod draw;
mod home;
mod icons;
mod parts;
mod place;
mod preview;
mod reorder;
mod screens;
mod stacks;
mod start;
mod status;
mod taskbar;

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::protocol::Command;
use byo::tree::ObjectTree;
use byo::{Prop, byo_write};
use byo_kit::found::Hit;
use byo_kit::keys::KeyStyle;
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::get;
use byo_kit::{find, folders, formats, opening, tr};

use home::{FolderDoes, Home};
use icons::Icons;
use place::{Place, Side};
use preview::Preview;
use reorder::{Carried, Thing};
use start::Start;
use status::Status;
use taskbar::Taskbar;

const OBSERVED: [&str; 17] = [
    "continue-item",
    "appearance",
    "desktop-picture",
    "reserve",
    "screen",
    "window-manager",
    "space",
    "search",
    "search-all",
    "system-menu",
    "console",
    "application",
    "action",
    "window-info",
    "opener",
    "key-bindings",
    "task",
];

/// What opens it
const KEYS: &str = "Meta Meta+Space";

/// Our objects for settings, their keys in the domain `dock`, and what counts without them. There is also the list
/// `dock-apps`.
const SETTINGS: [(&str, &str, &str); 8] = [
    ("dock-position", "position", "auto"),
    ("dock-autohide", "autohide", "false"),
    ("dock-minimize", "minimize-into-app", "false"),
    ("dock-background", "background", "true"),
    ("dock-style", "style", "auto"),
    ("dock-pins", "taskbar-pinned", "true"),
    ("dock-groups", "taskbar-group", "auto"),
    ("dock-previews", "previews", "true"),
];

/// How many things are found at most.
const MOST: usize = 8;

/// What is kept in files.
#[derive(Debug, Clone)]
struct Files {
    /// The apps that are always in the dock, one per line
    dock: PathBuf,
    /// How often each was started
    counts: PathBuf,
    /// The folders in the dock, one per line
    stacks: PathBuf,
}

/// What one can choose while searching.
#[derive(Debug, Clone, PartialEq)]
enum Found {
    App(String),
    Window(String),
    /// A file, and what is in it around the words that were found
    File(PathBuf, String),
    /// What an app has, or another device
    Thing(Hit),
}

/// What is in the dock: an app that is kept there or runs, or windows of something that isn't installed.
#[derive(Debug, Clone, PartialEq)]
struct Item {
    /// An `application`, or the `app-id` of its windows
    app: String,
    is_known: bool,
    is_kept: bool,
    /// `window-info` objects, those in front last
    windows: Vec<String>,
}

/// What an item of a menu does.
#[derive(Debug, Clone, PartialEq)]
enum Does {
    Show(String),
    /// With an action, and whether to have another window
    Launch(Option<String>, bool),
    /// Show what it writes, or hide it.
    Console,
    Quit,
    Keep(bool),
    /// Folders in the dock: show them in Files, or have them there no longer
    OpenFolder(usize),
    DropFolder(usize),
    /// What the window daemon does with all windows
    Windows(&'static str),
    /// Those of the app that the menu is for
    AppWindows,
    CloseWindow(String),
    Minimize(String),
    /// A setting of the dock, and its new value
    Set(&'static str, &'static str),
    /// Something with a folder of the home screen, or of the pinned apps
    Folder(FolderDoes),
    /// Whether the app is one of the pinned ones
    Pin(bool),
    /// An app in a menu with many of them
    Start(String),
    /// One of the folders in the menu with all apps
    OpenPlace(usize),
}

/// What there is on the monitors, or on one phone. See `parts.rs`.
struct Launcher {
    out: SharedOut,
    tree: ObjectTree,
    /// The screen of the phone that this one is for, unless it is the first part
    own: Option<String>,
    role: apart::Role,
    files: Option<Files>,
    /// Without their owner, as in `org_gnome_Calculator`. `None` until there are apps.
    kept: Option<Vec<String>>,
    counts: HashMap<String, u32>,
    /// Those in the dock that aren't kept there, in the order in which they came
    order: Vec<String>,
    /// The number of each app, as our own IDs can't have those of others in them
    numbers: Vec<String>,
    is_open: bool,
    /// Where the thing is that was pressed, which windows come out of
    pressed: Option<String>,
    query: String,
    current: usize,
    /// The items of the grid that are needed.
    range: (usize, usize),
    hovered: Option<usize>,
    seqs: apart::Counts,
    /// The app that a menu is about, and what its items do
    menu: Option<(String, Vec<Does>)>,
    keys: KeyStyle,
    dock: Parts,
    results: Parts,
    grid: Parts,
    side: Parts,
    often: Parts,
    /// Who uses this
    user: String,
    /// Folders in the menu
    places: Vec<PathBuf>,
    /// Which of [`draw::KINDS`] is shown
    kind: usize,
    /// Folders in the dock, the one that is open, and the one that the pointer is at
    stacks: Vec<PathBuf>,
    /// A file that is opened once it is known where its icon is: the request for that, and by whom
    opening: Option<(u64, PathBuf, Option<String>)>,
    stack: Option<usize>,
    hovered_stack: Option<usize>,
    /// The same for the button with all apps
    is_all_hovered: bool,
    /// The same for the app that is on a phone
    is_continuing_hovered: bool,
    /// The same for windows that are minimized
    hovered_mini: Option<usize>,
    /// Where something is held over the dock, and since when
    held: Option<(String, Instant)>,
    /// An app or folder of the dock that someone drags to another place there
    carried: Option<Carried>,
    /// It was let go just now, and that may still become a click.
    was_carried: bool,
    /// Until when things go back to their places
    settles_until: Option<Instant>,
    /// The answer to an event says that the pointer belongs to what was pressed.
    captures: bool,
    /// What others know about the apps that are kept
    told: Vec<Vec<Prop>>,
    /// What was dropped on something, by the number of the request for it
    dropped: HashMap<u64, (String, String, Option<String>)>,
    /// How large the screen is
    width: f64,
    height: f64,
    place: Place,
    taskbar: Taskbar,
    status: Status,
    icons: Icons,
    home: Home,
    /// The menu with all apps
    start: Start,
    preview: Preview,
    /// Files that fit what is searched for, and the last request for them
    files_found: Vec<(PathBuf, String)>,
    things: Vec<Hit>,
    asked: Option<u64>,
    asked_more: Option<u64>,
}

fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

impl Launcher {
    fn new(out: SharedOut, files: Option<Files>) -> Self {
        let read = |path: &PathBuf| std::fs::read_to_string(path).ok();
        let lines = files.as_ref().and_then(|f| read(&f.dock));
        let kept = lines.map(|l| l.lines().map(str::to_owned).collect());
        let counts = files.as_ref().and_then(|f| read(&f.counts));
        let counts = counts.unwrap_or_default();
        let counts = counts.lines().filter_map(|line| {
            let (count, app) = line.split_once(' ')?;
            Some((app.to_owned(), count.parse().ok()?))
        });
        let stacks = files.as_ref().and_then(|f| read(&f.stacks));
        let stacks = stacks.map(|l| l.lines().map(PathBuf::from).collect());
        let special = folders::special();
        let is = |wanted: &[&str]| {
            let all = special.iter().filter(|(_, role)| wanted.contains(role));
            all.map(|(path, _)| path.clone()).collect::<Vec<_>>()
        };
        let mut places = vec![folders::home()];
        places.extend(is(&["documents", "downloads", "pictures", "music"]));
        Self {
            user: user_name(),
            places,
            kind: 0,
            stacks: stacks.unwrap_or_else(|| {
                let mut usual = is(&["downloads"]);
                usual.push(folders::trash_files());
                usual
            }),
            opening: None,
            stack: None,
            hovered_stack: None,
            is_all_hovered: false,
            is_continuing_hovered: false,
            hovered_mini: None,
            held: None,
            carried: None,
            was_carried: false,
            settles_until: None,
            captures: false,
            told: Vec::new(),
            dropped: HashMap::new(),
            width: 1280.0,
            height: 800.0,
            place: Place::default(),
            taskbar: Taskbar::default(),
            status: Status::default(),
            icons: Icons::default(),
            home: Home::default(),
            start: Start::default(),
            preview: Preview::default(),
            files_found: Vec::new(),
            things: Vec::new(),
            asked: None,
            asked_more: None,
            side: Parts::default(),
            often: Parts::default(),
            out,
            tree: ObjectTree::new(),
            own: None,
            role: apart::Role::default(),
            files,
            kept,
            counts: counts.collect(),
            order: Vec::new(),
            numbers: Vec::new(),
            is_open: false,
            pressed: None,
            query: String::new(),
            current: 0,
            range: (0, 0),
            hovered: None,
            seqs: apart::Counts::default(),
            menu: None,
            keys: KeyStyle::default(),
            dock: Parts::default(),
            results: Parts::default(),
            grid: Parts::default(),
        }
    }

    fn start(&self) {
        self.out.batch(|em| {
            em.observe_many(&OBSERVED)?;
            for (name, key, default) in SETTINGS {
                let props = [
                    val("domain", "dock"),
                    val("key", key),
                    val("default", default),
                ];
                em.upsert("setting", name, &props)?;
            }
            let apps = [val("domain", "dock"), val("key", "apps")];
            em.upsert("setting", "dock-apps", &apps)?;
            for (name, key) in Home::settings() {
                let props = [val("domain", "home"), val("key", key)];
                em.upsert("setting", name, &props)?;
            }
            for (name, props) in Start::settings() {
                em.upsert("setting", name, &props)?;
            }
            em.upsert("shortcut", "controller", &[val("keys", "GamepadStart")])?;
            em.upsert("shortcut", "key", &[val("keys", KEYS)])
        });
        formats::observe(&self.out);
        self.reserve();
        let mut page = Page::new(());
        draw::frame(&mut page);
        page.send(&self.out);
    }

    fn seq(&mut self, kind: &'static str) -> u64 {
        self.seqs.next(kind)
    }

    /// Whether something with a `screen` is on one of ours
    fn is_ours(&self, object: &Object) -> bool {
        self.role.has(&self.tree, text(object, "screen"))
    }

    /// Where what is opened should be, if there are several kinds of devices
    fn asked_here(&self) -> Option<Prop> {
        self.place.on.prop().filter(|_| self.role.is_apart)
    }

    /// Whether an app only has windows on another device
    fn is_elsewhere(&self, app: &Object) -> bool {
        if !self.role.is_apart {
            return false;
        }
        let windows = self.tree.objects_of_type("window-info").into_iter();
        let its = windows.filter(|w| self.app_of(w).is_some_and(|a| a.id == app.id));
        let mut is_there = false;
        for window in its {
            if self.is_ours(window) {
                return false;
            }
            is_there = true;
        }
        is_there
    }

    fn number(&mut self, app: &str) -> usize {
        let known = self.numbers.iter().position(|a| a == app);
        known.unwrap_or_else(|| {
            self.numbers.push(app.to_owned());
            self.numbers.len() - 1
        })
    }

    /// Apps for people, by their names.
    fn apps(&self) -> Vec<&Object> {
        let mut apps = self.tree.objects_of_type("application");
        apps.retain(|a| !is(a, "hidden") && !text(a, "name").is_empty());
        apps.sort_by_cached_key(|a| (find::simplify(text(a, "name")), a.id.clone()));
        apps
    }

    /// Those of one of [`draw::KINDS`]
    fn of_kind(&self, kind: usize) -> Vec<&Object> {
        let (.., categories) = draw::KINDS[kind];
        let mut apps = self.apps();
        apps.retain(|a| {
            let mut all = text(a, "categories").split_whitespace();
            categories.is_empty() || all.any(|c| categories.contains(&c))
        });
        apps
    }

    fn shown_apps(&self) -> Vec<&Object> {
        self.of_kind(self.kind)
    }

    /// Those that were started the most
    fn often(&self) -> Vec<&Object> {
        let count = |a: &Object| self.counts.get(local(&a.id)).copied().unwrap_or(0);
        let mut apps = self.apps();
        apps.retain(|a| count(a) > 0);
        apps.sort_by_key(|a| std::cmp::Reverse(count(a)));
        apps.truncate(5);
        apps
    }

    /// The menu of the computer, if there is one
    fn system(&self) -> Option<&Object> {
        self.tree.objects_of_type("system-menu").pop()
    }

    fn app(&self, name: &str) -> Option<&Object> {
        let mut apps = self.tree.objects_of_type("application").into_iter();
        apps.find(|a| local(&a.id) == name)
    }

    /// How far the `task`s of an app are. The one that has the most to do still counts.
    fn progress(&self, app: Option<&Object>, name: &str) -> Option<f64> {
        let tasks = self.tree.objects_of_type("task").into_iter();
        let tasks = tasks.filter(|t| match app {
            Some(app) => byo_kit::apps::find([app], t).is_some(),
            None => !name.is_empty() && text(t, "app-id") == name,
        });
        tasks
            .filter_map(byo_kit::objects::share)
            .min_by(f64::total_cmp)
    }

    /// Which app a window belongs to
    fn app_of(&self, window: &Object) -> Option<&Object> {
        byo_kit::apps::find(self.tree.objects_of_type("application"), window)
    }

    fn items(&mut self) -> Vec<Item> {
        let mut windows = self.tree.objects_of_type("window-info");
        // Dialogs belong to their window, and some to the desktop.
        windows.retain(|w| text(w, "parent").is_empty() && !is(w, "unlisted"));
        windows.retain(|w| self.is_ours(w));
        windows.sort_by_key(|w| text(w, "order").parse::<i64>().unwrap_or(0));
        let kept = self.kept.clone().unwrap_or_default();
        let kept = kept.into_iter().filter(|k| self.app(k).is_some());
        let mut items: Vec<Item> = kept
            .map(|app| Item {
                app,
                is_known: true,
                is_kept: true,
                windows: Vec::new(),
            })
            .collect();
        let mut others: Vec<Item> = Vec::new();
        for window in windows {
            let app = self.app_of(window);
            let name = app.map_or(text(window, "app-id"), |a| local(&a.id));
            let mut all = items.iter_mut().chain(&mut others);
            let id = window.id.clone();
            match all.find(|i| i.app == name && i.is_known == app.is_some()) {
                Some(item) => item.windows.push(id),
                None => others.push(Item {
                    app: name.to_owned(),
                    is_known: app.is_some(),
                    is_kept: false,
                    windows: vec![id],
                }),
            }
        }
        for app in self.apps() {
            let name = local(&app.id);
            let runs = is(app, "running") || is(app, "starting");
            let is_there = || items.iter().chain(&others).any(|i| i.app == name);
            if runs && !is_there() && !self.is_elsewhere(app) {
                others.push(Item {
                    app: name.to_owned(),
                    is_known: true,
                    is_kept: false,
                    windows: Vec::new(),
                });
            }
        }
        self.order.retain(|o| others.iter().any(|i| i.app == *o));
        for item in &others {
            if !self.order.contains(&item.app) {
                self.order.push(item.app.clone());
            }
        }
        others.sort_by_key(|i| self.order.iter().position(|o| *o == i.app));
        items.extend(others);
        items
    }

    /// Something of everything for the first time.
    fn choose_kept(&self) -> Vec<String> {
        let kinds = [
            "FileManager",
            "WebBrowser",
            "TerminalEmulator",
            "TextEditor",
        ];
        let apps = self.apps();
        let mut chosen: Vec<String> = Vec::new();
        for kind in kinds {
            let is_it = |a: &&&Object| text(a, "categories").split(' ').any(|c| c == kind);
            let is_new = |a: &&&Object| !chosen.iter().any(|c| c == local(&a.id));
            // The first, but better one that was made for this desktop
            let best = |a: &&&Object| a.props.contains_key("native");
            if let Some(app) = apps
                .iter()
                .rev()
                .filter(is_it)
                .filter(is_new)
                .max_by_key(best)
            {
                chosen.push(local(&app.id).to_owned());
            }
        }
        chosen
    }

    fn found(&self) -> Vec<Found> {
        if self.query.trim().is_empty() {
            return Vec::new();
        }
        let mut found = Vec::new();
        for app in self.apps() {
            let names = ["name", "generic-name", "keywords", "comment"];
            if let Some(rank) = find::rank(&names.map(|n| text(app, n)), &self.query) {
                let count = self.counts.get(local(&app.id)).copied().unwrap_or(0);
                // What someone uses often is probably meant, unless something else fits better.
                let rank = rank + count.ilog2_or_zero() * 4;
                found.push((rank, Found::App(app.id.clone())));
            }
        }
        for window in self.tree.objects_of_type("window-info") {
            if let Some(rank) = find::rank(&[text(window, "title")], &self.query) {
                found.push((rank * 3 / 4, Found::Window(window.id.clone())));
            }
        }
        found.sort_by_key(|(rank, _)| std::cmp::Reverse(*rank));
        let files = self.files_found.iter().take(MOST);
        let files: Vec<_> = files.cloned().map(|(p, s)| Found::File(p, s)).collect();
        // There is always space for some of both.
        found.truncate(MOST - files.len().min(MOST / 2));
        let left = MOST - found.len();
        let found = found.into_iter().map(|(_, f)| f);
        let things = self.things.iter().cloned().map(Found::Thing);
        found
            .chain(files.into_iter().take(left))
            .chain(things)
            .collect()
    }

    fn open(&mut self, is_open: bool, seat: Option<&str>) {
        self.close_stack();
        if self.is_open == is_open {
            return;
        }
        self.is_open = is_open;
        if is_open {
            self.status.press();
        }
        self.preview.cancel();
        self.query.clear();
        self.find_files();
        self.current = 0;
        self.kind = 0;
        self.range = (0, 0);
        for parts in [
            &mut self.results,
            &mut self.grid,
            &mut self.side,
            &mut self.often,
        ] {
            parts.clear();
        }
        self.start.forget_menu();
        let mut page = Page::new(());
        match is_open {
            true if self.home.is_on => {
                self.home_search(&mut page);
                page.focus("query", seat.unwrap_or_default());
            }
            true => {
                let at = self.first_place();
                draw::screen(self, at, &mut page);
                page.focus("query", seat.unwrap_or_default());
            }
            false => page.remove("view", "screen"),
        }
        page.send(&self.out);
    }

    /// An app that runs is only shown, unless there should be another window.
    fn launch(&mut self, app: &str, action: Option<&str>, is_new: bool, seat: Option<&str>) {
        let Some(object) = self.app(app) else {
            return;
        };
        let target = object.id.clone();
        let count = self.counts.entry(app.to_owned()).or_default();
        *count = count.saturating_add(1);
        self.save_counts();
        let seq = self.seq("launch");
        let mut props: Vec<Prop> = action.map(|a| val("action", a)).into_iter().collect();
        props.extend(is_new.then(|| flag("new")));
        let from = self.home_from(app).or_else(|| self.pressed.clone());
        props.extend(from.map(|from| val("from", from)));
        props.extend(self.asked_here());
        props.extend(seat.map(|s| val("seat", s)));
        self.out
            .batch(|em| em.request("launch", seq, &target, &props));
    }

    /// End an app with everything that belongs to it.
    fn quit(&mut self, app: &str) {
        let items = self.items();
        let Some(item) = items.iter().find(|i| i.app == app) else {
            return;
        };
        let known = self.app(app).filter(|_| item.is_known);
        let targets: Vec<(String, Vec<Prop>)> = match known {
            Some(known) => vec![(known.id.clone(), Vec::new())],
            None => {
                // One that isn't installed is only known by its windows.
                let openers = self.tree.objects_of_type("opener");
                let Some(opener) = openers.first() else {
                    return;
                };
                let windows = item.windows.iter().filter_map(|w| self.tree.get(w));
                let of = |w: &Object| {
                    let window = val("window", text(w, "window"));
                    (opener.id.clone(), vec![window])
                };
                windows.map(of).collect()
            }
        };
        for (target, props) in targets {
            let seq = self.seq("quit");
            self.out
                .batch(|em| em.request("quit", seq, &target, &props));
        }
    }

    fn save_counts(&self) {
        let lines = self
            .counts
            .iter()
            .map(|(app, count)| format!("{count} {app}\n"));
        if let Some(files) = &self.files {
            write(&files.counts, &lines.collect::<String>());
        }
    }

    /// What one can do with an app. `at` says where the menu goes.
    fn open_menu(&mut self, app: &str, at: &[Prop], seat: Option<&str>) {
        let items = self.items();
        let item = items.iter().find(|i| i.app == app);
        let windows = item.map(|i| i.windows.clone()).unwrap_or_default();
        let known = self.app(app);
        let mut all = Vec::new();
        for window in windows.iter().filter_map(|w| self.tree.get(w)) {
            let label = byo_kit::page::cut(text(window, "title"), 40);
            all.push((Some(Does::Show(window.id.clone())), label, false));
        }
        let line = (None, String::new(), false);
        if let Some(known) = known {
            if !all.is_empty() {
                all.push(line.clone());
            }
            let actions = known.children.iter().filter_map(|c| self.tree.get(c));
            let mut actions: Vec<_> = actions
                .map(|action| {
                    let does = Does::Launch(Some(text(action, "name").to_owned()), false);
                    (Some(does), text(action, "label").to_owned(), false)
                })
                .collect();
            // Not translated: some apps only say it in English
            let is_new = |label: &str| {
                let is = |own: &str| label.to_lowercase() == own.to_lowercase();
                is("New Window") || is(tr!("New Window"))
            };
            if windows.is_empty() {
                all.push((
                    Some(Does::Launch(None, false)),
                    tr!("Open").to_owned(),
                    false,
                ));
            } else if !is(known, "native") && !actions.iter().any(|(_, l, _)| is_new(l)) {
                // Ours say themselves whether they can have more than one.
                let does = Does::Launch(None, true);
                all.push((Some(does), tr!("New Window").to_owned(), false));
            }
            all.append(&mut actions);
            if all.last() != Some(&line) {
                all.push(line.clone());
            }
            if windows.len() > 1 && !self.home.is_on {
                let label = tr!("Show All Windows").to_owned();
                all.push((Some(Does::AppWindows), label, false));
            }
            if self.home.is_on {
                all.extend(self.home_dock_item(app));
                // The dock may have no space for it.
                all.pop_if(|last| *last == line);
            } else {
                let is_kept = self.kept.iter().flatten().any(|k| k == app);
                all.push((Some(Does::Keep(!is_kept)), self.keep_label(), is_kept));
                all.extend(self.pin_item(app));
            }
        }
        if let Some(known) = known.filter(|a| is(a, "console")) {
            let consoles = self.tree.objects_of_type("console");
            let is_shown = consoles.iter().any(|c| text(c, "app") == known.id);
            all.push((
                Some(Does::Console),
                tr!("Show Console").to_owned(),
                is_shown,
            ));
        }
        if !windows.is_empty() || known.is_some_and(|a| is(a, "running")) {
            all.push(line);
            all.push((Some(Does::Quit), tr!("Quit").to_owned(), false));
        }
        self.show_menu(app, &all, at, seat);
        self.hovered = None;
    }

    fn keep_label(&self) -> String {
        let is_dock = self.place.taskbar.is_none();
        let label = if self.place.has_icons {
            // They are only where someone chooses something else.
            tr!("Keep in Dock or Taskbar")
        } else if is_dock {
            tr!("Keep in Dock")
        } else {
            tr!("Keep in Taskbar")
        };
        label.to_owned()
    }

    /// What one can do with the dock itself
    fn open_dock_menu(&mut self, props: &[Prop], seat: Option<&str>) {
        let at = ["x", "y"].map(|n| {
            let name = format!("client-{n}");
            val(n, get(props, &name).unwrap_or("0"))
        });
        let item = |does, label: &str, is_checked| (Some(does), label.to_owned(), is_checked);
        let line = (None, String::new(), false);
        let (hides, into_app) = (self.place.hides, self.place.into_app);
        let has_background = !self.place.is_bare;
        let other = |is_set: bool| if is_set { "false" } else { "true" };
        let mut all = vec![
            item(
                Does::Windows("show-windows"),
                tr!("Show All Windows"),
                false,
            ),
            item(
                Does::Windows("show-desktop"),
                tr!("Show Desktop"),
                self.is_desktop_shown(),
            ),
            line.clone(),
        ];
        for (side, label) in [
            (Side::Left, tr!("Position on Left")),
            (Side::Bottom, tr!("Position on Bottom")),
            (Side::Right, tr!("Position on Right")),
            (Side::Top, tr!("Position on Top")),
        ] {
            if side == Side::Top && self.place.is_dock() {
                continue;
            }
            let does = Does::Set("dock-position", side.name());
            all.push(item(does, label, side == self.place.side));
        }
        all.extend([
            line,
            item(
                Does::Set("dock-autohide", other(hides)),
                tr!("Automatically Hide"),
                hides,
            ),
        ]);
        let own = [
            item(
                Does::Set("dock-background", other(has_background)),
                tr!("Show Background"),
                has_background,
            ),
            item(
                Does::Set("dock-minimize", other(into_app)),
                tr!("Minimize into App Icon"),
                into_app,
            ),
        ];
        // A taskbar has neither.
        if self.place.is_dock() {
            all.extend(own);
        }
        self.show_menu("", &all, &at, seat);
    }

    fn show_menu(
        &mut self,
        app: &str,
        all: &[(Option<Does>, String, bool)],
        at: &[Prop],
        seat: Option<&str>,
    ) {
        let mut page = Page::new(());
        draw::menu(at, seat, all, &mut page);
        page.send(&self.out);
        let does = all.iter().filter_map(|(does, ..)| does.clone()).collect();
        self.menu = Some((app.to_owned(), does));
        self.start.menu_from = None;
    }

    fn do_it(&mut self, app: &str, does: Does, seat: Option<&str>) {
        match does {
            Does::Show(window) => self.tell_window("activate", &window, seat),
            Does::Quit => self.quit(app),
            Does::Console => {
                let Some(target) = self.app(app).map(|a| a.id.clone()) else {
                    return;
                };
                let seq = self.seq("console");
                self.out
                    .batch(|em| em.request("console", seq, &target, &[] as &[Prop]));
            }
            Does::Launch(action, is_new) => {
                self.open(false, seat);
                self.launch(app, action.as_deref(), is_new, seat);
            }
            Does::Folder(does) if self.home.is_on => self.do_with_folder(app, does),
            Does::Folder(does) => self.do_with_pins(app, does),
            Does::Pin(is_pinned) => self.pin(app, is_pinned),
            Does::Start(app) => self.choose(&Found::App(app), seat),
            Does::OpenPlace(at) => {
                if let Some(path) = self.places.get(at).cloned() {
                    self.open(false, seat);
                    self.open_file(&path, seat, None);
                }
            }
            Does::Keep(is_kept) if self.home.is_on => self.put_into_home_dock(app, is_kept),
            Does::Keep(is_kept) => self.keep(app, is_kept),
            Does::Windows(message) => self.ask_windows(message, seat),
            Does::AppWindows => {
                let items = self.items();
                let item = items.iter().find(|i| i.app == app);
                if let Some(last) = item.and_then(|i| i.windows.last()) {
                    // They are those of the active app.
                    self.tell_window("activate", last, seat);
                    self.ask_windows("show-app-windows", seat);
                }
            }
            Does::CloseWindow(window) => self.tell_window("close", &window, seat),
            Does::Minimize(window) => self.tell_window("minimize", &window, seat),
            Does::Set(setting, value) => {
                // It comes back as an event, also if someone else changes it.
                self.out
                    .batch(|em| em.message("set", setting, &[val("value", value)]));
            }
            Does::OpenFolder(at) => {
                if let Some(path) = self.stacks.get(at).cloned() {
                    self.open_file(&path, seat, None);
                }
            }
            Does::DropFolder(at) => {
                if at < self.stacks.len() {
                    self.stacks.remove(at);
                    self.save_stacks();
                }
            }
        }
    }

    /// Whether an app is always in the dock.
    fn keep(&mut self, app: &str, is_kept: bool) {
        let kept = self.kept.get_or_insert_default();
        kept.retain(|k| k != app);
        if is_kept {
            kept.push(app.to_owned());
        }
        self.save_kept();
    }

    fn tell_window(&self, message: &str, info: &String, seat: Option<&str>) {
        let Some(info) = self.tree.get(info) else {
            return;
        };
        if message == "activate" && !self.is_ours(info) {
            return self.bring_here(text(info, "window"), seat);
        }
        let props: Vec<Prop> = seat.map(|s| val("seat", s)).into_iter().collect();
        self.out
            .batch(|em| em.message(message, text(info, "window"), &props));
    }

    /// Bring all windows of the app with the active one to the front, unless they are there already. Those that are
    /// minimized or in another space stay there.
    fn bring_forward(&self, item: &Item, active: &String, seat: Option<&str>) {
        let order = |w: &Object| text(w, "order").parse::<i64>().unwrap_or(0);
        let here = self.tree.get(active).map_or("", |w| text(w, "space"));
        let is_near = |w: &Object| !is(w, "minimized") && text(w, "space") == here;
        // From the back to the front
        let its = item.windows.iter().filter_map(|w| self.tree.get(w));
        let its: Vec<&Object> = its.filter(|w| is_near(w)).collect();
        let Some(last) = its.iter().map(|w| order(w)).min() else {
            return;
        };
        let all = self.tree.objects_of_type("window-info");
        let is_between = |w: &&Object| {
            let is_other = !its.iter().any(|own| own.id == w.id);
            // Dialogs belong to their window.
            is_other && is_near(w) && text(w, "parent").is_empty() && !is(w, "unlisted")
        };
        if !all.iter().any(|w| is_between(w) && order(w) > last) {
            return;
        }
        // The active one stays that, as it is the last.
        let others = its.iter().filter(|w| w.id != *active);
        for window in others {
            self.tell_window("activate", &window.id, seat);
        }
        self.tell_window("activate", active, seat);
    }

    /// Someone has clicked on something in the dock.
    fn use_item(&mut self, item: &Item, seat: Option<&str>) {
        let is_active = |w: &&String| self.tree.get(w).is_some_and(|w| is(w, "active"));
        match (item.windows.iter().find(is_active), item.windows.last()) {
            // Although it is active, one doesn't see it.
            (Some(active), _) if self.is_desktop_shown() => {
                self.tell_window("activate", active, seat);
            }
            // One who sees the window already doesn't want to lose it. Only the buttons of a taskbar are switches.
            (Some(active), _) if self.place.is_dock() => self.bring_forward(item, active, seat),
            (Some(active), _) if item.windows.len() == 1 => {
                self.tell_window("minimize", active, seat);
            }
            // The one that is furthest back, so that all get their turn
            (Some(_), _) => self.tell_window("activate", &item.windows[0], seat),
            (None, Some(last)) => self.tell_window("activate", last, seat),
            (None, None) => {
                // Once is enough.
                if !self.app(&item.app).is_some_and(|a| is(a, "starting")) {
                    self.launch(&item.app, None, false, seat);
                }
            }
        }
    }

    fn choose(&mut self, found: &Found, seat: Option<&str>) {
        if let Found::File(path, _) = found {
            self.note_used(found);
            // That closes this, too.
            return self.open_found(path, seat);
        }
        self.note_used(found);
        self.open(false, seat);
        match found {
            Found::App(id) => self.launch(local(id), None, false, seat),
            Found::Window(id) => self.tell_window("activate", id, seat),
            Found::File(..) => {}
            Found::Thing(thing) => self.open_thing(thing, seat),
        }
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, view: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat");
        let button = get(props, "button").unwrap_or("0");
        self.pressed = opening::place(props);
        if let Some(handled) = self.home_event(kind, view, props, Instant::now()) {
            return handled;
        }
        if let Some(handled) = self.start_event(kind, view, props) {
            return handled;
        }
        if self.status_event(kind, view, props) || self.continuing_event(kind, view, props) {
            return true;
        }
        if let (Some(app), "click") = (view.strip_prefix("pick-"), kind) {
            // As with what is used often, and what was found, one click is enough.
            if button == "0" && self.is_open {
                self.choose(&Found::App(app.to_owned()), seat);
            }
            return true;
        }
        if let (Some(app), "pointerdown") = (view.strip_prefix("pick-"), kind) {
            if button == "2" {
                let at = ["x", "y"].map(|n| {
                    let name = format!("client-{n}");
                    val(n, get(props, &name).unwrap_or("0"))
                });
                self.open_menu(app, &at, seat);
            }
            return button == "2";
        }
        if let Some(app) = view.strip_prefix("often-") {
            match (kind, button) {
                ("click", _) => {
                    let app = Found::App(app.to_owned());
                    self.choose(&app, seat);
                }
                ("pointerdown", "2") => self.open_menu(app, &[val("at", view)], seat),
                _ => return false,
            }
            return true;
        }
        if let Some(handled) = self.icon_event(kind, view, props) {
            return handled;
        }
        self.preview_event(kind, view, Instant::now());
        if self.carry_event(kind, view, props) {
            return true;
        }
        if self.push_event(kind, view, Instant::now())
            || self.place_event(kind, view, Instant::now())
        {
            return true;
        }
        if let Some(handled) = self.task_event(kind, view, props) {
            return handled;
        }
        if let Some(handled) = self.card_event(kind, view, props) {
            return handled;
        }
        if (kind, view) == ("change", "dock-apps") {
            self.set_kept(props);
            return true;
        }
        if kind == "change" && view.starts_with("dock-") {
            self.set_place(view, get(props, "value").unwrap_or_default());
            return true;
        }
        let (part, number) = match view.rsplit_once('-') {
            Some((part, number)) => (part, number.parse::<usize>().ok()),
            None => (view, None),
        };
        match (kind, part, number) {
            ("resize", "bar", _) => {
                let side = |name| get(props, name).and_then(|v| v.parse().ok());
                self.width = side("width").unwrap_or(self.width);
                self.height = side("height").unwrap_or(self.height);
            }
            ("resize", "glass", _) => {
                let side = |name| get(props, name).and_then(|v| v.parse().ok());
                self.place.measure(side("width"), side("height"));
            }
            ("pointerdown", "glass" | "tasks", _) if button == "2" => {
                self.open_dock_menu(props, seat);
            }
            ("pointerdown", "glass" | "tasks", _) => return false,
            ("pointerenter", "cover", _) => self.hovered_mini = number,
            ("pointerleave", "cover", _) if self.hovered_mini == number => {
                self.hovered_mini = None;
            }
            ("click", "cover", Some(number)) => {
                if let Some(window) = self.numbers.get(number).cloned() {
                    self.open(false, seat);
                    self.hovered_mini = None;
                    self.tell_window("activate", &window, seat);
                }
            }
            ("pointerdown", "cover", Some(number)) => {
                let window = self.numbers.get(number).filter(|_| button == "2");
                if let Some(window) = window.cloned() {
                    let all = [
                        (
                            Some(Does::Show(window.clone())),
                            tr!("Show").to_owned(),
                            false,
                        ),
                        (
                            Some(Does::CloseWindow(window)),
                            tr!("Close").to_owned(),
                            false,
                        ),
                    ];
                    self.show_menu("", &all, &[val("at", view)], seat);
                }
            }
            ("pointerdown", "start", _) => {}
            ("pointerdown", "stack", _) if view == "stack-panel" => {}
            ("pointerdown", "stack", None) => self.close_stack(),
            ("keydown", "stack", None) if get(props, "key") == Some("Escape") => {
                self.close_stack();
            }
            ("click", "kind", Some(kind)) if kind < draw::KINDS.len() => {
                self.kind = kind;
                self.clear_query();
            }
            ("click", "place", Some(at)) => {
                if let Some(path) = self.places.get(at).cloned() {
                    self.open(false, seat);
                    self.open_file(&path, seat, None);
                }
            }
            ("click", "foot", _) if view == "foot-settings" => {
                self.open(false, seat);
                self.choose_system("settings", seat);
            }
            ("click", "foot", _) if view == "foot-power" => {
                self.open_system_menu(view, seat);
            }
            ("activate", "key" | "controller", _) => self.open(!self.is_open, seat),
            ("click", "all", _) if button == "0" => self.open(!self.is_open, seat),
            ("pointerenter" | "pointerleave", "all", _) => {
                self.is_all_hovered = kind == "pointerenter";
            }
            ("pointerdown", "screen", _) => self.open(false, seat),
            ("pointerdown", "box", _) => {}
            ("pointerenter", "app", _) => self.hovered = number,
            ("pointerleave", "app", _) if self.hovered == number => self.hovered = None,
            ("click", "app", Some(number)) => {
                let Some(app) = self.numbers.get(number).cloned() else {
                    return true;
                };
                self.open(false, seat);
                if let Some(item) = self.items().iter().find(|i| i.app == app) {
                    self.use_item(item, seat);
                }
            }
            ("auxclick", "app", Some(number)) if button == "1" => {
                if let Some(app) = self.numbers.get(number).cloned() {
                    self.launch(&app, None, true, seat);
                }
            }
            ("pointerenter", "stack", _) => self.hovered_stack = number,
            ("pointerleave", "stack", _) if self.hovered_stack == number => {
                self.hovered_stack = None;
            }
            ("click", "stack", Some(at)) => {
                let is_open = self.stack == Some(at);
                self.open(false, seat);
                if !is_open {
                    self.open_stack(at, self.along(props));
                }
            }
            ("pointerdown", "stack", Some(at)) if button == "2" => {
                let all = [
                    (
                        Some(Does::OpenFolder(at)),
                        tr!("Open in Files").to_owned(),
                        false,
                    ),
                    (
                        Some(Does::DropFolder(at)),
                        match self.place.taskbar {
                            None => tr!("Remove from Dock").to_owned(),
                            Some(_) => tr!("Remove from Taskbar").to_owned(),
                        },
                        false,
                    ),
                ];
                self.show_menu("", &all, &[val("at", view)], seat);
            }
            ("pointerdown", "stack", Some(at)) if button == "0" => {
                if let Some(path) = self.stacks.get(at).cloned() {
                    self.grip(view, Thing::Folder(path), props);
                }
            }
            ("press", "stack", _) => {
                if let Some(path) = self.stack.and_then(|at| self.stacks.get(at)).cloned() {
                    self.close_stack();
                    self.open_file(&path, seat, None);
                }
            }
            ("open", "stack", _) => {
                if let Some(path) = get(props, "path").map(PathBuf::from) {
                    self.close_stack();
                    self.open_file(&path, seat, get(props, "from"));
                }
            }
            ("auxclick", "app", _) => return false,
            ("pointerdown", "app", Some(number)) if button == "2" => {
                if let Some(app) = self.numbers.get(number).cloned() {
                    self.open_menu(&app, &[val("at", view)], seat);
                }
            }
            ("pointerdown", "app", Some(number)) if button == "0" => {
                if let Some(app) = self.numbers.get(number).cloned() {
                    self.grip(view, Thing::App(app), props);
                }
            }
            ("pointerdown", "app", _) => return false,
            ("activate", "menu", Some(at)) => {
                let menu = self.menu.as_ref();
                let chosen = menu.and_then(|(app, all)| Some((app.clone(), all.get(at)?.clone())));
                if let Some((app, does)) = chosen {
                    // It may not say where it was opened.
                    let from = self.start.menu_from.take();
                    self.pressed = self.pressed.take().or(from);
                    self.do_it(&app, does, seat);
                }
            }
            ("close", "menu", _) => {
                let menu = self.menu.take();
                self.out.batch(|em| em.destroy("popup", "menu"));
                // Something in the menu of the computer was chosen, which does that itself.
                let is_system = menu.is_some_and(|(app, all)| app.is_empty() && all.is_empty());
                if is_system && get(props, "reason") == Some("done") {
                    self.open(false, seat);
                }
            }
            ("click", "result", Some(at)) => {
                if let Some(found) = self.found().get(at) {
                    self.choose(found, seat);
                }
            }
            ("input", "query", _) => {
                get(props, "value")
                    .unwrap_or_default()
                    .clone_into(&mut self.query);
                self.current = 0;
                self.find_files();
            }
            ("range", "grid", _) => {
                let side = |name| get(props, name).and_then(|n| n.parse().ok()).unwrap_or(0);
                self.range = (side("first"), side("last") + 1);
            }
            // The second click of a double one may come when all is closed already.
            ("open", "grid", _) if !self.is_open => {}
            ("open", "grid", _) => {
                let index: Option<usize> = get(props, "index").and_then(|i| i.parse().ok());
                let app = index.and_then(|i| self.shown_apps().get(i).map(|a| a.id.clone()));
                if let Some(app) = app {
                    self.choose(&Found::App(app), seat);
                }
            }
            ("select", "grid", _) => {}
            ("keydown", "screen", _) => return self.key(props, seat),
            _ => return false,
        }
        true
    }

    fn key(&mut self, props: &[Prop], seat: Option<&str>) -> bool {
        if let Some(handled) = self.start_key(props, seat) {
            return handled;
        }
        let found = self.found();
        match get(props, "key").unwrap_or_default() {
            "Escape" => self.open(false, seat),
            "ArrowDown" if found.is_empty() => {}
            "ArrowDown" => self.current = (self.current + 1) % found.len(),
            "ArrowUp" if !found.is_empty() => {
                self.current = (self.current + found.len() - 1) % found.len();
            }
            "Enter" => {
                if let Some(found) = found.get(self.current) {
                    self.choose(found, seat);
                }
            }
            _ => return false,
        }
        true
    }

    fn update(&mut self, commands: Vec<Command>) {
        if formats::is_new(&commands) && self.is_open {
            // Some of it is only written when it opens.
            self.open(false, None);
        }
        let mut objects = Vec::new();
        for command in commands {
            match command {
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => {
                    let kind = kind.as_str();
                    if matches!(kind, "dragover" | "dragleave" | "drop") {
                        self.drag_event(kind, seq, local(&id), &props);
                        continue;
                    }
                    let handled = self.event(kind, local(&id), &props).to_string();
                    let captures = std::mem::take(&mut self.captures);
                    self.out.batch(|em| {
                        byo_write!(em, !ack {kind} {seq} handled={handled}
                            if captures { capture="true" })
                    });
                }
                Command::Upsert { .. }
                | Command::Patch { .. }
                | Command::Destroy { .. }
                | Command::Push { .. }
                | Command::Pop => objects.push(command),
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "paste" => {
                    self.take_dropped(seq, &props);
                }
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "measure" => {
                    self.icon_measured(seq, &props);
                }
                Command::Message {
                    kind,
                    target,
                    props,
                    ..
                } if kind.as_str() == "hold" => self.hold_status(local(&target), &props),
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "search" => {
                    self.take_found(seq, &props);
                }
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "more" => {
                    self.take_more(seq, &props);
                }
                _ => {}
            }
        }
        if objects.is_empty() {
            return;
        }
        self.tree.apply(&objects, str::to_owned, |_, _| ());
        let style = self.tree.objects_of_type("key-bindings").pop();
        let keys = KeyStyle::from_name(style.map(|s| text(s, "style")));
        if keys != self.keys {
            self.keys = keys;
            let keys = match keys {
                // Command alone does nothing there.
                KeyStyle::Mac => "Meta+Space",
                KeyStyle::Pc => KEYS,
            };
            // The others use that of the first.
            if self.own.is_none() {
                self.out
                    .batch(|em| em.upsert("shortcut", "key", &[val("keys", keys)]));
            }
        }
        if self.kept.is_none() && !self.tree.objects_of_type("application").is_empty() {
            self.kept = Some(self.choose_kept());
        }
        self.follow_device();
        self.choose_style();
        if self.home.is_on {
            return;
        }
        if self.choose_look() {
            self.close_stack();
            self.reserve();
        }
    }

    fn draw(&mut self) {
        if self.home.is_on {
            return self.draw_home();
        }
        let mut page = Page::new(());
        self.notice_screens(Instant::now(), &mut page);
        let items = self.items();
        let hovered = self.hovered.and_then(|n| self.numbers.get(n));
        if hovered.is_some_and(|app| !items.iter().any(|i| i.app == *app)) {
            // The pointer can't leave what isn't there any more.
            self.hovered = None;
        }
        let minis = self.minis();
        let hovered = self.hovered_mini;
        self.hovered_mini = hovered.filter(|n| minis.iter().any(|(number, _)| number == n));
        self.notice_place(Instant::now());
        self.plan_taskbar(&items);
        self.plan_icons(&minis);
        let parts = match self.place.taskbar {
            _ if self.place.has_icons => Vec::new(),
            None => draw::dock(self, &items, &minis),
            Some(_) => Vec::new(),
        };
        self.clear_taskbar(&mut page);
        self.dock.update("dock", parts, &mut page);
        self.draw_place(&items, &minis, &mut page);
        self.tell_status(&mut page);
        self.draw_taskbar(&items, &mut page);
        self.draw_icons(&mut page);
        self.draw_desktop(&mut page);
        self.draw_preview(&items, &minis, &mut page);
        self.tell_kept(&items, &mut page);
        if self.is_open {
            let found = self.found();
            self.current = self.current.min(found.len().saturating_sub(1));
            self.draw_start(&found, &mut page);
        }
        page.send(&self.out);
    }
}

/// What people call themselves, or else their login
fn user_name() -> String {
    use std::os::unix::fs::MetadataExt;
    // It isn't always in the environment.
    let number = std::fs::metadata("/proc/self").map(|m| m.uid().to_string());
    let users = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let mut users = users.lines().map(|l| l.split(':').collect::<Vec<_>>());
    let own = users.find(|u| u.get(2).copied() == number.as_deref().ok());
    let Some(own) = own else {
        return std::env::var("USER").unwrap_or_default();
    };
    let full = own.get(4).and_then(|names| names.split(',').next());
    full.filter(|n| !n.is_empty()).unwrap_or(own[0]).to_owned()
}

trait Log {
    fn ilog2_or_zero(self) -> u32;
}

impl Log for u32 {
    fn ilog2_or_zero(self) -> u32 {
        self.checked_ilog2().map_or(0, |l| l + 1)
    }
}

fn write(file: &Path, content: &str) {
    let folder = file.parent().map_or(Ok(()), std::fs::create_dir_all);
    if let Err(e) = folder.and_then(|()| byo_kit::files::write(file, content)) {
        tracing::warn!("can't write {}: {e}", file.display());
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let config = folders::config().join("byo-os");
    let files = Files {
        dock: config.join("dock"),
        counts: folders::state().join("byo-os/launches"),
        stacks: config.join("dock-folders"),
    };
    let mut launchers = parts::Launchers::new(io::stdout(), Some(files));
    launchers.start();
    let (sender, inputs) = mpsc::channel();
    std::thread::spawn(move || {
        // Nobody listens any more if everything ends.
        byo_kit::input::read(|commands| drop(sender.send(commands)));
    });
    launchers.draw();
    loop {
        let wait = launchers.next().map_or(Duration::from_secs(3600), |at| {
            at.saturating_duration_since(Instant::now())
        });
        match inputs.recv_timeout(wait) {
            Ok(first) => {
                launchers.update(first);
                // Whatever else there is, too, before it is drawn
                while let Ok(more) = inputs.try_recv() {
                    launchers.update(more);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        launchers.tick(Instant::now());
        launchers.draw();
    }
}

#[cfg(test)]
mod tests;
