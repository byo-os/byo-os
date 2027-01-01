//! What people have chosen in the settings of Windows: whether apps are dark, the accent color, and the colors and font of windows.

use std::collections::BTreeMap;

use byo_compositor::engine::Input;
use windows::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_INFOBK, COLOR_INFOTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::WindowsAndMessaging::SM_CXVSCROLL;
use windows::core::PCWSTR;

use crate::theme::{font_family, font_size, system, wide};

const THEMES: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const WINDOWS: &str = r"Software\Microsoft\Windows\DWM";

fn number(key: &str, name: &str) -> Option<u32> {
    let (key, name) = (wide(key), wide(name));
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: both names end with a zero, and there is room for `size` bytes in `value`.
    let done = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    done.is_ok().then_some(value)
}

/// Older versions have no such choice, and are light.
pub fn read() -> Input {
    let is_dark = number(THEMES, "AppsUseLightTheme") == Some(0);
    Input::Surroundings {
        is_dark,
        accent: number(WINDOWS, "AccentColor").map(color),
        palette: palette(is_dark),
    }
}

/// The colors of classic windows are always those for the light, or of a theme for more contrast.
fn palette(is_dark: bool) -> BTreeMap<String, String> {
    let colors = [
        ("surface", COLOR_BTNFACE),
        ("raised", COLOR_WINDOW),
        ("titlebar", COLOR_WINDOW),
        ("titlebar-inactive", COLOR_WINDOW),
        ("field", COLOR_WINDOW),
        ("on-field", COLOR_WINDOWTEXT),
        ("fg", COLOR_WINDOWTEXT),
        ("tooltip", COLOR_INFOBK),
        ("on-tooltip", COLOR_INFOTEXT),
    ];
    let colors = colors.into_iter().filter(|_| !is_dark);
    let mut all: BTreeMap<String, String> = colors
        .map(|(name, color)| {
            let [r, g, b] = system(color);
            (name.to_owned(), format!("#{r:02x}{g:02x}{b:02x}"))
        })
        .collect();
    all.extend(font_family().map(|font| ("font".to_owned(), font)));
    all.extend(font_size().map(|size| ("font-size".to_owned(), size.to_string())));
    // SAFETY: this only reads a number, for a screen with the usual size.
    let bar = unsafe { GetSystemMetricsForDpi(SM_CXVSCROLL, 96) };
    all.insert("scroll-bar-padding".to_owned(), bar.to_string());
    all
}

/// The red part is the lowest byte.
fn color(number: u32) -> String {
    let [r, g, b, _] = number.to_le_bytes();
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn red_is_the_lowest_byte() {
        assert_eq!(super::color(0xffd4_7800), "#0078d4");
    }
}
