//! Shows what takes how much space on a disk: as a list of folders, as a map on which each file is as large as its
//! share, and by the kind of files.
//!
//! Threads read the folders (`scan.rs`) into one large tree (`tree.rs`), and another one draws the map
//! (`painter.rs`). All else happens here, in one loop.

mod draw;
mod history;
mod kinds;
mod layout;
mod paint;
mod painter;
mod rows;
mod scan;
mod settings;
mod system;
mod tree;
mod words;

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_kit::alert::Alert;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::trash;
use byo_kit::{context, titles};

use history::{History, Moved};
use kinds::{COUNT, Kind};
use layout::{Look, Map, Rect, Way, Wish};
use paint::Style;
use painter::{Canvas, Picture};
use rows::{Row, Sort};
use scan::{Scan, State};
use system::Volume;
use tree::{ELSEWHERE, Id, Measure, ROOT, Sums, TWICE, Tree};

const APP: &str = "org.byo.DiskUsage";

/// How often the window follows a scan
const EVERY: Duration = Duration::from_millis(400);
/// What takes longer is a task that the panel shows.
const LONG: Duration = Duration::from_secs(3);
/// So many pictures may wait for the compositor. If the window can't be seen, it reads none.
const PICTURES: usize = 3;

const TEXT: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];

/// What of the results is shown
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Both,
    Map,
    List,
}

impl View {
    const ALL: [(Self, &'static str); 3] = [
        (Self::Both, "both"),
        (Self::Map, "map"),
        (Self::List, "list"),
    ];

    fn parse(name: &str) -> Option<Self> {
        let mut all = Self::ALL.into_iter();
        all.find(|(_, n)| *n == name).map(|(view, _)| view)
    }
}

/// What is below the pointer
#[derive(Debug, Clone, Copy, PartialEq)]
struct Hovered {
    node: Id,
    look: Look,
    /// In logical pixels
    rect: Rect,
}

/// The picture that is shown
struct Shown {
    frame: u64,
    canvas: Canvas,
    epoch: u64,
    map: Map,
    wish: Wish,
}

/// The items that the list wants, and what was said about which one is chosen
#[derive(Default)]
struct Table {
    range: (usize, usize),
    selected: String,
    told: String,
}

/// What was drawn last, so that only what is different is sent
#[derive(Default)]
struct Drawn {
    /// The folder that the window is about
    path: Option<PathBuf>,
    page: Option<(bool, View)>,
    bar: Parts,
    menus: Parts,
    start: Parts,
    top: Parts,
    kinds: Parts,
    kind: Option<(usize, String)>,
    rows: Parts,
    foot: Parts,
    labels: Parts,
    marks: Parts,
}

enum Input {
    Commands(Vec<Command>),
    Volumes(Vec<Volume>),
    Picture(Box<io::Result<Picture>>),
    Moved(Moved),
    /// Nobody says anything any more.
    End,
}

struct App {
    out: SharedOut,
    /// For threads
    sender: Sender<Input>,
    painter: Sender<painter::Order>,
    settings: Settings,
    opener: Option<String>,
    is_dark: bool,
    is_open: bool,
    view: View,
    volumes: Option<Vec<Volume>>,

    scan: Option<Arc<Scan>>,
    /// It is another one whenever the numbers of files mean something else.
    epoch: u64,
    began: Instant,
    /// Of the tree that is shown
    version: u64,
    has_task: bool,

    /// The folder that the map shows
    zoom: Id,
    chosen: Option<Id>,
    /// Only files of this kind are in color.
    only: Option<Kind>,
    /// Folders that are open in the list
    open: HashSet<Id>,
    sort: (Sort, bool),
    rows: Vec<Row>,
    kinds: Vec<(Kind, Sums)>,
    table: Table,

    /// How large the map is, and its scale
    size: (f64, f64, f64),
    picture: Option<Shown>,
    /// Those that the compositor may still read
    old: Vec<(u64, Canvas)>,
    spare: Option<Canvas>,
    frame: u64,
    /// The last one that the compositor has read
    released: u64,
    is_painting: bool,
    is_due: bool,
    /// Where the pointer is on the map, in logical pixels
    pointer: Option<(f32, f32)>,
    hovered: Option<Hovered>,
    /// Where the arrow keys go on from, as something without a place of its own can be chosen
    cursor: Option<Rect>,

