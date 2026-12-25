//! LayerProps — persistent Bevy component for BYO `layer` type.

use bevy::prelude::*;
use byo::{FromProps, ToProps};

use super::types::*;

/// Persistent component storing all BYO props for a `layer` entity.
///
/// At the top level or in a window, a layer is a plane in 3D space that its UI is
/// projected onto ([`LayerRender`](crate::render::layer::LayerRender)). Inside UI,
/// it is a node like a view, but drawn on its own
/// ([`NestedLayer`](crate::render::group::NestedLayer)). That takes its layout
/// from the same props as a view, so layers have `ViewProps` as well.
#[derive(Component, Debug, Default, Clone, FromProps, ToProps)]
pub struct LayerProps {
    pub class: Option<String>,
    pub format: Option<ByoTextureFormat>,
    pub width: Option<ByoVal>,
    pub height: Option<ByoVal>,
    pub order: Option<i32>,
    pub order_mode: Option<ByoOrderMode>,
    pub order_scale: Option<f32>,
    // 2D transforms (shared with views/windows)
    pub translate_x: Option<ByoVal>,
    pub translate_y: Option<ByoVal>,
    pub rotate: Option<ByoAngle>,
    pub scale: Option<f32>,
    pub scale_x: Option<f32>,
    pub scale_y: Option<f32>,
    // 3D-only transforms
    pub translate_z: Option<f32>,
    pub rotate_x: Option<ByoAngle>,
    pub rotate_y: Option<ByoAngle>,
    pub rotate_z: Option<ByoAngle>,
    pub scale_z: Option<f32>,
    // `preserve-3d`: layers in this one are in 3D space, too, instead of in its layout
    pub transform_style: Option<String>,
    // PBR material props
    pub base_color: Option<ByoColor>,
    pub emissive_color: Option<ByoColor>,
    pub emissive_exposure_weight: Option<f32>,
    pub perceptual_roughness: Option<f32>,
    pub metallic: Option<f32>,
    pub reflectance: Option<f32>,
    pub unlit: Option<bool>,
    pub alpha_mode: Option<ByoAlphaMode>,
    pub double_sided: Option<bool>,
    pub cull_mode: Option<ByoCullMode>,
    pub depth_bias: Option<f32>,
    pub fog_enabled: Option<bool>,
    // Transmission
    pub diffuse_transmission: Option<f32>,
    pub specular_transmission: Option<f32>,
    pub ior: Option<f32>,
    pub thickness: Option<f32>,
    pub attenuation_color: Option<ByoColor>,
    pub attenuation_distance: Option<f32>,
    // Clearcoat
    pub clearcoat: Option<f32>,
    pub clearcoat_perceptual_roughness: Option<f32>,
    // Anisotropy
    pub anisotropy_strength: Option<f32>,
    pub anisotropy_rotation: Option<f32>,
    // Input events
    pub events: Option<String>,
    pub pointer_events: Option<ByoPointerEvents>,
    // Transition
    pub transition: Option<String>,
}
