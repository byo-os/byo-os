//! Fonts and pictures that the engine has given, for all that is drawn

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use byo_compositor::engine::{ImageId, Picture};
use byo_host_gtk::outlines::Fonts;
use gtk::prelude::*;
use gtk::{gdk, glib};

thread_local! {
    pub static FONTS: RefCell<Fonts> = RefCell::default();
    static IMAGES: RefCell<HashMap<ImageId, gdk::Texture>> = RefCell::default();
}

struct Pixels(Arc<Vec<u8>>);

impl AsRef<[u8]> for Pixels {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

pub fn add_image(id: ImageId, picture: &Picture) {
    let (width, height) = (picture.width as i32, picture.height as i32);
    if width <= 0 || height <= 0 {
        return;
    }
    let bytes = glib::Bytes::from_owned(Pixels(picture.pixels.clone()));
    let stride = picture.width as usize * 4;
    let texture =
        gdk::MemoryTexture::new(width, height, gdk::MemoryFormat::R8g8b8a8, &bytes, stride);
    IMAGES.with_borrow_mut(|all| all.insert(id, texture.upcast()));
}

pub fn remove_image(id: ImageId) {
    IMAGES.with_borrow_mut(|all| all.remove(&id));
}

pub fn image(id: ImageId) -> Option<gdk::Texture> {
    IMAGES.with_borrow(|all| all.get(&id).cloned())
}
