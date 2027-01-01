//! What people have done with their pictures: favorites, albums, names of places, and what was changed. The pictures themselves
//! stay where they are. All of this is in small text files, see `PHOTOS.md`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use jiff::civil::Date;

use crate::look::Recipe;
use crate::scan::{Photo, as_word, from_word};
use byo_kit::{tr, tr_later};

pub type File = Arc<Path>;

#[derive(Debug, Clone, PartialEq)]
pub struct Album {
    /// What its file is called
    pub id: String,
    pub name: String,
    pub files: Vec<File>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub recipe: Recipe,
    /// Counts how often it was changed, so that nobody shows an old one
    pub version: u32,
    /// The picture with that is there.
    pub is_ready: bool,
}

/// Something that can be done and undone. Doing it returns the opposite.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Favorite(Vec<File>, bool),
    /// Put these into an album, or take them out.
    Fill(String, Vec<File>, bool),
    /// Have an album at this place, or none
    Album(usize, Box<Album>),
    NoAlbum(String),
    Rename(String, String),
    Edits(Vec<(File, Option<Recipe>)>),
    Trash(Vec<File>),
    /// From where they are in the trash, to where they were
    PutBack(Vec<(PathBuf, File)>),
}

impl Step {
    /// What taking it back is called in the menu
    pub fn undo(&self) -> &'static str {
        match self {
            Self::Favorite(..) => tr!("Undo Favorite"),
            Self::Fill(..) => tr!("Undo Album Change"),
            Self::Album(..) | Self::NoAlbum(_) => tr!("Undo Album"),
            Self::Rename(..) => tr!("Undo Rename"),
            Self::Edits(_) => tr!("Undo Edit"),
            Self::Trash(_) | Self::PutBack(_) => tr!("Undo Move to Trash"),
        }
    }

    /// What doing it again is called
    pub fn redo(&self) -> &'static str {
        match self {
            Self::Favorite(..) => tr!("Redo Favorite"),
            Self::Fill(..) => tr!("Redo Album Change"),
            Self::Album(..) | Self::NoAlbum(_) => tr!("Redo Album"),
            Self::Rename(..) => tr!("Redo Rename"),
            Self::Edits(_) => tr!("Redo Edit"),
            Self::Trash(_) | Self::PutBack(_) => tr!("Redo Move to Trash"),
        }
    }
}

#[derive(Default)]
pub struct Library {
    /// Where the files are. Nothing is written without it.
    folder: Option<PathBuf>,
    /// The oldest first
    pub photos: Vec<Photo>,
    pub favorites: HashSet<File>,
    pub albums: Vec<Album>,
    pub edits: HashMap<File, Edit>,
    /// What people call places
    pub places: Vec<((f64, f64), String)>,
}

