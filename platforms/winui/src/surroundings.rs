//! What people have chosen in the settings of Windows, as controls of WinUI show it

use std::collections::BTreeMap;
use std::path::Path;

use byo_compositor::engine::Input;
use byo_winui_bindings::*;
use windows_core::{Interface, Result};

use crate::look::WINDOW;
use crate::xaml::OrSay;

/// The blue that Windows comes with
const USUAL: [u8; 3] = [0x00, 0x5f, 0xb8];

/// What the texts of controls are in, for letters of their size. XAML knows it as “Segoe UI Variable”, but that isn't a name that others can
/// find it by. Windows 10 doesn't have it.
pub fn font() -> String {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let file = Path::new(&windows).join("Fonts").join("SegUIVar.ttf");
    match file.exists() {
        true => "Segoe UI Variable Text".to_owned(),
        false => "Segoe UI".to_owned(),
    }
}

/// Controls don't use the accent color itself, but one that text can be read on.
fn accent_of(colors: &IUISettings3, is_dark: bool) -> Result<[u8; 3]> {
    let kind = match is_dark {
        true => UIColorType::AccentLight2,
        false => UIColorType::AccentDark1,
    };
    let Color { r, g, b, .. } = colors.GetColorValue(kind)?;
    Ok([r, g, b])
}

/// The one that controls have
pub fn accent(settings: &UISettings, is_dark: bool) -> [u8; 3] {
    let colors = settings.cast::<IUISettings3>();
    let accent = colors.and_then(|colors| accent_of(&colors, is_dark));
    accent.or_say("read the accent color").unwrap_or(USUAL)
}

fn read(settings: &UISettings) -> Result<Input> {
    let colors: IUISettings3 = settings.cast()?;
    let Color { r, g, b, .. } = colors.GetColorValue(UIColorType::Background)?;
    let is_dark = u32::from(r) + u32::from(g) + u32::from(b) < 3 * 128;
    let accent = accent_of(&colors, is_dark)?;
    let on_accent = if is_dark { [0; 3] } else { [0xff; 3] };
    let color = |[r, g, b]: [u8; 3]| format!("#{r:02x}{g:02x}{b:02x}");
    let palette = [
        ("surface", color(WINDOW[usize::from(is_dark)])),
        ("on-accent", color(on_accent)),
        ("font", font()),
    ];
    let palette: BTreeMap<String, String> = palette
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect();
    Ok(Input::Surroundings {
        is_dark,
        accent: Some(color(accent)),
        palette,
    })
}

/// How it is now
pub fn now(settings: &UISettings) -> Input {
    read(settings).unwrap_or_else(|e| {
        eprintln!("can’t read the colors of Windows: {e}");
        match byo_host_win32::surroundings::read() {
            Input::Surroundings {
                is_dark, accent, ..
            } => Input::Surroundings {
                is_dark,
                accent,
                palette: BTreeMap::new(),
            },
            other => other,
        }
    })
}
