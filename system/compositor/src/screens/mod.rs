//! The screens, and which part of everything each of them shows. See `SCREENS.md`.
//!
//! All that is drawn is on one plane, whose coordinates are those of the main screen. With a single
//! screen, the main camera draws right into its window, as if there were nothing else. With several,
//! it draws the [`Plane`] around all of them into a picture, and each window shows its part of that.
//! So nothing else has to know how many there are, and windows can be between two.
//!
//! A phone has its own part of the plane, with a gap, as it isn't next to anything. Nothing goes from there to the other
//! screens or back: neither a pointer nor what is drawn. See `DEVICES.md`.
//!
//! What is on a screen can be turned inside of it, see [`turn`].

mod edge;
mod follow;
pub mod guests;
pub mod magnet;
mod monitors;
mod output;
mod plane;
mod pointer;
pub mod remote;
mod turn;

use std::collections::HashMap;

use bevy::camera::ImageRenderTarget;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::{Monitor, PrimaryWindow, WindowMode};
use byo::screens::{self, Place, settle_apart};
use byo::{FromProps, Prop};

pub use edge::EdgeProps;
pub use guests::draw_own;
#[cfg(feature = "windows")]
pub use monitors::has_focus;
pub use monitors::{
    FollowsMonitors, StartScreens, first_will_fill, first_window, wanted_windows, window_of_mouse,
};
#[cfg(all(target_os = "linux", feature = "kms"))]
pub use monitors::{ForMonitor, full_window};
pub use output::{CopyProps, answer_ack, copy_now, is_due};
pub use plane::{MainCamera, OnAllScreens, Shows, ShowsPart, fit_plane, frame_layers};
pub use pointer::to_plane;
pub use remote::{Glides, RemoteHand, RemoteInput, RemoteStep, send as send_remote};
#[cfg(feature = "gpu")]
pub use turn::Going;
#[cfg(all(test, feature = "gpu"))]
pub use turn::Old;
#[cfg(all(target_os = "linux", feature = "kms"))]
pub use turn::way_to_content;
pub use turn::{OrientationProps, Turned, Turns, to_content, turned_size};

use crate::access::look::Looks;
use crate::gpu::{self, RenderDevice};
use crate::hdr::{Light, Lights};
use crate::io::StdoutEmitter;
use crate::render::layer::MAX_TEXTURE_SIZE;
use crate::scale::{DisplaySettingsProps, MOST_PIXELS, Scale, whole};
use crate::software::{
    Software,
    live::{Started, colors_name},
};
use crate::style::theme::{AppearanceProps, Made};
use crate::tree::ByoNode;

/// What a `screen-settings` object says about the screen of that name
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct ScreenSettingsProps {
    /// The ID of its `screen`, without that of the compositor
    pub name: Option<String>,
    /// Where it is next to the others that have a place
    pub x: Option<f32>,
    pub y: Option<f32>,
    /// Instead of the one for all
    pub scale: Option<f32>,
    pub main: bool,
    /// What it is used as, such as `phone`
    pub device: Option<String>,
    /// Where a camera is if nothing is turned: `x y width height`
    pub cutout: Option<String>,
    /// How what it shows is turned: `portrait`, `landscape` and so on. Without it, that depends on how it is held.
    pub orientation: Option<String>,
    /// Instead of that for all, see [`crate::hdr`]
    pub hdr: Option<String>,
    /// How many pixels it shows, and how often, such as `1024x768@60`. Only on KMS, as are the colors: see `KMS.md`.
    pub mode: Option<String>,
    /// How many bits each of them has
    pub depth: Option<String>,
}

/// What a screen of our own shows, and what else it could
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct Abilities {
    pub mode: String,
    /// The best one first
    pub modes: Vec<String>,
    pub depth: u32,
    pub depths: Vec<u32>,
}

impl Abilities {
    fn to_props(&self) -> Vec<Prop> {
        let depths: Vec<_> = self.depths.iter().map(u32::to_string).collect();
        vec![
            Prop::val("mode", self.mode.as_str()),
            Prop::val("modes", self.modes.join(" ")),
            Prop::val("depth", self.depth.to_string()),
            Prop::val("depths", depths.join(" ")),
        ]
    }
}

/// A `virtual-screen`, which is only a picture for whoever has made it
#[derive(Component, Debug, Default, Clone, PartialEq, FromProps)]
pub struct VirtualScreenProps {
    pub name: Option<String>,
    /// In logical pixels
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub scale: Option<f32>,
    /// Also draw the pointer in the pictures
    pub pointer: bool,
}

/// A `screen-inset`: what a keyboard that is always there takes of a screen. For all others, the screen ends above it.
#[derive(Component, Debug, Default, Clone, PartialEq, FromProps)]
pub struct InsetProps {
    /// In logical pixels
    pub bottom: Option<f32>,
    /// The main one without it
    pub screen: Option<String>,
}

/// As much of a screen stays for all others, whatever an inset says.
const LEAST_LEFT: f64 = 0.25;

/// What shows a screen
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    /// This part of a window, in its physical pixels. There are several in one if it covers more
    /// than one monitor.
    Window(Entity, URect),
    /// A `virtual-screen`
    Virtual(Entity),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// The ID of its object
    pub id: String,
    pub name: String,
    pub source: Source,
    /// Those that it really has, the way it is turned
    pub pixels: UVec2,
    /// How many there are for a logical one, as the screen wants it
    pub base: f32,
    /// The same, with the size that people have chosen
    pub shown: f32,
    /// What it shows of the plane, in logical pixels
    pub place: Place,
    /// Such as `phone`, or nothing if it is a desktop
    pub device: Option<&'static str>,
    pub cutout: Option<String>,
    /// How it is turned, if it isn't as it was built
    pub orientation: Option<&'static str>,
    /// By how many quarters to the right that is done in the window
    pub turn: u8,
    /// Whether it can show more than white, and does
    pub light: Light,
    /// How many pixels of the window are one of `pixels`, in each direction
    pub zoom: f32,
    /// What is kept at its bottom by a `screen-inset`, and the client that has it
    pub inset: Option<(f64, String)>,
}

/// A window has got a number, which never changes.
#[derive(Component, Clone, Copy, Debug)]
pub struct WindowNumber(pub u32);

/// What is drawn around all screens if there are several
#[derive(Clone, Debug, PartialEq)]
pub struct Plane {
    pub image: Handle<Image>,
    /// Where it begins, in pixels that are drawn. They count from the main screen.
    pub min: IVec2,
    pub size: UVec2,
    /// How many pixels are drawn for a logical one
    pub density: f32,
    /// It has light in floating-point numbers, as some screen shows more than white.
    pub is_hdr: bool,
}

