//! What someone makes: pieces of files in a row, and what is different about each. The files themselves are never
//! changed.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::geometry::{self, Rect, Turn};
use crate::media::Library;
use crate::time::{Rate, SECOND, Time};
use byo_kit::tr;

/// How fast and slow something can be, in percent. What plays videos here can't do more.
pub const SPEEDS: (i64, i64) = (25, 400);
/// In percent as well
pub const LOUDEST: i64 = 300;
/// How many steps can be undone
const STEPS: usize = 200;
/// The number in saved projects, for when there will be others
const VERSION: i64 = 1;

/// The longest that anything here can be, so that no sum becomes too large
const MOST: i64 = SECOND * 3600 * 24 * 30;

/// What is seen if there is no picture anywhere
const EMPTY: (u32, u32) = (1280, 720);

#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub id: u64,
    pub path: PathBuf,
    /// Where it begins and ends in its file
    pub from: Time,
    pub to: Time,
    /// In percent
    pub speed: i64,
    pub volume: i64,
    pub is_mute: bool,
    /// Which of the sounds in the file
    pub track: usize,
    /// How long the picture and sound take to come and go
    pub fade_in: Time,
    pub fade_out: Time,
    /// Which part of the picture, before it is turned
    pub crop: Option<Rect>,
    pub turn: Turn,
}

impl Clip {
    pub fn new(id: u64, path: &Path, length: Time) -> Self {
        Self {
            id,
            path: path.to_owned(),
            from: Time::ZERO,
            to: length,
            speed: 100,
            volume: 100,
            is_mute: false,
            track: 0,
            fade_in: Time::ZERO,
            fade_out: Time::ZERO,
            crop: None,
            turn: Turn::default(),
        }
    }

    /// How long it is in the result
    pub fn length(&self) -> Time {
        (self.to - self.from).at_speed(self.speed).max(Time(1))
    }

    /// Which part of a picture of some size is seen
    pub fn part(&self, size: (f64, f64)) -> Rect {
        self.crop.unwrap_or(Rect::whole(size))
    }

    /// How large that is once it is turned
    pub fn shown(&self, size: (f64, f64)) -> (f64, f64) {
        let part = self.part(size);
        self.turn.size((part.w, part.h))
    }

    /// Nothing is different from the file, except for where it begins and ends.
    pub fn is_plain(&self) -> bool {
        let plain = Self {
            id: self.id,
            from: self.from,
            to: self.to,
            track: self.track,
            ..Self::new(0, &self.path, self.to)
        };
        *self == plain
    }

    /// One goes on where the other ends, and nobody can see that there are two.
    pub fn goes_on(&self, next: &Self) -> bool {
        let same = Self {
            id: next.id,
            from: next.from,
            to: next.to,
            fade_in: next.fade_in,
            fade_out: next.fade_out,
            ..self.clone()
        };
        self.to == next.from
            && self.fade_out == Time::ZERO
            && next.fade_in == Time::ZERO
            && same == *next
    }

    /// How much of picture and sound there is some time after it has begun, from 0 to 1
    pub fn strength(&self, after: Time) -> f64 {
        let share = |time: Time, fade: Time| match fade.0 {
            ..=0 => 1.0,
            length => (time.0 as f64 / length as f64).clamp(0.0, 1.0),
        };
        share(after, self.fade_in) * share(self.length() - after, self.fade_out)
    }

    /// Fades can't be longer than the clip.
    fn limit_fades(&mut self) {
        let length = self.length();
        self.fade_in = self.fade_in.clamp(Time::ZERO, length);
        self.fade_out = self.fade_out.clamp(Time::ZERO, length - self.fade_in);
    }
}

/// Which end of a clip
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Start,
    End,
}

/// A file with sound for all of it, such as music
#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    pub path: PathBuf,
    pub volume: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub clips: Vec<Clip>,
    pub sound: Option<Sound>,
    /// The sound of the clips is heard.
    pub has_own_sound: bool,
    next: u64,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            clips: Vec::new(),
            sound: None,
            has_own_sound: true,
            next: 1,
        }
    }
}

