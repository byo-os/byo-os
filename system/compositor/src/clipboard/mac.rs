//! The clipboard of macOS.
//!
//! AppKit lets any thread use it. Reading can take long, as another program or even another device may have to say
//! first what it has copied, and newer versions of macOS may ask someone whether we may.

use byo::mime::TEXT;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2::{ClassType, msg_send};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSPasteboard, NSPasteboardWriting};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSString, NSURL};

use super::exchange::{Form, HTML, Host, PNG, URIS};
use super::uti;

/// There is none if someone isn't logged in where we run, such as over SSH.
pub struct Pasteboard(Option<Retained<NSPasteboard>>);

impl Pasteboard {
    pub fn new() -> Self {
        // SAFETY: It has this type, and can be nil, although the documentation says otherwise.
        Self(unsafe { msg_send![NSPasteboard::class(), generalPasteboard] })
    }

    fn data(&self, name: &str) -> Option<Retained<NSData>> {
        self.0.as_ref()?.dataForType(&NSString::from_str(name))
    }

    fn text(&self, name: &str) -> Option<Vec<u8>> {
        let board = self.0.as_ref()?;
        let text = board.stringForType(&NSString::from_str(name))?;
        Some(text.to_string().into_bytes())
    }

    fn files(&self) -> Option<Vec<u8>> {
        let items = self.0.as_ref()?.pasteboardItems()?;
        let name = NSString::from_str(uti::FILE);
        let mut list = String::new();
        for item in items.iter() {
            let url = item.stringForType(&name);
            let Some(url) = url.and_then(|url| NSURL::URLWithString(&url)) else {
                continue;
            };
            // The Finder has numbers of files instead of their paths.
            let path = url.filePathURL().and_then(|url| url.absoluteString());
            if let Some(url) = path.or_else(|| url.absoluteString()) {
                list.push_str(&url.to_string());
                list.push_str("\r\n");
            }
        }
        (!list.is_empty()).then(|| list.into_bytes())
    }
}

impl Host for Pasteboard {
    const NAME: &'static str = "macOS";

    fn count(&mut self) -> i64 {
        let board = self.0.as_ref();
        board.map_or(0, |board| board.changeCount() as i64)
    }

    fn types(&mut self) -> Vec<String> {
        autoreleasepool(|_| {
            let Some(types) = self.0.as_ref().and_then(|board| board.types()) else {
                return Vec::new();
            };
            uti::to_mime(types.iter().map(|name| name.to_string()))
        })
    }

    fn read(&mut self, kind: &str) -> Option<Vec<u8>> {
        autoreleasepool(|_| match kind {
            URIS => self.files(),
            TEXT | HTML => self.text(uti::of_mime(kind)?),
            PNG => match self.data(uti::PNG) {
                Some(data) => Some(data.to_vec()),
                None => self.data(uti::TIFF).and_then(|data| to_png(&data)),
            },
            _ => Some(self.data(uti::of_mime(kind)?)?.to_vec()),
        })
    }

    fn write(&mut self, forms: &[Form]) -> bool {
        let Some(board) = &self.0 else {
            return false;
        };
        autoreleasepool(|_| {
            board.clearContents();
            let mut works = false;
            // Files come first, which make things there. The rest is added to the first of them.
            for form in forms {
                let Some(name) = uti::of_mime(form.kind).map(NSString::from_str) else {
                    continue;
                };
                works |= match form.kind {
                    URIS => put_files(board, &String::from_utf8_lossy(&form.data)),
                    TEXT | HTML => {
                        let text = String::from_utf8_lossy(&form.data);
                        let text = match form.kind {
                            HTML => uti::with_charset(&text),
                            _ => text.into_owned(),
                        };
                        board.setString_forType(&NSString::from_str(&text), &name)
                    }
                    _ => board.setData_forType(Some(&*NSData::with_bytes(&form.data)), &name),
                };
            }
            works
        })
    }
}

fn put_files(board: &NSPasteboard, list: &str) -> bool {
    let links = uti::links(list).into_iter();
    let urls = links.filter_map(|link| NSURL::URLWithString(&NSString::from_str(link)));
    let urls: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> =
        urls.map(ProtocolObject::from_retained).collect();
    !urls.is_empty() && board.writeObjects(&NSArray::from_retained_slice(&urls))
}

fn to_png(tiff: &NSData) -> Option<Vec<u8>> {
    let picture = NSBitmapImageRep::imageRepWithData(tiff)?;
    let none = NSDictionary::new();
    // SAFETY: There are no properties that could be of a wrong type.
    let png =
        unsafe { picture.representationUsingType_properties(NSBitmapImageFileType::PNG, &none) };
    Some(png?.to_vec())
}
