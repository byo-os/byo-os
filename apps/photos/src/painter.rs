//! Draws the picture that someone is changing, in a thread of its own, into memory that the compositor shows, see `BUFFERS.md`.

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};

use byo::Prop;
use byo::memory::Shared;
use byo_kit::icons::Picture;
use byo_kit::out::val;
use byo_kit::tr;
use memmap2::{MmapMut, MmapOptions};

use crate::decode;
use crate::look::{self, Crop, FILTERS, Order, Recipe, Values, WHOLE};

/// As many pixels as a screen has, so that nobody waits for more
const DETAIL: u32 = 1800;

/// How large the examples of the filters are, in pixels
const EXAMPLE: u32 = 144;

/// Graphics cards have no larger pictures.
const LARGEST: f64 = 8192.0;

/// Pixels that the compositor shows
pub struct Canvas {
    memory: Shared,
    pixels: MmapMut,
    width: u32,
    height: u32,
}

impl Canvas {
    fn new(width: u32, height: u32) -> io::Result<Self> {
        let length = width as usize * height as usize * 4;
        if length == 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let memory = Shared::new(length as u64)?;
        // SAFETY: Nobody makes it smaller.
        let pixels = unsafe { MmapOptions::new().len(length).map_mut(memory.file())? };
        Ok(Self {
            memory,
            pixels,
            width,
            height,
        })
    }

    pub fn props(&self, frame: u64) -> [Prop; 6] {
        [
            self.memory.prop(),
            val("width", self.width.to_string()),
            val("height", self.height.to_string()),
            val("stride", (self.width * 4).to_string()),
            val("format", "argb8888"),
            val("frame", frame.to_string()),
        ]
    }
}

/// What to draw
pub struct Wish {
    pub recipe: Recipe,
    /// Without the crop, to change that
    pub is_whole: bool,
    /// How many pixels there are for it
    pub space: (f64, f64),
    /// Memory that nobody looks at any more
    pub spare: Option<Canvas>,
}

/// What is known once the picture was read
pub struct Loaded {
    pub width: u32,
    pub height: u32,
    pub enhanced: Values,
    /// One for each filter
    pub examples: Vec<Picture>,
}

pub enum News {
    Loaded(Loaded),
    /// Another picture, with how large it would be in its full size, and whether that is without the crop
    Drawn(Canvas, (f64, f64), bool),
    Failed(String),
}

/// Read a picture, and draw it each time that there is another wish. It ends when nobody has one any more. `tell` says
/// whether to go on.
pub fn start(path: PathBuf, tell: impl Fn(News) -> bool + Send + 'static) -> Sender<Wish> {
    let (sender, wishes) = mpsc::channel();
    std::thread::spawn(move || work(path, &wishes, &tell));
    sender
}

fn work(path: PathBuf, wishes: &Receiver<Wish>, tell: &dyn Fn(News) -> bool) {
    let (source, width, height) = match decode::read(&path) {
        Ok(picture) => {
            let (width, height) = (picture.width, picture.height);
            (look::smaller(&picture, DETAIL), width, height)
        }
        Err(error) => {
            tell(News::Failed(error));
            return;
        }
    };
    let loaded = Loaded {
        width,
        height,
        enhanced: look::enhance(&look::smaller(&source, 400)),
        examples: examples(&source),
    };
    if !tell(News::Loaded(loaded)) {
        return;
    }
    while let Ok(mut wish) = wishes.recv() {
        // Only the last one matters.
        while let Ok(newer) = wishes.try_recv() {
            let spare = wish.spare.take();
            wish = newer;
            wish.spare = wish.spare.or(spare);
        }
        let news = match draw(&source, (width, height), wish) {
            Ok(news) => news,
            Err(e) => {
                tracing::warn!("can't draw the picture: {e}");
                News::Failed(tr!("There isn’t enough memory to edit this photo.").into())
            }
        };
        if !tell(news) {
            return;
        }
    }
}

