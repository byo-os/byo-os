//! Groups: parts of the UI that are drawn on their own and composited as a whole.
//!
//! Layout and drawing are separate. A nested layer, or a view with `opacity` or a
//! backdrop effect, is an ordinary UI node: Bevy lays it out and picks it together
//! with everything around it. Only where it is *drawn* differs. Its [`Group`] has a
//! camera with a texture, and all nodes in it are drawn there instead of where
//! their parent is drawn. In their place, a stand-in puts the texture into the
//! parent's drawing, with [`Effects`] applied.
//!
//! ```text
//! layout and clicks        drawing
//! root                     root's camera: root, a, [stand-in of g], b
//! ├ a                      g's camera:    g, c, d
//! ├ g (group)
//! │ ├ c
//! │ └ d
//! └ b
//! ```
//!
//! All coordinates stay those of the window (or the plane of an outer layer). The
//! texture is only as large as what is drawn, and the camera is moved to it when
//! rendering (see [`super::backdrop`], which also renders what is behind glass).
//!
//! What is scaled down is drawn with more pixels first, see [`super::detail`]. Then those of the
//! camera aren't those of the texture.

use std::collections::{HashMap, HashSet};

use bevy::app::Propagate;
use bevy::asset::RenderAssetUsages;
use bevy::camera::{Hdr, ImageRenderTarget, RenderTarget, RenderTargetInfo};
use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::world::DeferredWorld;
use bevy::math::Affine2;
use bevy::prelude::*;
use bevy::reflect::structs::Struct;
use bevy::ui::{
    CalculatedClip, ComputedStackIndex, ComputedUiRenderTargetInfo, ComputedUiTargetCamera,
    UiGlobalTransform, UiStack,
};
#[cfg(feature = "gpu")]
use bevy::{
    render::render_resource::{
        AsBindGroup, BlendFactor, BlendState, RenderPipelineDescriptor, ShaderType,
    },
    shader::ShaderRef,
    ui_render::prelude::{UiMaterial, UiMaterialKey},
};
use wgpu_types::{Extent3d, TextureDimension, TextureFormat, TextureUsages};

use super::detail::{self, Drawing, Raster, TEXTURE_STEP};
use super::layer::MAX_TEXTURE_SIZE;
use super::mirror::Mirrored;
use super::splash::Splash;
use crate::capture::{self, Alone};
use crate::gpu::{self, MaterialNode, RenderDevice, only_ui};
use crate::props::layer::LayerProps;
use crate::props::types::ByoTextureFormat;
use crate::props::view::ViewProps;
use crate::screens::Screens;
use crate::software::Software;
use crate::style::edges::Edges;
use crate::style::matter::MatterLook;
use crate::style::tailwind::TransformStyle;
use crate::tree::ByoNode;

/// How often per camera what is behind glass is captured. Glass above that sees
/// what the last capture has.
const MAX_LEVELS: usize = 3;

/// The same if windows are panes of glass, as there can be many on top of each other. What one of
/// these needs is captured with few pixels, see [`super::backdrop`].
const MAX_PANES: usize = 8;

/// The least blur of what is mirrored, in logical pixels
const MIRROR_BLUR: f32 = 3.0;

/// How far beyond an edge one sees in it, as a multiple of its width
const MIRROR_REACH: f32 = 2.0;

/// The same for bubbles, which mirror what is up to that far away, in logical pixels. The
/// shader blurs that more towards the middle.
const BUBBLE_BLUR: f32 = 2.0;
const BUBBLE_REACH: f32 = 150.0;

/// What bubbles mirror stays this sharp, however blurred what is behind them is
const REFLECTION_BLUR: f32 = 1.0;

/// As far as ripples bend what is behind them, in logical pixels, see the shader
const RIPPLES: f32 = 40.0;

/// How something is put on top of what is behind it.
///
/// Lengths are in logical pixels. New effects go here, into [`GroupParams`] and
/// into `group.wesl`.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
#[require(crate::style::BorderSides)]
pub struct Effects {
    pub opacity: f32,
    /// Standard deviation of the blur of what is behind.
    pub backdrop_blur: f32,
    pub backdrop_saturate: f32,
    /// It has the opposite colors of what is behind.
    pub backdrop_invert: bool,
    /// How far the edge bends what is behind, as a lens would.
    pub refraction: f32,
    /// How wide that edge is.
    pub bevel: f32,
    /// How much its raised edge mirrors what is around it, up to 1.
    pub mirror: f32,
    /// How far it is raised, or sunken if negative. See `relief.rs`.
    pub relief: f32,
    /// How much it looks like a soap bubble, up to 1. See `relief.rs`.
    pub bubble: f32,
    /// How strong the colors of the film of a bubble are, up to 1.
    pub film: f32,
    /// The background, relief and bubble are a cross, whose arms are as wide as this part of it. 0 if they aren't.
    pub cross: f32,
    /// Of its background, as that of the node would be a box
    pub cross_color: Color,
    /// How much what is behind it is bent by ripples, up to 1.
    pub ripple: f32,
    /// It looks like a pane of glass.
    pub glass: Option<Pane>,
    /// How much of it has come out of a slot at its top, up to 1.
    pub emerge: f32,
    /// It isn't bent on the way, and keeps its width.
    pub emerge_flat: bool,
    /// How far the page that it is has been turned, up to 1. Its halves are the two sides of it.
    pub curl: Option<f32>,
    /// The page was on the left side.
    pub curl_from_left: bool,
    /// Everything in it is cut off where its round corners are.
    pub clip_corners: bool,
    /// The shadow of what is drawn, whatever shape it has.
    pub drop_shadow: Option<DropShadow>,
    /// Something that it is in doesn't let anything mirror, see [`inherit_matte`].
    pub is_matte: bool,
    /// With a `drop_shadow`, these follow the same shape. Otherwise they are around the node.
    pub outlines: Outlines,
}

/// Glass with a color, light on it that stays where it is on the screen, and bright lines at its edge
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pane {
    /// How strong the light is, usually 1.
    pub strength: f32,
    /// The color is as strong as its alpha.
    pub tint: Color,
    /// How strong the lines at the edge are, up to 1.
    pub lines: f32,
    /// How far the shadow around it goes. There is none below the glass.
    pub shadow: f32,
}

/// How much further down than up the shadow of a pane goes, as a part of how far it goes. As in the shader
const PANE_SHADOW_BELOW: f32 = 0.25;

/// How far a page that is turned reaches beyond where it lies, as a part of the width of both sides
const CURL_AROUND: f32 = 0.15;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropShadow {
    pub offset: Vec2,
    /// Standard deviation.
    pub blur: f32,
    pub color: Color,
    /// It only falls on what is behind in the same drawing, not on what is empty there.
    pub atop: bool,
    /// It isn't a shadow, but bloom: so much of each color is replaced by the blurred ones.
    pub glow: f32,
}

/// Lines that take no space.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outlines {
    pub outer: Option<Line>,
    pub inner: Option<Line>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub width: Width,
    pub color: Color,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Width {
    Px(f32),
    /// One pixel of the screen, whatever its scale.
    Hairline,
}

impl Width {
    /// In physical pixels.
    fn physical(self, scale: f32) -> f32 {
        match self {
            Self::Px(px) => px * scale,
            Self::Hairline => 1.0,
        }
    }
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            backdrop_blur: 0.0,
            backdrop_saturate: 1.0,
            backdrop_invert: false,
            refraction: 0.0,
            bevel: 16.0,
            mirror: 0.0,
            relief: 0.0,
            bubble: 0.0,
            film: 1.0,
            cross: 0.0,
            cross_color: Color::NONE,
            ripple: 0.0,
            glass: None,
            emerge: 1.0,
            emerge_flat: false,
            curl: None,
            curl_from_left: false,
            clip_corners: false,
            drop_shadow: None,
            is_matte: false,
            outlines: Outlines::default(),
        }
    }
}

impl Effects {
    /// How wide the narrowest part of it is, as a part of all of it
    pub fn arms(&self) -> f32 {
        if self.cross > 0.0 { self.cross } else { 1.0 }
    }

