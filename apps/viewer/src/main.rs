//! Shows pictures and documents.
//!
//! What is in files is read and drawn by the preview daemon, as `file-preview`. This is only about
//! where things are: the pages that can be seen, how large they are, and which file is next.

mod layout;

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use byo::{Command, Prop};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Part, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::types;
use layout::{Document, Zoom};

const APP: &str = "org.byo.Viewer";
const SIZE: (&str, &str) = ("900", "640");

const FILTERS: &str = "Pictures and documents:*.png *.jpg *.jpeg *.gif *.webp *.svg *.svgz *.bmp \
                       *.tif *.tiff *.ico *.avif *.heic *.jxl *.exr *.tga *.psd *.pdf;All:*";

const PDF: &str = "application/pdf";

/// The menu bar, as in Files: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
const MENUS: [(&str, &[Item]); 4] = [
    (
        "File",
        &[
            ("open", "Open…", "Ctrl+O"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    ("Edit", &[("copy", "Copy", "Ctrl+C")]),
    (
        "View",
        &[
            ("larger", "Zoom in", "Ctrl++"),
            ("smaller", "Zoom out", "Ctrl+-"),
            ("actual", "Actual size", "Ctrl+0"),
            ("fit", "Fit to the window", "Ctrl+9"),
            LINE,
            ("right", "Turn to the right", "Ctrl+R"),
            ("left", "Turn to the left", "Ctrl+Shift+R"),
            LINE,
            ("sidebar", "Sidebar", "Ctrl+B"),
            ("toolbar", "Customize toolbar…", ""),
            ("full", "Full screen", "Ctrl+Shift+F"),
        ],
    ),
    (
        "Go",
        &[
            ("previous", "Previous", "Alt+Left"),
            ("next", "Next", "Alt+Right"),
            ("first", "First", ""),
            ("last", "Last", ""),
        ],
    ),
];

/// Whether it is something that this app is for, by its name
fn is_viewable(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    types::by_name(&name).is_some_and(|kind| kind.starts_with("image/") || kind == PDF)
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// The pictures in the folder of one, as one sees them there, and which it is
fn siblings(path: &Path) -> (Vec<PathBuf>, usize) {
    let folder = path.parent().unwrap_or(Path::new("/"));
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut found: Vec<_> = entries.map(|e| e.path()).collect();
    found.retain(|p| p == path || (is_viewable(p) && !name_of(p).starts_with('.')));
    found.sort_by(|a, b| byo_kit::find::compare_names(&name_of(a), &name_of(b)));
    match found.iter().position(|p| p == path) {
        Some(at) => (found, at),
        None => (vec![path.to_owned()], 0),
    }
}

struct Window {
    files: Vec<PathBuf>,
    at: usize,
    /// Counts files that were shown, so that none has objects of another.
    round: u64,
    document: Document,
    zoom: Zoom,
    space: (f64, f64),
    scroll: (f64, f64),
    /// Whether to show the sidebar, if someone has said so
    sidebar: Option<bool>,
    /// The items of the sidebar that it wants
    range: (usize, usize),
    pages: Parts,
    /// The list in it
    list: Option<String>,
    items: Parts,
    /// Where someone grabbed the picture
    grabbed: Option<(f64, f64)>,
    is_full: bool,
}

impl Window {
    fn path(&self) -> &Path {
        &self.files[self.at]
    }

    fn scale(&self) -> f64 {
        self.document.scale(self.zoom, self.space)
    }

    /// The sidebar has pages, or files if there are no pages.
    fn has_pages(&self) -> bool {
        self.document.pages.len() > 1
    }

    fn count(&self) -> usize {
        match self.has_pages() {
            true => self.document.pages.len(),
            false => self.files.len(),
        }
    }

    fn has_sidebar(&self) -> bool {
        self.sidebar.unwrap_or(self.has_pages()) && self.count() > 1
    }

    /// The page in the middle
    fn page(&self) -> usize {
        let (pages, _) = self.document.place(self.scale());
        let middle = self.scroll.1 + self.space.1 / 2.0;
        let above = pages.iter().take_while(|p| p.y <= middle).count();
        above.saturating_sub(1)
    }

    /// Whether there is more of it than fits
    fn is_larger(&self) -> bool {
        let (_, size) = self.document.place(self.scale());
        size.0 > self.space.0 + 0.5 || size.1 > self.space.1 + 0.5
    }
}

struct Viewer {
    out: SharedOut,
    windows: BTreeMap<u64, Window>,
    next: u64,
    /// There is a dialog for choosing files.
    is_asking: bool,
    copied: Option<PathBuf>,
}

impl Viewer {
    fn new(out: SharedOut) -> Self {
        out.batch(|em| em.upsert("app", "main", &[val("app-id", APP)]));
        Self {
            out,
            windows: BTreeMap::new(),
            next: 0,
            is_asking: false,
            copied: None,
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn open(&mut self, paths: Vec<PathBuf>) {
        let (files, at) = match &paths[..] {
            [] => return,
            // One picture is there with all others next to it.
            [path] if types::by_name(&name_of(path)) != Some(PDF) => siblings(path),
            [_] => (paths, 0),
            _ => (paths, 0),
        };
        self.next += 1;
        let n = self.next;
        let window = [
            val("title", ""),
            val("app-id", APP),
            val("width", SIZE.0),
            val("height", SIZE.1),
            val("decorations", "overlay"),
            val("bar-height", "48"),
            val("min-width", "420"),
            val("min-height", "260"),
        ];
        self.page(|page| {
            page.put_with("app-window", &format!("w{n}"), &window, |page| {
                let class = "w-full h-full flex-col bg-surface rounded-concentric overflow-clip";
                let props = [val("class", class), val("events", "keydown")];
                page.put_with("view", &format!("body{n}"), &props, |page| {
                    let bar = [
                        val("name", APP),
                        val("window", format!("w{n}")),
                        val(
                            "class",
                            "w-full h-safe-top-or-12 px-safe-top-or-3 border-b border-line-faint",
                        ),
                    ];
                    page.put("toolbar", &format!("bar{n}"), &bar);
                    page.view(
                        &format!("rest{n}"),
                        "w-full flex-1 min-h-0 flex-row",
                        |page| {
                            page.view(&format!("side{n}"), "hidden", |_| ());
                            let class = "flex-1 min-w-0 h-full bg-control/30";
                            let stage = [
                                val("class", class),
                                val("direction", "both"),
                                val("events", "scroll,resize"),
                            ];
                            page.put_with("scroll-view", &format!("stage{n}"), &stage, |page| {
                                page.view(&format!("all{n}"), "w-full h-full", |_| ());
                            });
                        },
                    );
                });
            });
            draw_menus(n, page);
        });
        let window = Window {
            files,
            at,
            round: 0,
            document: Document::default(),
            zoom: Zoom::Fit,
            space: (0.0, 0.0),
            scroll: (0.0, 0.0),
            sidebar: None,
            range: (0, 0),
            pages: Parts::default(),
            list: None,
            items: Parts::default(),
            grabbed: None,
            is_full: false,
        };
        self.windows.insert(n, window);
        self.show(n, at);
    }

    /// Show another one of the files.
    fn show(&mut self, n: u64, at: usize) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        if at >= window.files.len() {
            return;
        }
        window.at = at;
        window.round += 1;
        window.document = Document::default();
        window.zoom = Zoom::Fit;
        window.scroll = (0.0, 0.0);
        let path = window.path().to_owned();
        self.page(|page| {
            let props = [
                val("title", name_of(&path)),
                val("path", path.to_string_lossy()),
            ];
            page.patch("app-window", &format!("w{n}"), &props);
            page.message(
                "scroll-to",
                &format!("stage{n}"),
                &[val("x", "0"), val("y", "0")],
            );
        });
        self.draw(n);
    }

    /// The preview daemon knows what is in the file.
    fn loaded(&mut self, n: u64, props: &[Prop]) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        let kind = get(props, "type").unwrap_or_default();
        let sizes = get(props, "sizes").unwrap_or_default().split(',');
        let pages = sizes.filter_map(|size| {
            let (width, height) = size.split_once('x')?;
            Some((width.parse().ok()?, height.parse().ok()?))
        });
        window.document = Document {
            pages: pages.collect(),
            is_paper: kind == PDF,
            is_drawing: kind.starts_with("image/svg"),
            turn: window.document.turn,
        };
        self.draw(n);
    }

    fn draw(&mut self, n: u64) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        let mut page = Page::new(());
        draw_bar(n, window, &mut page);
        draw_sidebar(n, window, &mut page);
        draw_stage(n, window, &mut page);
        page.send(&self.out);
    }

    /// Change how large it is, or turn it, with the middle where it was.
    fn change(&mut self, n: u64, change: impl FnOnce(&mut Window)) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        let (_, old) = window.document.place(window.scale());
        let is_turned = window.document.turn;
        change(window);
        let (_, new) = window.document.place(window.scale());
        let (space, scroll) = (window.space, window.scroll);
        // Turned pages are elsewhere.
        window.scroll = match is_turned == window.document.turn {
            true => (
                layout::keep_middle(scroll.0, space.0, old.0, new.0),
                layout::keep_middle(scroll.1, space.1, old.1, new.1),
            ),
            false => (0.0, 0.0),
        };
        let scroll = window.scroll;
        self.draw(n);
        self.scroll_to(n, scroll);
    }

    fn scroll_to(&self, n: u64, to: (f64, f64)) {
        let to = [val("x", to.0.to_string()), val("y", to.1.to_string())];
        self.page(|page| page.message("scroll-to", &format!("stage{n}"), &to));
    }

    fn scroll_by(&self, n: u64, by: (f64, f64)) {
        let by = [val("dx", by.0.to_string()), val("dy", by.1.to_string())];
        self.page(|page| page.message("scroll-by", &format!("stage{n}"), &by));
    }

    /// Go to a page, or a file if there is only one.
    fn go(&mut self, n: u64, to: usize) {
        let Some(window) = self.windows.get(&n) else {
            return;
        };
        if !window.has_pages() {
            if to != window.at {
                self.show(n, to);
            }
            return;
        }
        let (pages, _) = window.document.place(window.scale());
        if let Some(page) = pages.get(to) {
            self.scroll_to(n, (window.scroll.0, page.y - layout::GAP));
        }
    }

    /// Something from the menu, the toolbar or a key. Returns whether there is such a thing.
    fn act(&mut self, n: u64, name: &str, seat: &str) -> bool {
        let Some(window) = self.windows.get(&n) else {
            return false;
        };
        let scale = window.scale();
        let has_pages = window.has_pages();
        let here = if has_pages { window.page() } else { window.at };
        let zoom = |zoom: Zoom| move |window: &mut Window| window.zoom = zoom;
        match name {
            "larger" => self.change(n, zoom(Zoom::Times(layout::step(scale, true)))),
            "smaller" => self.change(n, zoom(Zoom::Times(layout::step(scale, false)))),
            "actual" => self.change(n, zoom(Zoom::Times(1.0))),
            "fit" => self.change(n, zoom(Zoom::Fit)),
            "right" => self.change(n, |w| w.document.turn = (w.document.turn + 90) % 360),
            "left" => self.change(n, |w| w.document.turn = (w.document.turn + 270) % 360),
            "previous" => self.go(n, here.saturating_sub(1)),
            "next" => self.go(n, here + 1),
            "first" => self.go(n, 0),
            "last" => self.go(n, window.count().saturating_sub(1)),
            "sidebar" => {
                let is_shown = window.has_sidebar();
                self.change(n, |w| w.sidebar = Some(!is_shown));
            }
            "full" => {
                let is_full = window.is_full;
                let message = if is_full {
                    "unfullscreen"
                } else {
                    "fullscreen"
                };
                self.page(|page| page.message(message, &format!("w{n}"), &[]));
            }
            "toolbar" => {
                let seat = [val("seat", seat)];
                self.page(|page| page.message("customize", &format!("bar{n}"), &seat));
            }
            "copy" => {
                let path = window.path().to_owned();
                self.copy(path, seat);
            }
            "open" => {
                let folder = window.path().parent().unwrap_or(Path::new("/"));
                let props = [
                    val("parent", format!("w{n}")),
                    val("mode", "open"),
                    flag("multiple"),
                    val("filters", FILTERS),
                    val("folder", folder.to_string_lossy()),
                ];
                self.is_asking = true;
                self.page(|page| page.put("file-dialog", &format!("ask{n}"), &props));
            }
            "close" => self.close(n),
            _ => return false,
        }
        true
    }

    fn copy(&mut self, path: PathBuf, seat: &str) {
        let kind = types::by_name(&name_of(&path)).unwrap_or("application/octet-stream");
        let props = [
            val("seat", seat),
            val("types", format!("{kind},text/uri-list")),
            val("name", name_of(&path)),
        ];
        self.copied = Some(path);
        self.out
            .batch(|em| em.upsert("clipboard", "copied", &props));
    }

    fn paste(&self, seq: u64, kinds: &str) {
        let path = self.copied.as_deref().unwrap_or(Path::new(""));
        let own = types::by_name(&name_of(path)).unwrap_or("application/octet-stream");
        let own = own.to_owned();
        let list = "text/uri-list".to_owned();
        let answer = match byo::mime::choose(&[&own, &list], kinds) {
            Some(kind) if kind == list => {
                vec![
                    val("type", list),
                    val("text", byo_kit::uri::of_paths(&[path])),
                ]
            }
            Some(_) => vec![val("type", own), val("path", path.to_string_lossy())],
            None => vec![val("error", "no-such-type")],
        };
        self.out.batch(|em| em.response("paste", seq, &answer));
    }

    fn close(&mut self, n: u64) {
        self.windows.remove(&n);
        self.page(|page| {
            page.remove("menu", &format!("menu{n}"));
            page.remove("app-window", &format!("w{n}"));
        });
    }

    /// Returns whether to go on.
    fn update(&mut self, command: Command) -> bool {
        match command {
            Command::Request {
                kind, seq, props, ..
            } if kind.as_str() == "paste" => {
                self.paste(seq, get(&props, "type").unwrap_or("*/*"));
            }
            Command::Request { kind, seq, .. } => {
                let error = [val("error", "unhandled")];
                self.out.batch(|em| em.response(kind.as_str(), seq, &error));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                let is_done = self.windows.is_empty() && !self.is_asking;
                return !is_done && !(kind.as_str() == "quit" && id == "main");
            }
            // Someone else has copied something.
            Command::Destroy { kind, .. } if kind == "clipboard" => self.copied = None,
            _ => {}
        }
        true
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        if id == "main" {
            let paths = get(props, "paths").unwrap_or_default().lines();
            match kind {
                "open" => self.open(paths.map(PathBuf::from).collect()),
                "activate" if self.windows.is_empty() => self.ask(),
                _ => return false,
            }
            return true;
        }
        let at = id.find(|c: char| c.is_ascii_digit()).unwrap_or(id.len());
        let (part, rest) = id.split_at(at);
        let (number_text, rest) = rest.split_once('-').unwrap_or((rest, ""));
        let n = number_text.parse().unwrap_or(0);
        match (part, kind) {
            ("do", "press" | "activate") => {
                // Those in the menu have another name.
                return self.act(n, rest.trim_end_matches("-m"), seat);
            }
            ("body", "keydown") => return self.key(n, props, seat),
            ("pic", "load") => self.loaded(n, props),
            ("w", "close") => self.close(n),
            ("w", "configure") => {
                if let Some(window) = self.windows.get_mut(&n) {
                    window.is_full = get(props, "mode") == Some("fullscreen");
                }
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    self.page(|page| page.patch("app-window", id, &size));
                }
            }
            ("w", "activate") => self.page(|page| page.focus(&format!("body{n}"), seat)),
            ("stage", "scroll") => {
                let Some(window) = self.windows.get_mut(&n) else {
                    return false;
                };
                let at = |name| number(props, name).unwrap_or(0.0);
                window.scroll = (at("scroll-x"), at("scroll-y"));
                if window.document.is_paper {
                    self.draw(n);
                }
                return false;
            }
            ("stage", "resize") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                let space = (side("width"), side("height"));
                if self.windows.get(&n).is_some_and(|w| w.space != space) {
                    self.change(n, |w| w.space = space);
                }
            }
            ("list", "range") => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                if let Some(window) = self.windows.get_mut(&n) {
                    window.range = (at("first"), at("last") + 1);
                }
                self.draw(n);
            }
            ("list", "select") => {
                let current = number(props, "current").unwrap_or(0.0) as usize;
                self.go(n, current);
                self.page(|page| page.focus(&format!("body{n}"), seat));
            }
            ("all", "pointerdown") => {
                let is_larger = self.windows.get(&n).is_some_and(Window::is_larger);
                let place = (number(props, "client-x"), number(props, "client-y"));
                if let (true, Some(x), Some(y), Some(0.0), Some(window)) = (
                    is_larger,
                    place.0,
                    place.1,
                    number(props, "button"),
                    self.windows.get_mut(&n),
                ) {
                    window.grabbed = Some((x, y));
                }
                self.page(|page| page.focus(&format!("body{n}"), seat));
            }
            ("all", "pointermove") => {
                let (Some(x), Some(y)) = (number(props, "client-x"), number(props, "client-y"))
                else {
                    return false;
                };
                let window = self.windows.get_mut(&n);
                let Some(grabbed) = window.and_then(|w| w.grabbed.as_mut()) else {
                    return false;
                };
                let old = std::mem::replace(grabbed, (x, y));
                self.scroll_by(n, (old.0 - x, old.1 - y));
            }
            ("all", "pointerup" | "pointercancel") => {
                if let Some(window) = self.windows.get_mut(&n) {
                    window.grabbed = None;
                }
            }
            ("all", "dblclick") => {
                let is_fit = |w: &Window| w.zoom == Zoom::Fit;
                let is_fit = self.windows.get(&n).is_some_and(is_fit);
                return self.act(n, if is_fit { "actual" } else { "fit" }, seat);
            }
            ("ask", "select" | "close") => {
                self.is_asking = false;
                self.page(|page| page.remove("file-dialog", id));
                if kind == "select" {
                    let paths = get(props, "paths").unwrap_or_default().lines();
                    self.open(paths.map(PathBuf::from).collect());
                }
            }
            _ => return false,
        }
        true
    }

    /// Without a file, ask for one.
    fn ask(&mut self) {
        self.is_asking = true;
        let props = [
            val("mode", "open"),
            flag("multiple"),
            val("filters", FILTERS),
        ];
        self.page(|page| page.put("file-dialog", "ask0", &props));
    }

    fn key(&mut self, n: u64, props: &[Prop], seat: &str) -> bool {
        let Some(window) = self.windows.get(&n) else {
            return false;
        };
        let mut items = MENUS.iter().flat_map(|(_, items)| items.iter());
        let found =
            items.find(|(_, _, keys)| !keys.is_empty() && byo_kit::keys::is_shortcut(keys, props));
        if let Some((name, ..)) = found {
            return self.act(n, name, seat);
        }
        if ["mod-ctrl", "mod-alt", "mod-meta"]
            .iter()
            .any(|m| has(props, m))
        {
            return false;
        }
        let space = window.space.1;
        let is_wider = window.document.place(window.scale()).1.0 > window.space.0 + 0.5;
        let is_paper = window.document.is_paper;
        let action = match get(props, "key").unwrap_or_default() {
            "ArrowLeft" if is_wider => return self.scrolled(n, (-60.0, 0.0)),
            "ArrowRight" if is_wider => return self.scrolled(n, (60.0, 0.0)),
            "ArrowUp" if is_paper || window.is_larger() => return self.scrolled(n, (0.0, -60.0)),
            "ArrowDown" if is_paper || window.is_larger() => return self.scrolled(n, (0.0, 60.0)),
            "PageUp" if is_paper => return self.scrolled(n, (0.0, 40.0 - space)),
            "PageDown" if is_paper => return self.scrolled(n, (0.0, space - 40.0)),
            " " if is_paper => {
                let by = if has(props, "mod-shift") {
                    40.0 - space
                } else {
                    space - 40.0
                };
                return self.scrolled(n, (0.0, by));
            }
            "ArrowLeft" | "ArrowUp" | "PageUp" | "Backspace" => "previous",
            "ArrowRight" | "ArrowDown" | "PageDown" | " " => "next",
            "Home" => "first",
            "End" => "last",
            "+" | "=" => "larger",
            "-" => "smaller",
            "0" | "1" => "actual",
            "9" | "f" => "fit",
            "r" => "right",
            "R" | "l" => "left",
            "F11" => "full",
            "Escape" if window.is_full => "full",
            _ => return false,
        };
        self.act(n, action, seat)
    }

    fn scrolled(&self, n: u64, by: (f64, f64)) -> bool {
        self.scroll_by(n, by);
        true
    }
}

