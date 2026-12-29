#[path = "../../../examples/tally/mod.rs"]
mod tally;
use byo_web::Web;
use std::cell::RefCell;
use tally::Tally;

thread_local! {
    static APP: RefCell<(Tally, Web)> = RefCell::default();
}

fn dispatch(handle: Option<u32>, closing: bool) {
    let batch = APP.with_borrow_mut(|(app, web)| {
        let commands = match handle {
            None => app.start(),
            Some(key) if closing => app.update(web.close(key)?),
            Some(key) => app.update(web.press(key)?),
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

// SAFETY: this example owns the single press export of its WASM module.
#[unsafe(no_mangle)]
pub extern "C" fn press(handle: u32) {
    dispatch(Some(handle), false);
}

// SAFETY: the module owns this export for the browser cancel callback.
#[unsafe(no_mangle)]
pub extern "C" fn close_dialog(handle: u32) {
    dispatch(Some(handle), true);
}

fn main() {
    dispatch(None, false);
}
