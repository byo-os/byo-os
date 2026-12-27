//! Areas of the screen, in logical pixels, and how people choose them.

/// How close one has to be to an edge to move it
const NEAR: f64 = 8.0;

/// What is smaller was a click, or an accident.
const SMALLEST: f64 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn between(a: Point, b: Point) -> Self {
        Self {
            x: a.x.min(b.x),
            y: a.y.min(b.y),
            width: (a.x - b.x).abs(),
            height: (a.y - b.y).abs(),
        }
    }

    pub fn of_screen((width, height): (f64, f64)) -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width,
            height,
        }
    }

    pub fn of_place(place: &byo::screens::Place) -> Self {
        Self {
            x: place.x,
            y: place.y,
            width: place.width,
            height: place.height,
        }
    }

    /// The smallest one with both in it
    pub fn with(&self, other: &Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        Self {
            x,
            y,
            width: self.right().max(other.right()) - x,
            height: self.bottom().max(other.bottom()) - y,
        }
    }

    pub fn corner(&self) -> Point {
        Point {
            x: self.x,
            y: self.y,
        }
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.x < self.right() && p.y >= self.y && p.y < self.bottom()
    }

    /// The part that is in another one, which can be empty
    pub fn within(&self, other: &Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        Self {
            x,
            y,
            width: (self.right().min(other.right()) - x).max(0.0),
            height: (self.bottom().min(other.bottom()) - y).max(0.0),
        }
    }

    /// As large as before, but moved so that it is in another one
    pub fn moved_into(&self, other: &Self) -> Self {
        let width = self.width.min(other.width);
        let height = self.height.min(other.height);
        Self {
            x: self.x.clamp(other.x, other.right() - width),
            y: self.y.clamp(other.y, other.bottom() - height),
            width,
            height,
        }
    }

    /// Whole pixels, so that the picture is as large as was shown
    pub fn round(&self) -> Self {
        let (x, y) = (self.x.round(), self.y.round());
        Self {
            x,
            y,
            width: self.right().round() - x,
            height: self.bottom().round() - y,
        }
    }

    pub fn is_large_enough(&self) -> bool {
        self.width >= SMALLEST && self.height >= SMALLEST
    }

    /// As in the prop `area` of `?screenshot`, and in the settings
    pub fn write(&self) -> String {
        let Self {
            x,
            y,
            width,
            height,
        } = self;
        format!("{x} {y} {width} {height}")
    }

    pub fn read(text: &str) -> Option<Self> {
        let mut numbers = text.split_whitespace().map(|n| {
            let number = n.parse::<f64>().ok();
            number.filter(|n| n.is_finite())
        });
        let mut next = || numbers.next().flatten();
        let rect = Self {
            x: next()?,
            y: next()?,
            width: next()?,
            height: next()?,
        };
        rect.is_large_enough().then_some(rect)
    }
}

/// What someone has of an area while they drag
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Grab {
    /// All of it
    Inside,
    /// Some of its edges
    Edges {
        left: bool,
        top: bool,
        right: bool,
        bottom: bool,
    },
}

impl Grab {
    /// What is there. `None` is outside.
    pub fn at(rect: &Rect, p: Point) -> Option<Self> {
        let around = Rect {
            x: rect.x - NEAR,
            y: rect.y - NEAR,
            width: rect.width + 2.0 * NEAR,
            height: rect.height + 2.0 * NEAR,
        };
        if !around.contains(p) {
            return None;
        }
        // In small ones, both edges are close. The closer one counts.
        let edge = |to: f64, other: f64| {
            let (to, other) = (to.abs(), other.abs());
            to <= NEAR && to <= other
        };
        let left = edge(p.x - rect.x, p.x - rect.right());
        let top = edge(p.y - rect.y, p.y - rect.bottom());
        let right = !left && edge(p.x - rect.right(), p.x - rect.x);
        let bottom = !top && edge(p.y - rect.bottom(), p.y - rect.y);
        Some(match left || top || right || bottom {
            true => Self::Edges {
                left,
                top,
                right,
                bottom,
            },
            false => Self::Inside,
        })
    }

