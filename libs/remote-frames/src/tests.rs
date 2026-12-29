//! Frames that are made and read again, and those that are damaged on the way.

use crate::Area;
use crate::decoder::Decoder;
use crate::encoder::{Encoder, Wanted};

const WIDTH: usize = 330;
const HEIGHT: usize = 260;

struct Screen {
    pixels: Vec<u8>,
    encoder: Encoder,
    decoder: Decoder,
    now: u64,
}

/// A number that looks like chance, but is always the same
fn noise(seed: usize) -> u32 {
    let mixed = (seed as u32).wrapping_mul(0x9e37_79b1);
    (mixed ^ mixed >> 15).wrapping_mul(0x85eb_ca77) >> 8
}

fn text(x: usize, y: usize) -> u32 {
    // Letters with a few shades of gray, 16 pixels high
    let is_ink = y % 16 < 11 && noise(x / 2 + y / 16 * 1000 + y % 16 * 77).is_multiple_of(3);
    if is_ink { 0x222222 } else { 0xffffff }
}

fn photo(x: usize, y: usize) -> u32 {
    let grain = noise(y * WIDTH + x) % 9;
    (x as u32 / 2 + grain) << 16 | (y as u32 / 2 + 40 + grain) << 8 | (90 + grain)
}

impl Screen {
    fn new() -> Self {
        Self {
            pixels: vec![0; WIDTH * HEIGHT * 4],
            encoder: Encoder::new(WIDTH, HEIGHT).unwrap(),
            decoder: Decoder::new(WIDTH, HEIGHT).unwrap(),
            now: 1000,
        }
    }

    fn draw(&mut self, area: Area, color: impl Fn(usize, usize) -> u32) {
        for y in area.y..area.y + area.height {
            for x in area.x..area.x + area.width {
                let at = (y * WIDTH + x) * 4;
                // The fourth byte means nothing.
                let pixel = color(x, y) | 0xff00_0000;
                self.pixels[at..at + 4].copy_from_slice(&pixel.to_le_bytes());
            }
        }
        self.encoder
            .update(&self.pixels, WIDTH * 4, &[area], self.now);
    }

    /// Send everything that there is, and return how many bytes that were.
    fn send(&mut self, coarseness: u8, bytes: usize) -> usize {
        let mut sum = 0;
        for _ in 0..1000 {
            let wanted = Wanted {
                coarseness,
                bytes,
                now: self.now,
            };
            let Some(frame) = self.encoder.next(wanted) else {
                return sum;
            };
            sum += frame.len();
            self.decoder.decode(&frame).unwrap();
        }
        panic!("it never ends");
    }

    /// The largest difference of a color
    fn error(&self) -> u8 {
        let there = self.decoder.pixels().iter().map(|p| p.to_le_bytes());
        let here = self.pixels.as_chunks::<4>().0;
        let pairs = here.iter().zip(there);
        let one = |(a, b): (&[u8; 4], [u8; 4])| (0..3).map(|i| a[i].abs_diff(b[i])).max();
        pairs.filter_map(one).max().unwrap()
    }
}

const ALL: Area = Area {
    x: 0,
    y: 0,
    width: WIDTH,
    height: HEIGHT,
};

#[test]
fn text_is_exact_and_small() {
    let mut screen = Screen::new();
    screen.draw(ALL, text);
    let bytes = screen.send(6, 1 << 20);
    assert_eq!(screen.error(), 0);
    assert!(bytes < WIDTH * HEIGHT / 4, "{bytes}");
    assert!(!screen.encoder.has_new() && screen.encoder.refines_at().is_none());

    // One letter
    screen.draw(Area::new(70, 70, 8, 14), |x, _| x as u32);
    let bytes = screen.send(6, 1 << 20);
    assert_eq!(screen.error(), 0);
    assert!(bytes < 200, "{bytes}");
    // Drawn again, but the same
    screen.draw(ALL, |x, y| {
        let is_letter = (70..78).contains(&x) && (70..84).contains(&y);
        if is_letter { x as u32 } else { text(x, y) }
    });
    assert!(!screen.encoder.has_new());
}

#[test]
fn what_scrolls_is_not_sent_again() {
    let mut screen = Screen::new();
    screen.draw(ALL, text);
    let first = screen.send(6, 1 << 20);
    for by in [16, 48, 20] {
        screen.draw(ALL, |x, y| if y < 32 { 0x808080 } else { text(x, y + by) });
        let bytes = screen.send(6, 1 << 20);
        assert_eq!(screen.error(), 0);
        assert!(bytes < first * 2 / 3, "{by}: {bytes} of {first}");
    }
}

