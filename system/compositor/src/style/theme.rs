//! Colors by what they are for, such as `bg-surface` and `text-fg`. What they look like depends
//! on the `appearance` object: dark or light, the accent color, and so on. See `THEME.md`.

use std::sync::RwLock;

use bevy::prelude::*;
use byo::FromProps;

use super::palette::tailwind_color;
use crate::props::layer::LayerProps;
use crate::props::text::TextProps;
use crate::props::tty::TtyProps;
use crate::props::types::ByoColor;
use crate::props::view::ViewProps;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub is_light: bool,
    accent: Color,
    has_contrast: bool,
    pub has_reduced_motion: bool,
}

/// blue-500
const ACCENT: Color = Color::srgb(0.231, 0.51, 0.965);

const DEFAULT: Theme = Theme {
    is_light: false,
    accent: ACCENT,
    has_contrast: false,
    has_reduced_motion: false,
};

/// Classes are resolved in many places. There is only one appearance for all of them.
static CURRENT: RwLock<Theme> = RwLock::new(DEFAULT);

pub fn current() -> Theme {
    *CURRENT.read().expect("nobody panics with it")
}

/// Shades of zinc for dark, light, dark with high contrast, and light with that. 0 is white,
/// and 1000 black.
const GRAYS: [(&str, [u16; 4]); 17] = [
    // What is behind everything in a window
    ("surface", [900, 50, 1000, 0]),
    // What lies on it: cards, menus and side bars
    ("raised", [800, 0, 900, 0]),
    // Where one can write
    ("field", [900, 0, 1000, 0]),
    ("titlebar", [700, 200, 800, 100]),
    ("titlebar-inactive", [800, 100, 900, 0]),
    // Buttons and so on
    ("control", [700, 200, 700, 200]),
    ("control-hover", [600, 300, 600, 300]),
    ("control-pressed", [800, 400, 500, 400]),
    // Behind something without a background of its own, while the pointer is there
    ("hover", [800, 200, 700, 200]),
    ("line", [700, 300, 400, 600]),
    ("line-faint", [800, 200, 500, 500]),
    ("line-strong", [500, 400, 200, 800]),
    ("fg", [100, 900, 0, 1000]),
    ("fg-muted", [400, 500, 200, 800]),
    ("fg-faint", [500, 400, 300, 700]),
    // What shines through where something is selected in a window that isn't in front
    ("selected-inactive", [500, 400, 400, 500]),
    ("backdrop", [950, 300, 1000, 200]),
];

impl Theme {
    /// A color by its name. `None` if it isn't one of these.
    pub fn color(&self, name: &str) -> Option<Color> {
        if let Some((_, shades)) = GRAYS.iter().find(|(n, _)| *n == name) {
            let at = usize::from(self.is_light) + 2 * usize::from(self.has_contrast);
            let color = match shades[at] {
                0 => Color::WHITE,
                1000 => Color::BLACK,
                shade => tailwind_color("zinc", shade)?,
            };
            return Some(match name {
                "selected-inactive" => color.with_alpha(0.3),
                _ => color,
            });
        }
        Some(match name {
            "accent" => self.accent,
            "accent-hover" => self.accent.mix(&Color::WHITE, 0.2),
            "accent-pressed" => self.accent.mix(&Color::BLACK, 0.15),
            "on-accent" => match self.accent.to_linear().luminance() > 0.45 {
                true => tailwind_color("zinc", 900)?,
                false => Color::WHITE,
            },
            "selected" => {
                let alpha = if self.is_light { 0.3 } else { 0.5 };
                self.accent.with_alpha(alpha)
            }
            "danger" => tailwind_color("red", 500)?,
            "danger-hover" => tailwind_color("red", 400)?,
            "danger-pressed" => tailwind_color("red", 600)?,
            "on-danger" => Color::WHITE,
            "success" => tailwind_color("green", if self.is_light { 600 } else { 500 })?,
            "warning" => tailwind_color("amber", if self.is_light { 600 } else { 400 })?,
            _ => return None,
        })
    }
}

/// What an `appearance` object says.
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct AppearanceProps {
    pub color_scheme: Option<String>,
    pub accent: Option<ByoColor>,
    pub contrast: Option<String>,
    pub reduced_motion: bool,
}

/// Which of several objects was made last. That one counts.
#[derive(Component)]
pub struct Made(pub u64);

impl From<&AppearanceProps> for Theme {
    fn from(props: &AppearanceProps) -> Self {
        Self {
            is_light: props.color_scheme.as_deref() == Some("light"),
            accent: props
                .accent
                .as_ref()
                .map_or(ACCENT, |c| c.0.with_alpha(1.0)),
            has_contrast: props.contrast.as_deref() == Some("high"),
            has_reduced_motion: props.reduced_motion,
        }
    }
}

/// Have everything look like the current appearance.
pub fn update_theme(
    appearances: Query<(&AppearanceProps, &Made)>,
    mut views: Query<&mut ViewProps>,
    mut texts: Query<&mut TextProps>,
    mut ttys: Query<&mut TtyProps>,
    mut layers: Query<&mut LayerProps>,
    mut shown: Local<Option<Theme>>,
    clear_color: Option<ResMut<ClearColor>>,
) {
    let last = appearances.iter().max_by_key(|(_, made)| made.0);
    let theme = last.map_or(DEFAULT, |(props, _)| Theme::from(props));
    if theme == shown.unwrap_or(DEFAULT) {
        return;
    }
    *shown = Some(theme);
    *CURRENT.write().expect("nobody panics with it") = theme;
    if let (Some(mut clear_color), Some(color)) = (clear_color, theme.color("backdrop")) {
        clear_color.0 = color;
    }
    views.iter_mut().for_each(|mut p| p.set_changed());
    texts.iter_mut().for_each(|mut p| p.set_changed());
    ttys.iter_mut().for_each(|mut p| p.set_changed());
    layers.iter_mut().for_each(|mut p| p.set_changed());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_and_light() {
        let light = Theme {
            is_light: true,
            ..DEFAULT
        };
        let luminance = |t: &Theme, name| t.color(name).unwrap().to_linear().luminance();
        for theme in [DEFAULT, light] {
            for (name, _) in GRAYS {
                assert!(theme.color(name).is_some(), "{name}");
            }
            // Text can be read on what it is on.
            for back in ["surface", "raised", "field", "titlebar", "control"] {
                let (a, b) = (luminance(&theme, "fg"), luminance(&theme, back));
                let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(contrast > 7.0, "{contrast} for {back}");
            }
        }
        assert!(luminance(&light, "surface") > luminance(&DEFAULT, "surface"));
        assert_eq!(DEFAULT.color("nothing"), None);
    }

    #[test]
    fn text_on_the_accent() {
        let on = |accent| {
            let theme = Theme { accent, ..DEFAULT };
            theme.color("on-accent").unwrap()
        };
        assert_eq!(on(ACCENT), Color::WHITE);
        assert_ne!(on(Color::srgb(1.0, 0.9, 0.2)), Color::WHITE);
    }
}