    /// Whether what is behind has to be known.
    pub fn has_backdrop(&self) -> bool {
        self.backdrop_invert || self.has_glass()
    }

    /// The same without that it is only inverted, which doesn't need a picture of it if there is no GPU
    pub fn has_glass(&self) -> bool {
        self.backdrop_blur > 0.0
            || self.refraction != 0.0
            || self.backdrop_saturate != 1.0
            || self.ripple > 0.0
            || self.glass.is_some()
            || self.mirrors()
    }

    /// Only what is raised has an edge to mirror something, and bubbles.
    fn mirrors(&self) -> bool {
        !self.is_matte && self.mirror > 0.0 && (self.relief > 0.0 || self.bubble > 0.0)
    }

    fn needs_group(&self, has_gpu: bool) -> bool {
        self.has_glass() || self.backdrop_invert && has_gpu || self.is_one()
    }

    /// Whether it has to be drawn on its own even if what is behind doesn't matter.
    fn is_one(&self) -> bool {
        self.opacity < 1.0
            || self.emerge < 1.0
            || self.curl.is_some()
            || self.clip_corners
            || self.drop_shadow.is_some()
    }

    /// What has to be known of what is behind, at this scale
    fn capture(&self, scale: f32) -> Capture {
        // The coat is rough, so it doesn't mirror anything sharply.
        let (least, reach) = match self.mirrors() {
            true if self.bubble > 0.0 => {
                // One that says how much, such as a menu, may have less.
                let least = if self.backdrop_blur > 0.0 {
                    0.0
                } else {
                    BUBBLE_BLUR
                };
                (least, BUBBLE_REACH)
            }
            true => (MIRROR_BLUR, super::relief::edge(self.relief) * MIRROR_REACH),
            false => (0.0, 0.0),
        };
        let blur = self.backdrop_blur.max(least) * scale;
        let ripples = RIPPLES * self.ripple.clamp(0.0, 1.0);
        let sharp = REFLECTION_BLUR * scale;
        let is_apart = self.mirrors() && self.bubble > 0.0 && blur > 2.0 * sharp;
        Capture {
            blur,
            sharp: is_apart.then_some(sharp),
            is_coarse: self.glass.is_some(),
            edge: self.refraction.abs().max(reach).max(ripples) * scale + 2.0,
        }
    }

    /// Where the shadow of something is, with its blurred edge.
    fn shadow_rect(&self, of: Rect, scale: f32) -> Option<Rect> {
        let shadow = self.drop_shadow.filter(|_| !of.is_empty())?;
        let offset = shadow.offset * scale;
        let rect = of.inflate(shadow.blur * scale * SHADOW_REACH);
        Some(Rect::from_corners(rect.min + offset, rect.max + offset))
    }

    /// What is drawn for something, with its shadow and outline.
    fn drawn_rect(&self, of: Rect, scale: f32) -> Rect {
        // A page that is lifted casts a shadow around it.
        let of = match self.curl {
            Some(curl) if curl > 0.0 && curl < 1.0 => of.inflate(of.width() * CURL_AROUND),
            _ => of,
        };
        let around = self.glass.map_or(0.0, |g| g.shadow * scale);
        let of = match around > 0.0 && !of.is_empty() {
            true => of.inflate(around * (1.0 + PANE_SHADOW_BELOW)),
            false => of,
        };
        let Some(shadow) = self.shadow_rect(of, scale) else {
            return of;
        };
        let line = self.outlines.outer.map_or(0.0, |l| l.width.physical(scale));
        of.inflate(line.ceil()).union(shadow)
    }
}

struct Capture {
    /// Standard deviation in physical pixels
    blur: f32,
    /// That of what is mirrored, if it needs another one
    sharp: Option<f32>,
    /// The blur begins with fewer pixels, see [`Backdrop::is_coarse`]
    is_coarse: bool,
    /// How far around it something can be seen in it
    edge: f32,
}

/// Beyond this many standard deviations, one can't see a shadow. As in `blur.wgsl`.
const SHADOW_REACH: f32 = 2.5;

/// What others show is drawn so much earlier than everything else, with all that is in it, so that they
/// have the same picture of it. Nothing is in as many groups.
const EARLIER: isize = 10_000;

/// A layer that takes part in the layout of what it is in. It always has a group.
#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct NestedLayer;

/// The entities and assets that draw a group. They go away with it.
#[derive(Component)]
#[component(storage = "SparseSet", on_remove = despawn_group)]
pub struct Group {
    pub camera: Entity,
    /// What stands in for the group where its parent is drawn. It isn't in the
    /// layout: [`arrange_groups`] places it.
    pub stand_in: Entity,
    pub image: Handle<Image>,
    pub material: Handle<GroupMaterial>,
}

/// On what stands in for a group: the node that the group is for, whose [`Effects`] it has.
#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct StandsFor(pub Entity);

fn despawn_group(mut world: DeferredWorld, context: HookContext) {
    let Some(group) = world.get::<Group>(context.entity) else {
        return;
    };
    let entities = [group.camera, group.stand_in];
    let mut commands = world.commands();
    for entity in entities {
        commands.entity(entity).try_despawn();
    }
}

/// On the camera of a group: the position of its texture in the window.
#[derive(Component, Clone, Copy, Default, PartialEq)]
pub struct GroupOrigin(pub Vec2);

/// On a stand-in: what of the drawing so far has to be captured for it.
#[derive(Component, Clone, PartialEq)]
pub struct Backdrop {
    /// Glass next to each other shares it, see [`share_captures`].
    pub image: Handle<Image>,
    /// In physical pixels of the window.
    pub region: Rect,
    /// Standard deviation in physical pixels of the window.
    pub blur: f32,
    /// The same with another blur, for what is mirrored, if that differs
    pub reflection: Option<(Handle<Image>, f32)>,
    /// First, there is one pixel for as many as [`blur_step`] says. Then the blur of the image, not
    /// that of the reflection, only costs a small part of what it would. One doesn't see that in
    /// something that is only behind panes of glass.
    pub is_coarse: bool,
    /// Glass of a level sees what was drawn before the first one of that level.
    pub level: usize,
}

impl Backdrop {
    /// What it is captured into, how blurred, and whether that is coarse
    pub fn images(&self) -> impl Iterator<Item = (&Handle<Image>, f32, bool)> {
        let reflection = self.reflection.iter();
        let reflection = reflection.map(|(image, blur)| (image, *blur, false));
        std::iter::once((&self.image, self.blur, self.is_coarse)).chain(reflection)
    }
}

/// On a stand-in: the content of the group has to be blurred for its shadow.
#[derive(Component, Clone, PartialEq)]
pub struct ShadowBlur {
    pub image: Handle<Image>,
    pub content: Handle<Image>,
    /// What of the content to blur into the image, in physical pixels of the content. It
    /// reaches beyond it.
    pub region: Rect,
    /// Standard deviation in physical pixels of the content.
    pub blur: f32,
    /// Its colors are seen, too, not only its shape.
    pub is_glow: bool,
}

/// Puts a group into the drawing of its parent.
#[cfg_attr(feature = "gpu", derive(AsBindGroup), bind_group_data(GroupKey))]
#[derive(Asset, TypePath, Clone)]
pub struct GroupMaterial {
    shadow_atop: bool,
    #[cfg_attr(feature = "gpu", uniform(0))]
    params: GroupParams,
    #[cfg_attr(feature = "gpu", texture(1), sampler(2))]
    content: Handle<Image>,
    #[cfg_attr(feature = "gpu", texture(3), sampler(4))]
    backdrop: Option<Handle<Image>>,
    #[cfg_attr(feature = "gpu", texture(5), sampler(6))]
    shadow: Option<Handle<Image>>,
    /// What is mirrored, which is the backdrop or another one of the same size
    #[cfg_attr(feature = "gpu", texture(7), sampler(8))]
    reflection: Option<Handle<Image>>,
}

