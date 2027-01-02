//! Finds out what each camera draws, as the systems of Bevy and ours do it that bring this to the GPU.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::asset::AssetId;
use bevy::color::Mix as _;
use bevy::ecs::entity::EntityHashMap;
use bevy::ecs::system::SystemParam;
use bevy::image::ImageSampler;
use bevy::math::{Affine2, FloatOrd};
use bevy::prelude::*;
use bevy::text::{
    ComputedTextBlock, GlyphFont, RunGeometry, Strikethrough, StrikethroughColor, TextLayoutInfo,
    Underline, UnderlineColor,
};
use bevy::ui::widget::TextShadow;
use bevy::ui::{
    BorderGradient, CalculatedClip, ComputedStackIndex, ComputedUiRenderTargetInfo,
    ComputedUiTargetCamera, InterpolationColorSpace, ResolvedBorderRadius, UiGlobalTransform,
    VisualBox,
};
use byo_raster::{
    Border, Clip, ClipShape, Corners, Fill, Glyph, Glyphs, Gradient, Group as DrawnGroup, IRect,
    Item, Look, Mask, Mix, Opaque, Picture, Ramp, RoundBox, Scrolled, Shadow, Way,
};

use super::Software;
use super::pictures::Pictures;
use crate::engine::collect::{sliced, tiled};
use crate::gpu::{MaterialNode, MeshMaterial3d, StandardMaterial};
use crate::props::view::ViewProps;
use crate::render::detail::Raster;
use crate::render::edges::EdgesMaterial;
use crate::render::group::{Backdrop, Effects, Group, GroupMaterial, Line, StandsFor, Width};
use crate::render::layer::LayerRender;
use crate::render::relief::ReliefMaterial;
use crate::render::splash::SplashMaterial;
use crate::scale::Scale;
use crate::screens::Screens;
use crate::scroll::OverscrollState;
use crate::style::theme;
use crate::text::sharp::Sharp;
use crate::text::{Dots, DrawnMarks};

/// The order of what belongs to one node, from the back to the front, as Bevy has it
mod order {
    pub const SHADOW: u8 = 0;
    pub const INVERT: u8 = 1;
    pub const BACKGROUND: u8 = 2;
    pub const BORDER: u8 = 3;
    pub const GRADIENT: u8 = 4;
    pub const BORDER_GRADIENT: u8 = 5;
    pub const IMAGE: u8 = 6;
    pub const MATERIAL: u8 = 7;
    pub const MARKS: u8 = 8;
    pub const TEXT: u8 = 9;
    pub const LINES: u8 = 10;
    pub const CARETS: u8 = 11;
}

type NodeParts = (
    Entity,
    &'static ComputedNode,
    &'static UiGlobalTransform,
    &'static ComputedStackIndex,
    &'static InheritedVisibility,
    &'static ComputedUiTargetCamera,
    Option<&'static CalculatedClip>,
    Option<&'static ComputedUiRenderTargetInfo>,
    (
        Option<&'static BackgroundColor>,
        Option<&'static BorderColor>,
        Option<&'static Outline>,
        Option<&'static BoxShadow>,
        Option<&'static BackgroundGradient>,
        Option<&'static BorderGradient>,
        Option<&'static ImageNode>,
        Has<TextLayoutInfo>,
    ),
    (
        Option<&'static MaterialNode<EdgesMaterial>>,
        Option<&'static MaterialNode<ReliefMaterial>>,
        Option<&'static MaterialNode<SplashMaterial>>,
        Option<&'static MaterialNode<GroupMaterial>>,
        Option<&'static Backdrop>,
        Option<&'static ViewProps>,
    ),
);

type TextParts = (
    Ref<'static, TextLayoutInfo>,
    &'static ComputedTextBlock,
    Ref<'static, TextColor>,
    Option<&'static DrawnMarks>,
    Option<&'static Dots>,
    Option<&'static TextShadow>,
    Option<&'static Sharp>,
);

type SectionParts = (
    Ref<'static, TextColor>,
    Has<Underline>,
    Option<&'static UnderlineColor>,
    Has<Strikethrough>,
    Option<&'static StrikethroughColor>,
);

#[derive(SystemParam)]
pub struct Parts<'w, 's> {
    nodes: Query<'w, 's, NodeParts>,
    texts: Query<'w, 's, TextParts>,
    sections: Query<'w, 's, SectionParts>,
    /// For what is drawn without groups
    effects: Query<
        'w,
        's,
        (
            &'static Effects,
            &'static ComputedNode,
            &'static UiGlobalTransform,
        ),
    >,
    groups: Query<'w, 's, (), With<Group>>,
    stand_ins: Query<'w, 's, &'static StandsFor>,
    /// What can be scrolled, and how far it is pulled over its end
    lists: Query<
        'w,
        's,
        (
            &'static ComputedNode,
            &'static UiGlobalTransform,
            &'static Node,
            Option<&'static CalculatedClip>,
            (&'static UiTransform, Has<OverscrollState>),
        ),
    >,
    parents: Query<'w, 's, &'static ChildOf>,
    layers: Query<'w, 's, &'static LayerRender>,
    planes: Query<
        'w,
        's,
        (
            &'static GlobalTransform,
            &'static InheritedVisibility,
            &'static MeshMaterial3d<StandardMaterial>,
        ),
    >,
    images: Res<'w, Assets<Image>>,
    screens: Option<Res<'w, Screens>>,
    scale: Option<Res<'w, Scale>>,
    standard: Res<'w, Assets<StandardMaterial>>,
    edges: Option<Res<'w, Assets<EdgesMaterial>>>,
    reliefs: Option<Res<'w, Assets<ReliefMaterial>>>,
    splashes: Option<Res<'w, Assets<SplashMaterial>>>,
    materials: Option<Res<'w, Assets<GroupMaterial>>>,
}

impl Parts<'_, '_> {
    /// Each pixel that is drawn is one of a display, and that is upright.
    fn is_exact(&self) -> bool {
        let is_scaled = (self.scale.as_ref()).is_some_and(|scale| scale.drawn != scale.shown);
        let screens = self.screens.iter().flat_map(|screens| screens.iter());
        !is_scaled && screens.into_iter().all(|s| s.turn == 0 && s.zoom <= 1.0)
    }
}

/// What a camera draws into
#[derive(Clone, Copy, Debug)]
pub struct Target {
    pub raster: Raster,
    pub size: UVec2,
    /// For planes in space: from the world to the camera, and how many pixels something is that is as large as far away
    pub space: Option<(Mat4, f32)>,
}

impl Target {
    /// From the window to its pixels
    fn place(&self) -> Affine2 {
        let density = self.raster.density;
        Affine2::from_scale_angle_translation(Vec2::splat(density), 0.0, -self.raster.min * density)
    }

    fn bounds(&self) -> IRect {
        IRect::new(0, 0, self.size.x as i32, self.size.y as i32)
    }
}

/// What something gets from all that it is in, if there are no groups
#[derive(Clone)]
struct Around {
    opacity: f32,
    /// In the window
    shapes: Vec<ClipShape>,
}

#[derive(Default)]
struct Letters {
    /// As in the theme
    subpixels: Option<bool>,
    /// How much larger they are than they were laid out
    times: f32,
    glyphs: Arc<Glyphs>,
    shadow: Option<(Color, Arc<Glyphs>)>,
}

/// What is kept from one time to the next
#[derive(Default)]
pub struct Kept {
    masks: HashMap<(AssetId<Image>, [u32; 4]), Arc<Mask>>,
    letters: EntityHashMap<Letters>,
    fine: Fine,
    /// How many there were after the last time that someone has looked
    checked: usize,
}

impl Kept {
    /// A picture with letters is gone, or there are too many.
    pub fn forget(&mut self, is_gone: impl Fn(AssetId<Image>) -> bool) {
        self.masks.retain(|(image, _), _| !is_gone(*image));
    }

