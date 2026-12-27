//! The slideshow: which picture is shown, and which ones are there before and after it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::library::File;

/// A video that can't be played doesn't stop everything.
const PATIENCE: Duration = Duration::from_secs(8);

/// One that is there now, shown or not
#[derive(Debug, Clone, PartialEq)]
pub struct Slide {
    pub number: u64,
    pub path: PathBuf,
    pub version: String,
    pub is_video: bool,
    pub is_shown: bool,
}

/// What a slide shows: where that is, its version, and whether it is a video
pub type Source = (PathBuf, String, bool);

pub struct Show {
    /// The files, for where one was at the end
    pub files: Vec<File>,
    sources: Vec<Source>,
    /// How many slides there were, from 1. The pictures start again after the last.
    number: u64,
    pub is_paused: bool,
    time: Duration,
    /// When the next one comes. A video says so itself.
    due: Option<Instant>,
    /// The window filled the screen before.
    pub was_full: bool,
}

impl Show {
    /// `files` and `sources` are as many, and not none.
    pub fn new(files: Vec<File>, sources: Vec<Source>, at: usize, time: Duration) -> Self {
        let mut show = Self {
            number: (files.len() + at) as u64,
            files,
            sources,
            is_paused: false,
            time,
            due: None,
            was_full: false,
        };
        show.wait();
        show
    }

    fn index(&self, number: u64) -> usize {
        (number % self.sources.len() as u64) as usize
    }

    pub fn at(&self) -> usize {
        self.index(self.number)
    }

    pub fn due(&self) -> Option<Instant> {
        self.due.filter(|_| !self.is_paused)
    }

    fn wait(&mut self) {
        let (_, _, is_video) = self.sources[self.at()];
        let time = if is_video { PATIENCE } else { self.time };
        self.due = Some(Instant::now() + time);
    }

    pub fn go(&mut self, forward: bool) {
        // It never gets to 0, however often someone goes back.
        let count = self.sources.len() as u64;
        self.number = match forward {
            true => self.number + 1,
            false if self.number <= count => self.number + count - 1,
            false => self.number - 1,
        };
        self.wait();
    }

    pub fn pause(&mut self) {
        self.is_paused = !self.is_paused;
        self.wait();
    }

    /// What the video of a slide says about itself
    pub fn heard(&mut self, number: u64, state: &str) {
        if number != self.number {
            return;
        }
        match state {
            "playing" | "paused" => self.due = None,
            "ended" | "error" if !self.is_paused => self.go(true),
            _ => {}
        }
    }

    /// The last one, this one, and the next one, whose picture is read already
    pub fn slides(&self) -> Vec<Slide> {
        let count = self.sources.len();
        let numbers = match count {
            1 => vec![self.number],
            _ => vec![self.number - 1, self.number, self.number + 1],
        };
        let slide = |number| {
            let (path, version, is_video) = self.sources[self.index(number)].clone();
            Slide {
                number,
                path,
                version,
                is_video,
                is_shown: number == self.number,
            }
        };
        numbers.into_iter().map(slide).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(count: usize, at: usize) -> Show {
        let source = |n: usize| (format!("/{n}").into(), String::new(), n == 1);
        let files = (0..count).map(|n| PathBuf::from(format!("/{n}")).into());
        let sources = (0..count).map(source).collect();
        Show::new(files.collect(), sources, at, Duration::from_secs(5))
    }

    #[test]
    fn around_and_around() {
        let mut show = show(3, 2);
        let paths = |show: &Show| -> Vec<String> {
            let slides = show.slides();
            slides
                .iter()
                .map(|s| s.path.display().to_string())
                .collect()
        };
        assert_eq!(paths(&show), ["/1", "/2", "/0"]);
        let next = show.slides()[2].number;
        show.go(true);
        assert_eq!((show.at(), show.slides()[1].number), (0, next));
        for _ in 0..10 {
            show.go(false);
        }
        assert_eq!(show.at(), 2);
        assert_eq!(super::Show::slides(&self::show(1, 0)).len(), 1);
    }

    #[test]
    fn videos_take_as_long_as_they_do() {
        let mut show = show(3, 1);
        let number = show.slides()[1].number;
        assert!(show.due().is_some());
        show.heard(number, "playing");
        assert_eq!(show.due(), None);
        show.heard(number - 1, "ended");
        assert_eq!(show.at(), 1);
        show.heard(number, "ended");
        assert_eq!(show.at(), 2);
        assert!(show.due().is_some());
        show.pause();
        assert_eq!(show.due(), None);
    }
}
