//! Messages between people and in shared groups, on all of their devices. See `MESSAGES.md`.
//!
//! [`core`] knows what is to be done, without a clock, a network or threads. Everything else brings it what has happened.

pub mod core;
pub mod desk;
pub mod door;
pub mod files;
pub mod id;
pub mod order;
pub mod people;
pub mod store;
pub mod wire;

#[cfg(test)]
mod tests;