    /// Look which texts are still there, once there are many.
    pub fn clean(&mut self, most: usize, is_there: impl Fn(Entity) -> bool) {
        if self.letters.len() > most.max(self.checked * 2) {
            self.letters.retain(|entity, _| is_there(*entity));
            self.checked = self.letters.len();
        }
    }
}

/// An item with where it is in the order, and what it is glass of
pub struct Placed {
    order: (u32, u32, u8),
    pub item: Item,
    pub backdrop: Option<Backdrop>,
}

pub fn corners(radius: &ResolvedBorderRadius) -> Corners {
    Corners([
        radius.top_left,
        radius.top_right,
        radius.bottom_right,
        radius.bottom_left,
    ])
}

fn light(color: Color, opacity: f32) -> Vec4 {
    let color = color.to_linear().to_vec4();
    color.truncate().extend(color.w * opacity)
}

fn is_plain(matrix: Mat2) -> bool {
    matrix.abs_diff_eq(Mat2::IDENTITY, 1e-5)
}

/// All that the cameras in `targets` draw
pub fn collect(
    parts: &Parts,
    targets: &EntityHashMap<Target>,
    main: Option<Entity>,
    software: &Software,
    pictures: &mut Pictures,
    kept: &mut Kept,
) -> EntityHashMap<Vec<Placed>> {
    let mut found: EntityHashMap<Vec<Placed>> = EntityHashMap::default();
    let mut around: EntityHashMap<Around> = EntityHashMap::default();
    let space = |(camera, target): (&Entity, &Target)| {
        let space = Space {
            into: *camera,
            rank: u32::MAX,
            place: target.place(),
            bounds: target.bounds(),
            opacity: 1.0,
            clip: None,
        };
        (*camera, space)
    };
    let mut spaces: EntityHashMap<Space> = targets.iter().map(space).collect();
    if let Some((main, target)) = main.and_then(|m| Some((m, targets.get(&m)?))) {
        for (plane, rank) in planes(parts, target).iter().zip(0..) {
            // What is tilted needs a picture in any case.
            if software.is_direct && plane.tilt.is_none() {
                let space = plane.space(main, target, rank);
                spaces.insert(plane.layer.camera, space);
                continue;
            }
            found.entry(main).or_default().push(Placed {
                order: (rank, 0, 0),
                item: plane.item(pictures),
                backdrop: None,
            });
        }
    }
    let mut lists = EntityHashMap::default();
    let surface = theme::current().color("surface").unwrap_or(Color::BLACK);
    for node in &parts.nodes {
        let (entity, computed, _, _, visible, camera, clip, ..) = node;
        if !visible.get() || computed.is_empty() {
            continue;
        }
        if clip.is_some_and(CalculatedClip::is_fully_clipped) {
            continue;
        }
        let Some(space) = camera.get().and_then(|c| spaces.get(&c)) else {
            continue;
        };
        let around = match software.is_direct {
            true => around_of(parts, entity, &mut around),
            false => None,
        };
        let opacity = around.as_ref().map_or(1.0, |a| a.opacity) * space.opacity;
        if opacity <= 0.003 {
            continue;
        }
        let scrolled = (software.paper).and_then(|_| list_of(parts, entity, &mut lists));
        let scrolled = scrolled.and_then(|list| list.in_space(space));
        let mut items = NodeItems {
            scrolled,
            parts,
            software,
            pictures,
            kept,
            to: found.entry(space.into).or_default(),
            opacity,
            shapes: around.map_or_else(Vec::new, |a| a.shapes),
            space,
            surface,
            entity,
            counts: [0; 12],
        };
        items.add(node);
    }
    for items in found.values_mut() {
        items.sort_by_key(|i| i.order);
    }
    found
}

/// What effects of something and of all that it is in do to it, as far as that is possible without drawing it on its own
fn around_of(parts: &Parts, entity: Entity, known: &mut EntityHashMap<Around>) -> Option<Around> {
    let mut path = Vec::new();
    let mut at = Some(entity);
    let mut around = Around {
        opacity: 1.0,
        shapes: Vec::new(),
    };
    while let Some(entity) = at {
        if let Some(found) = known.get(&entity) {
            around = found.clone();
            break;
        }
        path.push(entity);
        if parts.groups.contains(entity) {
            // Its picture gets the rest.
            break;
        }
        at = parts.parents.get(entity).ok().map(ChildOf::parent);
    }
    for entity in path.into_iter().rev() {
        if let Ok((effects, node, transform)) = parts.effects.get(entity)
            && !parts.groups.contains(entity)
        {
            around.opacity *= effects.opacity.clamp(0.0, 1.0) * effects.emerge.clamp(0.0, 1.0);
            let shape = RoundBox {
                min: -node.size / 2.0,
                max: node.size / 2.0,
                corners: corners(&node.border_radius),
            };
            if let Some(curl) = effects.curl
                && let Some(to_local) = transform.try_inverse()
            {
                // Without a picture of its own, it can't be bent, so one sees the side that one sees more of.
                let is_right = (curl < 0.5) != effects.curl_from_left;
                let shape = RoundBox {
                    min: Vec2::new(if is_right { 0.0 } else { shape.min.x }, shape.min.y),
                    max: Vec2::new(if is_right { shape.max.x } else { 0.0 }, shape.max.y),
                    corners: Corners::default(),
                };
                around.shapes.push(ClipShape { to_local, shape });
            }
            if effects.clip_corners
                && !shape.corners.is_zero()
                && let Some(to_local) = transform.try_inverse()
            {
                around.shapes.push(ClipShape { to_local, shape });
            }
        }
        known.insert(entity, around.clone());
    }
    Some(around)
}

/// The part of the window in which one sees a list, and how far what is in it has moved, in pixels of the window
#[derive(Clone, Copy)]
struct List {
    part: Rect,
    by: Vec2,
}

impl List {
    fn in_space(&self, space: &Space) -> Option<Scrolled> {
        let matrix = space.place.matrix2;
        let density = matrix.x_axis.x;
        if !matrix.abs_diff_eq(Mat2::from_diagonal(Vec2::splat(density)), 1e-5) {
            return None;
        }
        let place = |at| space.place.transform_point2(at);
        Some(Scrolled {
            part: IRect::of_middles(place(self.part.min), place(self.part.max)),
            by: (self.by * density).round().as_ivec2(),
        })
    }
}

/// The closest list around something that is scrolled. Lists can be in each other.
fn list_of(parts: &Parts, entity: Entity, known: &mut EntityHashMap<Option<List>>) -> Option<List> {
    let mut path = Vec::new();
    let mut list = None;
    let mut at = entity;
    while let Ok(parent) = parts.parents.get(at).map(ChildOf::parent) {
        if let Some(found) = known.get(&parent) {
            list = *found;
            break;
        }
        path.push(parent);
        at = parent;
    }
    for entity in path.into_iter().rev() {
        if let Ok((computed, place, node, clip, (pulled, is_pulled))) = parts.lists.get(entity) {
            let mut by = -computed.scroll_position;
            if node.direction == InlineDirection::Rtl {
                by.x = -by.x;
            }
            if is_pulled {
                // All of it is moved then.
                let pixels = |v: Val| match v {
                    Val::Px(v) => (v / computed.inverse_scale_factor).round(),
                    _ => 0.0,
                };
                let to = pulled.translation;
                by += Vec2::new(pixels(to.x), pixels(to.y));
            }
            if by != Vec2::ZERO && is_plain(place.matrix2) {
                let (half, at) = (computed.size / 2.0, place.translation);
                let border = computed.border;
                let mut part =
                    Rect::from_corners(at - half + border.min_inset, at + half - border.max_inset);
                for rect in clip.and_then(CalculatedClip::rects).into_iter().flatten() {
                    if is_plain(rect.world_to_clip_local.matrix2) {
                        let at = rect.world_to_clip_local.translation;
                        let rect = Rect::from_corners(rect.rect.min - at, rect.rect.max - at);
                        part = part.intersect(rect);
                    }
                }
                let around = list.map_or(Vec2::ZERO, |l: List| l.by);
                list = Some(List {
                    part,
                    by: around + by,
                });
            }
        }
        known.insert(entity, list);
    }
    list
}

/// Where a layer at the top level is, which is behind everything else. They are in space.
struct Plane<'a> {
    layer: &'a LayerRender,
    /// From the pixels of its picture to those of the camera
    place: Affine2,
    /// If it is tilted, so that a part of it is farther away: where it is, and from there to the pixels of its picture
    tilt: Option<(IVec2, Vec2, Mat3)>,
    size: Vec2,
    opacity: f32,
}

