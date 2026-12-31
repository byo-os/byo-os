// ImageIO reads WebP but does not provide a WebP destination on every Apple SDK.
use image_webp::{ColorType, WebPEncoder};
use std::ffi::c_void;

/// # Safety
/// The caller owns a tightly packed, mutable premultiplied RGBA bitmap for
/// this call. The receiver copies the encoded bytes before it returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn apple_webp(
    pixels: *mut u8,
    width: usize,
    height: usize,
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
) -> bool {
    if pixels.is_null() || !(1..=16383).contains(&width) || !(1..=16383).contains(&height) {
        return false;
    }
    // SAFETY: dimensions checked above, buffer supplied by the bitmap context.
    let rgba = unsafe { std::slice::from_raw_parts_mut(pixels, width * height * 4) };
    for pixel in rgba.chunks_exact_mut(4) {
        let alpha = u16::from(pixel[3]);
        if (1..255).contains(&alpha) {
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    let mut data = Vec::new();
    if WebPEncoder::new(&mut data)
        .encode(rgba, width as u32, height as u32, ColorType::Rgba8)
        .is_err()
    {
        return false;
    }
    // SAFETY: data lives until the synchronous receiver returns.
    unsafe { receive(context, data.as_ptr(), data.len()) };
    true
}
