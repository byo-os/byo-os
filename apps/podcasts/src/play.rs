//! What plays, in the `media-view` of `byo-media`. That one is at the top level and hidden, as there is only something to hear, so
//! it goes on without a window.

use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::icons;
use byo_kit::out::{Image, flag, val};
use byo_kit::props::{get, number};
use byo_kit::tr;

use crate::library::Id;
use crate::{APP, App, View};

const MEDIA: &str = "media";
/// What others see
const PLAYER: &str = "player";

/// How far the buttons skip, in seconds
const BACK: f64 = 15.0;
const FORWARD: f64 = 30.0;

pub const SPEEDS: [f64; 9] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];
/// In minutes
pub const SLEEPS: [u64; 6] = [5, 10, 15, 30, 45, 60];

/// It is written down after that many seconds of playing, in case we end without being asked.
const SAVED_EVERY: f64 = 10.0;

/// The size of the picture for others
const SMALL: u32 = 256;

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    Episode(Id),
    /// With its path
    Book(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Loading,
    Playing,
    Paused,
    Failed(String),
}

/// A chapter
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub file: usize,
    /// In that file, in seconds
    pub start: f64,
    pub title: String,
}

pub struct Now {
    pub what: What,
    /// Which one of a book
    pub file: usize,
    path: String,
    pub state: State,
    pub title: String,
    /// The podcast or author
    pub by: String,
    pub position: f64,
    pub duration: f64,
    pub parts: Vec<Part>,
    /// Those that the file itself says
    own_parts: Vec<Part>,
    /// Where it should begin. Until it does, what is said about the position isn't right.
    begins: f64,
    has_begun: bool,
    saved: f64,
    /// Where it was, and whether it was playing, when the media daemon had to open it again
    returns: Option<(f64, bool)>,
    /// Where it ended although there should be more
    cut_at: Option<f64>,
    picture: Option<Image>,
    /// Someone moves the slider.
    pub is_seeking: bool,
}

impl Now {
    /// The chapter that it is in
    pub fn part(&self) -> Option<usize> {
        // What we go to isn't always hit exactly.
        let here = (self.file, self.position + 0.05);
        self.parts.iter().rposition(|p| (p.file, p.start) <= here)
    }

    pub fn is_playing(&self) -> bool {
        matches!(self.state, State::Playing | State::Loading)
    }
}

/// When it stops by itself
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sleep {
    /// With how many minutes someone has chosen
    At(Instant, u64),
    /// At the end of the episode or book
    End,
    /// At the end of this chapter
    Part(usize),
}

impl App {
    pub fn speed(&self) -> f64 {
        let is_book = matches!(self.now_playing().map(|n| &n.what), Some(What::Book(_)));
        let name = if is_book { "book-speed" } else { "speed" };
        self.settings.number(name).clamp(0.5, 3.0)
    }

    pub fn now_playing(&self) -> Option<&Now> {
        self.now.as_ref()
    }

    /// Whether this is what plays or is paused
    pub fn is_now(&self, what: &What) -> bool {
        self.now.as_ref().is_some_and(|n| n.what == *what)
    }

    fn say(&self, what: &str, props: &[Prop]) {
        self.page(|page| page.message(what, MEDIA, props));
    }

    /// Play this, or go on with it, or pause it if it plays.
    pub fn play(&mut self, what: &What) {
        if self.is_now(what) {
            return self.toggle();
        }
        match what {
            What::Episode(id) => {
                let mark = self.library.mark(id);
                let position = if mark.is_played { 0.0 } else { mark.position };
                self.play_episode(id, position);
            }
            What::Book(path) => {
                let mark = self.books.mark(path);
                match mark.is_finished {
                    true => self.play_book(path, 0, 0.0, true),
                    false => self.play_book(path, mark.file, mark.position, true),
                }
            }
        }
        self.draw();
    }

    pub fn toggle(&mut self) {
        match &self.now {
            Some(now) if now.is_playing() => self.pause(),
            Some(_) => self.resume(),
            None => {}
        }
    }

    pub fn pause(&mut self) {
        if let Some(now) = &mut self.now {
            now.state = State::Paused;
            self.say("pause", &[]);
            self.keep_position();
            self.tell();
            self.draw();
        }
    }

    fn resume(&mut self) {
        if let Some(now) = &mut self.now {
            let has_failed = matches!(now.state, State::Failed(_));
            let (path, position) = (now.path.clone(), now.position);
            now.state = State::Playing;
            if has_failed {
                // It has to be opened again, where it was.
                now.returns = None;
                self.page(|page| page.remove("media-view", MEDIA));
                self.open_media(path, position, true);
            } else {
                self.say("play", &[]);
            }
            self.tell();
            self.draw();
        }
    }

