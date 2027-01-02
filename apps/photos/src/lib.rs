//! Photos: the pictures and videos in folders that someone has chosen, by time, by place and in albums.
//!
//! The files stay where they are, and are never changed. What people do with them is in `library.rs`, and what is in the folders is
//! found by `scan.rs`. `byo-preview` makes all pictures that one sees, except while someone changes one (`edit.rs`). See `PHOTOS.md`.

mod crop;
mod decode;
mod draw;
mod edit;
mod exif;
mod finger;
mod import;
mod library;
mod look;
mod movie;
mod painter;
mod render;
mod scan;
mod settings;
mod show;
mod words;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::device;
use byo_kit::drags::Drags;
use byo_kit::folders;
use byo_kit::native::{self, Native};
use byo_kit::objects::local;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::ranges;
use byo_kit::routes;
use byo_kit::settings::{Heard, OWN, Settings};
use byo_kit::task::Task;
use byo_kit::{tr, tr_later, tr_now, trn};
use byo_kit::{trash, trc};
use jiff::civil::Date;

use draw::{Menu, Nothing, SIZES, Side};
use edit::Editor;
use import::Folders;
use library::{File, Group, LEVELS, Level, Library, Step};
use scan::{Photo, Scan, name_of};
use show::Show;

const APP: &str = "org.byo.Photos";

/// What dragged files are
const URIS: &str = "text/uri-list";

/// How long nobody looks for new pictures if the window becomes active again and again
const FRESH: Duration = Duration::from_secs(30);

/// Copying that takes longer has a task.
const SOON: Duration = Duration::from_secs(1);

/// How far back one can undo
const STEPS: usize = 100;

/// What is chosen at the side
#[derive(Debug, Clone, PartialEq)]
enum Place {
    All,
    Favorites,
    Videos,
    Edited,
    Places,
    /// By its ID
    Album(String),
    /// A card, or another folder to import from
    Card(PathBuf),
}

/// What someone has opened there
#[derive(Debug, Clone, PartialEq)]
enum Period {
    Time(Level, Date),
    /// Where this one was taken. The rest of the place can change.
    Spot(File),
}

/// What is in the grid
#[derive(Debug, Clone, PartialEq)]
enum Entries {
    /// By their places in [`App::photos`]
    Photos(Vec<usize>),
    Groups(Vec<Group>),
}

/// The picture that fills the window
struct One {
    file: File,
    /// Its place in the grid
    at: usize,
    details: exif::Facts,
    size: Option<(u32, u32)>,
}

struct Card {
    path: PathBuf,
    photos: Vec<Photo>,
    is_read: bool,
    /// Someone has chosen it, so it stays although it isn't a card.
    is_chosen: bool,
}

/// What a dialog for files is for
#[derive(Clone, Copy, PartialEq)]
enum Asked {
    Folder,
    Source,
    /// Pictures of the phone to import
    Pictures,
    Export,
}

struct Importing {
    stop: Arc<AtomicBool>,
    task: Task,
}

/// What the threads say
enum Input {
    Commands(Vec<Command>),
    Gone,
    Scan(u64, scan::News),
    Card(PathBuf, scan::News),
    Cards(Vec<PathBuf>),
    Import(import::News),
    Editor(u64, painter::News),
    Made(render::Made),
    Details(File, exif::Facts),
    Exported(Option<String>),
}

struct App {
    out: SharedOut,
    client: String,
    sender: Sender<Input>,
    is_open: bool,
    is_full: bool,
    is_phone: bool,
    width: f64,
    height: f64,
    /// A finger on the picture that fills the window
    swipe: Option<finger::Swipe>,
    /// There is nothing but that picture.
    is_bare: bool,
    /// How large the pictures are that were shown on a phone
    measured: HashMap<File, (u32, u32)>,
    library: Library,
    settings: Settings,
    folder_rows: Parts,
    /// What the platform around us has
    native: Native,
    index: Option<PathBuf>,
    /// What there was before the folders are read
    before: Option<Vec<Photo>>,
    scans: u64,
    stop: Arc<AtomicBool>,
    is_scanning: bool,
    scanned: Option<Instant>,
    /// When to begin, if the settings haven't said by then which folders there are
    first: Option<Instant>,
    folders: Vec<PathBuf>,
    /// How many of how many new files were read
    reading: Option<(usize, usize)>,
    missing: Vec<PathBuf>,
    cards: Vec<Card>,
    /// Those of the card that is shown that the library doesn't have, by their places in [`Self::photos`]
    new_on_card: HashSet<usize>,
    importing: Option<Importing>,
    exporting: usize,
    sides: Vec<Side>,
    place: Place,
    level: Level,
    period: Option<Period>,
    /// The name of that, and what is in it
    period_name: String,
    detail: String,
    entries: Entries,
    /// Another grid is made for something else.
    round: u64,
    range: (usize, usize),
    selected: BTreeSet<usize>,
    /// The files of these, as others can take their places
    held: Vec<File>,
    /// The grid doesn't know about these yet.
    is_reselected: bool,
    /// Which one of [`SIZES`]
    size: usize,
    one: Option<One>,
    has_info: bool,
    editor: Option<Editor>,
    /// The window is closed after someone has said what to do with the changes.
    is_closing: bool,
    show: Option<Show>,
    jobs: Sender<render::Job>,
    /// What was given to that, so that nothing is tried again and again
    tried: HashSet<(File, u32)>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    renaming: Option<String>,
    /// The place that gets a name: where it is, and which names it has
    naming: Option<Group>,
    asked: Option<Asked>,
    /// What is exported once there is a folder
    exports: Vec<(PathBuf, PathBuf)>,
    is_choosing: bool,
    drags: Drags<Vec<PathBuf>>,
    over: Option<usize>,
    action: Option<&'static str>,
    captures: bool,
    opener: Option<String>,
    next: u64,
    drawn: draw::Drawn,
}

/// A moving picture would stand still after that.
fn can_be_edited(photo: &Photo) -> bool {
    !photo.is_video && !photo.name().to_lowercase().ends_with(".gif")
}

fn default_folder() -> PathBuf {
    let special = folders::special();
    let pictures = special.into_iter().find(|(_, role)| *role == "pictures");
    pictures.map_or_else(|| folders::home().join("Pictures"), |(path, _)| path)
}