    /// The name of the pointer for it
    pub fn cursor(self) -> &'static str {
        let Self::Edges {
            left,
            top,
            right,
            bottom,
        } = self
        else {
            return "move";
        };
        match (left || right, top || bottom) {
            (true, false) => "ew-resize",
            (false, _) => "ns-resize",
            _ if left == top => "nwse-resize",
            _ => "nesw-resize",
        }
    }

    /// Where an area is after the pointer has moved
    pub fn drag(self, rect: &Rect, from: Point, to: Point, screen: &Rect) -> Rect {
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        let Self::Edges {
            left,
            top,
            right,
            bottom,
        } = self
        else {
            let moved = Rect {
                x: rect.x + dx,
                y: rect.y + dy,
                ..*rect
            };
            return moved.moved_into(screen);
        };
        let by = |is_held: bool, d: f64| if is_held { d } else { 0.0 };
        let start = Point {
            x: rect.x + by(left, dx),
            y: rect.y + by(top, dy),
        };
        let end = Point {
            x: rect.right() + by(right, dx),
            y: rect.bottom() + by(bottom, dy),
        };
        // An edge can be dragged over the other one.
        Rect::between(start, end).within(screen)
    }
}

/// An area while someone draws it
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drawing {
    from: Point,
    to: Point,
    /// Where the pointer was last
    pointer: Point,
}

/// Keys that are held meanwhile
#[derive(Debug, Clone, Copy, Default)]
pub struct Held {
    /// Move all of it
    pub space: bool,
    /// It grows in all directions.
    pub alt: bool,
    /// As wide as it is high
    pub shift: bool,
}

impl Drawing {
    pub fn new(from: Point) -> Self {
        Self {
            from,
            to: from,
            pointer: from,
        }
    }

    pub fn moved(&mut self, to: Point, held: Held) {
        if held.space {
            let (dx, dy) = (to.x - self.pointer.x, to.y - self.pointer.y);
            for p in [&mut self.from, &mut self.to] {
                p.x += dx;
                p.y += dy;
            }
        } else {
            self.to = to;
        }
        self.pointer = to;
    }

    pub fn rect(&self, held: Held, screen: &Rect) -> Rect {
        let Self { from, mut to, .. } = *self;
        if held.shift {
            let size = (to.x - from.x).abs().max((to.y - from.y).abs());
            to.x = from.x + size.copysign(to.x - from.x);
            to.y = from.y + size.copysign(to.y - from.y);
        }
        let start = match held.alt {
            true => Point {
                x: 2.0 * from.x - to.x,
                y: 2.0 * from.y - to.y,
            },
            false => from,
        };
        Rect::between(start, to).within(screen).round()
    }
}

/// Where a label of this size is next to the pointer, so that it is on the screen
pub fn beside(p: Point, (width, height): (f64, f64), screen: &Rect) -> Point {
    let far = 14.0;
    let place = |at: f64, size: f64, start: f64, end: f64| match at + far + size > end {
        true => (at - far - size).max(start),
        false => at + far,
    };
    Point {
        x: place(p.x, width, screen.x, screen.right()),
        y: place(p.y, height, screen.y, screen.bottom()),
    }
}

