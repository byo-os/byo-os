//! Finds out what there is to draw after an update, and what of that is new.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use bevy::color::ColorToComponents;
use bevy::ecs::entity::EntityHashMap;
use bevy::ecs::system::SystemParam;
use bevy::math::Affine2;
use bevy::prelude::*;
use bevy::sprite::{BorderRect, SliceScaleMode, TextureSlicer};
use bevy::text::{
    ComputedTextBlock, GlyphFont, Strikethrough, StrikethroughColor, TextLayoutInfo, Underline,
    UnderlineColor,
};
use bevy::ui::widget::TextShadow;
use bevy::ui::{ComputedStackIndex, InlineDirection, InterpolationColorSpace, UiGlobalTransform};
use ttf_parser::Face;

use super::menus::told;
use super::scene::{
    BoxLook, Dialog, Element, Font, FontId, Frame, GlyphRun, Gradient, GradientShape, ImageId,
    ImageLook, Look, Mark, Menu, NodeId, OutlineLook, Picture, Player, Rgba, Shadow,
    Text as DrawnText, Widget,
};
use crate::events::seat::Seats;
use crate::native::{Aria, NativeProps, Slot, WindowOf};
use crate::props::text::TextProps;
use crate::props::types::ByoPointerEvents;
use crate::props::view::ViewProps;
use crate::render::group::{Effects, Width};
use crate::style::edges::Edges;
use crate::style::gradient::Pattern;
use crate::text::{Dots, DrawnMarks};
use crate::tree::ByoNode;
use wgpu_types::TextureFormat;

/// What the backend knows
#[derive(Resource, Default)]
pub struct Known {
    nodes: HashMap<NodeId, Element>,
    texts: EntityHashMap<Arc<DrawnText>>,
    images: Images,
    fonts: Fonts,
    /// These are told again, although nothing of them has changed: someone has pressed them, and nobody has said
    /// anything about it.
    pub again: HashSet<Entity>,
    pub frame: Frame,
    pub(super) menus: BTreeMap<NodeId, Menu>,
    pub(super) dialogs: BTreeMap<NodeId, Dialog>,
    pub(super) players: BTreeMap<NodeId, Player>,
    pub(super) playing: BTreeMap<NodeId, Player>,
    pub(super) tasks: BTreeMap<NodeId, Player>,
}

impl Known {
    pub fn node(&self, id: NodeId) -> Option<&Element> {
        self.nodes.get(&id)
    }
}

#[derive(Default)]
struct Images {
    ids: HashMap<(AssetId<Image>, Option<[u32; 4]>), ImageId>,
    last: ImageId,
    /// What has been used since the last update
    used: HashSet<ImageId>,
    /// The same of the update before
    told: HashSet<ImageId>,
    new: Vec<(ImageId, Picture)>,
}

impl Images {
    /// The number for a picture, or a part of it, which the backend gets if it doesn't have it
    fn get(
        &mut self,
        id: AssetId<Image>,
        part: Option<Rect>,
        images: &Assets<Image>,
    ) -> Option<ImageId> {
        let part = part.map(|r| {
            [
                r.min.x as u32,
                r.min.y as u32,
                r.width() as u32,
                r.height() as u32,
            ]
        });
        let key = (id, part);
        if let Some(known) = self.ids.get(&key) {
            self.used.insert(*known);
            return Some(*known);
        }
        let image = images.get(id)?;
        let is_plain = image.texture_descriptor.format == TextureFormat::Rgba8UnormSrgb;
        let data = image.data.as_ref().filter(|_| is_plain);
        let size = image.size();
        let all = match data.and_then(|d| image::RgbaImage::from_raw(size.x, size.y, d.clone())) {
            Some(all) => all,
            // Not all kinds of pictures can be changed into this one. Those of screens can't.
            None => image.clone().try_into_dynamic().ok()?.into_rgba8(),
        };
        let all = match part {
            Some([x, y, w, h]) => image::imageops::crop_imm(&all, x, y, w, h).to_image(),
            None => all,
        };
        self.last += 1;
        self.ids.insert(key, self.last);
        self.used.insert(self.last);
        let picture = Picture {
            width: all.width(),
            height: all.height(),
            pixels: Arc::new(all.into_raw()),
        };
        self.new.push((self.last, picture));
        Some(self.last)
    }

    /// Those that have changed get another number.
    fn forget(&mut self, id: AssetId<Image>) {
        self.ids.retain(|(known, _), _| *known != id);
    }

    /// Those that are new, and those that nothing uses any more
    fn finish(&mut self) -> (Vec<(ImageId, Picture)>, Vec<ImageId>) {
        let used = std::mem::take(&mut self.used);
        self.ids.retain(|_, id| used.contains(id));
        let unused = self.told.difference(&used).copied().collect();
        self.told = used;
        (std::mem::take(&mut self.new), unused)
    }
}

