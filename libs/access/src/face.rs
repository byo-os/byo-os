//! Moving the pointer with the head or the eyes, from a few points of a face in a picture. No picture is kept.

/// Where things are in a picture, in its pixels. Left is what is left in the picture of a mirror.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Points {
    pub eyes: [[f64; 2]; 2],
    pub nose: [f64; 2],
    pub mouth: [[f64; 2]; 2],
}

/// The pose of a head, without how far away it is
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pose {
    /// The nose is further to the side, or lower, than between the eyes and the mouth, as a share of the distance of the eyes.
    pub x: f64,
    pub y: f64,
    /// How far the head is tilted to a shoulder, in radians
    pub tilt: f64,
    /// How wide the mouth is
    pub smile: f64,
}

pub fn pose(points: &Points) -> Option<Pose> {
    let [a, b] = points.eyes;
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let between = dx.hypot(dy);
    if between.is_nan() || between < 4.0 {
        return None;
    }
    let tilt = dy.atan2(dx);
    let middle = |p: [[f64; 2]; 2]| [(p[0][0] + p[1][0]) / 2.0, (p[0][1] + p[1][1]) / 2.0];
    let (eyes, mouth) = (middle(points.eyes), middle(points.mouth));
    let face = [(eyes[0] + mouth[0]) / 2.0, (eyes[1] + mouth[1]) / 2.0];
    let (x, y) = (points.nose[0] - face[0], points.nose[1] - face[1]);
    let (sin, cos) = tilt.sin_cos();
    let [m, n] = points.mouth;
    Some(Pose {
        x: (x * cos + y * sin) / between,
        y: (y * cos - x * sin) / between,
        tilt,
        smile: (n[0] - m[0]).hypot(n[1] - m[1]) / between,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Gesture {
    Smile,
    TiltLeft,
    TiltRight,
}

/// Measures so many pictures before it knows what someone looks like who does nothing
const CALIBRATES: u32 = 15;
/// What is hardly a movement, as a share of the distance of the eyes
const DEAD: f64 = 0.025;
const SMILE: f64 = 0.14;
const TILT: f64 = 0.28;
/// So many pictures in a row have to show a gesture.
const HOLDS: u32 = 3;

/// Moves the pointer like a stick: the further the head is turned, the faster it is.
#[derive(Debug, Clone, Default)]
pub struct Head {
    rest: Pose,
    count: u32,
    held: u32,
    shown: Option<Gesture>,
}

impl Head {
    pub fn is_ready(&self) -> bool {
        self.count >= CALIBRATES
    }

    /// Whoever moves their chair begins again.
    pub fn recenter(&mut self) {
        *self = Self::default();
    }

    /// Returns how fast the pointer is to move, in pixels per second, and a gesture when it begins.
    pub fn update(&mut self, pose: Pose, speed: f64) -> ([f64; 2], Option<Gesture>) {
        if !self.is_ready() {
            self.count += 1;
            let part = 1.0 / f64::from(self.count);
            let mix = |old: f64, new: f64| old + (new - old) * part;
            self.rest = Pose {
                x: mix(self.rest.x, pose.x),
                y: mix(self.rest.y, pose.y),
                tilt: mix(self.rest.tilt, pose.tilt),
                smile: mix(self.rest.smile, pose.smile),
            };
            return ([0.0; 2], None);
        }
        let now = match pose {
            p if p.tilt - self.rest.tilt > TILT => Some(Gesture::TiltRight),
            p if p.tilt - self.rest.tilt < -TILT => Some(Gesture::TiltLeft),
            p if p.smile - self.rest.smile > SMILE => Some(Gesture::Smile),
            _ => None,
        };
        let mut begins = None;
        if now.is_none() {
            (self.held, self.shown) = (0, None);
        } else if self.shown.is_none() {
            self.held += 1;
            if self.held >= HOLDS {
                self.shown = now;
                begins = now;
            }
        }
        // While someone does something with their face, the pointer stays where it is.
        let by = match now {
            Some(_) => [0.0; 2],
            None => [pose.x - self.rest.x, pose.y - self.rest.y].map(|by| {
                let far = (by.abs() - DEAD).max(0.0);
                by.signum() * (far / 0.2).min(1.5).powf(1.5) * speed
            }),
        };
        // People slide down in their chairs.
        if now.is_none() && by == [0.0; 2] {
            self.rest.x += (pose.x - self.rest.x) * 0.01;
            self.rest.y += (pose.y - self.rest.y) * 0.01;
        }
        (by, begins)
    }
}

/// A gray picture of one eye, in rows
#[derive(Debug, Clone)]
pub struct Patch {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

/// Where the pupil is in it, from 0 to 1 in each direction: the point that most edges point away from, and that is dark. This is
/// how Timm and Barth find it, 2011.
pub fn pupil(patch: &Patch) -> Option<[f64; 2]> {
    let (w, h) = (patch.width, patch.height);
    if w < 8 || h < 5 || patch.pixels.len() < w * h || w * h > 4096 {
        return None;
    }
    let at = |x: usize, y: usize| f64::from(patch.pixels[y * w + x]);
    let mut edges = Vec::new();
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let (gx, gy) = (at(x + 1, y) - at(x - 1, y), at(x, y + 1) - at(x, y - 1));
            edges.push((x as f64, y as f64, gx, gy, gx.hypot(gy)));
        }
    }
    let mean = edges.iter().map(|e| e.4).sum::<f64>() / edges.len() as f64;
    let spread =
        (edges.iter().map(|e| (e.4 - mean).powi(2)).sum::<f64>() / edges.len() as f64).sqrt();
    edges.retain(|e| e.4 > mean + spread * 0.5 && e.4 > 4.0);
    if edges.len() < 6 {
        return None;
    }
    let mut best = (0.0, [0.0; 2]);
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let (cx, cy) = (x as f64, y as f64);
            let one = |(ex, ey, gx, gy, length): &(f64, f64, f64, f64, f64)| {
                let (dx, dy) = (ex - cx, ey - cy);
                let far = dx.hypot(dy).max(1e-6);
                ((dx * gx + dy * gy) / (far * length)).max(0.0).powi(2)
            };
            let score = edges.iter().map(one).sum::<f64>() * (255.0 - at(x, y));
            if score > best.0 {
                best = (score, [(cx + 0.5) / w as f64, (cy + 0.5) / h as f64]);
            }
        }
    }
    (best.0 > 0.0).then_some(best.1)
}