impl App {
    fn new(
        out: SharedOut,
        client: String,
        sender: Sender<Input>,
        library: Library,
        index: Option<PathBuf>,
    ) -> Self {
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Photos"),
            &settings::CARDS,
        )
        .with_own(draw::FOLDERS_HEIGHT);
        settings.start(&out);
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe_many(&["opener", "appearance", native::TYPE])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let tell = sender.clone();
        let jobs = render::start(move |made| drop(tell.send(Input::Made(made))));
        Self {
            out,
            client,
            sender,
            is_open: false,
            is_full: false,
            is_phone: false,
            width: 0.0,
            height: 0.0,
            swipe: None,
            is_bare: false,
            measured: HashMap::new(),
            library,
            settings,
            folder_rows: Parts::default(),
            native: Native::default(),
            index,
            before: None,
            scans: 0,
            stop: Arc::default(),
            is_scanning: true,
            scanned: None,
            first: Some(Instant::now() + SOON),
            folders: Vec::new(),
            reading: None,
            missing: Vec::new(),
            cards: Vec::new(),
            new_on_card: HashSet::new(),
            importing: None,
            exporting: 0,
            sides: Vec::new(),
            place: Place::All,
            level: Level::All,
            period: None,
            period_name: String::new(),
            detail: String::new(),
            entries: Entries::Photos(Vec::new()),
            round: 1,
            range: (0, 0),
            selected: BTreeSet::new(),
            held: Vec::new(),
            is_reselected: false,
            size: draw::USUAL,
            one: None,
            has_info: false,
            editor: None,
            is_closing: false,
            show: None,
            jobs,
            tried: HashSet::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            renaming: None,
            naming: None,
            asked: None,
            exports: Vec::new(),
            is_choosing: false,
            drags: Drags::default(),
            over: None,
            action: None,
            captures: false,
            opener: None,
            next: 0,
            drawn: draw::Drawn::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn open(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.rebuild();
        self.draw();
    }

    fn close(&mut self) {
        if self.editor.as_ref().is_some_and(Editor::is_changed) {
            self.is_closing = true;
            return self.ask_to_discard();
        }
        self.leave_editor();
        self.settings.close(&self.out);
        self.folder_rows.clear();
        self.is_open = false;
        (self.show, self.one, self.asked) = (None, None, None);
        self.turn();
        self.drawn = draw::Drawn::default();
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
    }

    /// Copying goes on without a window.
    fn is_over(&self) -> bool {
        !self.is_open && self.importing.is_none() && self.exporting == 0
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        let mut page = Page::new(());
        // It is only away while someone looks at the rest.
        let mut drawn = std::mem::take(&mut self.drawn);
        drawn.update(self, &mut page);
        self.drawn = drawn;
        if std::mem::take(&mut self.is_reselected) && self.drawn.has_grid(self.round) {
            let selected = [val("selected", ranges::show(&self.selected))];
            page.message("select", &draw::grid_id(self.round), &selected);
        }
        page.send(&self.out);
    }

    fn tell(&self, summary: &str, body: &str) {
        let note = [
            val("app", tr!("Photos")),
            val("app-id", APP),
            val("summary", summary),
            val("body", body),
            flag("transient"),
        ];
        self.page(|page| page.put("notification", "trouble", &note));
    }

    // -- What there is ----------------------------------------------------------

    /// Those that `entries` is about: the library, or a card
    fn photos(&self) -> &[Photo] {
        match &self.place {
            Place::Card(path) => {
                let card = self.cards.iter().find(|c| c.path == *path);
                card.map_or(&[], |c| &c.photos)
            }
            _ => &self.library.photos,
        }
    }

    fn is_card(&self) -> bool {
        matches!(self.place, Place::Card(_))
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    fn is_tight(&self) -> bool {
        self.width > 0.0 && self.width < draw::TIGHT
    }

    fn set_phone(&mut self, is_phone: bool) {
        if std::mem::replace(&mut self.is_phone, is_phone) != is_phone {
            (self.swipe, self.is_bare) = (None, false);
            self.draw();
        }
    }

    fn count(&self) -> usize {
        match &self.entries {
            Entries::Photos(all) => all.len(),
            Entries::Groups(all) => all.len(),
        }
    }

    /// The photo at a place in the grid
    fn photo_at(&self, i: usize) -> Option<&Photo> {
        match &self.entries {
            Entries::Photos(all) => self.photos().get(*all.get(i)?),
            Entries::Groups(_) => None,
        }
    }

    fn one_photo(&self) -> Option<&Photo> {
        let one = self.one.as_ref()?;
        self.photo_at(one.at).filter(|p| p.path == one.file)
    }

    fn is_new(&self, i: usize) -> bool {
        match &self.entries {
            Entries::Photos(all) => all.get(i).is_some_and(|at| self.new_on_card.contains(at)),
            Entries::Groups(_) => false,
        }
    }

    /// Where something else starts in the grid: a month, or a day if only one month is shown
    fn starts(&self, i: usize) -> Option<String> {
        let level = match &self.period {
            Some(Period::Time(Level::Days, _)) => return None,
            Some(Period::Time(Level::Months, _)) => Level::Days,
            _ => Level::Months,
        };
        let photo = self.photo_at(i)?;
        let start = level.start(photo);
        let last = i.checked_sub(1).and_then(|i| self.photo_at(i));
        if last.is_some_and(|last| level.start(last) == start) {
            return None;
        }
        Some(match level {
            Level::Days => byo_kit::formats::time(photo.taken, "%-d %B"),
            _ => words::month(photo.taken),
        })
    }

    /// What pictures at the side are about, by their places in [`Self::photos`], in the order that people want
    fn all_of(&self, place: &Place) -> Vec<usize> {
        let photos = self.photos();
        let library = &self.library;
        let files: HashSet<&File> = match place {
            Place::Album(id) => {
                let album = library.album(id);
                album.into_iter().flat_map(|a| &a.files).collect()
            }
            _ => HashSet::new(),
        };
        let is_in = |photo: &Photo| match place {
            Place::All | Place::Card(_) => true,
            Place::Favorites => library.favorites.contains(&photo.path),
            Place::Videos => photo.is_video,
            Place::Edited => library.edits.contains_key(&photo.path),
            Place::Places => photo.spot.is_some(),
            Place::Album(_) => files.contains(&photo.path),
        };
        let mut all: Vec<_> = (0..photos.len()).filter(|i| is_in(&photos[*i])).collect();
        if self.settings.get("order") != "old" {
            all.reverse();
        }
        all
    }

    /// Work out what is in the grid after something has changed. What is selected stays selected.
    fn rebuild(&mut self) {
        self.make_sides();
        self.new_on_card.clear();
        if self.is_card() {
            let new = import::new_ones(self.photos(), &self.library.photos);
            self.new_on_card = new.into_iter().collect();
        }
        let all = self.all_of(&self.place);
        let photos = self.photos();
        let mut name = String::new();
        let mut entries = None;
        match &self.period {
            Some(Period::Time(level, start)) => {
                let is_in = |i: &usize| level.start(&photos[*i]) == *start;
                let all: Vec<_> = all.iter().copied().filter(is_in).collect();
                if let Some(first) = all.first() {
                    name = title_of(*level, &photos[*first]);
                    entries = Some(Entries::Photos(all));
                }
            }
            Some(Period::Spot(file)) => {
                let groups = library::by_place(photos, &all, &self.library.places);
                let has = |g: &Group| g.members.iter().any(|m| photos[*m].path == *file);
                if let Some(group) = groups.into_iter().find(has) {
                    name = self.words_of(&group).0;
                    let mut members = group.members;
                    if self.settings.get("order") != "old" {
                        members.reverse();
                    }
                    entries = Some(Entries::Photos(members));
                }
            }
            None => {}
        }
        let is_gone = self.period.is_some() && entries.is_none();
        let entries = entries.unwrap_or_else(|| match (&self.place, self.level) {
            (Place::Places, _) => {
                Entries::Groups(library::by_place(photos, &all, &self.library.places))
            }
            (Place::All, level) if level != Level::All => {
                Entries::Groups(library::by_time(photos, &all, level))
            }
            _ => Entries::Photos(all),
        });
        self.detail = match &entries {
            Entries::Photos(all) => {
                let videos = all.iter().filter(|i| photos[**i].is_video).count();
                words::items(all.len() - videos, videos)
            }
            Entries::Groups(_) => String::new(),
        };
        self.period_name = name;
        if is_gone {
            // It has another kind of items, so the old grid doesn't fit.
            self.period = None;
            self.one = None;
            self.turn();
        }
        self.entries = entries;
        self.keep_selection();
        self.keep_one();
    }

    /// Have an empty grid for something else.
    fn turn(&mut self) {
        self.round += 1;
        self.range = (0, 0);
        self.selected.clear();
        self.held.clear();
    }

    fn keep_selection(&mut self) {
        let held: HashSet<&File> = self.held.iter().collect();
        let selected: BTreeSet<usize> = match &self.entries {
            Entries::Photos(all) if !held.is_empty() => {
                let photos = self.photos();
                let is_it = |i: &usize| held.contains(&photos[all[*i]].path);
                (0..all.len()).filter(is_it).collect()
            }
            _ => BTreeSet::new(),
        };
        if self.selected != selected {
            self.select(selected);
            self.is_reselected = true;
        }
    }

    fn select(&mut self, selected: BTreeSet<usize>) {
        self.selected = selected;
        let photos = self.selected.iter().filter_map(|i| self.photo_at(*i));
        self.held = photos.map(|p| p.path.clone()).collect();
    }

    /// If the picture that fills the window isn't there any more, the next one is.
    fn keep_one(&mut self) {
        let Some(one) = &self.one else { return };
        if self.one_photo().is_some() {
            return;
        }
        let at = (0..self.count()).find(|i| self.photo_at(*i).is_some_and(|p| p.path == one.file));
        match at {
            Some(at) => {
                if let Some(one) = &mut self.one {
                    one.at = at;
                }
            }
            None => {
                let last = self.count().checked_sub(1);
                match last.map(|last| one.at.min(last)) {
                    Some(at) => self.look_at(at),
                    None => self.one = None,
                }
            }
        }
    }

    fn make_sides(&mut self) {
        let library = &self.library;
        let place = Side::Place;
        let mut sides = vec![place(Place::All), place(Place::Favorites)];
        sides.extend([Place::Videos, Place::Places, Place::Edited].map(place));
        sides.push(Side::Albums);
        let albums = library.albums.iter();
        sides.extend(albums.map(|a| place(Place::Album(a.id.clone()))));
        if !self.cards.is_empty() {
            sides.push(Side::Devices);
            sides.extend(
                self.cards
                    .iter()
                    .map(|c| place(Place::Card(c.path.clone()))),
            );
        }
        self.sides = sides;
        if !self.sides.contains(&Side::Place(self.place.clone())) {
            // The album or card is gone.
            self.place = Place::All;
            self.period = None;
            self.one = None;
            self.turn();
            self.entries = Entries::Photos(Vec::new());
        }
    }

    // -- Words ------------------------------------------------------------------

    fn name_of(&self, place: &Place) -> String {
        match place {
            // Translators: All photos and videos that there are
            Place::All => tr!("Library").to_owned(),
            Place::Favorites => tr!("Favorites").to_owned(),
            Place::Videos => tr!("Videos").to_owned(),
            Place::Edited => trc!("photos", "Edited").to_owned(),
            Place::Places => tr!("Places").to_owned(),
            Place::Album(id) => self
                .library
                .album(id)
                .map_or(String::new(), |a| a.name.clone()),
            Place::Card(path) => name_of(path),
        }
    }

    fn title(&self) -> String {
        match &self.period {
            Some(_) => self.period_name.clone(),
            None => self.name_of(&self.place),
        }
    }

    fn detail(&self) -> String {
        self.detail.clone()
    }

    /// The name of a group, and what is in it
    fn words_of(&self, group: &Group) -> (String, String) {
        let photos = self.photos();
        let videos = group
            .members
            .iter()
            .filter(|m| photos[**m].is_video)
            .count();
        let detail = words::items(group.members.len() - videos, videos);
        let name = match (group.spot, &*group.name) {
            (Some(spot), "") => words::spot(spot),
            (Some(_), name) => name.to_owned(),
            (None, _) => {
                let first = group.members.first();
                first.map_or(String::new(), |m| title_of(self.level, &photos[*m]))
            }
        };
        (name, detail)
    }

    /// What something in a menu is called now
    fn label(&self, name: &str, label: &'static str) -> String {
        let label = tr_now!(label);
        match name {
            "favorite" if self.are_favorites() => tr!("Remove from Favorites").to_owned(),
            "info" if self.has_info => tr!("Hide Info").to_owned(),
            "full" if self.is_full => tr!("Exit Full Screen").to_owned(),
            "undo" => self.undo.last().map_or(label, Step::undo).to_owned(),
            "redo" => self.redo.last().map_or(label, Step::redo).to_owned(),
            _ => label.to_owned(),
        }
    }

    /// What goes on, in one line
    fn notice(&self) -> Option<String> {
        if self.exporting > 0 {
            let count = self.exporting;
            return Some(trn!(
                "Exporting {count} item…",
                "Exporting {count} items…",
                count
            ));
        }
        if self.importing.is_some() {
            return Some(tr!("Importing…").to_owned());
        }
        if self.is_card() {
            return None;
        }
        if let Some((done, all)) = self.reading {
            return Some(tr!(
                "Loading photos: {done, number} of {all, number}",
                done,
                all
            ));
        }
        // Not everyone has the folder that is looked into without being asked.
        let folder = self.missing.first().filter(|f| **f != default_folder())?;
        Some(tr!(
            "The folder “{folder}” isn’t available.",
            folder = name_of(folder)
        ))
    }

    /// Whether there could still be something
    fn is_waiting(&self) -> bool {
        match &self.place {
            Place::Card(path) => !self.cards.iter().any(|c| c.path == *path && c.is_read),
            _ => self.library.photos.is_empty() && self.is_scanning,
        }
    }

    fn nothing(&self) -> Nothing {
        let (title, text): (_, &'static str) = match &self.place {
            Place::Card(_) => (tr!("No Photos on This Device"), ""),
            _ if self.library.photos.is_empty() && !self.sees_folders() => {
                return Nothing {
                    title: tr!("No Photos"),
                    text: tr!("Import photos and videos from your phone."),
                    buttons: &[("import", tr_later!("Import…"))],
                };
            }
            _ if self.library.photos.is_empty() => {
                let text = tr!("Add a folder that contains photos, or import them from a camera.");
                return Nothing {
                    title: tr!("No Photos"),
                    text,
                    buttons: &[
                        ("add-folder", tr_later!("Add Folder…")),
                        ("import", tr_later!("Import…")),
                    ],
                };
            }
            Place::Favorites => (
                tr!("No Favorites"),
                tr!("Select a photo and press the heart to add it here."),
            ),
            Place::Videos => (tr!("No Videos"), ""),
            Place::Edited => (tr!("No Edited Photos"), ""),
            Place::Places => (
                tr!("No Places"),
                tr!("Photos that contain a location appear here."),
            ),
            Place::Album(_) => (
                tr!("No Photos"),
                tr!("Drag photos here to add them to this album."),
            ),
            Place::All => (tr!("No Photos"), ""),
        };
        Nothing {
            title,
            text,
            buttons: &[],
        }
    }

    // -- What is chosen ---------------------------------------------------------

    /// What a command is about: the picture that fills the window, or what is selected
    fn chosen(&self) -> Vec<&Photo> {
        if self.one.is_some() {
            return self.one_photo().into_iter().collect();
        }
        let photos = self.photos();
        let selected = self.selected.iter();
        match &self.entries {
            Entries::Photos(_) => selected.filter_map(|i| self.photo_at(*i)).collect(),
            Entries::Groups(all) => {
                let members = selected
                    .filter_map(|i| all.get(*i))
                    .flat_map(|g| &g.members);
                members.map(|m| &photos[*m]).collect()
            }
        }
    }

    fn chosen_files(&self) -> Vec<File> {
        self.chosen().iter().map(|p| p.path.clone()).collect()
    }

    fn are_favorites(&self) -> bool {
        let chosen = self.chosen();
        let favorites = &self.library.favorites;
        !chosen.is_empty() && chosen.iter().all(|p| favorites.contains(&p.path))
    }

    /// The place that is selected, if places are shown
    fn chosen_place(&self) -> Option<&Group> {
        match &self.entries {
            Entries::Groups(all) if self.one.is_none() => all
                .get(*self.selected.first()?)
                .filter(|g| g.spot.is_some()),
            _ => None,
        }
    }

    fn spot(&self) -> Option<(f64, f64)> {
        let of_place = self.chosen_place().and_then(|g| g.spot);
        of_place.or_else(|| self.chosen().first().and_then(|p| p.spot))
    }

    /// Whether something in a menu makes sense now
    fn can(&self, name: &str) -> bool {
        if self.show.is_some() {
            return matches!(name, "close" | "full");
        }
        if let Some(editor) = &self.editor {
            return match name {
                "close" | "settings" | "full" | "cancel" => true,
                "right" | "left" | "done" | "flip" | "enhance" => editor.is_ready(),
                "reset-adjust" | "reset-crop" => editor.is_ready(),
                "revert" | "start-over" => !editor.recipe.is_nothing(),
                _ => false,
            };
        }
        let chosen = self.chosen();
        let is_ours = !chosen.is_empty() && !self.is_card();
        let has_photos = || matches!(self.entries, Entries::Photos(_));
        match name {
            "undo" => !self.undo.is_empty(),
            "redo" => !self.redo.is_empty(),
            "open" => self.selected.len() == 1 && self.one.is_none(),
            "edit" => is_ours && chosen.len() == 1 && has_photos() && can_be_edited(chosen[0]),
            "right" | "left" => is_ours && has_photos() && chosen.iter().any(|p| can_be_edited(p)),
            "revert" => {
                let edits = &self.library.edits;
                is_ours && has_photos() && chosen.iter().any(|p| edits.contains_key(&p.path))
            }
            "favorite" | "add-to" => is_ours,
            "delete" => is_ours && has_photos(),
            "take-out" => is_ours && matches!(self.place, Place::Album(_)),
            // Nobody would find them in the folders of the app.
            "export" if self.native.can("no-folder") => false,
            "export" | "share" => !chosen.is_empty(),
            "folder" => chosen.len() == 1 && self.opener.is_some(),
            "map" => self.spot().is_some() && self.opener.is_some(),
            "name-place" => self.chosen_place().is_some(),
            "slideshow" => self.count() > 0,
            "larger" => self.one.is_none() && self.size + 1 < SIZES.len(),
            "smaller" => self.one.is_none() && self.size > 0,
            "info" | "back" => self.one.is_some() || (name == "back" && self.period.is_some()),
            "previous" => self.one.as_ref().is_some_and(|o| o.at > 0),
            "next" => self.one.as_ref().is_some_and(|o| o.at + 1 < self.count()),
            "import" | "import-selected" | "import-new" if self.importing.is_some() => false,
            "add-folder" => self.sees_folders(),
            "import-selected" => self.is_card() && !chosen.is_empty(),
            "import-new" => self.is_card() && !self.new_on_card.is_empty(),
            "rename-album" | "delete-album" => matches!(self.place, Place::Album(_)),
            _ => true,
        }
    }

    // -- Folders ----------------------------------------------------------------

    /// On a phone, we only have our own, and what someone chooses from the others.
    fn sees_folders(&self) -> bool {
        !self.native.can("photo-picker")
    }

    fn library_folders(&self) -> Vec<PathBuf> {
        let lines = self.settings.get("folders").lines().map(str::trim);
        let all: Vec<_> = lines
            .filter(|l| l.starts_with('/'))
            .map(PathBuf::from)
            .collect();
        match all.is_empty() {
            true => vec![default_folder()],
            false => all,
        }
    }

    fn set_folders(&mut self, all: &[PathBuf]) {
        let all: Vec<_> = all.iter().map(|f| f.to_string_lossy()).collect();
        self.settings.set("folders", &all.join("\n"), &self.out);
        self.draw_folders();
        self.scan();
    }

    fn draw_folders(&mut self) {
        if !self.settings.is_open() {
            return self.folder_rows.clear();
        }
        if !self.sees_folders() {
            // There is only one, which nobody can change.
            return;
        }
        let folders = self.library_folders();
        let part = byo_kit::page::Part::new("form-group", "folders", |_, page| {
            draw::folders(&folders, page);
        });
        let mut page = Page::new(());
        self.folder_rows.update(OWN, vec![part], &mut page);
        page.send(&self.out);
    }

    fn show_settings(&mut self, seat: &str) {
        if !self.settings.is_open() {
            // What the last window had is gone with it.
            self.folder_rows.clear();
        }
        self.settings.show(seat, &self.out);
        self.draw_folders();
    }

    /// Look for pictures, in a thread of its own.
    fn scan(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.stop = Arc::default();
        self.scans += 1;
        (self.first, self.folders) = (None, self.library_folders());
        (self.is_scanning, self.scanned) = (true, Some(Instant::now()));
        let known = self.before.as_ref().unwrap_or(&self.library.photos).clone();
        let scan = Scan {
            folders: self.folders.clone(),
            known,
            index: self.index.clone(),
        };
        let (number, stop, sender) = (self.scans, self.stop.clone(), self.sender.clone());
        std::thread::spawn(move || {
            scan.run(&stop, |news| drop(sender.send(Input::Scan(number, news))));
        });
    }

    fn scan_if_old(&mut self) {
        let is_old = self.scanned.is_none_or(|t| t.elapsed() >= FRESH);
        if is_old && !self.is_scanning {
            self.scan();
        }
    }

    fn hear_scan(&mut self, news: scan::News) {
        match news {
            scan::News::Known(photos) => self.library.photos = photos,
            scan::News::Reading(done, all, photos) => {
                // What was there before says later which files were moved.
                let old = std::mem::replace(&mut self.library.photos, photos);
                if self.before.is_none() {
                    self.before = Some(old);
                }
                self.reading = Some((done, all));
            }
            scan::News::Done(photos, missing) => {
                if let Some(before) = self.before.take() {
                    self.library.photos = before;
                }
                self.library.replace(photos);
                self.reading = None;
                self.is_scanning = false;
                self.missing = missing;
                self.render(self.library.unmade());
            }
        }
        self.rebuild();
        self.draw();
    }

    // -- Cards ------------------------------------------------------------------

    fn hear_cards(&mut self, now: Vec<PathBuf>) {
        self.cards.retain(|c| c.is_chosen || now.contains(&c.path));
        for path in now {
            self.add_card(path, false);
        }
        self.rebuild();
        self.draw();
    }

    fn add_card(&mut self, path: PathBuf, is_chosen: bool) {
        if self.cards.iter().any(|c| c.path == path) {
            return;
        }
        let (sender, folder) = (self.sender.clone(), path.clone());
        std::thread::spawn(move || {
            let scan = Scan {
                folders: vec![folder.clone()],
                known: Vec::new(),
                index: None,
            };
            scan.run(&AtomicBool::new(false), |news| {
                drop(sender.send(Input::Card(folder.clone(), news)));
            });
        });
        self.cards.push(Card {
            path,
            photos: Vec::new(),
            is_read: false,
            is_chosen,
        });
    }

    fn hear_card(&mut self, path: &Path, news: scan::News) {
        let Some(card) = self.cards.iter_mut().find(|c| c.path == path) else {
            return;
        };
        match news {
            scan::News::Known(photos) | scan::News::Reading(_, _, photos) => card.photos = photos,
            scan::News::Done(photos, _) => (card.photos, card.is_read) = (photos, true),
        }
        if self.place == Place::Card(path.to_owned()) {
            self.rebuild();
            self.draw();
        }
    }

    /// Copy pictures of a card into the first folder of the library.
    fn import(&mut self, photos: Vec<Photo>) {
        let to = self.library_folders().swap_remove(0);
        if photos.is_empty() || self.importing.is_some() {
            return;
        }
        if let Err(e) = std::fs::create_dir_all(&to) {
            return self.tell(tr!("The photos couldn’t be imported"), &trash::describe(&e));
        }
        let stop = Arc::new(AtomicBool::new(false));
        let total: u64 = photos.iter().map(|p| p.size).sum();
        let title = trn!(
            "Importing {count} item",
            "Importing {count} items",
            photos.len()
        );
        let props = [
            val("title", title),
            val("total", total.to_string()),
            val("unit", "bytes"),
            val("app-id", APP),
            val("can", "cancel"),
        ];
        self.importing = Some(Importing {
            stop: stop.clone(),
            task: Task::new("import").with(props).after(SOON),
        });
        let folders = Folders::named(self.settings.get("import-folders"));
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            import::run(&photos, &to, folders, &stop, |news| {
                drop(sender.send(Input::Import(news)));
            });
        });
        self.draw();
    }