#[derive(Default)]
struct Fonts {
    /// The number of its data, which of those in the file, and its axes
    ids: HashMap<(u64, u32, Vec<i16>), FontId>,
    new: Vec<(FontId, Font)>,
}

impl Fonts {
    fn get(&mut self, font: &GlyphFont) -> FontId {
        let key = (font.font.data.id(), font.font.index, font.coords.clone());
        let next = self.ids.len() as FontId + 1;
        *self.ids.entry(key).or_insert_with(|| {
            let bytes = font.font.data.data();
            let face = Face::parse(bytes, font.font.index).ok();
            let new = Font {
                data: Arc::new(font.font.data.clone()),
                index: font.font.index,
                family: face.as_ref().and_then(family).unwrap_or_default(),
                axes: face.map(|f| axes(&f, &font.coords)).unwrap_or_default(),
            };
            self.new.push((next, new));
            next
        })
    }
}

fn family(face: &Face) -> Option<String> {
    let find = |id| {
        let mut names = face.names().into_iter();
        names.find_map(|n| (n.name_id == id).then(|| n.to_string()).flatten())
    };
    find(ttf_parser::name_id::TYPOGRAPHIC_FAMILY).or_else(|| find(ttf_parser::name_id::FAMILY))
}

/// What the numbers from -1 to 1 for the axes of a font are in those that people use, such as 600 for `wght`
fn axes(face: &Face, coords: &[i16]) -> Vec<(String, f32)> {
    let mut maps = face.tables().avar.map(|t| t.segment_maps.into_iter());
    let all = face.variation_axes().into_iter().enumerate();
    all.map(|(i, axis)| {
        let to = f32::from(coords.get(i).copied().unwrap_or(0)) / 16384.0;
        let map = maps.as_mut().and_then(Iterator::next);
        let points: Vec<(f32, f32)> = map
            .into_iter()
            .flatten()
            .map(|p| {
                (
                    f32::from(p.from_coordinate) / 16384.0,
                    f32::from(p.to_coordinate) / 16384.0,
                )
            })
            .collect();
        let from = backwards(&points, to);
        let value = match from < 0.0 {
            true => axis.def_value + from * (axis.def_value - axis.min_value),
            false => axis.def_value + from * (axis.max_value - axis.def_value),
        };
        (axis.tag.to_string(), (value * 100.0).round() / 100.0)
    })
    .collect()
}

/// Which number becomes this one, if those between two points are on a line
fn backwards(points: &[(f32, f32)], to: f32) -> f32 {
    let found = points.windows(2).find(|p| p[0].1 <= to && to <= p[1].1);
    match found {
        Some([a, b]) if b.1 > a.1 => a.0 + (to - a.1) / (b.1 - a.1) * (b.0 - a.0),
        _ => to,
    }
}

fn rgba(color: Color) -> Rgba {
    color.to_srgba().to_f32_array()
}

fn is_clear(color: &Rgba) -> bool {
    color[3] <= 0.0
}

/// A rectangle in logical pixels
fn rect(r: Rect, scale: f32) -> [f32; 4] {
    [r.min.x, r.min.y, r.width(), r.height()].map(|v| v / scale)
}

type BoxParts = (
    &'static BackgroundColor,
    &'static BorderColor,
    &'static BoxShadow,
    &'static BackgroundGradient,
    Option<&'static ImageNode>,
    Option<&'static Edges>,
    Option<&'static Effects>,
);

type TextParts = (
    Ref<'static, TextLayoutInfo>,
    &'static ComputedTextBlock,
    Ref<'static, TextColor>,
    Option<Ref<'static, DrawnMarks>>,
    Option<&'static Dots>,
    Option<&'static TextShadow>,
    Option<&'static TextProps>,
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
    nodes: Query<
        'w,
        's,
        (
            &'static ComputedNode,
            &'static UiGlobalTransform,
            &'static Node,
            &'static InheritedVisibility,
            Option<&'static ByoNode>,
            Option<&'static ViewProps>,
            Option<&'static ZIndex>,
        ),
        With<ComputedStackIndex>,
    >,
    children: Query<'w, 's, &'static Children>,
    boxes: Query<'w, 's, BoxParts, Without<Text>>,
    texts: Query<'w, 's, TextParts, With<Text>>,
    sections: Query<'w, 's, SectionParts>,
    widgets: Query<'w, 's, &'static NativeProps>,
    aria: Query<'w, 's, &'static Aria>,
    slots: Query<'w, 's, &'static Slot>,
    images: Res<'w, Assets<Image>>,
    focus: Option<Res<'w, Seats>>,
}

