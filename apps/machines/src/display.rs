//! The screen of a machine. All of the app only knows [`Display`], so there can be faster ways than VNC later, such as
//! memory that QEMU itself shares, without anything else having to change.

use std::io;
use std::os::unix::net::UnixStream;
use std::path::Path;

use byo::Prop;
use byo_kit::icons::Picture;
use byo_rfb::{Client, Event, Options, Surface, Transport};

/// Pictures in the list are at most as large, in pixels.
const SMALL: u32 = 192;

pub trait Display: Send {
    fn size(&self) -> (u32, u32);
    /// The props of a `buffer` with what is new, if there is something
    fn show(&mut self) -> Option<Vec<Prop>>;
    /// The compositor has read all up to this frame. Returns whether to show again.
    fn released(&mut self, frame: u64) -> bool;
    /// The `buffer` is gone, and will be made again.
    fn start_over(&mut self);
    /// A small picture for the list
    fn small(&self) -> Option<Picture>;
    /// Nobody can see it.
    fn pause(&self, is_paused: bool);
    /// Ask for another size, in pixels.
    fn resize(&self, width: u32, height: u32);
    fn press(&self, key: &str, code: &str);
    fn release(&self, code: &str);
    fn release_all(&self);
    /// Where the pointer is, in pixels of the machine
    fn point(&self, x: f64, y: f64, buttons: u8);
    /// How far it has moved, for machines that only know that
    fn push(&self, x: i32, y: i32, buttons: u8);
    fn scroll(&self, at: (f64, f64), buttons: u8, right: i32, down: i32);
    /// Whether there is text here that the machine can ask for
    fn has_text(&self, has_text: bool);
    fn give_text(&self, text: &str);
    fn ask_text(&self);
}

/// Over a socket that only we can open
pub struct Vnc {
    client: Client,
    surface: Surface,
}

impl Vnc {
    pub fn connect(
        path: &Path,
        has_clipboard: bool,
        say: impl Fn(Event) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let options = Options {
            is_local: true,
            is_qemu: true,
            has_clipboard,
        };
        let transport = Transport::unix(UnixStream::connect(path)?)?;
        Ok(Self {
            client: Client::connect(transport, options, say),
            surface: Surface::default(),
        })
    }
}

impl Display for Vnc {
    fn size(&self) -> (u32, u32) {
        self.client.picture().size()
    }

    fn show(&mut self) -> Option<Vec<Prop>> {
        self.surface.show(self.client.picture())
    }

    fn released(&mut self, frame: u64) -> bool {
        self.surface.released(frame)
    }

    fn start_over(&mut self) {
        self.surface.start_over();
    }

    fn small(&self) -> Option<Picture> {
        let (size, bytes) = self.client.picture().copy();
        small(size, &bytes)
    }

    fn pause(&self, is_paused: bool) {
        self.client.pause(is_paused);
    }

    fn resize(&self, width: u32, height: u32) {
        self.client.resize(width, height);
    }

    fn press(&self, key: &str, code: &str) {
        self.client.press(key, code);
    }

    fn release(&self, code: &str) {
        self.client.release(code);
    }

    fn release_all(&self) {
        self.client.release_all();
    }

    fn point(&self, x: f64, y: f64, buttons: u8) {
        self.client.point(x, y, buttons);
    }

    fn push(&self, x: i32, y: i32, buttons: u8) {
        self.client.push(x, y, buttons);
    }

    fn scroll(&self, at: (f64, f64), buttons: u8, right: i32, down: i32) {
        self.client.scroll(at, buttons, right, down);
    }

    fn has_text(&self, has_text: bool) {
        self.client.has_text(has_text);
    }

    fn give_text(&self, text: &str) {
        self.client.give_text(text);
    }

    fn ask_text(&self) {
        self.client.ask_text();
    }
}

/// Every pixel is the average of those that it stands for, as text would only be noise otherwise. `bytes` are blue, green,
/// red and nothing.
fn small((width, height): (u32, u32), bytes: &[u8]) -> Option<Picture> {
    let length = width as usize * height as usize * 4;
    if length == 0 || bytes.len() < length {
        return None;
    }
    let step = width.max(height).div_ceil(SMALL);
    let (to_width, to_height) = ((width / step).max(1), (height / step).max(1));
    let mut rgba = Vec::with_capacity(to_width as usize * to_height as usize * 4);
    for y in 0..to_height {
        for x in 0..to_width {
            let mut sum = [0_u32; 3];
            let mut count = 0;
            for row in y * step..((y + 1) * step).min(height) {
                let start = (row as usize * width as usize + (x * step) as usize) * 4;
                let columns = step.min(width - x * step) as usize;
                for pixel in bytes[start..start + columns * 4].chunks_exact(4) {
                    for (sum, value) in sum.iter_mut().zip(pixel) {
                        *sum += u32::from(*value);
                    }
                    count += 1;
                }
            }
            let [blue, green, red] = sum.map(|s| (s / count) as u8);
            rgba.extend([red, green, blue, 255]);
        }
    }
    Some(Picture {
        width: to_width,
        height: to_height,
        rgba,
    })
}

/// How large a picture is shown, in logical pixels: as large as possible, but exactly as it is if it nearly fits.
/// `ratio` is how many of its pixels are one logical one.
pub fn fit(size: (u32, u32), ratio: f64, area: (f64, f64)) -> (f64, f64) {
    let (width, height) = (f64::from(size.0) / ratio, f64::from(size.1) / ratio);
    if width <= 0.0 || height <= 0.0 {
        return (0.0, 0.0);
    }
    let by = (area.0 / width).min(area.1 / height).max(0.0);
    match by {
        1.0..1.04 => (width, height),
        by => ((width * by).round(), (height * by).round()),
    }
}

/// The size that a machine should have to fill `area`. Many systems only know widths that can be divided by 8.
pub fn wish(ratio: f64, area: (f64, f64)) -> (u32, u32) {
    let side = |side: f64| (side * ratio).max(0.0) as u32;
    ((side(area.0) / 8 * 8).max(320), side(area.1).max(200))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(fit((800, 600), 1.0, (810.0, 610.0)), (800.0, 600.0));
        assert_eq!(fit((800, 600), 1.0, (400.0, 600.0)), (400.0, 300.0));
        assert_eq!(fit((640, 480), 1.0, (1280.0, 960.0)), (1280.0, 960.0));
        assert_eq!(fit((1600, 1200), 2.0, (800.0, 600.0)), (800.0, 600.0));
        assert_eq!(fit((0, 0), 1.0, (800.0, 600.0)), (0.0, 0.0));
        assert_eq!(wish(2.0, (1003.0, 700.0)), (2000, 1400));
        assert_eq!(wish(1.0, (10.0, 0.0)), (320, 200));
    }

    #[test]
    fn small_ones() {
        // Black and white next to each other are gray.
        let bytes: Vec<u8> = (0..400 * 2)
            .flat_map(|i| if i % 2 == 0 { [0; 4] } else { [255; 4] })
            .collect();
        let picture = small((400, 2), &bytes).unwrap();
        assert_eq!((picture.width, picture.height), (133, 1));
        assert_eq!(picture.rgba.len(), 133 * 4);
        assert_eq!(small((0, 0), &[]), None);
        // Blue
        let picture = small((1, 1), &[255, 0, 0, 0]).unwrap();
        assert_eq!(picture.rgba, [0, 0, 255, 255]);
    }
}
