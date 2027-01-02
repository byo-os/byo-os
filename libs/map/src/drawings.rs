//! Lines and areas that an app puts on the map, such as a way or how far something goes.
//!
//! With a GPU, they are a part of its picture, see [`crate::gpu`]. Without one, they are a picture of their own in front of
//! the map, which moves and grows with it. It is drawn again once it isn't enough any more, or when the map rests.

use byo_kit::icons::Picture;
use byo_kit::out::{Image, SharedOut, val};
use byo_kit::page::Page;
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, StrokeDash, Transform,
};

use crate::canvas::place;
use crate::geo::{Camera, Place, Point};
use crate::ids::Ids;

/// The view that it is in
const VIEW: &str = "drawings";
const PICTURE: &str = "drawings-picture";
/// How much there is around the window, as a share of it
const AROUND: f64 = 0.25;
/// More pixels than this take too long.
const MOST: f64 = 8e6;
/// Points that are closer than this to the last one are left out, in pixels.
const CLOSE: f64 = 0.5;
/// How many corners a circle has
const CORNERS: u32 = 96;
/// How long a dash is between its round ends, and then the gap to the next one, as so many times the width
pub const DASH: [f64; 2] = [1.5, 2.5];
/// About how long the way around the earth is, in meters
const EARTH: f64 = 40_075_016.7;

type At = (f64, f64);

#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    /// Without jumps at the date line, so some may be outside of the world
    pub points: Vec<Point>,
    /// What is between the points is filled, with so much of the color, from 0 to 1. Otherwise, it is only a line.
    pub fill: Option<f32>,
    pub color: [u8; 3],
    /// That of the line in pixels, which can be 0
    pub width: f64,
    pub is_dashed: bool,
}

/// The points of a line, where each is as close to the last one as it can be
pub fn line(places: &[Place]) -> Vec<Point> {
    let mut last: Option<f64> = None;
    let point = |place: &Place| {
        let mut point = place.point();
        if let Some(last) = last {
            point.x += (last - point.x).round();
        }
        last = Some(point.x);
        point
    };
    places.iter().map(point).collect()
}

/// A circle around a place, with a radius in meters
pub fn circle(middle: Place, radius: f64) -> Vec<Point> {
    let at = middle.point();
    // The map is larger further away from the equator.
    let radius = radius / EARTH / middle.lat.to_radians().cos().max(0.01);
    let corner = |i: u32| {
        let (sin, cos) = (f64::from(i) / f64::from(CORNERS) * std::f64::consts::TAU).sin_cos();
        Point {
            x: at.x + cos * radius,
            y: at.y + sin * radius,
        }
    };
    (0..CORNERS).map(corner).collect()
}

/// A part of the window, or of what is around it: left, top, right and bottom
type Rect = [f64; 4];

/// What is left of an area in a rectangle, one side after the other (Sutherland and Hodgman)
fn clip_area(points: &[At], [left, top, right, bottom]: Rect) -> Vec<At> {
    // How far something is on the inner side
    let sides: [&dyn Fn(At) -> f64; 4] =
        [&|p| p.0 - left, &|p| right - p.0, &|p| p.1 - top, &|p| {
            bottom - p.1
        }];
    let mut all = points.to_vec();
    for inside in sides {
        let mut next = Vec::with_capacity(all.len() + 4);
        for (i, to) in all.iter().enumerate() {
            let from = all[(i + all.len() - 1) % all.len()];
            let (a, b) = (inside(from), inside(*to));
            if (a < 0.0) != (b < 0.0) {
                next.push(between(from, *to, a / (a - b)));
            }
            if b >= 0.0 {
                next.push(*to);
            }
        }
        all = next;
    }
    all
}

fn between(from: At, to: At, share: f64) -> At {
    (
        from.0 + (to.0 - from.0) * share,
        from.1 + (to.1 - from.1) * share,
    )
}

