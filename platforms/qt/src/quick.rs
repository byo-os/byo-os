use byo::Command;
use byo_runtime::bridge::Bridge;
use std::{
    ffi::{CString, c_char, c_void},
    panic::{AssertUnwindSafe, catch_unwind},
};

type Dispatch = unsafe extern "C" fn(*mut c_void, u32, u32, *const u8, usize) -> *const c_char;
unsafe extern "C" {
    fn byo_qt_run(
        context: *mut c_void,
        dispatch: Dispatch,
        drag: extern "C" fn(f64, f64, f64) -> u32,
        source: *const c_char,
        first: *const c_char,
        fullscreen: bool,
    ) -> i32;
}

struct Host<F> {
    bridge: Bridge,
    update: F,
    reply: CString,
}

unsafe extern "C" fn dispatch<F: FnMut(Command) -> Vec<Command>>(
    context: *mut c_void,
    handle: u32,
    code: u32,
    bytes: *const u8,
    len: usize,
) -> *const c_char {
    // SAFETY: the C++ adapter calls synchronously on the GUI thread. Its
    // QByteArray remains live throughout the call. The callback never enters Qt.
    let host = unsafe { &mut *context.cast::<Host<F>>() };
    let bytes = unsafe { std::slice::from_raw_parts(bytes, len) };
    catch_unwind(AssertUnwindSafe(|| {
        let Some(action) =
            byo_runtime::bridge::action(code, || Some(String::from_utf8_lossy(bytes).into_owned()))
        else {
            return c"".as_ptr();
        };
        let Some(event) = host.bridge.control(handle, action) else {
            return c"".as_ptr();
        };
        let commands = (host.update)(event);
        host.reply = CString::new(host.bridge.apply(&commands)).expect("JSON escapes NUL");
        host.reply.as_ptr()
    }))
    .unwrap_or(std::ptr::null())
}

extern "C" fn drag(width: f64, dx: f64, dy: f64) -> u32 {
    byo_runtime::navigation::back_drag(width, dx, dy) as u32
}

pub fn run<F: FnMut(Command) -> Vec<Command>>(initial: Vec<Command>, update: F, fullscreen: bool) {
    run_source(initial, update, fullscreen, include_str!("Host.qml"));
}

fn run_source<F: FnMut(Command) -> Vec<Command>>(
    initial: Vec<Command>,
    update: F,
    fullscreen: bool,
    source: &str,
) {
    let mut host = Host {
        bridge: Bridge::default(),
        update,
        reply: CString::default(),
    };
    let first = CString::new(host.bridge.apply(&initial)).expect("JSON escapes NUL");
    let source = CString::new(source).unwrap();
    // SAFETY: all arguments outlive the synchronous Qt loop. Its engine and
    // callback object are destroyed before it returns.
    let status = unsafe {
        byo_qt_run(
            (&mut host as *mut Host<F>).cast(),
            dispatch::<F>,
            drag,
            source.as_ptr(),
            first.as_ptr(),
            fullscreen,
        )
    };
    assert_eq!(status, 0, "Qt host failed");
}

#[cfg(test)]
pub(super) fn check() {
    let mut app = byo_calculator::portable::App::default();
    // Instrument the bundled document only in this test. Run after layout,
    // using the same signal handlers and callback boundary as user input.
    let qml = include_str!("Host.qml").replace(
        "apply(JSON.parse(initialBatch))",
        concat!("apply(JSON.parse(initialBatch))\n", include_str!("test.js")),
    );
    run_source(app.start(), |event| app.update(event), false, &qml);
    println!("Qt Quick interactions passed");
}
