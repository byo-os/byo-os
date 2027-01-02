//! What is drawn for several screens at once, and how things get to theirs.
//!
//! Bevy lays out what is at the top level in all that its camera draws, beginning at its corner. So
//! [`fit_roots`] says how large the screen of each is, and [`shift`] moves it there afterwards.

use std::sync::Arc;

use bevy::app::Propagate;
use bevy::camera::{Hdr, RenderTarget, RenderTargetInfo};
use bevy::ecs::entity::EntityHashMap;
use bevy::math::Affine2;
use bevy::prelude::*;
use bevy::reflect::structs::Struct;
use bevy::ui::{
    CalculatedClip, ComputedUiRenderTargetInfo, ComputedUiTargetCamera, UiGlobalTransform,
};
use bevy::window::{PrimaryWindow, RequestRedraw, WindowRef};
use wgpu_types::{TextureFormat, TextureUsages};

use super::{BEYOND, Plane, Screen, Screens, Source, Turned, Turns};
use crate::access::look::{Colors, Looks};
use crate::gpu::{HasBloom, only_ui};
use crate::plugin::WorldScale;
use crate::props::view::ViewProps;
use crate::render::detail::{Drawing, Raster};
use crate::render::group::aabb;
use crate::render::layer::LayerRender;
use crate::tree::ByoNode;

/// The camera that draws everything that isn't in a layer
#[derive(Component, Clone, Copy, Default)]
#[require(IsDefaultUiCamera)]
pub struct MainCamera;

/// Something at the top level that covers all screens
#[derive(Component)]
pub struct OnAllScreens;

/// On the camera of a window: what of a picture it shows. `reduce` in `backdrop.rs` draws it.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct Shows {
    pub image: Handle<Image>,
    pub parts: Vec<ShowsPart>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShowsPart {
    /// Which pixels of the window
    pub at: URect,
    /// Where the first one begins, in pixels of the picture
    pub offset: Vec2,
    /// How many of them become one
    pub ratio: f32,
    /// How bright a pixel of the screen can be, as a multiple of white. 0 if there is nothing to do.
    pub most: f32,
    /// If the screen is turned, or was. `turn.rs` next to `backdrop.rs` draws it then.
    pub turned: Option<Turned>,
    /// Pixels that are larger than those of the screen flow into each other, instead of being squares.
    pub is_smooth: bool,
    /// Other colors, see `access/look.rs`
    pub colors: Option<Arc<Colors>>,
}

impl ShowsPart {
    pub fn new(at: URect, screen: &Screen, plane: &Plane) -> Self {
        Self {
            at,
            offset: screen.drawn(plane.density).min - plane.min.as_vec2(),
            ratio: plane.density / screen.in_window(),
            most: if plane.is_hdr {
                screen.light.limit()
            } else {
                0.0
            },
            turned: None,
            is_smooth: false,
            colors: None,
        }
    }
}

/// So many updates after a change, Bevy has seen all of it.
const SETTLES: u8 = 3;

