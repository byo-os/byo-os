use byo::Command;
use std::ffi::{CString, c_char, c_void};

unsafe extern "C" {
    fn byo_qt_run(context: *mut c_void, source: *const c_char, fullscreen: bool) -> i32;
}

pub fn run<F: FnMut(Command) -> Vec<Command> + 'static>(
    initial: Vec<Command>,
    update: F,
    fullscreen: bool,
) {
    run_source(initial, update, fullscreen, include_str!("Host.qml"));
}

fn run_source<F: FnMut(Command) -> Vec<Command> + 'static>(
    initial: Vec<Command>,
    update: F,
    fullscreen: bool,
    source: &str,
) {
    let mut host = byo_native::App::new(initial, update);
    let source = CString::new(source).unwrap();
    // SAFETY: Qt borrows this session only on the main thread, never frees
    // it, and destroys all callbacks before the synchronous loop returns.
    let status = unsafe {
        byo_qt_run(
            std::ptr::from_mut(&mut host).cast(),
            source.as_ptr(),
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
    run_source(app.start(), move |event| app.update(event), false, &qml);
    println!("Qt Quick interactions passed");
}
