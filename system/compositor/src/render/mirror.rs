//! `background-image="$view(id)"`: a view that shows what another one looks like, live and as large as it
//! fits, such as a window in the dock. See “Pictures of views” in `LAYERS.md`.
//!
//! What is shown gets a [`Group`], as if it had an effect, so there is a texture that has only that. Once
//! the camera of the group is done, [`draw`] makes that smaller, into an image that belongs to the view that
//! shows it. So each pixel is the average of all that it covers, and if the other view isn't drawn any more,
//! the last picture stays. Without anyone who shows it, there is no such group, and nothing to do.
//!
//! A `screen-copy` of a view gets the same, only that nothing here shows its image: `screens/output.rs` reads it.

use std::collections::HashSet;

use bevy::prelude::*;
use bevy::render::Extract;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::sync_world::{MainEntity, MainEntityHashMap};
use bevy::render::texture::GpuImage;
use bevy::render::view::{ExtractedView, ViewTarget};
use bevy::ui::UiGlobalTransform;

use super::backdrop::{ReduceParams, ReducePipeline};
use super::detail::{Drawing, Raster};
use super::group::{Group, aabb, resize, texture};
use super::layer::MAX_TEXTURE_SIZE;
use crate::capture::{Secrets, uncovered};
use crate::events::seat::relative_to;
use crate::hdr::Limit;
use crate::id_map::IdMap;
use crate::props::view::ViewProps;
use crate::screens::CopyProps;
use crate::tree::{ByoNode, Retired};

const FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

/// On what is shown by another view. Also what isn't on the screen is drawn then.
#[derive(Component)]
pub struct Mirrored;

/// On a view that shows another one, or a `screen-copy` of one
#[derive(Component)]
pub struct Mirror {
    target: Entity,
    pub image: Handle<Image>,
    cut: Option<Cut>,
}

impl Mirror {
    /// Who draws what it shows, if that is known
    pub fn camera(&self) -> Option<Entity> {
        self.cut.as_ref().map(|cut| cut.camera)
    }

    /// The same for [`crate::software`]: which pixels of the drawing become one of the image, how large that is, and the
    /// parts of it that something is in
    pub fn reduction(&self) -> Option<(Vec2, f32, UVec2, &[URect])> {
        let cut = self.cut.as_ref()?;
        Some((cut.fit.offset, cut.fit.ratio, cut.size, &cut.parts))
    }

    pub fn target(&self) -> Entity {
        self.target
    }

    /// How large the image is, and what is left out in it, if it has anything
    pub fn picture(&self) -> Option<(UVec2, &[Rect])> {
        let cut = self.cut.as_ref()?;
        Some((cut.size, &cut.hidden))
    }
}

/// What of a drawing goes where in the image
#[derive(Clone, Debug, PartialEq)]
struct Cut {
    /// Who draws it
    camera: Entity,
    fit: Fit,
    size: UVec2,
    /// The parts of the image that something is drawn in, as passwords aren't
    parts: Vec<URect>,
    /// Where these would be
    hidden: Vec<Rect>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Fit {
    /// Where it is in the image
    at: Rect,
    /// How much smaller it is there than in the window
    scale: f32,
    /// Where the first pixel of the image begins in the drawing, and how many of that become one
    offset: Vec2,
    ratio: f32,
}

/// Something at `node` in the window, in the middle of an image, and all of it. It doesn't get larger than its
/// `natural` size.
fn fit(size: Vec2, node: Rect, natural: Vec2, drawn: &Raster) -> Option<Fit> {
    if node.is_empty() || size.min_element() < 1.0 {
        return None;
    }
    let most = natural.x.max(node.width()) / node.width();
    let scale = (size / node.size()).min_element().min(most);
    let shown = (node.size() * scale).round().clamp(Vec2::ONE, size);
    let min = ((size - shown) / 2.0).floor();
    let ratio = drawn.density / scale;
    Some(Fit {
        at: Rect::from_corners(min, min + shown),
        scale,
        offset: (node.min - drawn.min) * drawn.density - min * ratio,
        ratio,
    })
}

/// Where `secrets` are in the image, which are places in the window
fn hidden(fit: &Fit, node: Rect, secrets: &[Rect]) -> Vec<Rect> {
    let inside = |rect: &Rect| {
        let place = |at: Vec2| (at - node.min) * fit.scale + fit.at.min;
        Rect::from_corners(place(rect.min).floor(), place(rect.max).ceil()).intersect(fit.at)
    };
    let all = secrets.iter().map(inside);
    all.filter(|rect| !rect.is_empty()).collect()
}

/// The parts of the image that have nothing of that
fn parts(fit: &Fit, hidden: &[Rect]) -> Vec<URect> {
    let left = uncovered(fit.at, hidden.iter().copied());
    left.iter().map(Rect::as_urect).collect()
}

/// An image that others can read, for a `screen-copy`
fn let_read(images: &mut Assets<Image>, image: &Handle<Image>) {
    if let Some(mut image) = images.get_mut(image) {
        image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    }
}

/// PostUpdate system: find out who shows what.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn find(
    mut commands: Commands,
    viewers: Query<(Entity, &ViewProps, Option<&Mirror>), (With<Node>, Without<Retired>)>,
    copies: Query<(Entity, &ByoNode, &CopyProps, Option<&Mirror>), Without<ViewProps>>,
    marked: Query<Entity, With<Mirrored>>,
    views: Query<(), (With<ViewProps>, With<Node>)>,
    parents: Query<&ChildOf>,
    ids: Res<IdMap>,
    mut images: ResMut<Assets<Image>>,
) {
    let mut wanted = HashSet::new();
    let viewers = viewers.iter().map(|(entity, props, mirror)| {
        let target = shown_by(props).and_then(|id| ids.get_entity(id));
        (entity, target, mirror)
    });
    let copies = copies.iter().map(|(entity, node, props, mirror)| {
        let of = props.of.as_deref().unwrap_or_default();
        let id = relative_to(node.id.as_deref().unwrap_or_default(), of);
        (entity, ids.get_entity(&id), mirror)
    });
    for (entity, target, mirror) in viewers.chain(copies) {
        let target = target
            .filter(|t| views.contains(*t))
            // It would be in itself.
            .filter(|t| *t != entity && !parents.iter_ancestors(entity).any(|e| e == *t));
        let Some(target) = target else {
            if mirror.is_some() {
                commands.entity(entity).remove::<Mirror>();
            }
            continue;
        };
        wanted.insert(target);
        if mirror.is_none_or(|m| m.target != target) {
            commands.entity(entity).insert(Mirror {
                target,
                image: images.add(texture(UVec2::ONE, FORMAT)),
                cut: None,
            });
        }
    }
    for entity in &marked {
        if !wanted.remove(&entity) {
            commands.entity(entity).remove::<Mirrored>();
        }
    }
    for entity in wanted {
        commands.entity(entity).insert(Mirrored);
    }
}

