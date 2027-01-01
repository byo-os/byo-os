//! Icons of items in menus and lists: a symbol from the font of Windows, or a picture of ours

use std::cell::RefCell;
use std::collections::HashMap;

use byo_compositor::engine::{ImageId, Picture};
use byo_winui_bindings::*;
use windows_core::{Error, IUnknown, Interface, Result, interface_decl};

use crate::ask::picture_of;
use crate::widgets::Env;
use crate::widgets::button::symbol;
use crate::xaml::Xaml;

interface_decl! {
    unsafe trait IBufferByteAccess(IBufferByteAccess_Vtbl, IBufferByteAccess_Impl): IUnknown = 0x905A0FEF_BC53_11DF_8C49_001E4FC686DA {
        unsafe fn buffer(&self, bytes: *mut *mut u8) -> Result<()>;
    }
}

/// All pictures that the engine has sent
#[derive(Default)]
pub struct Pictures(RefCell<HashMap<ImageId, Picture>>);

impl Pictures {
    pub fn add<'a>(&self, new: impl IntoIterator<Item = &'a (ImageId, Picture)>) {
        let new = new.into_iter().cloned();
        self.0.borrow_mut().extend(new);
    }

    pub fn remove(&self, id: ImageId) {
        self.0.borrow_mut().remove(&id);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sign {
    Glyph(char),
    Picture(ImageId),
}

impl Sign {
    /// None if there is nothing that stands for it.
    pub fn of(icon: &str, env: &Env) -> Option<Self> {
        let picture = picture_of(icon).map(Self::Picture);
        picture.or_else(|| env.theme.sign(icon, 96).map(Self::Glyph))
    }

    pub fn icon(self, size: f32, env: &Env) -> Result<IconElement> {
        match self {
            Self::Glyph(sign) => symbol(&sign.to_string(), size)?.cast(),
            Self::Picture(id) => {
                let icon = ImageIcon::new()?;
                let framework = icon.framework()?;
                framework.SetWidth(f64::from(size))?;
                framework.SetHeight(f64::from(size))?;
                // Without one, there is only the space for it.
                if let Some(picture) = env.pictures.0.borrow().get(&id) {
                    icon.SetSource(&source(picture)?)?;
                }
                icon.cast()
            }
        }
    }
}

/// XAML wants blue first, and alpha multiplied in.
pub fn source(picture: &Picture) -> Result<ImageSource> {
    let side = |v: u32| i32::try_from(v).map_err(|_| Error::empty());
    let (width, height) = (side(picture.width)?, side(picture.height)?);
    let bitmap = WriteableBitmap::CreateInstanceWithDimensions(width, height)?;
    let buffer = bitmap.PixelBuffer()?;
    let length = buffer.Length()? as usize;
    let mut bytes = std::ptr::null_mut();
    // SAFETY: the pointer is to a value of ours, and the buffer has as many bytes as it says for as long as it is there.
    let bytes = unsafe {
        buffer.cast::<IBufferByteAccess>()?.buffer(&mut bytes)?;
        if bytes.is_null() {
            return Err(Error::empty());
        }
        std::slice::from_raw_parts_mut(bytes, length)
    };
    let pixels = picture.pixels.as_chunks::<4>().0;
    for (to, [r, g, b, a]) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
        let with = |v: u8| ((u16::from(v) * u16::from(*a) + 127) / 255) as u8;
        *to = [with(*b), with(*g), with(*r), *a];
    }
    bitmap.Invalidate()?;
    bitmap.cast()
}
