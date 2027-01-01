//! Which pixels something is about, as rectangles.

use glam::{IVec2, Vec2};

/// From the first pixel to the one after the last
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct IRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

/// Beyond what any screen has, but far enough from where numbers end to add some
const FAR: f32 = 1e8;

impl IRect {
    pub const EMPTY: Self = Self::new(0, 0, 0, 0);

    pub const fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    /// The pixels whose middle is in it, which are those that a GPU draws
    pub fn of_middles(min: Vec2, max: Vec2) -> Self {
        let edge = |v: f32| (v - 0.5).clamp(-FAR, FAR).ceil() as i32;
        Self::new(edge(min.x), edge(min.y), edge(max.x), edge(max.y))
    }

    /// The pixels that are in it as a whole
    pub fn inside(min: Vec2, max: Vec2) -> Self {
        // Calculating leaves tiny differences.
        let (min, max) = (min - 0.002, max + 0.002);
        let (min, max) = (min.max(Vec2::splat(-FAR)), max.min(Vec2::splat(FAR)));
        Self::new(
            min.x.ceil() as i32,
            min.y.ceil() as i32,
            max.x.floor() as i32,
            max.y.floor() as i32,
        )
    }

    /// The pixels that have any of it
    pub fn around(min: Vec2, max: Vec2) -> Self {
        let (min, max) = (min.max(Vec2::splat(-FAR)), max.min(Vec2::splat(FAR)));
        Self::new(
            min.x.floor() as i32,
            min.y.floor() as i32,
            max.x.ceil() as i32,
            max.y.ceil() as i32,
        )
    }

    pub fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    pub fn width(&self) -> i32 {
        (self.x1 - self.x0).max(0)
    }

    pub fn height(&self) -> i32 {
        (self.y1 - self.y0).max(0)
    }

    pub fn area(&self) -> i64 {
        i64::from(self.width()) * i64::from(self.height())
    }

    pub fn intersect(&self, other: &Self) -> Self {
        let both = Self::new(
            self.x0.max(other.x0),
            self.y0.max(other.y0),
            self.x1.min(other.x1),
            self.y1.min(other.y1),
        );
        if both.is_empty() { Self::EMPTY } else { both }
    }

    pub fn touches(&self, other: &Self) -> bool {
        !self.intersect(other).is_empty()
    }

    pub fn contains(&self, other: &Self) -> bool {
        other.is_empty() || self.intersect(other) == *other
    }

    /// What both are in
    pub fn union(&self, other: &Self) -> Self {
        match (self.is_empty(), other.is_empty()) {
            (true, _) => *other,
            (_, true) => *self,
            _ => Self::new(
                self.x0.min(other.x0),
                self.y0.min(other.y0),
                self.x1.max(other.x1),
                self.y1.max(other.y1),
            ),
        }
    }

    pub fn shifted(&self, by: IVec2) -> Self {
        if self.is_empty() {
            return Self::EMPTY;
        }
        Self::new(
            self.x0 + by.x,
            self.y0 + by.y,
            self.x1 + by.x,
            self.y1 + by.y,
        )
    }

    /// What is left without another one: up to four parts
    fn without(&self, other: &Self, mut to: impl FnMut(Self)) {
        let hole = self.intersect(other);
        if hole.is_empty() {
            to(*self);
            return;
        }
        let parts = [
            Self::new(self.x0, self.y0, self.x1, hole.y0),
            Self::new(self.x0, hole.y0, hole.x0, hole.y1),
            Self::new(hole.x1, hole.y0, self.x1, hole.y1),
            Self::new(self.x0, hole.y1, self.x1, self.y1),
        ];
        parts.into_iter().filter(|p| !p.is_empty()).for_each(to);
    }
}

/// Rectangles that don't overlap
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Region(Vec<IRect>);

impl From<IRect> for Region {
    fn from(rect: IRect) -> Self {
        let mut new = Self::default();
        new.add(rect);
        new
    }
}

impl Region {
    pub fn rects(&self) -> &[IRect] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn area(&self) -> i64 {
        self.0.iter().map(IRect::area).sum()
    }

    pub fn bounds(&self) -> IRect {
        self.0.iter().fold(IRect::EMPTY, |all, r| all.union(r))
    }