impl Project {
    pub fn is_empty(&self) -> bool {
        self.clips.is_empty() && self.sound.is_none()
    }

    pub fn length(&self) -> Time {
        let lengths = self.clips.iter().map(Clip::length);
        lengths.fold(Time::ZERO, |sum, length| sum + length)
    }

    pub fn index(&self, id: u64) -> Option<usize> {
        self.clips.iter().position(|c| c.id == id)
    }

    pub fn get(&self, id: u64) -> Option<&Clip> {
        self.clips.iter().find(|c| c.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Clip> {
        self.clips.iter_mut().find(|c| c.id == id)
    }

    /// When each begins
    pub fn starts(&self) -> impl Iterator<Item = (Time, &Clip)> {
        self.clips.iter().scan(Time::ZERO, |at, clip| {
            let start = *at;
            *at = *at + clip.length();
            Some((start, clip))
        })
    }

    pub fn start(&self, id: u64) -> Option<Time> {
        self.starts().find(|(_, c)| c.id == id).map(|(at, _)| at)
    }

    /// What is seen at a time: which clip, when that begins, and where in its file it is then. At the very end,
    /// it is the end of the last one.
    pub fn at(&self, time: Time) -> Option<(Time, &Clip, Time)> {
        let time = time.max(Time::ZERO);
        let mut found = None;
        for (start, clip) in self.starts() {
            found = Some((start, clip));
            if time < start + clip.length() {
                break;
            }
        }
        let (start, clip) = found?;
        let inside = (time - start).min(clip.length()).of_original(clip.speed);
        Some((start, clip, (clip.from + inside).min(clip.to)))
    }

    pub fn paths(&self) -> Vec<PathBuf> {
        let clips = self.clips.iter().map(|c| &c.path);
        let sound = self.sound.iter().map(|s| &s.path);
        let mut paths: Vec<_> = clips.chain(sound).cloned().collect();
        paths.sort();
        paths.dedup();
        paths
    }

    // -- Changes ------------------------------------------------------------------------

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next - 1
    }

    /// Put a whole file before the clip with this index. Returns the new one.
    pub fn insert(&mut self, at: usize, path: &Path, length: Time) -> u64 {
        let id = self.number();
        let at = at.min(self.clips.len());
        self.clips.insert(at, Clip::new(id, path, length));
        id
    }

    /// Cut what is there at a time into two. Returns the second one, if that works there.
    pub fn split(&mut self, time: Time, library: &Library) -> Option<u64> {
        let (_, clip, source) = self.at(time)?;
        let media = library.get(&clip.path);
        let source = media.map_or(source, |m| m.snap(source));
        if source <= clip.from || source >= clip.to {
            return None;
        }
        let at = self.index(clip.id)?;
        let id = self.number();
        let first = &mut self.clips[at];
        let mut second = Clip {
            id,
            from: source,
            fade_in: Time::ZERO,
            ..first.clone()
        };
        first.to = source;
        first.fade_out = Time::ZERO;
        first.limit_fades();
        second.limit_fades();
        self.clips.insert(at + 1, second);
        Some(id)
    }

    /// Have a clip begin or end elsewhere in its file.
    pub fn trim(&mut self, id: u64, end: End, source: Time, library: &Library) {
        let Some(clip) = self.get_mut(id) else {
            return;
        };
        let Some(media) = library.get(&clip.path) else {
            return;
        };
        let source = media.snap(source).clamp(Time::ZERO, media.length);
        let least = media.least();
        match end {
            End::Start => clip.from = source.min(clip.to - least).max(Time::ZERO),
            End::End => clip.to = source.max(clip.from + least).min(media.length),
        }
        clip.limit_fades();
    }

    pub fn remove(&mut self, id: u64) {
        self.clips.retain(|c| c.id != id);
    }

    /// Put a clip before the one that has this index now.
    pub fn move_to(&mut self, id: u64, to: usize) {
        let Some(at) = self.index(id) else {
            return;
        };
        let clip = self.clips.remove(at);
        let to = if to > at { to - 1 } else { to };
        self.clips.insert(to.min(self.clips.len()), clip);
    }

    pub fn duplicate(&mut self, id: u64) -> Option<u64> {
        let at = self.index(id)?;
        let new = self.number();
        let copy = Clip {
            id: new,
            ..self.clips[at].clone()
        };
        self.clips.insert(at + 1, copy);
        Some(new)
    }

    pub fn set_speed(&mut self, id: u64, percent: i64) {
        if let Some(clip) = self.get_mut(id) {
            clip.speed = percent.clamp(SPEEDS.0, SPEEDS.1);
            clip.limit_fades();
        }
    }

    pub fn set_fade(&mut self, id: u64, end: End, length: Time) {
        if let Some(clip) = self.get_mut(id) {
            let most = clip.length();
            match end {
                End::Start => clip.fade_in = length.min(most - clip.fade_out).max(Time::ZERO),
                End::End => clip.fade_out = length.min(most - clip.fade_in).max(Time::ZERO),
            }
        }
    }

    /// Have all others show the same part as this one. If their pictures have other sizes, it is one with the same
    /// proportions from the middle.
    pub fn crop_all(&mut self, id: u64, library: &Library) {
        let size = |clip: &Clip| library.get(&clip.path)?.size();
        let Some((clip, own)) = self.get(id).and_then(|c| Some((c.clone(), size(c)?))) else {
            return;
        };
        let shown = clip.shown(own);
        for other in self.clips.iter_mut().filter(|c| c.id != id) {
            let Some(size) = size(other) else {
                continue;
            };
            if size == own && other.turn == clip.turn {
                other.crop = clip.crop;
                continue;
            }
            let (w, h) = other.turn.size(shown);
            let part = geometry::with_ratio(Rect::whole(size), w / h, size).rounded(size);
            other.crop = is_part(part, size).then_some(part);
        }
    }

    /// Bring everything into the limits of the files, which may be others than when it was saved.
    pub fn repair(&mut self, library: &Library) {
        for clip in &mut self.clips {
            let Some(media) = library.get(&clip.path) else {
                continue;
            };
            let least = media.least();
            clip.to = clip.to.min(media.length).max(least);
            clip.from = clip.from.min(clip.to - least).max(Time::ZERO);
            clip.track = clip.track.min(media.audios.len().saturating_sub(1));
            clip.crop = clip.crop.zip(media.size()).and_then(|(crop, size)| {
                let crop = crop.rounded(size);
                is_part(crop, size).then_some(crop)
            });
            clip.limit_fades();
        }
    }

    /// Have another file instead of one that isn't there any more.
    pub fn replace(&mut self, old: &Path, new: &Path) {
        let clips = self.clips.iter_mut().map(|c| &mut c.path);
        let sound = self.sound.iter_mut().map(|s| &mut s.path);
        for path in clips.chain(sound).filter(|p| **p == *old) {
            new.clone_into(path);
        }
    }

    // -- What it becomes ------------------------------------------------------------------

    /// The size of the picture, which is that of the first clip that has one
    pub fn canvas(&self, library: &Library) -> (u32, u32) {
        let mut sizes = self.clips.iter().filter_map(|clip| {
            let size = library.get(&clip.path)?.size()?;
            Some(clip.shown(size))
        });
        let even = |side: f64| (((side / 2.0).round() * 2.0) as u32).max(2);
        sizes.next().map_or(EMPTY, |(w, h)| (even(w), even(h)))
    }

    pub fn has_picture(&self, library: &Library) -> bool {
        let mut media = self.clips.iter().filter_map(|c| library.get(&c.path));
        media.any(|m| m.video.is_some())
    }

    /// Whether there is anything to hear
    pub fn has_sound(&self, library: &Library) -> bool {
        self.sound.is_some()
            || (self.has_own_sound && self.clips.iter().any(|c| c.is_heard(library)))
    }

    /// How many pictures there are in a second: as many as in the clip with the most, but not more than anyone
    /// can see
    pub fn rate(&self, library: &Library) -> Rate {
        let media = self.clips.iter().filter_map(|c| library.get(&c.path));
        let rates = media.filter_map(|m| m.video.as_ref()).map(|v| v.rate);
        let most = rates.max_by(|a, b| a.value().total_cmp(&b.value()));
        let most = most.unwrap_or(Rate::new(30, 1));
        match most.value() > 60.0 {
            true => Rate::new(60, 1),
            false => most,
        }
    }

    /// The same with as few clips as possible: those that only go on are one.
    pub fn joined(&self) -> Vec<Clip> {
        let mut all: Vec<Clip> = Vec::new();
        for clip in &self.clips {
            match all.last_mut().filter(|last| last.goes_on(clip)) {
                Some(last) => {
                    last.to = clip.to;
                    last.fade_out = clip.fade_out;
                }
                None => all.push(clip.clone()),
            }
        }
        all
    }

    // -- As a file --------------------------------------------------------------------------

    pub fn to_json(&self) -> Value {
        let clips = self.clips.iter().map(|c| {
            let crop = c.crop.map(|r| json!([r.x, r.y, r.w, r.h]));
            json!({
                "path": c.path.to_string_lossy(),
                "from": c.from.0,
                "to": c.to.0,
                "speed": c.speed,
                "volume": c.volume,
                "mute": c.is_mute,
                "track": c.track,
                "fade-in": c.fade_in.0,
                "fade-out": c.fade_out.0,
                "crop": crop,
                "quarters": c.turn.quarters,
                "mirrored": c.turn.is_mirrored,
            })
        });
        let clips: Vec<_> = clips.collect();
        let sound = self
            .sound
            .as_ref()
            .map(|s| json!({"path": s.path.to_string_lossy(), "volume": s.volume}));
        json!({
            "byo-video-project": VERSION,
            "units-per-second": SECOND,
            "clips": clips,
            "sound": sound,
            "own-sound": self.has_own_sound,
        })
    }

    /// Read one. Anyone can have written it, so all numbers are brought into their limits.
    pub fn from_json(all: &Value) -> Result<Self, String> {
        match all["byo-video-project"].as_i64() {
            Some(VERSION) => {}
            Some(_) => {
                return Err(
                    tr!("This project was created by a newer version of Video Editor.").to_owned(),
                );
            }
            None => return Err(tr!("This isn’t a Video Editor project.").to_owned()),
        }
        let unit = all["units-per-second"].as_i64().filter(|u| *u > 0);
        let unit = Rate::new(unit.unwrap_or(SECOND), 1);
        let time = |v: &Value| Time::of(v.as_i64().unwrap_or(0).clamp(0, MOST), unit);
        let path = |v: &Value| {
            let path = v["path"].as_str().map(PathBuf::from);
            path.filter(|p| p.is_absolute())
        };
        let percent = |v: &Value, (least, most): (i64, i64)| {
            let value = v.as_i64().unwrap_or(100);
            value.clamp(least, most)
        };
        let mut project = Self {
            has_own_sound: all["own-sound"].as_bool().unwrap_or(true),
            ..Self::default()
        };
        for clip in all["clips"].as_array().into_iter().flatten() {
            let Some(path) = path(clip) else {
                continue;
            };
            let (from, to) = (time(&clip["from"]), time(&clip["to"]));
            if to <= from {
                continue;
            }
            let crop: Option<Vec<f64>> = clip["crop"]
                .as_array()
                .and_then(|a| a.iter().map(Value::as_f64).collect());
            let crop = crop.and_then(|c| match c[..] {
                [x, y, w, h] if w >= 2.0 && h >= 2.0 => Some(Rect::new(x, y, w, h)),
                _ => None,
            });
            let mut clip = Clip {
                id: project.number(),
                path,
                from,
                to,
                speed: percent(&clip["speed"], SPEEDS),
                volume: percent(&clip["volume"], (0, LOUDEST)),
                is_mute: clip["mute"].as_bool().unwrap_or(false),
                track: clip["track"].as_u64().unwrap_or(0).min(100) as usize,
                fade_in: time(&clip["fade-in"]),
                fade_out: time(&clip["fade-out"]),
                crop,
                turn: Turn {
                    quarters: (clip["quarters"].as_u64().unwrap_or(0) % 4) as u8,
                    is_mirrored: clip["mirrored"].as_bool().unwrap_or(false),
                },
            };
            clip.limit_fades();
            project.clips.push(clip);
        }
        project.sound = path(&all["sound"]).map(|path| Sound {
            path,
            volume: percent(&all["sound"]["volume"], (0, LOUDEST)),
        });
        Ok(project)
    }
}

impl Clip {
    fn is_heard(&self, library: &Library) -> bool {
        let media = library.get(&self.path);
        !self.is_mute && self.volume > 0 && media.is_some_and(|m| m.audios.len() > self.track)
    }
}

/// Whether it is less than the whole picture
pub fn is_part(part: Rect, (w, h): (f64, f64)) -> bool {
    // An odd line is always left out.
    part.w < w - 1.0 || part.h < h - 1.0
}

/// What there was before each change, and what was undone
#[derive(Debug, Default)]
pub struct History {
    past: Vec<Project>,
    future: Vec<Project>,
    /// What was changed last, if more of the same belongs to it
    last: String,
}

impl History {
    /// Something is about to change. Changes with the same `what` in a row are undone at once, such as those while
    /// something is dragged. With an empty one, it is always a step of its own.
    pub fn before(&mut self, project: &Project, what: &str) {
        let is_same = !what.is_empty() && self.last == what;
        what.clone_into(&mut self.last);
        self.future.clear();
        if is_same {
            return;
        }
        self.past.push(project.clone());
        if self.past.len() > STEPS {
            self.past.remove(0);
        }
    }

