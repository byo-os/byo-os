//! Pictures that move, for when nobody is there. Each draws one picture after the other on a sheet.
//!
//! Most of them are our own versions of well-known ones from all systems that we have themes of.

mod balloons;
mod basics;
mod calm;
mod classics;
mod crashes;
mod depth;
mod fun;
mod light;
mod look;
mod options;
mod street;
mod verbs;

use std::sync::Arc;

use tiny_skia::{IntSize, Pixmap};

use crate::draw::Sheet;
use crate::text::{Font, Line, Writer, Writing};
use crate::walls;

use options::{Chosen, Tint};
pub use options::{Kind, Setting, Values, of_saver, with, without};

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

/// Draws things that we have elsewhere, as RGBA with how wide and high it is: `card:hearts-10` or `emoji:🥐`, about as high as asked.
pub type Pieces = Arc<dyn Fn(&str, u32) -> Option<(u32, u32, Vec<u8>)> + Send + Sync>;

/// Translates a text of this crate, with what is put in by name, and another form for other numbers than 1.
pub type Words = Arc<dyn Fn(&str, &[(&str, String)], Option<(&str, u32)>) -> String + Send + Sync>;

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
    pub pieces: Option<Pieces>,
    /// Without it, texts are in English.
    pub words: Option<Words>,
    /// For letters that our own fonts don't have
    pub writer: Option<Writer>,
    /// What someone has changed about it
    pub values: Values,
    chosen: Chosen,
}

impl Ask {
    pub fn new(size: (u32, u32), seed: u64) -> Self {
        Self {
            size: (size.0.max(1), size.1.max(1)),
            seed,
            text: String::new(),
            wall: None,
            pictures: None,
            pieces: None,
            words: None,
            writer: None,
            values: Values::default(),
            chosen: Chosen::default(),
        }
    }

    fn number(&self, id: &str) -> f32 {
        self.chosen.number(id)
    }

    fn is(&self, id: &str) -> bool {
        self.chosen.is(id)
    }

    fn choice(&self, id: &str) -> String {
        self.chosen.choice(id)
    }

    fn tint(&self) -> Tint {
        self.chosen.tint()
    }

    /// One of the things that `pieces` has, if it is there
    fn piece(&self, name: &str, height: f32) -> Option<Pixmap> {
        let height = height.round().clamp(1.0, 1024.0) as u32;
        let (wide, high, mut rgba) = self.pieces.as_ref()?(name, height)?;
        for pixel in rgba.as_chunks_mut::<4>().0 {
            let alpha = u16::from(pixel[3]);
            pixel[..3]
                .iter_mut()
                .for_each(|c| *c = ((u16::from(*c) * alpha + 127) / 255) as u8);
        }
        Pixmap::from_vec(rgba, IntSize::from_wh(wide, high)?)
    }

