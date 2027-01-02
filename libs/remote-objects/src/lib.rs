//! Shows a session of another computer with a compositor of this one. What goes over the connection are the objects themselves,
//! as the compositor there would get them, and not pictures of the whole screen. Only what programs draw by themselves, in a
//! `buffer`, is sent as pictures, with `byo-buffer-feeds`.
//!
//! - [`keeper`] is in front of the compositor of the session, wherever that is, and has another one take over from it.
//! - [`far`] is there as well, and makes what can go over the connection of what the compositor gets.
//! - [`near`] is where someone looks, and runs the compositor.
//!
//! See `REMOTE-OBJECTS.md`.

pub mod far;
pub mod files;
pub mod hands;
pub mod keeper;
pub mod near;
pub mod parts;
pub mod wire;

use byo::Prop;

/// What the compositor of a session has to know, so that it can show everything there. It has to be higher whenever it learns
/// something that others count on: types, props, classes, requests and events.
///
/// The side that shows a session has to have at least the version of the other one. Otherwise, it gets pictures.
pub const VERSION: u32 = 11;

/// Files and shared memory, which are something else on another computer
const PLACES: [&str; 2] = ["path", "shm"];

/// Props of something that has files which the compositor reads
fn files_of(kind: &str) -> &'static [&'static str] {
    match kind {
        "font" => &["path"],
        "skin" => &["image", "image-2x", "image-3x"],
        _ => &[],
    }
}

fn without_places(props: &mut Vec<Prop>) {
    props.retain(|p| !PLACES.contains(&p.key()));
}

#[cfg(test)]
mod tests;