/// An ID as its own client writes it
fn without_client(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, id)| id)
}

impl Plane {
    /// Where pointers are on it, for Bevy
    pub fn target(&self) -> ImageRenderTarget {
        ImageRenderTarget {
            handle: self.image.clone(),
            scale_factor: self.density,
        }
    }

    pub fn rect(&self) -> Rect {
        let min = self.min.as_vec2();
        Rect::from_corners(min, min + self.size.as_vec2())
    }
}

/// What someone wants to have done with screens
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    Add,
    Remove(String),
}

/// Further away than anything on the plane
const BEYOND: f32 = 1e6;

#[derive(Resource, Default)]
pub struct Screens {
    /// The main one first
    all: Vec<Screen>,
    plane: Option<Plane>,
    /// The camera that draws everything
    camera: Option<Entity>,
    /// Where the mouse is on the plane, in logical pixels, if there is one
    pub mouse: Option<Vec2>,
    /// What to add to the places of fingers to get those on the plane
    fingers: HashMap<u64, Vec2>,
    pub wishes: Vec<Wish>,
}

impl Screens {
    pub fn iter(&self) -> std::slice::Iter<'_, Screen> {
        self.all.iter()
    }

    pub fn main(&self) -> Option<&Screen> {
        self.all.first()
    }

    /// `None` with a single screen
    pub fn plane(&self) -> Option<&Plane> {
        self.plane.as_ref()
    }

    /// The one with that ID, which can have the name of the compositor in front
    pub fn get(&self, id: &str) -> Option<&Screen> {
        self.all.iter().find(|s| s.id == without_client(id))
    }

    /// Where something at the top level is: on the screen that it says, or else on the main one
    pub fn of(&self, node: Option<&ByoNode>) -> Option<&Screen> {
        let wanted = node.and_then(|n| n.screen.as_deref());
        wanted.and_then(|id| self.get(id)).or_else(|| self.main())
    }

    /// The one that shows a point of the plane, or the closest one
    pub fn at(&self, point: Vec2) -> Option<&Screen> {
        self.at_among(point, |_| true)
    }

    /// The same, but only some count.
    fn at_among(&self, point: Vec2, counts: impl Fn(&Screen) -> bool) -> Option<&Screen> {
        let (x, y) = (f64::from(point.x), f64::from(point.y));
        let far = |s: &&Screen| s.place.distance(x, y);
        let all = || self.all.iter().filter(|s| counts(s));
        let inside = all().find(|s| s.place.contains(x, y));
        inside.or_else(|| all().min_by(|a, b| far(a).total_cmp(&far(b))))
    }

    /// Whether some are on a part of the plane of their own
    pub fn is_apart(&self) -> bool {
        self.all.len() > 1 && self.all.iter().any(Screen::is_phone)
    }

    /// Which part of the plane belongs to a screen and those next to it, from the left to the right, in logical pixels.
    /// Nothing that is there goes beyond it. `None` if all screens are next to each other.
    pub fn region(&self, screen: &Screen) -> Option<(f32, f32)> {
        if !self.is_apart() {
            return None;
        }
        let is_next = |s: &&Screen| s.is_next_to(screen);
        let (own, others): (Vec<_>, Vec<_>) = self.all.iter().partition(is_next);
        let left = |s: &&Screen| s.place.x;
        let right = |s: &&Screen| s.place.right();
        let from = own.iter().map(left).fold(f64::INFINITY, f64::min);
        let to = own.iter().map(right).fold(f64::NEG_INFINITY, f64::max);
        let before = others.iter().map(right).filter(|r| *r <= from);
        let after = others.iter().map(left).filter(|l| *l >= to);
        // The middle of the gap. Nobody is beyond the last ones.
        let start = before.reduce(f64::max).map(|r| (r + from) / 2.0);
        let end = after.reduce(f64::min).map(|l| (l + to) / 2.0);
        Some((
            start.map_or(-BEYOND, |x| x as f32),
            end.map_or(BEYOND, |x| x as f32),
        ))
    }

    /// The closest place that is on a screen, if only some count
    fn onto(&self, at: Vec2, counts: impl Fn(&Screen) -> bool) -> Vec2 {
        let Some(screen) = self.at_among(at, counts) else {
            return at;
        };
        let min = Vec2::new(screen.place.x as f32, screen.place.y as f32);
        // The edge itself belongs to the next one.
        let max = min + Vec2::new(screen.width(), screen.height()) - 1.0;
        at.clamp(min, max.max(min))
    }

    /// Whether a window on a computer stands for a phone, so that the mouse is the finger there. A real one has the whole
    /// display, and a mouse that is connected to it is a mouse.
    pub fn is_simulated_phone(&self, entity: Entity, window: &Window) -> bool {
        let is_in = |s: &&Screen| matches!(s.source, Source::Window(e, _) if e == entity);
        window.mode == WindowMode::Windowed
            && self.all.iter().find(is_in).is_some_and(Screen::is_phone)
    }

    /// The same for a point of the plane. A `virtual-screen` only stands for a phone, too, as whoever looks at it has a computer.
    pub fn is_simulated_at(&self, point: Vec2, windows: &Query<&Window>) -> bool {
        let Some(screen) = self.at(point).filter(|s| s.is_phone()) else {
            return false;
        };
        match screen.source {
            Source::Window(window, _) => windows
                .get(window)
                .is_ok_and(|w| self.is_simulated_phone(window, w)),
            Source::Virtual(_) => true,
        }
    }

    /// Whether a mouse has to stay away from phones: there is something else for it.
    fn is_mouse_apart(&self) -> bool {
        self.is_apart() && !self.all.iter().all(Screen::is_phone)
    }

    /// Where a mouse can be that is closest to a place
    #[cfg_attr(not(all(target_os = "linux", feature = "kms")), allow(dead_code))]
    pub fn mouse_onto(&self, at: Vec2) -> Vec2 {
        let is_apart = self.is_mouse_apart();
        self.onto(at, |s| !(is_apart && s.is_phone()))
    }

    /// Something on the plane in physical pixels of the window that shows it, and how that is turned there
    #[cfg_attr(not(all(target_os = "linux", feature = "kms")), allow(dead_code))]
    pub fn to_window(&self, at: Vec2) -> Option<(Entity, Vec2, u8)> {
        let is_shown = |s: &Screen| matches!(s.source, Source::Window(..));
        let screen = self.at_among(at, is_shown)?;
        let Source::Window(window, part) = screen.source else {
            return None;
        };
        let min = Vec2::new(screen.place.x as f32, screen.place.y as f32);
        let back = (4 - screen.turn % 4) % 4;
        let content = turned_size(part.size().as_vec2(), screen.turn);
        let at = to_content((at - min) * screen.in_window(), content, back);
        Some((window, part.min.as_vec2() + at, screen.turn))
    }

    /// Only one, which is all of a window
    #[cfg(test)]
    pub fn of_window(window: Entity, pixels: UVec2, shown: f32) -> Self {
        let part = URect::from_corners(UVec2::ZERO, pixels);
        let only = Screen {
            id: "a".into(),
            name: "a".into(),
            source: Source::Window(window, part),
            pixels,
            base: shown,
            shown,
            place: place(None, pixels, shown),
            device: None,
            cutout: None,
            orientation: None,
            turn: 0,
            light: Light::default(),
            zoom: 1.0,
            inset: None,
        };
        Self {
            all: vec![only],
            ..default()
        }
    }

    /// The camera that draws what is on them
    pub fn camera(&self) -> Option<Entity> {
        self.camera
    }

    /// Where a finger in a window is on the plane. Nothing of that has changed yet, so this is where one sees it.
    pub fn touched(&self, window: Entity, at: Vec2) -> Option<Vec2> {
        self.from_window(window, at, |_| true)
    }

    /// How many pixels a logical one has at a point
    pub fn scale_at(&self, point: Vec2) -> f32 {
        self.at(point).map_or(1.0, |s| s.shown)
    }

    /// How many pixels of a window are one that is drawn
    pub fn zoom_of(&self, window: Entity) -> f32 {
        let is_it = |s: &&Screen| matches!(s.source, Source::Window(w, _) if w == window);
        self.all.iter().find(is_it).map_or(1.0, |s| s.zoom)
    }

    pub fn finger(&self, id: u64) -> Vec2 {
        self.fingers.get(&id).copied().unwrap_or_default()
    }

    /// All that a camera draws of what isn't in a layer, in its pixels, if it is about several
    /// screens
    pub fn drawn_by(&self, camera: Entity) -> Option<Rect> {
        let plane = self.plane.as_ref()?;
        (self.camera == Some(camera)).then(|| plane.rect())
    }

    /// Where the mouse is in pixels that are drawn, with several screens
    pub fn mouse_drawn(&self) -> Option<Vec2> {
        Some(self.mouse? * self.plane.as_ref()?.density)
    }

    /// Something in a window, from its physical pixels to the plane. Only some of the screens there count.
    fn from_window(
        &self,
        window: Entity,
        at: Vec2,
        counts: impl Fn(&Screen) -> bool,
    ) -> Option<Vec2> {
        let far = |part: &URect| {
            let part = part.as_rect();
            (at - at.clamp(part.min, part.max)).length_squared()
        };
        let parts = self.all.iter().filter_map(|s| match &s.source {
            Source::Window(entity, part) if *entity == window && counts(s) => Some((s, part)),
            _ => None,
        });
        // While someone holds on to something, the pointer can be anywhere outside.
        let (screen, part) = parts.min_by(|a, b| far(a.1).total_cmp(&far(b.1)))?;
        let min = Vec2::new(screen.place.x as f32, screen.place.y as f32);
        let at = turn::to_content(at - part.min.as_vec2(), part.size().as_vec2(), screen.turn);
        let mut new = min + at / screen.in_window();
        if let Some((left, right)) = self.region(screen) {
            // Not halfway between two, where it would be on both
            new.x = new.x.clamp(left + 1.0, right - 1.0);
        }
        Some(new)
    }
}

