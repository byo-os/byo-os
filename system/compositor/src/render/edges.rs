//! Draws [`Edges`]: hard lines around a node, and a pattern in it. See `THEMES.md`.
//!
//! All of it is one quad over the background, below text. A line is as wide as a logical pixel, but always
//! a whole number of physical ones, and starts at the first pixel that the node covers, even if that is
//! somewhere between two. So nothing gets blurred, except along round corners, which they follow.
//!
//! What is drawn doesn't depend on the size of the node, so all that look the same share a material.

use bevy::prelude::*;
#[cfg(feature = "gpu")]
use bevy::{
    render::render_resource::*,
    shader::ShaderRef,
    ui_render::prelude::{UiMaterial, UiMaterialKey},
};

use crate::gpu::MaterialNode;
use crate::style::edges::{Edges, MOST};
use crate::style::gradient::{MOST_LINES, Pattern};

#[cfg_attr(feature = "gpu", derive(AsBindGroup))]
#[derive(Asset, TypePath, Clone, Debug)]
pub struct EdgesMaterial {
    #[cfg_attr(feature = "gpu", uniform(0))]
    params: Params,
}

/// Where the bits for inverted rings begin. The same as in `edges.wgsl`.
const INVERTED: usize = 16;

/// The same as in `edges.wgsl`. Lengths are in physical pixels.
#[cfg_attr(feature = "gpu", derive(ShaderType))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// Two for each ring: of the top and left, and of the bottom and right
    rings: [Vec4; 2 * MOST],
    /// sRGB, as gradients are mixed in CSS
    colors: [Vec4; MOST_LINES],
    /// Where they are, in `x`
    places: [Vec4; MOST_LINES],
    /// In which direction the lines follow each other
    direction: Vec2,
    /// How wide a ring is
    width: f32,
    /// How large a check is, or 0 if there are none
    check: f32,
    ring_count: u32,
    line_count: u32,
    /// A bit for each ring that is, and after [`INVERTED`] of these, one for each that is inverted
    dotted: u32,
    /// How far along the pattern the node begins
    shift: f32,
}

#[cfg(feature = "gpu")]
impl UiMaterial for EdgesMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://byo_compositor/render/edges.wgsl".into()
    }

    fn specialize(descriptor: &mut RenderPipelineDescriptor, _: UiMaterialKey<Self>) {
        let targets = descriptor.fragment.iter_mut().flat_map(|f| &mut f.targets);
        for target in targets.flatten() {
            target.blend = Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        }
    }
}

impl EdgesMaterial {
    /// The same for [`crate::software`]
    pub fn drawn(&self, shape: byo_raster::RoundBox, border: Vec4, pace: f32) -> byo_raster::Edges {
        let p = &self.params;
        let rings = (0..p.ring_count as usize).map(|i| {
            let is_dotted = p.dotted & (1 << i) != 0;
            (p.rings[2 * i], p.rings[2 * i + 1], is_dotted)
        });
        let lines = p.colors.iter().zip(&p.places);
        let lines = lines.take(p.line_count as usize);
        byo_raster::Edges {
            shape,
            border,
            rings: rings.collect(),
            inverted: p.dotted >> INVERTED,
            lines: lines.map(|(color, at)| (*color, at.x)).collect(),
            checks: (p.check > 0.0).then_some((p.colors[0], p.colors[1], p.check)),
            direction: p.direction,
            width: p.width,
            shift: p.shift,
            is_plain: pace == 1.0,
            pace,
        }
    }
}

/// A length in whole physical pixels
fn whole(length: f32, scale: f32) -> f32 {
    match length > 0.0 {
        true => (length * scale).round().max(1.0),
        false => 0.0,
    }
}

impl Params {
    fn new(edges: &Edges, scale: f32) -> Self {
        let mut new = Self {
            rings: [Vec4::ZERO; 2 * MOST],
            colors: [Vec4::ZERO; MOST_LINES],
            places: [Vec4::ZERO; MOST_LINES],
            direction: Vec2::Y,
            width: whole(1.0, scale),
            check: 0.0,
            ring_count: edges.rings.len().min(MOST) as u32,
            line_count: 0,
            dotted: 0,
            shift: 0.0,
        };
        for (i, ring) in edges.rings.iter().take(MOST).enumerate() {
            new.dotted |= u32::from(ring.is_dotted) << i;
            new.dotted |= u32::from(ring.is_inverted) << (INVERTED + i);
        }
        let colors = edges.rings.iter().flat_map(|r| [r.start, r.end]);
        for (to, color) in new.rings.iter_mut().zip(colors) {
            *to = color.to_linear().to_vec4();
        }
        match &edges.pattern {
            Some(Pattern::Checks(one, other)) => {
                new.check = new.width;
                new.colors[0] = one.to_srgba().to_vec4();
                new.colors[1] = other.to_srgba().to_vec4();
            }
            Some(Pattern::Lines { angle, stops }) => {
                new.direction = Vec2::new(angle.sin(), -angle.cos());
                // Those that are tilted can't be sharp anyway.
                let is_straight = new.direction.abs().min_element() < 0.001;
                let scaled = |length: f32| match is_straight {
                    true => whole(length, scale),
                    false => length * scale,
                };
                new.line_count = stops.len().min(MOST_LINES) as u32;
                let mut before = 0.0;
                let mut place = 0.0;
                for (i, (color, at)) in stops.iter().take(MOST_LINES).enumerate() {
                    // Each is as wide as others that say the same.
                    place += scaled(at - before);
                    before = *at;
                    new.colors[i] = color.to_srgba().to_vec4();
                    new.places[i].x = place;
                }
            }
            None => {}
        }
        new
    }

