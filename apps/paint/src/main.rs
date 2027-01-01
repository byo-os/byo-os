//! Draws, and changes images.
//!
//! What tools do to an image is in `board.rs`, and what it was before in `sheet.rs`. `screen.rs` draws the part of it
//! that one sees into memory which the compositor shows. All happens in one loop, except for reading and writing files.

mod board;
mod brush;
mod draw;
mod file;
mod letters;
mod pixels;
mod raster;
mod screen;
mod select;
mod settings;
mod shapes;
mod sheet;
mod tools;
mod window;

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use base64::prelude::{BASE64_STANDARD, Engine as _};
use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::context;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::{share, uri};
use byo_kit::{tr, tr_later, trc_later};

use board::Held;
use draw::Common;
use file::{Format, Opened, Problem, Stamp};
use pixels::Image;
use screen::{Look, News, ZOOMS};
use select::Turn;
use shapes::Fill;
use tools::{PALETTE, Tool, Tools};
use window::{Ask, Edge, Sizing, Window};

const APP: &str = "org.byo.Paint";
const DOMAIN: &str = "paint";

fn filters() -> String {
    format!(
        "{}:*.png *.jpg *.jpeg *.jpe *.jfif *.bmp *.dib *.webp *.gif *.tif *.tiff *.ico;{}:*",
        tr!("Images"),
        tr!("All files")
    )
}
const FORMATS: &str = "PNG:*.png;JPEG:*.jpg *.jpeg *.jpe *.jfif;BMP:*.bmp *.dib;WebP:*.webp";

/// How often it looks at the files
const TICK: Duration = Duration::from_secs(1);
/// How often the airbrush sprays while it is held
const SPRAY: Duration = Duration::from_millis(25);

/// How many files it remembers
const RECENT: usize = 10;

const PNG: &str = "image/png";
/// A list with one thing per file
const LIST: &str = "text/uri-list";
/// What to ask for if someone pastes an image, the best first
const IMAGES: &str = "image/png,image/webp,image/bmp,image/jpeg,image/*";
/// Nothing larger is pasted.
const LARGEST_PASTE: u64 = 512 << 20;
/// What goes through pipes can't be larger.
const LARGEST_INLINE: u64 = 32 << 20;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
const MENUS: [(&str, &[Item]); 4] = [
    (
        trc_later!("menu", "File"),
        &[
            ("new", tr_later!("New"), "Ctrl+N"),
            (
                "new-clipboard",
                tr_later!("New from Clipboard"),
                "Ctrl+Shift+N",
            ),
            ("open", tr_later!("Open…"), "Ctrl+O"),
            ("recent", tr_later!("Open Recent"), ""),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
            ("save", tr_later!("Save"), "Ctrl+S"),
            ("save-as", tr_later!("Save As…"), "Ctrl+Shift+S"),
            ("revert", tr_later!("Revert to Saved"), "Ctrl+Alt+R"),
            LINE,
            ("share", tr_later!("Share…"), ""),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("undo", tr_later!("Undo"), "Ctrl+Z"),
            ("redo", tr_later!("Redo"), "Ctrl+Shift+Z"),
            ("cut", tr_later!("Cut"), "Ctrl+X"),
            ("copy", tr_later!("Copy"), "Ctrl+C"),
            ("paste", tr_later!("Paste"), "Ctrl+V"),
            ("delete", tr_later!("Delete"), ""),
            ("select-all", tr_later!("Select All"), "Ctrl+A"),
            ("deselect", tr_later!("Deselect"), "Ctrl+Shift+A"),
        ],
    ),
    (
        trc_later!("menu", "Image"),
        &[
            ("crop", tr_later!("Crop to Selection"), "Ctrl+K"),
            ("resize", tr_later!("Resize…"), "Ctrl+Alt+I"),
            ("canvas", tr_later!("Canvas Size…"), "Ctrl+Alt+C"),
            LINE,
            ("turn-left", tr_later!("Rotate Left"), "Ctrl+L"),
            ("turn-right", tr_later!("Rotate Right"), "Ctrl+R"),
            ("turn-around", tr_later!("Rotate 180°"), ""),
            ("flip-across", tr_later!("Flip Horizontal"), ""),
            ("flip-down", tr_later!("Flip Vertical"), ""),
            LINE,
            ("invert", tr_later!("Invert Colors"), "Ctrl+Shift+I"),
            ("clear", tr_later!("Transparent Background"), ""),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("zoom-in", tr_later!("Zoom In"), "Ctrl++"),
            ("zoom-out", tr_later!("Zoom Out"), "Ctrl+-"),
            ("actual", tr_later!("Actual Size"), "Ctrl+0"),
            ("fit", tr_later!("Zoom to Fit"), "Ctrl+9"),
            LINE,
            ("grid", tr_later!("Pixel Grid"), "Ctrl+'"),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
            ("full", tr_later!("Full Screen"), "F11"),
        ],
    ),
];

/// Something that takes a while
struct Work {
    title: String,
    since: Instant,
    /// There is a `task` for it.
    is_shown: bool,
}

/// What was asked of someone else
enum Asked {
    /// The `drag`, for which window, and where in the image
    Dropped(String, u64, (i32, i32)),
    /// For which window, or a new one
    Pasted(Option<u64>),
}

enum Done {
    Opened(PathBuf, Result<Opened, String>),
    Reloaded(u64, Result<Opened, String>),
    /// Which state of the image it was
    Saved(u64, PathBuf, Format, u64, Result<Stamp, Problem>),
    /// For which window, and where, or for a new one
    Pasted(Option<u64>, Option<(i32, i32)>, Result<Image, String>),
    Shared(u64, String, Result<Vec<u8>, String>),
    /// What was copied is a file now.
    Copied(String, Result<File, String>),
}

enum Input {
    Commands(Vec<Command>),
    Done(u64, Box<Done>),
    /// Nobody is there any more.
    End,
}

/// What we have copied. Others get it as a file, which takes a moment to make.
struct Copied {
    id: String,
    seat: String,
    image: Image,
    file: Option<File>,
    /// Those who already wait for it, and whether they need all of it in the answer
    waiting: Vec<(u64, bool)>,
}

struct App {
    out: SharedOut,
    sender: Sender<Input>,
    /// The name of this program, which its objects have before theirs
    client: String,
    windows: BTreeMap<u64, Window>,
    tools: Tools,
    settings: Settings,
    recent: Vec<String>,
    /// Counts windows, work and requests.
    next: u64,
    /// The window that was used last
    front: u64,
    /// How many images had no name yet
    count: u64,
    works: BTreeMap<u64, Work>,
    asked: HashMap<u64, Asked>,
    /// What others have copied: its ID and types for each seat
    clips: HashMap<String, (String, String)>,
    copied: Option<Copied>,
    /// The window that the context menu is for
    popup: Option<u64>,
    /// Everything should be closed.
    is_closing: bool,
}

fn with_seat(mut props: Vec<Prop>, seat: &str) -> Vec<Prop> {
    props.extend((!seat.is_empty()).then(|| val("seat", seat)));
    props
}

fn has_type(types: &str, wanted: impl Fn(&str) -> bool) -> bool {
    types.split(',').map(str::trim).any(wanted)
}

fn is_image(kind: &str) -> bool {
    kind.starts_with("image/")
}

fn is_list(kind: &str) -> bool {
    byo::mime::is_same(kind, LIST)
}

/// What came as an answer to `?paste`
fn pasted(props: &[Prop]) -> Result<Vec<u8>, String> {
    let of = |name| get(props, name);
    match (of("text"), of("data"), of("path")) {
        (Some(text), ..) => Ok(text.as_bytes().to_vec()),
        (_, Some(data), _) => BASE64_STANDARD.decode(data).map_err(|e| format!("{e}.")),
        (.., Some(path)) => byo::memory::read(path, LARGEST_PASTE).map_err(|e| format!("{e}.")),
        _ => Err(tr!("There is no image on the clipboard.").into()),
    }
}

