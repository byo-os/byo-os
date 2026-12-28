//! Outputs: what clients know about the screens.
//!
//! Each `screen` object of the compositor is a `wl_output`. As long as there is only one, its size is
//! that of a view which fills it, so nothing depends on these objects then. See
//! `system/compositor/SCREENS.md`.
//!
//! All places here are on the plane that the compositor has for all screens. It begins at the main one,
//! so what is to the left of that has negative ones. X11 can't have that, so clients are told of
//! places that count from [`Outputs::corner`].

use std::time::Duration;

use byo::screens::{Place, Screens};
use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::objects::{is, text};
use smithay::output::{self, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Physical, Point, Rectangle, Size, Transform};
use smithay::wayland::output::OutputHandler;

use crate::color_management::Shown;
use crate::out::number;
use crate::root::{Role, Root};
use crate::state::{State, client_state};

/// How long clients can still ask for an output that is gone, as they may not have heard of that yet
const FORGETTING: Duration = Duration::from_secs(10);

/// The view that fills the main screen
const MAIN_VIEW: &str = "screen";

/// What the only screen is called
const ONLY: &str = "BYO-1";

type Area = Rectangle<f64, Logical>;

/// A screen, as clients know it
pub struct Monitor {
    /// That of its `screen`. Empty if there is only one, and nobody has said what it is.
    pub id: String,
    pub output: Output,
    global: GlobalId,
    pub place: Area,
}

impl Monitor {
    fn new(display: &DisplayHandle, name: String, model: String, wanted: Wanted) -> Self {
        let output = Output::new(
            name,
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "BYO/OS".into(),
                model,
            },
        );
        let global = output.create_global::<State>(display);
        Self {
            id: wanted.id,
            output,
            global,
            place: wanted.place,
        }
    }

    /// The same in whole units
    pub fn area(&self) -> Rectangle<i32, Logical> {
        Rectangle::new(
            self.place.loc.to_i32_round(),
            self.place.size.to_i32_round(),
        )
    }
}

/// A screen that there should be
#[derive(Debug, Clone, PartialEq)]
struct Wanted {
    id: String,
    place: Area,
}

/// All that there should be, the main one first
fn wanted(known: &Screens, size: Size<f64, Logical>) -> Vec<Wanted> {
    let main = known.main().map(|s| s.id.as_str());
    if known.len() < 2 {
        return vec![Wanted {
            id: main.unwrap_or_default().to_owned(),
            place: Rectangle::from_size(size),
        }];
    }
    let mut all: Vec<_> = known
        .iter()
        .map(|s| Wanted {
            id: s.id.clone(),
            place: Rectangle::new(
                (s.place.x, s.place.y).into(),
                (s.place.width.max(1.0), s.place.height.max(1.0)).into(),
            ),
        })
        .collect();
    all.sort_by_key(|w| Some(w.id.as_str()) != main);
    all
}

fn plain(area: Area) -> Place {
    Place::new(area.loc.x, area.loc.y, area.size.w, area.size.h)
}

/// The one that shows the most of something, or else the closest one
fn most_on(places: &[Area], area: Area) -> usize {
    let area = plain(area);
    let (x, y) = (area.x + area.width / 2.0, area.y + area.height / 2.0);
    let shown = |i: usize| plain(places[i]).shared_area(&area);
    let far = |i: usize| plain(places[i]).distance(x, y);
    let is_better = |a: usize, b: usize| {
        let by_area = shown(a).total_cmp(&shown(b));
        let by_distance = far(b).total_cmp(&far(a));
        by_area.then(by_distance).is_gt()
    };
    (1..places.len()).fold(0, |best, i| if is_better(i, best) { i } else { best })
}