fn draw_menus(n: u64, page: &mut Page) {
    let bar = [val("window", format!("w{n}"))];
    page.put_with("menu", &format!("menu{n}"), &bar, |page| {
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
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    page.put("menu-item", &format!("do{n}-{name}-m"), &props);
                }
            });
        }
    });
}

fn draw_bar(n: u64, window: &Window, page: &mut Page) {
    let button = |page: &mut Page, name: &str, icon: &str, label: &str, rest: &[Prop]| {
        let mut props = vec![val("icon", icon), val("label", label)];
        props.extend_from_slice(rest);
        page.put("button", &format!("do{n}-{name}"), &props);
    };
    let unless = |can: bool| if can { vec![] } else { vec![flag("disabled")] };
    let count = window.count();
    let is_known = !window.document.pages.is_empty();
    let at = if window.has_pages() {
        window.page()
    } else {
        window.at
    };
    page.patch_with("toolbar", &format!("bar{n}"), |page| {
        let group = |name: &str, label: &str, can: bool| {
            let mut props = unless(can);
            props.extend([val("name", name), val("label", label), flag("separators")]);
            props
        };
        page.put_with(
            "button-group",
            &format!("steps{n}"),
            &group("steps", "Go", count > 1),
            |page| {
                button(
                    page,
                    "previous",
                    "sf:chevron.left fd:go-previous",
                    "Previous",
                    &unless(at > 0),
                );
                let next = unless(at + 1 < count);
                button(page, "next", "sf:chevron.right fd:go-next", "Next", &next);
            },
        );
        let title = [
            val("name", "title"),
            val("label", "Title"),
            val("min-width", "100"),
            val("class", "flex-col items-start px-1"),
            flag("flexible"),
            flag("always"),
        ];
        page.put_with("toolbar-item", &format!("names{n}"), &title, |page| {
            let class = "text-sm font-semibold text-fg truncate";
            page.text(&format!("name{n}"), &name_of(window.path()), class);
            let kind = if window.has_pages() { "Page " } else { "" };
            let mut note = match count {
                0 | 1 => String::new(),
                _ => format!("{kind}{} of {count}", at + 1),
            };
            if let ([(width, height)], false) =
                (&window.document.pages[..], window.document.is_paper)
            {
                let line = if note.is_empty() { "" } else { "  ·  " };
                note += &format!("{line}{width} × {height}");
            }
            page.text(&format!("note{n}"), &note, "text-xs text-fg-muted truncate");
        });
        let percent = match is_known {
            true => format!("{:.0} %", window.scale() * 100.0),
            false => String::new(),
        };
        let zoom = [
            val("name", "percent"),
            val("label", "Percent"),
            val("sample", "100 %"),
            val("priority", "-1"),
        ];
        page.put_with("toolbar-item", &format!("percent{n}"), &zoom, |page| {
            let look = "text-xs text-fg-muted w-12 text-right shrink-0";
            page.text(&format!("zoom{n}"), &percent, look);
        });
        page.put_with(
            "button-group",
            &format!("sizes{n}"),
            &group("sizes", "Zoom", is_known),
            |page| {
                let can = unless(is_known);
                button(
                    page,
                    "smaller",
                    "sf:minus.magnifyingglass fd:zoom-out",
                    "Zoom out",
                    &can,
                );
                let fit = "sf:arrow.up.left.and.arrow.down.right fd:zoom-fit-best";
                let can_fit = unless(is_known && window.zoom != Zoom::Fit);
                button(page, "fit", fit, "Fit to the window", &can_fit);
                button(
                    page,
                    "larger",
                    "sf:plus.magnifyingglass fd:zoom-in",
                    "Zoom in",
                    &can,
                );
            },
        );
        let mut turn = vec![val("name", "turn")];
        turn.extend(unless(is_known));
        button(
            page,
            "right",
            "sf:rotate.right fd:object-rotate-right",
            "Turn to the right",
            &turn,
        );
        let mut side = vec![val("name", "sidebar")];
        side.extend(unless(count > 1));
        button(
            page,
            "sidebar",
            "sf:sidebar.right fd:sidebar-show-right",
            "Sidebar",
            &side,
        );
        // For those who want them
        let more = [
            (
                "left",
                "sf:rotate.left fd:object-rotate-left",
                "Turn to the left",
            ),
            (
                "actual",
                "sf:1.magnifyingglass fd:zoom-original",
                "Actual size",
            ),
            ("copy", "sf:doc.on.doc fd:edit-copy", "Copy"),
            ("open", "sf:folder fd:document-open", "Open…"),
            (
                "full",
                "sf:arrow.up.left.and.arrow.down.right fd:view-fullscreen",
                "Full screen",
            ),
        ];
        for (name, icon, label) in more {
            button(
                page,
                name,
                icon,
                label,
                &[val("name", name), flag("hidden")],
            );
        }
    });
}