impl GroupMaterial {
    /// The same for [`crate::software`], with its place in the window. `id` has a number for each picture.
    pub fn drawn(&self, mut id: impl FnMut(&Handle<Image>) -> u64) -> (Vec2, byo_raster::Group) {
        use byo_raster::{Corners, RoundBox};
        let p = &self.params;
        let corner = p.quad.xy();
        let place = |r: Vec4| (r.xy() - corner, r.zw());
        let matrix = Mat2::from_cols_array(&p.to_node.to_array());
        let to_node = Affine2 {
            matrix2: matrix,
            translation: p.to_node_offset,
        };
        let radii = p.radius.to_array().map(Vec2::splat);
        let backdrop = self.backdrop.as_ref().filter(|_| p.has_backdrop != 0);
        let backdrop = backdrop.map(|image| byo_raster::Backdrop {
            image: id(image),
            at: place(p.backdrop),
            saturate: p.saturate,
            is_inverted: p.invert > 0.0,
            refraction: p.refraction,
            bevel: p.bevel,
            ripple: p.ripple,
            mirroring: (p.mirror > 0.0).then(|| byo_raster::Mirroring {
                image: id(self.reflection.as_ref().unwrap_or(image)),
                amount: p.mirror,
                edge: p.edge,
                reach: p.reach,
                bubble: p.bubble,
            }),
            glass: (p.glass.xyz() != Vec3::ZERO || p.glass_tint != Vec4::ZERO).then_some(
                byo_raster::Glass {
                    light: p.glass.x,
                    lines: p.glass.y,
                    shadow: p.glass.z,
                    tint: p.glass_tint,
                    origin: corner,
                },
            ),
        });
        let (min, size) = place(p.content);
        let group = byo_raster::Group {
            tilt: None,
            size: p.quad.zw(),
            content: (p.has_content > 0.0).then(|| (id(&self.content), min, size)),
            opaque: byo_raster::Opaque::default(),
            to_node: to_node * Affine2::from_translation(corner),
            node: RoundBox {
                min: -p.half_size,
                max: p.half_size,
                corners: Corners(radii),
            },
            cross: p.cross,
            opacity: p.opacity,
            clips_corners: p.clip_corners > 0.0,
            emerge: p.emerge,
            is_emerge_flat: p.emerge_flat > 0.0,
            curl: (p.curl >= 0.0).then_some(byo_raster::Curl {
                amount: p.curl,
                is_from_left: p.curl_side < 0.0,
            }),
            backdrop,
            shadow: self.shadow.as_ref().map(|image| byo_raster::DropShadow {
                image: id(image),
                at: place(p.shadow),
                color: p.shadow_color,
                is_atop: self.shadow_atop,
                glow: p.glass.w,
            }),
            outer: (p.outer, p.line_widths.x),
            inner: (p.inner, p.line_widths.y),
            is_light: p.is_light > 0.0,
            unit: p.unit,
        };
        (corner, group)
    }
}

/// What needs another pipeline
#[cfg(feature = "gpu")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GroupKey {
    shadow_atop: bool,
}

#[cfg(feature = "gpu")]
impl From<&GroupMaterial> for GroupKey {
    fn from(material: &GroupMaterial) -> Self {
        Self {
            shadow_atop: material.shadow_atop,
        }
    }
}

/// All in physical pixels of the window. The same as in `group.wesl`.
#[cfg_attr(feature = "gpu", derive(ShaderType))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct GroupParams {
    /// What the stand-in covers.
    quad: Vec4,
    /// The texture's position and size.
    content: Vec4,
    /// The same for the backdrop.
    backdrop: Vec4,
    /// The same for the shadow, where it is drawn.
    shadow: Vec4,
    shadow_color: Vec4,
    /// The colors of lines, and how wide they are.
    outer: Vec4,
    inner: Vec4,
    line_widths: Vec2,
    /// From the window to coordinates that have the node's center at 0.
    to_node: Vec4,
    to_node_offset: Vec2,
    half_size: Vec2,
    /// Top left, top right, bottom right, bottom left.
    radius: Vec4,
    opacity: f32,
    saturate: f32,
    refraction: f32,
    bevel: f32,
    has_backdrop: u32,
    mirror: f32,
    /// Of the relief, and how far beyond it one sees
    edge: f32,
    reach: f32,
    /// If this isn't 0, it mirrors like a bubble, and `reach` is in pixels.
    bubble: f32,
    ripple: f32,
    /// How many pixels of the node a logical one is
    unit: f32,
    invert: f32,
    is_light: f32,
    emerge: f32,
    clip_corners: f32,
    emerge_flat: f32,
    /// Something is drawn in it. Otherwise, its texture has nothing in it.
    has_content: f32,
    cross: f32,
    /// How far a page has been turned, or below 0 if it isn't one, and 1 or -1 for where it comes from
    curl: f32,
    curl_side: f32,
    /// How strong the light of glass is, that of its lines, and how far its shadow goes. The last one
    /// is how much bloom there is, which has nothing to do with it.
    glass: Vec4,
    glass_tint: Vec4,
}

#[cfg(feature = "gpu")]
impl UiMaterial for GroupMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://byo_compositor/render/group.wesl".into()
    }

    fn specialize(descriptor: &mut RenderPipelineDescriptor, key: UiMaterialKey<Self>) {
        // Drawing onto a transparent texture leaves colors multiplied by alpha.
        let mut blend = BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        let Some(fragment) = &mut descriptor.fragment else {
            return;
        };
        if key.bind_group_data.shadow_atop {
            fragment.shader_defs.push("SHADOW_ATOP".into());
            blend.color.dst_factor = BlendFactor::OneMinusSrc1;
            blend.alpha.dst_factor = BlendFactor::OneMinusSrc1Alpha;
        }
        for target in fragment.targets.iter_mut().flatten() {
            target.blend = Some(blend);
        }
    }
}

pub(super) fn texture(size: UVec2, format: TextureFormat) -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    );
    image.texture_descriptor.usage =
        TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT;
    image
}

/// PostUpdate system: nothing in a `matte` object mirrors, unless something in between is
/// `matte=false`. This is for windows that aren't in front.
#[allow(clippy::type_complexity)]
pub fn inherit_matte(
    // Which are different, and all of them
    mut sets: ParamSet<(
        Query<(), Or<(Changed<ByoNode>, Added<Effects>)>>,
        Query<(&ByoNode, Option<&ViewProps>, Option<&mut Effects>)>,
    )>,
    views: Query<(Entity, &ViewProps), Changed<ViewProps>>,
    // Those that say something about it
    mut own: Local<HashMap<Entity, bool>>,
    roots: Query<(Entity, &ByoNode)>,
) {
    let mut is_other = !sets.p0().is_empty();
    for (entity, props) in &views {
        let old = match props.matte {
            Some(matte) => own.insert(entity, matte),
            None => own.remove(&entity),
        };
        is_other |= old != props.matte;
    }
    if !is_other {
        return;
    }
    let mut objects = sets.p1();
    own.retain(|entity, _| objects.contains(*entity));
    let roots = roots.iter().filter(|(_, node)| node.parent.is_none());
    let mut todo: Vec<(Entity, bool)> = roots.map(|(entity, _)| (entity, false)).collect();
    while let Some((entity, inherited)) = todo.pop() {
        let Ok((node, props, effects)) = objects.get_mut(entity) else {
            continue;
        };
        let is_matte = props.and_then(|p| p.matte).unwrap_or(inherited);
        if let Some(mut effects) = effects.filter(|e| e.is_matte != is_matte) {
            effects.is_matte = is_matte;
        }
        todo.extend(node.children.iter().map(|c| (*c, is_matte)));
    }
}

