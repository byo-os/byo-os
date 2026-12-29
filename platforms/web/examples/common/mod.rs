//! The browser supplies the bytes of a single synchronous input event.
use super::App;
use byo_runtime::Action;
use byo_web::Web;
use std::cell::RefCell;

thread_local! {
    static APP: RefCell<(App, Web)> = RefCell::default();
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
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

// SAFETY: each example defines the two exports once. JS copies exactly
// len bytes before calling control and discards the pointer immediately.
#[unsafe(no_mangle)]
pub extern "C" fn input_buffer(len: usize) -> *mut u8 {
    INPUT.with_borrow_mut(|buf| {
        buf.resize(len, 0);
        buf.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn control(key: u32, code: u32) {
    let value = || INPUT.with_borrow_mut(|buf| String::from_utf8(std::mem::take(buf)).ok());
    let Some(action) = (match code {
        0 => Some(Action::Press),
        1 => Some(Action::Close),
        2 => value().map(Action::Input),
        3 => value().map(Action::Change),
        4 => value().map(Action::Enter),
        5 => Some(Action::Back),
        6 => value().map(Action::Navigate),
        _ => None,
    }) else {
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
