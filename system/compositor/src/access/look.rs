//! What people see of the picture of a screen: parts of it larger, and in other colors. It is done in the last step, where the
//! picture is put into a window, so nobody else has to know about it, and pictures of the screen are as they were.

use bevy::camera::NormalizedRenderTarget;
use bevy::math::{Rect, Vec2};
use bevy::picking::pointer::{Location, PointerAction, PointerId, PointerInput};
use bevy::prelude::*;
use bevy::ui::{CalculatedClip, ComputedUiTargetCamera, UiGlobalTransform, UiStack};
use bevy::window::RequestRedraw;
use byo::FromProps;
use byo_access::colors::{Filter, Matrix};

use crate::buffer::Picture;
use crate::props::types::ByoColor;
use crate::props::view::ViewProps;
use crate::render::group::aabb;
use crate::screens::{RemoteHand, Screen, Screens, ShowsPart};
use crate::style::theme::Made;

/// `zoom`: the surroundings of the pointer, or of a place, are larger.
#[derive(Component, Debug, Default, Clone, PartialEq, FromProps)]
pub struct ZoomProps {
    /// 1 is as usual.
    pub scale: Option<f32>,
    /// `full` for the whole screen, `lens` for a part around the pointer, or `docked` for a strip at the bottom
    pub kind: Option<String>,
    /// Of a lens, or the height of the strip, in logical pixels
    pub width: Option<f32>,
    pub height: Option<f32>,
    /// What to show instead of the pointer, on the plane, such as where the caret is. It counts until the mouse moves.
    pub at_x: Option<f32>,
    pub at_y: Option<f32>,
    /// With `pixels`, one sees each of them as a square.
    pub smoothing: Option<String>,
    /// A filter that only is in the lens or the strip, as in `color-filter`
    pub filter: Option<String>,
    pub disabled: bool,
}

/// `color-filter`: all screens have other colors.
#[derive(Component, Debug, Default, Clone, PartialEq, FromProps)]
pub struct ColorFilterProps {
    /// `grayscale`, `protanopia`, `deuteranopia`, `tritanopia`, `tint`, `invert` or `smart-invert`, or several with spaces
    pub filter: Option<String>,
    /// From 0 to 1
    pub intensity: Option<f32>,
    /// For `tint`
    pub color: Option<ByoColor>,
    /// How bright white is, from 0.25 to 1
    pub white: Option<f32>,
    pub disabled: bool,
}

pub const MOST_SCALE: f32 = 40.0;
/// More areas than these aren't spared.
pub const MOST_SPARED: usize = 32;
/// Pictures that are smaller than this are icons, in logical pixels.
const LEAST_PICTURE: f32 = 40.0;

/// How the colors of a part are
#[derive(Clone, Debug, PartialEq)]
pub struct Colors {
    pub all: Matrix,
    /// For what is in [`Self::spared`], which isn't inverted
    pub spared_are: Matrix,
    /// In pixels of the picture, left, top, right and bottom
    pub spared: Vec<Rect>,
}

impl Colors {
    fn only(all: Matrix) -> Self {
        Self {
            all,
            spared_are: all,
            spared: Vec::new(),
        }
    }

    /// Nothing but this color
    fn plain(color: [f32; 3]) -> Self {
        Self::only(Matrix(color.map(|c| [0.0, 0.0, 0.0, c])))
    }
}

/// What is asked for now
#[derive(Resource, Default, Debug, Clone, PartialEq)]
pub struct Looks {
    zoom: Option<Zoom>,
    pub colors: Option<Colors>,
}

#[derive(Debug, Clone, PartialEq)]
struct Zoom {
    scale: f32,
    kind: Kind,
    /// On the plane, in logical pixels: what stays where it is, or what is in the middle
    at: Vec2,
    /// It is a place, not the pointer.
    is_fixed: bool,
    has_pixels: bool,
    colors: Option<Matrix>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Full,
    Lens(Vec2),
    Docked(f32),
}

