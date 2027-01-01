//! Runs small language models on this computer, for whatever needs them while someone types. See `INFERENCE.md`.

pub mod model;
pub mod predict;
pub mod service;

#[cfg(test)]
mod tests;
