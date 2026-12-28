//! The few functions of the C library that Rust has nothing of its own for. They are declared here, so that this program can be
//! built for any system without a crate or a C compiler.

use std::ffi::c_int;

pub const TERM: c_int = 15;
pub const KILL: c_int = 9;

unsafe extern "C" {
    fn setsid() -> c_int;
    fn killpg(group: c_int, signal: c_int) -> c_int;
    fn geteuid() -> u32;
}

/// Have a session of our own, which doesn't end with that of whoever started us. It can be called after `fork`.
pub fn leave_session() {
    // SAFETY: This has no requirements.
    unsafe { setsid() };
}

/// Tell a process that is the first of its group, and all others in there. `id` is that of the process.
pub fn signal_group(id: u32, signal: c_int) {
    // 0 would be our own group, and 1 is that of the system.
    if let Ok(group @ 2..) = c_int::try_from(id) {
        // SAFETY: This has no requirements.
        unsafe { killpg(group, signal) };
    }
}

/// Who we are
pub fn user() -> u32 {
    // SAFETY: This only returns a number.
    unsafe { geteuid() }
}