/// The ID in `$view(id)`
fn shown_by(props: &ViewProps) -> Option<&str> {
    let refs = byo::vars::scan(props.background_image.as_deref()?);
    let view = refs.into_iter().find(|r| r.name == "view")?;
    Some(view.args.trim())
}

/// PostUpdate system: find out where that is in what is drawn. This runs after groups have their places.
pub fn arrange(
    // A `screen-copy` has no size of its own.
    mut viewers: Query<(Option<&ComputedNode>, &mut Mirror), Without<Retired>>,
    targets: Query<(&ComputedNode, &UiGlobalTransform, &Group)>,
    cameras: Query<(&Camera, &Drawing)>,
    secrets: Secrets,
    mut images: ResMut<Assets<Image>>,
) {
    for (viewer, mut mirror) in &mut viewers {
        let Ok((node, transform, group)) = targets.get(mirror.target) else {
            continue;
        };
        let Ok((camera, drawing)) = cameras.get(group.camera) else {
            continue;
        };
        let size = viewer.map_or(node.size, |viewer| viewer.size);
        let size = size.round().min(Vec2::splat(MAX_TEXTURE_SIZE as f32));
        let place = aabb(transform, node.size / 2.0);
        let fit = fit(size, place, node.size, &drawing.drawn);
        // The last picture stays if it isn't drawn.
        let Some(fit) = fit.filter(|_| camera.is_active) else {
            continue;
        };
        let hidden = hidden(&fit, place, &secrets.rects(Some(mirror.target)));
        let cut = Cut {
            camera: group.camera,
            fit,
            size: size.as_uvec2(),
            parts: parts(&fit, &hidden),
            hidden,
        };
        // There is nothing in a new one yet.
        let is_other = resize(&mut images, &mirror.image, size.as_uvec2(), FORMAT);
        if viewer.is_none() && (is_other || mirror.cut.is_none()) {
            let_read(&mut images, &mirror.image);
        }
        if is_other || mirror.cut.as_ref() != Some(&cut) {
            mirror.cut = Some(cut);
        }
    }
}

// -- In the render world -----------------------------------------------------------------------

/// The pictures to make of what groups draw, by camera
#[derive(Resource, Default)]
pub struct Mirrors {
    by_camera: MainEntityHashMap<Vec<Picture>>,
    /// As in [`ReduceParams`]. These pictures can't have anything that is brighter than white.
    most: f32,
}

struct Picture {
    image: AssetId<Image>,
    cut: Cut,
    uniform: Option<Buffer>,
    pipeline: Option<CachedRenderPipelineId>,
}

pub fn extract(
    mut mirrors: ResMut<Mirrors>,
    viewers: Extract<Query<&Mirror, Without<Retired>>>,
    limit: Extract<Option<Res<Limit>>>,
) {
    let is_hdr = limit.as_ref().is_some_and(|limit| limit.0.is_some());
    mirrors.most = if is_hdr { 1.0 } else { 0.0 };
    mirrors.by_camera.clear();
    for mirror in &viewers {
        let Some(cut) = mirror.cut.clone() else {
            continue;
        };
        let pictures = mirrors
            .by_camera
            .entry(MainEntity::from(cut.camera))
            .or_default();
        pictures.push(Picture {
            image: mirror.image.id(),
            cut,
            uniform: None,
            pipeline: None,
        });
    }
}