impl Screen {
    /// How many pixels of its window there are for a logical one
    pub fn in_window(&self) -> f32 {
        self.shown * self.zoom
    }

    /// What it shows in pixels that are drawn
    pub fn drawn(&self, density: f32) -> Rect {
        let [x, y, right, bottom] = [
            self.place.x,
            self.place.y,
            self.place.right(),
            self.place.bottom(),
        ]
        .map(|v| (v * f64::from(density)).round() as f32);
        Rect::new(x, y, right, bottom)
    }

    pub fn width(&self) -> f32 {
        self.place.width as f32
    }

    pub fn height(&self) -> f32 {
        self.place.height as f32
    }

    /// Where everything is that isn't from whoever has an inset
    pub fn rest(&self) -> Place {
        let kept = self.inset.as_ref().map_or(0.0, |(bottom, _)| *bottom);
        Place {
            height: self.place.height - kept,
            ..self.place
        }
    }

    /// Whether something at the top level is on all of it, as it is from whoever has the inset
    fn is_whole_for(&self, node: Option<&ByoNode>) -> bool {
        let client = |id: &str| {
            id.split_once(':')
                .map_or(String::new(), |(c, _)| c.to_owned())
        };
        let id = node.and_then(|n| n.id.as_deref());
        let owner = self.inset.as_ref().map(|(_, owner)| owner);
        owner.is_none_or(|owner| id.is_some_and(|id| client(id) == *owner))
    }

    pub fn is_phone(&self) -> bool {
        self.device.is_some_and(screens::is_phone)
    }

    /// Whether it is this one, or both are arranged with each other. A phone isn't with any.
    fn is_next_to(&self, other: &Self) -> bool {
        self.id == other.id || !(self.is_phone() || other.is_phone())
    }
}