/// PostUpdate system: give groups to nodes that need one, and take them away again.
#[allow(clippy::type_complexity)]
pub fn update_groups(
    mut commands: Commands,
    nodes: Query<
        (
            Entity,
            &Effects,
            &UiTransform,
            Has<NestedLayer>,
            (Has<Alone>, Has<Mirrored>),
            Has<Group>,
        ),
        With<Node>,
    >,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<GroupMaterial>>,
    software: Option<Res<Software>>,
) {
    let has_gpu = software.is_none();
    let (is_direct, is_plain) = software.map_or((false, false), |s| (s.is_direct, s.is_plain));
    for (entity, effects, transform, nested, (alone, mirrored), has_group) in &nodes {
        let is_apart = nested || alone || mirrored;
        let needs_group = match is_direct {
            // Everything is drawn right into the picture of the screen, and only others get pictures of their own.
            true => alone || mirrored,
            false if is_apart || detail::is_small(transform.scale) => true,
            false if is_plain => effects.is_one(),
            false => effects.needs_group(has_gpu),
        };
        if needs_group == has_group {
            continue;
        }
        if !needs_group {
            commands.entity(entity).remove::<Group>();
            continue;
        }
        let image = images.add(texture(UVec2::ONE, TextureFormat::Rgba8UnormSrgb));
        let camera = commands
            .spawn((
                Camera2d,
                only_ui(),
                Camera {
                    clear_color: ClearColorConfig::Custom(Color::NONE),
                    is_active: false,
                    ..default()
                },
                RenderTarget::Image(ImageRenderTarget {
                    handle: image.clone(),
                    scale_factor: 1.0,
                }),
                GroupOrigin::default(),
                Drawing::default(),
            ))
            .id();
        let material = materials.add(GroupMaterial {
            shadow_atop: false,
            params: GroupParams::default(),
            content: image.clone(),
            backdrop: None,
            shadow: None,
            reflection: None,
        });
        let stand_in = commands
            .spawn((
                MaterialNode(material.clone()),
                StandsFor(entity),
                ComputedNode::default(),
                UiGlobalTransform::default(),
                InheritedVisibility::HIDDEN,
            ))
            // Bevy would lay it out if it had these.
            .remove::<(Node, Visibility)>()
            .id();
        commands.entity(entity).insert(Group {
            camera,
            stand_in,
            image,
            material,
        });
    }
}

/// The nodes that [`pick_by_window`] has given another camera, and which one they had
#[derive(Resource, Default)]
pub struct Picked(HashMap<Entity, Option<Entity>>);

/// `UiStack` groups nodes that Bevy believes to share a camera, and picks them by
/// the camera of the first one. Everything in a group has the coordinates of the
/// window, so the window's camera is the right one for all.
///
/// This doesn't count as a change, because [`arrange_groups`] puts the camera
/// back before anything is drawn. It has to know which one that was, as a node that isn't in a
/// group any more is only drawn anew if it counts as changed.
pub fn pick_by_window(
    mut picked: ResMut<Picked>,
    stack: Res<UiStack>,
    parents: Query<&ChildOf>,
    roots: Query<&Propagate<ComputedUiTargetCamera>>,
    mut nodes: Query<&mut ComputedUiTargetCamera>,
) {
    picked.0.clear();
    for range in &stack.partition {
        let Some(first) = stack.uinodes.get(range.start) else {
            continue;
        };
        let root = parents.iter_ancestors(*first).last().unwrap_or(*first);
        let root = std::iter::once(*first)
            .chain(parents.iter_ancestors(*first))
            .find(|e| roots.contains(*e))
            .unwrap_or(root);
        if let (Ok(base), Ok(mut camera)) = (roots.get(root), nodes.get_mut(*first))
            && camera.get() != base.0.get()
        {
            picked.0.insert(*first, camera.get());
            *camera.bypass_change_detection() = base.0;
        }
    }
}

/// Bevy has no other way to make one. It would have to come from the parent.
pub(super) fn target_camera(camera: Entity) -> ComputedUiTargetCamera {
    let mut target = ComputedUiTargetCamera::default();
    let field = target.field_mut("camera");
    match field.and_then(|f| f.try_downcast_mut::<Option<Entity>>()) {
        Some(field) => *field = Some(camera),
        None => unreachable!("Bevy's ComputedUiTargetCamera has changed"),
    }
    target
}

/// Something drawn by a camera.
struct Drawn {
    stack_index: u32,
    rect: Rect,
    /// The group that this stands in for.
    group: Option<usize>,
}

/// What [`arrange_groups`] finds out about a group on its way through the tree.
struct Arrangement {
    entity: Entity,
    camera: Entity,
    /// The camera that draws the parent.
    parent_camera: Entity,
    /// The camera of the window, or of the plane of an outer layer.
    base_camera: Entity,
    depth: isize,
    /// It is what others show, or in that.
    is_early: bool,
    /// What the nodes in it cover.
    bounds: Rect,
    /// Something is drawn in it. Glass that is only that needs no texture and no pass for it.
    has_content: bool,
}

/// Where a group is drawn that can be seen.
struct Placed {
    bounds: Rect,
    drawing: Drawing,
}

/// PostUpdate system: letters in pictures that are made smaller can't use the strips of pixels.
#[cfg(feature = "gpu")]
pub fn mark_reduced(
    cameras: Query<(Entity, &Drawing), (With<GroupOrigin>, Changed<Drawing>)>,
    mut commands: Commands,
) {
    for (camera, drawing) in &cameras {
        let is_reduced = bevy::ui_render::IsReduced(drawing.reduction().is_some());
        commands.entity(camera).insert(is_reduced);
    }
}