    pub fn touches(&self, rect: &IRect) -> bool {
        self.0.iter().any(|r| r.touches(rect))
    }

    pub fn contains(&self, rect: &IRect) -> bool {
        self.0.iter().map(|r| r.intersect(rect).area()).sum::<i64>() == rect.area()
    }

    pub fn add(&mut self, rect: IRect) {
        if rect.is_empty() || self.0.iter().any(|r| r.contains(&rect)) {
            return;
        }
        self.0.retain(|r| !rect.contains(r));
        let mut new = Self(vec![rect]);
        for old in &self.0 {
            new.remove(old);
        }
        self.0.append(&mut new.0);
    }

    pub fn add_all(&mut self, other: &Self) {
        other.0.iter().for_each(|r| self.add(*r));
    }

    pub fn remove(&mut self, rect: &IRect) {
        if !self.touches(rect) {
            return;
        }
        let mut left = Vec::with_capacity(self.0.len() + 3);
        for old in &self.0 {
            old.without(rect, |part| left.push(part));
        }
        self.0 = left;
    }

    pub fn remove_all(&mut self, other: &Self) {
        other.0.iter().for_each(|r| self.remove(r));
    }

    /// Only what is in it
    pub fn cut(&self, rect: &IRect) -> Self {
        let parts = self.0.iter().map(|r| r.intersect(rect));
        Self(parts.filter(|r| !r.is_empty()).collect())
    }

    pub fn shifted(&self, by: IVec2) -> Self {
        Self(self.0.iter().map(|r| r.shifted(by)).collect())
    }

    /// Make it larger until it has only so many parts. Each of them is one more that everything has to be drawn in.
    pub fn simplify(&mut self, most: usize) {
        while self.0.len() > most.max(1) {
            // The two that waste the least if they are one
            let mut best = (i64::MAX, 0, 1);
            for b in 1..self.0.len() {
                for a in 0..b {
                    let both = self.0[a].union(&self.0[b]);
                    let waste = both.area() - self.0[a].area() - self.0[b].area();
                    if waste < best.0 {
                        best = (waste, a, b);
                    }
                }
            }
            let mut both = self.0[best.1].union(&self.0[best.2]);
            // What it touches becomes a part of it, so there are always fewer.
            while let Some(at) = self.0.iter().position(|r| r.touches(&both)) {
                both = both.union(&self.0.swap_remove(at));
            }
            self.0.push(both);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(region: &Region, size: i32) -> usize {
        let at = |x, y| IRect::new(x, y, x + 1, y + 1);
        let all = (0..size).flat_map(|y| (0..size).map(move |x| at(x, y)));
        let all = all.map(|p| region.rects().iter().filter(|r| r.touches(&p)).count());
        let all: Vec<usize> = all.collect();
        assert!(all.iter().all(|n| *n <= 1), "they don't overlap");
        all.iter().sum()
    }

    #[test]
    fn parts_dont_overlap() {
        let mut region = Region::from(IRect::new(0, 0, 10, 10));
        region.add(IRect::new(5, 5, 15, 15));
        assert_eq!(count(&region, 20), 175);
        assert_eq!(region.area(), 175);
        region.remove(&IRect::new(2, 2, 7, 7));
        assert_eq!(count(&region, 20), 150);
        assert!(!region.touches(&IRect::new(2, 2, 7, 7)));
        region.add(IRect::new(0, 0, 20, 20));
        assert_eq!(region.rects().len(), 1);
    }

    #[test]
    fn fewer_parts_still_have_everything() {
        let mut region = Region::default();
        for i in 0..12 {
            region.add(IRect::new(i * 7 % 19, i * 3, i * 7 % 19 + 3, i * 3 + 2));
        }
        let all = region.clone();
        region.simplify(3);
        assert!(region.rects().len() <= 3);
        assert!(all.rects().iter().all(|r| region.contains(r)));
        count(&region, 50);
    }

    #[test]
    fn middles_decide() {
        let rect = IRect::of_middles(Vec2::new(0.4, 0.6), Vec2::new(2.5, 2.6));
        assert_eq!(rect, IRect::new(0, 1, 2, 3));
    }
}
