//! The podcasts that someone follows, their episodes, and how far someone is with each.
//!
//! `library.json` has all that people have done, and each podcast has a file of its own with what its feed said last, so that
//! there is something to see without a network.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use byo_feeds::{Feed, Item, Known};
use byo_kit::files;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// How many episodes there are in Latest
const MOST_LATEST: usize = 500;

/// Which episode it is: the number of the podcast, a slash, and what the feed calls the episode
pub type Id = String;

pub fn id_of(show: u64, item: &str) -> Id {
    format!("{show}/{item}")
}

/// A podcast
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Show {
    /// Never used again for another one
    pub number: u64,
    pub url: String,
    pub title: String,
    pub author: String,
    /// Plain text
    pub about: String,
    pub home: String,
    pub image: String,
    /// The one that the cover was made of
    pub cover: String,
    /// Episodes after that are new.
    pub since: i64,
    pub known: Known,
    /// When it was asked the last time, and before when it doesn't want to be asked again
    pub checked: i64,
    pub wait: i64,
    /// Why that didn't work
    pub trouble: String,
    /// The newest first
    #[serde(skip)]
    pub items: Vec<Item>,
}

/// How far someone is with an episode
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    /// In seconds
    pub position: f64,
    /// As the file says it, which is better than what the feed does
    pub duration: f64,
    pub is_played: bool,
    /// When someone listened to it the last time
    pub at: i64,
    /// The name of the download
    pub file: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    shows: Vec<Show>,
    marks: BTreeMap<Id, Mark>,
    queue: Vec<Id>,
    next: u64,
    /// What played last: an episode, or the path of a book
    last: String,
}

#[derive(Default)]
pub struct Library {
    /// Without one, it is only in memory.
    folder: Option<PathBuf>,
    kept: Kept,
    latest: Vec<Id>,
}

/// Read a file of ours. One that is broken is kept with another name, as something may still be in it.
pub fn read<T: DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(data) = fs::read(path) else {
        return T::default();
    };
    serde_json::from_slice(&data).unwrap_or_else(|e| {
        tracing::error!("{} is broken: {e}", path.display());
        let _ = fs::rename(path, path.with_extension("broken"));
        T::default()
    })
}

pub fn write<T: Serialize>(path: &Path, what: &T) -> io::Result<()> {
    files::store(path, serde_json::to_vec(what)?)
}

fn time(item: &Item) -> i64 {
    item.time().map_or(0, |t| t.as_second())
}

impl Library {
    pub fn load(folder: PathBuf) -> Self {
        let mut kept: Kept = read(&folder.join("library.json"));
        for show in &mut kept.shows {
            show.items = read(&folder.join(format!("feeds/{}.json", show.number)));
        }
        let mut library = Self {
            folder: Some(folder),
            kept,
            latest: Vec::new(),
        };
        library.arrange();
        library
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self::default()
    }

    pub fn save(&self) -> io::Result<()> {
        match &self.folder {
            Some(folder) => write(&folder.join("library.json"), &self.kept),
            None => Ok(()),
        }
    }

    fn save_items(&self, number: u64) -> io::Result<()> {
        let (Some(folder), Some(show)) = (&self.folder, self.show(number)) else {
            return Ok(());
        };
        write(&folder.join(format!("feeds/{number}.json")), &show.items)
    }

    /// Where downloads are
    pub fn downloads(&self) -> PathBuf {
        let folder = self.folder.clone().unwrap_or_default();
        folder.join("episodes")
    }

    /// Another number each time
    pub fn number(&mut self) -> u64 {
        self.kept.next += 1;
        self.kept.next
    }

    /// Put the newest episodes of all podcasts into one list.
    fn arrange(&mut self) {
        self.kept.shows.sort_by(|a, b| {
            let order = byo_kit::find::compare_names(&a.title, &b.title);
            order.then(a.number.cmp(&b.number))
        });
        let shows = self.kept.shows.iter();
        let all = shows.flat_map(|s| {
            let items = s.items.iter().filter(|i| i.media().is_some());
            items.take(MOST_LATEST).map(move |i| (time(i), s.number, i))
        });
        let mut all: Vec<_> = all.filter(|(time, ..)| *time > 0).collect();
        all.sort_by_key(|(time, ..)| Reverse(*time));
        let latest = all.into_iter().take(MOST_LATEST);
        self.latest = latest
            .map(|(_, show, item)| id_of(show, &item.id))
            .collect();
    }

    // -- Podcasts ---------------------------------------------------------------

    pub fn shows(&self) -> &[Show] {
        &self.kept.shows
    }

    pub fn show(&self, number: u64) -> Option<&Show> {
        self.kept.shows.iter().find(|s| s.number == number)
    }

    pub fn show_mut(&mut self, number: u64) -> Option<&mut Show> {
        self.kept.shows.iter_mut().find(|s| s.number == number)
    }

    pub fn by_url(&self, url: &str) -> Option<u64> {
        let found = self.kept.shows.iter().find(|s| s.url == url);
        found.map(|s| s.number)
    }

