use qrcode::{Color, EcLevel, QrCode};

use super::*;

/// As long as those that add devices
const TEXT: &str = "byo1:AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE";

/// How a code is drawn
#[derive(Clone, Copy)]
struct Look {
    size: (usize, usize),
    /// Pixels for each of its squares
    square: f64,
    /// To the right, in degrees
    angle: f64,
    dark: f64,
    light: f64,
}

const LOOK: Look = Look {
    size: (640, 480),
    square: 7.0,
    angle: 0.0,
    dark: 30.0,
    light: 225.0,
};

fn squares(data: &[u8]) -> (usize, Vec<bool>) {
    let code = QrCode::with_error_correction_level(data, EcLevel::M).unwrap();
    let dark = code.to_colors().into_iter().map(|c| c == Color::Dark);
    (code.width(), dark.collect())
}

/// In the middle of something gray, with some light around it
fn paint(data: &[u8], look: Look) -> Vec<u8> {
    let (side, dark) = squares(data);
    let (width, height) = look.size;
    let (sin, cos) = look.angle.to_radians().sin_cos();
    let half = side as f64 / 2.0;
    let at = |x: f64, y: f64| {
        let (x, y) = (x - width as f64 / 2.0, y - height as f64 / 2.0);
        let across = (x * cos + y * sin) / look.square + half;
        let down = (y * cos - x * sin) / look.square + half;
        let is_in = |n: f64, more: f64| n >= -more && n < side as f64 + more;
        match () {
            () if !(is_in(across, 4.0) && is_in(down, 4.0)) => 128.0,
            () if !(is_in(across, 0.0) && is_in(down, 0.0)) => look.light,
            () if dark[down as usize * side + across as usize] => look.dark,
            () => look.light,
        }
    };
    let mut gray = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let (x, y) = (x as f64, y as f64);
            let parts = [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)];
            let sum: f64 = parts.iter().map(|(a, b)| at(x + a, y + b)).sum();
            gray.push((sum / 4.0) as u8);
        }
    }
    gray
}

fn read(gray: &[u8], (width, height): (usize, usize)) -> Vec<String> {
    let found = find(gray, width, height, width);
    found.into_iter().map(|c| c.text).collect()
}

/// The same numbers each time
fn noise() -> impl FnMut(i32) -> i32 {
    let mut state = 0x2545_f491_u32;
    move |most| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state % (2 * most as u32 + 1)) as i32 - most
    }
}

/// Each pixel is the average of those around it.
fn blurred(gray: &[u8], (width, height): (usize, usize), far: usize) -> Vec<u8> {
    let at = |x: usize, y: usize| {
        let (mut sum, mut count) = (0, 0);
        for y in y.saturating_sub(far)..(y + far + 1).min(height) {
            for x in x.saturating_sub(far)..(x + far + 1).min(width) {
                sum += u32::from(gray[y * width + x]);
                count += 1;
            }
        }
        (sum / count) as u8
    };
    let all = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    all.map(|(x, y)| at(x, y)).collect()
}

#[test]
fn where_it_is() {
    let gray = paint(TEXT.as_bytes(), LOOK);
    let found = find(&gray, 640, 480, 640);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].text, TEXT);
    let half = squares(TEXT.as_bytes()).0 as f32 * 7.0 / 2.0;
    let expected = [(-half, -half), (half, -half), (half, half), (-half, half)];
    for (is, (x, y)) in found[0].corners.iter().zip(expected) {
        let far = (is.0 - 320.0 - x).abs().max((is.1 - 240.0 - y).abs());
        assert!(far <= 14.0, "{:?}", found[0].corners);
    }
}

#[test]
fn turned() {
    for angle in [10.0, 45.0, 90.0, 200.0, 300.0] {
        let gray = paint(TEXT.as_bytes(), Look { angle, ..LOOK });
        assert_eq!(read(&gray, LOOK.size), [TEXT], "{angle}");
    }
}

#[test]
fn small_and_large() {
    for (square, size) in [(3.0, (640, 480)), (12.0, (1280, 720)), (9.0, (1920, 1080))] {
        let look = Look {
            square,
            size,
            ..LOOK
        };
        let gray = paint(TEXT.as_bytes(), look);
        let found = find(&gray, size.0, size.1, size.0);
        assert_eq!(found.len(), 1, "{size:?}");
        assert_eq!(found[0].text, TEXT);
        // Where it is doesn't depend on how large we have made it.
        let (x, y) = found[0].middle();
        let far = (x - size.0 as f32 / 2.0).hypot(y - size.1 as f32 / 2.0);
        assert!(far < 24.0, "{far} {size:?}");
    }
}

#[test]
fn light_on_dark() {
    let look = Look {
        dark: 230.0,
        light: 20.0,
        ..LOOK
    };
    assert_eq!(read(&paint(TEXT.as_bytes(), look), LOOK.size), [TEXT]);
}

#[test]
fn blurry_and_noisy() {
    let gray = paint(TEXT.as_bytes(), LOOK);
    assert_eq!(read(&blurred(&gray, LOOK.size, 2), LOOK.size), [TEXT]);
    let mut noise = noise();
    let noisy = gray.iter().map(|p| i32::from(*p) + noise(24));
    let noisy: Vec<u8> = noisy.map(|p| p.clamp(0, 255) as u8).collect();
    assert_eq!(read(&noisy, LOOK.size), [TEXT]);
}

#[test]
fn a_part_of_a_picture() {
    let gray = paint(TEXT.as_bytes(), LOOK);
    // Without 100 columns on the left, and 40 rows at the top
    let found = find(&gray[40 * 640 + 100..], 500, 400, 640);
    assert_eq!(found.len(), 1);
    let (x, y) = found[0].middle();
    assert!((x - 220.0).hypot(y - 200.0) < 14.0, "{x} {y}");
}

#[test]
fn pictures_without_any() {
    let none: [String; 0] = [];
    assert_eq!(read(&[200; 640 * 480], LOOK.size), none);
    let slope: Vec<u8> = (0..640 * 480)
        .map(|i| (i % 640 * 255 / 640) as u8)
        .collect();
    assert_eq!(read(&slope, LOOK.size), none);
    let mut noise = noise();
    let noise: Vec<u8> = (0..320 * 240).map(|_| (noise(127) + 127) as u8).collect();
    assert_eq!(read(&noise, (320, 240)), none);
    // Nothing at all, or less than it should be
    assert!(find(&[], 0, 0, 0).is_empty());
    assert!(find(&[0; 100], 10, 10, 10).is_empty());
    assert!(find(&[0; 1000], 100, 100, 100).is_empty());
    assert!(find(&[0; 10_000], 100, 100, 50).is_empty());
}

#[test]
fn only_text() {
    let gray = paint(&[0xff, 0xfe, 0x80, 0xc0, 0x12, 0xff], LOOK);
    assert!(find(&gray, 640, 480, 640).is_empty());
    let gray = paint("Grüße 👋".as_bytes(), LOOK);
    assert_eq!(read(&gray, LOOK.size), ["Grüße 👋"]);
    assert!(is_text("a\r\n\tb") && is_text(&"a".repeat(LONGEST)));
    assert!(!is_text("") && !is_text("\u{1b}_B"));
    assert!(!is_text(&"a".repeat(LONGEST + 1)));
}
