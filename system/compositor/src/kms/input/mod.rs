//! Keyboards, mice, touchpads and touchscreens: with [`libinput`] if it is there, or else as the kernel tells it
//! ([`evdev`]), which is enough for old computers and small systems.

mod evdev;
mod hands;
pub mod keys;
mod layout;
mod libinput;

use std::os::fd::RawFd;

use bevy::log::info;
use bevy::math::Vec2;

pub use hands::{Hands, focus};
pub use layout::Lights;

use super::hotplug::Device;
use super::session::Session;
use crate::engine::Phase;
use crate::events::gesture::Pinched;

/// What someone does, before anyone knows where that is, or what a key means
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The number that the kernel has for it
    Key { number: u16, is_down: bool },
    /// The mouse was moved, in logical pixels
    Move(Vec2),
    /// Something that knows where it is, such as a tablet or a virtual machine: from 0 to 1 on the screen
    Place(Vec2),
    /// `left`, `right` and so on
    Button { name: &'static str, is_down: bool },
    /// Steps of a wheel, to the right and down
    Wheel(Vec2),
    /// Two fingers on a touchpad, in logical pixels, to the right and down
    Scroll { by: Vec2, phase: Phase },
    /// A finger on a screen, from 0 to 1. Without a place, it is where it was.
    Touch {
        finger: u64,
        phase: Phase,
        at: Option<Vec2>,
    },
    /// Two fingers on a touchpad that go apart
    Pinch(Pinched),
}

/// Where that comes from
pub trait Source {
    /// Those that can be read if there is something new
    fn fds(&self) -> Vec<RawFd>;
    fn read(&mut self) -> Vec<Event>;
    /// Others may not hear it from the kernel by themselves.
    fn plugged(&mut self, _device: &Device) {}
    fn show_lights(&mut self, lights: Lights);
    /// Nobody may use the devices now.
    fn leave(&mut self);
    fn enter(&mut self);
}

/// What a button is called, from its number in the kernel
fn button(number: u16) -> Option<&'static str> {
    Some(match number {
        0x110 => "left",
        0x111 => "right",
        0x112 => "middle",
        0x113 | 0x116 => "back",
        0x114 | 0x115 => "forward",
        _ => return None,
    })
}

pub fn open(session: &Session) -> Box<dyn Source> {
    let wanted = std::env::var("BYO_INPUT").unwrap_or_default();
    if wanted != "evdev" {
        match libinput::LibInput::new(session.clone()) {
            Ok(source) => return Box::new(source),
            Err(e) => info!("no libinput ({e}), so I read the devices myself"),
        }
    }
    Box::new(evdev::Evdev::new(session.clone()))
}