/// PostUpdate system: decide what is drawn where. This runs after layout.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn arrange_groups(
    roots: Query<(Entity, &Propagate<ComputedUiTargetCamera>), With<Node>>,
    children: Query<&Children>,
    nodes: Query<
        (
            &ComputedNode,
            &UiGlobalTransform,
            &ComputedStackIndex,
            &InheritedVisibility,
            Option<&CalculatedClip>,
            (Option<&BoxShadow>, Option<&Outline>),
            (
                Option<&BackgroundColor>,
                Option<&BackgroundGradient>,
                (Has<Edges>, Has<MatterLook>),
                Has<Splash>,
            ),
            Option<&BorderColor>,
            Has<Text>,
            Has<ImageNode>,
        ),
        With<Node>,
    >,
    groups: Query<(&Group, &Effects, Option<&LayerProps>)>,
    // Whether it is drawn on its own for a picture, or because others show it
    alone: Query<Has<Alone>, Or<(With<Alone>, With<Mirrored>)>>,
    mut targets: Query<&mut ComputedUiTargetCamera, With<Node>>,
    infos: Query<&ComputedUiRenderTargetInfo>,
    hdr: Query<(), With<Hdr>>,
    mut cameras: Query<(
        &mut Camera,
        &mut RenderTarget,
        &mut GroupOrigin,
        &mut Drawing,
    )>,
    mut stand_ins: Query<
        (
            &mut ComputedNode,
            &mut UiGlobalTransform,
            &mut ComputedStackIndex,
            &mut InheritedVisibility,
            &mut ComputedUiTargetCamera,
            Option<&CalculatedClip>,
            Option<&Backdrop>,
            Option<&ShadowBlur>,
        ),
        Without<Node>,
    >,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<GroupMaterial>>,
    (device, software): (Option<Res<RenderDevice>>, Option<Res<Software>>),
    mut commands: Commands,
    (mut had_groups, screens, picked): (Local<bool>, Option<Res<Screens>>, Res<Picked>),
) {
    // Without groups, Bevy's own choice of cameras is right.
    if groups.is_empty() && !std::mem::take(&mut *had_groups) {
        return;
    }
    *had_groups = !groups.is_empty();

    let mut found: Vec<Arrangement> = Vec::new();
    let mut drawn: HashMap<Entity, Vec<Drawn>> = HashMap::new();

    // Parents come before their children. Each node knows the innermost group
    // that it is in.
    let mut todo: Vec<(Entity, Entity, Option<usize>)> = roots
        .iter()
        .filter_map(|(entity, camera)| Some((entity, camera.0.get()?, None)))
        .collect();
    while let Some((entity, base_camera, mut inside)) = todo.pop() {
        let camera_of = |found: &Vec<Arrangement>, group: Option<usize>| {
            group.map_or(base_camera, |g| found[g].camera)
        };
        if let Ok((group, ..)) = groups.get(entity) {
            let (parent_camera, depth) = (
                camera_of(&found, inside),
                inside.map_or(0, |g| found[g].depth),
            );
            let is_mirrored = alone.get(entity).is_ok_and(|is_picture| !is_picture);
            found.push(Arrangement {
                entity,
                camera: group.camera,
                parent_camera,
                base_camera,
                depth: depth + 1,
                is_early: is_mirrored || inside.is_some_and(|g| found[g].is_early),
                bounds: Rect::EMPTY,
                has_content: false,
            });
            inside = Some(found.len() - 1);
        }
        let camera = camera_of(&found, inside);
        if let Ok(mut target) = targets.get_mut(entity) {
            // Making one takes much longer than looking, and this is so for each node in each frame.
            match picked.0.get(&entity) {
                // Only put back
                Some(old) if *old == Some(camera) => {
                    *target.bypass_change_detection() = target_camera(camera);
                }
                Some(_) => *target = target_camera(camera),
                None if target.get() != Some(camera) => *target = target_camera(camera),
                None => {}
            }
        }
        if let Ok((
            node,
            transform,
            index,
            visible,
            clip,
            (shadow, outline),
            (color, gradient, (has_edges, has_matter), has_splash),
            border,
            text,
            image,
        )) = nodes.get(entity)
            && visible.get()
            && !node.is_empty()
        {
            let draws = text
                || image
                || has_edges
                || has_matter
                || has_splash
                || color.is_some_and(|c| !c.is_fully_transparent())
                || gradient.is_some_and(|g| !g.0.is_empty())
                || border.is_some_and(|c| !c.is_fully_transparent())
                || outline.is_some()
                || shadow.is_some_and(|s| !s.is_empty());
            let is_glass = groups.get(entity).is_ok_and(|(_, e, _)| e.has_backdrop());
            if draws || is_glass {
                let extra = shadow.map_or(0.0, |s| shadow_extent(s, node));
                let line = node.outline_width() + node.outline_offset();
                let extra = extra.max(line);
                let rect = clipped(aabb(transform, node.size / 2.0 + extra), clip);
                if let Some(group) = inside {
                    found[group].bounds = found[group].bounds.union(rect);
                    found[group].has_content |= draws;
                }
                drawn.entry(camera).or_default().push(Drawn {
                    stack_index: index.0,
                    rect,
                    group: None,
                });
            }
        }
        if let Ok(children) = children.get(entity) {
            todo.extend(children.iter().map(|c| (c, base_camera, inside)));
        }
    }

    // What is in a group is also in the groups around it. Outer ones come first.
    let by_camera: HashMap<Entity, usize> = found
        .iter()
        .enumerate()
        .map(|(i, g)| (g.camera, i))
        .collect();
    for i in (0..found.len()).rev() {
        let mut bounds = found[i].bounds;
        if let (Ok((_, effects, _)), Ok(info)) =
            (groups.get(found[i].entity), infos.get(found[i].entity))
        {
            bounds = effects.drawn_rect(bounds, info.scale_factor());
        }
        let index = nodes.get(found[i].entity).map_or(0, |n| n.2.0);
        drawn
            .entry(found[i].parent_camera)
            .or_default()
            .push(Drawn {
                stack_index: index,
                rect: bounds,
                group: Some(i),
            });
        if let Some(parent) = by_camera.get(&found[i].parent_camera) {
            found[*parent].bounds = found[*parent].bounds.union(bounds);
            found[*parent].has_content |= !bounds.is_empty();
        }
    }

    let effects_of = |i: usize| {
        groups
            .get(found[i].entity)
            .ok()
            .map(|(_, effects, _)| effects)
    };
    let has_panes = (0..found.len()).any(|i| effects_of(i).is_some_and(|e| e.glass.is_some()));
    let is_glass = |i: usize| effects_of(i).is_some_and(Effects::has_backdrop);
    let most = if has_panes { MAX_PANES } else { MAX_LEVELS };
    let mut levels = vec![0; found.len()];
    for drawn in drawn.values_mut() {
        drawn.sort_by_key(|d| d.stack_index);
        for (group, level) in glass_levels(drawn, most, is_glass) {
            levels[group] = level;
        }
    }

    // What the main camera draws, or an outer layer
    let screen_of = |info: &ComputedUiRenderTargetInfo, camera: Entity| {
        let all = screens.as_ref().and_then(|s| s.drawn_by(camera));
        all.unwrap_or_else(|| Rect::from_corners(Vec2::ZERO, info.physical_size().as_vec2()))
    };
    // What isn't on the screen can have a shadow that is.
    let seen = |arrangement: &Arrangement, effects: &Effects, info: &ComputedUiRenderTargetInfo| {
        let bounds = arrangement.bounds;
        let screen = screen_of(info, arrangement.base_camera);
        let nearby = effects.drawn_rect(screen, info.scale_factor());
        bounds.intersect(nearby.union(screen))
    };
    let visible: Vec<Option<Rect>> = found
        .iter()
        .map(|arrangement| {
            let (_, effects, _) = groups.get(arrangement.entity).ok()?;
            let (node, transform, ..) = nodes.get(arrangement.entity).ok()?;
            let info = infos.get(arrangement.entity).ok()?;
            let bounds = match alone.contains(arrangement.entity) {
                // Also what isn't on the screen, for a picture of it
                true => {
                    let node = aabb(transform, node.size / 2.0);
                    capture::reach(arrangement.bounds, node, info.scale_factor())
                }
                false => seen(arrangement, effects, info),
            };
            (!bounds.is_empty()).then_some(bounds)
        })
        .collect();
    let scale_of = |i: usize| {
        let node = nodes.get(found[i].entity);
        node.map_or(1.0, |n| detail::scale_of(n.1.matrix2))
    };
    let wanted = visible.iter().enumerate().filter_map(|(i, bounds)| {
        let size = (*bounds)?.size();
        Some(detail::wanted_pixels(scale_of(i), size))
    });
    let share = detail::share(wanted.sum());
    let mut placed: Vec<Option<Placed>> = Vec::with_capacity(found.len());
    for (i, arrangement) in found.iter().enumerate() {
        let place = |bounds: Rect| {
            // Pictures of what is alone are those of the window, whatever it is in.
            let around = match alone.contains(arrangement.entity) {
                true => Raster::default(),
                false => drawn_around(arrangement, &by_camera, &placed),
            };
            // The texture covers whole pixels, so that text stays sharp.
            let image = around.part(bounds, 1.0);
            let scale = scale_of(i);
            let density = detail::density(scale, bounds.size(), share, around.density);
            let drawn = if density == around.density {
                image
            } else {
                let (node, transform, ..) = nodes.get(arrangement.entity).ok()?;
                let corner = transform.transform_point2(-node.size / 2.0);
                let old = cameras.get(arrangement.camera).ok()?.3.drawn;
                Raster::large(bounds, corner, scale, density, old.size)
            };
            Some(Placed {
                bounds,
                drawing: Drawing { drawn, image },
            })
        };
        let new = visible[i].and_then(place);
        placed.push(new);
    }

    let glass: Vec<Glass> = found
        .iter()
        .enumerate()
        .filter_map(|(i, arrangement)| {
            let (_, effects, _) = groups.get(arrangement.entity).ok()?;
            let (node, transform, _, _, clip, ..) = nodes.get(arrangement.entity).ok()?;
            let info = infos.get(arrangement.entity).ok()?;
            if !effects.has_backdrop() || seen(arrangement, effects, info).is_empty() {
                return None;
            }
            let scale = info.scale_factor();
            let look = effects.capture(scale);
            let screen = screen_of(info, arrangement.base_camera);
            let rect = clipped(aabb(transform, node.size / 2.0), clip).intersect(screen);
            Some(Glass {
                group: i,
                camera: arrangement.parent_camera,
                level: levels[i],
                blur: look.blur,
                sharp: look.sharp,
                is_coarse: look.is_coarse,
                needed: rect.inflate(look.edge),
                around: drawn_around(arrangement, &by_camera, &placed),
            })
        })
        .collect();
    // Each group's stand-in may have an image already, which only one capture can go on using.
    let mut taken: HashSet<AssetId<Image>> = HashSet::new();
    let mut captures: HashMap<usize, (Backdrop, bool)> = HashMap::new();
    for shared in share_captures(&glass) {
        let first = &glass[shared.glass[0]];
        let mut reuse = |of: &dyn Fn(&Backdrop) -> Option<Handle<Image>>| {
            let old = shared.glass.iter().find_map(|g| {
                let (group, ..) = groups.get(found[glass[*g].group].entity).ok()?;
                let old = of(stand_ins.get(group.stand_in).ok()?.6?)?;
                (!taken.contains(&old.id())).then_some(old)
            });
            let image =
                old.unwrap_or_else(|| images.add(texture(UVec2::ONE, TextureFormat::Rgba16Float)));
            taken.insert(image.id());
            image
        };
        let image = reuse(&|b| Some(b.image.clone()));
        let reflection = first.sharp.map(|sharp| {
            let image = reuse(&|b| b.reflection.as_ref().map(|r| r.0.clone()));
            (image, sharp)
        });
        // The blur removes detail, so it doesn't need all pixels.
        let density = first.around.density;
        let step = blur_step(first.blur * density);
        let part = first.around.part(shared.needed, step);
        let mut resize = |image: &Handle<Image>, blur: f32| {
            let size = part.size / blur_step(blur * density) as u32;
            resize(&mut images, image, size, TextureFormat::Rgba16Float)
        };
        let mut is_new = resize(&image, first.blur);
        if let Some((image, sharp)) = &reflection {
            is_new |= resize(image, *sharp);
        }
        let backdrop = Backdrop {
            image,
            region: part.region(),
            blur: first.blur,
            reflection,
            is_coarse: first.is_coarse,
            level: first.level,
        };
        for g in shared.glass {
            captures.insert(glass[g].group, (backdrop.clone(), is_new));
        }
    }

    for (i, arrangement) in found.iter().enumerate() {
        let Ok((group, effects, layer)) = groups.get(arrangement.entity) else {
            continue;
        };
        let Ok((node, transform, index, _, clip, ..)) = nodes.get(arrangement.entity) else {
            continue;
        };
        let Ok(info) = infos.get(arrangement.entity) else {
            continue;
        };
        let Ok((mut camera, mut target, mut origin, mut drawing)) = cameras.get_mut(group.camera)
        else {
            continue;
        };
        let Ok((
            mut size,
            mut place,
            mut z,
            mut visible,
            mut parent,
            old_clip,
            old_backdrop,
            old_shadow,
        )) = stand_ins.get_mut(group.stand_in)
        else {
            continue;
        };

        let is_alone = alone.get(arrangement.entity).unwrap_or_default();
        let is_visible = placed[i].is_some();
        visible.set_if_neq(if is_visible {
            InheritedVisibility::VISIBLE
        } else {
            InheritedVisibility::HIDDEN
        });
        // Others may want the picture of a pane, even if there is nothing in it.
        let has_content = arrangement.has_content
            || effects.glass.is_none()
            || alone.contains(arrangement.entity);
        if camera.is_active != (is_visible && has_content) {
            camera.is_active = is_visible && has_content;
        }
        let Some(Placed {
            bounds,
            drawing: new,
        }) = placed[i]
        else {
            if old_backdrop.is_some() {
                commands.entity(group.stand_in).remove::<Backdrop>();
            }
            if old_shadow.is_some() {
                commands.entity(group.stand_in).remove::<ShadowBlur>();
            }
            continue;
        };

        let image = new.image;
        let region = image.region();
        // It draws into a texture of its own first, which can be larger than the one that it ends
        // up in, see `reduce` in `backdrop.rs`.
        let drawn_size = new.drawn.size;
        let scale = info.scale_factor();
        let is_glowing = effects.drop_shadow.is_some_and(|s| s.glow > 0.0);
        let format = layer
            .and_then(|props| {
                let class = TransformStyle::from_class(props.class.as_deref());
                props.format.clone().or(class.format)
            })
            // Bloom needs what is brighter than white, also if the screen can't show that.
            .unwrap_or(
                if is_glowing || hdr.contains(arrangement.base_camera) && !is_alone {
                    ByoTextureFormat::Rgba16Float
                } else {
                    ByoTextureFormat::Rgba8UnormSrgb
                },
            );
        let size_of_image = if has_content { image.size } else { UVec2::ONE };
        let recreated = resize(&mut images, &group.image, size_of_image, format.to_wgpu());
        if hdr.contains(group.camera) != format.is_hdr() {
            let mut camera = commands.entity(group.camera);
            if format.is_hdr() {
                camera.insert(Hdr);
            } else {
                camera.remove::<Hdr>();
            }
        }
        // Bevy would only notice the new size in the next frame.
        let camera_info = camera.computed.target_info.as_ref();
        if camera_info.is_none_or(|i| i.physical_size != drawn_size || i.scale_factor != scale) {
            camera.computed.target_info = Some(RenderTargetInfo {
                physical_size: drawn_size,
                scale_factor: scale,
            });
        }
        if let RenderTarget::Image(image) = &*target
            && image.scale_factor != scale
        {
            *target = RenderTarget::Image(ImageRenderTarget {
                handle: group.image.clone(),
                scale_factor: scale,
            });
        }
        // Inner groups first, and all before the planes and the window.
        let earlier = if arrangement.is_early { EARLIER } else { 0 };
        let order = -1 - arrangement.depth - earlier;
        if camera.order != order {
            camera.order = order;
        }
        origin.set_if_neq(GroupOrigin(region.min));
        drawing.set_if_neq(new);

        let quad = effects.drawn_rect(bounds, scale).union(region);
        let quad = Rect::from_corners(quad.min.floor(), quad.max.ceil());
        if size.size != quad.size() {
            size.size = quad.size();
        }
        place.set_if_neq(UiGlobalTransform::from_translation(quad.center()));
        z.set_if_neq(ComputedStackIndex(index.0));
        parent.set_if_neq(target_camera(arrangement.parent_camera));
        // The content is clipped already, but not what is seen through it.
        if old_clip != clip {
            let mut stand_in = commands.entity(group.stand_in);
            match clip {
                Some(clip) => stand_in.insert(clip.clone()),
                None => stand_in.remove::<CalculatedClip>(),
            };
        }

        let mut backdrop = None;
        let mut new_backdrop = false;
        if let Some((new, is_new)) = captures.remove(&i) {
            // A material only knows the textures that it was made with.
            let images = |b: &Backdrop| b.images().map(|i| i.0.id()).collect::<Vec<_>>();
            new_backdrop = is_new || old_backdrop.map(images) != Some(images(&new));
            if old_backdrop != Some(&new) {
                commands.entity(group.stand_in).insert(new.clone());
            }
            backdrop = Some(new);
        } else if old_backdrop.is_some() {
            commands.entity(group.stand_in).remove::<Backdrop>();
        }

        let mut shadow = None;
        let mut new_shadow = false;
        let shadow_rect = effects.shadow_rect(bounds, scale);
        if let (Some(drop), Some(rect)) = (effects.drop_shadow, shadow_rect) {
            // In pixels of the content
            let density = image.density;
            let blur = drop.blur * scale * density;
            let step = blur_step(blur);
            let at = image.part(rect, step);
            let image = match old_shadow {
                Some(old) => old.image.clone(),
                None => images.add(texture(UVec2::ONE, TextureFormat::Rgba16Float)),
            };
            new_shadow = resize(
                &mut images,
                &image,
                at.size / step as u32,
                TextureFormat::Rgba16Float,
            );
            let start = (at.min - drop.offset * scale - region.min) * density;
            let new = ShadowBlur {
                image: image.clone(),
                content: group.image.clone(),
                region: Rect::from_corners(start, start + at.size.as_vec2()),
                blur,
                is_glow: drop.glow > 0.0,
            };
            if old_shadow != Some(&new) {
                commands.entity(group.stand_in).insert(new);
            }
            shadow = Some((image, at.region(), drop.color));
        } else if old_shadow.is_some() {
            commands.entity(group.stand_in).remove::<ShadowBlur>();
        }
        let is_shaped = shadow.is_some();
        // Without this, it falls on everything.
        let can_be_atop = device
            .as_ref()
            .map_or(software.is_some(), |d| gpu::can_be_atop(d));
        let shadow_atop = can_be_atop && effects.drop_shadow.is_some_and(|s| s.atop);
        let line = |line: Option<Line>| match line.filter(|_| is_shaped) {
            Some(line) => (as_linear(line.color), line.width.physical(scale)),
            None => (Vec4::ZERO, 0.0),
        };
        let (outer, inner) = (line(effects.outlines.outer), line(effects.outlines.inner));

        let to_node = transform.try_inverse().unwrap_or_default();
        let as_vec4 = |r: Rect| r.min.extend(r.width()).extend(r.height());
        let radius = node.border_radius;
        let params = GroupParams {
            quad: as_vec4(quad),
            content: as_vec4(region),
            shadow: shadow.as_ref().map_or(Vec4::ONE, |s| as_vec4(s.1)),
            shadow_color: shadow.as_ref().map_or(Vec4::ZERO, |s| as_linear(s.2)),
            outer: outer.0,
            inner: inner.0,
            line_widths: Vec2::new(outer.1, inner.1),
            backdrop: backdrop.as_ref().map_or(Vec4::ONE, |b| as_vec4(b.region)),
            to_node: Vec4::from_array(to_node.matrix2.to_cols_array()),
            to_node_offset: to_node.translation,
            half_size: node.size / 2.0,
            radius: Vec4::new(
                radius.top_left.x,
                radius.top_right.x,
                radius.bottom_right.x,
                radius.bottom_left.x,
            ),
            opacity: effects.opacity.clamp(0.0, 1.0),
            saturate: effects.backdrop_saturate.max(0.0),
            refraction: effects.refraction * scale,
            bevel: (effects.bevel * scale).max(1.0),
            has_backdrop: backdrop.is_some() as u32,
            mirror: match effects.mirrors() {
                true => effects.mirror.min(2.0),
                false => 0.0,
            },
            edge: match effects.bubble > 0.0 {
                true => super::relief::bubble_depth(node.size * effects.arms(), scale),
                false => (super::relief::edge(effects.relief) * scale).max(1.0),
            },
            reach: match effects.bubble > 0.0 {
                true => BUBBLE_REACH * scale,
                false => MIRROR_REACH,
            },
            bubble: super::relief::bubble_strength(effects.bubble),
            ripple: effects.ripple.clamp(0.0, 1.0),
            unit: scale,
            is_light: f32::from(u8::from(crate::style::theme::current().is_light)),
            emerge: effects.emerge.clamp(0.0, 1.0),
            clip_corners: f32::from(u8::from(effects.clip_corners)),
            emerge_flat: f32::from(u8::from(effects.emerge_flat)),
            has_content: f32::from(u8::from(has_content)),
            cross: effects.cross,
            curl: effects.curl.map_or(-1.0, |c| c.clamp(0.0, 1.0)),
            curl_side: if effects.curl_from_left { -1.0 } else { 1.0 },
            invert: f32::from(u8::from(effects.backdrop_invert)),
            glass: effects
                .glass
                .map_or(Vec3::ZERO, |g| {
                    Vec3::new(g.strength, g.lines, g.shadow * scale)
                })
                .extend(effects.drop_shadow.map_or(0.0, |s| s.glow)),
            glass_tint: effects.glass.map_or(Vec4::ZERO, |g| as_linear(g.tint)),
        };
        // A material holds on to the textures it was made with.
        let old = materials.get(&group.material);
        if (recreated
            || new_backdrop
            || new_shadow
            || old.is_none_or(|m| m.params != params || m.shadow_atop != shadow_atop))
            && let Some(mut material) = materials.get_mut(&group.material)
        {
            material.params = params;
            material.shadow_atop = shadow_atop;
            material.reflection = backdrop.as_ref().map(|b| match &b.reflection {
                Some((image, _)) => image.clone(),
                None => b.image.clone(),
            });
            material.backdrop = backdrop.map(|b| b.image);
            material.shadow = shadow.map(|s| s.0);
        }
    }
}

