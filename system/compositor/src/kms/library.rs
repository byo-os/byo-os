//! Libraries that are only loaded if they are there

use std::ffi::{CStr, c_void};

/// It stays loaded until the end.
#[derive(Clone, Copy)]
pub struct Library(*mut c_void);

impl Library {
    pub fn open(name: &CStr) -> Result<Self, String> {
        // SAFETY: These are libraries of the system, which do nothing special when they are loaded.
        let handle = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        match handle.is_null() {
            true => Err(format!("there is no {}", name.to_string_lossy())),
            false => Ok(Self(handle)),
        }
    }

    /// # Safety
    ///
    /// `T` has to be the type of that function.
    pub unsafe fn find<T: Copy>(self, name: &CStr) -> Result<T, String> {
        const { assert!(size_of::<T>() == size_of::<*mut c_void>()) };
        // SAFETY: The library is loaded.
        let found = unsafe { libc::dlsym(self.0, name.as_ptr()) };
        match found.is_null() {
            true => Err(format!("it has no {}", name.to_string_lossy())),
            // SAFETY: It is as large, and whoever asks says that it is of this type.
            false => Ok(unsafe { std::mem::transmute_copy(&found) }),
        }
    }
}
