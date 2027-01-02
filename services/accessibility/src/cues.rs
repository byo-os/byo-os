//! Vehicle Motion Cues: dots at the edges of the screen that move with the car, if this computer has an accelerometer.

use std::time::{Duration, Instant};

use byo_access::cues::Cues;

use crate::draw::{Mark, Overlay};
use crate::hub::Hub;

const FRAME: Duration = Duration::from_millis(33);
#[cfg(any(target_os = "linux", test))]
const G: f64 = 9.806_65;

#[derive(Default)]
pub struct Motion {
    cues: Cues,
    is_on: bool,
    measured: Option<Instant>,
    drawn: Option<Instant>,
    moves: bool,
    #[cfg(target_os = "linux")]
    reading: Option<byo_pads::sensors::Reading>,
}

impl Motion {
    pub fn objects(&mut self, hub: &Hub, sender: &std::sync::mpsc::Sender<crate::Input>) {
        let is_on = hub.is("motion-cues");
        if is_on == self.is_on {
            return;
        }
        *self = Self {
            is_on,
            moves: is_on,
            ..Self::default()
        };
        #[cfg(target_os = "linux")]
        if is_on {
            let sensors = byo_pads::sensors::Sensors::find();
            if sensors.is_empty() {
                tracing::info!("this computer has no accelerometer, so the dots don't move");
            } else {
                let sender = sender.clone();
                self.reading = Some(byo_pads::sensors::start(
                    sensors,
                    sender,
                    crate::Input::Motion,
                ));
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = sender;
    }

    #[cfg(any(target_os = "linux", test))]
    pub fn measured(&mut self, a: [f32; 3], now: Instant) {
        let before = self.measured.replace(now);
        let dt = before.map_or(0.0, |b| now.saturating_duration_since(b).as_secs_f64());
        self.cues.measured(a.map(|a| f64::from(a) * G), dt);
        self.moves = self.is_on;
    }

    pub fn next(&self) -> Option<Instant> {
        let at = self.drawn.map_or_else(Instant::now, |at| at + FRAME);
        (self.is_on && self.moves).then_some(at)
    }

    pub fn draw(&mut self, hub: &Hub, overlay: &mut Overlay) {
        if !self.is_on {
            return overlay.set("cues", Vec::new());
        }
        let now = Instant::now();
        if self.drawn.is_some_and(|at| now < at + FRAME) || !self.moves {
            return;
        }
        let dt = self
            .drawn
            .replace(now)
            .map_or(0.0, |at| (now - at).as_secs_f64());
        self.moves = self.cues.advance(dt);
        let Some(screen) = hub.screens.main().map(|s| s.whole()) else {
            return;
        };
        let dots = self
            .cues
            .dots(screen.width, screen.height, hub.is("motion-cues-more"));
        let dots = dots.into_iter().map(|d| Mark {
            place: [
                screen.x + d.x - d.radius,
                screen.y + d.y - d.radius,
                d.radius * 2.0,
                d.radius * 2.0,
            ],
            class: format!("rounded-full bg-fg opacity-[{:.2}]", d.opacity * 0.6),
            text: String::new(),
            text_class: "",
        });
        overlay.set("cues", dots.collect());
    }
}