    pub fn play_episode(&mut self, id: &str, position: f64) {
        let Some((show, item)) = self.library.find(id) else {
            return;
        };
        let Some(media) = item.media() else {
            return;
        };
        let file = self.library.mark(id).file;
        let file = self.library.downloads().join(file);
        let path = match file.is_file() {
            true => file.to_string_lossy().into_owned(),
            false => byo_feeds::address::secure(&media.url),
        };
        let now = Now {
            title: item.title.clone(),
            by: show.title.clone(),
            duration: self.library.duration(id),
            ..blank(What::Episode(id.to_owned()), path, position)
        };
        let picture = self.show_cover(show);
        self.load(now, picture, true);
        let mark = self.library.mark_mut(id);
        mark.is_played = false;
        mark.at = self.now_at;
        self.library.dequeue(id);
        self.library.set_last(id);
        self.save();
        self.get_chapters(id);
        self.update_parts();
    }

    /// Without `plays`, it is only opened there.
    pub fn play_book(&mut self, path: &str, file: usize, position: f64, plays: bool) {
        let Some(book) = self.books.find(path) else {
            return;
        };
        // Someone may have taken files away.
        let Some(first) = book.files.get(file).or(book.files.first()) else {
            return;
        };
        let (file, position) = match file < book.files.len() {
            true => (file, position),
            false => (0, 0.0),
        };
        let duration = self.books.mark(path).durations.get(&file).copied();
        let now = Now {
            title: book.title.clone(),
            by: book.author.clone(),
            file,
            duration: duration.unwrap_or(0.0),
            ..blank(
                What::Book(path.to_owned()),
                first.to_string_lossy().into_owned(),
                position,
            )
        };
        let picture = book.cover.clone();
        self.load(now, picture, plays);
        let mark = self.books.mark_mut(path);
        mark.is_finished = false;
        mark.at = self.now_at;
        self.library.set_last(path);
        self.save();
        self.update_parts();
    }

    fn load(&mut self, mut now: Now, picture: Option<std::path::PathBuf>, plays: bool) {
        self.keep_position();
        let (old_path, old_what) = match &mut self.now {
            Some(old) => {
                if old.what == now.what {
                    now.picture = old.picture.take();
                } else if let Some(picture) = old.picture.take() {
                    self.out.lock().forget(picture);
                }
                (old.path.clone(), Some(old.what.clone()))
            }
            None => (String::new(), None),
        };
        if old_what.as_ref() != Some(&now.what) {
            // It was about something else.
            if !matches!(self.sleep, Some(Sleep::At(..))) {
                self.sleep = None;
            }
            let data = picture.and_then(|path| std::fs::read(path).ok());
            let picture = data.and_then(|d| icons::decode(&d, SMALL));
            now.picture = picture.map(|p| self.out.lock().upload(&p));
        }
        if !plays {
            now.state = State::Paused;
        }
        let (path, position) = (now.path.clone(), now.begins);
        self.now = Some(now);
        if old_path == path {
            // For the media daemon, nothing is different then.
            self.say("seek", &[val("position", format!("{position:.2}"))]);
            self.say(if plays { "play" } else { "pause" }, &[]);
        } else {
            self.open_media(path, position, plays);
        }
        self.tell();
    }

    fn open_media(&self, path: String, position: f64, plays: bool) {
        let mut props = vec![
            val("path", path),
            val("position", format!("{position:.2}")),
            val("speed", self.speed().to_string()),
            val("events", "state,position,chapters"),
            val("class", "hidden"),
        ];
        props.extend(plays.then(|| flag("autoplay")));
        self.page(|page| page.put("media-view", MEDIA, &props));
    }

    /// Nothing plays any more.
    pub fn stop(&mut self) {
        self.keep_position();
        self.sleep = None;
        self.close_now();
        let Some(now) = self.now.take() else {
            return;
        };
        self.page(|page| {
            page.remove("media-view", MEDIA);
            page.remove("media-player", PLAYER);
        });
        if let Some(picture) = now.picture {
            self.out.lock().forget(picture);
        }
        self.draw();
    }

    /// Write down where it is.
    pub fn keep_position(&mut self) {
        let Some(now) = &mut self.now else {
            return;
        };
        if !now.has_begun {
            return;
        }
        now.saved = now.position;
        let (file, position, duration) = (now.file, now.position, now.duration);
        match now.what.clone() {
            What::Episode(id) => {
                let mark = self.library.mark_mut(&id);
                // It is over already.
                if !mark.is_played {
                    mark.position = position;
                }
                if duration > 0.0 {
                    mark.duration = duration;
                }
            }
            What::Book(path) => {
                let mark = self.books.mark_mut(&path);
                if !mark.is_finished {
                    (mark.file, mark.position) = (file, position);
                }
                if duration > 0.0 {
                    mark.durations.insert(file, duration);
                }
            }
        }
        self.save();
    }

