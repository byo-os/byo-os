//! Shows websites and other pages for everyone, as `web-view`, with the engine of Ladybird, or that of the platform on phones. See
//! `WEBVIEW.md`.
//!
//! `byo-browser` still talks to the engine itself, with what is public here.

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod address;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod asks;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod bridge;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod cards;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod contents;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod downloads;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod exchange;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod extension;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod fingers;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod frames;
#[cfg(any(target_os = "ios", target_os = "android", test))]
#[cfg_attr(not(any(target_os = "ios", target_os = "android")), allow(dead_code))]
mod hosted;
#[cfg(unix)]
mod html;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod hub;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod keys;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod ladybird;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod launch;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod over;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod place;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod platform;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod sight;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod style;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod theme;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod url;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod view;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod webviews;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod wire;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod words;

#[cfg(any(target_os = "ios", target_os = "android"))]
pub use hosted::run;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use ladybird::main;