pub fn build(app: &mut App) {
    use bevy::camera::CameraUpdateSystems;
    use bevy::picking::PickingSystems;
    use bevy::ui::UiSystems;

    crate::hdr::build(app);
    app.init_resource::<Screens>()
        .init_resource::<RemoteInput>()
        .init_resource::<RemoteHand>()
        .init_resource::<Glides>()
        .init_resource::<remote::RemoteMotion>()
        .init_resource::<Turns>()
        .init_resource::<plane::Shifts>()
        .add_systems(
            First,
            (
                remote::notice,
                remote::glide,
                remote::send,
                pointer::to_plane,
                guests::draw_own,
                crate::directed::draw,
            )
                .chain()
                .after(PickingSystems::Input),
        )
        .add_systems(
            PreUpdate,
            pointer::pick_beyond.in_set(PickingSystems::Backend),
        )
        .add_systems(PreUpdate, edge::watch.after(bevy::input::InputSystems))
        .add_systems(Update, (monitors::open_and_close, monitors::fill))
        .add_systems(
            PostUpdate,
            (tell_screens, turn::step, plane::fit_plane)
                .chain()
                .after(arrange)
                .after(CameraUpdateSystems)
                .before(UiSystems::Prepare),
        )
        .add_systems(
            PostUpdate,
            plane::fit_roots
                .after(UiSystems::Prepare)
                .before(UiSystems::Propagate),
        )
        .add_systems(
            PostUpdate,
            (follow::unfollow, plane::unshift)
                .chain()
                .after(UiSystems::Content)
                .before(UiSystems::Layout),
        )
        .init_resource::<follow::Followed>()
        .add_systems(
            PostUpdate,
            follow::follow
                // It knows then where the letters are, and what one sees of them.
                .after(bevy::ui::widget::text_system)
                .after(bevy::ui::update::update_clipping_system)
                .before(plane::clip_apart)
                .in_set(UiSystems::PostLayout),
        )
        .add_systems(
            PostUpdate,
            plane::shift
                .after(UiSystems::Layout)
                .before(UiSystems::PostLayout),
        )
        .add_systems(
            PostUpdate,
            plane::clip_apart
                .after(bevy::ui::update::update_clipping_system)
                .in_set(UiSystems::PostLayout),
        )
        .add_systems(
            PostUpdate,
            plane::place_layers
                .after(plane::fit_plane)
                .before(bevy::transform::TransformSystems::Propagate),
        );
    output::build(app);
}

/// The ID that something gets for its name
pub fn id_of(name: &str) -> String {
    let mut id = String::new();
    for c in name.chars() {
        match c {
            c if c.is_ascii_alphanumeric() => id.push(c.to_ascii_lowercase()),
            _ if id.is_empty() || id.ends_with('-') => {}
            _ => id.push('-'),
        }
    }
    let id = id.trim_end_matches('-');
    match id.starts_with(|c: char| c.is_ascii_alphabetic()) {
        true => id.to_owned(),
        false => format!("screen-{id}").trim_end_matches('-').to_owned(),
    }
}

/// What people call a monitor, from the name that the system has for its plug
fn name_of(plug: &str, number: usize) -> String {
    let is_built_in = ["eDP", "LVDS", "DSI"].iter().any(|p| plug.starts_with(p));
    match plug {
        _ if is_built_in => "Built-in Display".to_owned(),
        // macOS doesn't tell winit.
        _ if plug.is_empty() || plug.starts_with("Monitor #") => format!("Display {number}"),
        _ => format!("Display ({plug})"),
    }
}

/// What of a window shows which monitor, if it covers several. `None` if it doesn't.
fn parts(window: UVec2, monitors: &[(String, IRect)]) -> Option<Vec<(String, URect)>> {
    let all = monitors.iter().map(|m| m.1).reduce(|a, b| a.union(b))?;
    let is_more = |m: &(String, IRect)| m.1 != all;
    let covers = (window.as_ivec2() - all.size()).abs().max_element() <= 2;
    if monitors.len() < 2 || !covers || !monitors.iter().all(is_more) {
        return None;
    }
    let part = |m: &(String, IRect)| {
        let min = (m.1.min - all.min).as_uvec2();
        let max = (m.1.max - all.min).as_uvec2().min(window);
        (m.0.clone(), URect::from_corners(min, max))
    };
    Some(monitors.iter().map(part).collect())
}

/// One that has got no place yet
struct Found {
    screen: Screen,
    has_place: bool,
}

/// Whether everything is drawn without a GPU
#[derive(SystemParam)]
pub struct Ours<'w>(
    Option<Res<'w, Software>>,
    #[cfg(feature = "gpu")] Option<Res<'w, crate::software::gpu::Pages>>,
);

impl Ours<'_> {
    /// There is a GPU, which still has to show it.
    fn is_uploaded(&self) -> bool {
        #[cfg(feature = "gpu")]
        return self.0.is_some() && self.1.is_some();
        #[cfg(not(feature = "gpu"))]
        false
    }
}