/// PostUpdate system: have the main camera draw all screens if there are several, and one more
/// camera for each window put it there.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn fit_plane(
    mut screens: ResMut<Screens>,
    mut main: Query<
        (
            Entity,
            &mut Camera,
            Option<&mut RenderTarget>,
            Option<&Drawing>,
            (Has<Hdr>, HasBloom),
        ),
        With<MainCamera>,
    >,
    mut presents: Query<(Entity, &RenderTarget, &mut Shows), Without<MainCamera>>,
    mut images: ResMut<Assets<Image>>,
    (turns, looks): (Res<Turns>, Option<Res<Looks>>),
    mut redraw: MessageWriter<RequestRedraw>,
    mut commands: Commands,
    mut settles: Local<u8>,
) {
    let Ok((entity, mut camera, target, drawing, (is_hdr, has_bloom))) = main.single_mut() else {
        return;
    };
    let screens = screens.bypass_change_detection();
    screens.camera = Some(entity);
    if *settles > 0 {
        *settles -= 1;
        redraw.write(RequestRedraw);
    }
    // Bloom needs it anyway, see `update_effects`.
    let wants_hdr = has_bloom || screens.plane.as_ref().is_some_and(|p| p.is_hdr);
    if wants_hdr != is_hdr {
        let mut camera = commands.entity(entity);
        match wants_hdr {
            true => camera.insert(Hdr),
            false => camera.remove::<Hdr>(),
        };
        *settles = SETTLES;
        redraw.write(RequestRedraw);
    }
    let Some(plane) = &mut screens.plane else {
        if let Some(mut target) = target
            && matches!(*target, RenderTarget::Image(_))
        {
            *target = RenderTarget::Window(WindowRef::Primary);
            *settles = SETTLES;
            redraw.write(RequestRedraw);
            // Without any screen, it keeps the size that it had. With none, Bevy would go on drawing
            // what it saw last, but without what it needs for that, and quit because of the error.
            if let Some(main) = screens.all.first() {
                camera.computed.target_info = Some(RenderTargetInfo {
                    physical_size: main.pixels,
                    scale_factor: main.shown,
                });
            }
            commands.entity(entity).remove::<Drawing>();
        }
        for (present, ..) in &presents {
            commands.entity(present).despawn();
        }
        return;
    };

    let format = format(plane.is_hdr);
    let has_size =
        |image: &Image| image.size() == plane.size && image.texture_descriptor.format == format;
    let is_own = plane.image != Handle::default();
    if !is_own || !images.get(&plane.image).is_some_and(has_size) {
        plane.image = images.add(picture(plane.size, format));
    }
    let is_there = match &target {
        Some(target) => {
            matches!(&**target, RenderTarget::Image(image) if *image == plane.target())
        }
        None => false,
    };
    if !is_there {
        let new = RenderTarget::Image(plane.target());
        match target {
            Some(mut target) => *target = new,
            None => {
                commands.entity(entity).insert(new);
            }
        }
        *settles = SETTLES;
        redraw.write(RequestRedraw);
    }
    // Bevy would only notice the new size in the next frame.
    let info = camera.computed.target_info.as_ref();
    if info.is_none_or(|i| i.physical_size != plane.size || i.scale_factor != plane.density) {
        camera.computed.target_info = Some(RenderTargetInfo {
            physical_size: plane.size,
            scale_factor: plane.density,
        });
    }
    let raster = Raster {
        min: plane.min.as_vec2(),
        size: plane.size,
        density: 1.0,
    };
    let new = Drawing {
        drawn: raster,
        image: raster,
    };
    if drawing != Some(&new) {
        commands.entity(entity).insert(new);
    }

    let plane = plane.clone();
    let mut wanted: Vec<(Entity, Shows)> = Vec::new();
    for screen in &screens.all {
        let Source::Window(window, at) = screen.source else {
            continue;
        };
        let part = ShowsPart {
            turned: turns.shown(&screen.id),
            ..ShowsPart::new(at, screen, &plane)
        };
        let parts = match &looks {
            Some(looks) => looks.parts(part, screen, plane.density, plane.min),
            None => vec![part],
        };
        match wanted.iter_mut().find(|(w, _)| *w == window) {
            Some((_, shows)) => shows.parts.extend(parts),
            None => wanted.push((
                window,
                Shows {
                    image: plane.image.clone(),
                    parts,
                },
            )),
        }
    }
    for (present, target, mut shows) in &mut presents {
        let of = |(window, _): &(Entity, Shows)| matches!(target, RenderTarget::Window(WindowRef::Entity(w)) if w == window);
        match wanted.iter().position(of) {
            Some(i) => {
                let (_, new) = wanted.swap_remove(i);
                shows.set_if_neq(new);
            }
            None => commands.entity(present).despawn(),
        }
    }
    for (window, shows) in wanted {
        commands.spawn((
            Camera2d,
            only_ui(),
            Camera {
                // After the main one
                order: 10,
                clear_color: ClearColorConfig::Custom(Color::BLACK),
                ..default()
            },
            RenderTarget::Window(WindowRef::Entity(window)),
            shows,
        ));
    }
}