    fn hear_import(&mut self, news: import::News) {
        match news {
            import::News::Copied(bytes, _) => {
                if let Some(importing) = &mut self.importing {
                    let done = val("done", bytes.to_string());
                    self.out.page(|page| importing.task.patch(&[done], page));
                }
            }
            import::News::Done(count, trouble) => {
                if let Some(mut importing) = self.importing.take() {
                    self.page(|page| importing.task.end(page));
                }
                if let Some(trouble) = trouble {
                    self.tell(tr!("Some items couldn’t be imported"), &trouble);
                }
                if count > 0 {
                    self.scan();
                }
                self.draw();
            }
        }
    }

    // -- Going somewhere --------------------------------------------------------

    /// Which pictures there are. A single one isn't in it, as only its path says which one it is.
    fn route(&self) -> String {
        match &self.place {
            Place::All | Place::Card(_) => "/".to_owned(),
            Place::Favorites => routes::of(["favorites"]),
            Place::Videos => routes::of(["videos"]),
            Place::Edited => routes::of(["edited"]),
            Place::Places => routes::of(["places"]),
            Place::Album(id) => routes::of(["albums", id]),
        }
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let place = match parts.as_slice() {
            [] => Place::All,
            ["favorites"] => Place::Favorites,
            ["videos"] => Place::Videos,
            ["edited"] => Place::Edited,
            ["places"] => Place::Places,
            ["albums", id] if self.library.album(id).is_some() => Place::Album((*id).to_owned()),
            _ => return false,
        };
        self.go(place);
        true
    }

