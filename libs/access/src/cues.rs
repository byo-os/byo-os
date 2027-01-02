//! Dots at the edges of the screen that move as the car does, so that eyes see what the body feels. They go the other way than
//! the car, as what is outside does.

/// Strong shaking, such as from a pothole, isn't shown as it is.
const MOST: f64 = 4.0;
/// How much of a dot's place follows a change of speed: pixels for a meter per second squared
const PULL: f64 = 260.0;
/// Without a force, dots slow down.
const SLOWS: f64 = 1.1;
/// Gravity is what stays the same for so many seconds.
const GRAVITY: f64 = 4.0;
/// Less than this is noise.
const QUIET: f64 = 0.12;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dot {
    pub x: f64,
    pub y: f64,
    pub radius: f64,
    pub opacity: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Cues {
    gravity: Option<[f64; 3]>,
    speed: [f64; 2],
    offset: [f64; 2],
    force: [f64; 2],
}

impl Cues {
    /// What a sensor says, in meters per second squared: to the right, up and out of the screen, as it is held. `dt` is how long
    /// it was since the last time, in seconds.
    pub fn measured(&mut self, a: [f64; 3], dt: f64) {
        if a.iter().any(|a| !a.is_finite()) {
            return;
        }
        let Some(gravity) = &mut self.gravity else {
            self.gravity = Some(a);
            return;
        };
        let part = (dt / GRAVITY).clamp(0.0, 1.0);
        let rest: [f64; 3] = std::array::from_fn(|i| a[i] - gravity[i]);
        (0..3).for_each(|i| gravity[i] += rest[i] * part);
        // Forward is where gravity doesn't point: into the screen if it is upright, or up along it if it lies flat.
        let length = gravity.iter().map(|g| g * g).sum::<f64>().sqrt().max(1e-6);
        let (up, out) = (gravity[1] / length, gravity[2] / length);
        let forward = rest[1] * out - rest[2] * up;
        let limit = |a: f64| {
            if a.abs() < QUIET {
                0.0
            } else {
                a.clamp(-MOST, MOST)
            }
        };
        self.force = [limit(rest[0]), limit(forward)];
    }

    /// Returns whether something still moves.
    pub fn advance(&mut self, dt: f64) -> bool {
        let dt = dt.clamp(0.0, 0.1);
        for i in 0..2 {
            // To the right is to the left, and forward is down, towards whoever looks at it.
            let way = if i == 0 { -1.0 } else { 1.0 };
            self.speed[i] += (way * self.force[i] * PULL - self.speed[i] * SLOWS) * dt;
            self.offset[i] += self.speed[i] * dt;
        }
        self.force != [0.0; 2] || self.speed.iter().any(|s| s.abs() > 1.0)
    }

    /// The dots on a screen of that size. Those in the middle would only be in the way, so there are none.
    pub fn dots(&self, width: f64, height: f64, is_many: bool) -> Vec<Dot> {
        let gap = if is_many { 64.0 } else { 96.0 };
        let (columns, rows) = (
            (width / gap).ceil() as i64 + 1,
            (height / gap).ceil() as i64 + 1,
        );
        let edge = (width.min(height) * 0.16).clamp(40.0, 130.0);
        let along = |i: i64, count: i64, offset: f64| {
            (i as f64 * gap + offset).rem_euclid(count as f64 * gap) - gap / 2.0
        };
        let mut dots = Vec::new();
        for (row, column) in (0..rows).flat_map(|r| (0..columns).map(move |c| (r, c))) {
            let shift = if row % 2 == 0 { 0.0 } else { gap / 2.0 };
            let x = along(column, columns, self.offset[0] + shift);
            let y = along(row, rows, self.offset[1]);
            let far = x.min(width - x).min(y.min(height - y));
            let opacity = (1.0 - far / edge).clamp(0.0, 1.0);
            if opacity > 0.05 && far > -8.0 {
                dots.push(Dot {
                    x,
                    y,
                    radius: 5.0,
                    opacity: opacity.sqrt(),
                });
            }
        }
        dots
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: f64 = 9.81;

    fn drive(a: [f64; 3], rest: [f64; 3]) -> Cues {
        let mut cues = Cues::default();
        cues.measured(rest, 0.02);
        for _ in 0..25 {
            cues.measured(std::array::from_fn(|i| rest[i] + a[i]), 0.02);
            cues.advance(0.02);
        }
        cues
    }

    #[test]
    fn dots_go_the_other_way() {
        // Upright: speeding up pushes out of the back of the screen.
        let upright = [0.0, G, 0.0];
        assert!(drive([1.0, 0.0, 0.0], upright).offset[0] < -5.0);
        assert!(drive([0.0, 0.0, -1.0], upright).offset[1] > 5.0);
        // Flat on a table: it is the upper edge.
        assert!(drive([0.0, 1.0, 0.0], [0.0, 0.0, G]).offset[1] > 5.0);
        assert!(drive([0.0; 3], upright).offset == [0.0; 2]);
    }

    #[test]
    fn they_rest_and_stay_at_the_edges() {
        let mut cues = drive([2.0, 0.0, 0.0], [0.0, G, 0.0]);
        cues.force = [0.0; 2];
        assert!((0..1000).any(|_| !cues.advance(0.02)));
        let dots = cues.dots(1200.0, 800.0, false);
        assert!(dots.len() > 20);
        assert!(
            dots.iter()
                .all(|d| !(200.0..1000.0).contains(&d.x) || !(200.0..600.0).contains(&d.y))
        );
    }

    #[test]
    fn broken_sensors() {
        let mut cues = Cues::default();
        cues.measured([f64::NAN; 3], 0.1);
        cues.measured([0.0, G, 0.0], 0.1);
        cues.measured([1e9, 1e9, -1e9], 1e9);
        cues.advance(5.0);
        assert!(cues.offset.iter().all(|o| o.is_finite()));
    }
}
