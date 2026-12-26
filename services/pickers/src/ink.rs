//! Marks as shapes that can be painted, or written into a document.

use crate::color::Color;
use crate::letters;
use crate::marks::{Kind, Mark, NOTE, NOTE_SPACE, Rect, Spot, between};

pub type Point = (f64, f64);

/// A step of a path
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Move(Point),
    Line(Point),
    Curve(Point, Point, Point),
    Close,
}

impl Step {
    pub fn map(self, f: impl Fn(Point) -> Point) -> Self {
        match self {
            Self::Move(to) => Self::Move(f(to)),
            Self::Line(to) => Self::Line(f(to)),
            Self::Curve(a, b, to) => Self::Curve(f(a), f(b), f(to)),
            Self::Close => Self::Close,
        }
    }

    #[cfg(test)]
    pub fn end(self) -> Option<Point> {
        match self {
            Self::Move(to) | Self::Line(to) | Self::Curve(_, _, to) => Some(to),
            Self::Close => None,
        }
    }
}

/// Something in one color. A path that isn't filled has a line that is so wide, with round ends.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub steps: Vec<Step>,
    pub color: Color,
    pub line: Option<f64>,
}

/// How much of what is below one sees through a marker
pub const MARKER: f64 = 0.4;

const PAPER: Color = Color::new(1.0, 0.945, 0.6);
const EDGE: Color = Color::new(0.88, 0.76, 0.3);
const LETTERS: Color = Color::new(0.13, 0.12, 0.08);

/// How far the points of a curve are from a quarter of a circle
const QUARTER: f64 = 0.552_284_75;

pub fn oval([left, top, width, height]: Rect) -> Vec<Step> {
    let (rx, ry) = (width / 2.0, height / 2.0);
    let (x, y) = (left + rx, top + ry);
    let (qx, qy) = (rx * QUARTER, ry * QUARTER);
    vec![
        Step::Move((x + rx, y)),
        Step::Curve((x + rx, y + qy), (x + qx, y + ry), (x, y + ry)),
        Step::Curve((x - qx, y + ry), (x - rx, y + qy), (x - rx, y)),
        Step::Curve((x - rx, y - qy), (x - qx, y - ry), (x, y - ry)),
        Step::Curve((x + qx, y - ry), (x + rx, y - qy), (x + rx, y)),
        Step::Close,
    ]
}

pub fn rect([left, top, width, height]: Rect) -> Vec<Step> {
    vec![
        Step::Move((left, top)),
        Step::Line((left + width, top)),
        Step::Line((left + width, top + height)),
        Step::Line((left, top + height)),
        Step::Close,
    ]
}

/// Without the trembling of a hand and the steps of a mouse: each point is moved towards its neighbors.
pub fn smooth(spots: &[Spot]) -> Vec<Spot> {
    let last = spots.len().saturating_sub(1);
    let at = |i: usize| match i {
        0 => spots[0],
        i if i == last => spots[i],
        i => {
            let (a, b, c) = (spots[i - 1], spots[i], spots[i + 1]);
            let mix = |a: f64, b: f64, c: f64| (a + 2.0 * b + c) / 4.0;
            Spot {
                x: mix(a.x, b.x, c.x),
                y: mix(a.y, b.y, c.y),
                press: mix(a.press, b.press, c.press),
            }
        }
    };
    (0..spots.len()).map(at).collect()
}

/// Whether a new point says anything that the last one didn't
pub fn is_worth_it(spots: &[Spot], new: Spot, near: f64) -> bool {
    spots.last().is_none_or(|last| last.distance(new) >= near)
}

/// A curve through all points (Catmull-Rom)
fn curve(spots: &[Spot]) -> Vec<Step> {
    let Some(first) = spots.first() else {
        return Vec::new();
    };
    let mut steps = vec![Step::Move((first.x, first.y))];
    if spots.len() == 1 {
        // A dot
        steps.push(Step::Line((first.x, first.y + 0.01)));
        return steps;
    }
    for i in 0..spots.len() - 1 {
        let (from, to) = (spots[i], spots[i + 1]);
        let before = spots[i.saturating_sub(1)];
        let after = spots[(i + 2).min(spots.len() - 1)];
        steps.push(Step::Curve(
            (
                from.x + (to.x - before.x) / 6.0,
                from.y + (to.y - before.y) / 6.0,
            ),
            (
                to.x - (after.x - from.x) / 6.0,
                to.y - (after.y - from.y) / 6.0,
            ),
            (to.x, to.y),
        ));
    }
    steps
}

