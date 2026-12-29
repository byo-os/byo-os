//! Which pages someone was at, their bookmarks, and what was open the last time.
//!
//! The engine keeps cookies and what else pages store, but leaves these to us. They are in
//! `~/.local/share/byo-os/browser`, in files with one line of JSON for each. Private windows leave nothing there.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use byo_kit::find;
use serde_json::{Value, json};

/// More than anyone goes through again
const MOST: usize = 20_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Visited {
    pub url: String,
    pub title: String,
    /// The last time, in seconds since 1970
    pub time: i64,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub url: String,
    pub title: String,
}

/// A tab that was open
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Open {
    pub url: String,
    pub title: String,
    pub is_pinned: bool,
}

/// The tabs of a window that was open
pub type Tabs = Vec<Open>;

#[derive(Default)]
pub struct Places {
    /// Without it, nothing is written down.
    folder: Option<PathBuf>,
    pages: HashMap<String, Visited>,
    pub marks: Vec<Mark>,
    /// The windows of the last time
    pub before: Vec<Tabs>,
    log: Option<File>,
    was_open: String,
}

fn text(value: &Value, name: &str) -> String {
    value[name].as_str().unwrap_or_default().to_owned()
}

fn lines(path: &Path) -> Vec<Value> {
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    // One can be cut off anywhere, if the computer was.
    let lines = BufReader::new(file).split(b'\n').map_while(Result::ok);
    lines
        .filter_map(|line| serde_json::from_slice(&line).ok())
        .collect()
}

/// Others on this computer have no business with it.
fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    options.create(true).mode(0o600)
}

fn replace(path: &Path, lines: impl Iterator<Item = Value>) -> io::Result<()> {
    let text: String = lines.map(|line| format!("{line}\n")).collect();
    byo_kit::files::store(path, text)
}

fn check(result: io::Result<()>) {
    if let Err(error) = result {
        tracing::warn!("can't write down where someone was: {error}");
    }
}

