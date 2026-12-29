//! Browser host using the portable JSON bridge and a synchronous WASM import.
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
