//! Shows all icons that there are, and what they are called.
//!
//! `byo-icons` knows them and draws them, see `ICONS.md`. This asks it for lists of names, finds some of them, and
//! gives names and pictures to others. Pictures in a folder are shown by `byo-preview`.

mod catalog;
mod draw;
mod folder;

use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::emitter::Emitter;
use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::same_icons as equivalents;
use byo_kit::{routes, share};
use byo_kit::{tr, tr_later, tr_now, trn};
use catalog::{ASKED, Catalog, Choice, Icon, Set};

const APP: &str = "org.byo.IconBrowser";
const NAME: &str = tr_later!("Icon Browser");
const FILES: &str = "org.byo.Explorer";

/// Sizes of the icons in the grid, and which one there is at first
const SIZES: [u32; 7] = [16, 22, 32, 48, 64, 96, 128];
const USUAL: usize = 3;

/// The size that a line to paste has: that of icons in toolbars
const PASTED: &str = "22";

/// The longest list, and the largest picture, that is read
const MOST: u64 = 64 << 20;

const TEXT: &str = "text/plain;charset=utf-8";
const PNG: &str = "image/png";

/// What can be seen if there isn't enough space for everything
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Side,
    Grid,
    Details,
}

/// A file with an icon in it
#[derive(Debug, Clone, PartialEq)]
struct File {
    /// Its size and theme
    what: String,
    path: String,
}

/// Where an icon comes from
#[derive(Debug, Clone, Default, PartialEq)]
struct About {
    file: String,
    /// What it is called there, which isn't always what was asked for
    found: String,
    theme: String,
    files: Vec<File>,
    /// Symbols that are the same picture
    same: Vec<String>,
}

impl About {
    fn read(props: &[Prop]) -> Self {
        let text = |name| get(props, name).unwrap_or_default().to_owned();
        let files = get(props, "files").unwrap_or_default().lines();
        let files = files.filter_map(|line| {
            let (what, path) = line.split_once('\t')?;
            let (what, path) = (what.to_owned(), path.to_owned());
            Some(File { what, path })
        });
        let same = get(props, "same").unwrap_or_default();
        Self {
            file: text("file"),
            found: text("found"),
            theme: text("theme"),
            files: files.collect(),
            same: same.split_whitespace().map(str::to_owned).collect(),
        }
    }
}

/// What to do with a picture once it is there
enum Use {
    Copy(String),
    Save(PathBuf),
    /// With this name
    Share(String, String),
}

/// What was asked for
enum Asked {
    /// A set, and the version of the icons then
    Icons(Set, String),
    About(String),
    Picture(Use),
    Open,
}

enum Content {
    Text(String),
    Picture(Vec<u8>),
}

