//! Several displays: where they are next to each other, which one is the main one, and how large everything is on each.
//!
//! The compositor has a `screen` object for each. What people choose is in the setting `screens` of the domain `display`,
//! with one in each line, also for those that aren't connected now. See `SCREENS.md` of the compositor.

use byo::Command;
use byo::Prop;
use byo::screens::{Place, Screen, Screens, Wanted, settle};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;

use crate::display::{self, Real};
use crate::parts::{button, card, card_with_note, plain_row, row, select, wide_row};
use crate::settings::Settings;

/// The displays, and `byo-windows`, which shows their numbers on them
pub const OBSERVED: &str = "screen,window-manager";

/// The setting, by its domain and key
const SETTING: &str = "display-screens";

/// Whether all of them change spaces at the same time, which `byo-windows` reads
const SPACES: &str = "windows-spaces";

/// How large the picture of all of them is
const CANVAS: (f64, f64) = (300.0, 180.0);

/// What has to be free around them there, so that one can be put on each side
const AROUND: f64 = 36.0;

/// Whoever moves one less only wanted to press it.
const SLOP: f64 = 3.0;

#[derive(Default)]
pub struct Displays {
    known: Screens,
    /// Where they are, the main one first, or where they will be in a moment. They have the keys of the screens.
    places: Vec<(String, Place)>,
    drag: Option<Drag>,
    /// The value of [`SPACES`], or nothing if nobody has changed it
    spaces: String,
    /// The object of `byo-windows`, which can show the numbers
    manager: Option<String>,
}

struct Drag {
    key: String,
    from: (f64, f64),
    by: (f64, f64),
}

/// How the plane of the displays is drawn
struct Canvas {
    factor: f64,
    /// Where 0 is
    zero: (f64, f64),
}

impl Canvas {
    fn new(places: &[(String, Place)]) -> Self {
        let edge = |of: fn(&Place) -> f64, best: fn(f64, f64) -> f64| {
            places
                .iter()
                .map(|(_, p)| of(p))
                .reduce(best)
                .unwrap_or(0.0)
        };
        let (left, top) = (edge(|p| p.x, f64::min), edge(|p| p.y, f64::min));
        let width = edge(Place::right, f64::max) - left;
        let height = edge(Place::bottom, f64::max) - top;
        let (w, h) = (CANVAS.0 - 2.0 * AROUND, CANVAS.1 - 2.0 * AROUND);
        let factor = (w / width.max(1.0)).min(h / height.max(1.0));
        let zero = |all: f64, start: f64, size: f64| all / 2.0 - (start + size / 2.0) * factor;
        Self {
            factor,
            zero: (zero(CANVAS.0, left, width), zero(CANVAS.1, top, height)),
        }
    }

    fn class(&self, place: &Place, (x, y): (f64, f64)) -> String {
        // A small line of the background is between them.
        let numbers = [
            self.zero.0 + place.x * self.factor + x + 1.0,
            self.zero.1 + place.y * self.factor + y + 1.0,
            place.width * self.factor - 2.0,
            place.height * self.factor - 2.0,
        ];
        let [x, y, width, height] = numbers.map(f64::round);
        format!(
            "absolute left-[{x}px] top-[{y}px] w-[{width}px] h-[{height}px] flex flex-col items-center \
             justify-center rounded-sm border border-line bg-sky-200 dark:bg-slate-800 overflow-clip"
        )
    }
}

fn box_id(key: &str) -> String {
    format!("screen-box-{key}")
}

fn real(screen: &Screen) -> Option<Real> {
    let (width, height) = screen.pixels;
    let is_known = width > 0.0 && height > 0.0 && screen.base > 0.0;
    is_known.then_some((width, height, screen.base))
}

/// Change what is wanted for one, and leave the others as they are.
fn change(all: &mut Vec<Wanted>, key: &str, f: impl FnOnce(&mut Wanted)) {
    let at = all.iter().position(|w| w.name == key);
    let at = at.unwrap_or_else(|| {
        all.push(Wanted {
            name: key.to_owned(),
            ..Wanted::default()
        });
        all.len() - 1
    });
    f(&mut all[at]);
}

