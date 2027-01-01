//! Stand-ins for what others use of Bevy's renderer, if the compositor is built without it (see `MEMORY.md`). They
//! only say what there is to draw, which [`crate::software`] does.

use bevy::camera::RenderTarget;
use bevy::ecs::query::Has;
use bevy::prelude::*;
use bevy::window::WindowRef;
use wgpu_types::Face;

/// What draws a node in a way of its own
pub trait UiMaterial: Asset {}

impl<M: Asset> UiMaterial for M {}

/// A node that is drawn that way
#[derive(Component, Clone, Debug, Deref, DerefMut, PartialEq)]
#[require(Node)]
pub struct MaterialNode<M: UiMaterial>(pub Handle<M>);

/// What a plane in space looks like
#[derive(Component, Clone, Debug, Deref, DerefMut)]
pub struct MeshMaterial3d<M: Asset>(pub Handle<M>);

/// Nothing glows here.
#[derive(Component)]
pub struct Bloom;

pub type HasBloom = Has<Bloom>;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AlphaMode {
    #[default]
    Opaque,
    Blend,
    Premultiplied,
    Add,
    Multiply,
}

/// What props say about a plane. Only few of them make a difference, but all can be told apart and change smoothly.
#[derive(Asset, TypePath, Clone, Debug, PartialEq)]
pub struct StandardMaterial {
    pub base_color: Color,
    pub base_color_texture: Option<Handle<Image>>,
    pub emissive: LinearRgba,
    pub emissive_exposure_weight: f32,
    pub perceptual_roughness: f32,
    pub metallic: f32,
    pub reflectance: f32,
    pub diffuse_transmission: f32,
    pub specular_transmission: f32,
    pub thickness: f32,
    pub ior: f32,
    pub attenuation_distance: f32,
    pub attenuation_color: Color,
    pub clearcoat: f32,
    pub clearcoat_perceptual_roughness: f32,
    pub anisotropy_strength: f32,
    pub anisotropy_rotation: f32,
    pub double_sided: bool,
    pub cull_mode: Option<Face>,
    pub unlit: bool,
    pub fog_enabled: bool,
    pub alpha_mode: AlphaMode,
    pub depth_bias: f32,
}

impl Default for StandardMaterial {
    /// The same as in Bevy
    fn default() -> Self {
        Self {
            base_color: Color::WHITE,
            base_color_texture: None,
            emissive: LinearRgba::BLACK,
            emissive_exposure_weight: 0.0,
            perceptual_roughness: 0.5,
            metallic: 0.0,
            reflectance: 0.5,
            diffuse_transmission: 0.0,
            specular_transmission: 0.0,
            thickness: 0.0,
            ior: 1.5,
            attenuation_distance: f32::INFINITY,
            attenuation_color: Color::WHITE,
            clearcoat: 0.0,
            clearcoat_perceptual_roughness: 0.5,
            anisotropy_strength: 0.0,
            anisotropy_rotation: 0.0,
            double_sided: false,
            cull_mode: Some(Face::Back),
            unlit: false,
            fog_enabled: true,
            alpha_mode: AlphaMode::Opaque,
            depth_bias: 0.0,
        }
    }
}

/// Someone wants the pixels of this.
#[derive(Component, Debug)]
pub struct Screenshot(pub RenderTarget);

impl Screenshot {
    pub fn primary_window() -> Self {
        Self(RenderTarget::Window(WindowRef::Primary))
    }

    pub fn image(image: Handle<Image>) -> Self {
        Self(RenderTarget::Image(image.into()))
    }
}

/// Here they are.
#[derive(EntityEvent, Debug)]
pub struct ScreenshotCaptured {
    pub entity: Entity,
    pub image: Image,
}

/// Other renderers take a while for a picture, and say with these how far they are.
#[derive(Component)]
pub struct Capturing;

#[derive(Component)]
pub struct Captured;

/// Colors are always exact here.
pub fn exact_colors() -> impl Bundle {}

pub fn only_ui() -> impl Bundle {}

/// There is never one of these, so nobody can call what comes after it.
#[derive(Resource)]
pub enum RenderDevice {}

pub fn max_texture_size(device: &RenderDevice) -> u32 {
    match *device {}
}

pub fn can_be_atop(device: &RenderDevice) -> bool {
    match *device {}
}

pub fn poll(device: &RenderDevice) {
    match *device {}
}