    fn speech(&self) -> Speech {
        Speech {
            words: self.words.clone(),
            writing: Writing::new(self.writer.clone()),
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

/// Says things in the language of whoever watches.
struct Speech {
    words: Option<Words>,
    writing: Writing,
}

fn in_english(text: &str, arguments: &[(&str, String)]) -> String {
    let put =
        |text: String, (name, value): &(&str, String)| text.replace(&format!("{{{name}}}"), value);
    // The context is only for translators.
    let text = text.split_once('\u{4}').map_or(text, |t| t.1);
    arguments.iter().fold(text.to_owned(), put)
}

impl Speech {
    fn text(&self, text: &str) -> String {
        let words = self.words.as_ref();
        words.map_or_else(|| in_english(text, &[]), |w| w(text, &[], None))
    }

    /// A text in lines that are at most so wide. It is in English if nobody can write the letters of the translation.
    fn say(
        &mut self,
        text: &str,
        arguments: &[(&str, String)],
        font: Font,
        width: Option<f32>,
    ) -> Arc<Vec<Line>> {
        let said = self.words.as_ref().map(|w| w(text, arguments, None));
        let said = said.and_then(|t| self.writing.lines(&t, font, width));
        let lines = said.or_else(|| {
            let text = in_english(text, arguments);
            self.writing.lines(&text, font, width)
        });
        lines.unwrap_or_default()
    }

    /// One line with a number, which is `{count}`
    fn count(&mut self, (one, many): (&str, &str), count: u32, font: Font) -> Line {
        let said = self
            .words
            .as_ref()
            .map(|w| w(one, &[], Some((many, count))));
        let lines = said.and_then(|t| self.writing.lines(&t, font, None));
        lines.and_then(|l| l.first().cloned()).unwrap_or_else(|| {
            let text = if count == 1 { one } else { many };
            let text = in_english(text, &[("count", count.to_string())]);
            self.writing.line(&text, font)
        })
    }
}

pub trait Saver: Send {
    /// What was drawn before is still on the sheet.
    fn draw(&mut self, sheet: &mut Sheet, now: &Now);
}

/// Makes a saver faster or slower.
struct Paced(Box<dyn Saver>, f32);

impl Saver for Paced {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let now = Now {
            time: now.time * self.1,
            step: now.step * self.1,
            ..now.clone()
        };
        self.0.draw(sheet, &now);
    }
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
    /// What people can change. `speed` works for all that have it.
    pub settings: &'static [Setting],
    make: fn(&Ask) -> Box<dyn Saver>,
}

impl About {
    pub fn make(&self, ask: &Ask) -> Box<dyn Saver> {
        let mut ask = ask.clone();
        ask.chosen = Chosen {
            settings: self.settings,
            values: std::mem::take(&mut ask.values),
        };
        let saver = (self.make)(&ask);
        match ask.number("speed") {
            1.0 => saver,
            speed => Box::new(Paced(saver, speed)),
        }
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
    use std::hash::{Hash, Hasher};
    use std::sync::atomic::Ordering;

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

    /// Draws one picture after the other, and remembers what they were like.
    struct Watched {
        saver: Box<dyn Saver>,
        sheet: Sheet,
        time: f32,
        seen: Vec<u64>,
    }

    impl Watched {
        fn new(about: &About, values: &str, size: (u32, u32)) -> Self {
            let mut ask = Ask::new(size, 5);
            ask.values = Values::parse(values);
            ask.pieces = Some(Arc::new(|name, high| {
                let color = name
                    .bytes()
                    .fold(40_u8, |a, b| a.wrapping_mul(7).wrapping_add(b));
                let pixel = [color, 255 - color, 128, 255];
                name.starts_with("emoji:")
                    .then(|| (high, high, pixel.repeat((high * high) as usize)))
            }));
            Self {
                saver: about.make(&ask),
                sheet: ask.sheet(),
                time: 0.0,
                seen: Vec::new(),
            }
        }

        fn get(&mut self, i: usize) -> u64 {
            while self.seen.len() <= i {
                // Later, it goes faster, as some things only happen from time to time.
                let step = if self.seen.len() < 30 { 0.05 } else { 0.25 };
                let now = Now {
                    time: self.time,
                    step,
                    clock: "12:34".to_owned(),
                    date: "Monday".to_owned(),
                };
                self.time += step;
                self.saver.draw(&mut self.sheet, &now);
                let mut hasher = std::hash::DefaultHasher::new();
                self.sheet.map.data().hash(&mut hasher);
                self.seen.push(hasher.finish());
            }
            self.seen[i]
        }
    }

    /// What is wrong with the settings of one
    fn useless(about: &About) -> Vec<String> {
        // Most can be seen in a small one. In the other one, small things can be even smaller.
        let sizes = [((96, 64), 150), ((400, 300), 300)];
        let mut usual = sizes.map(|(size, _)| Watched::new(about, "", size));
        let mut again = Watched::new(about, "", sizes[0].0);
        if (0..20).any(|i| usual[0].get(i) != again.get(i)) {
            return vec![format!("{} is chance", about.id)];
        }
        let mut all = Vec::new();
        for setting in about.settings {
            let values = match setting.kind {
                Kind::Range { from, to, .. } => vec![from.to_string(), to.to_string()],
                Kind::Choice(all) => all[1..].iter().map(|c| c.0.to_owned()).collect(),
                Kind::Switch(is_on) => vec![(!is_on).to_string()],
            };
            for value in values {
                let value = format!("{}={value}", setting.id);
                let is_same = sizes.iter().zip(&mut usual).all(|((size, count), usual)| {
                    let mut other = Watched::new(about, &value, *size);
                    (0..*count).all(|i| usual.get(i) == other.get(i))
                });
                if is_same {
                    all.push(format!("{}: {value} does nothing", about.id));
                }
            }
        }
        all
    }

    #[test]
    fn each_setting_changes_something() {
        // Pictures are read by a thread, so they come at any time.
        let all: Vec<_> = all().filter(|a| a.id != "pictures").collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let wrong = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    while let Some(about) = all.get(next.fetch_add(1, Ordering::Relaxed)) {
                        wrong.lock().unwrap().extend(useless(about));
                    }
                });
            }
        });
        let wrong = wrong.into_inner().unwrap();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn they_speak_the_language_of_people() {
        let mut ask = Ask::new((64, 40), 1);
        let text = |lines: &[Line]| lines.iter().map(|l| l.parts.len()).sum::<usize>();
        let say = |ask: &Ask, width| {
            let drive = ("drive", "A".to_owned());
            let text = "a context\u{4}Not ready reading drive {drive}";
            ask.speech().say(text, &[drive], Font::Mono, width)
        };
        // Without any, it is in English.
        assert_eq!(text(&say(&ask, None)), "Not ready reading drive A".len());
        assert!(say(&ask, Some(8.0)).len() > 1);
        ask.words = Some(Arc::new(|_, arguments, several| match several {
            Some((_, n)) => format!("{n} Schafe"),
            None => format!("Lesefehler {}", arguments[0].1),
        }));
        assert_eq!(text(&say(&ask, None)), "Lesefehler A".len());
        let sheep = ("{count} sheep", "{count} sheep");
        let line = ask.speech().count(sheep, 12, Font::Round);
        assert_eq!(line.parts.len(), "12 Schafe".len());
        // Nobody can write this, so it is in English again.
        ask.words = Some(Arc::new(|_, _, _| "قراءة".to_owned()));
        assert_eq!(text(&say(&ask, None)), "Not ready reading drive A".len());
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
