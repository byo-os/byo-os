//! Input devices through libinput, which knows how touchpads and mice should feel. It finds them with udev.

use std::ffi::{CStr, CString, OsStr, c_char, c_double, c_int, c_uint, c_void};
use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use bevy::log::info;
use bevy::math::Vec2;

use super::{Event, Lights, Source, button};
use crate::engine::Phase;
use crate::events::gesture::Pinched;
use crate::kms::library::Library;
use crate::kms::session::Session;

/// How it opens devices. `data` is the [`Session`].
#[repr(C)]
struct Interface {
    open: extern "C" fn(*const c_char, c_int, *mut c_void) -> c_int,
    close: extern "C" fn(c_int, *mut c_void),
}

static INTERFACE: Interface = Interface { open, close };

extern "C" fn open(path: *const c_char, _flags: c_int, data: *mut c_void) -> c_int {
    // SAFETY: libinput gives us its text, and the session that it has got.
    let (path, session) = unsafe { (CStr::from_ptr(path), &*data.cast::<Session>()) };
    match session.open(Path::new(OsStr::from_bytes(path.to_bytes()))) {
        Ok(fd) => fd.into_raw_fd(),
        Err(e) => -e.raw_os_error().unwrap_or(libc::EIO),
    }
}

extern "C" fn close(fd: c_int, data: *mut c_void) {
    // SAFETY: as above, and the file is one that `open` has returned.
    unsafe {
        let session = &*data.cast::<Session>();
        session.close(OwnedFd::from_raw_fd(fd));
    }
}

type Object = *mut c_void;
type Get<T> = unsafe extern "C" fn(Object) -> T;

/// The functions of libinput and libudev that are used here
#[derive(Clone, Copy)]
struct Functions {
    udev_new: unsafe extern "C" fn() -> Object,
    udev_unref: Get<Object>,
    create: unsafe extern "C" fn(*const Interface, *mut c_void, Object) -> Object,
    assign: unsafe extern "C" fn(Object, *const c_char) -> c_int,
    unref: Get<Object>,
    get_fd: Get<c_int>,
    dispatch: Get<c_int>,
    suspend: Get<()>,
    resume: Get<c_int>,
    get_event: Get<Object>,
    event_destroy: Get<()>,
    event_type: Get<c_uint>,
    event_device: Get<Object>,
    device_ref: Get<Object>,
    device_unref: Get<Object>,
    device_name: Get<*const c_char>,
    device_lights: unsafe extern "C" fn(Object, c_uint),
    device_has: unsafe extern "C" fn(Object, c_uint) -> c_int,
    tap_fingers: Get<c_int>,
    set_tap: unsafe extern "C" fn(Object, c_uint) -> c_uint,
    set_natural: unsafe extern "C" fn(Object, c_int) -> c_uint,
    keyboard: Get<Object>,
    key: Get<u32>,
    key_state: Get<c_uint>,
    pointer: Get<Object>,
    dx: Get<c_double>,
    dy: Get<c_double>,
    x: unsafe extern "C" fn(Object, u32) -> c_double,
    y: unsafe extern "C" fn(Object, u32) -> c_double,
    button: Get<u32>,
    button_state: Get<c_uint>,
    has_axis: unsafe extern "C" fn(Object, c_uint) -> c_int,
    axis: unsafe extern "C" fn(Object, c_uint) -> c_double,
    wheel: unsafe extern "C" fn(Object, c_uint) -> c_double,
    touch: Get<Object>,
    finger: Get<i32>,
    touch_x: unsafe extern "C" fn(Object, u32) -> c_double,
    touch_y: unsafe extern "C" fn(Object, u32) -> c_double,
    gesture: Get<Object>,
    gesture_scale: Get<c_double>,
    gesture_turn: Get<c_double>,
    gesture_dx: Get<c_double>,
    gesture_dy: Get<c_double>,
    gesture_cancelled: Get<c_int>,
}

