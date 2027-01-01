//! What is brighter than white, and colors that sRGB doesn't have. See `COLOR.md`.
//!
//! While a screen shows HDR, everything is drawn into the picture of all screens (see [`crate::screens`]) with floating-point
//! numbers, where 1 is the white of everything else. [`surface`] has windows that take them as they are. As long as no
//! screen does, nothing here has any part in what is drawn.

pub mod color;
#[cfg(target_os = "macos")]
mod mac;
pub mod picture;
#[cfg(feature = "gpu")]
mod surface;

use std::sync::{Arc, Mutex, PoisonError};

use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;
use byo::Prop;

use crate::buffer::{self, BufferProps};
use crate::render::skip::NeedsFrame;
use crate::screens::{Screens, Source, arrange, fit_plane};
#[cfg(feature = "gpu")]
use crate::wake::Waker;
use color::Space;

/// How bright something can be on a screen that doesn't say it, as a multiple of white
#[cfg(all(target_os = "linux", feature = "gpu"))]
const UNKNOWN: f32 = 4.0;

/// What the display that a window is on can do
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ability {
    /// How bright something can be there at most, as a multiple of white
    potential: f32,
    /// The same now, as it depends on how bright white is, if the system says it
    now: Option<f32>,
    gamut: Option<&'static str>,
}

/// What a screen can show, and does
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// It can show something that is brighter than white.
    pub is_capable: bool,
    /// People want that, so pictures with it are shown as they are.
    pub is_wanted: bool,
    /// It is drawn that way now.
    pub is_on: bool,
    /// As a multiple of white
    pub headroom: f32,
    /// Colors beyond sRGB that it has, by the name that `color` of a `buffer` also uses
    pub gamut: Option<&'static str>,
}

impl Default for Light {
    fn default() -> Self {
        Self {
            is_capable: false,
            is_wanted: false,
            is_on: false,
            headroom: 1.0,
            gamut: None,
        }
    }
}

impl Light {
    /// How bright something can be on it, the way that it is drawn now
    pub fn limit(&self) -> f32 {
        if self.is_on { self.headroom } else { 1.0 }
    }

    /// What a `screen` or `display` object says about it
    pub fn to_props(self) -> Vec<Prop> {
        let mut props = Vec::new();
        if self.is_capable {
            props.push(Prop::flag("hdr-capable"));
            props.extend(self.is_wanted.then(|| Prop::flag("hdr")));
            props.push(Prop::val("headroom", self.headroom.to_string()));
        }
        props.extend(self.gamut.map(|g| Prop::val("gamut", g)));
        props
    }

    fn new(ability: &Ability, setting: Option<&str>, has_pictures: bool) -> Self {
        let is_capable = ability.potential > 1.0;
        let is_wanted = is_capable && matches!(setting, Some("on" | "auto"));
        let is_on = is_wanted && (has_pictures || setting == Some("on"));
        let headroom = ability.now.filter(|_| is_on).unwrap_or(ability.potential);
        Self {
            is_capable,
            is_wanted,
            is_on,
            // It changes all the time while the display gets brighter. Smaller steps can't be seen.
            headroom: ((headroom * 4.0).floor() / 4.0).max(1.0),
            gamut: ability.gamut,
        }
    }
}

/// What is known about the displays of windows
#[derive(Resource, Clone, Default)]
pub struct Lights {
    // The render world finds some of it out.
    known: Arc<Mutex<EntityHashMap<Ability>>>,
    /// Those that wouldn't have it, whatever they said
    refused: Arc<Mutex<Vec<Entity>>>,
    /// Whether there is any picture that says it isn't in sRGB
    has_pictures: bool,
}

impl Lights {
    #[cfg_attr(
        not(all(feature = "gpu", any(target_os = "linux", target_os = "macos"))),
        allow(dead_code)
    )]
    fn set(&self, window: Entity, ability: Ability) -> bool {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.insert(window, ability) != Some(ability)
    }

    #[cfg_attr(not(feature = "gpu"), allow(dead_code))]
    fn refuse(&self, window: Entity) {
        let mut refused = self.refused.lock().unwrap_or_else(PoisonError::into_inner);
        refused.push(window);
    }

    /// For a window, and what `hdr` of the settings says about its screen
    pub fn of(&self, window: Entity, setting: Option<&str>) -> Light {
        let refused = self.refused.lock().unwrap_or_else(PoisonError::into_inner);
        if refused.contains(&window) {
            return Light::default();
        }
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let ability = known.get(&window);
        ability.map_or_else(Light::default, |a| {
            Light::new(a, setting, self.has_pictures)
        })
    }

    #[cfg(test)]
    pub fn for_test(window: Entity, potential: f32) -> Self {
        let lights = Self::default();
        let ability = Ability {
            potential,
            now: None,
            gamut: Some("display-p3"),
        };
        lights.set(window, ability);
        lights
    }
}