/// All that show something, or else the closest one
fn all_on(places: &[Area], area: Area) -> Vec<usize> {
    // A window that ends where a screen does isn't on the next one.
    let is_on = |place: &Area| {
        let common = place.intersection(area);
        common.is_some_and(|c| c.size.w >= 1.0 && c.size.h >= 1.0)
    };
    let on: Vec<usize> = (0..places.len()).filter(|i| is_on(&places[*i])).collect();
    match on.is_empty() {
        true => vec![most_on(places, area)],
        false => on,
    }
}

/// How many pixels a picture has of something that is at this place, as the compositor rounds it
fn pixels_of(place: Area, density: f64) -> Size<i32, Physical> {
    let side = |at: f64, length: f64| {
        ((at + length) * density).round() as i32 - (at * density).round() as i32
    };
    let (loc, size) = (place.loc, place.size);
    (side(loc.x, size.w), side(loc.y, size.h)).into()
}

pub struct Outputs {
    /// There is always at least one. The main one is the first.
    all: Vec<Monitor>,
    /// All `screen` objects
    known: Screens,
    /// These have changed.
    is_stale: bool,
    /// How large the main one is, as the view that fills it says
    size: Size<f64, Logical>,
    /// The real pixels of the main display, and how many of them there are for a logical one. Pictures
    /// of the screen have these if it is the only one.
    pixels: Option<(Size<i32, Physical>, f64)>,
    /// How many pixels are drawn for a logical one. With several, pictures have these.
    density: Option<f64>,
    /// Smithay panics if a client asks about an output that isn't there any more.
    gone: Vec<Output>,
    /// Views that fill the others: their IDs, and those of the screens
    views: Vec<(String, String)>,
    /// The `reserve` objects of others, such as that of the menu bar
    panels: ObjectTree,
    are_panels_stale: bool,
    /// Our own ones
    pub reserved: Vec<(String, Vec<Prop>)>,
}

impl Outputs {
    pub fn new(display: &DisplayHandle) -> Self {
        let size = Size::from((1280.0, 800.0));
        let only = wanted(&Screens::default(), size).remove(0);
        Self {
            all: vec![Monitor::new(display, ONLY.into(), "Screen".into(), only)],
            known: Screens::default(),
            is_stale: false,
            size,
            pixels: None,
            density: None,
            gone: Vec::new(),
            views: Vec::new(),
            panels: ObjectTree::new(),
            are_panels_stale: false,
            reserved: Vec::new(),
        }
    }

    /// Returns whether it was about a screen.
    pub fn read(&mut self, command: &Command) -> bool {
        let is_known = self.known.apply(command);
        self.is_stale |= is_known;
        is_known
    }

    /// What the main screen shows if it has HDR
    pub fn light(&self) -> Option<Shown> {
        let main = self.known.main().filter(|s| s.is_hdr)?;
        Some(Shown {
            headroom: Some(main.headroom),
            has_only_p3: main.gamut.as_deref() == Some("display-p3"),
        })
    }

    /// About a `reserve` object of someone else
    pub fn read_panel(&mut self, command: Command) {
        let commands = [command];
        self.panels.apply(&commands, str::to_owned, |_, _| ());
        self.are_panels_stale = true;
    }

