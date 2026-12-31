//! Share the portable PDF annotation format and rewrite rules. Core Graphics
//! supplies the bitmap only for a page that needs a destructive edit.
use crate::{marks, pdf, stamps};
use byo_kit::icons::Picture;
use std::ffi::c_void;

type Receive = unsafe extern "C" fn(*mut c_void, *const u8, usize);
type Draw = unsafe extern "C" fn(*const u8, usize, u32, *mut u8, *mut u32, *mut u32) -> bool;

/// # Safety
/// The input slice is valid for this call. The receiver copies both results
/// synchronously, first the protocol marks, then a page without those marks.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn apple_pdf_page(
    bytes: *const u8,
    len: usize,
    page: u32,
    context: *mut c_void,
    receive: Receive,
) -> bool {
    if bytes.is_null() || len == 0 {
        return false;
    }
    // SAFETY: The caller holds the document bytes throughout the operation.
    let data = unsafe { std::slice::from_raw_parts(bytes, len) };
    let Ok(document) = pdf::Document::read(data.to_vec()) else {
        return false;
    };
    let Ok(sheet) = stamps::sheet(&document, page) else {
        return false;
    };
    let items = stamps::read(&document, &sheet);
    if items.is_empty() {
        return true;
    }
    drop(document);
    let Ok(single) = stamps::single(data, page) else {
        return false;
    };
    let text = marks::write(page, &items);
    // SAFETY: Both buffers remain live during their callbacks.
    unsafe {
        receive(context, text.as_ptr(), text.len());
        receive(context, single.as_ptr(), single.len());
    }
    true
}

/// # Safety
/// Both input slices must be valid during the call. draw must write no more
/// than edge squared RGBA pixels. receive copies the result before returning.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn apple_pdf_save(
    bytes: *const u8,
    len: usize,
    text: *const u8,
    count: usize,
    context: *mut c_void,
    draw: Draw,
    receive: Receive,
) -> i32 {
    if bytes.is_null() || len == 0 || text.is_null() {
        return -1;
    }
    // SAFETY: Swift keeps both buffers alive for this synchronous call.
    let (data, input) = unsafe {
        (
            std::slice::from_raw_parts(bytes, len),
            std::slice::from_raw_parts(text, count),
        )
    };
    let Ok(input) = std::str::from_utf8(input) else {
        return -1;
    };
    let pages = marks::read(input);
    // The portable reader ignores malformed marks. Refuse a lossy save,
    // particularly if a requested cover would be missing in the output.
    let Ok(commands) = byo::parser::parse(input) else {
        return -1;
    };
    let expected = commands
        .iter()
        .filter(|c| !matches!(c, byo::Command::Upsert { kind, .. } if &**kind == "page"))
        .count();
    if pages.values().map(Vec::len).sum::<usize>() != expected {
        return -1;
    }
    let result = stamps::save(data, &pages, |page, edge| {
        if !(1..=6000).contains(&edge) {
            return Err("Invalid page size".into());
        }
        let mut pixels = vec![0u8; edge as usize * edge as usize * 4];
        let (mut width, mut height) = (0, 0);
        // SAFETY: Caller receives a live input slice and an edge-square buffer.
        let ok = unsafe {
            draw(
                page.as_ptr(),
                page.len(),
                edge,
                pixels.as_mut_ptr(),
                &mut width,
                &mut height,
            )
        };
        if !ok || width == 0 || height == 0 || width > edge || height > edge {
            return Err("Invalid page".into());
        }
        pixels.truncate(width as usize * height as usize * 4);
        Ok(Picture {
            width,
            height,
            rgba: pixels,
        })
    });
    let Ok((output, flattened)) = result else {
        return -1;
    };
    // SAFETY: The receiver copies the document before output is dropped.
    unsafe { receive(context, output.as_ptr(), output.len()) };
    i32::from(flattened)
}