    /// Follow a podcast. What is in it comes with [`Library::update`].
    pub fn follow(&mut self, url: &str, title: &str) -> u64 {
        if let Some(number) = self.by_url(url) {
            return number;
        }
        let number = self.number();
        self.kept.shows.push(Show {
            number,
            url: url.to_owned(),
            title: match title.is_empty() {
                true => byo_feeds::address::short(url).to_owned(),
                false => title.to_owned(),
            },
            since: -1,
            ..Show::default()
        });
        self.arrange();
        number
    }

    /// Returns the names of downloads that nobody needs any more.
    pub fn unfollow(&mut self, number: u64) -> Vec<String> {
        let start = format!("{number}/");
        self.kept.shows.retain(|s| s.number != number);
        self.kept.queue.retain(|id| !id.starts_with(&start));
        let marks = std::mem::take(&mut self.kept.marks).into_iter();
        let (gone, stay) = marks.partition(|(id, _)| id.starts_with(&start));
        self.kept.marks = stay;
        if let Some(folder) = &self.folder {
            let _ = fs::remove_file(folder.join(format!("feeds/{number}.json")));
        }
        self.arrange();
        let gone: BTreeMap<Id, Mark> = gone;
        let files = gone.into_values().map(|m| m.file);
        files.filter(|f| !f.is_empty()).collect()
    }

    /// What the feed has now. Returns the episodes that weren't there before, the newest first.
    pub fn update(&mut self, number: u64, feed: Feed) -> io::Result<Vec<Id>> {
        let marks = &self.kept.marks;
        let queue = &self.kept.queue;
        let Some(show) = self.kept.shows.iter_mut().find(|s| s.number == number) else {
            return Ok(Vec::new());
        };
        let mut items = feed.items;
        items.retain(|i| i.media().is_some());
        let known: HashSet<String> = show.items.iter().map(|i| i.id.clone()).collect();
        let now: HashSet<String> = items.iter().map(|i| i.id.clone()).collect();
        let is_first = show.since < 0;
        // Many feeds only have the last episodes. Those that someone has begun, downloaded or put into Up Next stay.
        let old = std::mem::take(&mut show.items).into_iter();
        items.extend(old.filter(|i| {
            let id = id_of(number, &i.id);
            let is_used = queue.contains(&id)
                || marks
                    .get(&id)
                    .is_some_and(|m| !m.file.is_empty() || m.position > 0.0 && !m.is_played);
            is_used && !now.contains(&i.id)
        }));
        items.sort_by_key(|i| Reverse(time(i)));
        if is_first {
            // Only the last one of those that were there before is new.
            show.since = items.get(1).map_or(0, time);
        }
        let new = items.iter().filter(|i| !known.contains(&i.id));
        let new = new.map(|i| id_of(number, &i.id)).collect();
        show.items = items;
        if !feed.title.is_empty() {
            show.title = feed.title;
        }
        show.author = feed.author;
        show.about = feed.description;
        show.home = feed.home;
        show.image = feed.image.or(feed.icon).unwrap_or_default();
        self.arrange();
        self.save_items(number)?;
        Ok(new)
    }

    // -- Episodes ---------------------------------------------------------------

    pub fn latest(&self) -> &[Id] {
        &self.latest
    }

    pub fn find(&self, id: &str) -> Option<(&Show, &Item)> {
        let (show, item) = id.split_once('/')?;
        let show = self.show(show.parse().ok()?)?;
        let item = show.items.iter().find(|i| i.id == item)?;
        Some((show, item))
    }

    pub fn mark(&self, id: &str) -> Mark {
        self.kept.marks.get(id).cloned().unwrap_or_default()
    }

    pub fn mark_mut(&mut self, id: &str) -> &mut Mark {
        self.kept.marks.entry(id.to_owned()).or_default()
    }

    /// Nobody has listened to it, and it came after someone followed the podcast.
    pub fn is_new(&self, show: &Show, item: &Item) -> bool {
        let mark = self.kept.marks.get(&id_of(show.number, &item.id));
        time(item) > show.since && mark.is_none_or(|m| !m.is_played && m.position == 0.0)
    }

    pub fn count_new(&self, show: &Show) -> usize {
        // They are sorted, so the rest is older.
        let items = show.items.iter().take_while(|i| time(i) > show.since);
        items.filter(|i| self.is_new(show, i)).count()
    }

    pub fn all_new(&self) -> usize {
        self.kept.shows.iter().map(|s| self.count_new(s)).sum()
    }

    /// How long an episode is, in seconds, or 0 if nobody knows
    pub fn duration(&self, id: &str) -> f64 {
        let known = self.mark(id).duration;
        let said = self.find(id).and_then(|(_, i)| i.duration);
        if known > 0.0 {
            known
        } else {
            said.map_or(0.0, f64::from)
        }
    }

    /// Someone has listened to it, or says so. It isn't in Up Next then.
    pub fn set_played(&mut self, id: &str, is_played: bool) {
        let mark = self.mark_mut(id);
        mark.is_played = is_played;
        mark.position = 0.0;
        if is_played {
            self.kept.queue.retain(|i| i != id);
        }
    }

