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

/// The last of them
const LARGEST: f64 = 12.0;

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
    /// How much is below the bars at the top. Nothing is there at first, but it can be scrolled there.
    pub top: f64,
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

    /// How large most of its pages are, which all of them get if they are turned
    pub fn usual(&self) -> (f64, f64) {
        let sizes: Vec<_> = (0..self.pages.len()).map(|i| self.size(i)).collect();
        let times = |size: &(f64, f64)| sizes.iter().filter(|s| *s == size).count();
        // The first one of those, if there are several
        let most = sizes.iter().rev().max_by_key(|size| times(size));
        most.copied().unwrap_or((1.0, 1.0))
    }

    /// How large a page is within that, without zoom
    pub fn fitted(&self, index: usize) -> (f64, f64) {
        let ((width, height), all) = (self.size(index), self.usual());
        let times = (all.0 / width.max(1.0)).min(all.1 / height.max(1.0));
        (width * times, height * times)
    }

    /// Whether its pages are turned, instead of scrolled
    pub fn is_paged(&self, layout: crate::book::Layout) -> bool {
        layout != crate::book::Layout::Scroll && self.is_paper && self.pages.len() > 1
    }

    /// How high the space is that nothing covers
    pub fn free(&self, space: (f64, f64)) -> f64 {
        (space.1 - self.top).max(1.0)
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
                (space.0 / width)
                    .min(self.free(space) / height)
                    .clamp(0.01, most)
            }
        }
    }

    /// Where all pages are, from the top, and how large that is together, with what is below the bars
    pub fn place(&self, scale: f64) -> (Vec<Page>, (f64, f64)) {
        let gap = self.gap();
        let (mut y, mut most) = (self.top + gap, 0.0f64);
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

/// Something in a document, such as what is between two fingers
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub page: usize,
    /// Parts of the size of the page, from its corner
    pub x: f64,
    pub y: f64,
}

/// How large something is shown, and how far it is scrolled
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub scale: f64,
    pub scroll: (f64, f64),
}

impl Document {
    /// Where a page is in what is scrolled. `size` is that of all of them, which are in the middle
    /// if there is more space.
    pub fn corner(&self, page: &Page, size: (f64, f64), space: (f64, f64)) -> (f64, f64) {
        let left = (size.0.max(space.0) - page.width) / 2.0;
        let down = ((space.1 - size.1) / 2.0).max(0.0);
        (left.round(), (page.y + down).round())
    }

    /// What is at a point of the window
    pub fn spot(&self, look: Look, space: (f64, f64), at: (f64, f64)) -> Option<Spot> {
        let (pages, size) = self.place(look.scale);
        let (x, y) = (at.0 + look.scroll.0, at.1 + look.scroll.1);
        let top = |page: &Page| self.corner(page, size, space).1;
        let page = pages.iter().rev().find(|p| top(p) <= y);
        let page = page.or(pages.first())?;
        let (left, top) = self.corner(page, size, space);
        Some(Spot {
            page: page.index,
            x: (x - left) / page.width,
            y: (y - top) / page.height,
        })
    }

    /// How far to scroll so that a spot is at a point of the window, or as close to it as possible
    pub fn bring(&self, spot: Spot, scale: f64, space: (f64, f64), at: (f64, f64)) -> (f64, f64) {
        let (pages, size) = self.place(scale);
        let Some(page) = pages.get(spot.page) else {
            return (0.0, 0.0);
        };
        let (left, top) = self.corner(page, size, space);
        let along = |place: f64, size: f64, space: f64| place.clamp(0.0, (size - space).max(0.0));
        (
            along(left + spot.x * page.width - at.0, size.0, space.0),
            along(top + spot.y * page.height - at.1, size.1, space.1),
        )
    }

    /// How to scale and move all that is there now, around its middle, so that a page looks as if it
    /// was laid out again
    pub fn pretend(&self, page: usize, now: Look, then: Look, space: (f64, f64)) -> [f64; 3] {
        let place = |look: Look| {
            let (pages, size) = self.place(look.scale);
            let page = pages.get(page)?;
            Some((self.corner(page, size, space), page.width, size))
        };
        let (Some((old, old_width, size)), Some((new, new_width, _))) = (place(now), place(then))
        else {
            return [1.0, 0.0, 0.0];
        };
        let times = new_width / old_width;
        let middle = (size.0.max(space.0) / 2.0, size.1.max(space.1) / 2.0);
        [
            times,
            new.0 - then.scroll.0 + now.scroll.0 - middle.0 - (old.0 - middle.0) * times,
            new.1 - then.scroll.1 + now.scroll.1 - middle.1 - (old.1 - middle.1) * times,
        ]
    }