    /// What comes next is a step of its own.
    pub fn settle(&mut self) {
        // If nothing was changed after all, there is nothing to undo.
        self.last.clear();
    }

    /// Leave out the last step if it has changed nothing.
    pub fn forget_if_same(&mut self, project: &Project) {
        if self.past.last() == Some(project) {
            self.past.pop();
        }
        self.settle();
    }

    pub fn undo(&mut self, project: &mut Project) -> bool {
        self.settle();
        let Some(old) = self.past.pop() else {
            return false;
        };
        self.future.push(std::mem::replace(project, old));
        true
    }

    pub fn redo(&mut self, project: &mut Project) -> bool {
        self.settle();
        let Some(new) = self.future.pop() else {
            return false;
        };
        self.past.push(std::mem::replace(project, new));
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::media::Media;
    use crate::media::tests::{made, sound};

    fn seconds(s: f64) -> Time {
        Time::from_seconds(s)
    }

    pub fn library(all: Vec<Media>) -> Library {
        all.into_iter().map(|m| (m.path.clone(), m)).collect()
    }

    /// Ten seconds of one video and five of another
    pub fn two() -> (Project, Library) {
        let a = made("a.mp4", 10, (1920, 1080), Rate::new(25, 1));
        let b = made("b.mp4", 5, (640, 640), Rate::new(30, 1));
        let mut project = Project::default();
        project.insert(0, &a.path, a.length);
        project.insert(1, &b.path, b.length);
        (project, library(vec![a, b]))
    }

    fn ids(project: &Project) -> Vec<u64> {
        project.clips.iter().map(|c| c.id).collect()
    }

    #[test]
    fn what_is_where() {
        let (mut p, _) = two();
        assert_eq!(p.length(), seconds(15.0));
        let (start, clip, source) = p.at(seconds(12.0)).unwrap();
        assert_eq!((start, clip.id, source), (seconds(10.0), 2, seconds(2.0)));
        // The second one begins exactly there, and the end belongs to the last one.
        assert_eq!(p.at(seconds(10.0)).unwrap().1.id, 2);
        assert_eq!(p.at(seconds(15.0)).unwrap().2, seconds(5.0));
        assert_eq!(p.at(seconds(99.0)).unwrap().2, seconds(5.0));
        p.set_speed(1, 200);
        assert_eq!(p.length(), seconds(10.0));
        assert_eq!(p.at(seconds(3.0)).unwrap().2, seconds(6.0));
        assert!(Project::default().at(Time::ZERO).is_none());
    }

    #[test]
    fn splitting_is_exact() {
        let (mut p, library) = two();
        // That is between two pictures.
        let id = p.split(seconds(3.01), &library).unwrap();
        assert_eq!(ids(&p), [1, id, 2]);
        assert_eq!(p.clips[0].to, seconds(3.0));
        assert_eq!(p.clips[1].from, seconds(3.0));
        assert_eq!(p.length(), seconds(15.0));
        // There is nothing before it to cut off.
        assert!(p.split(seconds(3.0), &library).is_none());
        assert!(p.split(Time::ZERO, &library).is_none());
        assert!(p.split(seconds(15.0), &library).is_none());
        assert_eq!(p.joined().len(), 2);
        assert_eq!(p.joined()[0].to, seconds(10.0));
        p.clips[1].volume = 50;
        assert_eq!(p.joined().len(), 3);
    }

    #[test]
    fn many_cuts_lose_nothing() {
        let rate = Rate::new(30_000, 1001);
        let a = made("a.mp4", 600, (640, 360), rate);
        let mut p = Project::default();
        p.insert(0, &a.path.clone(), a.length);
        let library = library(vec![a]);
        for i in 1..500 {
            assert!(p.split(Time::of(i * 7, rate), &library).is_some());
        }
        assert_eq!(p.clips.len(), 500);
        assert_eq!(p.length(), seconds(600.0));
        assert_eq!(p.joined().len(), 1);
    }

    #[test]
    fn trimming_has_limits() {
        let (mut p, library) = two();
        p.trim(1, End::Start, seconds(2.019), &library);
        assert_eq!(p.clips[0].from, seconds(2.0));
        p.trim(1, End::Start, seconds(-4.0), &library);
        assert_eq!(p.clips[0].from, Time::ZERO);
        p.trim(1, End::End, seconds(99.0), &library);
        assert_eq!(p.clips[0].to, seconds(10.0));
        p.trim(1, End::End, seconds(-1.0), &library);
        assert_eq!(p.clips[0].length(), seconds(0.04), "one picture is left");
        p.trim(1, End::Start, seconds(5.0), &library);
        assert_eq!(p.clips[0].from, Time::ZERO);
    }

    #[test]
    fn another_order() {
        let (mut p, library) = two();
        let id = p.split(seconds(5.0), &library).unwrap();
        p.move_to(2, 0);
        assert_eq!(ids(&p), [2, 1, id]);
        p.move_to(2, 3);
        assert_eq!(ids(&p), [1, id, 2]);
        // Before or after itself is where it is.
        p.move_to(id, 1);
        p.move_to(id, 2);
        assert_eq!(ids(&p), [1, id, 2]);
        p.remove(id);
        assert_eq!(p.start(2), Some(seconds(5.0)), "there is no gap");
        let copy = p.duplicate(1).unwrap();
        assert_eq!(ids(&p), [1, copy, 2]);
    }

    #[test]
    fn fades() {
        let (mut p, library) = two();
        p.set_fade(1, End::Start, seconds(2.0));
        p.set_fade(1, End::End, seconds(99.0));
        let clip = p.get(1).unwrap();
        assert_eq!(clip.fade_out, seconds(8.0));
        assert_eq!(clip.strength(seconds(1.0)), 0.5);
        assert_eq!(clip.strength(seconds(2.0)), 1.0);
        assert_eq!(clip.strength(seconds(10.0)), 0.0);
        p.split(seconds(5.0), &library);
        assert_eq!(p.clips[0].fade_out, Time::ZERO);
        assert_eq!(p.clips[1].fade_in, Time::ZERO);
        assert_eq!(p.clips[1].fade_out, seconds(5.0));
        p.set_speed(1, 400);
        assert_eq!(p.clips[0].fade_in, seconds(1.25));
    }

    #[test]
    fn sizes_and_rates() {
        let (mut p, mut library) = two();
        assert_eq!(p.canvas(&library), (1920, 1080));
        assert_eq!(p.rate(&library), Rate::new(30, 1));
        p.clips[0].crop = Some(Rect::new(100.0, 0.0, 606.0, 1080.0));
        p.clips[0].turn = Turn::default().right();
        assert_eq!(p.canvas(&library), (1080, 606));
        let song = sound("c.mp3", 3);
        p.insert(0, &song.path, song.length);
        library.insert(song.path.clone(), song);
        assert_eq!(p.canvas(&library), (1080, 606), "that is only sound");
        assert!(p.has_picture(&library) && p.has_sound(&library));
        p.has_own_sound = false;
        assert!(!p.has_sound(&library));
    }

    #[test]
    fn one_crop_for_all() {
        let (mut p, library) = two();
        let id = p.split(seconds(5.0), &library).unwrap();
        let crop = Rect::new(10.0, 0.0, 1080.0, 1080.0);
        p.get_mut(1).unwrap().crop = Some(crop);
        p.crop_all(1, &library);
        assert_eq!(p.get(id).unwrap().crop, Some(crop));
        assert_eq!(p.get(2).unwrap().crop, None, "it is a square already");
        p.get_mut(1).unwrap().crop = Some(Rect::new(0.0, 0.0, 1080.0, 540.0));
        p.crop_all(1, &library);
        let other = p.get(2).unwrap().crop;
        assert_eq!(other, Some(Rect::new(0.0, 160.0, 640.0, 320.0)));
    }

    #[test]
    fn undoing() {
        let (mut p, library) = two();
        let mut history = History::default();
        let first = p.clone();
        for volume in [90, 80, 70] {
            history.before(&p, "volume-1");
            p.clips[0].volume = volume;
        }
        history.before(&p, "");
        p.split(seconds(5.0), &library);
        history.before(&p, "");
        history.forget_if_same(&p);
        assert!(history.undo(&mut p));
        assert_eq!((p.clips.len(), p.clips[0].volume), (2, 70));
        assert!(history.undo(&mut p));
        assert_eq!(p, first);
        assert!(!history.undo(&mut p) && !history.can_undo());
        assert!(history.redo(&mut p) && history.redo(&mut p));
        assert_eq!(p.clips.len(), 3);
        assert!(!history.can_redo());
        history.undo(&mut p);
        history.before(&p, "");
        assert!(!history.can_redo(), "it has gone another way");
    }

    #[test]
    fn as_a_file() {
        let (mut p, library) = two();
        p.clips[0].crop = Some(Rect::new(10.0, 20.0, 300.0, 400.0));
        p.clips[0].turn = Turn::default().right().mirrored();
        p.set_speed(1, 150);
        p.set_fade(1, End::End, seconds(1.0));
        p.clips[1].is_mute = true;
        p.has_own_sound = false;
        p.sound = Some(Sound {
            path: "/v/ü song.mp3".into(),
            volume: 40,
        });
        let text = p.to_json().to_string();
        let back = Project::from_json(&serde_json::from_str(&text).unwrap()).unwrap();
        assert_eq!(back, p);
        let mut repaired = back.clone();
        repaired.repair(&library);
        assert_eq!(repaired, back);
    }

    #[test]
    fn files_that_are_wrong() {
        let read = |text: &str| Project::from_json(&serde_json::from_str(text).unwrap());
        assert!(read("{}").is_err());
        assert!(read("[1]").is_err());
        assert!(
            read(r#"{"byo-video-project": 9}"#)
                .unwrap_err()
                .contains("newer")
        );
        let odd = read(
            r#"{"byo-video-project": 1, "sound": {"path": "relative.mp3"}, "clips": [7,
            {"path": "/a", "from": 5, "to": 2}, {"path": "b", "to": 3},
            {"path": "/c", "from": -4, "to": 9223372036854775807, "speed": 0, "volume": -3,
             "quarters": 7, "crop": [1, 2, "x", 4], "track": 9999999, "fade-in": 1e99}]}"#,
        );
        let odd = odd.unwrap();
        assert!(odd.sound.is_none());
        assert_eq!(odd.clips.len(), 1);
        let clip = &odd.clips[0];
        assert_eq!((clip.speed, clip.volume, clip.turn.quarters), (25, 0, 3));
        assert_eq!((clip.crop, clip.to), (None, Time(MOST)));
        let mut odd = odd.clone();
        let media = made("c", 4, (100, 100), Rate::new(25, 1));
        let media = Media {
            path: "/c".into(),
            ..media
        };
        odd.repair(&library(vec![media]));
        assert_eq!(odd.clips[0].to, seconds(4.0));
        assert_eq!(odd.clips[0].track, 0);
    }
}
