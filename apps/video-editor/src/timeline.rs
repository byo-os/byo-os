//! Where things are on the timeline: from times to pixels and back.

use crate::media::Media;
use crate::project::{Clip, End, Project};
use crate::time::{Rate, Time};

/// How high its parts are
pub const RULER: f64 = 22.0;
pub const PICTURES: f64 = 44.0;
pub const WAVE: f64 = 28.0;
pub const TRACK: f64 = PICTURES + WAVE;
pub const SOUND: f64 = 26.0;
/// Between them
pub const GAP: f64 = 4.0;

/// How close to an end of a clip the pointer has to be to have that
const GRIP: f64 = 8.0;
/// What is free before the start and after the end
pub const MARGIN: f64 = 16.0;
/// Pixels per second
const CLOSEST: f64 = 600.0;
/// One mark of the ruler to the next with a time
const MARKS: f64 = 76.0;

/// What is drawn of a wave form at once
pub const PIECE: f64 = 240.0;
/// How wide one bar is, with what is free after it
pub const BAR: f64 = 4.0;

/// What a time is rounded to for the ruler, in seconds
const STEPS: [f64; 16] = [
    0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0,
    7200.0,
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timeline {
    pub width: f64,
    /// Pixels per second, or everything is shown
    zoom: Option<f64>,
    /// The same while something is dragged, so that nothing gets larger or smaller below the pointer
    held: Option<f64>,
    /// What is to the left of what is seen, in pixels
    pub offset: f64,
}

/// What the pointer is on
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hit {
    /// The time at the top, or nothing at all
    Ruler,
    Clip(u64),
    End(u64, End),
    Sound,
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            width: 800.0,
            zoom: None,
            held: None,
            offset: 0.0,
        }
    }
}

impl Timeline {
    /// Keep the scale while someone drags something that changes the length, or no longer
    pub fn hold(&mut self, is_held: bool, length: Time) {
        self.held = None;
        self.held = is_held.then(|| self.scale(length));
        self.scroll(0.0, length);
    }

    fn space(&self) -> f64 {
        (self.width - 2.0 * MARGIN).max(50.0)
    }

    /// Pixels per second if everything is shown
    fn whole(&self, length: Time) -> f64 {
        (self.space() / length.seconds().max(1.0)).min(CLOSEST)
    }

    pub fn scale(&self, length: Time) -> f64 {
        if let Some(held) = self.held {
            return held;
        }
        let whole = self.whole(length);
        self.zoom
            .map_or(whole, |z| z.clamp(whole, CLOSEST.max(whole)))
    }

    pub fn is_whole(&self, length: Time) -> bool {
        self.scale(length) <= self.whole(length)
    }

    /// Where a time is, in what is as wide as the whole timeline
    pub fn x(&self, time: Time, length: Time) -> f64 {
        MARGIN + time.seconds() * self.scale(length)
    }

    /// What is at a place that is seen
    pub fn time(&self, x: f64, length: Time) -> Time {
        let seconds = (x + self.offset - MARGIN) / self.scale(length);
        Time::from_seconds(seconds.max(0.0)).min(length)
    }

    fn most(&self, length: Time) -> f64 {
        let all = length.seconds() * self.scale(length) + 2.0 * MARGIN;
        (all - self.width).max(0.0)
    }

    pub fn scroll(&mut self, by: f64, length: Time) {
        self.offset = (self.offset + by).clamp(0.0, self.most(length));
    }

    /// Show it larger or smaller. What is at `x` stays there.
    pub fn zoom(&mut self, by: f64, x: f64, length: Time) {
        let at = (x + self.offset - MARGIN) / self.scale(length);
        let scale = self.scale(length) * by;
        self.zoom = (scale > self.whole(length)).then_some(scale.min(CLOSEST));
        self.offset = at * self.scale(length) + MARGIN - x;
        self.scroll(0.0, length);
    }

    pub fn show_all(&mut self) {
        self.zoom = None;
        self.offset = 0.0;
    }

