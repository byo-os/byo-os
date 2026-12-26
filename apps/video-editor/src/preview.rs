//! Playing the project in the window, before it is exported.
//!
//! The media daemon plays files, not projects. So there is a `media-view` for the clip that is seen, and one for the
//! next, which waits at its start. When a clip is over, they change places. The time of the whole is counted here,
//! and corrected by what the media daemon says.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::{get, number};

use crate::media::Library;
use crate::project::{Clip, Project};
use crate::time::{Rate, Time};

/// How often the playhead moves
pub const TICK: Duration = Duration::from_millis(33);
/// How long before the end of a clip the next one is opened
const AHEAD: f64 = 6.0;
/// How far off something can be before it is corrected, in seconds
const OFF: f64 = 0.12;
/// How often pictures are looked for when it goes backwards
const BACK: Duration = Duration::from_millis(160);
/// The media daemon plays nothing faster.
const FASTEST: f64 = 4.0;

/// One `media-view` with a clip
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    /// In its ID
    pub number: u64,
    pub path: PathBuf,
    /// The clip that it is for now
    pub clip: u64,
    /// Where it began, which it isn't told again
    pub begin: Time,
    /// Where it was told to go last
    at: Time,
    /// The media daemon knows what is in the file.
    pub is_ready: bool,
    /// Which sound it was told to play
    track: usize,
    pub error: String,
}

/// The `media-view` for the sound that was added
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub number: u64,
    pub path: PathBuf,
    is_ready: bool,
    length: Option<f64>,
}

#[derive(Default)]
pub struct Preview {
    pub position: Time,
    pub is_playing: bool,
    /// How much faster it plays, for looking for something. Backwards if it is negative.
    pub shuttle: i64,
    /// Where it was when, if time goes by
    clock: Option<(Instant, Time)>,
    pub now: Option<Slot>,
    pub next: Option<Slot>,
    pub track: Option<Track>,
    /// When it last went back
    back: Option<Instant>,
    count: u64,
}

fn id(number: u64) -> String {
    format!("media-{number}")
}

fn seek(number: u64, to: Time, page: &mut Page) {
    let position = [val("position", format!("{:.4}", to.seconds()))];
    page.message("seek", &id(number), &position);
}

impl Preview {
    fn slot(&mut self, clip: &Clip, at: Time) -> Slot {
        self.count += 1;
        Slot {
            number: self.count,
            path: clip.path.clone(),
            clip: clip.id,
            begin: at,
            at,
            is_ready: false,
            track: 0,
            error: String::new(),
        }
    }

    /// Whether what is seen is played by the media daemon right now, and not only looked for
    pub fn is_running(&self) -> bool {
        self.is_playing && self.shuttle > 0
    }

    /// How fast time goes by here. Fast clips can't be played even faster.
    fn pace(&self, clip: &Clip) -> f64 {
        let speed = clip.speed as f64 / 100.0;
        (self.shuttle.max(1) as f64).min(FASTEST / speed).max(1.0)
    }

    /// How fast the file of a clip plays
    pub fn speed(&self, clip: &Clip) -> f64 {
        (clip.speed as f64 / 100.0 * self.pace(clip)).min(FASTEST)
    }

    /// Everything is different now, such as for another project.
    pub fn clear(&mut self) {
        *self = Self {
            count: self.count,
            ..Self::default()
        };
    }

    /// Go to a time, and show what is there. This also has to be done after each change of the project.
    pub fn go(&mut self, to: Time, project: &Project, library: &Library, page: &mut Page) {
        self.position = to.clamp(Time::ZERO, project.length());
        self.rebase();
        self.show(project, library, page);
        self.move_track(page);
    }

    /// Time is counted from here on, once there is something to see.
    fn rebase(&mut self) {
        let is_ready = self
            .now
            .as_ref()
            .is_some_and(|s| s.is_ready || !s.error.is_empty());
        let runs = self.is_playing && (is_ready || self.shuttle < 0);
        self.clock = runs.then(|| (Instant::now(), self.position));
    }