/// The name of a folder for something that belongs to a file (FNV-1a)
fn hash(path: &Path) -> String {
    let bytes = path.as_os_str().as_encoded_bytes().iter();
    let hash = bytes.fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

impl Library {
    pub fn open(folder: PathBuf) -> Self {
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap_or_default();
        let favorites = read("favorites.txt")
            .lines()
            .filter_map(from_word)
            .collect();
        let places = read("places.txt");
        let places = places.lines().filter_map(|line| {
            let mut words = line.splitn(3, ' ');
            let mut next = || words.next();
            let spot = (next()?.parse().ok()?, next()?.parse().ok()?);
            Some((spot, next()?.to_owned()))
        });
        let places = places.collect();
        let mut library = Self {
            favorites,
            places,
            ..Self::default()
        };
        let edits = read("edits.txt");
        library.folder = Some(folder);
        for line in edits.lines() {
            let mut words = line.splitn(3, ' ');
            let path = words.next().and_then(from_word);
            let version = words.next().and_then(|v| v.parse().ok());
            let (Some(path), Some(version)) = (path, version) else {
                continue;
            };
            let edit = Edit {
                recipe: Recipe::read(words.next().unwrap_or_default()),
                version,
                is_ready: library.made(&path).is_some_and(|made| made.is_file()),
            };
            library.edits.insert(path, edit);
        }
        library.read_albums();
        library
    }

    fn read_albums(&mut self) {
        let folder = self.folder.as_ref().map(|f| f.join("albums"));
        let entries = folder.and_then(|f| std::fs::read_dir(f).ok());
        for path in entries.into_iter().flatten().flatten().map(|e| e.path()) {
            let id = path.file_stem().and_then(|s| s.to_str());
            let is_ours = path.extension().is_some_and(|e| e == "txt");
            let (Some(id), Ok(text)) = (id, std::fs::read_to_string(&path)) else {
                continue;
            };
            if is_ours && is_id(id) {
                let name = text.lines().next().unwrap_or_default().to_owned();
                self.albums.push(Album {
                    id: id.to_owned(),
                    name,
                    files: text.lines().skip(1).filter_map(from_word).collect(),
                });
            }
        }
        let sorted = |a: &Album, b: &Album| byo_kit::find::compare_names(&a.name, &b.name);
        self.albums.sort_by(sorted);
    }

    fn save(&self, name: &str, text: &str) {
        let Some(folder) = &self.folder else { return };
        if let Err(e) = byo_kit::files::store(&folder.join(name), text) {
            tracing::error!("can't write {name}: {e}");
        }
    }

    fn save_favorites(&self) {
        let mut all: Vec<_> = self.favorites.iter().map(|p| as_word(p)).collect();
        all.sort();
        self.save("favorites.txt", &lines(all));
    }

    fn save_edits(&self) {
        let line = |(path, edit): (&File, &Edit)| {
            format!("{} {} {}", as_word(path), edit.version, edit.recipe.write())
        };
        let mut all: Vec<_> = self.edits.iter().map(line).collect();
        all.sort();
        self.save("edits.txt", &lines(all));
    }

    fn save_album(&self, album: &Album) {
        let files = album.files.iter().map(|p| as_word(p));
        let all = std::iter::once(album.name.clone()).chain(files);
        self.save(&format!("albums/{}.txt", album.id), &lines(all));
    }

    fn save_places(&self) {
        let line = |((lat, lon), name): &((f64, f64), String)| format!("{lat} {lon} {name}");
        self.save("places.txt", &lines(self.places.iter().map(line)));
    }

    /// Where the changed version of a picture is
    pub fn made(&self, path: &Path) -> Option<PathBuf> {
        let folder = self.folder.as_ref()?.join("edited").join(hash(path));
        let mut name = path.file_stem()?.to_owned();
        name.push(".jpg");
        Some(folder.join(name))
    }

    /// What is shown and shared for a picture: the changed version, or the file itself. The number is another one whenever
    /// that is different.
    pub fn shown(&self, photo: &Photo) -> (PathBuf, String) {
        let edit = self.edits.get(&photo.path).filter(|e| e.is_ready);
        match edit.and_then(|e| Some((self.made(&photo.path)?, e.version))) {
            Some((made, version)) => (made, format!("e{version}")),
            None => (photo.path.to_path_buf(), photo.modified.to_string()),
        }
    }

    pub fn album(&self, id: &str) -> Option<&Album> {
        self.albums.iter().find(|a| a.id == id)
    }

    /// The first name that is free: `Untitled Album`, `Untitled Album 2` and so on
    pub fn new_album(&self, files: Vec<File>) -> Album {
        let mut names = (1..).map(|n| match n {
            1 => tr!("Untitled Album").to_owned(),
            n => tr!("Untitled Album {n}", n),
        });
        let is_free = |name: &String| self.albums.iter().all(|a| a.name != *name);
        let mut ids = (1..).map(|n| format!("album-{n}"));
        Album {
            id: ids.find(|id| self.album(id).is_none()).unwrap_or_default(),
            name: names.find(is_free).unwrap_or_default(),
            files,
        }
    }

    /// Do something, except with the files themselves. `None` if there is nothing to do.
    pub fn apply(&mut self, step: Step) -> Option<Step> {
        match step {
            Step::Favorite(mut files, is_on) => {
                files.retain(|f| self.favorites.contains(f) != is_on);
                for file in &files {
                    match is_on {
                        true => self.favorites.insert(file.clone()),
                        false => self.favorites.remove(file),
                    };
                }
                self.save_favorites();
                (!files.is_empty()).then_some(Step::Favorite(files, !is_on))
            }
            Step::Fill(id, mut files, is_in) => {
                let album = self.albums.iter_mut().find(|a| a.id == id)?;
                let there: HashSet<File> = album.files.iter().cloned().collect();
                files.retain(|f| there.contains(f) != is_in);
                match is_in {
                    true => album.files.extend(files.iter().cloned()),
                    false => {
                        let gone: HashSet<&File> = files.iter().collect();
                        album.files.retain(|f| !gone.contains(f));
                    }
                }
                self.save_album(self.album(&id)?);
                (!files.is_empty()).then_some(Step::Fill(id, files, !is_in))
            }
            Step::Album(at, album) => {
                self.save_album(&album);
                let id = album.id.clone();
                self.albums.insert(at.min(self.albums.len()), *album);
                Some(Step::NoAlbum(id))
            }
            Step::NoAlbum(id) => {
                let at = self.albums.iter().position(|a| a.id == id)?;
                if let Some(folder) = self.folder.as_ref().filter(|_| is_id(&id)) {
                    let _ = std::fs::remove_file(folder.join(format!("albums/{id}.txt")));
                }
                Some(Step::Album(at, Box::new(self.albums.remove(at))))
            }
            Step::Rename(id, name) => {
                let name = name.trim().replace(char::is_control, " ");
                let album = self.albums.iter_mut().find(|a| a.id == id)?;
                if name.is_empty() || album.name == name {
                    return None;
                }
                let old = std::mem::replace(&mut album.name, name);
                self.save_album(self.album(&id)?);
                Some(Step::Rename(id, old))
            }
            Step::Edits(edits) => {
                let mut old = Vec::new();
                for (file, recipe) in edits {
                    let recipe = recipe.filter(|r| !r.is_nothing());
                    let last = self.edits.get(&file);
                    let before = last.map(|e| e.recipe);
                    if before == recipe {
                        continue;
                    }
                    match recipe {
                        Some(recipe) => {
                            let edit = Edit {
                                recipe,
                                // Thumbnails of older ones can still be somewhere.
                                version: last.map_or_else(now, |e| e.version + 1),
                                is_ready: false,
                            };
                            self.edits.insert(file.clone(), edit);
                        }
                        None => {
                            self.edits.remove(&file);
                            // It is only a copy that we have made.
                            if let Some(folder) = self.made(&file).and_then(parent) {
                                let _ = std::fs::remove_dir_all(folder);
                            }
                        }
                    }
                    old.push((file, before));
                }
                self.save_edits();
                (!old.is_empty()).then_some(Step::Edits(old))
            }
            Step::Trash(_) | Step::PutBack(_) => None,
        }
    }

    /// What isn't drawn yet, such as after a crash
    pub fn unmade(&self) -> Vec<File> {
        let all = self.edits.iter().filter(|(_, e)| !e.is_ready);
        all.map(|(file, _)| file.clone()).collect()
    }

    /// Give a place a name, or take that away.
    pub fn name_place(&mut self, spot: (f64, f64), others: &[(f64, f64)], name: &str) {
        self.places.retain(|(place, _)| !others.contains(place));
        let name = name.trim().replace(char::is_control, " ");
        if !name.is_empty() {
            self.places.push((spot, name));
        }
        self.save_places();
    }

    /// The same for all of a group, as one of [`by_place`]
    pub fn name_group(&mut self, group: &Group, name: &str) {
        let spots = group
            .members
            .iter()
            .filter_map(|m| self.photos.get(*m)?.spot);
        let there: HashSet<_> = spots.clone().map(square).collect();
        // It belongs to where one of them is, so that it surely is in the place.
        let Some(spot) = spots.min_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
        else {
            return;
        };
        let spots = self.places.iter().map(|(spot, _)| *spot);
        let others: Vec<_> = spots.filter(|s| there.contains(&square(*s))).collect();
        self.name_place(spot, &others, name);
    }

    /// Have other pictures. Those that were only moved keep all that is known about them.
    pub fn replace(&mut self, photos: Vec<Photo>) {
        let old = std::mem::replace(&mut self.photos, photos);
        let stamps: HashMap<&File, _> = old
            .iter()
            .map(|p| (&p.path, (p.size, p.modified)))
            .collect();
        for photo in &self.photos {
            let is_other = stamps
                .get(&photo.path)
                .is_some_and(|s| *s != (photo.size, photo.modified));
            if is_other && let Some(edit) = self.edits.get_mut(&photo.path) {
                // Another program has changed the file, so it is drawn again from that.
                edit.is_ready = false;
                edit.version = now().max(edit.version + 1);
            }
        }
        let there: HashSet<&File> = self.photos.iter().map(|p| &p.path).collect();
        let is_marked = |f: &File| {
            self.favorites.contains(f)
                || self.edits.contains_key(f)
                || self.albums.iter().any(|a| a.files.contains(f))
        };
        let gone = old
            .iter()
            .filter(|p| !there.contains(&p.path) && is_marked(&p.path));
        let gone: Vec<_> = gone.collect();
        if gone.is_empty() {
            return;
        }
        let before: HashSet<&File> = old.iter().map(|p| &p.path).collect();
        let new = self.photos.iter().filter(|p| !before.contains(&p.path));
        let mut found: HashMap<(u64, i64), Vec<&Photo>> = HashMap::new();
        for photo in new {
            found
                .entry((photo.size, photo.modified))
                .or_default()
                .push(photo);
        }
        let to = |p: &Photo| match &**found.get(&(p.size, p.modified))? {
            // If there are several, nobody knows which one it is.
            [one] if one.taken == p.taken => Some((p.path.clone(), one.path.clone())),
            _ => None,
        };
        let moved: HashMap<File, File> = gone.into_iter().filter_map(to).collect();
        if !moved.is_empty() {
            self.follow(&moved);
        }
    }

    fn follow(&mut self, moved: &HashMap<File, File>) {
        let new = |file: &File| moved.get(file).unwrap_or(file).clone();
        self.favorites = self.favorites.iter().map(new).collect();
        for album in &mut self.albums {
            album.files = album.files.iter().map(new).collect();
        }
        for (from, to) in moved {
            if let Some(mut edit) = self.edits.remove(from) {
                // It is drawn again in its new place.
                if let Some(folder) = self.made(from).and_then(parent) {
                    let _ = std::fs::remove_dir_all(folder);
                }
                edit.is_ready = false;
                self.edits.insert(to.clone(), edit);
            }
        }
        self.save_favorites();
        self.save_edits();
        self.albums.iter().for_each(|a| self.save_album(a));
    }
}

fn parent(path: PathBuf) -> Option<PathBuf> {
    path.parent().map(Path::to_path_buf)
}

/// Versions begin with the time, so that one that was taken back and made again has another one.
fn now() -> u32 {
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    time.map_or(1, |t| (t.as_secs() % 1_000_000_000) as u32)
}

/// Only what we have made can be the name of a file.
fn is_id(id: &str) -> bool {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    !id.is_empty() && id.chars().all(is_fine)
}

fn lines(all: impl IntoIterator<Item = String>) -> String {
    all.into_iter().map(|line| line + "\n").collect()
}

// -- Groups ---------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Years,
    Months,
    Days,
    All,
}