/// Last system: what has changed for the backend
pub fn collect(
    mut known: ResMut<Known>,
    parts: Parts,
    windows: Query<&WindowOf>,
    others: Query<(Entity, &ByoNode), Without<ChildOf>>,
    mut changes: MessageReader<AssetEvent<Image>>,
) {
    let known = &mut *known;
    for change in changes.read() {
        if let AssetEvent::Modified { id } | AssetEvent::Removed { id } = change {
            known.images.forget(*id);
        }
    }
    let mut walk = Walk {
        parts: &parts,
        texts: &mut known.texts,
        images: &mut known.images,
        fonts: &mut known.fonts,
        found: Vec::new(),
    };
    // Others can put things in front of windows, such as menus: in the one that they say, or else that which they are over.
    let mut on_top: EntityHashMap<Vec<(i32, Entity)>> = EntityHashMap::default();
    for (entity, node) in &others {
        if windows.iter().any(|w| w.object == entity) {
            continue;
        }
        let said = node.screen.as_deref();
        let said = said.and_then(|s| windows.iter().find(|w| is_same(s, &w.screen)));
        let window = said.map(|w| w.object).or_else(|| {
            let drawn = walk.drawn(entity)?;
            let shared = |w: &&WindowOf| {
                walk.place(w.object)
                    .map_or(0.0, |p| area(p.intersect(drawn)))
            };
            let best = windows
                .iter()
                .max_by(|a, b| shared(a).total_cmp(&shared(b)));
            best.filter(|w| shared(w) > 0.0).map(|w| w.object)
        });
        if let Some(window) = window {
            on_top
                .entry(window)
                .or_default()
                .push((walk.z(entity), entity));
        }
    }
    for window in &windows {
        let mut on_top = on_top.remove(&window.object).unwrap_or_default();
        on_top.sort_unstable();
        walk.window(window.object, on_top.into_iter().map(|(_, e)| e));
    }
    let found = walk.found;

    let mut frame = std::mem::take(&mut known.frame);
    let ids: HashSet<NodeId> = found.iter().map(|n| n.id).collect();
    known.nodes.retain(|id, _| {
        let stays = ids.contains(id);
        if !stays {
            frame.removed.push(*id);
        }
        stays
    });
    known
        .texts
        .retain(|entity, _| ids.contains(&entity.to_bits()));
    let again = std::mem::take(&mut known.again);
    for node in found {
        let is_again = again.contains(&Entity::from_bits(node.id));
        if is_again || known.nodes.get(&node.id) != Some(&node) {
            frame.changed.push(node.clone());
            known.nodes.insert(node.id, node);
        }
    }
    let (new, unused) = known.images.finish();
    frame.images.extend(new);
    frame.unused.extend(unused);
    frame.fonts.append(&mut known.fonts.new);
    known.frame = frame;
}

/// Whether both mean the same screen. The name of the compositor can be in front of it.
pub(super) fn is_same(wanted: &str, screen: &str) -> bool {
    wanted.rsplit(':').next() == Some(screen)
}

fn area(r: Rect) -> f32 {
    if r.is_empty() {
        0.0
    } else {
        r.width() * r.height()
    }
}

struct Walk<'a, 'w, 's> {
    parts: &'a Parts<'w, 's>,
    texts: &'a mut EntityHashMap<Arc<DrawnText>>,
    images: &'a mut Images,
    fonts: &'a mut Fonts,
    found: Vec<Element>,
}

/// Where something is, in physical pixels of the plane
struct Place {
    transform: Affine2,
    size: Vec2,
    /// What is in its right half isn't shown, or in the left one: nothing bends here, so a page that is turned is either the
    /// one side or the other.
    hides_right: Option<bool>,
}

