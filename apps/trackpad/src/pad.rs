//! The controller that this device can be for a game on the other one.

use std::time::Instant;

use byo::Prop;
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, number};
use byo_pads::draw::{self, Look};
use byo_pads::hands::Hands;
use byo_pads::layout::{Layout, Place, Space, lay_out};
use byo_pads::names::Lettering;
use byo_pads::state::State;
use byo_pads::wants::{Kind, Wants};

/// The view that it is in
pub const VIEW: &str = "controller";

pub struct Pad {
    wants: Wants,
    hands: Hands,
    size: (f64, f64),
    layout: Layout,
    parts: Parts,
}

impl Default for Pad {
    fn default() -> Self {
        Self {
            wants: Wants::new(Kind::Gamepad),
            hands: Hands::default(),
            size: (0.0, 0.0),
            layout: Layout::default(),
            parts: Parts::default(),
        }
    }
}

impl Pad {
    /// The game there has said what it needs. Without one, it is an ordinary controller.
    pub fn set_wants(&mut self, text: &str) {
        let wants = Wants::parse_text(text).filter(|w| !w.controls.is_empty());
        self.wants = wants.unwrap_or_else(|| Wants::new(Kind::Gamepad));
        self.arrange();
    }

    pub fn resize(&mut self, props: &[Prop]) {
        let of = |name| number(props, name).unwrap_or(0.0);
        let size = (of("width"), of("height"));
        if size != self.size {
            self.size = size;
            self.arrange();
        }
    }

    fn arrange(&mut self) {
        let (width, height) = self.size;
        self.hands.lift_all();
        self.layout = match width.min(height) >= 100.0 {
            true => {
                let space = Space {
                    width,
                    height,
                    safe: Default::default(),
                };
                // All of it is for this, so nothing is behind it.
                lay_out(&self.wants, Place::Overlay, &space, 1.0)
            }
            false => Layout::default(),
        };
    }

    /// The view is another one now.
    pub fn forget(&mut self) {
        self.hands.lift_all();
        self.parts.clear();
        self.size = (0.0, 0.0);
    }

    /// Returns whether to capture the pointer.
    pub fn pointer(&mut self, kind: &str, props: &[Prop], now: Instant) -> bool {
        let id = get(props, "pointer-id").unwrap_or("1");
        let of = |name| number(props, name).unwrap_or(0.0);
        let at = (of("x"), of("y"));
        let (hands, layout, wants) = (&mut self.hands, &self.layout, &self.wants);
        match kind {
            "pointerdown" => return hands.touch(id, at, layout, wants, now),
            "pointermove" => hands.slide(id, at, layout, wants, now),
            _ => hands.lift(id, now),
        }
        false
    }

    /// The middle of the first thing on it
    #[cfg(test)]
    pub fn spot(&self) -> (f64, f64) {
        self.layout.spots[0].at.middle()
    }

    pub fn is_rolling(&self) -> bool {
        self.hands.is_rolling()
    }

    pub fn roll(&mut self, now: Instant) {
        self.hands.roll(now);
    }

    pub fn state(&self) -> State {
        self.hands.state(&self.layout, &self.wants)
    }

    pub fn draw(&mut self, page: &mut Page) {
        let look = Look {
            lettering: Lettering::Generic,
            is_over: false,
        };
        let parts = draw::controls(&self.layout, &self.wants, &self.hands, &look);
        self.parts.update(VIEW, parts, page);
    }
}