/// How bright pictures can be now: as on the screen with the most, or `None` if none shows HDR. Those with less make it
/// less bright once more.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct Limit(pub Option<f32>);

/// On a window that takes light as it is
#[derive(Component)]
struct ShowsHdr;

pub fn build(app: &mut App) {
    app.init_resource::<Lights>()
        .init_resource::<Limit>()
        .add_systems(PostUpdate, look_for_pictures.before(arrange))
        .add_systems(
            PostUpdate,
            (apply, buffer::follow_light)
                .chain()
                .after(arrange)
                .before(fit_plane),
        );
    #[cfg(target_os = "macos")]
    app.add_systems(PostUpdate, mac::look.before(arrange));
}

/// The surfaces, with the renderer, which tests don't have
#[cfg(feature = "gpu")]
pub struct SurfacePlugin;

#[cfg(feature = "gpu")]
impl Plugin for SurfacePlugin {
    fn build(&self, app: &mut App) {
        let lights = app.world_mut().get_resource_or_init::<Lights>().clone();
        let waker = app.world().get_resource::<Waker>().cloned();
        surface::build(app, lights, waker);
    }

    fn finish(&self, app: &mut App) {
        surface::finish(app);
    }
}

/// PostUpdate system
fn look_for_pictures(buffers: Query<&BufferProps>, mut lights: ResMut<Lights>) {
    let is_special = |b: &BufferProps| Space::parse(b.color.as_deref()) != Space::Srgb;
    let has_pictures = buffers.iter().any(is_special);
    if lights.has_pictures != has_pictures {
        lights.has_pictures = has_pictures;
    }
}

/// PostUpdate system: tell windows and pictures what their screens want.
fn apply(
    screens: Res<Screens>,
    windows: Query<(Entity, Has<ShowsHdr>), With<Window>>,
    needs_frame: Option<Res<NeedsFrame>>,
    mut limit: ResMut<Limit>,
    mut commands: Commands,
) {
    let on = || screens.iter().filter(|s| s.light.is_on);
    let new = Limit(on().map(|s| s.light.limit()).reduce(f32::max));
    if limit.set_if_neq(new)
        && let Some(needs_frame) = needs_frame
    {
        needs_frame.set();
    }
    for (window, was_on) in &windows {
        let is_here = |source: &Source| matches!(source, Source::Window(w, _) if *w == window);
        match (on().any(|s| is_here(&s.source)), was_on) {
            (true, false) => {
                commands.entity(window).insert(ShowsHdr);
            }
            (false, true) => {
                commands.entity(window).remove::<ShowsHdr>();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_a_screen_shows_it() {
        let window = Entity::from_bits(7);
        let mut lights = Lights::for_test(window, 4.6);
        let is = |lights: &Lights, setting| {
            let light = lights.of(window, setting);
            assert!(light.is_capable);
            (light.is_wanted, light.is_on)
        };
        assert_eq!(is(&lights, None), (false, false));
        assert_eq!(is(&lights, Some("off")), (false, false));
        assert_eq!(is(&lights, Some("auto")), (true, false));
        assert_eq!(is(&lights, Some("on")), (true, true));
        lights.has_pictures = true;
        assert_eq!(is(&lights, Some("auto")), (true, true));
        assert_eq!(is(&lights, Some("off")), (false, false));
        assert_eq!(lights.of(window, Some("on")).limit(), 4.5);
        assert_eq!(lights.of(window, Some("off")).limit(), 1.0);
        assert_eq!(
            lights.of(Entity::from_bits(8), Some("on")),
            Light::default()
        );
        lights.refuse(window);
        assert_eq!(lights.of(window, Some("on")), Light::default());
    }

    #[test]
    fn a_display_that_is_as_bright_as_it_can() {
        let ability = Ability {
            potential: 16.0,
            now: Some(1.0),
            gamut: None,
        };
        let light = |setting| Light::new(&ability, Some(setting), false);
        assert_eq!(light("on").limit(), 1.0);
        assert_eq!(light("auto").headroom, 16.0);
        let plain = Ability {
            potential: 1.0,
            ..ability
        };
        assert!(!Light::new(&plain, Some("on"), true).is_capable);
    }
}
