//! What makes several devices of a person feel like one: a shared clipboard, notifications, players, going on with something
//! elsewhere, settings and printers. See `TOGETHER.md`.

pub mod classes;
pub mod clipboard;
pub mod continuing;
pub mod cx;
pub mod disk;
pub mod giving;
pub mod links;
pub mod lp;
pub mod notifications;
pub mod objects;
pub mod players;
pub mod presence;
pub mod printers;
pub mod registers;
pub mod service;
pub mod settings;
#[cfg(target_os = "linux")]
pub mod sleep;
pub mod stamps;
pub mod streams;
pub mod themes;
pub mod values;

#[cfg(test)]
mod tests;