fn draw_sidebar(n: u64, window: &mut Window, page: &mut Page) {
    let has_sidebar = window.has_sidebar();
    let class = match has_sidebar {
        true => "w-40 h-full shrink-0 flex-col border-r border-line-faint",
        false => "hidden",
    };
    page.patch("view", &format!("side{n}"), &[val("class", class)]);
    let (has_pages, count) = (window.has_pages(), window.count());
    let at = if has_pages { window.page() } else { window.at };
    // It is another list if there are other things in it.
    let id = match has_pages {
        true => format!("list{n}-pages{}", window.round),
        false => format!("list{n}-files"),
    };
    let id = has_sidebar.then_some(id);
    if window.list != id {
        if let Some(old) = window.list.take() {
            page.remove("list-view", &old);
        }
        window.items.clear();
        window.range = (0, 0);
    }
    let Some(id) = id else {
        return;
    };
    let mut props = vec![
        val("count", count.to_string()),
        val("selected", at.to_string()),
    ];
    match window.list.is_some() {
        true => page.patch("list-view", &id, &props),
        false => {
            props.push(val("item-height", "136"));
            props.push(val("class", "w-full flex-1 min-h-0"));
            page.patch_with("view", &format!("side{n}"), |page| {
                page.put("list-view", &id, &props);
            });
        }
    }
    window.list = Some(id.clone());
    let items = (window.range.0..window.range.1.min(count)).map(|i| {
        let name = match has_pages {
            true => format!("item{n}-{}-{i}", window.round),
            false => format!("item{n}-{i}"),
        };
        Part::new("list-item", name, |id, page| {
            let class = "w-full h-full flex flex-col items-center justify-center gap-1 p-2";
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| {
                let (path, label) = match has_pages {
                    true => (window.path(), (i + 1).to_string()),
                    false => (&*window.files[i], name_of(&window.files[i])),
                };
                let path = val("path", path.to_string_lossy());
                let picture = format!("{id}-pic");
                match has_pages {
                    true => {
                        let props = [
                            path,
                            val("page", (i + 1).to_string()),
                            val("detail", "200"),
                            val("turn", window.document.turn.to_string()),
                            val("class", "w-full flex-1 min-h-0"),
                        ];
                        page.put("file-preview", &picture, &props);
                    }
                    false => page.put("thumbnail", &picture, &[path, val("size", "88")]),
                }
                page.text(
                    &format!("{id}-t"),
                    &label,
                    "text-xs text-fg truncate max-w-full",
                );
            });
        })
    });
    let items = items.collect();
    window.items.update_in("list-view", &id, items, page);
}