    history: History,
    notice: String,
    /// What Quick Look shows
    looked: Option<PathBuf>,
    copied: Option<(String, String)>,
    next: u64,
    drawn: Drawn,
}

/// Where on the map an event is, in logical pixels
fn place_of(props: &[Prop]) -> Option<(f32, f32)> {
    Some((number(props, "x")? as f32, number(props, "y")? as f32))
}

impl App {
    fn new(out: SharedOut, sender: Sender<Input>, painter: Sender<painter::Order>) -> Self {
        out.batch(|em| {
            em.observe_many(&["appearance", "opener"])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(settings::DOMAIN, APP, "Disk Usage", &settings::CARDS);
        settings.start(&out);
        Self {
            out,
            sender,
            painter,
            settings,
            opener: None,
            is_dark: true,
            is_open: false,
            view: View::Both,
            volumes: None,
            scan: None,
            epoch: 0,
            began: Instant::now(),
            version: 0,
            has_task: false,
            zoom: ROOT,
            chosen: None,
            only: None,
            open: HashSet::new(),
            sort: (Sort::Size, true),
            rows: Vec::new(),
            kinds: Vec::new(),
            table: Table::default(),
            size: (0.0, 0.0, 1.0),
            picture: None,
            old: Vec::new(),
            spare: None,
            frame: 0,
            released: 0,
            is_painting: false,
            is_due: false,
            pointer: None,
            hovered: None,
            cursor: None,
            history: History::default(),
            notice: String::new(),
            looked: None,
            copied: None,
            next: 0,
            drawn: Drawn::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn ask(&mut self, kind: &str, target: &str, props: &[Prop]) {
        self.next += 1;
        self.out
            .batch(|em| em.request(kind, self.next, target, props));
    }

    fn show(&mut self) {
        if !self.is_open {
            self.is_open = true;
            self.page(draw::window);
            self.draw();
        }
    }

    /// Find out which volumes there are.
    fn look_for_volumes(&self) {
        let sender = self.sender.clone();
        std::thread::spawn(move || drop(sender.send(Input::Volumes(system::volumes()))));
    }

    // -- What there is ------------------------------------------------------------

    fn measure(&self) -> Measure {
        draw::measure_of(self.settings.get("size"))
    }

    fn title_of(&self, tree: &Tree, id: Id) -> String {
        let volumes = self.volumes.iter().flatten();
        let mut volumes = volumes.filter(|_| id == ROOT);
        match volumes.find(|v| v.path == tree.root) {
            Some(volume) => draw::plain(&volume.name),
            None => draw::plain(&tree.title(id)),
        }
    }

    /// How much there should be in the end, if a whole volume is read
    fn expected(&self, tree: &Tree) -> Option<u64> {
        let mut volumes = self.volumes.iter().flatten();
        let volume = volumes.find(|v| v.path == tree.root)?;
        Some(volume.used()).filter(|used| *used > 0)
    }

    /// The name of an item in the menu, if it depends on something
    fn label(&self, name: &str) -> Option<&'static str> {
        match name {
            "undo" | "redo" => Some(self.history.label(name)),
            _ => None,
        }
    }

    /// Whether something from the menu can be done now
    fn can(&self, state: Option<&State>, name: &str) -> bool {
        let is_always = ["scan", "folder", "home", "settings", "close", "toolbar"].contains(&name);
        let Some(state) = state.filter(|_| !is_always) else {
            return is_always;
        };
        let tree = &state.tree;
        let chosen = self.chosen.filter(|id| tree.is_there(*id));
        let is_folder = chosen.is_some_and(|id| tree.is_folder(id));
        // Nothing may change while others read.
        let is_quiet = state.is_over && !self.history.is_busy;
        match name {
            "again" => is_quiet,
            "stop" => !state.is_over,
            "undo" | "redo" => is_quiet && self.history.can(name),
            "both" | "map" | "list" | "sidebar" => true,
            "in" => chosen.is_some_and(|id| self.step_into(tree, id).is_some()),
            "out" | "all" => self.zoom != ROOT,
            "enclosing" => chosen.is_some_and(|id| id != ROOT),
            "open" | "show" | "copy" => chosen.is_some(),
            "look" => chosen.is_some() && !is_folder,
            "refresh" => {
                let is_read = |id| !tree.is(id, ELSEWHERE | TWICE);
                is_quiet && is_folder && chosen.is_some_and(is_read)
            }
            "trash" => {
                let is_ours = |id: Id| id != ROOT && !trash::is_in(&tree.path(id));
                is_quiet && chosen.is_some_and(is_ours)
            }
            _ => false,
        }
    }

    /// The folder in what the map shows that something is in, or is
    fn step_into(&self, tree: &Tree, id: Id) -> Option<Id> {
        let found = tree.up(id).find(|at| tree.parent(*at) == Some(self.zoom));
        found.filter(|at| tree.is_folder(*at) && tree.has_children(*at))
    }

    fn chosen_path(&self) -> Option<PathBuf> {
        let state = self.scan.as_ref()?.lock();
        let id = self.chosen.filter(|id| state.tree.is_there(*id))?;
        Some(state.tree.path(id))
    }

    // -- Scanning -----------------------------------------------------------------

    fn begin(&mut self, path: PathBuf) {
        self.end_scan();
        self.scan = Some(Scan::start(path, self.settings.is("other-volumes")));
        self.forget();
    }

    fn end_scan(&mut self) {
        if let Some(scan) = self.scan.take() {
            scan.stop();
        }
    }

    /// Everything that was about files that had other numbers
    fn forget(&mut self) {
        self.epoch += 1;
        self.began = Instant::now();
        self.zoom = ROOT;
        self.chosen = None;
        self.only = None;
        self.open = [ROOT].into();
        self.hovered = None;
        self.cursor = None;
        self.notice.clear();
        self.history.forget_nodes();
        self.close_look();
        self.renew();
    }

    /// Show what is in the tree now.
    fn renew(&mut self) {
        if let Some(scan) = self.scan.clone() {
            let state = scan.lock();
            self.version = state.version;
            self.arrange(&state);
        }
        self.repaint();
        self.draw();
        self.tell_task();
    }

    /// Have the rows of the list as they should be now.
    fn arrange(&mut self, state: &State) {
        let tree = &state.tree;
        if !tree.is_there(self.zoom) {
            self.zoom = ROOT;
        }
        self.chosen = self.chosen.filter(|id| tree.is_there(*id));
        self.hovered = self.hovered.filter(|h| tree.is_there(h.node));
        let order = rows::Order {
            sort: self.sort.0,
            is_down: self.sort.1,
            measure: self.measure(),
        };
        self.rows = rows::rows(tree, &self.open, order);
    }

    fn is_scanning(&self) -> bool {
        self.scan.as_ref().is_some_and(|scan| !scan.lock().is_over)
    }

    /// Whether there is something new, or will be
    fn is_behind(&self) -> bool {
        self.scan.as_ref().is_some_and(|scan| {
            let state = scan.lock();
            !state.is_over || state.version != self.version
        })
    }

    /// See if there is something new. Returns whether there will be more.
    fn follow(&mut self) -> bool {
        let Some(scan) = &self.scan else {
            return false;
        };
        let (version, is_over) = {
            let state = scan.lock();
            (state.version, state.is_over)
        };
        if version != self.version {
            self.renew();
        }
        !is_over
    }

    /// The panel shows how far a long scan is.
    fn tell_task(&mut self) {
        let is_long = self.is_scanning() && self.began.elapsed() >= LONG;
        if !is_long {
            if std::mem::take(&mut self.has_task) {
                self.page(|page| page.remove("task", "scan"));
            }
            return;
        }
        let Some(scan) = self.scan.clone() else {
            return;
        };
        let state = scan.lock();
        let sums = state.tree.sums(ROOT);
        let mut props = vec![
            val(
                "title",
                format!("Scanning “{}”", self.title_of(&state.tree, ROOT)),
            ),
            val("status", words::files(sums.files)),
            val("app-id", APP),
            val("can", "cancel"),
            flag("default"),
        ];
        if let Some(total) = self.expected(&state.tree) {
            props.push(val("done", sums.allocated.min(total).to_string()));
            props.push(val("total", total.to_string()));
            props.push(val("unit", "bytes"));
        }
        self.page(|page| page.put("task", "scan", &props));
        self.has_task = true;
    }

    // -- The map ------------------------------------------------------------------

    /// How much there is of each kind comes with the map, as one may have to look at everything for that. For all
    /// that was read, it is known, and without a map, nobody else says it.
    fn count_kinds(&mut self) {
        if self.zoom != ROOT && self.view != View::List {
            return;
        }
        if let Some(scan) = self.scan.clone() {
            let kinds = scan.lock().tree.kinds(self.zoom);
            self.set_kinds(kinds);
        }
    }

    fn set_kinds(&mut self, kinds: [Sums; COUNT]) {
        let measure = self.measure();
        self.kinds = Kind::ALL.into_iter().zip(kinds).collect();
        self.kinds.retain(|(_, sums)| sums.files > 0);
        self.kinds
            .sort_by_key(|(_, sums)| std::cmp::Reverse(sums.size(measure)));
    }

    /// Have a new picture of the map, as soon as the last one is done.
    fn repaint(&mut self) {
        self.count_kinds();
        let (width, height, scale) = painter::fit(self.size.0, self.size.1, self.size.2);
        let Some(scan) = &self.scan else {
            return;
        };
        if width < 1.0 || height < 1.0 || self.view == View::List {
            return;
        }
        self.is_due = self.is_painting || self.old.len() >= PICTURES;
        if self.is_due {
            return;
        }
        let order = painter::Order {
            scan: scan.clone(),
            epoch: self.epoch,
            wish: Wish {
                folder: self.zoom,
                width,
                height,
                scale,
                measure: self.measure(),
            },
            style: self.style(),
            spare: self.spare.take(),
        };
        // If the thread is gone, there are no pictures any more.
        self.is_painting = self.painter.send(order).is_ok();
    }

    fn style(&self) -> Style {
        Style {
            is_dark: self.is_dark,
            only: self.only,
        }
    }

    fn painted(&mut self, picture: io::Result<Picture>) {
        self.is_painting = false;
        match picture {
            Ok(picture) if picture.epoch == self.epoch => self.show_picture(picture),
            Ok(picture) => self.spare = Some(picture.canvas),
            Err(e) => {
                // Without memory for it, there is no reason to try again at once.
                tracing::warn!("can't draw the map: {e}");
                return;
            }
        }
        if self.is_due {
            self.repaint();
        }
    }

    fn show_picture(&mut self, picture: Picture) {
        self.frame += 1;
        self.cursor = None;
        self.set_kinds(picture.kinds);
        let mut page = Page::new(());
        page.put("buffer", "tiles", &picture.canvas.props(self.frame));
        if self.frame == 1 {
            let props = [val("background-image", "$buf(tiles)")];
            page.patch("view", "map-picture", &props);
        }
        let labels = draw::labels(&picture.labels, self.only);
        self.drawn.labels.update("map-labels", labels, &mut page);
        page.send(&self.out);
        let new = Shown {
            frame: self.frame,
            canvas: picture.canvas,
            epoch: picture.epoch,
            map: picture.map,
            wish: picture.wish,
        };
        match self.picture.replace(new) {
            // It is on the graphics card, and nobody will say so again.
            Some(old) if old.frame <= self.released => self.spare = Some(old.canvas),
            Some(old) => self.old.push((old.frame, old.canvas)),
            None => {}
        }
        // The pointer is still there, and something else may be below it now.
        self.hovered = self.pointer.and_then(|at| self.below(at));
        self.draw();
    }

    /// The compositor has read all pictures up to this one.
    fn release(&mut self, frame: u64) {
        self.released = self.released.max(frame);
        for (_, canvas) in self.old.extract_if(.., |(old, _)| *old <= frame) {
            self.spare = Some(canvas);
        }
        if self.is_due {
            self.repaint();
        }
    }

    /// The picture, unless it is one of other files
    fn current(&self) -> Option<&Shown> {
        self.picture.as_ref().filter(|p| p.epoch == self.epoch)
    }

    /// What an event of the map is about
    fn at(&self, props: &[Prop]) -> Option<Hovered> {
        self.below(place_of(props)?)
    }

    /// What is at a place of the map, in logical pixels
    fn below(&self, (x, y): (f32, f32)) -> Option<Hovered> {
        let shown = self.current()?;
        let scale = shown.wish.scale;
        let tile = shown.map.hit(x * scale, y * scale)?;
        Some(Hovered {
            node: tile.node,
            look: tile.look,
            rect: tile.rect.unscaled(scale),
        })
    }

    fn hover(&mut self, hovered: Option<Hovered>) {
        if hovered != self.hovered {
            self.hovered = hovered;
            self.draw_marks();
        }
    }

    /// Where what is chosen is on the map
    fn mark(&self, tree: &Tree) -> Option<Rect> {
        let shown = self.current()?;
        if let Some(cursor) = self.cursor {
            return Some(cursor);
        }
        let tile = shown.map.place(tree, self.chosen?)?;
        // Nobody needs a frame around everything.
        let is_all = tile.node == shown.wish.folder;
        (!is_all).then(|| tile.rect.unscaled(shown.wish.scale))
    }

    fn zoom_to(&mut self, folder: Id) {
        if folder != self.zoom {
            self.zoom = folder;
            self.hovered = None;
            self.cursor = None;
            self.repaint();
            self.draw();
        }
    }

    /// The next file in a direction gets chosen.
    fn go(&mut self, way: Way) {
        let Some(scan) = self.scan.clone() else {
            return;
        };
        let found = {
            let state = scan.lock();
            let mark = self.mark(&state.tree);
            self.current().and_then(|shown| {
                let scale = shown.wish.scale;
                let tile = match mark {
                    Some(from) => {
                        // From logical pixels to those of the picture
                        let from = from.unscaled(1.0 / scale);
                        shown.map.next(&from, way)
                    }
                    // The largest one is the first.
                    None => {
                        let area = |t: &layout::Tile| t.rect.width() * t.rect.height();
                        let files = shown.map.tiles.iter().filter(|t| t.look == Look::File);
                        files.max_by(|a, b| area(a).total_cmp(&area(b)))
                    }
                };
                tile.map(|t| (t.node, t.rect.unscaled(scale)))
            })
        };
        if let Some((node, rect)) = found {
            self.choose(Some(node), true);
            self.cursor = Some(rect);
            self.draw_marks();
        }
    }

    // -- Choosing -----------------------------------------------------------------

    /// Show something in the list and on the map. With `reveals`, the list opens and scrolls to it.
    fn choose(&mut self, id: Option<Id>, reveals: bool) {
        self.chosen = id;
        self.cursor = None;
        self.notice.clear();
        let mut zoom = self.zoom;
        if let (Some(id), Some(scan)) = (id, self.scan.clone()) {
            let state = scan.lock();
            let outside = state.tree.up(zoom).find(|at| state.tree.is_inside(id, *at));
            zoom = outside.unwrap_or(ROOT);
            if reveals {
                self.open.extend(state.tree.up(id).skip(1));
                self.arrange(&state);
            }
        }
        if zoom != self.zoom {
            self.zoom = zoom;
            self.repaint();
        }
        self.draw();
        if reveals && let Some(index) = self.index() {
            let index = [val("index", index.to_string())];
            self.page(|page| page.message("reveal", "list", &index));
        }
        if self.looked.is_some() {
            self.look();
        }
    }

    /// The row of what is chosen
    fn index(&self) -> Option<usize> {
        let id = self.chosen?;
        self.rows.iter().position(|r| r.id == id)
    }

    fn choose_kind(&mut self, kind: Option<Kind>) {
        self.only = kind;
        self.repaint();
        self.draw();
    }

    /// Open or close a folder in the list. Returns whether there was something to do.
    fn turn(&mut self, index: usize, is_open: Option<bool>) -> bool {
        let (Some(row), Some(scan)) = (self.rows.get(index).copied(), self.scan.clone()) else {
            return false;
        };
        let state = scan.lock();
        let was_open = self.open.contains(&row.id);
        if !state.tree.has_children(row.id) || is_open == Some(was_open) {
            return false;
        }
        match was_open {
            true => self.open.remove(&row.id),
            false => self.open.insert(row.id),
        };
        self.arrange(&state);
        drop(state);
        self.draw();
        true
    }

    /// Double-clicked, or Enter: the map shows a folder, and files are opened.
    fn open_row(&mut self, index: usize, seat: &str) -> bool {
        let (Some(row), Some(scan)) = (self.rows.get(index).copied(), self.scan.clone()) else {
            return false;
        };
        self.choose(Some(row.id), false);
        let (is_folder, is_empty) = {
            let state = scan.lock();
            (
                state.tree.is_folder(row.id),
                !state.tree.has_children(row.id),
            )
        };
        if !is_folder {
            return self.act("open", seat);
        }
        if self.view == View::List {
            return self.turn(index, None);
        }
        if !is_empty {
            self.zoom_to(row.id);
        }
        true
    }

    /// Left and right close and open, or go to the folder that something is in, and to what is in it.
    fn turn_by_key(&mut self, is_right: bool) -> bool {
        let Some(index) = self.index() else {
            return false;
        };
        if self.turn(index, Some(is_right)) {
            return true;
        }
        let depth = self.rows[index].depth;
        let to = match is_right {
            true => self.rows.get(index + 1).filter(|r| r.depth > depth),
            false => self.rows[..index].iter().rfind(|r| r.depth < depth),
        };
        let to = to.map(|r| r.id);
        if to.is_some() {
            self.choose(to, true);
        }
        to.is_some()
    }

    // -- Files --------------------------------------------------------------------

    /// Say that something didn't work.
    fn complain(&self, title: &str, text: &str) {
        let alert = Alert::new(title).text(text).with("app-id", APP);
        self.page(|page| alert.parent("w").put("ask", page));
    }

    /// The path of what is chosen, for others. They only get text.
    fn path_for_others(&self) -> Option<String> {
        let path = self.chosen_path()?;
        match path.to_str() {
            // There is one path in each line.
            Some(text) if !text.contains('\n') => Some(text.to_owned()),
            _ => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let title = format!("“{}” can’t be opened", draw::plain(&name));
                self.complain(
                    &title,
                    "Its name contains characters that aren’t supported.",
                );
                None
            }
        }
    }

    fn look(&mut self) {
        let is_folder = |app: &Self| {
            let scan = app.scan.as_ref().zip(app.chosen);
            scan.is_none_or(|(scan, id)| scan.lock().tree.is_folder(id))
        };
        if is_folder(self) {
            return self.close_look();
        }
        let Some(path) = self.path_for_others() else {
            return self.close_look();
        };
        let new = PathBuf::from(&path);
        if self.looked.as_ref() == Some(&new) {
            return;
        }
        let name = new.file_name().unwrap_or_default().to_string_lossy();
        let name = draw::plain(&name);
        let is_new = self.looked.is_none();
        self.page(|page| draw::look(&name, &path, is_new, page));
        self.looked = Some(new);
    }

    fn close_look(&mut self) {
        if self.looked.take().is_some() {
            self.page(|page| page.remove("app-window", "look"));
        }
    }

    fn copy(&mut self, seat: &str) {
        let Some(path) = self.chosen_path() else {
            return;
        };
        let text = path.to_string_lossy().into_owned();
        self.next += 1;
        let id = format!("copy{}", self.next);
        let mut props = vec![val("types", TEXT.join(", "))];
        props.extend(seat_prop(seat));
        let old = self.copied.replace((id.clone(), text));
        self.page(|page| {
            page.put("clipboard", &id, &props);
            if let Some((old, _)) = old {
                page.remove("clipboard", &old);
            }
        });
    }

    fn ask_for_folder(&self) {
        let props = [
            val("mode", "folder"),
            val("title", "Choose Folder"),
            val("accept", "Scan"),
            val("folder", byo_kit::folders::home().to_string_lossy()),
            val("parent", "w"),
        ];
        self.page(|page| page.put("file-dialog", "choose", &props));
    }

    // -- What people do -----------------------------------------------------------

    /// Something from a menu, the toolbar or a key. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        let scan = self.scan.clone();
        let can = {
            let state = scan.as_ref().map(|s| s.lock());
            self.can(state.as_deref(), name)
        };
        if !can {
            return false;
        }
        if let Some(view) = View::parse(name) {
            self.set_view(view);
            self.settings.set("view", name, &self.out);
            return true;
        }
        match name {
            "scan" => {
                self.end_scan();
                self.forget();
                self.look_for_volumes();
            }
            "folder" => self.ask_for_folder(),
            "home" => self.begin(byo_kit::folders::home()),
            "again" => {
                if let Some(scan) = &scan {
                    scan.again(ROOT);
                    self.forget();
                }
            }
            "stop" => {
                if let Some(scan) = &scan {
                    scan.stop();
                    self.renew();
                }
            }
            "refresh" => {
                if let (Some(scan), Some(id)) = (&scan, self.chosen) {
                    scan.again(id);
                    self.began = Instant::now();
                    self.renew();
                }
            }
            "open" => {
                let opener = self.opener.clone();
                if let (Some(opener), Some(path)) = (opener, self.path_for_others()) {
                    self.ask("open", &opener, &[val("paths", path)]);
                }
            }
            "show" => {
                if let Some(path) = self.path_for_others() {
                    self.ask("launch", "apps:byo-explorer", &[val("paths", path)]);
                }
            }
            "look" => match self.looked {
                Some(_) => self.close_look(),
                None => self.look(),
            },
            "copy" => self.copy(seat),
            "trash" => {
                if let Some(path) = self.chosen_path() {
                    self.history.put_away(path, &self.sender);
                }
            }
            "undo" => self.history.undo(&self.sender),
            "redo" => self.history.redo(&self.sender),
            "in" => {
                let to = scan.as_ref().zip(self.chosen).and_then(|(scan, id)| {
                    let state = scan.lock();
                    self.step_into(&state.tree, id)
                });
                self.zoom_to(to.unwrap_or(self.zoom));
            }
            "out" => {
                let parent = scan.and_then(|s| s.lock().tree.parent(self.zoom));
                self.zoom_to(parent.unwrap_or(ROOT));
            }
            "all" => self.zoom_to(ROOT),
            "enclosing" => {
                let id = self.chosen;
                let parent = scan.zip(id).and_then(|(s, id)| s.lock().tree.parent(id));
                self.choose(parent.or(id), true);
            }
            "sidebar" => self.page(|page| page.message("toggle", "split", &[])),
            "toolbar" => {
                let seat = seat_prop(seat);
                self.page(|page| page.message("customize", "bar-top", seat.as_slice()));
            }
            "settings" => self.settings.show(seat, &self.out),
            "close" => self.is_open = false,
            _ => return false,
        }
        true
    }

    fn set_view(&mut self, view: View) {
        if view != self.view {
            self.view = view;
            self.repaint();
            self.draw();
        }
    }

    /// Something was moved to the trash or back, or it couldn't be.
    fn moved(&mut self, moved: Moved) {
        let step = match self.history.finish(moved) {
            Ok(step) => step,
            Err((title, text)) => {
                self.draw();
                return self.complain(&title, &text);
            }
        };
        let Some(scan) = self.scan.clone() else {
            return self.draw();
        };
        // Someone may have begun to scan again meanwhile. That finds it by itself, or did so already.
        let is_over = scan.lock().is_over;
        let mut choice = None;
        let mut reads = None;
        if is_over {
            let mut state = scan.lock();
            state.version += 1;
            let folder = step.from.parent().and_then(|p| state.tree.find(p));
            match history::relocate(&mut state.tree, &step.from, &step.to, step.node) {
                Some(node) => self.history.remember(step.is_back, node),
                // It was never read, so nobody knows how large it is.
                None => reads = step.to.parent().and_then(|p| state.tree.find(p)),
            }
            choice = match step.is_back {
                true => state.tree.find(&step.to),
                false => folder,
            };
        }
        if let Some(folder) = reads {
            scan.again(folder);
        }
        self.close_look();
        self.hovered = None;
        if choice.is_some() {
            self.choose(choice, true);
        }
        if !step.is_back {
            self.notice = format!(
                "Moved “{}” to the Trash. Empty the Trash to free up its space.",
                draw::plain(&step.name)
            );
        }
        self.renew();
    }

    fn set_dark(&mut self, props: &[Prop]) {
        let is_dark = get(props, "color-scheme") != Some("light");
        if is_dark != self.is_dark {
            self.is_dark = is_dark;
            self.repaint();
        }
    }

    // -- Drawing ------------------------------------------------------------------

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        let mut page = Page::new(());
        // It is changed while everything else is looked at.
        let mut drawn = std::mem::take(&mut self.drawn);
        let scan = self.scan.clone();
        let state = scan.as_ref().map(|s| s.lock());
        let state = state.as_deref();
        let bar = draw::bar(self, state);
        drawn.bar.update_in("toolbar", "bar-top", bar, &mut page);
        let menus = draw::menus(self, state);
        drawn.menus.update_in("menu", "bar", menus, &mut page);
        let path = state.map(|state| state.tree.path(self.zoom));
        if path != drawn.path {
            page.patch("app-window", "w", &[titles::path(path.as_deref())]);
            drawn.path = path;
        }
        let shown = (state.is_some(), self.view);
        if drawn.page.replace(shown) != Some(shown) {
            draw::show(shown.0, shown.1, &mut page);
        }
        match state {
            None => {
                let start = draw::start(self.volumes.as_deref());
                drawn.start.update("start-all", start, &mut page);
            }
            Some(state) => self.draw_results(state, &mut drawn, &mut page),
        }
        self.drawn = drawn;
        page.send(&self.out);
    }

