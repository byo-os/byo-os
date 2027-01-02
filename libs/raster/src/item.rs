//! What there is to draw.

use std::sync::Arc;

use glam::{Affine2, IVec2, Mat2, Vec2, Vec4};

use crate::effect::{Edges, Relief, Splash};
use crate::group::Group;
use crate::matter::Matter;
use crate::region::{IRect, Region};
use crate::shape::{Border, Fill, Glyphs, Gradient, Picture, RoundBox, Shadow};

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    Fill(Fill),
    Border(Border),
    Shadow(Shadow),
    Gradient(Gradient),
    Picture(Picture),
    Glyphs(Arc<Glyphs>),
    Edges(Edges),
    /// The opposite color of what is behind it
    Invert(RoundBox),
    Relief(Arc<Relief>),
    Splash(Splash),
    Matter(Arc<Matter>),
    Group(Box<Group>),
    /// Nothing is drawn, but what there is so far is kept for something later.
    Capture(Capture),
}

/// What is drawn before this, blurred, for glass that comes later. Its place is that of the item, in whole pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Capture {
    /// Into which pictures, and how blurred each is
    pub to: Vec<(u64, f32)>,
}

/// A part that something is only drawn in
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    pub rect: IRect,
    /// Those that are turned, or have round corners
    pub shapes: Vec<ClipShape>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClipShape {
    /// From pixels to the shape
    pub to_local: Affine2,
    pub shape: RoundBox,
}

impl Clip {
    pub fn all() -> Self {
        const FAR: i32 = 100_000_000;
        Self {
            rect: IRect::new(-FAR, -FAR, FAR, FAR),
            shapes: Vec::new(),
        }
    }

    /// The largest rectangle that no shape cuts something off, which are only those that aren't turned
    fn inside(&self) -> IRect {
        self.shapes.iter().fold(self.rect, |rect, shape| {
            let (matrix, moved) = (shape.to_local.matrix2, shape.to_local.translation);
            if !matrix.abs_diff_eq(Mat2::IDENTITY, 1e-4) {
                return IRect::EMPTY;
            }
            let parts = shape.shape.inside();
            let parts = parts.map(|(min, max)| {
                let part = IRect::inside(min - moved, max - moved);
                part.intersect(&rect)
            });
            parts.max_by_key(IRect::area).unwrap_or(IRect::EMPTY)
        })
    }
}

/// What scrolls with something, so that the dots of few colors stay where they are in it
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scrolled {
    /// The part in which one sees what is scrolled
    pub part: IRect,
    /// How far all in it has moved
    pub by: IVec2,
}

/// Something to draw. Later ones are on top of earlier ones.
#[derive(Clone, Debug)]
pub struct Item {
    /// The same for as long as it is there, and never that of another one in the same list
    pub key: (u64, u32),
    /// From its own pixels, whose first one is at its upper left corner, to those that are drawn
    pub place: Affine2,
    pub clip: Clip,
    pub look: Look,
    /// If its picture has changed since the last time, where. Nothing else says so, as a picture only has a number.
    pub news: Vec<IRect>,
    /// Only every other pixel of it is there, in cells of this size, which begin at its corner. See [`Paper::tidy`](crate::Paper::tidy).
    pub dots: Option<f32>,
    /// If it is in something that is scrolled. It looks the same with all colors, so this only makes a difference for `dots`.
    pub scrolled: Option<Scrolled>,
    bounds: IRect,
}

impl PartialEq for Item {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
            && self.place == other.place
            && self.clip == other.clip
            && self.look == other.look
            && self.dots == other.dots
            && (self.dots.is_none() || self.by() == other.by())
    }
}

/// Pixels of both are those of the other, with something in between.
fn is_plain(matrix: Mat2) -> bool {
    matrix.abs_diff_eq(Mat2::IDENTITY, 1e-5)
}

