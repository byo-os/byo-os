//! Connections with one's other devices, and with those of friends and family. See `CONNECTED.md`.
//!
//! One thread knows and decides everything ([`service`]). What waits for others is in `net`, on threads of its own, and only
//! does what it is told.

pub mod clock;
pub mod filter;
pub mod folder;
pub mod here;
pub mod net;
pub mod reading;
pub mod service;
pub mod sleep;
pub mod store;
pub mod system;
pub mod tasks;
pub mod wake;
