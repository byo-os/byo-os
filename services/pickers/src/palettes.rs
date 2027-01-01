//! Colors to choose from: those that are always there, those that someone has used or saved, and their own palettes.

use crate::color::Color;
use crate::saved::Saved;
use byo_kit::{tr, tr_later, tr_now};

const BASIC: [u32; 40] = [
    0xef4444, 0xf97316, 0xf59e0b, 0xeab308, 0x84cc16, 0x22c55e, 0x10b981, 0x14b8a6, 0x06b6d4,
    0x0ea5e9, 0x3b82f6, 0x6366f1, 0x8b5cf6, 0xa855f7, 0xd946ef, 0xec4899, 0xf43f5e, 0x78350f,
    0x57534e, 0x334155, 0x000000, 0x27272a, 0x3f3f46, 0x52525b, 0x71717a, 0xa1a1aa, 0xd4d4d8,
    0xe4e4e7, 0xf4f4f5, 0xffffff, 0x991b1b, 0x9a3412, 0x854d0e, 0x3f6212, 0x166534, 0x115e59,
    0x155e75, 0x1e40af, 0x5b21b6, 0x9d174d,
];

const PASTEL: [u32; 20] = [
    0xfecaca, 0xfed7aa, 0xfde68a, 0xfef08a, 0xd9f99d, 0xbbf7d0, 0xa7f3d0, 0x99f6e4, 0xa5f3fc,
    0xbae6fd, 0xbfdbfe, 0xc7d2fe, 0xddd6fe, 0xe9d5ff, 0xf5d0fe, 0xfbcfe8, 0xfecdd3, 0xe7e5e4,
    0xe2e8f0, 0xf5f5f4,
];

const DARK: [u32; 20] = [
    0x7f1d1d, 0x7c2d12, 0x78350f, 0x713f12, 0x365314, 0x14532d, 0x064e3b, 0x134e4a, 0x164e63,
    0x0c4a6e, 0x1e3a8a, 0x312e81, 0x4c1d95, 0x581c87, 0x701a75, 0x831843, 0x881337, 0x292524,
    0x0f172a, 0x18181b,
];

/// Palettes that are always there: how they are called in props, and what people see
const BUILT_IN: [(&str, &str, &[u32]); 3] = [
    ("basic", tr_later!("colors", "Basic"), &BASIC),
    ("pastel", tr_later!("Pastel"), &PASTEL),
    ("dark", tr_later!("colors", "Dark"), &DARK),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Palette {
    BuiltIn(usize),
    Recent,
    Saved,
    /// One that someone has made
    Own(usize),
}

fn color_of_code(code: u32) -> Color {
    let [_, r, g, b] = code.to_be_bytes();
    Color::from_bytes([r, g, b, 255])
}

impl Palette {
    /// All that there are, with their names
    pub fn all(saved: &Saved) -> Vec<(Self, String)> {
        let built_in = BUILT_IN.iter().enumerate();
        let built_in =
            built_in.map(|(i, (_, label, _))| (Self::BuiltIn(i), tr_now!(label).to_owned()));
        // Translators: Colors that were used lately
        let used = [(Self::Recent, tr!("Recent")), (Self::Saved, tr!("Saved"))];
        let used = used.map(|(palette, label)| (palette, label.to_owned()));
        let own = saved.palettes.iter().enumerate();
        let own = own.map(|(i, p)| (Self::Own(i), p.name.clone()));
        built_in.chain(used).chain(own).collect()
    }

    /// What it is called in props
    pub fn key(self) -> String {
        match self {
            Self::BuiltIn(i) => BUILT_IN[i].0.to_owned(),
            Self::Recent => "recent".to_owned(),
            Self::Saved => "saved".to_owned(),
            Self::Own(i) => format!("own-{i}"),
        }
    }

    /// Also by the name that someone has given to theirs
    pub fn find(name: &str, saved: &Saved) -> Option<Self> {
        let all = Self::all(saved);
        let by_key = all.iter().find(|(p, _)| p.key() == name);
        let found = by_key.or_else(|| all.iter().find(|(_, label)| label == name));
        found.map(|(palette, _)| *palette)
    }

    pub fn colors(self, saved: &Saved) -> Vec<Color> {
        match self {
            Self::BuiltIn(i) => BUILT_IN[i].2.iter().map(|c| color_of_code(*c)).collect(),
            Self::Recent => saved.recent.clone(),
            Self::Saved => saved.colors.clone(),
            Self::Own(i) => (saved.palettes.get(i)).map_or_else(Vec::new, |p| p.colors.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saved;

    #[test]
    fn by_their_names() {
        let mut saved = Saved::default();
        saved.colors.push(Color::WHITE);
        saved.palettes.push(saved::Palette {
            name: "Kitchen".into(),
            colors: vec![Color::BLACK],
        });
        assert_eq!(Palette::find("dark", &saved), Some(Palette::BuiltIn(2)));
        assert_eq!(Palette::find("Kitchen", &saved), Some(Palette::Own(0)));
        assert_eq!(Palette::find("own-0", &saved), Some(Palette::Own(0)));
        assert_eq!(Palette::find("own-1", &saved), None);
        assert_eq!(Palette::Own(0).colors(&saved), [Color::BLACK]);
        assert_eq!(Palette::Own(7).colors(&saved), []);
        assert_eq!(Palette::Saved.colors(&saved), [Color::WHITE]);
        let all = Palette::all(&saved);
        assert_eq!(all.len(), 6);
        for (palette, _) in all {
            assert_eq!(Palette::find(&palette.key(), &saved), Some(palette));
        }
    }
}