impl Places {
    pub fn load(folder: PathBuf) -> Self {
        if let Err(error) = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&folder)
        {
            tracing::warn!("{}: {error}", folder.display());
        }
        let mut places = Self::default();
        let history = folder.join("history.jsonl");
        let mut count = 0;
        for line in lines(&history) {
            count += 1;
            let (url, title) = (text(&line, "url"), text(&line, "title"));
            let visits = line["count"].as_u64().unwrap_or(1) as u32;
            places.count(&url, &title, line["time"].as_i64().unwrap_or(0), visits);
        }
        if count > places.pages.len() * 2 + 1000 || places.pages.len() > MOST {
            let mut pages: Vec<_> = std::mem::take(&mut places.pages).into_values().collect();
            pages.sort_by_key(|p| std::cmp::Reverse(p.time));
            pages.truncate(MOST);
            check(replace(&history, pages.iter().map(line)));
            places.pages = pages.into_iter().map(|p| (p.url.clone(), p)).collect();
        }
        let mark = |line: &Value| Mark {
            url: text(line, "url"),
            title: text(line, "title"),
        };
        places.marks = lines(&folder.join("bookmarks.jsonl"))
            .iter()
            .map(mark)
            .filter(|m| !m.url.is_empty())
            .collect();
        let open = |line: &Value| Open {
            url: text(line, "url"),
            title: text(line, "title"),
            is_pinned: line["pinned"].as_bool().unwrap_or(false),
        };
        for window in lines(&folder.join("open.jsonl")) {
            let tabs: Tabs = window
                .as_array()
                .into_iter()
                .flatten()
                .map(open)
                .filter(|m| !m.url.is_empty())
                .collect();
            if !tabs.is_empty() {
                places.before.push(tabs);
            }
        }
        places.folder = Some(folder);
        places
    }

    fn count(&mut self, url: &str, title: &str, time: i64, count: u32) {
        let new = || Visited {
            url: url.to_owned(),
            title: String::new(),
            time,
            count: 0,
        };
        let page = self.pages.entry(url.to_owned()).or_insert_with(new);
        page.time = page.time.max(time);
        page.count += count;
        if !title.is_empty() {
            title.clone_into(&mut page.title);
        }
    }

    fn write(&mut self, value: &Value) {
        let Some(folder) = &self.folder else {
            return;
        };
        if self.log.is_none() {
            let file = private(OpenOptions::new().append(true)).open(folder.join("history.jsonl"));
            self.log = file
                .map_err(|error| tracing::warn!("no history: {error}"))
                .ok();
        }
        if let Some(log) = &mut self.log {
            check(log.write_all(format!("{value}\n").as_bytes()));
        }
    }

    pub fn visit(&mut self, url: &str, title: &str, time: i64) {
        if !matches!(url.split(':').next(), Some("http" | "https" | "file")) {
            return;
        }
        self.count(url, title, time, 1);
        self.write(&json!({ "url": url, "title": title, "time": time }));
    }

    /// Pages often say what they are called a little later.
    pub fn rename(&mut self, url: &str, title: &str) {
        let Some(page) = self
            .pages
            .get_mut(url)
            .filter(|p| p.title != title && !title.is_empty())
        else {
            return;
        };
        title.clone_into(&mut page.title);
        let time = page.time;
        self.write(&json!({ "url": url, "title": title, "time": time, "count": 0 }));
        if let Some(mark) = self
            .marks
            .iter_mut()
            .find(|m| m.url == url && m.title == m.url)
        {
            title.clone_into(&mut mark.title);
        }
    }

    /// What fits to some words, the newest first
    pub fn search(&self, words: &str) -> Vec<&Visited> {
        let words: Vec<String> = words.split_whitespace().map(find::simplify).collect();
        let fits = |page: &&Visited| {
            let text = find::simplify(&format!("{} {}", page.title, page.url));
            words.iter().all(|word| text.contains(word.as_str()))
        };
        let mut pages: Vec<_> = self.pages.values().filter(fits).collect();
        pages.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.url.cmp(&b.url)));
        pages
    }

    /// The last pages that someone has visited
    pub fn newest(&self, most: usize) -> Vec<&Visited> {
        let mut pages: Vec<_> = self.pages.values().collect();
        pages.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.url.cmp(&b.url)));
        pages.truncate(most);
        pages
    }

    /// Those that someone probably means, the best first
    pub fn suggest(&self, words: &str, most: usize) -> Vec<Mark> {
        let query = words.trim().to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        let begins = |url: &str| crate::address::site(url).starts_with(query.as_str());
        let mut all: Vec<(f64, Mark)> = Vec::new();
        for page in self.search(words) {
            let is_marked = self.is_marked(&page.url);
            let score = f64::from(page.count).ln_1p()
                + if is_marked { 2.0 } else { 0.0 }
                + if begins(&page.url) { 5.0 } else { 0.0 };
            // The front page of where someone was is what they mean more often than one deep in it.
            let depth = page.url.matches('/').count().saturating_sub(3) as f64;
            all.push((
                score - depth * 0.3,
                Mark {
                    url: page.url.clone(),
                    title: page.title.clone(),
                },
            ));
        }
        for mark in &self.marks {
            let is_new = !all.iter().any(|(_, m)| m.url == mark.url);
            let fits = find::rank(&[&mark.title, &mark.url], words).is_some();
            if is_new && fits {
                all.push((if begins(&mark.url) { 7.0 } else { 2.0 }, mark.clone()));
            }
        }
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        all.truncate(most);
        all.into_iter().map(|(_, mark)| mark).collect()
    }

    /// Where someone is most often, one for each site
    pub fn often(&self, most: usize) -> Vec<Visited> {
        let mut sites: HashMap<&str, (u32, &Visited)> = HashMap::new();
        for page in self.pages.values().filter(|p| p.url.starts_with("http")) {
            let site = sites
                .entry(crate::address::site(&page.url))
                .or_insert((0, page));
            site.0 += page.count;
            let depth = |p: &Visited| {
                (
                    p.url.matches('/').count(),
                    std::cmp::Reverse(p.count),
                    p.url.len(),
                )
            };
            if depth(page) < depth(site.1) {
                site.1 = page;
            }
        }
        let mut sites: Vec<_> = sites.into_values().collect();
        sites.retain(|(_, page)| !self.is_marked(&page.url));
        sites.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.url.cmp(&b.1.url)));
        sites
            .into_iter()
            .take(most)
            .map(|(_, page)| page.clone())
            .collect()
    }

    /// All since a time
    pub fn forget_since(&mut self, time: i64) {
        self.pages.retain(|_, page| page.time < time);
        self.rewrite();
    }

    fn rewrite(&mut self) {
        self.log = None;
        if let Some(folder) = &self.folder {
            check(replace(
                &folder.join("history.jsonl"),
                self.pages.values().map(line),
            ));
        }
    }

    pub fn is_marked(&self, url: &str) -> bool {
        self.marks.iter().any(|m| m.url == url)
    }

    /// Adds a bookmark, or takes it away.
    pub fn toggle(&mut self, url: &str, title: &str) {
        match self.marks.iter().position(|m| m.url == url) {
            Some(at) => drop(self.marks.remove(at)),
            None => {
                let title = if title.is_empty() { url } else { title };
                self.marks.push(Mark {
                    url: url.to_owned(),
                    title: title.to_owned(),
                });
            }
        }
        if let Some(folder) = &self.folder {
            let marks = self
                .marks
                .iter()
                .map(|m| json!({ "url": m.url, "title": m.title }));
            check(replace(&folder.join("bookmarks.jsonl"), marks));
        }
    }

    /// Writes down what is open, for the next time.
    pub fn keep_open(&mut self, windows: &[Tabs]) {
        let tab = |t: &Open| json!({ "url": t.url, "title": t.title, "pinned": t.is_pinned });
        let windows: Vec<Value> = windows
            .iter()
            .map(|tabs| tabs.iter().map(tab).collect())
            .collect();
        let now = format!("{windows:?}");
        if let Some(folder) = self.folder.as_ref().filter(|_| now != self.was_open) {
            check(replace(&folder.join("open.jsonl"), windows.into_iter()));
            self.was_open = now;
        }
    }
}

