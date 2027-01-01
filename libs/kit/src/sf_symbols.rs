//! The symbols of macOS and iOS, drawn by the system. Apple only allows them in apps for its own systems, so they are never in a file of ours.

use objc2::rc::{Retained, autoreleasepool};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

/// How large the letters next to a symbol would be, compared to the square that it has
const LETTERS: f64 = 0.8;

/// The first of the names after `sf:` that the system has, as a PNG of that size. Only its shape counts.
pub fn draw(names: &str, size: u32) -> Option<Vec<u8>> {
    autoreleasepool(|_| {
        let names = names.split(' ').filter_map(|n| n.strip_prefix("sf:"));
        let symbol = names.map(NSString::from_str).find_map(|name| {
            let letters = f64::from(size) * LETTERS;
            system::symbol(&name, letters)
        })?;
        system::to_png(&symbol, size)
    })
}

/// In the middle of the square, and never larger than that
fn place(own: NSSize, size: u32) -> NSRect {
    let (width, height) = (own.width, own.height);
    let size = f64::from(size);
    let scale = (size / width.max(height).max(1.0)).min(1.0);
    let (width, height) = (width * scale, height * scale);
    let corner = NSPoint::new((size - width) / 2.0, (size - height) / 2.0);
    NSRect::new(corner, NSSize::new(width, height))
}

#[cfg(target_os = "macos")]
mod system {
    use objc2::AnyThread;
    use objc2_app_kit::{
        NSBitmapImageFileType, NSBitmapImageRep, NSDeviceRGBColorSpace, NSFontWeightRegular,
        NSGraphicsContext, NSImage, NSImageSymbolConfiguration,
    };
    use objc2_foundation::NSDictionary;

    use super::*;

    pub fn symbol(name: &NSString, letters: f64) -> Option<Retained<NSImage>> {
        let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(name, None)?;
        // SAFETY: It is a number that never changes.
        let weight = unsafe { NSFontWeightRegular };
        let how = NSImageSymbolConfiguration::configurationWithPointSize_weight(letters, weight);
        image.imageWithSymbolConfiguration(&how)
    }

    pub fn to_png(image: &NSImage, size: u32) -> Option<Vec<u8>> {
        let side = isize::try_from(size).ok()?;
        // SAFETY: Without memory of ours, it has its own. The numbers are those of ordinary pixels.
        let pixels = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(), std::ptr::null_mut(), side, side, 8, 4, true, false,
                NSDeviceRGBColorSpace, 0, 0,
            )
        }?;
        let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&pixels)?;
        // What is current is so for this thread only.
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&context));
        image.drawInRect(place(image.size(), size));
        context.flushGraphics();
        NSGraphicsContext::restoreGraphicsState_class();
        // SAFETY: There are no properties that could have another type.
        let data = unsafe {
            let kind = NSBitmapImageFileType::PNG;
            pixels.representationUsingType_properties(kind, &NSDictionary::new())
        }?;
        Some(data.to_vec())
    }
}

// What should be used instead of these needs a block, and isn't any better for this. They can be used in any thread.
#[cfg(not(target_os = "macos"))]
#[allow(deprecated)]
mod system {
    use objc2_ui_kit::{
        UIGraphicsBeginImageContextWithOptions, UIGraphicsEndImageContext,
        UIGraphicsGetImageFromCurrentImageContext, UIImage, UIImageSymbolConfiguration,
    };

    use super::*;

    pub fn symbol(name: &NSString, letters: f64) -> Option<Retained<UIImage>> {
        let image = UIImage::systemImageNamed(name)?;
        let how = UIImageSymbolConfiguration::configurationWithPointSize(letters);
        image.imageByApplyingSymbolConfiguration(&how)
    }

    pub fn to_png(image: &UIImage, size: u32) -> Option<Vec<u8>> {
        // SAFETY: It only reads a number.
        let place = place(unsafe { image.size() }, size);
        let size = f64::from(size);
        UIGraphicsBeginImageContextWithOptions(NSSize::new(size, size), false, 1.0);
        image.drawInRect(place);
        let drawn = UIGraphicsGetImageFromCurrentImageContext();
        UIGraphicsEndImageContext();
        Some(drawn?.png_representation()?.to_vec())
    }
}