#[test]
fn what_was_there_before_comes_from_the_cache() {
    let mut screen = Screen::new();
    screen.draw(ALL, text);
    screen.send(6, 1 << 20);
    screen.draw(ALL, |_, _| 0x336699);
    let bytes = screen.send(6, 1 << 20);
    assert!(bytes < 200, "{bytes}");
    screen.draw(ALL, text);
    let bytes = screen.send(6, 1 << 20);
    assert_eq!(screen.error(), 0);
    // The tiles at the edges are smaller, and aren't kept.
    assert!(bytes < 9000, "{bytes}");
}

#[test]
fn photos_get_exact_once_they_are_still() {
    let mut screen = Screen::new();
    screen.draw(ALL, photo);
    let coarse = screen.send(12, 1 << 20);
    let error = screen.error();
    assert!((1..80).contains(&error), "{error}");
    let at = screen.encoder.refines_at().unwrap();
    assert!(at > screen.now);
    screen.now = at;
    let exact = screen.send(12, 1 << 20);
    assert_eq!(screen.error(), 0);
    assert!(coarse * 2 < exact, "{coarse} and {exact}");
    assert!(screen.encoder.refines_at().is_none());

    // At once, if there is enough space
    screen.draw(ALL, |x, y| photo(x + 9, y) & 0xffff00);
    screen.send(0, 1 << 20);
    assert_eq!(screen.error(), 0);
}

#[test]
fn photos_that_move_stay_right() {
    let mut screen = Screen::new();
    for step in 0..6 {
        screen.now += 40;
        screen.draw(ALL, |x, y| {
            if y < 40 {
                text(x, y)
            } else {
                photo(x, y + step * 25)
            }
        });
        screen.send(8, 20_000);
        assert!(screen.error() < 80);
    }
    screen.now += 10_000;
    screen.send(8, 20_000);
    assert_eq!(screen.error(), 0);
}

#[test]
fn small_frames_for_slow_connections() {
    let mut screen = Screen::new();
    screen.draw(ALL, |x, y| noise(y * WIDTH + x));
    let wanted = Wanted {
        coarseness: 0,
        bytes: 1,
        now: 0,
    };
    let first = screen.encoder.next(wanted).unwrap();
    let changed = screen.decoder.decode(&first).unwrap();
    assert_eq!(changed.number, 0);
    assert!(screen.encoder.has_new() || !changed.areas.is_empty());
    screen.send(0, 1);
    assert_eq!(screen.error(), 0);
}

#[test]
fn someone_new_gets_everything() {
    let mut screen = Screen::new();
    screen.draw(ALL, |x, y| if x < 200 { text(x, y) } else { photo(x, y) });
    screen.send(6, 1 << 20);
    screen.encoder.start_over();
    screen.decoder = Decoder::new(WIDTH, HEIGHT).unwrap();
    screen.send(0, 1 << 20);
    assert_eq!(screen.error(), 0);
}

#[test]
fn memory_that_is_too_small() {
    let mut encoder = Encoder::new(100, 100).unwrap();
    encoder.update(&[255; 1000], 400, &[Area::new(0, 0, 999, 999)], 0);
    encoder.update(&[], 400, &[Area::new(500, 5, 1, 1)], 0);
    assert!(encoder.has_new());
    assert!(Encoder::new(0, 5).is_none() && Encoder::new(1 << 40, 1).is_none());
    assert!(Decoder::new(16_000, 16_000).is_err());
}