/// How many pixels it gets: all of the space, but not many more than there are
fn fit(size: (f64, f64), space: (f64, f64), detail: f64) -> (u32, u32) {
    let scale = (space.0 / size.0).min(space.1 / size.1).min(detail);
    let scale = scale.min(LARGEST / size.0.max(size.1));
    let side = |length: f64| (length * scale).round().max(1.0) as u32;
    (side(size.0), side(size.1))
}

fn draw(source: &Picture, full: (u32, u32), wish: Wish) -> io::Result<News> {
    let mut recipe = wish.recipe;
    if wish.is_whole {
        recipe.crop = WHOLE;
    }
    let size = recipe.size(full.0, full.1);
    // It was made smaller, so there is no more to see than that.
    let detail = f64::from(source.width) / f64::from(full.0) * 1.5;
    let (width, height) = fit(size, wish.space, detail);
    let spare = wish
        .spare
        .filter(|c| (c.width, c.height) == (width, height));
    let mut canvas = match spare {
        Some(canvas) => canvas,
        None => Canvas::new(width, height)?,
    };
    look::draw(
        source,
        &recipe,
        (width, height),
        Order::Bgra,
        &mut canvas.pixels,
    );
    Ok(News::Drawn(canvas, size, wish.is_whole))
}

fn examples(source: &Picture) -> Vec<Picture> {
    let small = look::smaller(source, EXAMPLE);
    let (width, height) = (f64::from(small.width), f64::from(small.height));
    let side = width.min(height);
    let crop = Crop {
        x: (1.0 - side / width) / 2.0,
        y: (1.0 - side / height) / 2.0,
        width: side / width,
        height: side / height,
    };
    let example = |filter| {
        let recipe = Recipe {
            filter,
            crop,
            ..Recipe::default()
        };
        look::finish(&small, &recipe).shrink(EXAMPLE)
    };
    (0..FILTERS.len()).map(example).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::tests::Folder;

    #[test]
    fn sizes() {
        assert_eq!(fit((400.0, 200.0), (200.0, 200.0), 9.0), (200, 100));
        assert_eq!(fit((40.0, 20.0), (200.0, 200.0), 1.0), (40, 20));
        assert_eq!(fit((1.0, 9000.0), (9e9, 9e9), 1.0), (1, 8192));
    }

    #[test]
    fn a_picture() {
        let folder = Folder::new("painter");
        let picture = Picture {
            width: 4,
            height: 2,
            rgba: [200, 100, 50, 255].repeat(8),
        };
        let path = folder.write("a.png", &picture.to_png().unwrap());
        let (sender, news) = mpsc::channel();
        let wishes = start(path, move |news| sender.send(news).is_ok());
        let Ok(News::Loaded(loaded)) = news.recv() else {
            panic!("it can't be read");
        };
        assert_eq!((loaded.width, loaded.height), (4, 2));
        assert_eq!(loaded.examples.len(), FILTERS.len());
        assert_eq!(
            (loaded.examples[0].width, loaded.examples[0].height),
            (2, 2)
        );
        let mut recipe = Recipe::default();
        recipe.turn();
        let wish = |is_whole, spare| Wish {
            recipe,
            is_whole,
            space: (4.0, 4.0),
            spare,
        };
        wishes.send(wish(true, None)).unwrap();
        let Ok(News::Drawn(canvas, size, true)) = news.recv() else {
            panic!("it isn't drawn");
        };
        assert_eq!((size, canvas.width, canvas.height), ((2.0, 4.0), 2, 4));
        assert_eq!(canvas.pixels[..4], [50, 100, 200, 255]);
        // The same memory once more
        let place = canvas.pixels.as_ptr();
        wishes.send(wish(false, Some(canvas))).unwrap();
        let Ok(News::Drawn(canvas, ..)) = news.recv() else {
            panic!("it isn't drawn again");
        };
        assert_eq!(canvas.pixels.as_ptr(), place);
        drop(wishes);
        assert!(news.recv().is_err());

        let (sender, news) = mpsc::channel();
        let _wishes = start("/no/such.png".into(), move |news| sender.send(news).is_ok());
        assert!(matches!(news.recv(), Ok(News::Failed(_))));
    }
}
