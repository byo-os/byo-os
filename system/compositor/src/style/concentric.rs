//! Corners that have the same center as those of what they are in, with `rounded-concentric` or
//! `border-radius=concentric`.
//!
//! The container is the closest thing around it that is rounded. Its radius is made smaller by
//! how far inside of it a corner is, along the closer of the two edges. So everything in a list
//! with a padding is as round as the first and the last item. It depends on the layout, so it is
//! done after that, and also right if borders, paddings or anything else in between changes.

use bevy::prelude::*;
use bevy::ui::{OverflowAxis, UiGlobalTransform};

/// Which corners: top left, top right, bottom right, bottom left
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Concentric([bool; 4]);

pub fn mark(commands: &mut Commands, entity: Entity, corners: [bool; 4]) {
    if corners == [false; 4] {
        commands.entity(entity).remove::<Concentric>();
    } else {
        commands.entity(entity).insert(Concentric(corners));
    }
}

/// How round a corner is that is `inset` from the edges of something with this `radius`
fn radius_inside(radius: f32, inset: Vec2) -> f32 {
    // One that sticks out isn't any rounder.
    (radius - inset.min_element().max(0.0)).max(0.0)
}

type Around<'a> = (&'a ComputedNode, &'a UiGlobalTransform, &'a Node);

/// PostUpdate system: right after the layout, which sets these corners to the least that they are.
pub fn round_corners(
    marked: Query<(Entity, &Concentric)>,
    mut nodes: Query<(&mut ComputedNode, &UiGlobalTransform, &Node)>,
    parents: Query<&ChildOf>,
) {
    // What is outside comes first, as others can be in something that is concentric itself.
    let depth = |(entity, corners): (Entity, &Concentric)| {
        (parents.iter_ancestors(entity).count(), entity, corners.0)
    };
    let mut marked: Vec<_> = marked.iter().map(depth).collect();
    marked.sort_unstable();
    for (_, entity, corners) in marked {
        let Ok(own) = nodes.get(entity) else {
            continue;
        };
        let Some(found) = find_radii(own, entity, &nodes, &parents) else {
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
    }
}

/// The radii that fit the closest container that is rounded, in physical pixels
fn find_radii(
    (own, transform, _): Around,
    entity: Entity,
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
        before += node.scroll_position * scrolls;
        after += (hidden - node.scroll_position).max(Vec2::ZERO) * scrolls;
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
            radius_inside(radii[i].min_element(), insets[i])
        }));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insets() {
        assert_eq!(radius_inside(16.0, Vec2::new(4.0, 4.0)), 12.0);
        assert_eq!(radius_inside(16.0, Vec2::new(4.0, 100.0)), 12.0);
        assert_eq!(radius_inside(16.0, Vec2::new(20.0, 100.0)), 0.0);
        assert_eq!(radius_inside(16.0, Vec2::new(-4.0, 0.0)), 16.0);
    }
}
