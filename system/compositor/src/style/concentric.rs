//! Corners that have the same center as those of what they are in, with `rounded-concentric` or
//! `border-radius=concentric`.
//!
//! The container is the closest thing around it that is rounded. Its radius is made smaller by
//! how far inside of it a corner is, along the closer of the two edges. So everything in a list
//! with a padding is as round as the first and the last item. It depends on the layout, so it is
//! done after that, and also right if borders, paddings or anything else in between changes.
//!
//! With `clip-corners`, they are there to cut something off where the container ends. So only those
//! are round that are in its corners, and one below a title bar has square ones at its top.

use bevy::ecs::change_detection::Tick;
use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;
use bevy::ui::{InlineDirection, OverflowAxis, UiGlobalTransform};

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct Concentric {
    /// Which corners: top left, top right, bottom right, bottom left
    corners: [bool; 4],
    /// What is in it is cut off there.
    cuts: bool,
}

pub fn mark(commands: &mut Commands, entity: Entity, corners: [bool; 4], cuts: bool) {
    if corners == [false; 4] {
        commands.entity(entity).remove::<Concentric>();
    } else {
        commands.entity(entity).insert(Concentric { corners, cuts });
    }
}

/// How round a corner is that is `inset` from the edges of something with this `radius`
fn radius_inside(radius: f32, inset: Vec2, cuts: bool) -> f32 {
    let inset = match cuts {
        // At an edge, but away from the corner, there is nothing to cut off.
        true => inset.max_element(),
        false => inset.min_element(),
    };
    // One that sticks out isn't any rounder.
    (radius - inset.max(0.0)).max(0.0)
}

type Around<'a> = (&'a ComputedNode, &'a UiGlobalTransform, &'a Node);

/// PostUpdate system: right after the layout, which sets these corners to the least that they are.
pub fn round_corners(
    marked: Query<(Entity, &Concentric)>,
    mut nodes: Query<(&mut ComputedNode, &UiGlobalTransform, &Node)>,
    parents: Query<&ChildOf>,
    mut last: Local<EntityHashMap<(ComputedNode, Tick)>>,
) {
    last.retain(|entity, _| marked.contains(*entity));
    // What is outside comes first, as others can be in something that is concentric itself.
    let depth = |(entity, marked): (Entity, &Concentric)| {
        let depth = parents.iter_ancestors(entity).count();
        (depth, entity, marked.corners, marked.cuts)
    };
    let mut marked: Vec<_> = marked.iter().map(depth).collect();
    marked.sort_unstable();
    for (_, entity, corners, cuts) in marked {
        let Ok(own) = nodes.get(entity) else {
            continue;
        };
        let Some(found) = find_radii(own, (entity, cuts), &nodes, &parents) else {
            continue;
        };
        let (mut node, ..) = nodes.get_mut(entity).expect("it was there");
        let most = node.size.min_element() / 2.0;
        // Layout sets it again each time, so this is no change that anything has to react to.
        let own = &mut node.bypass_change_detection().border_radius;
        let own = [
            &mut own.top_left,
            &mut own.top_right,
            &mut own.bottom_right,
            &mut own.bottom_left,
        ];
        for ((own, found), _) in own.into_iter().zip(found).zip(corners).filter(|(_, c)| *c) {
            *own = own.max(Vec2::splat(found)).min(Vec2::splat(most));
        }
        // If all is as it was after the last time, nothing has to be drawn again because of it.
        match last.get(&entity) {
            Some((old, tick)) if *old == *node => node.set_last_changed(*tick),
            _ => _ = last.insert(entity, (*node, node.last_changed())),
        }
    }
}

/// The radii that fit the closest container that is rounded, in physical pixels
fn find_radii(
    (own, transform, _): Around,
    (entity, cuts): (Entity, bool),
    nodes: &Query<(&mut ComputedNode, &UiGlobalTransform, &Node)>,
    parents: &Query<&ChildOf>,
) -> Option<[f32; 4]> {
    // What was scrolled away before and after this, as if nothing was scrolled
    let (mut before, mut after) = (Vec2::ZERO, Vec2::ZERO);
    for around in parents.iter_ancestors(entity) {
        let Ok((node, outer, style)) = nodes.get(around) else {
            continue;
        };
        let scrolls = |axis| (axis == OverflowAxis::Scroll) as u8 as f32;
        let scrolls = Vec2::new(scrolls(style.overflow.x), scrolls(style.overflow.y));
        let hidden = (node.content_size - node.size + node.scrollbar_size).max(Vec2::ZERO);
        let mut gone = node.scroll_position * scrolls;
        let mut more = (hidden - node.scroll_position).max(Vec2::ZERO) * scrolls;
        if style.direction == InlineDirection::Rtl {
            std::mem::swap(&mut gone.x, &mut more.x);
        }
        before += gone;
        after += more;
        let radii = node.border_radius;
        let radii = [
            radii.top_left,
            radii.top_right,
            radii.bottom_right,
            radii.bottom_left,
        ];
        if radii.iter().all(|r| *r == Vec2::ZERO) {
            continue;
        }
        let center = outer.try_inverse()?.transform_point2(transform.translation);
        let start = center - own.size / 2.0 + node.size / 2.0 + before;
        let end = node.size / 2.0 - center - own.size / 2.0 + after;
        let insets = [
            start,
            Vec2::new(end.x, start.y),
            end,
            Vec2::new(start.x, end.y),
        ];
        return Some(std::array::from_fn(|i| {
            radius_inside(radii[i].min_element(), insets[i], cuts)
        }));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insets() {
        let radius = |x, y| radius_inside(16.0, Vec2::new(x, y), false);
        assert_eq!(radius(4.0, 4.0), 12.0);
        assert_eq!(radius(4.0, 100.0), 12.0);
        assert_eq!(radius(20.0, 100.0), 0.0);
        assert_eq!(radius(-4.0, 0.0), 16.0);
        // What cuts something off only does so in the corner itself.
        let radius = |x, y| radius_inside(16.0, Vec2::new(x, y), true);
        assert_eq!(radius(0.0, 0.0), 16.0);
        assert_eq!(radius(4.0, 4.0), 12.0);
        assert_eq!(radius(0.0, 100.0), 0.0);
    }
}