pub(super) fn prepare(
    mut mirrors: ResMut<Mirrors>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    cache: Res<PipelineCache>,
    reduce: Res<ReducePipeline>,
    mut pipelines: ResMut<SpecializedRenderPipelines<ReducePipeline>>,
) {
    let most = mirrors.most;
    for picture in mirrors.by_camera.values_mut().flatten() {
        let mut buffer = UniformBuffer::from(ReduceParams {
            offset: picture.cut.fit.offset,
            ratio: picture.cut.fit.ratio,
            is_straight: 1.0,
            most,
        });
        buffer.write_buffer(&device, &queue);
        picture.uniform = buffer.buffer().cloned();
        picture.pipeline = Some(pipelines.specialize(&cache, &reduce, FORMAT));
    }
}

/// Make the pictures of what a camera has just drawn.
pub(super) fn draw(
    view: ViewQuery<(&ExtractedView, &ViewTarget)>,
    mirrors: Res<Mirrors>,
    images: Res<RenderAssets<GpuImage>>,
    reduce: Res<ReducePipeline>,
    pipelines: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let (view, target) = view.into_inner();
    let Some(pictures) = mirrors
        .by_camera
        .get(&view.retained_view_entity.main_entity)
    else {
        return;
    };
    for picture in pictures {
        let pipeline = picture.pipeline;
        let pipeline = pipeline.and_then(|id| pipelines.get_render_pipeline(id));
        let (Some(pipeline), Some(image), Some(uniform)) =
            (pipeline, images.get(picture.image), &picture.uniform)
        else {
            continue;
        };
        let bind_group = ctx.render_device().create_bind_group(
            "byo_mirror",
            &pipelines.get_bind_group_layout(&reduce.layout),
            &BindGroupEntries::sequential((
                target.main_texture_view(),
                uniform.as_entire_binding(),
            )),
        );
        let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some("byo_mirror"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &image.texture_view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations::default(),
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_render_pipeline(pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        let size = UVec2::new(image.texture.width(), image.texture.height());
        for part in &picture.cut.parts {
            let part = part.intersect(URect::from_corners(UVec2::ZERO, size));
            if !part.is_empty() {
                pass.set_scissor_rect(part.min.x, part.min.y, part.width(), part.height());
                pass.draw(0..3, 0..1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(density: f32) -> Raster {
        Raster {
            min: Vec2::new(90.0, 40.0),
            size: UVec2::splat(2048),
            density,
        }
    }

    #[test]
    fn all_of_it_is_in_the_middle() {
        let node = Rect::new(100.0, 50.0, 900.0, 450.0);
        let fit = fit(Vec2::new(200.0, 150.0), node, node.size(), &window(1.0)).unwrap();
        assert_eq!(fit.at, Rect::new(0.0, 25.0, 200.0, 125.0));
        assert_eq!((fit.scale, fit.ratio), (0.25, 4.0));
        // The first pixel of the window is the first one of its place.
        assert_eq!(fit.offset + fit.at.min * fit.ratio, Vec2::new(10.0, 10.0));
    }

    #[test]
    fn nothing_gets_larger_than_it_is() {
        let node = Rect::new(100.0, 50.0, 160.0, 90.0);
        let size = Vec2::new(200.0, 140.0);
        let small = fit(size, node, node.size(), &window(1.0)).unwrap();
        assert_eq!((small.scale, small.at.size()), (1.0, node.size()));
        // In the dock it is smaller than it is.
        let docked = fit(size, node, node.size() * 10.0, &window(5.0)).unwrap();
        assert_eq!((docked.scale, docked.ratio), (200.0 / 60.0, 1.5));
        assert!(fit(size, Rect::EMPTY, Vec2::ONE, &window(1.0)).is_none());
        assert!(fit(Vec2::ZERO, node, node.size(), &window(1.0)).is_none());
    }

    #[test]
    fn passwords_arent_in_it() {
        let node = Rect::new(100.0, 50.0, 900.0, 450.0);
        let fit = fit(Vec2::new(200.0, 100.0), node, node.size(), &window(1.0)).unwrap();
        assert_eq!(parts(&fit, &[]), [URect::new(0, 0, 200, 100)]);
        let field = Rect::new(300.0, 90.0, 501.0, 130.0);
        // Another one is outside.
        let away = Rect::new(0.0, 0.0, 90.0, 40.0);
        let places = hidden(&fit, node, &[field, away]);
        assert_eq!(places, [Rect::new(50.0, 10.0, 101.0, 20.0)]);
        let shown = parts(&fit, &places);
        let hidden = places[0].as_urect();
        assert!(!shown.is_empty());
        assert!(shown.iter().all(|p| p.intersect(hidden).is_empty()));
        let area = |r: &URect| r.width() * r.height();
        let all: u32 = shown.iter().map(area).sum();
        assert_eq!(all + area(&hidden), 200 * 100);
    }
}
