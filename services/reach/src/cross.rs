//! The device where the keyboard and the mouse are, and how they get to another one over an edge of the screen. This only says
//! what happens when; [`crate::service`] does it.
//!
//! ```text
//! Home --pushed far enough--> Asking --the other side says yes--> Away --pushed back, or anything goes wrong--> Home
//! ```

use crate::side::{Neighbor, Push, Side};

/// If there is no answer by then, the pointer stays here.
const PATIENCE: u64 = 1000;
/// After coming back, one has to mean it to leave again.
const PAUSE: u64 = 400;

/// There has to be a good connection, as one feels each millisecond.
pub const FARTHEST: f64 = 30.0;

/// What is known about a device next to a screen
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ready {
    Yes,
    Offline,
    /// It isn't in the same network, or too far away.
    Far,
    Locked,
    /// Someone there has to allow it first, or doesn't.
    NotAllowed,
    /// The connection is being made.
    Connecting,
}

impl Ready {
    pub fn word(self) -> &'static str {
        match self {
            Self::Yes => "ready",
            Self::Offline => "offline",
            Self::Far => "far",
            Self::Locked => "locked",
            Self::NotAllowed => "denied",
            Self::Connecting => "connecting",
        }
    }
}

/// Where the pointer has left
#[derive(Debug, Clone, PartialEq)]
pub struct Exit {
    pub device: String,
    pub side: Side,
    /// The key of the screen
    pub of: String,
    /// From the start of that side of the screen
    pub at: f64,
    /// Where that is on the other device
    pub along: f64,
}

#[derive(Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Home,
    Asking {
        exit: Exit,
        until: u64,
    },
    Away(Exit),
}

/// Someone pushes against an edge, as in `!push`
#[derive(Debug, Clone, Copy)]
pub struct Pushed {
    /// Since the start of this push
    pub by: f64,
    pub is_end: bool,
    /// Along the edge
    pub at: f64,
    pub holds_button: bool,
}

#[derive(Debug, Default)]
pub struct Crossing {
    pub state: State,
    push: Push,
    /// Which edge that is, and how far it was
    pushed: Option<(String, f64)>,
    not_before: u64,
}

impl Crossing {
    pub fn is_home(&self) -> bool {
        self.state == State::Home
    }

    /// The device that has the keyboard and the mouse now
    pub fn away(&self) -> Option<&Exit> {
        match &self.state {
            State::Away(exit) => Some(exit),
            _ => None,
        }
    }

    /// Returns where to go, if that is what they want. Ask the other device then.
    pub fn pushed(&mut self, neighbor: &Neighbor, push: Pushed, now: u64) -> Option<Exit> {
        let before = match self.pushed.take() {
            Some((device, by)) if device == neighbor.device && by <= push.by => by,
            _ => {
                self.push.clear();
                0.0
            }
        };
        if push.is_end || push.holds_button || !self.is_home() || now < self.not_before {
            self.push.clear();
            return None;
        }
        self.pushed = Some((neighbor.device.clone(), push.by));
        if !self.push.add(push.by - before, now) {
            return None;
        }
        self.pushed = None;
        let exit = Exit {
            device: neighbor.device.clone(),
            side: neighbor.side,
            of: neighbor.of.clone(),
            at: push.at,
            along: push.at - neighbor.offset,
        };
        self.state = State::Asking {
            exit: exit.clone(),
            until: now + PATIENCE,
        };
        Some(exit)
    }

    /// The other side has said yes. Returns false if that was too late, or about something else.
    pub fn arrived(&mut self, device: &str, now: u64) -> bool {
        match std::mem::take(&mut self.state) {
            State::Asking { exit, until } if exit.device == device && now <= until => {
                self.state = State::Away(exit);
                true
            }
            other => {
                self.state = other;
                false
            }
        }
    }

    /// It came back at `along` on the other device, or wherever it has left. Returns where that is.
    pub fn home(&mut self, along: Option<f64>, now: u64) -> Option<Exit> {
        let was = std::mem::take(&mut self.state);
        self.push.clear();
        self.pushed = None;
        self.not_before = now + PAUSE;
        let State::Away(mut exit) = was else {
            return None;
        };
        if let Some(along) = along {
            exit.at += along - exit.along;
        }
        Some(exit)
    }