#[test]
fn transparent_windows() {
    let mut encoder = Encoder::new(130, 70).unwrap();
    encoder.set_alpha(true);
    let mut decoder = Decoder::new(130, 70).unwrap();
    decoder.set_alpha(true);
    let mut now = 0;
    for step in 0..6_usize {
        // A shadow around a photo, and round corners
        let pixel = |i: usize| {
            let (x, y) = (i % 130, i / 130);
            let edge = x.min(129 - x).min(y).min(69 - y);
            let alpha = if edge < 10 { edge as u32 * 25 } else { 255 };
            let color = photo(x + step * 9, y);
            let part = |shift: u32| ((color >> shift & 255) * alpha / 255) << shift;
            alpha << 24 | part(16) | part(8) | part(0)
        };
        let pixels: Vec<u32> = (0..130 * 70).map(pixel).collect();
        let bytes: Vec<u8> = pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
        encoder.update(&bytes, 130 * 4, &[Area::new(0, 0, 130, 70)], now);
        for wait in [0, 1000] {
            now += wait;
            let wanted = Wanted {
                coarseness: 6,
                bytes: 1 << 20,
                now,
            };
            while let Some(frame) = encoder.next(wanted) {
                decoder.decode(&frame).unwrap();
            }
            // How transparent it is, is exact from the start.
            let there = decoder.pixels().iter().map(|p| p ^ 0xff00_0000);
            assert!(there.zip(&pixels).all(|(a, b)| a >> 24 == b >> 24));
        }
        let there = decoder.pixels().iter().map(|p| p ^ 0xff00_0000);
        assert!(there.eq(pixels.iter().copied()));
    }
}

#[test]
fn each_part_has_its_turn() {
    let mut screen = Screen::new();
    let wanted = Wanted {
        coarseness: 6,
        bytes: 1000,
        now: 0,
    };
    let mut is_there = [false; 5];
    for step in 0..60 {
        // There is never enough space for all, and all is new each time.
        screen.draw(ALL, |x, y| photo(x + step * 7, y) | 0x10000);
        let frame = screen.encoder.next(wanted).unwrap();
        for area in screen.decoder.decode(&frame).unwrap().areas {
            is_there[area.y / 64] = true;
        }
    }
    assert_eq!(is_there, [true; 5]);
}

/// Nothing that comes may be a crash, or take forever. Damaged data that is still compressed right would rarely get far, so this
/// damages it before that.
#[test]
fn damaged_frames() {
    use flate2::Compression;
    use flate2::read::DeflateDecoder;
    use flate2::write::DeflateEncoder;
    use std::io::{Read as _, Write as _};

    let mut screen = Screen::new();
    let mut frames = Vec::new();
    for step in 0..3 {
        screen.draw(ALL, |x, y| match x {
            0..100 => text(x, y + step * 17),
            100..200 => photo(x, y + step),
            200..264 => 0x123456 * step as u32,
            _ => noise(y * WIDTH + x + step),
        });
        let wanted = Wanted {
            coarseness: 5,
            bytes: 1 << 20,
            now: 0,
        };
        frames.push(screen.encoder.next(wanted).unwrap());
    }
    let pack = |raw: &[u8]| {
        let mut frame = vec![0; 4];
        frame.extend((raw.len() as u32).to_le_bytes());
        let mut packer = DeflateEncoder::new(frame, Compression::fast());
        packer.write_all(raw).unwrap();
        packer.finish().unwrap()
    };
    let mut decoder = Decoder::new(WIDTH, HEIGHT).unwrap();
    let mut errors = 0;
    for frame in &frames {
        // What is packed
        for seed in 0..60 {
            let mut frame = frame.clone();
            let at = noise(seed) as usize % frame.len();
            frame[at] ^= noise(seed + 500) as u8 | 1;
            errors += usize::from(decoder.decode(&frame).is_err());
            let _ = decoder.decode(&frame[..at]);
        }
        assert!(decoder.decode(&frame[..frame.len() / 2]).is_err());
        // What is in it
        let mut raw = Vec::new();
        DeflateDecoder::new(&frame[8..])
            .read_to_end(&mut raw)
            .unwrap();
        for seed in 0..300 {
            let mut raw = raw.clone();
            for i in 0..1 + seed % 4 {
                // More of it where the first tiles begin
                let most = if seed % 2 == 0 { raw.len() } else { 400 };
                let at = noise(seed * 7 + i) as usize % most.min(raw.len());
                raw[at] = noise(seed * 11 + i) as u8;
            }
            errors += usize::from(decoder.decode(&pack(&raw)).is_err());
            let end = noise(seed) as usize % raw.len();
            let _ = decoder.decode(&pack(&raw[..end]));
        }
    }
    for seed in 0..300 {
        let raw: Vec<u8> = (0..seed * 3).map(|i| noise(seed * 999 + i) as u8).collect();
        let _ = decoder.decode(&pack(&raw));
        let _ = decoder.decode(&raw);
    }
    assert!(errors > 100, "{errors}");
    // It says that it is larger than anything could be.
    let mut huge = vec![0; 4];
    huge.extend(u32::MAX.to_le_bytes());
    assert!(decoder.decode(&huge).is_err());
}