fn matrix(filter: &str, intensity: f32, color: Option<&ByoColor>, with_invert: bool) -> Matrix {
    let color = color.map_or([255, 176, 0], |c| {
        let c = c.0.to_srgba();
        [c.red, c.green, c.blue].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
    });
    let [r, g, b] = color;
    let color = format!("#{r:02x}{g:02x}{b:02x}");
    filter.split_whitespace().fold(Matrix::NONE, |all, name| {
        let name = match name {
            "smart-invert" if with_invert => "invert",
            name => name,
        };
        match Filter::named(name, &color) {
            // There is no such thing as half of it: everything would be gray.
            Some(Filter::Invert) => all.then(Filter::Invert.matrix(1.0)),
            Some(filter) => all.then(filter.matrix(intensity)),
            None => all,
        }
    })
}

impl ColorFilterProps {
    fn matrix(&self, with_invert: bool) -> Matrix {
        let filter = self.filter.as_deref().unwrap_or_default();
        let intensity = self.intensity.filter(|i| i.is_finite()).unwrap_or(1.0);
        let white = self.white.filter(|w| w.is_finite()).unwrap_or(1.0);
        matrix(filter, intensity, self.color.as_ref(), with_invert)
            .then(Matrix::dimmed(white.clamp(0.25, 1.0)))
    }

    fn is_smart(&self) -> bool {
        let filter = self.filter.as_deref().unwrap_or_default();
        filter.split_whitespace().any(|f| f == "smart-invert")
    }
}

impl ZoomProps {
    fn zoom(&self, mouse: Option<Vec2>, has_moved: bool) -> Option<Zoom> {
        let scale = self.scale.filter(|s| s.is_finite())?.clamp(1.0, MOST_SCALE);
        if self.disabled || scale < 1.01 {
            return None;
        }
        let side = |side: Option<f32>, usual: f32| {
            let side = side.filter(|s| s.is_finite()).unwrap_or(usual);
            side.clamp(60.0, 4000.0)
        };
        let place = match (self.at_x, self.at_y) {
            (Some(x), Some(y)) if x.is_finite() && y.is_finite() => Some(Vec2::new(x, y)),
            _ => None,
        };
        let place = place.filter(|_| !has_moved);
        Some(Zoom {
            scale,
            kind: match self.kind.as_deref() {
                Some("lens") => {
                    Kind::Lens(Vec2::new(side(self.width, 480.0), side(self.height, 280.0)))
                }
                Some("docked") => Kind::Docked(side(self.height, 240.0)),
                _ => Kind::Full,
            },
            at: place.or(mouse)?,
            is_fixed: place.is_some(),
            has_pixels: self.smoothing.as_deref() == Some("pixels"),
            colors: (self.filter.as_deref())
                .filter(|f| !f.is_empty())
                .map(|f| matrix(f, 1.0, None, true)),
        })
    }
}

impl Looks {
    /// Whether all has to be drawn into a picture first
    pub fn needs_picture(&self) -> bool {
        *self != Self::default()
    }

    /// What is really at a place of the plane that someone points to on the screen
    pub fn through(&self, at: Vec2, screen: &Screen) -> Vec2 {
        let Some(zoom) = self.zoom.as_ref().filter(|z| z.kind == Kind::Full) else {
            return at;
        };
        let place = rect(screen);
        if !place.contains(at) || !is_on(zoom, screen) {
            return at;
        }
        let view = zoom.view(place);
        view.min + (at - place.min) / zoom.scale
    }

