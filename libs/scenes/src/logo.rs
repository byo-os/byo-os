//! Our logo: three letters, each in its color

use tiny_skia::{Path, PathBuilder};

use crate::draw::{Color, hex};

pub const GREEN: Color = hex(0x00ff00);
pub const PINK: Color = hex(0xff3366);
pub const YELLOW: Color = hex(0xffcc00);
pub const COLORS: [Color; 3] = [GREEN, PINK, YELLOW];

/// How large all of it is with the height of letters as 1, without anything around it
pub const WIDTH: f32 = 918.0 / 362.0;

/// The letters, next to each other. They are 1 high, and the upper left corner is 0.
pub fn letters() -> [Path; 3] {
    let of = |draw: &dyn Fn(&mut PathBuilder)| {
        let mut path = PathBuilder::new();
        draw(&mut path);
        path.finish().expect("it isn't empty")
    };
    // In pixels of `byo-logo@2x.png`
    let to = |x: f32, y: f32| ((x - 53.0) / 362.0, (y - 53.0) / 362.0);
    struct Pen<'a, F: Fn(f32, f32) -> (f32, f32)>(&'a mut PathBuilder, F);
    impl<F: Fn(f32, f32) -> (f32, f32)> Pen<'_, F> {
        fn go(&mut self, all: &[(f32, f32)]) {
            for (i, (x, y)) in all.iter().enumerate() {
                let (x, y) = (self.1)(*x, *y);
                match i {
                    0 => self.0.move_to(x, y),
                    _ => self.0.line_to(x, y),
                }
            }
        }
        fn bend(&mut self, a: (f32, f32), b: (f32, f32), c: (f32, f32)) {
            let (a, b, c) = ((self.1)(a.0, a.1), (self.1)(b.0, b.1), (self.1)(c.0, c.1));
            self.0.cubic_to(a.0, a.1, b.0, b.1, c.0, c.1);
        }
        fn line(&mut self, x: f32, y: f32) {
            let (x, y) = (self.1)(x, y);
            self.0.line_to(x, y);
        }
        /// Clockwise, or the other way around for a hole
        fn ring(&mut self, x: f32, y: f32, r: (f32, f32), is_hole: bool) {
            let (w, h) = (if is_hole { -r.0 } else { r.0 }, r.1);
            let (cw, ch) = (w * 0.5523, h * 0.5523);
            self.go(&[(x, y - h)]);
            self.bend((x + cw, y - h), (x + w, y - ch), (x + w, y));
            self.bend((x + w, y + ch), (x + cw, y + h), (x, y + h));
            self.bend((x - cw, y + h), (x - w, y + ch), (x - w, y));
            self.bend((x - w, y - ch), (x - cw, y - h), (x, y - h));
        }
    }
    let b = of(&|path| {
        let mut pen = Pen(path, to);
        pen.go(&[(53.0, 53.0), (195.0, 53.0)]);
        pen.bend((262.0, 53.0), (296.0, 92.0), (296.0, 148.0));
        pen.bend((296.0, 183.0), (281.0, 207.0), (256.0, 222.0));
        pen.bend((302.0, 230.0), (330.0, 261.0), (330.0, 309.0));
        pen.bend((330.0, 374.0), (282.0, 415.0), (208.0, 415.0));
        pen.line(53.0, 415.0);
        pen.0.close();
        // The holes go the other way around.
        pen.go(&[(150.0, 128.0), (150.0, 191.0), (168.0, 191.0)]);
        pen.bend((196.0, 191.0), (209.0, 180.0), (209.0, 159.0));
        pen.bend((209.0, 139.0), (197.0, 128.0), (168.0, 128.0));
        pen.0.close();
        pen.go(&[(150.0, 267.0), (150.0, 341.0), (174.0, 341.0)]);
        pen.bend((217.0, 341.0), (235.0, 330.0), (235.0, 304.0));
        pen.bend((235.0, 279.0), (215.0, 267.0), (174.0, 267.0));
        pen.0.close();
    });
    let y = of(&|path| {
        let mut pen = Pen(path, to);
        pen.go(&[
            (310.0, 53.0),
            (408.0, 53.0),
            (473.0, 177.0),
            (535.0, 53.0),
            (634.0, 53.0),
            (440.0, 415.0),
            (344.0, 415.0),
            (426.0, 262.0),
        ]);
        pen.0.close();
    });
    let o = of(&|path| {
        let mut pen = Pen(path, to);
        pen.ring(789.5, 234.0, (181.5, 181.0), false);
        pen.0.close();
        pen.ring(789.5, 234.0, (92.5, 95.0), true);
        pen.0.close();
    });
    [b, y, o]
}