fn format(is_hdr: bool) -> TextureFormat {
    match is_hdr {
        true => TextureFormat::Rgba16Float,
        false => TextureFormat::Rgba8UnormSrgb,
    }
}

/// What the main camera draws into. It is also copied from, for those who get pictures.
fn picture(size: UVec2, format: TextureFormat) -> Image {
    use wgpu_types::{Extent3d, TextureDimension};
    let size = Extent3d {
        width: size.x.max(1),
        height: size.y.max(1),
        depth_or_array_layers: 1,
    };
    let mut image = Image::new_uninit(
        size,
        TextureDimension::D2,
        format,
        bevy::asset::RenderAssetUsages::default(),
    );
    image.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING
        | TextureUsages::COPY_DST
        | TextureUsages::COPY_SRC
        | TextureUsages::RENDER_ATTACHMENT;
    image
}

/// What something at the top level says about that itself, and whether it is on all screens
type On<'a> = (Option<&'a ViewProps>, bool);

/// Which pixels something at the top level is laid out in
pub(super) fn space(screens: &Screens, plane: &Plane, node: Option<&ByoNode>, on: On) -> Rect {
    if on.1 {
        return plane.rect();
    }
    let screen = screens.of(node);
    screen.map_or_else(|| plane.rect(), |s| left_for(s, node, on, plane.density))
}

/// What something at the top level has of its screen, in pixels that are drawn
fn left_for(screen: &Screen, node: Option<&ByoNode>, on: On, density: f32) -> Rect {
    let mut rect = screen.drawn(density);
    if !on.0.is_some_and(|v| v.whole_screen) && !screen.is_whole_for(node) {
        rect.max.y = (screen.rest().bottom() * f64::from(density)).round() as f32;
    }
    rect
}

/// PostUpdate system: Bevy has just said that what is at the top level has all that is drawn. It
/// only has its screen, or what is left of that above a keyboard.
pub fn fit_roots(
    screens: Res<Screens>,
    mut roots: Query<(
        &Propagate<ComputedUiTargetCamera>,
        &mut Propagate<ComputedUiRenderTargetInfo>,
        Option<&ByoNode>,
        (Option<&ViewProps>, Has<OnAllScreens>),
    )>,
) {
    let only = screens.main().filter(|main| main.inset.is_some());
    for (camera, mut info, node, on) in &mut roots {
        if camera.0.get() != screens.camera {
            continue;
        }
        let size = match (screens.plane(), only) {
            (Some(plane), _) => space(&screens, plane, node, on).size(),
            (None, Some(only)) if !on.1 => left_for(only, node, on, only.shown).size(),
            _ => continue,
        };
        // Bevy has no other way to do this.
        let info = &mut info.bypass_change_detection().0;
        let field = info.field_mut("physical_size");
        match field.and_then(|f| f.try_downcast_mut::<UVec2>()) {
            Some(field) => *field = size.as_uvec2().max(UVec2::ONE),
            None => unreachable!("Bevy's ComputedUiRenderTargetInfo has changed"),
        }
    }
}

/// Where Bevy has put what isn't on the main screen, and where it really is
#[derive(Resource, Default)]
pub struct Shifts(EntityHashMap<(Affine2, Affine2)>);

/// PostUpdate system: put everything back to where Bevy expects it, so that it only changes what has
/// moved.
pub fn unshift(shifts: Res<Shifts>, mut nodes: Query<&mut UiGlobalTransform>) {
    for (entity, (original, _)) in &shifts.0 {
        if let Ok(mut transform) = nodes.get_mut(*entity) {
            *transform.bypass_change_detection() = (*original).into();
        }
    }
}