fn as_linear(color: Color) -> Vec4 {
    color.to_linear().to_vec4()
}

/// PostUpdate system: outlines of nodes, unless they follow the shape of a group. This runs
/// before layout.
pub fn update_outlines(
    mut commands: Commands,
    nodes: Query<(
        Entity,
        &Effects,
        &ComputedUiRenderTargetInfo,
        Option<&Outline>,
    )>,
) {
    for (entity, effects, info, old) in &nodes {
        let outlines = effects.outlines;
        let new = if effects.drop_shadow.is_some() {
            None
        } else if let Some(line) = outlines.outer {
            Some((line, 0.0))
        } else {
            outlines.inner.map(|line| (line, -1.0))
        };
        // Bevy multiplies lengths by the scale.
        let scale = info.scale_factor().max(0.01);
        let new = new.map(|(line, offset)| {
            let width = line.width.physical(scale) / scale;
            Outline::new(Val::Px(width), Val::Px(offset * width), line.color)
        });
        if old != new.as_ref() {
            match new {
                Some(outline) => commands.entity(entity).insert(outline),
                None => commands.entity(entity).remove::<Outline>(),
            };
        }
    }
}

/// The pixels of what a group is put into.
fn drawn_around(
    arrangement: &Arrangement,
    by_camera: &HashMap<Entity, usize>,
    placed: &[Option<Placed>],
) -> Raster {
    let parent = by_camera.get(&arrangement.parent_camera);
    let parent = parent.and_then(|p| placed.get(*p)?.as_ref());
    parent.map_or_else(Raster::default, |p| p.drawing.drawn)
}

