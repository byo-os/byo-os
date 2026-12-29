//! What goes to the orchestrator.

use std::io::{self, Write};
use std::sync::{Arc, Mutex, MutexGuard};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::Prop;
use byo::emitter::Emitter;

#[cfg(feature = "desktop")]
use crate::icons::Picture;
#[cfg(feature = "desktop")]
use crate::opening;
use crate::page::Page;
use crate::plain;

/// How much base64 goes into one sequence.
#[cfg(feature = "desktop")]
const PART: usize = 64 * 1024;

pub struct Out {
    writer: Box<dyn Write + Send>,
    #[cfg(feature = "desktop")]
    next_image: u32,
    #[cfg(feature = "desktop")]
    embedded: bool,
}

/// What was written, instead of sending it
#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Buffer {
    fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.0.lock().expect("nobody panics with it"))
    }
}

impl Write for Buffer {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut all = self.0.lock().expect("nobody panics with it");
        all.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// All parts of this program write to the same place.
#[derive(Clone)]
pub struct SharedOut(Arc<Mutex<Out>>);

impl SharedOut {
    pub fn new(writer: impl Write + Send + 'static) -> Self {
        Self::with_writer(writer, false)
    }

    fn with_writer(writer: impl Write + Send + 'static, embedded: bool) -> Self {
        #[cfg(not(feature = "desktop"))]
        let _ = embedded;
        #[cfg(feature = "desktop")]
        if !embedded {
            opening::read_environment();
        }
        // Stdout alone would write each line by itself. All that is sent ends with a flush.
        let writer = Box::new(io::BufWriter::new(writer));
        Self(Arc::new(Mutex::new(Out {
            writer,
            #[cfg(feature = "desktop")]
            next_image: 1,
            #[cfg(feature = "desktop")]
            embedded,
        })))
    }

    /// Capture complete BYO frames for an in-process host. Drain after each app callback.
    pub fn capture() -> (Self, impl Fn() -> Vec<u8>) {
        let buffer = Buffer::default();
        let out = Self::with_writer(buffer.clone(), true);
        (out, move || buffer.take())
    }

    pub fn lock(&self) -> MutexGuard<'_, Out> {
        self.0.lock().expect("nobody panics with it")
    }

    /// Send what `f` writes, all at once.
    pub fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(self);
    }

    pub fn batch(
        &self,
        f: impl FnOnce(&mut Emitter<&mut Box<dyn Write + Send>>) -> io::Result<()>,
    ) {
        let mut out = self.lock();
        #[cfg(not(feature = "desktop"))]
        let result = Emitter::new(&mut out.writer).frame(f);
        #[cfg(feature = "desktop")]
        let result = match !out.embedded && opening::is_waiting() {
            false => Emitter::new(&mut out.writer).frame(f),
            true => {
                let commands = Buffer::default();
                let mut writer: Box<dyn Write + Send> = Box::new(commands.clone());
                let result = Emitter::new(&mut writer).frame(f);
                let commands = opening::add_to(&commands.take());
                result.and_then(|()| out.writer.write_all(&commands))
            }
        };
        out.check(result);
    }
}

impl Out {
    /// Commands that were written with an [`Emitter`] before.
    pub fn send(&mut self, commands: &[u8]) {
        #[cfg(feature = "desktop")]
        let changed = (!self.embedded && opening::is_waiting()).then(|| opening::add_to(commands));
        #[cfg(feature = "desktop")]
        let commands = changed.as_deref().unwrap_or(commands);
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

    #[cfg(feature = "desktop")]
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
#[cfg(feature = "desktop")]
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

/// A prop with a line for each of them, as answers have that are lists
pub fn lines<T>(name: &str, all: &[T], f: impl Fn(&T) -> String) -> Prop {
    let line = |one| f(one).replace(['\n', '\r'], " ");
    val(name, all.iter().map(line).collect::<Vec<_>>().join("\n"))
}

/// Text without what can't be shown, and not longer than what makes sense. It can have several lines: names and so on
/// should go through [`plain::line`] instead.
pub fn clean(text: &str, limit: usize) -> String {
    plain::lines(text, limit)
}

/// For tests. Also returns what was written since the last time.
#[doc(hidden)]
pub fn test_out() -> (SharedOut, impl Fn() -> String) {
    let buffer = Buffer::default();
    let out = SharedOut::new(buffer.clone());
    let take = move || String::from_utf8(buffer.take()).unwrap();
    (out, take)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_for_each() {
        let prop = lines("names", &["a", "b\nc", ""], |n| (*n).to_owned());
        assert_eq!(prop, val("names", "a\nb c\n"));
        assert_eq!(
            lines("names", &[] as &[&str], |n| (*n).to_owned()),
            val("names", "")
        );
    }
}