    fn go(&mut self, place: Place) {
        self.is_choosing = false;
        if self.place != place || self.period.is_some() || self.one.is_some() {
            self.one = None;
            self.period = None;
            self.place = place;
            self.turn();
            self.rebuild();
        }
        self.draw();
    }

    fn set_level(&mut self, level: Level) {
        self.level = level;
        self.place = Place::All;
        (self.period, self.one) = (None, None);
        self.turn();
        self.rebuild();
        self.draw();
    }

    fn open_at(&mut self, i: usize) {
        let period = match &self.entries {
            Entries::Photos(_) => {
                self.look_at(i);
                return self.draw();
            }
            Entries::Groups(all) => {
                let first = all.get(i).and_then(|g| g.members.first());
                let Some(first) = first.map(|m| &self.photos()[*m]) else {
                    return;
                };
                match self.place {
                    Place::Places => Period::Spot(first.path.clone()),
                    _ => Period::Time(self.level, self.level.start(first)),
                }
            }
        };
        self.period = Some(period);
        self.turn();
        self.rebuild();
        self.draw();
    }

    /// Show one picture in the whole window.
    fn look_at(&mut self, at: usize) {
        let Some(photo) = self.photo_at(at) else {
            return;
        };
        let (file, is_video) = (photo.path.clone(), photo.is_video);
        if !is_video {
            let (sender, file) = (self.sender.clone(), file.clone());
            std::thread::spawn(move || {
                let facts = exif::Facts::of(&file);
                drop(sender.send(Input::Details(file, facts)));
            });
        }
        let size = self.measured.get(&file).copied();
        self.one = Some(One {
            file,
            at,
            details: exif::Facts::default(),
            size,
        });
        // It is where one was when the window shows all again.
        self.select(BTreeSet::from([at]));
        self.is_reselected = true;
    }