    fn draw_results(&mut self, state: &State, drawn: &mut Drawn, page: &mut Page) {
        let top = draw::top(self, state);
        drawn.top.update("top", top, page);
        let chosen = self.chosen.filter(|id| !state.tree.is_folder(*id));
        let kinds = draw::kinds(self, chosen.and_then(|id| state.tree.kind(id)));
        let selected = self.kinds.iter().position(|(k, _)| Some(*k) == self.only);
        let selected = selected.map_or(String::new(), |i| i.to_string());
        let kind = (kinds.len(), selected);
        if drawn.kind.as_ref() != Some(&kind) {
            let props = [val("count", kind.0.to_string()), val("selected", &*kind.1)];
            page.patch("source-list", "kinds", &props);
            drawn.kind = Some(kind);
        }
        drawn.kinds.update_in("source-list", "kinds", kinds, page);
        self.draw_table(state, &mut drawn.rows, page);
        self.draw_place(state, drawn, page);
    }

    fn draw_table(&mut self, state: &State, rows: &mut Parts, page: &mut Page) {
        let selected = self.index().map_or(String::new(), |i| i.to_string());
        let count = self.rows.len();
        let table = &mut self.table;
        if selected != table.selected {
            // The list only looks at it if it is something else than what we have said last.
            let is_same = selected == table.told;
            table.told = if is_same {
                format!("{selected} ")
            } else {
                selected.clone()
            };
            table.selected = selected;
        }
        let mut props = vec![
            val("count", count.to_string()),
            val("selected", &*table.told),
        ];
        props.extend(draw::sort_props(self.sort.0, self.sort.1));
        page.patch("list-view", "list", &props);
        let range = self.table.range;
        let range = range.0.min(count)..range.1.min(count);
        let items = range.filter_map(|i| draw::row(self, state, i)).collect();
        rows.update_in("list-view", "list", items, page);
    }