    // -- Going somewhere ----------------------------------------------------------

    pub fn seek(&mut self, position: f64) {
        let Some(now) = &mut self.now else {
            return;
        };
        let last = if now.duration > 0.0 {
            now.duration
        } else {
            f64::MAX
        };
        let position = position.clamp(0.0, last);
        now.position = position;
        now.has_begun = true;
        self.say("seek", &[val("position", format!("{position:.2}"))]);
        // Someone who goes on with another chapter doesn't want to stop at the end of the last one.
        if let (Some(Sleep::Part(_)), Some(part)) =
            (self.sleep, self.now.as_ref().and_then(Now::part))
        {
            self.sleep = Some(Sleep::Part(part));
        }
        self.tell();
        self.draw();
        self.show_position();
    }

    pub fn skip(&mut self, is_forward: bool) {
        if let Some(now) = &self.now {
            let by = if is_forward { FORWARD } else { -BACK };
            self.seek(now.position + by);
        }
    }

    pub fn go_to_part(&mut self, index: usize) {
        let Some(now) = &self.now else {
            return;
        };
        let Some(part) = now.parts.get(index).cloned() else {
            return;
        };
        match &now.what {
            What::Book(path) if part.file != now.file => {
                let path = path.clone();
                self.play_book(&path, part.file, part.start, true);
                if matches!(self.sleep, Some(Sleep::Part(_))) {
                    self.sleep = Some(Sleep::Part(index));
                }
                self.draw();
            }
            _ => self.seek(part.start),
        }
    }

    /// The next chapter, or else the next episode
    pub fn next(&mut self) {
        let Some(now) = &self.now else {
            return;
        };
        let next = now.part().map_or(0, |p| p + 1);
        if next < now.parts.len() {
            return self.go_to_part(next);
        }
        if let Some(id) = self.library.queue().first().cloned() {
            self.play(&What::Episode(id));
        }
    }

    pub fn has_next(&self) -> bool {
        let has_part = |now: &Now| now.part().map_or(0, |p| p + 1) < now.parts.len();
        self.now.as_ref().is_some_and(has_part) || !self.library.queue().is_empty()
    }

    /// The start of the chapter, or the one before if it has just begun, as everywhere
    pub fn previous(&mut self) {
        let Some(now) = &self.now else {
            return;
        };
        let part = now.part().and_then(|i| Some((i, now.parts.get(i)?.start)));
        match part {
            Some((i, start)) if i > 0 && now.position - start < 4.0 => self.go_to_part(i - 1),
            Some((_, start)) => self.seek(start),
            None => self.seek(0.0),
        }
    }

    pub fn set_speed(&mut self, speed: f64) {
        let is_book = matches!(self.now.as_ref().map(|n| &n.what), Some(What::Book(_)));
        let name = if is_book { "book-speed" } else { "speed" };
        let speed = speed.clamp(0.5, 3.0).to_string();
        self.settings.set(name, &speed, &self.out);
        self.say("set", &[val("speed", speed)]);
        self.tell();
        self.draw();
    }

    /// The next speed of those in the menu
    pub fn change_speed(&mut self, is_faster: bool) {
        let now = self.speed();
        let next = match is_faster {
            true => SPEEDS.into_iter().find(|s| *s > now + 0.01),
            false => SPEEDS.into_iter().rfind(|s| *s < now - 0.01),
        };
        if let Some(next) = next {
            self.set_speed(next);
        }
    }

    // -- What the media daemon says -------------------------------------------------

    pub fn media_event(&mut self, kind: &str, props: &[Prop]) {
        match kind {
            "state" => self.media_state(props),
            "position" => self.moved(number(props, "position").unwrap_or(0.0)),
            "chapters" => {
                let lines = get(props, "chapters").unwrap_or_default().lines();
                let parts = lines.filter_map(|line| {
                    let (start, title) = line.split_once(' ').unwrap_or((line, ""));
                    Some((start.parse().ok()?, title.trim().to_owned()))
                });
                let parts: Vec<(f64, String)> = parts.collect();
                if let Some(now) = &mut self.now {
                    let file = now.file;
                    let part = |(start, title)| Part { file, start, title };
                    now.own_parts = parts.into_iter().map(part).collect();
                }
                self.update_parts();
                self.draw();
            }
            _ => {}
        }
    }