    /// Begin the pattern where something else does, which the node is `away` from. Only what is left of that after whole
    /// repeats counts, so that there are few of these, however far something moves.
    fn shift_by(&mut self, away: Vec2) {
        let count = self.line_count as usize;
        if count > 0 {
            let period = self.places[count - 1].x - self.places[0].x;
            self.shift = away.dot(self.direction).round().rem_euclid(period.max(1.0));
        }
    }
}

/// More than there are in a theme. If something makes new ones all the time, old ones are forgotten.
const MOST_SHARED: usize = 256;

/// PostUpdate system: give those with edges a material that draws them.
#[allow(clippy::type_complexity)]
pub fn draw_edges(
    nodes: Query<(
        Entity,
        &Edges,
        &ComputedNode,
        Option<&MaterialNode<EdgesMaterial>>,
        Option<&ChildOf>,
    )>,
    places: Query<(&ComputedNode, &UiGlobalTransform)>,
    mut materials: ResMut<Assets<EdgesMaterial>>,
    mut shared: Local<Vec<(Params, Handle<EdgesMaterial>)>>,
    mut commands: Commands,
) {
    let corner = |entity| {
        let (node, place) = places.get(entity).ok()?;
        Some(place.translation - node.size * 0.5)
    };
    for (entity, edges, node, old, parent) in &nodes {
        let mut params = Params::new(edges, node.inverse_scale_factor.recip());
        let around = parent.filter(|_| edges.is_anchored);
        if let Some((to, from)) = around.and_then(|p| corner(entity).zip(corner(p.parent()))) {
            params.shift_by(to - from);
        }
        let shown = old.and_then(|old| materials.get(&old.0));
        if shown.is_some_and(|m| m.params == params) {
            continue;
        }
        let same = shared.iter().find(|(p, _)| *p == params);
        let material = same.map(|(_, material)| material.clone());
        let material = material.unwrap_or_else(|| {
            if shared.len() >= MOST_SHARED {
                shared.clear();
            }
            let material = materials.add(EdgesMaterial { params });
            shared.push((params, material.clone()));
            material
        });
        commands.entity(entity).insert(MaterialNode(material));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::edges::parse;
    use crate::style::gradient::parse_pattern;

    fn edges(rings: &str, pattern: &str) -> Edges {
        Edges {
            rings: parse(rings),
            pattern: parse_pattern(pattern),
            ..Edges::default()
        }
    }

    #[test]
    fn patterns_that_stay_where_they_are() {
        let css = "repeating-linear-gradient(to bottom, red 0, blue 16px)";
        let edges = edges("", css);
        let shift = |scale: f32, x: f32, y: f32| {
            let mut params = Params::new(&edges, scale);
            params.shift_by(Vec2::new(x, y));
            params.shift
        };
        // Only the way along the pattern counts, and whole repeats don't.
        assert_eq!([shift(1.0, 7.0, 3.0), shift(1.0, 0.0, 35.0)], [3.0, 3.0]);
        assert_eq!([shift(2.0, 0.0, 35.0), shift(1.0, 0.0, -3.0)], [3.0, 13.0]);
    }

    #[test]
    fn lines_are_whole_pixels() {
        let edges = edges(
            "white black, red",
            "repeating-linear-gradient(red 0 1px, blue 1px 3px)",
        );
        for (scale, width, places) in [
            (1.0, 1.0, [0.0, 1.0, 1.0, 3.0]),
            (1.25, 1.0, [0.0, 1.0, 1.0, 4.0]),
            (1.5, 2.0, [0.0, 2.0, 2.0, 5.0]),
            (2.0, 2.0, [0.0, 2.0, 2.0, 6.0]),
            (0.4, 1.0, [0.0, 1.0, 1.0, 2.0]),
        ] {
            let params = Params::new(&edges, scale);
            assert_eq!(params.width, width, "{scale}");
            assert_eq!((params.ring_count, params.line_count), (2, 4));
            let found = [0, 1, 2, 3].map(|i| params.places[i].x);
            assert_eq!(found, places, "{scale}");
        }
        assert_eq!(
            Params::new(&edges, 1.0).rings[1],
            Vec4::new(0.0, 0.0, 0.0, 1.0)
        );
    }

    #[test]
    fn dots() {
        let params = Params::new(&edges("red, dotted red, red, dotted red", ""), 1.0);
        assert_eq!(params.dotted, 0b1010);
    }

    #[test]
    fn inverted_rings() {
        let params = Params::new(&edges("red, inverted, dotted inverted", ""), 1.0);
        assert_eq!(params.dotted, 0b110 << 16 | 0b100);
        let drawn = EdgesMaterial { params }.drawn(Default::default(), Vec4::ZERO, 1.0);
        assert_eq!(drawn.inverted, 0b110);
    }

    #[test]
    fn checks() {
        let edges = Edges {
            pattern: Some(Pattern::Checks(Color::WHITE, Color::BLACK)),
            ..default()
        };
        let params = Params::new(&edges, 2.0);
        assert_eq!(
            (params.check, params.line_count, params.ring_count),
            (2.0, 0, 0)
        );
    }
}