    /// The line at the bottom, and what is marked on the map
    fn draw_place(&self, state: &State, drawn: &mut Drawn, page: &mut Page) {
        drawn.foot.update("foot", draw::foot(self, state), page);
        let marks = draw::marks(self.hovered.map(|h| h.rect), self.mark(&state.tree));
        drawn.marks.update("map-marks", marks, page);
    }

    /// Only these, as the pointer moves often.
    fn draw_marks(&mut self) {
        let Some(scan) = self.scan.clone().filter(|_| self.is_open) else {
            return;
        };
        let mut page = Page::new(());
        let mut drawn = std::mem::take(&mut self.drawn);
        self.draw_place(&scan.lock(), &mut drawn, &mut page);
        self.drawn = drawn;
        page.send(&self.out);
    }

    // -- Events -------------------------------------------------------------------

    fn list_event(&mut self, kind: &str, props: &[Prop]) -> bool {
        match kind {
            "range" => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                self.table.range = (at("first"), at("last") + 1);
                self.draw();
            }
            "select" => {
                let selected = get(props, "selected").unwrap_or_default();
                selected.clone_into(&mut self.table.selected);
                let index = selected.split([' ', '-']).next();
                let index = index.and_then(|i| i.parse::<usize>().ok());
                let id = index.and_then(|i| self.rows.get(i)).map(|r| r.id);
                self.choose(id, false);
            }
            "open" => {
                let index = number(props, "index").unwrap_or(0.0) as usize;
                return self.open_row(index, get(props, "seat").unwrap_or_default());
            }
            "sort" => {
                let sort = get(props, "column").and_then(Sort::parse);
                self.sort = (sort.unwrap_or(self.sort.0), has(props, "descending"));
                self.renew();
            }
            _ => return false,
        }
        true
    }