/// What was copied from here
struct Copied {
    id: String,
    seat: String,
    /// Which button did it, and for which icon
    by: (&'static str, String),
    content: Content,
}

/// What the main loop gets to do
enum Message {
    Commands(Vec<Command>),
    Folder(PathBuf, io::Result<folder::Found>),
    End,
}

struct App {
    out: SharedOut,
    sender: Sender<Message>,
    is_open: bool,
    width: f64,
    /// The object of the icon daemon, and the version of what it knows
    service: Option<(String, String)>,
    opener: Option<String>,
    explorer: Option<String>,
    catalog: Catalog,
    /// How many lists are still to come
    missing: usize,
    choice: Choice,
    text: String,
    /// The number of the text field for it. An empty one is a new one.
    find: usize,
    /// Places in the catalog of those in the grid
    shown: Vec<usize>,
    /// The whole name of the icon that is selected
    chosen: Option<String>,
    about: Option<About>,
    /// The place in `SIZES`
    size: usize,
    /// How large a picture to copy or save is, and whether it has the accent color
    picture_size: u32,
    has_accent: bool,
    /// What the picture is that a dialog asks a place for
    saving: Vec<Prop>,
    /// The folder that is open
    folder: Option<PathBuf>,
    place: Place,
    has_details: bool,
    side_range: (usize, usize),
    range: (usize, usize),
    asked: HashMap<u64, Asked>,
    next: u64,
    copied: Option<Copied>,
    parts: draw::Places,
}

/// What an answer has in a file, or in base64
fn data_of(props: &[Prop]) -> Option<Vec<u8>> {
    if let Some(data) = get(props, "data") {
        return BASE64.decode(data).ok();
    }
    byo::memory::read(get(props, "path")?, MOST).ok()
}

/// An ID that says which icon it is
fn id_for(name: &str) -> String {
    let mut id = String::new();
    for c in name.chars() {
        match c.is_ascii_alphanumeric() {
            true => id.push(c.to_ascii_lowercase()),
            false if !id.is_empty() && !id.ends_with('-') => id.push('-'),
            false => {}
        }
    }
    let id = id.trim_end_matches('-');
    match id.starts_with(|c: char| c.is_ascii_alphabetic()) {
        true => id.to_owned(),
        false => format!("icon-{id}").trim_end_matches('-').to_owned(),
    }
}

impl App {
    fn new(out: SharedOut, sender: Sender<Message>) -> Self {
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe_many(&["icons", "opener", "application", "clipboard"])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        Self {
            out,
            sender,
            is_open: false,
            width: 0.0,
            service: None,
            opener: None,
            explorer: None,
            catalog: Catalog::default(),
            missing: 0,
            choice: Choice::set(Set::Symbols),
            text: String::new(),
            find: 0,
            shown: Vec::new(),
            chosen: None,
            about: None,
            size: USUAL,
            picture_size: 128,
            has_accent: false,
            saving: Vec::new(),
            folder: None,
            place: Place::Grid,
            has_details: true,
            side_range: (0, 0),
            range: (0, 0),
            asked: HashMap::new(),
            next: 0,
            copied: None,
            parts: draw::Places::default(),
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
        self.draw();
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
        }
    }

