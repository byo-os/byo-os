//! Things in space, drawn with triangles and without a GPU. It is enough for a few thousand of them.

use tiny_skia::{Path, PathSegment};

use crate::draw::{Color, Sheet, rows};

pub type V3 = [f32; 3];

pub fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `a` and so much of `b`
pub fn along(a: V3, b: V3, much: f32) -> V3 {
    [0, 1, 2].map(|i| a[i] + b[i] * much)
}

pub fn less(a: V3, b: V3) -> V3 {
    along(a, b, -1.0)
}

pub fn unit(a: V3) -> V3 {
    let long = dot(a, a).sqrt().max(1e-6);
    a.map(|x| x / long)
}

/// Where something is, how it is turned, and how large it is: three columns and a point
#[derive(Debug, Clone, Copy)]
pub struct Place {
    pub axes: [V3; 3],
    pub at: V3,
}

impl Place {
    pub fn at(at: V3) -> Self {
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        Self { axes, at }
    }

    /// Around an axis: 0 is X, 1 is Y and 2 is Z
    pub fn turn(mut self, axis: usize, angle: f32) -> Self {
        let (sin, cos) = angle.sin_cos();
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let (x, y) = (self.axes[a], self.axes[b]);
        self.axes[a] = along(x.map(|v| v * cos), y, sin);
        self.axes[b] = along(y.map(|v| v * cos), x, -sin);
        self
    }

    pub fn size(mut self, size: V3) -> Self {
        for i in 0..3 {
            self.axes[i] = self.axes[i].map(|v| v * size[i]);
        }
        self
    }

    pub fn all(self, size: f32) -> Self {
        self.size([size; 3])
    }

    /// Something in this one
    pub fn then(self, inner: Self) -> Self {
        Self {
            axes: inner.axes.map(|a| self.way(a)),
            at: self.point(inner.at),
        }
    }

    pub fn way(&self, v: V3) -> V3 {
        [0, 1, 2].map(|i| self.axes[0][i] * v[0] + self.axes[1][i] * v[1] + self.axes[2][i] * v[2])
    }

    pub fn point(&self, v: V3) -> V3 {
        along(self.way(v), self.at, 1.0)
    }

    /// Normals stay at a right angle, also if the axes have different lengths.
    fn normal(&self, n: V3) -> V3 {
        let part = |i: usize| {
            let a = self.axes[i];
            a.map(|x| x / dot(a, a).max(1e-9))
        };
        let (x, y, z) = (part(0), part(1), part(2));
        unit([0, 1, 2].map(|i| x[i] * n[0] + y[i] * n[1] + z[i] * n[2]))
    }