    fn map_event(&mut self, kind: &str, props: &[Prop], seat: &str) -> bool {
        match kind {
            "resize" => {
                let at = |name| number(props, name).unwrap_or(0.0);
                let scale = number(props, "scale").unwrap_or(2.0);
                let size = (at("width"), at("height"), scale);
                if size != self.size {
                    self.size = size;
                    self.repaint();
                }
            }
            "pointermove" => {
                self.pointer = place_of(props);
                self.hover(self.at(props));
            }
            "pointerleave" => {
                self.pointer = None;
                self.hover(None);
            }
            "pointerdown" => {
                self.page(|page| page.focus("map", seat));
                let found = self.at(props);
                self.choose(found.map(|f| f.node), true);
                self.cursor = found.map(|f| f.rect);
                self.draw_marks();
                if found.is_some() && get(props, "button") == Some("2") {
                    self.open_menu(props);
                }
            }
            "dblclick" => {
                return self.act("in", seat);
            }
            "keydown" => return self.map_key(props, seat),
            _ => return false,
        }
        true
    }

    fn map_key(&mut self, props: &[Prop], seat: &str) -> bool {
        if ["mod-ctrl", "mod-alt", "mod-meta", "mod-shift"]
            .iter()
            .any(|m| has(props, m))
        {
            return false;
        }
        let way = match get(props, "key").unwrap_or_default() {
            "ArrowLeft" => Way::Left,
            "ArrowRight" => Way::Right,
            "ArrowUp" => Way::Up,
            "ArrowDown" => Way::Down,
            "Enter" => return self.act("in", seat),
            "Backspace" => return self.act("out", seat),
            _ => return self.other_key(props, seat),
        };
        self.go(way);
        true
    }

