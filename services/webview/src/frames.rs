//! The pictures of a page, which are in memory that the engine shares with us, and we with the compositor.
//!
//! There are a few pieces of memory for each page. The engine draws into one, says that it is the one to show now, and
//! gets the one before that back, once the compositor has read it.

use std::rc::Rc;
use std::sync::Arc;

use byo::Prop;
use byo_kit::out::val;

use crate::platform::{self, Pixels};
use crate::wire::Value;

struct Store {
    id: i32,
    pixels: Rc<Pixels>,
    size: (i32, i32),
    format: &'static str,
    /// Its colors are not multiplied by alpha.
    is_straight: bool,
}

/// It was shown, and may still be read.
struct Waiting {
    frame: u64,
    /// Whom to give it back to. Those of an older set are only kept open.
    back: Option<Back>,
    _pixels: Rc<Pixels>,
}

/// Memory that the engine may draw into again: that of which page, and which one
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Back {
    pub page: u64,
    pub id: i32,
}

#[derive(Default)]
pub struct Frames {
    stores: Vec<Store>,
    page: u64,
    front: Option<i32>,
    /// The frame that it was shown as, if it was
    front_frame: Option<u64>,
    /// How large what is in it is, and how many pixels of it are one of ours
    pub size: (i32, i32),
    pub ratio: f64,
    frame: u64,
    waiting: Vec<Waiting>,
}

fn size(value: &Value) -> (i32, i32) {
    (
        value.get("width").number() as i32,
        value.get("height").number() as i32,
    )
}

/// Numbers are those of `Gfx::BitmapFormat`.
fn format(bitmap: &Value) -> Option<&'static str> {
    match bitmap.get("format").id() {
        1 => Some("xrgb8888"),
        2 => Some("argb8888"),
        3 => Some("xbgr8888"),
        4 => Some("abgr8888"),
        _ => None,
    }
}

fn store(id: &Value, image: &Value) -> Option<Store> {
    let id = id.number() as i32;
    // Pages are like this on macOS.
    if let Value::File(surface) = image {
        let (pixels, size) = Pixels::of_surface(surface)?;
        return Some(Store {
            id,
            pixels: Rc::new(pixels),
            size,
            format: "argb8888",
            is_straight: false,
        });
    }
    let bitmap = image.get("data");
    let Value::File(file) = bitmap.get("file") else {
        return None;
    };
    let size = size(bitmap.get("size"));
    Some(Store {
        id,
        pixels: Rc::new(Pixels::new(file, size)?),
        size,
        format: format(bitmap)?,
        is_straight: bitmap.get("alpha_type").id() == 1,
    })
}

impl Frames {
    fn read(value: &Value) -> Vec<Store> {
        let ids = value.get("bitmap_ids").list();
        ids.iter()
            .zip(value.get("backing_stores").list())
            .filter_map(|(id, image)| store(id, image))
            .collect()
    }

    fn store(&self, id: i32) -> Option<&Store> {
        self.stores.iter().find(|s| s.id == id)
    }

    /// New memory, such as for another size. The first is already the front one.
    pub fn install(&mut self, value: &Value) {
        for waiting in &mut self.waiting {
            waiting.back = None;
        }
        // What is shown stays until there is something new.
        let old = self
            .front
            .and_then(|id| self.store(id))
            .zip(self.front_frame);
        if let Some((store, frame)) = old {
            let pixels = store.pixels.clone();
            self.waiting.push(Waiting {
                frame,
                back: None,
                _pixels: pixels,
            });
        }
        self.stores = Self::read(value);
        self.page = value.get("page_id").id();
        self.front = value
            .get("bitmap_ids")
            .list()
            .first()
            .map(|id| id.number() as i32);
        self.front_frame = None;
    }

    pub fn add(&mut self, value: &Value) {
        self.stores.extend(Self::read(value));
    }

    pub fn retire(&mut self, value: &Value) {
        let ids: Vec<i32> = value
            .get("bitmap_ids")
            .list()
            .iter()
            .map(|id| id.number() as i32)
            .collect();
        for id in &ids {
            if let Some((store, frame)) = self
                .store(*id)
                .zip(self.front_frame)
                .filter(|(s, _)| Some(s.id) == self.front)
            {
                let pixels = store.pixels.clone();
                self.waiting.push(Waiting {
                    frame,
                    back: None,
                    _pixels: pixels,
                });
            }
        }
        self.stores.retain(|s| !ids.contains(&s.id));
        if self.front.is_some_and(|id| ids.contains(&id)) {
            (self.front, self.front_frame) = (None, None);
        }
    }

    /// Another one is to be shown. Returns what the engine gets back at once.
    pub fn present(&mut self, value: &Value) -> Option<Back> {
        let id = value.get("bitmap_id").number() as i32;
        let page = value.get("page_id").id();
        if self.store(id).is_none() || self.front == Some(id) && self.front_frame.is_some() {
            return Some(Back { page, id });
        }
        self.size = size(value.get("size"));
        self.ratio = value.get("device_pixel_ratio").number().max(0.1);
        let old = self.front.replace(id).filter(|old| *old != id);
        let frame = self.front_frame.take();
        if frame.is_none() {
            // One was left out, so what is new in the next one isn't all.
            self.stores.iter().for_each(|s| s.pixels.change(None));
        }
        let back = Back {
            page: self.page,
            id: old?,
        };
        match frame.and_then(|frame| Some((frame, self.store(back.id)?.pixels.clone()))) {
            Some((frame, pixels)) => {
                self.waiting.push(Waiting {
                    frame,
                    back: Some(back),
                    _pixels: pixels,
                });
                None
            }
            None => Some(back),
        }
    }

