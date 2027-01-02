//! The feeds that someone has added, and their articles, as files. So there is something to read without a network, too.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::ops::Range;
use std::path::PathBuf;

use byo_feeds::{Item, Known, News, Outline, Problem, address};
use byo_kit::files;
use byo_kit::find::{compare_names, simplify};
use byo_kit::out::clean;
use serde::{Deserialize, Serialize};

/// So many of a new feed are unread, as nobody wants to read all that there ever was.
const FIRST: usize = 20;
/// How many of a feed are kept after they are gone from it
const MOST_OLD: usize = 500;
const LONGEST_NAME: usize = 200;

const DAY: i64 = 86_400;
/// How long we wait after something went wrong, in seconds. It is twice as long each time.
const FIRST_WAIT: i64 = 300;
const NEVER: i64 = i64::MAX;
/// Nobody asks a server more often than that, whatever they press.
const LEAST: i64 = 60;

/// What is known about a feed besides its articles
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sub {
    pub id: String,
    pub url: String,
    /// What the feed calls itself
    pub title: String,
    /// What someone calls it, or empty
    pub name: String,
    pub home: String,
    /// Empty for none
    pub folder: String,
    pub notifies: bool,
    /// Images of all servers are loaded.
    pub has_all_images: bool,
    pub known: Known,
    /// When it was asked the last time, in seconds since 1970
    pub checked: i64,
    /// It isn't asked before that.
    pub hold: i64,
    /// How often it went wrong, one after the other
    pub times: u32,
    /// What went wrong, for people
    pub trouble: String,
    /// How long the feed wants us to wait, in minutes
    pub wait: u32,
    /// Where its icon is
    pub icon: String,
}

impl Sub {
    pub fn name(&self) -> &str {
        match (self.name.as_str(), self.title.as_str()) {
            ("", "") => address::short(&self.url),
            ("", title) => title,
            (name, _) => name,
        }
    }

    /// Whether images from an address can be loaded without telling somebody new that this is read
    pub fn trusts(&self, article: &str, image: &str) -> bool {
        let site = |url: &str| address::host(url).map(|h| address::site(&h).to_owned());
        let from = site(image);
        self.has_all_images
            || from.is_some()
                && [&self.url, &self.home, article]
                    .iter()
                    .any(|u| site(u) == from)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Article {
    pub id: String,
    pub title: String,
    pub url: String,
    pub author: String,
    /// In seconds since 1970, or when we have found it
    pub time: i64,
    /// What the feed has of it, as HTML
    pub html: String,
    /// The start of it, for the list
    pub excerpt: String,
    pub image: Option<String>,
    /// The whole text of the page, if someone wanted to have it
    pub full: Option<String>,
    pub is_read: bool,
    pub is_saved: bool,
    /// It isn't in the feed any more.
    pub is_old: bool,
}

/// The feed and the article
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub feed: String,
    pub id: String,
}

/// What someone has chosen at the side
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Choice {
    Today,
    #[default]
    Unread,
    Saved,
    Folder(String),
    Feed(String),
    /// All books, those that someone is reading now, and those that they have finished
    Books,
    Reading,
    Finished,
    /// Free books from websites
    Free,
}

impl Choice {
    /// Books that are there
    pub fn is_shelf(&self) -> bool {
        matches!(self, Self::Books | Self::Reading | Self::Finished)
    }