    /// How much of a screen others keep for themselves: left, top, right and bottom
    pub fn taken(&self, screen: &str, is_main: bool) -> [i32; 4] {
        let panels = self.panels.objects_of_type("reserve").into_iter();
        let panels: Vec<_> = panels
            .filter(|p| {
                let its = text(p, "screen");
                its == screen || (is_main && its.is_empty())
            })
            .collect();
        ["left", "top", "right", "bottom"].map(|side| {
            // The dock keeps out of the way of all others at the top by itself.
            let panels = panels.iter().filter(|p| side != "top" || !is(p, "dock"));
            let sizes = panels.filter_map(|p| text(p, side).parse::<f64>().ok());
            sizes.fold(0.0, f64::max).ceil() as i32
        })
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Monitor> {
        self.all.iter()
    }

    pub fn main(&self) -> &Monitor {
        &self.all[0]
    }

    pub fn has_several(&self) -> bool {
        self.all.len() > 1
    }

    /// In the same order
    fn places(&self) -> Vec<Area> {
        self.all.iter().map(|m| m.place).collect()
    }

    /// The one that shows the most of something
    pub fn around(&self, area: Area) -> &Monitor {
        &self.all[most_on(&self.places(), area)]
    }

    /// All that show something
    fn showing(&self, area: Area) -> Vec<usize> {
        match self.has_several() {
            true => all_on(&self.places(), area),
            false => vec![0],
        }
    }

    fn position(&self, output: &Output) -> Option<usize> {
        self.all.iter().position(|m| m.output == *output)
    }

    pub fn contains(&self, output: &Output) -> bool {
        self.position(output).is_some()
    }

    /// The left upper corner of all, which is 0 for clients
    pub fn corner(&self) -> Point<i32, Logical> {
        let x = self.all.iter().map(|m| m.place.loc.x);
        let y = self.all.iter().map(|m| m.place.loc.y);
        let least = |v: f64| v.floor() as i32;
        let corner = (x.fold(0.0, f64::min), y.fold(0.0, f64::min));
        (least(corner.0), least(corner.1)).into()
    }

    /// The view that fills it
    fn view(&self, index: usize) -> String {
        match index {
            0 => MAIN_VIEW.to_owned(),
            _ => format!("{MAIN_VIEW}-{}", key(&self.all[index].id)),
        }
    }
}

/// `compositor:dp-1` → `dp-1`
pub fn key(id: &str) -> &str {
    crate::state::local(id)
}

/// Pictures of an output
pub struct Pictures {
    /// The view to ask for
    pub view: String,
    pub size: Size<i32, Physical>,
    /// How many pixels there are for a logical one
    pub scale: f64,
}

impl State {
    /// `resize`: how large the main screen is, and the scale that clients draw at
    pub fn set_screen(&mut self, props: &[Prop]) {
        let size = number(props, "width").zip(number(props, "height"));
        self.outputs.size = size.map_or(self.outputs.size, Size::from);
        self.scale = number(props, "scale").unwrap_or(self.scale);
        self.sync_outputs();
        self.outputs_changed();
        self.scale_x11();
        let surfaces: Vec<_> = self.surfaces.values().cloned().collect();
        for surface in surfaces {
            self.send_scale(&surface);
        }
    }

    /// From the `display` object of the compositor
    pub fn set_display(&mut self, props: &[Prop]) {
        let size = number(props, "width").zip(number(props, "height"));
        self.outputs.pixels = size.zip(number(props, "scale")).map(|(size, scale)| {
            let size: Size<f64, Physical> = size.into();
            (size.to_i32_round(), scale)
        });
        self.outputs.density = number(props, "drawn-scale").filter(|d| *d > 0.0);
        self.send_capture_size();
    }

    /// After all that has come at once: some screens may be new, gone, or somewhere else.
    pub fn update_outputs(&mut self) {
        if std::mem::take(&mut self.outputs.is_stale) && self.sync_outputs() {
            self.outputs_changed();
        }
        if std::mem::take(&mut self.outputs.are_panels_stale) {
            self.arrange_layers(None);
        }
    }

