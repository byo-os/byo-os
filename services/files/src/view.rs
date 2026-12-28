//! `file-view` and `file-browser`: folders as lists, icons, trees or columns.
//!
//! The lists themselves are `list-view` and `grid-view` objects of the controls daemon.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::{flag, val};

use crate::banner::Banner;
use crate::desk::Desk;
use crate::flight::Flights;
use crate::folder::{
    Content, Entry, Folders, Place, Sort, compare, describe_kind, describe_size, describe_time,
    home, matches, search_of, search_path,
};
use crate::groups::{self, Grouping};
use crate::narrow::Space;
use crate::ops::Job;
use crate::origin::Then;
use crate::page::{Files as _, Page};
use crate::panel::{Hover, Panel};
use crate::peek::Peek;
use crate::place::{self, describe as short_path};
use crate::sources::Question;
use byo_kit::page::{flag_if, shorten};
use byo_kit::props::{get, has};

/// So many items are there right away, before the list says how many it can show.
const FIRST: usize = 48;

/// Letters that are typed faster than that are the start of one name.
const TYPING: Duration = Duration::from_millis(900);

/// How wide a column is.
const COLUMN: u32 = 230;

/// What someone does in files that can be changed
const EDITS: &str = "keydown, pointerdown, dragover";

const SMALL: u32 = 18;
/// How large icons are if nobody wants something else
static USUAL_SIZE: AtomicU32 = AtomicU32::new(64);

/// The theme says how large icons are if nobody has chosen that. Returns whether it is something else than before.
pub fn set_usual_size(look: &[Prop]) -> bool {
    let size = byo_kit::props::get(look, "file-icon-size").and_then(|s| s.parse().ok());
    let size = size.unwrap_or(64);
    USUAL_SIZE.swap(size, Ordering::Relaxed) != size
}

pub fn usual_size() -> u32 {
    USUAL_SIZE.load(Ordering::Relaxed)
}

/// The tile of a file in a grid. Next to small icons, names need more of its width than there would be otherwise.
pub(crate) fn tile_space(icon: u32) -> &'static str {
    match icon < 48 {
        true => "flex-col items-center py-2 px-0.5 gap-1",
        false => "flex-col items-center p-2 gap-1",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Mode {
    #[default]
    List,
    Grid,
    Tree,
    Columns,
}

const MODES: [(Mode, &str, &str); 4] = [
    (Mode::Grid, "grid", "sf:square.grid.2x2 fd:view-grid"),
    (Mode::List, "list", "sf:list.bullet fd:view-list"),
    (
        Mode::Tree,
        "tree",
        "sf:list.bullet.indent fd:view-list-tree",
    ),
    (
        Mode::Columns,
        "columns",
        "sf:rectangle.split.3x1 fd:view-column",
    ),
];

impl Mode {
    pub fn name(self) -> &'static str {
        MODES
            .iter()
            .find(|(m, ..)| *m == self)
            .map_or("list", |m| m.1)
    }

    fn parse(name: &str) -> Self {
        let mode = MODES.iter().find(|(_, n, _)| *n == name);
        mode.map_or(Self::List, |m| m.0)
    }
}

/// What an app or a dialog wants.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Settings {
    pub path: Option<PathBuf>,
    pub mode: Option<Mode>,
    pub is_browser: bool,
    pub is_multiple: bool,
    /// On a phone, each tap on a file takes one more.
    pub adds_taps: bool,
    pub show_hidden: bool,
    pub only_folders: bool,
    /// What is in archives is of no use, as whoever wants to know what was chosen needs a path.
    pub only_local: bool,
    /// Nobody gets out of this place, such as in a view of an app on another computer.
    pub within: Option<PathBuf>,
    /// Files can be renamed, deleted and so on.
    pub is_editable: bool,
    /// It is the background of everything: folders open elsewhere, and names are on a picture.
    pub is_desktop: bool,
    /// Names on it are dark, as the picture is bright.
    pub has_dark_names: bool,
    /// What files have in common that are together, until someone opens that
    pub stacks: Grouping,
    /// Patterns, any of which names have to match.
    pub filter: Vec<String>,
    pub sort: Option<(Sort, bool)>,
    /// What lists show besides names, and how wide that is
    pub columns: Option<Vec<Sort>>,
    pub widths: String,
    pub size: Option<u32>,
    /// Whether there is a panel about what is selected
    pub has_info: bool,
    /// Whether the app has tabs, so that folders can be opened in others
    pub has_tabs: bool,
    /// What the app has in the menu of the folder: names and labels
    pub own_items: Vec<(String, String)>,
    /// What the toolbar is called, if people can change it, and the window that it is in
    pub toolbar: Option<String>,
    pub window: Option<String>,
    pub class: String,
    /// `width`, `height` and `autofocus`, as they are
    pub others: Vec<Prop>,
}

impl Settings {
    pub fn allows(&self, path: &Path) -> bool {
        self.within.as_ref().is_none_or(|w| path.starts_with(w))
    }

    /// The folders of this computer that are at the side
    pub(crate) fn own_places(&self) -> Vec<Place> {
        let mut all = crate::folder::places();
        all.retain(|p| self.allows(&p.path));
        all
    }

    /// Where it begins
    fn first_path(&self) -> PathBuf {
        let path = self.path.clone().filter(|p| self.allows(p));
        path.or_else(|| self.within.clone()).unwrap_or_else(home)
    }

    pub(crate) fn color_on_desktop(&self) -> Option<&'static str> {
        self.is_desktop.then_some(match self.has_dark_names {
            true => "text-zinc-900 font-medium",
            false => "skin-desktop-name",
        })
    }

    pub fn parse(props: &[Prop], is_browser: bool) -> Self {
        let is = |name: &str| props.iter().any(|p| p.key() == name && !is_false(p));
        let get = |name: &str| get(props, name);
        let others = ["width", "height", "autofocus"];
        Self {
            path: get("path").map(expand_home),
            mode: get("view").map(Mode::parse),
            is_browser,
            is_multiple: is("multiple"),
            adds_taps: false,
            show_hidden: is("show-hidden"),
            only_folders: is("only-folders"),
            only_local: false,
            within: get("within").map(PathBuf::from),
            is_editable: is("editable"),
            is_desktop: is("desktop"),
            has_dark_names: get("desktop") == Some("dark"),
            stacks: match is("stacks") {
                true => get("stacks").map_or(Grouping::Kind, Grouping::parse),
                false => Grouping::None,
            },
            filter: patterns(get("filter").unwrap_or_default()),
            sort: get("sort").map(|s| (Sort::parse(s), is("descending"))),
            columns: get("columns").map(|c| {
                let all = c.split_whitespace().map(Sort::parse);
                all.filter(|s| *s != Sort::Name).collect()
            }),
            widths: get("widths").unwrap_or_default().to_owned(),
            size: get("icon-size").and_then(|s| s.parse().ok()),
            has_info: is("info"),
            has_tabs: is("tabs"),
            own_items: own_items(get("menu").unwrap_or_default()),
            toolbar: get("toolbar").map(str::to_owned),
            window: get("window").map(str::to_owned),
            class: get("class").unwrap_or_default().to_owned(),
            others: (props.iter().filter(|p| others.contains(&p.key())))
                .cloned()
                .collect(),
        }
    }
}

/// `name=Label` in each line. Names are a part of IDs.
fn own_items(lines: &str) -> Vec<(String, String)> {
    let is_good = |name: &str| {
        let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
        !name.is_empty() && name.chars().all(is_plain)
    };
    let all = lines.lines().filter_map(|l| l.split_once('='));
    all.filter(|(name, _)| is_good(name))
        .map(|(name, label)| (name.to_owned(), label.to_owned()))
        .collect()
}

/// Folders that aren't called what their path says
fn special_name(path: &Path) -> Option<&'static str> {
    match path {
        path if path == home() => Some("Home"),
        path if path == crate::ops::trash_files() => Some("Trash"),
        path if path.parent().is_none() => Some("Computer"),
        _ => None,
    }
}

/// What to call a folder
pub fn name_of(path: &Path) -> String {
    special_name(path).map_or_else(|| place::name_of(path), str::to_owned)
}

fn has_command(props: &[Prop]) -> bool {
    has(props, "mod-ctrl") || has(props, "mod-meta")
}

/// Whether a press is one that opens something in another tab, as in browsers
pub(crate) fn wants_tab(props: &[Prop]) -> bool {
    match get(props, "button") {
        Some("1") => true,
        None | Some("0") => has_command(props),
        _ => false,
    }
}

fn is_false(prop: &Prop) -> bool {
    matches!(prop, Prop::Value { value, .. } if value == "false")
        || matches!(prop, Prop::Remove { .. })
}

pub fn patterns(text: &str) -> Vec<String> {
    let all = text.split([' ', ',', ';']).filter(|p| !p.is_empty());
    all.map(str::to_owned).collect()
}

fn expand_home(path: &str) -> PathBuf {
    match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            home().join(rest.trim_start_matches('/'))
        }
        _ => path.into(),
    }
}

/// What one can do with the files that are selected, or the folder.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Copy,
    Cut,
    Paste,
    CopyPath,
    /// Paste, but the originals go
    MoveHere,
    Duplicate,
    NewFolder,
    Restore,
    Undo,
    Redo,
    Drag,
    /// The folder that is shown
    DragFolder,
    /// Have folders at the side, or not any more.
    Favor(Vec<PathBuf>, bool),
    /// What can be done with one of the places, and where to show that
    PlaceMenu(Vec<Prop>, Option<usize>),
    /// Have the folders at the side again that are there at first.
    RestorePlaces,
    /// Stop what is being done.
    Stop,
    /// Show what can be done. The props say where, and the flag whether it is for files.
    Menu(Vec<Prop>, bool),
    CloseMenu,
    /// Open it with one of the apps that the menu has.
    With(usize),
    /// Ask for a folder, and extract archives or files in them to it.
    ExtractTo(Vec<PathBuf>),
    /// Have people choose who gets these files.
    Share(Vec<PathBuf>),
    /// Show what was in a file before, or what has changed in a folder.
    Versions(PathBuf),
    /// Answer a question of a source, or don't.
    Reply(u64, bool),
}

/// What is below the files, if there is something to say
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Busy(String),
    Error(String),
    /// Whether to really do it
    Ask(String, Job),
    /// Something that a source has to know
    Question(Question),
}

