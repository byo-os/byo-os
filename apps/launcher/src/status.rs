//! The end of the taskbar, where another program such as `byo-panel` shows the clock, tray icons and so on. See “The end of a
//! taskbar” in `services/DESKTOP.md`.

use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::{Page, flag_if};
use byo_kit::props::{get, number};

use crate::Launcher;
use crate::place::Side;

/// What the other one puts its views into
const PLACE: &str = "status-place";
/// The object that says so
const AREA: &str = "status";

/// How long the taskbar stays at least when something of that has opened or closed
const STAYS: Duration = Duration::from_millis(400);

#[derive(Default)]
pub struct Status {
    /// How much of the length of the taskbar it takes
    pub length: f64,
    /// Something is open there, so the taskbar stays.
    pub is_used: bool,
    /// How often something else was pressed meanwhile
    pressed: u32,
    /// The object as it was sent
    told: Option<Vec<Prop>>,
}

impl Status {
    /// Something else in the taskbar is used, so what is open there closes.
    pub fn press(&mut self) {
        if self.is_used {
            self.pressed += 1;
        }
    }
}

/// It is in the taskbar, so it hides and goes to other screens together with that. What is pressed or scrolled in it is not
/// about the taskbar.
pub fn draw(side: Side, page: &mut Page) {
    let class = match side.is_level() {
        true => "absolute right-0 top-0 h-full flex-row items-stretch",
        false => "absolute left-0 bottom-0 w-full flex-col items-stretch",
    };
    let props = [
        val("class", class),
        val("events", "resize, pointerdown, scroll"),
    ];
    page.put("view", PLACE, &props);
}

impl Launcher {
    /// Say where that is, as long as there is a taskbar.
    pub fn tell_status(&mut self, page: &mut Page) {
        if self.place.taskbar.is_none() {
            if self.status.told.is_some() {
                page.remove("status-area", AREA);
                self.status = Status::default();
            }
            return;
        }
        let area = self.taskbar_area();
        let mut props = vec![val("view", PLACE), val("side", self.place.side.name())];
        let names = ["x", "y", "width", "height"];
        let places = names.into_iter().zip(area);
        props.extend(places.map(|(name, value)| val(name, format!("{value}"))));
        props.extend(self.place.on.prop());
        flag_if(&mut props, "hidden", self.is_hidden());
        if self.status.pressed > 0 {
            props.push(val("pressed", self.status.pressed.to_string()));
        }
        if self.status.told.as_ref() != Some(&props) {
            page.put("status-area", AREA, &props);
            self.status.told = Some(props);
        }
    }

    /// Returns whether it was only about that place.
    pub fn status_event(&mut self, kind: &str, view: &str, props: &[Prop]) -> bool {
        if view != PLACE {
            if kind == "pointerdown" {
                self.status.press();
            }
            return false;
        }
        if kind == "resize" {
            let side = match self.place.side.is_level() {
                true => "width",
                false => "height",
            };
            let length = number(props, side).unwrap_or(0.0).max(0.0);
            // What is next to it makes room at once, as it would be below it otherwise.
            self.taskbar.is_still |= length != self.status.length;
            self.status.length = length;
            // Whoever was there has ended.
            self.status.is_used &= self.status.length > 0.0;
        }
        true
    }

    /// `.hold`: something of what is there has opened, or nothing is open any more.
    pub fn hold_status(&mut self, target: &str, props: &[Prop]) {
        if target != AREA {
            return;
        }
        let is_used = get(props, "on") == Some("true");
        if is_used && !self.status.is_used {
            // Only one of them is open.
            self.open(false, get(props, "seat"));
            self.preview.cancel();
        }
        // The taskbar has to be there for that, and doesn't go the moment that it is over.
        self.place.reveal(Instant::now() + STAYS);
        self.status.is_used = is_used;
    }
}
