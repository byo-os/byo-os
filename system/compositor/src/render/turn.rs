//! Draws a screen into its window if it is turned there, or just turning. See `turn.rs` of [`crate::screens`].

use bevy::asset::load_embedded_asset;
use bevy::core_pipeline::FullscreenShader;
use bevy::prelude::*;
use bevy::render::render_resource::binding_types::{sampler, texture_2d, uniform_buffer};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderDevice, RenderQueue};

use super::backdrop::LookParams;
use crate::screens::{Going, ShowsPart, Turned, turned_size};

/// The same as in `turn.wgsl`.
#[derive(ShaderType, Clone, Copy, Debug, PartialEq)]
pub(super) struct TurnParams {
    /// Which pixels of the window: corner and size
    at: Vec4,
    /// Cosine and sine of how far it is turned, and the size of what one sees of it
    now_turn: Vec4,
    /// The size of all of it, and where it begins in its picture
    now_place: Vec4,
    /// The same for what was there before
    old_turn: Vec4,
    old_place: Vec4,
    /// How many pixels of both pictures become one, how much one sees of the old one, and by how many quarters it is
    /// turned, or -1 while it moves
    rest: Vec4,
    /// How bright a pixel can be, as a multiple of white, or 0 if there is nothing to do. The others have no use.
    light: Vec4,
    look: LookParams,
}

impl TurnParams {
    fn new(part: &ShowsPart, turned: &Turned) -> Self {
        let size = part.at.size().as_vec2();
        let now = turned_size(size, turned.turn);
        let quarter = std::f32::consts::FRAC_PI_2;
        let turn = |quarters: f32, seen: Vec2| {
            let (sin, cos) = (quarters * quarter).sin_cos();
            Vec4::new(cos, sin, seen.x, seen.y)
        };
        let place = |size: Vec2, offset: Vec2| Vec4::new(size.x, size.y, offset.x, offset.y);
        let last = f32::from(turned.turn);
        let still = Self {
            at: place(part.at.min.as_vec2(), size),
            now_turn: turn(last, now),
            now_place: place(now, part.offset),
            old_turn: turn(last, now),
            old_place: place(now, part.offset),
            rest: Vec4::new(part.ratio, part.ratio, 0.0, last),
            light: Vec4::new(part.most, 0.0, 0.0, 0.0),
            look: LookParams::new(part),
        };
        let Some(Going { old, part, is_calm }) = &turned.going else {
            return still;
        };
        let before = turned_size(size, old.turn);
        let first = f32::from(old.turn);
        // The shorter way
        let by = match (i32::from(turned.turn) - i32::from(old.turn)).rem_euclid(4) {
            3 => -1.0,
            by => by as f32,
        };
        let on_the_way = turn(first + by * part, before.lerp(now, *part));
        let fades = match is_calm {
            true => *part,
            false => ((part - 0.15) / 0.6).clamp(0.0, 1.0),
        };
        Self {
            now_turn: if *is_calm { still.now_turn } else { on_the_way },
            old_turn: match is_calm {
                true => turn(first, before),
                false => on_the_way,
            },
            old_place: place(before, old.rect.min),
            rest: Vec4::new(still.rest.x, old.rect.width() / before.x, 1.0 - fades, -1.0),
            ..still
        }
    }
}

pub(super) fn uniform(
    part: &ShowsPart,
    turned: &Turned,
    device: &RenderDevice,
    queue: &RenderQueue,
) -> Buffer {
    let mut buffer = UniformBuffer::from(TurnParams::new(part, turned));
    buffer.write_buffer(device, queue);
    buffer.buffer().expect("just written").clone()
}

#[derive(Resource)]
pub(super) struct TurnPipeline {
    pub layout: BindGroupLayoutDescriptor,
    shader: Handle<Shader>,
    vertex: VertexState,
    sampler: Sampler,
}

impl TurnPipeline {
    pub fn bind_group(
        &self,
        device: &RenderDevice,
        layout: &BindGroupLayout,
        now: &TextureView,
        old: &TextureView,
        uniform: &Buffer,
    ) -> BindGroup {
        let entries =
            BindGroupEntries::sequential((now, old, &self.sampler, uniform.as_entire_binding()));
        device.create_bind_group("byo_turn", layout, &entries)
    }
}

pub(super) fn init_pipeline(
    mut commands: Commands,
    fullscreen: Res<FullscreenShader>,
    assets: Res<AssetServer>,
    device: Res<RenderDevice>,
) {
    let picture = || texture_2d(TextureSampleType::Float { filterable: true });
    let layout = BindGroupLayoutDescriptor::new(
        "byo_turn",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                picture(),
                picture(),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<TurnParams>(false),
            ),
        ),
    );
    commands.insert_resource(TurnPipeline {
        layout,
        shader: load_embedded_asset!(assets.as_ref(), "turn.wgsl"),
        vertex: fullscreen.to_vertex_state(),
        sampler: device.create_sampler(&SamplerDescriptor {
            label: Some("byo_turn"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..default()
        }),
    });
}

impl SpecializedRenderPipeline for TurnPipeline {
    /// That of the window
    type Key = TextureFormat;

    fn specialize(&self, format: TextureFormat) -> RenderPipelineDescriptor {
        RenderPipelineDescriptor {
            label: Some("byo_turn".into()),
            layout: vec![self.layout.clone()],
            vertex: self.vertex.clone(),
            fragment: Some(FragmentState {
                shader: self.shader.clone(),
                targets: vec![Some(ColorTargetState {
                    format,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
                ..default()
            }),
            ..default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::Old;

    fn params(part: Option<f32>, is_calm: bool) -> TurnParams {
        let shows = ShowsPart {
            at: URect::new(0, 0, 390, 844),
            offset: Vec2::new(10.0, 20.0),
            ratio: 2.0,
            most: 0.0,
            turned: None,
            is_smooth: false,
            colors: None,
        };
        let old = Old {
            image: Handle::default(),
            rect: Rect::new(5.0, 6.0, 395.0, 850.0),
            turn: 0,
        };
        let going = part.map(|part| Going { old, part, is_calm });
        TurnParams::new(&shows, &Turned { turn: 3, going })
    }

    #[test]
    fn it_turns_and_gets_the_other_shape() {
        let close = |a: Vec4, b: [f32; 4]| assert!((a - Vec4::from(b)).length() < 1e-3, "{a}");
        let still = params(None, false);
        close(still.now_place, [844.0, 390.0, 10.0, 20.0]);
        close(still.rest, [2.0, 2.0, 0.0, 3.0]);

        let first = params(Some(0.0), false);
        close(first.old_turn, [1.0, 0.0, 390.0, 844.0]);
        close(first.old_place, [390.0, 844.0, 5.0, 6.0]);
        close(first.rest, [2.0, 1.0, 1.0, -1.0]);
        // To the left, as that is shorter
        let half = params(Some(0.5), false);
        let side = 0.5_f32.sqrt();
        close(half.now_turn, [side, -side, 617.0, 617.0]);
        assert_eq!(half.now_turn, half.old_turn);
        let last = params(Some(1.0), false);
        close(last.now_turn, [0.0, -1.0, 844.0, 390.0]);
        assert_eq!(last.rest.z, 0.0);

        let calm = params(Some(0.5), true);
        close(calm.now_turn, [0.0, -1.0, 844.0, 390.0]);
        close(calm.old_turn, [1.0, 0.0, 390.0, 844.0]);
        assert_eq!(calm.rest.z, 0.5);
    }
}