fn line(page: &Visited) -> Value {
    json!({ "url": page.url, "title": page.title, "time": page.time, "count": page.count })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_line_is_skipped() {
        let path = std::env::temp_dir().join(format!("byo-lines-{}", std::process::id()));
        std::fs::write(&path, b"{\"a\":1}\n{\"b\":\"\xc3\n{\"c\":3}\n").unwrap();
        assert_eq!(lines(&path).len(), 2);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn it_is_there_the_next_time() {
        let folder = std::env::temp_dir().join(format!("byo-places-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut places = Places::load(folder.clone());
        places.visit("https://a.org/", "", 10);
        places.rename("https://a.org/", "Ä");
        places.visit("https://a.org/deep/page", "Deep", 20);
        places.visit("https://b.org/", "B", 30);
        places.visit("https://b.org/", "B", 40);
        places.visit("about:blank", "", 50);
        places.toggle("https://c.org/", "Colors");
        let tab = Open {
            url: "https://a.org/".into(),
            title: "Ä".into(),
            is_pinned: true,
        };
        places.keep_open(&[vec![tab.clone()]]);
        std::fs::OpenOptions::new()
            .append(true)
            .open(folder.join("history.jsonl"))
            .unwrap()
            .write_all(b"{\"url\": \"htt")
            .unwrap();

        let mut places = Places::load(folder.clone());
        assert_eq!(places.before, [vec![tab]]);
        let urls = |pages: Vec<&Visited>| pages.iter().map(|p| p.url.clone()).collect::<Vec<_>>();
        assert_eq!(
            urls(places.search("")),
            [
                "https://b.org/",
                "https://a.org/deep/page",
                "https://a.org/"
            ]
        );
        assert_eq!(urls(places.search("a org")).len(), 2);
        assert_eq!(
            (
                places.pages["https://b.org/"].count,
                places.pages["https://a.org/"].title.as_str()
            ),
            (2, "Ä")
        );
        assert_eq!(places.pages["https://a.org/"].count, 1);
        assert_eq!(places.suggest("a.", 9)[0].url, "https://a.org/");
        assert_eq!(places.suggest("color", 9)[0].url, "https://c.org/");
        assert!(places.suggest(" ", 9).is_empty());
        let often: Vec<_> = places.often(9).into_iter().map(|p| p.url).collect();
        assert_eq!(often, ["https://a.org/", "https://b.org/"]);
        places.forget_since(25);
        places.toggle("https://c.org/", "");
        let places = Places::load(folder.clone());
        assert_eq!(urls(places.search("")).len(), 2);
        assert!(places.marks.is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