    /// Scroll until a time can be seen. While it plays, whole pages are turned.
    pub fn reveal(&mut self, time: Time, length: Time) {
        let x = self.x(time, length) - self.offset;
        if x < 0.0 || x > self.width - MARGIN {
            self.scroll(x - self.width * 0.1, length);
        }
    }

    /// Where a bar for scrolling is, as shares of its width. Nothing if there is nothing to scroll.
    pub fn bar(&self, length: Time) -> Option<(f64, f64)> {
        let most = self.most(length);
        let all = most + self.width;
        (most > 1.0).then_some((self.offset / all, self.width / all))
    }

    /// Times that are written on the ruler: which, and where
    pub fn marks(&self, length: Time) -> Vec<(String, f64)> {
        let scale = self.scale(length);
        let step = STEPS.into_iter().find(|s| s * scale >= MARKS);
        let step = step.unwrap_or(STEPS[STEPS.len() - 1]);
        let first = ((self.offset - MARGIN - MARKS) / scale / step)
            .floor()
            .max(0.0);
        let numbers = (0..).map(|i| (first + f64::from(i)) * step);
        let numbers = numbers.take_while(|s| {
            let x = MARGIN + s * scale;
            x < self.offset + self.width && *s <= length.seconds().max(1.0) + 1e-6
        });
        let marks = numbers.map(|seconds| {
            let time = Time::from_seconds(seconds);
            let text = match step < 1.0 {
                true => {
                    let text = time.show();
                    text[..text.len() - 1].to_owned()
                }
                false => time.show_short(),
            };
            (text, MARGIN + seconds * scale)
        });
        marks.collect()
    }

    pub fn hit(&self, project: &Project, x: f64, y: f64) -> Hit {
        let length = project.length();
        if y < RULER {
            return Hit::Ruler;
        }
        if y > RULER + TRACK + GAP / 2.0 {
            return match project.sound {
                Some(_) => Hit::Sound,
                None => Hit::Ruler,
            };
        }
        let x = x + self.offset;
        let mut best = Hit::Ruler;
        for (start, clip) in project.starts() {
            let (left, right) = (self.x(start, length), self.x(start + clip.length(), length));
            if x < left - GRIP / 2.0 {
                break;
            }
            if x > right + GRIP / 2.0 {
                continue;
            }
            // A narrow one is still more than its ends.
            let grip = GRIP.min((right - left) / 4.0);
            best = if x < left + grip && x >= left {
                Hit::End(clip.id, End::Start)
            } else if x > right - grip {
                Hit::End(clip.id, End::End)
            } else if x >= left {
                Hit::Clip(clip.id)
            } else {
                best
            };
            if x <= right {
                break;
            }
        }
        best
    }

    /// Before which clip something goes that is dropped there
    pub fn index(&self, project: &Project, x: f64) -> usize {
        let length = project.length();
        let x = x + self.offset;
        let middles = project.starts().map(|(start, clip)| {
            let (left, right) = (self.x(start, length), self.x(start + clip.length(), length));
            (left + right) / 2.0
        });
        middles.take_while(|m| *m < x).count()
    }

    /// The part of a clip that can be seen, with a bit around it, in pixels from its left edge
    fn seen(&self, left: f64, width: f64) -> (f64, f64) {
        let from = (self.offset - left - PIECE).clamp(0.0, width);
        let to = (self.offset + self.width - left + PIECE).clamp(0.0, width);
        (from, to)
    }

