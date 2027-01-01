//! One keyboard and pointer for several devices, a phone as a trackpad, and sound that plays somewhere else. See `REACH.md`.

mod arm;
mod codes;
mod cross;
mod guest;
mod hands;
pub mod messages;
pub mod outside;
mod pad;
pub mod peers;
mod receiver;
mod sender;
pub mod service;
mod side;
pub mod sound;
mod wire;
mod world;

#[cfg(test)]
mod service_tests;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod testing;