/// What is far away comes first.
fn planes<'a>(parts: &'a Parts, target: &Target) -> Vec<Plane<'a>> {
    let Some((to_camera, focus)) = target.space else {
        return Vec::new();
    };
    let middle = target.size.as_vec2() / 2.0;
    let mut found = Vec::new();
    for layer in &parts.layers {
        let Ok((place, visible, material)) = parts.planes.get(layer.plane) else {
            continue;
        };
        let material = parts.standard.get(&material.0);
        let (Some(material), true) = (material, visible.get()) else {
            continue;
        };
        let seen = |x: f32, y: f32| {
            let size = Vec2::new(layer.width as f32, layer.height as f32);
            let at = Vec2::new(x - 0.5, 0.5 - y) * size * crate::WORLD_SCALE;
            let at = to_camera.transform_point3(place.transform_point(at.extend(0.0)));
            let far = -at.z;
            (far > 0.01).then(|| (Vec2::new(at.x, -at.y) / far * focus + middle, far))
        };
        let sides = [(0.0, 0.5), (1.0, 0.5), (0.5, 0.0), (0.5, 1.0), (0.5, 0.5)];
        let [
            Some(left),
            Some(right),
            Some(above),
            Some(below),
            Some((_, far)),
        ] = sides.map(|(x, y)| seen(x, y))
        else {
            continue;
        };
        let size = parts.images.get(&layer.image);
        let size = size.map_or(Vec2::ONE, |i| i.size().as_vec2());
        let across = (right.0 - left.0) / size.x;
        let down = (below.0 - above.0) / size.y;
        let mut matrix = Mat2::from_cols(across, down);
        let center = (left.0 + right.0) / 2.0;
        let mut corner = center - matrix * (size / 2.0);
        // Nearly the same pixels should be exactly these, or text in it isn't sharp.
        if matrix.abs_diff_eq(Mat2::IDENTITY, 0.5 / size.max_element().max(1.0)) {
            matrix = Mat2::IDENTITY;
            corner = (center - size / 2.0).round();
        }
        let plane = Plane {
            layer,
            tilt: tilt(
                place,
                &to_camera,
                size,
                (layer.width, layer.height),
                focus,
                middle,
            ),
            place: Affine2 {
                matrix2: matrix,
                translation: corner,
            },
            size,
            opacity: material.base_color.alpha().clamp(0.0, 1.0),
        };
        // As Bevy does it, see `render/stack.rs`
        found.push((far - material.depth_bias, plane));
    }
    found.sort_by_key(|(far, _)| std::cmp::Reverse(FloatOrd(*far)));
    found.into_iter().map(|(_, plane)| plane).collect()
}

/// How a layer that is `logical` large, and whose picture has `size` pixels, is seen if it isn't parallel to the picture of the
/// camera. `focus` is how many pixels away from it the camera is, and `middle` is where it looks to.
fn tilt(
    place: &GlobalTransform,
    to_camera: &Mat4,
    size: Vec2,
    logical: (u32, u32),
    focus: f32,
    middle: Vec2,
) -> Option<(IVec2, Vec2, Mat3)> {
    let logical = Vec2::new(logical.0 as f32, logical.1 as f32) * crate::WORLD_SCALE;
    let at = |x: f32, y: f32| {
        let at = Vec2::new(x - 0.5, 0.5 - y) * logical;
        to_camera.transform_point3(place.transform_point(at.extend(0.0)))
    };
    let corner = at(0.0, 0.0);
    let (right, down) = (
        (at(1.0, 0.0) - corner) / size.x,
        (at(0.0, 1.0) - corner) / size.y,
    );
    let far = -at(0.5, 0.5).z;
    let differs = (right.z * size.x).abs() + (down.z * size.y).abs();
    if far <= 0.01 || differs * size.max_element() < 0.25 * far {
        // No pixel of it would be elsewhere.
        return None;
    }
    // A point is divided by how far away it is afterwards.
    let seen = |v: Vec3| {
        let (x, y) = (focus * v.x - middle.x * v.z, -focus * v.y - middle.y * v.z);
        Vec3::new(x, y, -v.z)
    };
    let matrix = Mat3::from_cols(seen(right), seen(down), seen(corner));
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let mut found = [Vec2::ZERO; 4];
    for ((x, y), found) in corners.into_iter().zip(&mut found) {
        let at = matrix * (Vec2::new(x, y) * size).extend(1.0);
        if at.z <= 0.01 {
            return None;
        }
        *found = at.truncate() / at.z;
    }
    let min = found.into_iter().reduce(Vec2::min).unwrap_or_default();
    let max = found.into_iter().reduce(Vec2::max).unwrap_or_default();
    let min = (min - 1.0).floor();
    if matrix.determinant().abs() < 1e-9 {
        // One sees it from the side.
        return None;
    }
    let back = matrix.inverse() * Mat3::from_translation(min);
    let all = (max + 1.0).ceil() - min;
    // What is in front of the camera counts as more than 0.
    let side = (back * ((found[0] + found[2]) / 2.0 - min).extend(1.0))
        .z
        .signum();
    Some((min.as_ivec2(), all, back * side))
}

impl Plane<'_> {
    fn item(&self, pictures: &mut Pictures) -> Item {
        let (size, tilt) = match self.tilt {
            Some((_, size, tilt)) => (size, Some(tilt)),
            None => (self.size, None),
        };
        let half = size / 2.0;
        let group = DrawnGroup {
            cross: 0.0,
            size,
            content: Some((pictures.id(self.layer.image.id()), Vec2::ZERO, self.size)),
            opaque: Opaque::default(),
            to_node: Affine2::from_translation(-half),
            node: RoundBox {
                min: -half,
                max: half,
                corners: Corners::default(),
            },
            tilt,
            opacity: self.opacity,
            clips_corners: false,
            emerge: 1.0,
            is_emerge_flat: false,
            curl: None,
            backdrop: None,
            shadow: None,
            outer: (Vec4::ZERO, 0.0),
            inner: (Vec4::ZERO, 0.0),
            is_light: false,
            unit: 1.0,
        };
        let key = (self.layer.plane.to_bits(), 0);
        let look = Look::Group(Box::new(group));
        let place = match self.tilt {
            Some((min, ..)) => Affine2::from_translation(min.as_vec2()),
            None => self.place,
        };
        Item::new(key, place, Clip::all(), look)
    }

    /// What is in it, if it is drawn right into the picture of the main camera
    fn space(&self, into: Entity, target: &Target, rank: u32) -> Space {
        let to_local = self.place.inverse();
        Space {
            into,
            rank,
            place: self.place,
            bounds: target.bounds(),
            opacity: self.opacity,
            clip: Some(ClipShape {
                to_local,
                shape: RoundBox::new(self.size, Corners::default()),
            }),
        }
    }
}

/// Where the nodes of a camera are drawn
#[derive(Clone)]
struct Space {
    into: Entity,
    /// What has a higher one is in front.
    rank: u32,
    /// From the window to the pixels
    place: Affine2,
    bounds: IRect,
    opacity: f32,
    /// In the pixels
    clip: Option<ClipShape>,
}