impl Functions {
    fn load() -> Result<Self, String> {
        let udev = Library::open(c"libudev.so.1")?;
        let input = Library::open(c"libinput.so.10")?;
        // SAFETY: These are the types in their headers.
        unsafe {
            Ok(Self {
                udev_new: udev.find(c"udev_new")?,
                udev_unref: udev.find(c"udev_unref")?,
                create: input.find(c"libinput_udev_create_context")?,
                assign: input.find(c"libinput_udev_assign_seat")?,
                unref: input.find(c"libinput_unref")?,
                get_fd: input.find(c"libinput_get_fd")?,
                dispatch: input.find(c"libinput_dispatch")?,
                suspend: input.find(c"libinput_suspend")?,
                resume: input.find(c"libinput_resume")?,
                get_event: input.find(c"libinput_get_event")?,
                event_destroy: input.find(c"libinput_event_destroy")?,
                event_type: input.find(c"libinput_event_get_type")?,
                event_device: input.find(c"libinput_event_get_device")?,
                device_ref: input.find(c"libinput_device_ref")?,
                device_unref: input.find(c"libinput_device_unref")?,
                device_name: input.find(c"libinput_device_get_name")?,
                device_lights: input.find(c"libinput_device_led_update")?,
                device_has: input.find(c"libinput_device_has_capability")?,
                tap_fingers: input.find(c"libinput_device_config_tap_get_finger_count")?,
                set_tap: input.find(c"libinput_device_config_tap_set_enabled")?,
                set_natural: input
                    .find(c"libinput_device_config_scroll_set_natural_scroll_enabled")?,
                keyboard: input.find(c"libinput_event_get_keyboard_event")?,
                key: input.find(c"libinput_event_keyboard_get_key")?,
                key_state: input.find(c"libinput_event_keyboard_get_key_state")?,
                pointer: input.find(c"libinput_event_get_pointer_event")?,
                dx: input.find(c"libinput_event_pointer_get_dx")?,
                dy: input.find(c"libinput_event_pointer_get_dy")?,
                x: input.find(c"libinput_event_pointer_get_absolute_x_transformed")?,
                y: input.find(c"libinput_event_pointer_get_absolute_y_transformed")?,
                button: input.find(c"libinput_event_pointer_get_button")?,
                button_state: input.find(c"libinput_event_pointer_get_button_state")?,
                has_axis: input.find(c"libinput_event_pointer_has_axis")?,
                axis: input.find(c"libinput_event_pointer_get_scroll_value")?,
                wheel: input.find(c"libinput_event_pointer_get_scroll_value_v120")?,
                touch: input.find(c"libinput_event_get_touch_event")?,
                finger: input.find(c"libinput_event_touch_get_seat_slot")?,
                touch_x: input.find(c"libinput_event_touch_get_x_transformed")?,
                touch_y: input.find(c"libinput_event_touch_get_y_transformed")?,
                gesture: input.find(c"libinput_event_get_gesture_event")?,
                gesture_scale: input.find(c"libinput_event_gesture_get_scale")?,
                gesture_turn: input.find(c"libinput_event_gesture_get_angle_delta")?,
                gesture_dx: input.find(c"libinput_event_gesture_get_dx")?,
                gesture_dy: input.find(c"libinput_event_gesture_get_dy")?,
                gesture_cancelled: input.find(c"libinput_event_gesture_get_cancelled")?,
            })
        }
    }
}

const DEVICE_ADDED: c_uint = 1;
const DEVICE_REMOVED: c_uint = 2;
const KEY: c_uint = 300;
const MOTION: c_uint = 400;
const MOTION_ABSOLUTE: c_uint = 401;
const BUTTON: c_uint = 402;
const SCROLL_WHEEL: c_uint = 404;
const SCROLL_FINGER: c_uint = 405;
const SCROLL_CONTINUOUS: c_uint = 406;
const TOUCH_DOWN: c_uint = 500;
const TOUCH_UP: c_uint = 501;
const TOUCH_MOTION: c_uint = 502;
const TOUCH_CANCEL: c_uint = 503;
const PINCH_BEGIN: c_uint = 803;
const PINCH_UPDATE: c_uint = 804;
const PINCH_END: c_uint = 805;

const HAS_KEYBOARD: c_uint = 0;
const VERTICAL: c_uint = 0;
const HORIZONTAL: c_uint = 1;

/// A place on the screen is a part of this. It wants a number that is whole.
const WHOLE: u32 = 1 << 16;