    /// The small pictures of a clip that can be seen: which time of the file, and where from its left edge.
    /// `width` is how wide each is.
    pub fn pictures(
        &self,
        clip: &Clip,
        start: Time,
        length: Time,
        (media, width): (&Media, f64),
    ) -> Vec<(Time, f64)> {
        let scale = self.scale(length);
        let (left, all) = (self.x(start, length), clip.length().seconds() * scale);
        let (from, to) = self.seen(left, all);
        // The same ones are good for a while when it is zoomed.
        let seconds = width / scale * clip.speed as f64 / 100.0;
        let grid = Time::from_seconds(2_f64.powf((seconds / 1.5).log2().ceil()).max(0.02));
        let count = (all / width).ceil() as i64;
        let first = (from / width).floor() as i64;
        let numbers = (first..count).take_while(|i| *i as f64 * width < to);
        let pictures = numbers.map(|i| {
            let x = i as f64 * width;
            let inside = Time::from_seconds((x + width / 2.0) / scale).min(clip.length());
            let time = clip.from + inside.of_original(clip.speed);
            let time = Time(time.0 / grid.0 * grid.0).clamp(clip.from, clip.to);
            // Nothing begins at the very end.
            let last = (media.length - media.least()).max(Time::ZERO);
            (media.snap(time).min(last), x)
        });
        pictures.collect()
    }

    /// The pieces of a wave form that can be seen: the number of each. All are [`PIECE`] wide.
    pub fn pieces(&self, left: f64, width: f64) -> std::ops::Range<i64> {
        let (from, to) = self.seen(left, width);
        (from / PIECE).floor() as i64..(to / PIECE).ceil() as i64
    }
}

/// How loud a file is, in parts of a second
pub const PEAKS: i64 = 50;

