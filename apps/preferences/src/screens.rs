//! Several displays: where they are next to each other, which one is the main one, and how large everything is on each.
//!
//! The compositor has a `screen` object for each. What people choose is in the setting `screens` of the domain `display`,
//! with one in each line, also for those that aren't connected now. See `SCREENS.md` of the compositor.
//!
//! A phone isn't next to any of the others, so it isn't in the picture of them. What each is used as can be chosen.

use std::fmt::Write;

use byo::Command;
use byo::Prop;
use byo::screens::{Place, Screen, Screens, Wanted, settle};
use byo_kit::alert::{Alert, Answer};
use byo_kit::out::{SharedOut, options, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::{tr, trc, trn};

use crate::display::{self, Real};
use crate::parts::{button, card, card_with_note, plain_row, row, select, wide_row};
use crate::settings::Settings;

/// The displays, and `byo-windows`, which shows their numbers on them
pub const OBSERVED: &str = "screen,window-manager";

/// The setting, by its domain and key
const SETTING: &str = "display-screens";

/// Whether all of them change spaces at the same time, which `byo-windows` reads
const SPACES: &str = "windows-spaces";

/// What the main one is used as. Those with only one display have it, and it counts more than what is in [`SETTING`].
const DEVICE: &str = "appearance-device";
const AUTO: &str = "auto";

/// Whether they show what is brighter than white, for those that don't say something else in [`SETTING`]
const HDR: &str = "display-hdr";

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
    /// What [`SETTING`] was before another resolution, until someone says that they can see it
    before: Option<Vec<String>>,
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

/// The question whether one sees anything, and when nobody has said so
const KEEP: &str = "mode-keep";
const KEEP_TIME: &str = "mode-time";
const SECONDS: u32 = 15;

/// `1024x768@60` for people
fn mode_name(mode: &str) -> String {
    let (size, rate) = mode.split_once('@').unwrap_or((mode, ""));
    let size = size.replace('x', " × ");
    match rate {
        "" => size,
        rate => format!("{size}, {rate} Hz"),
    }
}

/// How many colors there are with so many bits
fn depth_name(bits: u32) -> String {
    match bits {
        // Translators: How many colors there are
        24 | 32 => tr!("Millions").to_owned(),
        16 => "65,536".to_owned(),
        15 => "32,768".to_owned(),
        1 => tr!("Black and White").to_owned(),
        bits => (1_u64 << bits.min(32)).to_string(),
    }
}

fn store(all: &[Wanted], settings: &mut Settings, out: &SharedOut) {
    // One without anything says nothing.
    let all = all.iter().filter(|w| w.to_string() != w.name);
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
        self.places = own
            .iter()
            .map(|s| (s.key().to_owned(), s.whole()))
            .collect();
        self.drag = None;
        true
    }

    fn screen(&self, key: &str) -> Option<&Screen> {
        self.known.iter().find(|s| s.key() == key)
    }

    pub fn has_several(&self) -> bool {
        self.places.len() > 1
    }

    fn is_phone(&self, key: &str) -> bool {
        self.screen(key).is_some_and(Screen::is_phone)
    }

    /// Those that are next to each other, as phones aren't
    fn arranged(&self) -> Vec<(String, Place)> {
        let all = self.places.iter().filter(|(key, _)| !self.is_phone(key));
        all.cloned().collect()
    }

    /// What someone has chosen to use one as
    fn device(&self, key: &str, settings: &Settings) -> String {
        let is_main = self.places.first().is_none_or(|(main, _)| main == key);
        let of_main = settings.get(DEVICE);
        if is_main && !matches!(of_main, "" | AUTO) {
            return of_main.to_owned();
        }
        let all = Wanted::parse_all(settings.get(SETTING));
        let own = all.into_iter().find(|w| w.name == key);
        own.and_then(|w| w.device).unwrap_or_else(|| AUTO.into())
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
            let is_arranged = self.arranged().len() > 1;
            let (title, note) = match is_arranged {
                true => (tr!("Arrangement"), tr!("Drag displays to arrange them")),
                false => (tr!("Displays"), ""),
            };
            card_with_note("screens", title, note, page, |page| {
                if is_arranged {
                    plain_row("screens-all", page, |page| self.draw_canvas(page));
                }
                row("screens-main-r", tr!("Main display"), "", page, |page| {
                    let options: Vec<String> = (self.places.iter())
                        .map(|(key, _)| format!("{key}={}", self.name(key)))
                        .collect();
                    let main = &self.places[0].0;
                    select("screens-main", &options.join("\n"), main, page);
                });
                row(
                    "windows-spaces-r",
                    tr!("Workspaces"),
                    tr!("Shared ones switch on all displays at once"),
                    page,
                    |page| {
                        let options = &options(&[
                            // Translators: Each display has its own workspaces; the other choice is “Shared”
                            ("separate", tr!("Separate")),
                            ("together", trc!("one for all displays", "Shared")),
                        ]);
                        let value = match self.spaces.as_str() {
                            "together" => "together",
                            _ => "separate",
                        };
                        select(&format!("opt-{SPACES}"), options, value, page);
                    },
                );
                if self.manager.is_some() {
                    let note = tr!("Shows the number and name of each display on it");
                    row(
                        "screens-identify-r",
                        tr!("Display numbers"),
                        note,
                        page,
                        |page| {
                            // Translators: The button that shows on each display which one it is
                            button("screens-identify", tr!("Identify"), "default", page);
                        },
                    );
                }
            });
        }
        if self.known.iter().any(|s| s.is_window) {
            card("screens-windows", "", page, |page| {
                let note = tr!("Each display is a window. Close it to remove the display.");
                row(
                    "screens-add-r",
                    tr!("Display windows"),
                    note,
                    page,
                    |page| {
                        button("screens-add", tr!("Add Display"), "default", page);
                    },
                );
            });
        }
    }

    /// Whether each is a phone or not
    pub fn draw_devices(&self, settings: &Settings, page: &mut Page) {
        let options = &options(&[
            ("auto", tr!("Automatic")),
            ("phone", tr!("Phone")),
            ("desktop", trc!("computer", "Desktop")),
        ]);
        if !self.has_several() {
            let key = self.places.first().map_or("", |(key, _)| key);
            let device = self.device(key, settings);
            let note = tr!("Phones have a home screen, and apps that fill the screen");
            card("device", "", page, |page| {
                row("device-r", tr!("Use as"), note, page, |page| {
                    select(&format!("opt-{DEVICE}"), options, &device, page);
                });
            });
            self.draw_orientations(settings, page);
            return;
        }
        let note = tr!(
            "Phones have a home screen, and apps that fill the screen. They aren’t arranged with other displays."
        );
        card_with_note("device", tr!("Use as"), note, page, |page| {
            for (i, (key, _)) in self.places.iter().enumerate() {
                let id = match i {
                    0 => "device-r".to_owned(),
                    _ => format!("device-{key}-r"),
                };
                row(&id, self.name(key), "", page, |page| {
                    let device = self.device(key, settings);
                    select(&format!("screen-device-{key}"), options, &device, page);
                });
            }
        });
        self.draw_orientations(settings, page);
    }

    /// Which way up phones are
    fn draw_orientations(&self, settings: &Settings, page: &mut Page) {
        let options = &options(&[
            ("auto", tr!("Automatic")),
            // Translators: The screen is higher than wide
            ("portrait", tr!("Portrait")),
            // Translators: The screen is wider than high
            ("landscape", tr!("Landscape")),
        ]);
        let phones: Vec<&str> = (self.places.iter().map(|(key, _)| key.as_str()))
            .filter(|key| self.is_phone(key))
            .collect();
        if phones.is_empty() {
            return;
        }
        let all = Wanted::parse_all(settings.get(SETTING));
        card("orientation", "", page, |page| {
            for key in &phones {
                let own = all.iter().find(|w| w.name == *key);
                let value = match own.and_then(|w| w.orientation.as_deref()) {
                    None => AUTO,
                    Some(landscape) if landscape.starts_with("landscape") => "landscape",
                    Some(_) => "portrait",
                };
                let label = match phones.len() {
                    1 => tr!("Orientation").to_owned(),
                    _ => tr!("Orientation of {display}", display = self.name(key)),
                };
                row(&format!("turn-{key}-r"), &label, "", page, |page| {
                    select(&format!("screen-turn-{key}"), options, value, page);
                });
            }
        });
    }

    fn name(&self, key: &str) -> &str {
        let name = self.screen(key).map_or("", |s| s.name.as_str());
        if name.is_empty() {
            tr!("Display")
        } else {
            name
        }
    }

    fn draw_canvas(&self, page: &mut Page) {
        let canvas = Canvas::new(&self.arranged());
        let (width, height) = CANVAS;
        let class = format!("w-full flex flex-row justify-center h-[{height}px]");
        page.view("screens-canvas-place", &class, |page| {
            let class = format!("relative shrink-0 w-[{width}px] h-[{height}px] overflow-clip");
            page.view("screens-canvas", &class, |page| {
                for (i, (key, place)) in self.places.iter().enumerate() {
                    if self.is_phone(key) {
                        continue;
                    }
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
            let stops = display::Stops::new(real, self.size(key, settings));
            let about = display::note(real, stops.scale);
            wide_row(&id, self.name(key), &about, page, |page| {
                display::sizes(&format!("screen-scale-{key}"), &stops, page);
            });
        }
    }

    /// When something can be brighter than white, for each that can do it
    pub fn draw_hdr(&self, settings: &Settings, page: &mut Page) {
        let can = |key: &str| self.screen(key).is_some_and(|s| s.is_hdr_capable);
        let able = self.places.iter().map(|(key, _)| key.as_str());
        let able: Vec<&str> = able.filter(|key| can(key)).collect();
        let all = Wanted::parse_all(settings.get(SETTING));
        for (i, key) in able.into_iter().enumerate() {
            let own = all.iter().find(|w| w.name == key);
            let value = own.and_then(|w| w.hdr.as_deref());
            let value = match value.unwrap_or(settings.get(HDR)) {
                "on" => "on",
                "auto" => "auto",
                _ => "off",
            };
            let note = match value {
                "on" => tr!("Bright parts of videos and pictures are brighter than white"),
                "auto" => tr!("Used while there is a video or picture that has it"),
                _ => tr!("Bright parts of videos and pictures aren’t brighter than white"),
            };
            let label = match self.has_several() {
                true => tr!("High dynamic range on {display}", display = self.name(key)),
                false => tr!("High dynamic range").to_owned(),
            };
            let row_id = match i {
                0 => "display-hdr-r".to_owned(),
                _ => format!("display-hdr-{key}-r"),
            };
            let id = match self.has_several() {
                true => format!("screen-hdr-{key}"),
                false => format!("opt-{HDR}"),
            };
            row(&row_id, &label, note, page, |page| {
                select(
                    &id,
                    &options(&[
                        ("auto", tr!("Automatic")),
                        ("on", tr!("On")),
                        ("off", tr!("Off")),
                    ]),
                    value,
                    page,
                );
            });
        }
    }

    /// What can draw everything, if the compositor says so
    pub fn renderers(&self) -> &[String] {
        let first = self.places.iter().find_map(|(key, _)| self.screen(key));
        first.map_or(&[], |screen| &screen.renderers)
    }

    /// How many pixels and colors each one shows, if that can be changed
    pub fn draw_modes(&self, settings: &Settings, page: &mut Page) {
        let all = Wanted::parse_all(settings.get(SETTING));
        for (i, (key, _)) in self.places.iter().enumerate() {
            let Some(screen) = self.screen(key) else {
                continue;
            };
            let own = all.iter().find(|w| w.name == *key);
            let label = |what: &str| match self.has_several() {
                true => format!("{what} of {}", self.name(key)),
                false => what.to_owned(),
            };
            // The first one of each can be found by searching for it.
            let row_id = |what: &str| match i {
                0 => format!("display-{what}-r"),
                _ => format!("display-{what}-{key}-r"),
            };
            if let (Some(mode), [best, ..]) = (&screen.mode, &*screen.modes) {
                let mut options = format!("{AUTO}={} (Recommended)", mode_name(best));
                for other in &screen.modes[1..] {
                    write!(options, "\n{other}={}", mode_name(other)).expect("it is text");
                }
                let chosen = own.and_then(|w| w.mode.as_deref());
                let chosen = chosen.filter(|_| mode != best).map_or(AUTO, |_| mode);
                row(
                    &row_id("mode"),
                    &label(tr!("Resolution")),
                    "",
                    page,
                    |page| {
                        select(&format!("screen-mode-{key}"), &options, chosen, page);
                    },
                );
            }
            if let (Some(depth), true) = (screen.depth, screen.depths.len() > 1) {
                let options = screen.depths.iter();
                let options: Vec<_> = options.map(|d| format!("{d}={}", depth_name(*d))).collect();
                let id = format!("screen-depth-{key}");
                row(&row_id("depth"), &label(tr!("Colors")), "", page, |page| {
                    select(&id, &options.join("\n"), &depth.to_string(), page);
                });
            }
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
        let arranged = self.arranged();
        let place = arranged.iter().find(|(k, _)| k == key)?.1;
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
        let (by, canvas) = (drag.by, Canvas::new(&arranged));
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
            let class = Canvas::new(&self.arranged()).class(place, (0.0, 0.0));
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

    /// They are next to each other, and the first one begins at 0.
    fn settle(&mut self) {
        let arranged = self.arranged();
        let mut places: Vec<Place> = arranged.iter().map(|(_, place)| *place).collect();
        settle(&mut places);
        let zero = places.first().map_or((0.0, 0.0), |p| (p.x, p.y));
        for ((key, _), new) in arranged.iter().zip(places) {
            let Some((_, old)) = self.places.iter_mut().find(|(k, _)| k == key) else {
                continue;
            };
            *old = Place::new(new.x - zero.0, new.y - zero.1, new.width, new.height);
        }
    }

    /// Remember where they are.
    fn keep(&self, settings: &mut Settings, out: &SharedOut) {
        let mut all = Wanted::parse_all(settings.get(SETTING));
        for (key, place) in &self.arranged() {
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
            ("press", KEEP) | ("fire", KEEP_TIME) => {
                let before = self.before.take();
                if let Some(before) = before.filter(|_| Answer::of(props).button != "keep") {
                    settings.set_list(SETTING, &before, out);
                }
                out.batch(|em| {
                    em.destroy("timer", KEEP_TIME)?;
                    em.destroy("alert", KEEP)
                });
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
                let old = self.places[0].0.clone();
                let device = self.device(&old, settings);
                self.places[..=at].rotate_right(1);
                self.settle();
                let mut all = Wanted::parse_all(settings.get(SETTING));
                // What was said about the main one is about that one, and not about the new one.
                if !matches!(settings.get(DEVICE), "" | AUTO) {
                    change(&mut all, &old, |wanted| wanted.device = Some(device));
                    settings.set(DEVICE, AUTO, out);
                }
                all.iter_mut().for_each(|wanted| wanted.is_main = false);
                for (i, (key, place)) in self.places.iter().enumerate() {
                    let is_phone = self.is_phone(key);
                    change(&mut all, key, |wanted| {
                        if !is_phone {
                            wanted.at = Some((place.x, place.y));
                        }
                        wanted.is_main = i == 0;
                    });
                }
                store(&all, settings, out);
                return true;
            }
            _ => {}
        }
        if kind == "change" && id.strip_prefix("opt-") == Some(DEVICE) {
            // Whoever keeps the settings changes it, but nothing else may say something about the only one.
            if let Some((key, _)) = self.places.first() {
                self.use_as(key, AUTO, settings, out);
            }
            return false;
        }
        if (kind, id.strip_prefix("opt-")) == ("change", Some(HDR)) {
            // The same here
            let mut all = Wanted::parse_all(settings.get(SETTING));
            let only = self.places.first().map(|(key, _)| key.as_str());
            let own = all.iter_mut().find(|w| Some(w.name.as_str()) == only);
            if let Some(wanted) = own.filter(|w| w.hdr.is_some()) {
                wanted.hdr = None;
                store(&all, settings, out);
            }
            return false;
        }
        if let Some(key) = id.strip_prefix("screen-hdr-") {
            if kind == "change" && byo::screens::is_hdr(value) {
                let mut all = Wanted::parse_all(settings.get(SETTING));
                change(&mut all, key, |wanted| wanted.hdr = Some(value.to_owned()));
                store(&all, settings, out);
            }
            return true;
        }
        if let Some(key) = id.strip_prefix("screen-mode-") {
            if kind == "change" && (value == AUTO || byo::screens::is_mode(value)) {
                let mut all = Wanted::parse_all(settings.get(SETTING));
                let before = || settings.get(SETTING).lines().map(str::to_owned).collect();
                self.before.get_or_insert_with(before);
                let new = (value != AUTO).then(|| value.to_owned());
                change(&mut all, key, |wanted| wanted.mode = new);
                store(&all, settings, out);
                // A monitor may not show what it has promised.
                let mut page = Page::new(());
                let text = trn!(
                    "The previous resolution will be restored in {count} second unless you keep the new one.",
                    "The previous resolution will be restored in {count} seconds unless you keep the new one.",
                    SECONDS
                );
                Alert::new(tr!("Keep This Resolution?"))
                    .text(&text)
                    // Translators: The button that keeps the new settings of displays, instead of restoring the old ones
                    .button("keep", tr!("Keep"))
                    .button("cancel", trc!("settings", "Restore"))
                    .parent("settings")
                    .put(KEEP, &mut page);
                let delay = [val("delay", (SECONDS * 1000).to_string())];
                page.put("timer", KEEP_TIME, &delay);
                page.send(out);
            }
            return true;
        }
        if let Some(key) = id.strip_prefix("screen-depth-") {
            if let ("change", Ok(depth)) = (kind, value.parse()) {
                let mut all = Wanted::parse_all(settings.get(SETTING));
                change(&mut all, key, |wanted| wanted.depth = Some(depth));
                store(&all, settings, out);
            }
            return true;
        }
        if let Some(key) = id.strip_prefix("screen-device-") {
            if kind == "change" {
                let is_main = self.places.first().is_some_and(|(main, _)| main == key);
                if is_main && !matches!(settings.get(DEVICE), "" | AUTO) {
                    settings.set(DEVICE, AUTO, out);
                }
                self.use_as(key, value, settings, out);
            }
            return true;
        }
        if let Some(key) = id.strip_prefix("screen-turn-") {
            if kind == "change" {
                let mut all = Wanted::parse_all(settings.get(SETTING));
                let new = byo::screens::orientation(value).map(str::to_owned);
                change(&mut all, key, |wanted| wanted.orientation = new);
                store(&all, settings, out);
            }
            return true;
        }
        let Some(key) = id.strip_prefix("screen-scale-") else {
            return false;
        };
        let Ok(scale) = value.parse::<f64>() else {
            return false;
        };
        let real = self.screen(key).and_then(real);
        match kind {
            // Everything changes with it, so that has to wait until it is let go.
            "input" => {
                let about = display::note(real, scale);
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
                let size = display::relative(real, scale);
                change(&mut all, key, |wanted| wanted.scale = Some(size));
                store(&all, settings, out);
            }
            _ => return false,
        }
        true
    }

    fn use_as(&self, key: &str, device: &str, settings: &mut Settings, out: &SharedOut) {
        let mut all = Wanted::parse_all(settings.get(SETTING));
        let old = all.iter().find(|w| w.name == key);
        let new = Some(device).filter(|d| *d != AUTO).map(str::to_owned);
        if old.and_then(|w| w.device.clone()) != new {
            change(&mut all, key, |wanted| wanted.device = new);
            store(&all, settings, out);
        }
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
    fn a_phone_among_them() {
        let (out, take) = test_out();
        let (mut displays, mut settings) = (two(), Settings::default());
        let phone =
            "+screen c:dsi-1 name=Phone x=1564 y=0 width=390 height=844 scale=1 device=phone";
        assert!(displays.update(&parse(phone).unwrap()[0]));
        let draw = |displays: &Displays, settings: &Settings| {
            let mut page = Page::new(());
            displays.draw(&mut page);
            displays.draw_devices(settings, &mut page);
            String::from_utf8(page.commands).unwrap()
        };
        let drawn = draw(&displays, &settings);
        assert!(drawn.contains("+view screen-box-dp-2"), "{drawn}");
        assert!(!drawn.contains("screen-box-dsi-1"), "{drawn}");
        assert_eq!(drawn.matches("+select screen-device-").count(), 3);
        // The others keep their places next to each other if it is the main one.
        let choose = |to: &str| [val("value", to)];
        settings.set(DEVICE, "desktop", &out);
        assert!(displays.event(
            "change",
            "screens-main",
            &choose("dsi-1"),
            &mut settings,
            &out
        ));
        let wanted = "dp-1 x=0 y=0 device=desktop\ndsi-1 main\ndp-2 x=1000 y=0";
        assert_eq!(settings.get(SETTING), wanted);
        assert_eq!(settings.get(DEVICE), AUTO);
        take();
        let id = "screen-device-dp-1";
        assert!(displays.event("change", id, &choose("auto"), &mut settings, &out));
        let id = "screen-device-dp-2";
        assert!(displays.event("change", id, &choose("phone"), &mut settings, &out));
        let wanted = "dp-1 x=0 y=0\ndsi-1 main\ndp-2 x=1000 y=0 device=phone";
        assert_eq!(settings.get(SETTING), wanted);
        assert!(take().contains(".set set-display-screens"));
        // Only one is left to arrange.
        let phone = parse("@screen c:dp-2 device=phone").unwrap();
        assert!(displays.update(&phone[0]));
        let id = "screen-turn-dp-2";
        assert!(displays.event("change", id, &choose("landscape"), &mut settings, &out));
        assert!(
            settings
                .get(SETTING)
                .ends_with("device=phone orientation=landscape")
        );
        assert!(displays.event("change", id, &choose("auto"), &mut settings, &out));
        assert_eq!(settings.get(SETTING), wanted);
        let drawn = draw(&displays, &settings);
        assert!(!drawn.contains("screen-box-"), "{drawn}");
        assert!(drawn.contains("+select screens-main"), "{drawn}");

        // With only one, there is a setting of its own.
        for command in parse("-screen c:dp-1 -screen c:dsi-1").unwrap() {
            displays.update(&command);
        }
        let drawn = draw(&displays, &settings);
        assert!(drawn.contains("+select opt-appearance-device"), "{drawn}");
        assert!(drawn.contains("value=phone"), "{drawn}");
        let id = "opt-appearance-device";
        assert!(!displays.event("change", id, &choose("auto"), &mut settings, &out));
        assert!(!settings.get(SETTING).contains("device"));
    }

    #[test]
    fn only_displays_that_can_be_brighter() {
        let (out, _) = test_out();
        let (mut displays, mut settings) = (two(), Settings::default());
        let draw = |displays: &Displays, settings: &Settings| {
            let mut page = Page::new(());
            displays.draw_hdr(settings, &mut page);
            String::from_utf8(page.commands).unwrap()
        };
        assert_eq!(draw(&displays, &settings), "");
        displays.update(&parse("@screen c:dp-2 hdr-capable").unwrap()[0]);
        let drawn = draw(&displays, &settings);
        assert!(drawn.contains("High dynamic range on Beamer"), "{drawn}");
        assert!(drawn.contains("+select screen-hdr-dp-2"), "{drawn}");
        assert!(
            !drawn.contains("dp-1") && drawn.contains("value=off"),
            "{drawn}"
        );
        let (id, value) = ("screen-hdr-dp-2", [val("value", "auto")]);
        assert!(displays.event("change", id, &value, &mut settings, &out));
        assert_eq!(settings.get(SETTING), "dp-2 hdr=auto");
        assert!(draw(&displays, &settings).contains("value=auto"));
        // If it is the only one, there is one setting for all.
        displays.update(&parse("-screen c:dp-1").unwrap()[0]);
        let drawn = draw(&displays, &settings);
        assert!(drawn.contains("+select opt-display-hdr"), "{drawn}");
        let value = [val("value", "on")];
        assert!(!displays.event("change", "opt-display-hdr", &value, &mut settings, &out));
        assert_eq!(settings.get(SETTING), "");
    }

    #[test]
    fn pixels_and_colors() {
        let (out, _) = test_out();
        let (mut displays, mut settings) = (two(), Settings::default());
        let draw = |displays: &Displays, settings: &Settings| {
            let mut page = Page::new(());
            displays.draw_modes(settings, &mut page);
            String::from_utf8(page.commands).unwrap()
        };
        assert_eq!(draw(&displays, &settings), "", "the system decides it");
        let can = "@screen c:dp-2 mode=1024x768@60 modes=\"1024x768@60 640x480@59.94\" depth=32 depths=\"32 16 8\"";
        displays.update(&parse(can).unwrap()[0]);
        let drawn = draw(&displays, &settings);
        for text in [
            "Resolution of Beamer",
            "1024 × 768, 60 Hz (Recommended)",
            "640 × 480, 59.94 Hz",
            "65,536",
            "value=auto",
            "value=32",
        ] {
            assert!(drawn.contains(text), "{text}: {drawn}");
        }
        let mut choose = |id: &str, value: &str| {
            let value = [val("value", value)];
            assert!(displays.event("change", id, &value, &mut settings, &out));
            settings.get(SETTING).to_owned()
        };
        let wanted = "dp-2 mode=640x480@59.94";
        assert_eq!(choose("screen-mode-dp-2", "640x480@59.94"), wanted);
        assert_eq!(
            choose("screen-depth-dp-2", "8"),
            format!("{wanted} depth=8")
        );
        assert_eq!(choose("screen-mode-dp-2", "auto"), "dp-2 depth=8");
        // Nobody says that they see anything.
        let mut answer = |displays: &mut Displays, kind: &str, id: &str, button: &str| {
            let button = [val("button", button)];
            assert!(displays.event(kind, id, &button, &mut settings, &out));
            settings.get(SETTING).to_owned()
        };
        assert_eq!(answer(&mut displays, "fire", KEEP_TIME, ""), "");
        assert_eq!(answer(&mut displays, "press", KEEP, "cancel"), "", "late");
        let change = |displays: &mut Displays, settings: &mut Settings| {
            let value = [val("value", "640x480@59.94")];
            assert!(displays.event("change", "screen-mode-dp-2", &value, settings, &out));
        };
        change(&mut displays, &mut settings);
        for (button, left) in [("cancel", ""), ("keep", "dp-2 mode=640x480@59.94")] {
            change(&mut displays, &mut settings);
            let value = [val("button", button)];
            assert!(displays.event("press", KEEP, &value, &mut settings, &out));
            assert_eq!(settings.get(SETTING), left);
        }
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