fn in_memory(data: &[u8]) -> io::Result<File> {
    let mut file = byo::memory::anonymous()?;
    file.write_all(data)?;
    Ok(file)
}

impl App {
    fn new(out: SharedOut, sender: Sender<Input>, client: String) -> Self {
        out.batch(|em| {
            em.observe_many(&["clipboard"])?;
            em.upsert("app", "main", &[val("app-id", APP)])?;
            let props = [
                val("domain", DOMAIN),
                val("key", "recent"),
                val("default", ""),
            ];
            em.upsert("setting", "set-recent", &props)
        });
        let settings = Settings::new(
            byo_kit::here!(),
            DOMAIN,
            APP,
            byo_kit::tr_later!("Paint"),
            &settings::CARDS,
        );
        settings.start(&out);
        byo_kit::formats::observe(&out);
        Self {
            out,
            sender,
            client,
            windows: BTreeMap::new(),
            tools: Tools::default(),
            settings,
            recent: Vec::new(),
            next: 0,
            front: 0,
            count: 0,
            works: BTreeMap::new(),
            asked: HashMap::new(),
            clips: HashMap::new(),
            copied: None,
            popup: None,
            is_closing: false,
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn can_paste(&self) -> bool {
        let is_usable = |types: &str| has_type(types, |t| is_image(t) || is_list(t));
        self.copied.is_some() || self.clips.values().any(|(_, types)| is_usable(types))
    }

    /// Something that all windows show is different.
    fn renew(&mut self) {
        self.windows.values_mut().for_each(|w| w.is_stale = true);
    }

    /// Do something in a thread, as disks can be far away, and images large.
    fn work(&mut self, title: String, f: impl FnOnce() -> Done + Send + 'static) {
        let id = self.number();
        let work = Work {
            title,
            since: Instant::now(),
            is_shown: false,
        };
        self.works.insert(id, work);
        let sender = self.sender.clone();
        // Nobody listens any more if the app is about to end.
        std::thread::spawn(move || drop(sender.send(Input::Done(id, Box::new(f())))));
    }

    // Drawing

    /// Show whatever is different since the last time.
    fn draw(&mut self, now: Instant) {
        let common = Common {
            can_paste: self.can_paste(),
            tools: &self.tools,
            recent: &self.recent,
            has_grid: self.settings.is("grid"),
        };
        let mut page = Page::new(());
        for (n, window) in &mut self.windows {
            let n = *n;
            if window.fits && window.lens.space.0 > 1.0 {
                window.fits = false;
                window.lens.zoom = window.lens.fit(window.size());
                window.is_stale = true;
            }
            window.center();
            match std::mem::take(&mut window.is_stale) {
                true => draw::all(n, window, &common, &mut page),
                false => draw::paper(n, window, common.tools, &mut page),
            }
            let look = Look {
                has_grid: common.has_grid,
                lines: window.board.lines(common.tools.tool == Tool::Lasso),
            };
            let dirty = window.board.sheet.take_dirty();
            let image = window.board.sheet.image();
            let news = window.screen.update(now, &window.lens, image, dirty, look);
            match news {
                Ok(Some(News::Memory(props, [left, top, width, height]))) => {
                    page.put("buffer", &format!("pixels{n}"), &props);
                    let place = [
                        val("background-image", format!("$buf(pixels{n})")),
                        val("left", left.to_string()),
                        val("top", top.to_string()),
                        val("width", width.to_string()),
                        val("height", height.to_string()),
                    ];
                    page.patch("view", &format!("pic{n}"), &place);
                }
                Ok(Some(News::Frame(props))) => {
                    page.patch("buffer", &format!("pixels{n}"), &props);
                }
                Ok(None) => {}
                Err(e) => tracing::error!("can't show an image: {e}"),
            }
            if std::mem::take(&mut window.focuses) {
                page.focus(&format!("letters{n}-{}", window.round), &window.seat);
            }
        }
        page.send(&self.out);
    }

    /// Another size, around a point of the image or what is in the middle
    fn zoom(&mut self, n: u64, zoom: f64, point: Option<(f64, f64)>) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        let zoom = zoom.clamp(ZOOMS[0], ZOOMS[ZOOMS.len() - 1]);
        if zoom == window.lens.zoom {
            return;
        }
        let scroll = window.lens.scroll_for(zoom, point);
        let margin = window.lens.margin;
        window.lens.zoom = zoom;
        window.is_zoomed = true;
        window.center();
        let scroll = (
            scroll.0 + window.lens.margin.0 - margin.0,
            scroll.1 + window.lens.margin.1 - margin.1,
        );
        // It can't go further than to the end.
        let whole = draw::whole(window);
        let space = window.lens.space;
        window.lens.scroll = (
            scroll.0.min(whole.0 - space.0).max(0.0),
            scroll.1.min(whole.1 - space.1).max(0.0),
        );
        window.is_stale = true;
        let scroll = window.lens.scroll;
        // The view has to have its new size before.
        self.draw(Instant::now());
        let to = [
            val("x", scroll.0.to_string()),
            val("y", scroll.1.to_string()),
        ];
        self.page(|page| page.message("scroll-to", &format!("stage{n}"), &to));
    }

    fn step_zoom(&mut self, n: u64, is_in: bool, point: Option<(f64, f64)>) {
        if let Some(window) = self.windows.get(&n) {
            self.zoom(n, window.lens.next(is_in), point);
        }
    }

    // Windows

    fn show(&mut self, mut window: Window, seat: &str) -> u64 {
        let n = self.number();
        window.number = n;
        seat.clone_into(&mut window.seat);
        self.page(|page| draw::window(n, &window, page));
        self.windows.insert(n, window);
        self.front = n;
        n
    }

    fn unnamed(&mut self) -> String {
        self.count += 1;
        match self.count {
            1 => tr!("Untitled").to_owned(),
            count => tr!("Untitled {count}", count),
        }
    }

    fn create(&mut self, seat: &str) -> u64 {
        let name = self.unnamed();
        self.show(Window::blank(name), seat)
    }

    /// Show it in a window that nobody has used, or in a new one.
    fn put(&mut self, window: Window, seat: &str) {
        let front = self.front;
        let free = self.windows.iter().filter(|(_, w)| w.is_untouched());
        let free = free.map(|(n, _)| *n).max_by_key(|n| *n == front);
        match free.and_then(|n| self.windows.get_mut(&n)) {
            Some(old) => old.replace(window),
            None => {
                self.show(window, seat);
            }
        }
    }

    fn open(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            let there = self.windows.iter().find(|(_, w)| w.is_of(&path));
            if let Some(n) = there.map(|(n, _)| *n) {
                self.page(|page| page.message("activate", &format!("w{n}"), &[]));
                continue;
            }
            let title = tr!("Opening “{name}”", name = file::name_of(&path));
            self.work(title, move || {
                let result = file::open(&path);
                Done::Opened(path, result)
            });
        }
    }

    fn opened(&mut self, path: PathBuf, result: Result<Opened, String>) {
        match result {
            Ok(opened) => {
                if !self.windows.values().any(|w| w.is_of(&path)) {
                    self.remember(&path);
                    self.put(Window::of_file(opened), "");
                }
            }
            Err(why) => {
                let title = tr!("“{name}” couldn’t be opened", name = file::name_of(&path));
                self.fail(None, title, why);
            }
        }
    }

    /// Something didn't work. Without a window that it is about, it is the one in front.
    fn fail(&mut self, n: Option<u64>, title: String, why: String) {
        let n = n.unwrap_or(self.front);
        let n = match self.windows.contains_key(&n) {
            true => n,
            false => self.create(""),
        };
        self.ask(n, Ask::Error(title, why));
    }

