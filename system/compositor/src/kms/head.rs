//! What a screen of our own can do, however we get to it: [`card`](super::card) is for KMS, and [`fbdev`](super::fbdev) for
//! older drivers.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::math::{IVec2, UVec2};

use crate::pointer::Pointer;
use crate::software::output::{Fill, Format, Output};

/// A size, and how often there is a new picture
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mode {
    pub size: UVec2,
    /// For 1000 seconds, or 0 if nobody knows
    pub refresh: u32,
}

impl Mode {
    /// `1024x768`, or `1024x768@60`. Without the second part, any is good.
    pub fn parse(text: &str) -> Option<Self> {
        let (size, refresh) = match text.split_once('@') {
            Some((size, refresh)) => (size, refresh.parse::<f32>().ok()?),
            None => (text, 0.0),
        };
        let (width, height) = size.split_once('x')?;
        let size = UVec2::new(width.trim().parse().ok()?, height.trim().parse().ok()?);
        let is_possible = size.min_element() > 0 && (0.0..1000.0).contains(&refresh);
        is_possible.then_some(Self {
            size,
            refresh: (refresh * 1000.0).round() as u32,
        })
    }

    /// Which of them comes closest: one of the same size, with that refresh rate if it says one
    pub fn find(self, all: &[Self]) -> Option<usize> {
        let same = all.iter().enumerate().filter(|(_, m)| m.size == self.size);
        let far = |mode: &Self| match self.refresh {
            0 => 0,
            wanted => mode.refresh.abs_diff(wanted),
        };
        // The first one is the best for the screen.
        same.min_by_key(|(i, mode)| (far(mode), *i)).map(|(i, _)| i)
    }

    /// The time from one picture to the next
    pub fn interval(self) -> Duration {
        let refresh = match self.refresh {
            0 => 60_000,
            refresh => refresh.clamp(10_000, 500_000),
        };
        Duration::from_nanos(1_000_000_000_000 / u64::from(refresh))
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.size.x, self.size.y)?;
        match self.refresh {
            0 => Ok(()),
            refresh => write!(f, "@{}", (refresh as f32 / 10.0).round() / 100.0),
        }
    }
}

/// How many bits of a pixel are about its color, as people know it
pub fn depth_of(format: Format) -> u32 {
    match format {
        Format::Xrgb1555 => 15,
        other => other.bits(),
    }
}

/// Which of the formats that a screen has is the one for a depth. With nothing wanted, it is the best one.
pub fn format_for(depth: Option<u32>, all: &[Format]) -> Option<Format> {
    let wanted = match depth {
        // The same colors
        Some(24 | 32) => [32, 24].as_slice(),
        Some(depth) => &[depth],
        None => &[32, 24, 16, 15, 8, 4, 2, 1],
    };
    (wanted.iter()).find_map(|depth| all.iter().copied().find(|f| depth_of(*f) == *depth))
}

/// Whether it is time for the next picture
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Clock {
    #[default]
    Ready,
    /// The last one isn't on the screen yet, and the kernel says when it is.
    Flips(Instant),
    /// The kernel doesn't say so, but there is no point in another one before that.
    Until(Instant),
}

/// If the kernel hasn't said for so long that a picture is there, it has forgotten it.
const LOST: Duration = Duration::from_millis(500);

impl Clock {
    /// How long it still takes. Nothing if it is time.
    pub fn left(self, now: Instant) -> Option<Duration> {
        let end = match self {
            Self::Ready => return None,
            Self::Flips(since) => since + LOST,
            Self::Until(end) => end,
        };
        Some(end.saturating_duration_since(now)).filter(|left| !left.is_zero())
    }
}

/// What the pointer looks like, and where it points, in pixels of the screen
pub type Hand = Option<(Arc<Pointer>, IVec2)>;

