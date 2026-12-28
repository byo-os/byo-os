//! Shows pictures and documents.
//!
//! What is in files is read and drawn by the preview daemon, as `file-preview`. This is only about
//! where things are: the pages that can be seen, how large they are, and which file is next.

//! Marks are drawn and saved by the pickers daemon, page by page, with an `annotation-view` in the place of each
//! `file-preview`. What was drawn on all of them, and undoing it, is in `marks.rs`.

mod dialogs;
mod layout;
mod marks;
mod settings;
mod tools;

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};

use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::types;
use dialogs::{After, Dialog, Question};
use layout::{Document, Look, Spot, Zoom};
use marks::Marks;
use tools::{Can, Pen};

const APP: &str = "org.byo.Viewer";
const SIZE: (&str, &str) = ("900", "640");

const FILTERS: &str = "Images and documents:*.png *.jpg *.jpeg *.gif *.webp *.svg *.svgz *.bmp \
                       *.tif *.tiff *.ico *.avif *.heic *.jxl *.exr *.tga *.psd *.pdf;All files:*";

const PDF: &str = "application/pdf";

/// Pictures that can be written, by how their names end, and what the pickers daemon calls that
const WRITABLE: [(&str, &str); 4] = [
    ("png", "png"),
    ("jpg", "jpeg"),
    ("jpeg", "jpeg"),
    ("webp", "webp"),
];

