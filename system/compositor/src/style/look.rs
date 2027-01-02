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
    /// Only for apps with that accent color, as in a palette
    pub for_accent: Option<String>,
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
                Prop::Remove { key } | Prop::Refer { key, .. } => {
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
    /// What is different on screens with only a few colors, one of which is a gray (`few-colors-…`), and with black, white and
    /// maybe inks that are no grays (`no-grays-…`)
    few: HashMap<String, Color>,
    no_grays: HashMap<String, Color>,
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

    /// If that is another one on a screen with few colors, with a gray or without
    pub fn few_color(&self, name: &str, has_gray: bool) -> Option<Color> {
        let colors = if has_gray { &self.few } else { &self.no_grays };
        colors.get(name).copied()
    }

    /// Whether it was made for a few colors, too
    pub fn has_few(&self) -> bool {
        !self.few.is_empty()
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
                let few = key.strip_prefix("few-colors-");
                let (colors, key) = match (few, key.strip_prefix("no-grays-")) {
                    (Some(key), _) => (&mut self.few, key),
                    (_, Some(key)) => (&mut self.no_grays, key),
                    _ => (&mut self.colors, &**key),
                };
                colors.insert(key.to_owned(), color);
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

/// All colors that a theme has for one accent color
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Accent {
    /// The one that stands for it, in Oklab, where distances are as people see them
    color: Oklaba,
    dark: Palette,
    light: Palette,
    /// Those that are different with it, and their images
    skins: HashMap<String, String>,
    images: HashMap<String, Arc<SkinImage>>,
}

impl Accent {
    pub fn palette(&self, is_light: bool) -> &Palette {
        match is_light {
            true => &self.light,
            false => &self.dark,
        }
    }
}

/// How different two accent colors are. The hue counts most, as each theme has its own idea of how dark they are.
fn distance(a: Oklaba, b: Oklaba) -> f32 {
    (a.a - b.a).hypot(a.b - b.b) + 0.1 * (a.lightness - b.lightness).abs()
}

/// All skins and palettes that there are
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Look {
    skins: HashMap<String, String>,
    dark: Palette,
    light: Palette,
    /// Palettes for apps that have such an accent color, see `for-accent`
    pub accents: Vec<Accent>,
    /// If it only knows one of them, everything has that color scheme.
    pub is_light: Option<bool>,
    /// The images of skins that have one
    images: HashMap<String, Arc<SkinImage>>,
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
            if let Some(color) = palette.get("for-accent") {
                look.add_accent(color, palette, is_dark, is_light);
                continue;
            }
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
            let Some(name) = &skin.name else {
                continue;
            };
            let class = skin.class.clone().unwrap_or_default();
            let skins = match skin.for_accent.as_deref() {
                Some(color) => look.accent_for(color).map(|a| &mut a.skins),
                None => Some(&mut look.skins),
            };
            if let Some(skins) = skins {
                skins.insert(name.clone(), class);
            }
        }
        look
    }

    /// The images of all skins, as [`Files::read`](super::images::Files::read) finds them
    pub fn add_images(&mut self, found: Vec<(&SkinProps, Arc<SkinImage>)>) {
        for (skin, image) in found {
            let images = match skin.for_accent.as_deref() {
                Some(color) => self.accent_for(color).map(|a| &mut a.images),
                None => Some(&mut self.images),
            };
            if let Some((images, name)) = images.zip(skin.name.clone()) {
                images.insert(name, image);
            }
        }
    }

    fn accent_for(&mut self, color: &str) -> Option<&mut Accent> {
        let color = Oklaba::from(parse_color(color)?);
        self.accents.iter_mut().find(|a| a.color == color)
    }

    fn add_accent(&mut self, color: &str, palette: &PaletteProps, is_dark: bool, is_light: bool) {
        let Some(color) = parse_color(color).map(Oklaba::from) else {
            return;
        };
        let known = self.accents.iter().position(|a| a.color == color);
        let at = known.unwrap_or_else(|| {
            self.accents.push(Accent {
                color,
                ..Accent::default()
            });
            self.accents.len() - 1
        });
        if is_dark {
            self.accents[at].dark.add(palette);
        }
        if is_light {
            self.accents[at].light.add(palette);
        }
    }

    /// Which of the accents is the most like a color
    pub fn nearest(&self, color: Color) -> Option<usize> {
        let color = Oklaba::from(color);
        let all = self.accents.iter().enumerate();
        let nearest = all
            .min_by(|(_, a), (_, b)| distance(a.color, color).total_cmp(&distance(b.color, color)));
        nearest.map(|(i, _)| i)
    }

    pub fn palette(&self, is_light: bool) -> &Palette {
        match is_light {
            true => &self.light,
            false => &self.dark,
        }
    }

    /// The classes that a skin stands for, with one of the accents or without
    pub fn skin(&self, name: &str, accent: Option<usize>) -> &str {
        let of_accent = accent.and_then(|i| self.accents.get(i)?.skins.get(name));
        let own = of_accent.or_else(|| self.skins.get(name));
        own.map_or_else(|| skins::usual(name), String::as_str)
    }

    /// Its image. If an accent has the skin without one, there is none.
    pub fn image(&self, name: &str, accent: Option<usize>) -> Option<&Arc<SkinImage>> {
        let accent = accent.and_then(|i| self.accents.get(i));
        match accent.filter(|a| a.skins.contains_key(name)) {
            Some(accent) => accent.images.get(name),
            None => self.images.get(name),
        }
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
    fn colors_for_few_colors() {
        let usual = palette(&[("surface", "#c0c0c0"), ("monospace-font", "A")]);
        let few = palette(&[
            ("few-colors-line", "#808080"),
            ("no-grays-titlebar", "#000000"),
        ]);
        let look = Look::new([&usual, &few].into_iter(), std::iter::empty());
        let light = look.palette(true);
        assert!(light.has_few());
        assert_eq!(light.few_color("line", true), parse_color("#808080"));
        assert_eq!(light.few_color("line", false), None);
        assert_eq!(light.few_color("titlebar", false), parse_color("#000000"));
        assert_eq!((light.color("line"), light.color("titlebar")), (None, None));
    }

    #[test]
    fn the_nearest_accent() {
        let one = |color, scheme, surface| {
            palette(&[
                ("for-accent", color),
                ("color-scheme", scheme),
                ("surface", surface),
            ])
        };
        let all = [
            palette(&[("surface", "#ffffff")]),
            one("#386a20", "light", "#f7fbf2"),
            one("#386a20", "dark", "#101510"),
            one("#8f4c38", "light", "#fff8f6"),
        ];
        let look = Look::new(all.iter(), std::iter::empty());
        assert_eq!(look.accents.len(), 2);
        assert_eq!(look.is_light, None, "only the first one is for everyone");
        let nearest = |color| look.nearest(parse_color(color).unwrap());
        assert_eq!((nearest("#22c55e"), nearest("#ef4444")), (Some(0), Some(1)));
        let surface = |is_light| look.accents[0].palette(is_light).color("surface");
        assert_eq!(surface(true), parse_color("#f7fbf2"));
        assert_eq!(surface(false), parse_color("#101510"));
        assert_eq!(Look::default().nearest(Color::WHITE), None);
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
        assert_eq!(look.skin("button", None), "bg-red-500");
        assert_eq!(look.skin("menu", None), skins::usual("menu"));
        assert_eq!(look.skin("nothing", None), "");
        // An accent can have others.
        let red = palette(&[("for-accent", "#ff0000")]);
        let own = SkinProps {
            class: Some("bg-accent".into()),
            for_accent: Some("#ff0000".into()),
            ..skin.clone()
        };
        let look = Look::new([&red].into_iter(), [&own, &skin].into_iter());
        assert_eq!(look.skin("button", None), "bg-red-500");
        assert_eq!(look.skin("button", Some(0)), "bg-accent");
        assert_eq!(look.skin("menu", Some(0)), skins::usual("menu"));
    }
}
