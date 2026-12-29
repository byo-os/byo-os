//! Backups with restic: making them, looking into them, and storing those of others. See `BACKUP.md`.

pub mod config;
pub mod disk;
pub mod door;
pub mod engine;
pub mod hosting;
pub mod jobs;
pub mod keep;
pub mod link;
pub mod look;
pub mod password;
pub mod plan;
pub mod restore;
pub mod service;
pub mod source;
pub mod store;
#[cfg(test)]
mod testing;
pub mod what;
pub mod work;
