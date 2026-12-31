//! What people have chosen in the settings of Windows: whether apps are dark, and the accent color.

use byo_compositor::engine::Input;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::PCWSTR;

use crate::theme::wide;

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
    Input::Surroundings {
        is_dark: number(THEMES, "AppsUseLightTheme") == Some(0),
        accent: number(WINDOWS, "AccentColor").map(color),
    }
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
