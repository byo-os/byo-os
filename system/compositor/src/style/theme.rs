//! Colors by what they are for, such as `bg-surface` and `text-fg`. What they look like depends
//! on the `appearance` object: dark or light, the accent color, and so on. See `THEME.md`.

use bevy::prelude::*;
use byo::{FromProps, Prop};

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
    /// Nobody has chosen an accent color, so what has its own colors keeps them.
    pub is_multicolor: bool,
    pub has_contrast: bool,
    /// How much larger all text is
    pub text_scale: f32,
    pub has_reduced_motion: bool,
}

/// blue-500
const ACCENT: Color = Color::srgb(0.231, 0.51, 0.965);

const DEFAULT: Theme = Theme {
    is_light: false,
    accent: ACCENT,
    is_multicolor: true,
    has_contrast: false,
    text_scale: 1.0,
    has_reduced_motion: false,
};

/// Classes are resolved in many places. There is only one appearance for all of them.
#[cfg(not(test))]
mod shared {
    use super::{DEFAULT, Theme};
    use std::sync::RwLock;

    static CURRENT: RwLock<Theme> = RwLock::new(DEFAULT);

    pub fn current() -> Theme {
        *CURRENT.read().expect("nobody panics with it")
    }

    pub fn set(theme: Theme) {
        *CURRENT.write().expect("nobody panics with it") = theme;
    }
}

/// Tests run at the same time, but each does everything in its own thread.
#[cfg(test)]
mod shared {
    use super::{DEFAULT, Theme};
    use std::cell::Cell;

    thread_local!(static CURRENT: Cell<Theme> = const { Cell::new(DEFAULT) });

    pub fn current() -> Theme {
        CURRENT.get()
    }

    pub fn set(theme: Theme) {
        CURRENT.set(theme);
    }
}

pub use shared::current;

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
        // The outline of something that has another color
        if let Some(fill) = name.strip_suffix("-line") {
            let much = if self.has_contrast { 0.4 } else { 0.08 };
            return Some(self.color(fill)?.mix(&self.color("fg")?, much));
        }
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
            // One sees through it, so what is on it keeps its color.
            "highlight" => match (self.is_multicolor, self.has_contrast) {
                (true, true) => self.color("control-hover")?,
                (true, false) => self.color("control-hover")?.with_alpha(0.6),
                (false, true) => self.accent.with_alpha(0.6),
                (false, false) => self.accent.with_alpha(0.35),
            },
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

/// How round corners are, in pixels, for classes such as `rounded-control`
const CORNERS: [(&str, f32); 6] = [
    // Buttons, and where one can write
    ("control", 6.0),
    ("check", 4.0),
    // One of a list or a menu
    ("item", 6.0),
    ("menu", 12.0),
    ("card", 12.0),
    ("window", 12.0),
];

/// How large things are with text of the usual size, for classes such as `h-control`. Those of
/// controls are what small, regular, large and extra large ones have on a Mac.
const SIZES: [(&str, f32); 7] = [
    ("control", 24.0),
    ("control-sm", 20.0),
    ("control-lg", 28.0),
    ("control-xl", 36.0),
    ("check", 16.0),
    ("item", 28.0),
    // Of sliders and progress bars
    ("track", 8.0),
];

/// How far what is in something is from its edges, for classes such as `px-control`
const PADDINGS: [(&str, f32); 5] = [
    ("control", 12.0),
    ("field", 8.0),
    ("item", 8.0),
    ("menu", 6.0),
    // Between things that belong together, such as a box and its label
    ("group", 8.0),
];

impl Theme {
    pub fn padding(name: &str) -> Option<f32> {
        Some(PADDINGS.iter().find(|(n, _)| *n == name)?.1)
    }

    pub fn corner(&self, name: &str) -> Option<f32> {
        Some(CORNERS.iter().find(|(n, _)| *n == name)?.1)
    }

    /// What has text in it has to be larger if text is.
    pub fn size(&self, name: &str) -> Option<f32> {
        let (_, size) = SIZES.iter().find(|(n, _)| *n == name)?;
        Some((size * self.text_scale).round())
    }
}

/// The names of those that aren't in [`GRAYS`]
const OTHERS: [&str; 18] = [
    "accent",
    "accent-hover",
    "accent-pressed",
    "on-accent",
    "selected",
    "highlight",
    "danger",
    "danger-hover",
    "danger-pressed",
    "on-danger",
    "success",
    "warning",
    "control-line",
    "control-hover-line",
    "accent-line",
    "accent-hover-line",
    "danger-line",
    "danger-hover-line",
];

