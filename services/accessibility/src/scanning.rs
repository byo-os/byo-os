//! Switch Control: everything can be done with one key or button. A frame goes from row to row, and then from one thing to the
//! next, and the switch chooses what has it.

use std::time::{Duration, Instant};

use byo_access::rotor::{Element, Role};
use byo_access::scan::{Chosen, Crosshair, Scanner};
use byo_kit::out::val;
use byo_kit::tr;

use crate::draw::{Made, Mark, Overlay, RING};
use crate::hub::{Ask, Hub, Place, middle};
use crate::outline;

const SETTLES: Duration = Duration::from_millis(500);
const LINES: f64 = 260.0;
/// How often the line of the crosshair is drawn
const FRAME: Duration = Duration::from_millis(33);

/// What one can do besides pressing something. They are at the bottom while someone goes through things.
const ACTIONS: [&str; 7] = ["down", "up", "point", "right", "back", "keyboard", "stop"];

fn name(action: &str) -> &'static str {
    match action {
        "down" => tr!("Scroll Down"),
        "up" => tr!("Scroll Up"),
        "point" => tr!("Point Anywhere"),
        "right" => tr!("Right Click Next"),
        "back" => tr!("Go Back"),
        "keyboard" => tr!("Keyboard"),
        _ => tr!("Stop"),
    }
}

#[derive(Default)]
pub struct Scanning {
    is_on: bool,
    places: Vec<Place>,
    /// After these, there are the actions.
    count: usize,
    scanner: Option<Scanner>,
    crosshair: Option<Crosshair>,
    steps_at: Option<Instant>,
    looks_at: Option<Instant>,
    is_right: bool,
}

impl Scanning {
    pub fn objects(&mut self, hub: &mut Hub, made: &mut Made) {
        let is_on = hub.is("switch-control");
        if is_on != self.is_on {
            *self = Self {
                is_on,
                ..Self::default()
            };
        }
        let keys = format!("{} {}", hub.get("switch-choose"), hub.get("switch-next"));
        let grab = is_on.then(|| vec![val("keys", keys.trim())]);
        made.have("key-grab", "switches", grab, &hub.out);
    }

    fn step_time(hub: &Hub) -> Duration {
        Duration::from_secs_f64(hub.number("switch-time").clamp(0.2, 20.0))
    }

    pub fn next(&self) -> Option<Instant> {
        let line = self.crosshair.map(|_| Instant::now() + FRAME);
        [self.steps_at, self.looks_at, line]
            .into_iter()
            .flatten()
            .min()
    }

    pub fn wait(&mut self, hub: &mut Hub, now: Instant) {
        if self.looks_at.is_some_and(|at| at <= now) {
            self.looks_at = None;
            hub.ask("places", crate::hub::POINTER, &[], Ask::Scan);
        }
        if self.steps_at.is_some_and(|at| at <= now) {
            self.step(hub, now);
        }
    }

    fn step(&mut self, hub: &Hub, now: Instant) {
        let rounds = hub.number("switch-rounds").clamp(1.0, 50.0) as u32;
        let goes_on = self.scanner.as_mut().is_some_and(|s| s.next(rounds));
        if !goes_on {
            return self.stop();
        }
        self.steps_at = hub.is("switch-auto").then(|| now + Self::step_time(hub));
    }

    fn stop(&mut self) {
        (self.scanner, self.crosshair) = (None, None);
        (self.steps_at, self.looks_at) = (None, None);
    }

    /// A switch was pressed.
    pub fn key(&mut self, hub: &mut Hub, key: &str, code: &str) {
        let now = Instant::now();
        let is = |setting: &str| {
            let wanted = hub.get(setting);
            !wanted.is_empty() && (wanted == key || wanted == code)
        };
        let (chooses, steps) = (is("switch-choose"), is("switch-next"));
        if let Some(crosshair) = &mut self.crosshair {
            if let Some(at) = crosshair.choose(now) {
                self.click(hub, at);
            }
            return;
        }
        let Some(scanner) = &mut self.scanner else {
            // The first press only begins.
            self.looks_at = Some(now);
            return;
        };
        if steps && !chooses {
            return self.step(hub, now);
        }
        match scanner.choose() {
            Chosen::Inside => {
                self.steps_at = hub.is("switch-auto").then(|| now + Self::step_time(hub));
            }
            Chosen::Item(i) if i < self.count => {
                let at = middle(self.places[i]);
                self.click(hub, at);
            }
            Chosen::Item(i) => self.act(hub, ACTIONS[i - self.count], now),
        }
    }

    fn click(&mut self, hub: &Hub, at: (f64, f64)) {
        let button = if std::mem::take(&mut self.is_right) {
            "right"
        } else {
            "left"
        };
        hub.click(at, button, 1);
        self.again();
    }

    /// Go through what is there then.
    fn again(&mut self) {
        self.stop();
        self.looks_at = Some(Instant::now() + SETTLES);
    }