    /// It has nothing to do with feeds.
    pub fn is_about_books(&self) -> bool {
        self.is_shelf() || *self == Self::Free
    }
}

pub struct Store {
    /// Nothing is saved without one, such as in tests.
    folder: Option<PathBuf>,
    subs: Vec<Sub>,
    articles: HashMap<String, Vec<Article>>,
    /// Which files have to be written, where the empty one is the list of feeds
    changed: BTreeSet<String>,
}

fn hash(text: &str) -> String {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn article(item: Item, now: i64) -> Article {
    let time = item.time().map_or(now, |t| t.as_second());
    Article {
        // Dates from the future would always be on top.
        time: time.min(now),
        excerpt: item.excerpt(200),
        html: item.html().to_owned(),
        title: item.title,
        url: item.url,
        author: item.author,
        image: item.image,
        id: item.id,
        ..Article::default()
    }
}

impl Store {
    pub fn load(folder: Option<PathBuf>) -> Self {
        let read = |name: &str| folder.as_ref().and_then(|f| fs::read(f.join(name)).ok());
        let subs = read("feeds.json").and_then(|data| match serde_json::from_slice(&data) {
            Ok(subs) => Some(subs),
            Err(e) => {
                tracing::error!("can't read the list of feeds: {e}");
                // Someone may still be able to repair it.
                if let Some(folder) = &folder {
                    let _ = fs::rename(folder.join("feeds.json"), folder.join("feeds.broken.json"));
                }
                None
            }
        });
        let subs: Vec<Sub> = subs.unwrap_or_default();
        let one = |sub: &Sub| {
            let data = read(&format!("feeds/{}.json", sub.id));
            let list = data.and_then(|d| serde_json::from_slice(&d).ok());
            (sub.id.clone(), list.unwrap_or_default())
        };
        let articles = subs.iter().map(one).collect();
        Self {
            folder,
            subs,
            articles,
            changed: BTreeSet::new(),
        }
    }

    /// Write what has changed.
    pub fn save(&mut self) -> io::Result<()> {
        let changed = std::mem::take(&mut self.changed);
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        let mut result = Ok(());
        for id in changed {
            let (path, data) = match id.as_str() {
                "" => (
                    folder.join("feeds.json"),
                    serde_json::to_vec_pretty(&self.subs)?,
                ),
                id => match self.articles.get(id) {
                    Some(list) => (
                        folder.join(format!("feeds/{id}.json")),
                        serde_json::to_vec(list)?,
                    ),
                    None => continue,
                },
            };
            if let Err(e) = files::store(&path, data) {
                // It is tried again with the next change.
                self.changed.insert(id);
                result = Err(e);
            }
        }
        result
    }

    // -- Feeds -----------------------------------------------------------------------

    pub fn subs(&self) -> &[Sub] {
        &self.subs
    }

    pub fn sub(&self, id: &str) -> Option<&Sub> {
        self.subs.iter().find(|s| s.id == id)
    }

    pub fn change(&mut self, id: &str, f: impl FnOnce(&mut Sub)) {
        if let Some(sub) = self.subs.iter_mut().find(|s| s.id == id) {
            f(sub);
            self.changed.insert(String::new());
        }
    }

    pub fn folders(&self) -> Vec<String> {
        let mut names: Vec<_> = self
            .subs
            .iter()
            .map(|s| s.folder.clone())
            .filter(|f| !f.is_empty())
            .collect();
        names.sort_by(|a, b| compare_names(a, b));
        names.dedup();
        names
    }

    /// Those of a folder, or without one, by name
    pub fn in_folder(&self, folder: &str) -> Vec<&Sub> {
        let mut subs: Vec<_> = self.subs.iter().filter(|s| s.folder == folder).collect();
        subs.sort_by(|a, b| compare_names(a.name(), b.name()));
        subs
    }

    /// Add a feed, unless it is there already. Returns its ID.
    pub fn add(&mut self, outline: &Outline) -> String {
        // With or without encryption, it is the same.
        let same = |url: &str| address::short(url).trim_end_matches('/').to_owned();
        if let Some(sub) = self
            .subs
            .iter()
            .find(|s| same(&s.url) == same(&outline.url))
        {
            return sub.id.clone();
        }
        let id = hash(&outline.url);
        if self.sub(&id).is_some() {
            // It has moved since then, but it is the same one.
            return id;
        }
        self.subs.push(Sub {
            id: id.clone(),
            url: outline.url.clone(),
            title: clean(&outline.title, LONGEST_NAME),
            home: outline.home.clone(),
            folder: clean(&outline.folder, LONGEST_NAME),
            ..Sub::default()
        });
        self.articles.insert(id.clone(), Vec::new());
        self.changed.extend([String::new(), id.clone()]);
        id
    }

    pub fn remove(&mut self, id: &str) {
        self.subs.retain(|s| s.id != id);
        self.articles.remove(id);
        self.changed.insert(String::new());
        if let Some(folder) = &self.folder {
            let _ = fs::remove_file(folder.join(format!("feeds/{id}.json")));
        }
    }

    pub fn rename_folder(&mut self, from: &str, to: &str) {
        for sub in self.subs.iter_mut().filter(|s| s.folder == from) {
            to.clone_into(&mut sub.folder);
        }
        self.changed.insert(String::new());
    }

    pub fn outlines(&self) -> Vec<Outline> {
        let one = |s: &Sub| Outline {
            title: s.name().to_owned(),
            url: s.url.clone(),
            home: s.home.clone(),
            folder: s.folder.clone(),
        };
        self.subs.iter().map(one).collect()
    }

    // -- Asking servers ----------------------------------------------------------------

    /// Which ones to ask now. `every` is in minutes, and 0 for never. If someone wants it, it is all but those that can't be asked.
    pub fn due(&self, every: i64, is_wanted: bool, now: i64) -> Vec<String> {
        let is_due = |s: &&Sub| {
            // A clock that was wrong shouldn't stop it for years.
            let past = if s.checked > now {
                NEVER
            } else {
                now - s.checked
            };
            let wait = every.max(i64::from(s.wait).min(1440)) * 60;
            let is_time = if is_wanted {
                past >= LEAST
            } else {
                every > 0 && past >= wait
            };
            is_time && s.hold <= now
        };
        self.subs
            .iter()
            .filter(is_due)
            .map(|s| s.id.clone())
            .collect()
    }

    /// Nothing is new.
    pub fn is_same(&mut self, id: &str, now: i64) {
        self.change(id, |s| {
            s.checked = now;
            (s.times, s.hold) = (0, 0);
            s.trouble.clear();
        });
    }

    pub fn failed(&mut self, id: &str, problem: Problem, now: i64) {
        self.change(id, |s| {
            s.checked = now;
            let usual = (FIRST_WAIT << s.times.min(10)).min(DAY);
            s.hold = match problem {
                Problem::Gone => NEVER,
                Problem::Wait(seconds) => now + usual.max(seconds),
                _ => now + usual,
            };
            s.times += 1;
            problem.text().clone_into(&mut s.trouble);
        });
    }

    /// What a server has sent. Returns the articles that weren't there before, the newest first.
    pub fn news(&mut self, id: &str, news: News, now: i64) -> Vec<Article> {
        let News {
            mut feed, known, ..
        } = news;
        self.is_same(id, now);
        self.change(id, |s| {
            s.known = known;
            s.title = clean(&feed.title, LONGEST_NAME);
            s.wait = feed.wait.unwrap_or(0);
            if !feed.home.is_empty() {
                s.home = std::mem::take(&mut feed.home);
            }
            if let Some(icon) = feed.icon.take() {
                s.icon = icon;
            }
            // Where it is from now on, as the feed itself says
            if let Some(moved) = feed.moved.take() {
                s.url = moved;
            }
        });
        let Some(list) = self.articles.get_mut(id) else {
            return Vec::new();
        };
        let is_first = list.is_empty();
        let old = std::mem::take(list);
        let mut old: HashMap<String, Article> =
            old.into_iter().map(|a| (a.id.clone(), a)).collect();
        let mut fresh = Vec::new();
        for item in feed.items {
            let new = article(item, now);
            if list.iter().any(|a| a.id == new.id) {
                continue;
            }
            list.push(match old.remove(&new.id) {
                Some(known) => Article {
                    is_read: known.is_read,
                    is_saved: known.is_saved,
                    // It is about the old text, if that has changed.
                    full: known.full.filter(|_| known.html == new.html),
                    // Those without a date keep the one when we have found them.
                    time: if new.time == now {
                        known.time
                    } else {
                        new.time
                    },
                    ..new
                },
                None => {
                    fresh.push(new.clone());
                    new
                }
            });
        }
        let mut rest: Vec<_> = old.into_values().collect();
        rest.sort_by_key(|a| Reverse(a.time));
        let mut count = 0;
        rest.retain(|a| {
            count += usize::from(!a.is_saved);
            a.is_saved || count <= MOST_OLD
        });
        list.extend(rest.into_iter().map(|a| Article { is_old: true, ..a }));
        list.sort_by_key(|a| Reverse(a.time));
        if is_first {
            list.iter_mut().skip(FIRST).for_each(|a| a.is_read = true);
        }
        self.changed.insert(id.to_owned());
        fresh.sort_by_key(|a| Reverse(a.time));
        fresh
    }

    // -- Articles ----------------------------------------------------------------------

    /// The article with this address, if one of the feeds has it
    pub fn with_url(&self, url: &str) -> Option<Key> {
        self.articles.iter().find_map(|(feed, all)| {
            let found = all.iter().find(|a| a.url == url)?;
            Some(Key {
                feed: feed.clone(),
                id: found.id.clone(),
            })
        })
    }

    pub fn get(&self, key: &Key) -> Option<&Article> {
        self.articles
            .get(&key.feed)?
            .iter()
            .find(|a| a.id == key.id)
    }

    pub fn change_article(&mut self, key: &Key, f: impl FnOnce(&mut Article)) {
        let list = self.articles.get_mut(&key.feed);
        let found = list.and_then(|l| l.iter_mut().find(|a| a.id == key.id));
        if let Some(article) = found {
            let old = article.clone();
            f(article);
            if *article != old {
                self.changed.insert(key.feed.clone());
            }
        }
    }

    pub fn unread(&self, id: &str) -> usize {
        self.articles
            .get(id)
            .map_or(0, |l| l.iter().filter(|a| !a.is_read).count())
    }

    pub fn all_unread(&self) -> usize {
        self.subs.iter().map(|s| self.unread(&s.id)).sum()
    }

    /// How many are unread in what one can choose. `today` is from its first second to that of tomorrow.
    pub fn count(&self, choice: &Choice, today: &Range<i64>) -> usize {
        let all = self.chosen(choice, today);
        all.filter(|(_, a)| !a.is_read).count()
    }

    fn chosen<'a>(
        &'a self,
        choice: &'a Choice,
        today: &'a Range<i64>,
    ) -> impl Iterator<Item = (&'a Sub, &'a Article)> {
        let subs = self.subs.iter().filter(move |s| match choice {
            Choice::Folder(folder) => s.folder == *folder,
            Choice::Feed(id) => s.id == *id,
            _ if choice.is_about_books() => false,
            _ => true,
        });
        let all = subs.flat_map(move |s| {
            self.articles
                .get(&s.id)
                .into_iter()
                .flatten()
                .map(move |a| (s, a))
        });
        all.filter(move |(_, a)| match choice {
            Choice::Today => today.contains(&a.time),
            Choice::Saved => a.is_saved,
            _ => true,
        })
    }

    /// What is in the list, the newest first. With text to look for, it is about all that was chosen, also what was read. Those in
    /// `keep` stay, although they aren't unread any more.
    pub fn list(
        &self,
        choice: &Choice,
        text: &str,
        only_unread: bool,
        keep: &HashSet<Key>,
        today: &Range<i64>,
    ) -> Vec<Key> {
        let text = simplify(text);
        let words: Vec<&str> = text.split_whitespace().collect();
        let only_unread = only_unread || *choice == Choice::Unread;
        let key = |s: &Sub, a: &Article| Key {
            feed: s.id.clone(),
            id: a.id.clone(),
        };
        let all = self.chosen(choice, today).filter(|(s, a)| {
            if words.is_empty() {
                return !only_unread || !a.is_read || keep.contains(&key(s, a));
            }
            let all = simplify(&format!("{} {} {} {}", a.title, a.author, s.name(), a.html));
            words.iter().all(|w| all.contains(w))
        });
        let mut all: Vec<_> = all.collect();
        all.sort_by_key(|(_, a)| Reverse(a.time));
        all.into_iter().map(|(s, a)| key(s, a)).collect()
    }
}

#[cfg(test)]
mod tests {
    use byo_feeds::Feed;
    use jiff::Timestamp;

