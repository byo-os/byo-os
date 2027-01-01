//! A trackpad for the pointer of this computer: fingers on a view move it, and tap to click. What they mean is found out in
//! `byo_kit::gestures`, as for [`byo-trackpad`](../../../apps/trackpad), which does it for other devices.

use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::gestures::{Do, Gestures, Phase};
use byo_kit::motion::Point;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::props::{get, number};

/// The pointer that people have here
const POINTER: &str = "compositor:pointer";

pub struct Track {
    gestures: Gestures,
    start: Instant,
    /// The compositor draws a pointer, as that of the system stays where it is.
    is_drawn: bool,
    /// It has a pointer of its own, which is there as long as the trackpad. So the mouse can be a finger on it.
    has_own: bool,
}

impl Default for Track {
    fn default() -> Self {
        Self {
            gestures: Gestures::default(),
            start: Instant::now(),
            is_drawn: false,
            has_own: false,
        }
    }
}

/// The pointer that one on a phone has
const OWN: &str = "track-pointer";
/// The IDs of pointers that programs have made, such as that
const OTHERS: std::ops::RangeInclusive<i64> = 2..=99;

/// What a view needs to be one
pub fn props(class: String) -> [Prop; 3] {
    [
        val("class", class),
        val(
            "events",
            "pointerdown verbose, pointermove verbose, pointerup verbose, pointercancel verbose, \
             lostpointercapture",
        ),
        val("touch-action", "none"),
    ]
}

impl Track {
    /// Have a pointer of its own, which begins at `at` of a screen, or have none any more.
    pub fn show(&mut self, at: Option<Point>, screen: Option<&str>, out: &SharedOut) {
        if at.is_some() == self.has_own {
            return;
        }
        if at.is_none() {
            self.stop(out);
        }
        self.has_own = at.is_some();
        out.batch(|em| {
            let Some(at) = at else {
                return em.destroy("pointer", OWN);
            };
            let props = [val("seat", "compositor:seat"), val("color", "#17171c")];
            em.upsert("pointer", OWN, &props)?;
            let mut to = vec![
                val("x", format!("{:.0}", at.x)),
                val("y", format!("{:.0}", at.y)),
            ];
            to.extend(screen.map(|id| val("screen", id)));
            em.message("point", OWN, &to)
        });
    }

    fn send(&self, acts: &[Do], out: &SharedOut) {
        send(acts, if self.has_own { OWN } else { POINTER }, out);
    }

    fn millis(&self, now: Instant) -> u64 {
        now.saturating_duration_since(self.start).as_millis() as u64
    }

    /// Something happens on it. Returns whether the finger goes on belonging to it.
    pub fn event(&mut self, kind: &str, props: &[Prop], out: &SharedOut, now: Instant) -> bool {
        let time = self.millis(now);
        let id = get(props, "pointer-id").unwrap_or("1");
        let at = Point {
            x: number(props, "x").unwrap_or(0.0),
            y: number(props, "y").unwrap_or(0.0),
        };
        // A mouse is what it would move, unless it moves its own. That one can't move itself.
        let is_other = || !OTHERS.contains(&id.parse().unwrap_or(1));
        let is_finger = matches!(get(props, "pointer-type"), Some("touch" | "pen"))
            || self.has_own && is_other();
        let mut acts = Vec::new();
        match kind {
            "pointerdown" if is_finger => self.gestures.down(id, at, false, time, &mut acts),
            "pointermove" => self.gestures.moved(id, at, time, &mut acts),
            "pointerup" => self.gestures.up(id, time, &mut acts),
            "pointercancel" | "lostpointercapture" => self.gestures.stop(&mut acts),
            _ => {}
        }
        self.is_drawn |= !self.has_own && acts.iter().any(|a| matches!(a, Do::Move(_)));
        self.send(&acts, out);
        kind == "pointerdown" && is_finger
    }

    /// Nothing stays pressed when it goes away.
    pub fn stop(&mut self, out: &SharedOut) {
        let mut acts = Vec::new();
        self.gestures.stop(&mut acts);
        self.send(&acts, out);
        if std::mem::take(&mut self.is_drawn) {
            let still = [val("dx", "0"), val("dy", "0")];
            out.batch(|em| em.message("point", POINTER, &still));
        }
    }

    pub fn next(&self) -> Option<Instant> {
        let at = self.gestures.next()?;
        Some(self.start + Duration::from_millis(at))
    }

    pub fn wait(&mut self, out: &SharedOut, now: Instant) {
        let time = self.millis(now);
        if self.gestures.next().is_some_and(|at| at <= time) {
            let mut acts = Vec::new();
            self.gestures.tick(time, &mut acts);
            self.send(&acts, out);
        }
    }
}

fn send(acts: &[Do], pointer: &str, out: &SharedOut) {
    let by = |by: &Point| {
        vec![
            val("dx", format!("{:.2}", by.x)),
            val("dy", format!("{:.2}", by.y)),
        ]
    };
    for act in acts {
        let (kind, props) = match act {
            Do::Move(to) => {
                let mut props = by(to);
                props.push(flag("shown"));
                ("point", props)
            }
            Do::Press(button) => ("press", vec![val("button", *button)]),
            Do::Release(button) => ("release", vec![val("button", *button)]),
            Do::Scroll(to, phase) => {
                let mut props = by(to);
                match phase {
                    Phase::Start => props.push(val("phase", "start")),
                    Phase::End => props.push(val("phase", "end")),
                    Phase::Move | Phase::Glide => {}
                }
                ("scroll", props)
            }
            // Those with three fingers are about the desktop, which has shortcuts for that.
            Do::Desk(_) => continue,
        };
        out.batch(|em| em.message(kind, pointer, &props));
    }
}
