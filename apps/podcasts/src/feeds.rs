//! What comes from servers: feeds, covers, chapters, transcripts, what was found, and downloads.

use std::fs;
use std::path::{Path, PathBuf};

use byo::Prop;
use byo_feeds::{Answer, Found, Problem, chapters, opml};
use byo_kit::out::{flag, val};
use byo_kit::task::Task;
use byo_kit::{tr, trn};

use crate::consent::{Consent, Who};
use crate::downloads::{Download, File, Loaded, Over, State, What as Load, end_of};
use crate::library::{Id, Show};
use crate::online::{Hit, Job, News};
use crate::play::{Part, What};
use crate::{APP, App, View};

/// Feeds that say how long to wait can't have us wait for longer than a day.
const LONGEST_WAIT: i64 = 86400;

/// A name for a file, from a title that can be anything
pub fn file_name(title: &str) -> String {
    let is_odd = |c: char| c.is_control() || matches!(c, '/' | '\\' | ':' | '\0');
    let name = title.replace(is_odd, " ");
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = name.trim_start_matches('.').chars().take(80).collect();
    match name.trim() {
        "" => tr!("Untitled").into(),
        name => name.to_owned(),
    }
}

/// Where the parts of a free audiobook are until all of it is there
fn hidden(folder: &Path) -> PathBuf {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    folder.with_file_name(format!(".{name}.download"))
}

