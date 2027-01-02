//! Dwell Control: the pointer clicks by itself where it stays. What it does is chosen in a small panel.

use std::time::{Duration, Instant};

use byo_access::scan::Dwell;
use byo_kit::floating::{CONTENT, Floating, KIND};
use byo_kit::out::val;
use byo_kit::tr;

use crate::draw::{Made, Mark, Overlay};
use crate::hub::Hub;

const PANEL: &str = "dwell";
const FRAME: Duration = Duration::from_millis(40);

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum What {
    #[default]
    Left,
    Right,
    Double,
    Drag,
    Nothing,
}

const ALL: [What; 5] = [
    What::Left,
    What::Right,
    What::Double,
    What::Drag,
    What::Nothing,
];

impl What {
    fn id(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Double => "double",
            Self::Drag => "drag",
            Self::Nothing => "nothing",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Left => tr!("Click"),
            Self::Right => tr!("Right Click"),
            Self::Double => tr!("Double Click"),
            Self::Drag => tr!("Drag"),
            Self::Nothing => tr!("Pause"),
        }
    }
}

#[derive(Default)]
pub struct Dwelling {
    is_on: bool,
    has_panel: bool,
    dwell: Dwell,
    at: (f64, f64),
    what: What,
    is_dragging: bool,
}

impl Dwelling {
    fn takes(hub: &Hub) -> Duration {
        Duration::from_secs_f64(hub.number("dwell-time").clamp(0.3, 10.0))
    }

    pub fn objects(&mut self, hub: &mut Hub, _made: &mut Made) {
        let is_on = hub.is("dwell");
        if is_on != self.is_on {
            let had = self.has_panel;
            *self = Self {
                is_on,
                has_panel: had,
                ..Self::default()
            };
        }
        let wants = is_on && hub.is("dwell-panel");
        if wants != self.has_panel {
            self.has_panel = wants;
            match wants {
                true => self.draw_panel(hub),
                false => hub.out.batch(|em| em.destroy(KIND, PANEL)),
            }
        }
    }

    fn draw_panel(&self, hub: &Hub) {
        let floating = Floating {
            title: tr!("Dwell Control"),
            width: 180.0,
            place: "top-right",
            ..Floating::default()
        };
        hub.out.page(|page| {
            page.put_with(KIND, PANEL, &floating.props(), |page| {
                page.view("dwell-in", &format!("{CONTENT} p-2 gap-1"), |page| {
                    for what in ALL {
                        let mut props = vec![val("label", what.name()), val("class", "w-full")];
                        props.extend((what == self.what).then(|| val("variant", "primary")));
                        page.put("button", &format!("dwell-{}", what.id()), &props);
                    }
                });
            });
        });
    }

    /// Someone has chosen something in the panel. Returns whether it was there.
    pub fn press(&mut self, hub: &mut Hub, kind: &str, id: &str) -> bool {
        if kind == "close" && id == PANEL {
            hub.set("dwell-panel", "false");
            return true;
        }
        let what = id.strip_prefix("dwell-");
        let Some(what) = what.and_then(|id| ALL.into_iter().find(|w| w.id() == id)) else {
            return false;
        };
        self.what = what;
        self.draw_panel(hub);
        true
    }

    pub fn moved(&mut self, hub: &Hub, x: f64, y: f64, is_pressed: bool) {
        if !self.is_on {
            return;
        }
        self.at = (x, y);
        let radius = hub.number("dwell-radius").clamp(2.0, 80.0);
        self.dwell.moved(x, y, radius, Instant::now());
        // Whoever presses it themselves doesn't need us.
        if is_pressed && !self.is_dragging {
            self.dwell.stop();
        }
    }

    pub fn next(&self, hub: &Hub) -> Option<Instant> {
        let at = self.dwell.next(Self::takes(hub)).filter(|_| self.is_on)?;
        Some(at.min(Instant::now() + FRAME))
    }

