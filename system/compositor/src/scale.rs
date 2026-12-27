//! How large everything on the display is, and with how many pixels it is drawn. See `SCALE.md`.
//!
//! The scale factor of the window is how many pixels of the display there are for a logical one, so
//! Bevy converts what comes from the mouse and from fingers with it. The camera may draw with more
//! pixels than that. Then the last pass makes the average of them, which is the same one as for
//! groups that are drawn smaller, see [`crate::render::detail`].

use bevy::camera::RenderTargetInfo;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use byo::{FromProps, Prop};

use crate::io::StdoutEmitter;
use crate::render::detail::{Drawing, Raster};
use crate::render::layer::MAX_TEXTURE_SIZE;
use crate::style::theme::Made;

/// How much larger or smaller everything can be than the display wants
const SIZES: (f32, f32) = (0.5, 3.0);

/// Nothing gets larger if the desktop would have less space than this, in logical pixels. Otherwise,
/// one couldn't get back to the settings.
const LEAST: Vec2 = Vec2::new(800.0, 500.0);

/// The most pixels to draw before the last pass. Each takes 12 bytes, or 20 with HDR, so these are
/// 400 MB. A display in 5K at 1.5 needs 26 million.
const MOST_PIXELS: f32 = 33_554_432.0;

/// What is this close to a whole number is one. Nobody can see the difference.
const CLOSE: f32 = 0.01;

/// What a `display-settings` object says.
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct DisplaySettingsProps {
    /// How much larger everything is
    pub scale: Option<f32>,
    /// `composited` draws everything at a whole scale. Otherwise, only programs with their own
    /// pictures do that.
    pub rendering: Option<String>,
}

/// How many pixels there are for a logical one, in each direction
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    /// Those of the display
    pub shown: f32,
    /// Those that are laid out and drawn
    pub drawn: f32,
    /// More of them should be drawn, but that would be too many.
    is_limited: bool,
}

impl Default for Scale {
    fn default() -> Self {
        Self {
            shown: 1.0,
            drawn: 1.0,
            is_limited: false,
        }
    }
}

/// The next whole scale. Programs that draw by themselves only hear of these.
pub fn whole(scale: f32) -> f32 {
    (scale - CLOSE).ceil().max(1.0)
}

impl Scale {
    /// `base` is what the display wants, and `pixels` are those it has.
    fn new(base: f32, pixels: UVec2, settings: &DisplaySettingsProps) -> Self {
        let size = settings.scale.filter(|s| s.is_finite()).unwrap_or(1.0);
        let most = (pixels.as_vec2() / LEAST).min_element().max(base);
        let shown = (base * size.clamp(SIZES.0, SIZES.1)).min(most);
        let mut new = Self {
            shown,
            drawn: shown,
            is_limited: false,
        };
        let next = whole(shown);
        let is_composited = settings.rendering.as_deref() == Some("composited");
        if is_composited && next - shown > CLOSE {
            new.drawn = next;
            let size = new.drawn_size(pixels).as_vec2();
            new.is_limited = size.max_element() > MAX_TEXTURE_SIZE as f32
                || size.element_product() > MOST_PIXELS;
            if new.is_limited {
                new.drawn = shown;
            }
        }
        new
    }

    /// How many pixels are drawn for one of the display, in each direction. It is only 1 if there is
    /// no last pass.
    pub fn ratio(&self) -> f32 {
        self.drawn / self.shown
    }

    /// How many pixels to draw for all of the display. The last ones may be over its edge.
    fn drawn_size(&self, pixels: UVec2) -> UVec2 {
        if self.drawn == self.shown {
            return pixels;
        }
        (pixels.as_vec2() * self.ratio() - CLOSE).ceil().as_uvec2()
    }

    /// Something that is laid out, in pixels of the display
    pub fn on_display(&self, rect: Rect) -> Rect {
        Rect::from_corners(rect.min / self.ratio(), rect.max / self.ratio())
    }