    fn media_state(&mut self, props: &[Prop]) {
        let Some(now) = &mut self.now else {
            return;
        };
        // It may be about the one before.
        if get(props, "path") != Some(now.path.as_str()) {
            return;
        }
        if let Some(duration) = number(props, "duration").filter(|d| *d > 0.0) {
            now.duration = duration;
        }
        let position = number(props, "position").unwrap_or(0.0);
        let state = get(props, "state").unwrap_or_default();
        if matches!(state, "playing" | "paused")
            && let Some((to, plays)) = now.returns.take()
        {
            self.say("seek", &[val("position", format!("{to:.2}"))]);
            self.say(if plays { "play" } else { "pause" }, &[]);
            return;
        }
        match state {
            "loading" => {
                // The media daemon has started again, and begins where it did at first.
                if now.has_begun && now.position > 0.0 && now.returns.is_none() {
                    now.returns = Some((now.position, now.is_playing()));
                }
                return;
            }
            "playing" => now.state = State::Playing,
            "paused" => now.state = State::Paused,
            "error" => {
                let error = get(props, "error").unwrap_or(tr!("This can’t be played."));
                now.state = State::Failed(error.to_owned());
            }
            "ended" => return self.ended(position),
            _ => {}
        }
        self.moved(position);
        self.tell();
        self.draw();
    }

    /// Time goes by.
    fn moved(&mut self, position: f64) {
        let Some(now) = &mut self.now else {
            return;
        };
        if now.returns.is_some() {
            return;
        }
        // While it opens, it says 0, although it will begin somewhere else.
        if position <= 0.0 && now.begins > 0.0 && !now.has_begun {
            return;
        }
        let old = now.part();
        now.has_begun |= position > 0.0;
        now.position = position;
        let part = now.part();
        let is_due = (position - now.saved).abs() >= SAVED_EVERY;
        if is_due {
            self.keep_position();
        }
        if let Some(Sleep::Part(end)) = self.sleep
            && part.is_some_and(|p| p > end)
        {
            self.sleep = None;
            return self.pause();
        }
        if part != old {
            self.draw();
        }
        self.show_position();
    }

    fn ended(&mut self, position: f64) {
        let Some(now) = &mut self.now else {
            return;
        };
        now.position = now.position.max(position);
        // A connection that breaks off looks like the end. If it ends there again, that is the end, as how long
        // something is can be wrong.
        let is_cut = now.path.contains("://")
            && now.position < now.duration - 30.0
            && now.cut_at.is_none_or(|at| (at - now.position).abs() > 30.0);
        if is_cut {
            now.cut_at = Some(now.position);
            now.state = State::Failed(tr!("The connection was interrupted.").to_owned());
            self.keep_position();
            self.tell();
            return self.draw();
        }
        let (what, file) = (now.what.clone(), now.file);
        self.keep_position();
        let sleeps = matches!(self.sleep, Some(Sleep::End | Sleep::Part(_)));
        match what {
            What::Episode(id) => {
                self.set_played(&id, true);
                if sleeps || !self.settings.is("play-next") {
                    return self.stop();
                }
                match self.library.queue().first().cloned() {
                    Some(next) => self.play(&What::Episode(next)),
                    None => self.stop(),
                }
            }
            What::Book(path) => {
                let count = self.books.find(&path).map_or(0, |b| b.files.len());
                if file + 1 < count {
                    // The end of a chapter isn't that of the book.
                    let plays = !matches!(self.sleep, Some(Sleep::Part(_)));
                    if !plays {
                        self.sleep = None;
                    }
                    self.play_book(&path, file + 1, 0.0, plays);
                    // Where one is now is known without playing it.
                    if let Some(now) = &mut self.now {
                        now.has_begun = true;
                    }
                    self.keep_position();
                    return self.draw();
                }
                let mark = self.books.mark_mut(&path);
                mark.is_finished = true;
                (mark.file, mark.position) = (0, 0.0);
                self.save();
                self.stop();
            }
        }
    }

    /// Which chapters there are, from whoever knows it best
    pub fn update_parts(&mut self) {
        let Some(now) = &self.now else {
            return;
        };
        let parts = match &now.what {
            What::Episode(id) => match self.chapters_of(id) {
                known if known.is_empty() => now.own_parts.clone(),
                known => known,
            },
            What::Book(path) => {
                let files = self
                    .books
                    .find(path)
                    .map(|b| &b.files[..])
                    .unwrap_or_default();
                match files {
                    [_] => now.own_parts.clone(),
                    files => crate::books::parts(files),
                }
            }
        };
        if let Some(now) = &mut self.now {
            now.parts = parts;
        }
    }