    pub fn next(&self) -> Option<u64> {
        match self.state {
            State::Asking { until, .. } => Some(until),
            _ => None,
        }
    }

    /// Returns whether it was given up.
    pub fn tick(&mut self, now: u64) -> bool {
        let is_late = matches!(self.state, State::Asking { until, .. } if until < now);
        if is_late {
            self.home(None, now);
        }
        is_late
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::side::Track;
    use byo::screens::Place;

    const SCREEN: Place = Place {
        x: 0.0,
        y: 0.0,
        width: 1000.0,
        height: 800.0,
    };

    fn neighbor() -> Neighbor {
        Neighbor::parse("d1 side=right of=s offset=100 size=1200x900").unwrap()
    }

    fn push(by: f64) -> Pushed {
        Pushed {
            by,
            is_end: false,
            at: 400.0,
            holds_button: false,
        }
    }

    #[test]
    fn there_and_back() {
        let mut crossing = Crossing::default();
        let to = neighbor();
        assert_eq!(crossing.pushed(&to, push(20.0), 0), None);
        let exit = crossing.pushed(&to, push(45.0), 100).unwrap();
        assert_eq!((exit.at, exit.along), (400.0, 300.0));
        assert!(!crossing.arrived("d2", 110));
        assert!(crossing.arrived("d1", 110));
        // It came back a bit further up.
        assert_eq!(crossing.home(Some(250.0), 5000).unwrap().at, 350.0);
        // Not right after that
        assert_eq!(crossing.pushed(&to, push(500.0), 5100), None);
        assert!(crossing.pushed(&to, push(500.0), 5500).is_some());
    }

    #[test]
    fn only_if_it_is_meant() {
        let to = neighbor();
        let mut crossing = Crossing::default();
        // Slowly
        let now = |i: u32| u64::from(i) * 100;
        for i in 1..50 {
            assert_eq!(crossing.pushed(&to, push(f64::from(i) * 4.0), now(i)), None);
        }
        // With a window in the hand
        let held = Pushed {
            holds_button: true,
            ..push(900.0)
        };
        assert_eq!(crossing.pushed(&to, held, 9000), None);
        // What was pushed with it doesn't count afterwards, either.
        let end = Pushed {
            is_end: true,
            ..push(0.0)
        };
        assert_eq!(crossing.pushed(&to, end, 9010), None);
        assert_eq!(crossing.pushed(&to, push(30.0), 9020), None);
        // Against the edge to another one
        let other = Neighbor::parse("d2 side=left of=s").unwrap();
        assert_eq!(crossing.pushed(&other, push(35.0), 9030), None);
    }

    #[test]
    fn nobody_answers() {
        let mut crossing = Crossing::default();
        crossing.pushed(&neighbor(), push(50.0), 0).unwrap();
        let until = crossing.next().unwrap();
        assert!(!crossing.tick(until));
        assert!(crossing.tick(until + 1) && crossing.is_home());
        // It was already given up.
        assert!(!crossing.arrived("d1", until + 2));
    }

    /// Someone goes there and back a hundred times, without ever landing on an edge.
    #[test]
    fn no_bouncing() {
        let (mut crossing, to) = (Crossing::default(), neighbor());
        let mut now = 0;
        for i in 0..100 {
            now += 1000;
            let at = 150.0 + f64::from(i) * 5.0;
            let exit = crossing
                .pushed(&to, Pushed { at, ..push(60.0) }, now)
                .unwrap();
            assert!(crossing.arrived("d1", now + 10));
            let there = Place::new(0.0, 0.0, 1200.0, 900.0);
            let mut track = Track::enter(vec![there], to.side.opposite(), exit.along).unwrap();
            // A hand that isn't quite steady
            for wobble in [-3.0, 2.0, -4.0, 5.0, -6.0] {
                now += 8;
                assert_eq!(track.go(wobble, 1.0, false, now), None);
            }
            track.go(300.0, 0.0, false, now);
            let back = track.go(-400.0, 0.0, false, now + 8).unwrap();
            let home = crossing.home(Some(back), now + 10).unwrap();
            assert!((home.at - at - 5.0).abs() < 0.1);
            let (x, _) = to.side.inside(&SCREEN, home.at);
            assert_eq!(x, 998.0);
            assert_eq!(crossing.pushed(&to, push(60.0), now + 20), None);
        }
    }
}
