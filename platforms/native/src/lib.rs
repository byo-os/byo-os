//! Synchronous C interface for embedding one Rust BYO app. See byo.h.
use byo::Command;
use byo_runtime::bridge::{Bridge, action};
use std::ffi::{CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};

pub struct App {
    bridge: Bridge,
    update: Box<dyn FnMut(Command) -> Vec<Command>>,
    batch: CString,
    failed: bool,
}

impl App {
    pub fn new(
        initial: Vec<Command>,
        update: impl FnMut(Command) -> Vec<Command> + 'static,
    ) -> Self {
        let mut bridge = Bridge::default();
        let batch = CString::new(bridge.apply(&initial)).expect("JSON escapes NUL");
        Self {
            bridge,
            update: Box::new(update),
            batch,
            failed: false,
        }
    }

    /// Factory for use from an extern C constructor. Transfer one allocation
    /// to the host, or return null if app initialization panics.
    pub fn create(make: impl FnOnce() -> Self) -> *mut Self {
        catch_unwind(AssertUnwindSafe(|| Box::into_raw(Box::new(make())))).unwrap_or_default()
    }

    fn respond(
        &mut self,
        request: impl FnOnce(&mut Bridge) -> Option<Vec<Command>>,
    ) -> *const c_char {
        if self.failed {
            return std::ptr::null();
        }
        catch_unwind(AssertUnwindSafe(|| {
            let Some(events) = request(&mut self.bridge) else {
                return c"".as_ptr();
            };
            if events.is_empty() {
                return c"".as_ptr();
            }
            let commands = events
                .into_iter()
                .flat_map(&mut self.update)
                .collect::<Vec<_>>();
            self.batch = CString::new(self.bridge.apply(&commands)).expect("JSON escapes NUL");
            self.batch.as_ptr()
        }))
        .unwrap_or_else(|_| {
            self.failed = true;
            std::ptr::null()
        })
    }
}

/// # Safety
/// Pass null or a live, idle app. Copy the result before mutation or release.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn byo_native_batch(app: *const App) -> *const c_char {
    unsafe { app.as_ref() }
        .filter(|a| !a.failed)
        .map_or(std::ptr::null(), |a| a.batch.as_ptr())
}

unsafe fn value(ptr: *const c_char, len: usize) -> Option<String> {
    if len == 0 {
        return Some(String::new());
    }
    if ptr.is_null() || len > isize::MAX as usize {
        return None;
    }
    // SAFETY: the host lends exactly len readable bytes for the call.
    let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len) };
    std::str::from_utf8(bytes).ok().map(str::to_owned)
}

/// # Safety
/// Pass null or an exclusive, live app. Input must remain readable for len
/// bytes and must not alias the app. Copy the reply before the next mutation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn byo_native_control(
    app: *mut App,
    handle: u32,
    code: u32,
    ptr: *const c_char,
    len: usize,
) -> *const c_char {
    let Some(app) = (unsafe { app.as_mut() }) else {
        return std::ptr::null();
    };
    app.respond(|bridge| {
        let action = action(code, || unsafe { value(ptr, len) })?;
        Some(vec![bridge.control(handle, action)?])
    })
}

/// # Safety
/// Same pointer and threading contract as [byo_native_control].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn byo_native_link(
    app: *mut App,
    ptr: *const c_char,
    len: usize,
) -> *const c_char {
    let Some(app) = (unsafe { app.as_mut() }) else {
        return std::ptr::null();
    };
    app.respond(|bridge| bridge.link_events(&unsafe { value(ptr, len) }?).ok())
}

#[unsafe(no_mangle)]
pub extern "C" fn byo_native_drag(width: f64, dx: f64, dy: f64) -> u32 {
    byo_runtime::navigation::back_drag(width, dx, dy) as u32
}

/// # Safety
/// Pass null or a pointer from App::create once, on its owning thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn byo_native_free(app: *mut App) {
    if !app.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(app) })));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;

    #[test]
    fn panic_invalidates_the_session() {
        let mut app = App::new(parse("+button run").unwrap(), |_| panic!("broken app"));
        // SAFETY: one live local session and an empty input for a button.
        unsafe {
            let ptr = &mut app as *mut App;
            assert!(byo_native_control(ptr, 1, 0, std::ptr::null(), 0).is_null());
            assert!(byo_native_batch(ptr).is_null());
            assert!(byo_native_control(ptr, 1, 0, std::ptr::null(), 0).is_null());
        }
    }

    #[test]
    fn input_is_length_delimited_utf8() {
        let mut app = App::new(parse("+text-field query").unwrap(), |event| {
            let Command::Event { props, .. } = event else {
                panic!()
            };
            assert_eq!(props, [byo::Prop::val("value", "水\0+1")]);
            vec![]
        });
        let value = "水\0+1".as_bytes();
        // SAFETY: value stays live through both calls. The first cuts a codepoint.
        unsafe {
            let ptr = &mut app as *mut App;
            let input = value.as_ptr().cast();
            let invalid = byo_native_control(ptr, 1, 2, input, 1);
            assert!(!invalid.is_null());
            assert_eq!(*invalid, 0);
            let result = byo_native_control(ptr, 1, 2, input, value.len());
            assert!(!result.is_null());
            assert_ne!(*result, 0);
        }
    }
}
