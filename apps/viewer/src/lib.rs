//! Shows pictures and documents.
//!
//! What is in files is read and drawn by the preview daemon, as `file-preview`. This is only about
//! where things are: the pages that can be seen, how large they are, and which file is next.

//! Marks are drawn and saved by the pickers daemon, page by page, with an `annotation-view` in the place of each
//! `file-preview`. What was drawn on all of them, and undoing it, is in `marks.rs`.

mod book;
mod dialogs;
mod drawing;
mod layout;
mod marking;
mod marks;
mod settings;
mod tools;

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use book::{Book, Layout};
use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::activity::{self, Activity};
use byo_kit::alert::Answer;
use byo_kit::desk;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::turning::{Look as Turning, Wish};
use byo_kit::types;
use byo_kit::{tr, tr_later, trc_later};
use dialogs::{After, Dialog, Question};
use drawing::{checked, draw_bar, draw_menus, draw_sidebar, draw_stage, draw_tools};
use layout::{Document, Look, Spot, Zoom};
use marks::Marks;
use tools::{Can, Pen};

const APP: &str = "org.byo.Viewer";
const SIZE: (&str, &str) = ("900", "640");

fn filters() -> String {
    format!(
        "{}:*.png *.jpg *.jpeg *.gif *.webp *.svg *.svgz *.bmp \
                       *.tif *.tiff *.ico *.avif *.heic *.jxl *.exr *.tga *.psd *.pdf;{}:*",
        tr!("Images and documents"),
        tr!("All files")
    )
}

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
        trc_later!("menu", "File"),
        &[
            ("open", tr_later!("Open…"), "Ctrl+O"),
            LINE,
            ("save", tr_later!("Save"), "Ctrl+S"),
            ("save-copy", tr_later!("Save a Copy…"), "Ctrl+Shift+S"),
            LINE,
            ("print", tr_later!("Print…"), "Ctrl+P"),
            ("share", tr_later!("Share…"), ""),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("undo", tr_later!("Undo"), "Ctrl+Z"),
            ("redo", tr_later!("Redo"), "Ctrl+Shift+Z"),
            LINE,
            ("copy", tr_later!("Copy"), "Ctrl+C"),
            ("delete", tr_later!("Delete Annotation"), "Delete"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("larger", tr_later!("Zoom In"), "Ctrl++"),
            ("smaller", tr_later!("Zoom Out"), "Ctrl+-"),
            ("actual", tr_later!("Actual Size"), "Ctrl+0"),
            ("fit", tr_later!("Zoom to Fit"), "Ctrl+9"),
            LINE,
            // How the pages of documents are shown
            ("layout-scroll", tr_later!("Continuous Scroll"), ""),
            ("layout-pages", tr_later!("Single Page"), ""),
            ("layout-spread", tr_later!("Two Pages"), ""),
            LINE,
            ("right", tr_later!("Rotate Right"), "Ctrl+R"),
            ("left", tr_later!("Rotate Left"), "Ctrl+Shift+R"),
            LINE,
            ("sidebar", tr_later!("Sidebar"), "Ctrl+B"),
            ("checks", tr_later!("Transparency Grid"), ""),
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
            ("full", tr_later!("Full Screen"), "Ctrl+Shift+F"),
        ],
    ),
    (
        trc_later!("menu", "Tools"),
        &[
            // Translators: Drawing and writing on a picture or PDF
            ("markup", tr_later!("Markup"), "Ctrl+Shift+A"),
            ("fill", tr_later!("Filled Shapes"), ""),
            ("sign", tr_later!("New Signature…"), ""),
            LINE,
            ("crop", tr_later!("Crop…"), "Ctrl+K"),
        ],
    ),
    (
        trc_later!("menu", "Go"),
        &[
            ("previous", tr_later!("Previous"), "Alt+Left"),
            ("next", tr_later!("Next"), "Alt+Right"),
            // Translators: Goes to the first page
            ("first", tr_later!("First"), ""),
            ("last", tr_later!("Last"), ""),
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

/// Have what is in one file in another as well. Nothing is lost if it goes wrong.
fn write_over(from: &Path, to: &Path) -> io::Result<()> {
    byo_kit::files::write(to, std::fs::read(from)?)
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
    doing: Activity,
    /// Counts files that were shown, so that none has objects of another.
    round: u64,
    document: Document,
    /// The pages of it, if they are turned
    book: Book,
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

    fn is_paged(&self) -> bool {
        self.document.is_paged(self.book.layout)
    }

    fn is_fit(&self) -> bool {
        match self.is_paged() {
            true => self.book.desk.zoom == desk::Zoom::Fit,
            false => self.zoom == Zoom::Fit,
        }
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
            false if self.is_paged() => format!("{:.0}%", self.book.desk.scale() * 100.0),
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
        if self.is_paged() {
            return self.book.page;
        }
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
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe("appearance")?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            // Translators: The name of the app for pictures and PDFs, not a person
            byo_kit::tr_later!("Viewer"),
            &settings::CARDS,
        );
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
        self.out.page(f);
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
                    "relative w-full h-full flex-col skin-window-content dir-auto rounded-concentric overflow-clip";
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
                            val("class", "relative flex-1 min-w-0 h-full"),
                            val("events", "pinch"),
                        ];
                        page.put_with("view", &format!("hold{n}"), &hold, |page| {
                            let stage = [
                                val("class", "w-full h-full skin-canvas flow-horizontal"),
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
            draw_menus(n, &self.settings, page);
        });
        let window = Window {
            files,
            at,
            doing: Activity::default(),
            round: 0,
            document: Document::default(),
            book: Book::new(self.layout()),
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
            val("title", tr!("Viewer")),
            val("app-id", APP),
            val("width", SIZE.0),
            val("height", SIZE.1),
            val("decorations", "overlay"),
        ];
        self.page(|page| {
            page.put_with("app-window", "start", &window, |page| {
                let class = "w-full h-full flex-col items-center justify-center gap-4 p-6 pt-safe-offset-6 \
                             pb-safe-offset-6 skin-window-content dir-auto rounded-concentric overflow-clip";
                page.view("start-body", class, |page| {
                    let icon = [val("name", "fd:image-x-generic sf:photo"), val("size", "72")];
                    page.put("icon", "start-icon", &icon);
                    let class = "text-sm text-fg-muted text-center";
                    page.text("start-text", tr!("Open pictures or documents to view them"), class);
                    let open = [val("label", tr!("Open…")), val("variant", "primary")];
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
                self.page(|page| page.resize("start", props));
            }
            _ => return false,
        }
        true
    }

    fn set_phone(&mut self, is_phone: bool) {
        let was_phone = std::mem::replace(&mut self.is_phone, is_phone);
        if is_phone && !was_phone && self.is_asking && self.windows.is_empty() {
            self.page(|page| page.remove("file-dialog", "ask0"));
            self.is_asking = false;
            self.open_start();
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
        let is_actual = self.settings.get("zoom") == "actual";
        window.zoom = if is_actual {
            Zoom::Times(1.0)
        } else {
            Zoom::Fit
        };
        window.book.reset(match is_actual {
            true => desk::Zoom::Times(1.0),
            false => desk::Zoom::Fit,
        });
        window.zooming = None;
        window.scroll = (0.0, 0.0);
        let path = window.path().to_owned();
        let mut doing = std::mem::take(&mut window.doing);
        self.page(|page| {
            doing.show(&format!("w{n}"), activity::document(&path), page);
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
        if let Some(window) = self.windows.get_mut(&n) {
            window.doing = doing;
        }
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

    /// All windows again, as the language is another one
    fn draw_all(&mut self) {
        let all: Vec<u64> = self.windows.keys().copied().collect();
        for n in all {
            self.page(|page| draw_menus(n, &self.settings, page));
            self.draw(n);
        }
    }

    fn draw(&mut self, n: u64) {
        self.draw_with(n, |_| ());
    }

    /// Together with something else
    fn draw_with(&mut self, n: u64, more: impl FnOnce(&mut Page)) {
        let turning = Turning::named(self.settings.get("turn"));
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        window.book.turner.look = turning;
        // The bars say how large it is, which depends on the space.
        window.book.arrange(&window.document, window.space);
        let mut page = Page::new(());
        draw_bar(n, window, &mut page);
        draw_tools(n, window, &mut page);
        draw_sidebar(n, window, &mut page);
        // A page is only in one of both.
        if window.is_paged() {
            draw_stage(n, window, &mut page);
            book::draw(n, window, &mut page);
        } else {
            book::draw(n, window, &mut page);
            draw_stage(n, window, &mut page);
        }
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
        if self.windows.get(&n).is_some_and(Window::is_paged) {
            return self.pinch_pages(n, point, props);
        }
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

    /// The same if pages are turned
    fn pinch_pages(&mut self, n: u64, at: (f64, f64), props: &[Prop]) -> bool {
        let Some(window) = self.windows.get(&n) else {
            return false;
        };
        let at = (at.0, at.1 - window.document.top);
        self.turn_with(n, |book, _| {
            match get(props, "phase").unwrap_or_default() {
                "start" => {
                    book.turner.drop_swipe();
                    book.desk.hold(at);
                }
                "move" => {
                    let times = number(props, "scale").unwrap_or(1.0);
                    let is_wheel = get(props, "source") == Some("wheel");
                    book.desk.pinch(times, at, is_wheel);
                }
                "double-tap" => book.desk.toggle(at),
                _ => return book.desk.let_go(),
            }
            true
        })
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
        if window.is_paged() {
            self.turn_with(n, |book, count| book.go(to, count));
            return;
        }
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
                    self.show_check(n, "checks");
                }
                "layout" => {
                    self.lay_out(n, self.layout());
                    for (name, _) in settings::LAYOUTS {
                        self.show_check(n, &format!("layout-{name}"));
                    }
                }
                "zoom" if is_first && is_actual => self.change(n, |w| {
                    w.zoom = Zoom::Times(1.0);
                    w.book.desk.zoom = desk::Zoom::Times(1.0);
                }),
                _ => {}
            }
        }
    }

    fn show_check(&self, n: u64, name: &str) {
        if let Some((_, is_on)) = checked(name, &self.settings) {
            let props = [val("checked", is_on.to_string())];
            self.page(|page| page.patch("menu-item", &format!("do{n}-{name}-m"), &props));
        }
    }

    fn layout(&self) -> Layout {
        Layout::named(self.settings.get("layout"))
    }

    /// Have documents show their pages in another way, at the page that one sees.
    fn lay_out(&mut self, n: u64, layout: Layout) {
        self.settle(n);
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        if window.book.layout == layout {
            return;
        }
        let page = window.page();
        window.book.turner.lay_down();
        window.book.layout = layout;
        window.book.page = page;
        self.draw(n);
        // Without pages that are turned, this scrolls there.
        if self
            .windows
            .get(&n)
            .is_some_and(|w| w.has_pages() && !w.is_paged())
        {
            self.go(n, page);
        }
    }

    /// Change something about pages that are turned. Returns whether something has changed.
    fn turn_with(&mut self, n: u64, f: impl FnOnce(&mut Book, usize) -> bool) -> bool {
        let Some(window) = self.windows.get_mut(&n).filter(|w| w.is_paged()) else {
            return false;
        };
        let count = window.document.pages.len();
        let has_changed = f(&mut window.book, count);
        if has_changed {
            self.draw(n);
        }
        has_changed
    }

    /// A wheel, fingers or the pointer over pages that are turned
    fn turn_by(&mut self, n: u64, props: &[Prop]) {
        self.turn_with(n, |book, count| {
            let place = book.place(count);
            let wish = book
                .turner
                .scroll(props, &place, Some(&mut book.desk), Instant::now());
            let (by, is_done) = match wish {
                Wish::Nothing => return false,
                Wish::Draw => return true,
                Wish::Turn(by) => (by, false),
                Wish::Turned(by) => (by, true),
            };
            if let Some(to) = book.step(by, count) {
                book.go(to, count);
            }
            if is_done {
                book.turner.was_turned();
            }
            true
        });
    }

    /// The same as [`Self::act`] for what is different if pages are turned. Returns nothing if it isn't.
    fn act_on_pages(&mut self, n: u64, name: &str) -> Option<bool> {
        let window = self.windows.get(&n).filter(|w| w.is_paged())?;
        let has_marks = window.has_marks();
        let zoom = |book: &mut Book, zoom| {
            book.desk.resize(zoom, None);
            true
        };
        let turn = |by| {
            move |book: &mut Book, count| book.step(by, count).is_some_and(|to| book.go(to, count))
        };
        Some(match name {
            "larger" | "smaller" => {
                self.turn_with(n, |book, _| match book.desk.next(name == "larger") {
                    Some(times) => zoom(book, desk::Zoom::Times(times)),
                    None => false,
                })
            }
            "actual" => self.turn_with(n, |book, _| zoom(book, desk::Zoom::Times(1.0))),
            "fit" => self.turn_with(n, |book, _| zoom(book, desk::Zoom::Fit)),
            "previous" => self.turn_with(n, turn(-1)),
            "next" => self.turn_with(n, turn(1)),
            "right" | "left" if !has_marks => {
                let window = self.windows.get_mut(&n)?;
                window.book.turner.lay_down();
                let by = if name == "right" { 90 } else { 270 };
                window.document.turn = (window.document.turn + by) % 360;
                self.draw(n);
                true
            }
            _ => return None,
        })
    }

    /// Keys that move a page which is larger than the window, and turn it at its end
    fn move_page(&mut self, n: u64, key: &str, is_back: bool) -> bool {
        const STEP: f64 = 60.0;
        let (is_screen, by) = match key {
            "ArrowLeft" => (false, (STEP, 0.0)),
            "ArrowRight" => (false, (-STEP, 0.0)),
            "ArrowUp" => (false, (0.0, STEP)),
            "ArrowDown" => (false, (0.0, -STEP)),
            " " | "PageUp" | "PageDown" => (true, (0.0, 0.0)),
            _ => return false,
        };
        let is_back = is_back || key == "PageUp";
        self.turn_with(n, |book, _| match is_screen {
            true => book.desk.screen(if is_back { -1 } else { 1 }),
            false => book.desk.step(by),
        })
    }

    fn act(&mut self, n: u64, name: &str, seat: &str) -> bool {
        if let Some(is_done) = self.act_on_pages(n, name) {
            return is_done;
        }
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
            "layout-scroll" | "layout-pages" | "layout-spread" => {
                let layout = name.trim_start_matches("layout-");
                self.settings.set("layout", layout, &self.out);
                self.set("layout", false);
            }
            "full" => {
                let is_full = window.is_full;
                self.page(|page| page.toggle_full(&format!("w{n}"), is_full));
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
                    val("filters", filters()),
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
                    val("title", tr!("Save a Copy")),
                    val("accept", tr!("Save")),
                    val(
                        "name",
                        // Translators: The name of a copy of a file
                        format!("{}.{ending}", tr!("{name} copy", name = start)),
                    ),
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
        let window = self.windows.remove(&n);
        if self.windows.is_empty() {
            self.settings.close(&self.out);
        }
        self.page(|page| {
            window.map(|w| w.doing).unwrap_or_default().end(page);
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
                "activate" if self.windows.is_empty() => self.start(),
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
                self.page(|page| page.resize(id, props));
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
            ("book", "scroll") => self.turn_by(n, props),
            // A page goes along with the pointer, too. Fingers say that themselves.
            ("book", "pointerdown") => {
                let place = (number(props, "client-x"), number(props, "client-y"));
                let is_ours = number(props, "button") == Some(0.0)
                    && get(props, "pointer-type") != Some("touch");
                if let (true, Some(x), Some(y), Some(window)) =
                    (is_ours, place.0, place.1, self.windows.get_mut(&n))
                {
                    window.grabbed = (!window.is_marking).then_some((x, y));
                }
                self.page(|page| page.focus(&format!("body{n}"), seat));
            }
            ("book", "pointermove") => {
                let (Some(x), Some(y)) = (number(props, "client-x"), number(props, "client-y"))
                else {
                    return false;
                };
                let Some(window) = self.windows.get_mut(&n) else {
                    return false;
                };
                let Some(old) = window
                    .grabbed
                    .as_mut()
                    .map(|g| std::mem::replace(g, (x, y)))
                else {
                    return false;
                };
                // Only to the side, unless there is more to see above or below.
                let down = if window.book.desk.is_larger() {
                    y - old.1
                } else {
                    0.0
                };
                let by = [
                    val("phase", "move"),
                    val("delta-x", (x - old.0).to_string()),
                    val("delta-y", down.to_string()),
                ];
                self.turn_by(n, &by);
            }
            ("book", "pointerup" | "pointercancel") => {
                let window = self.windows.get_mut(&n);
                if window.is_some_and(|w| w.grabbed.take().is_some()) {
                    self.turn_by(n, &[val("phase", "end")]);
                }
            }
            ("book", "dblclick") => {
                let Some(window) = self.windows.get(&n).filter(|w| !w.is_marking) else {
                    return false;
                };
                let top = window.document.top;
                let at = |name| number(props, name).unwrap_or(0.0);
                let at = (at("x"), at("y") - top);
                self.turn_with(n, |book, _| {
                    book.desk.toggle(at);
                    true
                });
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

    /// Without a file, ask for one. On a phone, nobody expects that before they have pressed something, so there is a window with a
    /// button for it.
    fn start(&mut self) {
        match self.is_phone {
            true => self.open_start(),
            false => self.ask(),
        }
    }

    fn ask(&mut self) {
        self.is_asking = true;
        if self.is_phone && self.windows.is_empty() {
            self.open_start();
        }
        let mut props = vec![
            val("mode", "open"),
            flag("multiple"),
            val("filters", filters()),
        ];
        props.extend(self.has_start.then(|| val("parent", "start")));
        self.page(|page| page.put("file-dialog", "ask0", &props));
    }

    fn key(&mut self, n: u64, props: &[Prop], seat: &str) -> bool {
        let Some(window) = self.windows.get(&n) else {
            return false;
        };
        if let Some(name) = byo_kit::menus::pressed(&MENUS, props) {
            return self.act(n, name, seat);
        }
        if ["mod-ctrl", "mod-alt", "mod-meta"]
            .iter()
            .any(|m| has(props, m))
        {
            return false;
        }
        if window.is_paged()
            && let Some(key) = get(props, "key")
        {
            let is_back = has(props, "mod-shift") && key == " ";
            if self.move_page(n, key, is_back) {
                return true;
            }
            let action = match key {
                "ArrowUp" | "PageUp" | "ArrowLeft" => Some("previous"),
                " " if is_back => Some("previous"),
                "ArrowDown" | "PageDown" | "ArrowRight" | " " => Some("next"),
                _ => None,
            };
            if let Some(action) = action {
                return self.act(n, action, seat);
            }
        }
        let Some(window) = self.windows.get(&n) else {
            return false;
        };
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

    /// How long there is nothing to do by itself
    fn rest(&self) -> Duration {
        let turned = self.windows.values().filter_map(|w| w.book.turner.due());
        let rest = turned
            .min()
            .map(|due| due.saturating_duration_since(Instant::now()));
        rest.unwrap_or(Duration::from_secs(60))
    }

    /// Pages that were turned lie there now.
    fn lay_pages(&mut self) {
        let now = Instant::now();
        let is_due = |w: &Window| w.book.turner.due().is_some_and(|due| due <= now);
        let all = self.windows.iter().filter(|(_, w)| is_due(w));
        let all: Vec<u64> = all.map(|(n, _)| *n).collect();
        all.into_iter().for_each(|n| self.draw(n));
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

/// How large it is shown is in one like those of the buttons.
const BUBBLE: &str = "flex-row items-center h-8 px-3.5 shrink-0 overflow-clip skin-toolbar-label";

pub fn run(io: Io, args: Vec<String>) -> i32 {
    let mut viewer = Viewer::new(SharedOut::new(io.output));
    let wants_settings = args.iter().any(|a| a == "--settings");
    let paths = args.into_iter().filter(|a| a != "--settings");
    let paths = paths.map(PathBuf::from);
    let paths = paths.map(|p| std::path::absolute(&p).unwrap_or(p));
    let paths: Vec<PathBuf> = paths.collect();
    match paths.is_empty() {
        true if wants_settings => viewer.settings.show("", &viewer.out),
        true => viewer.start(),
        false => viewer.open(paths),
    }
    let (sender, inputs) = mpsc::channel();
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| drop(sender.send(commands)));
    });
    loop {
        match inputs.recv_timeout(viewer.rest()) {
            Ok(commands) => {
                if byo_kit::formats::is_new(&commands) {
                    viewer.draw_all();
                }
                if !commands.into_iter().all(|c| viewer.update(c)) {
                    return 0;
                }
            }
            Err(RecvTimeoutError::Timeout) => viewer.lay_pages(),
            Err(RecvTimeoutError::Disconnected) => return 0,
        }
    }
}

#[cfg(test)]
mod tests;
