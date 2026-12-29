//! Which device someone uses, so that notifications are shown there and not on all of them. Each says so for itself in
//! its `device-use`, which other devices with the feature `notifications` see.

use byo::Prop;
use byo_kit::out::{flag, val};

use crate::cx::{Cx, Feature};

/// Without anything pressed or moved for that long, nobody is there.
const AWAY: u64 = 60_000;

#[derive(Debug, Default)]
pub struct Presence {
    is_idle: bool,
    /// The question that will be answered when that changes
    asked: Option<u64>,
    /// When to ask again after there was nobody to answer
    again: u64,
    shown: Option<Vec<Prop>>,
}

impl Presence {
    pub fn tick(&mut self, cx: &mut Cx) {
        if self.asked.is_none() && self.again <= cx.now {
            self.ask(cx);
        }
        self.show(cx);
    }

    fn ask(&mut self, cx: &mut Cx) {
        let seat = cx.seat();
        self.asked = Some(match self.is_idle {
            true => cx.ask("active", &seat, &[]),
            // A video doesn't count as someone who is there.
            false => cx.ask(
                "idle",
                &seat,
                &[val("after", AWAY.to_string()), flag("only-input")],
            ),
        });
    }

    pub fn answer(&mut self, seq: u64, props: &[Prop], cx: &mut Cx) -> bool {
        if self.asked != Some(seq) {
            return false;
        }
        self.asked = None;
        if byo_kit::props::has(props, "error") {
            self.again = cx.now + 30_000;
            cx.wake_at(self.again);
        } else {
            self.is_idle = !self.is_idle;
            self.ask(cx);
            self.show(cx);
        }
        true
    }

    /// Whether someone uses another device instead of this one, and sees our notifications there
    fn is_elsewhere(&self, cx: &Cx) -> bool {
        let shows_ours = |device: &String| {
            let far = cx.far(device, Feature::Notifications);
            let uses = far.map(|f| f.of("device-use")).unwrap_or_default();
            uses.iter().any(|(_, u)| {
                let mut from = u.text("from").split(' ');
                u.text("state") == "active" && from.any(|d| d == cx.me)
            })
        };
        let gives = cx.choices.has(Feature::Notifications);
        gives && self.is_idle && cx.open(Feature::Notifications).iter().any(shows_ours)
    }

    /// Whether what comes from another device is shown at once
    pub fn is_here(&self, cx: &Cx) -> bool {
        let is_used = |device: &String| {
            let far = cx.far(device, Feature::Notifications);
            let uses = far.map(|f| f.of("device-use")).unwrap_or_default();
            uses.iter().any(|(_, u)| u.text("state") == "active")
        };
        // If nobody uses any, all of them show it.
        !self.is_idle || !cx.open(Feature::Notifications).iter().any(is_used)
    }

    fn show(&mut self, cx: &mut Cx) {
        if !cx.devices.values().any(|d| d.is_own) {
            if self.shown.take().is_some() {
                cx.here.remove("device-use", "use");
            }
            return;
        }
        let state = if self.is_idle { "idle" } else { "active" };
        let from = cx.open(Feature::Notifications);
        let mut props = vec![val("state", state), val("from", from.join(" "))];
        // Without that, the others leave our notifications alone.
        if cx.choices.has(Feature::Notifications) {
            props.push(flag("gives"));
        }
        if self.is_elsewhere(cx) {
            props.push(flag("elsewhere"));
        }
        if self.shown.as_ref() != Some(&props) {
            cx.here.put("device-use", "use", &props);
            self.shown = Some(props);
        }
    }

    #[cfg(test)]
    pub fn set_idle(&mut self, is_idle: bool) {
        self.is_idle = is_idle;
    }
}