impl Walk<'_, '_, '_> {
    fn z(&self, entity: Entity) -> i32 {
        let node = self.parts.nodes.get(entity).ok();
        node.and_then(|n| n.6).map_or(0, |z| z.0)
    }

    /// Where something is on the plane, if one can see it
    fn place(&self, entity: Entity) -> Option<Rect> {
        let (computed, transform, node, visible, ..) = self.parts.nodes.get(entity).ok()?;
        let is_shown = visible.get() && node.display != Display::None;
        let middle = Affine2::from(*transform).translation;
        is_shown.then(|| Rect::from_center_size(middle, computed.size))
    }

    /// Where on the plane there is anything of something and all that is in it. What only fills the screen to hear about
    /// pointers doesn't count.
    fn drawn(&self, entity: Entity) -> Option<Rect> {
        let place = self.place(entity)?;
        let is_box = self.parts.boxes.get(entity).is_ok_and(
            |(background, _, shadows, gradients, image, ..)| {
                !background.0.is_fully_transparent()
                    || !shadows.0.is_empty()
                    || !gradients.0.is_empty()
                    || image.is_some()
            },
        );
        let is_drawn =
            is_box || self.parts.texts.contains(entity) || self.parts.widgets.contains(entity);
        let own = is_drawn.then_some(place).filter(|p| !p.is_empty());
        let children = self.parts.children.get(entity).into_iter().flatten();
        let all = own
            .into_iter()
            .chain(children.filter_map(|c| self.drawn(*c)));
        all.reduce(|a, b| a.union(b))
    }

    fn window(&mut self, object: Entity, on_top: impl Iterator<Item = Entity>) {
        let Some(at) = self.node(object, None) else {
            return;
        };
        let Ok((computed, transform, ..)) = self.parts.nodes.get(object) else {
            return;
        };
        let place = Place {
            transform: (*transform).into(),
            size: computed.size,
            hides_right: None,
        };
        let id = object.to_bits();
        let on_top = on_top.filter(|e| self.node(*e, Some((id, &place))).is_some());
        let more: Vec<NodeId> = on_top.map(Entity::to_bits).collect();
        self.found[at].children.extend(more);
    }

    /// Put something with all that is in it into `found`. Returns where it is there.
    fn node(&mut self, entity: Entity, parent: Option<(NodeId, &Place)>) -> Option<usize> {
        let (computed, transform, node, visible, object, view, _) =
            self.parts.nodes.get(entity).ok()?;
        if !visible.get() || node.display == Display::None {
            return None;
        }
        let scale = match computed.inverse_scale_factor {
            inverse if inverse > 0.0 => 1.0 / inverse,
            _ => 1.0,
        };
        let effects = self.parts.boxes.get(entity).ok().and_then(|b| b.6);
        let place = Place {
            transform: (*transform).into(),
            size: computed.size,
            hides_right: effects.and_then(|e| Some((e.curl? >= 0.5) != e.curl_from_left)),
        };
        let (own, middle) = match parent {
            Some((_, parent)) => (
                parent.transform.inverse() * place.transform,
                parent.size / 2.0,
            ),
            None => (Affine2::IDENTITY, place.size / 2.0),
        };
        let hides_right = parent.and_then(|(_, p)| p.hides_right);
        if hides_right.is_some_and(|is_right| (own.translation.x > 0.0) == is_right) {
            return None;
        }
        let min = own.translation + middle - place.size / 2.0;
        let is_plain = (own.matrix2 - Mat2::IDENTITY).abs_diff_eq(Mat2::ZERO, 1e-4);
        let clips = |axis: OverflowAxis| axis != OverflowAxis::Visible;
        let radius = &computed.border_radius;
        let corners = [
            radius.top_left,
            radius.top_right,
            radius.bottom_right,
            radius.bottom_left,
        ];
        let id = entity.to_bits();
        let look = self.look(entity, object, computed, node.direction, scale);
        self.found.push(Element {
            id,
            name: object.and_then(|o| o.id.clone()),
            slot: self.parts.slots.get(entity).ok().map(|s| s.0.clone()),
            parent: parent.map(|p| p.0),
            children: Vec::new(),
            rect: rect(Rect::from_corners(min, min + place.size), scale),
            transform: (!is_plain).then(|| own.matrix2.to_cols_array()),
            opacity: effects.map_or(1.0, |e| e.opacity),
            clips: [clips(node.overflow.x), clips(node.overflow.y)],
            clips_corners: effects.is_some_and(|e| e.clip_corners),
            radii: corners.map(|c| c.max_element() / scale),
            is_inert: view
                .is_some_and(|v| matches!(v.pointer_events, Some(ByoPointerEvents::None))),
            aria: self
                .parts
                .aria
                .get(entity)
                .map(|a| a.0.clone())
                .unwrap_or_default(),
            look,
        });
        let at = self.found.len() - 1;

        let children = self.parts.children.get(entity).ok();
        let mut children: Vec<(i32, Entity)> = children
            .into_iter()
            .flatten()
            .map(|child| (self.z(*child), *child))
            .collect();
        children.sort_by_key(|(z, _)| *z);
        let children: Vec<NodeId> = children
            .into_iter()
            .map(|(_, child)| child)
            .filter(|child| self.node(*child, Some((id, &place))).is_some())
            .map(Entity::to_bits)
            .collect();
        self.found[at].children = children;
        Some(at)
    }

    fn look(
        &mut self,
        entity: Entity,
        object: Option<&ByoNode>,
        computed: &ComputedNode,
        direction: InlineDirection,
        scale: f32,
    ) -> Look {
        if let Ok(props) = self.parts.widgets.get(entity)
            && object.is_some_and(|o| o.kind == "native")
        {
            let id = object.and_then(|o| o.id.as_deref());
            let focus = self.parts.focus.as_ref();
            let mut props = told(&props.0);
            let name = props.remove("widget").unwrap_or_default();
            if direction == InlineDirection::Rtl {
                if props
                    .get("icon")
                    .is_some_and(|i| byo_symbols::mirrored::is(i))
                {
                    props.insert("mirrored-icon".to_owned(), "true".to_owned());
                }
                props.insert("rtl".to_owned(), "true".to_owned());
            }
            return Look::Widget(Arc::new(Widget {
                name,
                props,
                has_focus: id.zip(focus).is_some_and(|(id, seats)| seats.has_focus(id)),
            }));
        }
        if self.parts.texts.contains(entity) {
            return Look::Text(self.text(entity, computed, scale));
        }
        match self.box_look(entity, computed, scale) {
            Some(look) => Look::Box(Box::new(look)),
            None => Look::Nothing,
        }
    }

    fn box_look(&mut self, entity: Entity, node: &ComputedNode, scale: f32) -> Option<BoxLook> {
        let parts = self.parts.boxes.get(entity).ok()?;
        let (background, borders, shadows, gradients, image, edges, effects) = parts;
        let size = node.size / scale;
        let resolve = |val: Val| {
            val.resolve(scale, node.size.x, node.size, node.em_size, node.rem_size)
                .unwrap_or(0.0)
                / scale
        };
        let shadows = shadows.0.iter().map(|s| Shadow {
            color: rgba(s.color),
            x: resolve(s.x_offset),
            y: resolve(s.y_offset),
            blur: resolve(s.blur_radius),
            spread: resolve(s.spread_radius),
        });
        let border = &node.border;
        let border = [
            border.min_inset.y,
            border.max_inset.x,
            border.max_inset.y,
            border.min_inset.x,
        ];
        let border = border.map(|w| w / scale);
        let colors = [borders.top, borders.right, borders.bottom, borders.left].map(rgba);
        let has_border = border
            .iter()
            .zip(&colors)
            .any(|(w, c)| *w > 0.0 && !is_clear(c));
        let mut look = BoxLook {
            shadows: shadows.filter(|s| !is_clear(&s.color)).collect(),
            background: rgba(background.0),
            gradients: gradients
                .0
                .iter()
                .filter_map(|g| gradient(g, node, scale))
                .collect(),
            image: image.and_then(|i| self.image(i, node, scale)),
            border: if has_border { border } else { [0.0; 4] },
            border_colors: colors,
            ..BoxLook::default()
        };
        if !has_border {
            look.border_colors = [[0.0; 4]; 4];
        }
        if let Some(edges) = edges {
            let ring = |r: &crate::style::edges::Ring| (rgba(r.start), rgba(r.end), r.is_dotted);
            look.rings = edges.rings.iter().map(ring).collect();
            look.gradients
                .extend(edges.pattern.as_ref().and_then(|p| pattern(p, size)));
        }
        if let Some(effects) = effects {
            let line = |line: Option<crate::render::group::Line>, is_inside| {
                line.map(|line| OutlineLook {
                    color: rgba(line.color),
                    width: match line.width {
                        Width::Px(px) => px,
                        Width::Hairline => 1.0 / scale,
                    },
                    is_inside,
                })
            };
            look.outlines.extend(line(effects.outlines.outer, false));
            look.outlines.extend(line(effects.outlines.inner, true));
            soften(&mut look, effects);
        }
        let is_empty = is_clear(&look.background)
            && look.shadows.is_empty()
            && look.gradients.is_empty()
            && look.image.is_none()
            && !has_border
            && look.rings.is_empty()
            && look.outlines.is_empty();
        (!is_empty).then_some(look)
    }

    fn image(&mut self, image: &ImageNode, node: &ComputedNode, scale: f32) -> Option<ImageLook> {
        let all = self.parts.images.get(&image.image)?.size().as_vec2();
        let id = self
            .images
            .get(image.image.id(), None, &self.parts.images)?;
        let source = image.rect.unwrap_or(Rect::from_corners(Vec2::ZERO, all));
        let size = node.size / scale;
        let mut parts = match &image.image_mode {
            NodeImageMode::Sliced(slicer) => sliced(slicer, source, size),
            NodeImageMode::Tiled {
                tile_x,
                tile_y,
                stretch_value,
            } => {
                let step =
                    |tiles: bool, own: f32, all: f32| if tiles { own * stretch_value } else { all };
                let step = Vec2::new(
                    step(*tile_x, source.width(), size.x),
                    step(*tile_y, source.height(), size.y),
                );
                tiled(source, Rect::from_corners(Vec2::ZERO, size), step)
            }
            _ => vec![(source, Rect::from_corners(Vec2::ZERO, size))],
        };
        for (from, _) in &mut parts {
            if image.flip_x {
                std::mem::swap(&mut from.min.x, &mut from.max.x);
            }
            if image.flip_y {
                std::mem::swap(&mut from.min.y, &mut from.max.y);
            }
        }
        Some(ImageLook {
            id,
            tint: rgba(image.color),
            parts: parts
                .into_iter()
                .map(|(a, b)| (rect(a, 1.0), rect(b, 1.0)))
                .collect(),
        })
    }

    fn text(&mut self, entity: Entity, node: &ComputedNode, scale: f32) -> Arc<DrawnText> {
        let Ok((info, block, color, marks, dots, shadow, content)) = self.parts.texts.get(entity)
        else {
            return Arc::default();
        };
        let sections = || {
            block
                .entities()
                .iter()
                .filter_map(|e| self.parts.sections.get(e.entity).ok())
        };
        let is_old = !info.is_changed()
            && !color.is_changed()
            && !marks.as_ref().is_some_and(Ref::is_changed)
            && !sections().any(|s| s.0.is_changed());
        if is_old && let Some(known) = self.texts.get(&entity) {
            // Its emoji are still there.
            self.images.used.extend(known.pictures.iter().map(|p| p.0));
            return known.clone();
        }
        // Text begins where the padding ends.
        let origin = node.content_box().min + node.size / 2.0;
        let of_section = |i: u32| {
            let entity = block.entities().get(i as usize)?.entity;
            self.parts.sections.get(entity).ok()
        };
        let mut new = DrawnText {
            shadow: shadow.map(|s| (s.offset.to_array(), rgba(s.color))),
            ..DrawnText::default()
        };
        let mut last = None;
        for glyph in &info.glyphs {
            let place = &glyph.atlas_info;
            let size = place.rect.size();
            if !place.is_alpha_mask {
                let to = Rect::from_center_size(origin + glyph.position, size);
                let id = self
                    .images
                    .get(place.texture, Some(place.rect), &self.parts.images);
                let whole = [0.0, 0.0, size.x, size.y];
                new.pictures
                    .extend(id.map(|id| (id, whole, rect(to, scale))));
                continue;
            }
            let color = of_section(glyph.section_index).map_or(color.0, |s| s.0.0);
            let key = (glyph.font_index, glyph.section_index);
            if last != Some(key) {
                last = Some(key);
                let Some(font) = info.fonts.get(glyph.font_index as usize) else {
                    continue;
                };
                new.runs.push(GlyphRun {
                    font: self.fonts.get(font),
                    size: font.size / scale,
                    color: rgba(color),
                    glyphs: Vec::new(),
                });
            }
            let at = (origin + glyph.position - size / 2.0 - place.offset) / scale;
            if let Some(run) = new.runs.last_mut() {
                run.glyphs.push((glyph.glyph, at.x, at.y));
            }
        }
        for run in &info.run_geometry {
            let Some((color, underlined, under, through, over)) = of_section(run.section_index)
            else {
                continue;
            };
            let mut line = |middle: Vec2, size: Vec2, color: Color| {
                let min = origin + middle - size / 2.0;
                let r = Rect::from_corners(min, min + size.max(Vec2::ONE));
                new.above.push(Mark {
                    rect: rect(r, scale),
                    color: rgba(color),
                    radius: 0.0,
                });
            };
            if underlined {
                line(
                    run.underline_position(),
                    run.underline_size(),
                    under.map_or(color.0, |c| c.0),
                );
            }
            if through {
                line(
                    run.strikethrough_position(),
                    run.strikethrough_size(),
                    over.map_or(color.0, |c| c.0),
                );
            }
        }
        let marks = marks.iter().flat_map(|m| &m.0);
        for mark in marks.chain(dots.iter().flat_map(|d| &d.0)) {
            let r = Rect::from_corners(mark.rect.min + origin, mark.rect.max + origin);
            let drawn = Mark {
                rect: rect(r, scale),
                color: rgba(mark.color),
                radius: mark.radius / scale,
            };
            match mark.is_over {
                true => new.above.push(drawn),
                false => new.below.push(drawn),
            }
        }
        new.content = content.map_or_else(String::new, |p| p.content.clone().unwrap_or_default());
        let new = Arc::new(new);
        self.texts.insert(entity, new.clone());
        new
    }
}