type NodeItem<'a> =
    <<NodeParts as bevy::ecs::query::QueryData>::ReadOnly as bevy::ecs::query::QueryData>::Item<
        'a,
        'a,
    >;

/// Makes the items of a node
struct NodeItems<'a, 'w, 's> {
    parts: &'a Parts<'w, 's>,
    software: &'a Software,
    pictures: &'a mut Pictures,
    kept: &'a mut Kept,
    to: &'a mut Vec<Placed>,
    opacity: f32,
    /// What it is cut off by, in the window
    shapes: Vec<ClipShape>,
    space: &'a Space,
    scrolled: Option<Scrolled>,
    /// The color of windows
    surface: Color,
    entity: Entity,
    /// How many there are so far at each place in the order
    counts: [u32; 12],
}

impl NodeItems<'_, '_, '_> {
    fn put(&mut self, order: (u32, u8), place: Affine2, clip: &Clip, look: Look) {
        // Others of the same node can come and go without this being another one.
        let count = &mut self.counts[usize::from(order.1)];
        let key = (self.entity.to_bits(), u32::from(order.1) << 16 | *count);
        *count += 1;
        let mut item = Item::new(key, self.space.place * place, clip.clone(), look);
        item.scrolled = self.scrolled;
        if item.bounds().touches(&self.space.bounds) {
            self.to.push(Placed {
                order: (self.space.rank, order.0, order.1),
                item,
                backdrop: None,
            });
        }
    }

    fn clip(&self, clip: Option<&CalculatedClip>) -> Clip {
        let mut all = Clip::all();
        let back = self.space.place.inverse();
        for rect in clip.and_then(CalculatedClip::rects).into_iter().flatten() {
            let to_local = rect.world_to_clip_local * back;
            if is_plain(to_local.matrix2) {
                let (min, max) = (rect.rect.min, rect.rect.max);
                let at = to_local.translation;
                all.rect = all.rect.intersect(&IRect::of_middles(min - at, max - at));
                continue;
            }
            // What is only cut off at two sides goes on without an end at the others, which has no middle to measure from.
            let end = Vec2::splat(ENDLESS);
            all.shapes.push(ClipShape {
                to_local,
                shape: RoundBox {
                    min: rect.rect.min.clamp(-end, end),
                    max: rect.rect.max.clamp(-end, end),
                    corners: Corners::default(),
                },
            });
        }
        all.shapes.extend(self.space.clip.clone());
        all.shapes.extend(self.shapes.iter().map(|s| ClipShape {
            to_local: s.to_local * back,
            shape: s.shape,
        }));
        all
    }

    fn add(&mut self, node: NodeItem) {
        let (entity, node, transform, stack, _, _, clip, info, looks, materials) = node;
        let (background, border, outline, shadows, gradient, border_gradient, image, has_text) =
            looks;
        let (edges, relief, splash, group, backdrop, props) = materials;
        let clip = self.clip(clip);
        let place = Affine2::from(*transform);
        if let Some(material) = group {
            self.group(stack.0, material, backdrop, &clip);
            return;
        }
        // From the middle to the upper left corner
        let place = place * Affine2::from_translation(-node.size / 2.0);
        let shape = RoundBox::new(node.size, corners(&node.border_radius));
        let opacity = self.opacity;
        let is_simple = self.software.is_simple;
        let scale = info.map_or(1.0, |i| i.scale_factor());
        let window = info.map_or(Vec2::ONE, |i| i.physical_size().as_vec2());

        let effects = self.parts.effects.get(entity).ok().map(|e| e.0);
        let has_group = self.parts.groups.contains(entity);
        if effects.is_some_and(|e| e.backdrop_invert) && !has_group && opacity >= 0.5 {
            self.put((stack.0, order::INVERT), place, &clip, Look::Invert(shape));
        }
        let is_bubble = effects.is_some_and(|e| e.bubble > 0.0) && !has_group;
        let effects =
            effects.filter(|_| self.software.is_plain || (self.software.is_direct && !has_group));
        if let Some(effects) = effects.filter(|_| !has_group) {
            self.soft_shadow(stack.0, effects, node, scale, place, shape, &clip);
        }
        let is_above = shadows.is_some_and(|shadows| {
            self.shadows(stack.0, shadows, node, scale, window, props, place, &clip)
        });
        if is_bubble && !is_above {
            self.bubble_shadow(stack.0, scale, place, shape, &clip);
        }
        let background = background.map_or(Color::NONE, |b| b.0);
        let background = match effects {
            Some(effects) => soft_background(background, effects, self.surface, is_simple),
            None => background,
        };
        // Without relief, nothing needs to know where the light is.
        // With only black and white, it would be a few stray dots, and with few colors, also colored ones around bubbles.
        let is_rough = self.software.is_mono() || is_bubble && self.software.is_rough();
        let relief = relief.filter(|_| !is_simple && !is_rough);
        if !background.is_fully_transparent() {
            let look = Look::Fill(Fill {
                shape,
                color: light(background, opacity),
                is_inverted: false,
            });
            self.put((stack.0, order::BACKGROUND), place, &clip, look);
        }
        let inset = &node.border;
        let widths = inset
            .min_inset
            .extend(inset.max_inset.x)
            .extend(inset.max_inset.y);
        if widths != Vec4::ZERO
            && let Some(b) = border
        {
            let colors = [b.left, b.top, b.right, b.bottom].map(|c| light(c, opacity));
            if colors.iter().any(|c| c.w > 0.0) {
                let look = Look::Border(Border {
                    shape,
                    widths,
                    colors,
                });
                self.put((stack.0, order::BORDER), place, &clip, look);
            }
        }
        if let Some(outline) = outline
            && node.outline_width() > 0.0
            && !outline.color.is_fully_transparent()
        {
            let size = node.outlined_node_size();
            let mut shape = RoundBox::new(size, corners(&node.outline_radius()));
            let by = (node.size - size) / 2.0;
            (shape.min, shape.max) = (shape.min + by, shape.max + by);
            self.line(
                stack.0,
                place,
                shape,
                node.outline_width(),
                outline.color,
                &clip,
            );
        }
        if let Some(effects) = effects {
            self.soft_lines(
                stack.0,
                effects,
                scale,
                place,
                shape,
                outline.is_some(),
                &clip,
            );
        }
        for gradient in gradient.iter().flat_map(|g| &g.0) {
            let look = drawn_gradient(gradient, node, scale, window, shape, opacity);
            if let Some(look) = look {
                let look = Look::Gradient(look);
                self.put((stack.0, order::GRADIENT), place, &clip, look);
            }
        }
        for gradient in border_gradient.iter().flat_map(|g| &g.0) {
            // There are no borders with more than a color here, so they get the one in the middle.
            let look = drawn_gradient(gradient, node, scale, window, shape, opacity);
            if let Some(color) = look.and_then(|l| l.ramp.middle())
                && widths != Vec4::ZERO
            {
                let look = Look::Border(Border {
                    shape,
                    widths,
                    colors: [color; 4],
                });
                self.put((stack.0, order::BORDER_GRADIENT), place, &clip, look);
            }
        }
        if let Some(image) = image {
            self.image(stack.0, image, node, place, &clip);
        }
        let material = (stack.0, order::MATERIAL);
        if let Some(look) = relief.and_then(|m| self.parts.reliefs.as_ref()?.get(&m.0)) {
            let mut look = look.drawn(shape);
            look.color.w *= opacity;
            self.put(material, place, &clip, Look::Relief(Arc::new(look)));
        }
        if let Some(look) = edges.and_then(|m| self.parts.edges.as_ref()?.get(&m.0)) {
            let matrix = (self.space.place * place).matrix2;
            let pace = match is_plain(matrix) {
                true => 1.0,
                false => 1.0 / matrix.determinant().abs().sqrt().max(1e-3),
            };
            let mut look = look.drawn(shape, widths, pace);
            if opacity < 1.0 {
                let rings = look.rings.iter_mut().flat_map(|r| [&mut r.0, &mut r.1]);
                let lines = look.lines.iter_mut().map(|l| &mut l.0);
                let checks = look.checks.iter_mut().flat_map(|c| [&mut c.0, &mut c.1]);
                let all = rings.chain(lines).chain(checks);
                all.for_each(|color| color.w *= opacity);
            }
            self.put(material, place, &clip, Look::Edges(look));
        }
        if let Some(look) = splash.and_then(|m| self.parts.splashes.as_ref()?.get(&m.0)) {
            let mut look = look.drawn(shape);
            look.color.w *= opacity;
            self.put(material, place, &clip, Look::Splash(look));
        }
        if has_text {
            let place = place * Affine2::from_translation(node.content_box().min + node.size / 2.0);
            self.text(stack.0, place, &clip);
        }
    }

    fn line(
        &mut self,
        stack: u32,
        place: Affine2,
        shape: RoundBox,
        width: f32,
        color: Color,
        clip: &Clip,
    ) {
        let look = Look::Border(Border {
            shape,
            widths: Vec4::splat(width),
            colors: [light(color, self.opacity); 4],
        });
        self.put((stack, order::BORDER), place, clip, look);
    }

    /// Returns whether it is far above others, so that it has a [crisp one](Self::crisp_shadow).
    #[allow(clippy::too_many_arguments)]
    fn shadows(
        &mut self,
        stack: u32,
        shadows: &BoxShadow,
        node: &ComputedNode,
        scale: f32,
        window: Vec2,
        props: Option<&ViewProps>,
        place: Affine2,
        clip: &Clip,
    ) -> bool {
        let size = node.size;
        let resolve = |val: Val, all: f32| {
            val.resolve(scale, all, window, node.em_size, node.rem_size)
                .unwrap_or(0.0)
        };
        let radii = corners(&node.border_radius);
        // See `rings.rs`.
        let has_own = props.is_some_and(|p| p.tw_ring.is_some());
        let ours = shadows.len() - usize::from(has_own).min(shadows.len());
        let is_crisp = self.software.paper.is_some_and(|p| !p.is_smooth());
        let mut is_above = false;
        if is_crisp {
            // How high something is above others. All windows have large shadows, but that of the one in front is much darker.
            let all = shadows.iter().filter_map(|s| {
                let blur = resolve(s.blur_radius, size.x) / scale;
                let wide = if s.color.alpha() > 0.6 { 4.0 } else { 2.0 };
                (blur > 10.0 && !s.color.is_fully_transparent()).then_some(wide)
            });
            if let Some(wide) = all.reduce(f32::max) {
                let wide = (wide * scale).round().max(1.0);
                self.crisp_shadow(stack, wide, size, radii, place, clip);
                is_above = true;
            }
        }
        for (i, shadow) in shadows.iter().enumerate() {
            let blur = resolve(shadow.blur_radius, size.x);
            let spread = resolve(shadow.spread_radius, size.x);
            if shadow.color.is_fully_transparent()
                || ((self.software.is_simple || is_crisp) && blur > 0.0)
            {
                continue;
            }
            let (new, radii) = if i < ours && spread > 0.0 && blur <= 0.0 {
                let round = |r: Vec2| match r.min_element() > 0.0 {
                    true => r + spread,
                    false => r,
                };
                (size + 2.0 * spread, Corners(radii.0.map(round)))
            } else {
                let ratio = (spread + size.x) / size.x;
                let more = Vec2::new(spread, size.y * ratio - size.y);
                (size + more, Corners(radii.0.map(|r| r * ratio)))
            };
            if new.min_element() <= 0.0 {
                continue;
            }
            let offset = Vec2::new(
                resolve(shadow.x_offset, size.x),
                resolve(shadow.y_offset, size.y),
            );
            let min = offset + (size - new) / 2.0;
            let look = Look::Shadow(Shadow {
                shape: RoundBox {
                    min,
                    max: min + new,
                    corners: radii,
                },
                blur,
                color: light(shadow.color, self.opacity),
            });
            self.put((stack, order::SHADOW), place, clip, look);
        }
        is_above
    }

    /// A soft shadow would only be dirt on a screen with few colors. Instead, things that are above others have one with sharp
    /// edges at the right and below, as on the first desktops. That of the window in front is wider.
    #[allow(clippy::too_many_arguments)]
    fn crisp_shadow(
        &mut self,
        stack: u32,
        wide: f32,
        size: Vec2,
        corners: Corners,
        place: Affine2,
        clip: &Clip,
    ) {
        let look = Look::Fill(Fill {
            shape: RoundBox {
                min: Vec2::splat(wide),
                max: size + wide,
                corners,
            },
            color: Vec4::W,
            is_inverted: false,
        });
        let count = self.to.len();
        self.put((stack, order::SHADOW), place, clip, look);
        let is_new = self.to.len() > count;
        // Every other pixel, so that one still sees what is below
        if let Some(new) = self.to.last_mut().filter(|_| is_new) {
            new.item.dots = Some(1.0);
        }
    }

    /// A bubble is only a bit above what is around it, so with few colors it has a thin line at the right and below: gray if there is
    /// one, or else black. If edges can be smooth, it is only a bit darker than what is there. One can see through bubbles, so nothing
    /// of it may be below them.
    fn bubble_shadow(
        &mut self,
        stack: u32,
        scale: f32,
        place: Affine2,
        shape: RoundBox,
        clip: &Clip,
    ) {
        let Some(paper) = self.software.paper else {
            return;
        };
        let is_light = crate::style::theme::current().is_light;
        let color = match paper.is_smooth() {
            true => Vec4::W * if is_light { 0.35 } else { 0.6 },
            // On something dark, gray would be a light from below.
            false => {
                let gray = paper.gray().filter(|_| is_light);
                gray.map_or(Vec4::W, byo_raster::decode)
            }
        };
        let wide = scale.round().max(1.0);
        // It is the bubble, only larger at two sides, and without the bubble. So the corners have the same middle, and it touches
        // the outline everywhere. If it was the same box farther down, there would be gaps where that is steep.
        let [a, b, c, d] = shape.corners.0;
        let wider = |corner: Vec2, x: f32, y: f32| match corner.min_element() > 0.0 {
            true => corner + Vec2::new(x, y),
            false => corner,
        };
        let corners = [
            a,
            wider(b, wide, 0.0),
            wider(c, wide, wide),
            wider(d, 0.0, wide),
        ];
        let look = Look::Border(Border {
            shape: RoundBox {
                min: shape.min,
                max: shape.max + wide,
                corners: Corners(corners),
            },
            widths: Vec4::new(0.0, 0.0, wide, wide),
            colors: [color; 4],
        });
        self.put((stack, order::SHADOW), place, clip, look);
    }

    /// Without groups, a shadow of all that is drawn becomes one of the box.
    #[allow(clippy::too_many_arguments)]
    fn soft_shadow(
        &mut self,
        stack: u32,
        effects: &Effects,
        node: &ComputedNode,
        scale: f32,
        place: Affine2,
        shape: RoundBox,
        clip: &Clip,
    ) {
        let Some(shadow) = effects.drop_shadow else {
            return;
        };
        if self.software.is_simple || node.is_empty() {
            return;
        }
        let by = shadow.offset * scale;
        let look = Look::Shadow(Shadow {
            shape: RoundBox {
                min: shape.min + by,
                max: shape.max + by,
                ..shape
            },
            blur: shadow.blur * scale,
            color: light(shadow.color, self.opacity),
        });
        self.put((stack, order::SHADOW), place, clip, look);
    }

    /// Lines that groups have, or that say where glass ends
    #[allow(clippy::too_many_arguments)]
    fn soft_lines(
        &mut self,
        stack: u32,
        effects: &Effects,
        scale: f32,
        place: Affine2,
        shape: RoundBox,
        has_outline: bool,
        clip: &Clip,
    ) {
        let width = |line: &Line| match line.width {
            Width::Px(px) => px * scale,
            Width::Hairline => 1.0,
        };
        let lines = effects.outlines;
        // A group has them itself.
        if effects.drop_shadow.is_some() && !self.parts.groups.contains(self.entity) {
            if let Some(line) = lines.outer {
                let width = width(&line);
                let wider = shape.inset(Vec4::splat(-width));
                self.line(stack, place, wider, width, line.color, clip);
            }
            if let Some(line) = lines.inner {
                self.line(stack, place, shape, width(&line), line.color, clip);
            }
        }
        let is_see_through = effects.bubble > 0.0 || effects.glass.is_some();
        // The outlines of bubbles are so faint that only dots would be left of them. Light ones are fine in black and white.
        let is_rough = effects.bubble > 0.0 && self.software.is_rough();
        let is_light = crate::style::theme::current().is_light;
        let is_faint = is_rough && !(is_light && self.software.is_mono());
        let has_outline = has_outline || lines.outer.is_some() || lines.inner.is_some();
        if is_see_through && (!has_outline || is_faint) {
            let strength = if self.software.is_simple { 0.8 } else { 0.3 };
            let strength = strength * effects.bubble.clamp(0.5, 1.0);
            // With few colors, a fainter one would be dots, which are for those that can't be used.
            let strength = match is_rough {
                true => 1.0,
                false => strength,
            };
            let color = Color::srgba(0.5, 0.5, 0.5, strength);
            self.line(stack, place, shape, scale.round().max(1.0), color, clip);
        }
    }

    fn image(
        &mut self,
        stack: u32,
        image: &ImageNode,
        node: &ComputedNode,
        place: Affine2,
        clip: &Clip,
    ) {
        if image.color.is_fully_transparent() {
            return;
        }
        let Some((pixels, is_opaque)) = self.pictures.get(image.image.id(), &self.parts.images)
        else {
            return;
        };
        let asset = self.parts.images.get(&image.image);
        let is_sharp = asset.is_some_and(|i| match &i.sampler {
            ImageSampler::Descriptor(d) => {
                matches!(d.mag_filter, bevy::image::ImageFilterMode::Nearest)
            }
            ImageSampler::Default => false,
        });
        let all = pixels.size().as_vec2();
        let source = image.rect.unwrap_or(Rect::from_corners(Vec2::ZERO, all));
        let (area, inset) = match image.visual_box {
            VisualBox::ContentBox => (node.content_box(), node.content_inset()),
            VisualBox::PaddingBox => (node.padding_box(), node.border()),
            VisualBox::BorderBox => (node.border_box(), default()),
        };
        if area.size().min_element() <= 0.0 {
            return;
        }
        // In pixels from the corner of the node
        let area = Rect::from_corners(area.min + node.size / 2.0, area.max + node.size / 2.0);
        let scale = match node.inverse_scale_factor {
            inverse if inverse > 0.0 => 1.0 / inverse,
            _ => 1.0,
        };
        let parts: Vec<(Rect, Rect)> = match &image.image_mode {
            NodeImageMode::Sliced(slicer) => sliced(slicer, source, area.size() / scale),
            NodeImageMode::Tiled {
                tile_x,
                tile_y,
                stretch_value,
            } => {
                let size = area.size() / scale;
                let step =
                    |tiles: bool, own: f32, all: f32| if tiles { own * stretch_value } else { all };
                let step = Vec2::new(
                    step(*tile_x, source.width(), size.x),
                    step(*tile_y, source.height(), size.y),
                );
                tiled(source, Rect::from_corners(Vec2::ZERO, size), step)
            }
            NodeImageMode::Auto => {
                let own = source.size().max(Vec2::splat(1e-3));
                let size = own * (area.size() / own).min_element();
                let min = (area.size() - size) / 2.0;
                let to = Rect::from_corners(min / scale, (min + size) / scale);
                vec![(source, to)]
            }
            NodeImageMode::Stretch => {
                let to = Rect::from_corners(Vec2::ZERO, area.size() / scale);
                vec![(source, to)]
            }
        };
        let tint = light(image.color, self.opacity);
        let is_whole = !image.image_mode.uses_slices();
        for (mut from, to) in parts {
            if image.flip_x {
                std::mem::swap(&mut from.min.x, &mut from.max.x);
            }
            if image.flip_y {
                std::mem::swap(&mut from.min.y, &mut from.max.y);
            }
            let (min, max) = (to.min * scale + area.min, to.max * scale + area.min);
            let radii = match is_whole {
                true => {
                    let most = (max - min) / 2.0;
                    let r = &node.border_radius;
                    let (low, high) = (inset.min_inset, inset.max_inset);
                    Corners([
                        (r.top_left - low).clamp(Vec2::ZERO, most),
                        (r.top_right - Vec2::new(high.x, low.y)).clamp(Vec2::ZERO, most),
                        (r.bottom_right - high).clamp(Vec2::ZERO, most),
                        (r.bottom_left - Vec2::new(low.x, high.y)).clamp(Vec2::ZERO, most),
                    ])
                }
                false => Corners::default(),
            };
            let whole = self.space.place * place;
            let is_crisp = self.software.paper.is_some_and(|p| !p.is_smooth());
            let is_upright = whole.matrix2.abs_diff_eq(Mat2::IDENTITY, 1e-4);
            let is_all = from.min == Vec2::ZERO && from.max == all;
            if is_crisp && is_upright && is_all && is_whole {
                let size = (max - min).round().as_uvec2();
                let id = image.image.id();
                if let Some(symbol) = self.pictures.symbol(id, &self.parts.images, size) {
                    let corner = (whole.translation + min).round() - whole.translation;
                    let glyph = Glyph {
                        mask: symbol.mask,
                        at: corner + symbol.at.as_vec2(),
                        color: tint * symbol.color.extend(1.0),
                    };
                    let look = Look::Glyphs(Arc::new(Glyphs(vec![glyph])));
                    self.put((stack, order::IMAGE), place, clip, look);
                    continue;
                }
            }
            let look = Look::Picture(Picture {
                shape: RoundBox {
                    min,
                    max,
                    corners: radii,
                },
                image: pixels.clone(),
                to: (min, max),
                from: (from.min, from.max),
                tint,
                is_sharp,
                is_opaque,
            });
            self.put((stack, order::IMAGE), place, clip, look);
        }
    }

    fn group(
        &mut self,
        stack: u32,
        material: &MaterialNode<GroupMaterial>,
        backdrop: Option<&Backdrop>,
        clip: &Clip,
    ) {
        let Some(material) = self
            .parts
            .materials
            .as_ref()
            .and_then(|m| m.get(&material.0))
        else {
            return;
        };
        let (corner, mut group) = material.drawn(|image| self.pictures.id(image.id()));
        group.opacity *= self.opacity;
        let has_glass = !self.software.is_plain && !self.software.is_direct;
        let backdrop = backdrop.filter(|_| has_glass);
        if backdrop.is_none() {
            group.backdrop = None;
        } else if let Some(mirroring) = group.backdrop.as_mut().and_then(|b| b.mirroring.as_mut())
            && mirroring.bubble > 0.0
        {
            // One hardly sees what is farther away, and all of it would have to be drawn and blurred for each button.
            mirroring.reach = mirroring.reach.min(MOST_MIRRORED * group.unit);
        }
        let node = self
            .parts
            .stand_ins
            .get(self.entity)
            .map_or(self.entity, |s| s.0);
        let effects = self.parts.effects.get(node).ok().map(|e| e.0);
        let is_inverted = effects.is_some_and(|e| e.backdrop_invert);
        let only_inverts = effects.is_some_and(|e| !e.has_glass());
        let backdrop = backdrop.filter(|_| !(is_inverted && only_inverts));
        if is_inverted && backdrop.is_none() {
            group.backdrop = None;
            if group.opacity >= 0.5 {
                // What is there can be inverted where it is, without a picture of it.
                let place = Affine2::from_translation(corner) * group.to_node.inverse();
                let order = (stack, order::INVERT);
                self.put(order, place, clip, Look::Invert(group.node));
            }
        }
        if effects.is_some_and(|e| e.bubble > 0.0 && e.drop_shadow.is_none()) {
            let place = Affine2::from_translation(corner) * group.to_node.inverse();
            self.bubble_shadow(stack, group.unit, place, group.node, clip);
        }
        let key = (self.entity.to_bits(), 0);
        let place = self.space.place * Affine2::from_translation(corner);
        let mut item = Item::new(key, place, clip.clone(), Look::Group(Box::new(group)));
        item.scrolled = self.scrolled;
        if item.bounds().touches(&self.space.bounds) {
            self.to.push(Placed {
                order: (self.space.rank, stack, order::MATERIAL),
                item,
                backdrop: backdrop.cloned(),
            });
        }
    }

    /// Whether letters use the strips of pixels, which only makes sense if one that is drawn is one of the display.
    fn subpixels(&self) -> Option<bool> {
        let can = self.software.paper.is_none() && self.parts.is_exact();
        crate::style::theme::current().subpixels.filter(|_| can)
    }

    fn text(&mut self, stack: u32, place: Affine2, clip: &Clip) {
        let parts = self.parts;
        let found = parts.texts.get(self.entity);
        let Ok((info, block, color, marks, dots, shadow, sharp)) = found else {
            return;
        };
        // Letters for the size that one sees them in, if that is another one
        let (glyphs, times) = match sharp.and_then(Sharp::glyphs) {
            Some((glyphs, times)) => (glyphs, times),
            None => (&info.glyphs[..], 1.0),
        };
        let opacity = self.opacity;
        let section = |i: u32| {
            let entity = block.entities().get(i as usize)?.entity;
            parts.sections.get(entity).ok()
        };
        let shadow = shadow.filter(|s| !s.color.is_fully_transparent());
        let subpixels = self.subpixels();
        let is_new = info.is_changed()
            || color.is_changed()
            || opacity < 1.0
            || self.kept.letters.get(&self.entity).is_none_or(|l| {
                l.subpixels != subpixels
                    || l.glyphs.0.len() != glyphs.len()
                    || l.times != times
                    || l.shadow.as_ref().map(|s| s.0) != shadow.map(|s| s.color)
            })
            || (block.entities().iter())
                .any(|e| parts.sections.get(e.entity).is_ok_and(|s| s.0.is_changed()));
        if is_new {
            let (mut last, mut of_last) = (u32::MAX, Vec4::ONE);
            let all = glyphs;
            let mut glyphs = Vec::with_capacity(all.len());
            for glyph in all {
                let atlas = &glyph.atlas_info;
                if glyph.section_index != last {
                    last = glyph.section_index;
                    of_last = light(section(last).map_or(color.0, |s| s.0.0), opacity);
                }
                let at = glyph.position - atlas.rect.size() / 2.0;
                let fine = subpixels
                    .filter(|_| atlas.is_alpha_mask)
                    .and_then(|is_bgr| {
                        let font = info.fonts.get(glyph.font_index as usize)?;
                        let size = font.size * times;
                        let font = GlyphFont {
                            size,
                            ..font.clone()
                        };
                        self.kept.fine.glyph(&font, glyph.glyph, is_bgr)
                    });
                if let Some((mask, offset)) = fine {
                    let at = at - atlas.offset + offset;
                    let color = of_last;
                    glyphs.push(Glyph { mask, at, color });
                    continue;
                }
                let mask = mask(
                    &mut self.kept.masks,
                    &parts.images,
                    atlas.texture,
                    atlas.rect,
                    atlas.is_alpha_mask,
                );
                glyphs.push(Glyph {
                    mask,
                    at,
                    color: match atlas.is_alpha_mask {
                        true => of_last,
                        false => Vec4::ONE.with_w(opacity),
                    },
                });
            }
            let shadow = shadow.map(|s| {
                let color = light(s.color, opacity);
                let all = glyphs.iter().cloned().map(|g| Glyph { color, ..g });
                (s.color, Arc::new(Glyphs(all.collect())))
            });
            let letters = Letters {
                subpixels,
                times,
                glyphs: Arc::new(Glyphs(glyphs)),
                shadow,
            };
            self.kept.letters.insert(self.entity, letters);
        }
        let marks = marks.iter().flat_map(|m| &m.0);
        for mark in marks.chain(dots.iter().flat_map(|d| &d.0)) {
            let look = Look::Fill(Fill {
                shape: RoundBox {
                    min: mark.rect.min,
                    max: mark.rect.max,
                    corners: Corners::all(mark.radius),
                },
                color: light(mark.color, opacity),
                is_inverted: false,
            });
            let order = if mark.is_over {
                order::CARETS
            } else {
                order::MARKS
            };
            self.put((stack, order), place, clip, look);
        }
        let Some(letters) = self.kept.letters.get(&self.entity) else {
            return;
        };
        let smaller = Affine2::from_scale(Vec2::splat(1.0 / times));
        let (glyphs, shadowed) = (letters.glyphs.clone(), letters.shadow.clone());
        if let (Some((_, glyphs)), Some(shadow)) = (shadowed, shadow) {
            let scale = info.scale_factor;
            let place = place * Affine2::from_translation(shadow.offset * scale) * smaller;
            self.put((stack, order::TEXT), place, clip, Look::Glyphs(glyphs));
        }
        if !glyphs.0.is_empty() {
            self.put(
                (stack, order::TEXT),
                place * smaller,
                clip,
                Look::Glyphs(glyphs),
            );
        }
        for run in &info.run_geometry {
            let Some((color, underlined, under, through, over)) = section(run.section_index) else {
                continue;
            };
            let under = underlined.then(|| {
                let color = under.map_or(color.0, |c| c.0);
                (run.underline_y, run.underline_thickness, color)
            });
            let through = through.then(|| {
                let color = over.map_or(color.0, |c| c.0);
                (run.strikethrough_y, run.strikethrough_thickness, color)
            });
            for (across, width, color) in under.into_iter().chain(through) {
                let (min, max) = line_along(run, across, width.max(1.0));
                let look = Look::Fill(Fill {
                    shape: RoundBox {
                        min,
                        max,
                        corners: Corners::default(),
                    },
                    color: light(color, opacity),
                    is_inverted: false,
                });
                self.put((stack, order::LINES), place, clip, look);
            }
        }
    }
}

