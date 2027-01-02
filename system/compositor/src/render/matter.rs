//! Draws [`MatterLook`]: clay, parchment, metal and so on, with their own outlines. See `THEMES.md`.
//!
//! It is one quad for each. The grain is a texture that is calculated once and then shared by all that are made of the same,
//! each of which begins somewhere else in it, so that buttons next to each other don't look like copies.

#[cfg(feature = "gpu")]
use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    render::render_resource::*,
    shader::ShaderRef,
    ui_render::prelude::{UiMaterial, UiMaterialKey},
};
use bevy::{platform::collections::HashMap, prelude::*};
#[cfg(feature = "gpu")]
use byo_raster::matter::TILE;
use byo_raster::matter::{Grain, MOST_RINGS, MOST_STOPS, Matter, Outline, TILE_SIZE};

use crate::gpu::MaterialNode;
use crate::style::matter::MatterLook;

#[cfg_attr(feature = "gpu", derive(AsBindGroup))]
#[derive(Asset, TypePath, Clone, Debug)]
pub struct MatterMaterial {
    #[cfg_attr(feature = "gpu", uniform(0))]
    params: Params,
    #[cfg_attr(feature = "gpu", texture(1), sampler(2))]
    #[cfg_attr(not(feature = "gpu"), allow(dead_code))]
    tile: Handle<Image>,
    grain: Grain,
}

/// The same as in `matter.wgsl`. Lengths are in physical pixels.
#[cfg_attr(feature = "gpu", derive(ShaderType))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// sRGB, as gradients are mixed in CSS
    fill: [Vec4; 2],
    /// Two for each: of the top and left, and of the bottom and right
    rings: [Vec4; 2 * MOST_RINGS],
    ramp: [Vec4; MOST_STOPS],
    /// Where in the tile it begins, in logical pixels
    start: Vec2,
    height: f32,
    strength: f32,
    unit: f32,
    scale: f32,
    gloss: f32,
    ring_count: u32,
    /// The number of the [`Outline`], and 16 for what has no grain, 32 for parchment, 64 for what is warm
    kind: u32,
    stop_count: u32,
    /// As in [`Matter`]
    ramped: u32,
    power: f32,
}

const NO_GRAIN: u32 = 16;
const BURNT: u32 = 32;
const WARM: u32 = 64;

#[cfg(feature = "gpu")]
impl UiMaterial for MatterMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://byo_compositor/render/matter.wgsl".into()
    }

    fn specialize(descriptor: &mut RenderPipelineDescriptor, _: UiMaterialKey<Self>) {
        let targets = descriptor.fragment.iter_mut().flat_map(|f| &mut f.targets);
        for target in targets.flatten() {
            target.blend = Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        }
    }
}

const OUTLINES: [Outline; 5] = [
    Outline::Round,
    Outline::Cut,
    Outline::Steps,
    Outline::Rough,
    Outline::Slab,
];

impl MatterMaterial {
    /// The same for [`crate::software`]
    pub fn drawn(&self, shape: byo_raster::RoundBox) -> Matter {
        let p = &self.params;
        let rings = p.rings.as_chunks::<2>().0.iter().map(|[a, b]| (*a, *b));
        Matter {
            shape,
            grain: self.grain,
            outline: OUTLINES
                .get((p.kind & 15) as usize)
                .copied()
                .unwrap_or_default(),
            height: p.height,
            strength: p.strength,
            unit: p.unit,
            scale: p.scale,
            start: p.start,
            fill: p.fill,
            rings: rings.take(p.ring_count as usize).collect(),
            ramp: p.ramp.into_iter().take(p.stop_count as usize).collect(),
            ramped: p.ramped,
            power: p.power,
        }
    }
}

