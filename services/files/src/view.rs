//! `file-view` and `file-browser`: folders as lists, icons, trees or columns.
//!
//! The lists themselves are `list-view` and `grid-view` objects of the controls daemon.

mod drawing;
mod keys;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf, is_separator};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::ranges;
use byo_kit::tr;

use crate::banner::Banner;
use crate::desk::Desk;
use crate::flight::Flights;
use crate::folder::{
    Content, Entry, Folders, Place, Sort, compare, home, matches, search_of, search_path,
};
use crate::groups::{self, Grouping};
use crate::narrow::Space;
use crate::ops::Job;
use crate::origin::Then;
use crate::page::{Files as _, Page};
use crate::panel::{Hover, Panel};
use crate::peek::Peek;
use crate::place::{self};
use crate::sources::Question;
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
        // Translators: The folder with all files of a person
        path if path == home() => Some(tr!("Home")),
        path if Some(path) == crate::ops::trash_files().as_deref() => Some(tr!("Trash")),
        path if path.parent().is_none() && crate::system::root().is_some() => Some(tr!("Computer")),
        _ => None,
    }
}

thread_local! {
    /// What sources call their places, such as the name of a computer whose place has an ID in it
    static NAMES: RefCell<HashMap<PathBuf, String>> = RefCell::default();
}

pub fn set_names(names: HashMap<PathBuf, String>) {
    NAMES.set(names);
}

/// What to call a folder
pub fn name_of(path: &Path) -> String {
    let special = special_name(path).map(str::to_owned);
    special
        .or_else(|| NAMES.with_borrow(|names| names.get(path).cloned()))
        .unwrap_or_else(|| place::name_of(path))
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
        Some(rest) if rest.is_empty() || rest.starts_with(is_separator) => {
            home().join(rest.trim_start_matches(is_separator))
        }
        // On Windows, that would be the drive of whatever folder this program is in.
        _ if path == "/" => byo_kit::folders::root(),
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
    /// Another app does something with the device that this place is on.
    Use(&'static crate::devices::Use, PathBuf),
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
    /// Send them to the device with this ID.
    Send(String, Vec<PathBuf>),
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
                (Some((text, _)), _) if text.trim().is_empty() => tr!("Type to search"),
                (Some(_), _) => tr!("No results"),
                (_, true) => tr!("No matching items"),
                (_, false) => tr!("This folder is empty"),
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

    // -- Version control --------------------------------------------------------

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

    /// Show another place instead of one that only stood for it. Nobody wants to go back to that.
    pub fn replace(&mut self, old: &Path, new: &Path) {
        if self.path == old && self.settings.allows(new) {
            self.path = new.to_owned();
            self.arrive();
        }
    }

    /// The folder that a pane shows. `part` is the name of something in it.
    pub fn folder_with(&self, part: &str) -> Option<&Path> {
        let number: u64 = part.strip_prefix('p')?.split('-').next()?.parse().ok()?;
        let pane = self.panes.iter().find(|p| p.number == number)?;
        Some(&pane.folder)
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
            let place = at.and_then(|at| self.places.get(at));
            let path = place.filter(|p| p.opens()).map(|p| p.path.clone());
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
        let place = index("place").and_then(|i| self.places.get(i));
        let place = place.filter(|p| p.opens()).map(|p| p.path.clone());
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
                if self.adds_tapped(pane, &ranges::pairs(text).collect::<Vec<_>>()) {
                    self.show_chosen(pane, page);
                    told.push(Told::Selected);
                    return true;
                }
                self.select(pane, ranges::pairs(text).collect(), folders, page, told);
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
            let is_hidden = !shows_hidden && crate::folder::is_hidden(p);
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

/// The paths of files, in the way that events have them.
pub fn join_paths(paths: &[PathBuf]) -> String {
    let paths = paths.iter().map(|p| place::text(p));
    paths.collect::<Vec<_>>().join("\n")
}