/// What is made of glass or a bubble looks like something flat with a line around it. The effects themselves aren't
/// something that each platform has.
fn soften(look: &mut BoxLook, effects: &Effects) {
    if effects.bubble > 0.0 && look.outlines.is_empty() {
        look.outlines.push(OutlineLook {
            color: [0.5, 0.5, 0.5, 0.3 * effects.bubble],
            width: 1.0,
            is_inside: true,
        });
    }
    if let Some(glass) = effects.glass {
        let tint = rgba(glass.tint);
        let own = look.background;
        // One can't see what is behind it, so it is more of its own color.
        let alpha = tint[3].max(0.85);
        if is_clear(&own) {
            look.background = [tint[0], tint[1], tint[2], alpha];
        }
    }
    if effects.backdrop_blur > 0.0 && !is_clear(&look.background) {
        look.background[3] = look.background[3].max(0.94);
    }
}

fn gradient(gradient: &bevy::ui::Gradient, node: &ComputedNode, scale: f32) -> Option<Gradient> {
    let size = node.size / scale;
    let resolve = |val: Val, all: f32| {
        val.resolve(scale, all * scale, node.size, node.em_size, node.rem_size)
            .ok()
            .map(|v| v / scale)
    };
    match gradient {
        bevy::ui::Gradient::Linear(linear) => {
            let way = Vec2::new(linear.angle.sin(), -linear.angle.cos());
            let length = (size.x * way.x).abs() + (size.y * way.y).abs();
            let (from, to) = (
                size / 2.0 - way * length / 2.0,
                size / 2.0 + way * length / 2.0,
            );
            let shape = GradientShape::Linear {
                from: from.to_array(),
                to: to.to_array(),
            };
            Some(Gradient {
                shape,
                stops: mixed(
                    stops(&linear.stops, length, |v| resolve(v, length)),
                    linear.color_space,
                ),
                repeats: false,
            })
        }
        bevy::ui::Gradient::Radial(radial) => {
            let center =
                radial
                    .position
                    .resolve(scale, node.size, node.size, node.em_size, node.rem_size);
            let radius = radial.shape.resolve(
                center,
                scale,
                node.size,
                node.size,
                node.em_size,
                node.rem_size,
            );
            let (center, radius) = (center / scale + size / 2.0, radius / scale);
            Some(Gradient {
                shape: GradientShape::Radial {
                    center: center.to_array(),
                    radius: radius.to_array(),
                },
                stops: mixed(
                    stops(&radial.stops, radius.x, |v| resolve(v, radius.x)),
                    radial.color_space,
                ),
                repeats: false,
            })
        }
        // Not every platform has one. Dials look different without them, see `has_no_arcs` of the controls.
        bevy::ui::Gradient::Conic(_) => None,
    }
}