/// Decide which glass can share a capture of what is behind it. `drawn` is what one
/// camera draws, in that order. Returns groups and their levels.
///
/// A new level begins where glass covers something that was drawn since the last
/// capture. So any number of pieces of glass next to each other need one capture,
/// and glass on glass needs two. There are at most `most` of them.
fn glass_levels(
    drawn: &[Drawn],
    most: usize,
    is_glass: impl Fn(usize) -> bool,
) -> Vec<(usize, usize)> {
    let mut levels = Vec::new();
    let mut captured: Option<usize> = None;
    let mut level = 0;
    for (i, item) in drawn.iter().enumerate() {
        let Some(group) = item.group.filter(|g| is_glass(*g)) else {
            continue;
        };
        let overlaps = |d: &Drawn| !d.rect.intersect(item.rect).is_empty();
        match captured {
            Some(first) if level + 1 >= most || !drawn[first..i].iter().any(overlaps) => {}
            Some(_) => {
                level += 1;
                captured = Some(i);
            }
            None => captured = Some(i),
        }
        levels.push((group, level));
    }
    levels
}

/// A piece of glass that needs to know what is behind it.
struct Glass {
    group: usize,
    camera: Entity,
    level: usize,
    blur: f32,
    sharp: Option<f32>,
    is_coarse: bool,
    /// What it can show, in physical pixels of the window
    needed: Rect,
    /// The pixels of what it is drawn into
    around: Raster,
}

/// One capture, for all glass that is listed (as indices)
struct Shared {
    glass: Vec<usize>,
    needed: Rect,
    /// How many pixels it would be without sharing
    apart: f32,
}

