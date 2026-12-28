//! The keyboard layout that someone has chosen in macOS.
//!
//! winit has the text of each key, but not what is an accent: ⌥E is an ordinary `e` to it. It has a way for all that is
//! composed, but then macOS shows windows of its own input methods, and keeps keys that are ours.

use std::ffi::c_void;
use std::sync::Arc;

use bevy::ecs::system::NonSendMarker;
use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::prelude::*;

use super::dead_keys::{KeyboardLayout, Layout, Press, Typed};

type Object = *const c_void;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataGetBytePtr(data: Object) -> *const u8;
    fn CFDataGetLength(data: Object) -> isize;
    fn CFRelease(object: Object);
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISPropertyUnicodeKeyLayoutData: Object;
    fn TISCopyCurrentKeyboardLayoutInputSource() -> Object;
    fn TISGetInputSourceProperty(source: Object, key: Object) -> Object;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(
        layout: *const c_void,
        key: u16,
        action: u16,
        modifiers: u32,
        keyboard: u32,
        options: u32,
        waiting: *mut u32,
        space: usize,
        length: *mut usize,
        text: *mut u16,
    ) -> i32;
}

/// `kUCKeyActionDown`
const DOWN: u16 = 0;

const SHIFT: u32 = 0x02;
const CAPS: u32 = 0x04;
const OPTION: u32 = 0x08;

struct Mac {
    /// Its table. The numbers in it have to be aligned.
    data: Vec<u32>,
    /// The kind of keyboard: some have more keys.
    keyboard: u32,
}

/// Keep what the layout is up to date. macOS only says that on the main thread.
pub fn read_layout(
    mut keys: MessageReader<KeyboardInput>,
    mut layout: ResMut<KeyboardLayout>,
    _main_thread: NonSendMarker,
) {
    let presses = keys.read().filter(|k| k.state == ButtonState::Pressed);
    if presses.count() > 0 {
        layout.0 = current().map(|mac| Arc::new(mac) as Arc<dyn Layout>);
    }
}

fn current() -> Option<Mac> {
    // SAFETY: This is the main thread. The data belongs to the source, which is there until it is released. It is
    // copied before that.
    unsafe {
        let source = TISCopyCurrentKeyboardLayoutInputSource();
        if source.is_null() {
            return None;
        }
        let data = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData);
        let copy = (!data.is_null()).then(|| {
            let length = usize::try_from(CFDataGetLength(data)).unwrap_or(0);
            let mut copy = vec![0u32; length.div_ceil(4)];
            std::ptr::copy_nonoverlapping(CFDataGetBytePtr(data), copy.as_mut_ptr().cast(), length);
            copy
        });
        CFRelease(source);
        Some(Mac {
            data: copy.filter(|c| !c.is_empty())?,
            keyboard: LMGetKbdType().into(),
        })
    }
}

impl Mac {
    fn translate(&self, code: u16, press: &Press, mut waiting: u32) -> Option<Typed> {
        let held = [
            (press.shift, SHIFT),
            (press.caps, CAPS),
            (press.alt, OPTION),
        ];
        let modifiers: u32 = held.iter().filter(|(on, _)| *on).map(|(_, bit)| bit).sum();
        let (mut text, mut length) = ([0u16; 16], 0);
        // SAFETY: The table is one of macOS, and is as large as it was. All that is written to is ours.
        let status = unsafe {
            UCKeyTranslate(
                self.data.as_ptr().cast(),
                code,
                DOWN,
                modifiers,
                self.keyboard,
                0,
                &mut waiting,
                text.len(),
                &mut length,
                text.as_mut_ptr(),
            )
        };
        let text = text.get(..length).filter(|_| status == 0)?;
        Some(Typed {
            text: String::from_utf16_lossy(text),
            waiting,
        })
    }
}

impl Layout for Mac {
    fn press(&self, press: &Press, waiting: u32) -> Option<Typed> {
        let (code, other) = code(press.code)?;
        let Some(other) = other else {
            return self.translate(code, press, waiting);
        };
        // winit has one name for two keys. The right one has the text that it says, or else it is an accent.
        let both = [other, code];
        let fresh = |code: &u16| self.translate(*code, press, 0);
        let is_same = |code: &&u16| fresh(code).is_some_and(|t| t.text == press.key);
        let is_accent = |code: &&u16| fresh(code).is_some_and(|t| t.waiting != 0);
        let found = both.iter().find(is_same).or(both.iter().find(is_accent));
        self.translate(*found.unwrap_or(&code), press, waiting)
    }
}

/// The number of a key for text, and another one that has the same name
fn code(name: &str) -> Option<(u16, Option<u16>)> {
    if name == "Backquote" {
        return Some((0x32, Some(0x0a)));
    }
    let code = match name {
        "KeyA" => 0x00,
        "KeyS" => 0x01,
        "KeyD" => 0x02,
        "KeyF" => 0x03,
        "KeyH" => 0x04,
        "KeyG" => 0x05,
        "KeyZ" => 0x06,
        "KeyX" => 0x07,
        "KeyC" => 0x08,
        "KeyV" => 0x09,
        "KeyB" => 0x0b,
        "KeyQ" => 0x0c,
        "KeyW" => 0x0d,
        "KeyE" => 0x0e,
        "KeyR" => 0x0f,
        "KeyY" => 0x10,
        "KeyT" => 0x11,
        "Digit1" => 0x12,
        "Digit2" => 0x13,
        "Digit3" => 0x14,
        "Digit4" => 0x15,
        "Digit6" => 0x16,
        "Digit5" => 0x17,
        "Equal" => 0x18,
        "Digit9" => 0x19,
        "Digit7" => 0x1a,
        "Minus" => 0x1b,
        "Digit8" => 0x1c,
        "Digit0" => 0x1d,
        "BracketRight" => 0x1e,
        "KeyO" => 0x1f,
        "KeyU" => 0x20,
        "BracketLeft" => 0x21,
        "KeyI" => 0x22,
        "KeyP" => 0x23,
        "KeyL" => 0x25,
        "KeyJ" => 0x26,
        "Quote" => 0x27,
        "KeyK" => 0x28,
        "Semicolon" => 0x29,
        "Backslash" => 0x2a,
        "Comma" => 0x2b,
        "Slash" => 0x2c,
        "KeyN" => 0x2d,
        "KeyM" => 0x2e,
        "Period" => 0x2f,
        "Space" => 0x31,
        "IntlYen" => 0x5d,
        _ => return None,
    };
    Some((code, None))
}
