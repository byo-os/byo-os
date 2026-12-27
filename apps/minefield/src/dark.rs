//! The pictures of Nudge in the dark. They are made for a light window, so everything below the numbers, mines
//! and flags gets dark here, and those get brighter where they are too dark to be seen on that.

use byo_kit::icons::Picture;
use byo_kit::pieces::Files;

/// How bright the brightest part of what is below gets, from 0 to 1. Closed cells stick out.
const CLOSED: f32 = 0.5;
const OPEN: f32 = 0.19;
const PANEL: f32 = 0.26;
const WELL: f32 = 0.24;

/// The picture for a name such as `tile-3` or `face-oh`, or nothing if a part of it isn't there
pub fn draw(files: &Files, name: &str, height: u32) -> Option<Picture> {
    let below = |name: &str, most: f32| {
        let mut picture = files.read(name, height)?;
        dim(&mut picture, most, |_, _| 0.0);
        Some(picture)
    };
    let (kind, rest) = name.split_once('-').unwrap_or((name, ""));
    let (below, parts) = match (kind, rest) {
        ("panel", _) => return below("panel", PANEL),
        ("well", _) => return below("well", WELL),
        ("face", _) => {
            let mut picture = files.read(name, height)?;
            dim(&mut picture, CLOSED, is_of_face);
            return Some(picture);
        }
        ("tile", "") => return below("tile", CLOSED),
        ("tile", "open") => return below("tile-open", OPEN),
        ("tile", "flag" | "question") => (below("tile", CLOSED), vec![rest.to_owned()]),
        ("tile", "question-open") => (below("tile-open", OPEN), vec!["question".to_owned()]),
        ("tile", "mine") => (below("tile-open", OPEN), vec!["mine".to_owned()]),
        ("tile", "mine-wrong") => (
            below("tile-open", OPEN),
            vec!["mine".to_owned(), "cross".to_owned()],
        ),
        ("tile", number) if number.parse::<u8>().is_ok() => {
            (below("tile-open", OPEN), vec![format!("number-{number}")])
        }
        // The one that was hit is red, and the counters are dark already.
        _ => return files.read(name, height),
    };
    let mut all = below?;
    for part in parts {
        let mut part = files.read(&part, height)?;
        part.rgba.chunks_exact_mut(4).for_each(lift);
        put_on(&mut all, &part)?;
    }
    Some(all)
}

fn light(pixel: &[u8]) -> f32 {
    let [r, g, b] = [pixel[0], pixel[1], pixel[2]].map(f32::from);
    (0.299 * r + 0.587 * g + 0.114 * b) / 255.0
}

/// Make it dark, with its edges and shadows as they are. `keeps` says how much of a pixel stays, from 0 to 1,
/// for its place (each from 0 to 1) and its colors.
fn dim(picture: &mut Picture, most: f32, keeps: impl Fn((f32, f32), &[u8]) -> f32) {
    const LEAST: f32 = 0.05;
    // Shadows are darker than that.
    const DARKEST: f32 = 0.45;
    // A bit blue, like the grays of our dark windows
    const TINT: [f32; 3] = [0.93, 0.97, 1.12];
    let (width, height) = (picture.width.max(1), picture.height.max(1));
    for (i, pixel) in picture.rgba.chunks_exact_mut(4).enumerate() {
        let (x, y) = (i as u32 % width, i as u32 / width);
        let place = (
            (x as f32 + 0.5) / width as f32,
            (y as f32 + 0.5) / height as f32,
        );
        let kept = keeps(place, pixel).clamp(0.0, 1.0);
        let part = ((light(pixel) - DARKEST) / (1.0 - DARKEST)).clamp(0.0, 1.0);
        let new = LEAST + (most - LEAST) * part.powf(1.6);
        for (color, tint) in pixel.iter_mut().zip(TINT) {
            let mixed = f32::from(*color) * kept + new * tint * 255.0 * (1.0 - kept);
            *color = mixed.round() as u8;
        }
    }
}

/// How much a pixel belongs to the yellow face, and not to the button that it is on
fn is_of_face((x, y): (f32, f32), pixel: &[u8]) -> f32 {
    // All that is near the middle does, such as the eyes.
    let away = (x - 0.5).hypot(y - 0.485);
    let inside = (0.345 - away) / 0.03;
    let colors = &pixel[..3];
    let strength = colors.iter().max().zip(colors.iter().min());
    let strength = strength.map_or(0.0, |(max, min)| f32::from(max - min));
    inside.max((strength - 70.0) / 60.0)
}

/// Make a dark pixel brighter.
fn lift(pixel: &mut [u8]) {
    let part = (0.55 - light(pixel)).max(0.0) * 1.15;
    for color in &mut pixel[..3] {
        let old = f32::from(*color);
        *color = (old + (255.0 - old) * part).round() as u8;
    }
}

/// Nothing, if they don't have the same size
fn put_on(below: &mut Picture, part: &Picture) -> Option<()> {
    if (below.width, below.height) != (part.width, part.height) {
        return None;
    }
    let pixels = below.rgba.chunks_exact_mut(4);
    for (below, part) in pixels.zip(part.rgba.chunks_exact(4)) {
        let alpha = f32::from(part[3]) / 255.0;
        for i in 0..3 {
            let mixed = f32::from(below[i]) * (1.0 - alpha) + f32::from(part[i]) * alpha;
            below[i] = mixed.round() as u8;
        }
        below[3] = below[3].max(part[3]);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_ones_get_dark() {
        let name = format!("byo-minefield-dark-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(folder.join("16")).unwrap();
        let store = |name: &str, color: [u8; 4]| {
            let picture = Picture {
                width: 16,
                height: 16,
                rgba: color.repeat(16 * 16),
            };
            let path = folder.join(format!("16/{name}.png"));
            std::fs::write(path, picture.to_png().unwrap()).unwrap();
        };
        for name in ["tile", "tile-open", "face-oh", "led-1"] {
            store(name, [230, 240, 255, 255]);
        }
        store("number-7", [30, 30, 40, 255]);
        store("question", [30, 30, 40, 0]);
        let files = Files::of(&folder);
        let at = |name: &str, x: usize, y: usize| {
            let picture = draw(&files, name, 16).expect(name);
            light(&picture.rgba[(y * 16 + x) * 4..])
        };
        let (closed, open) = (at("tile", 8, 8), at("tile-open", 8, 8));
        assert!(open < closed && closed < 0.55, "{open} {closed}");
        assert!(at("tile-7", 8, 8) > open + 0.2);
        // One sees through this one.
        assert_eq!(at("tile-question", 8, 8), closed);
        // The eyes stay white, but not the button around the face.
        assert!(at("face-oh", 8, 8) > 0.9 && at("face-oh", 0, 0) < 0.55);
        assert!(at("led-1", 8, 8) > 0.9, "it stays as it is");
        assert!(draw(&files, "tile-1", 16).is_none());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
