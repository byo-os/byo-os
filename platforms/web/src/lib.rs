//! Browser host using the portable JSON bridge and a synchronous WASM import.
use std::cell::RefCell;

pub use byo_runtime::bridge::Bridge as Web;

#[cfg(target_arch = "wasm32")]
pub fn render(batch: &str) {
    #[link(wasm_import_module = "byo")]
    unsafe extern "C" {
        fn commit(ptr: *const u8, len: usize);
    }
    // SAFETY: the bundled JS host decodes synchronously and retains no pointer.
    unsafe { commit(batch.as_ptr(), batch.len()) }
}

thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Consume the UTF-8 bytes supplied with a synchronous control or initialization.
pub fn take_input() -> Option<String> {
    String::from_utf8(take_bytes()).ok()
}

/// APC chunks may end halfway through a UTF-8 character.
pub fn take_bytes() -> Vec<u8> {
    INPUT.with_borrow_mut(std::mem::take)
}

// SAFETY: the browser links one host per module. JS copies exactly
// len bytes before calling control and discards the pointer immediately.
#[unsafe(no_mangle)]
pub extern "C" fn input_buffer(len: usize) -> *mut u8 {
    INPUT.with_borrow_mut(|buf| {
        buf.resize(len, 0);
        buf.as_mut_ptr()
    })
}

/// In-place request independent of APP, safe to call while committing a batch.
/// The host copies the result before making another call into WASM.
#[unsafe(no_mangle)]
pub extern "C" fn icon_candidates() -> usize {
    INPUT.with_borrow_mut(|buf| {
        let input = std::str::from_utf8(buf).unwrap_or_default();
        let (names, path) = input
            .split_once('\0')
            .map_or((input, None), |(names, path)| (names, Some(path)));
        *buf = byo_icons::candidates(names, path).join("\n").into_bytes();
        buf.len()
    })
}

/// Share the MIME database used by icon_candidates with the icon browser.
#[unsafe(no_mangle)]
pub extern "C" fn icon_types() -> usize {
    INPUT.with_borrow_mut(|buf| {
        *buf = byo_icons::mime_names().join("\n").into_bytes();
        buf.len()
    })
}

/// The desktop tint works on RGBA8, matching the browser canvas pixel format.
#[unsafe(no_mangle)]
pub extern "C" fn icon_tint(rgb: u32) {
    if let Some(tint) = byo_icons::Tint::new(&format!("#{rgb:06x}")) {
        INPUT.with_borrow_mut(|buf| tint.apply(buf));
    }
}