/// What is measured for where someone looks: the pupil, and the pose of the head
pub type Look = [f64; 4];

/// So many numbers say how a look becomes a place.
const TERMS: usize = 7;

/// Learned from looks at points that are known
#[derive(Debug, Clone, PartialEq)]
pub struct Gaze([[f64; TERMS]; 2]);

fn terms(look: &Look) -> [f64; TERMS] {
    let [x, y, a, b] = *look;
    [1.0, x, y, x * y, x * x, a, b]
}

impl Gaze {
    /// `seen` has the looks and where they went. It needs at least nine points.
    pub fn learn(seen: &[(Look, [f64; 2])]) -> Option<Self> {
        if seen.len() < 9 {
            return None;
        }
        // The smallest squares, with a bit that keeps numbers small, so that few points don't lead to wild ones.
        let mut left = [[0.0; TERMS]; TERMS];
        let mut right = [[0.0; 2]; TERMS];
        for (look, place) in seen {
            let t = terms(look);
            for i in 0..TERMS {
                for j in 0..TERMS {
                    left[i][j] += t[i] * t[j];
                }
                for k in 0..2 {
                    right[i][k] += t[i] * place[k];
                }
            }
        }
        for (i, row) in left.iter_mut().enumerate().skip(1) {
            row[i] += 1e-5 * seen.len() as f64;
        }
        solve(left, right).map(Self)
    }

    pub fn place(&self, look: &Look) -> [f64; 2] {
        let t = terms(look);
        self.0
            .map(|row| row.iter().zip(t).map(|(a, b)| a * b).sum())
    }

    pub fn to_text(&self) -> String {
        let all: Vec<String> = self.0.iter().flatten().map(|n| format!("{n:.6}")).collect();
        all.join(" ")
    }

    pub fn parse(text: &str) -> Option<Self> {
        let all: Vec<f64> = text
            .split_whitespace()
            .map_while(|n| n.parse().ok())
            .collect();
        if all.len() != TERMS * 2 || all.iter().any(|n| !n.is_finite()) {
            return None;
        }
        Some(Self(std::array::from_fn(|k| {
            std::array::from_fn(|i| all[k * TERMS + i])
        })))
    }
}

