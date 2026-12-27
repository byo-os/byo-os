//! Touchpads of a Mac.
//!
//! winit gets these events, too, but Bevy doesn't say when they start and end. Without that,
//! nobody could tell a pause from fingers that are gone. So we look at them on their way to it.

use block2::RcBlock;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};

use super::{Feed, Step, TOUCHPAD_STEPS};
use crate::scroll::TouchpadStep;
use bevy::math::Vec2;

/// `NSEventType`, whose masks have the bit of that number
const ROTATE: usize = 18;
const SCROLL: usize = 22;
const MAGNIFY: usize = 30;
const SMART_MAGNIFY: usize = 32;
const MASK: u64 = 1 << SCROLL | 1 << ROTATE | 1 << MAGNIFY | 1 << SMART_MAGNIFY;

/// `NSEventPhase`
const BEGAN: usize = 1;
const CHANGED: usize = 4;
const ENDED: usize = 8;
const CANCELLED: usize = 16;
const MAY_BEGIN: usize = 32;

/// Has to be called on the main thread, after there is an application.
pub fn watch(feed: Feed) {
    // Two fingers can do both at once, each of which starts and ends by itself.
    let under_way = std::cell::Cell::new(0u8);
    let block = RcBlock::new(move |event: *mut AnyObject| -> *mut AnyObject {
        // SAFETY: AppKit calls this with an event of one of the types in the mask, on the main
        // thread.
        unsafe { read(event, &feed, &under_way) };
        event
    });
    // SAFETY: The types are those in its documentation, and AppKit copies the block. It is
    // there for as long as we are.
    let _: *mut AnyObject = unsafe {
        msg_send![class!(NSEvent), addLocalMonitorForEventsMatchingMask: MASK, handler: &*block]
    };
}

unsafe fn read(event: *mut AnyObject, feed: &Feed, under_way: &std::cell::Cell<u8>) {
    if event.is_null() {
        return;
    }
    // SAFETY: These are there for all events, and what depends on the type is only asked for
    // where it is allowed.
    let (kind, phase): (usize, usize) =
        unsafe { (msg_send![event, type], msg_send![event, phase]) };
    if kind == SCROLL {
        // SAFETY: Events of this type have it.
        let momentum: usize = unsafe { msg_send![event, momentumPhase] };
        let is_down = phase & (MAY_BEGIN | BEGAN | CHANGED) != 0;
        let is_up = phase & (ENDED | CANCELLED) != 0;
        let has_ended = momentum & (ENDED | CANCELLED) != 0;
        let steps = [
            // Wheels have neither.
            (momentum != 0).then_some(TouchpadStep::Momentum(!has_ended)),
            is_down.then_some(TouchpadStep::Down),
            is_up.then_some(TouchpadStep::Up),
        ];
        if let Ok(mut all) = TOUCHPAD_STEPS.lock() {
            all.extend(steps.into_iter().flatten());
        }
        return;
    }
    if kind == SMART_MAGNIFY {
        return feed.push(Step::DoubleTap);
    }
    let bit = if kind == MAGNIFY { 1 } else { 2 };
    let before = under_way.get();
    if phase & (BEGAN | CHANGED) != 0 && before & bit == 0 {
        under_way.set(before | bit);
        if before == 0 {
            feed.push(Step::Start(None));
        }
    }
    let step = match kind {
        MAGNIFY => {
            // SAFETY: See above.
            let more: f64 = unsafe { msg_send![event, magnification] };
            Step::Move((1.0 + more).max(0.1), 0.0, Vec2::ZERO)
        }
        _ => {
            // SAFETY: See above.
            let turn: f32 = unsafe { msg_send![event, rotation] };
            // Theirs is to the left.
            Step::Move(1.0, -f64::from(turn), Vec2::ZERO)
        }
    };
    if step != Step::Move(1.0, 0.0, Vec2::ZERO) {
        feed.push(step);
    }
    if phase & (ENDED | CANCELLED) != 0 && under_way.get() & bit != 0 {
        under_way.set(under_way.get() & !bit);
        if under_way.get() == 0 {
            feed.push(match phase & CANCELLED {
                0 => Step::End,
                _ => Step::Cancel,
            });
        }
    }
}