fn store(all: &[Wanted], settings: &mut Settings, out: &SharedOut) {
    // One without anything says nothing.
    let all = all
        .iter()
        .filter(|w| w.at.is_some() || w.scale.is_some() || w.is_main);
    let lines: Vec<String> = all.map(Wanted::to_string).collect();
    settings.set_list(SETTING, &lines, out);
}

impl Displays {
    /// Returns whether it was about them.
    pub fn update(&mut self, command: &Command) -> bool {
        match command {
            Command::Upsert { kind, id, .. } if &**kind == "window-manager" => {
                return self.manager.replace(id.to_string()).is_none();
            }
            Command::Destroy { kind, .. } if &**kind == "window-manager" => {
                return self.manager.take().is_some();
            }
            // The settings hear of it, too.
            Command::Event {
                kind, id, props, ..
            } if kind.as_str() == "change" && id.ends_with(&format!("set-{SPACES}")) => {
                self.spaces = get(props, "value").unwrap_or_default().to_owned();
                return false;
            }
            _ => {}
        }
        if !self.known.apply(command) {
            return false;
        }
        // Those that someone else sees aren't here.
        let main = self.known.main().map(|s| s.id.clone());
        let mut own: Vec<_> = self.known.iter().filter(|s| s.of.is_none()).collect();
        // `byo-windows` numbers them in the same way.
        own.sort_by_key(|&s| (Some(&s.id) != main.as_ref(), s.key()));
        self.places = own.iter().map(|s| (s.key().to_owned(), s.place)).collect();
        self.drag = None;
        true
    }

    fn screen(&self, key: &str) -> Option<&Screen> {
        self.known.iter().find(|s| s.key() == key)
    }

    pub fn has_several(&self) -> bool {
        self.places.len() > 1
    }

    /// How large everything should be on one
    fn size(&self, key: &str, settings: &Settings) -> f64 {
        let own = Wanted::parse_all(settings.get(SETTING));
        let own = own.iter().find(|w| w.name == key).and_then(|w| w.scale);
        own.unwrap_or_else(|| settings.get("display-scale").parse().unwrap_or(1.0))
    }

    /// The same if there is only one
    pub fn only_size(&self, settings: &Settings) -> f64 {
        let key = self.places.first().map_or("", |(key, _)| key);
        self.size(key, settings)
    }

    /// Everything about where they are. Without several, there is only something if one can add more.
    pub fn draw(&self, page: &mut Page) {
        if self.has_several() {
            let note = "Drag displays to arrange them";
            card_with_note("screens", "Arrangement", note, page, |page| {
                plain_row("screens-all", page, |page| self.draw_canvas(page));
                row("screens-main-r", "Main display", "", page, |page| {
                    let options: Vec<String> = (self.places.iter())
                        .map(|(key, _)| format!("{key}={}", self.name(key)))
                        .collect();
                    let main = &self.places[0].0;
                    select("screens-main", &options.join("\n"), main, page);
                });
                row(
                    "windows-spaces-r",
                    "Spaces",
                    "Shared ones switch on all displays at once",
                    page,
                    |page| {
                        let options = "separate=Separate\ntogether=Shared";
                        let value = match self.spaces.as_str() {
                            "together" => "together",
                            _ => "separate",
                        };
                        select(&format!("opt-{SPACES}"), options, value, page);
                    },
                );
                if self.manager.is_some() {
                    let note = "Shows the number and name of each display on it";
                    row(
                        "screens-identify-r",
                        "Display numbers",
                        note,
                        page,
                        |page| {
                            button("screens-identify", "Identify", "default", page);
                        },
                    );
                }
            });
        }
        if self.known.iter().any(|s| s.is_window) {
            card("screens-windows", "", page, |page| {
                let note = "Each display is a window. Close it to remove the display.";
                row("screens-add-r", "Display windows", note, page, |page| {
                    button("screens-add", "Add Display", "default", page);
                });
            });
        }
    }

    fn name(&self, key: &str) -> &str {
        let name = self.screen(key).map_or("", |s| s.name.as_str());
        if name.is_empty() { "Display" } else { name }
    }

