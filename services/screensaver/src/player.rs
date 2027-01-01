//! Draws one saver, picture after picture, in a thread of its own.

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use byo_kit::formats;
use byo_kit::out::SharedOut;
use byo_kit::wallpaper::{self, Fit};
use byo_scenes::draw::Sheet;
use byo_scenes::savers::{About, Ask, Now};
use byo_scenes::text::{Font, has_all};

use crate::memory::Memories;
use crate::slides;

/// How many pictures there are in a second at most, for those that are quickly drawn, and for the others
const FAST: Duration = Duration::from_micros(16_600);
const USUAL: Duration = Duration::from_micros(33_300);
/// What takes longer than this is drawn with fewer pixels.
const SLOW: Duration = Duration::from_millis(26);
const LEAST: u32 = 240;
/// Nobody wants to see a jump after the computer has slept or was busy.
const STEP: f32 = 0.25;
/// How long to wait for the compositor, if it says nothing
const PATIENCE: Duration = Duration::from_secs(2);

/// How many lines there were the last time, for each saver that was too slow. It is found out again once this starts again.
static LINES: Mutex<Vec<(&str, u32)>> = Mutex::new(Vec::new());

/// What someone wants to see
#[derive(Clone)]
pub struct Wish {
    pub about: &'static About,
    /// In pixels
    pub size: (u32, u32),
    /// How many lines are enough
    pub lines: u32,
    pub seed: u64,
    pub text: String,
    /// What is behind the windows, and how it fits
    pub wall: Option<(std::path::PathBuf, Fit)>,
    pub is_light: bool,
    /// The folder for slide shows
    pub folder: std::path::PathBuf,
    /// Less often, such as on battery power
    pub is_calm: bool,
}

pub enum Tell {
    Release(u64),
    /// The answer to `?frame`, and whether that was one
    Frame(bool),
    /// The view that shows it now, which is asked when it is time for another picture. Without one, as it is that of
    /// `byo-lock`, only the clock counts.
    View(Option<String>),
}

/// It ends when this does.
pub struct Player {
    pub number: u64,
    tell: Sender<Tell>,
}

impl Player {
    /// `ready` is called once there is something to see.
    pub fn start(
        number: u64,
        wish: Wish,
        out: SharedOut,
        ready: impl FnOnce((u32, u32)) + Send + 'static,
    ) -> Self {
        let (tell, heard) = channel();
        let run = move || play(number, &wish, &out, ready, &heard);
        let thread = std::thread::Builder::new().name(format!("saver-{number}"));
        if let Err(e) = thread.spawn(run) {
            tracing::error!("can't start a thread: {e}");
        }
        Self { number, tell }
    }

    pub fn tell(&self, tell: Tell) {
        // If it has ended, that is known already.
        let _ = self.tell.send(tell);
    }
}

pub fn buffer(number: u64) -> String {
    format!("pixels-{number}")
}

fn known(id: &str) -> Option<u32> {
    let lines = LINES.lock().ok()?;
    lines.iter().find(|l| l.0 == id).map(|l| l.1)
}

fn learn(id: &'static str, lines: u32) {
    if let Ok(mut all) = LINES.lock() {
        all.retain(|l| l.0 != id);
        all.push((id, lines));
    }
}

/// What the saver is drawn with
fn begin(wish: &Wish, lines: u32) -> (Ask, Sheet) {
    let size = wish.about.size_for(wish.size, lines);
    let mut ask = Ask::new(size, wish.seed);
    ask.text.clone_from(&wish.text);
    let wall = wish.wall.as_ref();
    let wall = wall.and_then(|(path, fit)| wallpaper::of(path, size, *fit, [0; 3], wish.is_light));
    let wall = wall.unwrap_or_else(|| wallpaper::own(size, wish.is_light));
    ask.wall = Some(wall.rgba);
    if wish.about.id == "pictures" {
        ask.pictures = slides::of_folder(&wish.folder, wish.seed);
    }
    let sheet = Sheet::new(size.0, size.1);
    (ask, sheet)
}

struct Clock {
    last: Instant,
    minute: Option<i64>,
    now: Now,
}

impl Clock {
    fn new() -> Self {
        Self {
            last: Instant::now(),
            minute: None,
            now: Now::default(),
        }
    }

    fn next(&mut self) -> &Now {
        let step = self.last.elapsed().as_secs_f32().min(STEP);
        self.last = Instant::now();
        self.now.step = step;
        // Not the real time, so that nothing jumps after a pause.
        self.now.time += step;
        let minute = jiff::Timestamp::now().as_second() / 60;
        if self.minute.replace(minute) != Some(minute) {
            let time = jiff::Zoned::now();
            let of = |format| {
                let text = formats::time(&time, format);
                match has_all(&text, Font::Round) {
                    true => text,
                    false => time.strftime(&formats::shown(format)).to_string(),
                }
            };
            self.now.clock = of("%H:%M");
            self.now.date = of("%A, %-d %B");
        }
        &self.now
    }
}