/// PostUpdate system: move what is at the top level, with all that is in it, to its screen.
pub fn shift(
    screens: Res<Screens>,
    roots: Query<
        (
            Entity,
            &Propagate<ComputedUiTargetCamera>,
            Option<&ByoNode>,
            (Option<&ViewProps>, Has<OnAllScreens>),
        ),
        With<Node>,
    >,
    children: Query<&Children>,
    mut nodes: Query<&mut UiGlobalTransform>,
    mut shifts: ResMut<Shifts>,
) {
    let mut old = std::mem::take(&mut shifts.0);
    if let Some(plane) = screens.plane() {
        for (root, camera, node, on) in &roots {
            let by = space(&screens, plane, node, on).min;
            if camera.0.get() != screens.camera || by == Vec2::ZERO {
                continue;
            }
            for entity in std::iter::once(root).chain(children.iter_descendants(root)) {
                let Ok(mut transform) = nodes.get_mut(entity) else {
                    continue;
                };
                let original = Affine2::from(*transform);
                let mut new = original;
                new.translation += by;
                let is_still = old.remove(&entity).is_some_and(|(_, shown)| shown == new);
                match is_still {
                    true => *transform.bypass_change_detection() = new.into(),
                    false => *transform = new.into(),
                }
                shifts.0.insert(entity, (original, new));
            }
        }
    }
    for entity in old.into_keys() {
        // It has come to the main screen, which nobody else has noticed.
        if let Ok(mut transform) = nodes.get_mut(entity) {
            transform.set_changed();
        }
    }
}

/// How far the shadow of something can reach, in logical pixels
const SHADOW: f32 = 48.0;

/// PostUpdate system: what is on a phone isn't seen on the other screens, nor the other way around, although all of them are
/// in one picture. See [`Screens::region`].
///
/// Bevy has just said how everything else is clipped, and takes back what this says in the next frame. So it is only done
/// for what would be seen there, which is hardly anything.
pub fn clip_apart(
    screens: Res<Screens>,
    roots: Query<
        (
            Entity,
            &Propagate<ComputedUiTargetCamera>,
            Option<&ByoNode>,
            Has<OnAllScreens>,
        ),
        With<Node>,
    >,
    children: Query<&Children>,
    mut nodes: Query<(
        &ComputedNode,
        &UiGlobalTransform,
        Option<&mut CalculatedClip>,
    )>,
    mut commands: Commands,
) {
    let Some(plane) = screens.plane().filter(|_| screens.is_apart()) else {
        return;
    };
    let rect =
        |node: &ComputedNode, transform: &UiGlobalTransform| aabb(transform, node.size() / 2.0);
    for (root, camera, node, is_everywhere) in &roots {
        if camera.0.get() != screens.camera || is_everywhere {
            continue;
        }
        let Ok((computed, transform, _)) = nodes.get(root) else {
            continue;
        };
        let area = rect(computed, transform);
        let named = node.and_then(|n| n.screen.as_deref());
        // Windows only say where they are. What covers all screens belongs to none.
        let screen = named.and_then(|id| screens.get(id)).or_else(|| {
            let has = |s: &Screen| {
                let rect = s.drawn(plane.density).inflate(-1.0);
                area.contains(rect.min) && area.contains(rect.max)
            };
            let is_somewhere = !area.is_empty() && !screens.iter().all(has);
            let screen = screens.at(area.center() / plane.density);
            screen.filter(|_| is_somewhere)
        });
        let Some((left, right)) = screen.and_then(|s| screens.region(s)) else {
            continue;
        };
        let gap = byo::screens::GAP as f32 / 2.0;
        // Where the next screens begin, a bit earlier because of shadows
        let seen = [left - gap + SHADOW, right + gap - SHADOW].map(|x| x * plane.density);
        let clip = Rect::new(left, -BEYOND, right, BEYOND);
        let clip = Rect::from_corners(clip.min * plane.density, clip.max * plane.density);
        for entity in std::iter::once(root).chain(children.iter_descendants(root)) {
            let Ok((computed, transform, old)) = nodes.get_mut(entity) else {
                continue;
            };
            let area = rect(computed, transform);
            if area.min.x >= seen[0] && area.max.x <= seen[1] {
                continue;
            }
            match old {
                Some(mut old) => old.push_rect(clip, Affine2::IDENTITY),
                None => {
                    let mut new = CalculatedClip::default();
                    new.push_rect(clip, Affine2::IDENTITY);
                    commands.entity(entity).try_insert(new);
                }
            }
        }
    }
}

