//! What a theme changes: `skin` objects say what `skin-button` and so on mean, and `palette` objects have
//! other colors, sizes and fonts. See `THEMES.md`.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::prelude::*;
use byo::{FromProps, Prop};

use super::color::parse_color;
use super::images::SkinImage;
use super::skins;
use crate::props::types::parse_f32;

/// What a `skin` object says.
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct SkinProps {
    pub name: Option<String>,
    pub class: Option<String>,
    // Files with an image instead of the background, for displays of these densities. See `images.rs`.
    pub image: Option<String>,
    pub image_2x: Option<String>,
    pub image_3x: Option<String>,
    // As `background-image-slice` and `background-image-repeat`
    pub image_slice: Option<String>,
    pub image_repeat: Option<String>,
    // Something else if there is something else in the files
    pub image_version: Option<String>,
}

/// What a `palette` object says. It has the same props as a `theme`, and there can be others.
#[derive(Component, Debug, Default, Clone)]
pub struct PaletteProps(HashMap<String, String>);

impl FromProps for PaletteProps {
    fn from_props(props: &[Prop]) -> Self {
        let mut new = Self::default();
        new.apply_props(props);
        new
    }

    fn apply_props(&mut self, props: &[Prop]) {
        for prop in props {
            match prop {
                Prop::Value { key, value } => {
                    self.0.insert(key.to_string(), value.to_string());
                }
                Prop::Remove { key } => {
                    self.0.remove(&**key);
                }
                Prop::Boolean { .. } => {}
            }
        }
    }
}

impl PaletteProps {
    fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }
}

/// The palettes for one color scheme
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Palette {
    colors: HashMap<String, Color>,
    lengths: HashMap<String, f32>,
    pub font: Option<String>,
    /// For bold text, if that has another one
    pub bold_font: Option<String>,
    /// One made of pixels, for displays that show it well
    pub pixel_font: Option<String>,
    pub monospace_font: Option<String>,
    /// All corners are, unless they have the class `rounded-always`.
    pub is_square: bool,
    /// Nothing has a soft shadow or relief, looks like a bubble, or blurs what is behind it.
    pub is_flat: bool,
}

/// No length in a palette can be more than that, in pixels.
const LONGEST: f32 = 200.0;

impl Palette {
    pub fn color(&self, name: &str) -> Option<Color> {
        self.colors.get(name).copied()
    }

    pub fn length(&self, name: &str) -> Option<f32> {
        self.lengths.get(name).copied()
    }

    /// What it doesn't say stays.
    fn add(&mut self, props: &PaletteProps) {
        for (key, value) in &props.0 {
            if let Some(length) = parse_f32(value) {
                // This one isn't in pixels.
                let most = if key == "font-weight" { 900.0 } else { LONGEST };
                self.lengths.insert(key.clone(), length.clamp(0.0, most));
            } else if let Some(color) = parse_color(value) {
                self.colors.insert(key.clone(), color);
            }
        }
        let font = |name| {
            let font = props.get(name).filter(|f| !f.trim().is_empty());
            font.map(str::to_owned)
        };
        self.font = font("font").or(self.font.take());
        self.bold_font = font("bold-font").or(self.bold_font.take());
        self.pixel_font = font("pixel-font").or(self.pixel_font.take());
        self.monospace_font = font("monospace-font").or(self.monospace_font.take());
        self.is_square = props
            .get("corners")
            .map_or(self.is_square, |c| c == "square");
        self.is_flat = props.get("effects").map_or(self.is_flat, |e| e == "flat");
    }
}

/// All skins and palettes that there are
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Look {
    skins: HashMap<String, String>,
    dark: Palette,
    light: Palette,
    /// If it only knows one of them, everything has that color scheme.
    pub is_light: Option<bool>,
    /// Whether a skin has another color for text in it, see `ink.rs`.
    pub has_ink: bool,
    /// The images of skins that have one
    pub images: HashMap<String, Arc<SkinImage>>,
}

impl Look {
    /// From all that there are, the last ones of which count most
    pub fn new<'a>(
        palettes: impl Iterator<Item = &'a PaletteProps>,
        skins: impl Iterator<Item = &'a SkinProps>,
    ) -> Self {
        let mut look = Self::default();
        let (mut has_dark, mut has_light) = (false, false);
        for palette in palettes {
            let (is_dark, is_light) = match palette.get("color-scheme") {
                Some("dark") => (true, false),
                Some("light") => (false, true),
                _ => (true, true),
            };
            if is_dark {
                look.dark.add(palette);
            }
            if is_light {
                look.light.add(palette);
            }
            has_dark |= is_dark;
            has_light |= is_light;
        }
        look.is_light = (has_dark != has_light).then_some(has_light);
        for skin in skins {
            if let Some(name) = &skin.name {
                let class = skin.class.clone().unwrap_or_default();
                look.has_ink |= class.contains(super::ink::CLASS);
                look.skins.insert(name.clone(), class);
            }
        }
        look
    }

    pub fn palette(&self, is_light: bool) -> &Palette {
        match is_light {
            true => &self.light,
            false => &self.dark,
        }
    }

    /// The classes that a skin stands for
    pub fn skin(&self, name: &str) -> &str {
        let own = self.skins.get(name).map(String::as_str);
        own.unwrap_or_else(|| skins::usual(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn palette(props: &[(&'static str, &'static str)]) -> PaletteProps {
        let props: Vec<_> = props.iter().map(|(k, v)| Prop::val(*k, *v)).collect();
        PaletteProps::from_props(&props)
    }

    #[test]
    fn palettes_add_up() {
        let both = palette(&[("corners", "square"), ("control-radius", "0")]);
        let light = palette(&[
            ("color-scheme", "light"),
            ("surface", "#c0c0c0"),
            ("control-radius", "3"),
            ("font", "A, B"),
        ]);
        let look = Look::new([&both, &light].into_iter(), std::iter::empty());
        assert_eq!(look.is_light, None, "the first one is for both");
        let (dark, light) = (look.palette(false), look.palette(true));
        assert!(dark.is_square && light.is_square && !light.is_flat);
        assert_eq!(dark.color("surface"), None);
        assert_eq!(light.color("surface"), parse_color("#c0c0c0"));
        assert_eq!(dark.length("control-radius"), Some(0.0));
        assert_eq!(light.length("control-radius"), Some(3.0));
        assert_eq!(light.font.as_deref(), Some("A, B"));
    }

    #[test]
    fn palettes_for_one_scheme() {
        let light = palette(&[("color-scheme", "light")]);
        let look = Look::new([&light].into_iter(), std::iter::empty());
        assert_eq!(look.is_light, Some(true));
        assert_eq!(Look::default().is_light, None);
    }

    #[test]
    fn skins_that_are_not_there_are_the_usual_ones() {
        let skin = SkinProps {
            name: Some("button".into()),
            class: Some("bg-red-500".into()),
            ..SkinProps::default()
        };
        let look = Look::new(std::iter::empty(), [&skin].into_iter());
        assert_eq!(look.skin("button"), "bg-red-500");
        assert_eq!(look.skin("menu"), skins::usual("menu"));
        assert_eq!(look.skin("nothing"), "");
    }
}