    /// Everything in another language
    fn translate(&mut self) {
        self.catalog.translate();
        if self.is_open {
            let title = [val("title", tr_now!(NAME))];
            self.page(|page| page.patch("app-window", "w", &title));
            self.draw();
        }
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    /// Whether the details are next to the others
    fn is_wide(&self) -> bool {
        self.width <= 0.0 || self.width >= draw::WIDE
    }

    fn is_seen(&self, place: Place) -> bool {
        match place {
            Place::Details if self.is_wide() => self.has_details,
            _ if self.is_wide() => true,
            Place::Side if !self.is_narrow() => true,
            // There always is something.
            Place::Grid if !self.is_narrow() => self.place != Place::Details,
            _ => self.place == place,
        }
    }

    fn icon(&self) -> Option<&Icon> {
        self.catalog.by_name(self.chosen.as_deref()?)
    }

    fn note(&self, title: &str, body: &str) {
        let note = [
            val("app", tr_now!(NAME)),
            val("app-id", APP),
            val("summary", title),
            val("body", body),
            flag("transient"),
        ];
        self.page(|page| page.put("notification", "note", &note));
    }

    fn request(&mut self, kind: &str, target: &str, props: &[Prop], asked: Asked) {
        self.next += 1;
        let seq = self.next;
        self.asked.insert(seq, asked);
        self.out.batch(|em| em.request(kind, seq, target, props));
    }

    fn ask(&mut self, kind: &str, props: &[Prop], asked: Asked) {
        if let Some((service, _)) = self.service.clone() {
            self.request(kind, &service, props, asked);
        }
    }

    /// Ask for all lists again.
    fn load(&mut self) {
        let Some((_, version)) = self.service.clone() else {
            return;
        };
        self.missing = ASKED.len();
        for set in ASKED {
            let props = [val("set", set.key())];
            self.ask("icons", &props, Asked::Icons(set, version.clone()));
        }
    }

    fn load_about(&mut self) {
        let name = self.icon().filter(|i| i.set != Set::Files);
        if let Some(name) = name.map(Icon::full) {
            self.ask("icon", &[val("name", &*name)], Asked::About(name));
        }
    }

    /// Work out what is shown, after something has changed, and show it.
    fn refresh(&mut self) {
        if self.missing == 0 && self.catalog.row_of(&self.choice).is_none() {
            let set = self.choice.set.filter(|set| self.catalog.has(*set));
            self.choice = set.map_or(Choice::all(), Choice::set);
        }
        let shown = self.catalog.find(&self.choice, &self.text);
        let is_other = shown != self.shown;
        self.shown = shown;
        if self.missing == 0 && self.icon().is_none() {
            self.chosen = None;
            self.about = None;
        }
        self.draw();
        if is_other && self.is_open && !self.shown.is_empty() {
            let at = self.at().unwrap_or(0).to_string();
            self.page(|page| page.message("reveal", "grid", &[val("index", at)]));
        }
    }

    /// Where the chosen one is in the grid
    fn at(&self) -> Option<usize> {
        let place = self.catalog.place(self.chosen.as_deref()?)?;
        self.shown.iter().position(|at| *at == place)
    }

    fn choose(&mut self, full: Option<String>) {
        if self.chosen != full {
            self.chosen = full;
            self.about = None;
            self.load_about();
        }
        self.draw();
    }

    /// Show one that may be somewhere else than what is in the grid now.
    fn go_to(&mut self, full: &str) {
        let Some(at) = self.catalog.place(full) else {
            return;
        };
        if !self.shown.contains(&at) {
            let set = self.catalog.get(at).map(|i| i.set);
            self.choice = set.map_or(Choice::all(), Choice::set);
            self.clear_search();
        }
        self.choose(Some(full.to_owned()));
        self.refresh();
        if let Some(at) = self.at() {
            let at = [val("selected", at.to_string())];
            self.page(|page| page.message("select", "grid", &at));
        }
    }

    /// The icon that is chosen, or else what the grid has. A folder that was opened has no address, as it is only a place
    /// on this computer.
    fn route(&self) -> String {
        if let Some(icon) = self.icon().filter(|i| i.set != Set::Files) {
            return routes::of(["icons", &icon.full()]);
        }
        match (self.choice.set, &self.choice.group) {
            (None, _) => routes::of(["all"]),
            (Some(Set::Files), _) => "/".to_owned(),
            (Some(set), group) => {
                routes::of(["sets", set.key()].into_iter().chain(group.as_deref()))
            }
        }
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn navigate(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let set = |key: &str| ASKED.into_iter().find(|s| s.key() == key);
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let choice = match parts.as_slice() {
            ["icons", full] => {
                let place = self.catalog.place(full);
                let place = place.and_then(|at| self.catalog.get(at));
                if place.is_none_or(|i| i.set == Set::Files) {
                    return false;
                }
                self.place = Place::Details;
                self.go_to(full);
                return true;
            }
            [] => Some(Choice::set(Set::Symbols)),
            ["all"] => Some(Choice::all()),
            ["sets", key] => set(key).map(Choice::set),
            ["sets", key, group] => set(key).map(|set| Choice {
                set: Some(set),
                group: Some((*group).to_owned()),
            }),
            _ => None,
        };
        let Some(choice) = choice.filter(|c| self.catalog.row_of(c).is_some()) else {
            return false;
        };
        self.choice = choice;
        self.clear_search();
        self.chosen = None;
        self.about = None;
        self.place = Place::Grid;
        self.refresh();
        true
    }

    fn clear_search(&mut self) {
        if !self.text.is_empty() {
            self.text.clear();
            self.find += 1;
        }
    }

    fn field(&self) -> String {
        format!("find-{}", self.find)
    }

    /// Something that a program can use as it is
    fn line(&self, icon: &Icon) -> String {
        let mut names = icon.full();
        // Not every computer has all sets.
        if matches!(icon.set, Set::Symbols | Set::Theme) {
            let own = icon.set.key();
            let others = equivalents::of(&names);
            if let Some(other) = others.iter().find(|o| !o.starts_with(own)) {
                names = format!("{names} {other}");
            }
        }
        let props = [val("name", names), val("size", PASTED)];
        let mut line = Vec::new();
        let result = Emitter::new(&mut line).upsert("icon", &id_for(&icon.name), &props);
        result.expect("there is memory");
        String::from_utf8_lossy(&line).trim().to_owned()
    }

    fn copy(&mut self, by: &'static str, seat: &str) {
        let Some(icon) = self.icon() else {
            return;
        };
        let text = match by {
            "line" => self.line(icon),
            _ => icon.full(),
        };
        let name = icon.full();
        self.put_copied((by, name), Content::Text(text), seat);
    }

    fn put_copied(&mut self, by: (&'static str, String), content: Content, seat: &str) {
        self.uncopy();
        self.next += 1;
        let id = format!("copied-{}", self.next);
        let kind = match content {
            Content::Text(_) => TEXT,
            Content::Picture(_) => PNG,
        };
        let mut props = vec![val("seat", seat), val("types", kind)];
        if kind == PNG {
            props.push(val("name", format!("{}.png", self.file_name(&by.1))));
        }
        self.page(|page| page.put("clipboard", &id, &props));
        let seat = seat.to_owned();
        self.copied = Some(Copied {
            id,
            seat,
            by,
            content,
        });
        self.draw();
    }

    fn uncopy(&mut self) {
        if let Some(old) = self.copied.take() {
            self.page(|page| page.remove("clipboard", &old.id));
        }
    }

    /// The answer to `?paste`
    fn paste(&self, id: &str, props: &[Prop]) -> Vec<Prop> {
        let error = |error: &str| vec![val("error", error)];
        let is_it = |c: &&Copied| id.rsplit(':').next() == Some(&*c.id);
        let Some(copied) = self.copied.as_ref().filter(is_it) else {
            return error("failed");
        };
        let kind = match copied.content {
            Content::Text(_) => TEXT,
            Content::Picture(_) => PNG,
        };
        let wanted = get(props, "type").unwrap_or("*/*");
        if byo::mime::choose(&[kind], wanted).is_none() {
            return error("no-such-type");
        }
        let data = match &copied.content {
            Content::Text(text) => return vec![val("type", kind), val("text", &**text)],
            Content::Picture(data) => data,
        };
        if data.len() < 32 << 10 || has(props, "inline") {
            return vec![val("type", kind), val("data", BASE64.encode(data))];
        }
        let file = byo::memory::anonymous().and_then(|mut file| {
            file.write_all(data)?;
            Ok(file)
        });
        let Ok(file) = file else {
            return error("failed");
        };
        let path = byo::memory::path_of(&file);
        // They open it at once.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(5));
            drop(file);
        });
        vec![val("type", kind), val("path", path)]
    }

    /// A name for a picture of an icon
    fn file_name(&self, full: &str) -> String {
        let name = full.split_once(':').map_or(full, |(_, name)| name);
        name.replace('/', "-")
    }

    /// What the picture is that can be copied and saved now
    fn picture(&self) -> Vec<Prop> {
        let Some(icon) = self.icon() else {
            return Vec::new();
        };
        let size = self.picture_size.to_string();
        let mut props = vec![val("name", icon.full()), val("size", size)];
        props.extend(self.has_accent.then(|| flag("accent")));
        props
    }

    fn ask_where(&mut self) {
        let Some(name) = self.icon().map(Icon::full) else {
            return;
        };
        self.saving = self.picture();
        let props = [
            val("parent", "w"),
            val("mode", "save"),
            val("title", tr!("Save Image")),
            val("name", format!("{}.png", self.file_name(&name))),
            val("filters", "PNG:*.png"),
        ];
        self.page(|page| page.put("file-dialog", "save", &props));
    }

    /// The picture as it would be saved, or the file if there is no other
    fn share(&mut self, seat: &str) {
        if !self.can("copy-picture") {
            let paths = self.file().map(|f| vec![val("paths", f)]);
            return self.page(|page| {
                if let Some(paths) = paths {
                    share::ask("share", "w", paths, seat, page);
                }
            });
        }
        let Some(name) = self.icon().map(Icon::full) else {
            return;
        };
        let name = format!("{}.png", self.file_name(&name));
        let to = Use::Share(name, seat.to_owned());
        self.ask("picture", &self.picture(), Asked::Picture(to));
    }

    fn ask_folder(&mut self) {
        let props = [
            val("parent", "w"),
            val("mode", "folder"),
            val("title", tr!("Open Folder")),
        ];
        self.page(|page| page.put("file-dialog", "folder", &props));
    }

    fn ask_file(&mut self) {
        let props = [
            val("parent", "w"),
            val("mode", "open"),
            val("title", tr!("Open Image")),
            val("filters", format!("{}:{}", tr!("Images"), folder::FILTERS)),
        ];
        self.page(|page| page.put("file-dialog", "file", &props));
    }

    /// Look for pictures somewhere. That can take a while, on a slow disk.
    fn read(&mut self, path: PathBuf) {
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let found = folder::read(&path);
            // Nobody is there any more if this fails.
            let _ = sender.send(Message::Folder(path, found));
        });
    }

