//! Touchpads where we are a window of a Wayland compositor.
//!
//! winit knows nothing about them, so we ask for them ourselves, on the same connection, as
//! gestures only go to the program whose window the pointer is over. A thread has its own queue
//! there, and wakes up the main loop. With X11, there is no pinching with touchpads.

use std::ffi::c_void;

use bevy::math::Vec2;
use bevy::prelude::*;
use bevy::window::{PrimaryWindow, RawHandleWrapper};
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};
use raw_window_handle::RawDisplayHandle;
use wayland_backend::client::Backend;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_pointer::WlPointer;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gesture_pinch_v1::{
    self as pinch, ZwpPointerGesturePinchV1,
};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gestures_v1::ZwpPointerGesturesV1;

use super::{Feed, Gestures, Step};

pub fn watch_window(
    mut is_done: Local<bool>,
    gestures: Res<Gestures>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    windows: Query<&RawHandleWrapper, With<PrimaryWindow>>,
) {
    if *is_done {
        return;
    }
    let (Some(proxy), Ok(window)) = (proxy, windows.single()) else {
        return;
    };
    *is_done = true;
    let RawDisplayHandle::Wayland(display) = window.get_display_handle() else {
        return;
    };
    let display = display.display.as_ptr() as usize;
    let proxy = (**proxy).clone();
    let wake = move || drop(proxy.send_event(WinitUserEvent::WakeUp));
    let feed = gestures.feed.clone();
    let thread = std::thread::Builder::new().name("byo-gestures".into());
    let result = thread.spawn(move || {
        if let Err(e) = run(display as *mut c_void, feed, Box::new(wake)) {
            info!("no pinching with touchpads: {e}");
        }
    });
    if let Err(e) = result {
        warn!("can't listen to touchpads: {e}");
    }
}

struct State {
    feed: Feed,
    wake: Box<dyn Fn() + Send>,
    gestures: ZwpPointerGesturesV1,
    pointer: Option<(WlPointer, ZwpPointerGesturePinchV1)>,
    /// Since the start
    scale: f64,
}

fn run(
    display: *mut c_void,
    feed: Feed,
    wake: Box<dyn Fn() + Send>,
) -> Result<(), Box<dyn std::error::Error>> {
    // SAFETY: It is that of the event loop, which is there until the process ends.
    let backend = unsafe { Backend::from_foreign_display(display.cast()) };
    let connection = Connection::from_backend(backend);
    let (globals, mut queue) = registry_queue_init::<State>(&connection)?;
    let handle = queue.handle();
    let gestures = globals.bind(&handle, 1..=1, ())?;
    // Its capabilities come as an event.
    let _seat: WlSeat = globals.bind(&handle, 1..=5, ())?;
    let mut state = State {
        feed,
        wake,
        gestures,
        pointer: None,
        scale: 1.0,
    };
    loop {
        queue.blocking_dispatch(&mut state)?;
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        (): &(),
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(can),
        } = event
        else {
            return;
        };
        let has_pointer = can.contains(wl_seat::Capability::Pointer);
        if has_pointer && state.pointer.is_none() {
            let pointer = seat.get_pointer(handle, ());
            let pinch = state.gestures.get_pinch_gesture(&pointer, handle, ());
            state.pointer = Some((pointer, pinch));
        } else if !has_pointer && let Some((pointer, pinch)) = state.pointer.take() {
            pinch.destroy();
            if pointer.version() >= 3 {
                pointer.release();
            }
        }
    }
}

impl Dispatch<ZwpPointerGesturePinchV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwpPointerGesturePinchV1,
        event: pinch::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let step = match event {
            pinch::Event::Begin { .. } => {
                state.scale = 1.0;
                Step::Start(None)
            }
            pinch::Event::Update {
                dx,
                dy,
                scale,
                rotation,
                ..
            } => {
                let factor = scale.max(0.01) / state.scale;
                state.scale = scale.max(0.01);
                Step::Move(factor, rotation, Vec2::new(dx as f32, dy as f32))
            }
            pinch::Event::End { cancelled: 0, .. } => Step::End,
            pinch::Event::End { .. } => Step::Cancel,
            _ => return,
        };
        state.feed.push(step);
        (state.wake)();
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: ZwpPointerGesturesV1);
// winit has its own for everything else that the pointer does.
delegate_noop!(State: ignore WlPointer);
