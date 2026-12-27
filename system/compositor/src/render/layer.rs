//! Layer render pipeline — render texture + Camera2d + 3D textured plane.

use crate::components::LayerPlane;
use crate::plugin::WorldScale;
use crate::props::layer::LayerProps;
use crate::props::types::{ByoTextureFormat, ByoVal};
use crate::scale::Scale;
use crate::style::tailwind::TransformStyle;
use bevy::asset::RenderAssetUsages;
use bevy::camera::{Hdr, ImageRenderTarget, RenderTarget};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::world::DeferredWorld;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureUsages};

/// Tracks the render pipeline entities for a layer. They go away with it, and
/// with them the texture and everything in the layer.
#[derive(Component)]
#[component(on_remove = despawn_layer_render)]
#[allow(dead_code)]
pub struct LayerRender {
    /// Handle to the render texture.
    pub image: Handle<Image>,
    /// The Camera2d entity that renders UI to the texture.
    pub camera: Entity,
    /// The UI root entity (with UiTargetCamera) — views are parented here.
    pub ui_root: Entity,
    /// The 3D plane entity displaying the texture.
    pub plane: Entity,
    /// Current logical width (for resize detection).
    pub width: u32,
    /// Current logical height (for resize detection).
    pub height: u32,
    /// Texture format (needed for resize re-creation).
    pub format: ByoTextureFormat,
    /// How many pixels are drawn for a logical one.
    pub scale_factor: f32,
}

impl LayerRender {
    /// What its camera draws into
    pub fn target(&self) -> RenderTarget {
        RenderTarget::Image(ImageRenderTarget {
            handle: self.image.clone(),
            scale_factor: self.scale_factor,
        })
    }
}

fn despawn_layer_render(mut world: DeferredWorld, context: HookContext) {
    let Some(render) = world.get::<LayerRender>(context.entity) else {
        return;
    };
    let entities = [render.camera, render.ui_root, render.plane];
    let mut commands = world.commands();
    for entity in entities {
        commands.entity(entity).try_despawn();
    }
}

/// Largest side of a texture in physical pixels that every GPU we support has.
/// Going over it is a fatal error in wgpu.
pub const MAX_TEXTURE_SIZE: u32 = 8192;

/// Limit a layer's logical size to what can be a texture: at least a pixel, and
/// at most [`MAX_TEXTURE_SIZE`] physical pixels.
fn usable_size(size: u32, scale_factor: f32) -> u32 {
    let max = (MAX_TEXTURE_SIZE as f32 / scale_factor.max(1.0)) as u32;
    size.clamp(1, max.max(1))
}