    /// Put a file at the start of those that were used last.
    fn remember(&mut self, path: &Path) {
        let path = path.to_string_lossy().into_owned();
        if self.recent.first() == Some(&path) || path.contains('\n') {
            return;
        }
        self.recent.retain(|r| *r != path);
        self.recent.insert(0, path);
        self.recent.truncate(RECENT);
        self.set_recent();
    }

    fn set_recent(&mut self) {
        let props = [val("value", self.recent.join("\n")), val("type", "list")];
        self.page(|page| page.message("set", "set-recent", &props));
        self.renew();
    }

    // Asking

    fn ask(&mut self, n: u64, ask: Ask) {
        self.end_ask(n);
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        window.asked += 1;
        let mut page = Page::new(());
        draw::ask(n, window, &ask, &mut page);
        window.ask = Some(ask);
        page.send(&self.out);
    }

    /// Returns what was asked.
    fn end_ask(&mut self, n: u64) -> Option<Ask> {
        let window = self.windows.get_mut(&n)?;
        let ask = window.ask.take()?;
        let id = format!("ask{n}-{}", window.asked);
        self.page(|page| page.remove("alert", &id));
        Some(ask)
    }

    fn answer(&mut self, n: u64, answer: &str) {
        let Some(ask) = self.end_ask(n) else {
            return;
        };
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        match (ask, answer) {
            (Ask::Unsaved, "save") => self.save(n),
            (Ask::Unsaved, "discard") => {
                window.is_lost = true;
                self.close(n);
            }
            (Ask::Conflict | Ask::Exists, "yes") => {
                window.may_replace = true;
                self.save(n);
            }
            (Ask::Changed(_) | Ask::Conflict | Ask::Revert, "load") => {
                self.stay(n);
                self.reload(n);
            }
            (Ask::Changed(stamp), _) => {
                // The next change of the file is another one.
                window.stamp = Some(stamp);
                window.board.sheet.set_unsaved();
                window.is_stale = true;
            }
            _ => self.stay(n),
        }
    }

    /// Nobody wants to close or save anything any more.
    fn stay(&mut self, n: u64) {
        self.is_closing = false;
        for window in self.windows.values_mut() {
            window.is_lost = false;
            window.closes = false;
        }
        if let Some(window) = self.windows.get_mut(&n) {
            window.target = None;
            window.may_replace = false;
        }
    }

    // Files