fn play(
    number: u64,
    wish: &Wish,
    out: &SharedOut,
    ready: impl FnOnce((u32, u32)),
    heard: &Receiver<Tell>,
) {
    let id = wish.about.id;
    let mut lines = wish.lines.min(known(id).unwrap_or(u32::MAX));
    let (mut ask, mut sheet) = begin(wish, lines);
    let mut saver = wish.about.make(&ask);
    // Some pictures that nobody sees say how long it takes.
    let mut first = Now {
        clock: "0:00".into(),
        ..Now::default()
    };
    for _ in 0..3 {
        let mut most = Duration::ZERO;
        for _ in 0..3 {
            let start = Instant::now();
            saver.draw(&mut sheet, &first);
            most = most.max(start.elapsed());
            first.step = 0.033;
            first.time += first.step;
        }
        let used = sheet.map.height().min(sheet.map.width());
        if most <= SLOW || used <= LEAST {
            break;
        }
        let less = (SLOW.as_secs_f64() * 0.8 / most.as_secs_f64()).sqrt();
        lines = ((f64::from(used) * less) as u32).max(LEAST);
        learn(id, lines);
        (ask, sheet) = begin(wish, lines);
        saver = wish.about.make(&ask);
        first.time = 0.0;
    }
    sheet.clear([0.0; 3]);
    saver = wish.about.make(&ask);
    let size = (sheet.map.width(), sheet.map.height());
    tracing::info!("{id} is drawn with {}x{} pixels", size.0, size.1);

    let mut memory = Memories::new(size);
    let (buffer, mut view) = (buffer(number), None);
    let mut ready = Some(ready);
    let mut clock = Clock::new();
    let (mut seq, mut waits, mut next) = (0u64, false, Instant::now());
    let mut pace = USUAL;
    let mut slow = 0;
    loop {
        // Hear what there is, and wait until it is time.
        let now = Instant::now();
        let due = match waits || !memory.is_free() {
            true => next.max(now) + PATIENCE,
            false => next,
        };
        match heard.recv_timeout(due.saturating_duration_since(now)) {
            Ok(Tell::Release(frame)) => {
                memory.release(frame);
                continue;
            }
            Ok(Tell::Frame(is_right)) => {
                waits = false;
                if !is_right {
                    // Nobody draws that view yet, or any more.
                    next = Instant::now() + Duration::from_secs(1);
                }
                continue;
            }
            Ok(Tell::View(id)) => {
                (view, waits) = (id, false);
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
            // It can't be seen, or the compositor is busy.
            Err(RecvTimeoutError::Timeout) if waits || !memory.is_free() => continue,
            Err(RecvTimeoutError::Timeout) => {}
        }
        let start = Instant::now();
        saver.draw(&mut sheet, clock.next());
        let took = start.elapsed();
        pace = match took {
            _ if wish.is_calm => USUAL.max(took * 3),
            t if t < Duration::from_millis(7) => FAST,
            // In between, it stays as it is.
            t if t > Duration::from_millis(11) => USUAL.max(took * 5 / 4),
            _ => pace,
        };
        // Some only get slow after a while.
        slow = if took > SLOW * 2 { slow + 1 } else { 0 };
        if slow == 90 {
            let used = size.0.min(size.1);
            learn(id, (used * 2 / 3).max(LEAST));
        }
        next = start + pace;
        let props = match memory.show(sheet.map.data()) {
            Ok(Some(props)) => props,
            Ok(None) => continue,
            Err(e) => {
                tracing::error!("there is no memory for pictures: {e}");
                break;
            }
        };
        let asks = view.as_deref();
        if asks.is_some() {
            (seq, waits) = (seq + 1, true);
        }
        out.batch(|em| {
            em.upsert("buffer", &buffer, &props)?;
            match asks {
                // All of its numbers are its own.
                Some(view) => em.request("frame", number * 1_000_000 + seq % 1_000_000, view, &[]),
                None => Ok(()),
            }
        });
        if let Some(ready) = ready.take() {
            ready(size);
        }
    }
    out.batch(|em| em.destroy("buffer", &buffer));
    // The compositor may be about to open it.
    std::thread::sleep(Duration::from_millis(500));
    drop(memory);
}

/// Which player a `?frame` was from
pub fn of_frame(seq: u64) -> u64 {
    seq / 1_000_000
}

#[cfg(test)]
mod tests {
    use byo_kit::out::test_out;
    use byo_scenes::savers;

    use super::*;

    fn wish(id: &str, size: (u32, u32)) -> Wish {
        Wish {
            about: savers::find(id).unwrap(),
            size,
            lines: 120,
            seed: 1,
            text: String::new(),
            wall: None,
            is_light: false,
            folder: "/nowhere".into(),
            is_calm: false,
        }
    }

    #[test]
    fn it_waits_for_the_compositor() {
        let (out, take) = test_out();
        let (sender, is_ready) = channel();
        let player = Player::start(7, wish("starfield", (160, 100)), out, move |size| {
            sender.send(size).unwrap();
        });
        let size = is_ready.recv_timeout(Duration::from_secs(30)).unwrap();
        assert_eq!(size, (160, 100));
        std::thread::sleep(Duration::from_millis(400));
        // Nothing was released, so there are three.
        let text = take();
        assert_eq!(text.matches("+buffer pixels-7").count(), 3, "{text}");
        player.tell(Tell::View(Some("full".into())));
        player.tell(Tell::Release(3));
        std::thread::sleep(Duration::from_millis(200));
        let text = take();
        assert_eq!(text.matches("?frame 7000001 full").count(), 1, "{text}");
        // The view can't be seen.
        assert_eq!(text.matches("+buffer").count(), 1, "{text}");
        player.tell(Tell::Frame(true));
        std::thread::sleep(Duration::from_millis(200));
        assert!(take().contains("?frame 7000002 full"));
        assert_eq!(of_frame(7_000_002), 7);
        drop(player);
        std::thread::sleep(Duration::from_millis(200));
        assert!(take().contains("-buffer pixels-7"));
    }
}