    /// Have an output for each screen. Returns whether anything is different now.
    fn sync_outputs(&mut self) -> bool {
        if self.outputs.known.is_empty() && self.outputs.has_several() {
            // There is no compositor right now. The next one probably has the same.
            return false;
        }
        let wanted = wanted(&self.outputs.known, self.outputs.size);
        let have = self.outputs.all.iter();
        let is_same = have
            .map(|m| (&m.id, m.place))
            .eq(wanted.iter().map(|w| (&w.id, w.place)));
        if is_same {
            return false;
        }
        let places = self.outputs.places();
        let old_corner = self.outputs.corner();
        let mut old = std::mem::take(&mut self.outputs.all);
        // Names can't change. As long as nobody has seen it, it can still get its own.
        let is_unseen = self.listener.is_some() && wanted.len() > 1;
        let mut gone = Vec::new();
        if is_unseen {
            gone.extend(old.extract_if(.., |m| m.output.name() == ONLY));
        }
        let (was_only, is_only) = (old.len() == 1, wanted.len() == 1);
        let mut all = Vec::new();
        let mut is_different = false;
        for screen in wanted {
            let known = old.iter().position(|m| m.id == screen.id);
            // It is the same one, until now without a name, or another one in its place.
            let nameless = || old.iter().position(|m| m.id.is_empty());
            let known = known
                .or_else(nameless)
                .or((was_only && is_only).then_some(0));
            let monitor = match known {
                Some(index) => Monitor {
                    id: screen.id,
                    place: screen.place,
                    ..old.remove(index)
                },
                None => {
                    let object = self.outputs.known.get(&screen.id);
                    let model = object.map(|s| s.name.clone()).unwrap_or_default();
                    let name = key(&screen.id).to_owned();
                    is_different = true;
                    Monitor::new(&self.display, name, model, screen)
                }
            };
            all.push(monitor);
        }
        self.outputs.all = all;
        gone.extend(old);
        // It may only have got its name.
        is_different |= !gone.is_empty() || self.outputs.places() != places;
        for monitor in gone {
            self.remove_output(monitor);
        }
        self.show_views();
        if self.outputs.corner() != old_corner {
            self.shift_x11();
        }
        is_different
    }

    /// Everything that depends on where the outputs are
    fn outputs_changed(&mut self) {
        self.tell_outputs();
        self.send_capture_size();
        for root in self.roots.iter().filter(|r| r.is_mapped) {
            self.enter_outputs(root);
        }
        self.arrange_layers(None);
        if self.outputs.has_several() {
            // Xwayland has to hear of them first.
            self.later(State::tell_x11_main);
        }
    }

    fn remove_output(&mut self, monitor: Monitor) {
        for surface in self.surfaces.values() {
            monitor.output.leave(surface);
        }
        // They belong to that screen, and most programs make new ones if they want to.
        for root in &self.roots {
            if let Role::Layer(layer) = &root.role
                && root.output.as_ref() == Some(&monitor.output)
            {
                layer.send_close();
            }
        }
        self.display.disable_global::<State>(monitor.global.clone());
        self.outputs.gone.push(monitor.output);
        // If a client asks for it before it has heard of that, it would be an error otherwise.
        let global = monitor.global;
        let timer = Timer::from_duration(FORGETTING);
        let result = self.handle.insert_source(timer, move |_, _, state| {
            state.display.remove_global::<State>(global.clone());
            TimeoutAction::Drop
        });
        if let Err(e) = result {
            tracing::warn!("can't wait: {e}");
        }
    }

    /// Views that fill the other screens, to get pictures of these
    fn show_views(&mut self) {
        let others = self.outputs.all.iter().enumerate().skip(1);
        let new: Vec<_> = others
            .map(|(i, m)| (self.outputs.view(i), m.id.clone()))
            .collect();
        let old = std::mem::replace(&mut self.outputs.views, new.clone());
        self.out.batch(|em| {
            for (view, _) in old.iter().filter(|v| !new.contains(v)) {
                em.destroy("view", view)?;
            }
            for (view, screen) in new.iter().filter(|v| !old.contains(v)) {
                let class = "absolute left-0 top-0 w-full h-full pointer-events-none";
                let props = [
                    Prop::val("class", class),
                    Prop::val("order", "-1000"),
                    Prop::val("screen", screen.as_str()),
                ];
                em.upsert("view", view, &props)?;
            }
            Ok(())
        });
    }