pub struct LibInput {
    functions: Functions,
    udev: Object,
    context: Object,
    /// For [`open`] and [`close`]
    _session: Box<Session>,
    keyboards: Vec<Object>,
    lights: Lights,
    is_scrolling: bool,
    pinched: f64,
}

impl LibInput {
    pub fn new(session: Session) -> Result<Self, String> {
        // Without its data, it would take no device at all.
        if !Path::new("/run/udev/data").exists() {
            return Err("udev isn't running".to_owned());
        }
        let functions = Functions::load()?;
        let seat = CString::new(session.seat()).unwrap_or_default();
        let session = Box::new(session);
        let data = std::ptr::from_ref(&*session).cast_mut().cast();
        // SAFETY: All that it gets is there until the end.
        unsafe {
            let udev = (functions.udev_new)();
            if udev.is_null() {
                return Err("no udev".to_owned());
            }
            let context = (functions.create)(&raw const INTERFACE, data, udev);
            if context.is_null() {
                (functions.udev_unref)(udev);
                return Err("it can't start".to_owned());
            }
            let new = Self {
                functions,
                udev,
                context,
                _session: session,
                keyboards: Vec::new(),
                lights: Lights::default(),
                is_scrolling: false,
                pinched: 1.0,
            };
            if (new.functions.assign)(context, seat.as_ptr()) != 0 {
                return Err(format!("no seat {seat:?}"));
            }
            Ok(new)
        }
    }

    /// Set up what is new as people expect it.
    unsafe fn added(&mut self, device: Object) {
        let f = self.functions;
        // SAFETY: The device belongs to an event that is there.
        unsafe {
            let name = (f.device_name)(device);
            if !name.is_null() {
                info!("input: {}", CStr::from_ptr(name).to_string_lossy());
            }
            // Only touchpads have that.
            if (f.tap_fingers)(device) > 0 {
                (f.set_tap)(device, 1);
                // What one sees follows the fingers.
                (f.set_natural)(device, 1);
            }
            if (f.device_has)(device, HAS_KEYBOARD) != 0 {
                let device = (f.device_ref)(device);
                (f.device_lights)(device, bits(self.lights));
                self.keyboards.push(device);
            }
        }
    }

    unsafe fn removed(&mut self, device: Object) {
        if let Some(at) = self.keyboards.iter().position(|k| *k == device) {
            self.keyboards.swap_remove(at);
            // SAFETY: It was ours since `added`.
            unsafe { (self.functions.device_unref)(device) };
        }
    }

