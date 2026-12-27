//! What goes to the orchestrator.

use std::io::{self, Write};
use std::sync::{Arc, Mutex, MutexGuard};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::Prop;
use byo::emitter::Emitter;

use crate::icons::Picture;

/// How much base64 goes into one sequence.
const PART: usize = 64 * 1024;

pub struct Out {
    writer: Box<dyn Write + Send>,
    next_image: u32,
}

/// All parts of this program write to the same place.
#[derive(Clone)]
pub struct SharedOut(Arc<Mutex<Out>>);

impl SharedOut {
    pub fn new(writer: impl Write + Send + 'static) -> Self {
        // Stdout alone would write each line by itself. All that is sent ends with a flush.
        let writer = Box::new(io::BufWriter::new(writer));
        Self(Arc::new(Mutex::new(Out {
            writer,
            next_image: 1,
        })))
    }

    pub fn lock(&self) -> MutexGuard<'_, Out> {
        self.0.lock().expect("nobody panics with it")
    }

    pub fn batch(
        &self,
        f: impl FnOnce(&mut Emitter<&mut Box<dyn Write + Send>>) -> io::Result<()>,
    ) {
        let mut out = self.lock();
        let result = Emitter::new(&mut out.writer).frame(f);
        out.check(result);
    }
}

impl Out {
    /// Commands that were written with an [`Emitter`] before.
    pub fn send(&mut self, commands: &[u8]) {
        let parts = [b"\x1b_B", commands, b"\x1b\\"];
        let result = parts.iter().try_for_each(|p| self.writer.write_all(p));
        self.check(result);
    }

    fn check(&mut self, result: io::Result<()>) {
        if let Err(e) = result.and_then(|()| self.writer.flush()) {
            // Nobody is there any more.
            tracing::error!("can't write to stdout: {e}");
            std::process::exit(1);
        }
    }

    pub fn upload(&mut self, picture: &Picture) -> Image {
        let id = self.next_image;
        self.next_image += 1;
        let result = upload(&mut self.writer, id, picture);
        self.check(result);
        Image(id)
    }

    pub fn forget(&mut self, image: Image) {
        let payload = format!("a=d,d=I,i={},q=2", image.0);
        let result = Emitter::new(&mut self.writer).kitty_gfx_frame(payload.as_bytes());
        self.check(result);
    }
}

/// Send a picture. It has to be deleted when nobody needs it any more.
pub fn upload(writer: &mut impl Write, id: u32, picture: &Picture) -> io::Result<()> {
    let data = BASE64.encode(&picture.rgba);
    let mut parts = data.as_bytes().chunks(PART).enumerate().peekable();
    let mut result = Ok(());
    while let Some((i, part)) = parts.next() {
        let more = u8::from(parts.peek().is_some());
        let (width, height) = (picture.width, picture.height);
        let mut payload = match i {
            0 => format!("a=t,i={id},f=32,s={width},v={height},q=1,m={more};"),
            _ => format!("m={more};"),
        }
        .into_bytes();
        payload.extend_from_slice(part);
        let mut em = Emitter::new(&mut *writer);
        result = result.and_then(|()| em.kitty_gfx_frame(&payload));
    }
    result
}

/// An image that was uploaded. It has to be given to [`Out::forget`] in the end.
#[derive(Debug, PartialEq)]
pub struct Image(u32);

impl Image {
    pub fn prop(&self, key: &str) -> Prop {
        Prop::val(key.to_owned(), format!("$img({})", self.0))
    }

    /// The same for one with so many pixels for each that a view is wide
    pub fn dense_prop(&self, key: &str, density: f64) -> Prop {
        Prop::val(key.to_owned(), format!("$img({} @{density:.3}x)", self.0))
    }
}

pub fn val(key: &str, value: impl Into<String>) -> Prop {
    Prop::val(key.to_owned(), value.into())
}

pub fn flag(key: &str) -> Prop {
    Prop::flag(key.to_owned())
}

/// For props with something that isn't text
pub fn base64(data: &[u8]) -> String {
    BASE64.encode(data)
}

/// Text without what can't be shown, and not longer than what makes sense.
pub fn clean(text: &str, limit: usize) -> String {
    let shown = |c: &char| !c.is_control() || *c == '\n';
    text.chars().filter(shown).take(limit).collect()
}

/// For tests. Also returns what was written since the last time.
#[doc(hidden)]
pub fn test_out() -> (SharedOut, impl Fn() -> String) {
    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);
    impl Write for Buffer {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let buffer = Buffer::default();
    let out = SharedOut::new(buffer.clone());
    let take = move || {
        let data = std::mem::take(&mut *buffer.0.lock().unwrap());
        String::from_utf8(data).unwrap()
    };
    (out, take)
}