pub const LEVELS: [(Level, &str, &str); 4] = [
    (Level::Years, "years", tr_later!("Years")),
    (Level::Months, "months", tr_later!("Months")),
    (Level::Days, "days", tr_later!("Days")),
    (Level::All, "photos", tr_later!("All Photos")),
];

impl Level {
    /// The first day of what a picture is in
    pub fn start(self, photo: &Photo) -> Date {
        let day = photo.taken.date();
        match self {
            Self::Years => day.first_of_year(),
            Self::Months => day.first_of_month(),
            Self::Days | Self::All => day,
        }
    }
}

/// Pictures that belong together, by their places in a list of photos
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub members: Vec<usize>,
    /// Where it is, for places
    pub spot: Option<(f64, f64)>,
    /// If someone has given it one
    pub name: String,
}

/// Those of one year, month or day each. `all` has to be in order.
pub fn by_time(photos: &[Photo], all: &[usize], level: Level) -> Vec<Group> {
    let groups = all.chunk_by(|a, b| level.start(&photos[*a]) == level.start(&photos[*b]));
    let group = |members: &[usize]| Group {
        members: members.to_vec(),
        spot: None,
        name: String::new(),
    };
    groups.map(group).collect()
}

/// How large the squares are that pictures of one place are in, in degrees: about 2 km
const SQUARE: f64 = 0.02;