    /// Say how large they are, and where.
    pub fn tell_outputs(&self) {
        // It is only sent again to X11 if this has changed before.
        if let Some(client) = &self.x11.client {
            client_state(client).set_client_scale(self.scale);
        }
        let corner = self.outputs.corner().to_f64();
        // In thousandths of a hertz.
        let refresh = (1e12 / self.refresh.as_nanos().max(1) as f64).round() as i32;
        for monitor in self.outputs.iter() {
            let pixels: Size<i32, Logical> = monitor.place.size.upscale(self.scale).to_i32_round();
            let mode = output::Mode {
                size: (pixels.w, pixels.h).into(),
                refresh,
            };
            let output = &monitor.output;
            for old in output.modes() {
                if old != mode {
                    output.delete_mode(old);
                }
            }
            output.change_current_state(
                Some(mode),
                Some(Transform::Normal),
                Some(Scale::Fractional(self.scale)),
                Some((monitor.place.loc - corner).to_i32_round()),
            );
            output.set_preferred(mode);
        }
    }

    // -- What is where -----------------------------------------------------------

    /// Where a window or popup is on the plane. It doesn't have to be among the others.
    pub fn place_of(&self, root: &Root) -> Area {
        let parent = root.parent.as_deref().filter(|_| root.is_popup());
        let origin = parent.map(|p| self.origin(p)).unwrap_or_default();
        Rectangle::new(origin + root.at, root.geometry.size.to_f64())
    }

    /// All that a window is on
    pub fn outputs_of(&self, root: &Root) -> Vec<Output> {
        let on = self.outputs.showing(self.place_of(root));
        on.into_iter()
            .map(|i| self.outputs.all[i].output.clone())
            .collect()
    }

    /// Tell the surfaces of a window which outputs they are on.
    pub fn enter_outputs(&self, root: &Root) {
        let on = self.outputs.showing(self.place_of(root));
        for placed in &root.surfaces {
            // It ignores those that it knows.
            for i in &on {
                self.outputs.all[*i].output.enter(&placed.surface);
            }
            for (i, monitor) in self.outputs.iter().enumerate() {
                if !on.contains(&i) {
                    monitor.output.leave(&placed.surface);
                }
            }
        }
    }

    pub fn leave_outputs(&self, surface: &WlSurface) {
        for monitor in self.outputs.iter() {
            monitor.output.leave(surface);
        }
    }

    /// A window is somewhere else, with its menus.
    pub fn window_moved(&self, id: &str) {
        if !self.outputs.has_several() {
            return;
        }
        for root in self.roots.iter().filter(|r| r.is_mapped) {
            if self.window_of(&root.id) == id {
                self.enter_outputs(root);
            }
        }
    }

    /// The one that someone uses, where new windows go: with the active window, or the pointer
    pub fn output_in_use(&self) -> &Monitor {
        let is_active = |r: &&Root| r.is_active && r.is_mapped && r.kind() == "app-window";
        let active = self.roots.iter().rfind(is_active);
        let area = match (active, self.people.first()) {
            (Some(root), _) => self.place_of(root),
            (None, Some(person)) => Rectangle::new(person.last, Size::default()),
            (None, None) => Rectangle::default(),
        };
        self.outputs.around(area)
    }

    /// A client wants to have its window there.
    pub fn go_to_output(&mut self, surface: &WlSurface, output: Option<&WlOutput>) {
        if let Some(screen) = self.screen_of(output) {
            self.ask(surface, "to-screen", &[Prop::val("to", screen)]);
        }
    }

    /// The `screen` that a client means, if there are several
    pub fn screen_of(&self, output: Option<&WlOutput>) -> Option<String> {
        let output = output.and_then(Output::from_resource)?;
        let index = self.outputs.position(&output)?;
        let id = &self.outputs.all[index].id;
        (self.outputs.has_several() && !id.is_empty()).then(|| id.clone())
    }

