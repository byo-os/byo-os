//! A stand-in for the clipboard of a system around us, if the compositor is built without windows.

use bevy::prelude::*;

/// Nobody makes one.
#[derive(Resource)]
pub struct Outside {
    pub feed: Feed,
}

#[derive(Clone)]
pub struct Feed;

impl Feed {
    pub fn tell(&self, _commands: &[byo::Command]) {}
}