impl Params {
    fn new(look: &MatterLook, scale: f32, place: u32) -> Self {
        let color = |c: Color| c.to_srgba().to_vec4();
        let mut rings = [Vec4::ZERO; 2 * MOST_RINGS];
        let colors = look.rings.iter().flat_map(|r| [r.0, r.1]);
        for (to, from) in rings.iter_mut().zip(colors) {
            *to = color(from);
        }
        let mut ramp = [Vec4::ZERO; MOST_STOPS];
        for (to, from) in ramp.iter_mut().zip(&look.ramp) {
            *to = color(*from);
        }
        let outline = OUTLINES.iter().position(|o| *o == look.outline);
        let is_plain =
            look.grain == Grain::Plain && !matches!(look.outline, Outline::Rough | Outline::Slab);
        // Only where one can see it, as the others can share a material then
        let place = if is_plain { 0 } else { place % PLACES };
        // Steps that are far apart, so neighbors don't have the same next to each other
        let along = |by: f32| {
            (place as f32 * by * TILE_SIZE)
                .rem_euclid(TILE_SIZE)
                .round()
        };
        Self {
            fill: look.fill.map(color),
            rings,
            ramp,
            stop_count: look.ramp.len().min(MOST_STOPS) as u32,
            ramped: look.ramped,
            power: look.power,
            start: Vec2::new(along(0.618), along(0.382)),
            height: look.height * scale,
            strength: look.strength,
            unit: (look.unit * scale).round().max(1.0),
            scale,
            gloss: look.grain.gloss(),
            ring_count: look.rings.len().min(MOST_RINGS) as u32,
            kind: outline.unwrap_or_default() as u32
                | if is_plain { NO_GRAIN } else { 0 }
                | if look.grain.is_warm() { WARM } else { 0 }
                | if look.grain == Grain::Parchment {
                    BURNT
                } else {
                    0
                },
        }
    }
}

/// So many places there are in a tile where something can begin.
const PLACES: u32 = 16;

/// As in `edges.rs`
const MOST_SHARED: usize = 512;

#[cfg(feature = "gpu")]
fn tile(grain: Grain) -> Image {
    let size = Extent3d {
        width: TILE as u32,
        height: TILE as u32,
        depth_or_array_layers: 1,
    };
    let mut image = Image::new(
        size,
        TextureDimension::D2,
        grain.tile().as_flattened().to_vec(),
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

/// PostUpdate system: give those that are made of something a material that draws them.
#[allow(clippy::type_complexity)]
pub fn draw_matters(
    nodes: Query<(
        Entity,
        &MatterLook,
        &ComputedNode,
        Option<&MaterialNode<MatterMaterial>>,
    )>,
    mut materials: ResMut<Assets<MatterMaterial>>,
    #[cfg(feature = "gpu")] mut images: ResMut<Assets<Image>>,
    mut tiles: Local<HashMap<Grain, Handle<Image>>>,
    mut shared: Local<Vec<(Params, Grain, Handle<MatterMaterial>)>>,
    mut commands: Commands,
) {
    for (entity, look, node, old) in &nodes {
        let params = Params::new(look, node.inverse_scale_factor.recip(), entity.index_u32());
        let shown = old.and_then(|old| materials.get(&old.0));
        if shown.is_some_and(|m| m.params == params && m.grain == look.grain) {
            continue;
        }
        let same = |(p, g, _): &&(Params, Grain, _)| *p == params && *g == look.grain;
        let material = shared.iter().find(same).map(|(.., m)| m.clone());
        let material = material.unwrap_or_else(|| {
            if shared.len() >= MOST_SHARED {
                shared.clear();
            }
            let tile = tiles.entry(look.grain).or_insert_with(|| {
                #[cfg(feature = "gpu")]
                return images.add(tile(look.grain));
                #[cfg(not(feature = "gpu"))]
                return Handle::default();
            });
            let material = materials.add(MatterMaterial {
                params,
                tile: tile.clone(),
                grain: look.grain,
            });
            shared.push((params, look.grain, material.clone()));
            material
        });
        commands.entity(entity).insert(MaterialNode(material));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::matter::parse;

    #[test]
    fn lines_are_whole_pixels() {
        let look = parse("steps x2, red, white black").unwrap();
        for (scale, unit) in [(1.0, 2.0), (1.25, 3.0), (2.0, 4.0), (0.2, 1.0)] {
            assert_eq!(Params::new(&look, scale, 0).unit, unit, "{scale}");
        }
    }

    #[test]
    fn only_grain_is_elsewhere() {
        let plain = parse("cut, red").unwrap();
        assert_eq!(Params::new(&plain, 1.0, 3), Params::new(&plain, 1.0, 4));
        let clay = parse("clay, red").unwrap();
        assert_ne!(Params::new(&clay, 1.0, 3), Params::new(&clay, 1.0, 4));
    }

    #[test]
    fn both_renderers_get_the_same() {
        let look = parse("parchment rough -2px 50%, red blue, white black").unwrap();
        let material = MatterMaterial {
            params: Params::new(&look, 2.0, 5),
            tile: Handle::default(),
            grain: look.grain,
        };
        let drawn = material.drawn(Default::default());
        assert_eq!((drawn.grain, drawn.outline), (look.grain, look.outline));
        assert_eq!((drawn.height, drawn.strength), (-4.0, 0.5));
        assert_eq!(drawn.rings, [(Vec4::ONE, Vec4::W)]);
    }
}