fn square((lat, lon): (f64, f64)) -> (i32, i32) {
    // Those next to a pole don't matter.
    ((lat / SQUARE).floor() as i32, (lon / SQUARE).floor() as i32)
}

/// Those that were taken close to each other. The places with the most pictures come first.
pub fn by_place(photos: &[Photo], all: &[usize], names: &[((f64, f64), String)]) -> Vec<Group> {
    let mut squares: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    let mut order = Vec::new();
    for at in all {
        if let Some(spot) = photos[*at].spot {
            let members = squares.entry(square(spot)).or_default();
            if members.is_empty() {
                order.push(square(spot));
            }
            members.push(*at);
        }
    }
    let mut groups = Vec::new();
    for start in order {
        let (mut members, mut there, mut next) = (Vec::new(), HashSet::new(), vec![start]);
        while let Some((x, y)) = next.pop() {
            let Some(found) = squares.remove(&(x, y)) else {
                continue;
            };
            members.extend(found);
            there.insert((x, y));
            for (dx, dy) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (dx, dy))) {
                next.push((x + dx, y + dy));
            }
        }
        if members.is_empty() {
            continue;
        }
        members.sort_unstable();
        let spots = members.iter().filter_map(|m| photos[*m].spot);
        let sum = spots.fold((0.0, 0.0), |sum, spot| (sum.0 + spot.0, sum.1 + spot.1));
        let count = members.len() as f64;
        let name = names
            .iter()
            .find(|(spot, _)| there.contains(&square(*spot)));
        groups.push(Group {
            members,
            spot: Some((sum.0 / count, sum.1 / count)),
            name: name.map(|(_, name)| name.clone()).unwrap_or_default(),
        });
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.members.len()));
    groups
}

