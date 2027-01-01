//! The parts of WinUI 3 that the host needs. `platforms/winui/generate` makes them from Microsoft's metadata, so never change them by hand.
#![cfg(windows)]
#![allow(warnings, clippy::all)]

mod bindings;

pub use bindings::*;

// So that it can be put into an `IReference`, as `UIElement.AddHandler` wants it.
// SAFETY: it can only be made from a closure that is both, and counts who has it with atomic numbers.
unsafe impl Send for PointerEventHandler {}
// SAFETY: as above
unsafe impl Sync for PointerEventHandler {}

// One that others can be derived from has no `new` by itself.
impl Grid {
    pub fn new() -> windows_core::Result<Self> {
        static FACTORY: windows_core::imp::FactoryCache<Grid, IGridFactory> =
            windows_core::imp::FactoryCache::new();
        // SAFETY: nobody is around it, so the place for the inner object is only filled and dropped.
        FACTORY.call(|factory| unsafe {
            let mut grid = core::mem::zeroed();
            (windows_core::Interface::vtable(factory).CreateInstance)(
                windows_core::Interface::as_raw(factory),
                core::ptr::null_mut(),
                &mut None::<windows_core::IInspectable> as *mut _ as _,
                &mut grid,
            )
            .and_then(|| windows_core::imp::from_abi(grid))
        })
    }
}
