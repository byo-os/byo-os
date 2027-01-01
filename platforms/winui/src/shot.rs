//! `BYO_HOST_SHOT=<path.png>`: a picture of the first window, for tests. When it is time is decided as in the host for Win32.

use std::ffi::c_void;
use std::path::Path;

use byo_host_win32::shot::Shot;
use windows::Win32::Foundation::{E_FAIL, HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GdiFlush, HBITMAP, HDC, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PW_CLIENTONLY, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, PW_RENDERFULLCONTENT};
use windows_core::{Error, Result};

use crate::host::Host;

/// All of a window, also what is above its content, as the display shows it. `RenderTargetBitmap` leaves out what we draw.
fn picture(window: HWND) -> Result<(u32, u32, Vec<u8>)> {
    let mut size = RECT::default();
    // SAFETY: the structure is ours.
    unsafe { GetClientRect(window, &mut size) }?;
    let (width, height) = (size.right.max(1), size.bottom.max(1));
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // From the top to the bottom
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let count = width as usize * height as usize * 4;
    // SAFETY: the picture has four bytes for each pixel, and is only freed after they were copied.
    unsafe {
        let to: HDC = CreateCompatibleDC(None);
        let made = CreateDIBSection(Some(to), &info, DIB_RGB_COLORS, &mut bits, None, 0);
        let bitmap: HBITMAP = match made {
            Ok(bitmap) => bitmap,
            Err(e) => {
                let _ = DeleteDC(to);
                return Err(e);
            }
        };
        let old = SelectObject(to, bitmap.into());
        let flags = PRINT_WINDOW_FLAGS(PW_CLIENTONLY.0 | PW_RENDERFULLCONTENT);
        let is_done = PrintWindow(window, to, flags).as_bool();
        let _ = GdiFlush();
        let mut pixels = std::slice::from_raw_parts(bits.cast::<u8>(), count).to_vec();
        SelectObject(to, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(to);
        if !is_done {
            return Err(Error::from_hresult(E_FAIL));
        }
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
            pixel[3] = 0xff;
        }
        Ok((width as u32, height as u32, pixels))
    }
}

fn save(window: HWND, path: &Path) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let (width, height, pixels) = picture(window)?;
    let (kind, format) = (image::ColorType::Rgba8, image::ImageFormat::Png);
    image::save_buffer_with_format(path, &pixels, width, height, kind, format)?;
    Ok(())
}

impl Host {
    /// Something of a window is different, so the picture waits a bit more.
    pub fn delay_shot(&self) {
        if let Some(shot) = self.shot.borrow_mut().as_mut()
            && self.windows.borrow().values().any(|w| w.is_shown)
        {
            shot.changed();
        }
    }

    /// Make the picture if it is time, and end if that is all.
    pub fn shoot(&self) {
        let shot = self.shot.borrow_mut().take_if(|shot| shot.is_due());
        let Some(shot) = shot else {
            return;
        };
        let first = {
            let windows = self.windows.borrow();
            let shown = windows.values().filter(|w| w.is_shown);
            shown.min_by_key(|w| w.made).map(|w| w.handle)
        };
        let Some(window) = first else {
            // There may be another one later.
            self.shot.replace(Shot::wanted());
            return;
        };
        let done = save(window, shot.path());
        match &done {
            Ok(()) => eprintln!("saved a picture of the window"),
            Err(e) => eprintln!("can’t save a picture of the window: {e}"),
        }
        if shot.ends {
            std::process::exit(i32::from(done.is_err()));
        }
    }
}
