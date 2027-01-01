//! Draws [`Splash`]: ink that spreads from where something is pressed, and fades once that is over. See `THEMES.md`.
//!
//! There is one quad over the background, below text, and only while something moves or is held. A view that nobody
//! presses costs nothing.

use bevy::picking::pointer::{PointerAction, PointerButton, PointerId, PointerInput};
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;
use bevy::window::RequestRedraw;
use byo::protocol::EventKind;

#[cfg(feature = "gpu")]
use bevy::{
    render::render_resource::*,
    shader::ShaderRef,
    ui_render::prelude::{UiMaterial, UiMaterialKey},
};

use crate::events::config::EventSubscriptions;
use crate::gpu::MaterialNode;
use crate::style::theme;

/// How long it takes until all has the color, in seconds
const GROWS: f32 = 0.35;

/// How long it takes to go away again
const FADES: f32 = 0.3;

/// It doesn't begin to go away before that, or one wouldn't see it when something is only pressed for a moment.
const SHOWN: f32 = 0.15;

/// After a while without frames, it goes on from where it was.
const LONGEST: f32 = 1.0 / 30.0;

/// The color of the ink, on views that have some
#[derive(Component, Debug, Clone, Copy, PartialEq)]
#[component(storage = "SparseSet")]
pub struct Splash(pub Color);

/// Something was pressed, and it is clear that it isn't about to be scrolled.
#[derive(Message, Debug, Clone, Copy)]
pub enum Press {
    Down {
        entity: Entity,
        pointer: PointerId,
        /// In logical pixels of the window
        at: Vec2,
    },
    /// It was about something else.
    Cancel(PointerId),
}

/// On a view while there is ink on it
#[derive(Component, Debug, Clone, PartialEq)]
#[component(storage = "SparseSet")]
pub struct Spreading {
    pointer: PointerId,
    /// Where it was pressed, from 0 to 1 in both directions
    at: Vec2,
    color: Color,
    is_held: bool,
    /// For how long it has spread, and for how long it has faded, in seconds
    grown: f32,
    faded: f32,
}

impl Spreading {
    fn new(pointer: PointerId, at: Vec2, color: Color) -> Self {
        Self {
            pointer,
            at,
            color,
            is_held: true,
            grown: 0.0,
            faded: 0.0,
        }
    }

    /// Whether time changes something about it
    fn moves(&self) -> bool {
        self.grown < GROWS || !self.is_held
    }

    fn step(&mut self, seconds: f32) {
        self.grown = (self.grown + seconds).min(GROWS);
        if !self.is_held && self.grown >= SHOWN {
            self.faded += seconds;
        }
    }

    fn is_over(&self) -> bool {
        self.faded >= FADES
    }

    fn params(&self, size: Vec2) -> Params {
        let at = self.at * size;
        // As far as the corner that is the farthest away
        let far = at.max(size - at).length();
        let left = 1.0 - self.grown / GROWS;
        let color = self.color.to_linear().to_vec4();
        let shown = 1.0 - (self.faded / FADES).min(1.0);
        Params {
            color: color.truncate().extend(color.w * shown),
            at,
            radius: far * (1.0 - left * left * left),
        }
    }
}

#[cfg_attr(feature = "gpu", derive(AsBindGroup))]
#[derive(Asset, TypePath, Clone, Debug)]
pub struct SplashMaterial {
    #[cfg_attr(feature = "gpu", uniform(0))]
    params: Params,
}

/// The same as in `splash.wgsl`. Lengths are in physical pixels.
#[cfg_attr(feature = "gpu", derive(ShaderType))]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Params {
    color: Vec4,
    at: Vec2,
    radius: f32,
}

impl SplashMaterial {
    /// The same for [`crate::software`]
    pub fn drawn(&self, shape: byo_raster::RoundBox) -> byo_raster::Splash {
        let Params { color, at, radius } = self.params;
        byo_raster::Splash {
            shape,
            color,
            at,
            radius,
        }
    }
}

#[cfg(feature = "gpu")]
impl UiMaterial for SplashMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://byo_compositor/render/splash.wgsl".into()
    }

    fn specialize(descriptor: &mut RenderPipelineDescriptor, _: UiMaterialKey<Self>) {
        let targets = descriptor.fragment.iter_mut().flat_map(|f| &mut f.targets);
        for target in targets.flatten() {
            target.blend = Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        }
    }
}

/// Give a view what its classes say.
pub fn mark(commands: &mut Commands, entity: Entity, color: Option<Color>, old: Option<&Splash>) {
    let new = color.filter(|c| !c.is_fully_transparent()).map(Splash);
    if new.as_ref() == old {
        return;
    }
    let mut entity = commands.entity(entity);
    // What has begun on it still goes on.
    if let Some(new) = new {
        entity.insert(new);
    } else {
        entity.remove::<Splash>();
    }
}