    /// Have the right clip at the right place.
    fn show(&mut self, project: &Project, library: &Library, page: &mut Page) {
        let Some((_, clip, source)) = project.at(self.position) else {
            self.now = None;
            self.next = None;
            return;
        };
        let Some(media) = library.get(&clip.path) else {
            // The window says that it isn't there.
            self.now = None;
            return;
        };
        // At the very end, there is no picture any more.
        let source = source
            .min(media.length - media.least())
            .max(clip.from.min(source));
        let has = |slot: &Option<Slot>| slot.as_ref().is_some_and(|s| s.path == clip.path);
        if !has(&self.now) {
            match has(&self.next) {
                true => std::mem::swap(&mut self.now, &mut self.next),
                false => self.now = Some(self.slot(clip, source)),
            }
        }
        if let Some(slot) = &mut self.now {
            slot.clip = clip.id;
            if slot.at != source {
                slot.at = source;
                seek(slot.number, source, page);
            }
            choose(slot, clip.track, page);
        }
        self.prepare(project, library, page);
    }

    /// Open what comes next, if it does soon.
    fn prepare(&mut self, project: &Project, library: &Library, page: &mut Page) {
        let Some((start, clip, _)) = project.at(self.position) else {
            return;
        };
        let rest = (start + clip.length() - self.position).seconds();
        let next = project
            .index(clip.id)
            .and_then(|i| project.clips.get(i + 1));
        let next = next.filter(|n| self.is_running() && rest < AHEAD && !clip.goes_on(n));
        let Some(next) = next.filter(|n| library.contains_key(&n.path)) else {
            return;
        };
        if self.next.as_ref().is_none_or(|s| s.path != next.path) {
            self.next = Some(self.slot(next, next.from));
        }
        if let Some(slot) = &mut self.next {
            slot.clip = next.id;
            if slot.at != next.from {
                slot.at = next.from;
                seek(slot.number, next.from, page);
            }
            choose(slot, next.track, page);
        }
    }

    /// The sound that was added goes along.
    fn move_track(&self, page: &mut Page) {
        if let Some(track) = &self.track {
            seek(track.number, self.position, page);
        }
    }

    /// Have the sound that the project says, or none.
    pub fn set_track(&mut self, path: Option<&Path>) {
        if self.track.as_ref().map(|t| &*t.path) == path {
            return;
        }
        self.count += 1;
        self.track = path.map(|path| Track {
            number: self.count,
            path: path.to_owned(),
            is_ready: false,
            length: None,
        });
    }

    /// It is long enough to be heard now.
    pub fn is_track_heard(&self) -> bool {
        let length = self.track.as_ref().and_then(|t| t.length);
        self.is_running() && length.is_none_or(|l| self.position.seconds() < l - 0.05)
    }

    pub fn play(&mut self, shuttle: i64, project: &Project, library: &Library, page: &mut Page) {
        if project.clips.is_empty() {
            return;
        }
        let was_running = self.is_running();
        self.is_playing = true;
        self.shuttle = shuttle;
        self.back = None;
        let is_over = self.position >= project.length();
        let to = if shuttle > 0 && is_over {
            Time::ZERO
        } else {
            self.position
        };
        if was_running && shuttle > 0 {
            // Only faster
            return self.rebase();
        }
        if let Some(slot) = &mut self.now {
            // It is only known more or less where it stopped.
            slot.at = Time(-1);
        }
        self.go(to, project, library, page);
    }

    pub fn pause(&mut self, project: &Project, library: &Library, page: &mut Page) {
        if !self.is_playing {
            return;
        }
        self.is_playing = false;
        self.shuttle = 0;
        // Stop exactly at a picture, so that a cut is where one sees it.
        let rate = project.rate(library);
        let to = match self.position >= project.length() {
            true => self.position,
            false => rate.snap(self.position),
        };
        if let Some(slot) = &mut self.now {
            slot.at = Time(-1);
        }
        self.go(to, project, library, page);
    }

