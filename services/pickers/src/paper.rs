//! Pages of documents as pictures.

use byo_kit::icons::Picture;
use byo_kit::tr;

/// The first page of a document, with `size` as its longer side
pub fn draw(document: &[u8], size: u32) -> Result<Picture, String> {
    let path = crate::pixels::temporary("pdf");
    byo_kit::files::store(&path, document)
        .map_err(|e| tr!("The page can’t be prepared: {error}", error = e))?;
    let picture = page(&path, size, 1);
    let _ = std::fs::remove_file(&path);
    picture
}

#[cfg(not(target_os = "macos"))]
pub fn page(path: &std::path::Path, size: u32, number: u32) -> Result<Picture, String> {
    use std::process::Command;
    use std::time::Duration;

    use byo_kit::programs;
    // A name with a dash at its start would be an option.
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    let (number, size) = (number.to_string(), size.to_string());
    let mut command = Command::new("pdftoppm");
    command.args(["-png", "-singlefile", "-f", &number, "-l", &number]);
    command.args(["-scale-to", &size]).arg(path);
    let done = programs::run(&mut command, Duration::from_secs(30));
    let done = done.map_err(|e| match e.kind() {
        std::io::ErrorKind::TimedOut => tr!("This page can’t be shown"),
        _ => tr!("Showing PDFs requires “pdftoppm”, which is part of Poppler"),
    })?;
    let picture = byo_kit::icons::decode(&done.output, u32::MAX);
    picture
        .filter(|_| done.is_right())
        .ok_or_else(|| tr!("This page can’t be shown").into())
}

#[cfg(target_os = "macos")]
pub use mac::page;

/// The system can draw pages itself.
#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::c_void;
    use std::os::unix::ffi::OsStrExt as _;
    use std::path::Path;
    use std::ptr::null;

    use byo_kit::icons::Picture;
    use byo_kit::tr;

    /// The colors in memory are red, green, blue and alpha.
    const RGBA: u32 = 1 | 4 << 12;
    const CROP_BOX: i32 = 1;
    const MOST: usize = 16_384;

    type Ref = *const c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    }

    #[repr(C)]
    struct Transform([f64; 6]);

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(object: Ref);
        fn CFURLCreateFromFileSystemRepresentation(
            allocator: Ref,
            path: *const u8,
            length: isize,
            is_folder: u8,
        ) -> Ref;
    }

    #[allow(non_upper_case_globals)]
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        static kCGColorSpaceSRGB: Ref;
        fn CGColorSpaceCreateWithName(name: Ref) -> Ref;
        fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits: usize,
            stride: usize,
            colors: Ref,
            format: u32,
        ) -> Ref;
        fn CGContextSetRGBFillColor(context: Ref, red: f64, green: f64, blue: f64, alpha: f64);
        fn CGContextFillRect(context: Ref, rect: Rect);
        fn CGContextClipToRect(context: Ref, rect: Rect);
        fn CGContextScaleCTM(context: Ref, x: f64, y: f64);
        fn CGContextTranslateCTM(context: Ref, x: f64, y: f64);
        fn CGContextConcatCTM(context: Ref, transform: Transform);
        fn CGContextDrawPDFPage(context: Ref, page: Ref);
        fn CGPDFDocumentCreateWithURL(url: Ref) -> Ref;
        fn CGPDFDocumentIsUnlocked(document: Ref) -> bool;
        fn CGPDFDocumentGetPage(document: Ref, page: usize) -> Ref;
        fn CGPDFPageGetBoxRect(page: Ref, kind: i32) -> Rect;
        fn CGPDFPageGetRotationAngle(page: Ref) -> i32;
    }

    /// An object that is ours to release
    struct Object(Ref);

    impl Object {
        fn new(object: Ref, or: &str) -> Result<Self, String> {
            match object.is_null() {
                true => Err(or.to_owned()),
                false => Ok(Self(object)),
            }
        }
    }

    impl Drop for Object {
        fn drop(&mut self) {
            // SAFETY: It isn't null, and was made for us.
            unsafe { CFRelease(self.0) };
        }
    }

    /// Where the points of a page go if it is turned to the right, with `y` going up
    fn turned(angle: i32, width: f64, height: f64) -> [f64; 6] {
        match angle.rem_euclid(360) {
            90 => [0.0, -1.0, 1.0, 0.0, 0.0, width],
            180 => [-1.0, 0.0, 0.0, -1.0, width, height],
            270 => [0.0, 1.0, -1.0, 0.0, height, 0.0],
            _ => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        }
    }

    pub fn page(path: &Path, size: u32, number: u32) -> Result<Picture, String> {
        let path = path.as_os_str().as_bytes();
        // SAFETY: All objects live until this returns, the page belongs to the document, and there is as much memory as the
        // context is told, until after it is released.
        unsafe {
            let length = path.len() as isize;
            let url = CFURLCreateFromFileSystemRepresentation(null(), path.as_ptr(), length, 0);
            let url = Object::new(url, tr!("This document can’t be opened"))?;
            let document = CGPDFDocumentCreateWithURL(url.0);
            let document = Object::new(document, tr!("This isn’t a valid PDF"))?;
            if !CGPDFDocumentIsUnlocked(document.0) {
                return Err(tr!("This document is password-protected").into());
            }
            let page = CGPDFDocumentGetPage(document.0, number as usize);
            if page.is_null() {
                return Err(tr!("This document has no page {number}", number));
            }
            let area = CGPDFPageGetBoxRect(page, CROP_BOX);
            let angle = CGPDFPageGetRotationAngle(page);
            if !(area.width >= 1.0 && area.height >= 1.0) {
                return Err(tr!("This page can’t be shown").into());
            }
            let (across, down) = match angle.rem_euclid(180) {
                0 => (area.width, area.height),
                _ => (area.height, area.width),
            };
            let scale = f64::from(size) / across.max(down);
            let side = |length: f64| ((length * scale).round().max(1.0) as usize).min(MOST);
            let (width, height) = (side(across), side(down));
            let mut rgba = vec![255_u8; width * height * 4];
            let colors = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
            let colors = Object::new(colors, tr!("This page can’t be shown"))?;
            let data = rgba.as_mut_ptr().cast();
            let context = CGBitmapContextCreate(data, width, height, 8, width * 4, colors.0, RGBA);
            let context = Object::new(context, tr!("Not enough memory"))?;
            let all = Rect {
                x: 0.0,
                y: 0.0,
                width: width as f64,
                height: height as f64,
            };
            CGContextSetRGBFillColor(context.0, 1.0, 1.0, 1.0, 1.0);
            CGContextFillRect(context.0, all);
            CGContextScaleCTM(context.0, scale, scale);
            let turn = Transform(turned(angle, area.width, area.height));
            CGContextConcatCTM(context.0, turn);
            CGContextTranslateCTM(context.0, -area.x, -area.y);
            CGContextClipToRect(context.0, area);
            CGContextDrawPDFPage(context.0, page);
            drop(context);
            Ok(Picture {
                width: width as u32,
                height: height as u32,
                rgba,
            })
        }
    }
}
