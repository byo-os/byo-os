//! Match the preview service's bounded text and transparency decisions.
use byo_kit::{checks, icons::Picture, types};

const TEXT_LIMIT: usize = 16 * 1024;
const LINES: usize = 300;

fn excerpt(bytes: &[u8]) -> Option<String> {
    let bytes = &bytes[..bytes.len().min(TEXT_LIMIT)];
    if bytes.is_empty() || !types::is_text(bytes) {
        return None;
    }
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_end_matches('\u{fffd}').replace('\t', "    ");
    let lines = text.lines().take(LINES).collect::<Vec<_>>().join("\n");
    Some(
        lines
            .chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .collect(),
    )
}

/// # Safety
/// Input and output must be disjoint and valid for their respective lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn apple_preview_text(
    input: *const u8,
    len: usize,
    out: *mut u8,
    capacity: usize,
) -> isize {
    if input.is_null() || out.is_null() {
        return -1;
    }
    let bytes = unsafe { std::slice::from_raw_parts(input, len.min(TEXT_LIMIT)) };
    let Some(text) = excerpt(bytes) else {
        return -1;
    };
    if text.len() > capacity {
        return -1;
    }
    unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), out, text.len()) };
    text.len() as isize
}

/// # Safety
/// The caller provides a packed premultiplied RGBA sample of width * height pixels.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn apple_preview_checks(
    input: *const u8,
    width: u32,
    height: u32,
    small: bool,
) -> bool {
    if input.is_null() || !(1..=256).contains(&width) || !(1..=256).contains(&height) {
        return false;
    }
    let len = (width * height * 4) as usize;
    let mut rgba = unsafe { std::slice::from_raw_parts(input, len) }.to_vec();
    if small {
        for p in rgba.chunks_exact_mut(4) {
            let alpha = u16::from(p[3]);
            if (1..255).contains(&alpha) {
                for component in &mut p[..3] {
                    *component = ((u16::from(*component) * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
        }
    }
    let image = Picture {
        width,
        height,
        rgba,
    };
    if small {
        checks::is_hard_to_see(&image)
    } else {
        checks::is_see_through(&image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_text_limits() {
        assert_eq!(
            excerpt(b"a\tb\r\n\x1bcd\xf0\x9f").as_deref(),
            Some("a    b\ncd")
        );
        assert_eq!(excerpt(b"binary\0"), None);
        assert_eq!(excerpt(b"bad\xff"), None);
        assert_eq!(
            excerpt(&[b'\t'; TEXT_LIMIT + 1]).unwrap().len(),
            TEXT_LIMIT * 4
        );
        assert_eq!(
            excerpt("ab\n".repeat(350).as_bytes())
                .unwrap()
                .lines()
                .count(),
            LINES
        );
    }

    #[test]
    fn checks_use_unassociated_colours() {
        let pixels = [100, 100, 100, 110, 0, 0, 0, 0];
        unsafe {
            assert!(apple_preview_checks(pixels.as_ptr(), 2, 1, true));
            assert!(apple_preview_checks(pixels.as_ptr(), 2, 1, false));
            assert!(!apple_preview_checks(
                [10, 20, 30, 255].as_ptr(),
                1,
                1,
                false
            ));
        }
    }
}