/// A line that is wider where the pen was pressed harder: a circle at each point, and what is between two
fn varying(spots: &[Spot], width: f64) -> Vec<Step> {
    let mut steps = Vec::new();
    // Points on the curve, so close that no corners can be seen
    let mut dense: Vec<Spot> = spots.first().copied().into_iter().collect();
    for (i, step) in curve(spots).into_iter().skip(1).enumerate() {
        let (Step::Curve(a, b, to), Some(from), Some(next)) =
            (step, spots.get(i), spots.get(i + 1))
        else {
            continue;
        };
        let count = (from.distance(*next) / (width * 0.5).max(0.5))
            .ceil()
            .clamp(1.0, 24.0);
        for n in 1..=count as usize {
            let t = n as f64 / count;
            let s = 1.0 - t;
            let mix = |p0: f64, p1: f64, p2: f64, p3: f64| {
                s * s * s * p0 + 3.0 * s * s * t * p1 + 3.0 * s * t * t * p2 + t * t * t * p3
            };
            dense.push(Spot {
                x: mix(from.x, a.0, b.0, to.0),
                y: mix(from.y, a.1, b.1, to.1),
                press: from.press * s + next.press * t,
            });
        }
    }
    let radius = |spot: Spot| (width * spot.press / 2.0).max(0.1);
    for spot in &dense {
        let r = radius(*spot);
        steps.extend(oval([spot.x - r, spot.y - r, 2.0 * r, 2.0 * r]));
    }
    for pair in dense.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let length = a.distance(b);
        if length < 1e-6 {
            continue;
        }
        let (nx, ny) = (-(b.y - a.y) / length, (b.x - a.x) / length);
        let (ra, rb) = (radius(a), radius(b));
        // The same way around as the circles, so that nothing cancels out
        steps.extend([
            Step::Move((a.x + nx * ra, a.y + ny * ra)),
            Step::Line((a.x - nx * ra, a.y - ny * ra)),
            Step::Line((b.x - nx * rb, b.y - ny * rb)),
            Step::Line((b.x + nx * rb, b.y + ny * rb)),
            Step::Close,
        ]);
    }
    steps
}

/// The lines of a pen. If all of it was pressed the same, as with a mouse, it is an ordinary line.
fn strokes(mark: &Mark) -> Vec<Shape> {
    let mut lines = Vec::new();
    let mut filled = Vec::new();
    for spots in &mark.strokes {
        let first = spots.first().map_or(1.0, |s| s.press);
        let is_even = mark.kind == Kind::Marker || spots.iter().all(|s| s.press == first);
        let spots = smooth(spots);
        match is_even {
            true => lines.extend(curve(&spots)),
            false => filled.extend(varying(&spots, mark.width)),
        }
    }
    let shape = |steps: Vec<Step>, line| Shape {
        steps,
        color: mark.color,
        line,
    };
    let lines = shape(lines, Some(mark.width));
    let filled = shape(filled, None);
    let all = [lines, filled].into_iter();
    all.filter(|s| !s.steps.is_empty()).collect()
}

/// How many points of a line are in one of its pieces while it is drawn
pub const PIECE: usize = 16;

/// A line that someone is drawing, in pieces, so that only the last ones change. Each has its first point and what is
/// drawn, which one can't see through.
pub fn pieces(mark: &Mark) -> Vec<(Mark, Shape)> {
    let Some(spots) = mark.strokes.last().map(|s| smooth(s)) else {
        return Vec::new();
    };
    let is_even = mark.kind == Kind::Marker || spots.iter().all(|s| s.press == spots[0].press);
    let whole = curve(&spots);
    let last = spots.len().saturating_sub(1);
    let starts = (0..last.max(1)).step_by(PIECE);
    let piece = |start: usize| {
        let end = (start + PIECE).min(last);
        let part = &spots[start.min(last)..=end];
        let steps = match (is_even, last) {
            (_, 0) => whole.clone(),
            (true, _) => {
                let first = Step::Move((part[0].x, part[0].y));
                let rest = &whole[start + 1..=end];
                [first].into_iter().chain(rest.iter().copied()).collect()
            }
            (false, _) => varying(part, mark.width),
        };
        let shape = Shape {
            steps,
            color: mark.color.with_alpha(1.0),
            line: (is_even || last == 0).then_some(mark.width),
        };
        let about = Mark::new(mark.kind, vec![part.to_vec()], mark.color, mark.width);
        (about, shape)
    };
    match spots.is_empty() {
        true => Vec::new(),
        false => starts.map(piece).collect(),
    }
}