pub trait Head: Output {
    /// Such as `DP-1`
    fn name(&self) -> &str;
    /// How large it is, in millimeters, if it says so
    fn millimeters(&self) -> Option<UVec2>;
    /// Those that it can show, and the best one first
    fn modes(&self) -> &[Mode];
    fn mode(&self) -> Mode;
    fn formats(&self) -> &[Format];
    /// Show this from now on. If that isn't possible, all stays as it was.
    fn change(&mut self, mode: Mode, format: Format) -> Result<(), String>;
    fn clock(&self) -> Clock;
    /// The kernel says that the last picture is there.
    fn flipped(&mut self) {}
    fn set_pointer(&mut self, hand: Hand);
    /// Someone else has the screen now.
    fn leave(&mut self);
    /// It is ours again. Nothing that was on it is there any more.
    fn enter(&mut self);
}

/// A screen that both the loop and whoever draws have
#[derive(Clone)]
pub struct Shared(pub Rc<RefCell<dyn Head>>);

impl Output for Shared {
    fn format(&self) -> Format {
        self.0.borrow().format()
    }

    fn show(&mut self, size: UVec2, fill: &mut Fill) -> Result<(), String> {
        self.0.borrow_mut().show(size, fill)
    }

    fn is_ready(&self) -> Option<bool> {
        self.0.borrow().is_ready()
    }

    fn is_lost(&self) -> bool {
        self.0.borrow().is_lost()
    }

    fn set_palette(&mut self, first: usize, colors: &[u32]) -> Result<(), String> {
        self.0.borrow_mut().set_palette(first, colors)
    }

    fn pointer(&self) -> Hand {
        self.0.borrow().pointer()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_as_text() {
        let mode = |x, y, refresh| Mode {
            size: UVec2::new(x, y),
            refresh,
        };
        assert_eq!(Mode::parse("1024x768"), Some(mode(1024, 768, 0)));
        assert_eq!(Mode::parse("640x480@59.94"), Some(mode(640, 480, 59_940)));
        for wrong in ["", "1024", "0x5", "1024x", "axb", "1x1@-5", "1x1@nan"] {
            assert_eq!(Mode::parse(wrong), None, "{wrong}");
        }
        for text in ["640x480@59.94", "640x480@60", "640x480"] {
            assert_eq!(Mode::parse(text).unwrap().to_string(), text);
        }
        let all = [
            mode(1920, 1080, 60_000),
            mode(1920, 1080, 144_000),
            mode(800, 600, 75_000),
        ];
        assert_eq!(mode(1920, 1080, 0).find(&all), Some(0));
        assert_eq!(mode(1920, 1080, 143_900).find(&all), Some(1));
        assert_eq!(mode(800, 600, 60_000).find(&all), Some(2));
        assert_eq!(mode(801, 600, 0).find(&all), None);
        assert_eq!(mode(1, 1, 50_000).interval(), Duration::from_millis(20));
    }

    #[test]
    fn formats_for_depths() {
        let all = [Format::Rgb565, Format::Rgb888, Format::Indexed8];
        assert_eq!(format_for(None, &all), Some(Format::Rgb888));
        assert_eq!(format_for(Some(32), &all), Some(Format::Rgb888));
        assert_eq!(format_for(Some(16), &all), Some(Format::Rgb565));
        assert_eq!(format_for(Some(8), &all), Some(Format::Indexed8));
        assert_eq!(format_for(Some(15), &all), None);
        assert_eq!(format_for(None, &[]), None);
    }

    #[test]
    fn a_picture_that_never_comes() {
        let now = Instant::now();
        assert_eq!(Clock::Ready.left(now), None);
        assert_eq!(Clock::Flips(now).left(now), Some(LOST));
        assert_eq!(Clock::Flips(now).left(now + LOST), None);
        let frame = Duration::from_millis(16);
        assert_eq!(Clock::Until(now + frame).left(now), Some(frame));
        assert_eq!(Clock::Until(now).left(now + frame), None);
    }
}