    fn save(&mut self, n: u64) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        if window.is_saving {
            return;
        }
        window.board.finish(&mut self.tools);
        window.is_stale = true;
        let own = window.path.clone().zip(window.format);
        let is_other = window.target.is_some();
        let Some((path, format)) = window.target.clone().or(own) else {
            return self.save_as(n);
        };
        if !is_other && !window.is_changed() && !window.is_gone {
            return self.saved(n);
        }
        let expected = window.stamp.filter(|_| !is_other && !window.may_replace);
        let quality = self.settings.number("jpeg-quality") as u8;
        let state = window.board.sheet.state();
        let image = window.board.sheet.image().clone();
        window.is_saving = true;
        let title = tr!("Saving “{name}”", name = file::name_of(&path));
        self.work(title, move || {
            let data = file::encode(&image, format, quality, pixels::WHITE);
            let result = match data {
                Ok(data) => file::save(&path, &data, expected),
                Err(why) => Err(Problem::Other(why)),
            };
            Done::Saved(n, path, format, state, result)
        });
    }

    fn written(
        &mut self,
        n: u64,
        path: PathBuf,
        format: Format,
        state: u64,
        result: Result<Stamp, Problem>,
    ) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        window.is_saving = false;
        window.may_replace = false;
        window.is_stale = true;
        match result {
            Ok(stamp) => {
                // Someone may have chosen another place in the meantime.
                window.target.take_if(|(target, _)| *target == path);
                let is_next = window.target.is_some() && window.ask.is_none();
                window.name = file::name_of(&path);
                window.folder = path.parent().map(Path::to_owned);
                window.path = Some(path.clone());
                window.format = Some(format);
                window.stamp = Some(stamp);
                window.is_gone = false;
                window.board.sheet.set_saved(state);
                self.remember(&path);
                match is_next {
                    true => self.save(n),
                    false => self.saved(n),
                }
            }
            Err(Problem::Changed) => self.ask(n, Ask::Conflict),
            Err(Problem::Other(why)) => {
                self.stay(n);
                let title = tr!("“{name}” couldn’t be saved", name = file::name_of(&path));
                self.ask(n, Ask::Error(title, why));
            }
        }
    }

    /// Go on with what should happen then.
    fn saved(&mut self, n: u64) {
        let window = self.windows.get_mut(&n);
        if window.is_some_and(|w| std::mem::take(&mut w.closes)) {
            // Someone may have drawn something since.
            self.close(n);
        }
    }

    fn save_as(&mut self, n: u64) {
        let Some(window) = self.windows.get(&n) else {
            return;
        };
        let mut props = vec![
            val("parent", format!("w{n}")),
            val("mode", "save"),
            val("title", tr!("Save As")),
            val("accept", tr!("Save")),
            val("name", file::suggestion(&window.name, window.format)),
            val("filters", FORMATS),
            val("filter", window.format.unwrap_or(Format::Png).label()),
        ];
        let folder = window.folder.as_ref();
        props.extend(folder.map(|f| val("folder", f.to_string_lossy())));
        self.page(|page| page.put("file-dialog", &format!("to{n}"), &props));
    }

    /// Someone has said where to save it.
    fn save_to(&mut self, n: u64, path: PathBuf, filter: &str) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        let other = Format::by_label(filter).unwrap_or(Format::Png);
        let (target, format) = file::target(path.clone(), other);
        // The dialog has only asked about the name that was typed.
        let is_asked = target != path && target.exists();
        window.target = Some((target, format));
        match is_asked {
            true => self.ask(n, Ask::Exists),
            false => self.save(n),
        }
    }

    fn reload(&mut self, n: u64) {
        let path = self.windows.get(&n).and_then(|w| w.path.clone());
        let Some(path) = path else {
            return;
        };
        let title = tr!("Opening “{name}”", name = file::name_of(&path));
        self.work(title, move || Done::Reloaded(n, file::open(&path)));
    }

    /// Whether others have changed a file
    fn check(&mut self, n: u64) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        if window.is_saving || window.ask.is_some() {
            return;
        }
        let (Some(path), Some(known)) = (&window.path, window.stamp) else {
            return;
        };
        let Ok(stamp) = Stamp::of(path) else {
            return;
        };
        if window.is_gone != stamp.is_none() {
            window.is_gone = stamp.is_none();
            window.is_stale = true;
        }
        if let Some(stamp) = stamp.filter(|s| *s != known) {
            self.ask(n, Ask::Changed(stamp));
        }
    }

    fn tick(&mut self, now: Instant) {
        let all: Vec<u64> = self.windows.keys().copied().collect();
        all.into_iter().for_each(|n| self.check(n));
        let mut page = Page::new(());
        for (id, work) in &mut self.works {
            if !work.is_shown && now.duration_since(work.since) >= TICK {
                work.is_shown = true;
                let props = [val("title", &*work.title), val("app-id", APP)];
                page.put("task", &format!("task{id}"), &props);
            }
        }
        page.send(&self.out);
    }

    fn share(&mut self, n: u64, seat: &str) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        window.board.finish(&mut self.tools);
        window.is_stale = true;
        // A file that has all of it is shared as it is.
        if let Some(path) = window
            .path
            .as_ref()
            .filter(|_| !window.is_changed() && !window.is_gone)
        {
            let what = vec![val("paths", path.to_string_lossy())];
            return self
                .page(|page| share::ask(&format!("share{n}"), &format!("w{n}"), what, seat, page));
        }
        let image = window.board.sheet.image().clone();
        let seat = seat.to_owned();
        self.work(tr!("Preparing Image").into(), move || {
            Done::Shared(
                n,
                seat,
                file::encode(&image, Format::Png, 100, pixels::WHITE),
            )
        });
    }

    fn shared(&mut self, n: u64, seat: &str, data: Result<Vec<u8>, String>) {
        let Some(window) = self.windows.get(&n) else {
            return;
        };
        let name = file::suggestion(&window.name, None);
        let what =
            data.and_then(|data| share::data(&data, &name, PNG).map_err(|e| format!("{e}.")));
        match what {
            Ok(what) => self.page(|page| {
                share::ask(&format!("share{n}"), &format!("w{n}"), what, seat, page);
            }),
            Err(why) => self.fail(Some(n), tr!("The image couldn’t be shared").into(), why),
        }
    }

    // Closing

    /// Without asking
    fn drop_window(&mut self, n: u64) {
        self.end_ask(n);
        let Some(window) = self.windows.remove(&n) else {
            return;
        };
        self.page(|page| {
            if window.has_fonts {
                page.remove("font-dialog", &format!("fonts{n}"));
            }
            if window.sizing.is_some() {
                page.remove("app-window", &format!("size{n}"));
            }
            page.remove("menu", &format!("menu{n}"));
            page.remove("app-window", &format!("w{n}"));
            if window.screen.is_there() {
                page.remove("buffer", &format!("pixels{n}"));
            }
        });
        if self.front == n {
            self.front = self.windows.keys().next_back().copied().unwrap_or(0);
        }
        if self.windows.is_empty() {
            self.settings.close(&self.out);
        }
    }

    /// Ask first if something isn't saved.
    fn close(&mut self, n: u64) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        if !window.is_done() {
            window.closes = true;
            // It closes by itself once it is saved.
            if !window.is_saving {
                self.ask(n, Ask::Unsaved);
            }
            return;
        }
        match self.is_closing {
            true => self.close_next(),
            false => self.drop_window(n),
        }
    }

    /// Ask for one after the other what to do with it. All are there until that is known, so that nothing is closed if
    /// someone changes their mind.
    fn close_next(&mut self) {
        let next = self.windows.iter().find(|(_, w)| !w.is_done());
        match next.map(|(n, _)| *n) {
            Some(n) => {
                self.page(|page| page.message("activate", &format!("w{n}"), &[]));
                self.close(n);
            }
            None => {
                self.is_closing = false;
                let all: Vec<u64> = self.windows.keys().copied().collect();
                all.into_iter().for_each(|n| self.drop_window(n));
                self.settings.close(&self.out);
            }
        }
    }

    // The clipboard

    fn copy(&mut self, n: u64, seat: &str) {
        let Some(window) = self.windows.get(&n) else {
            return;
        };
        let image = window.board.copy();
        let id = format!("copy{}", self.number());
        let props = with_seat(vec![val("types", PNG), val("name", tr!("Image"))], seat);
        let copied = Copied {
            id: id.clone(),
            seat: seat.to_owned(),
            image: image.clone(),
            file: None,
            waiting: Vec::new(),
        };
        self.clips.remove(seat);
        let old = self.copied.replace(copied);
        self.page(|page| {
            page.put("clipboard", &id, &props);
            if let Some(old) = &old {
                page.remove("clipboard", &old.id);
            }
        });
        self.refuse(old);
        self.renew();
        self.work(tr!("Copying Image").into(), move || {
            let data = file::encode(&image, Format::Png, 100, pixels::WHITE);
            let file = data.and_then(|data| in_memory(&data).map_err(|e| format!("{e}.")));
            Done::Copied(id, file)
        });
    }

    /// Those who still wait for it don't get it any more.
    fn refuse(&self, copied: Option<Copied>) {
        for (seq, _) in copied.into_iter().flat_map(|c| c.waiting) {
            let error = [val("error", "failed")];
            self.out.batch(|em| em.response("paste", seq, &error));
        }
    }

    /// Someone wants what we have copied.
    fn give(&mut self, seq: u64, target: &str, props: &[Prop]) {
        let target = target.rsplit(':').next().unwrap_or_default();
        let wanted = get(props, "type").unwrap_or("*/*");
        let copied = self.copied.as_mut().filter(|c| c.id == target);
        let error = match copied {
            None => "failed",
            Some(_) if byo::mime::choose(&[PNG], wanted).is_none() => "no-such-type",
            Some(copied) => {
                let is_inline = has(props, "inline");
                match &copied.file {
                    Some(file) => {
                        let answer = lent(file, is_inline);
                        self.out.batch(|em| em.response("paste", seq, &answer));
                    }
                    None => copied.waiting.push((seq, is_inline)),
                }
                return;
            }
        };
        let error = [val("error", error)];
        self.out.batch(|em| em.response("paste", seq, &error));
    }

    fn copied(&mut self, id: &str, file: Result<File, String>) {
        let Some(copied) = self.copied.as_mut().filter(|c| c.id == id) else {
            return;
        };
        let waiting = std::mem::take(&mut copied.waiting);
        for (seq, is_inline) in waiting {
            let answer = match &file {
                Ok(file) => lent(file, is_inline),
                Err(_) => vec![val("error", "failed")],
            };
            self.out.batch(|em| em.response("paste", seq, &answer));
        }
        match file {
            Ok(file) => copied.file = Some(file),
            Err(e) => tracing::error!("can't copy an image: {e}"),
        }
    }

    /// Before we end, `byo-clipboard` takes what was copied, and says so with a `clipboard` of its own.
    fn hand_over(&mut self, inputs: &mpsc::Receiver<Input>) {
        let Some(id) = self.copied.as_ref().map(|c| c.id.clone()) else {
            return;
        };
        self.page(|page| page.patch("clipboard", &id, &[flag("leaving")]));
        let end = Instant::now() + Duration::from_secs(2);
        while self.copied.is_some() {
            match inputs.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Input::End) | Err(_) => return,
                Ok(input) => {
                    self.take(input);
                }
            }
        }
    }

    /// Someone else has copied something.
    fn clipboard(&mut self, id: &str, props: &[Prop]) {
        let is_own = id.split_once(':').is_none_or(|(c, _)| c == self.client);
        if is_own || has(props, "primary") {
            return;
        }
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let types = get(props, "types").unwrap_or_default().to_owned();
        // There is only one at a time.
        let old = self.copied.take_if(|c| seat.is_empty() || c.seat == seat);
        self.clips.insert(seat, (id.to_owned(), types));
        if let Some(old) = old {
            self.page(|page| page.remove("clipboard", &old.id));
            self.refuse(Some(old));
        }
        self.renew();
    }

    /// Into a window, or as a new image
    fn paste(&mut self, n: Option<u64>, seat: &str) {
        if let Some(copied) = self.copied.as_ref().filter(|c| c.seat == seat) {
            let image = copied.image.clone();
            return self.insert(n, None, Ok(image));
        }
        let Some((clip, types)) = self.clips.get(seat).or(self.clips.get("")).cloned() else {
            return;
        };
        let kind = match () {
            () if has_type(&types, is_image) => IMAGES,
            () if has_type(&types, is_list) => LIST,
            () => return,
        };
        self.request_paste(&clip, kind, Asked::Pasted(n));
    }

    fn request_paste(&mut self, from: &str, kind: &str, asked: Asked) {
        let seq = self.number();
        self.asked.insert(seq, asked);
        self.out
            .batch(|em| em.request("paste", seq, from, &[val("type", kind)]));
    }

    fn responded(&mut self, seq: u64, props: &[Prop]) {
        let Some(asked) = self.asked.remove(&seq) else {
            return;
        };
        // It has to be opened at once, before the owner closes it.
        let data = pasted(props);
        let has_list = get(props, "type").is_some_and(is_list);
        let paths = match &data {
            Ok(data) if has_list => uri::to_paths(&String::from_utf8_lossy(data)),
            _ => Vec::new(),
        };
        let (n, at) = match asked {
            Asked::Dropped(drag, n, at) => {
                let action = data.is_ok().then(|| val("action", "copy"));
                self.page(|page| page.message("dropped", &drag, action.as_slice()));
                if has_list {
                    return self.open(paths);
                }
                (Some(n), Some(at))
            }
            Asked::Pasted(n) => (n, None),
        };
        self.work(tr!("Pasting Image").into(), move || {
            let image = match paths.first() {
                Some(path) => file::open(path).map(|opened| opened.image),
                None => data.and_then(|data| file::decode(&data)),
            };
            Done::Pasted(n, at, image)
        });
    }

    fn insert(&mut self, n: Option<u64>, at: Option<(i32, i32)>, image: Result<Image, String>) {
        let image = match image {
            Ok(image) => image,
            Err(why) => return self.fail(n, tr!("The image couldn’t be pasted").into(), why),
        };
        let Some(n) = n else {
            let name = self.unnamed();
            return self.put(Window::of_image(name, image), "");
        };
        self.choose(Tool::Select);
        if let Some(window) = self.windows.get_mut(&n) {
            let corner = window.lens.point(window.lens.scroll);
            let corner = (corner.0.max(0.0) as i32, corner.1.max(0.0) as i32);
            window
                .board
                .paste(image, at.unwrap_or(corner), &mut self.tools);
        }
    }

    // What people do

    /// Take another tool. What wasn't finished with the last one is now.
    fn choose(&mut self, tool: Tool) {
        // These only have a look at it.
        if !matches!(tool, Tool::Picker | Tool::Magnifier) && tool != self.tools.tool {
            for window in self.windows.values_mut() {
                window.board.finish(&mut self.tools);
            }
        }
        self.tools.choose(tool);
        self.renew();
    }

    /// Colors or options are different.
    fn changed(&mut self) {
        for window in self.windows.values_mut() {
            window.board.refresh(&self.tools);
        }
        self.renew();
    }

    /// Something from the menu, the toolbar or a key. Returns whether there is such a thing.
    fn act(&mut self, n: u64, name: &str, seat: &str) -> bool {
        if let Some(at) = name.strip_prefix("recent-") {
            let path = at.parse().ok().and_then(|at: usize| self.recent.get(at));
            let path = path.map(PathBuf::from);
            self.open(path.into_iter().collect());
            return true;
        }
        match name {
            "new" => {
                self.create(seat);
                return true;
            }
            "new-clipboard" => {
                self.paste(None, seat);
                return true;
            }
            "settings" => {
                self.settings.show(seat, &self.out);
                return true;
            }
            "forget" => {
                self.recent.clear();
                self.set_recent();
                return true;
            }
            "grid" => {
                let has_grid = !self.settings.is("grid");
                self.settings.set("grid", &has_grid.to_string(), &self.out);
                self.renew();
                return true;
            }
            "swap" => {
                self.tools.colors.swap(0, 1);
                self.changed();
                return true;
            }
            _ => {}
        }
        let Some(window) = self.windows.get_mut(&n) else {
            return false;
        };
        window.is_stale = true;
        let tools = &mut self.tools;
        if let Some(turn) = Turn::by_name(name) {
            window.board.turn(turn, tools);
            return true;
        }
        match name {
            "open" => {
                let mut props = vec![
                    val("parent", format!("w{n}")),
                    val("mode", "open"),
                    flag("multiple"),
                    val("filters", filters()),
                ];
                let folder = window.folder.as_ref();
                props.extend(folder.map(|f| val("folder", f.to_string_lossy())));
                self.page(|page| page.put("file-dialog", &format!("from{n}"), &props));
            }
            "close" => self.close(n),
            "save" => self.save(n),
            "save-as" => {
                window.board.finish(tools);
                self.save_as(n);
            }
            "share" => self.share(n, seat),
            "revert" if window.path.is_some() => match window.is_changed() {
                true => self.ask(n, Ask::Revert),
                false => self.reload(n),
            },
            "undo" => {
                window.board.undo(tools);
            }
            "redo" => {
                window.board.redo(tools);
            }
            "cut" => {
                if window.board.selection.is_none() {
                    return false;
                }
                self.copy(n, seat);
                if let Some(window) = self.windows.get_mut(&n) {
                    window.board.delete(&self.tools);
                }
            }
            "copy" => self.copy(n, seat),
            "paste" => self.paste(Some(n), seat),
            "delete" => return window.board.delete(tools),
            "select-all" => {
                self.choose(Tool::Select);
                if let Some(window) = self.windows.get_mut(&n) {
                    window.board.select_all(&mut self.tools);
                }
            }
            "deselect" => window.board.deselect(),
            "crop" => window.board.crop(tools),
            "resize" | "canvas" => {
                // Pieces that aren't finished would be lost in between.
                window.board.finish(tools);
                if window.sizing.is_none() {
                    let sizing = Sizing::new(name == "canvas", window.size());
                    window.shown.sheet.clear();
                    let mut page = Page::new(());
                    draw::sheet(n, &sizing, &mut page);
                    window.sizing = Some(sizing);
                    page.send(&self.out);
                }
            }
            "invert" => window.board.invert(tools),
            "clear" => {
                let is_clear = !window.board.is_clear;
                window.board.set_clear(is_clear, tools);
            }
            "zoom-in" => self.step_zoom(n, true, None),
            "zoom-out" => self.step_zoom(n, false, None),
            "actual" => self.zoom(n, 1.0, None),
            "fit" => {
                let zoom = window.lens.fit(window.size());
                self.zoom(n, zoom, None);
            }
            "toolbar" => {
                let props = with_seat(Vec::new(), seat);
                self.page(|page| page.message("customize", &format!("bar{n}"), &props));
            }
            "full" => {
                let is_full = window.is_full;
                self.page(|page| page.toggle_full(&format!("w{n}"), is_full));
            }
            _ => return false,
        }
        true
    }

    /// Something in the options of a tool
    fn set_option(&mut self, n: u64, name: &str) -> bool {
        let (kind, value) = name.split_once('-').unwrap_or((name, ""));
        match kind {
            "opaque" => self.tools.leaves_out = false,
            "through" => self.tools.leaves_out = true,
            "size" => self.tools.set_size(value.parse().unwrap_or(1)),
            "tolerance" => self.tools.tolerance = value.parse().unwrap_or(0),
            "zoom" => {
                self.zoom(n, value.parse().unwrap_or(1.0), None);
                return true;
            }
            "font" => {
                if let Some(window) = self.windows.get_mut(&n) {
                    window.has_fonts = true;
                }
                self.page(|page| draw::fonts(n, &self.tools, page));
                return true;
            }
            "brush" => {
                let mut all = brush::Brush::ALL.into_iter();
                if let Some((brush, ..)) = all.find(|(_, name, _)| *name == value) {
                    self.tools.brush = brush;
                }
            }
            "fill" => {
                let mut all = Fill::ALL.into_iter();
                if let Some((fill, ..)) = all.find(|(_, name, _)| *name == value) {
                    self.tools.fill = fill;
                }
            }
            _ => return false,
        }
        self.changed();
        true
    }

    /// The pointer on the image. Returns whether it was handled.
    fn pointer(&mut self, n: u64, kind: &str, props: &[Prop], seat: &str) -> bool {
        let Some(window) = self.windows.get_mut(&n) else {
            return false;
        };
        let at = |name| number(props, name).unwrap_or(0.0);
        let point = window.lens.point((at("x"), at("y")));
        let client = (at("client-x"), at("client-y"));
        let button = get(props, "button").unwrap_or("0");
        let held = Held {
            is_right: button == "2",
            shift: has(props, "mod-shift"),
            copies: has(props, "mod-ctrl") || has(props, "mod-alt"),
            near: 5.0 / window.lens.zoom,
        };
        let pixel = (point.0.floor() as i32, point.1.floor() as i32);
        match kind {
            "pointerdown" => {
                window.pointer = Some(pixel);
                // It isn't for what is below the box, though it got here.
                let writing = window.board.writing.as_ref();
                if writing.is_some_and(|w| w.area.has(pixel.0, pixel.1)) {
                    return false;
                }
                window.is_stale = true;
                window.grabbed = (button == "1").then_some(client);
                self.page(|page| page.focus(&format!("body{n}"), seat));
                if button == "1" {
                    return true;
                }
                if self.tools.tool == Tool::Magnifier {
                    let is_in = !held.is_right && !held.copies;
                    self.step_zoom(n, is_in, Some(point));
                    return true;
                }
                if held.is_right && self.tools.tool.is_selecting() {
                    self.open_menu(n, props);
                    return true;
                }
                let window = self.windows.get_mut(&n);
                if window.is_some_and(|w| w.board.down(&mut self.tools, point, held)) {
                    self.changed();
                }
            }
            "pointermove" => {
                window.pointer = Some(pixel);
                if let Some(old) = &mut window.grabbed {
                    let by = (old.0 - client.0, old.1 - client.1);
                    *old = client;
                    let by = [val("dx", by.0.to_string()), val("dy", by.1.to_string())];
                    self.page(|page| page.message("scroll-by", &format!("stage{n}"), &by));
                } else if window.board.is_busy() {
                    window.board.drag(&self.tools, point, held);
                }
            }
            "pointerup" => {
                window.grabbed = None;
                window.is_stale = true;
                let was_writing = window.board.writing.is_some();
                window.board.up(&self.tools, held);
                if !was_writing && window.board.writing.is_some() {
                    window.round += 1;
                    window.focuses = true;
                }
            }
            "pointercancel" => {
                window.grabbed = None;
                window.is_stale = true;
                window.board.cancel(&self.tools);
            }
            "pointerleave" => window.pointer = None,
            "dblclick" => {
                window.is_stale = true;
                window.board.double();
            }
            _ => return false,
        }
        true
    }

    fn open_menu(&mut self, n: u64, props: &[Prop]) {
        let Some(window) = self.windows.get(&n) else {
            return;
        };
        let is_selected = window.board.selection.is_some();
        let items: [context::Item; 11] = [
            ("cut", tr!("Cut"), is_selected),
            ("copy", tr!("Copy"), true),
            ("paste", tr!("Paste"), self.can_paste()),
            ("delete", tr!("Delete"), is_selected),
            ("-", "", true),
            ("select-all", tr!("Select All"), true),
            ("crop", tr!("Crop to Selection"), is_selected),
            ("-", "", true),
            ("turn-right", tr!("Rotate Right"), true),
            ("flip-across", tr!("Flip Horizontal"), true),
            ("flip-down", tr!("Flip Vertical"), true),
        ];
        self.popup = Some(n);
        self.page(|page| context::open("popup", props, &items, page));
    }

    /// One of the handles of what is selected. `name` says which one.
    fn grip(&mut self, n: u64, name: &str, kind: &str, props: &[Prop]) -> bool {
        let side = draw::SIDES.iter().find(|(_, s)| *s == name);
        let (Some(window), Some((side, _))) = (self.windows.get_mut(&n), side) else {
            return false;
        };
        let at = |name| number(props, name).unwrap_or(0.0);
        let client = (at("client-x"), at("client-y"));
        match kind {
            "pointerdown" => {
                window.grip = Some((*side, client));
                window.board.grab();
            }
            "pointermove" => {
                let Some((side, from)) = window.grip else {
                    return false;
                };
                let zoom = window.lens.zoom;
                let by = ((client.0 - from.0) / zoom, (client.1 - from.1) / zoom);
                window
                    .board
                    .pull(side, by, has(props, "mod-shift"), &self.tools);
            }
            "pointerup" => {
                window.grip = None;
                window.board.up(&self.tools, Held::default());
            }
            "pointercancel" => {
                window.grip = None;
                window.board.cancel(&self.tools);
            }
            _ => return false,
        }
        window.is_stale = true;
        true
    }

    /// One of the handles of the canvas
    fn edge(&mut self, n: u64, name: &str, kind: &str, props: &[Prop]) -> bool {
        let side = draw::SIDES.iter().find(|(_, s)| *s == name);
        let (Some(window), Some((side, _))) = (self.windows.get_mut(&n), side) else {
            return false;
        };
        let at = |name| number(props, name).unwrap_or(0.0);
        let client = (at("client-x"), at("client-y"));
        match kind {
            "pointerdown" => {
                window.board.finish(&mut self.tools);
                let size = window.size();
                window.edge = Some(Edge {
                    side: *side,
                    from: client,
                    size,
                    new: size,
                });
            }
            "pointermove" => {
                let zoom = window.lens.zoom;
                let Some(edge) = &mut window.edge else {
                    return false;
                };
                let new = |old: u32, side: i32, by: f64| {
                    let new = f64::from(old) + f64::from(side) * by / zoom;
                    new.round().clamp(1.0, f64::from(pixels::MOST_SIDE)) as u32
                };
                let new = (
                    new(edge.size.0, edge.side.0, client.0 - edge.from.0),
                    new(edge.size.1, edge.side.1, client.1 - edge.from.1),
                );
                if pixels::can_be(new.0, new.1) {
                    edge.new = new;
                }
            }
            "pointerup" => {
                if let Some(edge) = window.edge.take()
                    && edge.new != edge.size
                {
                    window
                        .board
                        .set_canvas(edge.new.0, edge.new.1, &mut self.tools);
                }
            }
            "pointercancel" => window.edge = None,
            _ => return false,
        }
        window.is_stale = true;
        true
    }

    /// Scroll so that a point of the image is at a place of the window, such as between two fingers.
    fn keep_below(&mut self, n: u64, point: (f64, f64), at: (f64, f64)) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        let (whole, space) = (draw::whole(window), window.lens.space);
        let place = window.lens.place(point);
        let side = |place: f64, at: f64, whole: f64, space: f64| {
            (place - at).min(whole - space).max(0.0).round()
        };
        let scroll = (
            side(place.0, at.0, whole.0, space.0),
            side(place.1, at.1, whole.1, space.1),
        );
        if scroll == window.lens.scroll {
            return;
        }
        window.lens.scroll = scroll;
        let to = [
            val("x", scroll.0.to_string()),
            val("y", scroll.1.to_string()),
        ];
        self.page(|page| page.message("scroll-to", &format!("stage{n}"), &to));
    }

    /// Two fingers, or the wheel with Ctrl
    fn pinch(&mut self, n: u64, props: &[Prop]) -> bool {
        let Some(window) = self.windows.get_mut(&n) else {
            return false;
        };
        let at = |name| number(props, name).unwrap_or(0.0);
        match get(props, "phase").unwrap_or_default() {
            "start" => {
                let lens = &window.lens;
                let point = lens.point((at("x") + lens.scroll.0, at("y") + lens.scroll.1));
                window.pinched = Some((lens.zoom, point));
                true
            }
            "move" => {
                let Some((zoom, point)) = window.pinched else {
                    return false;
                };
                let wanted = zoom * number(props, "scale").unwrap_or(1.0).max(0.001);
                // Pixels are only all equally large in some sizes.
                let far = |zoom: f64| (zoom / wanted).ln().abs();
                let nearest = ZOOMS.into_iter().min_by(|a, b| far(*a).total_cmp(&far(*b)));
                if let Some(zoom) = nearest {
                    self.zoom(n, zoom, Some(point));
                }
                if get(props, "source") == Some("touch") {
                    self.keep_below(n, point, (at("x"), at("y")));
                }
                true
            }
            "end" | "cancel" => window.pinched.take().is_some(),
            _ => false,
        }
    }

    fn key(&mut self, n: u64, props: &[Prop], seat: &str) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&MENUS, props) {
            return self.act(n, name, seat);
        }
        if ["mod-ctrl", "mod-alt", "mod-meta"]
            .iter()
            .any(|name| has(props, name))
        {
            return false;
        }
        let Some(window) = self.windows.get_mut(&n) else {
            return false;
        };
        let step = if has(props, "mod-shift") { 10 } else { 1 };
        let is_handled = match get(props, "key").unwrap_or_default() {
            "Escape" => window.board.escape(&mut self.tools),
            // These are for the text then.
            _ if window.board.writing.is_some() => false,
            "Enter" if window.board.has_shape() => {
                window.board.complete();
                true
            }
            "Delete" | "Backspace" => window.board.delete(&self.tools),
            "ArrowLeft" => window.board.nudge((-step, 0), &self.tools),
            "ArrowRight" => window.board.nudge((step, 0), &self.tools),
            "ArrowUp" => window.board.nudge((0, -step), &self.tools),
            "ArrowDown" => window.board.nudge((0, step), &self.tools),
            key @ ("[" | "]") => {
                let has_changed = self.tools.step_size(key == "]");
                self.renew();
                return has_changed;
            }
            _ => false,
        };
        window.is_stale |= is_handled;
        is_handled
    }

    /// Something in the sheet for another size
    fn size_event(&mut self, n: u64, name: &str, kind: &str, props: &[Prop]) -> bool {
        let Some(window) = self.windows.get_mut(&n) else {
            return false;
        };
        let size = window.size();
        let Some(sizing) = &mut window.sizing else {
            return false;
        };
        let value = get(props, "value").unwrap_or_default();
        let ends = match (name, kind) {
            ("width", "input") => {
                sizing.typed(true, value, size);
                None
            }
            ("height", "input") => {
                sizing.typed(false, value, size);
                None
            }
            ("unit", "change") => {
                sizing.set_unit(value == "percent", size);
                None
            }
            ("keeps", "change") => {
                sizing.keeps_shape = get(props, "checked") == Some("true");
                if sizing.keeps_shape {
                    let width = sizing.width.clone();
                    sizing.typed(true, &width, size);
                }
                None
            }
            ("no", "press") | ("", "close") => Some(false),
            ("yes", "press") => Some(true),
            ("body", "keydown") => match get(props, "key") {
                Some("Escape") => Some(false),
                Some("Enter") => Some(true),
                _ => return false,
            },
            _ => return false,
        };
        window.is_stale = true;
        let Some(is_wanted) = ends else {
            return true;
        };
        let result = sizing.result(size);
        if is_wanted && result.is_none() {
            // It stays until there is something that can be.
            return true;
        }
        let is_canvas = sizing.is_canvas;
        window.sizing = None;
        if let (true, Some((width, height))) = (is_wanted, result) {
            match is_canvas {
                true => window.board.set_canvas(width, height, &mut self.tools),
                false => window.board.resize(width, height, &mut self.tools),
            }
        }
        self.page(|page| {
            page.remove("app-window", &format!("size{n}"));
            page.focus(&format!("body{n}"), "");
        });
        true
    }

    // What others say

    /// Returns whether to go on.
    fn take(&mut self, input: Input) -> bool {
        match input {
            Input::End => return false,
            Input::Commands(commands) => {
                commands.into_iter().for_each(|c| self.command(c));
            }
            Input::Done(id, done) => {
                if self.works.remove(&id).is_some_and(|w| w.is_shown) {
                    self.page(|page| page.remove("task", &format!("task{id}")));
                }
                self.done(*done);
            }
        }
        !(self.windows.is_empty() && self.works.is_empty() && !self.settings.is_open())
    }

    fn done(&mut self, done: Done) {
        match done {
            Done::Opened(path, result) => self.opened(path, result),
            Done::Reloaded(n, Ok(opened)) => {
                if let Some(window) = self.windows.get_mut(&n) {
                    let had_sheet = window.sizing.is_some();
                    window.replace(Window::of_file(opened));
                    if had_sheet {
                        self.page(|page| page.remove("app-window", &format!("size{n}")));
                    }
                }
            }
            Done::Reloaded(n, Err(why)) => {
                self.fail(Some(n), tr!("The file couldn’t be opened").into(), why);
            }
            Done::Saved(n, path, format, state, result) => {
                self.written(n, path, format, state, result);
            }
            Done::Pasted(n, at, image) => self.insert(n, at, image),
            Done::Shared(n, seat, data) => self.shared(n, &seat, data),
            Done::Copied(id, file) => self.copied(&id, file),
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Response { seq, props, .. } => self.responded(seq, &props),
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                if kind.as_str() == "paste" {
                    let target = targets.first().map_or("", |t| t.as_ref());
                    return self.give(seq, target, &props);
                }
                let error = [val("error", "unhandled")];
                self.out.batch(|em| em.response(kind.as_str(), seq, &error));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", is_handled.to_string())];
                if is_handled {
                    match kind.as_str() {
                        "dragover" => answer.push(val("action", "copy")),
                        // All that follows is for the same view.
                        "pointerdown" if is_dragged(&id) => answer.push(val("capture", "true")),
                        _ => {}
                    }
                }
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "release" => {
                if let Some(error) = get(&props, "error") {
                    tracing::warn!("an image can't be shown: {error}");
                }
                let local = target.rsplit(':').next().unwrap_or_default();
                let n = local.strip_prefix("pixels").and_then(|n| n.parse().ok());
                if let Some(window) = n.and_then(|n: u64| self.windows.get_mut(&n)) {
                    window
                        .screen
                        .release(number(&props, "frame").unwrap_or(0.0) as u64);
                }
            }
            Command::Upsert { kind, id, props } if kind == "clipboard" => {
                self.clipboard(&id, &props);
            }
            Command::Destroy { kind, id } if kind == "clipboard" => {
                self.clips.retain(|_, (clip, _)| *clip != *id);
                self.renew();
            }
            _ => {}
        }
    }

    /// Something about the app as a whole
    fn app_event(&mut self, kind: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        match kind {
            "open" | "share" => {
                let paths = get(props, "paths").unwrap_or_default().lines();
                let paths: Vec<PathBuf> = paths.map(PathBuf::from).collect();
                if paths.is_empty() {
                    return false;
                }
                self.open(paths);
            }
            "activate" if self.windows.is_empty() => {
                self.create(seat);
            }
            "action" if get(props, "name") == Some("settings") => {
                self.settings.show(seat, &self.out);
            }
            "action" if get(props, "name") == Some("new") => {
                self.create(seat);
            }
            "quit" => {
                self.is_closing = true;
                self.close_next();
            }
            _ => return false,
        }
        true
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        match (id, kind) {
            ("main", _) => return self.app_event(kind, props),
            ("set-recent", "change") => {
                let paths = get(props, "value").unwrap_or_default().lines();
                let paths = paths.filter(|l| l.starts_with('/')).take(RECENT);
                self.recent = paths.map(str::to_owned).collect();
                self.renew();
                return true;
            }
            ("popup", "close") => {
                self.page(|page| page.remove("popup", id));
                return true;
            }
            _ => {}
        }
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { .. } => {
                self.tools.is_smooth = self.settings.is("smooth");
                self.changed();
                return true;
            }
        }
        if let (Some(name), "activate", Some(n)) = (id.strip_prefix("pop-"), kind, self.popup) {
            return self.act(n, name, seat);
        }
        let at = id.find(|c: char| c.is_ascii_digit()).unwrap_or(id.len());
        let (part, rest) = id.split_at(at);
        let (number_text, rest) = rest.split_once('-').unwrap_or((rest, ""));
        let n = number_text.parse().unwrap_or(0);
        let Some(window) = self.windows.get_mut(&n) else {
            return false;
        };
        if !seat.is_empty() {
            seat.clone_into(&mut window.seat);
        }
        let of = |name| number(props, name).unwrap_or(0.0);
        match (part, kind) {
            ("w", "configure") => {
                window.is_full = get(props, "mode") == Some("fullscreen");
                self.page(|page| page.resize(id, props));
                let is_narrow = of("width") > 0.0 && of("width") < draw::NARROW;
                if let Some(window) = self.windows.get_mut(&n)
                    && window.is_narrow != is_narrow
                {
                    window.is_narrow = is_narrow;
                    window.is_stale = true;
                    self.page(|page| draw::arrange(n, is_narrow, page));
                }
            }
            ("w", "close") => self.close(n),
            ("w", "activate") => {
                self.front = n;
                self.check(n);
            }
            ("stage", "scroll") => {
                window.lens.scroll = (of("scroll-x"), of("scroll-y"));
                return false;
            }
            ("stage", "resize") => {
                window.lens.space = (of("width"), of("height"));
                window.fits |= window.is_narrow && !window.is_zoomed;
                window.is_stale = true;
            }
            ("paper", "resize") => {
                let scale = number(props, "scale").unwrap_or(1.0);
                window.lens.scale = scale.round().clamp(1.0, 8.0);
            }
            ("paper", _) => return self.pointer(n, kind, props, seat),
            ("hold", "pinch") => return self.pinch(n, props),
            ("grip", _) => return self.grip(n, rest, kind, props),
            ("edge", _) => return self.edge(n, rest, kind, props),
            ("body", "keydown") => return self.key(n, props, seat),
            ("body", "dragover") => return has_images(props),
            ("body", "drop") => {
                let drag = get(props, "drag").unwrap_or_default().to_owned();
                let types = get(props, "types").unwrap_or_default();
                let lens = &window.lens;
                let point = lens.point(lens.scroll);
                let at = (point.0.max(0.0) as i32, point.1.max(0.0) as i32);
                let wanted = match has_type(types, is_list) {
                    true => LIST,
                    false => IMAGES,
                };
                self.request_paste(&drag.clone(), wanted, Asked::Dropped(drag, n, at));
            }
            ("letters", "input") if rest == window.round.to_string() => {
                if let Some(writing) = &mut window.board.writing {
                    let text = get(props, "value").unwrap_or_default();
                    text.clone_into(&mut writing.text);
                    window.is_stale = true;
                }
            }
            ("tool", "pointerdown") => {
                let Some(tool) = Tool::by_name(rest) else {
                    return false;
                };
                self.choose(tool);
                self.page(|page| page.focus(&format!("body{n}"), seat));
            }
            ("opt", "pointerdown" | "press") => return self.set_option(n, rest),
            ("color", "pointerdown") => {
                let color = rest.parse().ok().and_then(|at: usize| PALETTE.get(at));
                let Some(color) = color else {
                    return false;
                };
                let which = usize::from(get(props, "button") == Some("2"));
                self.tools.colors[which] = *color;
                self.changed();
            }
            ("ink", "input" | "change") => {
                let color = get(props, "value").and_then(tools::from_hex);
                let which = rest.parse::<usize>().ok().filter(|which| *which < 2);
                let (Some(color), Some(which)) = (color, which) else {
                    return false;
                };
                self.tools.colors[which] = color;
                self.changed();
            }
            ("fonts", "input" | "change") => {
                let font = &mut self.tools.font;
                if let Some(family) = get(props, "family") {
                    family.clone_into(&mut font.family);
                }
                let size = number(props, "size").unwrap_or(font.size.into());
                font.size = size.clamp(4.0, 500.0) as f32;
                let weight = number(props, "weight").unwrap_or(400.0);
                font.weight = weight.clamp(1.0, 1000.0) as f32;
                font.is_italic = has(props, "italic");
                self.renew();
            }
            ("fonts", "close") => {
                window.has_fonts = false;
                self.page(|page| page.remove("font-dialog", id));
            }
            ("do", "press" | "activate") => {
                let name = rest.strip_suffix("-m").unwrap_or(rest);
                return self.act(n, name, seat);
            }
            ("size", "configure") => {
                self.page(|page| page.resize(id, props));
            }
            ("size", _) => return self.size_event(n, rest, kind, props),
            ("ask", "press") => {
                if window.ask.is_none() || rest != window.asked.to_string() {
                    return false;
                }
                self.answer(n, Answer::of(props).button);
            }
            ("share", "done" | "close") => self.page(|page| page.remove("share", id)),
            ("from" | "to", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                let paths = get(props, "paths").unwrap_or_default().lines();
                let mut paths = paths.map(PathBuf::from);
                match (part, kind) {
                    ("from", "select") => self.open(paths.collect()),
                    ("to", "select") => {
                        if let Some(path) = paths.next() {
                            self.save_to(n, path, get(props, "filter").unwrap_or_default());
                        }
                    }
                    ("to", _) => self.stay(n),
                    _ => {}
                }
            }
            _ => return false,
        }
        true
    }

    /// When something happens without anyone doing something
    fn wait(&self) -> Duration {
        let is_soon = |w: &Window| w.board.is_spraying();
        match self.windows.values().any(is_soon) {
            true => SPRAY,
            false => TICK,
        }
    }
}

