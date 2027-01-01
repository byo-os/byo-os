//! The shape of the pointer, by its name in CSS

use std::cell::RefCell;
use std::ffi::c_void;

use byo_winui_bindings::*;
use windows::Win32::UI::WindowsAndMessaging::{CreateCursor, HCURSOR};
use windows_core::{GUID, IUnknown, Interface, Result, factory, interface_decl};

// The first three are those of `IInspectable`, which nobody needs here.
interface_decl! {
    unsafe trait ICursorInterop(ICursorInterop_Vtbl, ICursorInterop_Impl): IUnknown = 0xAC6F5065_90C4_46CE_BEB7_05E138E54117 {
        unsafe fn iids(&self, count: *mut u32, all: *mut *mut GUID) -> Result<()>;
        unsafe fn class_name(&self, name: *mut *mut c_void) -> Result<()>;
        unsafe fn trust_level(&self, level: *mut i32) -> Result<()>;
        unsafe fn create_from_hcursor(&self, cursor: HCURSOR, made: *mut *mut c_void) -> Result<()>;
    }
}

thread_local! {
    /// The one that nobody sees, once an app wanted it
    static NOTHING: RefCell<Option<InputCursor>> = const { RefCell::new(None) };
}

/// WinUI has none that is invisible, but takes one of Windows.
fn nothing() -> Result<InputCursor> {
    if let Some(known) = NOTHING.with_borrow(Clone::clone) {
        return Ok(known);
    }
    // One bit for each pixel: all stay as they are.
    let (keep, turn) = ([0xff_u8; 32 * 4], [0_u8; 32 * 4]);
    let mut made = std::ptr::null_mut();
    // SAFETY: both pictures have as many bits as it says, and what comes back is ours. The cursor stays for as long as the program.
    let cursor: InputCursor = unsafe {
        let cursor = CreateCursor(
            None,
            0,
            0,
            32,
            32,
            keep.as_ptr().cast(),
            turn.as_ptr().cast(),
        )?;
        factory::<InputCursor, ICursorInterop>()?.create_from_hcursor(cursor, &mut made)?;
        IInputCursor::from_raw(made).cast()?
    };
    NOTHING.with_borrow_mut(|known| *known = Some(cursor.clone()));
    Ok(cursor)
}

fn shape(name: &str) -> InputSystemCursorShape {
    match name {
        "pointer" | "grab" | "grabbing" => InputSystemCursorShape::Hand,
        "text" | "vertical-text" => InputSystemCursorShape::IBeam,
        "wait" => InputSystemCursorShape::Wait,
        "progress" => InputSystemCursorShape::AppStarting,
        "crosshair" | "cell" => InputSystemCursorShape::Cross,
        "help" => InputSystemCursorShape::Help,
        "not-allowed" | "no-drop" => InputSystemCursorShape::UniversalNo,
        "move" | "all-scroll" => InputSystemCursorShape::SizeAll,
        "ew-resize" | "col-resize" | "e-resize" | "w-resize" => {
            InputSystemCursorShape::SizeWestEast
        }
        "ns-resize" | "row-resize" | "n-resize" | "s-resize" => {
            InputSystemCursorShape::SizeNorthSouth
        }
        "nwse-resize" | "nw-resize" | "se-resize" => InputSystemCursorShape::SizeNorthwestSoutheast,
        "nesw-resize" | "ne-resize" | "sw-resize" => InputSystemCursorShape::SizeNortheastSouthwest,
        _ => InputSystemCursorShape::Arrow,
    }
}

/// Show it over all of a window.
pub fn show(root: &Canvas, name: &str) -> Result<()> {
    let cursor: InputCursor = match name {
        "none" => nothing()?,
        name => InputSystemCursor::Create(shape(name))?.cast()?,
    };
    root.cast::<IUIElementProtected>()?
        .SetProtectedCursor(&cursor)
}
