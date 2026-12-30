//! The browser supplies the bytes of a single synchronous input event.
use super::App;
use byo_runtime::Action;
use byo_web::Web;
use std::cell::RefCell;

thread_local! {
    static APP: RefCell<(App, Web)> = RefCell::default();
}

#[allow(dead_code)]
pub fn initialize(make: impl FnOnce(&str) -> App) {
    let input = byo_web::take_input().unwrap_or_default();
    APP.with_borrow_mut(|(app, _)| *app = make(&input));
}

pub fn start() {
    dispatch(None);
}

fn dispatch(action: Option<(u32, Action)>) {
    let batch = APP.with_borrow_mut(|(app, web)| {
        let commands = match action {
            None => app.start(),
            Some((key, action)) => app.update(web.control(key, action)?),
        };
        Some(web.apply(&commands))
    });
    if let Some(batch) = batch {
        #[cfg(target_arch = "wasm32")]
        byo_web::render(&batch);
        #[cfg(not(target_arch = "wasm32"))]
        println!("{batch}");
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn control(key: u32, code: u32) {
    let Some(action) = byo_runtime::bridge::action(code, byo_web::take_input) else {
        return;
    };
    dispatch(Some((key, action)));
}

/// Pure gesture decision shared with the native host.
#[unsafe(no_mangle)]
pub extern "C" fn back_drag(width: f64, dx: f64, dy: f64) -> u32 {
    byo_runtime::navigation::back_drag(width, dx, dy) as u32
}

/// Restore the logical stack of a previously verified history entry.
#[unsafe(no_mangle)]
pub extern "C" fn restore_checkpoint(token: u32) -> bool {
    APP.with_borrow_mut(|(_, web)| web.restore(token))
}