/// The corners of a line below, next to or through letters. In vertical text, `across` is from the left.
fn line_along(run: &RunGeometry, across: f32, width: f32) -> (Vec2, Vec2) {
    let min = match run.is_vertical {
        true => Vec2::new(across, run.bounds.min.y),
        false => Vec2::new(run.bounds.min.x, across),
    };
    let size = match run.is_vertical {
        true => Vec2::new(width, run.bounds.height()),
        false => Vec2::new(run.bounds.width(), width),
    };
    (min, min + size)
}

/// Letters with a part for each strip of a pixel
#[derive(Default)]
struct Fine {
    context: bevy::text::subpixels::FineCx,
    /// The fonts that these are of
    fonts: Vec<GlyphFont>,
    known: HashMap<(usize, u16, bool), Option<(Arc<Mask>, Vec2)>>,
}

impl Fine {
    /// More than someone sees at once, also in Chinese
    const MOST: usize = 8192;

    /// What it looks like, and where that is from where the letter begins
    fn glyph(&mut self, font: &GlyphFont, glyph: u16, is_bgr: bool) -> Option<(Arc<Mask>, Vec2)> {
        if self.known.len() > Self::MOST {
            self.known.clear();
            self.fonts.clear();
        }
        let at = self.fonts.iter().position(|known| known == font);
        let at = at.unwrap_or_else(|| {
            self.fonts.push(font.clone());
            self.fonts.len() - 1
        });
        let known = self.known.entry((at, glyph, is_bgr));
        known
            .or_insert_with(|| {
                let drawn = self.context.glyph(font, glyph)?;
                let mask = Mask::Thirds {
                    width: drawn.width,
                    parts: drawn.parts,
                    is_bgr,
                };
                let at = Vec2::new(drawn.left as f32, drawn.top as f32);
                Some((Arc::new(mask), at))
            })
            .clone()
    }
}