impl App {
    pub fn hear(&mut self, news: News) {
        match news {
            News::Feed(number, result) => self.feed(number, result),
            News::Find(number, result) if number == self.search => {
                self.is_searching = false;
                self.found(result);
            }
            News::Hits(number, result) if number == self.search => {
                self.is_searching = false;
                match result {
                    Ok(hits) if hits.is_empty() => {
                        self.note = tr!("No results for “{text}”", text = self.typed.trim());
                    }
                    Ok(hits) => (self.hits, self.note) = (hits, String::new()),
                    Err(trouble) => self.note = trouble,
                }
            }
            // Someone looks for something else by now.
            News::Find(..) | News::Hits(..) => {}
            News::FreeBook(hit, result) => self.free_book(&hit, result),
            News::Cover(number, url) => {
                self.covers_asked.remove(&number);
                if let (Some(url), Some(show)) = (url, self.library.show_mut(number)) {
                    show.cover = url;
                    self.save();
                }
            }
            News::Chapters(id, result) => {
                let known = result
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|c| !c.is_hidden);
                let part = |c: byo_feeds::Chapter| Part {
                    file: 0,
                    start: c.start,
                    title: c.title,
                };
                self.chapters.insert(id, Some(known.map(part).collect()));
                self.update_parts();
            }
            News::Transcript(id, result) => {
                let lines = result.map_err(Problem::text);
                self.transcripts.insert(id, Some(lines));
            }
            News::Scan(books) => {
                self.is_scanning = false;
                self.books.all = books;
                self.update_parts();
                if std::mem::take(&mut self.scans_again) {
                    self.scan();
                }
                if let Some(path) = self.book_to_show.take()
                    && self.books.find(&path).is_some()
                {
                    self.push(View::Book(path));
                }
            }
        }
        self.draw();
    }

    // -- Feeds --------------------------------------------------------------------

    /// Look for new episodes, in all podcasts or only those that weren't asked for long.
    pub fn refresh(&mut self, is_forced: bool) {
        let every = self.settings.number("check") as i64 * 60;
        let now = self.now_at;
        let is_due = |s: &Show| {
            // Nobody asks a server that has said that it needs a rest.
            now >= s.wait && (is_forced || s.checked == 0 || every > 0 && now - s.checked >= every)
        };
        let due = self.library.shows().iter().filter(|s| is_due(s));
        let due: Vec<_> = due.map(|s| s.number).collect();
        due.into_iter().for_each(|number| self.ask_feed(number));
    }

    pub fn ask_feed(&mut self, number: u64) {
        let Some(show) = self.library.show(number) else {
            return;
        };
        let job = Job::Feed(number, show.url.clone(), show.known.clone());
        if self.busy.insert(number) {
            self.online.ask(job);
        }
    }

    fn feed(&mut self, number: u64, result: Result<Answer, Problem>) {
        self.busy.remove(&number);
        let now = self.now_at;
        let Some(show) = self.library.show_mut(number) else {
            return;
        };
        show.checked = now;
        show.trouble.clear();
        match result {
            Ok(Answer::Same) => {}
            Ok(Answer::New(news)) => {
                show.known = news.known;
                let wait = i64::from(news.feed.wait.unwrap_or(0)) * 60;
                show.wait = now + wait.min(LONGEST_WAIT);
                if let Some(url) = news.feed.moved.as_ref().filter(|u| **u != show.url) {
                    // Only to a place that can be asked safely. It is asked there the next time.
                    if let Some(url) = byo_feeds::address::typed(url) {
                        show.url = url;
                        show.known = Default::default();
                    }
                }
                let result = self.library.update(number, news.feed);
                match result {
                    Ok(_) => self.download_new(number),
                    Err(e) => self.not_saved(&e),
                }
            }
            Err(problem) => {
                if let Problem::Wait(seconds) = problem {
                    show.wait = now + seconds;
                }
                problem.text().clone_into(&mut show.trouble);
            }
        }
        self.save();
        self.ask_cover(number);
        self.look_again();
    }

    fn ask_cover(&mut self, number: u64) {
        let Some(show) = self.library.show(number) else {
            return;
        };
        if show.image.is_empty() || show.image == show.cover {
            return;
        }
        let job = Job::Cover(number, show.image.clone(), self.cover_file(number));
        if self.covers_asked.insert(number) {
            self.online.ask(job);
        }
    }

    pub fn cover_file(&self, number: u64) -> PathBuf {
        self.covers.join(format!("{number}.png"))
    }

    /// The cover of a podcast, if there is one
    pub fn show_cover(&self, show: &Show) -> Option<PathBuf> {
        (!show.cover.is_empty()).then(|| self.cover_file(show.number))
    }

    /// Covers are in a folder that anyone may empty.
    pub fn check_covers(&mut self) {
        let shows = self.library.shows().iter();
        let lost = shows.filter(|s| !s.cover.is_empty() && !self.cover_file(s.number).exists());
        let lost: Vec<_> = lost.map(|s| s.number).collect();
        for number in lost {
            if let Some(show) = self.library.show_mut(number) {
                show.cover.clear();
            }
            self.ask_cover(number);
        }
    }

    // -- Chapters and transcripts -----------------------------------------------------

    /// What is known about the chapters of an episode, without asking anyone
    pub fn chapters_of(&self, id: &str) -> Vec<Part> {
        if let Some(Some(known)) = self.chapters.get(id)
            && !known.is_empty()
        {
            return known.clone();
        }
        let Some((_, item)) = self.library.find(id) else {
            return Vec::new();
        };
        let own = item.chapters.iter().filter(|c| !c.is_hidden).cloned();
        let mut own: Vec<_> = own.collect();
        if own.is_empty() {
            own = chapters::in_notes(item.html());
        }
        let part = |c: byo_feeds::Chapter| Part {
            file: 0,
            start: c.start,
            title: c.title,
        };
        own.into_iter().map(part).collect()
    }

    pub fn get_chapters(&mut self, id: &str) {
        let at = self
            .library
            .find(id)
            .and_then(|(_, item)| item.chapters_at.clone());
        if let Some(url) = at
            && !self.chapters.contains_key(id)
        {
            self.chapters.insert(id.to_owned(), None);
            self.online.ask(Job::Chapters(id.to_owned(), url));
        }
    }

    pub fn get_transcript(&mut self, id: &str) {
        let item = self.library.find(id).map(|(_, item)| item);
        let Some(at) = item.and_then(|i| i.transcript()) else {
            return;
        };
        let job = Job::Transcript(id.to_owned(), at.url.clone(), at.mime.clone());
        // Someone who comes back to one that didn't work tries it again.
        if !matches!(self.transcripts.get(id), None | Some(Some(Err(_)))) {
            return;
        }
        self.transcripts.insert(id.to_owned(), None);
        self.online.ask(job);
    }

    // -- Finding something --------------------------------------------------------------

    /// Someone wants what is in the field: an address, or something to look for.
    pub fn find(&mut self) {
        let text = self.typed.trim().to_owned();
        if text.is_empty() || self.consent.is_some() {
            return;
        }
        let who = match self.view() {
            View::FreeBooks => Who::Librivox,
            View::Follow => {
                if text.contains('.') && byo_feeds::address::typed(&text).is_some() {
                    let job = Job::Find(self.start_search(), text);
                    self.online.ask(job);
                    return self.draw();
                }
                Who::Directory
            }
            _ => return,
        };
        if self.settings.get(who.setting()) != who.host() {
            let consent = Consent {
                who,
                text,
                shows_more: false,
            };
            self.page(|page| consent.ask(page, true));
            self.consent = Some(consent);
            return;
        }
        let number = self.start_search();
        self.online.ask(match who {
            Who::Directory => Job::Search(number, text),
            Who::Librivox => Job::FindBooks(number, text),
        });
        self.draw();
    }

    fn start_search(&mut self) -> u64 {
        self.search += 1;
        self.hits.clear();
        self.is_searching = true;
        self.note = tr!("Searching…").into();
        self.search
    }

    pub fn answer_consent(&mut self, agrees: bool) {
        let Some(consent) = self.consent.take() else {
            return;
        };
        self.page(|page| page.remove("app-window", byo_kit::consent::SHEET));
        if agrees {
            let who = consent.who;
            self.settings.set(who.setting(), who.host(), &self.out);
            self.find();
        } else {
            self.note = tr!("Nothing was sent.").into();
            self.draw();
        }
    }

    /// What is at an address that someone has typed
    fn found(&mut self, result: Result<Found, Problem>) {
        match result {
            Ok(Found::Feed(news)) if news.feed.items.iter().all(|i| i.media().is_none()) => {
                self.note = tr!("This feed has no episodes.").into();
            }
            Ok(Found::Feed(news)) => {
                let number = self.library.follow(&news.url, &news.feed.title);
                self.feed(number, Ok(Answer::New(news)));
                self.clear_search();
                self.replace(View::Show(number));
            }
            Ok(Found::Links(links)) => {
                self.note = tr!("This website has several feeds.").into();
                let hit = |l: byo_feeds::Link| Hit {
                    title: match l.title.is_empty() {
                        true => byo_feeds::address::short(&l.url).to_owned(),
                        false => l.title,
                    },
                    detail: byo_feeds::address::short(&l.url).to_owned(),
                    url: l.url,
                };
                self.hits = links.into_iter().map(hit).collect();
            }
            Err(problem) => problem.text().clone_into(&mut self.note),
        }
    }

    /// Someone wants one of those that were found.
    pub fn take_hit(&mut self, index: usize) {
        let Some(hit) = self.hits.get(index).cloned() else {
            return;
        };
        if *self.view() == View::FreeBooks {
            self.note = tr!("Getting “{title}”…", title = hit.title);
            self.online.ask(Job::FreeBook(hit));
            return self.draw();
        }
        let number = self.library.follow(&hit.url, &hit.title);
        self.save();
        self.ask_feed(number);
        self.draw();
    }

    fn free_book(&mut self, hit: &Hit, result: Result<Answer, Problem>) {
        let feed = match result {
            Ok(Answer::New(news)) => news.feed,
            Ok(Answer::Same) => return,
            Err(problem) => {
                problem.text().clone_into(&mut self.note);
                return;
            }
        };
        let library = self.books_folder();
        let mut folder = library.join(file_name(&hit.title));
        for n in 2.. {
            if !folder.exists() {
                break;
            }
            folder = library.join(format!("{} {n}", file_name(&hit.title)));
        }
        let place = hidden(&folder);
        let width = feed.items.len().to_string().len().max(2);
        let files = feed.items.iter().enumerate().filter_map(|(i, item)| {
            let media = item.media()?;
            let end = end_of(&media.url, &media.mime);
            let name = format!("{:0width$} {}.{end}", i + 1, file_name(&item.title));
            Some(File {
                url: byo_feeds::address::secure(&media.url),
                path: place.join(name),
            })
        });
        let mut files: Vec<_> = files.collect();
        if files.is_empty() {
            self.note = tr!("This book has no files.").into();
            return;
        }
        if let Some(url) = &feed.image {
            files.push(File {
                url: byo_feeds::address::secure(url),
                path: place.join("cover.jpg"),
            });
        }
        self.note = tr!("Downloading “{title}”", title = hit.title);
        self.downloads.add(&hit.title, Load::Book(folder), files);
    }

    // -- Lists of other apps --------------------------------------------------------------

    pub fn import(&mut self, path: &str) {
        let list = fs::read(path).ok().and_then(|data| opml::parse(&data));
        let Some(list) = list.filter(|l| !l.is_empty()) else {
            return self.trouble(
                tr!("The podcasts couldn’t be imported"),
                tr!("This file has no list of podcasts."),
            );
        };
        let old = self.library.shows().len();
        for outline in list {
            self.library.follow(&outline.url, &outline.title);
        }
        let count = self.library.shows().len() - old;
        self.save();
        self.refresh(false);
        self.go(View::Shows);
        self.tell_people(
            &trn!(
                "Imported {count} podcast",
                "Imported {count} podcasts",
                count
            ),
            "",
        );
    }

    pub fn export(&mut self, path: &str) {
        let one = |s: &Show| opml::Outline {
            title: s.title.clone(),
            url: s.url.clone(),
            home: s.home.clone(),
            folder: String::new(),
        };
        let list: Vec<_> = self.library.shows().iter().map(one).collect();
        if let Err(e) = byo_kit::files::write(Path::new(path), opml::write(tr!("Podcasts"), &list))
        {
            tracing::warn!("can't export: {e}");
            self.trouble(
                tr!("The podcasts couldn’t be exported"),
                tr!("The file couldn’t be saved."),
            );
        }
    }

    // -- Downloads ------------------------------------------------------------------------

    /// How much all downloads take, in bytes
    pub fn space(&self) -> u64 {
        let folder = self.library.downloads();
        let files = self.library.files().into_iter();
        files
            .filter_map(|f| Some(fs::metadata(folder.join(f)).ok()?.len()))
            .sum()
    }

    /// Remove played episodes until so many bytes fit into the limit. Returns whether they do.
    fn make_space(&mut self, bytes: u64) -> bool {
        let limit = (self.settings.number("limit") * 1e9) as u64;
        if limit == 0 {
            return true;
        }
        let coming = self
            .downloads
            .all
            .iter()
            .filter(|d| matches!(d.what, Load::Episode(_)));
        let coming: u64 = coming.map(|d| d.total).sum();
        // The one that was heard first goes first.
        let mut played = self.library.downloaded();
        played.retain(|id| {
            self.library.mark(id).is_played && !self.is_now(&What::Episode(id.clone()))
        });
        played.sort_by_key(|id| self.library.mark(id).at);
        let mut played = played.into_iter();
        while self.space() + coming + bytes > limit {
            match played.next() {
                Some(id) => self.remove_download(&id),
                None => return false,
            }
        }
        true
    }

    pub fn download(&mut self, id: &str, is_automatic: bool) {
        let Some((show, item)) = self.library.find(id) else {
            return;
        };
        let Some(media) = item.media() else {
            return;
        };
        if !self.library.mark(id).file.is_empty() || self.downloads.of(id).is_some() {
            return;
        }
        let title = format!("{}: {}", show.title, item.title);
        let url = byo_feeds::address::secure(&media.url);
        let end = end_of(&media.url, &media.mime);
        let size = media.size.unwrap_or(0);
        if !self.make_space(size) {
            if !is_automatic {
                let limit = self.settings.get("limit").to_owned();
                let text = tr!(
                    "Downloads can use up to {limit} GB. You can change this in Settings.",
                    limit
                );
                self.trouble(tr!("There isn’t enough space for this download"), &text);
            }
            return;
        }
        let name = format!("{}.{end}", self.library.number());
        let path = self.library.downloads().join(name);
        self.downloads.add(
            &title,
            Load::Episode(id.to_owned()),
            vec![File { url, path }],
        );
    }

    /// Download the newest episodes of a podcast, if someone wants that.
    fn download_new(&mut self, number: u64) {
        let most = self.settings.number("download") as usize;
        let Some(show) = self.library.show(number) else {
            return;
        };
        let new = show
            .items
            .iter()
            .take(most)
            .filter(|i| self.library.is_new(show, i));
        let new: Vec<_> = new.map(|i| crate::library::id_of(number, &i.id)).collect();
        new.iter().for_each(|id| self.download(id, true));
    }

    pub fn loaded(&mut self, loaded: Loaded) {
        match self.downloads.loaded(loaded) {
            Over::Done(Load::Episode(id), paths) => {
                let name = paths.first().and_then(|p| p.file_name());
                let name = name.unwrap_or_default().to_string_lossy().into_owned();
                self.library.mark_mut(&id).file = name;
                self.save();
            }
            Over::Done(Load::Book(folder), _) => {
                if let Err(e) = fs::rename(hidden(&folder), &folder) {
                    tracing::warn!("can't rename a folder: {e}");
                    self.trouble(
                        tr!("The audiobook couldn’t be saved"),
                        tr!("Its folder couldn’t be renamed."),
                    );
                }
                self.scan();
            }
            Over::Nothing | Over::Failed => {}
        }
        self.show_tasks();
        self.draw();
    }

    pub fn cancel(&mut self, number: u64) {
        if let Some(download) = self.downloads.cancel(number) {
            forget(&download);
        }
        self.show_tasks();
        self.draw();
    }

    pub fn remove_download(&mut self, id: &str) {
        let file = std::mem::take(&mut self.library.mark_mut(id).file);
        self.delete_file(&file);
        self.save();
    }

    pub fn delete_file(&self, name: &str) {
        if !name.is_empty()
            && let Err(e) = fs::remove_file(self.library.downloads().join(name))
        {
            tracing::warn!("can't remove a download: {e}");
        }
    }

    /// Remove files that belong to nothing, as we have ended while they came.
    pub fn tidy(&self) {
        let known = self.library.files();
        if known.is_empty() {
            // Perhaps the library couldn't be read, and they are all that is left.
            return;
        }
        let files = fs::read_dir(self.library.downloads())
            .into_iter()
            .flatten()
            .flatten();
        for file in files {
            if !known.contains(&*file.file_name().to_string_lossy()) {
                let _ = fs::remove_file(file.path());
            }
        }
    }

    pub fn set_played(&mut self, id: &str, is_played: bool) {
        self.library.set_played(id, is_played);
        if is_played && self.settings.is("remove-played") {
            self.remove_download(id);
        }
        self.save();
    }

    /// Say how far downloads are, for the panel. Short ones are over before this is first called.
    pub fn show_tasks(&mut self) {
        let all = &self.downloads.all;
        self.out.page(|page| {
            self.tasks.retain(|number, task| {
                let is_there = all.iter().any(|d| d.number == *number);
                if !is_there {
                    task.end(page);
                }
                is_there
            });
            for download in all {
                let new = || Task::new(format!("task-{}", download.number));
                let task = self.tasks.entry(download.number).or_insert_with(new);
                task.set(about(download), page);
            }
        });
    }

    pub fn task_event(&mut self, number: u64, kind: &str) -> bool {
        match kind {
            "pause" => self.downloads.pause(number),
            "resume" => self.downloads.resume(number),
            "cancel" | "close" => {
                self.cancel(number);
                return true;
            }
            "activate" => {
                self.show();
                self.go(View::Downloads);
            }
            _ => return false,
        }
        self.show_tasks();
        self.draw();
        true
    }

    // -- Audiobooks -------------------------------------------------------------------------

    pub fn books_folder(&self) -> PathBuf {
        let chosen = self.settings.folder("books");
        chosen.unwrap_or_else(|| byo_kit::folders::home().join("Audiobooks"))
    }

    pub fn scan(&mut self) {
        if std::mem::replace(&mut self.is_scanning, true) {
            self.scans_again = true;
            return;
        }
        self.online.ask(Job::Scan {
            folder: self.books_folder(),
            others: self.books.others().to_vec(),
            covers: self.covers.clone(),
        });
    }

    /// Whether the chapters of this are on their way
    pub fn waits_for_chapters(&self, id: &Id) -> bool {
        matches!(self.chapters.get(id), Some(None))
    }
}