/// The part of a straight line that is in a rectangle, as shares of it
fn clip_line(from: At, to: At, [left, top, right, bottom]: Rect) -> Option<(f64, f64)> {
    let (mut start, mut end) = (0.0_f64, 1.0_f64);
    let (x, y) = (to.0 - from.0, to.1 - from.1);
    let sides = [
        (-x, from.0 - left),
        (x, right - from.0),
        (-y, from.1 - top),
        (y, bottom - from.1),
    ];
    for (by, space) in sides {
        if by == 0.0 {
            if space < 0.0 {
                return None;
            }
        } else if by < 0.0 {
            start = start.max(space / by);
        } else {
            end = end.min(space / by);
        }
    }
    (start <= end).then_some((start, end))
}

/// The same for all of a line. Each part has how far it is from the start of the line.
fn clip_lines(points: &[At], rect: Rect) -> Vec<(f64, Vec<At>)> {
    let mut parts: Vec<(f64, Vec<At>)> = Vec::new();
    let mut goes_on = false;
    let mut way = 0.0;
    for pair in points.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let length = (to.0 - from.0).hypot(to.1 - from.1);
        if let Some((start, end)) = clip_line(from, to, rect) {
            match parts.last_mut().filter(|_| goes_on && start == 0.0) {
                Some((_, part)) => part.push(between(from, to, end)),
                None => {
                    let part = vec![between(from, to, start), between(from, to, end)];
                    parts.push((way + start * length, part));
                }
            }
            goes_on = end == 1.0;
        } else {
            goes_on = false;
        }
        way += length;
    }
    parts
}

fn bounds(all: impl Iterator<Item = (At, f64)>) -> Option<Rect> {
    all.fold(None, |rect, ((x, y), more)| {
        let own = [x - more, y - more, x + more, y + more];
        Some(rect.map_or(own, |r: Rect| {
            [
                r[0].min(own[0]),
                r[1].min(own[1]),
                r[2].max(own[2]),
                r[3].max(own[3]),
            ]
        }))
    })
}

fn path(points: &[At], is_closed: bool, to: impl Fn(At) -> (f32, f32)) -> Option<Path> {
    let mut path = PathBuilder::new();
    let (first, rest) = points.split_first()?;
    let at = to(*first);
    path.move_to(at.0, at.1);
    for point in rest {
        let at = to(*point);
        path.line_to(at.0, at.1);
    }
    if is_closed {
        path.close();
    }
    path.finish()
}

/// What is on the screen: for which camera and window, and where that is
struct Shown {
    camera: Camera,
    size: At,
    scale: f64,
    /// It is empty if there is nothing to see.
    rect: Rect,
    image: Option<Image>,
    placed: (f64, At),
}

#[derive(Default)]
pub struct Drawings {
    ids: Ids,
    all: Vec<Drawing>,
    /// They are other ones than in the picture.
    is_new: bool,
    shown: Option<Shown>,
}