    fn read_folder(&mut self, path: &Path, found: io::Result<folder::Found>) {
        let found = match found {
            Ok(found) => found,
            Err(e) => {
                let name = path.to_string_lossy();
                return self.note(tr!("Couldn’t open the folder"), &format!("{name}: {e}"));
            }
        };
        if found.icons.is_empty() {
            let name = found.folder.to_string_lossy();
            return self.note(tr!("No images found"), &name);
        }
        if found.is_cut {
            let count = found.icons.len();
            self.note(
                tr!("This folder is very large"),
                &trn!(
                    "Only {count} image is shown.",
                    "Only {count} images are shown.",
                    count
                ),
            );
        }
        self.folder = Some(found.folder);
        self.catalog.replace(Set::Files, found.icons);
        self.choice = Choice::set(Set::Files);
        self.place = Place::Grid;
        if let Some(chosen) = found.chosen {
            self.choose(Some(chosen));
        }
        self.refresh();
    }

    /// The file that the chosen one is from
    fn file(&self) -> Option<&str> {
        let icon = self.icon()?;
        match icon.set {
            Set::Files => Some(&icon.name),
            _ => {
                let about = self.about.as_ref()?;
                (!about.file.is_empty()).then_some(&*about.file)
            }
        }
    }

    fn show_file(&mut self) {
        let Some(file) = self.file().map(str::to_owned) else {
            return;
        };
        match (self.explorer.clone(), self.opener.clone()) {
            (Some(app), _) => {
                self.request("launch", &app, &[val("paths", file)], Asked::Open);
            }
            (None, Some(opener)) => {
                let folder = Path::new(&file).parent().unwrap_or(Path::new("/"));
                let folder = [val("paths", folder.to_string_lossy())];
                self.request("open", &opener, &folder, Asked::Open);
            }
            _ => self.note(
                tr!("Couldn’t show the file"),
                tr!("No app can open folders."),
            ),
        }
    }

