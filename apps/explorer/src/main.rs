//! Windows with files.
//!
//! All that one can do with files is up to the files daemon and its `file-browser`. This gives it
//! a window with tabs, and opens files with the apps for them.

mod settings;
mod tabs;

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;
use std::time::Instant;

use byo::protocol::ResponseKind;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::folders::home;
use byo_kit::formats;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};
use byo_kit::settings::{Heard, Settings};
use byo_kit::{here, tr, tr_later, tr_now, trc_later};

use crate::tabs::{Closed, Tab, Window};

const APP: &str = "org.byo.Explorer";
const SIZE: (&str, &str) = ("920", "580");

/// The menu bar: titles with a name, a label and keys for each item. A dash is a line. Names that
/// `do_item` doesn't know are for the `file-browser`.
type Item = (&'static str, &'static str, &'static str);
// Those with a star are there with Alt, for the one before them.
const LINE: Item = ("-", "", "");
const MENUS: [(&str, &[Item]); 4] = [
    (
        trc_later!("menu", "File"),
        &[
            ("window", tr_later!("New Window"), "Ctrl+N"),
            ("new-tab", tr_later!("New Tab"), "Ctrl+T"),
            ("folder", tr_later!("New Folder"), "Ctrl+Shift+N"),
            LINE,
            ("tab", tr_later!("Open in New Tab"), "Ctrl+Enter"),
            ("rename", tr_later!("Rename"), "F2"),
            ("duplicate", tr_later!("Duplicate"), "Ctrl+D"),
            ("compress", tr_later!("Compress"), ""),
            ("*compress-tar", tr_later!("Compress as tar.gz"), ""),
            ("share", byo_kit::share::LABEL, ""),
            ("trash", tr_later!("Move to Trash"), "Delete"),
            ("*delete", tr_later!("Delete Immediately"), "Shift+Delete"),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE,
            ("close-tab", tr_later!("Close Tab"), "Ctrl+W"),
            ("close", tr_later!("Close Window"), "Ctrl+Shift+W"),
            ("*close-all", tr_later!("Close All Windows"), "Ctrl+Alt+W"),
            ("reopen", tr_later!("Reopen Closed Tab"), "Ctrl+Shift+T"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            // All others are what the view of the folder says, see `DESKTOP.md`.
            ("copy-path", tr_later!("Copy as Path"), "Ctrl+Alt+C"),
            ("move-here", tr_later!("Move Item Here"), "Ctrl+Alt+V"),
            ("find", tr_later!("Find…"), "Ctrl+F"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("icons", tr_later!("Icons"), "Ctrl+1"),
            ("list", tr_later!("List"), "Ctrl+2"),
            // Translators: Shows folders in a list that can be opened in place
            ("tree", tr_later!("Tree"), "Ctrl+3"),
            // Translators: A view of files with one column for each folder
            ("columns", tr_later!("Columns"), "Ctrl+4"),
            LINE,
            ("larger", tr_later!("Increase Icon Size"), "Ctrl++"),
            ("smaller", tr_later!("Decrease Icon Size"), "Ctrl+-"),
            // Translators: Shows files of the same kind as one pile
            ("stacks", tr_later!("Stacks"), ""),
            LINE,
            ("info", tr_later!("Show Info"), "Ctrl+I"),
            ("peek", tr_later!("Quick Look"), "Space"),
            ("hidden", tr_later!("Show Hidden Files"), "Ctrl+H"),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
        ],
    ),
    (
        trc_later!("menu", "Go"),
        &[
            ("back", tr_later!("Back"), "Alt+Left"),
            ("forward", tr_later!("Forward"), "Alt+Right"),
            // Translators: to the folder that this one is in
            ("up", tr_later!("Up"), "Alt+Up"),
            LINE,
            ("home", tr_later!("Home"), ""),
            ("documents", tr_later!("Documents"), ""),
            ("desktop", tr_later!("Desktop"), ""),
            ("downloads", tr_later!("Downloads"), ""),
            ("computer", tr_later!("Computer"), ""),
            LINE,
            ("goto", tr_later!("Go to Folder…"), "Ctrl+Shift+G"),
        ],
    ),
];

/// What files can have in common that are together. `byo-files` calls it that.
const STACKS: [(&str, &str); 10] = [
    ("none", tr_later!("None")),
    ("kind", tr_later!("Kind")),
    ("opened", tr_later!("Date Last Opened")),
    ("added", tr_later!("Date Added")),
    ("modified", tr_later!("Date Modified")),
    ("created", tr_later!("Date Created")),
    ("size", tr_later!("Size")),
    ("name", tr_later!("Name")),
    ("tags", tr_later!("Tags")),
    ("app", tr_later!("Application")),
];

fn draw_menus(n: u64, page: &mut Page) {
    let bar = [val("window", format!("w{n}"))];
    page.put_with("menu", &format!("bar{n}"), &bar, |page| {
        for (title, items) in MENUS {
            let id = format!("title{n}-{title}");
            page.put_with(
                "menu-item",
                &id,
                &byo_kit::bar::title(here!(), title),
                |page| {
                    for (i, (name, label, keys)) in items.iter().enumerate() {
                        if *name == "-" {
                            let line = [val("type", "separator")];
                            page.put("menu-item", &format!("line{n}-{title}-{i}"), &line);
                            continue;
                        }
                        let mut props = vec![val("label", tr_now!(label))];
                        props.extend(name.starts_with('*').then(|| flag("alternate")));
                        let name = name.trim_start_matches('*');
                        props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                        props.extend(byo_kit::bar::standard(title, name));
                        let id = format!("do{n}-{name}");
                        if name != "stacks" {
                            page.put("menu-item", &id, &props);
                            continue;
                        }
                        page.put_with("menu-item", &id, &props, |page| {
                            for (by, label) in STACKS {
                                let id = format!("do{n}-stack-{by}");
                                page.put("menu-item", &id, &[val("label", tr_now!(label))]);
                            }
                        });
                    }
                },
            );
        }
    });
}

struct Explorer {
    out: SharedOut,
    settings: Settings,
    /// Nobody has said yet where the first window should start.
    is_waiting: bool,
    windows: Vec<Window>,
    /// The numbers of the last window and the last tab
    next: u64,
    next_tab: u64,
    /// Tabs that can be opened again, the last one at the end
    closed: Vec<Closed>,
    /// The tab that files are dragged over, and since when
    over: Option<(u64, Instant)>,
    requests: u64,
    /// Knows which app opens what.
    opener: Option<String>,
    /// The folders that the command bar has
    found: Vec<PathBuf>,
    /// How files are shown, which new windows begin with
    options: BTreeMap<String, String>,
    /// Those that we were told about already
    known: BTreeSet<String>,
}

/// The settings for that, in the domain `files`
const OPTIONS: [&str; 8] = [
    "view",
    "sort",
    "descending",
    "columns",
    "widths",
    "icon-size",
    "info",
    "stacks",
];

/// Folders whose names begin with what someone has typed, which can be a path.
fn suggestions(here: &std::path::Path, text: &str) -> Vec<PathBuf> {
    const MOST: usize = 8;
    let text = match text.strip_prefix('~') {
        Some(rest) => format!("{}{rest}", home().display()),
        None => text.to_owned(),
    };
    if text.trim().is_empty() {
        return Vec::new();
    }
    let (folder, start) = match text.rsplit_once('/') {
        Some((folder, start)) => (here.join(format!("{folder}/")), start),
        None => (here.to_owned(), &*text),
    };
    let start = start.to_lowercase();
    let entries = std::fs::read_dir(&folder).into_iter().flatten().flatten();
    let fits = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = name.to_lowercase();
        name.starts_with(&start) && (start.starts_with('.') || !name.starts_with('.'))
    };
    let mut found: Vec<_> = entries.map(|e| e.path()).filter(fits).collect();
    found.retain(|p| p.is_dir());
    found.sort();
    if start.is_empty() && folder.is_dir() {
        found.insert(0, folder);
    }
    found.truncate(MOST);
    found
}

/// The folder that someone has typed, or why there is none. Places of sources are left to `byo-files`, which knows them.
fn typed_folder(here: &std::path::Path, text: &str) -> Result<PathBuf, String> {
    let text = text.trim();
    let path = match text.strip_prefix('~') {
        Some("") => home(),
        Some(rest) if rest.starts_with('/') => home().join(rest.trim_start_matches('/')),
        _ => PathBuf::from(text),
    };
    if is_place(&path) {
        return Ok(path);
    }
    if is_place(here) && !path.is_absolute() {
        return Ok(here.join(path));
    }
    // Without what `..` means, as the way up is shown.
    let path = here.join(path);
    match std::fs::canonicalize(&path) {
        Ok(real) if real.is_dir() => match path.components().any(|c| c.as_os_str() == "..") {
            true => Ok(real),
            false => Ok(path),
        },
        Ok(_) => Err(tr!("This is a file, not a folder.").to_owned()),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            Err(tr!("You don’t have permission to open it.").to_owned())
        }
        Err(_) => Err(tr!("There is no folder with this path.").to_owned()),
    }
}

/// Files that `byo-files` can look into, or extract. The `.desktop` file says the same.
const ARCHIVES: [&str; 16] = [
    "application/zip",
    "application/x-7z-compressed",
    "application/vnd.rar",
    "application/x-rar",
    "application/x-tar",
    "application/x-compressed-tar",
    "application/x-bzip-compressed-tar",
    "application/x-bzip2-compressed-tar",
    "application/x-xz-compressed-tar",
    "application/x-zstd-compressed-tar",
    "application/gzip",
    "application/x-bzip",
    "application/x-bzip2",
    "application/x-xz",
    "application/zstd",
    "application/vnd.ms-cab-compressed",
];

fn is_archive(path: &std::path::Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let kind = byo_kit::types::by_name(&name);
    kind.is_some_and(|k| ARCHIVES.contains(&k))
}

/// Whether it is something like `archive:/a.zip/docs`, which `byo-files` knows about, and not a
/// path of this computer
fn is_place(path: &std::path::Path) -> bool {
    let scheme = path.to_str().and_then(|p| p.split_once(":/"));
    scheme.is_some_and(|(s, _)| {
        let is_right = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "+-.".contains(c);
        s.starts_with(|c: char| c.is_ascii_lowercase()) && s.chars().all(is_right)
    })
}

fn title_of(path: &std::path::Path) -> String {
    match path.file_name() {
        // Translators: The folder with all files of a person
        _ if path == home() => tr!("Home").to_owned(),
        Some(name) => name.to_string_lossy().into_owned(),
        None => tr!("Computer").to_owned(),
    }
}

impl Explorer {
    fn new(out: SharedOut) -> Self {
        out.batch(|em| {
            em.observe("opener")?;
            for name in OPTIONS {
                let props = [val("domain", "files"), val("key", name)];
                em.upsert("setting", &format!("opt-{name}"), &props)?;
            }
            // There is only one of us, which is told when someone wants something of it.
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(
            here!(),
            settings::DOMAIN,
            APP,
            tr_later!("Files"),
            &settings::CARDS,
        );
        settings.start(&out);
        formats::observe(&out);
        Self {
            out,
            settings,
            is_waiting: false,
            windows: Vec::new(),
            next: 0,
            next_tab: 0,
            closed: Vec::new(),
            over: None,
            requests: 0,
            opener: None,
            found: Vec::new(),
            options: BTreeMap::new(),
            known: BTreeSet::new(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    /// Everything that is there is said in another language from now on.
    fn translate(&mut self) {
        self.page(|page| {
            for window in &self.windows {
                draw_menus(window.number, page);
            }
        });
        let tabs = self.windows.iter().flat_map(|w| &w.tabs);
        let ours = tabs.filter(|t| t.path == home() || t.path.file_name().is_none());
        let ours: Vec<_> = ours.map(|t| (t.number, t.path.clone())).collect();
        for (tab, path) in ours {
            let title = title_of(&path);
            self.moved(tab, path, title);
        }
    }

    /// A folder, or where a file is. Archives open there, in the way that people have chosen.
    fn open(&mut self, path: PathBuf) {
        let folder = match path.is_dir() || is_place(&path) {
            false => path.parent().map(PathBuf::from).unwrap_or_default(),
            true => path.clone(),
        };
        let n = self.next + 1;
        let tab = self.new_tab(n, folder.clone(), None);
        let files = tab.files();
        self.open_window(tab, None);
        if path != folder {
            let kind = if is_archive(&path) { "open" } else { "reveal" };
            let path = [val("path", path.to_string_lossy())];
            self.page(|page| page.message(kind, &files, &path));
        }
    }

    /// A window with one tab, which can be from another one. The place is where its content should be.
    fn open_window(&mut self, tab: Tab, at: Option<(f64, f64)>) {
        self.next += 1;
        let n = self.next;
        let mut props = vec![
            val("title", tab.title.as_str()),
            val("path", tab.path.to_string_lossy()),
            val("app-id", APP),
            val("width", SIZE.0),
            val("height", SIZE.1),
            val("decorations", "overlay"),
            // As high as the bar of the browser
            val("bar-height", "toolbar-md"),
            val("min-width", "380"),
            val("min-height", "300"),
        ];
        if let Some((x, y)) = at {
            props.extend([val("x", x.to_string()), val("y", y.to_string())]);
        }
        let window = Window::new(n, tab);
        self.page(|page| {
            page.put_with("app-window", &format!("w{n}"), &props, |page| {
                let class =
                    "w-full h-full skin-window-content dir-auto rounded-concentric overflow-clip";
                let props = [val("class", class), val("events", "keydown, dragover")];
                page.put_with("view", &format!("body{n}"), &props, |page| {
                    window.draw(page);
                });
            });
            draw_menus(n, page);
            let props = [
                val("window", format!("w{n}")),
                val("title", tr!("Go to Folder")),
                flag("asks"),
            ];
            page.put("commands", &format!("go{n}"), &props);
        });
        self.windows.push(window);
    }

    /// This goes on without windows, so that the next one is there at once.
    fn close(&mut self, n: u64) {
        let Some(at) = self.windows.iter().position(|w| w.number == n) else {
            return;
        };
        let window = self.windows.remove(at);
        if self.windows.is_empty() {
            self.settings.close(&self.out);
        }
        // The first one is the first to come back.
        for (index, tab) in window.tabs.into_iter().enumerate().rev() {
            self.remember(tab, n, index);
        }
        self.page(|page| {
            page.remove("menu", &format!("bar{n}"));
            page.remove("alert", &format!("goto{n}"));
            page.remove("commands", &format!("go{n}"));
            page.remove("app-window", &format!("w{n}"));
        });
    }

    fn close_all(&mut self) {
        let all: Vec<u64> = self.windows.iter().map(|w| w.number).collect();
        all.into_iter().for_each(|n| self.close(n));
    }

    /// Returns whether to go on.
    fn update(&mut self, command: Command) -> bool {
        match command {
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            Command::Response { kind, props, .. } if kind == ResponseKind::Other("open".into()) => {
                if let Some(error) = get(&props, "error") {
                    let text = match error {
                        "no-app" => tr!("No app can open this file"),
                        _ => tr!("The file can’t be opened"),
                    };
                    self.notify(text);
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let quits = kind.as_str() == "quit" && id == "main";
                let answer = match (kind.as_str(), id.strip_prefix("body")) {
                    ("dragover", Some(n)) => self.dragged_over(n.parse().unwrap_or(0), &props),
                    (kind, _) => {
                        let handled = quits || self.event(kind, &id, &props);
                        vec![val("handled", handled.to_string())]
                    }
                };
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                return !quits;
            }
            _ => {}
        }
        true
    }

    fn notify(&self, text: &str) {
        let props = [
            val("app", tr!("Files")),
            val("summary", text),
            val("timeout", "5000"),
        ];
        self.out
            .batch(|em| em.upsert("notification", "note", &props));
    }

    /// The command bar wants to know which folders there are for what someone has typed.
    fn suggest(&mut self, number: u64, text: &str) {
        let here = self.window(number).map(|w| w.tab().path.clone());
        let here = here.unwrap_or_default();
        let found = suggestions(&here, text);
        self.page(|page| {
            // Those that there were are gone with it.
            page.remove("commands", &format!("go{number}"));
            let props = [
                val("window", format!("w{number}")),
                val("title", tr!("Go to Folder")),
                flag("asks"),
            ];
            page.put_with("commands", &format!("go{number}"), &props, |page| {
                for (i, path) in found.iter().enumerate() {
                    let props = [
                        val("label", title_of(path)),
                        val("detail", path.to_string_lossy()),
                        val("icon", "mime:inode/directory"),
                    ];
                    page.put("command", &format!("to{number}-{i}"), &props);
                }
            });
        });
        self.found = found;
    }

    /// Another window with the same folder
    fn open_another(&mut self, number: u64) {
        if let Some(path) = self.window(number).map(|w| w.tab().path.clone()) {
            self.open(path);
        }
    }

    /// Ask for a folder to go to, with what was typed before and why that was wrong.
    fn ask_where(&self, number: u64, text: &str, wrong: &str, seat: &str) {
        if self.window(number).is_none() {
            return;
        }
        let mut ask = Alert::new(tr!("Go to Folder"))
            .text(wrong)
            // Translators: two examples of what can be typed
            .field(
                text,
                &tr!(
                    "{path} or {other}",
                    path = "/usr/share",
                    other = "~/Documents"
                ),
            )
            // Translators: The button that goes to the folder that was entered
            .button("go", tr!("Go"))
            .cancel()
            .parent(&format!("w{number}"))
            .with("app-id", APP);
        if !seat.is_empty() {
            ask = ask.with("seat", seat);
        }
        self.page(|page| ask.put(&format!("goto{number}"), page));
    }

    fn go_where(&mut self, number: u64, props: &[Prop]) {
        self.page(|page| page.remove("alert", &format!("goto{number}")));
        let answer = Answer::of(props);
        let Some(window) = self.window(number).filter(|_| answer.button == "go") else {
            return;
        };
        let seat = get(props, "seat").unwrap_or_default();
        match typed_folder(&window.tab().path, answer.text) {
            Ok(path) => {
                let files = window.tab().files();
                let mut props = vec![val("path", path.to_string_lossy())];
                props.extend((!seat.is_empty()).then(|| val("seat", seat)));
                self.page(|page| page.message("navigate", &files, &props));
            }
            Err(why) => self.ask_where(number, answer.text, &why, seat),
        }
    }

    /// Someone chose something in the menu bar.
    fn do_item(&mut self, number: u64, name: &str, seat: &str) {
        let (message, more) = match name {
            "window" => return self.open_another(number),
            "new-tab" => return self.add_tab(number, None),
            "close-tab" => return self.close_active(number),
            "reopen" => return self.reopen(),
            "settings" => return self.settings.show(seat, &self.out),
            "close" => return self.close(number),
            "close-all" => return self.close_all(),
            "back" | "forward" | "up" => (name, None),
            "home" => ("navigate", Some(val("path", home().to_string_lossy()))),
            "computer" => ("navigate", Some(val("path", "/"))),
            "goto" => return self.ask_where(number, "", "", seat),
            "documents" | "desktop" | "downloads" => {
                let all = byo_kit::folders::special().into_iter();
                let mut all = all.filter(|(_, role)| *role == name);
                // Without such a folder, its files are in the home folder.
                let path = all.next().map_or_else(home, |(path, _)| path);
                ("navigate", Some(val("path", path.to_string_lossy())))
            }
            _ => ("do", Some(val("name", name))),
        };
        let mut props: Vec<_> = more.into_iter().collect();
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        if let Some(files) = self.window(number).map(|w| w.tab().files()) {
            self.page(|page| page.message(message, &files, &props));
        }
    }

    /// Returns whether it was handled.
    /// A window with the folder that people want to start in
    fn open_first(&mut self) {
        let folder = self.settings.folder("start-folder");
        self.open(folder.unwrap_or_else(home));
    }

    /// The first window was there before anyone could say where it should start.
    fn start_elsewhere(&mut self) {
        let window = self.windows.first().filter(|w| w.tab().path == home());
        let files = window.map(|w| w.tab().files());
        if let (Some(files), Some(path)) = (files, self.settings.folder("start-folder")) {
            let path = [val("path", path.to_string_lossy())];
            self.page(|page| page.message("navigate", &files, &path));
        }
    }

    fn app_event(&mut self, kind: &str, props: &[Prop]) -> bool {
        match kind {
            // Whoever asked shows the window in front, if there is one.
            "activate" if !self.windows.is_empty() => return false,
            "activate" => self.open_first(),
            "action" => match get(props, "name") {
                Some("new") => self.open_first(),
                Some("settings") => {
                    let seat = get(props, "seat").unwrap_or_default();
                    self.settings.show(seat, &self.out);
                }
                _ => return false,
            },
            "open" => {
                for path in get(props, "paths").unwrap_or_default().lines() {
                    self.open(path.into());
                }
            }
            _ => return false,
        }
        true
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        if id == "main" {
            return self.app_event(kind, props);
        }
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, .. } => {
                if key == "start-folder" && std::mem::take(&mut self.is_waiting) {
                    self.start_elsewhere();
                }
                return true;
            }
        }
        if kind == "activate"
            && let Some((n, name)) = id.strip_prefix("do").and_then(|i| i.split_once('-'))
        {
            let seat = get(props, "seat").unwrap_or_default();
            self.do_item(n.parse().unwrap_or(0), name, seat);
            return true;
        }
        if let Some(name) = id.strip_prefix("opt-") {
            // Windows that are open already stay as they are, except for one that was opened before
            // anyone could say how it should be.
            if self.known.insert(name.to_owned())
                && let Some(value) = get(props, "value").filter(|v| !v.is_empty())
            {
                for tab in self.windows.iter_mut().flat_map(|w| &mut w.tabs) {
                    tab.set(name, value);
                }
                let value = [val(name, value)];
                self.page(|page| {
                    for tab in self.windows.iter().flat_map(|w| &w.tabs) {
                        page.patch("file-browser", &tab.files(), &value);
                    }
                });
            }
            match get(props, "value").filter(|v| !v.is_empty()) {
                Some(value) => drop(self.options.insert(name.to_owned(), value.to_owned())),
                None => drop(self.options.remove(name)),
            }
            return true;
        }
        if let Some((_, tab)) = id.strip_prefix("tab").and_then(|i| i.split_once('-')) {
            return self.tab_event(kind, tab.parse().unwrap_or(0), props);
        }
        let at = id.find(|c: char| c.is_ascii_digit()).unwrap_or(id.len());
        let (part, number) = (&id[..at], id[at..].parse().unwrap_or(0));
        match (part, kind) {
            ("go", "query") => self.suggest(number, get(props, "text").unwrap_or_default()),
            ("to", "activate") => {
                let rest = id
                    .split_once('-')
                    .and_then(|(_, i)| i.parse::<usize>().ok());
                // The number of the window is before that.
                let number = id[at..].split('-').next().and_then(|n| n.parse().ok());
                let files = number.and_then(|n| Some(self.window(n)?.tab().files()));
                let Some(path) = rest.and_then(|i| self.found.get(i)) else {
                    return false;
                };
                let props = [val("path", path.to_string_lossy())];
                if let Some(files) = files {
                    self.page(|page| page.message("navigate", &files, &props));
                }
            }
            ("goto", "press") => self.go_where(number, props),
            ("w", "close") => self.close(number),
            ("w", "configure") => {
                self.page(|page| page.resize(id, props));
            }
            ("w", "activate") => {
                self.focus(number, get(props, "seat").unwrap_or_default());
            }
            ("tabs", "new") => self.add_tab(number, None),
            ("tabs", "attach") => {
                let tab = get(props, "tab").and_then(|t| t.rsplit_once('-')?.1.parse().ok());
                let index = get(props, "index").and_then(|i| i.parse().ok());
                if let Some(tab) = tab {
                    self.move_tab(tab, number, index.unwrap_or(usize::MAX));
                }
            }
            // The field to search in had it.
            ("tabs", "overview") if !has(props, "open") => {
                self.focus(number, get(props, "seat").unwrap_or_default());
            }
            ("body", "dragleave") => self.over = None,
            ("body", "drop") => self.dropped(number, props),
            ("files", "navigate") => {
                let path = PathBuf::from(get(props, "path").unwrap_or_default());
                let title = get(props, "name").map_or_else(|| title_of(&path), str::to_owned);
                self.moved(number, path, title);
            }
            ("files", "new-tab") => {
                let path = get(props, "path").map(PathBuf::from);
                if let Some(window) = self.window_of(number).map(|w| w.number) {
                    self.add_tab(window, path);
                }
            }
            ("files", "options") => {
                for name in OPTIONS {
                    let new = get(props, name).unwrap_or_default();
                    if let Some(tab) = self.tab_mut(number) {
                        tab.shown.insert(name.to_owned(), new.to_owned());
                    }
                    let old = self.options.get(name).map_or("", String::as_str);
                    if new != old {
                        self.options.insert(name.to_owned(), new.to_owned());
                        let value = [val("value", new)];
                        self.page(|page| page.message("set", &format!("opt-{name}"), &value));
                    }
                }
            }
            ("files", "open") => {
                let mut what = vec![val("paths", get(props, "path").unwrap_or_default())];
                // Its window comes out of the icon.
                what.extend(get(props, "from").map(|f| val("from", f)));
                match self.opener.clone() {
                    Some(opener) => {
                        let seq = self.requests;
                        self.requests += 1;
                        self.out.batch(|em| em.request("open", seq, &opener, &what));
                    }
                    None => self.notify(tr!(
                        "The file can’t be opened because byo-apps isn’t running"
                    )),
                }
            }
            ("note", "close") => {
                self.out.batch(|em| em.destroy("notification", "note"));
            }
            ("body", "keydown") if has(props, "mod-ctrl") || has(props, "mod-meta") => {
                let shift = has(props, "mod-shift");
                match &*get(props, "key").unwrap_or_default().to_lowercase() {
                    "," => {
                        let seat = get(props, "seat").unwrap_or_default();
                        self.do_item(number, "settings", seat);
                    }
                    "g" if shift => {
                        let seat = get(props, "seat").unwrap_or_default();
                        self.do_item(number, "goto", seat);
                    }
                    "n" => self.open_another(number),
                    "t" if shift => self.reopen(),
                    "t" => self.add_tab(number, None),
                    "w" if has(props, "mod-alt") => self.close_all(),
                    "w" if shift => self.close(number),
                    "w" => self.close_active(number),
                    _ => return false,
                }
            }
            ("body", _) => return false,
            _ => {}
        }
        true
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let mut explorer = Explorer::new(SharedOut::new(io::stdout()));
    let mut paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let wants_settings = paths.iter().any(|p| p.as_os_str() == "--settings");
    paths.retain(|p| p.as_os_str() != "--settings");
    if paths.is_empty() && !wants_settings {
        explorer.is_waiting = true;
        explorer.open_first();
    }
    for path in paths {
        let path = match is_place(&path) {
            true => path,
            false => std::path::absolute(&path).unwrap_or(path),
        };
        explorer.open(path);
    }
    if wants_settings {
        explorer.settings.show("", &explorer.out);
    }
    byo_kit::input::read(|commands| {
        if formats::is_new(&commands) {
            explorer.translate();
        }
        for command in commands {
            if !explorer.update(command) {
                std::process::exit(0);
            }
        }
    });
}

#[cfg(test)]
mod tests;