    fn back(&mut self, seat: &str) {
        self.is_bare = false;
        if self.one.take().is_none() {
            self.period = None;
            self.turn();
            self.rebuild();
        }
        self.draw();
        self.focus(seat);
    }

    fn focus(&self, seat: &str) {
        let is_covered = self.one.is_some() || self.editor.is_some() || self.show.is_some();
        let grid = draw::grid_id(self.round);
        let target: &str = match is_covered || self.count() == 0 {
            true => "body",
            false => &grid,
        };
        self.page(|page| page.focus(target, seat));
    }

    // -- Changing something -----------------------------------------------------

    /// Do something that can be undone.
    fn take(&mut self, step: Step) {
        if let Some(back) = self.apply(step) {
            self.redo.clear();
            self.undo.push(back);
            if self.undo.len() > STEPS {
                self.undo.remove(0);
            }
        }
        self.rebuild();
        self.draw();
    }

    fn step_back(&mut self, is_redo: bool) {
        let step = if is_redo {
            self.redo.pop()
        } else {
            self.undo.pop()
        };
        if let Some(back) = step.and_then(|s| self.apply(s)) {
            match is_redo {
                true => self.undo.push(back),
                false => self.redo.push(back),
            }
        }
        self.rebuild();
        self.draw();
    }

    fn apply(&mut self, step: Step) -> Option<Step> {
        match step {
            Step::Trash(files) => self.throw_away(files),
            Step::PutBack(files) => self.take_back(files),
            Step::Edits(edits) => {
                let files = edits.iter().map(|(file, _)| file.clone()).collect();
                let back = self.library.apply(Step::Edits(edits));
                self.render(files);
                back
            }
            step => self.library.apply(step),
        }
    }

    fn throw_away(&mut self, files: Vec<File>) -> Option<Step> {
        let (mut gone, mut trouble) = (Vec::new(), None);
        for file in files {
            match trash::put(&file) {
                Ok(place) => gone.push((place, file)),
                Err(e) => {
                    let why = trash::describe(&e);
                    trouble = Some(tr!(
                        "“{name}” is still there. {why}",
                        name = name_of(&file),
                        why
                    ));
                }
            }
        }
        if let Some(trouble) = trouble {
            self.tell(tr!("Some items couldn’t be moved to the Trash"), &trouble);
        }
        let names: HashSet<&File> = gone.iter().map(|(_, file)| file).collect();
        self.library.photos.retain(|p| !names.contains(&p.path));
        if let Some(before) = &mut self.before {
            before.retain(|p| !names.contains(&p.path));
        }
        drop(names);
        (!gone.is_empty()).then_some(Step::PutBack(gone))
    }

    fn take_back(&mut self, files: Vec<(PathBuf, File)>) -> Option<Step> {
        let (mut back, mut trouble) = (Vec::new(), None);
        for (from, to) in files {
            match trash::take_back(&from, &to) {
                Ok(()) => back.push(to),
                Err(e) => {
                    let why = trash::describe(&e);
                    trouble = Some(tr!(
                        "“{name}” is still in the Trash. {why}",
                        name = name_of(&to),
                        why
                    ));
                }
            }
        }
        if let Some(trouble) = trouble {
            self.tell(tr!("Some items couldn’t be put back"), &trouble);
        }
        // They are found again where they were.
        self.scan();
        (!back.is_empty()).then_some(Step::Trash(back))
    }

    /// Have the files of changed pictures made.
    fn render(&mut self, files: Vec<File>) {
        for file in files {
            let Some(edit) = self.library.edits.get(&file).filter(|e| !e.is_ready) else {
                continue;
            };
            // It isn't there now, such as on a disk that isn't connected.
            if !file.is_file() || !self.tried.insert((file.clone(), edit.version)) {
                continue;
            }
            if let Some(to) = self.library.made(&file) {
                let job = render::Job {
                    recipe: edit.recipe,
                    version: edit.version,
                    file,
                    to,
                };
                drop(self.jobs.send(job));
            }
        }
    }

    fn hear_made(&mut self, (file, version, result): render::Made) {
        if result.is_ok() {
            self.tried.remove(&(file.clone(), version));
        }
        match self.library.edits.get_mut(&file) {
            Some(edit) if edit.version == version => match result {
                Ok(()) => edit.is_ready = true,
                Err(why) => {
                    let text = format!("“{}” can’t be changed. {why}", name_of(&file));
                    self.tell(tr!("The photo couldn’t be edited"), &text);
                }
            },
            // There is a newer one already.
            Some(_) => {}
            None => {
                // Someone went back to the original in the meantime.
                let made = self.library.made(&file);
                if let Some(folder) = made.as_deref().and_then(Path::parent) {
                    let _ = std::fs::remove_dir_all(folder);
                }
            }
        }
        self.draw();
    }

    fn turn_photos(&mut self, is_right: bool) {
        let edits = &self.library.edits;
        let turns = if is_right { 1 } else { 3 };
        let one = |photo: &&Photo| {
            let edit = edits.get(&photo.path);
            let mut recipe = edit.map(|e| e.recipe).unwrap_or_default();
            (0..turns).for_each(|_| recipe.turn());
            (photo.path.clone(), Some(recipe))
        };
        let chosen = self.chosen();
        let all = chosen
            .iter()
            .filter(|p| can_be_edited(p))
            .map(one)
            .collect();
        self.take(Step::Edits(all));
    }

    fn put_into(&mut self, album: &str, files: Vec<File>, seat: &str) {
        if album != "new" {
            return self.take(Step::Fill(album.to_owned(), files, true));
        }
        let album = self.library.new_album(files);
        let id = album.id.clone();
        self.take(Step::Album(self.library.albums.len(), Box::new(album)));
        self.rename(id, seat);
    }

    fn rename(&mut self, album: String, seat: &str) {
        self.renaming = Some(album);
        // One sees the name at the side.
        self.is_choosing = self.is_narrow();
        self.draw();
        self.page(|page| {
            page.focus("album-name", seat);
            page.message("select", "album-name", &[val("by", "all")]);
        });
    }

    // -- The editor -------------------------------------------------------------

    fn edit(&mut self, seat: &str) {
        let Some(photo) = self.chosen().first().copied() else {
            return;
        };
        let file = photo.path.clone();
        if self.one.is_none()
            && let Some(at) = self.selected.first().copied()
        {
            self.look_at(at);
        }
        let edit = self.library.edits.get(&file);
        let recipe = edit.map(|e| e.recipe).unwrap_or_default();
        self.next += 1;
        let (number, sender) = (self.next, self.sender.clone());
        let tell = move |news| sender.send(Input::Editor(number, news)).is_ok();
        self.editor = Some(edit::open(file, number, recipe, tell));
        self.draw();
        self.focus(seat);
    }

    fn leave_editor(&mut self) {
        if let Some(editor) = self.editor.take() {
            self.draw();
            editor.end(&self.out);
        }
    }

    fn save_edit(&mut self, seat: &str) {
        let Some(editor) = &self.editor else { return };
        let step = Step::Edits(vec![(editor.file.clone(), Some(editor.recipe))]);
        self.leave_editor();
        self.take(step);
        self.focus(seat);
    }

    fn cancel_edit(&mut self, seat: &str) {
        if self.editor.as_ref().is_some_and(Editor::is_changed) {
            return self.ask_to_discard();
        }
        self.leave_editor();
        self.focus(seat);
    }

    fn ask_to_discard(&self) {
        self.page(|page| {
            Alert::new(tr!("Save your changes to this photo?"))
                .text(tr!("The original photo isn’t changed."))
                .danger("discard", tr!("Don’t Save"))
                .button("save", tr!("Save"))
                .cancel()
                .parent("w")
                .put("discard", page);
        });
    }

    fn discarded(&mut self, props: &[Prop], seat: &str) {
        self.page(|page| page.remove("alert", "discard"));
        let is_closing = std::mem::take(&mut self.is_closing);
        match Answer::of(props).button {
            "save" => self.save_edit(seat),
            "discard" => {
                self.leave_editor();
                self.focus(seat);
            }
            _ => return,
        }
        if is_closing {
            self.close();
        }
    }

    // -- The slideshow ----------------------------------------------------------