    /// What the last pass has to do, if there is one
    fn drawing(&self) -> Option<Drawing> {
        (self.drawn != self.shown).then(|| Drawing {
            drawn: Raster::default(),
            image: Raster {
                density: 1.0 / self.ratio(),
                ..default()
            },
        })
    }
}

/// PostUpdate system: find out how large everything should be, before anything is laid out.
pub fn update_scale(
    settings: Query<(&DisplaySettingsProps, &Made)>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
    mut scale: ResMut<Scale>,
) {
    let Ok(mut window) = windows.single_mut() else {
        return;
    };
    let pixels = window.physical_size();
    if pixels.min_element() == 0 {
        return;
    }
    let last = settings.iter().max_by_key(|(_, made)| made.0);
    let settings = last.map(|(props, _)| props.clone()).unwrap_or_default();
    let base = window.resolution.base_scale_factor();
    let new = Scale::new(base, pixels, &settings);
    let instead = (new.shown != base).then_some(new.shown);
    if window.resolution.scale_factor_override() != instead {
        window.resolution.set_scale_factor_override(instead);
    }
    if new.is_limited && !scale.is_limited {
        let next = whole(new.shown);
        warn!("{pixels} at {next} would be too many pixels, so everything is drawn as it is shown");
    }
    scale.set_if_neq(new);
}

/// PostUpdate system: have the main camera draw that many pixels. It still belongs to the window, so
/// pointers and screenshots find it. Bevy only sets its size when that of the window changes, right
/// before this.
pub fn fit_camera(
    scale: Res<Scale>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut cameras: Query<(Entity, &mut Camera, Option<&Drawing>), With<Camera3d>>,
    mut commands: Commands,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    let pixels = window.physical_size();
    if pixels.min_element() == 0 {
        return;
    }
    let physical_size = scale.drawn_size(pixels);
    let drawing = scale.drawing();
    for (entity, mut camera, old) in &mut cameras {
        // Before the first one, Bevy hasn't seen the window yet.
        let is_other = camera.computed.target_info.as_ref().is_some_and(|info| {
            info.physical_size != physical_size || info.scale_factor != scale.drawn
        });
        if is_other {
            camera.computed.target_info = Some(RenderTargetInfo {
                physical_size,
                scale_factor: scale.drawn,
            });
        }
        if old != drawing.as_ref() {
            let mut camera = commands.entity(entity);
            match drawing {
                Some(drawing) => camera.insert(drawing),
                None => camera.remove::<Drawing>(),
            };
        }
    }
}