    use super::*;
    use crate::tests::Folder;

    /// December 24, 2026, 14:00 UTC
    const NOW: i64 = 1_798_120_800;

    fn news(ids: &[u32]) -> News {
        let item = |n: &u32| Item {
            id: n.to_string(),
            title: format!("Title {n}"),
            content: format!("<p>Text {n}</p>"),
            published: Timestamp::from_second(NOW - i64::from(*n) * 3600).ok(),
            ..Item::default()
        };
        News {
            feed: Feed {
                title: "A".into(),
                items: ids.iter().map(item).collect(),
                ..Feed::default()
            },
            known: Known::default(),
            url: String::new(),
        }
    }

    fn outline(url: &str, folder: &str) -> Outline {
        Outline {
            url: url.into(),
            folder: folder.into(),
            ..Outline::default()
        }
    }

    fn ids(store: &Store, choice: &Choice, text: &str) -> Vec<String> {
        let today = crate::words::today(NOW, &jiff::tz::TimeZone::UTC);
        let list = store.list(choice, text, false, &HashSet::new(), &today);
        list.into_iter().map(|k| k.id).collect()
    }

    #[test]
    fn articles_come_and_stay() {
        let folder = Folder::new();
        let mut store = Store::load(Some(folder.file("data")));
        let a = store.add(&outline("https://a.org/feed", "News"));
        assert_eq!(store.add(&outline("http://a.org/feed/", "")), a);
        assert_eq!(store.news(&a, news(&[1, 2, 30]), NOW).len(), 3);
        assert_eq!(ids(&store, &Choice::Today, ""), ["1", "2"]);
        let key = |id: &str| Key {
            feed: a.clone(),
            id: id.into(),
        };
        store.change_article(&key("2"), |a| (a.is_read, a.is_saved) = (true, true));
        assert_eq!(store.news(&a, news(&[0, 1]), NOW).len(), 1);
        assert_eq!(ids(&store, &Choice::Unread, ""), ["0", "1", "30"]);
        assert_eq!(ids(&store, &Choice::Saved, ""), ["2"]);
        assert_eq!(
            ids(&store, &Choice::Folder("News".into()), "TITLE text 3"),
            ["30"]
        );
        assert!(store.get(&key("2")).unwrap().is_old && !store.get(&key("1")).unwrap().is_old);
        store.save().unwrap();
        let again = Store::load(Some(folder.file("data")));
        assert_eq!(again.subs(), store.subs());
        assert_eq!(
            (again.unread(&a), again.folders()),
            (3, vec!["News".to_owned()])
        );
    }