/// Those without a place are evenly between the others, as in CSS.
fn stops(all: &[ColorStop], length: f32, resolve: impl Fn(Val) -> Option<f32>) -> Vec<(f32, Rgba)> {
    let length = length.max(0.001);
    let mut places: Vec<Option<f32>> = all
        .iter()
        .map(|s| match s.point {
            Val::Auto => None,
            point => resolve(point).map(|p| p / length),
        })
        .collect();
    let count = places.len();
    if count == 0 {
        return Vec::new();
    }
    places[0].get_or_insert(0.0);
    places[count - 1].get_or_insert(1.0);
    let mut most = f32::NEG_INFINITY;
    for place in places.iter_mut().flatten() {
        *place = place.max(most);
        most = *place;
    }
    let mut start = 0;
    for i in 1..count {
        let Some(end) = places[i] else {
            continue;
        };
        let from = places[start].unwrap_or(0.0);
        for between in start + 1..i {
            let part = (between - start) as f32 / (i - start) as f32;
            places[between] = Some(from + (end - from) * part);
        }
        start = i;
    }
    let places = places.into_iter().map(|p| p.unwrap_or(0.0));
    places.zip(all.iter().map(|s| rgba(s.color))).collect()
}

/// Platforms mix colors in sRGB. Between two that are mixed in another way, there are some more.
fn mixed(stops: Vec<(f32, Rgba)>, space: InterpolationColorSpace) -> Vec<(f32, Rgba)> {
    const STEPS: usize = 4;
    if space != InterpolationColorSpace::Oklaba {
        return stops;
    }
    let mut new = Vec::new();
    for pair in stops.windows(2) {
        let [(from, a), (to, b)] = [pair[0], pair[1]];
        let lab = |c: Rgba| Oklaba::from(Srgba::from_f32_array(c));
        let count = if a == b || to <= from { 1 } else { STEPS };
        for i in 0..count {
            let part = i as f32 / count as f32;
            let color = Srgba::from(lab(a).mix(&lab(b), part));
            new.push((from + (to - from) * part, color.to_f32_array()));
        }
    }
    new.extend(stops.last());
    new
}