    fn draw_canvas(&self, page: &mut Page) {
        let canvas = Canvas::new(&self.places);
        let (width, height) = CANVAS;
        let class = format!("w-full flex flex-row justify-center h-[{height}px]");
        page.view("screens-canvas-place", &class, |page| {
            let class = format!("relative shrink-0 w-[{width}px] h-[{height}px] overflow-clip");
            page.view("screens-canvas", &class, |page| {
                for (i, (key, place)) in self.places.iter().enumerate() {
                    let id = box_id(key);
                    let props = [
                        val("class", canvas.class(place, (0.0, 0.0))),
                        val("events", "pointerdown, pointermove, pointerup"),
                        val("cursor", "grab"),
                        val("aria-label", self.name(key)),
                    ];
                    page.put_with("view", &id, &props, |page| {
                        if i == 0 {
                            // The menu bar of the main one
                            let class = "absolute left-0 top-0 w-full h-[5px] bg-white border-b \
                                         border-line pointer-events-none";
                            page.view(&format!("{id}-bar"), class, |_| ());
                        }
                        let class = "text-lg font-semibold text-fg pointer-events-none";
                        page.text(&format!("{id}-number"), &(i + 1).to_string(), class);
                        let class = "max-w-full truncate px-1 text-xs text-fg pointer-events-none";
                        page.text(&format!("{id}-name"), self.name(key), class);
                    });
                }
            });
        });
    }

    /// The scale of each. The row of the main one has the same name as that of an only one.
    pub fn draw_scales(&self, settings: &Settings, page: &mut Page) {
        for (i, (key, _)) in self.places.iter().enumerate() {
            let real = self.screen(key).and_then(real);
            let id = match i {
                0 => "display-scale-r".to_owned(),
                _ => format!("display-scale-{key}-r"),
            };
            let (range, size) = display::range(real, self.size(key, settings));
            let about = display::note(real, size);
            wide_row(&id, self.name(key), &about, page, |page| {
                display::sizes(&format!("screen-scale-{key}"), range, size, page);
            });
        }
    }

    /// Someone moves one of them. Returns whether it was that, and if so, whether everything has to be drawn again.
    pub fn drag(
        &mut self,
        kind: &str,
        id: &str,
        props: &[Prop],
        settings: &mut Settings,
        out: &SharedOut,
    ) -> Option<bool> {
        let key = id.strip_prefix("screen-box-")?;
        let place = self.places.iter().find(|(k, _)| k == key)?.1;
        let side = |name| get(props, name).and_then(|v| v.parse::<f64>().ok());
        let at = (side("client-x")?, side("client-y")?);
        if kind == "pointerdown" {
            if get(props, "button").is_none_or(|b| b == "0") {
                self.drag = Some(Drag {
                    key: key.to_owned(),
                    from: at,
                    by: (0.0, 0.0),
                });
            }
            return Some(false);
        }
        let Some(drag) = self.drag.as_mut().filter(|d| d.key == key) else {
            return Some(false);
        };
        drag.by = (at.0 - drag.from.0, at.1 - drag.from.1);
        let (by, canvas) = (drag.by, Canvas::new(&self.places));
        if kind != "pointerup" {
            let class = [val("class", canvas.class(&place, by))];
            out.batch(|em| em.patch("view", id, &class));
            return Some(false);
        }
        self.drag = None;
        if by.0.hypot(by.1) >= SLOP {
            let by = (by.0 / canvas.factor, by.1 / canvas.factor);
            self.move_by(key, by);
            self.keep(settings, out);
        }
        // It may be where it was before, and nothing else would put it there again.
        if let Some((_, place)) = self.places.iter().find(|(k, _)| k == key) {
            let class = Canvas::new(&self.places).class(place, (0.0, 0.0));
            out.batch(|em| em.patch("view", id, &[val("class", class)]));
        }
        Some(true)
    }

    fn move_by(&mut self, key: &str, (x, y): (f64, f64)) {
        if let Some((_, place)) = self.places.iter_mut().find(|(k, _)| k == key) {
            (place.x, place.y) = ((place.x + x).round(), (place.y + y).round());
        }
        self.settle();
    }