/// What a letter looks like, which Bevy has put into a larger picture
fn mask(
    masks: &mut HashMap<(AssetId<Image>, [u32; 4]), Arc<Mask>>,
    images: &Assets<Image>,
    atlas: AssetId<Image>,
    rect: Rect,
    is_alpha: bool,
) -> Arc<Mask> {
    let r = rect.as_urect();
    let key = (atlas, [r.min.x, r.min.y, r.max.x, r.max.y]);
    if let Some(known) = masks.get(&key) {
        return known.clone();
    }
    let size = r.size();
    let empty = || Mask::Alpha {
        width: size.x,
        alpha: vec![0; size.element_product() as usize],
    };
    let image = images.get(atlas);
    let data = image.and_then(|i| Some((i.size(), i.data.as_ref()?)));
    let Some((all, data)) = data.filter(|(all, _)| r.max.cmple(*all).all()) else {
        // It may come later.
        return Arc::new(empty());
    };
    let rows = (r.min.y..r.max.y).map(|y| {
        let start = (y * all.x + r.min.x) as usize * 4;
        data.get(start..start + size.x as usize * 4)
            .unwrap_or_default()
    });
    let pixels = rows.flat_map(|row| row.as_chunks::<4>().0);
    let mask = match is_alpha {
        true => Mask::Alpha {
            width: size.x,
            alpha: pixels.map(|p| p[3]).collect(),
        },
        false => {
            let pixels = pixels.map(|[r, g, b, a]| {
                let color = u32::from_le_bytes([*b, *g, *r, *a]);
                byo_raster::encode(multiplied(byo_raster::decode(color)))
            });
            Mask::Color(byo_raster::Pixmap::from_pixels(size, pixels.collect()))
        }
    };
    let mask = Arc::new(mask);
    masks.insert(key, mask.clone());
    mask
}