    /// Whether something can be done now, for menus and buttons
    fn can(&self, name: &str) -> bool {
        let icon = self.icon();
        match name {
            "copy-name" | "details" => icon.is_some() || (name == "details" && self.is_wide()),
            "copy-line" => icon.is_some_and(|i| i.set != Set::Files),
            // The daemon has no pictures of apps, and files are there already.
            "copy-picture" | "save" => {
                self.service.is_some()
                    && icon.is_some_and(|i| !matches!(i.set, Set::Files | Set::Apps))
            }
            "share" => self.can("copy-picture") || self.file().is_some(),
            "show" => self.file().is_some(),
            "larger" => self.size + 1 < SIZES.len(),
            "smaller" => self.size > 0,
            "usual" => self.size != USUAL,
            "back" => match self.place {
                Place::Details => !self.is_wide(),
                Place::Grid => self.is_narrow(),
                Place::Side => false,
            },
            _ => true,
        }
    }

    /// Something from the menu or a button. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !self.can(name) {
            return false;
        }
        match name {
            "folder" => self.ask_folder(),
            "file" => self.ask_file(),
            "save" => self.ask_where(),
            "show" => self.show_file(),
            "copy-name" => self.copy("name", seat),
            "copy-line" => self.copy("line", seat),
            "copy-picture" => {
                let props = self.picture();
                let picture = Asked::Picture(Use::Copy(seat.to_owned()));
                self.ask("picture", &props, picture);
            }
            "share" => self.share(seat),
            "find" => {
                if !self.is_seen(Place::Side) {
                    self.place = Place::Side;
                    self.draw();
                }
                self.page(|page| page.focus(&self.field(), seat));
            }
            "larger" => self.resize(self.size + 1),
            "smaller" => self.resize(self.size - 1),
            "usual" => self.resize(USUAL),
            "details" => {
                match self.is_wide() {
                    true => self.has_details = !self.has_details,
                    false if self.place == Place::Details => self.place = Place::Grid,
                    false => self.place = Place::Details,
                }
                self.draw();
            }
            "results" => {
                self.place = Place::Grid;
                self.draw();
            }
            "back" => {
                self.place = match self.place {
                    Place::Details => Place::Grid,
                    _ => Place::Side,
                };
                self.draw();
            }
            "toolbar" => {
                let props = [val("seat", seat)];
                self.page(|page| page.message("customize", "bar-top", &props));
            }
            "close" => self.close(),
            _ => return false,
        }
        true
    }

    fn resize(&mut self, size: usize) {
        self.size = size;
        self.draw();
        if let Some(at) = self.at() {
            self.page(|page| page.message("reveal", "grid", &[val("index", at.to_string())]));
        }
    }

    fn close(&mut self) {
        self.is_open = false;
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
        self.parts = draw::Places::default();
    }

    fn answer(&mut self, asked: Asked, props: &[Prop]) {
        let error = get(props, "error");
        match asked {
            Asked::Icons(set, version) => self.read_set(set, version, props),
            Asked::About(name) => {
                if self.chosen.as_ref() == Some(&name) {
                    // Without a file, there is nothing to say about where it is from.
                    self.about = Some(About::read(props));
                    self.draw();
                }
            }
            Asked::Picture(to) => {
                let data = data_of(props).filter(|_| error.is_none());
                match (data, to) {
                    (Some(data), Use::Copy(seat)) => {
                        let name = self.chosen.clone().unwrap_or_default();
                        self.put_copied(("picture", name), Content::Picture(data), &seat);
                    }
                    (Some(data), Use::Save(path)) => {
                        if let Err(e) = byo_kit::files::write(&path, &data) {
                            self.note(tr!("Couldn’t save the image"), &e.to_string());
                        }
                    }
                    (Some(data), Use::Share(name, seat)) => match share::data(&data, &name, PNG) {
                        Ok(what) => {
                            self.page(|page| share::ask("share", "w", what, &seat, page));
                        }
                        Err(e) => self.note(tr!("Couldn’t share the image"), &e.to_string()),
                    },
                    (None, _) => {
                        self.note(
                            tr!("Couldn’t create the image"),
                            tr!("The icon service didn’t provide an image."),
                        );
                    }
                }
            }
            Asked::Open => {
                if let Some(error) = error {
                    self.note(tr!("Couldn’t show the file"), error);
                }
            }
        }
    }

    fn read_set(&mut self, set: Set, version: String, props: &[Prop]) {
        let current = self.service.as_ref().map(|(_, version)| version);
        if current != Some(&version) {
            return;
        }
        let text = match get(props, "text") {
            Some(text) => Some(text.to_owned()),
            None => data_of(props).and_then(|data| String::from_utf8(data).ok()),
        };
        // It is on another computer, so its files can't be opened here.
        if text.is_none() && has(props, "path") {
            let props = [val("set", set.key()), flag("inline")];
            return self.ask("icons", &props, Asked::Icons(set, version));
        }
        let themes = get(props, "themes").unwrap_or_default().lines();
        let themes = themes.map(str::to_owned).collect();
        self.catalog.read(set, &text.unwrap_or_default(), themes);
        self.missing = self.missing.saturating_sub(1);
        if self.icon().is_some_and(|i| i.set == set) {
            self.load_about();
        }
        self.refresh();
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let at = |name| number(props, name).unwrap_or(0.0) as usize;
        let range = (at("first"), at("last") + 1);
        let selected = || get(props, "selected").and_then(|s| s.parse::<usize>().ok());
        let path = get(props, "paths").unwrap_or_default().lines().next();
        match (id, kind) {
            ("main", "open") => {
                self.open();
                if let Some(path) = path {
                    self.read(path.into());
                }
            }
            ("main", "activate") => self.open(),
            ("note", "close") => self.page(|page| page.remove("notification", "note")),
            ("w", "close") => self.close(),
            ("w", "configure") => {
                self.page(|page| page.resize("w", props));
            }
            ("w", "activate") => {
                let place = match self.shown.is_empty() || !self.is_seen(Place::Grid) {
                    true => "body",
                    false => "grid",
                };
                self.page(|page| page.focus(place, seat));
            }
            ("body", "keydown") => return self.key(props, seat),
            ("split", "navigate") => return self.navigate(get(props, "route").unwrap_or_default()),
            ("split" | "pages", "back") => return self.act("back", seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("save" | "folder" | "file", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                let picture = std::mem::take(&mut self.saving);
                match path.filter(|_| kind == "select").map(PathBuf::from) {
                    Some(path) if id == "save" => {
                        self.ask("picture", &picture, Asked::Picture(Use::Save(path)));
                    }
                    Some(path) => self.read(path),
                    None => {}
                }
            }
            ("rows", "range") => {
                self.side_range = range;
                self.draw();
            }
            ("rows", "select") => {
                let row = selected().and_then(|i| self.catalog.rows().get(i));
                if let Some(choice) = row.map(|r| r.choice.clone()) {
                    self.choice = choice;
                    self.place = Place::Grid;
                    self.refresh();
                }
            }
            ("grid", "range") => {
                self.range = range;
                self.draw();
            }
            ("grid", "select") => {
                let icon = selected().and_then(|i| self.shown.get(i));
                let icon = icon.and_then(|at| self.catalog.get(*at));
                let full = icon.map(Icon::full);
                self.choose(full);
            }
            ("grid", "open") => {
                let icon = self.shown.get(at("index"));
                let icon = icon.and_then(|at| self.catalog.get(*at));
                self.chosen = icon.map(Icon::full);
                self.about = None;
                self.load_about();
                self.has_details = true;
                self.place = Place::Details;
                self.draw();
            }
            ("middle", "pointerdown") => {
                if get(props, "button") != Some("2") || self.icon().is_none() {
                    return false;
                }
                self.page(|page| draw::popup(self, props, page));
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("picture-size", "change") => {
                self.picture_size = value.parse().unwrap_or(self.picture_size);
                self.draw();
            }
            ("picture-accent", "change") => {
                self.has_accent = get(props, "checked") == Some("true");
                self.draw();
            }
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "tb" | "menu" | "pop", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                (Some(("find", _)), "input" | "change") if id == self.field() => {
                    if value != self.text {
                        value.clone_into(&mut self.text);
                        self.refresh();
                    }
                    if has(props, "entered") {
                        self.place = Place::Grid;
                        self.draw();
                        self.page(|page| page.focus("grid", seat));
                    }
                }
                (Some(("to", i)), "press") => {
                    let other = self.icon().and_then(|icon| {
                        let mut all = self.catalog.equivalents(icon).into_iter();
                        Some(all.nth(i.parse().ok()?)?.0)
                    });
                    if let Some(other) = other {
                        self.go_to(&other);
                    }
                }
                _ => return false,
            },
        }
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            return self.act(name, seat);
        }
        match get(props, "key").unwrap_or_default() {
            "Escape" if !self.text.is_empty() => {
                self.clear_search();
                self.refresh();
            }
            "Escape" => return self.act("back", seat),
            _ => return false,
        }
        true
    }

    fn learn(&mut self, id: &str, props: &[Prop]) {
        let version = get(props, "version").unwrap_or_default();
        let service = (id.to_owned(), version.to_owned());
        if let Some(theme) = get(props, "theme") {
            theme.clone_into(&mut self.catalog.theme);
        }
        if self.service.as_ref() != Some(&service) {
            self.service = Some(service);
            self.load();
        }
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(asked, &props);
                }
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let id = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let answer = match kind.as_str() {
                    "paste" => self.paste(&id, &props),
                    _ => vec![val("error", "unhandled")],
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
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
                return !(kind.as_str() == "quit" && id == "main") && self.is_open;
            }
            Command::Upsert { kind, id, props } => match &*kind {
                "icons" => self.learn(&id, &props),
                "opener" => self.opener = Some(id.to_string()),
                "application" if get(&props, "app-id") == Some(FILES) => {
                    self.explorer = Some(id.to_string());
                }
                "clipboard" => {
                    let is_other = |c: &Copied| {
                        id.rsplit(':').next() != Some(&*c.id)
                            && get(&props, "seat") == Some(&*c.seat)
                            && !has(&props, "primary")
                    };
                    if self.copied.as_ref().is_some_and(is_other) {
                        self.uncopy();
                        self.draw();
                    }
                }
                _ => {}
            },
            Command::Patch { kind, id, props } if kind == "icons" => {
                // It isn't said which props stay as they are.
                if has(&props, "version") {
                    self.learn(&id, &props);
                }
            }
            Command::Destroy { kind, .. } if kind == "icons" => {
                // What it has said stays until there is another one.
                self.service = None;
                self.draw();
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            Command::Destroy { id, .. } if self.explorer.as_deref() == Some(&*id) => {
                self.explorer = None;
            }
            _ => {}
        }
        true
    }

    /// Returns whether to go on.
    fn message(&mut self, message: Message) -> bool {
        match message {
            Message::Commands(commands) => {
                if byo_kit::formats::is_new(&commands) {
                    self.translate();
                }
                commands.into_iter().all(|c| self.command(c))
            }
            Message::Folder(path, found) => {
                self.read_folder(&path, found);
                true
            }
            Message::End => false,
        }
    }
}

/// Until its window is closed
pub fn run(io: Io, args: Vec<String>) -> i32 {
    let (sender, messages) = mpsc::channel();
    let mut app = App::new(SharedOut::new(io.output), sender.clone());
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Message::Commands(commands)))
        });
        drop(sender.send(Message::End));
    });
    app.open();
    if let Some(path) = args.first().map(PathBuf::from) {
        app.read(std::path::absolute(&path).unwrap_or(path));
    }
    while let Ok(message) = messages.recv() {
        if !app.message(message) {
            break;
        }
    }
    0
}

#[cfg(test)]
mod tests;