/// How high the bars of a piece of a wave form are, from 0 to 1. `peaks` are those of the file, [`PEAKS`] for each
/// second.
pub fn bars(clip: &Clip, peaks: &[u8], piece: i64, scale: f64) -> Vec<f64> {
    let width = clip.length().seconds() * scale;
    let count = (PIECE / BAR) as i64;
    let rate = Rate::new(PEAKS, 1);
    let at = |x: f64| {
        let inside = Time::from_seconds(x / scale).min(clip.length());
        let time = clip.from + inside.of_original(clip.speed);
        usize::try_from(rate.count(time)).unwrap_or(0)
    };
    let bars = (0..count).map(|i| piece as f64 * PIECE + i as f64 * BAR);
    let bars = bars.take_while(|x| *x < width).map(|x| {
        let (from, to) = (at(x), at(x + BAR));
        let most = peaks.get(from..to.max(from + 1).min(peaks.len()));
        let most = most.and_then(|p| p.iter().max()).copied().unwrap_or(0);
        // Quiet sounds can be seen, too.
        let height = (f64::from(most) / 255.0).sqrt() * clip.volume as f64 / 100.0;
        height.min(1.0)
    });
    bars.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::tests::made;
    use crate::project::tests::two;

    fn seconds(s: f64) -> Time {
        Time::from_seconds(s)
    }

    /// Fifteen seconds with 100 pixels each
    fn view() -> Timeline {
        Timeline {
            width: 1500.0 + 2.0 * MARGIN,
            ..Timeline::default()
        }
    }

    #[test]
    fn places_and_times() {
        let mut t = view();
        let length = seconds(15.0);
        assert_eq!(t.scale(length), 100.0);
        assert_eq!(t.x(seconds(2.0), length), 216.0);
        assert_eq!(t.time(216.0, length), seconds(2.0));
        assert_eq!(t.time(-50.0, length), Time::ZERO);
        assert_eq!(t.time(9999.0, length), length);
        assert!(t.bar(length).is_none());
        // What is below the pointer stays there.
        t.zoom(4.0, 516.0, length);
        assert_eq!(t.time(516.0, length), seconds(5.0));
        assert_eq!(t.x(seconds(5.0), length) - t.offset, 516.0);
        assert!(!t.is_whole(length) && t.bar(length).is_some());
        t.scroll(1e9, length);
        assert_eq!(t.time(t.width, length), length);
        t.zoom(0.01, 0.0, length);
        assert!(t.is_whole(length));
        assert_eq!(t.offset, 0.0);
        t.hold(true, length);
        assert_eq!(
            t.scale(seconds(3.0)),
            100.0,
            "it is shorter while someone drags it"
        );
        t.hold(false, seconds(3.0));
        assert_eq!(t.scale(seconds(3.0)), 500.0);
    }

    #[test]
    fn seeing_the_playhead() {
        let mut t = view();
        let length = seconds(15.0);
        t.zoom(2.0, 0.0, length);
        t.reveal(seconds(1.0), length);
        assert_eq!(t.offset, 0.0);
        t.reveal(seconds(12.0), length);
        let x = t.x(seconds(12.0), length) - t.offset;
        assert!((0.0..t.width).contains(&x), "{x}");
    }

    #[test]
    fn what_the_pointer_is_on() {
        let (mut p, _) = two();
        let t = view();
        let y = RULER + 10.0;
        assert_eq!(t.hit(&p, 500.0, 5.0), Hit::Ruler);
        assert_eq!(t.hit(&p, 500.0, y), Hit::Clip(1));
        assert_eq!(t.hit(&p, MARGIN + 2.0, y), Hit::End(1, End::Start));
        assert_eq!(t.hit(&p, 1012.0, y), Hit::End(1, End::End));
        assert_eq!(t.hit(&p, 1018.0, y), Hit::End(2, End::Start));
        assert_eq!(t.hit(&p, 1518.0, y), Hit::End(2, End::End));
        assert_eq!(t.hit(&p, 1530.0, y), Hit::Ruler);
        let below = RULER + TRACK + GAP + 5.0;
        assert_eq!(t.hit(&p, 500.0, below), Hit::Ruler);
        p.sound = Some(crate::project::Sound {
            path: "/a".into(),
            volume: 100,
        });
        assert_eq!(t.hit(&p, 500.0, below), Hit::Sound);
    }

    #[test]
    fn where_something_is_dropped() {
        let (p, _) = two();
        let t = view();
        let at = [0.0, 400.0, 700.0, 1200.0, 1400.0].map(|x| t.index(&p, x));
        assert_eq!(at, [0, 0, 1, 1, 2]);
    }

    #[test]
    fn times_on_the_ruler() {
        let mut t = view();
        let marks = t.marks(seconds(15.0));
        assert_eq!(marks.len(), 16);
        assert_eq!(marks[2], ("0:02".to_owned(), 216.0));
        t.zoom(5.0, 0.0, seconds(15.0));
        let marks = t.marks(seconds(15.0));
        assert_eq!(marks[1].0, "0:00.2");
        assert!(marks.len() < 30, "only what can be seen");
        assert_eq!(Timeline::default().marks(Time::ZERO)[0].0, "0:00.0");
    }

    #[test]
    fn small_pictures() {
        let (p, library) = two();
        let t = view();
        let media = &library[&p.clips[0].path];
        let all = t.pictures(&p.clips[0], Time::ZERO, p.length(), (media, 80.0));
        assert_eq!(all.len(), 13);
        assert_eq!(all[1].1, 80.0);
        assert!(all.iter().all(|(time, _)| *time <= seconds(10.0)));
        assert!(all.is_sorted());
        // Only those that can be seen
        let long = made("l.mp4", 3600, (100, 100), Rate::new(25, 1));
        let clip = Clip::new(1, &long.path, long.length);
        let mut t = view();
        t.zoom(1000.0, 0.0, long.length);
        t.scroll(100_000.0, long.length);
        let all = t.pictures(&clip, Time::ZERO, long.length, (&long, 80.0));
        assert!((10..40).contains(&all.len()), "{}", all.len());
    }

    #[test]
    fn wave_forms() {
        let (p, _) = two();
        // It is loud from the fifth second on.
        let peaks: Vec<u8> = (0..500).map(|i| if i < 250 { 0 } else { 255 }).collect();
        let t = view();
        assert_eq!(t.pieces(MARGIN, 1000.0), 0..5);
        assert_eq!(bars(&p.clips[0], &peaks, 0, 100.0), [0.0; 60]);
        assert_eq!(bars(&p.clips[0], &peaks, 3, 100.0), [1.0; 60]);
        // The last piece isn't full.
        assert_eq!(bars(&p.clips[0], &peaks, 4, 100.0).len(), 10);
        assert_eq!(bars(&p.clips[0], &[], 0, 100.0), [0.0; 60]);
    }
}
