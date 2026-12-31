//! What people have done, until the engine hears it.
//!
//! GTK tells about it whenever it likes, also in the middle of what we ask of it, such as when a window gets another size. The engine
//! is busy then, so everything waits here for the main loop.

use std::cell::{Cell, RefCell};

use byo_compositor::engine::Input;
use gtk::glib;

use crate::host;

thread_local! {
    static WAITING: RefCell<Vec<Input>> = RefCell::default();
    static IS_SCHEDULED: Cell<bool> = const { Cell::new(false) };
}

pub fn push(input: Input) {
    WAITING.with_borrow_mut(|all| all.push(input));
    schedule();
}

pub fn take() -> Vec<Input> {
    WAITING.take()
}

/// Updates the engine as soon as nothing else runs, once for all that has asked for it.
pub fn schedule() {
    if IS_SCHEDULED.replace(true) {
        return;
    }
    // Before GTK draws, so that what someone does is in the next picture
    glib::idle_add_local_full(glib::Priority::DEFAULT, || {
        IS_SCHEDULED.set(false);
        host::update();
        glib::ControlFlow::Break
    });
}