/// Let glass share a capture with other glass if that isn't larger than one for each of them.
/// Buttons next to each other show nearly the same surroundings, and windows at two ends of the
/// screen don't.
///
/// This doesn't change what one sees: glass of a level sees the same drawing anyway.
fn share_captures(glass: &[Glass]) -> Vec<Shared> {
    let mut captures: Vec<Shared> = Vec::new();
    for (i, item) in glass.iter().enumerate() {
        let area = item.needed.size().element_product();
        let with = captures.iter_mut().find(|c| {
            let first = &glass[c.glass[0]];
            let all = c.needed.union(item.needed);
            (first.camera, first.level) == (item.camera, item.level)
                && (first.blur, first.sharp, first.is_coarse)
                    == (item.blur, item.sharp, item.is_coarse)
                && all.size().element_product() <= c.apart + area
                && all.size().max_element() * item.around.density + TEXTURE_STEP + 1.0
                    <= MAX_TEXTURE_SIZE as f32
        });
        match with {
            Some(capture) => {
                capture.glass.push(i);
                capture.needed = capture.needed.union(item.needed);
                capture.apart += area;
            }
            None => captures.push(Shared {
                glass: vec![i],
                needed: item.needed,
                apart: area,
            }),
        }
    }
    captures
}

/// Give an image another size or format. Returns whether that was necessary.
pub(super) fn resize(
    images: &mut Assets<Image>,
    handle: &Handle<Image>,
    size: UVec2,
    format: TextureFormat,
) -> bool {
    let is_right = images
        .get(handle)
        .is_some_and(|i| i.size() == size && i.texture_descriptor.format == format);
    if !is_right && let Some(mut image) = images.get_mut(handle) {
        *image = texture(size, format);
    }
    !is_right
}

/// How many pixels in a row become one in the texture of a blurred backdrop.
pub fn blur_step(blur: f32) -> f32 {
    match blur {
        b if b >= 16.0 => 8.0,
        b if b >= 8.0 => 4.0,
        b if b >= 4.0 => 2.0,
        _ => 1.0,
    }
}

/// The rectangle that a transformed one is in.
pub(crate) fn aabb(transform: &UiGlobalTransform, half: Vec2) -> Rect {
    let m = transform.affine().matrix2;
    let half = m.x_axis.abs() * half.x + m.y_axis.abs() * half.y;
    Rect::from_center_half_size(transform.affine().translation, half)
}

/// What is left of a rectangle after clipping.
pub(crate) fn clipped(rect: Rect, clip: Option<&CalculatedClip>) -> Rect {
    let Some(clip) = clip else {
        return rect;
    };
    let Some(clips) = clip.rects() else {
        return Rect::EMPTY;
    };
    clips.iter().fold(rect, |rect, clip| {
        // It is infinite along an axis that doesn't clip, which one can't calculate with.
        let far = Vec2::splat(1e6);
        let clip_rect = Rect {
            min: clip.rect.min.clamp(-far, far),
            max: clip.rect.max.clamp(-far, far),
        };
        if clip_rect.is_empty() {
            return Rect::EMPTY;
        }
        let to_window = UiGlobalTransform::from(
            clip.world_to_clip_local.inverse() * Affine2::from_translation(clip_rect.center()),
        );
        rect.intersect(aabb(&to_window, clip_rect.half_size()))
    })
}

/// How far shadows reach beyond a node, in physical pixels.
pub(super) fn shadow_extent(shadows: &BoxShadow, node: &ComputedNode) -> f32 {
    let scale = 1.0 / node.inverse_scale_factor;
    let px = |val: Val| match val {
        Val::Px(px) => px * scale,
        Val::Percent(p) => p / 100.0 * node.size.max_element(),
        _ => 0.0,
    };
    let reach = shadows.iter().map(|s| {
        let offset = px(s.x_offset).abs().max(px(s.y_offset).abs());
        offset + px(s.spread_radius).max(0.0) + 3.0 * px(s.blur_radius)
    });
    reach.fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_are_cut_off_in_a_texture() {
        let mut effects = Effects::default();
        assert!(!effects.needs_group(true));
        effects.clip_corners = true;
        assert!(effects.needs_group(true) && !effects.has_backdrop());
    }

    #[test]
    fn only_a_gpu_needs_a_picture_to_invert_it() {
        let effects = Effects {
            backdrop_invert: true,
            ..Effects::default()
        };
        assert!(effects.has_backdrop() && !effects.has_glass());
        assert!(effects.needs_group(true) && !effects.needs_group(false));
    }

    #[test]
    fn panes_are_glass_with_a_shadow() {
        let pane = Pane {
            strength: 1.0,
            tint: Color::WHITE,
            lines: 1.0,
            shadow: 20.0,
        };
        let effects = Effects {
            glass: Some(pane),
            ..Effects::default()
        };
        assert!(effects.has_backdrop() && effects.needs_group(true));
        assert!(effects.capture(1.0).is_coarse && !Effects::default().capture(1.0).is_coarse);
        let node = Rect::new(100.0, 100.0, 200.0, 200.0);
        let drawn = effects.drawn_rect(node, 2.0);
        assert_eq!(drawn, Rect::new(50.0, 50.0, 250.0, 250.0));
        assert_eq!(Effects::default().drawn_rect(node, 2.0), node);
    }

    fn drawn(items: &[(f32, f32, bool)]) -> Vec<Drawn> {
        let items = items.iter().enumerate();
        items
            .map(|(i, (from, to, glass))| Drawn {
                stack_index: i as u32,
                rect: Rect::new(*from, 0.0, *to, 10.0),
                group: glass.then_some(i),
            })
            .collect()
    }

    fn levels(items: &[(f32, f32, bool)]) -> Vec<usize> {
        let levels = glass_levels(&drawn(items), MAX_LEVELS, |_| true);
        levels.into_iter().map(|(_, level)| level).collect()
    }

    #[test]
    fn glass_shares_captures() {
        let page = (0.0, 100.0, false);
        // Next to each other
        assert_eq!(
            levels(&[page, (0.0, 10.0, true), (20.0, 30.0, true)]),
            [0, 0]
        );
        // On top of each other
        assert_eq!(
            levels(&[page, (0.0, 20.0, true), (10.0, 30.0, true)]),
            [0, 1]
        );
        // Something else in between only matters where it is
        let between = (40.0, 50.0, false);
        assert_eq!(
            levels(&[page, (0.0, 10.0, true), between, (20.0, 30.0, true)]),
            [0, 0]
        );
        assert_eq!(
            levels(&[page, (0.0, 10.0, true), between, (45.0, 60.0, true)]),
            [0, 1]
        );
        assert_eq!(levels(&[(0.0, 10.0, true); 5]), [0, 1, 2, 2, 2]);
        // Windows of glass can be on top of more others.
        let deep = glass_levels(&drawn(&[(0.0, 10.0, true); 10]), MAX_PANES, |_| true);
        let deep: Vec<usize> = deep.into_iter().map(|(_, level)| level).collect();
        assert_eq!(deep, [0, 1, 2, 3, 4, 5, 6, 7, 7, 7]);
    }

    #[test]
    fn glass_next_to_each_other_shares_one_texture() {
        let glass = |x: f32, level, blur| Glass {
            group: 0,
            camera: Entity::PLACEHOLDER,
            level,
            blur,
            sharp: None,
            is_coarse: false,
            needed: Rect::new(x, 0.0, x + 100.0, 100.0),
            around: Raster::default(),
        };
        let shared = |glass: &[Glass]| -> Vec<Vec<usize>> {
            let captures = share_captures(glass);
            captures.into_iter().map(|c| c.glass).collect()
        };
        let row: Vec<Glass> = (0..5).map(|i| glass(i as f32 * 20.0, 0, 2.0)).collect();
        assert_eq!(shared(&row), [[0, 1, 2, 3, 4]]);
        assert_eq!(share_captures(&row)[0].needed.width(), 180.0);
        // Too far away, with something else drawn in between, and another blur
        let others = [
            glass(0.0, 0, 2.0),
            glass(900.0, 0, 2.0),
            glass(20.0, 1, 2.0),
            glass(20.0, 0, 8.0),
            glass(40.0, 0, 2.0),
        ];
        assert_eq!(shared(&others), [vec![0, 4], vec![1], vec![2], vec![3]]);
    }
}