    /// How to get pictures of an output. If it is the only one, it has the pixels of the display, which
    /// can be fewer than what clients draw for it.
    pub fn pictures_of(&self, output: Option<&Output>) -> Option<Pictures> {
        let outputs = &self.outputs;
        if output.is_some_and(|o| !outputs.contains(o)) {
            return None;
        }
        if !outputs.has_several() {
            let mode = || outputs.main().output.current_mode().map(|m| m.size);
            let size = outputs.pixels.map(|(size, _)| size).or_else(mode);
            return Some(Pictures {
                view: MAIN_VIEW.to_owned(),
                size: size.unwrap_or_default(),
                scale: outputs.pixels.map_or(self.scale, |(_, scale)| scale),
            });
        }
        let index = outputs.position(output?)?;
        let density = outputs.density.unwrap_or(self.scale);
        Some(Pictures {
            view: outputs.view(index),
            size: pixels_of(outputs.all[index].place, density),
            scale: density,
        })
    }
}

impl OutputHandler for State {
    fn output_bound(&mut self, output: Output, resource: WlOutput) {
        self.taskbar_output_bound(&output, &resource);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;

    fn area(x: f64, y: f64, w: f64, h: f64) -> Area {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    fn known(text: &str) -> Screens {
        let mut screens = Screens::default();
        for command in parse(text).unwrap() {
            assert!(screens.apply(&command));
        }
        screens
    }

    #[test]
    fn a_single_one_is_as_large_as_what_fills_it() {
        let size = Size::from((1000.0, 700.0));
        let all = wanted(&Screens::default(), size);
        assert_eq!((all.len(), all[0].id.as_str()), (1, ""));
        assert_eq!(all[0].place, area(0.0, 0.0, 1000.0, 700.0));
        // What its object says doesn't matter.
        let one = known("+screen c:a x=0 y=0 width=5 height=5 scale=1 main");
        let all = wanted(&one, size);
        assert_eq!((all.len(), all[0].id.as_str()), (1, "c:a"));
        assert_eq!(all[0].place.size, size);
    }

    #[test]
    fn the_main_one_comes_first() {
        let two = known(
            "+screen c:a x=-800 y=0 width=800 height=600 scale=1
             +screen c:b x=0 y=0 width=1000 height=700 scale=1 main",
        );
        let all = wanted(&two, (1.0, 1.0).into());
        let ids: Vec<_> = all.iter().map(|w| w.id.as_str()).collect();
        assert_eq!(ids, ["c:b", "c:a"]);
        assert_eq!(all[1].place, area(-800.0, 0.0, 800.0, 600.0));
    }

    #[test]
    fn what_something_is_on() {
        let places = [
            area(0.0, 0.0, 1000.0, 600.0),
            area(1000.0, 0.0, 800.0, 600.0),
            area(-500.0, 0.0, 500.0, 600.0),
        ];
        // Between two
        let window = area(900.0, 100.0, 300.0, 200.0);
        assert_eq!(all_on(&places, window), [0, 1]);
        assert_eq!(most_on(&places, window), 1);
        // It fills one, and only touches the others.
        assert_eq!(all_on(&places, places[0]), [0]);
        // It isn't on any.
        let away = area(1900.0, 700.0, 10.0, 10.0);
        assert_eq!(all_on(&places, away), [1]);
        // Something without a size, such as a pointer
        let point = |x, y| area(x, y, 0.0, 0.0);
        assert_eq!(all_on(&places, point(-1.0, 5.0)), [2]);
        assert_eq!(most_on(&places, point(0.0, 5.0)), 0);
        // The main one, if they are all as good
        assert_eq!(most_on(&[places[0], places[0]], window), 0);
    }

    #[test]
    fn sizes_of_pictures() {
        let sides = |place, density| {
            let size = pixels_of(place, density);
            (size.w, size.h)
        };
        assert_eq!(sides(area(0.0, 0.0, 1512.0, 982.0), 2.0), (3024, 1964));
        // Both ends are rounded: 1500 to 2300.
        let next = area(1000.33, -10.2, 533.0, 300.0);
        assert_eq!(sides(next, 1.5), (800, 450));
        assert_eq!(key("compositor:dp-1"), "dp-1");
    }
}