    /// Those that are on this computer, the ones that someone has heard last at the end
    pub fn downloaded(&self) -> Vec<Id> {
        let marks = self.kept.marks.iter();
        let mut all: Vec<_> = marks.filter(|(_, m)| !m.file.is_empty()).collect();
        all.sort_by_key(|(id, m)| {
            let time = self.find(id).map_or(0, |(_, item)| time(item));
            (m.is_played, Reverse(time))
        });
        all.into_iter().map(|(id, _)| id.clone()).collect()
    }

    /// The names of all files that belong to an episode
    pub fn files(&self) -> HashSet<String> {
        let marks = self.kept.marks.values();
        marks
            .map(|m| m.file.clone())
            .filter(|f| !f.is_empty())
            .collect()
    }

    // -- Up Next ----------------------------------------------------------------

    pub fn queue(&self) -> &[Id] {
        &self.kept.queue
    }

    pub fn enqueue(&mut self, id: &str, is_first: bool) {
        self.kept.queue.retain(|i| i != id);
        let at = if is_first { 0 } else { self.kept.queue.len() };
        self.kept.queue.insert(at, id.to_owned());
    }

    pub fn dequeue(&mut self, id: &str) {
        self.kept.queue.retain(|i| i != id);
    }

    /// Have them in this order. Those that aren't in it stay behind them.
    pub fn reorder(&mut self, order: &[Id]) {
        let place = |id: &Id| order.iter().position(|o| o == id).unwrap_or(order.len());
        self.kept.queue.sort_by_key(place);
    }

    pub fn clear_queue(&mut self) {
        self.kept.queue.clear();
    }

    pub fn last(&self) -> &str {
        &self.kept.last
    }

    pub fn set_last(&mut self, what: &str) {
        what.clone_into(&mut self.kept.last);
    }
}

#[cfg(test)]
mod tests {
    use byo_feeds::Enclosure;
    use jiff::Timestamp;

    use super::*;
    use crate::tests::Folder;

    pub fn item(id: &str, at: i64) -> Item {
        Item {
            id: id.into(),
            title: format!("Episode {id}"),
            published: Timestamp::from_second(at).ok(),
            enclosures: vec![Enclosure {
                url: format!("https://a.org/{id}.mp3"),
                mime: "audio/mpeg".into(),
                ..Enclosure::default()
            }],
            ..Item::default()
        }
    }

    fn feed(items: &[(&str, i64)]) -> Feed {
        Feed {
            title: "Show".into(),
            items: items.iter().map(|(id, at)| item(id, *at)).collect(),
            ..Feed::default()
        }
    }

    #[test]
    fn what_is_new() {
        let mut library = Library::in_memory();
        let number = library.follow("https://a.org/feed", "");
        assert_eq!(library.shows()[0].title, "a.org/feed");
        let new = library.update(number, feed(&[("a", 1), ("c", 3), ("b", 2)]));
        assert_eq!(new.unwrap(), ["1/c", "1/b", "1/a"]);
        let show = library.show(number).unwrap();
        assert_eq!(library.count_new(show), 1, "only the last one");
        let new = library.update(number, feed(&[("d", 4), ("c", 3)])).unwrap();
        assert_eq!(new, ["1/d"]);
        assert_eq!(library.latest(), ["1/d", "1/c"]);
        library.set_played("1/d", true);
        library.mark_mut("1/c").position = 5.0;
        assert_eq!(library.count_new(library.show(number).unwrap()), 0);
        // Someone is in the middle of one that the feed doesn't have any more.
        library.update(number, feed(&[("e", 5)])).unwrap();
        assert_eq!(library.latest(), ["1/e", "1/c"]);
        assert_eq!(library.follow("https://a.org/feed", "x"), number);
    }

    #[test]
    fn up_next() {
        let mut library = Library::in_memory();
        for id in ["1/a", "1/b", "2/c"] {
            library.enqueue(id, false);
        }
        library.enqueue("2/c", true);
        assert_eq!(library.queue(), ["2/c", "1/a", "1/b"]);
        library.reorder(&["1/b".into(), "2/c".into()]);
        assert_eq!(library.queue(), ["1/b", "2/c", "1/a"]);
        library.set_played("1/b", true);
        library.mark_mut("1/a").file = "7.mp3".into();
        assert_eq!(library.unfollow(1), ["7.mp3"]);
        assert_eq!(library.queue(), ["2/c"]);
    }

    #[test]
    fn it_stays() {
        let folder = Folder::new();
        let mut library = Library::load(folder.0.clone());
        let number = library.follow("https://a.org/feed", "A");
        library.update(number, feed(&[("a", 1)])).unwrap();
        library.mark_mut("1/a").position = 7.5;
        library.save().unwrap();
        let library = Library::load(folder.0.clone());
        assert_eq!(library.mark("1/a").position, 7.5);
        assert_eq!(library.latest(), ["1/a"]);
        // What is broken isn't written over.
        fs::write(folder.0.join("library.json"), "{").unwrap();
        assert!(Library::load(folder.0.clone()).shows().is_empty());
        assert!(folder.0.join("library.broken").exists());
    }
}
