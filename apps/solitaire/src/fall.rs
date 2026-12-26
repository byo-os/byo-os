//! All cards jump off the table, and leave traces where they have been.
//!
//! The traces stay, so there are many thousands of them. They are drawn into memory that is shared with
//! the compositor, see `BUFFERS.md`.

use std::io;

use byo::Prop;
use byo::memory::Shared;
use byo_kit::icons::Picture;
use byo_kit::out::val;
use memmap2::{MmapMut, MmapOptions};

use crate::cards::{ACE, Card, KING, Random, Suit};

/// How much is left of the speed after a card hits the ground
const BOUNCE: f64 = 0.8;

/// All speeds are for cards that are so high.
const HEIGHT: f64 = 96.0;
const GRAVITY: f64 = 0.45;
const SLOWEST: f64 = 1.5;
const FASTEST: f64 = 6.0;
const HIGHEST: f64 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    pub card: Card,
    pub x: f64,
    pub y: f64,
    speed: (f64, f64),
}

/// Where the cards are that fall. It knows nothing of time.
pub struct Fall {
    /// Those that are still to come, the last one first
    left: Vec<Body>,
    current: Option<Body>,
    /// Of the table and of a card
    size: (f64, f64),
    card: (f64, f64),
}

impl Fall {
    /// `suits` says where the cards of each are at first.
    pub fn new(suits: &[(Suit, f64, f64)], size: (f64, f64), card: (f64, f64), seed: u64) -> Self {
        let mut random = Random::new(seed);
        let scale = card.1 / HEIGHT;
        let mut left = Vec::new();
        for rank in ACE..=KING {
            for (suit, x, y) in suits.iter().rev() {
                let side = if random.below(4) == 0 { 1.0 } else { -1.0 };
                let along = side * random.between(SLOWEST, FASTEST);
                let up = -random.between(0.0, HIGHEST);
                left.push(Body {
                    card: Card { suit: *suit, rank },
                    x: *x,
                    y: *y,
                    speed: (along * scale, up * scale),
                });
            }
        }
        Self {
            left,
            current: None,
            size,
            card,
        }
    }

    /// How many cards of a suit are still at their place
    pub fn waiting(&self, suit: Suit) -> usize {
        self.left.iter().filter(|b| b.card.suit == suit).count()
    }

    /// Where a card is next. `None` once all are gone.
    pub fn step(&mut self) -> Option<Body> {
        let gravity = GRAVITY * self.card.1 / HEIGHT;
        if let Some(body) = &mut self.current {
            body.speed.1 += gravity;
            body.x += body.speed.0;
            body.y += body.speed.1;
            let ground = self.size.1 - self.card.1;
            if body.y > ground {
                body.y = ground;
                body.speed.1 *= -BOUNCE;
            }
            if body.x + self.card.0 > 0.0 && body.x < self.size.0 {
                return self.current;
            }
        }
        self.current = self.left.pop();
        self.current
    }
}

/// A part of a picture, in pixels: where it is and how large
pub type Area = (u32, u32, u32, u32);

/// Pixels that the compositor shows
pub struct Canvas {
    memory: Shared,
    pixels: MmapMut,
    width: u32,
    height: u32,
    frame: u64,
}

impl Canvas {
    pub fn new(width: u32, height: u32) -> io::Result<Self> {
        let length = u64::from(width) * u64::from(height) * 4;
        if length == 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let memory = Shared::new(length)?;
        // SAFETY: Nobody makes it smaller.
        let pixels = unsafe {
            MmapOptions::new()
                .len(length as usize)
                .map_mut(memory.file())?
        };
        Ok(Self {
            memory,
            pixels,
            width,
            height,
            frame: 0,
        })
    }

    pub fn props(&self) -> Vec<Prop> {
        vec![
            self.memory.prop(),
            val("width", self.width.to_string()),
            val("height", self.height.to_string()),
            val("stride", (self.width * 4).to_string()),
            val("format", "argb8888"),
            val("frame", self.frame.to_string()),
        ]
    }

    /// Returns where it was drawn, if that can be seen.
    pub fn draw(&mut self, picture: &Picture, x: i32, y: i32) -> Option<Area> {
        blend(&mut self.pixels, (self.width, self.height), picture, (x, y))
    }