    /// The parts that a screen is shown in, the last ones on top
    pub fn parts(
        &self,
        part: ShowsPart,
        screen: &Screen,
        density: f32,
        min: IVec2,
    ) -> Vec<ShowsPart> {
        let mut base = part;
        base.colors = self.colors.clone().map(Into::into);
        let Some(zoom) = self.zoom.as_ref().filter(|z| is_on(z, screen)) else {
            return vec![base];
        };
        let place = rect(screen);
        let in_picture = |at: Vec2| at * density - min.as_vec2();
        let zoomed = |at: URect, from: Vec2| {
            let colors = match (&self.colors, zoom.colors) {
                (Some(all), Some(own)) => Some(Colors {
                    all: all.all.then(own),
                    spared_are: all.spared_are.then(own),
                    spared: all.spared.clone(),
                }),
                (None, Some(own)) => Some(Colors::only(own)),
                (all, None) => all.clone(),
            };
            ShowsPart {
                at,
                offset: in_picture(from),
                ratio: base.ratio / zoom.scale,
                is_smooth: !zoom.has_pixels,
                colors: colors.map(Into::into),
                ..base.clone()
            }
        };
        // What is turned is put into all of its part, so there can't be another one in it.
        let is_turned = base.turned.is_some();
        match zoom.kind {
            Kind::Full => vec![zoomed(base.at, zoom.view(place).min)],
            _ if is_turned => vec![zoomed(base.at, zoom.view(place).min)],
            Kind::Lens(size) => {
                let pixels = density / base.ratio;
                let middle = (zoom.at - place.min) * pixels;
                let half = (size * pixels / 2.0).min(base.at.size().as_vec2() / 2.0);
                let corner = base.at.min.as_vec2();
                let around = Rect::from_center_half_size(corner + middle, half);
                let Some((at, frame)) = framed(around, base.at, pixels) else {
                    return vec![base];
                };
                // What the pointer is on stays there.
                let shown = (at.min.as_vec2() - corner) / pixels + place.min;
                let from = zoom.at + (shown - zoom.at) / zoom.scale;
                let line = Colors::plain([0.45, 0.45, 0.48]);
                let line = ShowsPart {
                    at: frame,
                    colors: Some(line.into()),
                    ..base.clone()
                };
                vec![base.clone(), line, zoomed(at, from)]
            }
            Kind::Docked(height) => {
                let pixels = density / base.ratio;
                let height = (height * pixels).min(base.at.height() as f32 * 0.75);
                let top = base.at.max.y - height.round() as u32;
                let at = URect::new(base.at.min.x, top, base.at.max.x, base.at.max.y);
                let seen = at.size().as_vec2() / pixels / zoom.scale;
                let least = place.min;
                let most =
                    (Vec2::new(place.max.x, place.max.y - height / pixels) - seen).max(least);
                let from = (zoom.at - seen / 2.0).clamp(least, most);
                let line = ShowsPart {
                    at: URect::new(
                        at.min.x,
                        at.min.y,
                        at.max.x,
                        at.min.y + pixels.ceil() as u32,
                    ),
                    colors: Some(Colors::plain([0.45, 0.45, 0.48]).into()),
                    ..base.clone()
                };
                vec![base.clone(), zoomed(at, from), line]
            }
        }
    }
}

/// A lens, and the line around it, as far as they are in the part of the window
fn framed(around: Rect, within: URect, pixels: f32) -> Option<(URect, URect)> {
    let all = within.as_rect();
    let inner = around.intersect(all);
    let outer = around.inflate(2.0 * pixels).intersect(all);
    (!inner.is_empty()).then(|| (inner.as_urect(), outer.as_urect()))
}

fn rect(screen: &Screen) -> Rect {
    let min = Vec2::new(screen.place.x as f32, screen.place.y as f32);
    Rect::from_corners(min, min + Vec2::new(screen.width(), screen.height()))
}

fn is_on(zoom: &Zoom, screen: &Screen) -> bool {
    rect(screen).inflate(0.5).contains(zoom.at)
}

impl Zoom {
    /// What one sees of a screen. The pointer is where it would be without any zoom, so all of the screen can be reached. A place
    /// is in the middle, as far as there is something around it.
    fn view(&self, place: Rect) -> Rect {
        let size = place.size() / self.scale;
        let from = match self.is_fixed {
            true => self.at - size / 2.0,
            false => self.at + (place.min - self.at) / self.scale,
        };
        let from = from.clamp(place.min, (place.max - size).max(place.min));
        Rect::from_corners(from, from + size)
    }
}