    /// The `buffer` with it, and only what is different if it is known.
    pub fn show(&mut self, damage: Option<&Value>) -> Option<Vec<Prop>> {
        let store = self.stores.iter().find(|s| Some(s.id) == self.front)?;
        let part = damage.map(|d| {
            let side = |name: &str| d.get(name).number() as i32;
            // In both, as it can be a little more than there is
            let (left, top) = (side("x").max(0), side("y").max(0));
            let (right, bottom) = (
                (side("x") + side("width")).min(store.size.0),
                (side("y") + side("height")).min(store.size.1),
            );
            (left, top, right - left, bottom - top)
        });
        let part = part.filter(|(.., width, height)| *width > 0 && *height > 0);
        // It is new for the others, too, which have an older picture.
        self.stores.iter().for_each(|s| s.pixels.change(part));
        let place = store.pixels.prop()?;
        self.frame += 1;
        self.front_frame = Some(self.frame);
        let mut props = vec![
            place,
            val("width", store.size.0.to_string()),
            val("height", store.size.1.to_string()),
            val("stride", (store.size.0 * 4).to_string()),
            val("format", store.format),
            val("frame", self.frame.to_string()),
        ];
        props.push(match part {
            Some((x, y, width, height)) => val("damage", format!("{x} {y} {width} {height}")),
            None => Prop::remove("damage"),
        });
        Some(props)
    }

    /// The compositor has read all up to that one.
    pub fn released(&mut self, frame: u64) -> Vec<Back> {
        let (done, waiting) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|w: &Waiting| w.frame <= frame);
        self.waiting = waiting;
        done.into_iter().filter_map(|w| w.back).collect()
    }
}

/// What a page looked like, in memory of ours. It is smaller than the page if that has many pixels.
pub struct Shot {
    pixels: Pixels,
    size: (i32, i32),
    format: &'static str,
    /// How large the page was, in logical pixels
    pub space: (f64, f64),
}

impl Shot {
    /// The `buffer` with it, as long as this lives
    pub fn props(&self) -> Option<Vec<Prop>> {
        Some(vec![
            self.pixels.prop()?,
            val("width", self.size.0.to_string()),
            val("height", self.size.1.to_string()),
            val("format", self.format),
            val("frame", "0"),
        ])
    }

    /// For tests: a white pixel
    #[doc(hidden)]
    pub fn empty() -> Option<Self> {
        let file = Arc::new(platform::memory(&[255; 4]).ok()?);
        Some(Self {
            pixels: Pixels::new(&file, (1, 1))?,
            size: (1, 1),
            format: "xrgb8888",
            space: (1.0, 1.0),
        })
    }
}

/// Every pixel is the average of `every` × `every`. `width` is that of all, and `size` of what is wanted of it.
fn shrink(bytes: &[u8], width: usize, size: (usize, usize), every: usize) -> Vec<u8> {
    let count = (every * every) as u32;
    let mut smaller = Vec::with_capacity(size.0 / every * (size.1 / every) * 4);
    for y in 0..size.1 / every {
        for x in 0..size.0 / every {
            let mut sum = [0_u32; 4];
            for row in 0..every {
                let from = ((y * every + row) * width + x * every) * 4;
                for pixel in bytes[from..from + every * 4].as_chunks::<4>().0 {
                    (0..4).for_each(|i| sum[i] += u32::from(pixel[i]));
                }
            }
            smaller.extend(sum.map(|sum| (sum / count) as u8));
        }
    }
    smaller
}

impl Frames {
    /// What there is to see now, at most `widest` pixels wide
    pub fn shot(&self, widest: i32) -> Option<Shot> {
        let store = self.store(self.front?)?;
        let size = (self.size.0.min(store.size.0), self.size.1.min(store.size.1));
        let widest = widest.max(1);
        let every = ((size.0 + widest - 1) / widest).max(1);
        if size.0 < every || size.1 < every {
            return None;
        }
        let bytes = store.pixels.bytes()?;
        let side = |side: i32| side as usize;
        let smaller = shrink(
            &bytes,
            side(store.size.0),
            (side(size.0), side(size.1)),
            side(every),
        );
        let small = (size.0 / every, size.1 / every);
        let file = Arc::new(platform::memory(&smaller).ok()?);
        Some(Shot {
            pixels: Pixels::new(&file, small)?,
            size: small,
            format: store.format,
            space: (
                f64::from(size.0) / self.ratio.max(0.1),
                f64::from(size.1) / self.ratio.max(0.1),
            ),
        })
    }
}

