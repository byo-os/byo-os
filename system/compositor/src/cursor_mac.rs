//! Pointers that are sharp on Retina displays.
//!
//! winit makes an `NSCursor` of a picture with one point for each pixel, so that one for such a
//! display is twice as large as it should be, and there is no way to tell it otherwise. But it
//! only has one place where that happens, `-[NSCursor initWithImage:hotSpot:]`. We put
//! ourselves in front of that, and say how large the picture is.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{msg_send, sel};
use objc2_core_foundation::{CGPoint, CGSize};

type Init =
    unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, CGPoint) -> *mut AnyObject;

/// Pixels per point of the pictures that come next, as the bits of an `f32`
static DENSITY: AtomicU32 = AtomicU32::new(0);

/// What the method was before, or `None` if there is no such method.
static ORIGINAL: OnceLock<Option<Init>> = OnceLock::new();

/// Pictures for pointers have this many pixels per point from now on. Returns whether that works.
pub fn set_density(density: f32) -> bool {
    DENSITY.store(density.to_bits(), Ordering::Relaxed);
    let original = ORIGINAL.get_or_init(|| {
        let method = AnyClass::get(c"NSCursor")?.instance_method(sel!(initWithImage:hotSpot:))?;
        // SAFETY: AppKit has had this method with these types since the first Mac OS X.
        Some(unsafe { std::mem::transmute::<Imp, Init>(method.implementation()) })
    });
    static IS_IN_FRONT: OnceLock<bool> = OnceLock::new();
    *IS_IN_FRONT.get_or_init(|| {
        let method = AnyClass::get(c"NSCursor")
            .and_then(|class| class.instance_method(sel!(initWithImage:hotSpot:)));
        let (Some(_), Some(method)) = (original, method) else {
            return false;
        };
        // SAFETY: It has the same types, and does the same but for the sizes. The original is
        // known by now.
        unsafe { method.set_implementation(std::mem::transmute::<Init, Imp>(init)) };
        true
    })
}

unsafe extern "C-unwind" fn init(
    this: *mut AnyObject,
    selector: Sel,
    image: *mut AnyObject,
    hotspot: CGPoint,
) -> *mut AnyObject {
    let density = f64::from(f32::from_bits(DENSITY.load(Ordering::Relaxed)));
    let mut hotspot = hotspot;
    // SAFETY: Whoever calls this has an `NSImage`, or nil, which answers with zeros.
    unsafe {
        if density > 1.0 && is_plain(image) {
            let size: CGSize = msg_send![image, size];
            let size = CGSize {
                width: size.width / density,
                height: size.height / density,
            };
            let all: *mut AnyObject = msg_send![image, representations];
            let pixels: *mut AnyObject = msg_send![all, firstObject];
            let _: () = msg_send![pixels, setSize: size];
            let _: () = msg_send![image, setSize: size];
            hotspot.x /= density;
            hotspot.y /= density;
        }
        let original = ORIGINAL.get().copied().flatten();
        original.expect("it was there before us")(this, selector, image, hotspot)
    }
}

/// Whether it is as winit makes them: only pixels, with one point for each. Those of AppKit
/// know how large they are.
unsafe fn is_plain(image: *mut AnyObject) -> bool {
    if image.is_null() {
        return false;
    }
    // SAFETY: It is an `NSImage`, which has `NSImageRep`s.
    unsafe {
        let all: *mut AnyObject = msg_send![image, representations];
        let count: usize = msg_send![all, count];
        if count != 1 {
            return false;
        }
        let pixels: *mut AnyObject = msg_send![all, firstObject];
        let width: isize = msg_send![pixels, pixelsWide];
        let size: CGSize = msg_send![image, size];
        width as f64 == size.width
    }
}