/// What is left of `from` without `hole`, in at most four parts
fn without(from: Rect, hole: Rect, out: &mut Vec<Rect>) {
    let hole = hole.intersect(from);
    if hole.is_empty() {
        out.push(from);
        return;
    }
    let parts = [
        Rect {
            max: Vec2::new(from.max.x, hole.min.y),
            ..from
        },
        Rect {
            min: Vec2::new(from.min.x, hole.max.y),
            ..from
        },
        Rect::new(from.min.x, hole.min.y, hole.min.x, hole.max.y),
        Rect::new(hole.max.x, hole.min.y, from.max.x, hole.max.y),
    ];
    out.extend(parts.into_iter().filter(|p| !p.is_empty()));
}

type Shown<'a> = (
    &'a ComputedNode,
    &'a UiGlobalTransform,
    &'a InheritedVisibility,
    &'a ComputedUiTargetCamera,
    Option<&'a CalculatedClip>,
    Option<&'a ImageNode>,
    Option<&'a BackgroundColor>,
    Option<&'a ViewProps>,
    Has<Picture>,
);

/// Where pictures are that one can see, which would look like negatives. Windows in front of them are cut out.
fn pictures(
    stack: &UiStack,
    nodes: &Query<Shown>,
    camera: Entity,
    density: f32,
    min: Vec2,
) -> Vec<Rect> {
    let mut found: Vec<Rect> = Vec::new();
    for entity in &stack.uinodes {
        let Ok((node, transform, visible, target, clip, image, color, view, _)) =
            nodes.get(*entity)
        else {
            continue;
        };
        if !visible.get() || target.get() != Some(camera) {
            continue;
        }
        let mut area = aabb(transform, node.size() / 2.0);
        if let Some(clip) = clip {
            let Some(rects) = clip.rects() else {
                continue;
            };
            for clip in rects {
                let to_plane = clip.world_to_clip_local.inverse();
                let middle = bevy::math::Affine2::from_translation(clip.rect.center());
                let around = aabb(&(to_plane * middle).into(), clip.rect.half_size());
                area = area.intersect(around);
            }
        }
        if area.is_empty() {
            continue;
        }
        let refers = view.and_then(|v| v.background_image.as_ref()).is_some();
        let is_picture =
            (image.is_some() || refers) && area.size().min_element() >= LEAST_PICTURE * density;
        let is_solid = color.is_some_and(|c| c.0.alpha() > 0.9);
        if !is_picture && !is_solid {
            continue;
        }
        let mut rest = Vec::with_capacity(found.len() + 1);
        found.iter().for_each(|old| without(*old, area, &mut rest));
        if is_picture {
            rest.push(area);
        }
        found = rest;
    }
    found.sort_by(|a, b| (b.width() * b.height()).total_cmp(&(a.width() * a.height())));
    found.truncate(MOST_SPARED);
    found
        .iter_mut()
        .for_each(|r| (r.min, r.max) = (r.min - min, r.max - min));
    found
}

/// The mouse, while something else says what is shown
#[derive(Resource, Default)]
pub struct Anchor {
    place: Option<(f32, f32)>,
    /// Where it is on the screen
    real: Option<Vec2>,
    /// What is seen there, which is where everyone else thinks that it is
    placed: Option<Vec2>,
}