/// Tell programs that draw by themselves how everything looks: colors, corners, sizes, paddings
/// and fonts. There is a `theme` object for the dark and one for the light. The one that counts is
/// `current`.
pub fn tell_theme(
    mut told: Local<Option<(Theme, Vec<Prop>)>>,
    emitter: Option<Res<crate::io::StdoutEmitter>>,
    fonts: Option<Res<crate::font::FontStore>>,
) {
    let theme = current();
    let mut same = Vec::new();
    for (name, padding) in PADDINGS {
        same.push(Prop::val(format!("{name}-padding"), padding.to_string()));
    }
    if let Some(fonts) = fonts {
        // What controls have. It doesn't have the `text-scale` in it.
        let size = super::tailwind::text_size("sm").unwrap_or(14.0);
        same.push(Prop::val("font-size", size.to_string()));
        for (key, family) in [
            ("font", &fonts.default_text_family),
            ("monospace-font", &fonts.default_tty_family),
        ] {
            same.push(Prop::val(key, fonts.name_of(family)));
        }
    }
    let new = (theme, same);
    if told.as_ref() == Some(&new) {
        return;
    }
    let Some(emitter) = emitter else {
        return;
    };
    let same = new.1.clone();
    *told = Some(new);
    emitter.frame(|em| {
        for (scheme, is_light) in [("dark", false), ("light", true)] {
            let this = Theme { is_light, ..theme };
            let mut props = vec![Prop::val("color-scheme", scheme)];
            props.extend((theme.is_light == is_light).then(|| Prop::flag("current")));
            for name in GRAYS.iter().map(|(name, _)| name).chain(&OTHERS) {
                if let Some(color) = this.color(name) {
                    props.push(Prop::val(*name, color.to_srgba().to_hex().to_lowercase()));
                }
            }
            for (name, radius) in CORNERS {
                props.push(Prop::val(format!("{name}-radius"), radius.to_string()));
            }
            for (name, _) in SIZES {
                let size = this.size(name).unwrap_or_default();
                props.push(Prop::val(format!("{name}-size"), size.to_string()));
            }
            props.extend(same.iter().cloned());
            em.upsert("theme", &format!("theme-{scheme}"), &props)?;
        }
        Ok(())
    });
}

/// What an `appearance` object says.
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct AppearanceProps {
    pub color_scheme: Option<String>,
    pub accent: Option<ByoColor>,
    pub contrast: Option<String>,
    pub text_scale: Option<f32>,
    pub reduced_motion: bool,
    /// How much larger the mouse pointer is
    pub pointer_size: Option<f32>,
    pub pointer_color: Option<ByoColor>,
    /// `system` is for those that the system has, instead of ours.
    pub pointer_theme: Option<String>,
    /// With `off`, it doesn't grow when someone shakes it.
    pub pointer_shake: Option<String>,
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
            // `multicolor` isn't a color.
            is_multicolor: props.accent.is_none(),
            has_contrast: props.contrast.as_deref() == Some("high"),
            text_scale: props.text_scale.unwrap_or(1.0).clamp(0.5, 3.0),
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
    shared::set(theme);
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
        assert_eq!(DEFAULT.color("nothing-line"), None);
        for name in OTHERS {
            assert!(DEFAULT.color(name).is_some(), "{name}");
        }
        // An outline is always a bit nearer to the text.
        assert!(luminance(&DEFAULT, "control-line") > luminance(&DEFAULT, "control"));
        assert!(luminance(&light, "control-line") < luminance(&light, "control"));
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

    #[test]
    fn without_a_color_it_is_multicolor() {
        for (accent, is_multicolor) in
            [("multicolor", true), ("#ec4899", false), ("#3b82f6", false)]
        {
            // Something else was chosen before.
            let mut props = AppearanceProps::from_props(&[Prop::val("accent", "#ff0000")]);
            props.apply_props(&[Prop::val("accent", accent)]);
            let theme = Theme::from(&props);
            assert_eq!(theme.is_multicolor, is_multicolor, "{accent}");
            let gray = theme.color("control-hover").unwrap().with_alpha(0.6);
            assert_eq!(theme.color("highlight") == Some(gray), is_multicolor);
            assert_eq!(theme.accent == ACCENT, accent == "multicolor", "{accent}");
        }
    }
}
