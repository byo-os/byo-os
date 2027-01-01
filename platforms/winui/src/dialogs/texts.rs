//! Labels of buttons in the language of Windows

use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::LoadStringW;
use windows::core::{PWSTR, w};

use crate::ask::plain;

/// Where `user32.dll` has those of its message boxes
const OK: u32 = 800;
const CANCEL: u32 = 801;

fn text(number: u32, usual: &str) -> String {
    let mut units = [0u16; 64];
    // SAFETY: the library is always loaded, and the list is as long as it says.
    let count = unsafe {
        GetModuleHandleW(w!("user32.dll")).map_or(0, |library| {
            let to = PWSTR(units.as_mut_ptr());
            LoadStringW(Some(library.into()), number, to, units.len() as i32)
        })
    };
    let count = usize::try_from(count).unwrap_or(0).min(units.len());
    match plain(&String::from_utf16_lossy(&units[..count])) {
        text if text.is_empty() => usual.to_owned(),
        text => text,
    }
}

pub fn ok() -> String {
    text(OK, "OK")
}

pub fn cancel() -> String {
    text(CANCEL, "Cancel")
}
