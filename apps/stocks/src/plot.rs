//! Charts, as pictures with a line. Their colors can be seen on dark and light.

use std::collections::{HashMap, HashSet};

use byo::Prop;
use byo_kit::icons::Picture;
use byo_kit::out::{Image, SharedOut};
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform,
};

/// No picture is wider or higher than this.
const MOST: f64 = 2400.0;

pub type Color = [u8; 3];

pub const GREEN: Color = [48, 164, 84];
pub const RED: Color = [224, 72, 64];
pub const GRAY: Color = [128, 128, 128];

/// How large the view for a picture is, and how many pixels of the screen one of it is
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}

/// All that a picture depends on
#[derive(Debug, Clone, PartialEq)]
pub struct Chart {
    pub values: Vec<f64>,
    pub size: Size,
    pub color: Color,
    /// With lines in the background, for a large one
    pub has_grid: bool,
}

/// The lowest and the highest value, with some space if all are the same
pub fn bounds(values: &[f64]) -> (f64, f64) {
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if high > low {
        return (low, high);
    }
    let some = (high.abs() * 0.01).max(1e-9);
    (low - some, high + some)
}

/// Which of `count` values is at a place, with `share` of the width on its left
pub fn nearest(count: usize, share: f64) -> usize {
    let last = count.saturating_sub(1);
    (share.clamp(0.0, 1.0) * last as f64).round() as usize
}

fn paint(color: Color, alpha: u8) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color[0], color[1], color[2], alpha);
    paint
}

/// A line through the points. With `bottom`, it is what is between them and that.
fn path_of(points: &[(f32, f32)], bottom: Option<f32>) -> Option<Path> {
    let (first, last) = (points.first()?, points.last()?);
    let mut path = PathBuilder::new();
    path.move_to(first.0, first.1);
    for (x, y) in &points[1..] {
        path.line_to(*x, *y);
    }
    if let Some(bottom) = bottom {
        path.line_to(last.0, bottom);
        path.line_to(first.0, bottom);
        path.close();
    }
    path.finish()
}

fn draw_grid(pixmap: &mut Pixmap, line: f32) {
    let (width, height) = (pixmap.width() as f32, pixmap.height() as f32);
    let paint = paint(GRAY, 56);
    // At the top, in the middle and at the bottom, where the numbers next to it are
    for share in [0.0, 0.5, 1.0] {
        let y = ((height - line) * share).round();
        if let Some(rect) = Rect::from_xywh(0.0, y, width, line) {
            pixmap.fill_rect(rect, &paint, Transform::identity(), None);
        }
    }
}

/// `None` if there is nothing to see
pub fn draw(chart: &Chart) -> Option<Picture> {
    // A single one is no line.
    if chart.values.len() < 2 {
        return None;
    }
    let size = chart.size;
    let scale = size.scale.clamp(1.0, 2.0);
    let scale = scale.min(MOST / size.width.max(size.height).max(1.0));
    let to = |length: f64| (length * scale).round() as u32;
    // Nothing is there if it is too small.
    let mut pixmap = Pixmap::new(to(size.width), to(size.height))?;
    let (width, height) = (pixmap.width() as f32, pixmap.height() as f32);
    let scale = scale as f32;
    let thick = 1.5 * scale;
    if chart.has_grid {
        draw_grid(&mut pixmap, scale.round());
    }
    let (low, high) = bounds(&chart.values);
    let step = width / (chart.values.len() - 1) as f32;
    let points = chart.values.iter().enumerate();
    let points: Vec<_> = points
        .map(|(i, value)| {
            let share = ((value - low) / (high - low)) as f32;
            // All of the line can be seen, also at the top and the bottom.
            let y = thick / 2.0 + (height - thick) * (1.0 - share);
            (step * i as f32, y)
        })
        .collect();
    if chart.has_grid
        && let Some(path) = path_of(&points, Some(height))
    {
        let (paint, rule) = (paint(chart.color, 36), FillRule::Winding);
        pixmap.fill_path(&path, &paint, rule, Transform::identity(), None);
    }
    if let Some(path) = path_of(&points, None) {
        let stroke = Stroke {
            width: thick,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        let paint = paint(chart.color, 255);
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
    Some(Picture {
        width: pixmap.width(),
        height: pixmap.height(),
        rgba: pixmap.take_demultiplied(),
    })
}

/// The pictures that the compositor has for us
#[derive(Default)]
pub struct Pictures {
    /// By what they are for
    sent: HashMap<String, (Chart, Image)>,
    /// Those that were shown since the last `sweep`
    used: HashSet<String>,
    /// Those that nothing shows any more, once the next commands are there
    old: Vec<Image>,
}

impl Pictures {
    /// Have this picture for something. Returns what a view needs to show it.
    pub fn put(&mut self, place: &str, chart: Chart, out: &SharedOut) -> Option<Prop> {
        if let Some((sent, image)) = self.sent.get(place)
            && *sent == chart
        {
            self.used.insert(place.to_owned());
            return Some(image.prop("background-image"));
        }
        let picture = draw(&chart)?;
        let image = out.lock().upload(&picture);
        let prop = image.prop("background-image");
        self.used.insert(place.to_owned());
        let old = self.sent.insert(place.to_owned(), (chart, image));
        self.old.extend(old.map(|(_, image)| image));
        Some(prop)
    }

    /// The commands are sent, so the compositor can forget all that wasn't used for them.
    pub fn sweep(&mut self, out: &SharedOut) {
        let used = std::mem::take(&mut self.used);
        let gone = self.sent.extract_if(|place, _| !used.contains(place));
        self.old.extend(gone.map(|(_, (_, image))| image));
        for image in self.old.drain(..) {
            out.lock().forget(image);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::out::test_out;

    fn chart(values: &[f64], has_grid: bool) -> Chart {
        Chart {
            values: values.to_vec(),
            size: Size {
                width: 60.0,
                height: 20.0,
                scale: 2.0,
            },
            color: RED,
            has_grid,
        }
    }

    #[test]
    fn a_line() {
        let picture = draw(&chart(&[5.0, 5.0, 5.0], true)).unwrap();
        assert_eq!((picture.width, picture.height), (120, 40));
        let at = |x: usize, y: usize| &picture.rgba[(y * 120 + x) * 4..][..4];
        // All the same is in the middle.
        assert_eq!(at(30, 20), [RED[0], RED[1], RED[2], 255]);
        assert_eq!(at(30, 30)[3], 36, "below it");
        assert_eq!(at(30, 10)[3], 0, "above it");
        assert_eq!(draw(&chart(&[5.0], true)), None);
        assert_eq!(bounds(&[2.0, 1.0, 3.0]), (1.0, 3.0));
        assert_eq!([0.0, 0.49, 2.0].map(|s| nearest(11, s)), [0, 5, 10]);
        assert_eq!(nearest(0, 0.5), 0);
    }

    #[test]
    fn only_new_pictures_are_sent() {
        let (out, take) = test_out();
        let mut pictures = Pictures::default();
        let first = pictures.put("a", chart(&[1.0, 2.0], false), &out);
        assert!(first.is_some() && take().contains("i=1,"));
        pictures.sweep(&out);
        assert_eq!(pictures.put("a", chart(&[1.0, 2.0], false), &out), first);
        pictures.sweep(&out);
        assert_eq!(take(), "");
        assert_ne!(pictures.put("a", chart(&[2.0, 1.0], false), &out), first);
        pictures.sweep(&out);
        assert!(take().contains("a=d,d=I,i=1,"));
        // Nothing shows it any more.
        pictures.sweep(&out);
        assert!(take().contains("a=d,d=I,i=2,"));
    }
}
