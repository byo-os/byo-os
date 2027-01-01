//! Simple looks for pictures. Each only changes the numbers of a pixel by themselves, so it costs next to nothing.

use crate::frame::Frame;
use byo_kit::{tr_later, tr_now};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Effect {
    #[default]
    None,
    Vivid,
    Warm,
    Cool,
    Mono,
    Sepia,
}

/// All of them, with what they are called
pub const ALL: [(Effect, &str, &str); 6] = [
    (Effect::None, "none", tr_later!("None")),
    // Translators: An effect that makes the colors stronger
    (Effect::Vivid, "vivid", tr_later!("Vivid")),
    // Translators: An effect that makes the picture more yellow
    (Effect::Warm, "warm", tr_later!("Warm")),
    // Translators: A filter that makes colors more blue, the opposite of Warm
    (Effect::Cool, "cool", tr_later!("Cool")),
    (Effect::Mono, "mono", tr_later!("Mono")),
    (Effect::Sepia, "sepia", tr_later!("Sepia")),
];

/// How much more there is of the brightness and of both colors, and what is added to these
type Change = (f32, f32, [f32; 2]);

impl Effect {
    /// What it is called in the language of people
    pub fn label(self) -> &'static str {
        let found = ALL.iter().find(|e| e.0 == self);
        found.map_or("", |e| tr_now!(e.2))
    }

    pub fn from_name(name: &str) -> Self {
        let found = ALL.iter().find(|e| e.1 == name);
        found.map_or(Self::None, |e| e.0)
    }

    fn change(self) -> Option<Change> {
        Some(match self {
            Self::None => return None,
            Self::Vivid => (1.08, 1.4, [0.0, 0.0]),
            Self::Warm => (1.0, 1.0, [-10.0, 8.0]),
            Self::Cool => (1.0, 1.0, [10.0, -8.0]),
            Self::Mono => (1.0, 0.0, [0.0, 0.0]),
            Self::Sepia => (1.0, 0.0, [-18.0, 14.0]),
        })
    }

    pub fn apply(self, frame: &mut Frame) {
        let Some((contrast, color, shifts)) = self.change() else {
            return;
        };
        let table = |f: &dyn Fn(f32) -> f32| -> [u8; 256] {
            std::array::from_fn(|i| f(i as f32).round().clamp(0.0, 255.0) as u8)
        };
        let bright = table(&|y| (y - 128.0) * contrast + 128.0);
        let colors = shifts.map(|shift| table(&|c| (c - 128.0) * color + 128.0 + shift));
        let tables = [bright, colors[0], colors[1]];
        for (plane, table) in frame.planes_mut().into_iter().zip(tables) {
            plane.iter_mut().for_each(|p| *p = table[usize::from(*p)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks() {
        let with = |effect: Effect, yuv| {
            let mut frame = Frame::plain(2, 2, yuv);
            effect.apply(&mut frame);
            [frame.pixels[0], frame.pixels[4], frame.pixels[5]]
        };
        assert_eq!(with(Effect::None, [50, 60, 70]), [50, 60, 70]);
        assert_eq!(with(Effect::Mono, [50, 60, 70]), [50, 128, 128]);
        assert_eq!(with(Effect::Vivid, [128, 118, 255]), [128, 114, 255]);
        assert_eq!(with(Effect::Warm, [50, 5, 70]), [50, 0, 78]);
        assert_eq!(Effect::from_name("sepia"), Effect::Sepia);
        assert_eq!(Effect::from_name("?"), Effect::None);
    }
}