    pub fn wait(&mut self, hub: &mut Hub, now: Instant) {
        if !self.is_on {
            return;
        }
        let Some(at) = self.dwell.click(Self::takes(hub), now) else {
            return;
        };
        // One has to be able to get out of a pause, so the panel always works.
        let places = [val("x", at.0.to_string()), val("y", at.1.to_string())];
        match self.what {
            What::Nothing => {
                hub.ask(
                    "places",
                    crate::hub::POINTER,
                    &places,
                    crate::hub::Ask::Hovered,
                );
            }
            What::Left => hub.click(at, "left", 1),
            // These are for once.
            What::Right | What::Double => {
                let is_right = self.what == What::Right;
                hub.click(
                    at,
                    if is_right { "right" } else { "left" },
                    if is_right { 1 } else { 2 },
                );
                self.what = What::Left;
                if self.has_panel {
                    self.draw_panel(hub);
                }
            }
            What::Drag => {
                let button = [val("button", "left")];
                let kind = if self.is_dragging { "release" } else { "press" };
                hub.message(kind, crate::hub::POINTER, &button);
                self.is_dragging = !self.is_dragging;
                if !self.is_dragging {
                    self.what = What::Left;
                    if self.has_panel {
                        self.draw_panel(hub);
                    }
                }
            }
        }
    }

    /// What is below the pointer while nothing is clicked
    pub fn hovered(&mut self, hub: &mut Hub, places: &[(String, crate::hub::Place)]) {
        if !self.is_on || self.what != What::Nothing {
            return;
        }
        let own = crate::say::own();
        let mut ids = places.iter().filter_map(|(id, _)| {
            let mut at = Some(id.clone());
            while let Some(id) = at {
                if id.starts_with(&format!("{own}:dwell-")) {
                    return id.split_once(':').map(|(_, id)| id.to_owned());
                }
                at = hub.tree.get(&id).and_then(|o| o.parent.clone());
            }
            None
        });
        if let Some(id) = ids.next() {
            self.press(hub, "press", &id);
        }
    }

    pub fn draw(&self, hub: &Hub, overlay: &mut Overlay) {
        let progress = self.dwell.progress(Self::takes(hub), Instant::now());
        let mark = progress.filter(|_| self.is_on).map(|p| {
            // It gets smaller until it clicks.
            let size = 10.0 + 34.0 * (1.0 - p);
            let (x, y) = self.at;
            Mark {
                place: [x - size / 2.0, y - size / 2.0, size, size],
                class: "rounded-full border-[3px] border-accent".to_owned(),
                text: String::new(),
                text_class: "",
            }
        });
        overlay.set("dwell", mark.into_iter().collect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::out::test_out;

    #[test]
    fn it_clicks_where_one_stays() {
        let (out, take) = test_out();
        let mut hub = Hub::new(out);
        for (key, value) in crate::settings::ALL {
            hub.settings.insert(key.to_owned(), value.to_owned());
        }
        hub.settings.insert("dwell".into(), "true".into());
        let mut dwell = Dwelling::default();
        dwell.objects(&mut hub, &mut Made::default());
        assert!(take().contains("+floating-panel dwell"));
        dwell.moved(&hub, 50.0, 60.0, false);
        dwell.wait(&mut hub, Instant::now() + Duration::from_millis(500));
        assert!(!take().contains(".press"));
        dwell.wait(&mut hub, Instant::now() + Duration::from_secs(2));
        assert!(take().contains(".press compositor:pointer button=left"));
        dwell.wait(&mut hub, Instant::now() + Duration::from_secs(4));
        assert!(!take().contains(".press"));
        assert!(dwell.press(&mut hub, "press", "dwell-right"));
        dwell.moved(&hub, 500.0, 60.0, false);
        dwell.wait(&mut hub, Instant::now() + Duration::from_secs(2));
        assert!(take().contains("button=right"));
        assert_eq!(dwell.what, What::Left);
    }
}