    fn start_show(&mut self, seat: &str) {
        let photos = self.photos();
        let chosen: Vec<_> = self.chosen();
        let (all, at): (Vec<&Photo>, usize) = match &self.entries {
            // One of them is only where to begin.
            _ if chosen.len() > 1 && self.one.is_none() => (chosen, 0),
            Entries::Photos(all) => {
                let first = self.one.as_ref().map(|o| o.at);
                let first = first.or(self.selected.first().copied());
                (
                    all.iter().map(|i| &photos[*i]).collect(),
                    first.unwrap_or(0),
                )
            }
            Entries::Groups(all) => {
                let members = all.iter().flat_map(|g| &g.members);
                (members.map(|m| &photos[*m]).collect(), 0)
            }
        };
        if all.is_empty() {
            return;
        }
        let files = all.iter().map(|p| p.path.clone()).collect();
        let source = |photo: &&Photo| {
            let (path, version) = self.library.shown(photo);
            (path, version, photo.is_video)
        };
        let sources = all.iter().map(source).collect();
        let seconds = self.settings.number("slideshow").clamp(1.0, 600.0);
        let mut show = Show::new(files, sources, at, Duration::from_secs_f64(seconds));
        show.was_full = self.is_full;
        self.show = Some(show);
        if !self.is_full {
            self.page(|page| page.message("fullscreen", "w", &[]));
        }
        self.draw();
        self.focus(seat);
    }

    fn end_show(&mut self, seat: &str) {
        let Some(show) = self.show.take() else { return };
        if self.is_full && !show.was_full {
            self.page(|page| page.message("unfullscreen", "w", &[]));
        }
        // One goes on with what one has seen last.
        if self.one.is_some() {
            let last = &show.files[show.at()];
            let mut all = 0..self.count();
            let at = all.find(|i| self.photo_at(*i).is_some_and(|p| p.path == *last));
            if let Some(at) = at {
                self.look_at(at);
            }
        }
        self.draw();
        self.focus(seat);
    }

    // -- Others -----------------------------------------------------------------

    /// What to share or drag: the files as they are shown
    fn shown_paths(&self) -> Vec<PathBuf> {
        let chosen = self.chosen();
        chosen.iter().map(|p| self.library.shown(p).0).collect()
    }

    /// Whether edits of what is chosen aren't in a file yet. Others would get the original then.
    fn has_to_wait(&self) -> bool {
        let edit = |p: &&Photo| self.library.edits.get(&p.path);
        let is_waiting = self.chosen().iter().filter_map(edit).any(|e| !e.is_ready);
        if is_waiting {
            let text = tr!(
                "Try again in a moment. If that doesn’t help, revert the photos that couldn’t be edited."
            );
            self.tell(tr!("Some edits aren’t finished yet"), text);
        }
        is_waiting
    }

    fn share(&self, seat: &str) {
        if self.has_to_wait() {
            return;
        }
        let paths = self.shown_paths();
        let paths: Vec<_> = paths.iter().map(|p| p.to_string_lossy()).collect();
        let what = vec![val("paths", paths.join("\n"))];
        self.page(|page| byo_kit::share::ask("share", "w", what, seat, page));
    }

    fn ask_open(&mut self, name: &str, value: String) {
        if let Some(opener) = &self.opener {
            self.next += 1;
            let seq = self.next;
            let props = [val(name, value)];
            self.out.batch(|em| em.request("open", seq, opener, &props));
        }
    }

    fn ask_files(&mut self, asked: Asked) {
        let (title, accept) = match asked {
            Asked::Folder => (tr!("Add a Folder to Photos"), tr!("Add")),
            Asked::Source => (tr!("Choose Where to Import From"), tr!("Choose")),
            Asked::Pictures => (tr!("Import Photos"), tr!("Import")),
            Asked::Export => (tr!("Export To"), tr!("Export")),
        };
        let parent = match self.settings.is_open() && matches!(asked, Asked::Folder) {
            true => "preferences",
            false => "w",
        };
        self.asked = Some(asked);
        let mut props = vec![
            val("title", title),
            val("accept", accept),
            val("parent", parent),
        ];
        match asked {
            Asked::Pictures => props.extend([
                val("mode", "open"),
                flag("multiple"),
                flag("photos"),
                val("filters", draw::filters()),
            ]),
            _ => props.push(val("mode", "folder")),
        }
        self.page(|page| page.put("file-dialog", "ask", &props));
    }

    fn answered(&mut self, paths: Vec<PathBuf>) {
        self.page(|page| page.remove("file-dialog", "ask"));
        let Some(asked) = self.asked.take() else {
            return;
        };
        if asked == Asked::Pictures {
            return self.import(scan::of_files(&paths));
        }
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        match asked {
            Asked::Folder => {
                let mut all = self.library_folders();
                if !all.contains(&path) {
                    all.push(path);
                    self.set_folders(&all);
                }
            }
            Asked::Source => {
                self.add_card(path.clone(), true);
                self.make_sides();
                self.go(Place::Card(path));
            }
            Asked::Export => self.export(path),
            Asked::Pictures => {}
        }
    }

    fn ask_export(&mut self) {
        if self.has_to_wait() {
            return;
        }
        let chosen = self.chosen();
        let one = |photo: &&Photo| {
            let (from, _) = self.library.shown(photo);
            let name = PathBuf::from(from.file_name().unwrap_or_default());
            (from, name)
        };
        self.exports = chosen.iter().map(one).collect();
        self.ask_files(Asked::Export);
    }