/// A pattern of lines as a gradient that repeats. Checks of single pixels are the color between both.
fn pattern(pattern: &Pattern, size: Vec2) -> Option<Gradient> {
    let (angle, lines) = match pattern {
        Pattern::Lines { angle, stops } => (*angle, stops.clone()),
        Pattern::Checks(one, other) => {
            let (one, other) = (one.to_srgba(), other.to_srgba());
            let middle = Color::from(one.mix(&other, 0.5));
            (0.0, vec![(middle, 0.0), (middle, 1.0)])
        }
    };
    let way = Vec2::new(angle.sin(), -angle.cos());
    let length = (size.x * way.x).abs() + (size.y * way.y).abs();
    let start = size / 2.0 - way * length / 2.0;
    let (first, last) = (lines.first()?.1, lines.last()?.1);
    let period = (last - first).max(0.5);
    Some(Gradient {
        shape: GradientShape::Linear {
            from: (start + way * first).to_array(),
            to: (start + way * last).to_array(),
        },
        stops: lines
            .iter()
            .map(|(c, at)| ((at - first) / period, rgba(*c)))
            .collect(),
        repeats: true,
    })
}

/// The nine parts of a picture whose corners keep their size
pub fn sliced(slicer: &TextureSlicer, source: Rect, size: Vec2) -> Vec<(Rect, Rect)> {
    let BorderRect {
        min_inset: min,
        max_inset: max,
    } = slicer.border;
    let own = source.size();
    let scale = slicer.max_corner_scale;
    // Corners get smaller if there isn't enough space for them.
    let fits = (size / ((min + max) * scale).max(Vec2::splat(0.001)))
        .min_element()
        .min(1.0);
    let scale = scale * fits;
    let cuts = |min: f32, max: f32, all: f32| [0.0, min, (all - max).max(min), all];
    let from = [cuts(min.x, max.x, own.x), cuts(min.y, max.y, own.y)];
    let to = [
        cuts(min.x * scale, max.x * scale, size.x),
        cuts(min.y * scale, max.y * scale, size.y),
    ];
    let mut parts = Vec::new();
    for y in 0..3 {
        for x in 0..3 {
            let of = |cuts: &[[f32; 4]; 2]| {
                Rect::new(cuts[0][x], cuts[1][y], cuts[0][x + 1], cuts[1][y + 1])
            };
            let (a, b) = (of(&from), of(&to));
            if a.is_empty() || b.is_empty() {
                continue;
            }
            let a = Rect::from_corners(a.min + source.min, a.max + source.min);
            let mode = match (x, y) {
                (1, 1) => slicer.center_scale_mode,
                (1, _) | (_, 1) => slicer.sides_scale_mode,
                _ => SliceScaleMode::Stretch,
            };
            match mode {
                SliceScaleMode::Stretch => parts.push((a, b)),
                SliceScaleMode::Tile { stretch_value } => {
                    let step = |is_middle: bool, own: f32, all: f32| {
                        if is_middle { own * stretch_value } else { all }
                    };
                    let step = Vec2::new(
                        step(x == 1, a.width(), b.width()),
                        step(y == 1, a.height(), b.height()),
                    );
                    parts.extend(tiled(a, b, step));
                }
            }
        }
    }
    parts
}

