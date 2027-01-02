//! Help for a pointer that is moved with the stick of a controller (`snap`): it is slower on what can be clicked, and glides onto what
//! is close once the stick is let go.

use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::PointerId;
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;
use byo::EventKind;

use crate::events::config::EventSubscriptions;
use crate::events::gesture::front;
use crate::props::types::Focusable;
use crate::props::view::ViewProps;
use crate::tree::ByoNode;

/// How fast it is on what can be clicked
const SLOW: f32 = 0.55;
/// As close as this, something attracts it, in logical pixels.
const CLOSE: f32 = 36.0;
/// What is smaller is hit in the middle. In others, such as rows of a list, it goes no further than it has to.
const SMALL: f32 = 80.0;
/// What is higher isn't a control, but a whole list or page.
const HIGH: f32 = 140.0;

fn parent(world: &World, entity: Entity) -> Option<Entity> {
    let node = world.get::<ByoNode>(entity).and_then(|n| n.parent);
    node.or_else(|| world.get::<ChildOf>(entity).map(ChildOf::parent))
}

fn bounds(world: &World, entity: Entity) -> Option<Rect> {
    let node = world.get::<ComputedNode>(entity)?;
    let place = world.get::<UiGlobalTransform>(entity)?;
    let scale = node.inverse_scale_factor;
    let middle = place.transform_point2(Vec2::ZERO) * scale;
    let size = place.transform_vector2(node.size()).abs() * scale;
    (size.min_element() > 1.0).then(|| Rect::from_center_size(middle, size))
}

/// Where something is that one would click
fn target(world: &World, entity: Entity) -> Option<Rect> {
    let view = world.get::<ViewProps>(entity)?;
    let events = world.get::<EventSubscriptions>(entity);
    let has = |kind| events.is_some_and(|e| e.get(&kind).is_some());
    let is_it = has(EventKind::Click)
        || has(EventKind::PointerDown)
        || !matches!(view.focusable, Focusable::No | Focusable::Never);
    let is_visible = world.get::<InheritedVisibility>(entity);
    if !is_it || view.hidden || !is_visible.is_none_or(|v| v.get()) {
        return None;
    }
    bounds(world, entity).filter(|at| at.height() <= HIGH)
}

/// What is below a pointer, from the inside out
fn below<'w>(world: &'w World, pointer: &PointerId) -> impl Iterator<Item = Entity> + use<'w> {
    let hover = world.get_resource::<HoverMap>();
    let front = hover.and_then(|h| front(h, pointer));
    std::iter::successors(front, |e| parent(world, *e))
}

/// How much of a movement counts there
pub fn speed(world: &World, pointer: &PointerId) -> f32 {
    let is_on_it = below(world, pointer).any(|e| target(world, e).is_some());
    if is_on_it { SLOW } else { 1.0 }
}

/// The closest point of something from which one would say that it is on it
fn into(at: Rect, from: Vec2) -> Vec2 {
    let middle = at.center();
    let along = |from: f32, min: f32, max: f32, middle: f32| {
        let margin = SMALL / 4.0;
        match max - min < SMALL {
            true => middle,
            false => from.clamp(min + margin, max - margin),
        }
    };
    Vec2::new(
        along(from.x, at.min.x, at.max.x, middle.x),
        along(from.y, at.min.y, at.max.y, middle.y),
    )
}

/// Where a pointer that is at `from` should go to now that the stick is let go
pub fn closest(world: &World, pointer: &PointerId, from: Vec2) -> Option<Vec2> {
    let found = below(world, pointer).find_map(|around| {
        if let Some(at) = target(world, around) {
            return Some(into(at, from));
        }
        // What is next to it is in the same thing, such as a toolbar or a window. Others could be behind that.
        let mut best: Option<(f32, Vec2)> = None;
        let mut stack = vec![around];
        while let Some(next) = stack.pop() {
            if let Some(at) = target(world, next) {
                let far = (from.clamp(at.min, at.max) - from).length();
                if far <= CLOSE && best.is_none_or(|(old, _)| far < old) {
                    best = Some((far, into(at, from)));
                }
            }
            match world.get::<ByoNode>(next) {
                Some(node) => stack.extend(&node.children),
                None => stack.extend(world.get::<Children>(next).into_iter().flatten()),
            }
        }
        best.map(|(_, to)| to)
    });
    found.filter(|to| (to - from).length() > 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_things_are_hit_in_the_middle() {
        let button = Rect::new(100.0, 100.0, 160.0, 130.0);
        assert_eq!(
            into(button, Vec2::new(90.0, 140.0)),
            Vec2::new(130.0, 115.0)
        );
        let row = Rect::new(0.0, 100.0, 500.0, 140.0);
        assert_eq!(into(row, Vec2::new(300.0, 95.0)), Vec2::new(300.0, 120.0));
        assert_eq!(into(row, Vec2::new(520.0, 95.0)), Vec2::new(480.0, 120.0));
    }
}