/// The tip of an arrow, and where its line ends
fn arrow(from: Spot, to: Spot, width: f64) -> (Vec<Step>, Spot) {
    let length = from.distance(to);
    if length < 1e-6 {
        return (Vec::new(), to);
    }
    let (dx, dy) = ((to.x - from.x) / length, (to.y - from.y) / length);
    let head = (width * 4.5).min(length);
    let wide = head * 0.45;
    let (x, y) = (to.x - dx * head, to.y - dy * head);
    let steps = vec![
        Step::Move((to.x, to.y)),
        Step::Line((x - dy * wide, y + dx * wide)),
        Step::Line((x + dy * wide, y - dx * wide)),
        Step::Close,
    ];
    let end = Spot::new(to.x - dx * head * 0.8, to.y - dy * head * 0.8);
    (steps, end)
}

/// What a mark looks like, from the bottom to the top. Those that hide something aren't here, except for a cover.
pub fn shapes(mark: &Mark) -> Vec<Shape> {
    let filled = |steps, color| Shape {
        steps,
        color,
        line: None,
    };
    let line = |steps| Shape {
        steps,
        color: mark.color,
        line: Some(mark.width),
    };
    let (first, last) = (mark.first(), mark.last());
    match mark.kind {
        Kind::Pen | Kind::Signature => strokes(mark),
        Kind::Marker => {
            let mut shapes = strokes(mark);
            for shape in &mut shapes {
                shape.color.a *= MARKER;
            }
            shapes
        }
        Kind::Line => vec![line(vec![
            Step::Move((first.x, first.y)),
            Step::Line((last.x, last.y)),
        ])],
        Kind::Arrow => {
            let (tip, end) = arrow(first, last, mark.width);
            vec![
                line(vec![
                    Step::Move((first.x, first.y)),
                    Step::Line((end.x, end.y)),
                ]),
                filled(tip, mark.color),
            ]
        }
        Kind::Rect | Kind::Oval => {
            let frame = between(first, last);
            let steps = match mark.kind {
                Kind::Rect => rect(frame),
                _ => oval(frame),
            };
            match mark.is_filled {
                true => vec![filled(steps, mark.color)],
                false => vec![line(steps)],
            }
        }
        Kind::Text => {
            let at = (first.x, first.y);
            vec![filled(
                letters::shapes(&mark.text, mark.width, None, at),
                mark.color,
            )]
        }
        Kind::Note => {
            let paper = rect(mark.frame());
            let space = mark.width * NOTE_SPACE;
            let at = (first.x + space, first.y + space);
            let most = Some(mark.width * NOTE);
            vec![
                filled(paper.clone(), PAPER),
                Shape {
                    steps: paper,
                    color: EDGE,
                    line: Some(mark.width * 0.08),
                },
                filled(letters::shapes(&mark.text, mark.width, most, at), LETTERS),
            ]
        }
        Kind::Number => {
            let is_light = mark.color.gray() > 0.7;
            let on_it = if is_light { Color::BLACK } else { Color::WHITE };
            let size = match mark.text.len() {
                0..=2 => mark.width,
                n => mark.width * 2.4 / n as f64,
            };
            vec![
                filled(oval(mark.frame()), mark.color),
                filled(
                    letters::centered(&mark.text, size, (first.x, first.y)),
                    on_it,
                ),
            ]
        }
        Kind::Cover => vec![filled(rect(mark.frame()), Color::BLACK)],
        Kind::Blur | Kind::Pixels => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spots(all: &[(f64, f64)]) -> Vec<Spot> {
        all.iter().map(|(x, y)| Spot::new(*x, *y)).collect()
    }

    #[test]
    fn a_curve_goes_through_all_points() {
        let all = spots(&[(0.0, 0.0), (10.0, 5.0), (20.0, 0.0), (30.0, 9.0)]);
        let ends: Vec<_> = curve(&all).into_iter().filter_map(Step::end).collect();
        assert_eq!(ends, [(0.0, 0.0), (10.0, 5.0), (20.0, 0.0), (30.0, 9.0)]);
        // What is straight stays straight.
        let straight = spots(&[(0.0, 0.0), (10.0, 0.0), (20.0, 0.0)]);
        for step in curve(&smooth(&straight)) {
            if let Step::Curve(a, b, c) = step {
                assert_eq!((a.1, b.1, c.1), (0.0, 0.0, 0.0));
            }
        }
    }

    #[test]
    fn hands_tremble() {
        let zigzag = spots(&[(0.0, 0.0), (1.0, 4.0), (2.0, 0.0), (3.0, 4.0), (4.0, 0.0)]);
        let smoothed = smooth(&zigzag);
        assert_eq!((smoothed[0], smoothed[4]), (zigzag[0], zigzag[4]));
        assert!(smoothed[1..4].iter().all(|s| s.y == 2.0));
        assert!(smooth(&[]).is_empty());
        assert_eq!(smooth(&zigzag[..1]).len(), 1);
        assert!(is_worth_it(&[], zigzag[0], 5.0));
        assert!(!is_worth_it(&zigzag, Spot::new(4.0, 1.0), 2.0));
    }

    #[test]
    fn pressure_makes_lines_wider() {
        let mut points = spots(&[(0.0, 0.0), (50.0, 0.0), (100.0, 0.0)]);
        let even = Mark::new(Kind::Pen, vec![points.clone()], Color::BLACK, 10.0);
        assert_eq!(shapes(&even)[0].line, Some(10.0));
        points[2].press = 2.0;
        let mark = Mark::new(Kind::Pen, vec![points], Color::BLACK, 10.0);
        let shapes = shapes(&mark);
        assert_eq!((shapes.len(), shapes[0].line), (1, None));
        let height = |x: f64| {
            let ends = shapes[0].steps.iter().filter_map(|s| s.end());
            let near = ends.filter(|p| (p.0 - x).abs() < 1.0);
            near.map(|p| p.1).fold(0.0, f64::max)
        };
        assert_eq!((height(0.0), height(100.0)), (5.0, 10.0));
        // Circles and what is between them go the same way around.
        let area = |steps: &[Step]| {
            let ends: Vec<_> = steps.iter().filter_map(|s| s.end()).collect();
            let next = ends.iter().cycle().skip(1);
            ends.iter()
                .zip(next)
                .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
                .sum::<f64>()
        };
        let steps = &shapes[0].steps;
        let paths: Vec<_> = steps.split(|s| *s == Step::Close).collect();
        let paths = paths.iter().filter(|p| !p.is_empty());
        assert!(paths.into_iter().all(|p| area(p) > 0.0));
    }

    #[test]
    fn lines_in_pieces() {
        let points: Vec<_> = (0..40).map(|i| (f64::from(i), 0.0)).collect();
        let mut mark = Mark::new(Kind::Pen, vec![spots(&points)], Color::BLACK, 2.0);
        let all = pieces(&mark);
        let ends = |shape: &Shape| {
            let ends: Vec<_> = shape.steps.iter().filter_map(|s| s.end()).collect();
            (ends[0].0, ends[ends.len() - 1].0)
        };
        let ends: Vec<_> = all.iter().map(|(_, shape)| ends(shape)).collect();
        assert_eq!(ends, [(0.0, 16.0), (16.0, 32.0), (32.0, 39.0)]);
        mark.strokes[0].truncate(1);
        assert_eq!(pieces(&mark).len(), 1);
        mark.strokes[0].clear();
        assert!(pieces(&mark).is_empty());
    }

    #[test]
    fn arrows_point_to_their_end() {
        let (tip, end) = arrow(Spot::new(0.0, 0.0), Spot::new(100.0, 0.0), 4.0);
        assert_eq!(tip[0], Step::Move((100.0, 0.0)));
        assert!(end.x < 100.0 && end.x > 80.0);
        assert!(
            arrow(Spot::new(1.0, 1.0), Spot::new(1.0, 1.0), 4.0)
                .0
                .is_empty()
        );
    }
}