    fn export(&mut self, folder: PathBuf) {
        let files = std::mem::take(&mut self.exports);
        self.exporting = files.len();
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let mut trouble = None;
            for (from, name) in files {
                if let Err(e) = import::put(&from, &name, &folder) {
                    let why = trash::describe(&e);
                    trouble = Some(format!("“{}” can’t be copied. {why}", name.display()));
                }
            }
            drop(sender.send(Input::Exported(trouble)));
        });
        self.draw();
    }

    // -- Dragging ---------------------------------------------------------------

    fn start_drag(&mut self, at: usize, seat: &str) {
        if !self.selected.contains(&at) {
            self.select(BTreeSet::from([at]));
        }
        if self.has_to_wait() {
            return;
        }
        let paths = self.shown_paths();
        let Some(first) = self.chosen().first().copied().cloned() else {
            return;
        };
        self.next += 1;
        let id = format!("drag{}", self.next);
        self.page(|page| draw::dragged(self, &id, &first, paths.len(), seat, page));
        self.drags.add(id, paths);
    }

    fn give(&self, target: &str, props: &[Prop]) -> Vec<Prop> {
        let Some(paths) = self.drags.get(target, &self.client) else {
            return vec![val("error", "failed")];
        };
        let wanted = get(props, "type").unwrap_or("*/*");
        match byo::mime::choose(&[URIS], wanted) {
            Some(kind) => vec![
                val("type", kind),
                val("text", byo_kit::uri::of_paths(paths)),
            ],
            None => vec![val("error", "no-such-type")],
        }
    }

    fn end_drag(&mut self, id: &str) {
        if let Some((id, _)) = self.drags.remove(id, &self.client) {
            self.page(|page| page.remove("drag", &id));
        }
    }

    /// Where at the side something of ours would go
    fn over(&self, id: &str, props: &[Prop]) -> Option<usize> {
        self.drags.get(get(props, "drag")?, &self.client)?;
        if self.is_card() {
            return None;
        }
        let at = self.side_of(id)?;
        let is_fine = matches!(
            self.sides[at],
            Side::Place(Place::Favorites | Place::Album(_))
        );
        is_fine.then_some(at)
    }

    fn side_of(&self, id: &str) -> Option<usize> {
        let at = id.strip_prefix("side-")?.strip_suffix("-in")?;
        at.parse::<usize>().ok().filter(|at| *at < self.sides.len())
    }

    fn drop(&mut self, id: &str, props: &[Prop]) {
        let over = self.over(id, props);
        self.over = None;
        let drag = get(props, "drag").unwrap_or_default();
        let paths = self.drags.get(drag, &self.client).cloned();
        self.end_drag(drag);
        if let (Some(at), Some(paths)) = (over, paths) {
            // Changed pictures are other files than those in the library.
            let paths: HashSet<PathBuf> = paths.into_iter().collect();
            let photos = self.library.photos.iter();
            let is_it = |p: &&Photo| paths.contains(&self.library.shown(p).0);
            let files: Vec<File> = photos.filter(is_it).map(|p| p.path.clone()).collect();
            match self.sides[at].clone() {
                Side::Place(Place::Favorites) => return self.take(Step::Favorite(files, true)),
                Side::Place(Place::Album(id)) => return self.take(Step::Fill(id, files, true)),
                _ => {}
            }
        }
        self.draw();
    }

    // -- What people do ---------------------------------------------------------

    /// Something from a menu, the toolbar or a key. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if let Some(album) = name.strip_prefix("into-") {
            if self.can("add-to") {
                self.put_into(album, self.chosen_files(), seat);
            }
            return true;
        }
        if !self.can(name) {
            return false;
        }
        if let Some(editor) = &mut self.editor {
            if editor.act(name) {
                self.draw();
                return true;
            }
            match name {
                "cancel" => self.cancel_edit(seat),
                "done" => self.save_edit(seat),
                "revert" | "start-over" => {
                    editor.start_over();
                    self.draw();
                }
                "close" => self.close(),
                "settings" => self.show_settings(seat),
                "full" => self.toggle_full(),
                _ => return false,
            }
            return true;
        }
        if let Some((level, ..)) = LEVELS.iter().find(|(_, level, _)| *level == name) {
            self.set_level(*level);
            return true;
        }
        match name {
            "new-album" => self.put_into("new", Vec::new(), seat),
            "add-folder" => self.ask_files(Asked::Folder),
            "import" => match self.cards.iter().find(|c| !c.is_chosen) {
                Some(card) => self.go(Place::Card(card.path.clone())),
                None if self.sees_folders() => self.ask_files(Asked::Source),
                None => self.ask_files(Asked::Pictures),
            },
            "import-selected" => {
                let photos = self.chosen().into_iter().cloned().collect();
                self.import(photos);
            }
            "import-new" => {
                let new =
                    |(i, p): (usize, &Photo)| self.new_on_card.contains(&i).then(|| p.clone());
                let photos = self.photos().iter().enumerate().filter_map(new).collect();
                self.import(photos);
            }
            "export" => self.ask_export(),
            "share" => self.share(seat),
            "settings" => self.show_settings(seat),
            "close" if self.show.is_some() => self.end_show(seat),
            "close" => self.close(),
            "undo" | "redo" => self.step_back(name == "redo"),
            "delete" => self.take(Step::Trash(self.chosen_files())),
            "edit" => self.edit(seat),
            "right" | "left" => self.turn_photos(name == "right"),
            "revert" => {
                let edits = self.chosen_files().into_iter().map(|f| (f, None));
                self.take(Step::Edits(edits.collect()));
            }
            "favorite" => {
                let is_on = !self.are_favorites();
                self.take(Step::Favorite(self.chosen_files(), is_on));
            }
            "take-out" => {
                if let Place::Album(id) = self.place.clone() {
                    self.take(Step::Fill(id, self.chosen_files(), false));
                }
            }
            "folder" => {
                let file = self.chosen_files().pop();
                if let Some(folder) = file.as_deref().and_then(Path::parent) {
                    self.ask_open("paths", folder.to_string_lossy().into_owned());
                }
            }
            "map" => {
                if let Some((lat, lon)) = self.spot() {
                    self.ask_open("url", format!("geo:{lat:.6},{lon:.6}"));
                }
            }
            "name-place" => self.ask_name(),
            "rename-album" | "delete-album" => {
                let Place::Album(id) = self.place.clone() else {
                    return false;
                };
                match name {
                    "rename-album" => self.rename(id, seat),
                    _ => self.take(Step::NoAlbum(id)),
                }
            }
            "larger" | "smaller" => {
                self.size = match name {
                    "larger" => self.size + 1,
                    _ => self.size - 1,
                };
                self.draw();
            }
            "info" => {
                self.has_info = !self.has_info;
                self.draw();
            }
            "open" => {
                if let Some(at) = self.selected.first().copied() {
                    self.open_at(at);
                    self.focus(seat);
                }
            }
            "back" => self.back(seat),
            "previous" | "next" => {
                if let Some(at) = self.one.as_ref().map(|o| o.at) {
                    self.look_at(if name == "next" { at + 1 } else { at - 1 });
                    self.draw();
                }
            }
            "slideshow" => self.start_show(seat),
            "refresh" => {
                self.scan();
                self.draw();
            }
            "toolbar" => {
                let bar = self.drawn.bar().unwrap_or("bar-all");
                self.page(|page| page.message("customize", bar, &[val("seat", seat)]));
            }
            "full" => self.toggle_full(),
            _ => return false,
        }
        true
    }

    fn toggle_full(&self) {
        let is_full = self.is_full;
        self.page(|page| page.toggle_full("w", is_full));
    }

    fn ask_name(&mut self) {
        let Some(group) = self.chosen_place().cloned() else {
            return;
        };
        self.page(|page| {
            Alert::new(tr!("Rename this place"))
                .field(&group.name, tr!("Name"))
                .button("rename", tr!("Rename"))
                .cancel()
                .parent("w")
                .put("place-name", page);
        });
        self.naming = Some(group);
    }

    fn named(&mut self, props: &[Prop]) {
        self.page(|page| page.remove("alert", "place-name"));
        let answer = Answer::of(props);
        let Some(group) = self.naming.take().filter(|_| answer.button == "rename") else {
            return;
        };
        self.library.name_group(&group, answer.text);
        self.rebuild();
        self.draw();
    }

    fn menu_for(&mut self, id: &str, props: &[Prop]) -> bool {
        if get(props, "button") != Some("2") {
            return false;
        }
        let which = match self.side_of(id) {
            Some(at) => {
                let Side::Place(place @ Place::Album(_)) = self.sides[at].clone() else {
                    return false;
                };
                // The menu is about the one that is shown.
                let was_choosing = self.is_choosing;
                self.go(place);
                self.is_choosing = was_choosing;
                self.draw();
                Menu::Album
            }
            None if self.selected.is_empty() => return false,
            None => match self.entries {
                Entries::Photos(_) => Menu::Pictures,
                Entries::Groups(_) => Menu::Place,
            },
        };
        let mut page = Page::new(());
        draw::menu(self, which, props, &mut page);
        page.send(&self.out);
        true
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, .. } => {
                self.changed(key);
                return true;
            }
        }
        if id.starts_with("edit-")
            && let Some(editor) = &mut self.editor
        {
            let handled = editor.event(kind, id, props);
            self.captures = kind == "pointerdown" && editor.is_held();
            self.draw();
            return handled;
        }
        match (id, kind) {
            ("main", "activate" | "open") => self.open(),
            ("main", "action") if get(props, "name") == Some("settings") => {
                self.open();
                return self.act("settings", seat);
            }
            ("main", "quit") => self.close(),
            ("trouble", "close") => self.page(|page| page.remove("notification", "trouble")),
            ("w", "close") => self.close(),
            ("w", "configure") => {
                if device::configured("w", props) {
                    self.set_phone(device::is_phone("w"));
                }
                let was_full = self.is_full;
                self.is_full = get(props, "mode") == Some("fullscreen");
                self.page(|page| page.resize("w", props));
                if was_full && !self.is_full {
                    self.end_show(seat);
                }
            }
            ("w", "activate") => {
                self.scan_if_old();
                self.focus(seat);
            }
            ("body", "keydown") => return self.key(props, seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.height = number(props, "height").unwrap_or(0.0);
                self.draw();
            }
            ("nav", "navigate") => {
                return self.go_to(get(props, "route").unwrap_or_default());
            }
            ("nav", "back") => {
                self.is_choosing = true;
                self.draw();
            }
            ("places", "select") => {
                let at = get(props, "selected").and_then(|s| s.parse::<usize>().ok());
                if let Some(Side::Place(place)) = at.and_then(|at| self.sides.get(at)).cloned() {
                    self.go(place);
                }
            }
            ("album-name", "change") => {
                if let Some(id) = self.renaming.take() {
                    self.take(Step::Rename(id, value.to_owned()));
                }
            }
            ("ask", "select" | "close") => {
                let paths = get(props, "paths").unwrap_or_default().lines();
                self.answered(paths.map(PathBuf::from).collect());
            }
            ("discard", "press") => self.discarded(props, seat),
            ("place-name", "press") => self.named(props),
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("import", "cancel") => {
                if let Some(importing) = &self.importing {
                    importing.stop.store(true, Ordering::Relaxed);
                }
            }
            ("import", "activate") => self.open(),
            ("one-stage", _) => return self.swipe_event(kind, props, seat),
            (_, "load") => {
                let shot = id.strip_prefix("shot-").and_then(|i| i.split('-').next());
                let shot = shot.and_then(|i| i.parse::<usize>().ok());
                let size = get(props, "sizes").and_then(|s| s.split([',', ' ']).next());
                let size = size.and_then(|s| s.split_once('x'));
                let size = size.and_then(|(w, h)| {
                    let side = |s: &str| s.parse::<f64>().ok().map(|n| n.round() as u32);
                    Some((side(w)?, side(h)?))
                });
                if let (Some(size), Some(photo)) = (size, shot.and_then(|at| self.photo_at(at))) {
                    let file = photo.path.clone();
                    self.measured.insert(file, size);
                }
                if let Some(one) = self
                    .one
                    .as_mut()
                    .filter(|o| shot.is_none_or(|at| at == o.at))
                {
                    one.size = size;
                }
                self.draw();
            }
            ("show", "pointerdown") => self.end_show(seat),
            (_, "state") if id.starts_with("slide") => {
                let number = id.trim_start_matches("slide").trim_end_matches("-video");
                let state = get(props, "state").unwrap_or_default();
                if let (Some(show), Ok(number)) = (&mut self.show, number.parse()) {
                    show.heard(number, state);
                    self.draw();
                }
            }
            (_, "dragend") if self.drags.get(id, &self.client).is_some() => {
                // Whoever has taken it says so later.
                if get(props, "action").is_none_or(str::is_empty) {
                    self.end_drag(id);
                }
            }
            (_, "dragover") => {
                let over = self.over(id, props);
                self.action = over.map(|_| "copy");
                if self.over != over {
                    self.over = over;
                    self.draw();
                }
                return over.is_some();
            }
            (_, "dragleave") => {
                self.over = None;
                self.draw();
            }
            (_, "drop") => self.drop(id, props),
            (_, "pointerdown") => return self.menu_for(id, props),
            _ if id == draw::grid_id(self.round) => return self.grid_event(kind, props, seat),
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "menu" | "pop", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                (Some(("folder", "new")), "press") => self.ask_files(Asked::Folder),
                (Some(("folder", at)), "press") => {
                    let at = at
                        .strip_prefix("no-")
                        .and_then(|at| at.parse::<usize>().ok());
                    let mut all = self.library_folders();
                    if let Some(at) = at.filter(|at| all.len() > 1 && *at < all.len()) {
                        all.remove(at);
                        self.set_folders(&all);
                    }
                }
                _ => return false,
            },
        }
        true
    }

    fn grid_event(&mut self, kind: &str, props: &[Prop], seat: &str) -> bool {
        let of = |name| number(props, name).map(|n: f64| n.max(0.0) as usize);
        match kind {
            "range" => {
                self.range = (of("first").unwrap_or(0), of("last").unwrap_or(0));
                self.draw();
            }
            "select" => {
                let selected = get(props, "selected").unwrap_or_default();
                self.select(ranges::read(selected, self.count()).into_iter().collect());
                self.draw();
            }
            "open" => {
                self.open_at(of("index").unwrap_or(0));
                self.focus(seat);
            }
            "dragstart" => self.start_drag(of("index").unwrap_or(0), seat),
            _ => return false,
        }
        true
    }

    /// Someone has changed a setting, or it is read for the first time.
    fn changed(&mut self, key: &str) {
        match key {
            "folders" => {
                self.draw_folders();
                if self.folders != self.library_folders() {
                    self.scan();
                    self.rebuild();
                    self.draw();
                }
            }
            "order" => {
                self.rebuild();
                self.draw();
            }
            _ => {}
        }
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let target = get(props, "target").unwrap_or_default();
        let is_in_field = local(target) == "album-name";
        let key = get(props, "key").unwrap_or_default();
        if self.renaming.is_some() && matches!(key, "Escape" | "Enter") {
            // Enter comes after `!change` if there is another name.
            self.renaming = None;
            self.draw();
            return true;
        }
        if is_in_field {
            return false;
        }
        let has_modifier = ["mod-ctrl", "mod-alt", "mod-meta"]
            .iter()
            .any(|m| has(props, m));
        if let Some(show) = &mut self.show {
            match key {
                "Escape" => self.end_show(seat),
                " " | "Space" => show.pause(),
                "ArrowRight" | "ArrowDown" | "PageDown" => show.go(true),
                "ArrowLeft" | "ArrowUp" | "PageUp" => show.go(false),
                _ => return false,
            }
            self.draw();
            return true;
        }
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            return self.act(name, seat);
        }
        if has_modifier {
            return false;
        }
        match key {
            "Escape" if self.editor.is_some() => self.act("cancel", seat),
            "." => self.act("favorite", seat),
            "Delete" | "Backspace" => self.act("delete", seat),
            "ArrowLeft" | "ArrowUp" if self.one.is_some() => self.act("previous", seat),
            "ArrowRight" | "ArrowDown" if self.one.is_some() => self.act("next", seat),
            "Enter" if self.one.is_some() => self.act("edit", seat),
            "Escape" | " " | "Space" if self.one.is_some() => self.act("back", seat),
            " " | "Space" => self.act("open", seat),
            "Escape" if self.period.is_some() => self.act("back", seat),
            _ => false,
        }
    }

    fn command(&mut self, command: Command) {
        if self.native.learn(&command) {
            self.draw();
        }
        match command {
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            Command::Upsert { kind, props, .. } if kind == "appearance" => {
                device::expect(device::says_phone(&props));
                self.set_phone(device::is_phone("w"));
            }
            Command::Patch { kind, props, .. } if kind == "appearance" => {
                if props.iter().any(|p| p.key() == "device") {
                    device::expect(device::says_phone(&props));
                    self.set_phone(device::is_phone("w"));
                }
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map_or("", |t| t.as_ref());
                let answer = match kind.as_str() {
                    "paste" => self.give(target, &props),
                    _ => vec![val("error", "unhandled")],
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => match kind.as_str() {
                "dropped" => self.end_drag(&target),
                "release" => {
                    let buffer = local(&target);
                    let frame = number(&props, "frame").unwrap_or(0.0);
                    if let Some(editor) = &mut self.editor {
                        editor.release(buffer, frame as u64);
                    }
                }
                _ => {}
            },
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", handled.to_string())];
                answer.extend(self.action.take().map(|a| val("action", a)));
                if std::mem::take(&mut self.captures) {
                    answer.push(val("capture", "true"));
                }
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            _ => {}
        }
    }

    fn hear(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => {
                // Dates are written in another way, or it is another language.
                if byo_kit::formats::is_new(&commands) {
                    self.page(|page| page.patch("app-window", "w", &[val("title", tr!("Photos"))]));
                    self.draw();
                }
                commands.into_iter().for_each(|c| self.command(c));
            }
            // The orchestrator is gone, and with it all that one could see.
            Input::Gone => {}
            Input::Scan(number, news) => {
                if number == self.scans {
                    self.hear_scan(news);
                }
            }
            Input::Card(path, news) => self.hear_card(&path, news),
            Input::Cards(all) => self.hear_cards(all),
            Input::Import(news) => self.hear_import(news),
            Input::Editor(number, news) => {
                if let Some(editor) = self.editor.as_mut().filter(|e| e.number == number) {
                    editor.hear(news, &self.out);
                    self.draw();
                }
            }
            Input::Made(made) => self.hear_made(made),
            Input::Details(file, details) => {
                if let Some(one) = self.one.as_mut().filter(|o| o.file == file) {
                    one.details = details;
                    self.draw();
                }
            }
            Input::Exported(trouble) => {
                self.exporting = 0;
                if let Some(trouble) = trouble {
                    self.tell(tr!("Some items couldn’t be exported"), &trouble);
                }
                self.draw();
            }
        }
    }

    fn run(&mut self, inputs: &Receiver<Input>) {
        while !self.is_over() {
            let now = Instant::now();
            let show = self.show.as_ref().and_then(Show::due);
            let next = [show, self.first].into_iter().flatten().min();
            let wait = next.map_or(Duration::from_secs(3600), |t| {
                t.saturating_duration_since(now)
            });
            match inputs.recv_timeout(wait) {
                Ok(Input::Gone) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(input) => self.hear(input),
                Err(RecvTimeoutError::Timeout) => self.tick(),
            }
        }
    }

    /// Do what is due.
    fn tick(&mut self) {
        let is_due = |t: Option<Instant>| t.is_some_and(|t| t <= Instant::now());
        if is_due(self.first) {
            self.scan();
        }
        if let Some(show) = self.show.as_mut().filter(|s| is_due(s.due())) {
            show.go(true);
            self.draw();
        }
    }
}

/// The name of a year, month or day
fn title_of(level: Level, photo: &Photo) -> String {
    match level {
        Level::Years => photo.taken.year().to_string(),
        Level::Months => words::month(photo.taken),
        Level::Days | Level::All => words::day(photo.taken),
    }
}

pub fn run(io: Io, args: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let library = Library::open(folders::data().join("byo-os/photos"));
    let index = folders::cache().join("byo-os/photos/index");
    let out = SharedOut::new(io.output);
    let mut app = App::new(out, io.client, sender.clone(), library, Some(index));
    let tell = sender.clone();
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(tell.send(Input::Commands(commands)))
        });
        drop(tell.send(Input::Gone));
    });
    std::thread::spawn(move || import::watch(|cards| sender.send(Input::Cards(cards)).is_ok()));
    app.open();
    if args.iter().any(|a| a == "--settings") {
        app.act("settings", "");
    }
    app.run(&inputs);
    0
}

#[cfg(test)]
mod tests;