impl Item {
    pub fn new(key: (u64, u32), place: Affine2, clip: Clip, look: Look) -> Self {
        let mut new = Self {
            key,
            place,
            clip,
            look,
            news: Vec::new(),
            dots: None,
            scrolled: None,
            bounds: IRect::EMPTY,
        };
        let (min, max) = new.area();
        let drawn = match new.is_plain() {
            // Letters are at whole pixels, so they can be a bit off.
            true if matches!(new.look, Look::Glyphs(_)) => {
                let at = place.translation;
                IRect::around(min + at - 0.5, max + at + 0.5)
            }
            true => IRect::of_middles(min + place.translation, max + place.translation),
            false => {
                let corners = [min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)];
                let corners = corners.map(|p| place.transform_point2(p));
                let least = corners.into_iter().reduce(Vec2::min).unwrap_or_default();
                let most = corners.into_iter().reduce(Vec2::max).unwrap_or_default();
                IRect::around(least, most)
            }
        };
        new.bounds = drawn.intersect(&new.clip.rect);
        new
    }

    /// How far it is scrolled, with all that it is in
    pub fn by(&self) -> IVec2 {
        self.scrolled.map_or(IVec2::ZERO, |s| s.by)
    }

    /// The pixels that it may draw
    pub fn bounds(&self) -> IRect {
        self.bounds
    }

    /// About how many pixels with only a color one of these is
    pub(crate) fn work(&self) -> i64 {
        match &self.look {
            Look::Relief(_) | Look::Splash(_) | Look::Shadow(_) | Look::Matter(_) => 16,
            Look::Group(group) if !group.is_simple() => 16,
            _ => 1,
        }
    }

    pub(crate) fn is_plain(&self) -> bool {
        is_plain(self.place.matrix2)
    }

    /// Where it draws something, in its own pixels
    pub(crate) fn area(&self) -> (Vec2, Vec2) {
        let of = |shape: &RoundBox| (shape.min, shape.max);
        match &self.look {
            Look::Fill(l) => of(&l.shape),
            Look::Border(l) => of(&l.shape),
            Look::Shadow(l) => {
                let reach = l.reach();
                (l.shape.min - reach, l.shape.max + reach)
            }
            Look::Gradient(l) => of(&l.shape),
            Look::Picture(l) => (l.to.0.max(l.shape.min), l.to.1.min(l.shape.max)),
            Look::Glyphs(l) => l.area(),
            Look::Edges(l) => of(&l.shape),
            Look::Invert(shape) => of(shape),
            Look::Relief(l) => of(&l.shape),
            Look::Splash(l) => of(&l.shape),
            Look::Matter(l) => of(&l.shape),
            Look::Group(l) => (Vec2::ZERO, l.size),
            Look::Capture(_) => {
                let matrix = self.place.matrix2;
                (Vec2::ZERO, Vec2::new(matrix.x_axis.x, matrix.y_axis.y))
            }
        }
    }

    /// An item for a [`Capture`] of these pixels
    pub fn capture(key: (u64, u32), part: IRect, capture: Capture) -> Self {
        let min = Vec2::new(part.x0 as f32, part.y0 as f32);
        Self {
            key,
            place: Affine2::from_translation(min),
            clip: Clip::all(),
            look: Look::Capture(capture),
            news: Vec::new(),
            dots: None,
            scrolled: None,
            bounds: part,
        }
    }

    /// The part in the middle in which it doesn't draw anything, if it only goes around that
    pub(crate) fn hollow(&self) -> IRect {
        let inner = match &self.look {
            Look::Border(l) => l.shape.inset(l.widths),
            Look::Edges(l) => match l.reach() {
                Some(reach) => l.shape.inset(Vec4::splat(reach)),
                None => return IRect::EMPTY,
            },
            _ => return IRect::EMPTY,
        };
        if !self.is_plain() {
            return IRect::EMPTY;
        }
        let at = self.place.translation;
        // Pixels at the edge may have a bit of it.
        let parts = inner.inside();
        let parts = parts.map(|(min, max)| IRect::inside(min + at + 1.0, max + at - 1.0));
        parts.max_by_key(IRect::area).unwrap_or(IRect::EMPTY)
    }

    /// The pixels that it may draw, without those in the middle that it doesn't
    pub(crate) fn drawn(&self) -> Region {
        let mut all = Region::from(self.bounds);
        let hollow = self.hollow();
        if !hollow.is_empty() {
            all.remove(&hollow);
        }
        all
    }

    /// Pixels in which one can't see anything that is behind it
    pub fn covers(&self) -> Vec<IRect> {
        let parts: Vec<(Vec2, Vec2)> = match &self.look {
            Look::Fill(l) if l.color.w >= 1.0 && !l.is_inverted => l.shape.inside().collect(),
            Look::Gradient(l) if l.ramp.is_opaque() => l.shape.inside().collect(),
            Look::Picture(l) if l.is_opaque && l.tint.w >= 1.0 => {
                let cut = |(min, max): (Vec2, Vec2)| (min.max(l.to.0), max.min(l.to.1));
                l.shape.inside().map(cut).collect()
            }
            Look::Group(l) if l.opacity >= 1.0 && l.emerge >= 1.0 && l.curl.is_none() => l.covers(),
            _ => return Vec::new(),
        };
        let inside = self.clip.inside();
        if inside.is_empty() || !self.is_plain() || self.dots.is_some() {
            return Vec::new();
        }
        let at = self.place.translation;
        let parts = parts.into_iter();
        let parts = parts.map(|(min, max)| IRect::inside(min + at, max + at).intersect(&inside));
        parts.filter(|r| !r.is_empty()).collect()
    }

    /// All pixels of [`covers`](Self::covers) have the same color.
    pub(crate) fn is_even(&self) -> bool {
        matches!(&self.look, Look::Fill(_))
    }

    /// The pixels in which no shape cuts anything off
    pub(crate) fn uncut(&self) -> IRect {
        self.clip.inside().intersect(&self.bounds)
    }

    /// Whether drawing it again removes it, as it does nothing but exchange colors for their opposite, without soft edges
    pub(crate) fn is_undone_twice(&self) -> bool {
        let only_inverts = match &self.look {
            Look::Invert(shape) => shape.corners.is_zero(),
            Look::Edges(l) => l.only_inverts(),
            _ => false,
        };
        only_inverts && self.is_plain() && self.clip.shapes.is_empty() && self.dots.is_none()
    }

    /// How far it has moved, if that is a number of whole pixels and nothing else about it is new
    pub(crate) fn moved(&self, old: &Self) -> Option<IVec2> {
        // What is seen through glass stays where it is, and so does light on it.
        let sees = matches!(&self.look, Look::Capture(_))
            || matches!(&self.look, Look::Group(g) if g.backdrop.is_some());
        let by = self.place.translation - old.place.translation;
        let whole = by.round();
        let is_same = !sees
            && (by - whole).abs().max_element() < 1e-3
            && self.place.matrix2 == old.place.matrix2
            && self.look == old.look
            && self.dots == old.dots
            // Dots stay at the same pixels of what is scrolled, or of the screen.
            && (self.dots.is_none() || self.by() - old.by() == whole.as_ivec2());
        is_same.then(|| whole.as_ivec2())
    }
}