    /// Keys that do the same in the list and on the map
    fn other_key(&mut self, props: &[Prop], seat: &str) -> bool {
        match get(props, "key").unwrap_or_default() {
            " " => self.act("look", seat),
            "Delete" => self.act("trash", seat),
            // Back to where one was, step by step
            "Escape" if self.looked.is_some() => {
                self.close_look();
                true
            }
            "Escape" if self.only.is_some() => {
                self.choose_kind(None);
                true
            }
            "Escape" => self.act("out", seat),
            _ => false,
        }
    }

    fn list_key(&mut self, props: &[Prop], seat: &str) -> bool {
        if ["mod-ctrl", "mod-alt", "mod-meta", "mod-shift"]
            .iter()
            .any(|m| has(props, m))
        {
            return false;
        }
        match get(props, "key").unwrap_or_default() {
            "ArrowLeft" => self.turn_by_key(false),
            "ArrowRight" => self.turn_by_key(true),
            _ => self.other_key(props, seat),
        }
    }

    /// Shortcuts that work everywhere in the window
    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let items = draw::MENUS.iter().flat_map(|(_, items)| items.iter());
        // Space is only for the list and the map, or it couldn't press buttons.
        let mut items = items.filter(|(_, _, keys)| !keys.is_empty() && *keys != "Space");
        let found = items.find(|(_, _, keys)| byo_kit::keys::is_shortcut(keys, props));
        found.is_some_and(|(name, ..)| self.act(name, seat))
    }

    fn open_menu(&self, props: &[Prop]) {
        let scan = self.scan.as_ref();
        let state = scan.map(|s| s.lock());
        let items = draw::POPUP.map(|name| {
            let can = self.can(state.as_deref(), name);
            (name, draw::label_of(name), can)
        });
        drop(state);
        self.page(|page| context::open("popup", props, &items, page));
    }

    /// Someone wants something of the app.
    fn app_event(&mut self, kind: &str, props: &[Prop], seat: &str) -> bool {
        match kind {
            // Whoever asks shows the window, which there is as long as this runs.
            "activate" => return false,
            "quit" => return true,
            "open" => {
                let paths = get(props, "paths").unwrap_or_default();
                let Some(folder) = paths.lines().next().map(folder_of) else {
                    return false;
                };
                self.begin(folder);
            }
            "action" => {
                let name = get(props, "name").unwrap_or_default();
                if !["scan", "home", "settings"].contains(&name) || !self.act(name, seat) {
                    return false;
                }
                if name == "settings" {
                    return true;
                }
            }
            _ => return false,
        }
        self.page(|page| page.message("activate", "w", seat_prop(seat).as_slice()));
        true
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, is_first } => {
                match key {
                    "view" => {
                        let view = View::parse(self.settings.get(key));
                        self.set_view(view.unwrap_or(View::Both));
                    }
                    "size" => self.renew(),
                    // Something was scanned before anyone knew that.
                    "other-volumes" if is_first && self.settings.is(key) => {
                        let root = self.scan.as_ref().map(|s| s.lock().tree.root.clone());
                        if let Some(root) = root {
                            self.begin(root);
                        }
                    }
                    _ => {}
                }
                return true;
            }
        }
        match (id, kind) {
            ("main", _) => return self.app_event(kind, props, seat),
            ("w", "close") => self.is_open = false,
            ("w", "activate") => {
                let place = match (&self.scan, self.view) {
                    (None, _) => "body",
                    (_, View::Map) => "map",
                    _ => "list",
                };
                self.page(|page| page.focus(place, seat));
            }
            ("w" | "look", "configure") => {
                let is_new = id == "w" && byo_kit::device::configured("w", props);
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    self.page(|page| page.patch("app-window", id, &size));
                }
                if is_new {
                    self.draw();
                }
            }
            ("look", "close") => self.close_look(),
            ("look", "activate") => self.page(|page| page.focus("look-body", seat)),
            ("look-body", "keydown") => match get(props, "key").unwrap_or_default() {
                "Escape" | " " => self.close_look(),
                _ => return false,
            },
            ("ask", "press") => self.page(|page| page.remove("alert", "ask")),
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("choose", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", "choose"));
                let paths = get(props, "paths").unwrap_or_default();
                if let Some(path) = paths.lines().next().filter(|_| kind == "select") {
                    self.begin(path.into());
                }
            }
            ("scan", "cancel") => return self.act("stop", seat),
            ("scan", "activate") => {
                let seat = seat_prop(seat);
                self.page(|page| page.message("activate", "w", seat.as_slice()));
            }
            ("body", "keydown") => return self.key(props, seat),
            ("map", _) => return self.map_event(kind, props, seat),
            ("list", _) => return self.list_event(kind, props),
            ("list-around", "keydown") => return self.list_key(props, seat),
            // The list has chosen what is below the pointer already.
            ("list-around", "pointerdown") => {
                if get(props, "button") != Some("2") || self.chosen.is_none() {
                    return false;
                }
                self.open_menu(props);
            }
            ("kinds", "select") => {
                let selected = get(props, "selected").unwrap_or_default().trim();
                let index = selected.parse::<usize>().ok();
                let kind = index.and_then(|i| self.kinds.get(i)).map(|(k, _)| *k);
                // Pressing it once more shows all of them again.
                self.choose_kind(kind.filter(|k| Some(*k) != self.only));
            }
            _ => return self.part_event(kind, id, seat, props),
        }
        true
    }

    /// The same for those with more in their IDs
    fn part_event(&mut self, kind: &str, id: &str, seat: &str, props: &[Prop]) -> bool {
        let Some((start, rest)) = id.split_once('-') else {
            return false;
        };
        match (start, kind) {
            // The same button can be there twice.
            ("do" | "menu" | "pop", "press" | "activate") => {
                self.act(rest.trim_end_matches("-2"), seat)
            }
            ("volume", "press") => {
                let mut volumes = self.volumes.iter().flatten();
                let index = rest.parse::<usize>().unwrap_or(usize::MAX);
                let path = volumes.nth(index).map(|v| v.path.clone());
                let is_there = path.is_some();
                if let Some(path) = path {
                    self.begin(path);
                }
                is_there
            }
            ("turn", "pointerdown") => {
                let is_first = matches!(get(props, "button"), None | Some("0"));
                let index = rest.parse::<usize>().ok().filter(|_| is_first);
                index.is_some_and(|index| self.turn(index, None))
            }
            _ => false,
        }
    }

    fn answer(&mut self, kind: &str, targets: &str, props: &[Prop]) -> Vec<Prop> {
        let target = targets.rsplit(':').next().unwrap_or_default();
        let copied = self.copied.as_ref().filter(|(id, _)| id == target);
        let wanted = get(props, "type").unwrap_or("*/*");
        match (kind, copied) {
            ("paste", Some((_, text))) => match byo::mime::choose(&TEXT, wanted) {
                Some(kind) => vec![val("type", kind), val("text", &**text)],
                None => vec![val("error", "no-such-type")],
            },
            _ => vec![val("error", "unhandled")],
        }
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                return self.is_open && !(kind.as_str() == "quit" && id == "main");
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let answer = self.answer(kind.as_str(), &target, &props);
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Response { kind, props, .. } => {
                if let ("open" | "launch", Some(error)) = (kind.as_str(), get(&props, "error")) {
                    tracing::warn!("?{} didn't work: {error}", kind.as_str());
                    let text = match error {
                        "no-app" => "There’s no app for this kind of file.",
                        _ => "",
                    };
                    self.complain("Couldn’t open the item", text);
                }
            }
            Command::Message { kind, props, .. } if kind.as_str() == "release" => {
                if let Some(error) = get(&props, "error") {
                    tracing::warn!("the map can't be shown: {error}");
                }
                self.release(number(&props, "frame").unwrap_or(0.0) as u64);
            }
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            Command::Upsert { kind, props, .. } if kind == "appearance" => self.set_dark(&props),
            Command::Patch { kind, props, .. } if kind == "appearance" => {
                if has(&props, "color-scheme") {
                    self.set_dark(&props);
                }
            }
            _ => {}
        }
        true
    }

    /// Returns whether to go on.
    fn input(&mut self, input: Input) -> bool {
        match input {
            Input::Commands(commands) => {
                return commands.into_iter().all(|c| self.command(c));
            }
            Input::Volumes(volumes) => {
                self.volumes = Some(volumes);
                self.draw();
            }
            Input::Picture(picture) => self.painted(*picture),
            Input::Moved(moved) => self.moved(moved),
            Input::End => return false,
        }
        true
    }
}