/// Remove what has come of something that nobody wants any more.
pub fn forget(download: &Download) {
    if let Load::Book(folder) = &download.what {
        for file in &download.files {
            let _ = fs::remove_file(&file.path);
        }
        // Only if nothing else is in it
        let _ = fs::remove_dir(hidden(folder));
    }
}

/// What the panel shows of one
fn about(download: &Download) -> Vec<Prop> {
    let mut props = vec![
        val(
            "title",
            tr!("Downloading “{title}”", title = download.title),
        ),
        val("app-id", APP),
        flag("default"),
    ];
    let count = download.files.len();
    if count > 1 {
        props.extend([
            val("done", download.at.to_string()),
            val("total", count.to_string()),
            val("unit", "files"),
        ]);
    } else if download.total > 0 {
        props.extend([
            val("done", download.done.to_string()),
            val("total", download.total.to_string()),
            val("unit", "bytes"),
        ]);
    }
    let (state, can) = match &download.state {
        State::Waiting => ("waiting", "pause cancel"),
        State::Running => ("running", "pause cancel"),
        State::Paused => ("paused", "pause cancel"),
        State::Failed(trouble) => {
            props.push(val("status", &**trouble));
            ("failed", "")
        }
    };
    props.push(val("state", state));
    props.extend((!can.is_empty()).then(|| val("can", can)));
    props
}
