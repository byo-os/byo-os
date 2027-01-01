//! Pictures that move, for when nobody is there. Each draws one picture after the other on a sheet.
//!
//! Most of them are our own versions of well-known ones from all systems that we have themes of.

mod balloons;
mod basics;
mod calm;
mod classics;
mod depth;
mod fun;
mod light;
mod verbs;

use std::sync::Arc;

use tiny_skia::{IntSize, Pixmap};

use crate::draw::Sheet;
use crate::walls;

/// Where they are in the settings
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Basic,
    Classic,
    Calm,
    Fun,
}

impl Group {
    pub const ALL: [Self; 4] = [Self::Basic, Self::Classic, Self::Calm, Self::Fun];

    pub fn label(self) -> &'static str {
        match self {
            Self::Basic => tr_later!("screen savers", "Basic"),
            // Translators: A group of screen savers as they were in the past
            Self::Classic => tr_later!("Classics"),
            Self::Calm => tr_later!("mood", "Calm"),
            Self::Fun => tr_later!("Playful"),
        }
    }
}

/// When a picture is for
#[derive(Debug, Clone, Default)]
pub struct Now {
    /// Seconds since it began
    pub time: f32,
    /// Seconds since the last picture
    pub step: f32,
    /// The time as people read it, such as `20:47`, and the day
    pub clock: String,
    pub date: String,
}

/// Gives pictures for a slide show, as RGBA of a size. Each number is another one, without an end.
pub type Pictures = Arc<dyn Fn(usize, (u32, u32)) -> Option<Vec<u8>> + Send + Sync>;

/// What a saver is for
#[derive(Clone)]
pub struct Ask {
    pub size: (u32, u32),
    /// Another number makes another one.
    pub seed: u64,
    /// What someone wants to have shown
    pub text: String,
    /// The wallpaper as RGBA of that size, for those that do something with it
    pub wall: Option<Vec<u8>>,
    pub pictures: Option<Pictures>,
}

impl Ask {
    pub fn new(size: (u32, u32), seed: u64) -> Self {
        Self {
            size: (size.0.max(1), size.1.max(1)),
            seed,
            text: String::new(),
            wall: None,
            pictures: None,
        }
    }

    fn sheet(&self) -> Sheet {
        Sheet::new(self.size.0, self.size.1)
    }

    fn high(&self) -> f32 {
        self.size.1 as f32
    }

    fn wide(&self) -> f32 {
        self.size.0 as f32
    }

    /// The wallpaper, or one of ours
    fn wall(&self) -> Pixmap {
        let size = IntSize::from_wh(self.size.0, self.size.1);
        let own = self.wall.clone().zip(size);
        let own = own.and_then(|(data, size)| Pixmap::from_vec(data, size));
        own.unwrap_or_else(|| {
            let wall = walls::find("swell").expect("it is one of ours");
            let mut sheet = self.sheet();
            sheet
                .map
                .data_mut()
                .copy_from_slice(&wall.draw(self.size, true));
            sheet.map
        })
    }
}

pub trait Saver: Send {
    /// What was drawn before is still on the sheet.
    fn draw(&mut self, sheet: &mut Sheet, now: &Now);
}

pub struct About {
    pub id: &'static str,
    pub label: &'static str,
    pub group: Group,
    /// What one sees, in a few words
    pub note: &'static str,
    /// The themes that it goes well with, by their IDs
    pub themes: &'static [&'static str],
    /// More lines than this don't make it better, only slower.
    pub lines: u32,
    make: fn(&Ask) -> Box<dyn Saver>,
}

impl About {
    pub fn make(&self, ask: &Ask) -> Box<dyn Saver> {
        (self.make)(ask)
    }

    /// How large it should be drawn for a screen. What shows it makes it larger again.
    pub fn size_for(&self, (width, height): (u32, u32), lines: u32) -> (u32, u32) {
        let lines = self.lines.min(lines).max(16);
        // On a phone, the short side is what counts.
        let short = width.min(height).max(1);
        let scale = (f64::from(lines) / f64::from(short)).min(1.0);
        let of = |x: u32| ((f64::from(x) * scale).round() as u32).max(1);
        (of(width), of(height))
    }
}

/// All of them, in the order that they are shown in
pub fn all() -> impl Iterator<Item = &'static About> {
    let all = basics::ALL.iter().chain(classics::ALL).chain(depth::ALL);
    let all = all
        .chain(calm::ALL)
        .chain(verbs::ALL)
        .chain(balloons::ALL)
        .chain(fun::ALL);
    Group::ALL
        .into_iter()
        .flat_map(move |group| all.clone().filter(move |a| a.group == group))
}

pub fn find(id: &str) -> Option<&'static About> {
    all().find(|a| a.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now(time: f32, step: f32) -> Now {
        Now {
            time,
            step,
            clock: "20:47".to_owned(),
            date: "Friday, 1 January".to_owned(),
        }
    }

    #[test]
    fn all_of_them_move() {
        for (i, about) in all().enumerate() {
            let id = about.id;
            assert!(all().take(i).all(|a| a.id != id), "{id} twice");
            assert_eq!(find(id).unwrap().label, about.label);
            let mut sheet = Sheet::new(128, 80);
            let mut saver = about.make(&Ask::new((128, 80), 4));
            let (mut seen, mut last) = (0, Vec::new());
            for i in 0..60 {
                saver.draw(&mut sheet, &now(i as f32 * 0.25, 0.25));
                let data = sheet.map.data();
                assert!(data.chunks(4).all(|p| p[3] == 255), "{id} has holes");
                seen += usize::from(data != last);
                last = data.to_vec();
            }
            let least = if id == "black" { 1 } else { 12 };
            assert!(seen >= least, "{id}: {seen}");
        }
    }

    /// People have screens of any shape, and the computer may have slept in between.
    #[test]
    fn strange_sizes_and_times() {
        for about in all() {
            for size in [(1, 1), (3, 90), (200, 9)] {
                let mut sheet = Sheet::new(size.0, size.1);
                let mut saver = about.make(&Ask::new(size, 9));
                for (time, step) in [
                    (0.0, 0.0),
                    (0.5, 0.5),
                    (0.5, 0.0),
                    (90.0, 89.5),
                    (4e5, 0.016),
                ] {
                    saver.draw(&mut sheet, &now(time, step));
                }
            }
        }
    }

    #[test]
    fn sizes() {
        let about = find("pipes").unwrap();
        let (w, h) = about.size_for((3840, 2160), 4000);
        assert_eq!(h, about.lines);
        assert!((f64::from(w) / f64::from(h) - 16.0 / 9.0).abs() < 0.01);
        assert_eq!(about.size_for((300, 200), 4000), (300, 200));
        assert_eq!(about.size_for((1080, 2400), 540), (540, 1200));
    }
}
