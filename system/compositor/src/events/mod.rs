//! Input event system: subscription config, propagation engine, and Bevy integration.

pub mod config;
pub mod dead_keys;
pub mod drag;
pub mod engine;
pub mod gesture;
#[cfg(target_os = "macos")]
pub mod layout_mac;
pub mod lock;
pub mod observers;
pub mod seat;
pub mod shortcut;
pub mod touch;
pub mod toward;