/// What the planes of a screen are in, in 3D space. These stay, as others would go with them.
#[derive(Component)]
pub(super) struct Anchor(String);

/// From the middle of the main screen to that of something else, in 3D space
fn away(main: &Screen, middle: Vec2, scale: f32) -> Vec3 {
    let by = middle - Vec2::new(main.width(), main.rest().height as f32) / 2.0;
    Vec3::new(by.x, -by.y, 0.0) * scale
}

/// PostUpdate system: put the planes of layers at the top level, and windows, on their screens.
#[allow(clippy::type_complexity)]
pub fn place_layers(
    screens: Res<Screens>,
    scale: Option<Res<WorldScale>>,
    objects: Query<(Entity, &ByoNode, Option<&LayerRender>, Has<Node>)>,
    parents: Query<&ChildOf>,
    mut anchors: Query<(Entity, &Anchor, &mut Transform)>,
    mut commands: Commands,
) {
    let (Some(main), Some(scale)) = (screens.main(), scale) else {
        return;
    };
    let place = |s: &Screen| {
        let corner = Vec2::new(s.place.x as f32, s.place.y as f32);
        let middle = corner + Vec2::new(s.width(), s.rest().height as f32) / 2.0;
        Transform::from_translation(away(main, middle, scale.0))
    };
    for (_, anchor, mut transform) in &mut anchors {
        if let Some(screen) = screens.get(&anchor.0) {
            transform.set_if_neq(place(screen));
        }
    }
    for (entity, node, layer, is_ui) in &objects {
        if node.parent.is_some() || is_ui {
            continue;
        }
        let of = layer.map_or(entity, |l| l.plane);
        let now = parents.get(of).ok().map(ChildOf::parent);
        let wanted = node.screen.as_deref().filter(|_| screens.all.len() > 1);
        match wanted
            .and_then(|id| screens.get(id))
            .filter(|s| s.id != main.id)
        {
            Some(screen) => {
                let anchor = anchors.iter().find(|(_, a, _)| a.0 == screen.id);
                let anchor = anchor.map(|(anchor, ..)| anchor).unwrap_or_else(|| {
                    let anchor = Anchor(screen.id.clone());
                    let anchor = (anchor, place(screen), Visibility::default());
                    commands.spawn(anchor).id()
                });
                if now != Some(anchor) {
                    commands.entity(of).insert(ChildOf(anchor));
                }
            }
            None if now.is_some_and(|p| anchors.contains(p)) => {
                commands.entity(of).remove::<ChildOf>();
            }
            None => {}
        }
    }
}

/// Places the camera so that a plane at Z=0 is as large as it says in logical pixels, with its
/// middle on that of the main screen. The height of all that is drawn is converted to meters with
/// [`WorldScale`], then `camera_z = (height_m / 2) / tan(fov / 2)`.
pub fn frame_layers(
    screens: Res<Screens>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut cameras: Query<(&mut Transform, &Projection), With<MainCamera>>,
    scale: Res<WorldScale>,
) {
    let Ok((transform, projection)) = cameras.single_mut() else {
        return;
    };
    let Projection::Perspective(persp) = projection else {
        return;
    };
    let (height, middle) = match (screens.plane(), screens.main()) {
        (Some(plane), Some(main)) => {
            let rect = plane.rect();
            let middle = rect.center() / plane.density;
            (rect.height() / plane.density, away(main, middle, scale.0))
        }
        (_, main) => match windows.single() {
            Ok(window) => {
                let middle = main.map_or(Vec3::ZERO, |main| {
                    let whole = Vec2::new(main.width(), main.height());
                    away(main, whole / 2.0, scale.0)
                });
                (window.height(), middle)
            }
            Err(_) => return,
        },
    };
    let height = height * scale.0;
    if height > 0.0 {
        let position = middle.with_z((height / 2.0) / (persp.fov / 2.0).tan());
        transform
            .map_unchanged(|t| &mut t.translation)
            .set_if_neq(position);
    }
}