/// A small picture, such as the icon of a page: 4 bytes for each pixel, in the order of `argb8888`
pub fn picture(image: &Value) -> Option<byo_kit::icons::Picture> {
    let store = store(&Value::Int(0), image)?;
    let (width, height) = store.size;
    if width > 512 || height > 512 {
        return None;
    }
    let mut bytes = store.pixels.bytes()?;
    if store.format.ends_with("bgr8888") {
        bytes
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|pixel| pixel.swap(0, 2));
    }
    for pixel in bytes.as_chunks_mut::<4>().0 {
        // Icons are not multiplied by alpha where they go to.
        let alpha = u32::from(pixel[3]);
        if store.format.starts_with('a') && !store.is_straight && alpha > 0 {
            pixel[..3]
                .iter_mut()
                .for_each(|c| *c = (u32::from(*c) * 255 / alpha).min(255) as u8);
        }
        pixel.swap(0, 2);
        if store.format.starts_with('x') {
            pixel[3] = 255;
        }
    }
    Some(byo_kit::icons::Picture {
        width: width as u32,
        height: height as u32,
        rgba: bytes,
    })
}

/// A cursor that a page has drawn: the `buffer` with it, which has to stay
pub fn cursor(image: &Value) -> Option<(Vec<Prop>, Rc<Pixels>)> {
    let store = store(&Value::Int(0), image).filter(|s| s.size.0 <= 256 && s.size.1 <= 256)?;
    let props = vec![
        store.pixels.prop()?,
        val("width", store.size.0.to_string()),
        val("height", store.size.1.to_string()),
        val("format", store.format),
        val("frame", "0"),
    ];
    Some((props, store.pixels))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record;

    fn memory(length: usize) -> Value {
        Value::File(Arc::new(crate::platform::memory(&vec![0; length]).unwrap()))
    }

    fn image() -> Value {
        let data = record! { file: memory(4 * 4 * 4), size: record! { width: 4, height: 4 }, format: 2u32, alpha_type: 0u32 };
        record! { data: Some(data) }
    }

    fn set(ids: &[i32]) -> Value {
        let ids_ = ids.iter().map(|i| Value::from(*i)).collect::<Vec<_>>();
        record! { page_id: 7u64, bitmap_ids: ids_, backing_stores: ids.iter().map(|_| image()).collect::<Vec<_>>() }
    }

    fn present(id: i32) -> Value {
        record! { page_id: 7u64, bitmap_id: id, size: record! { width: 3, height: 3 }, device_pixel_ratio: 1.0 }
    }

    #[test]
    fn memory_goes_back_once_it_was_read() {
        let mut frames = Frames::default();
        let back = |id| Back { page: 7, id };
        frames.install(&set(&[1, 2, 3]));
        assert!(
            frames.present(&present(9)) == Some(back(9)),
            "unknown ones go back"
        );
        // Nobody has seen the first one.
        assert_eq!(frames.present(&present(2)), Some(back(1)));
        let props = frames.show(None).unwrap();
        assert!(props.contains(&val("frame", "1")) && props.contains(&Prop::remove("damage")));
        assert_eq!(frames.present(&present(1)), None);
        let damage = record! { x: 1, y: 1, width: 9, height: 1 };
        assert!(
            frames
                .show(Some(&damage))
                .unwrap()
                .contains(&val("damage", "1 1 3 1"))
        );
        assert_eq!(frames.released(1), [back(2)]);
        assert_eq!(frames.present(&present(2)), None);
        frames.show(None);
        // Another set: the old ones are not ours to give back any more, but stay open.
        frames.install(&set(&[4, 5]));
        assert_eq!(frames.waiting.len(), 2);
        assert_eq!(frames.present(&present(5)), Some(back(4)));
        assert!(frames.released(3).is_empty() && frames.waiting.is_empty());
        frames.retire(&record! { bitmap_ids: vec![Value::from(5)] });
        assert!(frames.show(None).is_none());
    }

    #[test]
    fn pictures_of_what_was_there() {
        let mut frames = Frames::default();
        assert!(frames.shot(10).is_none());
        frames.install(&set(&[1, 2]));
        frames.present(&present(2));
        // Only what is seen of it
        let shot = frames.shot(10).unwrap();
        assert_eq!((shot.size, shot.space), ((3, 3), (3.0, 3.0)));
        assert!(shot.props().unwrap().contains(&val("width", "3")));
        assert_eq!(frames.shot(1).unwrap().size, (1, 1));

        let row = |a: u8, b: u8, c: u8| [[a; 4], [b; 4], [c; 4]].concat();
        let all = [row(0, 10, 99), row(20, 30, 99)].concat();
        assert_eq!(shrink(&all, 3, (2, 2), 2), [15; 4]);
        assert_eq!(shrink(&all, 3, (2, 1), 1), [[0; 4], [10; 4]].concat());
    }

    #[test]
    fn too_little_memory_is_refused() {
        // Some systems only have whole pages of memory.
        let data =
            record! { file: memory(10), size: record! { width: 400, height: 400 }, format: 2u32 };
        assert!(store(&Value::Int(1), &record! { data: Some(data) }).is_none());
        assert_eq!(picture(&image()).unwrap().rgba.len(), 64);
    }
}
