//! An image that is open, with the window that it is in.

use std::path::{Path, PathBuf};

use byo::Prop;
use byo_kit::page::Parts;

use crate::board::Board;
use crate::file::{self, Format, Opened, Stamp};
use crate::pixels::{Image, WHITE};
use crate::screen::{Lens, MARGIN, Screen};

/// How large a new image is
pub const SIZE: (u32, u32) = (800, 600);

/// What a window wants to know from someone
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// It is about to be closed.
    Unsaved,
    /// The file is like this now.
    Changed(Stamp),
    /// The same, but it was only noticed when saving.
    Conflict,
    /// There is a file already where it should be saved, and the dialog hasn't asked about that.
    Exists,
    Revert,
    /// What didn't work, and why
    Error(String, String),
}

/// Which edges of the canvas are dragged, from where on the screen, and how large it was and would be
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edge {
    pub side: (i32, i32),
    pub from: (f64, f64),
    pub size: (u32, u32),
    pub new: (u32, u32),
}

/// The sheet for another size, of the image or only of the space for it
#[derive(Debug, Clone, PartialEq)]
pub struct Sizing {
    pub is_canvas: bool,
    pub is_percent: bool,
    pub keeps_shape: bool,
    /// As they were typed
    pub width: String,
    pub height: String,
    /// What the fields were last told to show. They know what was typed since.
    pub told: (String, String),
}

impl Sizing {
    pub fn new(is_canvas: bool, (width, height): (u32, u32)) -> Self {
        let (width, height) = (width.to_string(), height.to_string());
        Self {
            is_canvas,
            is_percent: false,
            keeps_shape: !is_canvas,
            told: (width.clone(), height.clone()),
            width,
            height,
        }
    }

    /// Something was typed. The other side follows if it should.
    pub fn typed(&mut self, is_width: bool, text: &str, size: (u32, u32)) {
        match is_width {
            true => (self.width, self.told.0) = (text.to_owned(), text.to_owned()),
            false => (self.height, self.told.1) = (text.to_owned(), text.to_owned()),
        }
        if !self.keeps_shape {
            return;
        }
        let Some(value) = parse(text) else {
            return;
        };
        let (width, height) = (f64::from(size.0), f64::from(size.1));
        let other = match (self.is_percent, is_width) {
            (true, _) => value,
            (false, true) => value * height / width,
            (false, false) => value * width / height,
        };
        let other = (other.round().max(1.0) as u64).to_string();
        match is_width {
            true => (self.height, self.told.1) = (other.clone(), other),
            false => (self.width, self.told.0) = (other.clone(), other),
        }
    }

    /// Pixels or percent
    pub fn set_unit(&mut self, is_percent: bool, size: (u32, u32)) {
        if is_percent == self.is_percent {
            return;
        }
        let (width, height) = self.result(size).unwrap_or(size);
        self.is_percent = is_percent;
        let new = |value: u32, old: u32| match is_percent {
            true => (f64::from(value) * 100.0 / f64::from(old))
                .round()
                .max(1.0)
                .to_string(),
            false => value.to_string(),
        };
        self.width = new(width, size.0);
        self.height = new(height, size.1);
        self.told = (self.width.clone(), self.height.clone());
    }

    /// In pixels, if that can be
    pub fn result(&self, size: (u32, u32)) -> Option<(u32, u32)> {
        let side = |text: &str, old: u32| {
            let value = parse(text)?;
            let value = match self.is_percent {
                true => value * f64::from(old) / 100.0,
                false => value,
            };
            Some(value.round().clamp(1.0, 1e6) as u32)
        };
        let new = (side(&self.width, size.0)?, side(&self.height, size.1)?);
        crate::pixels::can_be(new.0, new.1).then_some(new)
    }
}

fn parse(text: &str) -> Option<f64> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    (value.is_finite() && value > 0.0).then_some(value)
}

/// What was sent
#[derive(Default)]
pub struct Shown {
    pub title: Vec<Prop>,
    pub paper: Vec<Prop>,
    pub menus: Parts,
    pub bar: Parts,
    pub tools: Parts,
    pub options: Parts,
    pub colors: Parts,
    pub foot: Parts,
    pub over: Parts,
    pub sheet: Parts,
}

pub struct Window {
    /// The end of the names of all of its objects
    pub number: u64,
    pub board: Board,
    pub lens: Lens,
    pub screen: Screen,
    /// Where it belongs, unless it is new
    pub path: Option<PathBuf>,
    pub name: String,
    pub folder: Option<PathBuf>,
    /// What to write it as. `None` if we can't write what it was.
    pub format: Option<Format>,
    pub stamp: Option<Stamp>,
    /// Someone has removed the file.
    pub is_gone: bool,

    pub ask: Option<Ask>,
    /// Counts what was asked.
    pub asked: u64,
    /// It closes once it is saved.
    pub closes: bool,
    pub is_saving: bool,
    /// Where to save it, if someone has chosen another place
    pub target: Option<(PathBuf, Format)>,
    /// What someone has agreed to
    pub may_replace: bool,
    pub is_lost: bool,

    pub seat: String,
    pub is_full: bool,
    /// There is no space for tools at the side, so they are at the bottom.
    pub is_narrow: bool,
    /// Someone has said how large the image should be shown.
    pub is_zoomed: bool,
    pub pointer: Option<(i32, i32)>,
    pub edge: Option<Edge>,
    /// Which handle of the selection is dragged, and from where
    pub grip: Option<((i32, i32), (f64, f64))>,
    /// The middle button moves what one sees.
    pub grabbed: Option<(f64, f64)>,
    /// The size at which two fingers have started, and the point between them in the image
    pub pinched: Option<(f64, (f64, f64))>,
    /// Counts boxes for text, as each has a field of its own.
    pub round: u64,
    pub sizing: Option<Sizing>,
    /// The panel with fonts is open.
    pub has_fonts: bool,
    /// The whole image should be visible once it is known how much space there is.
    pub fits: bool,
    /// The box for text gets the focus as soon as it is there.
    pub focuses: bool,
    /// Something besides the image is different.
    pub is_stale: bool,
    pub shown: Shown,
}