fn draw_stage(n: u64, window: &mut Window, page: &mut Page) {
    let round = window.round;
    let path = window.path().to_string_lossy().into_owned();
    let picture = |page: &mut Page, index: usize, more: &[Prop]| {
        let mut props = vec![val("path", &*path), val("class", "w-full h-full")];
        props.extend((index == 0).then(|| val("events", "load")));
        props.extend_from_slice(more);
        page.put("file-preview", &format!("pic{n}-{round}-{index}"), &props);
    };
    let all = format!("all{n}");
    if window.document.pages.is_empty() {
        // Nobody knows yet how large it is, or it isn't something with a size.
        let props = [val("class", "w-full h-full")];
        page.patch("view", &all, &props);
        let whole = Part::new("view", format!("page{n}-{round}-0"), |id, page| {
            page.view(id, "w-full h-full p-4", |page| picture(page, 0, &[]));
        });
        window.pages.update(&all, vec![whole], page);
        return;
    }
    let scale = window.scale();
    let (pages, size) = window.document.place(scale);
    let (width, height) = (size.0.max(window.space.0), size.1.max(window.space.1));
    let can_move = window.is_larger();
    let props = [
        val("class", "relative shrink-0"),
        val("width", width.to_string()),
        val("height", height.to_string()),
        val("cursor", if can_move { "grab" } else { "default" }),
        val("events", "pointerdown,pointermove,pointerup,dblclick"),
    ];
    page.put("view", &all, &props);
    // A bit more than what can be seen, so that it is there in time
    let (top, bottom) = (
        window.scroll.1 - window.space.1,
        window.scroll.1 + 2.0 * window.space.1,
    );
    let down = ((window.space.1 - size.1) / 2.0).max(0.0);
    let turn = window.document.turn;
    let is_paper = window.document.is_paper;
    let shown = pages
        .iter()
        .filter(|p| p.index == 0 || (p.y < bottom && p.y + p.height > top));
    let shown = shown.map(|place| {
        Part::new(
            "view",
            format!("page{n}-{round}-{}", place.index),
            |id, page| {
                let props = [
                    val(
                        "class",
                        if is_paper {
                            "absolute bg-white shadow-md"
                        } else {
                            "absolute"
                        },
                    ),
                    val("left", ((width - place.width) / 2.0).round().to_string()),
                    val("top", (place.y + down).round().to_string()),
                    val("width", place.width.to_string()),
                    val("height", place.height.to_string()),
                ];
                page.put_with("view", id, &props, |page| {
                    let more = [
                        val("page", (place.index + 1).to_string()),
                        val("turn", turn.to_string()),
                        val("detail", layout::detail(place, 6400).to_string()),
                    ];
                    picture(page, place.index, &more);
                });
            },
        )
    });
    window.pages.update(&all, shown.collect(), page);
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let mut viewer = Viewer::new(SharedOut::new(io::stdout()));
    let paths = std::env::args_os().skip(1).map(PathBuf::from);
    let paths = paths.map(|p| std::path::absolute(&p).unwrap_or(p));
    let paths: Vec<PathBuf> = paths.collect();
    match paths.is_empty() {
        true => viewer.ask(),
        false => viewer.open(paths),
    }
    byo_kit::input::read(|commands| {
        for command in commands {
            if !viewer.update(command) {
                std::process::exit(0);
            }
        }
    });
}

#[cfg(test)]
mod tests;
