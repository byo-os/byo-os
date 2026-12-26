//! Where the pages of a document are, or the picture, and how large.

/// How large something is shown
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Zoom {
    /// All of a picture, or the width of a page
    Fit,
    Times(f64),
}

const STEPS: [f64; 17] = [
    0.05, 0.1, 0.17, 0.25, 0.33, 0.5, 0.67, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0,
];

/// Between pages, and around them
pub const GAP: f64 = 16.0;

/// What there is to lay out
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Document {
    /// Without zoom, before it is turned
    pub pages: Vec<(f64, f64)>,
    /// Pages of paper, and not a picture
    pub is_paper: bool,
    /// It can be as large as one likes, such as SVG.
    pub is_drawing: bool,
    /// To the right, in degrees
    pub turn: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub index: usize,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Document {
    fn size(&self, index: usize) -> (f64, f64) {
        let (width, height) = self.pages[index];
        match self.turn % 180 {
            0 => (width, height),
            _ => (height, width),
        }
    }

    fn gap(&self) -> f64 {
        if self.is_paper { GAP } else { 0.0 }
    }

    pub fn scale(&self, zoom: Zoom, space: (f64, f64)) -> f64 {
        let sizes = (0..self.pages.len()).map(|i| self.size(i));
        let (width, height) = sizes.fold((1.0f64, 1.0f64), |a, b| (a.0.max(b.0), a.1.max(b.1)));
        match zoom {
            Zoom::Times(times) => times,
            Zoom::Fit if self.is_paper => ((space.0 - 2.0 * GAP) / width).clamp(0.1, 1.25),
            Zoom::Fit => {
                let most = if self.is_drawing { 12.0 } else { 1.0 };
                (space.0 / width).min(space.1 / height).clamp(0.01, most)
            }
        }
    }

    /// Where all pages are, from the top, and how large that is together
    pub fn place(&self, scale: f64) -> (Vec<Page>, (f64, f64)) {
        let gap = self.gap();
        let (mut y, mut most) = (gap, 0.0f64);
        let mut pages = Vec::with_capacity(self.pages.len());
        for index in 0..self.pages.len() {
            let (width, height) = self.size(index);
            let (width, height) = ((width * scale).round(), (height * scale).round());
            pages.push(Page {
                index,
                y,
                width: width.max(1.0),
                height: height.max(1.0),
            });
            y += height.max(1.0) + gap;
            most = most.max(width);
        }
        (pages, (most + 2.0 * gap, y))
    }
}

/// The next size that is larger or smaller
pub fn step(scale: f64, is_larger: bool) -> f64 {
    let next = match is_larger {
        true => STEPS.iter().find(|s| **s > scale * 1.01),
        false => STEPS.iter().rev().find(|s| **s < scale * 0.99),
    };
    next.copied().unwrap_or(scale)
}

/// How many pixels to draw a page with, so that it is sharp on most screens and isn't drawn again
/// for each little change
pub fn detail(page: &Page, most: u32) -> u32 {
    let side = page.width.max(page.height) * 2.0;
    let sizes = [512, 1024, 1600, 2400, 3200, 4800, 6400];
    let found = sizes.into_iter().find(|s| f64::from(*s) >= side);
    found.unwrap_or(6400).min(most)
}

/// Where to scroll to so that what is in the middle stays there
pub fn keep_middle(scroll: f64, space: f64, old: f64, new: f64) -> f64 {
    let middle = (scroll + space / 2.0) / old.max(1.0);
    (middle * new - space / 2.0).clamp(0.0, (new - space).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_fit() {
        let mut picture = Document {
            pages: vec![(400.0, 200.0)],
            ..Default::default()
        };
        assert_eq!(picture.scale(Zoom::Fit, (200.0, 200.0)), 0.5);
        assert_eq!(picture.scale(Zoom::Fit, (2000.0, 2000.0)), 1.0);
        picture.turn = 90;
        assert_eq!(picture.scale(Zoom::Fit, (200.0, 200.0)), 0.5);
        assert_eq!(picture.scale(Zoom::Fit, (400.0, 200.0)), 0.5);
        assert_eq!(picture.place(0.5).1, (100.0, 200.0));
        picture.is_drawing = true;
        assert_eq!(picture.scale(Zoom::Fit, (400.0, 800.0)), 2.0);
    }

    #[test]
    fn pages_are_below_each_other() {
        let paper = Document {
            pages: vec![(100.0, 200.0), (300.0, 100.0)],
            is_paper: true,
            ..Default::default()
        };
        let scale = paper.scale(Zoom::Fit, (182.0, 50.0));
        assert_eq!(scale, 0.5);
        let (pages, size) = paper.place(scale);
        assert_eq!((pages[0].y, pages[1].y), (16.0, 132.0));
        assert_eq!(size, (182.0, 198.0));
    }

    #[test]
    fn steps() {
        assert_eq!(step(1.0, true), 1.25);
        assert_eq!(step(0.9, true), 1.0);
        assert_eq!(step(0.9, false), 0.75);
        assert_eq!(step(12.0, true), 12.0);
        assert_eq!(keep_middle(0.0, 100.0, 100.0, 200.0), 50.0);
        assert_eq!(keep_middle(50.0, 100.0, 200.0, 80.0), 0.0);
    }
}
