//! Pictures for behind everything. Each is a function that draws it as large as the screen is, so there are no files.
//!
//! In settings, they are `drawn:<id>`, where other wallpapers have a path.

mod alarm;
pub(crate) mod art;
pub(crate) mod fun;
mod neon;
mod tiles;
mod worlds;

use crate::draw::{Color, Sheet, hex};

/// What paths of these begin with
pub const SCHEME: &str = "drawn:";

/// Where they are in the settings
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Logo,
    Abstract,
    Scene,
    Fun,
    Pattern,
}

impl Group {
    pub const ALL: [Self; 5] = [
        Self::Logo,
        Self::Abstract,
        Self::Scene,
        Self::Fun,
        Self::Pattern,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Logo => "BYO/OS",
            // Translators: An adjective: abstract wallpapers
            Self::Abstract => tr_later!("Abstract"),
            Self::Scene => tr_later!("Scenes"),
            Self::Fun => tr_later!("Playful"),
            Self::Pattern => tr_later!("Patterns"),
        }
    }
}

/// What a picture is drawn for
pub struct Ask {
    pub is_light: bool,
    /// How many pixels one of an old screen has
    pub dot: u32,
    colors: &'static [u32],
}

impl Ask {
    fn color(&self, i: usize) -> Color {
        hex(self.colors.get(i).copied().unwrap_or(0))
    }

    fn ramp(&self) -> Vec<Color> {
        self.colors.iter().map(|c| hex(*c)).collect()
    }
}

pub struct Wall {
    pub id: &'static str,
    pub label: &'static str,
    pub group: Group,
    /// The themes that it goes well with, by their IDs
    pub themes: &'static [&'static str],
    light: &'static [u32],
    /// In the dark, if that is different
    dark: &'static [u32],
    draw: fn(&mut Sheet, &Ask),
}

impl Wall {
    /// Whether it is another one in the dark
    pub fn has_dark(&self) -> bool {
        !self.dark.is_empty()
    }

    /// RGBA
    pub fn draw(&self, (width, height): (u32, u32), is_light: bool) -> Vec<u8> {
        let mut sheet = Sheet::new(width, height);
        let colors = match is_light || self.dark.is_empty() {
            true => self.light,
            false => self.dark,
        };
        let ask = Ask {
            is_light,
            dot: (width.min(height) / 800).max(1),
            colors,
        };
        (self.draw)(&mut sheet, &ask);
        sheet.into_rgba()
    }
}

/// All of them, in the order that they are shown in
pub fn all() -> impl Iterator<Item = &'static Wall> {
    let all = art::LOGOS.iter().chain(art::ABSTRACT).chain(art::SCENES);
    let all = all.chain(alarm::ALL).chain(worlds::ALL);
    all.chain(fun::ALL).chain(tiles::ALL)
}

pub fn find(id: &str) -> Option<&'static Wall> {
    all().find(|w| w.id == id)
}

/// The one that a setting means, if it isn't a path
pub fn of_path(path: &str) -> Option<&'static Wall> {
    find(path.strip_prefix(SCHEME)?)
}

/// Those that go well with a theme
pub fn for_theme(theme: &str) -> impl Iterator<Item = &'static Wall> {
    all().filter(move |w| w.themes.contains(&theme))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_can_be_drawn() {
        for (i, wall) in all().enumerate() {
            assert!(all().take(i).all(|w| w.id != wall.id), "{} twice", wall.id);
            assert_eq!(
                of_path(&format!("{SCHEME}{}", wall.id)).unwrap().id,
                wall.id
            );
            for size in [(96, 60), (40, 90), (1, 1)] {
                let light = wall.draw(size, true);
                assert_eq!(light.len(), (size.0 * size.1 * 4) as usize);
                // Nothing is behind it.
                assert!(light.chunks(4).all(|p| p[3] == 255), "{}", wall.id);
            }
            let (light, dark) = (wall.draw((96, 60), true), wall.draw((96, 60), false));
            assert_eq!(light == dark, !wall.has_dark(), "{}", wall.id);
            let first = &light[..4];
            assert!(light.chunks(4).any(|p| p != first), "{} is empty", wall.id);
        }
        assert!(of_path("/home/ana/drawn:bloom").is_none());
    }

    #[test]
    fn each_theme_has_some() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/themes");
        let mut themes = Vec::new();
        for file in std::fs::read_dir(folder).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_some_and(|e| e == "toml") {
                themes.push(path.file_stem().unwrap().to_str().unwrap().to_owned());
            }
        }
        for theme in &themes {
            assert!(for_theme(theme).count() >= 2, "{theme}");
        }
        let used = all().flat_map(|w| w.themes);
        assert!(used.into_iter().all(|t| themes.iter().any(|a| a == t)));
    }
}