    /// The least and the most that fingers can make of it. What it is already is always possible.
    pub fn limits(&self, scale: f64, space: (f64, f64)) -> (f64, f64) {
        let least: f64 = if self.is_paper { 0.25 } else { 1.0 };
        let fit = self.scale(Zoom::Fit, space);
        (least.min(fit).min(scale), LARGEST.max(scale))
    }

    /// What a double click makes of it: all of it, or something larger if that is there already
    pub fn other(&self, scale: f64, space: (f64, f64)) -> f64 {
        let fit = self.scale(Zoom::Fit, space);
        match (scale / fit - 1.0).abs() < 0.01 {
            true if fit < 0.8 && !self.is_paper => 1.0,
            true => fit * 2.0,
            false => fit,
        }
    }
}

/// Beyond its limits, it follows the fingers less and less.
pub fn stretch(scale: f64, (least, most): (f64, f64)) -> f64 {
    let within = scale.clamp(least, most);
    within * (scale / within).powf(0.3)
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
    fn below_the_bars() {
        let mut picture = Document {
            pages: vec![(400.0, 200.0)],
            top: 48.0,
            ..Default::default()
        };
        let space = (400.0, 148.0);
        assert_eq!(picture.scale(Zoom::Fit, space), 0.5);
        let corner = |picture: &Document, scale: f64, space: (f64, f64)| {
            let (pages, size) = picture.place(scale);
            (picture.corner(&pages[0], size, space), size)
        };
        // In the middle of what is free
        let (at, size) = corner(&picture, 0.5, space);
        assert_eq!((at, size), ((100.0, 48.0), (200.0, 148.0)));
        assert_eq!(corner(&picture, 0.5, (400.0, 248.0)).0, (100.0, 98.0));
        // A larger one can be scrolled until all of it was seen.
        assert_eq!(picture.place(1.0).1, (400.0, 248.0));
        let spot = Spot {
            page: 0,
            x: 0.0,
            y: 1.0,
        };
        assert_eq!(picture.bring(spot, 1.0, space, (0.0, 148.0)), (0.0, 100.0));
        picture.is_paper = true;
        assert_eq!(picture.place(1.0).0[0].y, 64.0);
    }

    #[test]
    fn what_is_between_the_fingers_stays() {
        let picture = Document {
            pages: vec![(1000.0, 500.0)],
            ..Default::default()
        };
        let space = (500.0, 400.0);
        let now = Look {
            scale: 0.5,
            scroll: (0.0, 0.0),
        };
        // It is in the middle, from 75 to 325.
        let spot = picture.spot(now, space, (100.0, 125.0)).unwrap();
        assert_eq!((spot.x, spot.y), (0.2, 0.2));
        let scroll = picture.bring(spot, 1.0, space, (100.0, 90.0));
        assert_eq!(scroll, (100.0, 10.0));
        // It can't leave the edge.
        assert_eq!(picture.bring(spot, 1.0, space, (300.0, 390.0)), (0.0, 0.0));
        assert_eq!(picture.bring(spot, 0.4, space, (0.0, 0.0)), (0.0, 0.0));

        let then = Look { scale: 1.0, scroll };
        let [times, x, y] = picture.pretend(0, now, then, space);
        assert_eq!(times, 2.0);
        // Where the spot is then: it was at (100, 125), and the middle is (250, 200).
        assert_eq!(250.0 + x + (100.0 - 250.0) * times, 100.0);
        assert_eq!(200.0 + y + (125.0 - 200.0) * times, 90.0);
        assert_eq!(picture.pretend(0, now, now, space), [1.0, 0.0, 0.0]);

        let paper = Document {
            pages: vec![(100.0, 100.0); 9],
            is_paper: true,
            ..Default::default()
        };
        let now = Look {
            scale: 1.0,
            scroll: (0.0, 232.0),
        };
        let spot = paper.spot(now, (132.0, 100.0), (66.0, 66.0)).unwrap();
        assert_eq!((spot.page, spot.x, spot.y), (2, 0.5, 0.5));
        assert_eq!(Document::default().spot(now, space, (0.0, 0.0)), None);
    }

    #[test]
    fn limits() {
        let picture = Document {
            pages: vec![(1000.0, 500.0)],
            ..Default::default()
        };
        let space = (500.0, 400.0);
        assert_eq!(picture.limits(1.0, space), (0.5, 12.0));
        assert_eq!(picture.limits(0.1, space), (0.1, 12.0));
        assert_eq!(picture.other(0.5, space), 1.0);
        assert_eq!(picture.other(0.7, space), 0.5);
        assert_eq!(picture.other(1.0, (2000.0, 2000.0)), 2.0);
        assert_eq!(stretch(3.0, (0.5, 12.0)), 3.0);
        let far = stretch(24.0, (0.5, 12.0));
        assert!(far > 12.0 && far < 16.0, "{far}");
        assert!(stretch(0.1, (0.5, 12.0)) > 0.25);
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