/// The pixels for a part of the window, where one of the window is `scale` of them
fn draw(all: &[Drawing], camera: &Camera, size: At, rect: Rect, scale: f64) -> Option<Picture> {
    let [left, top, right, bottom] = rect;
    let side = |from: f64, to: f64| ((to - from) * scale).ceil().max(1.0) as u32;
    let mut pixels = Pixmap::new(side(left, right), side(top, bottom))?;
    let to = |at: At| {
        (
            ((at.0 - left) * scale) as f32,
            ((at.1 - top) * scale) as f32,
        )
    };
    for drawing in all {
        let points = on_screen(drawing, camera, size);
        let [r, g, b] = drawing.color;
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        let more = drawing.width + 8.0;
        let around = [left - more, top - more, right + more, bottom + more];
        let is_closed = drawing.fill.is_some();
        let parts = match is_closed {
            true => vec![(0.0, clip_area(&points, around))],
            false => clip_lines(&points, around),
        };
        for (start, part) in parts {
            let Some(path) = path(&part, is_closed, to) else {
                continue;
            };
            if let Some(share) = drawing.fill {
                paint.set_color_rgba8(r, g, b, (share.clamp(0.0, 1.0) * 255.0).round() as u8);
                let rule = FillRule::EvenOdd;
                pixels.fill_path(&path, &paint, rule, Transform::identity(), None);
            }
            if drawing.width <= 0.0 {
                continue;
            }
            paint.set_color_rgba8(r, g, b, 255);
            let wide = drawing.width * scale;
            let dash = drawing.is_dashed.then(|| {
                let parts = DASH.map(|d| (d * wide) as f32).to_vec();
                StrokeDash::new(parts, (start * scale) as f32)
            });
            let stroke = Stroke {
                width: wide as f32,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                dash: dash.flatten(),
                ..Stroke::default()
            };
            pixels.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }
    Some(Picture {
        width: pixels.width(),
        height: pixels.height(),
        rgba: pixels.take_demultiplied(),
    })
}

/// Its points in pixels of the window, for the copy of the world that is the closest
fn on_screen(drawing: &Drawing, camera: &Camera, size: At) -> Vec<At> {
    let Some(first) = drawing.points.first() else {
        return Vec::new();
    };
    let by = (camera.x - first.x).round();
    let mut all: Vec<At> = Vec::with_capacity(drawing.points.len());
    for (i, point) in drawing.points.iter().enumerate() {
        let x = point.x + by;
        let at = camera.to_screen(Point { x, ..*point }, size);
        let is_near = |last: &At| (at.0 - last.0).abs() + (at.1 - last.1).abs() < CLOSE;
        let is_last = i + 1 == drawing.points.len();
        if is_last || !all.last().is_some_and(is_near) {
            all.push(at);
        }
    }
    all
}

impl Drawings {
    pub fn new(ids: Ids) -> Self {
        Self {
            ids,
            ..Self::default()
        }
    }

    /// Returns whether they are other ones.
    pub fn set(&mut self, all: Vec<Drawing>) -> bool {
        let is_new = self.all != all;
        if is_new {
            self.all = all;
            self.is_new = true;
        }
        is_new
    }

    pub fn all(&self) -> &[Drawing] {
        &self.all
    }

    /// The view that they are in, with what is shown now
    pub fn window(&self, page: &mut Page) {
        let mut props = vec![val("class", "absolute left-0 top-0 w-0 h-0")];
        let placed = self.shown.as_ref().map(|s| s.placed);
        props.extend(placed.into_iter().flat_map(|(scale, at)| place(scale, at)));
        page.put_with("view", &self.ids.of(VIEW), &props, |page| {
            if let Some(shown) = &self.shown {
                self.put_picture(shown, page);
            }
        });
    }

    fn put_picture(&self, shown: &Shown, page: &mut Page) {
        let Some(image) = &shown.image else {
            return;
        };
        let [left, top, right, bottom] = shown.rect;
        let props = [
            val("class", "absolute pointer-events-none"),
            val("left", left.to_string()),
            val("top", top.to_string()),
            val("width", (right - left).to_string()),
            val("height", (bottom - top).to_string()),
            image.prop("background-image"),
        ];
        page.put("view", &self.ids.of(PICTURE), &props);
    }

    /// Without them, as the GPU draws them now. Returns a picture that isn't needed any more.
    pub fn clear(&mut self, page: &mut Page) -> Option<Image> {
        let image = self.shown.take()?.image?;
        page.remove("view", &self.ids.of(PICTURE));
        Some(image)
    }

    /// Returns a picture that isn't needed any more, once `page` was sent. `rests` says that the map doesn't move now.
    pub fn draw(
        &mut self,
        camera: &Camera,
        size: At,
        scale: f64,
        rests: bool,
        out: &SharedOut,
        page: &mut Page,
    ) -> Option<Image> {
        let moved = |shown: &Shown| {
            let corner = shown.camera.to_world((0.0, 0.0), size);
            let by = camera.scale() / shown.camera.scale();
            (by, camera.to_screen(corner, size))
        };
        let is_enough = self.shown.as_ref().is_some_and(|shown| {
            let (by, at) = moved(shown);
            let covers = |at: f64, size: f64| {
                at - AROUND * size * by <= 0.0 && at + (1.0 + AROUND) * size * by >= size
            };
            let is_sharp = by == 1.0 || !rests && (0.6..1.7).contains(&by);
            (shown.size, shown.scale) == (size, scale)
                && is_sharp
                && covers(at.0, size.0)
                && covers(at.1, size.1)
        });
        let mut old = None;
        if self.is_new || !is_enough && !self.all.is_empty() {
            self.is_new = false;
            let was = self.shown.take();
            let shown = self.picture(camera, size, scale, out);
            if was.as_ref().is_some_and(|w| w.image.is_some()) && shown.image.is_none() {
                page.remove("view", &self.ids.of(PICTURE));
            }
            old = was.and_then(|w| w.image);
            if shown.image.is_some() {
                page.patch_with("view", &self.ids.of(VIEW), |page| {
                    self.put_picture(&shown, page);
                });
            }
            self.shown = Some(shown);
        }
        if let Some(shown) = self.shown.as_mut().filter(|s| s.image.is_some()) {
            let (by, at) = moved(shown);
            // It has to be exact, or it would be blurred.
            let at = match by == 1.0 {
                true => (round(at.0, scale), round(at.1, scale)),
                false => at,
            };
            if shown.placed != (by, at) {
                shown.placed = (by, at);
                page.patch("view", &self.ids.of(VIEW), &place(by, at));
            }
        }
        old
    }

    fn picture(&self, camera: &Camera, size: At, scale: f64, out: &SharedOut) -> Shown {
        let around = [
            -AROUND * size.0,
            -AROUND * size.1,
            (1.0 + AROUND) * size.0,
            (1.0 + AROUND) * size.1,
        ];
        // Only as large as what is there
        let corners = self.all.iter().flat_map(|drawing| {
            let more = drawing.width / 2.0 + 2.0;
            let points = on_screen(drawing, camera, size);
            points.into_iter().map(move |at| (at, more))
        });
        let rect = bounds(corners).map_or([0.0; 4], |r| {
            [
                r[0].max(around[0]).floor(),
                r[1].max(around[1]).floor(),
                r[2].min(around[2]).ceil(),
                r[3].min(around[3]).ceil(),
            ]
        });
        let (width, height) = (rect[2] - rect[0], rect[3] - rect[1]);
        let picture = (width > 0.0 && height > 0.0).then(|| {
            let fine = scale.min((MOST / (width * height)).sqrt());
            draw(&self.all, camera, size, rect, fine)
        });
        Shown {
            camera: *camera,
            size,
            scale,
            rect,
            image: picture.flatten().map(|p| out.lock().upload(&p)),
            placed: (1.0, (0.0, 0.0)),
        }
    }
}

/// To whole pixels of the screen
fn round(at: f64, scale: f64) -> f64 {
    (at * scale).round() / scale
}

#[cfg(test)]
mod tests {
    use byo_kit::out::test_out;

    use super::*;

    const SIZE: At = (400.0, 200.0);

    fn place_at(lat: f64, lon: f64) -> Place {
        Place::new(lat, lon).unwrap()
    }

    fn camera(zoom: f64) -> Camera {
        Camera::at(place_at(0.0, 0.0), zoom)
    }

    fn area(points: Vec<Point>) -> Drawing {
        Drawing {
            points,
            fill: Some(0.5),
            color: [255, 0, 0],
            width: 2.0,
            is_dashed: false,
        }
    }

    fn pixel(picture: &Picture, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * picture.width + x) * 4) as usize;
        picture.rgba[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn across_the_date_line() {
        let line = line(&[place_at(0.0, 179.0), place_at(0.0, -179.0)]);
        assert!((line[1].x - line[0].x - 2.0 / 360.0).abs() < 1e-9);
    }

    #[test]
    fn a_circle_in_meters() {
        for lat in [0.0, 60.0] {
            let camera = Camera::at(place_at(lat, 10.0), 12.0);
            let circle = circle(place_at(lat, 10.0), 1000.0);
            let at = camera.to_screen(circle[0], SIZE);
            let radius = at.0 - SIZE.0 / 2.0;
            assert!((radius * camera.meters() - 1000.0).abs() < 2.0, "{radius}");
        }
    }

    #[test]
    fn only_what_is_near() {
        let rect = [0.0, 0.0, 10.0, 10.0];
        let square = [(-1e7, -1e7), (1e7, -1e7), (1e7, 1e7), (-1e7, 1e7)];
        let clipped = clip_area(&square, rect);
        assert_eq!(bounds(clipped.iter().map(|p| (*p, 0.0))), Some(rect));
        assert!(clip_area(&[(20.0, 0.0), (30.0, 0.0), (30.0, 5.0)], rect).is_empty());
        // It goes out, and comes back.
        let line = [(5.0, 5.0), (25.0, 5.0), (25.0, 8.0), (5.0, 8.0)];
        let parts = clip_lines(&line, rect);
        let expected = [
            (0.0, vec![(5.0, 5.0), (10.0, 5.0)]),
            (38.0, vec![(10.0, 8.0), (5.0, 8.0)]),
        ];
        assert_eq!(parts, expected);
    }

    #[test]
    fn pixels() {
        let circle = area(circle(place_at(0.0, 0.0), 1000.0));
        let camera = camera(12.0);
        let rect = [0.0, 0.0, 400.0, 200.0];
        let picture = draw(&[circle], &camera, SIZE, rect, 2.0).unwrap();
        assert_eq!((picture.width, picture.height), (800, 400));
        assert_eq!(pixel(&picture, 400, 200), [255, 0, 0, 128]);
        assert_eq!(pixel(&picture, 2, 2)[3], 0);
        let edge = 400 + (1000.0 / camera.meters() * 2.0) as u32;
        assert_eq!(pixel(&picture, edge, 200)[3], 255, "the line is solid");
    }

    #[test]
    fn dashes() {
        let line = Drawing {
            points: line(&[place_at(0.0, -1.0), place_at(0.0, 1.0)]),
            fill: None,
            color: [0, 0, 255],
            width: 4.0,
            is_dashed: true,
        };
        let rect = [0.0, 0.0, 400.0, 200.0];
        let picture = draw(&[line], &camera(12.0), SIZE, rect, 1.0).unwrap();
        let along = (100..300).filter(|x| pixel(&picture, *x, 100)[3] > 128);
        let share = along.count() as f64 / 200.0;
        assert!((0.55..0.7).contains(&share), "{share}");
    }

    #[test]
    fn it_moves_with_the_map() {
        let (out, take) = test_out();
        let mut drawings = Drawings::new(Ids::new("m1-"));
        drawings.set(vec![area(circle(place_at(0.0, 0.0), 1000.0))]);
        let mut draw = |camera: &Camera, rests| {
            let mut page = Page::new(());
            let old = drawings.draw(camera, SIZE, 1.0, rests, &out, &mut page);
            page.send(&out);
            (old.is_some(), take())
        };
        let (_, sent) = draw(&camera(12.0), true);
        assert!(sent.contains("+view m1-drawings-picture"), "{sent}");
        let (is_other, sent) = draw(&camera(12.0).moved((20.0, 0.0)), false);
        assert!(!is_other, "it is only moved");
        assert!(sent.contains("translate-x=20.00"), "{sent}");
        let (is_other, _) = draw(&camera(12.3), false);
        assert!(!is_other);
        assert!(draw(&camera(12.3), true).0, "it is sharp again");
        assert!(draw(&camera(12.3).moved((300.0, 0.0)), false).0);
        drawings.set(Vec::new());
        let mut page = Page::new(());
        let old = drawings.draw(&camera(12.0), SIZE, 1.0, true, &out, &mut page);
        page.send(&out);
        assert!(old.is_some() && take().contains("-view m1-drawings-picture"));
    }
}