/// The menu bar, as in Files: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
const MENUS: [(&str, &[Item]); 5] = [
    (
        "File",
        &[
            ("open", "Open…", "Ctrl+O"),
            LINE,
            ("save", "Save", "Ctrl+S"),
            ("save-copy", "Save a Copy…", "Ctrl+Shift+S"),
            LINE,
            ("print", "Print…", "Ctrl+P"),
            ("share", "Share…", ""),
            LINE,
            ("settings", "Settings…", "Ctrl+,"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("undo", "Undo", "Ctrl+Z"),
            ("redo", "Redo", "Ctrl+Shift+Z"),
            LINE,
            ("copy", "Copy", "Ctrl+C"),
            ("delete", "Delete Annotation", "Delete"),
        ],
    ),
    (
        "View",
        &[
            ("larger", "Zoom In", "Ctrl++"),
            ("smaller", "Zoom Out", "Ctrl+-"),
            ("actual", "Actual Size", "Ctrl+0"),
            ("fit", "Zoom to Fit", "Ctrl+9"),
            LINE,
            ("right", "Rotate Right", "Ctrl+R"),
            ("left", "Rotate Left", "Ctrl+Shift+R"),
            LINE,
            ("sidebar", "Sidebar", "Ctrl+B"),
            ("checks", "Transparency Grid", ""),
            ("toolbar", "Customize Toolbar…", ""),
            ("full", "Full Screen", "Ctrl+Shift+F"),
        ],
    ),
    (
        "Tools",
        &[
            ("markup", "Markup", "Ctrl+Shift+A"),
            ("fill", "Filled Shapes", ""),
            ("sign", "New Signature…", ""),
            LINE,
            ("crop", "Crop…", "Ctrl+K"),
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

/// How long it takes to get to another size, in microseconds, and with each step of a wheel
const GLIDE: f64 = 220_000.0;
const WHEEL: f64 = 110_000.0;

/// Whether it is something that this app is for, by its name
fn is_viewable(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    types::by_name(&name).is_some_and(|kind| kind.starts_with("image/") || kind == PDF)
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// What a picture can be written as in its place
fn format_of(path: &Path) -> Option<&'static str> {
    let ending = path.extension()?.to_str()?.to_ascii_lowercase();
    let found = WRITABLE.iter().find(|(e, _)| *e == ending);
    found.map(|(_, format)| *format)
}

fn is_same_file(a: &Path, b: &Path) -> bool {
    a == b || std::fs::canonicalize(a).is_ok_and(|a| std::fs::canonicalize(b).is_ok_and(|b| a == b))
}

/// Have what is in one file in another as well. That keeps its permissions, and links to it stay links. Nothing is
/// lost if it goes wrong.
fn write_over(from: &Path, to: &Path) -> io::Result<()> {
    let data = std::fs::read(from)?;
    let to = std::fs::canonicalize(to).unwrap_or_else(|_| to.to_owned());
    let new = to.with_file_name(format!(".{}.{}.new", name_of(&to), std::process::id()));
    let write = || {
        std::fs::write(&new, data)?;
        if let Ok(old) = std::fs::metadata(&to) {
            std::fs::set_permissions(&new, old.permissions())?;
        }
        std::fs::rename(&new, &to)
    };
    let written = write();
    if written.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    written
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

/// What a window has that was opened with one file, and which it is. A picture is there with all others next to it.
fn files_with(path: PathBuf) -> (Vec<PathBuf>, usize) {
    match types::by_name(&name_of(&path)) == Some(PDF) {
        true => (vec![path], 0),
        false => siblings(&path),
    }
}

/// Fingers, or a double click, change how large it is. Until that is over, what is there is only
/// scaled, which is smooth, and nothing is laid out or drawn again.
struct Zooming {
    /// What stays where the fingers are
    spot: Spot,
    at: (f64, f64),
    /// What it is laid out as
    was: Look,
    now: f64,
    /// Someone still does something.
    is_held: bool,
    /// Where it goes by itself
    goal: Option<Goal>,
}

struct Goal {
    from: f64,
    to: f64,
    length: f64,
    /// When the first frame was, on the clock of the compositor
    began: Option<f64>,
    /// When the last one was
    seen: Option<f64>,
}

impl Goal {
    /// How large it is at some time, and whether it is there
    fn at(&mut self, time: f64) -> (f64, bool) {
        let began = *self.began.get_or_insert(time);
        self.seen = Some(time);
        let part = ((time - began) / self.length).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - part).powi(3);
        (self.from * (self.to / self.from).powf(eased), part >= 1.0)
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
    /// Whether to show the sidebar, if someone has said so. Documents have one without that if
    /// `lists_pages`.
    sidebar: Option<bool>,
    lists_pages: bool,
    /// Whether there are squares behind pictures that one can see through
    checks: bool,
    /// The items of the sidebar that it wants
    range: (usize, usize),
    pages: Parts,
    /// The list in it
    list: Option<String>,
    items: Parts,
    /// Where someone grabbed the picture
    grabbed: Option<(f64, f64)>,
    zooming: Option<Zooming>,
    /// Our word counts about where it is scrolled to, until the next frame.
    is_pinned: bool,
    is_full: bool,
    /// It is something that one can draw on.
    can_mark: bool,
    /// Someone draws on it.
    is_marking: bool,
    marks: Marks,
    pen: Pen,
    /// The page with a mark that is selected
    selected: Option<u32>,
    /// The marks are being written.
    is_saving: bool,
    tools: Parts,
    dialog: Option<Dialog>,
    /// How often we have changed files
    versions: HashMap<PathBuf, u64>,
}

impl Window {
    /// Whether the views of pages are those for marks
    fn has_marks(&self) -> bool {
        self.is_marking || !self.marks.is_empty()
    }

    /// For the views of a file that was changed
    fn version(&self, path: &Path) -> Option<Prop> {
        let version = self.versions.get(path)?;
        Some(val("modified", version.to_string()))
    }

    fn is_picture(&self) -> bool {
        self.can_mark && !self.document.is_paper
    }

    fn can(&self) -> Can {
        let is_free = self.is_marking && !self.is_saving;
        let (undo, redo) = self.marks.can();
        Can {
            draw: is_free,
            undo: undo && !self.is_saving,
            redo: redo && !self.is_saving,
            delete: is_free && self.selected.is_some(),
        }
    }

    fn path(&self) -> &Path {
        &self.files[self.at]
    }

    fn scale(&self) -> f64 {
        self.document.scale(self.zoom, self.space)
    }

    /// How it would be laid out if someone stopped changing its size now
    fn look(&self) -> Look {
        match &self.zooming {
            Some(z) => Look {
                scale: z.now,
                scroll: self.document.bring(z.spot, z.now, self.space, z.at),
            },
            None => Look {
                scale: self.scale(),
                scroll: self.scroll,
            },
        }
    }

    /// What makes it look like that until then
    fn transform(&self) -> Option<[Prop; 3]> {
        let z = self.zooming.as_ref()?;
        let page = z.spot.page;
        let [times, x, y] = self.document.pretend(page, z.was, self.look(), self.space);
        Some([
            val("scale", format!("{times:.5}")),
            val("translate-x", format!("{x:.2}")),
            val("translate-y", format!("{y:.2}")),
        ])
    }

    fn percent(&self) -> String {
        match self.document.pages.is_empty() {
            true => String::new(),
            false => format!("{:.0}%", self.look().scale * 100.0),
        }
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
        self.sidebar.unwrap_or(self.has_pages() && self.lists_pages) && self.count() > 1
    }

    /// The page in the middle
    fn page(&self) -> usize {
        let (pages, _) = self.document.place(self.scale());
        let middle = self.scroll.1 + (self.document.top + self.space.1) / 2.0;
        let above = pages.iter().take_while(|p| p.y <= middle).count();
        above.saturating_sub(1)
    }

    /// Whether there is more of it than fits
    fn is_larger(&self) -> bool {
        let (_, size) = self.document.place(self.scale());
        size.0 > self.space.0 + 0.5 || size.1 > self.space.1 + 0.5
    }
}

/// What happens to a file with marks once it is written
enum Then {
    /// It is in the place of the old one, or a copy.
    Go(After),
    Print,
    /// For this seat
    Share(String),
    Crop,
}

/// Someone writes the marks into a file.
struct Saving {
    n: u64,
    round: u64,
    then: Then,
}

struct Viewer {
    out: SharedOut,
    windows: BTreeMap<u64, Window>,
    next: u64,
    /// There is a dialog for choosing files.
    is_asking: bool,
    copied: Option<PathBuf>,
    /// The windows that wait for the next frame, by the number of the request
    frames: BTreeMap<u64, u64>,
    requests: u64,
    /// By the number of the request
    saving: BTreeMap<u64, Saving>,
    has_motion: bool,
    /// The main screen is a phone, where a dialog has to be in front of a window.
    is_phone: bool,
    /// On a phone, there is a window without a file behind the dialog for choosing one.
    has_start: bool,
    /// Everything should end, but there may still be questions.
    is_quitting: bool,
    settings: Settings,
}

impl Viewer {
    fn new(out: SharedOut) -> Self {
        out.batch(|em| {
            em.observe("appearance")?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(settings::DOMAIN, APP, "Viewer", &settings::CARDS);
        settings.start(&out);
        Self {
            out,
            windows: BTreeMap::new(),
            next: 0,
            is_asking: false,
            copied: None,
            frames: BTreeMap::new(),
            requests: 0,
            saving: BTreeMap::new(),
            has_motion: true,
            is_phone: false,
            has_start: false,
            is_quitting: false,
            settings,
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn open(&mut self, paths: Vec<PathBuf>) {
        let (files, at) = match <[PathBuf; 1]>::try_from(paths) {
            Ok([path]) => files_with(path),
            Err(paths) if paths.is_empty() => return,
            Err(paths) => (paths, 0),
        };
        self.next += 1;
        self.open_as(self.next, files, at);
    }

    /// Open a window with this number.
    fn open_as(&mut self, n: u64, files: Vec<PathBuf>, at: usize) {
        let window = [
            val("title", ""),
            val("app-id", APP),
            val("width", SIZE.0),
            val("height", SIZE.1),
            val("decorations", "overlay"),
            val("bar-height", "toolbar-md"),
            val("min-width", "420"),
            val("min-height", "260"),
        ];
        self.page(|page| {
            page.put_with("app-window", &format!("w{n}"), &window, |page| {
                let class =
                    "relative w-full h-full flex-col skin-window-content rounded-concentric overflow-clip";
                let props = [
                    val("class", class),
                    val("events", "keydown"),
                    // Pictures would stick out at the round corners.
                    val("clip-corners", "true"),
                ];
                page.put_with("view", &format!("body{n}"), &props, |page| {
                    page.view(&format!("rest{n}"), "w-full h-full flex-row", |page| {
                        page.view(&format!("side{n}"), "hidden", |_| ());
                        // Fingers are somewhere in this, which stays where it is.
                        let hold = [
                            val("class", "flex-1 min-w-0 h-full"),
                            val("events", "pinch"),
                        ];
                        page.put_with("view", &format!("hold{n}"), &hold, |page| {
                            let stage = [
                                val("class", "w-full h-full skin-canvas"),
                                val("direction", "both"),
                                val("events", "scroll,resize"),
                                // Its bars begin below the toolbar.
                                flag("covered"),
                            ];
                            page.put_with("scroll-view", &format!("stage{n}"), &stage, |page| {
                                page.view(&format!("all{n}"), "w-full h-full", |_| ());
                            });
                        });
                    });
                    // Bubbles only mirror what comes before them.
                    let top = [
                        val("class", "absolute left-0 top-0 w-full flex-col"),
                        val("events", "resize"),
                    ];
                    page.put_with("view", &format!("top{n}"), &top, |page| {
                        // Below both bars, so that one can read them on anything. It goes on a bit after them.
                        let shade = "absolute left-0 top-0 w-full h-[150%] pointer-events-none \
                                     skin-toolbar-shade";
                        page.view(&format!("shade{n}"), shade, |_| ());
                        let bar = [
                            val("name", APP),
                            val("window", format!("w{n}")),
                            val("class", "w-full h-safe-top-or-toolbar-md px-safe-top-or-toolbar shrink-0"),
                            flag("solid"),
                        ];
                        page.put("toolbar", &format!("bar{n}"), &bar);
                        page.view(&format!("tools{n}"), "hidden", |_| ());
                    });
                });
            });
            draw_menus(n, self.settings.is("checks"), page);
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
            lists_pages: self.settings.is("pages"),
            checks: self.settings.is("checks"),
            range: (0, 0),
            pages: Parts::default(),
            list: None,
            items: Parts::default(),
            grabbed: None,
            zooming: None,
            is_pinned: false,
            is_full: false,
            can_mark: false,
            is_marking: false,
            marks: Marks::default(),
            pen: Pen::default(),
            selected: None,
            is_saving: false,
            tools: Parts::default(),
            dialog: None,
            versions: HashMap::new(),
        };
        self.windows.insert(n, window);
        self.show(n, at);
        self.close_start();
    }

    // -- Without a file on a phone ----------------------------------------------------------

    /// There is no desktop that a dialog could be on, so there is a window for it.
    fn open_start(&mut self) {
        if std::mem::replace(&mut self.has_start, true) {
            return;
        }
        let window = [
            val("title", "Viewer"),
            val("app-id", APP),
            val("width", SIZE.0),
            val("height", SIZE.1),
            val("decorations", "overlay"),
        ];
        self.page(|page| {
            page.put_with("app-window", "start", &window, |page| {
                let class = "w-full h-full flex-col items-center justify-center gap-4 p-6 pt-safe-offset-6 \
                             pb-safe-offset-6 skin-window-content rounded-concentric overflow-clip";
                page.view("start-body", class, |page| {
                    let icon = [val("name", "fd:image-x-generic sf:photo"), val("size", "72")];
                    page.put("icon", "start-icon", &icon);
                    let class = "text-sm text-fg-muted text-center";
                    page.text("start-text", "Open pictures or documents to view them", class);
                    let open = [val("label", "Open…"), val("variant", "primary")];
                    page.put("button", "start-open", &open);
                });
            });
        });
    }

    fn close_start(&mut self) {
        if std::mem::take(&mut self.has_start) {
            self.page(|page| page.remove("app-window", "start"));
        }
    }

    fn start_event(&mut self, id: &str, kind: &str, props: &[Prop]) -> bool {
        match (id, kind) {
            ("start-open", "press") => self.ask(),
            ("start", "close") => {
                if std::mem::take(&mut self.is_asking) {
                    self.page(|page| page.remove("file-dialog", "ask0"));
                }
                self.close_start();
            }
            ("start", "configure") => {
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    self.page(|page| page.patch("app-window", "start", &size));
                }
            }
            _ => return false,
        }
        true
    }

    fn set_phone(&mut self, is_phone: bool) {
        let was_phone = std::mem::replace(&mut self.is_phone, is_phone);
        if is_phone && !was_phone && self.is_asking && self.windows.is_empty() {
            self.page(|page| page.remove("file-dialog", "ask0"));
            self.ask();
        }
    }

    /// Show another one of the files. What was drawn on the last one is gone.
    fn show(&mut self, n: u64, at: usize) {
        if self.windows.get(&n).is_none_or(|w| at >= w.files.len()) {
            return;
        }
        self.forget_marks(n);
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        window.at = at;
        window.can_mark = false;
        window.is_marking = false;
        window.round += 1;
        window.document = Document {
            top: window.document.top,
            ..Default::default()
        };
        window.zoom = match self.settings.get("zoom") {
            "actual" => Zoom::Times(1.0),
            _ => Zoom::Fit,
        };
        window.zooming = None;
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
            top: window.document.top,
        };
        window.can_mark = !window.document.pages.is_empty()
            && (window.document.is_paper || kind.starts_with("image/"));
        self.draw(n);
    }

    fn draw(&mut self, n: u64) {
        self.draw_with(n, |_| ());
    }

    /// Together with something else
    fn draw_with(&mut self, n: u64, more: impl FnOnce(&mut Page)) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        let mut page = Page::new(());
        draw_bar(n, window, &mut page);
        draw_tools(n, window, &mut page);
        draw_sidebar(n, window, &mut page);
        draw_stage(n, window, &mut page);
        more(&mut page);
        page.send(&self.out);
    }

    /// Change how large it is, or turn it, with the middle where it was.
    fn change(&mut self, n: u64, change: impl FnOnce(&mut Window)) {
        self.settle(n);
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        let (_, old) = window.document.place(window.scale());
        let (is_turned, old_top) = (window.document.turn, window.document.top);
        change(window);
        let (_, new) = window.document.place(window.scale());
        let (space, scroll) = (window.space, window.scroll);
        // What is below the bars doesn't get larger.
        let (free, new_top) = (window.document.free(space), window.document.top);
        // Turned pages are elsewhere.
        window.scroll = match is_turned == window.document.turn {
            true => (
                layout::keep_middle(scroll.0, space.0, old.0, new.0),
                layout::keep_middle(scroll.1, free, old.1 - old_top, new.1 - new_top),
            ),
            false => (0.0, 0.0),
        };
        let scroll = window.scroll;
        self.draw(n);
        self.scroll_to(n, scroll);
    }

    fn ask_frame(&mut self, n: u64) {
        if self.frames.values().any(|w| *w == n) {
            return;
        }
        self.requests += 1;
        self.frames.insert(self.requests, n);
        let (seq, none) = (self.requests, [] as [Prop; 0]);
        self.out
            .batch(|em| em.request("frame", seq, &format!("hold{n}"), &none));
    }

    /// Start to change its size around a point of the window. Returns whether that is possible.
    fn hold(&mut self, n: u64, at: (f64, f64)) -> bool {
        self.settle(n);
        let Some(window) = self.windows.get_mut(&n) else {
            return false;
        };
        let was = window.look();
        let Some(spot) = window.document.spot(was, window.space, at) else {
            return false;
        };
        window.grabbed = None;
        window.zooming = Some(Zooming {
            spot,
            at,
            was,
            now: was.scale,
            is_held: false,
            goal: None,
        });
        true
    }

    /// Go to another size from where it is now, around the same point.
    fn glide(&mut self, n: u64, to: f64, length: f64) {
        let has_motion = self.has_motion;
        let zooming = self.windows.get_mut(&n).and_then(|w| w.zooming.as_mut());
        let Some(zooming) = zooming else {
            return;
        };
        if has_motion {
            zooming.goal = Some(Goal {
                from: zooming.now,
                to,
                length,
                // A wheel goes on before the last step is done, and that shouldn't stop it.
                began: zooming.goal.as_ref().and_then(|g| g.seen),
                seen: None,
            });
            return self.ask_frame(n);
        }
        zooming.now = to;
        match zooming.is_held {
            true => self.pretend(n),
            false => self.settle(n),
        }
    }

    fn pinch(&mut self, n: u64, props: &[Prop]) -> bool {
        let at = |name| number(props, name).unwrap_or(0.0);
        let point = (at("x"), at("y"));
        let is_wheel = get(props, "source") == Some("wheel");
        match get(props, "phase").unwrap_or_default() {
            "start" => {
                let is_there = self.hold(n, point);
                if let Some(zooming) = self.windows.get_mut(&n).and_then(|w| w.zooming.as_mut()) {
                    zooming.is_held = true;
                }
                return is_there;
            }
            "double-tap" => return self.toggle(n, point),
            _ => {}
        }
        let Some(window) = self.windows.get_mut(&n) else {
            return false;
        };
        let (document, space) = (&window.document, window.space);
        let Some(zooming) = window.zooming.as_mut().filter(|z| z.is_held) else {
            return false;
        };
        let limits = document.limits(zooming.was.scale, space);
        if get(props, "phase") == Some("move") {
            let wanted = zooming.was.scale * number(props, "scale").unwrap_or(1.0).max(0.001);
            zooming.at = point;
            if is_wheel {
                self.glide(n, wanted.clamp(limits.0, limits.1), WHEEL);
                return true;
            }
            zooming.now = layout::stretch(wanted, limits);
            self.pretend(n);
            return true;
        }
        zooming.is_held = false;
        let end = zooming.now.clamp(limits.0, limits.1);
        if zooming.goal.is_some() {
            // The wheel is still on its way.
        } else if end != zooming.now {
            self.glide(n, end, GLIDE);
        } else {
            self.settle(n);
        }
        true
    }

    /// All of it, or something in it
    fn toggle(&mut self, n: u64, at: (f64, f64)) -> bool {
        if !self.hold(n, at) {
            return false;
        }
        if let Some(window) = self.windows.get(&n) {
            let to = window.document.other(window.scale(), window.space);
            self.glide(n, to, GLIDE);
        }
        true
    }

    /// Show it in another size, without laying it out.
    fn pretend(&mut self, n: u64) {
        let Some(window) = self.windows.get(&n) else {
            return;
        };
        if window.document.is_paper {
            // Pages that couldn't be seen before may be needed.
            return self.draw(n);
        }
        let mut page = Page::new(());
        if let Some(props) = window.transform() {
            page.patch("view", &format!("all{n}"), &props);
        }
        let percent = [val("content", window.percent())];
        page.patch("text", &format!("zoom{n}"), &percent);
        page.send(&self.out);
    }

    /// Lay it out in the size that it has now. How far it is scrolled has to change in the same frame,
    /// so it is a prop of the scroll view for a moment, and not a message to it.
    fn settle(&mut self, n: u64) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        if window.zooming.is_none() {
            return;
        }
        let look = window.look();
        window.zooming = None;
        let fit = window.document.scale(Zoom::Fit, window.space);
        window.zoom = match (look.scale / fit - 1.0).abs() < 0.002 {
            true => Zoom::Fit,
            false => Zoom::Times(look.scale),
        };
        window.scroll = look.scroll;
        window.is_pinned = true;
        let to = [
            val("scroll-x", look.scroll.0.to_string()),
            val("scroll-y", look.scroll.1.to_string()),
        ];
        self.draw_with(n, |page| {
            page.patch("scroll-view", &format!("stage{n}"), &to);
        });
        self.ask_frame(n);
    }

    /// The next frame of a window is about to be drawn.
    fn frame(&mut self, seq: u64, time: Option<f64>) {
        let Some(n) = self.frames.remove(&seq) else {
            return;
        };
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        if std::mem::take(&mut window.is_pinned) {
            let scroll = window.scroll;
            self.page(|page| {
                let props = [Prop::remove("scroll-x"), Prop::remove("scroll-y")];
                page.patch("scroll-view", &format!("stage{n}"), &props);
            });
            // The bars at the edges only know of it this way.
            self.scroll_to(n, scroll);
        }
        let zooming = self.windows.get_mut(&n).and_then(|w| w.zooming.as_mut());
        let Some(zooming) = zooming else {
            return;
        };
        let Some(goal) = &mut zooming.goal else {
            return;
        };
        // Without a time, nobody can see it.
        let (now, is_there) = time.map_or((goal.to, true), |t| goal.at(t));
        zooming.now = now;
        if is_there {
            zooming.goal = None;
        }
        match is_there && !zooming.is_held {
            true => self.settle(n),
            false => self.pretend(n),
        }
        if !is_there {
            self.ask_frame(n);
        }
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
            if to != window.at && to < window.files.len() {
                self.leave(n, After::Show(to));
            }
            return;
        }
        let (pages, _) = window.document.place(window.scale());
        if let Some(page) = pages.get(to) {
            self.scroll_to(
                n,
                (window.scroll.0, page.y - layout::GAP - window.document.top),
            );
        }
    }

    /// Something from the menu, the toolbar or a key. Returns whether there is such a thing.
    /// Something is set to another value. What is open already only gets it if it was opened before
    /// anyone could say it.
    fn set(&mut self, key: &str, is_first: bool) {
        let all: Vec<u64> = self.windows.keys().copied().collect();
        let lists_pages = self.settings.is("pages");
        let checks = self.settings.is("checks");
        let is_actual = self.settings.get("zoom") == "actual";
        for n in all {
            match key {
                "pages" => self.change(n, |w| w.lists_pages = lists_pages),
                "checks" => {
                    self.change(n, |w| w.checks = checks);
                    let props = [val("checked", checks.to_string())];
                    self.page(|page| page.patch("menu-item", &format!("do{n}-checks-m"), &props));
                }
                "zoom" if is_first && is_actual => self.change(n, |w| w.zoom = Zoom::Times(1.0)),
                _ => {}
            }
        }
    }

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
            // One can't draw on turned pages, and turning isn't saved.
            "right" | "left" if window.has_marks() => return false,
            "right" => self.change(n, |w| w.document.turn = (w.document.turn + 90) % 360),
            "left" => self.change(n, |w| w.document.turn = (w.document.turn + 270) % 360),
            "markup" => return self.mark_up(n),
            "undo" | "redo" => return self.undo(n, name == "undo"),
            "delete" | "sign" | "fill" => return self.tell_marks(n, name),
            "save" => return self.save(n, After::Nothing),
            "save-copy" => return self.save_copy(n, After::Nothing),
            "print" => return self.print(n),
            "share" => return self.share(n, seat),
            "crop" => return self.crop(n),
            "previous" => self.go(n, here.saturating_sub(1)),
            "next" => self.go(n, here + 1),
            "first" => self.go(n, 0),
            "last" => self.go(n, window.count().saturating_sub(1)),
            "sidebar" => {
                let is_shown = window.has_sidebar();
                self.change(n, |w| w.sidebar = Some(!is_shown));
            }
            "checks" => {
                let checks = !self.settings.is("checks");
                self.settings.set("checks", &checks.to_string(), &self.out);
                self.set("checks", false);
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
            "settings" => self.settings.show(seat, &self.out),
            "close" => self.leave(n, After::Close),
            _ => return false,
        }
        true
    }

    // -- Marks ------------------------------------------------------------------------------

    fn mark_up(&mut self, n: u64) -> bool {
        let Some(window) = self.windows.get(&n).filter(|w| w.can_mark) else {
            return false;
        };
        let is_turned = window.document.turn != 0;
        let change = |window: &mut Window| {
            window.is_marking = !window.is_marking;
            window.selected = None;
            window.document.turn = 0;
        };
        if is_turned {
            self.change(n, change);
            return true;
        }
        self.settle(n);
        if let Some(window) = self.windows.get_mut(&n) {
            change(window);
        }
        self.draw(n);
        true
    }

    fn undo(&mut self, n: u64, is_undo: bool) -> bool {
        let Some(window) = self.windows.get_mut(&n).filter(|w| !w.is_saving) else {
            return false;
        };
        let page = match is_undo {
            true => window.marks.undo(),
            false => window.marks.redo(),
        };
        let Some(page) = page else {
            return false;
        };
        self.keep(n, page);
        self.draw(n);
        true
    }

    /// Something that the view of a page does with its marks
    fn tell_marks(&mut self, n: u64, name: &str) -> bool {
        let Some(window) = self.windows.get_mut(&n).filter(|w| w.can().draw) else {
            return false;
        };
        let page = match (name, window.selected) {
            (_, Some(page)) => page,
            ("sign", None) => window.page() as u32 + 1,
            ("fill", None) => {
                window.pen.is_filled = !window.pen.is_filled;
                self.draw(n);
                return true;
            }
            _ => return false,
        };
        let view = view_of(n, window, page);
        self.page(|page| page.message("do", &view, &[val("name", name)]));
        true
    }

    /// The pen is another one, and so is the mark that is selected.
    fn set_pen(&mut self, n: u64, name: &str, value: &str) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        match name {
            "color" => window.pen.set_color(value),
            _ => value.clone_into(&mut window.pen.width),
        }
        let view = window.selected.map(|page| view_of(n, window, page));
        self.draw_with(n, |page| {
            if let Some(view) = view {
                page.message("do", &view, &[val("name", name), val("value", value)]);
            }
        });
    }

    /// What the view of a page says
    fn marks_event(&mut self, n: u64, kind: &str, rest: &str, props: &[Prop]) -> bool {
        let Some(window) = self.windows.get_mut(&n) else {
            return false;
        };
        let place = rest.split_once('-');
        let place = place.and_then(|(r, i)| Some((r.parse::<u64>().ok()?, i.parse::<u32>().ok()?)));
        let Some((_, index)) = place.filter(|(round, _)| *round == window.round) else {
            return false;
        };
        let page = index + 1;
        match kind {
            "load" => {
                if let Some(data) = get(props, "data") {
                    window.marks.found(page, data);
                }
            }
            "change" => {
                let Some(data) = get(props, "data") else {
                    return false;
                };
                window.marks.change(page, data, has(props, "unfinished"));
                self.keep(n, page);
                self.draw(n);
            }
            "select" => {
                let old = window.selected;
                let new = has(props, "selected").then_some(page);
                if new.is_none() && old != Some(page) {
                    return true;
                }
                window.selected = new;
                // Only one at a time, whichever page it is on
                let other = old.filter(|o| *o != page);
                let other = other.map(|page| view_of(n, window, page));
                self.draw_with(n, |page| {
                    if let Some(view) = other {
                        page.message("do", &view, &[val("name", "deselect")]);
                    }
                });
            }
            "tool" => {
                get(props, "value")
                    .unwrap_or_default()
                    .clone_into(&mut window.pen.tool);
                self.draw(n);
            }
            _ => return false,
        }
        true
    }

    /// What was drawn survives a crash of ours.
    fn keep(&self, n: u64, page: u32) {
        let Some(window) = self.windows.get(&n) else {
            return;
        };
        let props = [
            val("path", window.path().to_string_lossy()),
            val("page", page.to_string()),
            val("data", window.marks.get(page).unwrap_or_default()),
        ];
        self.page(|out| out.put("state", &format!("kept{n}-{page}"), &props));
    }

    /// Nothing of it would be lost any more.
    fn drop_kept(&self, n: u64) {
        let Some(window) = self.windows.get(&n) else {
            return;
        };
        self.page(|out| {
            for page in window.marks.pages() {
                out.remove("state", &format!("kept{n}-{page}"));
            }
        });
    }

    fn forget_marks(&mut self, n: u64) {
        self.drop_kept(n);
        if let Some(window) = self.windows.get_mut(&n) {
            window.marks = Marks::default();
            window.selected = None;
            window.is_saving = false;
        }
    }

    /// Marks from before a crash, on one page. Their windows come back with them.
    fn restore(&mut self, id: &str, props: &[Prop]) {
        let place = id
            .strip_prefix("kept")
            .and_then(|rest| rest.split_once('-'));
        let old = place.and_then(|(n, _)| n.parse::<u64>().ok());
        let page = number(props, "page").map(|p| p as u32);
        let (Some(old), Some(page), Some(path), Some(data)) =
            (old, page, get(props, "path"), get(props, "data"))
        else {
            return self.page(|page| page.remove("state", id));
        };
        let path = PathBuf::from(path);
        // All pages of a window have the same path, and one that was opened with it again will do.
        let found = self.windows.iter().find(|(_, w)| w.path() == path);
        let n = found.map(|(n, _)| *n).unwrap_or_else(|| {
            let n = match self.windows.contains_key(&old) {
                true => self.next + 1,
                false => old,
            };
            self.next = self.next.max(n);
            let (files, at) = files_with(path);
            self.open_as(n, files, at);
            n
        });
        if n != old {
            self.page(|page| page.remove("state", id));
        }
        if let Some(window) = self.windows.get_mut(&n) {
            window.is_marking = true;
            window.marks.restore(page, data);
        }
        // There is something to look at now.
        if std::mem::take(&mut self.is_asking) {
            self.page(|page| page.remove("file-dialog", "ask0"));
        }
        self.keep(n, page);
        self.draw(n);
    }

    // -- Saving, printing and cropping ------------------------------------------------------

    /// Do something that ends what is there, but ask first if marks would be lost.
    fn leave(&mut self, n: u64, after: After) {
        match self.windows.get(&n).is_some_and(|w| w.marks.is_changed()) {
            true => self.open_dialog(n, Dialog::Ask(Question::Unsaved(after))),
            false => self.go_on(n, after),
        }
    }

    fn go_on(&mut self, n: u64, after: After) {
        match after {
            After::Nothing => self.draw(n),
            After::Show(at) => self.show(n, at),
            After::Close => {
                self.close(n);
                if self.is_quitting {
                    self.quit();
                }
            }
        }
    }

    /// End everything, one window after the other.
    fn quit(&mut self) {
        self.is_quitting = true;
        let all: Vec<u64> = self.windows.keys().copied().collect();
        for n in all {
            let is_changed = self.windows.get(&n).is_some_and(|w| w.marks.is_changed());
            if is_changed {
                self.page(|page| page.message("activate", &format!("w{n}"), &[]));
                return self.leave(n, After::Close);
            }
            self.close(n);
        }
    }

    fn open_dialog(&mut self, n: u64, dialog: Dialog) {
        self.close_dialog(n);
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        let path = window.path().to_owned();
        let (kind, id) = dialog.object(n);
        let mut props = vec![val("parent", format!("w{n}"))];
        let mut page = Page::new(());
        match &dialog {
            Dialog::Ask(question) => {
                question.draw(n, APP, &name_of(&path), &mut page);
            }
            Dialog::SaveMarks(_) | Dialog::SaveCrop(_) => {
                let start = path.file_stem().unwrap_or_default().to_string_lossy();
                let is_kept = window.marks.is_empty() && matches!(dialog, Dialog::SaveMarks(_));
                let ending = match path.extension().map(|e| e.to_string_lossy()) {
                    // As it is written, if that is possible
                    Some(ending) if is_kept || format_of(&path).is_some() => ending.into_owned(),
                    _ if window.document.is_paper => "pdf".to_owned(),
                    _ => "png".to_owned(),
                };
                props.extend([
                    val("mode", "save"),
                    val("title", "Save a Copy"),
                    val("accept", "Save"),
                    val("name", format!("{start} copy.{ending}")),
                ]);
                let folder = path.parent().unwrap_or(Path::new("/"));
                props.push(val("folder", folder.to_string_lossy()));
                page.put(kind, &id, &props);
            }
            // These are opened by those who know what is in them.
            Dialog::Print | Dialog::Share | Dialog::Crop => {}
        }
        window.dialog = Some(dialog);
        page.send(&self.out);
    }

    fn close_dialog(&mut self, n: u64) -> Option<Dialog> {
        let dialog = self.windows.get_mut(&n)?.dialog.take()?;
        let (kind, id) = dialog.object(n);
        self.page(|page| page.remove(kind, &id));
        Some(dialog)
    }

    fn fail(&mut self, n: u64, title: &str, why: &str) {
        self.is_quitting = false;
        let question = Question::Error(title.to_owned(), why.to_owned());
        self.open_dialog(n, Dialog::Ask(question));
    }

    /// Save into the file, or a copy if it is of a kind that can't be written.
    fn save(&mut self, n: u64, after: After) -> bool {
        let Some(window) = self.windows.get(&n).filter(|w| !w.marks.is_empty()) else {
            return false;
        };
        let path = window.path().to_owned();
        match window.document.is_paper || format_of(&path).is_some() {
            true => self.write_marks(n, Some(path), Then::Go(after)),
            false => self.save_copy(n, after),
        }
    }

    fn save_copy(&mut self, n: u64, after: After) -> bool {
        let is_there = self.windows.get(&n).is_some_and(|w| w.can_mark);
        if is_there {
            self.open_dialog(n, Dialog::SaveMarks(after));
        }
        is_there
    }

    /// A copy of the file as it is, as nobody has drawn on it
    fn copy_file(&mut self, n: u64, to: &Path) {
        let Some(path) = self.windows.get(&n).map(|w| w.path().to_owned()) else {
            return;
        };
        let kind = |path: &Path| types::by_name(&name_of(path));
        if kind(&path) != kind(to) {
            let why = format!(
                "The copy must be the same type of file as “{}”.",
                name_of(&path)
            );
            return self.fail(n, "Couldn’t save the copy", &why);
        }
        if is_same_file(&path, to) {
            return;
        }
        if let Err(e) = write_over(&path, to) {
            self.fail(n, "Couldn’t save the copy", &e.to_string());
        }
    }

    /// Have the marks written into a file. Without a path, it is one for a moment.
    fn write_marks(&mut self, n: u64, to: Option<PathBuf>, then: Then) -> bool {
        let Some(window) = self.windows.get_mut(&n).filter(|w| !w.is_saving) else {
            return false;
        };
        window.is_saving = true;
        let round = window.round;
        // The first page is always there.
        let view = view_of(n, window, 1);
        let mut props = vec![val("data", window.marks.all())];
        props.extend(to.map(|to| val("to", to.to_string_lossy())));
        // Nothing can be drawn that wouldn't be in the file.
        self.draw(n);
        self.requests += 1;
        let seq = self.requests;
        self.saving.insert(seq, Saving { n, round, then });
        self.out.batch(|em| em.request("save", seq, &view, &props));
        true
    }

    fn written(&mut self, seq: u64, props: &[Prop]) {
        let Some(Saving { n, round, then }) = self.saving.remove(&seq) else {
            return;
        };
        let Some(window) = self.windows.get_mut(&n).filter(|w| w.round == round) else {
            return;
        };
        window.is_saving = false;
        let path = match (get(props, "path"), get(props, "error")) {
            (Some(path), None) => PathBuf::from(path),
            (_, error) => {
                let why = match error {
                    None | Some("unhandled") => "The markup service isn’t running.",
                    Some(why) => why,
                };
                self.draw(n);
                return self.fail(n, "Couldn’t save the file", why);
            }
        };
        let is_over = is_same_file(&path, window.path());
        match then {
            Then::Go(after) => {
                match is_over {
                    true => self.has_changed(n),
                    false => {
                        self.drop_kept(n);
                        if let Some(window) = self.windows.get_mut(&n) {
                            window.marks.saved();
                        }
                    }
                }
                self.go_on(n, after);
            }
            Then::Print => {
                self.draw(n);
                self.open_print(n, &path);
            }
            Then::Share(seat) => {
                self.draw(n);
                self.open_share(n, &path, &seat);
            }
            Then::Crop => {
                self.draw(n);
                self.open_crop(n, &path);
            }
        }
    }

    /// The file that is shown is another one now, which has all marks.
    fn has_changed(&mut self, n: u64) {
        self.forget_marks(n);
        if let Some(window) = self.windows.get_mut(&n) {
            let path = window.path().to_owned();
            *window.versions.entry(path).or_default() += 1;
        }
    }

    fn print(&mut self, n: u64) -> bool {
        let Some(window) = self.windows.get(&n).filter(|w| w.can_mark) else {
            return false;
        };
        let path = window.path().to_owned();
        match window.marks.is_empty() {
            true => self.open_print(n, &path),
            // What one sees is what is printed.
            false => return self.write_marks(n, None, Then::Print),
        }
        true
    }

    fn open_print(&mut self, n: u64, path: &Path) {
        self.open_dialog(n, Dialog::Print);
        let Some(window) = self.windows.get(&n) else {
            return;
        };
        let is_paper = window.document.is_paper;
        let props = [
            val("parent", format!("w{n}")),
            val("title", name_of(window.path())),
            val("page", (window.page() + 1).to_string()),
            val(
                if is_paper { "path" } else { "paths" },
                path.to_string_lossy(),
            ),
        ];
        self.page(|page| page.put("print-dialog", &format!("print{n}"), &props));
    }

    fn share(&mut self, n: u64, seat: &str) -> bool {
        let Some(window) = self.windows.get(&n) else {
            return false;
        };
        let path = window.path().to_owned();
        match window.marks.is_empty() {
            true => self.open_share(n, &path, seat),
            // What one sees is what others get.
            false => return self.write_marks(n, None, Then::Share(seat.to_owned())),
        }
        true
    }

    /// `path` has a name that means nothing if it is only there for this.
    fn open_share(&mut self, n: u64, path: &Path, seat: &str) {
        self.open_dialog(n, Dialog::Share);
        let Some(window) = self.windows.get(&n) else {
            return;
        };
        let name = window
            .path()
            .with_extension(path.extension().unwrap_or_default());
        let mut props = vec![
            val("parent", format!("w{n}")),
            val("paths", path.to_string_lossy()),
            val("name", name_of(&name)),
        ];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| page.put("share", &format!("share{n}"), &props));
    }

    fn crop(&mut self, n: u64) -> bool {
        let Some(window) = self.windows.get(&n).filter(|w| w.is_picture()) else {
            return false;
        };
        let path = window.path().to_owned();
        match window.marks.is_empty() {
            true => self.open_crop(n, &path),
            false => return self.write_marks(n, None, Then::Crop),
        }
        true
    }

    fn open_crop(&mut self, n: u64, path: &Path) {
        self.open_dialog(n, Dialog::Crop);
        let Some(window) = self.windows.get(&n) else {
            return;
        };
        let props = [
            val("parent", format!("w{n}")),
            val("title", "Crop"),
            val("accept", "Crop"),
            val("path", path.to_string_lossy()),
            val("format", format_of(window.path()).unwrap_or("png")),
        ];
        self.page(|page| page.put("image-picker", &format!("crop{n}"), &props));
    }

    /// The picker has made a new picture.
    fn cropped(&mut self, n: u64, picture: PathBuf) {
        let path = self.windows.get(&n).map(Window::path);
        match path.is_some_and(|p| format_of(p).is_some()) {
            true => self.open_dialog(n, Dialog::Ask(Question::Crop(picture))),
            false => self.open_dialog(n, Dialog::SaveCrop(picture)),
        }
    }

    fn save_crop(&mut self, n: u64, picture: &Path, to: &Path) {
        if let Err(e) = write_over(picture, to) {
            return self.fail(n, "Couldn’t save the image", &e.to_string());
        }
        let _ = std::fs::remove_file(picture);
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        if !is_same_file(to, window.path()) {
            return self.open(vec![to.to_owned()]);
        }
        window.is_marking = false;
        self.has_changed(n);
        self.draw(n);
    }

    /// What someone has said to a dialog. Without anything, it was closed.
    fn answered(&mut self, n: u64, answer: Option<&str>) {
        let Some(dialog) = self.close_dialog(n) else {
            return;
        };
        let Some(answer) = answer else {
            self.is_quitting = false;
            // The list may say that something else is selected.
            return self.draw(n);
        };
        match dialog {
            Dialog::Ask(Question::Unsaved(after)) => match answer {
                "save" => {
                    self.save(n, after);
                }
                _ => {
                    self.forget_marks(n);
                    self.go_on(n, after);
                }
            },
            Dialog::Ask(Question::Crop(picture)) => match answer {
                "copy" => self.open_dialog(n, Dialog::SaveCrop(picture)),
                _ => {
                    let path = self.windows.get(&n).map(|w| w.path().to_owned());
                    if let Some(path) = path {
                        self.save_crop(n, &picture, &path);
                    }
                }
            },
            Dialog::Ask(Question::Error(..)) | Dialog::Print | Dialog::Share => {}
            Dialog::SaveMarks(after) => {
                if self.windows.get(&n).is_some_and(|w| w.marks.is_empty()) {
                    return self.copy_file(n, Path::new(answer));
                }
                self.write_marks(n, Some(answer.into()), Then::Go(after));
            }
            Dialog::SaveCrop(picture) => self.save_crop(n, &picture, Path::new(answer)),
            Dialog::Crop => self.cropped(n, answer.into()),
        }
    }

    fn dialog_event(&mut self, n: u64, part: &str, kind: &str, props: &[Prop]) -> bool {
        if self.windows.get(&n).is_none_or(|w| w.dialog.is_none()) {
            return false;
        }
        let answer = match (part, kind) {
            ("save" | "crop", "select") => {
                let path = get(props, "path").or_else(|| get(props, "paths")?.lines().next());
                path.filter(|p| !p.is_empty())
            }
            ("question", "press") => Some(Answer::of(props).button),
            ("save" | "crop" | "print" | "share", "close")
            | ("print", "print")
            | ("share", "done") => None,
            _ => return false,
        };
        let answer = answer.filter(|a| *a != "cancel").map(str::to_owned);
        self.answered(n, answer.as_deref());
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
        self.close_dialog(n);
        self.drop_kept(n);
        self.windows.remove(&n);
        if self.windows.is_empty() {
            self.settings.close(&self.out);
        }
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
                return !self.is_done();
            }
            Command::Response {
                kind, seq, props, ..
            } if kind.as_str() == "frame" => self.frame(seq, number(&props, "time")),
            Command::Response {
                kind, seq, props, ..
            } if kind.as_str() == "save" => {
                self.written(seq, &props);
                // The window may only have waited for that.
                return !self.is_done();
            }
            Command::Upsert { kind, id, props } if kind == "state" => self.restore(&id, &props),
            Command::Upsert { kind, props, .. } if kind == "appearance" => {
                self.has_motion = !has(&props, "reduced-motion");
                self.set_phone(byo_kit::device::says_phone(&props));
            }
            Command::Patch { kind, props, .. } if kind == "appearance" => {
                if let Some(prop) = props.iter().find(|p| p.key() == "reduced-motion") {
                    self.has_motion = matches!(prop, Prop::Remove { .. });
                }
                if props.iter().any(|p| p.key() == "device") {
                    self.set_phone(byo_kit::device::says_phone(&props));
                }
            }
            // Someone else has copied something.
            Command::Destroy { kind, .. } if kind == "clipboard" => self.copied = None,
            _ => {}
        }
        true
    }

    fn is_done(&self) -> bool {
        let waits = self.is_asking || self.has_start || self.settings.is_open();
        self.windows.is_empty() && (!waits || self.is_quitting)
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        if id == "main" {
            let paths = get(props, "paths").unwrap_or_default().lines();
            match kind {
                "open" => self.open(paths.map(PathBuf::from).collect()),
                "activate" if self.has_start => {
                    self.page(|page| page.message("activate", "start", &[]));
                }
                "activate" if self.windows.is_empty() => self.ask(),
                "action" if get(props, "name") == Some("settings") => {
                    self.settings.show(seat, &self.out);
                }
                "quit" => self.quit(),
                _ => return false,
            }
            return true;
        }
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, is_first } => {
                self.set(key, is_first);
                return true;
            }
        }
        if id == "start" || id.starts_with("start-") {
            return self.start_event(id, kind, props);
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
            ("marks", _) => return self.marks_event(n, kind, rest, props),
            ("tool", "press") => {
                if let Some(window) = self.windows.get_mut(&n) {
                    rest.clone_into(&mut window.pen.tool);
                }
                self.draw(n);
            }
            // While someone still chooses a color, nothing has it yet.
            ("color", "input") => {}
            ("color" | "width", "change") => {
                self.set_pen(n, part, get(props, "value").unwrap_or_default());
            }
            ("save" | "crop" | "print" | "share" | "question", _) => {
                return self.dialog_event(n, part, kind, props);
            }
            ("w", "close") => self.leave(n, After::Close),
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
                if window.zooming.is_some() || window.is_pinned {
                    // It is from before.
                    return false;
                }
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
            ("top", "resize") => {
                let top = number(props, "height").unwrap_or(0.0);
                if self.windows.get(&n).is_some_and(|w| w.document.top != top) {
                    self.change(n, |w| w.document.top = top);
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
            ("hold", "pinch") => return self.pinch(n, props),
            // Dots are drawn fast.
            ("all", "dblclick") if self.windows.get(&n).is_some_and(|w| w.is_marking) => {
                return false;
            }
            ("all", "dblclick") => {
                let scroll = self.windows.get(&n).map_or((0.0, 0.0), |w| w.scroll);
                let at = |name| number(props, name).unwrap_or(0.0);
                return self.toggle(n, (at("x") - scroll.0, at("y") - scroll.1));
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
        if self.is_phone && self.windows.is_empty() {
            self.open_start();
        }
        let mut props = vec![
            val("mode", "open"),
            flag("multiple"),
            val("filters", FILTERS),
        ];
        props.extend(self.has_start.then(|| val("parent", "start")));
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
        let space = window.document.free(window.space);
        let is_wider = window.document.place(window.scale()).1.0 > window.space.0 + 0.5;
        let is_paper = window.document.is_paper;
        // Without a mark that they move, arrows shouldn't end what someone is drawing.
        let is_drawing = window.is_marking && !window.has_pages();
        let action = match get(props, "key").unwrap_or_default() {
            "Escape" if window.is_marking => "markup",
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
            "ArrowLeft" | "ArrowUp" | "PageUp" | "Backspace" | "ArrowRight" | "ArrowDown"
            | "PageDown" | " " | "Home" | "End"
                if is_drawing =>
            {
                return false;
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

/// The ID of the view with the marks of a page
fn view_of(n: u64, window: &Window, page: u32) -> String {
    format!("marks{n}-{}-{}", window.round, page.saturating_sub(1))
}

/// What one can draw with, while one does
fn draw_tools(n: u64, window: &mut Window, page: &mut Page) {
    let id = format!("tools{n}");
    let class = if window.is_marking {
        "w-full shrink-0"
    } else {
        "hidden"
    };
    let bar = window
        .is_marking
        .then(|| tools::draw(n, &window.pen, &window.can()));
    page.patch("view", &id, &[val("class", class)]);
    window.tools.update(&id, bar.into_iter().collect(), page);
}

fn draw_menus(n: u64, checks: bool, page: &mut Page) {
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
                    if *name == "checks" {
                        props.push(val("checked", checks.to_string()));
                    }
                    page.put("menu-item", &format!("do{n}-{name}-m"), &props);
                }
            });
        }
    });
}