/// An area to begin with, in the middle
pub fn suggested(screen: &Rect) -> Rect {
    let (width, height) = (screen.width / 2.0, screen.height / 2.0);
    let rect = Rect {
        x: screen.x + width / 2.0,
        y: screen.y + height / 2.0,
        width,
        height,
    };
    rect.round()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect {
        x: 0.0,
        y: 0.0,
        width: 1000.0,
        height: 800.0,
    };

    fn p(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn drawing_an_area() {
        let mut drawing = Drawing::new(p(100.0, 100.0));
        let none = Held::default();
        assert!(!drawing.rect(none, &SCREEN).is_large_enough());
        drawing.moved(p(60.4, 180.0), none);
        assert_eq!(drawing.rect(none, &SCREEN), rect(60.0, 100.0, 40.0, 80.0));
        let shift = Held {
            shift: true,
            ..none
        };
        assert_eq!(drawing.rect(shift, &SCREEN), rect(20.0, 100.0, 80.0, 80.0));
        let alt = Held { alt: true, ..none };
        drawing.moved(p(110.0, 120.0), none);
        assert_eq!(drawing.rect(alt, &SCREEN), rect(90.0, 80.0, 20.0, 40.0));
        // With the space bar, it keeps its size, and grows from there afterwards.
        let space = Held {
            space: true,
            ..none
        };
        drawing.moved(p(210.0, 220.0), space);
        assert_eq!(drawing.rect(none, &SCREEN), rect(200.0, 200.0, 10.0, 20.0));
        drawing.moved(p(5000.0, 230.0), none);
        assert_eq!(drawing.rect(none, &SCREEN), rect(200.0, 200.0, 800.0, 30.0));
    }

    #[test]
    fn grabbing_it() {
        let area = rect(100.0, 100.0, 200.0, 100.0);
        assert_eq!(Grab::at(&area, p(200.0, 150.0)), Some(Grab::Inside));
        assert_eq!(Grab::at(&area, p(80.0, 150.0)), None);
        let corner = Grab::at(&area, p(97.0, 103.0)).unwrap();
        assert_eq!(corner.cursor(), "nwse-resize");
        let other = Grab::at(&area, p(303.0, 97.0)).unwrap();
        assert_eq!(other.cursor(), "nesw-resize");
        let below = Grab::at(&area, p(200.0, 201.0)).unwrap();
        assert_eq!(below.cursor(), "ns-resize");
        let side = Grab::at(&area, p(300.0, 150.0)).unwrap();
        assert_eq!(side.cursor(), "ew-resize");

        let from = p(100.0, 100.0);
        let moved = corner.drag(&area, from, p(90.0, 120.0), &SCREEN);
        assert_eq!(moved, rect(90.0, 120.0, 210.0, 80.0));
        let turned = corner.drag(&area, from, p(350.0, 100.0), &SCREEN);
        assert_eq!(turned, rect(300.0, 100.0, 50.0, 100.0));
        let moved = Grab::Inside.drag(&area, from, p(5000.0, -50.0), &SCREEN);
        assert_eq!(moved, rect(800.0, 0.0, 200.0, 100.0));
    }

    #[test]
    fn small_ones_have_all_edges() {
        let area = rect(100.0, 100.0, 6.0, 6.0);
        let edges = |x, y| match Grab::at(&area, p(x, y)) {
            Some(Grab::Edges {
                left,
                top,
                right,
                bottom,
            }) => (left, top, right, bottom),
            other => panic!("{other:?}"),
        };
        assert_eq!(edges(101.0, 101.0), (true, true, false, false));
        assert_eq!(edges(105.0, 105.0), (false, false, true, true));
    }

    #[test]
    fn labels_stay_on_the_screen() {
        let size = (60.0, 30.0);
        assert_eq!(beside(p(10.0, 10.0), size, &SCREEN), p(24.0, 24.0));
        assert_eq!(beside(p(990.0, 790.0), size, &SCREEN), p(916.0, 746.0));
    }

    #[test]
    fn written_and_read() {
        let area = rect(1.0, 2.0, 30.0, 40.0);
        assert_eq!(area.write(), "1 2 30 40");
        assert_eq!(Rect::read(&area.write()), Some(area));
        // To the left of the main screen
        assert_eq!(Rect::read("-1 2 30 40"), Some(rect(-1.0, 2.0, 30.0, 40.0)));
        for wrong in ["", "1 2 3", "1 2 nan 4", "1 2 0 0", "1 2 -5 9"] {
            assert_eq!(Rect::read(wrong), None, "{wrong}");
        }
        assert_eq!(suggested(&SCREEN), rect(250.0, 200.0, 500.0, 400.0));
    }
}
