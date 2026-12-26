//! Windows with files.
//!
//! All that one can do with files is up to the files daemon and its `file-browser`. This gives it
//! a window, and opens files with the apps for them.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;

use byo::protocol::ResponseKind;
use byo::{Command, Prop};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};

const APP: &str = "org.byo.Explorer";
const SIZE: (&str, &str) = ("920", "580");

/// The menu bar: titles with a name, a label and keys for each item. A dash is a line. Names that
/// `do_item` doesn't know are for the `file-browser`.
type Item = (&'static str, &'static str, &'static str);
// Those with a star are there with Alt, for the one before them.
const LINE: Item = ("-", "", "");
const MENUS: [(&str, &[Item]); 4] = [
    (
        "File",
        &[
            ("window", "New window", "Ctrl+N"),
            ("folder", "New folder", "Ctrl+Shift+N"),
            LINE,
            ("rename", "Rename…", "F2"),
            ("duplicate", "Duplicate", "Ctrl+D"),
            ("compress", "Compress", ""),
            ("*compress-tar", "Compress as tar.gz", ""),
            ("trash", "Move to trash", "Delete"),
            ("*delete", "Delete for good…", "Shift+Delete"),
            LINE,
            ("close", "Close", "Ctrl+W"),
            ("*close-all", "Close all", "Ctrl+Alt+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("undo", "Undo", "Ctrl+Z"),
            ("redo", "Redo", "Ctrl+Shift+Z"),
            LINE,
            ("cut", "Cut", "Ctrl+X"),
            ("copy", "Copy", "Ctrl+C"),
            ("*copy-path", "Copy as path", "Ctrl+Alt+C"),
            ("paste", "Paste", "Ctrl+V"),
            ("*move-here", "Move here", "Ctrl+Alt+V"),
            LINE,
            ("find", "Search…", "Ctrl+F"),
        ],
    ),
    (
        "View",
        &[
            ("icons", "Icons", "Ctrl+1"),
            ("list", "List", "Ctrl+2"),
            ("tree", "Tree", "Ctrl+3"),
            ("columns", "Columns", "Ctrl+4"),
            LINE,
            ("larger", "Larger icons", "Ctrl++"),
            ("smaller", "Smaller icons", "Ctrl+-"),
            LINE,
            ("info", "Information", "Ctrl+I"),
            ("peek", "Look inside", "Space"),
            ("hidden", "Hidden files", "Ctrl+H"),
            LINE,
            ("toolbar", "Customize toolbar…", ""),
        ],
    ),
    (
        "Go",
        &[
            ("back", "Back", "Alt+Left"),
            ("forward", "Forward", "Alt+Right"),
            ("up", "Up", "Alt+Up"),
            LINE,
            ("home", "Home", ""),
            ("computer", "Computer", ""),
        ],
    ),
];

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or("/".into(), PathBuf::from)
}

fn draw_menus(n: u64, page: &mut Page) {
    let bar = [val("window", format!("w{n}"))];
    page.put_with("menu", &format!("bar{n}"), &bar, |page| {
        for (title, items) in MENUS {
            let id = format!("title{n}-{title}");
            page.put_with("menu-item", &id, &[val("label", title)], |page| {
                for (i, (name, label, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line{n}-{title}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", *label)];
                    props.extend(name.starts_with('*').then(|| flag("alternate")));
                    let name = name.trim_start_matches('*');
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    page.put("menu-item", &format!("do{n}-{name}"), &props);
                }
            });
        }
    });
}

struct Explorer {
    out: SharedOut,
    /// The numbers of the windows, and what is shown in them
    windows: Vec<(u64, PathBuf)>,
    next: u64,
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
const OPTIONS: [&str; 7] = [
    "view",
    "sort",
    "descending",
    "columns",
    "widths",
    "icon-size",
    "info",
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
    let is_home = std::env::var_os("HOME").is_some_and(|h| path == h);
    match path.file_name() {
        _ if is_home => "Home".to_owned(),
        Some(name) => name.to_string_lossy().into_owned(),
        None => "Computer".to_owned(),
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
        Self {
            out,
            windows: Vec::new(),
            next: 0,
            requests: 0,
            opener: None,
            found: Vec::new(),
            options: BTreeMap::new(),
            known: BTreeSet::new(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    /// A folder, or where a file is. Archives open there, in the way that people have chosen.
    fn open(&mut self, path: PathBuf) {
        self.next += 1;
        let n = self.next;
        let folder = match path.is_dir() || is_place(&path) {
            false => path.parent().map(PathBuf::from).unwrap_or_default(),
            true => path.clone(),
        };
        let window = [
            val("title", title_of(&folder)),
            val("app-id", APP),
            val("width", SIZE.0),
            val("height", SIZE.1),
            val("decorations", "overlay"),
            // As high as the bar of the browser
            val("bar-height", "48"),
            val("min-width", "560"),
            val("min-height", "300"),
        ];
        let mut browser = vec![
            val("path", folder.to_string_lossy()),
            val("class", "w-full h-full"),
            flag("multiple"),
            flag("editable"),
            flag("autofocus"),
            val("toolbar", APP),
            val("window", format!("w{n}")),
        ];
        if !self.options.contains_key("view") {
            browser.push(val("view", "grid"));
        }
        browser.extend(
            self.options
                .iter()
                .map(|(name, value)| val(name, value.as_str())),
        );
        self.page(|page| {
            page.put_with("app-window", &format!("w{n}"), &window, |page| {
                let class = "w-full h-full bg-surface rounded-concentric overflow-clip";
                let props = [val("class", class), val("events", "keydown")];
                page.put_with("view", &format!("body{n}"), &props, |page| {
                    page.put("file-browser", &format!("files{n}"), &browser);
                });
            });
            draw_menus(n, page);
            let props = [
                val("window", format!("w{n}")),
                val("title", "Go to"),
                flag("asks"),
            ];
            page.put("commands", &format!("go{n}"), &props);
            if path != folder {
                let kind = if is_archive(&path) { "open" } else { "reveal" };
                let path = [val("path", path.to_string_lossy())];
                page.message(kind, &format!("files{n}"), &path);
            }
        });
        self.windows.push((n, folder));
    }

    /// This goes on without windows, so that the next one is there at once.
    fn close(&mut self, n: u64) {
        self.windows.retain(|(w, _)| *w != n);
        self.page(|page| {
            page.remove("menu", &format!("bar{n}"));
            page.remove("commands", &format!("go{n}"));
            page.remove("app-window", &format!("w{n}"));
        });
    }

    fn close_all(&mut self) {
        let all: Vec<u64> = self.windows.iter().map(|(n, _)| *n).collect();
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
                        "no-app" => "There is no app that can open this file",
                        other => other,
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
                let handled = quits || self.event(kind.as_str(), &id, &props);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                return !quits;
            }
            _ => {}
        }
        true
    }

    fn notify(&self, text: &str) {
        let props = [
            val("app", "Files"),
            val("summary", text),
            val("timeout", "5000"),
        ];
        self.out
            .batch(|em| em.upsert("notification", "note", &props));
    }

    /// The command bar wants to know which folders there are for what someone has typed.
    fn suggest(&mut self, number: u64, text: &str) {
        let here = self.windows.iter().find(|(n, _)| *n == number);
        let here = here.map(|(_, path)| path.clone()).unwrap_or_default();
        let found = suggestions(&here, text);
        self.page(|page| {
            // Those that there were are gone with it.
            page.remove("commands", &format!("go{number}"));
            let props = [
                val("window", format!("w{number}")),
                val("title", "Go to"),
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
        let here = self.windows.iter().find(|(n, _)| *n == number);
        if let Some((_, path)) = here.cloned() {
            self.open(path);
        }
    }

    /// Someone chose something in the menu bar.
    fn do_item(&mut self, number: u64, name: &str, seat: &str) {
        let (message, more) = match name {
            "window" => return self.open_another(number),
            "close" => return self.close(number),
            "close-all" => return self.close_all(),
            "back" | "forward" | "up" => (name, None),
            "home" => ("navigate", Some(val("path", home().to_string_lossy()))),
            "computer" => ("navigate", Some(val("path", "/"))),
            _ => ("do", Some(val("name", name))),
        };
        let mut props: Vec<_> = more.into_iter().collect();
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| page.message(message, &format!("files{number}"), &props));
    }

    /// Returns whether it was handled.
    fn app_event(&mut self, kind: &str, props: &[Prop]) -> bool {
        match kind {
            // Whoever asked shows the window in front, if there is one.
            "activate" if !self.windows.is_empty() => return false,
            "activate" => self.open(home()),
            "action" if get(props, "name") == Some("new") => self.open(home()),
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
                let value = [val(name, value)];
                self.page(|page| {
                    for (n, _) in &self.windows {
                        page.patch("file-browser", &format!("files{n}"), &value);
                    }
                });
            }
            match get(props, "value").filter(|v| !v.is_empty()) {
                Some(value) => drop(self.options.insert(name.to_owned(), value.to_owned())),
                None => drop(self.options.remove(name)),
            }
            return true;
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
                let number = id[at..].split('-').next().unwrap_or_default();
                let Some(path) = rest.and_then(|i| self.found.get(i)) else {
                    return false;
                };
                let props = [val("path", path.to_string_lossy())];
                self.page(|page| page.message("navigate", &format!("files{number}"), &props));
            }
            ("w", "close") => self.close(number),
            ("w", "configure") => {
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    self.page(|page| page.patch("app-window", id, &size));
                }
            }
            ("w", "activate") => {
                let seat = get(props, "seat").unwrap_or_default();
                self.page(|page| page.focus(&format!("files{number}"), seat));
            }
            ("files", "navigate") => {
                let path = PathBuf::from(get(props, "path").unwrap_or_default());
                let title = get(props, "name").map_or_else(|| title_of(&path), str::to_owned);
                let title = [val("title", title)];
                self.page(|page| page.patch("app-window", &format!("w{number}"), &title));
                if let Some(window) = self.windows.iter_mut().find(|(n, _)| *n == number) {
                    window.1 = path;
                }
            }
            ("files", "options") => {
                for name in OPTIONS {
                    let new = get(props, name).unwrap_or_default();
                    let old = self.options.get(name).map_or("", String::as_str);
                    if new != old {
                        self.options.insert(name.to_owned(), new.to_owned());
                        let value = [val("value", new)];
                        self.page(|page| page.message("set", &format!("opt-{name}"), &value));
                    }
                }
            }
            ("files", "open") => {
                let path = val("paths", get(props, "path").unwrap_or_default());
                match self.opener.clone() {
                    Some(opener) => {
                        let seq = self.requests;
                        self.requests += 1;
                        self.out
                            .batch(|em| em.request("open", seq, &opener, &[path]));
                    }
                    None => self.notify("Nothing here opens files. Is byo-apps running?"),
                }
            }
            ("note", "close") => {
                self.out.batch(|em| em.destroy("notification", "note"));
            }
            ("body", "keydown") if has(props, "mod-ctrl") || has(props, "mod-meta") => {
                match get(props, "key").unwrap_or_default() {
                    "n" => self.open_another(number),
                    "w" if has(props, "mod-alt") => self.close_all(),
                    "w" => self.close(number),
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
    if paths.is_empty() {
        paths.push(home());
    }
    for path in paths {
        let path = match is_place(&path) {
            true => path,
            false => std::path::absolute(&path).unwrap_or(path),
        };
        explorer.open(path);
    }
    byo_kit::input::read(|commands| {
        for command in commands {
            if !explorer.update(command) {
                std::process::exit(0);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo_kit::out::test_out;

    #[test]
    fn windows() {
        let (out, take) = test_out();
        let mut explorer = Explorer::new(out);
        let send = |explorer: &mut Explorer, text: &str| {
            let goes_on = parse(text).unwrap().into_iter().all(|c| explorer.update(c));
            (take(), goes_on)
        };
        explorer.open("/usr/bin".into());
        let (out, _) = send(&mut explorer, "+opener apps:opener");
        assert!(out.contains("+app-window w1 title=bin"), "{out}");
        assert!(
            out.contains("+file-browser files1 path=\"/usr/bin\""),
            "{out}"
        );
        // What is saved comes a bit later.
        let (late, _) = send(&mut explorer, "!change 0 opt-icon-size value=96");
        assert!(late.contains("@file-browser files1 icon-size=96"), "{late}");
        let (out, _) = send(&mut explorer, "!navigate 0 files1 path=\"/\"");
        assert!(out.contains("@app-window w1 title=Computer"), "{out}");
        let (out, _) = send(&mut explorer, "!open 0 files1 path=\"/a b\"");
        assert!(out.contains("?open 0 apps:opener paths=\"/a b\""), "{out}");
        let (out, _) = send(&mut explorer, ".open 0 error=no-app");
        assert!(out.contains("+notification note"), "{out}");
        let (out, _) = send(&mut explorer, "!keydown 0 body1 key=n mod-ctrl");
        assert!(out.contains("+file-browser files2 path=\"/\""), "{out}");
        assert!(out.contains("+menu bar2 window=w2"), "{out}");
        let (out, _) = send(&mut explorer, "!activate 0 do2-copy seat=c:s");
        assert!(out.contains(".do files2 name=copy seat=c:s"), "{out}");
        let (out, _) = send(&mut explorer, "!activate 1 do2-up");
        assert!(out.contains(".up files2"), "{out}");
        let (out, _) = send(&mut explorer, "!query 0 go2 text=\"/us\"");
        assert!(
            out.contains("+command to2-0 label=usr detail=\"/usr\""),
            "{out}"
        );
        let (out, _) = send(&mut explorer, "!activate 9 to2-0");
        assert!(out.contains(".navigate files2 path=\"/usr\""), "{out}");
        let (out, _) = send(
            &mut explorer,
            "!options 0 files2 view=list sort=size descending=true info=false",
        );
        assert!(out.contains(".set opt-view value=list"), "{out}");
        assert!(!out.contains("opt-widths"), "{out}");
        let (out, _) = send(&mut explorer, "!keydown 5 body2 key=n mod-ctrl");
        assert!(
            out.contains("view=list") && !out.contains("view=grid"),
            "{out}"
        );
        send(&mut explorer, "!close 1 w3");
        // It goes on without windows, until it is told to end.
        send(&mut explorer, "!close 0 w1");
        let (out, _) = send(&mut explorer, "!activate 2 main");
        assert!(out.contains("!ack activate 2 handled=false"), "{out}");
        let (_, goes_on) = send(&mut explorer, "!keydown 1 body2 key=w mod-ctrl");
        assert!(goes_on && explorer.windows.is_empty());
        let (out, _) = send(&mut explorer, "!activate 3 main");
        assert!(out.contains("+app-window w4 title="), "{out}");
        let (out, _) = send(&mut explorer, "!open 1 main paths=\"/usr\n/etc\"");
        assert!(
            out.contains("w5 title=usr") && out.contains("w6 title=etc"),
            "{out}"
        );
        let (out, _) = send(&mut explorer, "!open 2 main paths=\"/x/a.zip\n/x/b.txt\"");
        assert!(out.contains(".open files7 path=\"/x/a.zip\""), "{out}");
        assert!(out.contains(".reveal files8 path=\"/x/b.txt\""), "{out}");
        // Another window with what is in an archive
        send(
            &mut explorer,
            "!navigate 1 files7 path=\"archive:/x/a.zip/docs\" name=docs",
        );
        let (out, _) = send(&mut explorer, "!keydown 6 body7 key=n mod-ctrl");
        assert!(out.contains("archive:/x/a.zip/docs"), "{out}");
        assert!(out.contains("+app-window w9 title=docs"), "{out}");
        assert!(!send(&mut explorer, "!quit 0 main").1);
    }
}