    /// They are next to each other, and the main one begins at 0.
    fn settle(&mut self) {
        let mut places: Vec<Place> = self.places.iter().map(|(_, place)| *place).collect();
        settle(&mut places);
        let zero = places.first().map_or((0.0, 0.0), |p| (p.x, p.y));
        for ((_, old), new) in self.places.iter_mut().zip(places) {
            *old = Place::new(new.x - zero.0, new.y - zero.1, new.width, new.height);
        }
    }

    /// Remember where they are.
    fn keep(&self, settings: &mut Settings, out: &SharedOut) {
        let mut all = Wanted::parse_all(settings.get(SETTING));
        for (key, place) in &self.places {
            change(&mut all, key, |wanted| wanted.at = Some((place.x, place.y)));
        }
        store(&all, settings, out);
    }

    /// Returns whether it was about them.
    pub fn event(
        &mut self,
        kind: &str,
        id: &str,
        props: &[Prop],
        settings: &mut Settings,
        out: &SharedOut,
    ) -> bool {
        let value = get(props, "value").unwrap_or_default();
        match (kind, id) {
            ("press", "screens-add") => {
                if let Some(screen) = self.known.iter().find(|s| s.is_window) {
                    out.batch(|em| em.message("add", &screen.id, &[]));
                }
                return true;
            }
            ("press", "screens-identify") => {
                if let Some(manager) = &self.manager {
                    out.batch(|em| em.message("identify", manager, &[]));
                }
                return true;
            }
            // Whoever keeps the settings changes it.
            ("change", id) if id.strip_prefix("opt-") == Some(SPACES) => {
                value.clone_into(&mut self.spaces);
                return false;
            }
            ("change", "screens-main") => {
                let Some(at) = self.places.iter().position(|(key, _)| key == value) else {
                    return true;
                };
                self.places[..=at].rotate_right(1);
                self.settle();
                let mut all = Wanted::parse_all(settings.get(SETTING));
                all.iter_mut().for_each(|wanted| wanted.is_main = false);
                for (i, (key, place)) in self.places.iter().enumerate() {
                    change(&mut all, key, |wanted| {
                        wanted.at = Some((place.x, place.y));
                        wanted.is_main = i == 0;
                    });
                }
                store(&all, settings, out);
                return true;
            }
            _ => {}
        }
        let Some(key) = id.strip_prefix("screen-scale-") else {
            return false;
        };
        let size = display::step(value.parse().unwrap_or(1.0));
        match kind {
            // Everything changes with it, so that has to wait until it is let go.
            "input" => {
                let about = display::note(self.screen(key).and_then(real), size);
                let is_main = self.places.first().is_some_and(|(main, _)| main == key);
                let row = match is_main {
                    true => "display-scale-r-row".to_owned(),
                    false => format!("display-scale-{key}-r-row"),
                };
                out.batch(|em| {
                    em.patch("slider", id, &[val("value", value)])?;
                    em.patch("form-row", &row, &[val("note", about)])
                });
            }
            "change" => {
                let mut all = Wanted::parse_all(settings.get(SETTING));
                change(&mut all, key, |wanted| wanted.scale = Some(size));
                store(&all, settings, out);
            }
            _ => return false,
        }
        true
    }