/// PostUpdate system: find out which screens there are, where they are, and how large everything on
/// them is, before anything is laid out.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn arrange(
    settings: Query<(&DisplaySettingsProps, &Made)>,
    wishes: Query<(&ScreenSettingsProps, &Made)>,
    appearances: Query<(&AppearanceProps, &Made)>,
    mut windows: Query<(
        Entity,
        &mut Window,
        Option<&WindowNumber>,
        Option<&monitors::ForMonitor>,
        Has<PrimaryWindow>,
        Option<&crate::native::WindowOf>,
    )>,
    monitors: Query<&Monitor>,
    follows: Option<Res<FollowsMonitors>>,
    virtuals: Query<(Entity, &ByoNode, &VirtualScreenProps, &Made)>,
    copies: Query<&output::CopyProps>,
    orientations: Query<(&OrientationProps, &Made)>,
    insets: Query<(&ByoNode, &InsetProps)>,
    locked: Option<Res<crate::locked::Locked>>,
    mut turns: ResMut<Turns>,
    (device, lights, ours, looks): (
        Option<Res<RenderDevice>>,
        Res<Lights>,
        Ours,
        Option<Res<Looks>>,
    ),
    mut scale: ResMut<Scale>,
    mut screens: ResMut<Screens>,
    mut commands: Commands,
) {
    let last = settings.iter().max_by_key(|(_, made)| made.0);
    let settings = last.map(|(props, _)| props.clone()).unwrap_or_default();
    let mut wishes: Vec<_> = wishes.iter().collect();
    wishes.sort_by_key(|(_, made)| made.0);
    let wish = |id: &str| {
        let mut of = wishes.iter().rev().map(|(props, _)| *props);
        of.find(|props| props.name.as_deref() == Some(id))
    };

    let highest = windows.iter().filter_map(|w| Some(w.2?.0)).max();
    let has_primary = windows.iter().any(|w| w.4);
    let numbered = windows.iter().filter_map(|w| Some((w.2?.0, w.0)));
    let mut order: Vec<(u32, Entity)> = numbered.collect();
    // Bevy says in no particular order which there are.
    let new = windows.iter().filter(|w| w.2.is_none());
    let mut new: Vec<_> = new.map(|w| (!w.4, w.0)).collect();
    new.sort_unstable();
    for ((_, entity), number) in new.into_iter().zip(highest.unwrap_or(0) + 1..) {
        commands.entity(entity).insert(WindowNumber(number));
        order.push((number, entity));
    }
    order.sort_unstable();
    if let Some((_, first)) = order.first().filter(|_| !has_primary) {
        // The one that everyone asks for is gone.
        commands.entity(*first).insert(PrimaryWindow);
    }

    let mut known: Vec<(String, IRect)> = Vec::new();
    if follows.is_some() {
        for monitor in &monitors {
            let min = monitor.physical_position;
            let rect = IRect::from_corners(min, min + monitor.physical_size().as_ivec2());
            known.push((monitor.name.clone().unwrap_or_default(), rect));
        }
        known.sort_by_key(|(_, rect)| (rect.min.x, rect.min.y));
    }

    let mut found: Vec<Found> = Vec::new();
    for (number, entity) in &order {
        let Ok((_, mut window, _, monitor, _, of)) = windows.get_mut(*entity) else {
            continue;
        };
        let pixels = window.physical_size();
        if pixels.min_element() == 0 {
            // It is only hidden.
            let old = screens
                .iter()
                .filter(|s| matches!(s.source, Source::Window(window, _) if window == *entity));
            found.extend(old.map(|s| Found {
                screen: Screen {
                    inset: None,
                    ..s.clone()
                },
                has_place: true,
            }));
            continue;
        }
        let all = URect::from_corners(UVec2::ZERO, pixels);
        let parts = parts(pixels, &known).unwrap_or_else(|| {
            let monitor = monitor.map(|m| m.name.clone());
            let only = || {
                known
                    .first()
                    .filter(|_| known.len() == 1)
                    .map(|k| k.0.clone())
            };
            vec![(monitor.or_else(only).unwrap_or_default(), all)]
        });
        let zoom = settings.zoom();
        let own = window.resolution.base_scale_factor();
        let own_name = of.map(|of| of.screen.clone());
        let mut shown_first = None;
        for (i, (plug, part)) in parts.into_iter().enumerate() {
            let (id, name) = match follows {
                _ if let Some(own) = &own_name => (own.clone(), window.title.clone()),
                Some(_) if !plug.is_empty() => (id_of(&plug), name_of(&plug, *number as usize + i)),
                _ => (format!("screen-{number}"), format!("Display {number}")),
            };
            let is_taken = |id: &str| found.iter().any(|f| f.screen.id == id);
            let id = (1..)
                .map(|n| match n {
                    1 => id.clone(),
                    n => format!("{id}-{n}"),
                })
                .find(|id| !is_taken(id))
                .expect("there are enough numbers");
            let wish = wish(&id);
            let size = DisplaySettingsProps {
                scale: wish.and_then(|w| w.scale).or(settings.scale),
                rendering: settings.rendering.clone(),
                ..default()
            };
            let pixels = (part.size().as_vec2() / zoom).ceil().as_uvec2();
            let base = crate::scale::base(own, zoom, pixels);
            let shown = Scale::new(base, pixels, &size).shown;
            shown_first.get_or_insert(shown);
            let hdr = wish.and_then(|w| w.hdr.as_deref());
            let hdr = hdr.or(settings.hdr.as_deref());
            let screen = Screen {
                id,
                name,
                source: Source::Window(*entity, part),
                pixels,
                base,
                shown,
                place: place(wish, pixels, shown),
                device: None,
                cutout: None,
                orientation: None,
                turn: 0,
                light: match ours.0 {
                    Some(_) => Light::default(),
                    None => lights.of(*entity, hdr),
                },
                zoom,
                inset: None,
            };
            found.push(Found {
                screen,
                has_place: wish.is_some_and(|w| w.x.is_some()),
            });
        }
        // Bevy divides the places of pointers and fingers by it.
        let shown = shown_first.unwrap_or((own / zoom).max(1.0)) * zoom;
        let instead = (shown != window.resolution.base_scale_factor()).then_some(shown);
        if window.resolution.scale_factor_override() != instead {
            window.resolution.set_scale_factor_override(instead);
        }
    }

    let mut virtuals: Vec<_> = virtuals.iter().collect();
    virtuals.sort_by_key(|v| v.3.0);
    let has_virtuals = !virtuals.is_empty();
    for (entity, node, props, _) in virtuals {
        let id = format!("virtual-{}", id_of(node.id.as_deref().unwrap_or("screen")));
        let size = |value: Option<f32>, other: f32| {
            let value = value.filter(|v| v.is_finite()).unwrap_or(other);
            value.clamp(64.0, MAX_TEXTURE_SIZE as f32)
        };
        let shown = props.scale.filter(|s| s.is_finite()).unwrap_or(1.0);
        let shown = shown.clamp(0.5, 4.0);
        let pixels = Vec2::new(size(props.width, 1280.0), size(props.height, 800.0)) * shown;
        let pixels = pixels.round().as_uvec2();
        let wish = wish(&id);
        found.push(Found {
            screen: Screen {
                name: props
                    .name
                    .clone()
                    .unwrap_or_else(|| "Virtual Screen".into()),
                source: Source::Virtual(entity),
                pixels,
                base: shown,
                shown,
                place: place(wish, pixels, shown),
                device: None,
                cutout: None,
                orientation: None,
                turn: 0,
                light: Light::default(),
                zoom: 1.0,
                inset: None,
                id,
            },
            has_place: wish.is_some_and(|w| w.x.is_some()),
        });
    }

    let is_real = |f: &Found| matches!(f.screen.source, Source::Window(..));
    let primary = windows.iter().find(|w| w.4).map(|w| w.0);
    let is_primary =
        |f: &Found| matches!(f.screen.source, Source::Window(window, _) if Some(window) == primary);
    let is_wanted = |f: &Found| is_real(f) && wish(&f.screen.id).is_some_and(|w| w.main);
    let main = found.iter().position(is_wanted);
    let main = main.or_else(|| found.iter().position(is_primary));
    let main = main.or_else(|| found.iter().position(is_real)).unwrap_or(0);
    if main < found.len() {
        found[..=main].rotate_right(1);
    }
    // Whoever has the settings decides this. Until it has said something about a screen, there is what everyone hears
    // about the main one.
    let is_said = wishes.iter().any(|(props, _)| props.device.is_some());
    let appearance = appearances.iter().max_by_key(|(_, made)| made.0);
    let of_main = appearance.and_then(|(props, _)| props.device.as_deref());
    for (i, Found { screen, .. }) in found.iter_mut().enumerate() {
        let wish = wish(&screen.id);
        let own = wish.and_then(|w| w.device.as_deref());
        let device = own.or(of_main.filter(|_| i == 0 && !is_said));
        screen.device = device.and_then(screens::device);
        screen.cutout = wish.and_then(|w| w.cutout.clone());
    }

    turns.keep(|id| found.iter().any(|f| f.screen.id == id));
    let mut held: Vec<_> = orientations.iter().collect();
    held.sort_by_key(|(_, made)| made.0);
    let sensor = held.iter().rev().find(|(props, _)| props.to.is_none());
    let mut has_new_picture = false;
    for (i, Found { screen, .. }) in found.iter_mut().enumerate() {
        let Source::Window(window, part) = screen.source else {
            continue;
        };
        let is_here = |props: &OrientationProps| match props.screen.as_deref() {
            Some(id) => id.rsplit(':').next() == Some(screen.id.as_str()),
            None => i == 0,
        };
        let mut asked = held.iter().rev().map(|(props, _)| *props);
        let asked = asked.find(|props| props.to.is_some() && is_here(props));
        let wants = turn::Wants {
            is_phone: screen.is_phone(),
            chosen: wish(&screen.id).and_then(|w| w.orientation.as_deref()),
            asked: asked.and_then(|props| props.to.as_deref()),
            sensor: sensor.map(|(props, _)| props.side()),
        };
        let plane = screens.plane().zip(screens.get(&screen.id));
        let old = plane.map(|(plane, old)| {
            let rect = old.drawn(plane.density);
            let min = rect.min - plane.min.as_vec2();
            turn::Old {
                image: plane.image.clone(),
                rect: Rect::from_corners(min, min + rect.size()),
                turn: old.turn,
            }
        });
        let next = turns.next(&screen.id, part.size(), &wants, old);
        has_new_picture |= next.is_new;
        if next.turns_window
            && follows.is_none()
            && let Ok((_, mut window, ..)) = windows.get_mut(window)
        {
            let size = window.physical_size();
            window.resolution.set_physical_resolution(size.y, size.x);
        }
        (screen.turn, screen.orientation) = (next.turn, next.orientation);
        let pixels = turned_size((part.size().as_vec2() / screen.zoom).ceil(), next.turn);
        screen.pixels = pixels.as_uvec2();
        let size = pixels.as_dvec2() / f64::from(screen.shown);
        (screen.place.width, screen.place.height) = (size.x, size.y);
        let in_window = screen.in_window();
        if next.held != 0
            && let Some(cutout) = &mut screen.cutout
            && let Some(place) = Place::parse(cutout, ' ')
        {
            // A window that is turned has its new shape already.
            let size = turned_size(part.size().as_vec2(), next.held + next.turn);
            *cutout = turn::turned_place(place, size / in_window, next.held).to_prop();
        }
    }
    let mut new = put(found);

    let limit = device.map_or(MAX_TEXTURE_SIZE, |d| gpu::max_texture_size(&d));
    let is_hdr = new.iter().any(|s| s.light.is_on);
    // One of a view has a picture anyway.
    let is_of_screen = |copy: &output::CopyProps| {
        let of = copy.of.as_deref().unwrap_or_default();
        new.iter().any(|s| s.id == without_client(of))
    };
    let has_copies = copies.iter().any(is_of_screen);
    let is_plane = new.len() > 1 || has_virtuals || has_copies || turns.needs_picture() || is_hdr
        // The GPU only shows a picture then, and the main camera has to leave the window to it.
        || ours.is_uploaded()
        // Only what goes from a plane to a window is made smaller without a GPU.
        || (ours.0.is_some()
            && settings.rendering.as_deref() == Some("composited")
            && new.iter().any(|s| crate::scale::is_between(s.shown)))
        // Drawn with fewer pixels than there are, each of which then becomes several
        || new.iter().any(|s| s.zoom > 1.0)
        // Something is shown larger, or in other colors
        || looks.is_some_and(|looks| looks.needs_picture());
    let old = screens.plane.take().filter(|_| !has_new_picture);
    if is_plane && !new.is_empty() {
        let is_composited = settings.rendering.as_deref() == Some("composited");
        let (density, is_limited) = density(&new, is_composited, limit);
        for screen in &mut new {
            // Its first pixel is one of those that are drawn.
            let density = f64::from(density);
            screen.place.x = (screen.place.x * density).round() / density;
            screen.place.y = (screen.place.y * density).round() / density;
        }
        let rects = new.iter().map(|s| s.drawn(density));
        let all = rects.reduce(|a, b| a.union(b)).unwrap_or_default();
        screens.plane = Some(Plane {
            image: old.map_or_else(Handle::default, |old| old.image),
            min: all.min.as_ivec2(),
            size: all.size().as_uvec2().max(UVec2::ONE),
            density,
            is_hdr,
        });
        scale.set_if_neq(Scale::of_plane(density, is_limited));
    } else if let Some(only) = new.first() {
        let own = DisplaySettingsProps {
            scale: wish(&only.id).and_then(|w| w.scale).or(settings.scale),
            rendering: settings.rendering,
            ..default()
        };
        let new = Scale::new(only.base, only.pixels, &own);
        if new.is_limited() && !scale.is_limited() {
            let (pixels, next) = (only.pixels, whole(new.shown));
            warn!(
                "{pixels} at {next} would be too many pixels, so everything is drawn as it is shown"
            );
        }
        scale.set_if_neq(new);
    }
    // Nothing of whoever has one is seen while the screen is locked.
    for (node, props) in insets.iter().filter(|_| locked.is_none()) {
        let of = props.screen.as_deref().map(without_client);
        let Some(screen) = (match of {
            Some(id) => new.iter_mut().find(|s| s.id == id),
            None => new.first_mut(),
        }) else {
            continue;
        };
        let bottom = props.bottom.filter(|b| b.is_finite() && *b > 0.0);
        let bottom = f64::from(bottom.unwrap_or(0.0)).min(screen.place.height * (1.0 - LEAST_LEFT));
        let id = node.id.as_deref().unwrap_or_default();
        if bottom > screen.inset.as_ref().map_or(0.0, |(old, _)| *old) {
            let owner = id.split_once(':').map_or("", |(client, _)| client);
            screen.inset = Some((bottom, owner.to_owned()));
        }
    }
    if screens.all != new {
        screens.all = new;
    }
}