/// What to answer to someone who gets a file of ours
fn lent(file: &File, is_inline: bool) -> Vec<Prop> {
    let path = byo::memory::path_of(file);
    if !is_inline {
        return vec![val("type", PNG), val("path", path)];
    }
    match byo::memory::read(&path, LARGEST_INLINE) {
        Ok(data) => vec![val("type", PNG), val("data", BASE64_STANDARD.encode(data))],
        Err(_) => vec![val("error", "too-large")],
    }
}

/// Whether something stays pressed until the pointer is released, wherever that is
fn is_dragged(id: &str) -> bool {
    ["paper", "grip", "edge"]
        .iter()
        .any(|start| id.starts_with(start))
}

/// Whether images or files are dragged
fn has_images(props: &[Prop]) -> bool {
    let types = get(props, "types").unwrap_or_default();
    let actions = get(props, "actions");
    let has_website = has_type(types, |t| t == "text/x-moz-url" || t == "text/html");
    let is_usable = has_type(types, is_image) || (has_type(types, is_list) && !has_website);
    is_usable && actions.is_none_or(|all| has_type(all, |a| a == "copy"))
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let out = SharedOut::new(io::stdout());
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "paint".into());
    let mut app = App::new(out, sender.clone(), client);
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        drop(sender.send(Input::End));
    });
    let args = std::env::args_os().skip(1);
    let (settings, paths): (Vec<_>, Vec<_>) = args.partition(|a| a == "--settings");
    let paths = paths.into_iter().map(PathBuf::from);
    let paths = paths.map(|p| std::path::absolute(&p).unwrap_or(p));
    let paths: Vec<PathBuf> = paths.collect();
    if paths.is_empty() && settings.is_empty() {
        app.create("");
    }
    if !settings.is_empty() {
        app.settings.show("", &app.out);
    }
    app.open(paths);
    app.draw(Instant::now());
    let mut last = Instant::now();
    'all: loop {
        match inputs.recv_timeout(app.wait()) {
            Ok(input) => {
                // All that is there already is shown at once.
                let mut next = Some(input);
                while let Some(input) = next {
                    if !app.take(input) {
                        break 'all;
                    }
                    next = inputs.try_recv().ok();
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        app.windows.values_mut().for_each(|w| w.board.spray());
        if last.elapsed() >= TICK {
            last = Instant::now();
            app.tick(last);
        }
        app.draw(Instant::now());
    }
    app.hand_over(&inputs);
    // What is being saved should be all there.
    while !app.works.is_empty() {
        match inputs.recv_timeout(Duration::from_secs(5)) {
            Ok(input) => {
                app.take(input);
            }
            Err(_) => break,
        }
    }
}

#[cfg(test)]
mod tests;