/// What the view belongs to has to know.
#[derive(Debug, Clone)]
pub enum Told {
    /// Something else is selected.
    Selected,
    /// Someone has double-clicked on a file.
    Open(PathBuf),
    /// Someone wants a folder in another tab.
    Tab(PathBuf),
    /// It shows another folder.
    Moved,
    /// Files should be other than they are.
    Run(Job),
    /// A seat wants something that others have a part in.
    Act(Act, String),
    /// It shows files in another way.
    Options,
    /// A seat has chosen something of the app in the menu.
    Own(String, String),
    /// It wants to know how large these are, until the flag is set.
    Measure(Vec<PathBuf>, Arc<AtomicBool>),
    /// It wants to know when files have arrived in the stacks that they go to.
    Settle,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Row {
    pub(crate) entry: Rc<Entry>,
    pub(crate) depth: usize,
    /// If it isn't a file, but several that have something in common
    pub(crate) stack: Option<Rc<Stack>>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Stack {
    pub(crate) files: Vec<Rc<Entry>>,
    pub(crate) is_open: bool,
}

impl Row {
    /// The files that it stands for
    pub(crate) fn files(&self) -> &[Rc<Entry>] {
        match &self.stack {
            // Those are there by themselves.
            Some(stack) if stack.is_open => &[],
            Some(stack) => &stack.files,
            None => std::slice::from_ref(&self.entry),
        }
    }
}

/// A list of files.
pub(crate) struct Pane {
    pub(crate) number: u64,
    pub(crate) folder: PathBuf,
    /// Those in a tree that are, and stacks.
    pub(crate) open: HashSet<PathBuf>,
    /// If it is a column with the files of a stack in `folder`: what stands for that
    pub(crate) stack: Option<PathBuf>,
    pub(crate) rows: Vec<Row>,
    /// Whether some of them are stacks.
    pub(crate) has_stacks: bool,
    /// What to say if there are none.
    pub(crate) note: Option<String>,
    /// The rows that the list wants, and the items that there are.
    pub(crate) range: (usize, usize),
    pub(crate) made: HashSet<usize>,
    pub(crate) flights: Flights,
}

pub struct View {
    /// All objects of it begin with that.
    pub prefix: String,
    pub(crate) settings: Settings,
    pub path: PathBuf,
    pub(crate) past: Vec<PathBuf>,
    pub(crate) future: Vec<PathBuf>,
    pub(crate) mode: Mode,
    pub(crate) sort: (Sort, bool),
    pub(crate) show_hidden: bool,
    pub(crate) panes: Vec<Pane>,
    /// The one that the keyboard is in.
    pub(crate) active: usize,
    pub(crate) next: u64,
    /// The number of what is in the middle.
    pub(crate) body: u64,
    pub(crate) selected: Vec<PathBuf>,
    /// The stack that was selected instead of single files, and what that selected. It isn't any more if
    /// something else is. Grids only know files.
    at_stack: Option<(PathBuf, Vec<PathBuf>)>,
    pub(crate) peek: Option<Peek>,
    /// Who has the keyboard in it, whether that is only over something else, and the number of the pane
    pub(crate) seats: Vec<(String, bool, u64)>,
    /// Who did something here last, and when
    pub(crate) last: Option<(String, Instant)>,
    pub(crate) typed: (String, Option<Instant>),
    pub(crate) places: Vec<Place>,
    /// The file that gets another name, and what was typed for that.
    pub(crate) renaming: Option<(PathBuf, String)>,
    /// What will be there soon, and is to be selected then
    pub(crate) coming: Vec<PathBuf>,
    /// Who wants to give it a name
    pub(crate) naming: Option<String>,
    pub(crate) status: Option<Status>,
    /// The object that shows that something can be dropped on it
    pub(crate) over: Option<String>,
    /// What lists show besides names
    pub(crate) shown: Vec<Sort>,
    /// How wide that is, as the list says it
    pub(crate) widths: String,
    /// How large icons are
    pub(crate) size: u32,
    pub(crate) panel: Option<Panel>,
    /// The folder that something is held over
    pub(crate) hover: Option<Hover>,
    /// What was shown before folders opened because of that
    pub(crate) came_from: Option<PathBuf>,
    /// The name of the folder is pressed.
    pub(crate) holds_name: bool,
    /// A key that comes from the field for searching. It isn't for the files, but text follows only
    /// if nobody has handled it.
    pub(crate) for_field: Option<String>,
    /// What is above the files in an archive and so on
    pub(crate) banner: Option<Banner>,
    /// The name and password that someone types for a source
    pub(crate) login: (String, String),
    /// The archive that someone looks into, and what is in it once that is known
    pub(crate) inside: Option<(PathBuf, Option<Rc<Content>>)>,
    /// Someone wants to look into a file. That waits until it is known where its icon is.
    pub(crate) waits_to_look: bool,
    /// What files are together in stacks
    pub(crate) grouping: Grouping,
    /// If it is the desktop, it places files itself.
    pub(crate) desk: Option<Box<Desk>>,
    /// The branch that is in the bar
    branch: Option<String>,
    pub(crate) space: Space,
}

impl View {
    pub fn new(prefix: String, settings: Settings) -> Self {
        let (path, places) = (settings.first_path(), settings.own_places());
        let mut view = Self {
            prefix,
            path,
            past: Vec::new(),
            future: Vec::new(),
            mode: settings.mode.unwrap_or_default(),
            sort: settings.sort.unwrap_or_default(),
            show_hidden: settings.show_hidden,
            grouping: settings.stacks,
            desk: settings.is_desktop.then(Box::default),
            shown: settings.columns.clone().unwrap_or(SHOWN.to_vec()),
            widths: settings.widths.clone(),
            size: settings.size.unwrap_or_else(usual_size).clamp(32, 256),
            panel: settings.has_info.then(Panel::default),
            hover: None,
            came_from: None,
            holds_name: false,
            for_field: None,
            banner: None,
            login: Default::default(),
            inside: None,
            waits_to_look: false,
            settings,
            panes: Vec::new(),
            active: 0,
            next: 0,
            body: 0,
            selected: Vec::new(),
            at_stack: None,
            peek: None,
            seats: Vec::new(),
            last: None,
            typed: Default::default(),
            places,
            renaming: None,
            coming: Vec::new(),
            naming: None,
            status: None,
            over: None,
            branch: None,
            space: Space::default(),
        };
        view.start();
        view
    }

    /// Whether it shows what is in a folder.
    pub fn shows(&self, path: &Path) -> bool {
        self.lists(path) || self.inside.as_ref().is_some_and(|(p, _)| p == path)
    }

    /// The same, and it isn't only a look into an archive.
    pub fn lists(&self, path: &Path) -> bool {
        self.panes
            .iter()
            .any(|p| p.folder == path || p.open.contains(path))
    }

    /// Where one gets to by opening something, if it is a folder or something like one
    pub(crate) fn leads_to(&self, entry: &Entry) -> Option<PathBuf> {
        if entry.is_folder {
            return Some(entry.path.clone());
        }
        let is_wanted = entry.opens && !self.settings.only_local;
        entry.mount.clone().filter(|_| is_wanted)
    }

    /// What is known about a file that is shown
    pub(crate) fn entry_of(&self, path: &Path) -> Option<&Rc<Entry>> {
        let rows = self.panes.iter().flat_map(|p| &p.rows);
        let mut files = rows.flat_map(Row::files);
        files.find(|e| e.path == path)
    }

    /// The files that are selected.
    pub fn selected(&self) -> &[PathBuf] {
        &self.selected
    }

    /// The one that is, if it is only one.
    pub fn single(&self) -> Option<&Entry> {
        let [path] = &self.selected[..] else {
            return None;
        };
        let rows = self.panes.iter().flat_map(|p| &p.rows);
        rows.filter(|r| r.stack.is_none())
            .map(|r| &*r.entry)
            .find(|e| e.path == *path)
    }

    pub(crate) fn list_kind(&self) -> &'static str {
        match self.mode {
            Mode::Grid => "grid-view",
            _ => "list-view",
        }
    }

    pub(crate) fn pane_id(&self, pane: &Pane) -> String {
        format!("{}-p{}", self.prefix, pane.number)
    }

    fn new_pane(&mut self, folder: PathBuf) -> Pane {
        self.next += 1;
        Pane {
            number: self.next,
            folder,
            open: HashSet::new(),
            stack: None,
            rows: Vec::new(),
            has_stacks: false,
            note: None,
            range: (0, FIRST - 1),
            made: HashSet::new(),
            flights: Flights::default(),
        }
    }

    /// Show the current folder anew.
    fn start(&mut self) {
        let pane = self.new_pane(self.path.clone());
        self.panes = vec![pane];
        self.at_stack = None;
        self.active = 0;
        self.body += 1;
    }

    // -- What is there ----------------------------------------------------------

    fn load(&self, pane: &mut Pane, folders: &mut Folders) {
        pane.rows.clear();
        pane.note = self.load_folder(pane, &pane.folder.clone(), 0, folders);
        if let Some(path) = &pane.stack {
            let row = pane.rows.iter().find(|r| r.entry.path == *path);
            let stack = row.and_then(|r| r.stack.clone());
            let files = stack.iter().flat_map(|s| s.files.iter().cloned());
            let files = files.map(|entry| Row {
                entry,
                depth: 0,
                stack: None,
            });
            pane.rows = files.collect();
        }
        pane.has_stacks = pane.rows.iter().any(|r| r.stack.is_some());
        self.name_new_items(pane);
        if self.settings.is_desktop {
            pane.note = None;
        } else if pane.note.is_none() && pane.rows.is_empty() {
            let is_filtered = !self.settings.filter.is_empty() || self.settings.only_folders;
            let note = match (search_of(&pane.folder), is_filtered) {
                (Some((text, _)), _) if text.trim().is_empty() => "Type to search",
                (Some(_), _) => "No results",
                (_, true) => "No matching items",
                (_, false) => "This folder is empty",
            };
            pane.note = Some(note.into());
        }
    }

    /// Put files of a folder together that have something in common. Folders stay as they are, and come first.
    fn stacks(&self, entries: Vec<Rc<Entry>>) -> (Vec<Rc<Entry>>, Vec<Group>) {
        if self.grouping == Grouping::None {
            return (entries, Vec::new());
        }
        let (folders, files): (Vec<_>, Vec<_>) = entries.into_iter().partition(|e| e.is_folder);
        let now = jiff::Zoned::now();
        let book = self.desk.as_ref().map(|d| &d.book);
        let mut stacks: Vec<Group> = Vec::new();
        for file in files {
            let added = book.and_then(|b| b.added(&file.name));
            let name = self.grouping.stack_of(&file, added, &now);
            match stacks.iter_mut().find(|(n, _)| *n == name) {
                Some((_, all)) => all.push(file),
                None => stacks.push((name, vec![file])),
            }
        }
        stacks.sort_by(|a, b| a.0.cmp(&b.0));
        (folders, stacks)
    }

    /// The row of a file, and those of what is in it if it is a folder that is open
    fn load_entry(&self, pane: &mut Pane, entry: Rc<Entry>, depth: usize, folders: &mut Folders) {
        // Links can lead back to where they are.
        let inside = self.leads_to(&entry);
        let inside = inside.filter(|p| depth < 64 && pane.open.contains(p));
        pane.rows.push(Row {
            entry,
            depth,
            stack: None,
        });
        if let Some(inside) = inside {
            self.load_folder(pane, &inside, depth + 1, folders);
        }
    }

    /// Returns what is wrong.
    fn load_folder(
        &self,
        pane: &mut Pane,
        path: &Path,
        depth: usize,
        folders: &mut Folders,
    ) -> Option<String> {
        let Some(content) = folders.get(path) else {
            return Some(String::new());
        };
        let entries = match &*content {
            Ok(entries) => entries,
            Err(e) => return Some(e.clone()),
        };
        let is_shown = |e: &&Rc<Entry>| {
            let filter = &self.settings.filter;
            let fits = || filter.is_empty() || filter.iter().any(|f| matches(f, &e.name));
            (self.show_hidden || !e.is_hidden)
                && (e.is_folder || !self.settings.only_folders && fits())
        };
        let mut entries: Vec<_> = entries.iter().filter(is_shown).cloned().collect();
        let (sort, is_down) = self.sort;
        // The best are first in what was found, unless someone wants something else.
        if search_of(path).is_none() || self.sort != Default::default() {
            entries.sort_by(|a, b| compare(a, b, sort, is_down));
        }
        let (entries, stacks) = self.stacks(entries);
        for entry in entries {
            self.load_entry(pane, entry, depth, folders);
        }
        for ((_, name), files) in stacks {
            // What is alone stays as it is.
            let mut depth = depth;
            let mut is_open = true;
            if files.len() > 1 {
                let stack = groups::path_in(path, &name);
                is_open = pane.open.contains(&stack);
                pane.rows.push(Row {
                    entry: Rc::new(Entry::group(&name, stack)),
                    depth,
                    stack: Some(Rc::new(Stack {
                        files: files.clone(),
                        is_open,
                    })),
                });
                depth += 1;
            }
            for file in files.into_iter().filter(|_| is_open) {
                self.load_entry(pane, file, depth, folders);
            }
        }
        None
    }

    fn load_all(&mut self, folders: &mut Folders) {
        self.note_files(folders);
        let mut panes = std::mem::take(&mut self.panes);
        for pane in &mut panes {
            self.load(pane, folders);
        }
        self.panes = panes;
    }

    /// Something in a folder has changed. Returns whether that concerns the selection.
    pub fn changed(&mut self, path: &Path, folders: &mut Folders, page: &mut Page) -> bool {
        if self.inside.as_ref().is_some_and(|(p, _)| p == path) {
            self.show_peek(true, folders, page);
        }
        for i in 0..self.panes.len() {
            if self.panes[i].folder == path || self.panes[i].open.contains(path) {
                self.reload(i, folders, page);
            }
        }
        let mut is_new = false;
        if let Some(first) = self.coming.first()
            && let Some(pane) = self.pane_with(first)
        {
            self.selected = std::mem::take(&mut self.coming);
            self.has_landed();
            self.show_chosen(pane, page);
            is_new = true;
            if let Some(seat) = self.naming.take() {
                self.rename(&seat, page);
            }
        }
        let before = self.selected.len();
        self.forget_stacks(page);
        let mut selected = std::mem::take(&mut self.selected);
        // Others are in one that isn't shown any more, or not yet.
        let is_here = |p: &PathBuf| p.parent() == Some(path);
        if selected.iter().any(is_here) {
            let rows = self.panes.iter().flat_map(|p| &p.rows);
            let files = rows.flat_map(|r| std::iter::once(&r.entry).chain(r.files()));
            let shown: HashSet<&Path> = files.map(|f| f.path.as_path()).collect();
            selected.retain(|p| !is_here(p) || shown.contains(p.as_path()));
        }
        self.selected = selected;
        if self.selected.is_empty() && self.peek.is_some() {
            self.close_peek(page);
        }
        is_new || before != self.selected.len()
    }

    /// Make the rows of a pane anew, and show what is different.
    fn reload(&mut self, index: usize, folders: &mut Folders, page: &mut Page) {
        self.note_files(folders);
        let mut pane = self.panes.remove(index);
        if self.is_desk() {
            self.load(&mut pane, folders);
            self.panes.insert(index, pane);
            return self.show_desk(page);
        }
        let before = std::mem::take(&mut pane.rows);
        let was = (self.chosen(&before), pane.note.clone());
        self.name_items(&mut pane, &before);
        let had_names = pane.flights.has_names();
        let had_stacks = pane.has_stacks;
        self.load(&mut pane, folders);
        let mut same = HashSet::new();
        let chosen = self.chosen(&pane.rows);
        let id = self.pane_id(&pane);
        if pane.rows != before {
            // What is in those of stacks isn't what is in others.
            let is_stack = |rows: &[Row], i: usize| rows.get(i).map(|r| r.stack.is_some());
            let (old, new) = (&before, &pane.rows);
            let is_other = |i: &usize| {
                new.get(*i).is_some()
                    && (is_stack(old, *i) != is_stack(new, *i) || is_stack(new, *i) == Some(true))
            };
            match pane.flights.has_names() {
                true => self.fly(&mut pane, &before, page),
                // Without stacks, they get other names, or have no space for signs.
                false => {
                    let are_other = had_names || had_stacks != pane.has_stacks;
                    for i in pane.made.extract_if(|i| are_other || is_other(i)) {
                        page.remove("list-item", &format!("{id}-r{i}"));
                    }
                    // Often only one file is different, such as one that is being downloaded.
                    let is_same = |(i, (a, b)): &(usize, (&Row, &Row))| {
                        a == b && pane.made.contains(i) && !self.is_renaming(&b.entry)
                    };
                    let all = before.iter().zip(&pane.rows).enumerate();
                    same.extend(all.filter(is_same).map(|(i, _)| i));
                }
            }
            let count = [val("count", pane.rows.len().to_string())];
            page.patch(self.list_kind(), &id, &count);
            self.fill_but(&mut pane, page, &same);
        }
        if was.1 != pane.note {
            self.draw_note(&pane, page);
        }
        if was.0 != chosen {
            page.message("select", &id, &[val("selected", chosen)]);
        }
        self.panes.insert(index, pane);
    }

    /// The stack that is selected, if it is only that
    pub(crate) fn in_hand(&self) -> Option<&Path> {
        let (stack, files) = self.at_stack.as_ref()?;
        (*files == self.selected).then_some(stack.as_path())
    }

    /// Some stacks may be gone, as files are together in another way now. Their columns go with them.
    fn forget_stacks(&mut self, page: &mut Page) {
        let has = |panes: &[Pane], stack: &Path| {
            let mut rows = panes.iter().flat_map(|p| &p.rows);
            rows.any(|r| r.entry.path == stack)
        };
        let is_lost = |i: &usize| {
            let stack = self.panes[*i].stack.as_ref();
            stack.is_some_and(|s| !has(&self.panes[..*i], s))
        };
        let lost = (0..self.panes.len()).find(is_lost);
        let is_gone = |(stack, _): &(PathBuf, Vec<PathBuf>)| !has(&self.panes, stack);
        let was_at_it = self.at_stack.as_ref().is_some_and(is_gone);
        if let Some(lost) = lost {
            let before = self.shown_path().to_owned();
            for old in self.panes.split_off(lost) {
                page.remove("view", &format!("{}-p{}-pane", self.prefix, old.number));
            }
            self.active = self.active.min(self.panes.len().saturating_sub(1));
            // What nobody sees any more shouldn't be selected.
            let rows = self.panes.iter().flat_map(|p| &p.rows);
            let seen: HashSet<&PathBuf> = rows
                .filter(|r| r.stack.is_none())
                .map(|r| &r.entry.path)
                .collect();
            self.selected.retain(|p| seen.contains(p));
            page.remove("view", &format!("{}-look", self.prefix));
            page.patch_with("view", &format!("{}-row", self.body_id()), |page| {
                self.draw_look(page);
            });
            if before != self.shown_path() {
                self.redraw_bar(page);
            }
        }
        if was_at_it {
            self.at_stack = None;
        }
        if was_at_it || lost.is_some() {
            for pane in 0..self.panes.len() {
                self.show_chosen(pane, page);
            }
        }
    }

    /// Have a list look as if what is selected were selected in it.
    fn show_chosen(&mut self, pane: usize, page: &mut Page) {
        if self.is_desk() {
            return self.show_desk(page);
        }
        let pane = &self.panes[pane];
        let chosen = [val("selected", self.chosen(&pane.rows))];
        page.message("select", &self.pane_id(pane), &chosen);
    }

    /// Which rows are selected, in the way that lists say it.
    pub(crate) fn chosen(&self, rows: &[Row]) -> String {
        let selected: HashSet<&PathBuf> = self.selected.iter().collect();
        let in_hand = self.in_hand();
        let mut text = String::new();
        let mut start = None;
        for i in 0..=rows.len() {
            let is_in = rows.get(i).is_some_and(|r| {
                // In columns, those that lead to the next one
                let is_open = || {
                    let to = self.leads_to(&r.entry);
                    let is_it = |p: &Pane| match &p.stack {
                        Some(stack) => *stack == r.entry.path,
                        None => to.as_ref() == Some(&p.folder),
                    };
                    self.panes.iter().any(is_it)
                };
                let mut files = r.files().iter();
                let is_chosen = match in_hand {
                    // Its files are, too, but one only sees that at the stack.
                    Some(stack) => r.entry.path == stack,
                    None => !r.files().is_empty() && files.all(|f| selected.contains(&f.path)),
                };
                is_chosen || self.mode == Mode::Columns && is_open()
            });
            match (is_in, start) {
                (true, None) => start = Some(i),
                (false, Some(first)) => {
                    let space = if text.is_empty() { "" } else { " " };
                    text += &format!("{space}{first}-{}", i - 1);
                    start = None;
                }
                _ => {}
            }
        }
        text
    }

    // -- How it looks -----------------------------------------------------------

    pub fn customize(&self, seat: &str, page: &mut Page) {
        let seat = (!seat.is_empty()).then(|| val("seat", seat));
        page.message(
            "customize",
            &format!("{}-bar", self.prefix),
            seat.as_slice(),
        );
    }

    /// All of it
    pub fn draw(&mut self, folders: &mut Folders, page: &mut Page) -> Vec<Told> {
        self.load_all(folders);
        let mut told = Vec::new();
        if self.panel.is_some() {
            told.push(self.renew_panel());
        }
        let id = |part: &str| format!("{}-{part}", self.prefix);
        let class = format!(
            "relative flex-col-reverse overflow-clip {}",
            self.settings.class
        );
        let mut props = vec![
            val("class", class),
            val(
                "events",
                match (self.settings.is_editable, self.settings.is_browser) {
                    (true, true) => "keydown, pointerdown, dragover, resize",
                    (true, false) => EDITS,
                    (false, true) => "keydown, resize",
                    (false, false) => "keydown",
                },
            ),
        ];
        let sizes = self.settings.others.iter();
        props.extend(sizes.filter(|p| p.key() != "autofocus").cloned());
        page.put("view", &id("root"), &props);
        page.commands.extend(b" {");
        // From the bottom to the top: the buttons in the bar mirror what is below them, so that has
        // to be drawn before.
        self.draw_status(page);
        page.put(
            "view",
            &id("mid"),
            &[
                val("class", "flex-row flex-1 min-h-0"),
                // The bar is above it.
                val("safe-area", "0 inherit inherit"),
            ],
        );
        page.commands.extend(b" {");
        let class = match self.settings.is_browser {
            true => "w-full flex-1 min-h-0 flex-col",
            false => "flex-col flex-1 min-w-0 h-full",
        };
        if self.settings.is_browser {
            let mut nav = vec![
                val("name", "org.byo.Files"),
                val("sidebar-width", "176"),
                flag("collapsible"),
                val("class", "flex-1 min-w-0 h-full"),
            ];
            nav.extend(self.pane_props());
            page.put("navigation-view", &id("nav"), &nav);
            page.commands.extend(b" {");
            page.slot("sidebar", |page| self.draw_places(page));
        }
        self.banner = self.banner_now(page);
        let mut main = vec![val("class", class)];
        main.extend(self.main_events().filter(|_| self.settings.is_browser));
        page.put("view", &id("main"), &main);
        page.commands.extend(b" {");
        self.draw_banner(page);
        self.draw_body(page);
        page.commands.extend(b"\n}");
        if self.settings.is_browser {
            page.commands.extend(b"\n}");
        }
        self.draw_panel(page);
        page.commands.extend(b"\n}");
        if self.settings.is_browser {
            self.draw_bar(page);
        }
        page.commands.extend(b"\n}");
        self.tell_desk(&mut told);
        told
    }

    fn draw_bar(&self, page: &mut Page) {
        let id = |part: &str| format!("{}-{part}", self.prefix);
        // In a window without a title bar, the buttons are next to it.
        let class =
            "w-full h-safe-top-or-toolbar-md px-safe-top-or-toolbar border-b border-line-faint";
        let mut bar = vec![val("class", class)];
        if let Some(name) = &self.settings.toolbar {
            bar.push(val("name", &**name));
            bar.extend(self.settings.window.as_deref().map(|w| val("window", w)));
        }
        page.put_with("toolbar", &id("bar"), &bar, |page| {
            let button =
                |page: &mut Page, name: &str, [icon, label]: [&str; 2], rest: Vec<Prop>| {
                    let mut props = vec![val("icon", icon), val("label", label)];
                    props.extend(rest);
                    page.put("button", &id(name), &props);
                };
            let unless = |can: bool| (!can).then(|| flag("disabled"));
            let look = ["sf:sidebar.left fd:sidebar-show", "Sidebar"];
            button(page, "side", look, self.side_props());
            let (back, forward) = (!self.past.is_empty(), !self.future.is_empty());
            let mut props = vec![
                val("name", "past"),
                val("label", "Back and Forward"),
                flag("separators"),
            ];
            props.extend(unless(back || forward));
            page.put_with("button-group", &id("past"), &props, |page| {
                let look = ["sf:arrow.left fd:go-previous", "Back"];
                button(page, "back", look, unless(back).into_iter().collect());
                let look = ["sf:arrow.right fd:go-next", "Forward"];
                button(page, "forward", look, unless(forward).into_iter().collect());
            });
            let mut props = vec![val("name", "up")];
            let has_parent = self.search().is_some() || place::above(&self.path).is_some();
            props.extend(unless(has_parent));
            let look = ["sf:arrow.up.folder fd:go-up", "Enclosing Folder"];
            button(page, "up", look, props);
            let props = [
                val("name", "place"),
                val("label", "Path"),
                val("min-width", "140"),
                flag("flexible"),
                flag("always"),
            ];
            page.put("toolbar-item", &id("place"), &props);
            page.commands.extend(b" {");
            if let Some((text, folder)) = self.search() {
                // Keys that the field has no use for
                let class = "flex-row flex-1 items-center px-2";
                let props = [val("class", class), val("events", "keydown")];
                page.put_with("view", &id("find"), &props, |page| {
                    let props = [
                        val("value", text),
                        val("placeholder", format!("Search “{}”", name_of(folder))),
                        val("purpose", "search"),
                        val("spelling", "off"),
                        val("events", "input,change"),
                        val("variant", "bubble"),
                        val("class", "w-full"),
                    ];
                    page.put("text-field", &id("query"), &props);
                });
            }
            let class = match self.search() {
                Some(_) => "hidden",
                None => "flex-row flex-1 min-w-0 items-center px-2 gap-1 overflow-clip",
            };
            page.view(&id("trail"), class, |page| {
                if self.search().is_some() {
                    return;
                }
                let home = home();
                let mut all = place::trail(self.here());
                // What home is in says nothing.
                if let Some(at) = all.iter().position(|p| *p == home) {
                    all.truncate(at + 1);
                }
                let trash = crate::ops::trash_files();
                if let Some(at) = all.iter().position(|p| *p == trash) {
                    all.truncate(at + 1);
                }
                // The last few matter most.
                let most = if self.is_narrow() { 1 } else { 5 };
                for (i, path) in all.iter().enumerate().take(most).rev() {
                    let name = shorten(&name_of(path), 24);
                    let outside = all.get(i + 1);
                    let is_mount =
                        !place::is_local(path) && outside.is_none_or(|p| place::is_local(p));
                    let color = if i == 0 { "text-fg" } else { "text-fg-muted" };
                    let class = "flex-row items-center gap-1 px-1 rounded shrink-0";
                    let events = match i {
                        0 => "pointerdown, pointermove, pointerup",
                        _ => "pointerdown",
                    };
                    let mut props = vec![
                        val("class", class),
                        val("events", events),
                        val("cursor", "pointer"),
                    ];
                    props.extend((i == 0).then(|| flag("draggable")));
                    page.put_with("view", &id(&format!("trail{i}")), &props, |page| {
                        if is_mount {
                            // One sees where the archive begins.
                            let icon = page.icons.of_mount(path);
                            let id = id(&format!("trail{i}-icon"));
                            page.named(&id, &icon, SMALL, "pointer-events-none");
                        } else if i == 0 {
                            // It stands for the folder, and can be dragged.
                            let icon = match self.places.iter().find(|p| p.path == *path) {
                                Some(place) => place.icons.join(" mime:"),
                                None => "inode/directory".to_owned(),
                            };
                            let icon = format!("mime:{icon}");
                            page.named(&id("trail0-icon"), &icon, SMALL, "pointer-events-none");
                        }
                        let class = format!("text-sm whitespace-nowrap {color}");
                        page.text(&id(&format!("trail{i}-name")), &name, &class);
                    });
                    if i > 0 {
                        let class = "text-sm text-fg-faint/60";
                        page.text(&id(&format!("trail{i}-after")), "›", class);
                    }
                }
                self.draw_branch(page);
            });
            page.commands.extend(b"\n}");
            let mut props = vec![val("name", "search")];
            props.extend(self.search().map(|_| flag("selected")));
            let look = ["sf:magnifyingglass fd:edit-find", "Search"];
            button(page, "look", look, props);
            let props = [
                val("name", "modes"),
                val("label", "View"),
                val("size", "sm"),
                val("priority", "-1"),
            ];
            page.put_with("button-group", &id("modes"), &props, |page| {
                for (mode, name, icon) in MODES {
                    let label = match mode {
                        Mode::Grid => "Icons",
                        Mode::List => "List",
                        Mode::Tree => "Tree",
                        Mode::Columns => "Columns",
                    };
                    let selected = (mode == self.mode).then(|| flag("selected"));
                    let rest = selected.into_iter().collect();
                    button(page, &format!("mode-{name}"), [icon, label], rest);
                }
            });
            if self.settings.toolbar.is_some() {
                let props = byo_kit::share::props(self.can_share());
                page.put("button", &id("act-share"), &props);
            }
            // For those who want them. They do the same as those in the menu.
            let more = [
                ("folder", "sf:folder.badge.plus fd:folder-new", "New Folder"),
                ("trash", "sf:trash fd:user-trash", "Move to Trash"),
                ("info", "sf:info.circle fd:dialog-information", "Show Info"),
                ("peek", "sf:eye fd:view-reveal", "Quick Look"),
                ("hidden", "sf:eye.slash fd:view-hidden", "Show Hidden Files"),
            ];
            for (name, icon, label) in more {
                let changes = matches!(name, "folder" | "trash");
                if self.settings.toolbar.is_some() && (self.settings.is_editable || !changes) {
                    let props = vec![val("name", name), flag("hidden")];
                    button(page, &format!("act-{name}"), [icon, label], props);
                }
            }
        });
    }

    pub(crate) fn draw_places(&self, page: &mut Page) {
        let id = |part: &str| format!("{}-{part}", self.prefix);
        // Something can also be dropped next to the places, and has a menu there.
        let events = match self.settings.is_editable {
            true => "dragover, pointerdown",
            false => "pointerdown",
        };
        let class = "w-full h-full flex-col";
        let props = [val("class", class), val("events", events)];
        page.put_with("view", &id("places"), &props, |page| {
            let list = [
                self.here_at_side(),
                val("focusable", "controls"),
                val("class", "w-full flex-1 min-h-0"),
            ];
            page.put_with("source-list", &id("list"), &list, |page| {
                for (i, place) in self.places.iter().enumerate() {
                    let names: Vec<_> = place.icons.iter().map(|n| format!("mime:{n}")).collect();
                    let props = [
                        val("index", i.to_string()),
                        val("label", shorten(&place.label, 80)),
                        val("icon", names.join(" ")),
                    ];
                    let id = id(&format!("place{i}"));
                    page.put_with("source-item", &id, &props, |page| {
                        let over = [
                            val("class", "absolute inset-0"),
                            val("events", "pointerdown"),
                        ];
                        page.put("view", &format!("{id}-in"), &over);
                    });
                }
            });
        });
    }

    /// Which of the places is shown, if any
    fn here_at_side(&self) -> Prop {
        let at = self.places.iter().position(|p| p.path == self.path);
        val("selected", at.map_or(String::new(), |i| i.to_string()))
    }

    pub(crate) fn body_id(&self) -> String {
        format!("{}-b{}", self.prefix, self.body)
    }

    /// The lists, in a new object
    fn draw_body(&mut self, page: &mut Page) {
        let chosen: Vec<String> = self.panes.iter().map(|p| self.chosen(&p.rows)).collect();
        let mut panes = std::mem::take(&mut self.panes);
        let mut desk = self.desk.take();
        let id = self.body_id();
        if self.mode == Mode::Columns {
            let props = [
                val("class", "flex-1 min-h-0 w-full"),
                val("direction", "horizontal"),
            ];
            page.put_with("scroll-view", &id, &props, |page| {
                page.view(&format!("{id}-row"), "flex-row h-full", |page| {
                    for (pane, chosen) in panes.iter_mut().zip(&chosen) {
                        self.draw_pane(pane, chosen, page);
                    }
                    self.draw_look(page);
                });
            });
        } else {
            page.view(
                &id,
                "relative flex-col flex-1 min-h-0 w-full overflow-clip",
                |page| {
                    for (pane, chosen) in panes.iter_mut().zip(&chosen) {
                        match &mut desk {
                            Some(desk) if self.mode == Mode::Grid => {
                                self.draw_desk(desk, pane, page);
                            }
                            _ => self.draw_pane(pane, chosen, page),
                        }
                    }
                },
            );
        }
        self.desk = desk;
        self.panes = panes;
    }

    /// What the header of a list has, in the way that lists want it
    fn columns(&self) -> String {
        let width = |name: &str, usual: u32| {
            let mut all = self.widths.split_whitespace();
            all.find_map(|w| w.strip_prefix(name)?.strip_prefix('=')?.parse().ok())
                .unwrap_or(usual)
        };
        let mut text = format!("name=Name {}", width("name", 300));
        for sort in &self.columns_shown() {
            let (label, usual, more) = match sort {
                Sort::Size => ("Size", 90, " right"),
                Sort::Modified => ("Modified", 140, ""),
                Sort::Place => ("Where", 160, ""),
                _ => ("Kind", 130, ""),
            };
            let name = sort.name();
            text += &format!("\n{name}={label} {}{more}", width(name, usual));
        }
        text
    }

    fn columns_shown(&self) -> Vec<Sort> {
        let place = self.search().map(|_| Sort::Place);
        place.into_iter().chain(self.shown.clone()).collect()
    }

    fn sort_props(&self) -> [Prop; 2] {
        let down = match self.sort.1 {
            true => flag("descending"),
            false => Prop::remove("descending"),
        };
        let by_fit = self.search().is_some() && self.sort == Default::default();
        let name = if by_fit { "" } else { self.sort.0.name() };
        [val("sort", name), down]
    }

    fn draw_pane(&self, pane: &mut Pane, chosen: &str, page: &mut Page) {
        let id = self.pane_id(pane);
        let is_column = self.mode == Mode::Columns;
        let mut props = vec![
            val("count", pane.rows.len().to_string()),
            val("selected", chosen),
            val("class", "flex-1 min-h-0 w-full p-1"),
        ];
        match self.mode {
            Mode::Grid => {
                props.push(val("item-width", (self.size + 48).to_string()));
                props.push(val("item-height", (self.size + 54).to_string()));
            }
            _ => props.push(val("item-height", "26")),
        }
        if matches!(self.mode, Mode::List | Mode::Tree) {
            props.push(val("columns", self.columns()));
            props.extend(
                self.sort_props()
                    .into_iter()
                    .filter(|p| p.key() != "descending" || self.sort.1),
            );
        }
        if self.settings.is_multiple {
            props.push(val("selection", "multiple"));
        }
        if self.settings.is_editable {
            props.push(val("events", "focus, blur"));
        }
        if self.mode != Mode::Columns {
            // On a phone, nobody double-clicks.
            props.push(val("tap", "open"));
        }
        let focus = self.settings.others.iter().any(|p| p.key() == "autofocus");
        flag_if(&mut props, "draggable", self.settings.is_editable);
        flag_if(&mut props, "autofocus", focus && pane.number == 1);
        let class = match is_column {
            true => "relative flex-col h-full shrink-0 border-r border-line-faint",
            false => "relative flex-col flex-1 min-h-0 w-full",
        };
        let mut outer = vec![val("class", class)];
        if is_column {
            outer.push(val("width", COLUMN.to_string()));
        }
        pane.made.clear();
        pane.flights.stop();
        page.put_with("view", &format!("{id}-pane"), &outer, |page| {
            page.put_with(self.list_kind(), &id, &props, |page| {
                let rows = pane.range.0..(pane.range.1 + 1).min(pane.rows.len());
                for i in rows {
                    self.draw_row(pane, i, page);
                    pane.made.insert(pane.item(i));
                }
            });
            self.put_note(pane, page);
        });
    }

    pub(crate) fn put_note(&self, pane: &Pane, page: &mut Page) {
        let id = format!("{}-note", self.pane_id(pane));
        let class = "absolute left-0 top-16 w-full items-center justify-center pointer-events-none";
        page.view(&id, class, |page| {
            let note = pane.note.as_deref().unwrap_or_default();
            page.text(&format!("{id}-text"), note, "text-sm text-fg-faint");
        });
    }

    fn draw_note(&self, pane: &Pane, page: &mut Page) {
        let id = format!("{}-pane", self.pane_id(pane));
        page.patch_with("view", &id, |page| self.put_note(pane, page));
    }

    /// Make the items that the list wants, and none that it doesn't.
    pub(crate) fn fill(&self, pane: &mut Pane, page: &mut Page, is_new: bool) {
        self.fill_with(pane, page, is_new, &HashSet::new());
    }

    /// Make all of them anew, except for these places, which look the same as before.
    fn fill_but(&self, pane: &mut Pane, page: &mut Page, same: &HashSet<usize>) {
        self.fill_with(pane, page, true, same);
    }

    fn fill_with(&self, pane: &mut Pane, page: &mut Page, is_new: bool, same: &HashSet<usize>) {
        let wanted = pane.range.0..(pane.range.1 + 1).min(pane.rows.len());
        let id = self.pane_id(pane);
        let items: HashSet<usize> = wanted.clone().map(|i| pane.item(i)).collect();
        let mut gone: Vec<usize> = pane.made.iter().copied().collect();
        gone.retain(|i| !items.contains(i) && !pane.flights.is_leaving(*i));
        gone.sort_unstable();
        for i in gone {
            page.remove("list-item", &format!("{id}-r{i}"));
            pane.made.remove(&i);
        }
        let mut new: Vec<usize> = wanted
            .filter(|i| is_new || !pane.made.contains(&pane.item(*i)))
            .filter(|i| !same.contains(i))
            .collect();
        if pane.flights.has_names() {
            // Files come out from behind their stacks.
            new.sort_by_key(|i| pane.rows[*i].stack.is_some());
        }
        if new.is_empty() {
            return;
        }
        page.patch_with(self.list_kind(), &id, |page| {
            if is_new {
                self.draw_leaving(pane, page);
            }
            for i in new {
                self.draw_row(pane, i, page);
                pane.made.insert(pane.item(i));
            }
        });
    }

    pub(crate) fn draw_row(&self, pane: &Pane, index: usize, page: &mut Page) {
        let row = &pane.rows[index];
        if let Some(stack) = &row.stack {
            return self.draw_stack(pane, index, stack, page);
        }
        let entry = &*row.entry;
        let item = pane.item(index);
        let id = format!("{}-r{item}", self.pane_id(pane));
        let part = |name: &str| format!("{id}-{name}");
        let name = &entry.name;
        let color = if entry.is_hidden {
            "text-fg-faint"
        } else {
            "text-fg"
        };
        let class = match self.mode {
            Mode::Grid => tile_space(self.size),
            Mode::Columns => "flex-row items-center px-2 gap-2",
            _ => "",
        };
        let mut props = vec![val("index", index.to_string()), val("class", class)];
        props.extend(pane.flights.props(item));
        props.extend(self.is_renaming(entry).then(|| flag("editing")));
        page.put_with("list-item", &id, &props, |page| match self.mode {
            Mode::Grid if self.is_renaming(entry) => {
                page.icon(&part("i"), entry, self.size);
                self.draw_field(&part("e"), "w-full", page);
            }
            Mode::Grid => {
                page.icon(&part("i"), entry, self.size);
                let color = self.settings.color_on_desktop().unwrap_or(color);
                let class = format!("text-xs text-center break-words w-full {color}");
                page.text(&part("n"), &shorten(name, 30), &class);
                // At the lower right corner of the icon, which is in the middle, and 8 pixels from the top
                let (x, y) = (self.size / 2 - 12, self.size - 8);
                let class = format!(
                    "absolute top-[{y}px] left-1/2 ml-[{x}px] h-4 min-w-4 px-1 flex-row \
                     items-center justify-center rounded-full bg-surface border border-line-faint \
                     pointer-events-none"
                );
                let mut props = vec![val("class", class)];
                let has_badge = self
                    .has_badges(page)
                    .then(|| page.icons.versions.badge(&entry.path));
                flag_if(&mut props, "hidden", has_badge.flatten().is_none());
                if has_badge.is_some() {
                    page.put_with("view", &part("vb"), &props, |page| {
                        self.draw_badge(&part("v"), entry, "text-[10px]", page);
                    });
                }
            }
            Mode::Columns => {
                page.icon(&part("i"), entry, SMALL);
                page.view(&part("m"), "flex-1 min-w-0 overflow-clip", |page| {
                    if self.is_renaming(entry) {
                        return self.draw_field(&part("e"), "w-full", page);
                    }
                    let class = format!("text-sm whitespace-nowrap {color}");
                    page.text(&part("n"), &shorten(name, 26), &class);
                });
                self.draw_badge(&part("v"), entry, "text-xs shrink-0", page);
                let sign = self.leads_to(entry).map_or("", |_| "›");
                page.text(&part("a"), sign, "text-sm text-fg-faint");
            }
            Mode::List | Mode::Tree => {
                let in_name = |page: &mut Page| {
                    if self.mode == Mode::Tree || pane.has_stacks {
                        // In a list, only stacks open where they are.
                        let to = self.leads_to(entry).filter(|_| self.mode == Mode::Tree);
                        let is_open = to.map(|to| pane.open.contains(&to));
                        draw_sign(&id, row.depth, is_open, page);
                    }
                    page.icon(&part("i"), entry, SMALL);
                    if self.is_renaming(entry) {
                        return self.draw_field(&part("e"), "flex-1", page);
                    }
                    let class = format!("text-sm whitespace-nowrap {color}");
                    page.text(&part("n"), &shorten(name, 80), &class);
                    self.draw_badge(&part("v"), entry, "text-xs shrink-0 pl-1", page);
                };
                page.slot("name", |page| {
                    let class = "w-full flex-row items-center gap-1";
                    page.view(&part("m"), class, in_name);
                });
                for sort in &self.columns_shown() {
                    let text = match sort {
                        Sort::Size if entry.is_folder => String::new(),
                        Sort::Size => describe_size(entry.size),
                        Sort::Place => {
                            let folder = entry.path.parent().map(short_path);
                            shorten(&folder.unwrap_or_default(), 40)
                        }
                        Sort::Modified => describe_time(entry.modified, &jiff::Zoned::now()),
                        _ => describe_kind(entry.kind),
                    };
                    let name = sort.name();
                    page.slot(name, |page| {
                        let class = "text-xs text-fg-muted whitespace-nowrap";
                        page.text(&part(name), &text, class);
                    });
                }
            }
        });
    }

    // -- Version control --------------------------------------------------------

    /// Those that `byo-versions` is asked about
    pub fn folders_with_badges(&self) -> Vec<PathBuf> {
        if !self.settings.is_editable || self.settings.is_desktop {
            return Vec::new();
        }
        let folders = self
            .panes
            .iter()
            .flat_map(|p| p.open.iter().chain([&p.folder]));
        let folders = folders.filter(|f| search_of(f).is_none() && place::is_local(f));
        folders.cloned().collect()
    }

    fn has_badges(&self, page: &Page) -> bool {
        page.icons.versions.is_used && self.settings.is_editable && !self.settings.is_desktop
    }

    fn draw_badge(&self, id: &str, entry: &Entry, place: &str, page: &mut Page) {
        if !self.has_badges(page) {
            return;
        }
        let badge = page.icons.versions.badge(&entry.path);
        let (letter, color) = badge.unwrap_or_default();
        let class = format!("font-medium {color} {place}");
        let mut props = vec![val("content", letter), val("class", class)];
        flag_if(&mut props, "hidden", badge.is_none());
        page.put("text", id, &props);
    }

    pub fn redraw_badges(&self, files: &HashSet<PathBuf>, page: &mut Page) {
        if files.is_empty() || self.folders_with_badges().is_empty() {
            return;
        }
        for pane in &self.panes {
            let is_other = |i: &usize| {
                let row = &pane.rows[*i];
                row.stack.is_none()
                    && files.contains(&row.entry.path)
                    && !self.is_renaming(&row.entry)
                    && pane.made.contains(&pane.item(*i))
            };
            let rows: Vec<usize> = (0..pane.rows.len()).filter(is_other).collect();
            if !rows.is_empty() {
                page.patch_with(self.list_kind(), &self.pane_id(pane), |page| {
                    rows.iter().for_each(|i| self.draw_row(pane, *i, page));
                });
            }
        }
    }

    /// After the path: the branch that the folder is on. It opens what has changed.
    fn draw_branch(&self, page: &mut Page) {
        let Some(branch) = &self.branch else { return };
        let id = |part: &str| format!("{}-branch{part}", self.prefix);
        let class = "flex-row items-center gap-1 ml-2 px-1 rounded min-w-0 overflow-clip";
        let props = [
            val("class", class),
            val("events", "pointerdown"),
            val("cursor", "pointer"),
        ];
        page.put_with("view", &id(""), &props, |page| {
            let icon = "sf:arrow.triangle.branch fd:vcs-branch fd:git-branch";
            page.named(&id("-icon"), icon, 14, "pointer-events-none");
            page.text(&id("-name"), branch, "text-xs text-fg-muted truncate");
        });
    }

    pub fn update_branch(&mut self, page: &mut Page) {
        let branch = page.icons.versions.branch(self.here());
        if branch == self.branch.as_deref() {
            return;
        }
        self.branch = branch.map(str::to_owned);
        if !self.settings.is_browser || self.search().is_some() {
            return;
        }
        match self.branch {
            Some(_) => {
                let trail = format!("{}-trail", self.prefix);
                page.patch_with("view", &trail, |page| self.draw_branch(page));
            }
            None => page.remove("view", &format!("{}-branch", self.prefix)),
        }
    }

    /// Several files in a row like that of a folder
    fn draw_stack_row(&self, pane: &Pane, index: usize, stack: &Stack, page: &mut Page) {
        let row = &pane.rows[index];
        let id = format!("{}-r{index}", self.pane_id(pane));
        let part = |name: &str| format!("{id}-{name}");
        let is_column = self.mode == Mode::Columns;
        let class = match is_column {
            true => "flex-row items-center px-2 gap-2",
            false => "",
        };
        let icon = |page: &mut Page| {
            let names = "sf:square.stack.3d.up.fill fd:folder";
            page.named(&part("i"), names, SMALL, "shrink-0");
        };
        let name = |page: &mut Page| {
            let label = format!("{} ({})", row.entry.name, stack.files.len());
            page.text(&part("n"), &label, "text-sm whitespace-nowrap text-fg");
        };
        let props = [val("index", index.to_string()), val("class", class)];
        page.put_with("list-item", &id, &props, |page| {
            if is_column {
                icon(page);
                page.view(&part("m"), "flex-1 min-w-0 overflow-clip", name);
                page.text(&part("a"), "›", "text-sm text-fg-faint");
                return;
            }
            page.slot("name", |page| {
                let class = "w-full flex-row items-center gap-1";
                page.view(&part("m"), class, |page| {
                    draw_sign(&id, row.depth, Some(stack.is_open), page);
                    icon(page);
                    name(page);
                });
            });
            if self.columns_shown().contains(&Sort::Size) {
                let size: u64 = stack.files.iter().map(|f| f.size).sum();
                page.slot(Sort::Size.name(), |page| {
                    let class = "text-xs text-fg-muted whitespace-nowrap";
                    page.text(&part(Sort::Size.name()), &describe_size(size), class);
                });
            }
        });
    }

    /// Several files on top of each other
    fn draw_stack(&self, pane: &Pane, index: usize, stack: &Stack, page: &mut Page) {
        if self.mode != Mode::Grid {
            return self.draw_stack_row(pane, index, stack, page);
        }
        let item = pane.item(index);
        let id = format!("{}-r{item}", self.pane_id(pane));
        let part = |name: &str| format!("{id}-{name}");
        let class = tile_space(self.size);
        let mut props = vec![val("index", index.to_string()), val("class", class)];
        props.extend(pane.flights.props(item));
        page.put_with("list-item", &id, &props, |page| {
            let size = self.size;
            let space = format!("relative w-[{size}px] h-[{size}px] shrink-0");
            page.view(&part("s"), &space, |page| {
                if stack.is_open {
                    return draw_open(&part("o"), size, page);
                }
                let shown = stack.files.len().min(IN_STACK.len());
                let files = stack.files[..shown].iter().rev();
                for (i, (file, class)) in files.zip(&IN_STACK[3 - shown..]).enumerate() {
                    page.view(&part(&format!("f{i}")), class, |page| {
                        page.icon(&part(&format!("f{i}i")), file, size);
                    });
                }
            });
            let label = format!("{} ({})", pane.rows[index].entry.name, stack.files.len());
            let color = self.settings.color_on_desktop().unwrap_or("text-fg");
            page.text(
                &part("n"),
                &label,
                &format!("text-xs text-center w-full {color}"),
            );
        });
    }

    /// Next to the columns, what the file is that was chosen in the last one
    fn draw_look(&self, page: &mut Page) {
        let id = format!("{}-look", self.prefix);
        let Some(entry) = self.single().filter(|e| self.leads_to(e).is_none()) else {
            return page.put("view", &id, &[flag("hidden")]);
        };
        page.view(&id, "w-72 h-full p-3 shrink-0", |page| {
            page.preview(&format!("{id}-file"), entry, "w-full h-full", &[]);
        });
    }

    /// A window that shows what is in the chosen file, or none
    pub(crate) fn show_peek(&mut self, is_on: bool, folders: &mut Folders, page: &mut Page) {
        let Some(entry) = self.single().filter(|_| is_on) else {
            return self.close_peek(page);
        };
        if self.peek.is_some() {
            return self.draw_peek(None, folders, page);
        }
        let path = entry.path.clone();
        // Whoever presses it twice at once wants none.
        self.waits_to_look = !self.waits_to_look;
        if self.waits_to_look {
            let icon = self.icon_of(&path);
            let then = Then::Look(self.prefix.clone(), path);
            page.icons.questions.push((icon, then));
        }
    }

    /// It is known where the icon of a file is that someone wants to look into, if one can see it.
    pub(crate) fn look(
        &mut self,
        path: &Path,
        from: Option<&str>,
        folders: &mut Folders,
        page: &mut Page,
    ) {
        if std::mem::take(&mut self.waits_to_look) {
            // Another file could be selected by now.
            let is_same = self.single().is_some_and(|e| e.path == path);
            self.draw_peek(from.filter(|_| is_same), folders, page);
        }
    }

    fn draw_peek(&mut self, from: Option<&str>, folders: &mut Folders, page: &mut Page) {
        let id = format!("{}-peek", self.prefix);
        let Some(entry) = self.single().cloned() else {
            return;
        };
        let was_inside = self.inside.take().is_some();
        self.inside = entry.mount.clone().map(|place| {
            let content = folders.get(&place);
            (place, content)
        });
        // What is in an archive looks different each time.
        if self.peek.is_some() && (was_inside || self.inside.is_some()) {
            page.remove("view", &format!("{id}-box"));
        }
        let mut peek = self.peek.take().unwrap_or_default();
        let parent = self.settings.window.as_deref();
        peek.draw(&id, parent, from, &entry, page, |page| match &self.inside {
            Some((_, content)) => self.draw_inside(&entry, content.as_deref(), page),
            None => {
                let plays = [flag("autoplay")];
                page.preview(&format!("{id}-file"), &entry, "w-full h-full", &plays);
            }
        });
        self.peek = Some(peek);
    }

    fn close_peek(&mut self, page: &mut Page) {
        self.inside = None;
        self.waits_to_look = false;
        // It goes back to where the icon is now.
        if let Some(peek) = self.peek.take() {
            let then = Then::Close(self.prefix.clone());
            page.icons.questions.push((self.icon_of(&peek.path), then));
        }
    }

    /// The copy of a file that is needed to show what is in it is there.
    pub fn copied(&mut self, path: &Path, page: &mut Page) {
        for pane in &self.panes {
            let row = pane.rows.iter().position(|r| {
                let mut files = r.stack.iter().flat_map(|s| &s.files);
                r.entry.path == path || files.any(|f| f.path == path)
            });
            if let Some(row) = row.filter(|r| pane.made.contains(&pane.item(*r))) {
                page.patch_with(self.list_kind(), &self.pane_id(pane), |page| {
                    self.draw_row(pane, row, page);
                });
            }
        }
        let Some(entry) = self.single().filter(|e| e.path == path) else {
            return;
        };
        let mut show = |place: &str, file: &str, more: &[Prop]| {
            page.patch_with("view", &format!("{}-{place}", self.prefix), |page| {
                let id = format!("{}-{file}", self.prefix);
                page.preview(&id, entry, "w-full h-full", more);
            });
        };
        if self.peek.is_some() && self.inside.is_none() {
            show("peek-box", "peek-file", &[flag("autoplay")]);
        }
        if self.mode == Mode::Columns && self.leads_to(entry).is_none() {
            show("look", "look-file", &[]);
        }
        if self.panel.is_some() {
            show("info-top", "info-file", &[]);
        }
    }

    /// What isn't in the view itself goes with it.
    pub fn end(&mut self, page: &mut Page) {
        if self.peek.take().is_some() {
            page.remove("app-window", &format!("{}-peek", self.prefix));
        }
        if matches!(self.status, Some(Status::Question(_) | Status::Ask(..))) {
            self.set_status(None, page);
        }
    }

    /// Put new lists in the place of the old ones.
    fn redraw(&mut self, old: u64, folders: &mut Folders, page: &mut Page) {
        self.redraw_body(old, folders, page);
        self.redraw_bar(page);
    }

    fn redraw_body(&mut self, old: u64, folders: &mut Folders, page: &mut Page) {
        self.close_peek(page);
        self.load_all(folders);
        // Columns are in another kind of object.
        for kind in ["view", "scroll-view"] {
            page.remove(kind, &format!("{}-b{old}", self.prefix));
        }
        if self.settings.is_browser {
            let list = format!("{}-list", self.prefix);
            page.patch("source-list", &list, &[self.here_at_side()]);
            if self.is_narrow() {
                self.show_panes(page);
            }
        }
        page.patch_with("view", &format!("{}-main", self.prefix), |page| {
            self.draw_body(page);
        });
    }

    pub(crate) fn redraw_bar(&self, page: &mut Page) {
        if self.settings.is_browser {
            // The path can have fewer parts now.
            page.remove("view", &format!("{}-trail", self.prefix));
            if self.search().is_none() {
                page.remove("view", &format!("{}-find", self.prefix));
            }
            let root = format!("{}-root", self.prefix);
            page.patch_with("view", &root, |page| self.draw_bar(page));
        }
    }

    // -- What happens -----------------------------------------------------------

    /// The app has other wishes. Everything has to be drawn anew then.
    pub fn set(&mut self, settings: Settings) {
        let old = std::mem::replace(&mut self.settings, settings);
        // People can change these too, so only what is new counts.
        if let Some(path) = &self.settings.path
            && old.path != self.settings.path
            && *path != self.path
        {
            let path = path.clone();
            self.go(path);
        }
        if let Some(mode) = self
            .settings
            .mode
            .filter(|_| old.mode != self.settings.mode)
        {
            self.set_mode(mode);
        }
        if let Some(sort) = self
            .settings
            .sort
            .filter(|_| old.sort != self.settings.sort)
        {
            self.sort = sort;
        }
        if let Some(columns) = &self.settings.columns
            && old.columns != self.settings.columns
        {
            self.shown.clone_from(columns);
        }
        if old.widths != self.settings.widths {
            self.widths.clone_from(&self.settings.widths);
        }
        if let Some(size) = self
            .settings
            .size
            .filter(|_| old.size != self.settings.size)
        {
            self.size = size.clamp(32, 256);
        }
        if old.stacks != self.settings.stacks {
            self.group(self.settings.stacks);
        }
        if self.settings.is_desktop != self.desk.is_some() {
            self.desk = self.settings.is_desktop.then(Box::default);
        }
        if old.has_info != self.settings.has_info {
            self.panel = self.settings.has_info.then(Panel::default);
        }
        if old.show_hidden != self.settings.show_hidden {
            self.show_hidden = self.settings.show_hidden;
        }
    }

    pub fn set_filter(&mut self, filter: Vec<String>, folders: &mut Folders, page: &mut Page) {
        self.settings.filter = filter;
        self.selected.clear();
        self.reload_all(folders, page);
    }

    pub(crate) fn reload_all(&mut self, folders: &mut Folders, page: &mut Page) {
        for i in 0..self.panes.len() {
            self.reload(i, folders, page);
        }
        self.forget_stacks(page);
    }

    /// The other way around if it is sorted by that already
    pub(crate) fn sort_by(&mut self, sort: Sort, folders: &mut Folders, page: &mut Page) {
        // Files that people have put somewhere are only put in order again.
        let is_down = match self.is_by_hand() {
            true => self.sort.1,
            false => self.sort.0 == sort && !self.sort.1,
        };
        self.set_by_hand(false);
        self.set_sort((sort, is_down), folders, page);
    }

    fn set_sort(&mut self, sort: (Sort, bool), folders: &mut Folders, page: &mut Page) {
        self.sort = sort;
        self.reload_all(folders, page);
        if matches!(self.mode, Mode::List | Mode::Tree) {
            let id = self.pane_id(&self.panes[0]);
            page.patch("list-view", &id, &self.sort_props());
        }
    }

    /// Have other files be together. What was opened isn't there any more.
    pub(crate) fn group(&mut self, grouping: Grouping) {
        self.grouping = grouping;
        self.at_stack = None;
        for pane in &mut self.panes {
            pane.open.retain(|p| !groups::is_stack(p));
        }
    }

    /// The theme is another one.
    pub fn follow_usual_size(&mut self) {
        if self.settings.size.is_none() {
            self.set_size(usual_size());
        }
    }

    pub(crate) fn set_size(&mut self, size: u32) {
        if self.mode == Mode::Grid && size != self.size {
            self.size = size;
            self.start();
        }
    }

    pub(crate) fn toggle_column(&mut self, sort: Sort) {
        match self.shown.iter().position(|s| *s == sort) {
            Some(at) => drop(self.shown.remove(at)),
            // They are always in the same order.
            None => {
                self.shown.push(sort);
                self.shown
                    .sort_by_key(|s| SHOWN.iter().position(|o| o == s));
            }
        }
        self.start();
    }

    pub(crate) fn toggle_panel(&mut self, page: &mut Page, told: &mut Vec<Told>) {
        self.show_panel(self.panel.is_none(), page, told);
    }

    /// What is searched for, and where, if files that were found are shown.
    pub fn search(&self) -> Option<(String, &Path)> {
        search_of(self.shown_path())
    }

    /// The folder that new files go to
    pub fn here(&self) -> &Path {
        let path = self.shown_path();
        search_of(path).map_or(path, |(_, folder)| folder)
    }

    /// The folder that is shown, the last one in columns, or a search.
    fn shown_path(&self) -> &Path {
        match (self.mode, self.panes.last()) {
            (Mode::Columns, Some(pane)) => &pane.folder,
            _ => &self.path,
        }
    }

    /// Search in the folder that is shown, or show it again. Only what is on this computer can be
    /// searched.
    fn toggle_search(&mut self) {
        match self.search() {
            Some(_) => self.up(),
            None if !place::is_local(self.here()) => {}
            None => self.go(search_path(self.here(), "")),
        }
    }

    pub(crate) fn start_search(
        &mut self,
        seat: &str,
        folders: &mut Folders,
        page: &mut Page,
    ) -> Vec<Told> {
        let told = match self.search() {
            Some(_) => Vec::new(),
            None => self.change("", folders, page, Self::toggle_search),
        };
        if self.search().is_some() {
            page.focus(&format!("{}-query", self.prefix), seat);
        }
        told
    }

    /// Someone has typed something else. The field stays as it is, as they are in it.
    fn search_for(&mut self, text: &str, folders: &mut Folders, page: &mut Page) -> Vec<Told> {
        let path = search_path(self.here(), text);
        if self.search().is_none() || path == self.path {
            return Vec::new();
        }
        let old = self.body;
        self.path = path;
        self.arrive();
        self.redraw_body(old, folders, page);
        vec![Told::Selected, Told::Moved]
    }

    /// Keys in the field for searching. Most that it doesn't need aren't meant for the files.
    fn search_key(
        &mut self,
        props: &[Prop],
        seat: &str,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        let ctrl = has(props, "mod-ctrl") || has(props, "mod-meta");
        let key = get(props, "key").unwrap_or_default();
        match key {
            "Escape" => told.extend(self.change(seat, folders, page, Self::up)),
            "ArrowDown" if !ctrl => self.enter_results(seat, folders, page, told),
            "1" | "2" | "3" | "4" | "[" | "]" | "h" | "i" if ctrl => return false,
            _ => {
                self.for_field = Some(key.to_owned());
                return false;
            }
        }
        true
    }

    /// From the field to what was found
    fn enter_results(
        &mut self,
        seat: &str,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) {
        if !self.panes[0].rows.is_empty() {
            self.choose(0, 0, folders, page, told);
            self.focus(seat, page);
        }
    }

    fn go(&mut self, path: PathBuf) {
        if !self.settings.allows(&path) {
            return;
        }
        let before = std::mem::replace(&mut self.path, path);
        self.past.push(before);
        self.future.clear();
        self.arrive();
    }

    fn arrive(&mut self) {
        self.renaming = None;
        self.naming = None;
        self.coming.clear();
        self.selected.clear();
        self.leave_places();
        self.start();
    }

    fn set_mode(&mut self, mode: Mode) {
        self.path = self.shown_path().to_owned();
        self.mode = mode;
        self.start();
    }

    /// Go to another folder, or show the same in another way.
    pub fn change(
        &mut self,
        seat: &str,
        folders: &mut Folders,
        page: &mut Page,
        f: impl FnOnce(&mut Self),
    ) -> Vec<Told> {
        let path = self.shown_path().to_owned();
        let (old, selected) = (self.body, self.selected.clone());
        f(self);
        let mut told = Vec::new();
        if self.body != old {
            self.redraw(old, folders, page);
            if !seat.is_empty() {
                self.focus(seat, page);
            }
        }
        if selected != self.selected {
            told.push(Told::Selected);
        }
        if path != self.shown_path() {
            told.push(Told::Moved);
        }
        told
    }

    pub fn navigate(&mut self, to: PathBuf) {
        if to != self.path || self.panes.len() > 1 {
            self.go(to);
        }
    }

    pub fn back(&mut self) {
        if let Some(path) = self.past.pop() {
            self.future.push(std::mem::replace(&mut self.path, path));
            self.arrive();
        }
    }

    pub fn forward(&mut self) {
        if let Some(path) = self.future.pop() {
            self.past.push(std::mem::replace(&mut self.path, path));
            self.arrive();
        }
    }

    pub fn up(&mut self) {
        if self.search().is_some() {
            return self.go(self.here().to_owned());
        }
        if let Some((parent, from)) = place::above(self.here()) {
            self.go(parent);
            // One sees where one was.
            self.selected = vec![from];
        }
    }

    /// Show where a file is.
    pub fn reveal(&mut self, path: PathBuf) {
        if let Some((folder, path)) = place::above(&path) {
            if folder != self.shown_path() {
                self.go(folder);
            } else {
                self.start();
            }
            self.selected = vec![path];
        }
    }

    pub fn focus(&mut self, seat: &str, page: &mut Page) {
        self.active = self.active.min(self.panes.len().saturating_sub(1));
        let id = self.pane_id(&self.panes[self.active]);
        page.focus(&id, seat);
    }

    /// An event for one of its objects, which is named without the prefix.
    /// Returns whether it was handled.
    pub fn event(
        &mut self,
        kind: &str,
        part: &str,
        props: &[Prop],
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        let before = self.options();
        if let Some(seat) = get(props, "seat") {
            self.last = Some((seat.to_owned(), Instant::now()));
        }
        let handled = self.any_event(kind, part, props, folders, page, told);
        self.finish(&before, page, told);
        handled
    }

    /// See what else has to change after something did.
    pub fn finish(&mut self, before: &[Prop], page: &mut Page, told: &mut Vec<Told>) {
        self.update_panel(page, told);
        self.tell_desk(told);
        if self.options() != before {
            told.push(Told::Options);
        }
    }

    fn any_event(
        &mut self,
        kind: &str,
        part: &str,
        props: &[Prop],
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let mut parts = part.split('-');
        let first = parts.next().unwrap_or_default();
        if (kind, first) == ("activate-action", "actions") {
            let name = get(props, "name").unwrap_or_default();
            return self.standard(name, &seat, folders, page, told);
        }
        if let Some(handled) = self.edit_event(kind, part, props, &seat, folders, page, told) {
            return handled;
        }
        let number = |text: &str| text.get(1..)?.parse::<u64>().ok();
        let pane = first
            .starts_with('p')
            .then(|| number(first))
            .flatten()
            .and_then(|n| self.panes.iter().position(|p| p.number == n));
        if let Some(pane) = pane {
            if matches!(kind, "focus" | "blur") {
                let number = self.panes[pane].number;
                self.seats.retain(|(s, ..)| *s != seat);
                if kind == "focus" {
                    self.seats.push((seat.clone(), has(props, "over"), number));
                }
            }
            if self.is_desk() {
                let tile = parts.next().and_then(number);
                return self.desk_event(kind, tile, props, &seat, folders, page, told);
            }
            if let Some(row) = parts.next() {
                // The sign that opens a folder in a tree
                let row = number(row).filter(|_| parts.next() == Some("t"));
                let is_first = matches!(get(props, "button"), None | Some("0"));
                return kind == "pointerdown"
                    && is_first
                    && row.is_some_and(|r| self.press_sign(pane, r as usize, folders, page, told));
            }
            return self.list_event(kind, pane, props, &seat, folders, page, told);
        }
        if kind == "keydown" && first == "root" {
            let for_field = self.for_field.take();
            if for_field.is_some() && for_field.as_deref() == get(props, "key") {
                return false;
            }
            return self.key(props, &seat, folders, page, told);
        }
        match (kind, part) {
            ("resize", "root") => {
                self.resized(props, page);
                return true;
            }
            (_, "main") if kind.starts_with("pointer") => {
                return self.finger(kind, props, &seat, folders, page, told);
            }
            ("back", "nav") => {
                self.show_places(true, page);
                return true;
            }
            ("configure", "peek") => {
                if let Some(peek) = &mut self.peek {
                    peek.configure(&format!("{}-peek", self.prefix), props, page);
                }
                return true;
            }
            // The keyboard stays here.
            ("activate", "peek") => {
                self.focus(&seat, page);
                return true;
            }
            (_, "say" | "say-body") => return self.login_event(kind, props, &seat, page, told),
            ("close", "peek") => {
                self.close_peek(page);
                return true;
            }
            ("keydown", "find") => return self.search_key(props, &seat, folders, page, told),
            ("input", "query") => {
                let text = get(props, "value").unwrap_or_default();
                told.extend(self.search_for(text, folders, page));
                return true;
            }
            ("change", "query") => {
                if has(props, "entered") {
                    self.enter_results(&seat, folders, page, told);
                }
                return true;
            }
            _ => {}
        }
        if kind == "pointerdown"
            && wants_tab(props)
            && let Some(path) = self.place_at(first)
            && self.settings.has_tabs
        {
            told.push(Told::Tab(path));
            return true;
        }
        // Keys and presses choose one of the places.
        if (kind, part) == ("select", "list") {
            let at = get(props, "selected").and_then(|s| s.parse::<usize>().ok());
            let path = at.and_then(|at| Some(self.places.get(at)?.path.clone()));
            let Some(path) = path else {
                return false;
            };
            told.extend(self.change(&seat, folders, page, |v| v.navigate(path)));
            self.show_places(false, page);
            return true;
        }
        if first.starts_with("place") {
            return false;
        }
        // Those in the bar are controls.
        let is_pressed = kind == "pointerdown" && matches!(get(props, "button"), None | Some("0"));
        if !is_pressed && kind != "press" {
            return false;
        }
        let changes = match (first, parts.next()) {
            ("act", Some("share")) => {
                self.choose_item("share", &seat, folders, page, told);
                return true;
            }
            ("act", Some(name)) => {
                let Some((key, mods)) = crate::edit::keys_of(name) else {
                    return false;
                };
                let mut all = vec![val("key", key)];
                all.extend(mods.iter().map(|m| flag(m)));
                self.key(&all, &seat, folders, page, told);
                return true;
            }
            ("side", _) => {
                self.toggle_places(page);
                return true;
            }
            ("branch", _) => {
                let here = self.here().to_owned();
                told.push(Told::Act(Act::Versions(here), seat));
                return true;
            }
            ("back", _) => self.change(&seat, folders, page, Self::back),
            ("forward", _) => self.change(&seat, folders, page, Self::forward),
            ("up", _) => self.change(&seat, folders, page, Self::up),
            ("look", _) if self.search().is_some() => {
                self.change(&seat, folders, page, Self::toggle_search)
            }
            ("look", _) => self.start_search(&seat, folders, page),
            ("mode", Some(name)) => {
                self.change(&seat, folders, page, |v| v.set_mode(Mode::parse(name)))
            }
            (first, _) => match self.place_at(first) {
                Some(path) => self.change(&seat, folders, page, |v| v.navigate(path)),
                None => return false,
            },
        };
        told.extend(changes);
        true
    }

    /// The folder that something at the side or in the bar leads to
    fn place_at(&self, part: &str) -> Option<PathBuf> {
        let index = |start| part.strip_prefix(start)?.parse::<usize>().ok();
        let place = index("place").and_then(|i| Some(self.places.get(i)?.path.clone()));
        place.or_else(|| place::trail(self.here()).into_iter().nth(index("trail")?))
    }

    #[expect(clippy::too_many_arguments, reason = "all are needed for some event")]
    fn list_event(
        &mut self,
        kind: &str,
        pane: usize,
        props: &[Prop],
        seat: &str,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        let number = |name| get(props, name)?.parse::<usize>().ok();
        match kind {
            "range" => {
                let (Some(first), Some(last)) = (number("first"), number("last")) else {
                    return false;
                };
                let mut taken = self.panes.remove(pane);
                taken.range = (first, last.max(first));
                self.fill(&mut taken, page, false);
                self.panes.insert(pane, taken);
            }
            "select" => {
                let text = get(props, "selected").unwrap_or_default();
                self.active = pane;
                told.extend(self.finish_renaming(true, page));
                if self.adds_tapped(pane, &ranges(text)) {
                    self.show_chosen(pane, page);
                    told.push(Told::Selected);
                    return true;
                }
                self.select(pane, ranges(text), folders, page, told);
            }
            "open" => {
                let index = number("index").unwrap_or(usize::MAX);
                let Some(row) = self.panes[pane].rows.get(index) else {
                    return false;
                };
                let entry = row.entry.clone();
                if row.stack.is_some() {
                    // In columns, its files are next to it already.
                    if self.mode != Mode::Columns {
                        self.toggle(pane, index, None, folders, page);
                    }
                    return true;
                }
                let to = self.leads_to(&entry);
                match to.filter(|_| !self.settings.is_desktop) {
                    Some(path) if self.settings.has_tabs && has_command(props) => {
                        told.push(Told::Tab(path));
                    }
                    Some(path) => {
                        told.extend(self.change(seat, folders, page, |v| v.navigate(path)));
                    }
                    None => told.push(Told::Open(entry.path.clone())),
                }
            }
            "dragstart" => told.push(Told::Act(Act::Drag, seat.to_owned())),
            "sort" => {
                let sort = Sort::parse(get(props, "column").unwrap_or_default());
                self.set_sort((sort, has(props, "descending")), folders, page);
            }
            "columns" => {
                get(props, "widths")
                    .unwrap_or_default()
                    .clone_into(&mut self.widths);
            }
            _ => return false,
        }
        true
    }

    /// On a phone, nobody holds a key to choose several files, so each tap takes one or gives it back, if someone
    /// may choose several. Folders open.
    fn adds_tapped(&mut self, pane: usize, rows: &[(usize, usize)]) -> bool {
        let &[(first, last)] = rows else {
            return false;
        };
        if !self.is_phone()
            || !self.settings.adds_taps
            || first != last
            || self.mode == Mode::Columns
        {
            return false;
        }
        let row = self.panes[pane].rows.get(first);
        let Some(row) = row.filter(|r| r.stack.is_none() && self.leads_to(&r.entry).is_none())
        else {
            return false;
        };
        let path = row.entry.path.clone();
        match self.selected.iter().position(|p| *p == path) {
            Some(at) => drop(self.selected.remove(at)),
            None => self.selected.push(path),
        }
        true
    }

    pub(crate) fn select(
        &mut self,
        pane: usize,
        rows: Vec<(usize, usize)>,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) {
        let all = &self.panes[pane].rows;
        let alone = match rows[..] {
            [(first, last)] if first == last && self.mode != Mode::Grid => all.get(first),
            _ => None,
        };
        // Such a row stands for all files in it, whether it is open or not.
        let at_stack: Option<(PathBuf, Vec<PathBuf>)> = alone.and_then(|row| {
            let files = row.stack.as_ref()?.files.iter();
            Some((
                row.entry.path.clone(),
                files.map(|f| f.path.clone()).collect(),
            ))
        });
        let rows = rows.into_iter().flat_map(|(first, last)| {
            let end = last.saturating_add(1).min(all.len());
            all.get(first..end).unwrap_or_default()
        });
        let files = rows.flat_map(Row::files);
        let mut selected: Vec<PathBuf> = files.map(|f| f.path.clone()).collect();
        selected.dedup();
        if let Some((_, files)) = &at_stack {
            selected.clone_from(files);
        }
        self.at_stack = at_stack;
        if selected == self.selected && self.mode != Mode::Columns {
            return;
        }
        self.selected = selected;
        told.push(Told::Selected);
        if self.peek.is_some() {
            self.show_peek(true, folders, page);
        }
        if self.mode != Mode::Columns {
            return;
        }
        // What was open before goes, and what is open now comes next to it.
        let before = self.shown_path().to_owned();
        for old in self.panes.split_off(pane + 1) {
            page.remove("view", &format!("{}-p{}-pane", self.prefix, old.number));
        }
        let folder = self.single().and_then(|e| self.leads_to(e));
        let stack = self.at_stack.as_ref().map(|(stack, _)| stack.clone());
        let folder = match &stack {
            Some(_) => Some(self.panes[pane].folder.clone()),
            None => folder,
        };
        let mut new = folder.map(|p| self.new_pane(p));
        if let Some(pane) = &mut new {
            pane.stack = stack;
            self.load(pane, folders);
        }
        page.remove("view", &format!("{}-look", self.prefix));
        page.patch_with("view", &format!("{}-row", self.body_id()), |page| {
            if let Some(pane) = &mut new {
                self.draw_pane(pane, "", page);
            }
            self.draw_look(page);
        });
        self.panes.extend(new);
        page.message("scroll-to", &self.body_id(), &[val("x", "100000")]);
        if before != self.shown_path() {
            told.push(Told::Moved);
            self.redraw_bar(page);
        }
    }

    /// Someone presses the sign next to a folder in a tree, or a stack.
    fn press_sign(
        &mut self,
        pane: usize,
        row: usize,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        let stack = self.panes[pane].rows.get(row).and_then(|r| r.stack.clone());
        if !self.toggle(pane, row, None, folders, page) {
            return false;
        }
        // What was selected in it can't be seen any more, so one sees at the stack that something is.
        let was_in = |s: &Rc<Stack>| {
            let selected: HashSet<&PathBuf> = self.selected.iter().collect();
            s.is_open && s.files.iter().any(|f| selected.contains(&f.path))
        };
        if self.in_hand().is_none() && stack.as_ref().is_some_and(was_in) {
            self.choose(pane, row, folders, page, told);
        }
        true
    }

    /// Open or close a folder in a tree, or a stack. Returns whether there was something to do.
    pub(crate) fn toggle(
        &mut self,
        pane: usize,
        row: usize,
        open: Option<bool>,
        folders: &mut Folders,
        page: &mut Page,
    ) -> bool {
        let Some(row) = self.panes[pane].rows.get(row).cloned() else {
            return false;
        };
        let to = match (&row.stack, self.mode) {
            (Some(_), _) => Some(row.entry.path.clone()),
            (None, Mode::Tree) => self.leads_to(&row.entry),
            _ => None,
        };
        let Some(to) = to else {
            return false;
        };
        let is_open = self.panes[pane].open.contains(&to);
        if open == Some(is_open) {
            return false;
        }
        // Archives can be open in a stack.
        let files = row.stack.iter().flat_map(|s| &s.files);
        let mut closed: Vec<PathBuf> = files.filter_map(|f| self.leads_to(f)).collect();
        closed.push(to.clone());
        let set = &mut self.panes[pane].open;
        match is_open {
            // Those in it, too. Otherwise nobody would see that they are still watched.
            true => set.retain(|p| !closed.iter().any(|c| place::is_inside(p, c))),
            false => drop(set.insert(to)),
        }
        self.reload(pane, folders, page);
        if is_open {
            self.forget_unseen();
        }
        true
    }

    /// What nobody can see any more isn't selected, so that nobody deletes it without knowing. Returns whether
    /// that changed something.
    pub(crate) fn forget_unseen(&mut self) -> bool {
        let rows = || self.panes.iter().flat_map(|p| &p.rows);
        let files = rows().flat_map(|r| std::iter::once(&r.entry).chain(r.files()));
        // In stacks that are open, they are there by themselves, once those are read.
        let stacks = rows().flat_map(|r| &r.stack).flat_map(|s| &s.files);
        let seen: HashSet<&Path> = files.chain(stacks).map(|f| f.path.as_path()).collect();
        let shows_hidden = self.show_hidden;
        let is_lost = |p: &PathBuf| {
            let is_hidden = !shows_hidden && place::name_of(p).starts_with('.');
            // Others may be in a folder that isn't read yet.
            let is_below = p.ancestors().skip(1).any(|a| seen.contains(a));
            !seen.contains(p.as_path()) && (is_hidden || is_below)
        };
        let left: Vec<PathBuf> = (self.selected.iter().filter(|p| !is_lost(p)))
            .cloned()
            .collect();
        let is_other = left.len() != self.selected.len();
        self.selected = left;
        is_other
    }

    pub fn key(
        &mut self,
        props: &[Prop],
        seat: &str,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        let key = get(props, "key").unwrap_or_default();
        if self.settings.is_editable
            && let Some(handled) = self.edit_key(key, props, seat, page, told)
        {
            return handled;
        }
        let ctrl = has(props, "mod-ctrl") || has(props, "mod-meta");
        let alt = has(props, "mod-alt");
        // There is only one folder to be in.
        let goes = match key {
            "[" | "]" | "1" | "2" | "3" | "4" => ctrl,
            "ArrowUp" => alt || ctrl,
            "ArrowLeft" | "ArrowRight" => alt,
            _ => key == "Backspace",
        };
        if self.settings.is_desktop && goes {
            return false;
        }
        let changes = match key {
            "Enter" if ctrl && self.settings.has_tabs => {
                self.choose_item("tab", seat, folders, page, told);
                return true;
            }
            "[" if ctrl => self.change(seat, folders, page, Self::back),
            "]" if ctrl => self.change(seat, folders, page, Self::forward),
            // As on a Mac
            "ArrowDown" if ctrl => {
                self.choose_item("open", seat, folders, page, told);
                return true;
            }
            "ArrowUp" if alt || ctrl => self.change(seat, folders, page, Self::up),
            "Backspace" => self.change(seat, folders, page, Self::up),
            "ArrowLeft" if alt => self.change(seat, folders, page, Self::back),
            "ArrowRight" if alt => self.change(seat, folders, page, Self::forward),
            "ArrowLeft" | "ArrowRight" if !ctrl => {
                return self.sideways(key == "ArrowRight", seat, folders, page, told);
            }
            "f" if ctrl && self.settings.is_browser => self.start_search(seat, folders, page),
            "h" if ctrl => {
                self.choose_item("hidden", seat, folders, page, told);
                return true;
            }
            "i" if ctrl && self.settings.is_editable && !self.settings.is_desktop => {
                self.toggle_panel(page, told);
                return true;
            }
            "+" | "=" | "-" | "0" if ctrl && self.mode == Mode::Grid => {
                let by = match key {
                    "0" => 0,
                    "-" => -1,
                    _ => 1,
                };
                self.change(seat, folders, page, |v| v.resize(by))
            }
            "1" | "2" | "3" | "4" if ctrl => {
                let mode = MODES[key.parse::<usize>().unwrap_or(1) - 1].0;
                self.change(seat, folders, page, |v| v.set_mode(mode))
            }
            "Escape" if self.peek.is_some() => {
                self.close_peek(page);
                return true;
            }
            "Escape" if self.search().is_some() => self.change(seat, folders, page, Self::up),
            " " if self.is_typing() => return self.type_letter(" ", folders, page, told),
            " " if self.peek.is_some() || self.single().is_some() => {
                self.show_peek(self.peek.is_none(), folders, page);
                return true;
            }
            _ if ctrl || alt => return false,
            _ => {
                let text = get(props, "text").unwrap_or(key);
                let is_letter = text.chars().count() == 1 && !text.contains(char::is_control);
                return is_letter && self.type_letter(text, folders, page, told);
            }
        };
        told.extend(changes);
        true
    }

    fn is_typing(&self) -> bool {
        self.typed.1.is_some_and(|t| t.elapsed() < TYPING)
    }

    /// Go to what begins with the letters that were typed.
    fn type_letter(
        &mut self,
        letter: &str,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        if !self.is_typing() {
            self.typed.0.clear();
        }
        self.typed.0 += &letter.to_lowercase();
        self.typed.1 = Some(Instant::now());
        let typed = self.typed.0.clone();
        let active = self.active.min(self.panes.len() - 1);
        let rows = &self.panes[active].rows;
        let found = rows
            .iter()
            .position(|r| r.entry.name.to_lowercase().starts_with(&typed));
        if let Some(row) = found {
            self.choose(active, row, folders, page, told);
        }
        true
    }

    /// Select a single row, and tell the list about it.
    fn choose(
        &mut self,
        pane: usize,
        row: usize,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) {
        let id = self.pane_id(&self.panes[pane]);
        self.active = pane;
        self.select(pane, vec![(row, row)], folders, page, told);
        if self.is_desk() {
            return self.go_to(row, page);
        }
        page.message("select", &id, &[val("selected", row.to_string())]);
    }

    /// Left and right go to other columns, and open and close folders in trees, and stacks.
    fn sideways(
        &mut self,
        is_right: bool,
        seat: &str,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        let active = self.active.min(self.panes.len() - 1);
        match (self.mode, is_right) {
            (Mode::Columns, true) if active + 1 < self.panes.len() => {
                let next = active + 1;
                if !self.panes[next].rows.is_empty() {
                    self.choose(next, 0, folders, page, told);
                }
                self.active = next;
                self.focus(seat, page);
            }
            (Mode::Columns, false) if active > 0 => {
                let from = &self.panes[active];
                let rows = &self.panes[active - 1].rows;
                let leads = |r: &Row| match &from.stack {
                    Some(stack) => r.entry.path == *stack,
                    None => self.leads_to(&r.entry).as_ref() == Some(&from.folder),
                };
                if let Some(row) = rows.iter().position(leads) {
                    self.choose(active - 1, row, folders, page, told);
                }
                self.active = active - 1;
                self.focus(seat, page);
            }
            (Mode::Tree | Mode::List, _) if self.mode == Mode::Tree || self.panes[0].has_stacks => {
                let rows = &self.panes[0].rows;
                let last = self.selected.last();
                let in_hand = self.in_hand();
                let is_it = |r: &Row| match in_hand {
                    Some(stack) => r.entry.path == stack,
                    None => last.is_some() && r.files().last().map(|f| &f.path) == last,
                };
                let Some(at) = rows.iter().position(is_it) else {
                    return false;
                };
                if self.toggle(0, at, Some(is_right), folders, page) {
                    return true;
                }
                let rows = &self.panes[0].rows;
                let depth = rows[at].depth;
                let to = match is_right {
                    true => Some(at + 1).filter(|i| rows.get(*i).is_some_and(|r| r.depth > depth)),
                    false => rows[..at].iter().rposition(|r| r.depth < depth),
                };
                if let Some(to) = to {
                    self.choose(0, to, folders, page, told);
                }
            }
            _ => return false,
        }
        true
    }
}

/// Files that have something in common: the place among others and the name of that
type Group = ((u32, String), Vec<Rc<Entry>>);

/// The space before something in a tree, and the sign that opens or closes it, if it can be
fn draw_sign(id: &str, depth: usize, is_open: Option<bool>, page: &mut Page) {
    let space = [
        val("width", (depth * 16).to_string()),
        val("class", "shrink-0"),
    ];
    page.put("view", &format!("{id}-d"), &space);
    page.row_button(&format!("{id}-t"), is_open);
}

/// How files are on top of each other in a stack. The last one is at the top.
pub(crate) const IN_STACK: [&str; 3] = [
    "absolute left-0 top-0 translate-x-2 -translate-y-1 rotate-6 scale-90",
    "absolute left-0 top-0 -translate-x-2 -rotate-6 scale-95",
    "absolute left-0 top-0 translate-y-1",
];

/// What is in the place of its files while it is open: a quiet tile, about as large as icons are, with a
/// sign that a click closes it. One can see it on any wallpaper.
pub(crate) fn draw_open(id: &str, size: u32, page: &mut Page) {
    let space = size / 8;
    let corners = size / 6;
    let class = format!(
        "absolute left-[{space}px] top-[{space}px] right-[{space}px] bottom-[{space}px] \
         rounded-[{corners}px] bg-raised/80 border border-line items-center justify-center"
    );
    let props = [
        val("class", class),
        val("enter", "scale-75 opacity-0"),
        val("transition", "scale 150ms ease-out, opacity 150ms ease-out"),
    ];
    page.put_with("view", id, &props, |page| {
        let sign = "sf:chevron.down fd:pan-down";
        page.named(&format!("{id}s"), sign, size * 3 / 8, "opacity-60");
    });
}

/// What lists show besides names, unless someone wants something else
const SHOWN: [Sort; 3] = [Sort::Size, Sort::Modified, Sort::Kind];

fn ranges(text: &str) -> Vec<(usize, usize)> {
    let parse = |part: &str| {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        Some((first.parse().ok()?, last.parse().ok()?))
    };
    text.split(' ').filter_map(parse).collect()
}

/// The paths of files, in the way that events have them.
pub fn join_paths(paths: &[PathBuf]) -> String {
    let paths = paths.iter().map(|p| p.to_string_lossy());
    paths.collect::<Vec<_>>().join("\n")
}
