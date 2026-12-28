//! A picture that moves instead of a camera, for tests, and to see the app without one.

use std::time::{Duration, Instant};

use super::{Backend, Camera, Facing, Feed, Wish};
use crate::frame::Frame;

/// Between two pictures
const STEP: Duration = Duration::from_millis(33);

pub struct Pattern;

struct Moving {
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
            camera("front", "Front Camera", Facing::Front),
            camera("back", "Back Camera", Facing::Back),
        ])
    }

    fn open(&self, camera: &Camera, wish: Wish) -> Result<Box<dyn Feed>, String> {
        let (width, height) = (wish.size.0 as usize, wish.size.1 as usize);
        Ok(Box::new(Moving {
            // The one at the front of most phones is worse.
            size: match camera.facing {
                Facing::Front => (width / 2, height / 2),
                _ => (width, height),
            },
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
        Ok(Some(picture(self.size, f64::from(self.count) / 30.0)))
    }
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
        let cameras = Pattern.list().unwrap();
        let wish = Wish { size: (64, 48) };
        let mut feed = Pattern.open(&cameras[1], wish).unwrap();
        let frame = feed.next().unwrap().unwrap();
        assert_eq!((frame.width, frame.height), (64, 48));
    }
}