/// First system: what is shown moves below the pointer, so it is on something else, as when something is scrolled.
pub fn stay_below(
    looks: Res<Looks>,
    mut anchor: ResMut<Anchor>,
    mut screens: ResMut<Screens>,
    mut hand: ResMut<RemoteHand>,
    mut inputs: MessageWriter<PointerInput>,
) {
    let zoom = looks.zoom.as_ref();
    if zoom.is_some_and(|z| matches!(z.kind, Kind::Docked(_))) {
        // That of the system isn't in the strip.
        hand.is_drawn = true;
    }
    let Some(real) = anchor.real.filter(|_| screens.mouse.is_some()) else {
        return;
    };
    let is_moved = screens.mouse != anchor.placed && screens.mouse != anchor.real;
    if is_moved {
        anchor.placed = None;
        return;
    }
    let wanted = match zoom.filter(|z| z.is_fixed && z.kind == Kind::Full) {
        Some(_) => screens.at(real).map_or(real, |s| looks.through(real, s)),
        None if anchor.placed.is_some() => real,
        None => return,
    };
    anchor.placed = (wanted != real).then_some(wanted);
    let old = screens.mouse.unwrap_or(wanted);
    let Some(plane) = screens.plane().filter(|_| old != wanted) else {
        return;
    };
    let location = Location {
        target: NormalizedRenderTarget::Image(plane.target()),
        position: wanted,
    };
    let delta = wanted - old;
    let action = PointerAction::Move { delta };
    inputs.write(PointerInput::new(PointerId::Mouse, location, action));
    screens.bypass_change_detection().mouse = Some(wanted);
}