/// PostUpdate system: a `display` object, for those who need to know its real pixels.
pub fn tell_display(
    scale: Res<Scale>,
    windows: Query<&Window, With<PrimaryWindow>>,
    emitter: Option<Res<StdoutEmitter>>,
    mut told: Local<Option<(Scale, UVec2, f32)>>,
) {
    let (Ok(window), Some(emitter)) = (windows.single(), emitter) else {
        return;
    };
    let pixels = window.physical_size();
    let base = window.resolution.base_scale_factor();
    let new = Some((*scale, pixels, base));
    if *told == new || pixels.min_element() == 0 {
        return;
    }
    *told = new;
    let mut props = vec![
        Prop::val("width", pixels.x.to_string()),
        Prop::val("height", pixels.y.to_string()),
        Prop::val("pixel-ratio", base.to_string()),
        Prop::val("scale", scale.shown.to_string()),
        Prop::val("drawn-scale", scale.drawn.to_string()),
    ];
    props.extend(scale.is_limited.then(|| Prop::flag("limited")));
    emitter.frame(|em| em.upsert("display", "display", &props));
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_HD: UVec2 = UVec2::new(1920, 1080);
    const UHD: UVec2 = UVec2::new(3840, 2160);

    fn scale(base: f32, pixels: UVec2, size: f32, rendering: &str) -> Scale {
        let settings = DisplaySettingsProps {
            scale: Some(size),
            rendering: Some(rendering.to_owned()),
        };
        Scale::new(base, pixels, &settings)
    }

    #[test]
    fn whole_scales() {
        for (scale, next) in [
            (0.5, 1.0),
            (1.0, 1.0),
            (1.000_001, 1.0),
            (1.1, 2.0),
            (1.5, 2.0),
            (1.999_999, 2.0),
            (2.0, 2.0),
            (2.25, 3.0),
        ] {
            assert_eq!(whole(scale), next, "{scale}");
        }
    }

    #[test]
    fn nothing_is_different_at_first() {
        for base in [1.0, 1.25, 2.0] {
            let new = Scale::new(base, FULL_HD, &DisplaySettingsProps::default());
            assert_eq!((new.shown, new.drawn), (base, base));
            assert_eq!(new.drawn_size(FULL_HD), FULL_HD);
            assert!(new.drawing().is_none());
        }
        // Also in a window that is smaller than what one needs
        let small = UVec2::new(600, 400);
        assert_eq!(scale(2.0, small, 1.0, "mixed").shown, 2.0);
    }

    #[test]
    fn only_composited_draws_more() {
        let mixed = scale(1.0, UHD, 1.5, "mixed");
        assert_eq!((mixed.shown, mixed.drawn), (1.5, 1.5));
        assert_eq!(mixed.drawn_size(UHD), UHD);

        let all = scale(1.0, UHD, 1.5, "composited");
        assert_eq!((all.shown, all.drawn), (1.5, 2.0));
        assert_eq!(all.drawn_size(UHD), UVec2::new(5120, 2880));
        let (offset, ratio) = all.drawing().unwrap().reduction().unwrap();
        assert_eq!(offset, Vec2::ZERO);
        assert!((ratio - 4.0 / 3.0).abs() < 1e-5);

        // It is whole already.
        let whole = scale(2.0, UHD, 1.0, "composited");
        assert!(whole.drawing().is_none());
        // What is smaller than it should be is drawn at 1.
        let small = scale(1.0, FULL_HD, 0.75, "composited");
        assert_eq!(small.drawn, 1.0);
        assert_eq!(small.drawn_size(FULL_HD), UVec2::new(2560, 1440));
    }

    #[test]
    fn all_of_the_display_is_covered() {
        for percent in 50..=300 {
            let size = percent as f32 / 100.0;
            let new = scale(1.0, UHD, size, "composited");
            let drawn = new.drawn_size(UHD).as_vec2();
            let over = drawn / new.ratio() - UHD.as_vec2();
            assert!(over.min_element() > -0.02 && over.max_element() < 2.0);
        }
    }

    #[test]
    fn too_many_pixels() {
        let huge = UVec2::new(7680, 4320);
        let new = scale(2.0, huge, 0.75, "composited");
        assert!(new.is_limited);
        assert_eq!((new.shown, new.drawn), (1.5, 1.5));
        assert!(!scale(2.0, huge, 0.75, "mixed").is_limited);
    }

    #[test]
    fn there_is_always_some_space() {
        // 1920 / 800 and 1080 / 500
        assert_eq!(scale(1.0, FULL_HD, 3.0, "mixed").shown, 2.16);
        assert_eq!(scale(1.0, FULL_HD, 0.1, "mixed").shown, 0.5);
        assert_eq!(scale(1.0, FULL_HD, f32::NAN, "mixed").shown, 1.0);
    }

    #[test]
    fn places_on_the_display() {
        let new = scale(1.0, UHD, 1.6, "composited");
        let rect = new.on_display(Rect::new(20.0, 40.0, 200.0, 100.0));
        let wanted = Rect::new(16.0, 32.0, 160.0, 80.0);
        assert!((rect.min - wanted.min).abs().max_element() < 1e-3);
        assert!((rect.max - wanted.max).abs().max_element() < 1e-3);
    }
}