fn multiplied(color: Vec4) -> Vec4 {
    (color.truncate() * color.w).extend(color.w)
}

/// Farther than anything that can be seen, but still exact to a part of a pixel
const ENDLESS: f32 = 1e5;

/// How far away something can be that bubbles mirror, in logical pixels
const MOST_MIRRORED: f32 = 40.0;

/// One can't see through glass without groups, so it gets the color that it would have in front of the surface of a window.
fn soft_background(own: Color, effects: &Effects, surface: Color, is_simple: bool) -> Color {
    let color = match effects.glass {
        Some(glass) if own.is_fully_transparent() => glass.tint,
        _ if effects.backdrop_blur > 0.0 && !own.is_fully_transparent() => own,
        _ => return own,
    };
    let (color, below) = (color.to_linear(), surface.to_linear());
    let mixed = below.mix(&color.with_alpha(1.0), color.alpha);
    mixed.with_alpha(if is_simple { 1.0 } else { 0.94 }).into()
}

/// Colors with places in pixels. Those without one are evenly between the others.
fn stops(
    all: impl Iterator<Item = (Color, Option<f32>)>,
    length: f32,
    opacity: f32,
) -> Vec<(f32, Vec4)> {
    let all: Vec<_> = all.collect();
    let mut known: Vec<f32> = all.iter().filter_map(|s| s.1).collect();
    known.sort_by(f32::total_cmp);
    let first = known.first().map_or(0.0, |v| v.min(0.0));
    let last = known.last().map_or(length, |v| v.max(length));
    let mut known = known.into_iter();
    let mut places: Vec<Option<f32>> =
        (all.iter().map(|s| s.1.and_then(|_| known.next()))).collect();
    let Some(end) = places.len().checked_sub(1) else {
        return Vec::new();
    };
    places[0].get_or_insert(first);
    if end > 0 {
        places[end].get_or_insert(last);
    }
    let mut start = 0;
    for i in 1..places.len() {
        let Some(to) = places[i] else {
            continue;
        };
        let from = places[start].unwrap_or(0.0);
        for between in start + 1..i {
            let part = (between - start) as f32 / (i - start) as f32;
            places[between] = Some(from + (to - from) * part);
        }
        start = i;
    }
    let places = places.into_iter().map(Option::unwrap_or_default);
    places
        .zip(all.iter().map(|s| light(s.0, opacity)))
        .collect()
}

