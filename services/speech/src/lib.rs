//! Reads text aloud, for everyone who has some, see `SPEECH.md`, and what dictation has in common with that.

// Others need these, too.
pub use byo_kit::{detect, language};

mod engine;
mod phone;
mod player;
mod program;
mod service;
pub mod setup;
mod text;
pub mod wav;

pub use program::run;