    fn act(&mut self, hub: &mut Hub, action: &str, now: Instant) {
        match action {
            "down" => hub.scroll(0.0, 400.0),
            "up" => hub.scroll(0.0, -400.0),
            "back" => hub.key("Escape"),
            "right" => self.is_right = true,
            "keyboard" => hub.message("set", "keyboard-panel", &[val("value", "true")]),
            "point" => {
                self.stop();
                let around = hub.screens.main().map(|s| s.whole());
                self.crosshair =
                    around.map(|s| Crosshair::new([s.x, s.y, s.width, s.height], LINES, now));
                return;
            }
            _ => return self.stop(),
        }
        self.again();
    }

    pub fn places_came(&mut self, hub: &Hub, places: &[(String, Place)]) {
        if !self.is_on {
            return;
        }
        let ours = format!("{}:", crate::say::own());
        let places: Vec<_> = places
            .iter()
            .filter(|(id, _)| !id.starts_with(&ours))
            .cloned()
            .collect();
        let all: Vec<(Element, Place)> = outline::controls(&hub.tree, &places);
        // Rows of a list are enough without what is in each.
        self.places = all
            .iter()
            .filter(|(e, _)| e.role != Role::Cell)
            .map(|(_, p)| *p)
            .collect();
        self.count = self.places.len();
        self.places
            .extend(actions(hub).into_iter().map(|(_, place)| place));
        self.scanner = Scanner::new(&self.places);
        let time = Self::step_time(hub);
        self.steps_at = hub.is("switch-auto").then(|| Instant::now() + time);
    }

    pub fn draw(&self, hub: &Hub, overlay: &mut Overlay) {
        let mut marks = Vec::new();
        if let Some(scanner) = &self.scanner {
            for (action, place) in actions(hub) {
                marks.push(Mark {
                    place,
                    class: "flex-row items-center justify-center rounded-lg bg-surface border border-line shadow-lg"
                        .to_owned(),
                    text: name(action).to_owned(),
                    text_class: "text-sm text-fg truncate",
                });
            }
            let all: Vec<Place> = scanner.marked().iter().map(|i| self.places[*i]).collect();
            if scanner.is_row() {
                marks.extend(around(&all).map(|p| Mark::frame(p, RING)));
            } else {
                marks.extend(all.into_iter().map(|p| Mark::frame(p, RING)));
            }
        }
        if let Some((crosshair, screen)) = self.crosshair.as_ref().zip(hub.screens.main()) {
            let s = screen.whole();
            let (at, is_first) = crosshair.line(Instant::now());
            let line = |place| Mark {
                place,
                class: "bg-accent".to_owned(),
                text: String::new(),
                text_class: "",
            };
            let x = if is_first {
                Some(at)
            } else {
                crosshair.chosen()
            };
            marks.extend(x.map(|x| line([x - 1.0, s.y, 3.0, s.height])));
            if !is_first {
                marks.push(line([s.x, at - 1.0, s.width, 3.0]));
            }
        }
        overlay.set("switch", marks);
    }
}

/// The rectangle around all of them
fn around(all: &[Place]) -> Option<Place> {
    let first = *all.first()?;
    let end = |p: &Place| (p[0] + p[2], p[1] + p[3]);
    let (x, y) = all
        .iter()
        .fold((first[0], first[1]), |a, p| (a.0.min(p[0]), a.1.min(p[1])));
    let (r, b) = all
        .iter()
        .map(end)
        .fold(end(&first), |a, p| (a.0.max(p.0), a.1.max(p.1)));
    Some([x, y, r - x, b - y])
}

fn actions(hub: &Hub) -> Vec<(&'static str, Place)> {
    let Some(screen) = hub.screens.main() else {
        return Vec::new();
    };
    let s = screen.place;
    let gap = 6.0;
    let count = ACTIONS.len() as f64;
    let width = ((s.width - 24.0) / count - gap).min(130.0);
    let left = s.x + (s.width - count * (width + gap)) / 2.0;
    let all = ACTIONS.into_iter().enumerate();
    let place = |i: usize| {
        [
            left + i as f64 * (width + gap),
            s.y + s.height - 52.0,
            width,
            40.0,
        ]
    };
    all.map(|(i, action)| (action, place(i))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo_kit::out::test_out;

    #[test]
    fn with_one_key() {
        let (out, take) = test_out();
        let mut hub = Hub::new(out);
        for (key, value) in crate::settings::ALL {
            hub.settings.insert(key.to_owned(), value.to_owned());
        }
        hub.settings.insert("switch-control".into(), "true".into());
        hub.observe(true, true, &[]);
        let desk = "+screen c:s width=1000 height=800 main
            +view a:one role=button +view a:two role=button";
        hub.apply(&parse(desk).unwrap());
        let mut switch = Scanning::default();
        switch.objects(&mut hub, &mut Made::default());
        switch.key(&mut hub, " ", "Space");
        switch.wait(&mut hub, Instant::now());
        assert!(take().contains("?places 0 compositor:pointer"));
        let places = [
            ("a:one".to_owned(), [10.0, 10.0, 100.0, 20.0]),
            ("a:two".to_owned(), [200.0, 10.0, 100.0, 20.0]),
        ];
        switch.places_came(&hub, &places);
        // The first row, and then the first thing in it
        switch.key(&mut hub, " ", "Space");
        switch.key(&mut hub, " ", "Space");
        let out = take();
        assert!(
            out.contains(".press compositor:pointer button=left"),
            "{out}"
        );
        assert!(out.contains("x=60.0 y=20.0"), "{out}");
    }
}