/// Gauss's way, with the largest number of each column first
fn solve(
    mut left: [[f64; TERMS]; TERMS],
    mut right: [[f64; 2]; TERMS],
) -> Option<[[f64; TERMS]; 2]> {
    for i in 0..TERMS {
        let best = (i..TERMS).max_by(|a, b| left[*a][i].abs().total_cmp(&left[*b][i].abs()))?;
        if left[best][i].abs() < 1e-12 {
            return None;
        }
        left.swap(i, best);
        right.swap(i, best);
        for j in 0..TERMS {
            if j == i {
                continue;
            }
            let part = left[j][i] / left[i][i];
            let (row, side) = (left[i], right[i]);
            (0..TERMS).for_each(|k| left[j][k] -= row[k] * part);
            (0..2).for_each(|k| right[j][k] -= side[k] * part);
        }
    }
    Some(std::array::from_fn(|k| {
        std::array::from_fn(|i| right[i][k] / left[i][i])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(x: f64, y: f64, smile: f64, tilt: f64) -> Points {
        let (sin, cos) = f64::sin_cos(tilt);
        let turn = |p: [f64; 2]| {
            [
                200.0 + p[0] * cos - p[1] * sin,
                200.0 + p[0] * sin + p[1] * cos,
            ]
        };
        Points {
            eyes: [turn([-30.0, -30.0]), turn([30.0, -30.0])],
            nose: turn([x * 60.0, y * 60.0]),
            mouth: [turn([-22.0 - smile, 30.0]), turn([22.0 + smile, 30.0])],
        }
    }

    #[test]
    fn poses() {
        let p = pose(&face(0.1, -0.05, 0.0, 0.3)).unwrap();
        assert!(
            (p.x - 0.1).abs() < 1e-6 && (p.y + 0.05).abs() < 1e-6 && (p.tilt - 0.3).abs() < 1e-6
        );
        let mut nobody = face(0.0, 0.0, 0.0, 0.0);
        nobody.eyes[1] = nobody.eyes[0];
        assert_eq!(pose(&nobody), None);
    }

    #[test]
    fn a_head_moves_the_pointer() {
        let mut head = Head::default();
        let at = |x, y, smile, tilt| pose(&face(x, y, smile, tilt)).unwrap();
        for _ in 0..CALIBRATES {
            assert_eq!(head.update(at(0.05, 0.1, 0.0, 0.0), 800.0).0, [0.0; 2]);
        }
        assert_eq!(head.update(at(0.06, 0.1, 0.0, 0.0), 800.0).0, [0.0; 2]);
        let (by, _) = head.update(at(0.2, 0.1, 0.0, 0.0), 800.0);
        assert!(by[0] > 100.0 && by[1].abs() < 1.0, "{by:?}");
        let smiles: Vec<_> = (0..6)
            .filter_map(|_| head.update(at(0.2, 0.1, 8.0, 0.0), 800.0).1)
            .collect();
        assert_eq!(smiles, [Gesture::Smile]);
        head.update(at(0.05, 0.1, 0.0, 0.0), 800.0);
        let tilts: Vec<_> = (0..6)
            .filter_map(|_| head.update(at(0.05, 0.1, 0.0, -0.4), 800.0).1)
            .collect();
        assert_eq!(tilts, [Gesture::TiltLeft]);
    }

    #[test]
    fn pupils() {
        let (width, height) = (40, 20);
        for (px, py) in [(12.0, 9.0), (20.0, 10.0), (29.0, 11.0)] {
            let pixels = (0..width * height).map(|i| {
                let (x, y) = ((i % width) as f64, (i / width) as f64);
                let far = (x - px).hypot(y - py);
                (if far < 5.0 {
                    30.0
                } else {
                    200.0 + (x * 7.0).sin() * 5.0
                }) as u8
            });
            let found = pupil(&Patch {
                width,
                height,
                pixels: pixels.collect(),
            })
            .unwrap();
            assert!(
                (found[0] * 40.0 - px - 0.5).abs() < 1.6
                    && (found[1] * 20.0 - py - 0.5).abs() < 1.6,
                "{found:?}"
            );
        }
        assert_eq!(
            pupil(&Patch {
                width: 40,
                height: 20,
                pixels: vec![128; 800]
            }),
            None
        );
    }

    #[test]
    fn gaze_is_learned() {
        let truth = |l: &Look| {
            [
                (l[0] - 0.3) * 4000.0 + l[2] * 900.0,
                (l[1] - 0.4) * 5000.0 + l[3] * 700.0,
            ]
        };
        let mut seen = Vec::new();
        for i in 0..27 {
            let f = f64::from(i);
            let look = [
                0.35 + 0.1 * f64::from(i % 3),
                0.45 + 0.05 * f64::from(i / 3 % 3),
                (f * 1.7).sin() * 0.05,
                (f * 2.3).cos() * 0.05,
            ];
            seen.push((look, truth(&look)));
        }
        let gaze = Gaze::learn(&seen).unwrap();
        let look = [0.47, 0.52, 0.01, -0.02];
        let (is, should) = (gaze.place(&look), truth(&look));
        assert!(
            (is[0] - should[0]).abs() < 30.0 && (is[1] - should[1]).abs() < 30.0,
            "{is:?} {should:?}"
        );
        let again = Gaze::parse(&gaze.to_text()).unwrap();
        assert!((again.place(&look)[0] - is[0]).abs() < 0.1);
        assert_eq!(Gaze::parse("1 2 3"), None);
        assert_eq!(Gaze::learn(&seen[..4]), None);
    }
}
