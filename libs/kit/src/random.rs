//! Numbers that nobody can guess. Without them, there is no way to go on, as something else in their place could be guessed.

pub fn bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the system has random numbers");
    bytes
}

/// Two characters for each byte
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// An ID for something that nobody else has made: 32 characters, `0` to `9` and `a` to `f`
pub fn id() -> String {
    hex(&bytes::<16>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_new_each_time() {
        assert_eq!(hex(&[0, 0x1f, 255]), "001fff");
        let (a, b) = (id(), id());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }
}

// The Wasmer target has no WASI preview number. Supply getrandom's custom
// backend so dependencies (including zip) use the same WASI random source.
#[cfg(all(target_os = "wasi", target_env = ""))]
#[unsafe(no_mangle)]
unsafe extern "Rust" fn __getrandom_v03_custom(
    ptr: *mut u8,
    len: usize,
) -> Result<(), getrandom::Error> {
    #[link(wasm_import_module = "wasi_snapshot_preview1")]
    unsafe extern "C" {
        fn random_get(ptr: *mut u8, len: usize) -> u32;
    }
    // SAFETY: getrandom provides len writable bytes.
    match unsafe { random_get(ptr, len) } {
        0 => Ok(()),
        _ => Err(getrandom::Error::UNEXPECTED),
    }
}