/// PostUpdate system: spread ink from where something was pressed.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn draw_splashes(
    (mut presses, mut inputs): (MessageReader<Press>, MessageReader<PointerInput>),
    views: Query<(&Splash, &ComputedNode, &UiGlobalTransform)>,
    subscriptions: Query<&EventSubscriptions>,
    parents: Query<&ChildOf>,
    mut all: Query<(
        Entity,
        &mut Spreading,
        &ComputedNode,
        Option<&MaterialNode<SplashMaterial>>,
    )>,
    mut materials: ResMut<Assets<SplashMaterial>>,
    time: Res<Time>,
    mut redraw: MessageWriter<RequestRedraw>,
    mut commands: Commands,
) {
    let mut new: Vec<(Entity, Spreading)> = Vec::new();
    let mut over: Vec<PointerId> = Vec::new();
    for press in presses.read() {
        let (entity, pointer, at) = match *press {
            Press::Down {
                entity,
                pointer,
                at,
            } => (entity, pointer, at),
            Press::Cancel(pointer) => {
                over.push(pointer);
                continue;
            }
        };
        if theme::current().has_reduced_motion {
            continue;
        }
        // The closest one with ink, unless something without any is pressed on top of it
        for around in std::iter::once(entity).chain(parents.iter_ancestors(entity)) {
            if let Ok((splash, node, transform)) = views.get(around) {
                let at = node.normalize_point(*transform, at / node.inverse_scale_factor);
                if let Some(at) = at {
                    let at = (at + 0.5).clamp(Vec2::ZERO, Vec2::ONE);
                    new.push((around, Spreading::new(pointer, at, splash.0)));
                }
                break;
            }
            let is_pressed = |kind| {
                subscriptions
                    .get(around)
                    .is_ok_and(|s| s.get(kind).is_some())
            };
            if is_pressed(&EventKind::PointerDown) || is_pressed(&EventKind::Click) {
                break;
            }
        }
    }
    // What a finger was for is often only clear once it is gone.
    for input in inputs.read() {
        let is_over = matches!(
            input.action,
            PointerAction::Release(PointerButton::Primary) | PointerAction::Cancel
        );
        if is_over {
            over.push(input.pointer_id);
        }
    }
    let seconds = time.delta_secs().min(LONGEST);
    let mut is_moving = !new.is_empty();
    for (entity, mut one, node, material) in &mut all {
        if new.iter().any(|(e, _)| *e == entity) {
            continue;
        }
        if one.is_held && over.contains(&one.pointer) {
            one.is_held = false;
        }
        // Nothing may change while it is only held, or everything would be drawn again and again.
        if one.moves() {
            one.step(seconds);
            is_moving = true;
        }
        if one.is_over() {
            let mut entity = commands.entity(entity);
            entity.remove::<(Spreading, MaterialNode<SplashMaterial>)>();
            continue;
        }
        let params = one.params(node.size);
        let Some(material) = material else {
            let material = materials.add(SplashMaterial { params });
            commands.entity(entity).insert(MaterialNode(material));
            continue;
        };
        if materials
            .get(&material.0)
            .is_some_and(|m| m.params != params)
            && let Some(mut material) = materials.get_mut(&material.0)
        {
            material.params = params;
        }
    }
    for (entity, mut one) in new {
        one.is_held = !over.contains(&one.pointer);
        commands.entity(entity).insert(one);
    }
    if is_moving {
        redraw.write(RequestRedraw);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Vec2 = Vec2::new(100.0, 20.0);

    fn spreading() -> Spreading {
        Spreading::new(PointerId::Mouse, Vec2::new(0.25, 0.5), Color::WHITE)
    }

    #[test]
    fn it_covers_everything_and_stays_while_held() {
        let mut one = spreading();
        let start = one.params(SIZE);
        assert_eq!((start.radius, start.at), (0.0, Vec2::new(25.0, 10.0)));
        one.step(GROWS / 2.0);
        let far = Vec2::new(75.0, 10.0).length();
        let half = one.params(SIZE).radius;
        assert!(half > far * 0.8 && half < far, "it is fast at first");
        one.step(GROWS);
        assert!((one.params(SIZE).radius - far).abs() < 0.01);
        assert!(!one.moves() && !one.is_over());
        assert_eq!(one.params(SIZE).color.w, 1.0);
    }

    #[test]
    fn one_sees_it_after_a_short_press() {
        let mut one = spreading();
        one.is_held = false;
        one.step(SHOWN - 0.05);
        assert_eq!(one.params(SIZE).color.w, 1.0);
        one.step(0.1);
        let faint = one.params(SIZE).color.w;
        assert!(faint > 0.0 && faint < 1.0);
        one.step(FADES);
        assert!(one.is_over());
    }
}