    #[test]
    fn a_new_feed_is_not_all_unread() {
        let mut store = Store::load(None);
        let a = store.add(&outline("https://a.org/", ""));
        store.news(&a, news(&(0..50).collect::<Vec<_>>()), NOW);
        assert_eq!(store.unread(&a), FIRST);
    }

    #[test]
    fn when_to_ask() {
        let mut store = Store::load(None);
        let a = store.add(&outline("https://a.org/", ""));
        assert_eq!(store.due(60, false, NOW), [a.clone()]);
        assert!(store.due(0, false, NOW).is_empty());
        store.news(&a, news(&[1]), NOW);
        assert!(
            store.due(60, false, NOW + 3599).is_empty() && store.due(60, true, NOW + 30).is_empty()
        );
        assert_eq!(store.due(60, false, NOW + 3600).len(), 1);
        assert_eq!(store.due(0, true, NOW + 61).len(), 1);
        store.failed(&a, Problem::Wait(7200), NOW);
        assert!(store.due(60, true, NOW + 7100).is_empty());
        assert_eq!(store.due(60, true, NOW + 7200).len(), 1);
        store.failed(&a, Problem::Gone, NOW);
        assert!(store.due(60, true, NOW + 90 * DAY).is_empty());
        assert!(!store.subs()[0].trouble.is_empty());
    }

    #[test]
    fn whose_images() {
        let sub = Sub {
            url: "https://feeds.a.org/x".into(),
            home: "https://www.a.org/".into(),
            ..Sub::default()
        };
        assert!(sub.trusts("https://b.net/1", "https://img.a.org/1.png"));
        assert!(sub.trusts("https://b.net/1", "https://cdn.b.net/1.png"));
        assert!(!sub.trusts("", "https://pixel.example.com/1.png") && !sub.trusts("", "nothing"));
    }

    #[test]
    fn the_old_address_of_one_that_has_moved() {
        let mut store = Store::load(None);
        let id = store.add(&outline("https://a.org/old", ""));
        store.change(&id, |s| s.url = "https://a.org/new".into());
        store.articles.insert(id.clone(), vec![Article::default()]);
        assert_eq!(store.add(&outline("https://a.org/old", "")), id);
        assert_eq!((store.subs.len(), store.articles[&id].len()), (1, 1));
    }
}