fn seat_prop(seat: &str) -> Option<Prop> {
    (!seat.is_empty()).then(|| val("seat", seat))
}

/// Someone can give us a file, too.
fn folder_of(path: &str) -> PathBuf {
    let path = Path::new(path);
    match path.parent() {
        Some(parent) if path.is_file() => parent.to_owned(),
        _ => path.to_owned(),
    }
}

/// How something is started: with a folder, or something from the `.desktop` file
fn begin(app: &mut App, arguments: impl Iterator<Item = std::ffi::OsString>) {
    app.look_for_volumes();
    app.show();
    for argument in arguments {
        match argument.to_str() {
            Some("--home") => app.begin(byo_kit::folders::home()),
            Some("--settings") => {
                app.act("settings", "");
            }
            Some(option) if option.starts_with("--") => {}
            _ => {
                let path = std::path::absolute(&argument).unwrap_or(argument.into());
                app.begin(path);
            }
        }
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let (orders, taken) = mpsc::channel();
    let pictures = sender.clone();
    let painter = move || {
        while let Ok(order) = taken.recv() {
            let picture = Box::new(painter::draw(order));
            if pictures.send(Input::Picture(picture)).is_err() {
                break;
            }
        }
    };
    // Folders can be in each other thousands of times.
    let builder = std::thread::Builder::new().stack_size(32 << 20);
    if let Err(e) = builder.spawn(painter) {
        tracing::error!("there will be no map: {e}");
    }
    let mut app = App::new(SharedOut::new(io::stdout()), sender.clone(), orders);
    begin(&mut app, std::env::args_os().skip(1));
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        drop(sender.send(Input::End));
    });
    let mut due = Instant::now();
    loop {
        let now = Instant::now();
        if now >= due {
            // There is less to see in the last part of a second than there is to do for it.
            due = match app.follow() {
                true => Instant::now() + EVERY,
                false => now + Duration::from_secs(3600),
            };
        }
        match inputs.recv_timeout(due.saturating_duration_since(now)) {
            Ok(input) => {
                if !app.input(input) {
                    break;
                }
                if app.is_behind() {
                    due = due.min(Instant::now() + EVERY);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    // Threads that still wait for a disk end with us.
}

#[cfg(test)]
mod tests;