/// The picture that stands for a group: a favorite, or else the first that isn't a video
pub fn cover(photos: &[Photo], members: &[usize], favorites: &HashSet<File>) -> Option<usize> {
    let favorite = members
        .iter()
        .find(|m| favorites.contains(&photos[**m].path));
    let picture = || members.iter().find(|m| !photos[**m].is_video);
    favorite.or_else(picture).or(members.first()).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::tests::{Folder, photo};

    fn file(path: &str) -> File {
        Path::new(path).into()
    }

    /// Do it, undo it, and do it again.
    fn there_and_back(library: &mut Library, step: Step) {
        let state = |l: &Library| (l.favorites.clone(), l.albums.clone(), l.edits.len());
        let before = state(library);
        let undo = library.apply(step).unwrap();
        let after = state(library);
        assert_ne!(before, after);
        let redo = library.apply(undo).unwrap();
        assert_eq!(state(library), before);
        library.apply(redo).unwrap();
        assert_eq!(state(library), after);
    }

    #[test]
    fn steps_and_files() {
        let folder = Folder::new("library");
        let mut library = Library::open(folder.0.clone());
        let files = vec![file("/a b.jpg"), file("/c.jpg")];
        there_and_back(&mut library, Step::Favorite(files.clone(), true));
        assert_eq!(library.apply(Step::Favorite(files.clone(), true)), None);
        let album = library.new_album(vec![files[0].clone()]);
        assert_eq!((&*album.id, &*album.name), ("album-1", "Untitled Album"));
        there_and_back(&mut library, Step::Album(0, Box::new(album)));
        assert_eq!(library.new_album(Vec::new()).name, "Untitled Album 2");
        there_and_back(
            &mut library,
            Step::Fill("album-1".into(), files.clone(), true),
        );
        there_and_back(
            &mut library,
            Step::Rename("album-1".into(), " Lisbon\n".into()),
        );
        assert_eq!(
            library.apply(Step::Rename("album-1".into(), " ".into())),
            None
        );
        let recipe = Recipe {
            turns: 1,
            ..Recipe::default()
        };
        there_and_back(
            &mut library,
            Step::Edits(vec![(files[1].clone(), Some(recipe))]),
        );
        library.name_place((1.5, 2.5), &[], "Home");
        library.name_place((1.25, 2.5), &[(1.5, 2.5)], "The Office");

        // All of it is there the next time.
        let again = Library::open(folder.0.clone());
        assert_eq!(again.favorites, library.favorites);
        assert_eq!(again.albums, library.albums);
        assert_eq!(again.albums[0].name, "Lisbon");
        assert_eq!(again.edits, library.edits);
        assert_eq!(again.places, [((1.25, 2.5), "The Office".to_owned())]);
        assert_eq!(again.unmade(), [files[1].clone()]);

        // The changed version is shown once it is there.
        let photo = photo("/c.jpg", "2024-01-01T00:00:00");
        assert_eq!(again.shown(&photo).0, Path::new("/c.jpg"));
        let made = again.made(&photo.path).unwrap();
        folder.write(
            made.strip_prefix(&folder.0).unwrap().to_str().unwrap(),
            b"x",
        );
        let mut again = Library::open(folder.0.clone());
        assert_eq!(again.shown(&photo).0, made);
        // Going back to the original removes it, and only it.
        let steps = again.apply(Step::Edits(vec![(photo.path.clone(), None)]));
        assert_eq!(
            steps,
            Some(Step::Edits(vec![(photo.path.clone(), Some(recipe))]))
        );
        assert!(!made.exists() && folder.0.join("edited").is_dir());
    }

    #[test]
    fn files_that_were_moved() {
        let mut library = Library {
            photos: vec![photo("/a/x.jpg", "2024-01-01T00:00:00")],
            ..Library::default()
        };
        library.apply(Step::Favorite(vec![file("/a/x.jpg")], true));
        let mut moved = photo("/b/new.jpg", "2024-01-01T00:00:00");
        moved.size = library.photos[0].size;
        // It is away for a while, and nothing is known about where to.
        let first = library.photos.clone();
        library.replace(vec![photo("/other/one.jpg", "2024-01-01T00:00:00")]);
        assert!(library.favorites.contains(&file("/a/x.jpg")));
        library.replace(first);
        library.replace(vec![moved]);
        assert_eq!(library.favorites, HashSet::from([file("/b/new.jpg")]));
    }

    #[test]
    fn days_and_months() {
        let photos = [
            photo("/1", "2023-12-31T23:00:00"),
            photo("/2", "2024-01-01T10:00:00"),
            photo("/3", "2024-01-01T11:00:00"),
            photo("/4", "2024-01-09T11:00:00"),
        ];
        let all = [0, 1, 2, 3];
        let sizes = |level| -> Vec<usize> {
            let groups = by_time(&photos, &all, level);
            groups.iter().map(|g| g.members.len()).collect()
        };
        assert_eq!(sizes(Level::Years), [1, 3]);
        assert_eq!(sizes(Level::Months), [1, 3]);
        assert_eq!(sizes(Level::Days), [1, 2, 1]);
        // The newest first works, too.
        let groups = by_time(&photos, &[3, 2, 1, 0], Level::Years);
        assert_eq!(groups[0].members, [3, 2, 1]);
    }

    #[test]
    fn places() {
        let mut photos: Vec<_> = (0..5).map(|_| photo("/x", "2024-01-01T00:00:00")).collect();
        let spots = [
            (38.71, -9.13),
            (52.52, 13.40),
            (38.725, -9.15),
            (38.73, -9.17),
        ];
        for (photo, spot) in photos.iter_mut().zip(spots) {
            photo.spot = Some(spot);
        }
        let names = [((38.726, -9.151), "Lisbon".to_owned())];
        let groups = by_place(&photos, &[0, 1, 2, 3, 4], &names);
        assert_eq!(groups.len(), 2);
        assert_eq!(
            (&*groups[0].name, &groups[0].members[..]),
            ("Lisbon", &[0, 2, 3][..])
        );
        assert_eq!((&*groups[1].name, &groups[1].members[..]), ("", &[1][..]));
        assert!((groups[0].spot.unwrap().0 - 38.72).abs() < 0.01);
    }

    #[test]
    fn covers() {
        let mut photos = [
            photo("/1", "2024-01-01T00:00:00"),
            photo("/2", "2024-01-02T00:00:00"),
        ];
        photos[0].is_video = true;
        let none = HashSet::new();
        assert_eq!(cover(&photos, &[0, 1], &none), Some(1));
        assert_eq!(cover(&photos, &[0], &none), Some(0));
        assert_eq!(
            cover(&photos, &[0, 1], &HashSet::from([file("/1")])),
            Some(0)
        );
        assert_eq!(cover(&photos, &[], &none), None);
    }
}