fn drawn_gradient(
    gradient: &bevy::ui::Gradient,
    node: &ComputedNode,
    scale: f32,
    window: Vec2,
    shape: RoundBox,
    opacity: f32,
) -> Option<Gradient> {
    let size = node.size;
    let resolve = |val: Val, all: f32| match val {
        Val::Auto => None,
        val => val
            .resolve(scale, all, window, node.em_size, node.rem_size)
            .ok(),
    };
    let mix = |space: InterpolationColorSpace| match space {
        InterpolationColorSpace::LinearRgba => Mix::Linear,
        InterpolationColorSpace::Srgba => Mix::Srgb,
        _ => Mix::Oklab,
    };
    let of = |stops: &[ColorStop], length: f32| {
        let all = stops.iter().map(|s| (s.color, resolve(s.point, length)));
        self::stops(all, length, opacity)
    };
    let (way, stops, space) = match gradient {
        bevy::ui::Gradient::Linear(linear) => {
            let direction = Vec2::new(linear.angle.sin(), -linear.angle.cos());
            let length = (size * direction.abs()).element_sum();
            let start = (size - direction * length) / 2.0;
            let way = Way::Linear { start, direction };
            (way, of(&linear.stops, length), linear.color_space)
        }
        bevy::ui::Gradient::Radial(radial) => {
            let (em, rem) = (node.em_size, node.rem_size);
            let center = radial.position.resolve(scale, size, window, em, rem);
            let radius = radial.shape.resolve(center, scale, size, window, em, rem);
            let way = Way::Radial {
                center: center + size / 2.0,
                radius,
            };
            (way, of(&radial.stops, radius.x), radial.color_space)
        }
        bevy::ui::Gradient::Conic(conic) => {
            let turn = std::f32::consts::TAU;
            let (em, rem) = (node.em_size, node.rem_size);
            let center = conic.position.resolve(scale, size, window, em, rem);
            let way = Way::Conic {
                center: center + size / 2.0,
                start: conic.start,
            };
            let all = conic.stops.iter();
            let all = all.map(|s| (s.color, s.angle.map(|a| a.clamp(0.0, turn))));
            (way, self::stops(all, turn, opacity), conic.color_space)
        }
    };
    let is_seen = stops.iter().any(|s| s.1.w > 0.0);
    is_seen.then(|| Gradient {
        shape,
        way,
        ramp: Arc::new(Ramp::new(stops, mix(space))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_go_along_the_text() {
        let mut run = RunGeometry {
            bounds: Rect::new(10.0, 20.0, 110.0, 40.0),
            ..Default::default()
        };
        let (min, max) = line_along(&run, 37.0, 2.0);
        assert_eq!((min, max), (vec2(10.0, 37.0), vec2(110.0, 39.0)));
        run.bounds = Rect::new(20.0, 10.0, 40.0, 110.0);
        run.is_vertical = true;
        let (min, max) = line_along(&run, 37.0, 2.0);
        assert_eq!((min, max), (vec2(37.0, 10.0), vec2(39.0, 110.0)));
    }
}