    /// What says that there is something new in these places
    pub fn update(&mut self, areas: &[Area]) -> [Prop; 2] {
        self.frame += 1;
        let areas = areas.iter().map(|(x, y, w, h)| format!("{x} {y} {w} {h}"));
        let areas: Vec<_> = areas.collect();
        [
            val("frame", self.frame.to_string()),
            val("damage", areas.join(" ")),
        ]
    }
}

/// Put a picture on pixels that are blue, green, red and alpha, with the colors multiplied by that.
fn blend(
    pixels: &mut [u8],
    size: (u32, u32),
    picture: &Picture,
    (x, y): (i32, i32),
) -> Option<Area> {
    let left = x.clamp(0, size.0 as i32);
    let top = y.clamp(0, size.1 as i32);
    let right = (x + picture.width as i32).clamp(0, size.0 as i32);
    let bottom = (y + picture.height as i32).clamp(0, size.1 as i32);
    if left >= right || top >= bottom {
        return None;
    }
    let count = (right - left) as usize * 4;
    for row in top..bottom {
        let from = ((row - y) as usize * picture.width as usize + (left - x) as usize) * 4;
        let to = (row as usize * size.0 as usize + left as usize) * 4;
        let source = picture.rgba[from..from + count].chunks_exact(4);
        for (new, old) in source.zip(pixels[to..to + count].chunks_exact_mut(4)) {
            let alpha = u32::from(new[3]);
            let mix = |new: u8, old: u8| {
                ((u32::from(new) * alpha + u32::from(old) * (255 - alpha) + 127) / 255) as u8
            };
            let mixed = [
                mix(new[2], old[0]),
                mix(new[1], old[1]),
                mix(new[0], old[2]),
                mix(255, old[3]),
            ];
            old.copy_from_slice(&mixed);
        }
    }
    let to = |n: i32| n as u32;
    Some((to(left), to(top), to(right - left), to(bottom - top)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_cards_leave() {
        let mut x = 300.0;
        let suits = Suit::ALL.map(|suit| {
            x += 80.0;
            (suit, x, 10.0)
        });
        let mut fall = Fall::new(&suits, (680.0, 430.0), (71.0, 96.0), 3);
        let mut seen = Vec::new();
        let mut steps = 0;
        while let Some(body) = fall.step() {
            steps += 1;
            assert!(steps < 52 * 1000, "it ends");
            assert!(body.y <= 430.0 - 96.0);
            if seen.last() != Some(&body.card) {
                seen.push(body.card);
                let same = seen.iter().filter(|c| c.suit == body.card.suit).count();
                assert_eq!(fall.waiting(body.card.suit), 13 - same);
            }
        }
        assert_eq!(seen.len(), 52);
        // Kings first, in the order of the piles
        let first: Vec<_> = seen[..5].iter().map(|c| (c.suit, c.rank)).collect();
        assert_eq!(first[0], (Suit::Spades, KING));
        assert_eq!(first[3], (Suit::Clubs, KING));
        assert_eq!(first[4], (Suit::Spades, 12));
        assert_eq!(fall.step(), None);
    }

    #[test]
    fn blending() {
        let picture = Picture {
            width: 2,
            height: 1,
            rgba: vec![200, 100, 50, 255, 200, 100, 50, 0],
        };
        let mut pixels = vec![9; 3 * 2 * 4];
        let area = blend(&mut pixels, (3, 2), &picture, (1, 1));
        assert_eq!(area, Some((1, 1, 2, 1)));
        assert_eq!(pixels[16..20], [50, 100, 200, 255]);
        assert_eq!(pixels[20..24], [9; 4]);
        assert!(pixels[..16].iter().all(|p| *p == 9));
        // Half of it is outside.
        let area = blend(&mut pixels, (3, 2), &picture, (-1, 0));
        assert_eq!(area, Some((0, 0, 1, 1)));
        assert_eq!(pixels[..4], [9; 4]);
        assert_eq!(blend(&mut pixels, (3, 2), &picture, (3, 0)), None);
        assert_eq!(blend(&mut pixels, (3, 2), &picture, (0, -1)), None);
    }

    #[test]
    fn what_the_compositor_is_told() {
        let mut canvas = Canvas::new(4, 4).unwrap();
        assert!(canvas.props().contains(&val("format", "argb8888")));
        let props = canvas.update(&[(0, 0, 2, 2), (1, 1, 3, 3)]);
        assert_eq!(props[0], val("frame", "1"));
        assert_eq!(props[1], val("damage", "0 0 2 2 1 1 3 3"));
        assert!(Canvas::new(0, 4).is_err());
    }
}