impl Window {
    fn with(board: Board, name: String) -> Self {
        Self {
            number: 0,
            board,
            lens: Lens::default(),
            screen: Screen::default(),
            path: None,
            name,
            folder: None,
            format: Some(Format::Png),
            stamp: None,
            is_gone: false,
            ask: None,
            asked: 0,
            closes: false,
            is_saving: false,
            target: None,
            may_replace: false,
            is_lost: false,
            seat: String::new(),
            is_full: false,
            is_narrow: false,
            is_zoomed: false,
            pointer: None,
            edge: None,
            grip: None,
            grabbed: None,
            pinched: None,
            round: 0,
            sizing: None,
            has_fonts: false,
            fits: false,
            focuses: false,
            is_stale: true,
            shown: Shown::default(),
        }
    }

    pub fn blank(name: String) -> Self {
        // There is nothing in it that could be lost.
        Self::with(Board::new(Image::new(SIZE.0, SIZE.1, WHITE), true), name)
    }

    /// An image that is in no file
    pub fn of_image(name: String, image: Image) -> Self {
        let mut window = Self::with(Board::new(image, false), name);
        window.fits = true;
        window
    }

    pub fn of_file(opened: Opened) -> Self {
        let board = Board::new(opened.image, true);
        let mut window = Self::with(board, file::name_of(&opened.path));
        window.folder = opened.path.parent().map(Path::to_owned);
        window.path = Some(opened.path);
        window.format = opened.format;
        window.stamp = Some(opened.stamp);
        window.fits = true;
        window
    }

    /// In a narrow window, a small image is in the middle.
    pub fn center(&mut self) {
        match self.is_narrow {
            true => self.lens.center(self.size()),
            false => self.lens.margin = (MARGIN, MARGIN),
        }
    }

    /// Another image in the same window
    pub fn replace(&mut self, new: Self) {
        let old = std::mem::replace(self, new);
        self.number = old.number;
        self.screen = old.screen;
        self.shown = old.shown;
        self.lens = Lens {
            zoom: 1.0,
            scroll: (0.0, 0.0),
            ..old.lens
        };
        self.asked = old.asked;
        self.round = old.round;
        self.seat = old.seat;
        self.is_full = old.is_full;
        self.is_narrow = old.is_narrow;
        self.has_fonts = old.has_fonts;
    }

    /// Nobody has done anything with it.
    pub fn is_untouched(&self) -> bool {
        self.path.is_none()
            && !self.is_changed()
            && !self.board.sheet.can_undo()
            && !self.board.sheet.can_redo()
            && self.board.writing.is_none()
            && self.ask.is_none()
            && self.sizing.is_none()
            && !self.is_saving
    }

    /// Whether closing it would lose something
    pub fn is_changed(&self) -> bool {
        let is_written = |w: &crate::board::Writing| !w.text.trim().is_empty();
        self.board.sheet.is_changed() || self.board.writing.as_ref().is_some_and(is_written)
    }

    pub fn is_done(&self) -> bool {
        (!self.is_changed() || self.is_lost) && !self.is_saving
    }

    /// Whether it is about this file, whichever way that is written
    pub fn is_of(&self, path: &Path) -> bool {
        let whole = |path: &Path| std::fs::canonicalize(path).ok();
        let own = self.path.as_deref();
        own.is_some_and(|own| own == path || (whole(own).is_some() && whole(own) == whole(path)))
    }

    pub fn size(&self) -> (u32, u32) {
        let image = self.board.sheet.image();
        (image.width, image.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_sizes() {
        let size = (800, 600);
        let mut sizing = Sizing::new(false, size);
        assert_eq!(sizing.result(size), Some(size));
        sizing.typed(true, "400", size);
        assert_eq!(
            (&*sizing.height, sizing.result(size)),
            ("300", Some((400, 300)))
        );
        sizing.typed(false, "60", size);
        assert_eq!(sizing.told.0, "80");
        sizing.set_unit(true, size);
        assert_eq!((&*sizing.width, &*sizing.height), ("10", "10"));
        sizing.typed(true, "200", size);
        assert_eq!(sizing.result(size), Some((1600, 1200)));
        sizing.keeps_shape = false;
        sizing.typed(true, "50", size);
        assert_eq!(sizing.result(size), Some((400, 1200)));
        for wrong in ["", "-5", "a", "1e9", "NaN"] {
            sizing.typed(true, wrong, size);
            assert_eq!(sizing.result(size), None, "{wrong}");
        }
    }

    #[test]
    fn untouched() {
        let mut window = Window::blank("Untitled".into());
        assert!(window.is_untouched() && window.is_done());
        let black = crate::pixels::BLACK;
        let area = crate::pixels::Area::new(0, 0, 1, 1);
        window.board.sheet.paint(area, |_, _, _| black);
        window.board.sheet.commit();
        assert!(!window.is_untouched() && !window.is_done());
        window.is_lost = true;
        assert!(window.is_done());
        let window = Window::of_image("Pasted".into(), Image::new(5, 6, WHITE));
        assert!(!window.is_done() && window.size() == (5, 6));
    }
}
