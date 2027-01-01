//! A picture that moves instead of a camera, for tests, and to see the app without one. It can also be a picture of a file, such as
//! one with a code.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{Backend, Camera, Facing, Feed, Wish};
use crate::frame::Frame;

/// Between two pictures
const STEP: Duration = Duration::from_millis(33);

#[derive(Default)]
pub struct Pattern {
    /// The picture to show
    pub path: Option<PathBuf>,
}

struct Moving {
    /// The one that is always there instead
    still: Option<Frame>,
    size: (usize, usize),
    start: Instant,
    count: u32,
}

impl Backend for Pattern {
    fn name(&self) -> &'static str {
        "pattern"
    }

    fn list(&self) -> Result<Vec<Camera>, String> {
        let camera = |id: &str, name: &str, facing| Camera {
            id: id.to_owned(),
            name: name.to_owned(),
            facing,
            turn: 0,
            device: String::new(),
        };
        Ok(vec![
            // Not translated, as it is only for tests
            camera("front", "Front Camera", Facing::Front),
            camera("back", "Back Camera", Facing::Back),
        ])
    }

    fn open(&self, camera: &Camera, wish: Wish) -> Result<Box<dyn Feed>, String> {
        let (width, height) = (wish.size.0 as usize, wish.size.1 as usize);
        // The one at the front of most phones is worse.
        let size = match camera.facing {
            Facing::Front => (width / 2, height / 2),
            _ => (width, height),
        };
        let still = self.path.as_deref().map(|path| still(path, size));
        Ok(Box::new(Moving {
            still: still.transpose()?,
            size,
            start: Instant::now(),
            count: 0,
        }))
    }
}

impl Feed for Moving {
    fn next(&mut self) -> Result<Option<Frame>, String> {
        self.count += 1;
        let due = self.start + STEP * self.count;
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        if let Some(still) = &self.still {
            return Ok(Some(still.clone()));
        }
        Ok(Some(picture(self.size, f64::from(self.count) / 30.0)))
    }
}

/// The picture of a file, as large as it fits, on gray
fn still(path: &Path, (width, height): (usize, usize)) -> Result<Frame, String> {
    let picture = image::open(path).map_err(|e| format!("The picture can’t be read: {e}"))?;
    let filter = image::imageops::FilterType::Triangle;
    let picture = picture
        .resize(width as u32, height as u32, filter)
        .to_rgba8();
    let (own_width, own_height) = (picture.width() as usize, picture.height() as usize);
    let (left, top) = (
        width.saturating_sub(own_width) / 2,
        height.saturating_sub(own_height) / 2,
    );
    let mut rgb = vec![128; width * height * 3];
    for (x, y, pixel) in picture.enumerate_pixels() {
        let at = ((top + y as usize) * width + left + x as usize) * 3;
        let [r, g, b, a] = pixel.0.map(u32::from);
        // What one sees through is white, as codes are often drawn like that.
        let on_white = [r, g, b].map(|c| ((c * a + 255 * (255 - a)) / 255) as u8);
        rgb[at..at + 3].copy_from_slice(&on_white);
    }
    Frame::from_rgb(&rgb, (width, height)).ok_or_else(|| "The picture is empty.".to_owned())
}

/// Hills below an evening sky, with the sun going from the left to the right. One can see which side is which.
fn picture((width, height): (usize, usize), seconds: f64) -> Frame {
    let mut frame = Frame::empty(width, height, true);
    let (width, height) = (frame.width, frame.height);
    let side = height as f64;
    let sun_x = (seconds / 12.0).fract() * width as f64;
    let sun = (
        sun_x,
        side * (0.45 - 0.2 * (sun_x / width as f64 * 3.1).sin()),
    );
    let radius = side * 0.07;
    let hill = |x: f64, wave: f64, high: f64| {
        let at = x / side * wave;
        side * (high - 0.06 * at.sin() - 0.03 * (at * 2.3 + 1.0).sin())
    };
    let far: Vec<f64> = (0..width).map(|x| hill(x as f64, 3.0, 0.68)).collect();
    let near: Vec<f64> = (0..width)
        .map(|x| hill(x as f64 + side, 4.0, 0.84))
        .collect();
    let [ys, us, vs] = frame.planes_mut();
    for (row, line) in ys.chunks_exact_mut(width).enumerate() {
        let y = row as f64;
        let down = y / side;
        let sky = [
            205.0 - 60.0 * down,
            140.0 - 45.0 * down,
            112.0 + 50.0 * down,
        ];
        for (x, bright) in line.iter_mut().enumerate() {
            let is_sun = (x as f64 - sun.0).hypot(y - sun.1) < radius;
            let color = match () {
                () if y > near[x] => [58.0, 118.0, 116.0],
                () if y > far[x] => [96.0, 126.0, 124.0],
                () if is_sun => [240.0, 96.0, 146.0],
                () => sky,
            };
            *bright = color[0] as u8;
            if row % 2 == 0 && x % 2 == 0 {
                let at = row / 2 * (width / 2) + x / 2;
                (us[at], vs[at]) = (color[1] as u8, color[2] as u8);
            }
        }
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_moves() {
        let first = picture((160, 90), 0.0);
        assert_eq!((first.width, first.height), (160, 90));
        assert_ne!(first, picture((160, 90), 3.0));
        let cameras = Pattern::default().list().unwrap();
        let wish = Wish { size: (64, 48) };
        let mut feed = Pattern::default().open(&cameras[1], wish).unwrap();
        let frame = feed.next().unwrap().unwrap();
        assert_eq!((frame.width, frame.height), (64, 48));
    }

    #[test]
    fn one_of_a_file() {
        let name = format!("byo-cameras-{}.png", std::process::id());
        let path = std::env::temp_dir().join(name);
        image::RgbImage::from_pixel(10, 10, image::Rgb([255; 3]))
            .save(&path)
            .unwrap();
        let pattern = Pattern {
            path: Some(path.clone()),
        };
        let cameras = pattern.list().unwrap();
        let wish = Wish { size: (64, 48) };
        let frame = pattern.open(&cameras[1], wish).unwrap().next();
        std::fs::remove_file(&path).unwrap();
        let frame = frame.unwrap().unwrap();
        // White in the middle, and gray next to it
        let ys = frame.planes()[0];
        assert_eq!((ys[24 * 64 + 32], ys[24 * 64 + 2]), (255, 128));
        assert!(pattern.open(&cameras[1], wish).is_err());
    }
}
