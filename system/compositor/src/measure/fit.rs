//! How large something would have to be, so that nothing in it has to be scrolled: `?measure` with `fit`.
//!
//! Taffy works out such sizes while it does the layout, but doesn't keep them, and what scrolls doesn't
//! count for them. So the layout of only that part is done once more, with everything that scrolls as
//! high as what is in it. After that, it gets its styles back, and the next frame does the real one.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::text::{ComputedTextBlock, EmSize, FontCx, RemSize};
use bevy::ui::experimental::UiChildren;
use bevy::ui::ui_surface::UiSurface;
use bevy::ui::{ComputedUiRenderTargetInfo, FixedNode, LayoutContext, OverflowAxis};

use super::MeasureRequest;
use crate::id_map::IdMap;
use crate::io::StdoutEmitter;

/// Higher than anything can be, in pixels of the screen
const ENDLESS: u32 = 1 << 20;

#[derive(SystemParam)]
pub struct Trial<'w, 's> {
    surface: ResMut<'w, UiSurface>,
    nodes: Query<
        'w,
        's,
        (
            &'static Node,
            &'static EmSize,
            &'static ComputedUiRenderTargetInfo,
            &'static ComputedNode,
        ),
    >,
    fixed: Query<'w, 's, (), With<FixedNode>>,
    children: UiChildren<'w, 's>,
    texts: Query<'w, 's, &'static mut ComputedTextBlock>,
    fonts: ResMut<'w, FontCx>,
    rem: Res<'w, RemSize>,
}

/// What was found out about something, with all that is in it
#[derive(Default)]
struct Found {
    /// Other styles than now
    styles: Vec<(Entity, Node)>,
    /// How much of the widest content is hidden, in pixels of the screen
    hidden_width: f32,
    scrolls: bool,
}

impl Trial<'_, '_> {
    /// The size of `entity` without anything to scroll in it, or `None` if there is nothing that scrolls, as
    /// nobody knows then how large it should be.
    pub fn fit(&mut self, entity: Entity) -> Option<Vec2> {
        let (node, _, _, computed) = self.nodes.get(entity).ok()?;
        let (size, scale) = (computed.size(), computed.inverse_scale_factor);
        let mut own = node.clone();
        let mut found = Found::default();
        self.look(entity, &mut found);
        if !found.scrolls || size.min_element() <= 0.0 {
            return None;
        }
        let width = (size.x + found.hidden_width).ceil();
        own.position_type = PositionType::Relative;
        (own.left, own.right) = (Val::Auto, Val::Auto);
        (own.top, own.bottom) = (Val::Auto, Val::Auto);
        own.margin = UiRect::ZERO;
        own.width = Val::Px(width * scale);
        (own.min_width, own.max_width) = (Val::Auto, Val::Auto);
        (own.height, own.min_height, own.max_height) = (Val::Auto, Val::Auto, Val::Auto);
        if own.overflow.y == OverflowAxis::Scroll {
            own.overflow.y = OverflowAxis::Visible;
        }
        found.styles.push((entity, own));

        let old: Vec<_> = found.styles.iter().map(|(e, _)| *e).collect();
        for (part, node) in &found.styles {
            self.restyle(*part, Some(node));
        }
        // It is a root for as long as this takes, so nothing around it matters.
        let space = UVec2::new(width as u32, ENDLESS);
        self.surface
            .compute_layout(entity, space, &mut self.texts, &mut self.fonts);
        let fit = self.surface.get_layout(entity, false).ok();
        for part in old {
            self.restyle(part, None);
        }
        if let Some(parent) = self.children.get_parent(entity) {
            let children = self.children.iter_ui_children(parent);
            let children = children.filter(|c| !self.fixed.contains(*c));
            self.surface.update_children(parent, children);
        }
        fit.map(|(_, size)| size * scale)
    }

    /// Have the layout use another style for something, or that which it has.
    fn restyle(&mut self, entity: Entity, node: Option<&Node>) {
        let Ok((own, em, target, _)) = self.nodes.get(entity) else {
            return;
        };
        let context = LayoutContext {
            scale_factor: target.scale_factor(),
            physical_size: target.physical_size().as_vec2(),
            em_size: em.0,
            rem_size: self.rem.0,
        };
        self.surface
            .upsert_node(&context, entity, node.unwrap_or(own), None);
    }

    /// Find what scrolls below something, and what only is as high as there is space for.
    fn look(&self, parent: Entity, found: &mut Found) {
        let Ok((around, ..)) = self.nodes.get(parent) else {
            return;
        };
        let is_column = around.display == Display::Flex
            && matches!(
                around.flex_direction,
                FlexDirection::Column | FlexDirection::ColumnReverse
            );
        for child in self.children.iter_ui_children(parent) {
            let Ok((node, _, _, computed)) = self.nodes.get(child) else {
                continue;
            };
            if node.display == Display::None || self.fixed.contains(child) {
                continue;
            }
            let mut inside = Found::default();
            self.look(child, &mut inside);
            let mut new = node.clone();
            if node.overflow.x == OverflowAxis::Scroll {
                let hidden = computed.content_size().x - computed.size().x;
                inside.hidden_width = inside.hidden_width.max(hidden);
                inside.scrolls = true;
            }
            if node.overflow.y == OverflowAxis::Scroll {
                new.overflow.y = OverflowAxis::Visible;
                inside.scrolls = true;
            }
            // Such as `flex-1`: it starts with nothing, and gets what is left.
            if is_column && node.flex_basis != Val::Auto {
                new.flex_basis = Val::Auto;
            }
            let fills = node.height == Val::Percent(100.0)
                || (node.top != Val::Auto && node.bottom != Val::Auto);
            if node.position_type == PositionType::Absolute && fills && inside.scrolls {
                new.position_type = PositionType::Relative;
                (new.top, new.bottom) = (Val::Auto, Val::Auto);
                if new.left != Val::Auto && new.right != Val::Auto {
                    new.width = Val::Percent(100.0);
                }
                (new.left, new.right) = (Val::Auto, Val::Auto);
            }
            if new != *node {
                found.styles.push((child, new));
            }
            found.styles.append(&mut inside.styles);
            found.hidden_width = found.hidden_width.max(inside.hidden_width);
            found.scrolls |= inside.scrolls;
        }
    }
}

pub fn respond(
    mut requests: MessageReader<MeasureRequest>,
    ids: Res<IdMap>,
    mut trial: Trial,
    emitter: Res<StdoutEmitter>,
) {
    for request in requests.read().filter(|r| r.is_fit) {
        let seq = request.seq;
        let entity = ids.get_entity(&request.target);
        match entity.and_then(|e| trial.fit(e)) {
            Some(size) => {
                let [w, h] = [size.x, size.y].map(|v| format!("{v:.1}"));
                emitter.frame(
                    |em| byo::byo_write!(em, .measure {seq} width={w.as_str()} height={h.as_str()}),
                );
            }
            None => emitter.frame(|em| byo::byo_write!(em, .measure {seq} error="unknown")),
        }
    }
}