/// More than these can't be what someone wanted.
const MOST_TILES: f32 = 4096.0;

/// Fill `to` with copies of `from` that are this large. The last ones are cut off.
pub fn tiled(from: Rect, to: Rect, step: Vec2) -> Vec<(Rect, Rect)> {
    let step = step.max(Vec2::splat(0.5));
    let count = (to.size() / step).ceil();
    if count.element_product() > MOST_TILES {
        return vec![(from, to)];
    }
    let mut parts = Vec::new();
    for y in 0..count.y as u32 {
        for x in 0..count.x as u32 {
            let min = to.min + step * Vec2::new(x as f32, y as f32);
            let max = (min + step).min(to.max);
            let part = (max - min) / step;
            let source = Rect::from_corners(from.min, from.min + from.size() * part);
            parts.push((source, Rect::from_corners(min, max)));
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slices_keep_corners() {
        let slicer = TextureSlicer {
            border: BorderRect::all(4.0),
            max_corner_scale: 0.5,
            ..default()
        };
        let parts = sliced(
            &slicer,
            Rect::new(0.0, 0.0, 12.0, 12.0),
            Vec2::new(100.0, 20.0),
        );
        assert_eq!(parts.len(), 9);
        assert_eq!(parts[0].1, Rect::new(0.0, 0.0, 2.0, 2.0));
        assert_eq!(
            parts[4],
            (
                Rect::new(4.0, 4.0, 8.0, 8.0),
                Rect::new(2.0, 2.0, 98.0, 18.0)
            )
        );
        assert_eq!(parts[8].1, Rect::new(98.0, 18.0, 100.0, 20.0));
    }

    #[test]
    fn tiles_are_cut_off() {
        let parts = tiled(
            Rect::new(0.0, 0.0, 10.0, 10.0),
            Rect::new(0.0, 0.0, 25.0, 10.0),
            Vec2::splat(10.0),
        );
        assert_eq!(parts.len(), 3);
        assert_eq!(
            parts[2],
            (
                Rect::new(0.0, 0.0, 5.0, 10.0),
                Rect::new(20.0, 0.0, 25.0, 10.0)
            )
        );
    }

    #[test]
    fn stops_without_a_place_are_between_others() {
        let all = [
            ColorStop::auto(Color::BLACK),
            ColorStop::auto(Color::WHITE),
            ColorStop::percent(Color::BLACK, 50.0),
            ColorStop::auto(Color::WHITE),
        ];
        let of = |v: Val| match v {
            Val::Percent(p) => Some(p * 2.0),
            _ => None,
        };
        let places: Vec<f32> = stops(&all, 200.0, of).iter().map(|s| s.0).collect();
        assert_eq!(places, [0.0, 0.25, 0.5, 1.0]);
    }

    #[test]
    fn axes_backwards() {
        let points = [(-1.0, -1.0), (0.0, 0.0), (0.5, 0.25), (1.0, 1.0)];
        assert!((backwards(&points, 0.25) - 0.5).abs() < 1e-6);
        assert!((backwards(&points, 0.625) - 0.75).abs() < 1e-6);
        assert!((backwards(&[], 0.3) - 0.3).abs() < 1e-6);
    }
}
