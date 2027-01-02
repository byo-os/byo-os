//! Our letters in space, and what they are made of

use super::Ask;
use super::balloons::{Room, Tone};
use crate::draw::{Color, mix, smooth};
use crate::logo;
use crate::solid::{Hit, Mesh, Place, V3, dot, unit};

/// Where the middle of each letter is, from the middle of all. The rims need some space between them.
pub fn middles() -> [f32; 3] {
    logo::letters().map(|path| {
        let bounds = path.bounds();
        (bounds.left() + bounds.width() / 2.0 - logo::WIDTH / 2.0) * 1.09
    })
}

/// All three, with a round rim of so many steps. They are 1 high, and in the middle.
pub fn letters(fine: u32) -> Vec<Mesh> {
    let middles = middles();
    logo::letters()
        .iter()
        .enumerate()
        .map(|(i, path)| {
            let bounds = path.bounds();
            let middle = bounds.left() + bounds.width() / 2.0;
            let middle = Place::at([middles[i] - middle, 0.5, 0.0]).size([1.0, 1.0, 0.17]);
            Mesh::round(path, 0.045, fine).placed(&middle)
        })
        .collect()
}

pub struct Look {
    room: Room,
    tone: Tone,
    metal: Option<Color>,
}

impl Look {
    pub fn of(ask: &Ask) -> Self {
        Self {
            room: Room::new(),
            tone: Tone::new(),
            metal: match &*ask.choice("material") {
                "chrome" => Some([0.90, 0.92, 0.96]),
                "gold" => Some([1.0, 0.70, 0.26]),
                _ => None,
            },
        }
    }

    /// What the letter with this number looks like
    pub fn color(&self, hit: &Hit, which: usize) -> Color {
        let front = dot(hit.normal, hit.eye).clamp(0.0, 1.0);
        let around = self.room.seen(hit.mirror());
        let edge = (1.0 - front).powi(5);
        let light = match self.metal {
            Some(metal) => [0, 1, 2].map(|k| {
                let tint = metal[k] + (1.0 - metal[k]) * edge;
                (around[k] * 1.15 + 0.03) * tint
            }),
            None => {
                let base = logo::COLORS[which].map(|c| c.powf(2.2));
                let lamp: V3 = unit([-0.55, 0.65, 0.75]);
                let other: V3 = unit([0.9, 0.1, 0.35]);
                let much = 0.24
                    + 0.74 * dot(hit.normal, lamp).max(0.0)
                    + 0.20 * dot(hit.normal, other).max(0.0);
                // Like paint below glass
                let clear = 0.045 + 0.9 * edge;
                [0, 1, 2].map(|k| base[k] * much * 1.05 + around[k] * clear)
            }
        };
        let shown = self.tone.shown(light);
        mix(shown, [1.0; 3], smooth(3.0, 9.0, light[1]) * 0.3)
    }
}
