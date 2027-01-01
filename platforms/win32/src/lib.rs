//! What draws and asks with Win32, Direct2D and DirectWrite. It is the host `byo-host-win32`, and that for WinUI uses parts of it. See `README.md`.

#[cfg(windows)]
pub mod access;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
pub mod blur;
#[cfg(windows)]
pub mod dialogs;
#[cfg(windows)]
pub mod draw;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
pub mod geometry;
#[cfg(windows)]
pub mod gpu;
#[cfg(windows)]
pub mod hint;
#[cfg(windows)]
pub mod host;
#[cfg(windows)]
pub mod ime;
#[cfg(windows)]
pub mod input;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
pub mod keys;
#[cfg(windows)]
pub mod menus;
#[cfg(windows)]
pub mod messages;
#[cfg(windows)]
pub mod scene;
#[cfg(windows)]
pub mod shot;
#[cfg(windows)]
pub mod surroundings;
#[cfg(windows)]
pub mod text;
#[cfg(windows)]
pub mod theme;
#[cfg(windows)]
pub mod widgets;
#[cfg(windows)]
pub mod window;