    /// Where Z points from one place to another
    pub fn from_to(from: V3, to: V3) -> Self {
        let z = unit(less(to, from));
        let up = if z[1].abs() > 0.95 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let x = unit(cross(up, z));
        Self {
            axes: [x, cross(z, x), z],
            at: from,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Corner {
    pub at: V3,
    pub normal: V3,
    pub uv: [f32; 2],
}

#[derive(Debug, Clone, Default)]
pub struct Mesh {
    pub corners: Vec<Corner>,
    pub faces: Vec<[u32; 3]>,
}

impl Mesh {
    /// A soft surface. The function gets two numbers from 0 to 1.
    pub fn surface(wide: usize, high: usize, f: impl Fn(f32, f32) -> V3) -> Self {
        let mut mesh = Self::default();
        let step = 0.002;
        for j in 0..=high {
            for i in 0..=wide {
                let (u, v) = (i as f32 / wide as f32, j as f32 / high as f32);
                // At the poles, one of the directions is nothing, so look a bit beside them.
                let m = v.clamp(0.004, 0.996);
                let du = less(f(u + step, m), f(u - step, m));
                let dv = less(f(u, m + step), f(u, m - step));
                mesh.corners.push(Corner {
                    at: f(u, v),
                    normal: unit(cross(dv, du)),
                    uv: [u, v],
                });
            }
        }
        let line = wide as u32 + 1;
        for j in 0..high as u32 {
            for i in 0..wide as u32 {
                let a = j * line + i;
                mesh.faces.push([a, a + 1, a + line]);
                mesh.faces.push([a + 1, a + line + 1, a + line]);
            }
        }
        mesh
    }

    /// With a radius of 1
    pub fn ball(wide: usize) -> Self {
        use std::f32::consts::{PI, TAU};
        Self::surface(wide, wide / 2, |u, v| {
            let (sin, cos) = (v * PI).sin_cos();
            [(u * TAU).cos() * sin, cos, (u * TAU).sin() * sin]
        })
    }

    /// From 0 to 1 along Z, with a radius of 1, and open at both ends
    pub fn tube(wide: usize) -> Self {
        use std::f32::consts::TAU;
        Self::surface(wide, 1, |u, v| [(u * TAU).cos(), (u * TAU).sin(), v])
    }

    /// From -1 to 1 in all directions. Each side goes from 0 to 1 in `uv`.
    pub fn cube() -> Self {
        let mut mesh = Self::default();
        for axis in 0..3 {
            for side in [-1.0, 1.0] {
                let (mut n, mut a, mut b) = ([0.0; 3], [0.0; 3], [0.0; 3]);
                (n[axis], a[(axis + 1) % 3], b[(axis + 2) % 3]) = (side, 1.0, 1.0);
                let first = mesh.corners.len() as u32;
                for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    mesh.corners.push(Corner {
                        at: along(along(n, a, x), b, y),
                        normal: n,
                        uv: [x * 0.5 + 0.5, y * 0.5 + 0.5],
                    });
                }
                mesh.faces.push([first, first + 1, first + 2]);
                mesh.faces.push([first, first + 2, first + 3]);
            }
        }
        mesh
    }

    pub fn quad(at: [V3; 4], normal: V3, uv: [[f32; 2]; 4]) -> Self {
        let corners = (0..4)
            .map(|i| Corner {
                at: at[i],
                normal,
                uv: uv[i],
            })
            .collect();
        Self {
            corners,
            faces: vec![[0, 1, 2], [0, 2, 3]],
        }
    }

    /// A flat shape that gets thick: from -1 to 1 along Z. Y goes up, other than in the shape.
    pub fn thick(path: &Path) -> Self {
        let lines = flat(path);
        let mut mesh = Self::default();
        for (front, normal) in [(1.0, [0.0, 0.0, 1.0]), (-1.0, [0.0, 0.0, -1.0])] {
            for [a, b, c, d] in slabs(&lines) {
                let first = mesh.corners.len() as u32;
                for (x, y) in [a, b, c, d] {
                    mesh.corners.push(Corner {
                        at: [x, -y, front],
                        normal,
                        uv: [x, y],
                    });
                }
                mesh.faces.push([first, first + 1, first + 2]);
                mesh.faces.push([first, first + 2, first + 3]);
            }
        }
        for ((ax, ay), (bx, by)) in lines {
            let normal = unit([by - ay, bx - ax, 0.0]);
            let sides = [
                [ax, -ay, 1.0],
                [bx, -by, 1.0],
                [bx, -by, -1.0],
                [ax, -ay, -1.0],
            ];
            let uv = [[ax, ay], [bx, by], [bx, by], [ax, ay]];
            mesh.add(Self::quad(sides, normal, uv));
        }
        mesh
    }

    /// The same with a round rim around it, which catches the light. It goes outward, so what is in front stays as large as it was.
    pub fn round(path: &Path, rim: f32, fine: u32) -> Self {
        let lines: Vec<_> = flat(path).into_iter().filter(|(a, b)| a != b).collect();
        let mut mesh = Self::default();
        for (side, normal) in [(1.0, [0.0, 0.0, 1.0]), (-1.0, [0.0, 0.0, -1.0])] {
            for corners in slabs(&lines) {
                let at = corners.map(|(x, y)| [x, -y, side]);
                mesh.add(Self::quad(at, normal, corners.map(|(x, y)| [x, y])));
            }
        }
        let outward = |((ax, ay), (bx, by)): Line| unit([by - ay, bx - ax, 0.0]);
        // Lines that belong together come one after the other.
        let mut from = 0;
        while from < lines.len() {
            let begins = |i: usize| i == lines.len() || lines[i].0 != lines[i - 1].1;
            let end = (from + 1..=lines.len()).find(|i| begins(*i));
            let all = &lines[from..end.unwrap_or(lines.len())];
            from += all.len();
            for (i, line) in all.iter().enumerate() {
                let own = outward(*line);
                let before = all[(i + all.len() - 1) % all.len()];
                let after = all[(i + 1) % all.len()];
                let ends = [(line.0, before), (line.1, after)].map(|(p, next)| {
                    let other = outward(next);
                    let same = dot(own, other);
                    let sum = along(own, other, 1.0).map(|v| v / (1.0 + same).max(0.3));
                    // Curves are smooth, and corners aren't.
                    let normal = if same > 0.8 { unit(sum) } else { own };
                    ([p.0, -p.1, 0.0], sum, normal)
                });
                let first = mesh.corners.len() as u32;
                let steps = fine * 2 + 1;
                for k in 0..=steps {
                    let side = if k <= fine { 1.0 } else { -1.0 };
                    let part = k.min(steps - k) as f32 / fine as f32;
                    let (sin, cos) = (part * std::f32::consts::FRAC_PI_2).sin_cos();
                    for (p, sum, normal) in ends {
                        let mut at = along(p, sum, rim * sin);
                        at[2] = side * (1.0 - RIM + RIM * cos);
                        let mut normal = normal.map(|n| n * sin);
                        normal[2] = side * cos;
                        let uv = [p[0], -p[1]];
                        mesh.corners.push(Corner { at, normal, uv });
                    }
                }
                for k in 0..steps {
                    let a = first + k * 2;
                    mesh.faces.extend([[a, a + 1, a + 3], [a, a + 3, a + 2]]);
                }
            }
        }
        mesh
    }

    pub fn add(&mut self, other: Self) {
        let first = self.corners.len() as u32;
        self.corners.extend(other.corners);
        self.faces
            .extend(other.faces.iter().map(|f| f.map(|i| i + first)));
    }

    pub fn placed(mut self, place: &Place) -> Self {
        for corner in &mut self.corners {
            corner.at = place.point(corner.at);
            corner.normal = place.normal(corner.normal);
        }
        self
    }
}

pub type Line = ((f32, f32), (f32, f32));

/// How much of half of its depth a round rim takes
const RIM: f32 = 0.45;

/// The edges of a shape, with curves as short lines
pub fn flat(path: &Path) -> Vec<Line> {
    let mut all = Vec::new();
    let (mut start, mut at) = ((0.0, 0.0), (0.0, 0.0));
    let mut go = |at: &mut (f32, f32), to: (f32, f32)| {
        if *at != to {
            all.push((*at, to));
        }
        *at = to;
    };
    for part in path.segments() {
        match part {
            PathSegment::MoveTo(p) => {
                start = (p.x, p.y);
                at = start;
            }
            PathSegment::LineTo(p) => go(&mut at, (p.x, p.y)),
            PathSegment::QuadTo(a, b) => {
                let from = at;
                for i in 1..=6 {
                    let t = i as f32 / 6.0;
                    let s = 1.0 - t;
                    let of = |x: f32, y: f32, z: f32| s * s * x + 2.0 * s * t * y + t * t * z;
                    go(&mut at, (of(from.0, a.x, b.x), of(from.1, a.y, b.y)));
                }
            }
            PathSegment::CubicTo(a, b, c) => {
                let from = at;
                for i in 1..=10 {
                    let t = i as f32 / 10.0;
                    let s = 1.0 - t;
                    let of = |x: f32, y: f32, z: f32, w: f32| {
                        s * s * s * x + 3.0 * s * s * t * y + 3.0 * s * t * t * z + t * t * t * w
                    };
                    let to = (of(from.0, a.x, b.x, c.x), of(from.1, a.y, b.y, c.y));
                    go(&mut at, to);
                }
            }
            PathSegment::Close => go(&mut at, start),
        }
    }
    all
}

/// Cuts a shape into pieces with four corners, between all heights where an edge begins or ends
fn slabs(lines: &[Line]) -> Vec<[(f32, f32); 4]> {
    let mut heights: Vec<f32> = lines.iter().flat_map(|(a, b)| [a.1, b.1]).collect();
    heights.sort_by(f32::total_cmp);
    heights.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
    let mut all = Vec::new();
    for pair in heights.windows(2) {
        let (top, bottom) = (pair[0], pair[1]);
        let middle = (top + bottom) / 2.0;
        let mut cut: Vec<(f32, f32, f32)> = lines
            .iter()
            .filter(|(a, b)| (a.1 < middle) != (b.1 < middle))
            .map(|(a, b)| {
                let at = |y: f32| a.0 + (b.0 - a.0) * (y - a.1) / (b.1 - a.1);
                (at(middle), at(top), at(bottom))
            })
            .collect();
        cut.sort_by(|a, b| a.0.total_cmp(&b.0));
        for sides in cut.as_chunks::<2>().0 {
            let [(_, a, d), (_, b, c)] = *sides;
            all.push([(a, top), (b, top), (c, bottom), (d, bottom)]);
        }
    }
    all
}

/// What is known about a place that one sees
pub struct Hit {
    pub at: V3,
    pub normal: V3,
    pub uv: [f32; 2],
    /// To whoever looks at it
    pub eye: V3,
}

impl Hit {
    /// Light from a direction on something of a color, which shines
    pub fn lit(&self, color: Color, shine: f32) -> Color {
        let light = unit([0.45, 0.75, 0.55]);
        let normal = match dot(self.normal, self.eye) < 0.0 {
            true => self.normal.map(|n| -n),
            false => self.normal,
        };
        let front = dot(normal, light).max(0.0);
        let half = unit(along(light, self.eye, 1.0));
        let spot = dot(normal, half).max(0.0).powi(40) * shine;
        // A bit from the other side as well
        let back = dot(normal, [-0.6, -0.2, 0.3]).max(0.0) * 0.18;
        color.map(|c| c * (0.16 + 0.84 * front + back) + spot)
    }

    /// The way that a mirror would send a look
    pub fn mirror(&self) -> V3 {
        let much = 2.0 * dot(self.normal, self.eye);
        less(self.normal.map(|n| n * much), self.eye)
    }
}

#[derive(Clone, Copy)]
struct Pixel {
    /// 1 divided by how far it is, so 0 is where nothing is
    near: f32,
    color: [f32; 3],
}

/// A picture of space. What was drawn stays until it is cleared, so more can be added to it.
pub struct View {
    width: usize,
    height: usize,
    fine: usize,
    pixels: Vec<Pixel>,
    pub eye: Place,
    /// How long the view is: 1 is 90 degrees up and down
    pub long: f32,
}

const NEAR: f32 = 0.05;

/// How much of each corner there is at X = 0, and how it changes
type Shares = [(f32, f32); 3];

struct Ready {
    /// X and Y in pixels, and 1 / Z
    at: [V3; 3],
    corners: [Corner; 3],
}

impl Ready {
    /// How much of each corner there is on a line of pixels, and where it begins and ends
    fn line(&self, y: f32, width: usize) -> Option<(Shares, usize, usize)> {
        let [a, b, c] = self.at;
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if area.abs() < 1e-6 {
            return None;
        }
        let edge = |p: V3, q: V3| {
            let slope = -(q[1] - p[1]) / area;
            let start = ((q[0] - p[0]) * (y - p[1]) + (q[1] - p[1]) * p[0]) / area;
            (start, slope)
        };
        let parts = [edge(b, c), edge(c, a), edge(a, b)];
        let (mut from, mut to) = (0.0f32, width as f32);
        for (start, slope) in parts {
            if slope > 0.0 {
                from = from.max(-start / slope);
            } else if slope < 0.0 {
                to = to.min(-start / slope);
            } else if start < 0.0 {
                return None;
            }
        }
        let from = (from - 0.5).ceil().max(0.0) as usize;
        let to = (to - 0.5).ceil().max(0.0) as usize;
        (from < to.min(width)).then_some((parts, from, to.min(width)))
    }
}

impl View {
    /// `fine` is how many pixels are drawn for one, in each direction.
    pub fn new(sheet: &Sheet, fine: usize) -> Self {
        let width = sheet.map.width() as usize * fine;
        let height = sheet.map.height() as usize * fine;
        let empty = Pixel {
            near: 0.0,
            color: [0.0; 3],
        };
        Self {
            width,
            height,
            fine,
            pixels: vec![empty; width * height],
            eye: Place::at([0.0; 3]),
            long: 1.6,
        }
    }

    /// Looks from one place to another
    pub fn look(&mut self, from: V3, to: V3) {
        let z = unit(less(from, to));
        let x = unit(cross([0.0, 1.0, 0.0], z));
        self.eye = Place {
            axes: [x, cross(z, x), z],
            at: from,
        };
    }

    pub fn clear(&mut self, f: impl Fn(f32, f32) -> Color + Sync) {
        let (w, h) = (self.width as f32, self.height as f32);
        let fine = self.fine;
        rows(&mut self.pixels, self.width, |y, row| {
            // It has no edges, so one color for each pixel of the sheet is enough.
            for (x, pixels) in row.chunks_mut(fine).enumerate() {
                let color = f((x * fine) as f32 / w, y as f32 / h);
                pixels.fill(Pixel { near: 0.0, color });
            }
        });
    }

    fn seen(&self, v: V3) -> V3 {
        let to = less(v, self.eye.at);
        self.eye.axes.map(|a| dot(a, to))
    }

    /// Where a point is in the picture, if it isn't behind whoever looks: X and Y in pixels of the sheet, and how far.
    pub fn spot(&self, v: V3) -> Option<V3> {
        let [x, y, z] = self.seen(v);
        let far = -z;
        let size = self.height as f32 / 2.0 * self.long / self.fine as f32;
        let (w, h) = (self.width as f32, self.height as f32);
        let half = [w, h].map(|x| x / 2.0 / self.fine as f32);
        (far > NEAR).then(|| [half[0] + x / far * size, half[1] - y / far * size, far])
    }

    fn ready(&self, mesh: &Mesh) -> Vec<Ready> {
        let size = self.height as f32 / 2.0 * self.long;
        let (w, h) = (self.width as f32 / 2.0, self.height as f32 / 2.0);
        let seen: Vec<V3> = mesh.corners.iter().map(|c| self.seen(c.at)).collect();
        let mut all = Vec::with_capacity(mesh.faces.len());
        for face in &mesh.faces {
            let corners = face.map(|i| (seen[i as usize], mesh.corners[i as usize]));
            let mut add = |corners: [(V3, Corner); 3]| {
                let at = corners.map(|(v, _)| {
                    let near = 1.0 / -v[2];
                    [w + v[0] * near * size, h - v[1] * near * size, near]
                });
                all.push(Ready {
                    at,
                    corners: corners.map(|c| c.1),
                });
            };
            if corners.iter().all(|c| c.0[2] < -NEAR) {
                add(corners);
                continue;
            }
            // Cut off what is behind whoever looks.
            let mut left: Vec<(V3, Corner)> = Vec::new();
            for i in 0..3 {
                let (a, b) = (&corners[i], &corners[(i + 1) % 3]);
                let (is_a, is_b) = (a.0[2] < -NEAR, b.0[2] < -NEAR);
                if is_a {
                    left.push(*a);
                }
                if is_a != is_b {
                    let t = (-NEAR - 1e-4 - a.0[2]) / (b.0[2] - a.0[2]);
                    let of = |a: V3, b: V3| along(a, less(b, a), t);
                    let (p, q) = (&a.1, &b.1);
                    left.push((
                        of(a.0, b.0),
                        Corner {
                            at: of(p.at, q.at),
                            normal: of(p.normal, q.normal),
                            uv: [0, 1].map(|i| p.uv[i] + (q.uv[i] - p.uv[i]) * t),
                        },
                    ));
                }
            }
            for i in 2..left.len() {
                add([left[0], left[i - 1], left[i]]);
            }
        }
        all
    }

    /// Draws something where it isn't behind what is there. The function says what color each pixel has.
    pub fn draw(&mut self, mesh: &Mesh, color: impl Fn(&Hit) -> Color + Sync) {
        const BAND: usize = 4;
        let all = self.ready(mesh);
        let mut bands: Vec<Vec<u32>> = vec![Vec::new(); self.height.div_ceil(BAND)];
        for (i, t) in all.iter().enumerate() {
            let low = t.at.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
            let high = t.at.iter().map(|p| p[1]).fold(f32::MIN, f32::max);
            if high < 0.0 || low >= self.height as f32 {
                continue;
            }
            let (a, b) = (low.max(0.0) as usize / BAND, high as usize / BAND);
            let last = bands.len() - 1;
            bands[a..=b.min(last)]
                .iter_mut()
                .for_each(|band| band.push(i as u32));
        }
        // Only the rows where it is, so that little ones don't need threads
        let is_used = |band: &Vec<u32>| !band.is_empty();
        let Some(top) = bands.iter().position(is_used) else {
            return;
        };
        let end = bands.iter().rposition(is_used).map_or(0, |b| b + 1);
        let (top, end) = (top * BAND, (end * BAND).min(self.height));
        let eye = self.eye.at;
        let pixels = &mut self.pixels[top * self.width..end * self.width];
        rows(pixels, self.width, |y, row| {
            let y = y + top;
            let py = y as f32 + 0.5;
            // First what is in front, so that only what one sees needs a color
            let mut front: Vec<u32> = Vec::new();
            let (mut first, mut last) = (self.width, 0);
            for i in &bands[y / BAND] {
                let t = &all[*i as usize];
                let Some((parts, from, to)) = t.line(py, self.width) else {
                    continue;
                };
                if front.is_empty() {
                    front.resize(self.width, u32::MAX);
                }
                (first, last) = (first.min(from), last.max(to));
                // How near it is changes evenly along a line.
                let near = |x: f32| {
                    (0..3)
                        .map(|i| (parts[i].0 + parts[i].1 * x) * t.at[i][2])
                        .sum()
                };
                let px = from as f32 + 0.5;
                let (start, slope): (f32, f32) = (near(px), near(px + 1.0) - near(px));
                for x in from..to {
                    let near = start + slope * (x - from) as f32;
                    if near > row[x].near {
                        row[x].near = near;
                        front[x] = *i;
                    }
                }
            }
            for x in first..last {
                let Some(t) = all.get(front[x] as usize) else {
                    continue;
                };
                let Some((parts, ..)) = t.line(py, self.width) else {
                    continue;
                };
                let (px, near) = (x as f32 + 0.5, row[x].near);
                let w = [0, 1, 2].map(|i| (parts[i].0 + parts[i].1 * px) * t.at[i][2] / near);
                let of = |f: fn(&Corner) -> V3| {
                    let [p, q, r] = [0, 1, 2].map(|i| f(&t.corners[i]));
                    [0, 1, 2].map(|i| p[i] * w[0] + q[i] * w[1] + r[i] * w[2])
                };
                let at = of(|c| c.at);
                let uv = of(|c| [c.uv[0], c.uv[1], 0.0]);
                row[x].color = color(&Hit {
                    at,
                    normal: unit(of(|c| c.normal)),
                    uv: [uv[0], uv[1]],
                    eye: unit(less(eye, at)),
                });
            }
        });
    }

    /// What was drawn, and nothing where nothing is. The colors are multiplied with the alpha.
    pub fn picture(&self) -> Option<tiny_skia::Pixmap> {
        let (fine, width) = (self.fine, self.width);
        let share = 255.0 / (fine * fine) as f32;
        let size = [self.width, self.height].map(|v| (v / fine) as u32);
        let mut map = tiny_skia::Pixmap::new(size[0], size[1])?;
        rows(map.data_mut(), size[0] as usize * 4, |y, row| {
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let mut sum = [0.0; 4];
                for dy in 0..fine {
                    for p in &self.pixels[(y * fine + dy) * width + x * fine..][..fine] {
                        if p.near > 0.0 {
                            let [r, g, b] = p.color.map(|c| c.clamp(0.0, 1.0));
                            let all = [r, g, b, 1.0];
                            sum = [0, 1, 2, 3].map(|i| sum[i] + all[i]);
                        }
                    }
                }
                *pixel = sum.map(|c| (c * share).round() as u8);
            }
        });
        Some(map)
    }

    /// Puts it on a sheet of the size that it was made for, with soft edges
    pub fn onto(&self, sheet: &mut Sheet) {
        let (fine, width) = (self.fine, self.width);
        let share = 1.0 / (fine * fine) as f32;
        sheet.shade(|x, y| {
            let (x, y) = (x as usize * fine, y as usize * fine);
            let mut sum = [0.0; 3];
            for dy in 0..fine {
                for pixel in &self.pixels[(y + dy) * width + x..][..fine] {
                    sum = [0, 1, 2].map(|i| sum[i] + pixel.color[i].min(1.0));
                }
            }
            sum.map(|c| c * share)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_in_front() {
        let mut sheet = Sheet::new(40, 40);
        let mut view = View::new(&sheet, 2);
        view.look([0.0, 0.0, 5.0], [0.0; 3]);
        view.clear(|_, _| [0.0; 3]);
        let ball = |z: f32, size: f32| Mesh::ball(16).placed(&Place::at([0.0, 0.0, z]).all(size));
        view.draw(&ball(1.0, 0.5), |_| [1.0, 0.0, 0.0]);
        // It is larger, but behind the first.
        view.draw(&ball(-2.0, 2.0), |_| [0.0, 1.0, 0.0]);
        view.onto(&mut sheet);
        let at = |x: usize| &sheet.map.data()[(20 * 40 + x) * 4..][..3];
        assert_eq!(at(20), [255, 0, 0]);
        assert_eq!(at(12), [0, 255, 0]);
        assert_eq!(at(0), [0, 0, 0]);
    }

    #[test]
    fn behind_whoever_looks() {
        let mut sheet = Sheet::new(40, 40);
        let mut view = View::new(&sheet, 1);
        view.look([0.0; 3], [0.0, 0.0, -1.0]);
        view.clear(|_, _| [0.0; 3]);
        // A floor that begins far behind
        let floor = [
            [-9.0, -1.0, 9.0],
            [9.0, -1.0, 9.0],
            [9.0, -1.0, -99.0],
            [-9.0, -1.0, -99.0],
        ];
        view.draw(&Mesh::quad(floor, [0.0, 1.0, 0.0], [[0.0; 2]; 4]), |_| {
            [1.0; 3]
        });
        view.onto(&mut sheet);
        assert_eq!(sheet.map.data()[(38 * 40 + 20) * 4], 255);
        assert_eq!(sheet.map.data()[(5 * 40 + 20) * 4], 0);
    }

    #[test]
    fn letters_have_holes() {
        let [_, _, o] = crate::logo::letters();
        let all = slabs(&flat(&o));
        let middle = all.iter().filter(|s| s[0].1 <= 0.5 && s[2].1 > 0.5).count();
        assert_eq!(middle, 2);
    }

    #[test]
    fn turning() {
        let place = Place::at([1.0, 0.0, 0.0]).turn(1, std::f32::consts::FRAC_PI_2);
        let to = place.point([0.0, 0.0, 1.0]);
        assert!((to[0] - 2.0).abs() < 1e-5 && to[2].abs() < 1e-5, "{to:?}");
        let to = Place::from_to([0.0; 3], [0.0, 3.0, 0.0]).point([0.0, 0.0, 2.0]);
        assert!((to[1] - 2.0).abs() < 1e-5, "{to:?}");
    }
}
