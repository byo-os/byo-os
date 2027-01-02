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

use crate::hdr::Light;
use crate::io::StdoutEmitter;
use crate::render::detail::{Drawing, Raster};
use crate::render::layer::MAX_TEXTURE_SIZE;
use crate::screens::Screens;

/// How much larger or smaller everything can be than the display wants
const SIZES: (f32, f32) = (0.5, 3.0);

/// Nothing gets larger if the desktop would have less space than this, in logical pixels. Otherwise,
/// one couldn't get back to the settings.
const LEAST: Vec2 = Vec2::new(800.0, 500.0);

/// With larger pixels, everything is a bit smaller if there would be less space than this, in logical pixels.
const ROOM: Vec2 = Vec2::new(1280.0, 720.0);

/// But not smaller than this, as letters need some pixels to be read, and this in steps of the slider in the settings
const LEAST_BASE: f32 = 0.75;
const BASE_STEPS: f32 = 20.0;

/// The most pixels to draw before the last pass. Each takes 12 bytes, or 20 with HDR, so these are
/// 400 MB. A display in 5K at 1.5 needs 26 million.
pub const MOST_PIXELS: f32 = 33_554_432.0;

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
    /// Whether screens show what is brighter than white: `on`, `auto` while there is a picture with it, or `off`
    pub hdr: Option<String>,
    /// What draws: `gpu`, `software`, `plain`, `direct` or `simple`, see `SOFTWARE.md`. Otherwise, it is what the compositor was
    /// started with.
    pub renderer: Option<String>,
    /// How many pixels of the screen are one that is drawn, in each direction: 1 to 4
    pub pixel_size: Option<f32>,
    /// How many colors everything has, such as `256`, as in `--colors`
    pub colors: Option<String>,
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

/// Whether the next whole one is another
pub fn is_between(scale: f32) -> bool {
    whole(scale) - scale > CLOSE
}

/// The scale that a screen wants if each pixel that is drawn is `zoom` of its own in each direction. `own` is what it wants without
/// that, and `pixels` are those that are drawn.
pub fn base(own: f32, zoom: f32, pixels: UVec2) -> f32 {
    let same_size = own / zoom;
    if zoom <= 2.0 || same_size >= 1.0 {
        // One chooses 2 to see pixels, and there is still enough space on most screens.
        return same_size.max(1.0);
    }
    // A screen can also be on its side.
    let pixels = pixels.as_vec2();
    let sides = Vec2::new(pixels.max_element(), pixels.min_element());
    let fits = (sides / ROOM).min_element();
    let fits = ((fits + CLOSE / 10.0) * BASE_STEPS).floor() / BASE_STEPS;
    // Nothing has to be smaller than it is without larger pixels.
    fits.clamp(LEAST_BASE.max(same_size), 1.0)
}

impl DisplaySettingsProps {
    /// `pixel-size` as a number of pixels
    pub fn zoom(&self) -> f32 {
        let zoom = self.pixel_size.filter(|z| z.is_finite()).unwrap_or(1.0);
        zoom.round().clamp(1.0, 4.0)
    }
}

impl Scale {
    /// `base` is what the display wants, and `pixels` are those it has.
    pub fn new(base: f32, pixels: UVec2, settings: &DisplaySettingsProps) -> Self {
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

    /// That of what is drawn for several screens. Each has another last pass, see [`crate::screens`].
    pub fn of_plane(density: f32, is_limited: bool) -> Self {
        Self {
            shown: density,
            drawn: density,
            is_limited,
        }
    }

    pub fn is_limited(&self) -> bool {
        self.is_limited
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

/// PostUpdate system: have the main camera draw that many pixels. It still belongs to the window, so
/// pointers and screenshots find it. Bevy only sets its size when that of the window changes, right
/// before this.
pub fn fit_camera(
    scale: Res<Scale>,
    screens: Res<Screens>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut cameras: Query<(Entity, &mut Camera, Option<&Drawing>), With<Camera3d>>,
    mut commands: Commands,
) {
    if screens.plane().is_some() {
        return;
    }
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

/// PostUpdate system: a `display` object, for those who need to know the real pixels of the main
/// screen.
pub fn tell_display(
    scale: Res<Scale>,
    screens: Res<Screens>,
    emitter: Option<Res<StdoutEmitter>>,
    mut told: Local<Option<(Scale, UVec2, f32, f32, Light)>>,
) {
    let (Some(main), Some(emitter)) = (screens.main(), emitter) else {
        return;
    };
    let (pixels, base, shown) = (main.pixels, main.base, main.shown);
    let new = Some((*scale, pixels, base, shown, main.light));
    if *told == new {
        return;
    }
    *told = new;
    let mut props = vec![
        Prop::val("width", pixels.x.to_string()),
        Prop::val("height", pixels.y.to_string()),
        Prop::val("pixel-ratio", base.to_string()),
        Prop::val("scale", shown.to_string()),
        Prop::val("drawn-scale", scale.drawn.to_string()),
    ];
    props.extend(scale.is_limited.then(|| Prop::flag("limited")));
    props.extend(main.light.to_props());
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
            ..default()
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
    fn smaller_with_large_pixels() {
        let base = |own: f32, zoom: f32, width: f32, height: f32| {
            let pixels = (Vec2::new(width, height) / zoom).ceil().as_uvec2();
            super::base(own, zoom, pixels)
        };
        // Without larger pixels, and with 2, it is as it was.
        assert_eq!(base(2.0, 1.0, 3024.0, 1964.0), 2.0);
        assert_eq!(base(2.0, 2.0, 3024.0, 1964.0), 1.0);
        assert_eq!(base(1.0, 2.0, 1920.0, 1080.0), 1.0);
        // There is still enough space.
        assert_eq!(base(2.0, 3.0, 3840.0, 2160.0), 1.0);
        assert_eq!(base(2.0, 3.0, 5120.0, 2880.0), 1.0);
        // There isn't.
        assert_eq!(base(2.0, 3.0, 3456.0, 2234.0), 0.9);
        assert_eq!(base(2.0, 3.0, 3024.0, 1964.0), 0.75);
        assert_eq!(base(2.0, 4.0, 3840.0, 2160.0), 0.75);
        assert_eq!(base(1.0, 4.0, 1920.0, 1080.0), 0.75);
        // On its side
        assert_eq!(base(2.0, 3.0, 2234.0, 3456.0), 0.9);
        // A phone has few, but nothing is larger on it than before.
        assert_eq!(base(3.0, 3.0, 1170.0, 2532.0), 1.0);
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
