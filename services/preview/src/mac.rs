//! What macOS can read itself: pictures of all kinds with ImageIO, and pages of PDFs with
//! CoreGraphics. So nobody has to install anything for these there.

use std::ffi::c_void;
use std::os::macos::fs::MetadataExt as _;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::ptr::null;

use byo_kit::icons::Picture;

use crate::make::{size_of_page, turned};

/// A file of which only the name is on this computer
const DATALESS: u32 = 0x4000_0000;

/// A number with 32 bits, for `CFNumber`
const NUMBER: isize = 3;

/// The colors in memory are red, green, blue and alpha, multiplied by that.
const RGBA: u32 = 1 | 4 << 12;

/// What one sees of a page when it is printed
const CROP_BOX: i32 = 1;

/// What reading a file does that isn't on this computer, for all of this process
const DATALESS_FILES: i32 = 3;
const OF_PROCESS: i32 = 0;
const IS_AN_ERROR: i32 = 1;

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

#[link(name = "System")]
unsafe extern "C" {
    fn setiopolicy_np(kind: i32, scope: i32, policy: i32) -> i32;
}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

#[allow(non_upper_case_globals)]
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: [u8; 0];
    static kCFTypeDictionaryValueCallBacks: [u8; 0];
    static kCFBooleanTrue: Ref;
    fn CFRelease(object: Ref);
    fn CFNumberCreate(allocator: Ref, kind: isize, value: *const c_void) -> Ref;
    fn CFNumberGetValue(number: Ref, kind: isize, value: *mut c_void) -> u8;
    fn CFDictionaryGetValue(all: Ref, key: Ref) -> Ref;
    fn CFDictionaryCreate(
        allocator: Ref,
        keys: *const Ref,
        values: *const Ref,
        count: isize,
        of_keys: *const c_void,
        of_values: *const c_void,
    ) -> Ref;
    fn CFURLCreateFromFileSystemRepresentation(
        allocator: Ref,
        path: *const u8,
        length: isize,
        is_folder: u8,
    ) -> Ref;
}

#[allow(non_upper_case_globals)]
#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    static kCGImageSourceCreateThumbnailFromImageAlways: Ref;
    static kCGImageSourceCreateThumbnailWithTransform: Ref;
    static kCGImageSourceThumbnailMaxPixelSize: Ref;
    static kCGImagePropertyPixelWidth: Ref;
    static kCGImagePropertyPixelHeight: Ref;
    static kCGImagePropertyOrientation: Ref;
    fn CGImageSourceCreateWithURL(url: Ref, options: Ref) -> Ref;
    fn CGImageSourceCreateThumbnailAtIndex(source: Ref, index: usize, options: Ref) -> Ref;
    fn CGImageSourceCopyPropertiesAtIndex(source: Ref, index: usize, options: Ref) -> Ref;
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
    fn CGContextDrawImage(context: Ref, place: Rect, image: Ref);
    fn CGContextSetRGBFillColor(context: Ref, red: f64, green: f64, blue: f64, alpha: f64);
    fn CGContextFillRect(context: Ref, rect: Rect);
    fn CGContextClipToRect(context: Ref, rect: Rect);
    fn CGContextScaleCTM(context: Ref, x: f64, y: f64);
    fn CGContextTranslateCTM(context: Ref, x: f64, y: f64);
    fn CGContextConcatCTM(context: Ref, transform: Transform);
    fn CGContextDrawPDFPage(context: Ref, page: Ref);
    fn CGImageGetWidth(image: Ref) -> usize;
    fn CGImageGetHeight(image: Ref) -> usize;
    fn CGPDFDocumentCreateWithURL(url: Ref) -> Ref;
    fn CGPDFDocumentIsUnlocked(document: Ref) -> bool;
    fn CGPDFDocumentGetNumberOfPages(document: Ref) -> usize;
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

/// The frameworks leave things behind in a thread until such a pool ends.
struct Pool(*mut c_void);

impl Pool {
    fn new() -> Self {
        // SAFETY: It can always be called.
        Self(unsafe { objc_autoreleasePoolPush() })
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        // SAFETY: It is the last one that this thread has made.
        unsafe { objc_autoreleasePoolPop(self.0) };
    }
}

/// Reading a file that is only in the cloud is an error from now on, also for what the system
/// does for us. Otherwise, it would wait until all of it was downloaded.
pub fn never_download() {
    // SAFETY: It only takes numbers.
    if unsafe { setiopolicy_np(DATALESS_FILES, OF_PROCESS, IS_AN_ERROR) } != 0 {
        let e = std::io::Error::last_os_error();
        tracing::debug!("files in the cloud may take long: {e}");
    }
}

