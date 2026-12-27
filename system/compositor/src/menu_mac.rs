//! Keys that belong to what is in our window, not to the menu that macOS shows for it.
//!
//! winit makes a menu with ⌘Q, ⌘H and ⌥⌘H, and macOS gives keys to menus first. So ⌘Q would end the
//! whole desktop instead of the app in front. There is no way to tell Bevy not to have that menu, and
//! it is good to have: it stays as it is, but without its keys.

use bevy::ecs::system::NonSendMarker;
use bevy::prelude::*;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{class, msg_send};

/// Runs until the menu is there, on the main thread, as AppKit wants it.
pub fn free_keys(mut is_done: Local<bool>, _main_thread: NonSendMarker) {
    if !*is_done {
        *is_done = take_keys().is_some();
    }
}

fn take_keys() -> Option<()> {
    AnyClass::get(c"NSApplication")?;
    // SAFETY: This is the main thread, and these methods have these types in every macOS. Each of the
    // objects can be nil, which is `None`.
    unsafe {
        let app: Option<Retained<AnyObject>> = msg_send![class!(NSApplication), sharedApplication];
        let menu: Option<Retained<AnyObject>> = msg_send![&*app?, mainMenu];
        let menu = menu?;
        let none: Option<Retained<AnyObject>> = msg_send![class!(NSString), string];
        let none = none?;
        for item in items(&menu) {
            let below: Option<Retained<AnyObject>> = msg_send![&*item, submenu];
            for item in below.iter().flat_map(|menu| items(menu)) {
                let _: () = msg_send![&*item, setKeyEquivalent: &*none];
            }
        }
    }
    Some(())
}

/// # Safety
/// `menu` has to be an `NSMenu`, on the main thread.
unsafe fn items(menu: &AnyObject) -> Vec<Retained<AnyObject>> {
    // SAFETY: See above. All indices are below the count.
    unsafe {
        let count: isize = msg_send![menu, numberOfItems];
        (0..count)
            .filter_map(|i| msg_send![menu, itemAtIndex: i])
            .collect()
    }
}
