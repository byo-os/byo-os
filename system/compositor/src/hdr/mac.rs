//! What macOS knows about the display that a window is on.

use bevy::ecs::system::NonSendMarker;
use bevy::prelude::*;
use bevy::window::{RawHandleWrapper, RequestRedraw};
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use raw_window_handle::RawWindowHandle;

use super::{Ability, Lights, ShowsHdr};

/// `NSDisplayGamutP3`
const P3: isize = 2;

/// It takes a moment for the display to get as bright as it can. So many updates after the last change, it is.
const SETTLES: u8 = 90;

/// PostUpdate system, on the main thread, as AppKit wants it.
pub fn look(
    windows: Query<(Entity, &RawHandleWrapper, Has<ShowsHdr>)>,
    lights: Res<Lights>,
    mut settles: Local<u8>,
    mut had: Local<usize>,
    mut redraw: MessageWriter<RequestRedraw>,
    _main_thread: NonSendMarker,
) {
    let on = windows.iter().filter(|w| w.2).count();
    let mut has_changed = std::mem::replace(&mut *had, on) != on;
    for (window, handle, _) in &windows {
        if let Some(ability) = ability(handle) {
            has_changed |= lights.set(window, ability);
        }
    }
    if on > 0 && has_changed {
        *settles = SETTLES;
    }
    if *settles > 0 {
        *settles -= 1;
        redraw.write(RequestRedraw);
    }
}

fn view(handle: &RawHandleWrapper) -> Option<&AnyObject> {
    let RawWindowHandle::AppKit(handle) = handle.get_window_handle() else {
        return None;
    };
    // SAFETY: It is the `NSView` of a window that `handle` keeps.
    Some(unsafe { handle.ns_view.cast::<AnyObject>().as_ref() })
}

fn ability(handle: &RawHandleWrapper) -> Option<Ability> {
    // SAFETY: This is the main thread, and these methods have these types in every macOS since 10.15. Each of the objects
    // can be nil, which is `None`.
    unsafe {
        let window: Option<Retained<AnyObject>> = msg_send![view(handle)?, window];
        let screen: Option<Retained<AnyObject>> = msg_send![&*window?, screen];
        let screen = screen?;
        let potential: f64 = msg_send![
            &*screen,
            maximumPotentialExtendedDynamicRangeColorComponentValue
        ];
        let now: f64 = msg_send![&*screen, maximumExtendedDynamicRangeColorComponentValue];
        let has_p3: bool = msg_send![&*screen, canRepresentDisplayGamut: P3];
        Some(Ability {
            potential: potential as f32,
            now: Some(now as f32),
            gamut: has_p3.then_some("display-p3"),
        })
    }
}

/// Each surface that is made for a window puts a layer on top of the others, and leaves it there. Only the last one is
/// drawn into. Has to be called on the main thread.
pub fn drop_old_layers(handle: &RawHandleWrapper) -> Option<()> {
    let kind = AnyClass::get(c"CAMetalLayer")?;
    // SAFETY: As above. The array is a copy, so it stays as it is.
    unsafe {
        let layer: Option<Retained<AnyObject>> = msg_send![view(handle)?, layer];
        let below: Option<Retained<AnyObject>> = msg_send![&*layer?, sublayers];
        let below = below?;
        let count: usize = msg_send![&*below, count];
        let layers = (0..count).filter_map(|i| {
            let layer: Option<Retained<AnyObject>> = msg_send![&*below, objectAtIndex: i];
            layer
        });
        let mut ours: Vec<_> = layers
            .filter(|layer| {
                let is_one: bool = msg_send![&**layer, isKindOfClass: kind];
                is_one
            })
            .collect();
        ours.pop();
        for layer in ours {
            let _: () = msg_send![&*layer, removeFromSuperlayer];
        }
    }
    Some(())
}