    /// There is one size for all again, as there is only one display.
    pub fn forget_size(&self, settings: &mut Settings, out: &SharedOut) {
        let mut all = Wanted::parse_all(settings.get(SETTING));
        let only = self.places.first().map(|(key, _)| key.as_str());
        let own = all.iter_mut().find(|w| Some(w.name.as_str()) == only);
        if let Some(wanted) = own.filter(|w| w.scale.is_some()) {
            wanted.scale = None;
            store(&all, settings, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo_kit::out::test_out;

    const TWO: &str = "+screen c:dp-1 name=Built-in x=0 y=0 width=1000 height=800 scale=1 pixel-ratio=1 pixels='1000 800' main
         +screen c:dp-2 name=Beamer x=1000 y=0 width=500 height=400 scale=1 pixel-ratio=1 pixels='500 400'";

    fn two() -> Displays {
        let mut displays = Displays::default();
        for command in parse(TWO).unwrap() {
            assert!(displays.update(&command));
        }
        displays
    }

    fn at(x: f64, y: f64) -> [Prop; 3] {
        [
            val("client-x", x.to_string()),
            val("client-y", y.to_string()),
            val("button", "0"),
        ]
    }

    #[test]
    fn moving_one() {
        let (out, take) = test_out();
        let (mut displays, mut settings) = (two(), Settings::default());
        let factor = Canvas::new(&displays.places).factor;
        let mut send = |displays: &mut Displays, kind: &str, x: f64, y: f64| {
            let all = displays.drag(kind, "screen-box-dp-2", &at(x, y), &mut settings, &out);
            (all, take())
        };
        send(&mut displays, "pointerdown", 100.0, 100.0);
        // Only a click
        let (all, said) = send(&mut displays, "pointerup", 101.0, 100.0);
        assert!(all == Some(true) && !said.contains(".set"), "{said}");
        // To the left of the other one, and a bit too far
        send(&mut displays, "pointerdown", 100.0, 100.0);
        let x = 100.0 - 1600.0 * factor;
        let (all, said) = send(&mut displays, "pointermove", x, 100.0);
        assert!(
            all == Some(false) && said.contains("@view screen-box-dp-2"),
            "{said}"
        );
        let (_, said) = send(&mut displays, "pointerup", x, 100.0);
        assert!(said.contains("dp-1 x=0 y=0\\ndp-2 x=-500 y=0\""), "{said}");
        assert!(
            displays
                .drag("pointerdown", "other", &[], &mut Settings::default(), &out)
                .is_none()
        );
    }

    #[test]
    fn numbers_and_spaces() {
        let (out, take) = test_out();
        let (mut displays, mut settings) = (two(), Settings::default());
        let draw = |displays: &Displays| {
            let mut page = Page::new(());
            displays.draw(&mut page);
            String::from_utf8(page.commands).unwrap()
        };
        let drawn = draw(&displays);
        assert!(
            drawn.contains("screen-box-dp-2-number content=2"),
            "{drawn}"
        );
        // Nobody could show them.
        assert!(!drawn.contains("screens-identify"));
        let manager = parse("+window-manager w:manager").unwrap();
        assert!(displays.update(&manager[0]) && !displays.update(&manager[0]));
        assert!(draw(&displays).contains("+button screens-identify"));
        assert!(displays.event("press", "screens-identify", &[], &mut settings, &out));
        assert!(take().contains(".identify w:manager"));

        let value = [val("value", "together")];
        let id = "opt-windows-spaces";
        assert!(!displays.event("change", id, &value, &mut settings, &out));
        assert!(settings.event("change", id, &value, &out));
        assert!(take().contains(".set set-windows-spaces value=together"));
        assert!(draw(&displays).contains("value=together"));
        let change = parse("!change 0 set-windows-spaces value=separate").unwrap();
        assert!(!displays.update(&change[0]));
        assert!(!draw(&displays).contains("value=together"));
    }

    #[test]
    fn another_main_one() {
        let (out, take) = test_out();
        let (mut displays, mut settings) = (two(), Settings::default());
        settings.set_list(SETTING, &["dp-9 x=5 y=5 main".into()], &out);
        take();
        let value = [val("value", "dp-2")];
        assert!(displays.event("change", "screens-main", &value, &mut settings, &out));
        let wanted = "dp-9 x=5 y=5\ndp-2 x=0 y=0 main\ndp-1 x=-1000 y=0";
        assert_eq!(settings.get(SETTING), wanted);
    }

    #[test]
    fn a_size_for_each() {
        let (out, _) = test_out();
        let (mut displays, mut settings) = (two(), Settings::default());
        let value = [val("value", "1.25")];
        assert!(displays.event("change", "screen-scale-dp-2", &value, &mut settings, &out));
        assert_eq!(settings.get(SETTING), "dp-2 scale=1.25");
        assert_eq!(displays.size("dp-2", &settings), 1.25);
        assert_eq!(displays.size("dp-1", &settings), 1.0);
        for command in parse("-screen c:dp-1").unwrap() {
            displays.update(&command);
        }
        assert_eq!(displays.only_size(&settings), 1.25);
        displays.forget_size(&mut settings, &out);
        assert_eq!(settings.get(SETTING), "");
    }
}