/// Where someone wants a screen to be, and its size
fn place(wish: Option<&ScreenSettingsProps>, pixels: UVec2, shown: f32) -> Place {
    let at = |value: Option<f32>| f64::from(value.filter(|v| v.is_finite()).unwrap_or(0.0));
    let size = pixels.as_dvec2() / f64::from(shown);
    let (x, y) = wish.map_or((0.0, 0.0), |w| (at(w.x), at(w.y)));
    Place::new(x, y, size.x, size.y)
}

/// Give each a place, from that of the first one, which is the main one
fn put(found: Vec<Found>) -> Vec<Screen> {
    let Some(first) = found.first() else {
        return Vec::new();
    };
    let origin = (first.screen.place.x, first.screen.place.y);
    let mut places: Vec<Place> = Vec::with_capacity(found.len());
    // Those that nobody has put anywhere come after all others.
    let mut right = first.screen.place.width;
    for (i, found) in found.iter().enumerate() {
        let mut place = found.screen.place;
        if i == 0 || found.has_place {
            place.x -= origin.0;
            place.y -= origin.1;
            right = place.right().max(right);
        }
        places.push(place);
    }
    for (place, found) in places.iter_mut().zip(&found).skip(1) {
        if !found.has_place {
            (place.x, place.y) = (right, 0.0);
            right = place.right();
        }
    }
    let is_phone: Vec<bool> = found.iter().map(|f| f.screen.is_phone()).collect();
    settle_apart(&mut places, &is_phone);
    let screens = found.into_iter().map(|f| f.screen).zip(places);
    screens
        .map(|(screen, place)| Screen { place, ..screen })
        .collect()
}

