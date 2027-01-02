//! Drawings on top of everything, such as arrows that show someone where to click. They are only to look at: a pointer goes
//! right through them.

use std::collections::BTreeMap;

use byo::Prop;
use byo_acp::mcp::{Outcome, text as said};
use byo_acp::tools::{Access, Level, Scope};
use byo_kit::icons::Picture;
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::{Page, Part};
use byo_kit::{plain, tr};
use serde_json::Value;
use tiny_skia::{LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

use super::see::Frame;
use super::{Input, Work, desk, own, see};

/// In front of all windows and panels (890000), but behind sheets for sharing (899000), menus (900000), and what asks
/// people for something
const ORDER: &str = "892000";
/// The signs are in front of drawings, so nothing can be drawn over how to get rid of them.
const SIGNS: &str = "1600000000";

const MOST_AT_ONCE: usize = 50;
const MOST: usize = 200;
const MOST_POINTS: usize = 5000;
const MOST_TEXT: usize = 500;
/// No picture has more pixels than that.
const LARGEST: f64 = 4_000_000.0;

#[derive(Default)]
pub struct Drawings {
    /// Their pictures, by their IDs
    all: BTreeMap<String, Option<Image>>,
    last: u32,
    is_hidden: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Point {
    x: f64,
    y: f64,
}

#[derive(Debug, Clone, PartialEq)]
enum Shape {
    /// With a head at its end, if `is_arrow`
    Line {
        points: Vec<Point>,
        is_arrow: bool,
        is_round: bool,
    },
    Box {
        from: Point,
        width: f64,
        height: f64,
        /// `highlight` is filled, and the others are only a line
        kind: BoxKind,
    },
    Text {
        at: Point,
        text: String,
    },
    /// A number or so in a circle
    Badge {
        at: Point,
        text: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum BoxKind {
    Rectangle,
    Ellipse,
    Highlight,
}

/// One of them, on the plane of all screens
#[derive(Debug, Clone, PartialEq)]
struct Drawn {
    shape: Shape,
    color: [u8; 3],
    /// Of lines, or how high letters are
    size: f64,
}

/// Names that models like to use
const COLORS: [(&str, [u8; 3]); 10] = [
    ("red", [239, 68, 68]),
    ("orange", [249, 115, 22]),
    ("yellow", [250, 204, 21]),
    ("green", [34, 197, 94]),
    ("blue", [59, 130, 246]),
    ("purple", [139, 92, 246]),
    ("pink", [236, 72, 153]),
    ("white", [255, 255, 255]),
    ("black", [0, 0, 0]),
    ("gray", [113, 113, 122]),
];

fn color(name: Option<&str>) -> Result<[u8; 3], String> {
    let Some(name) = name else {
        return Ok(COLORS[0].1);
    };
    if let Some((_, color)) = COLORS.iter().find(|(n, _)| *n == name) {
        return Ok(*color);
    }
    let hex = name
        .strip_prefix('#')
        .filter(|h| h.len() == 6 && h.is_ascii());
    let number = hex.and_then(|h| u32::from_str_radix(h, 16).ok());
    let number = number.ok_or_else(|| format!("'{name}' isn't a color such as red or #ff0000"))?;
    let [_, r, g, b] = number.to_be_bytes();
    Ok([r, g, b])
}

/// Where the shape is that the agent wants. Places of things are looked up before, as that takes a while.
struct Places<'a> {
    input: &'a Value,
    frame: Frame,
    of_ref: &'a dyn Fn(&str) -> Result<see::Place, String>,
}

impl Places<'_> {
    fn number(&self, name: &str) -> Option<f64> {
        self.input[name]
            .as_f64()
            .filter(|n| n.is_finite() && n.abs() < 1e6)
    }

    fn at(&self, x: f64, y: f64) -> Point {
        let (x, y) = self.frame.place(x, y);
        Point { x, y }
    }

    fn point(&self, x: &str, y: &str, name: &str) -> Result<Point, String> {
        if let Some(name) = self.input[name].as_str() {
            let [x, y, width, height] = (self.of_ref)(name)?;
            let (x, y) = (x + width / 2.0, y + height / 2.0);
            return Ok(Point { x, y });
        }
        match (self.number(x), self.number(y)) {
            (Some(x), Some(y)) => Ok(self.at(x, y)),
            _ => Err(format!("A shape needs '{x}' and '{y}', or '{name}'")),
        }
    }

    fn points(&self) -> Result<Vec<Point>, String> {
        let Some(all) = self.input["points"].as_array() else {
            let from = self.point("x", "y", "ref")?;
            let to = self.point("to_x", "to_y", "to_ref")?;
            return Ok(vec![from, to]);
        };
        let point = |p: &Value| {
            let of = |i: usize| p[i].as_f64().filter(|n| n.is_finite() && n.abs() < 1e6);
            Some(self.at(of(0)?, of(1)?))
        };
        let points: Option<Vec<Point>> = all.iter().take(MOST_POINTS).map(point).collect();
        points
            .filter(|p| p.len() > 1)
            .ok_or_else(|| "'points' has to be a list such as [[10, 20], [30, 40]]".into())
    }

    fn shape(&self) -> Result<Drawn, String> {
        let kind = self.input["shape"].as_str().unwrap_or_default();
        let text = || {
            let text = plain::lines(self.input["text"].as_str().unwrap_or_default(), MOST_TEXT);
            (!text.trim().is_empty())
                .then_some(text)
                .ok_or("'text' is missing")
        };
        let shape = match kind {
            "arrow" | "line" | "freehand" => Shape::Line {
                points: self.points()?,
                is_arrow: kind == "arrow",
                is_round: kind == "freehand",
            },
            "rectangle" | "ellipse" | "highlight" => {
                let kind = match kind {
                    "rectangle" => BoxKind::Rectangle,
                    "ellipse" => BoxKind::Ellipse,
                    _ => BoxKind::Highlight,
                };
                if let Some(name) = self.input["ref"].as_str() {
                    // A bit around it, so that one still sees it
                    let [x, y, width, height] = (self.of_ref)(name)?;
                    let around = if kind == BoxKind::Highlight { 0.0 } else { 6.0 };
                    Shape::Box {
                        from: Point {
                            x: x - around,
                            y: y - around,
                        },
                        width: width + 2.0 * around,
                        height: height + 2.0 * around,
                        kind,
                    }
                } else {
                    let from = self.point("x", "y", "ref")?;
                    let size = |name| self.number(name).filter(|n| *n > 0.0);
                    let (Some(width), Some(height)) = (size("width"), size("height")) else {
                        return Err("It needs 'width' and 'height'".into());
                    };
                    let (width, height) = (width / self.frame.scale, height / self.frame.scale);
                    Shape::Box {
                        from,
                        width,
                        height,
                        kind,
                    }
                }
            }
            "text" => Shape::Text {
                at: self.point("x", "y", "ref")?,
                text: text()?,
            },
            "badge" => Shape::Badge {
                at: self.point("x", "y", "ref")?,
                text: plain::line(&text()?, 4),
            },
            _ => return Err(format!("There is no shape '{kind}'")),
        };
        let usual = if matches!(shape, Shape::Text { .. }) {
            18.0
        } else {
            4.0
        };
        Ok(Drawn {
            shape,
            color: color(self.input["color"].as_str())?,
            size: self.number("size").unwrap_or(usual).clamp(1.0, 120.0),
        })
    }
}

/// The lines of an arrow head, for an arrow that ends so
fn head(points: &[Point], size: f64) -> Option<[Point; 3]> {
    let end = *points.last()?;
    // From a bit before, as the last piece of a curve can go anywhere
    let long = (size * 4.5).max(14.0);
    let far = |p: &&Point| (p.x - end.x).hypot(p.y - end.y) >= long;
    let from = *points.iter().rev().find(far).or_else(|| points.first())?;
    let angle = (end.y - from.y).atan2(end.x - from.x);
    let side = |turn: f64| Point {
        x: end.x - long * (angle + turn).cos(),
        y: end.y - long * (angle + turn).sin(),
    };
    Some([side(0.5), end, side(-0.5)])
}

fn path(points: &[Point], is_round: bool, at: impl Fn(Point) -> (f32, f32)) -> Option<Path> {
    let mut path = PathBuilder::new();
    let first = at(*points.first()?);
    path.move_to(first.0, first.1);
    if is_round && points.len() > 2 {
        for pair in points[1..].windows(2) {
            let (a, b) = (at(pair[0]), at(pair[1]));
            path.quad_to(a.0, a.1, f32::midpoint(a.0, b.0), f32::midpoint(a.1, b.1));
        }
    }
    let rest = if is_round {
        &points[points.len() - 1..]
    } else {
        &points[1..]
    };
    for point in rest {
        let (x, y) = at(*point);
        path.line_to(x, y);
    }
    path.finish()
}

/// Lines as a picture, and where that is: left, top, width and height
fn paint(
    points: &[Point],
    is_arrow: bool,
    is_round: bool,
    drawn: &Drawn,
    density: f64,
) -> Option<(Picture, see::Place, f64)> {
    let size = drawn.size;
    let head = is_arrow.then(|| head(points, size)).flatten();
    let all = || points.iter().chain(head.iter().flatten());
    // For the edge around it, which makes it stand out on anything
    let edge = size + 4.0;
    let least = |of: fn(&Point) -> f64| all().map(of).fold(f64::INFINITY, f64::min) - edge;
    let most = |of: fn(&Point) -> f64| all().map(of).fold(f64::NEG_INFINITY, f64::max) + edge;
    let (x, y) = (least(|p| p.x).floor(), least(|p| p.y).floor());
    let (width, height) = ((most(|p| p.x) - x).ceil(), (most(|p| p.y) - y).ceil());
    let density = density.min((LARGEST / (width * height)).sqrt());
    let pixels = |n: f64| (n * density).round().max(1.0) as u32;
    let mut map = Pixmap::new(pixels(width), pixels(height))?;
    let at = |p: Point| (((p.x - x) * density) as f32, ((p.y - y) * density) as f32);
    let mut lines = vec![path(points, is_round, at)?];
    lines.extend(head.and_then(|h| path(&h, false, at)));
    let [r, g, b] = drawn.color;
    let is_light = u32::from(r) * 3 + u32::from(g) * 6 + u32::from(b) > 1800;
    let around = if is_light {
        [0, 0, 0, 130]
    } else {
        [255, 255, 255, 200]
    };
    for (color, more) in [(around, 2.5), ([r, g, b, 255], 0.0)] {
        let mut paint = Paint::default();
        paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
        let stroke = Stroke {
            width: ((size + more) * density) as f32,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        for line in &lines {
            map.stroke_path(line, &paint, &stroke, Transform::identity(), None);
        }
    }
    let pixels = map.pixels().iter().map(|p| p.demultiply());
    let picture = Picture {
        width: map.width(),
        height: map.height(),
        rgba: pixels
            .flat_map(|p| [p.red(), p.green(), p.blue(), p.alpha()])
            .collect(),
    };
    Some((picture, [x, y, width, height], density))
}

impl Drawings {
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    fn place(at: see::Place) -> [Prop; 4] {
        let [x, y, width, height] = at;
        [
            ("left", x),
            ("top", y),
            ("width", width),
            ("height", height),
        ]
        .map(|(name, n)| val(name, format!("{n:.1}")))
    }

    fn view(&self, class: &str, more: impl IntoIterator<Item = Prop>) -> Vec<Prop> {
        let mut props = vec![
            val("class", format!("absolute pointer-events-none {class}")),
            val("order", ORDER),
        ];
        props.extend(self.is_hidden.then(|| flag("hidden")));
        props.extend(more);
        props
    }

    fn add(&mut self, key: u64, drawn: &Drawn, density: f64, out: &SharedOut) -> Option<String> {
        self.last += 1;
        let id = own(key, &format!("d{}", self.last));
        let [r, g, b] = drawn.color;
        let hex = format!("#{r:02x}{g:02x}{b:02x}");
        let mut image = None;
        let mut page = Page::new(());
        match &drawn.shape {
            Shape::Line {
                points,
                is_arrow,
                is_round,
            } => {
                let (picture, at, density) = paint(points, *is_arrow, *is_round, drawn, density)?;
                let uploaded = out.lock().upload(&picture);
                let mut props = self.view("", Self::place(at));
                props.push(uploaded.dense_prop("background-image", density));
                image = Some(uploaded);
                page.put("view", &id, &props);
            }
            Shape::Box {
                from,
                width,
                height,
                kind,
            } => {
                let line = drawn.size.round();
                let class = match kind {
                    BoxKind::Rectangle => {
                        format!("rounded-lg border-[{line}px] border-[{hex}] shadow-lg")
                    }
                    BoxKind::Ellipse => {
                        format!("rounded-full border-[{line}px] border-[{hex}] shadow-lg")
                    }
                    BoxKind::Highlight => "rounded".to_owned(),
                };
                let mut props = self.view(&class, Self::place([from.x, from.y, *width, *height]));
                if *kind == BoxKind::Highlight {
                    props.push(val("background-color", format!("{hex}66")));
                }
                page.put("view", &id, &props);
            }
            Shape::Text { at, text } => {
                let place = [("left", at.x), ("top", at.y)].map(|(n, v)| val(n, format!("{v:.1}")));
                let class =
                    "max-w-[420px] rounded-lg bg-raised border border-line shadow-lg px-2.5 py-1.5";
                page.put_with("view", &id, &self.view(class, place), |page| {
                    let class = format!("text-[{}px] font-semibold text-[{hex}]", drawn.size);
                    page.text(&format!("{id}-text"), text, &class);
                });
            }
            Shape::Badge { at, text } => {
                let side = 28.0;
                let place = [at.x - side / 2.0, at.y - side / 2.0, side, side];
                let class =
                    "flex items-center justify-center rounded-full border-2 border-white shadow-lg";
                let mut props = self.view(class, Self::place(place));
                props.push(val("background-color", hex));
                page.put_with("view", &id, &props, |page| {
                    let is_light = u32::from(r) * 3 + u32::from(g) * 6 + u32::from(b) > 1800;
                    let color = if is_light { "text-black" } else { "text-white" };
                    page.text(
                        &format!("{id}-text"),
                        text,
                        &format!("text-sm font-bold {color}"),
                    );
                });
            }
        }
        page.send(out);
        self.all.insert(id, image);
        Some(format!("d{}", self.last))
    }

    /// Returns whether there was one.
    fn remove(&mut self, id: &str, out: &SharedOut) -> bool {
        let Some(image) = self.all.remove(id) else {
            return false;
        };
        out.batch(|em| em.destroy("view", id));
        if let Some(image) = image {
            out.lock().forget(image);
        }
        true
    }

    pub fn clear(&mut self, out: &SharedOut) {
        let all: Vec<String> = self.all.keys().cloned().collect();
        for id in all {
            self.remove(&id, out);
        }
    }

    /// Nobody sees them for now, or again.
    pub fn hide(&mut self, is_hidden: bool, out: &SharedOut) {
        if self.is_hidden == is_hidden {
            return;
        }
        self.is_hidden = is_hidden;
        let value = match is_hidden {
            true => flag("hidden"),
            false => Prop::remove("hidden"),
        };
        let value = [value];
        out.batch(|em| {
            self.all
                .keys()
                .try_for_each(|id| em.patch("view", id, &value))
        });
    }
}

pub fn draw(work: &Work, input: &Input) -> Outcome {
    let shapes = input.0["shapes"].as_array().ok_or("'shapes' is missing")?;
    if shapes.is_empty() || shapes.len() > MOST_AT_ONCE {
        return Err(format!("From 1 to {MOST_AT_ONCE} shapes at once"));
    }
    work.observe(desk::WINDOWS)?;
    let access = Access::new(Scope::Drawing, Level::Control);
    work.need(access.clone(), input.why())?;
    let key = work.key;
    let (frame, density) = work.with(move |_, tools| {
        let stage = tools.stages.entry(key).or_default();
        let frame = stage.frame.unwrap_or(Frame {
            x: 0.0,
            y: 0.0,
            scale: 1.0,
        });
        Ok((frame, tools.desk.density()))
    })?;
    let of_ref = |name: &str| see::find(work, name, Level::See);
    let shapes = shapes.iter().map(|input| {
        let places = Places {
            input,
            frame,
            of_ref: &of_ref,
        };
        places.shape()
    });
    // All of them, or none
    let shapes: Vec<Drawn> = shapes.collect::<Result<_, _>>()?;
    let is_new = input.is("clear_first");
    work.with_access(&access, move |_, tools| {
        let drawings = &mut tools.stages.entry(key).or_default().drawings;
        if is_new {
            drawings.clear(&tools.out);
        }
        if drawings.all.len() + shapes.len() > MOST {
            return Err("There are too many drawings. Clear some first.".into());
        }
        let ids = shapes
            .iter()
            .filter_map(|s| drawings.add(key, s, density, &tools.out));
        let ids: Vec<String> = ids.collect();
        said(format!(
            "Drawn: {}. They stay until you clear them, or the user does.",
            ids.join(", ")
        ))
    })
}

pub fn clear(work: &Work, input: &Input) -> Outcome {
    let key = work.key;
    let ids = input.0["ids"].as_array();
    let ids: Option<Vec<String>> = ids.map(|all| {
        all.iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    });
    work.with(move |_, tools| {
        let drawings = &mut tools.stages.entry(key).or_default().drawings;
        match ids {
            None => drawings.clear(&tools.out),
            Some(ids) => {
                for id in ids {
                    if !drawings.remove(&own(key, &id), &tools.out) {
                        return Err(format!("There is no drawing '{}'", plain::line(&id, 20)));
                    }
                }
            }
        }
        said("Cleared.")
    })
}

// The signs

pub fn signs(all: Vec<Part>) -> Part {
    Part::new("view", "signs", |id, page| {
        let class =
            "absolute left-0 right-0 bottom-20 flex-col items-center gap-2 pointer-events-none";
        page.put_with(
            "view",
            id,
            &[val("class", class), val("order", SIGNS)],
            |page| {
                all.into_iter().for_each(|sign| sign.draw(page));
            },
        );
    })
}

/// Says what an agent does, and how to end that. Only people can press it.
pub fn sign(key: u64, agent: &str, uses: bool, has_drawings: bool) -> Part {
    Part::new("view", own(key, "sign"), |id, page| {
        let class = "flex-row items-center gap-2 pl-4 pr-1.5 py-1.5 rounded-full bg-raised border border-line \
                     shadow-lg pointer-events-auto";
        let agent = plain::line(agent, 40);
        let text = match uses {
            true => tr!("{agent} is using this computer", agent),
            false => tr!("{agent} has drawn on the screen", agent),
        };
        page.put_with(
            "view",
            id,
            &[val("class", class), flag("only-people")],
            |page| {
                page.text(&format!("{id}-text"), &text, "text-sm text-fg");
                let mut button = |name: &str, label: &str| {
                    let props = [val("label", label), val("size", "sm")];
                    page.put("button", &own(key, &format!("sign-{name}")), &props);
                };
                if has_drawings {
                    button("clear", tr!("Clear Drawings"));
                }
                if uses {
                    button("stop", tr!("Stop"));
                }
            },
        );
    })
}

#[cfg(test)]
mod tests {
    use byo_kit::out::test_out;
    use serde_json::json;

    use super::*;

    fn shape(input: Value) -> Result<Drawn, String> {
        let frame = Frame {
            x: 100.0,
            y: 50.0,
            scale: 2.0,
        };
        let of_ref = |name: &str| match name {
            "e1" => Ok([10.0, 20.0, 40.0, 10.0]),
            _ => Err("no".to_owned()),
        };
        let input = &input;
        Places {
            input,
            frame,
            of_ref: &of_ref,
        }
        .shape()
    }

    #[test]
    fn where_shapes_are() {
        let arrow =
            shape(json!({"shape": "arrow", "x": 0, "y": 20, "to_ref": "e1", "color": "#00ff00"}));
        let arrow = arrow.unwrap();
        assert_eq!(arrow.color, [0, 255, 0]);
        let points = vec![Point { x: 100.0, y: 60.0 }, Point { x: 30.0, y: 25.0 }];
        let is_arrow = true;
        let is_round = false;
        assert_eq!(
            arrow.shape,
            Shape::Line {
                points,
                is_arrow,
                is_round
            }
        );
        let around = shape(json!({"shape": "rectangle", "ref": "e1"})).unwrap();
        assert!(matches!(around.shape, Shape::Box { width, .. } if width == 52.0));
        for wrong in [
            json!({"shape": "star"}),
            json!({"shape": "arrow", "x": 1, "y": 2}),
            json!({"shape": "text", "x": 1, "y": 2}),
            json!({"shape": "text", "ref": "e2", "text": "a"}),
            json!({"shape": "line", "points": [[1, 2]]}),
            json!({"shape": "line", "points": [[1, 2], [3, 4]], "color": "nice"}),
        ] {
            assert!(shape(wrong.clone()).is_err(), "{wrong}");
        }
    }

    #[test]
    fn they_come_and_go() {
        let (out, take) = test_out();
        let mut all = Drawings::default();
        for input in [
            json!({"shape": "freehand", "points": [[0, 0], [20, 40], [60, 10]]}),
            json!({"shape": "text", "x": 1, "y": 2, "text": "Click\nhere"}),
            json!({"shape": "badge", "x": 1, "y": 2, "text": "1"}),
            json!({"shape": "highlight", "ref": "e1", "color": "yellow"}),
        ] {
            assert!(all.add(3, &shape(input).unwrap(), 2.0, &out).is_some());
        }
        let shown = take();
        assert!(
            shown.contains("pointer-events-none")
                && shown.contains("$img(")
                && shown.contains("here")
        );
        all.hide(true, &out);
        all.hide(true, &out);
        assert_eq!(take().matches(" hidden").count(), 4);
        assert!(all.remove("t3-d1", &out) && !all.remove("t3-d1", &out));
        assert!(take().contains("a=d"));
        all.clear(&out);
        assert!(take().contains("-view t3-d4") && all.is_empty());
    }

    #[test]
    fn arrows_have_color() {
        let arrow = shape(
            json!({"shape": "arrow", "x": 0, "y": 0, "to_x": 200, "to_y": 0, "color": "blue"}),
        );
        let arrow = arrow.unwrap();
        let Shape::Line { points, .. } = &arrow.shape else {
            panic!("it is a line");
        };
        let (picture, [x, y, width, _], density) = paint(points, true, false, &arrow, 1.0).unwrap();
        assert!(x < 100.0 && width > 100.0 && density == 1.0);
        let (at_x, at_y) = ((150.0 - x) as usize, (50.0 - y) as usize);
        let at = (at_y * picture.width as usize + at_x) * 4;
        assert_eq!(picture.rgba[at..at + 4], [59, 130, 246, 255]);
        // A very long one is only less sharp.
        let far =
            shape(json!({"shape": "line", "x": 0, "y": 0, "to_x": 90000, "to_y": 90000})).unwrap();
        let Shape::Line { points, .. } = &far.shape else {
            panic!("it is a line");
        };
        let (picture, ..) = paint(points, false, false, &far, 2.0).unwrap();
        assert!(u64::from(picture.width) * u64::from(picture.height) < 5_000_000);
    }
}