/// How large it is shown is in one like those of the buttons.
const BUBBLE: &str = "flex-row items-center h-8 px-3.5 shrink-0 overflow-clip skin-toolbar-label";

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
            &group("steps", "Navigation", count > 1),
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
            flag("flexible"),
            flag("always"),
        ];
        page.put_with("toolbar-item", &format!("names{n}"), &title, |page| {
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
            let mut title = vec![
                val("path", window.path().to_string_lossy()),
                val("note", note),
                val("window", format!("w{n}")),
            ];
            flag_if(&mut title, "edited", window.marks.is_changed());
            page.put("document-title", &format!("title{n}"), &title);
        });
        let percent = window.percent();
        let zoom = [
            val("name", "percent"),
            val("label", "Zoom Level"),
            val("sample", "100%"),
            val("priority", "-1"),
        ];
        page.put_with("toolbar-item", &format!("percent{n}"), &zoom, |page| {
            let class = match percent.is_empty() {
                true => "hidden".to_owned(),
                false => format!("w-18 justify-center {BUBBLE}"),
            };
            page.view(&format!("zoom-bubble{n}"), &class, |page| {
                let class = "text-xs text-fg whitespace-nowrap";
                page.text(&format!("zoom{n}"), &percent, class);
            });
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
                    "Zoom Out",
                    &can,
                );
                let fit = "sf:arrow.up.left.and.arrow.down.right fd:zoom-fit-best";
                let can_fit = unless(is_known && window.zoom != Zoom::Fit);
                button(page, "fit", fit, "Zoom to Fit", &can_fit);
                button(
                    page,
                    "larger",
                    "sf:plus.magnifyingglass fd:zoom-in",
                    "Zoom In",
                    &can,
                );
            },
        );
        let mut markup = vec![val("name", "markup")];
        markup.extend(unless(window.can_mark));
        flag_if(&mut markup, "selected", window.is_marking);
        let icon = "sf:pencil.tip.crop.circle fd:draw-freehand";
        button(page, "markup", icon, "Markup", &markup);
        let mut turn = vec![val("name", "turn")];
        turn.extend(unless(is_known && !window.has_marks()));
        button(
            page,
            "right",
            "sf:rotate.right fd:object-rotate-right",
            "Rotate Right",
            &turn,
        );
        page.put(
            "button",
            &format!("do{n}-share"),
            &byo_kit::share::props(true),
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
                "Rotate Left",
            ),
            (
                "actual",
                "sf:1.magnifyingglass fd:zoom-original",
                "Actual Size",
            ),
            ("crop", "sf:crop fd:transform-crop", "Crop…"),
            ("print", "sf:printer fd:document-print", "Print…"),
            ("save", "sf:square.and.arrow.down fd:document-save", "Save"),
            ("copy", "sf:doc.on.doc fd:edit-copy", "Copy"),
            ("open", "sf:folder fd:document-open", "Open…"),
            (
                "full",
                "sf:arrow.up.left.and.arrow.down.right fd:view-fullscreen",
                "Full Screen",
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
    // The bars are on top of it, too.
    let top = window.document.top;
    let class = match has_sidebar {
        true => format!(
            "w-40 phone:w-28 h-full pt-[{top}px] shrink-0 flex-col border-r border-line-faint"
        ),
        false => "hidden".to_owned(),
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
                let version = window.version(path);
                let path = val("path", path.to_string_lossy());
                let picture = format!("{id}-pic");
                match has_pages {
                    true => {
                        let mut props = vec![
                            path,
                            val("page", (i + 1).to_string()),
                            val("detail", "200"),
                            val("turn", window.document.turn.to_string()),
                            val("class", "w-full flex-1 min-h-0"),
                        ];
                        props.extend(version);
                        page.put("file-preview", &picture, &props);
                    }
                    false => {
                        let mut props = vec![path, val("size", "88")];
                        props.extend(version);
                        page.put("thumbnail", &picture, &props);
                    }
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
    let version = window.version(window.path());
    let has_marks = window.has_marks() && !window.document.pages.is_empty();
    let can_draw = window.can().draw;
    let (marks, pen, checks) = (&window.marks, &window.pen, window.checks);
    let picture = |page: &mut Page, index: usize, more: &[Prop]| {
        let mut props = vec![val("path", &*path), val("class", "w-full h-full")];
        props.extend(version.clone());
        props.extend_from_slice(more);
        if !has_marks {
            props.extend((index == 0).then(|| val("events", "load")));
            props.extend((!checks).then(|| val("checks", "false")));
            page.put("file-preview", &format!("pic{n}-{round}-{index}"), &props);
            return;
        }
        let number = index as u32 + 1;
        props.extend(marks.get(number).map(|data| val("data", data)));
        props.extend([
            val("tool", &*pen.tool),
            val("color", pen.color()),
            val("width", &*pen.width),
            val("fill", pen.is_filled.to_string()),
        ]);
        flag_if(&mut props, "read-only", !can_draw);
        page.put(
            "annotation-view",
            &format!("marks{n}-{round}-{index}"),
            &props,
        );
    };
    // Both bars at the top are on top of it.
    let safe = format!("{} inherit inherit", window.document.top);
    page.patch("view", &format!("hold{n}"), &[val("safe-area", safe)]);
    let all = format!("all{n}");
    if window.document.pages.is_empty() {
        // Nobody knows yet how large it is, or it isn't something with a size.
        let props = [val("class", "w-full h-full")];
        page.patch("view", &all, &props);
        let top = window.document.top + 16.0;
        let class = format!("w-full h-full px-4 pb-4 pt-[{top}px]");
        let whole = Part::new("view", format!("page{n}-{round}-0"), |id, page| {
            page.view(id, &class, |page| picture(page, 0, &[]));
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
        val(
            "events",
            "pointerdown,pointermove,pointerup,pointercancel,dblclick",
        ),
    ];
    page.put("view", &all, &props);
    if let Some(transform) = window.transform() {
        page.patch("view", &all, &transform);
    }
    // A bit more than what can be seen, so that it is there in time
    let zooming = window.zooming.as_ref();
    let more = zooming.map_or(1.0, |z| (z.was.scale / z.now).max(1.0));
    let (top, bottom) = (
        window.scroll.1 - more * window.space.1,
        window.scroll.1 + 2.0 * more * window.space.1,
    );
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
                let (left, top) = window.document.corner(place, size, window.space);
                let props = [
                    val(
                        "class",
                        if is_paper {
                            "absolute bg-white shadow-md"
                        } else {
                            "absolute"
                        },
                    ),
                    val("left", left.to_string()),
                    val("top", top.to_string()),
                    val("width", place.width.to_string()),
                    val("height", place.height.to_string()),
                ];
                page.put_with("view", id, &props, |page| {
                    let mut more = vec![
                        val("page", (place.index + 1).to_string()),
                        val("detail", layout::detail(place, 6400).to_string()),
                    ];
                    more.extend((!has_marks).then(|| val("turn", turn.to_string())));
                    picture(page, place.index, &more);
                });
            },
        )
    });
    let shown = shown.collect();
    window.pages.update(&all, shown, page);
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let mut viewer = Viewer::new(SharedOut::new(io::stdout()));
    let wants_settings = std::env::args_os().any(|a| a == "--settings");
    let paths = std::env::args_os().skip(1).filter(|a| a != "--settings");
    let paths = paths.map(PathBuf::from);
    let paths = paths.map(|p| std::path::absolute(&p).unwrap_or(p));
    let paths: Vec<PathBuf> = paths.collect();
    match paths.is_empty() {
        true if wants_settings => viewer.settings.show("", &viewer.out),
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