    /// SAFETY: `event` is one that it has given us.
    unsafe fn convert(&mut self, event: Object, out: &mut Vec<Event>) {
        let f = self.functions;
        // SAFETY: Each of these is only used for the kind of event that it is for.
        unsafe {
            match (f.event_type)(event) {
                DEVICE_ADDED => self.added((f.event_device)(event)),
                DEVICE_REMOVED => self.removed((f.event_device)(event)),
                KEY => {
                    let event = (f.keyboard)(event);
                    let is_down = (f.key_state)(event) == 1;
                    if let Ok(number) = u16::try_from((f.key)(event)) {
                        out.push(Event::Key { number, is_down });
                    }
                }
                MOTION => {
                    let event = (f.pointer)(event);
                    let by = Vec2::new((f.dx)(event) as f32, (f.dy)(event) as f32);
                    out.push(Event::Move(by));
                }
                MOTION_ABSOLUTE => {
                    let event = (f.pointer)(event);
                    let at = Vec2::new((f.x)(event, WHOLE) as f32, (f.y)(event, WHOLE) as f32);
                    out.push(Event::Place(at / WHOLE as f32));
                }
                BUTTON => {
                    let event = (f.pointer)(event);
                    let is_down = (f.button_state)(event) == 1;
                    let name = u16::try_from((f.button)(event)).ok().and_then(button);
                    out.extend(name.map(|name| Event::Button { name, is_down }));
                }
                SCROLL_WHEEL => {
                    let event = (f.pointer)(event);
                    let of = |axis| match (f.has_axis)(event, axis) {
                        0 => 0.0,
                        _ => (f.wheel)(event, axis) as f32 / 120.0,
                    };
                    out.push(Event::Wheel(Vec2::new(of(HORIZONTAL), of(VERTICAL))));
                }
                kind @ (SCROLL_FINGER | SCROLL_CONTINUOUS) => {
                    let event = (f.pointer)(event);
                    let of = |axis| match (f.has_axis)(event, axis) {
                        0 => 0.0,
                        _ => (f.axis)(event, axis) as f32,
                    };
                    let by = Vec2::new(of(HORIZONTAL), of(VERTICAL));
                    let is_end = by == Vec2::ZERO && kind == SCROLL_FINGER;
                    let phase = match (self.is_scrolling, is_end) {
                        (false, true) => return,
                        (true, true) => Phase::End,
                        (false, false) if kind == SCROLL_FINGER => Phase::Start,
                        _ => Phase::Move,
                    };
                    self.is_scrolling = matches!(phase, Phase::Start)
                        || self.is_scrolling && !matches!(phase, Phase::End);
                    out.push(Event::Scroll { by, phase });
                }
                kind @ (TOUCH_DOWN | TOUCH_MOTION) => {
                    let event = (f.touch)(event);
                    let at = Vec2::new(
                        (f.touch_x)(event, WHOLE) as f32,
                        (f.touch_y)(event, WHOLE) as f32,
                    );
                    out.push(Event::Touch {
                        finger: (f.finger)(event).max(0) as u64,
                        phase: if kind == TOUCH_DOWN {
                            Phase::Start
                        } else {
                            Phase::Move
                        },
                        at: Some(at / WHOLE as f32),
                    });
                }
                kind @ (TOUCH_UP | TOUCH_CANCEL) => {
                    let event = (f.touch)(event);
                    out.push(Event::Touch {
                        finger: (f.finger)(event).max(0) as u64,
                        phase: if kind == TOUCH_UP {
                            Phase::End
                        } else {
                            Phase::Cancel
                        },
                        at: None,
                    });
                }
                PINCH_BEGIN => {
                    self.pinched = 1.0;
                    out.push(Event::Pinch(Pinched::Start));
                }
                PINCH_UPDATE => {
                    let event = (f.gesture)(event);
                    let now = (f.gesture_scale)(event).max(0.01);
                    let before = std::mem::replace(&mut self.pinched, now);
                    out.push(Event::Pinch(Pinched::Move {
                        scale: now / before,
                        turned: (f.gesture_turn)(event),
                        by: Vec2::new((f.gesture_dx)(event) as f32, (f.gesture_dy)(event) as f32),
                    }));
                }
                PINCH_END => {
                    let is_cancelled = (f.gesture_cancelled)((f.gesture)(event)) != 0;
                    out.push(Event::Pinch(Pinched::End { is_cancelled }));
                }
                _ => {}
            }
        }
    }
}

fn bits(lights: Lights) -> c_uint {
    c_uint::from(lights.num) | c_uint::from(lights.caps) << 1
}

impl Source for LibInput {
    fn fds(&self) -> Vec<RawFd> {
        // SAFETY: The context is there until the end.
        vec![unsafe { (self.functions.get_fd)(self.context) }]
    }

    fn read(&mut self) -> Vec<Event> {
        let mut found = Vec::new();
        // SAFETY: Each event is given back after it was read.
        unsafe {
            (self.functions.dispatch)(self.context);
            loop {
                let event = (self.functions.get_event)(self.context);
                if event.is_null() {
                    return found;
                }
                self.convert(event, &mut found);
                (self.functions.event_destroy)(event);
            }
        }
    }

    fn show_lights(&mut self, lights: Lights) {
        self.lights = lights;
        for keyboard in &self.keyboards {
            // SAFETY: They are ours until they are removed.
            unsafe { (self.functions.device_lights)(*keyboard, bits(lights)) };
        }
    }

    fn leave(&mut self) {
        // SAFETY: The context is there.
        unsafe { (self.functions.suspend)(self.context) };
    }

    fn enter(&mut self) {
        // SAFETY: as above
        unsafe { (self.functions.resume)(self.context) };
    }
}

impl Drop for LibInput {
    fn drop(&mut self) {
        // SAFETY: Nobody has them any more.
        unsafe {
            for keyboard in self.keyboards.drain(..) {
                (self.functions.device_unref)(keyboard);
            }
            (self.functions.unref)(self.context);
            (self.functions.udev_unref)(self.udev);
        }
    }
}