    // -- Others ---------------------------------------------------------------------

    /// Tell the panel, the lock screen and so on.
    pub fn tell(&self) {
        let Some(now) = &self.now else {
            return;
        };
        let ms = |seconds: f64| format!("{:.0}", seconds * 1000.0);
        let mut can = vec!["play", "pause", "seek", "raise", "previous"];
        can.extend(self.has_next().then_some("next"));
        let mut props = vec![
            val("app", tr!("Podcasts")),
            val("app-id", APP),
            val("title", &*now.title),
            val("artist", &*now.by),
            val(
                "status",
                if now.is_playing() {
                    "playing"
                } else {
                    "paused"
                },
            ),
            val("position", ms(now.position)),
            val("can", can.join(" ")),
        ];
        props.extend((now.duration > 0.0).then(|| val("duration", ms(now.duration))));
        let speed = self.speed();
        props.extend((speed != 1.0).then(|| val("rate", speed.to_string())));
        props.extend(now.picture.as_ref().map(|p| p.prop("image")));
        self.page(|page| page.put("media-player", PLAYER, &props));
    }

    pub fn player_event(&mut self, kind: &str, props: &[Prop]) -> bool {
        match kind {
            "play" if !self.now.as_ref().is_some_and(Now::is_playing) => self.resume(),
            "play" => {}
            "pause" => self.pause(),
            "stop" => self.stop(),
            "play-pause" => self.toggle(),
            "next" => self.next(),
            "previous" => self.previous(),
            "seek" => self.seek(number(props, "position").unwrap_or(0.0) / 1000.0),
            "activate" => self.show(),
            _ => return false,
        }
        true
    }

    // -- Sleeping ---------------------------------------------------------------------

    pub fn set_sleep(&mut self, sleep: Option<Sleep>) {
        self.sleep = sleep;
        self.draw();
    }

    /// How long to wait until it is time to stop
    pub fn until_sleep(&self, now: Instant) -> Option<Duration> {
        match self.sleep {
            Some(Sleep::At(at, _)) => Some(at.saturating_duration_since(now)),
            _ => None,
        }
    }

    pub fn sleep_now(&mut self, now: Instant) {
        if self.until_sleep(now).is_some_and(|d| d.is_zero()) {
            self.sleep = None;
            self.pause();
        }
    }

    /// Add a bookmark to the book that plays.
    pub fn add_bookmark(&mut self) {
        let Some(now) = &self.now else {
            return;
        };
        let What::Book(path) = now.what.clone() else {
            return;
        };
        let part = now.part().and_then(|i| now.parts.get(i));
        let bookmark = crate::books::Bookmark {
            file: now.file,
            position: now.position,
            name: part.map_or(String::new(), |p| p.title.clone()),
        };
        let mark = self.books.mark_mut(&path);
        mark.bookmarks.push(bookmark);
        let place = |b: &crate::books::Bookmark| (b.file, b.position);
        mark.bookmarks.sort_by(|a, b| {
            place(a)
                .partial_cmp(&place(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        self.save();
        self.draw();
    }

    pub fn go_to_bookmark(&mut self, path: &str, index: usize) {
        let Some(mark) = self.books.mark(path).bookmarks.get(index).cloned() else {
            return;
        };
        self.go_to(&What::Book(path.to_owned()), mark.file, mark.position);
    }

    /// Play something from a place in it.
    pub fn go_to(&mut self, what: &What, file: usize, position: f64) {
        let is_open = self
            .now
            .as_ref()
            .is_some_and(|n| n.what == *what && n.file == file);
        if is_open {
            self.seek(position);
            if !self.now.as_ref().is_some_and(Now::is_playing) {
                self.resume();
            }
            return;
        }
        match what {
            What::Episode(id) => self.play_episode(id, position),
            What::Book(path) => self.play_book(path, file, position, true),
        }
        self.draw();
    }

    /// The page of what plays
    pub fn show_now(&mut self) {
        let view = match self.now.as_ref().map(|n| &n.what) {
            Some(What::Episode(id)) => View::Episode(id.clone()),
            Some(What::Book(path)) => View::Book(path.clone()),
            None => return,
        };
        self.push(view);
    }
}

fn blank(what: What, path: String, position: f64) -> Now {
    Now {
        what,
        file: 0,
        path,
        state: State::Loading,
        title: String::new(),
        by: String::new(),
        position,
        duration: 0.0,
        parts: Vec::new(),
        own_parts: Vec::new(),
        begins: position,
        has_begun: false,
        saved: position,
        returns: None,
        cut_at: None,
        picture: None,
        is_seeking: false,
    }
}