/// How many pixels to draw for a logical one, so that no screen gets less than it has, and whether
/// there would have to be more. If all have the same scale, nothing is made smaller afterwards.
fn density(screens: &[Screen], is_composited: bool, limit: u32) -> (f32, bool) {
    let most = screens.iter().map(|s| s.shown).fold(0.5, f32::max);
    let is_same = screens.iter().all(|s| s.shown == most);
    let wanted = match is_same && !is_composited {
        true => most,
        false => whole(most),
    };
    let rects = screens.iter().map(|s| s.drawn(1.0));
    let size = rects.reduce(|a, b| a.union(b)).unwrap_or_default().size();
    let side = (limit as f32 - 1.0) / size.max_element().max(1.0);
    let area = (MOST_PIXELS / size.element_product().max(1.0)).sqrt();
    let possible = side.min(area);
    match wanted {
        wanted if wanted <= possible => (wanted, false),
        _ if most <= possible => (most, true),
        _ => (possible, true),
    }
}

/// With two decimals at most
fn number(value: f64) -> String {
    ((value * 100.0).round() / 100.0).to_string()
}

/// PostUpdate system: an object for each screen, for those who put something on them.
fn tell_screens(
    screens: Res<Screens>,
    windows: Query<(Option<&crate::native::WindowOf>, Option<&Abilities>), With<Window>>,
    follows: Option<Res<FollowsMonitors>>,
    (software, started): (Option<Res<Software>>, Option<Res<Started>>),
    nodes: Query<&ByoNode>,
    emitter: Option<Res<StdoutEmitter>>,
    mut told: Local<Vec<(String, Vec<Prop>)>>,
) {
    let Some(emitter) = emitter else {
        return;
    };
    let software = software.as_deref();
    let is_paper = software.is_some_and(|s| s.is_eink);
    let started = started.as_deref().cloned().unwrap_or_default();
    let drawn = [
        Prop::val("renderer", Software::name(software)),
        Prop::val("renderers", Software::names(&started).join(" ")),
        Prop::val("colors", colors_name(software.and_then(|s| s.paper))),
    ];
    let now: Vec<(String, Vec<Prop>)> = screens
        .iter()
        .enumerate()
        .map(|(i, screen)| {
            let place = screen.rest();
            let mut props = vec![
                Prop::val("name", screen.name.as_str()),
                Prop::val("x", number(place.x)),
                Prop::val("y", number(place.y)),
                Prop::val("width", number(place.width)),
                Prop::val("height", number(place.height)),
                Prop::val("scale", screen.shown.to_string()),
                Prop::val("pixel-ratio", screen.base.to_string()),
                Prop::val("pixels", format!("{} {}", screen.pixels.x, screen.pixels.y)),
            ];
            props.extend((i == 0).then(|| Prop::flag("main")));
            let inset = screen.inset.as_ref();
            props.extend(inset.map(|(bottom, _)| Prop::val("inset-bottom", number(*bottom))));
            props.extend(screen.device.map(|d| Prop::val("device", d)));
            props.extend(screen.cutout.as_deref().map(|c| Prop::val("cutout", c)));
            props.extend(screen.orientation.map(|o| Prop::val("orientation", o)));
            props.extend(screen.light.to_props());
            props.extend(
                (screen.zoom > 1.0).then(|| Prop::val("pixel-size", screen.zoom.to_string())),
            );
            props.extend(is_paper.then(|| Prop::flag("paper")));
            props.extend(drawn.clone());
            match screen.source {
                Source::Virtual(entity) => {
                    let node = nodes.get(entity).ok();
                    let id = node.and_then(|n| n.id.as_deref()).unwrap_or_default();
                    props.push(Prop::val("of", id));
                }
                Source::Window(window, _) if follows.is_none() && windows.contains(window) => {
                    props.push(Prop::flag("window"));
                    let of = windows.get(window).ok().and_then(|w| w.0);
                    props.extend(of.map(|of| Prop::val("of", of.id.as_str())));
                }
                Source::Window(window, _) => {
                    let own = windows.get(window).ok().and_then(|w| w.1);
                    props.extend(own.map(Abilities::to_props).into_iter().flatten());
                }
            }
            (screen.id.clone(), props)
        })
        .collect();
    if *told == now {
        return;
    }
    let is_gone = |id: &str| !now.iter().any(|(new, _)| new == id);
    emitter.frame(|em| {
        for (id, _) in told.iter().filter(|(id, _)| is_gone(id)) {
            em.destroy("screen", id)?;
        }
        for (id, props) in now.iter().filter(|new| !told.contains(new)) {
            em.upsert("screen", id, props)?;
        }
        Ok(())
    });
    *told = now;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(id: &str, pixels: (u32, u32), shown: f32, at: Option<(f64, f64)>) -> Found {
        let pixels = UVec2::from(pixels);
        let mut place = place(None, pixels, shown);
        (place.x, place.y) = at.unwrap_or_default();
        Found {
            screen: Screen {
                id: id.into(),
                name: id.into(),
                source: Source::Virtual(Entity::PLACEHOLDER),
                pixels,
                base: shown,
                shown,
                place,
                device: None,
                cutout: None,
                orientation: None,
                turn: 0,
                light: Light::default(),
                zoom: 1.0,
                inset: None,
            },
            has_place: at.is_some(),
        }
    }

    fn at(screens: &[Screen]) -> Vec<(f64, f64)> {
        screens.iter().map(|s| (s.place.x, s.place.y)).collect()
    }

    #[test]
    fn places_count_from_the_main_screen() {
        let new = put(vec![
            found("a", (2000, 1000), 2.0, Some((800.0, 100.0))),
            found("b", (800, 600), 1.0, Some((0.0, 100.0))),
            found("c", (800, 600), 1.0, None),
        ]);
        assert_eq!(at(&new), [(0.0, 0.0), (-800.0, 0.0), (1000.0, 0.0)]);
        assert!(put(Vec::new()).is_empty());
        // Nobody has said anything.
        let new = put(vec![
            found("a", (2000, 1000), 1.0, None),
            found("b", (800, 600), 1.0, None),
            found("c", (800, 600), 1.0, None),
        ]);
        assert_eq!(at(&new), [(0.0, 0.0), (2000.0, 0.0), (2800.0, 0.0)]);
    }

    #[test]
    fn a_phone_has_its_own_part() {
        let mut phone = found("p", (800, 1600), 2.0, None);
        phone.screen.device = Some("phone");
        let monitor = |id| found(id, (1000, 600), 1.0, None);
        let screens = Screens {
            all: put(vec![monitor("a"), phone, monitor("b")]),
            ..default()
        };
        assert_eq!(at(&screens.all), [(0.0, 0.0), (2064.0, 0.0), (1000.0, 0.0)]);
        let region = |id: &str| screens.region(screens.get(id).unwrap()).unwrap();
        assert_eq!(region("a"), (-BEYOND, 2032.0));
        assert_eq!(region("b"), region("a"));
        assert_eq!(region("p"), (2032.0, BEYOND));
        assert!(screens.at(Vec2::new(2070.0, 5.0)).unwrap().is_phone());
        assert!(!screens.at(Vec2::new(2000.0, 5.0)).unwrap().is_phone());
        assert!(screens.is_mouse_apart());
        let far = Vec2::new(5000.0, 5.0);
        let on_desktop = screens.onto(far, |s| !s.is_phone());
        assert_eq!(on_desktop, Vec2::new(1999.0, 5.0));
        assert_eq!(screens.onto(far, |_| true), Vec2::new(2463.0, 5.0));
        let only = Screens {
            all: put(vec![monitor("a"), monitor("b")]),
            ..default()
        };
        assert!(!only.is_apart() && only.region(&only.all[0]).is_none());
    }

    #[test]
    fn a_finger_on_a_turned_screen() {
        let window = Entity::from_bits(7);
        let mut phone = found("p", (1688, 780), 2.0, None).screen;
        phone.source = Source::Window(window, URect::new(100, 0, 880, 1688));
        phone.turn = 1;
        let screens = Screens {
            all: vec![phone],
            ..default()
        };
        let at = |x, y| screens.from_window(window, Vec2::new(x, y), |_| true);
        // The corner at the top right of the display is where everything begins.
        assert_eq!(at(880.0, 0.0), Some(Vec2::ZERO));
        assert_eq!(at(100.0, 0.0), Some(Vec2::new(0.0, 390.0)));
        assert_eq!(at(880.0, 1688.0), Some(Vec2::new(844.0, 0.0)));
        // And the way back
        for turn in 0..4 {
            let mut screens = Screens {
                all: screens.all.clone(),
                ..default()
            };
            screens.all[0].turn = turn;
            let place = Vec2::new(300.0, 500.0);
            let on_plane = screens.from_window(window, place, |_| true).unwrap();
            let (_, back, _) = screens.to_window(on_plane).unwrap();
            assert!(back.distance(place) < 0.01, "{turn}: {back}");
        }
    }

    #[test]
    fn enough_pixels_for_each() {
        let screens = |scales: &[f32]| -> Vec<Screen> {
            let all = scales.iter().map(|s| found("a", (2000, 1000), *s, None));
            put(all.collect())
        };
        assert_eq!(density(&screens(&[1.5, 1.5]), false, 8192), (1.5, false));
        assert_eq!(density(&screens(&[1.5, 1.5]), true, 8192), (2.0, false));
        assert_eq!(density(&screens(&[1.0, 1.25]), false, 8192), (2.0, false));
        assert_eq!(density(&screens(&[1.0, 2.0]), false, 8192), (2.0, false));
        // 3600 logical pixels at 2 are too wide for this.
        assert_eq!(density(&screens(&[1.0, 1.25]), false, 6000), (1.25, true));
        let (less, is_limited) = density(&screens(&[1.0, 1.25]), false, 3601);
        assert!(is_limited && (less - 1.0).abs() < 1e-3, "{less}");
    }

    #[test]
    fn ids_and_names() {
        for (name, id) in [
            ("DP-1", "dp-1"),
            ("HDMI-A-1", "hdmi-a-1"),
            ("Monitor #42", "monitor-42"),
            ("remote:v1", "remote-v1"),
            ("1: odd", "screen-1-odd"),
            ("", "screen"),
        ] {
            assert_eq!(id_of(name), id, "{name}");
        }
        assert_eq!(name_of("eDP-1", 1), "Built-in Display");
        assert_eq!(name_of("DP-2", 1), "Display (DP-2)");
        assert_eq!(name_of("Monitor #42", 2), "Display 2");
    }

    #[test]
    fn a_window_over_several_monitors() {
        let monitors = [
            ("DP-1".to_owned(), IRect::new(0, 0, 1920, 1080)),
            ("DP-2".to_owned(), IRect::new(1920, 0, 3200, 1024)),
        ];
        let parts = |size: (u32, u32)| super::parts(size.into(), &monitors);
        assert_eq!(parts((1920, 1080)), None);
        let both = parts((3200, 1080)).unwrap();
        assert_eq!(both[0].1, URect::new(0, 0, 1920, 1080));
        assert_eq!(both[1], ("DP-2".into(), URect::new(1920, 0, 3200, 1024)));
        // Both show the same.
        let same = [monitors[0].clone(), monitors[0].clone()];
        assert_eq!(super::parts(UVec2::new(1920, 1080), &same), None);
        assert_eq!(super::parts(UVec2::new(1920, 1080), &monitors[..1]), None);
    }
}
