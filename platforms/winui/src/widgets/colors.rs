//! Colors of the theme resources of WinUI, for what its own styles don't color as it has to be here

use byo_winui_bindings::*;
use windows_collections::IMap;
use windows_core::{IInspectable, Interface, Result};

use super::Env;
use crate::xaml::{Xaml, brush, text};

/// The names and colors of resources
pub type Colors = Vec<(String, Color)>;

pub fn solid([r, g, b]: [u8; 3]) -> Color {
    Color { a: 0xff, r, g, b }
}

/// White or black that one can see through
fn tone(is_dark: bool, light: u8, dark: u8) -> Color {
    match is_dark {
        true => Color {
            a: dark,
            r: 0xff,
            g: 0xff,
            b: 0xff,
        },
        false => Color {
            a: light,
            ..Color::default()
        },
    }
}

/// `SubtleFillColorSecondary`
pub fn clear_tone(is_dark: bool) -> Color {
    tone(is_dark, 0x09, 0x0f)
}

/// `SubtleFillColorTertiary`
pub fn faint_tone(is_dark: bool) -> Color {
    tone(is_dark, 0x06, 0x0a)
}

/// `TextFillColorPrimary`, `Secondary` and `Disabled`
pub fn ink(is_dark: bool) -> [Color; 3] {
    let light = [0xe4, 0x9e, 0x5c];
    let dark = [0xff, 0xc5, 0x5d];
    [0, 1, 2].map(|i| tone(is_dark, light[i], dark[i]))
}

/// What is written on the accent color
pub fn on_accent(is_dark: bool) -> Color {
    solid(if is_dark { [0; 3] } else { [0xff; 3] })
}

fn named(colors: &[(&str, Color)]) -> Colors {
    let all = colors.iter();
    all.map(|(name, color)| ((*name).to_owned(), *color))
        .collect()
}

/// `SystemFillColorCritical`
pub fn critical(is_dark: bool) -> [u8; 3] {
    match is_dark {
        true => [0xff, 0x99, 0xa4],
        false => [0xc4, 0x2b, 0x1c],
    }
}

/// `SystemFillColorCaution`
pub fn caution(is_dark: bool) -> [u8; 3] {
    match is_dark {
        true => [0xfc, 0xe1, 0x00],
        false => [0x9d, 0x5d, 0x00],
    }
}

/// A link that someone has opened. WinUI has no color for that, so it is as in Edge.
pub fn visited(is_dark: bool) -> Color {
    solid(match is_dark {
        true => [0xd9, 0xb0, 0xe8],
        false => [0x88, 0x17, 0x98],
    })
}

/// For the text of what destroys something, with the name of its usual color
pub fn red_text(name: &str, is_dark: bool) -> Colors {
    let red = solid(critical(is_dark));
    let states = ["", "PointerOver", "Pressed"];
    states.map(|state| (format!("{name}{state}"), red)).into()
}

/// `SystemFillColorCritical`, with black text in the dark as on the accent color
pub fn danger(is_dark: bool) -> Colors {
    let [r, g, b] = critical(is_dark);
    let back = |a: u8| Color { a, r, g, b };
    let front = |a: u8| Color {
        a,
        ..on_accent(is_dark)
    };
    named(&[
        ("AccentButtonBackground", back(0xff)),
        ("AccentButtonBackgroundPointerOver", back(0xe6)),
        ("AccentButtonBackgroundPressed", back(0xcc)),
        ("AccentButtonForeground", front(0xff)),
        ("AccentButtonForegroundPointerOver", front(0xff)),
        ("AccentButtonForegroundPressed", front(0xb3)),
    ])
}

/// As `SubtleButtonStyle`, which buttons in toolbars have. `control` is what the names of the resources begin with.
pub fn subtle(control: &str, is_dark: bool, is_selected: bool) -> Colors {
    let none = Color::default();
    let (clear, faint) = (clear_tone(is_dark), faint_tone(is_dark));
    let (usual, hovered) = match is_selected {
        true => (clear, faint),
        false => (none, clear),
    };
    [
        ("Background", usual),
        ("BackgroundPointerOver", hovered),
        ("BackgroundPressed", faint),
        ("BackgroundDisabled", usual),
        ("BorderBrush", none),
        ("BorderBrushPointerOver", none),
        ("BorderBrushPressed", none),
        ("BorderBrushDisabled", none),
    ]
    .map(|(name, color)| (format!("{control}{name}"), color))
    .into()
}

/// The same for one that is less important than those next to it
pub fn quiet(is_dark: bool, is_selected: bool) -> Colors {
    let [strong, weak, _] = ink(is_dark);
    let mut all = subtle("Button", is_dark, is_selected);
    all.extend(named(&[
        ("ButtonForeground", weak),
        ("ButtonForegroundPointerOver", strong),
        ("ButtonForegroundPressed", weak),
    ]));
    all
}

/// `ControlStrongFillColorDefault` and `Disabled`, for lines and bars
pub fn line(is_dark: bool, is_disabled: bool) -> Color {
    match is_disabled {
        true => tone(is_dark, 0x51, 0x3f),
        false => tone(is_dark, 0x72, 0x8b),
    }
}

/// `AccentFillColorDisabled`
pub fn off(is_dark: bool) -> Color {
    tone(is_dark, 0x37, 0x28)
}

/// For buttons on top of a picture or a map, which nobody may see through them
pub fn covering(is_dark: bool, is_selected: bool) -> Colors {
    let [usual, hovered, pressed] = match is_dark {
        true => [0x2d, 0x32, 0x27],
        false => [0xfb, 0xf6, 0xf0],
    };
    let of = |v: u8| solid([v; 3]);
    named(&[
        (
            "ButtonBackground",
            of(if is_selected { pressed } else { usual }),
        ),
        ("ButtonBackgroundPointerOver", of(hovered)),
        ("ButtonBackgroundPressed", of(pressed)),
        ("ButtonBackgroundDisabled", of(usual)),
    ])
}

/// Give a control other colors than its style has. They only count if it isn't shown yet.
pub fn recolor(element: &UIElement, colors: &Colors) -> Result<()> {
    let own = element.framework()?.Resources()?;
    let own = own.cast::<IMap<IInspectable, IInspectable>>()?;
    for (name, color) in colors {
        own.Insert(&text(name)?, &brush(*color)?.cast::<IInspectable>()?)?;
    }
    Ok(())
}

/// What is different in the style of something with these colors, as [`super::Native`] compares it
pub fn style(env: &Env) -> String {
    let [r, g, b] = env.accent;
    let light = if env.is_dark { "dark" } else { "light" };
    format!("{light} {r} {g} {b}")
}