/// An empty texture for a layer, at physical pixel resolution for HiDPI.
fn layer_texture(width: u32, height: u32, scale_factor: f32, format: &ByoTextureFormat) -> Image {
    let physical = |size: u32| ((size as f32 * scale_factor) as u32).clamp(1, MAX_TEXTURE_SIZE);
    let mut image = Image::new_uninit(
        Extent3d {
            width: physical(width),
            height: physical(height),
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        format.to_wgpu(),
        RenderAssetUsages::default(),
    );
    image.texture_descriptor.usage =
        TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT;
    image
}

/// The logical size that a layer should have. Only pixels make sense for it.
pub fn layer_size(props: &LayerProps, class: &TransformStyle) -> (u32, u32) {
    let size = |prop: &Option<ByoVal>, class: &Option<ByoVal>, default: u32| match prop
        .as_ref()
        .or(class.as_ref())
    {
        Some(ByoVal(Val::Px(px))) => *px as u32,
        _ => default,
    };
    (
        size(&props.width, &class.width, 1280),
        size(&props.height, &class.height, 720),
    )
}

/// The material of a layer that has no props for it.
pub fn layer_material(texture: Handle<Image>) -> StandardMaterial {
    StandardMaterial {
        base_color_texture: Some(texture),
        unlit: true,
        double_sided: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    }
}

/// Creates the render pipeline for a layer and returns the LayerRender component.
///
/// `width` and `height` are logical pixel dimensions. The render texture is created
/// at physical resolution (`width * scale_factor` x `height * scale_factor`) for
/// HiDPI crispness. The 3D plane uses logical dimensions to match the Camera3d's
/// ScalingMode::WindowSize coordinate space.
pub fn spawn_layer_render(world: &mut World, props: &LayerProps) -> LayerRender {
    let scale_factor = world.resource::<Scale>().drawn;
    let world_scale = world.resource::<WorldScale>().0;

    let class = TransformStyle::from_class(props.class.as_deref());
    let (width, height) = layer_size(props, &class);
    let width = usable_size(width, scale_factor);
    let height = usable_size(height, scale_factor);
    let format = props.format.clone().or(class.format).unwrap_or_default();

    // 1. Create render texture.
    let image = world.resource_mut::<Assets<Image>>().add(layer_texture(
        width,
        height,
        scale_factor,
        &format,
    ));

    // 2. Spawn Camera2d targeting the render texture.
    //    order: -1 ensures layer cameras render before main cameras.
    //    ImageRenderTarget.scale_factor tells Bevy's UI system the DPI scale
    //    so layout happens in logical pixels while rendering at physical resolution.
    let mut camera = world.spawn((
        Camera2d,
        // The main camera does it, if at all. Here it would limit HDR layers.
        Tonemapping::None,
        DebandDither::Disabled,
        Camera {
            order: -1,
            clear_color: ClearColorConfig::Custom(Color::NONE),
            ..default()
        },
        RenderTarget::Image(ImageRenderTarget {
            handle: image.clone(),
            scale_factor,
        }),
    ));
    if format.is_hdr() {
        camera.insert(Hdr);
    }
    let camera = camera.id();

    // 3. Spawn UI root node targeting this camera
    let ui_root = world
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                min_width: Val::ZERO,
                min_height: Val::ZERO,
                ..default()
            },
            UiTargetCamera(camera),
        ))
        .id();

    // 4. Spawn 3D plane with the render texture as material.
    //    Plane uses world-scaled dimensions — logical pixels converted to meters
    //    via world_scale so Camera3d's perspective projection maps 1:1 at Z=0.
    //    `reconcile_layers` places it.
    let half = Vec2::new(width as f32 / 2.0, height as f32 / 2.0) * world_scale;
    let mesh = world
        .resource_mut::<Assets<Mesh>>()
        .add(Plane3d::new(Vec3::Z, half));
    let material = world
        .resource_mut::<Assets<StandardMaterial>>()
        .add(layer_material(image.clone()));
    let plane = world
        .spawn((
            LayerPlane,
            Mesh3d(mesh),
            MeshMaterial3d(material),
            Transform::default(),
        ))
        .id();

    LayerRender {
        image,
        camera,
        ui_root,
        plane,
        width,
        height,
        format,
        scale_factor,
    }
}

/// Resize a layer's render texture and 3D plane mesh in place.
/// Keeps the same asset handles so Camera and Material auto-update.
#[allow(clippy::too_many_arguments)]
pub fn resize_layer_render(
    render: &mut LayerRender,
    new_width: u32,
    new_height: u32,
    scale_factor: f32,
    world_scale: f32,
    images: &mut Assets<Image>,
    meshes: &mut Assets<Mesh>,
    mesh_handles: &Query<&Mesh3d, With<LayerPlane>>,
) {
    let new_width = usable_size(new_width, scale_factor);
    let new_height = usable_size(new_height, scale_factor);
    let has_same_scale = render.scale_factor == scale_factor;
    if render.width == new_width && render.height == new_height && has_same_scale {
        return;
    }

    // 1. Resize the render texture (same handle, replace contents).
    if let Some(mut image) = images.get_mut(&render.image) {
        *image = layer_texture(new_width, new_height, scale_factor, &render.format);
    }

    // 2. Resize the 3D plane mesh (same handle, replace contents).
    let half = Vec2::new(new_width as f32 / 2.0, new_height as f32 / 2.0) * world_scale;
    if let Ok(mesh3d) = mesh_handles.get(render.plane)
        && let Some(mut mesh) = meshes.get_mut(&mesh3d.0)
    {
        *mesh = Plane3d::new(Vec3::Z, half).mesh().build();
    }

    render.width = new_width;
    render.height = new_height;
    render.scale_factor = scale_factor;
}