    /// Time has gone by. Returns whether another clip is there now, or it has stopped.
    pub fn tick(
        &mut self,
        now: Instant,
        project: &Project,
        library: &Library,
        page: &mut Page,
    ) -> bool {
        let Some((since, from)) = self.clock else {
            return false;
        };
        let gone = now.saturating_duration_since(since).as_secs_f64();
        if self.shuttle < 0 {
            let to = from - Time::from_seconds(gone * -self.shuttle as f64);
            self.position = to.max(Time::ZERO);
            if self
                .back
                .is_none_or(|b| now.saturating_duration_since(b) >= BACK)
            {
                self.back = Some(now);
                self.show(project, library, page);
            }
            if self.position == Time::ZERO {
                self.pause(project, library, page);
                return true;
            }
            return false;
        }
        let Some((start, clip)) = self.clip(project) else {
            self.pause(project, library, page);
            return true;
        };
        let to = from + Time::from_seconds(gone * self.pace(clip));
        let end = start + clip.length();
        if to < end {
            self.position = to;
            self.prepare(project, library, page);
            return false;
        }
        let next = project
            .index(clip.id)
            .and_then(|i| project.clips.get(i + 1));
        let Some(next) = next else {
            self.position = end;
            self.pause(project, library, page);
            return true;
        };
        // It goes on with what is a bit after the start of it, as time doesn't stop.
        self.position = to.min(end + next.length());
        self.clock = Some((now, self.position));
        if clip.goes_on(next) {
            if let Some(slot) = &mut self.now {
                slot.clip = next.id;
            }
            return true;
        }
        let is_waiting = |s: &Slot| s.clip == next.id && s.path == next.path && s.at == next.from;
        if self.next.as_ref().is_some_and(is_waiting) {
            std::mem::swap(&mut self.now, &mut self.next);
            // What was seen until now waits for a clip of the same file.
            if let Some(old) = &mut self.next {
                old.at = Time(-1);
                old.clip = 0;
            }
            self.position = end;
            self.rebase();
            self.prepare(project, library, page);
        } else {
            self.position = end;
            self.show(project, library, page);
            self.rebase();
        }
        true
    }

    /// The clip that is playing, and when it begins
    fn clip<'a>(&self, project: &'a Project) -> Option<(Time, &'a Clip)> {
        let id = self.now.as_ref()?.clip;
        project.starts().find(|(_, c)| c.id == id)
    }

    /// What the media daemon says about one of them. Returns whether something is different that can be seen.
    pub fn heard(
        &mut self,
        number_of: u64,
        props: &[Prop],
        project: &Project,
        page: &mut Page,
    ) -> bool {
        let position = number(props, "position");
        let state = get(props, "state");
        let is_known = !matches!(state, None | Some("loading" | "idle"));
        if let Some(track) = self.track.as_mut().filter(|t| t.number == number_of) {
            let was_ready = track.is_ready;
            track.is_ready |= is_known;
            track.length = number(props, "duration")
                .filter(|d| *d > 0.0)
                .or(track.length);
            let is_off = position.is_some_and(|p| (p - self.position.seconds()).abs() > 2.0 * OFF);
            let is_new = track.is_ready && !was_ready;
            if self.is_track_heard() && (is_off || is_new) && state != Some("ended") {
                self.move_track(page);
            }
            return is_new;
        }
        let is_now = self.now.as_ref().is_some_and(|s| s.number == number_of);
        let slot = match is_now {
            true => self.now.as_mut(),
            false => self.next.as_mut().filter(|s| s.number == number_of),
        };
        let Some(slot) = slot else {
            return false;
        };
        let error = get(props, "error").unwrap_or_default();
        let mut is_new = state.is_some() && slot.error != error;
        if state.is_some() {
            error.clone_into(&mut slot.error);
        }
        if is_known && !slot.is_ready {
            slot.is_ready = true;
            is_new = true;
            // It only knows now which sounds there are.
            let track = std::mem::take(&mut slot.track);
            choose(slot, track, page);
        }
        if !is_now {
            return is_new;
        }
        if self.is_playing && self.clock.is_none() {
            self.rebase();
            is_new = true;
        }
        self.correct(position, state, project);
        is_new
    }

    /// Bring the clock to where the file is.
    fn correct(&mut self, position: Option<f64>, state: Option<&str>, project: &Project) {
        let is_moving = state.is_none_or(|s| s == "playing");
        let (Some(position), true, Some(_)) =
            (position, self.is_running() && is_moving, self.clock)
        else {
            return;
        };
        let Some((start, clip)) = self.clip(project) else {
            return;
        };
        let source = Time::from_seconds(position);
        // What is outside of the clip was said before it went there.
        if source < clip.from || source > clip.to {
            return;
        }
        let there = start + (source - clip.from).at_speed(clip.speed);
        let off = (there - self.now_at(clip)).seconds().abs();
        if off > OFF && off < 5.0 {
            self.position = there;
            self.clock = Some((Instant::now(), there));
        }
    }

    fn now_at(&self, clip: &Clip) -> Time {
        let Some((since, from)) = self.clock else {
            return self.position;
        };
        from + Time::from_seconds(since.elapsed().as_secs_f64() * self.pace(clip))
    }

    /// One picture forward or back, or several
    pub fn step(&mut self, by: i64, project: &Project, library: &Library, page: &mut Page) {
        self.is_playing = false;
        self.shuttle = 0;
        let rate: Rate = project.rate(library);
        let to = Time::of(rate.count(self.position) + by, rate);
        self.go(to, project, library, page);
    }
}