/// PostUpdate system: find out what people see now.
#[allow(clippy::too_many_arguments)]
pub fn update(
    zooms: Query<(&ZoomProps, &Made)>,
    filters: Query<(&ColorFilterProps, &Made)>,
    screens: Res<Screens>,
    stack: Option<Res<UiStack>>,
    nodes: Query<Shown>,
    mut looks: ResMut<Looks>,
    mut redraw: MessageWriter<RequestRedraw>,
    mut anchor: ResMut<Anchor>,
) {
    let zoom = zooms.iter().max_by_key(|(_, made)| made.0).map(|(z, _)| z);
    let place = zoom.and_then(|z| z.at_x.zip(z.at_y));
    if anchor.place != place {
        anchor.place = place;
        if anchor.placed.is_none() || screens.mouse != anchor.placed {
            (anchor.real, anchor.placed) = (screens.mouse, None);
        }
    }
    let has_moved = screens.mouse != anchor.real && screens.mouse != anchor.placed;
    let middle = || screens.main().map(|main| rect(main).center());
    let zoom = zoom.and_then(|z| z.zoom(screens.mouse.or_else(middle), has_moved));

    let filter = filters
        .iter()
        .max_by_key(|(_, made)| made.0)
        .map(|(f, _)| f);
    let colors = filter.filter(|f| !f.disabled).and_then(|f| {
        let all = f.matrix(true);
        if all == Matrix::NONE {
            return None;
        }
        let spared = match (f.is_smart(), &stack, screens.plane(), screens.camera()) {
            (true, Some(stack), Some(plane), Some(camera)) => {
                pictures(stack, &nodes, camera, plane.density, plane.min.as_vec2())
            }
            _ => Vec::new(),
        };
        let spared_are = if f.is_smart() { f.matrix(false) } else { all };
        Some(Colors {
            all,
            spared_are,
            spared,
        })
    });
    let new = Looks { zoom, colors };
    if *looks != new {
        if looks.needs_picture() != new.needs_picture() {
            // `arrange` only makes a picture, or none any more, in the next frame.
            redraw.write(RequestRedraw);
        }
        *looks = new;
        redraw.write(RequestRedraw);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screens() -> Screens {
        Screens::of_window(Entity::PLACEHOLDER, UVec2::new(2000, 1000), 2.0)
    }

    fn looks(props: ZoomProps, mouse: Vec2) -> Looks {
        Looks {
            zoom: props.zoom(Some(mouse), false),
            colors: None,
        }
    }

    fn whole() -> ShowsPart {
        ShowsPart {
            at: URect::new(0, 0, 2000, 1000),
            offset: Vec2::ZERO,
            ratio: 1.0,
            most: 0.0,
            turned: None,
            is_smooth: false,
            colors: None,
        }
    }

    #[test]
    fn what_is_below_the_pointer_stays_there() {
        let (screens, mouse) = (screens(), Vec2::new(300.0, 120.0));
        let main = screens.main().unwrap();
        let props = ZoomProps {
            scale: Some(4.0),
            ..default()
        };
        let looks = looks(props, mouse);
        let parts = looks.parts(whole(), main, 2.0, IVec2::ZERO);
        assert_eq!(parts.len(), 1);
        let part = &parts[0];
        // The pixel of the window below the pointer shows the one that is there otherwise.
        let shown = part.offset + mouse * 2.0 * part.ratio;
        assert!((shown - mouse * 2.0).length() < 0.01, "{shown}");
        assert!((looks.through(mouse, main) - mouse).length() < 0.01);
        // In the corners, one sees those of the screen.
        for corner in [Vec2::ZERO, Vec2::new(1000.0, 500.0)] {
            let zoom = Zoom {
                at: corner,
                ..looks.zoom.clone().unwrap()
            };
            let view = zoom.view(rect(main));
            assert!((view.min - corner).length() < 0.01 || (view.max - corner).length() < 0.01);
        }
    }

    #[test]
    fn a_place_is_in_the_middle() {
        let screens = screens();
        let main = screens.main().unwrap();
        let props = ZoomProps {
            scale: Some(2.0),
            at_x: Some(500.0),
            at_y: Some(20.0),
            ..default()
        };
        let looks = looks(props, Vec2::ZERO);
        let view = looks.zoom.as_ref().unwrap().view(rect(main));
        assert_eq!(view, Rect::new(250.0, 0.0, 750.0, 250.0));
        // A finger on the screen is on what one sees there.
        let at = looks.through(Vec2::new(1000.0, 500.0) * 0.5, main);
        assert_eq!(at, Vec2::new(500.0, 125.0));
    }

    #[test]
    fn a_lens_and_a_strip() {
        let screens = screens();
        let main = screens.main().unwrap();
        let of = |kind: &str| ZoomProps {
            scale: Some(3.0),
            kind: Some(kind.into()),
            width: Some(200.0),
            height: Some(100.0),
            ..default()
        };
        let mouse = Vec2::new(400.0, 200.0);
        let parts = looks(of("lens"), mouse).parts(whole(), main, 2.0, IVec2::ZERO);
        let lens = &parts[2];
        assert_eq!(lens.at, URect::new(600, 300, 1000, 500));
        let shown = lens.offset + (mouse * 2.0 - lens.at.min.as_vec2()) * lens.ratio;
        assert!((shown - mouse * 2.0).length() < 0.01, "{shown}");
        // At the edge of the screen, there is less of it.
        let parts = looks(of("lens"), Vec2::new(5.0, 5.0)).parts(whole(), main, 2.0, IVec2::ZERO);
        assert_eq!(parts[2].at.min, UVec2::ZERO);

        let parts = looks(of("docked"), mouse).parts(whole(), main, 2.0, IVec2::ZERO);
        assert_eq!(parts[1].at, URect::new(0, 800, 2000, 1000));
    }

    #[test]
    fn windows_cover_pictures() {
        let mut rest = Vec::new();
        let picture = Rect::new(0.0, 0.0, 100.0, 100.0);
        without(picture, Rect::new(50.0, 50.0, 150.0, 150.0), &mut rest);
        let area: f32 = rest.iter().map(|r| r.width() * r.height()).sum();
        assert_eq!((rest.len(), area), (2, 7500.0));
        rest.clear();
        without(picture, Rect::new(200.0, 0.0, 300.0, 10.0), &mut rest);
        assert_eq!(rest, [picture]);
    }

    #[test]
    fn filters() {
        let props = ColorFilterProps {
            filter: Some("grayscale smart-invert".into()),
            ..default()
        };
        let [r, g, b] = props.matrix(true).apply([1.0, 1.0, 1.0]);
        assert!(r.max(g).max(b) < 0.01);
        assert!(props.matrix(false).apply([1.0, 1.0, 1.0])[0] > 0.99);
        assert_eq!(ColorFilterProps::default().matrix(true), Matrix::NONE);
        assert_eq!(ZoomProps::default().zoom(Some(Vec2::ZERO), false), None);
    }
}