pub fn is_in_cloud(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|i| i.st_flags() & DATALESS != 0)
}

fn url_of(path: &Path) -> Result<Object, String> {
    let path = path.as_os_str().as_bytes();
    // SAFETY: It copies as many bytes as there are.
    let url = unsafe {
        CFURLCreateFromFileSystemRepresentation(null(), path.as_ptr(), path.len() as isize, 0)
    };
    Object::new(url, "it has no address")
}

fn number(value: u32) -> Result<Object, String> {
    // SAFETY: It copies a number of this size.
    let number = unsafe { CFNumberCreate(null(), NUMBER, (&raw const value).cast()) };
    Object::new(number, "no memory")
}

fn dictionary(keys: &[Ref], values: &[Ref]) -> Result<Object, String> {
    let count = keys.len().min(values.len()) as isize;
    // SAFETY: There are as many of both, and it keeps them itself.
    let all = unsafe {
        CFDictionaryCreate(
            null(),
            keys.as_ptr(),
            values.as_ptr(),
            count,
            (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
            (&raw const kCFTypeDictionaryValueCallBacks).cast(),
        )
    };
    Object::new(all, "no memory")
}

fn source_of(path: &Path) -> Result<Object, String> {
    let url = url_of(path)?;
    // SAFETY: The address is there until this returns.
    let source = unsafe { CGImageSourceCreateWithURL(url.0, null()) };
    Object::new(source, "macOS can't open it as a picture")
}

/// A picture that is at most `size` wide and high, as the camera was held
pub fn picture(path: &Path, size: u32) -> Result<Picture, String> {
    let _pool = Pool::new();
    let source = source_of(path)?;
    let size = number(size)?;
    // SAFETY: These are constants. The image and its options live until it is drawn.
    unsafe {
        let options = dictionary(
            &[
                kCGImageSourceCreateThumbnailFromImageAlways,
                kCGImageSourceCreateThumbnailWithTransform,
                kCGImageSourceThumbnailMaxPixelSize,
            ],
            &[kCFBooleanTrue, kCFBooleanTrue, size.0],
        )?;
        let image = CGImageSourceCreateThumbnailAtIndex(source.0, 0, options.0);
        let image = Object::new(image, "macOS can't read this picture")?;
        let (width, height) = (CGImageGetWidth(image.0), CGImageGetHeight(image.0));
        draw(width, height, |context, place| {
            CGContextDrawImage(context, place, image.0);
        })
    }
}

/// How wide and high a picture is, without reading all of it
pub fn dimensions(path: &Path) -> Option<(u32, u32)> {
    let _pool = Pool::new();
    let source = source_of(path).ok()?;
    // SAFETY: The numbers in it live as long as it does.
    unsafe {
        let about = CGImageSourceCopyPropertiesAtIndex(source.0, 0, null());
        let about = Object::new(about, "nothing is known").ok()?;
        let get = |key: Ref| {
            let mut value = 0_u32;
            let number = CFDictionaryGetValue(about.0, key);
            let is_there =
                !number.is_null() && CFNumberGetValue(number, NUMBER, (&raw mut value).cast()) != 0;
            is_there.then_some(value)
        };
        let width = get(kCGImagePropertyPixelWidth).filter(|w| *w > 0)?;
        let height = get(kCGImagePropertyPixelHeight).filter(|h| *h > 0)?;
        // From 5 on, it lies on its side.
        Some(match get(kCGImagePropertyOrientation) {
            Some(5..=8) => (height, width),
            _ => (width, height),
        })
    }
}

fn document_of(path: &Path) -> Result<Object, String> {
    let url = url_of(path)?;
    // SAFETY: The address is there until this returns, and the document after that.
    unsafe {
        let document = CGPDFDocumentCreateWithURL(url.0);
        let document = Object::new(document, "it isn't a valid PDF")?;
        match CGPDFDocumentIsUnlocked(document.0) {
            true => Ok(document),
            false => Err("it needs a password".to_owned()),
        }
    }
}

/// The sizes of all pages, as the other systems say them
pub fn pages(path: &Path) -> Result<Vec<(u32, u32)>, String> {
    let _pool = Pool::new();
    let document = document_of(path)?;
    // SAFETY: Pages belong to the document. One that is broken is null, which these accept.
    unsafe {
        let count = CGPDFDocumentGetNumberOfPages(document.0).min(100_000);
        let sizes = (1..=count).map(|number| {
            let page = CGPDFDocumentGetPage(document.0, number);
            if page.is_null() {
                return size_of_page(0.0, 0.0, 0);
            }
            let area = CGPDFPageGetBoxRect(page, CROP_BOX);
            size_of_page(area.width, area.height, CGPDFPageGetRotationAngle(page))
        });
        Ok(sizes.collect())
    }
}

/// A page, with `size` as its longer side
pub fn page(path: &Path, size: u32, number: u32) -> Result<Picture, String> {
    let _pool = Pool::new();
    let document = document_of(path)?;
    // SAFETY: The page belongs to the document, which stays until it is drawn.
    unsafe {
        let page = CGPDFDocumentGetPage(document.0, number as usize);
        if page.is_null() {
            return Err(format!("there is no page {number}"));
        }
        let area = CGPDFPageGetBoxRect(page, CROP_BOX);
        let angle = CGPDFPageGetRotationAngle(page);
        if !(area.width >= 1.0 && area.height >= 1.0) {
            return Err(format!("page {number} has no size"));
        }
        let (width, height) = match angle.rem_euclid(180) {
            0 => (area.width, area.height),
            _ => (area.height, area.width),
        };
        let scale = f64::from(size) / width.max(height);
        let side = |length: f64| (length * scale).round().max(1.0) as usize;
        draw(side(width), side(height), |context, place| {
            CGContextSetRGBFillColor(context, 1.0, 1.0, 1.0, 1.0);
            CGContextFillRect(context, place);
            CGContextScaleCTM(context, scale, scale);
            CGContextConcatCTM(context, Transform(turned(angle, area.width, area.height)));
            CGContextTranslateCTM(context, -area.x, -area.y);
            CGContextClipToRect(context, area);
            CGContextDrawPDFPage(context, page);
        })
    }
}

/// Have something drawn into our memory.
fn draw(width: usize, height: usize, f: impl FnOnce(Ref, Rect)) -> Result<Picture, String> {
    const MOST: usize = 16384;
    if width == 0 || height == 0 || width > MOST || height > MOST {
        return Err(format!("it is {width} × {height} pixels large"));
    }
    let mut rgba = vec![0_u8; width * height * 4];
    // SAFETY: There is as much memory as the context is told, until after it is released.
    unsafe {
        let colors = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        let colors = Object::new(colors, "there are no colors")?;
        let data = rgba.as_mut_ptr().cast();
        let context = CGBitmapContextCreate(data, width, height, 8, width * 4, colors.0, RGBA);
        let context = Object::new(context, "there is no memory to draw into")?;
        let all = Rect {
            x: 0.0,
            y: 0.0,
            width: width as f64,
            height: height as f64,
        };
        f(context.0, all);
    }
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for color in &mut pixel[..3] {
                *color = (u32::from(*color) * 255 / alpha).min(255) as u8;
            }
        }
    }
    Ok(Picture {
        width: width as u32,
        height: height as u32,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_system_can_read() {
        let folder = std::env::temp_dir().join(format!("byo-mac-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // Two pages that are 200 × 100 points large. The second one is turned.
        let objects = [
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R 4 0 R]/Count 2/MediaBox[0 0 200 100]>>",
            "<</Type/Page/Parent 2 0 R/Contents 5 0 R>>",
            "<</Type/Page/Parent 2 0 R/Contents 5 0 R/Rotate 90>>",
            "<</Length 26>>stream\n1 0 0 rg 0 0 100 100 re f \nendstream",
        ];
        let mut pdf = "%PDF-1.4\n".to_owned();
        let mut table = "xref\n0 6\n0000000000 65535 f \n".to_owned();
        for (i, object) in objects.iter().enumerate() {
            table += &format!("{:010} 00000 n \n", pdf.len());
            pdf += &format!("{} 0 obj{object}endobj\n", i + 1);
        }
        let start = pdf.len();
        pdf += &format!("{table}trailer<</Size 6/Root 1 0 R>>\nstartxref\n{start}\n%%EOF\n");
        let path = folder.join("a.pdf");
        std::fs::write(&path, pdf).unwrap();
        assert_eq!(pages(&path).unwrap(), [(267, 133), (133, 267)]);
        let color = |picture: &Picture, x: u32, y: u32| {
            let at = ((y * picture.width + x) * 4) as usize;
            picture.rgba[at..at + 4].to_vec()
        };
        let white = [255; 4];
        let first = page(&path, 100, 1).unwrap();
        assert_eq!((first.width, first.height), (100, 50));
        let is_red = |c: Vec<u8>| c[0] > 200 && c[1] < 80;
        assert!(is_red(color(&first, 10, 25)));
        assert_eq!(color(&first, 90, 25), white);
        let second = page(&path, 100, 2).unwrap();
        assert_eq!((second.width, second.height), (50, 100));
        assert!(is_red(color(&second, 25, 10)), "the left is at the top");
        assert_eq!(color(&second, 25, 90), white);
        assert!(page(&path, 100, 3).is_err());
        assert!(picture(&folder.join("none.heic"), 100).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