/// Have the right sound of a file, once it is known which there are.
fn choose(slot: &mut Slot, track: usize, page: &mut Page) {
    if slot.track != track {
        slot.track = track;
        if slot.is_ready {
            let props = [val("audio", (track + 1).to_string())];
            page.message("set", &id(slot.number), &props);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::two;
    use byo::parser::parse;

    struct Test {
        preview: Preview,
        project: Project,
        library: Library,
    }

    fn seconds(s: f64) -> Time {
        Time::from_seconds(s)
    }

    impl Test {
        fn new() -> Self {
            let (project, library) = two();
            Self {
                preview: Preview::default(),
                project,
                library,
            }
        }

        fn page(f: impl FnOnce(&mut Page)) -> String {
            let mut page = Page::new(());
            f(&mut page);
            String::from_utf8(page.commands).unwrap()
        }

        fn go(&mut self, to: f64) -> String {
            let (p, l) = (&self.project, &self.library);
            Self::page(|page| self.preview.go(seconds(to), p, l, page))
        }

        fn play(&mut self, shuttle: i64) -> String {
            let (p, l) = (&self.project, &self.library);
            Self::page(|page| self.preview.play(shuttle, p, l, page))
        }

        fn hear(&mut self, number: u64, props: &str) -> String {
            let commands = parse(&format!("!state 0 x {props}")).unwrap();
            let Some(byo::Command::Event { props, .. }) = commands.into_iter().next() else {
                panic!("not an event");
            };
            Self::page(|page| {
                self.preview.heard(number, &props, &self.project, page);
            })
        }

        /// So many seconds later
        fn later(&mut self, by: f64) -> (bool, String) {
            let (since, _) = self.preview.clock.unwrap();
            let now = since + Duration::from_secs_f64(by);
            let mut is_new = false;
            let (p, l) = (&self.project, &self.library);
            let out = Self::page(|page| is_new = self.preview.tick(now, p, l, page));
            // The next tick is counted from there.
            if let Some((_, at)) = &mut self.preview.clock {
                *at = self.preview.position;
            }
            (is_new, out)
        }

        fn now(&self) -> &Slot {
            self.preview.now.as_ref().unwrap()
        }
    }

    #[test]
    fn one_clip_after_the_other() {
        let mut t = Test::new();
        t.go(3.0);
        assert_eq!((t.now().clip, t.now().begin), (1, seconds(3.0)));
        t.play(1);
        assert!(t.preview.clock.is_none(), "there is nothing to see yet");
        t.hear(1, "state=playing position=3.0");
        assert!(t.preview.clock.is_some());
        t.later(2.0);
        assert_eq!(t.preview.position, seconds(5.0));
        // The next one waits at its start.
        let next = t.preview.next.clone().unwrap();
        assert_eq!((next.clip, next.begin), (2, Time::ZERO));
        t.hear(next.number, "state=paused position=0");
        let (is_new, _) = t.later(5.02);
        assert!(is_new);
        assert_eq!(t.now().number, next.number);
        let (is_new, _) = t.later(9.0);
        assert!(is_new && !t.preview.is_playing, "that was all");
        assert_eq!(t.preview.position, seconds(15.0));
        t.play(1);
        assert_eq!(t.preview.position, Time::ZERO, "from the start");
    }

    #[test]
    fn a_cut_that_nobody_sees() {
        let mut t = Test::new();
        t.project.split(seconds(4.0), &t.library);
        t.go(3.0);
        t.play(1);
        t.hear(1, "state=playing position=3.0");
        let (is_new, out) = t.later(1.5);
        assert!(is_new && out.is_empty(), "{out}");
        assert_eq!((t.now().number, t.now().clip), (1, 3));
        assert_eq!(t.preview.position, seconds(4.5));
    }

    #[test]
    fn going_somewhere() {
        let mut t = Test::new();
        t.go(1.0);
        assert!(t.go(2.0).contains(".seek media-1 position=2.0000"));
        assert_eq!(t.go(2.0), "", "it is there already");
        t.go(12.0);
        assert_eq!((t.now().number, t.now().clip), (2, 2));
        // Nothing can be seen at the end, so it is the last picture.
        t.go(99.0);
        assert_eq!(t.preview.position, seconds(15.0));
        assert!(t.now().at < seconds(5.0));
    }

    #[test]
    fn the_file_is_right_about_the_time() {
        let mut t = Test::new();
        t.project.set_speed(1, 200);
        t.go(1.0);
        assert_eq!(t.now().begin, seconds(2.0));
        t.play(1);
        t.hear(1, "state=playing position=2.0");
        t.hear(1, "state=playing position=3.0");
        assert_eq!(t.preview.position, seconds(1.5));
        // That can't be about this one.
        t.hear(1, "state=playing position=99");
        t.hear(7, "state=playing position=1");
        assert_eq!(t.preview.position, seconds(1.5));
        assert_eq!(t.preview.speed(&t.project.clips[0]), 2.0);
        t.play(4);
        assert_eq!(t.preview.speed(&t.project.clips[0]), 4.0);
        assert_eq!(t.preview.pace(&t.project.clips[0]), 2.0);
    }

    #[test]
    fn backwards() {
        let mut t = Test::new();
        t.go(11.0);
        t.play(-2);
        let (_, out) = t.later(2.0);
        assert_eq!(t.preview.position, seconds(7.0));
        assert_eq!(t.now().clip, 1);
        assert!(!t.preview.is_running() && !out.contains(".play"));
        let (is_new, _) = t.later(60.0);
        assert!(is_new && !t.preview.is_playing);
        assert_eq!(t.preview.position, Time::ZERO);
    }

    #[test]
    fn single_pictures() {
        let mut t = Test::new();
        t.go(1.0);
        let (p, l) = (t.project.clone(), t.library.clone());
        Test::page(|page| t.preview.step(1, &p, &l, page));
        assert_eq!(t.preview.position, Time::of(31, Rate::new(30, 1)));
        Test::page(|page| t.preview.step(-99, &p, &l, page));
        assert_eq!(t.preview.position, Time::ZERO);
    }

    #[test]
    fn another_sound_track() {
        let mut t = Test::new();
        t.project.clips[0].track = 1;
        assert_eq!(t.go(0.0), "", "it isn't known yet which there are");
        let out = t.hear(1, "state=paused position=0");
        assert!(out.contains(".set media-1 audio=2"), "{out}");
        assert!(!t.hear(1, "state=paused position=0").contains(".set"));
    }

    #[test]
    fn music_goes_along() {
        let mut t = Test::new();
        t.preview.set_track(Some(Path::new("/m.mp3")));
        t.go(3.0);
        let track = t.preview.track.as_ref().unwrap().number;
        let now = t.now().number;
        t.play(1);
        t.hear(now, "state=playing position=3.0");
        let out = t.hear(track, "state=playing position=0 duration=4");
        assert!(
            out.contains(&format!(".seek media-{track} position=3.0")),
            "{out}"
        );
        assert!(t.preview.is_track_heard());
        t.later(2.0);
        assert!(!t.preview.is_track_heard(), "it is shorter");
        t.preview.set_track(None);
        assert!(t.preview.track.is_none());
    }
}
