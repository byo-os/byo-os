//! What shows where one is while someone goes from one thing to the next with a controller, as buttons and so on don't all do that
//! themselves: a bubble around what has the focus, which glides to the next thing. Themes have their own look for it, which is the
//! skin `controller-focus`.

use std::time::Duration;

use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;
use bevy::window::RequestRedraw;
use byo::EventKind;

use crate::events::config::EventSubscriptions;
use crate::events::seat::Seats;
use crate::id_map::IdMap;
use crate::locked::{BELOW, Locked};
use crate::parts::view_parts;
use crate::props::types::Focusable;
use crate::props::view::{ViewFields, ViewProps};
use crate::style::tailwind::apply_classes;
use crate::style::theme;
use crate::tree::ByoNode;

/// Between what has the focus and the ring around it
const GAP: f32 = 3.0;
/// What has no round corners itself gets these, or less if it is small.
const CORNER: f32 = 10.0;
/// How long it is on its way to the next thing
const GLIDES: Duration = Duration::from_millis(180);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    corner: Vec2,
    size: Vec2,
    radius: f32,
}

impl Place {
    fn toward(self, other: Self, part: f32) -> Self {
        Self {
            corner: self.corner.lerp(other.corner, part),
            size: self.size.lerp(other.size, part),
            radius: self.radius.lerp(other.radius, part),
        }
    }
}

/// The one for a seat
#[derive(Component)]
pub struct Ring {
    seat: String,
    target: String,
    now: Place,
    is_entered: bool,
    /// Where it was when it began to go to its target, and when that was
    from: Option<(Place, Duration)>,
}

impl Ring {
    /// Go on to where it should be. What only scrolls or moves has it right there.
    fn follow(&mut self, target: &str, place: Place, now: Duration) {
        if self.target != target {
            target.clone_into(&mut self.target);
            self.from = Some((self.now, now));
        }
        self.now = place;
        let Some((from, since)) = self.from else {
            return;
        };
        let part = (now.saturating_sub(since)).div_duration_f32(GLIDES);
        if part >= 1.0 || theme::current().has_reduced_motion {
            self.from = None;
            return;
        }
        self.now = from.toward(place, 1.0 - (1.0 - part).powi(3));
    }

    fn class(&self) -> String {
        let Place {
            corner: Vec2 { x, y },
            size: Vec2 { x: w, y: h },
            radius,
        } = self.now;
        let radius = if theme::current().is_square() {
            0.0
        } else {
            radius
        };
        let entered = if self.is_entered { ENTERED } else { "" };
        format!(
            "absolute left-[{x:.1}px] top-[{y:.1}px] w-[{w:.1}px] h-[{h:.1}px] rounded-[{radius:.1}px] \
             pointer-events-none {SKIN} {entered}"
        )
    }
}

const SKIN: &str = "skin-controller-focus";
/// Together with it, while the arrows are for what has the focus
const ENTERED: &str = "skin-controller-focus-entered";

/// How wide its line is, which is around the gap
fn line() -> f32 {
    let mut look = ViewFields::default();
    apply_classes(&mut look, SKIN);
    let width = look.border_width.map(|r| r.0.left);
    match width {
        Some(Val::Px(width)) => width,
        _ => 0.0,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    seats: Option<Res<Seats>>,
    ids: Res<IdMap>,
    locked: Option<Res<Locked>>,
    time: Res<Time<Real>>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility), Without<Ring>>,
    children: Query<&Children>,
    names: Query<&ByoNode>,
    events: Query<&EventSubscriptions>,
    mut views: Query<&mut ViewProps>,
    mut rings: Query<(Entity, &mut Ring)>,
    mut redraw: MessageWriter<RequestRedraw>,
    mut commands: Commands,
) {
    let mut wanted = Vec::new();
    for (seat, id) in seats.iter().flat_map(|s| s.directed()) {
        let Some(entity) = ids.get_entity(id).filter(|_| locked.is_none()) else {
            continue;
        };
        let mark = { children.iter_descendants(entity) }
            .find(|e| views.get(*e).is_ok_and(|v| v.focus_mark && !v.hidden));
        // Lists and text fields show by themselves where one is.
        let is_own = |v: &ViewProps| matches!(v.focusable, Focusable::Yes | Focusable::Tab);
        let has_steps = views.get(entity).is_ok_and(|v| v.focus_enter);
        // While someone types, the caret says enough.
        let is_typed_in = || {
            events
                .get(entity)
                .is_ok_and(|e| e.get(&EventKind::TextInput).is_some())
        };
        if seats.iter().any(|s| s.is_entered(seat)) && is_typed_in() {
            continue;
        }
        if mark.is_none() && !has_steps && views.get(entity).is_ok_and(is_own) {
            continue;
        }
        // It also glides from one row to the next.
        let (entity, id) = match mark {
            Some(mark) => (
                mark,
                names
                    .get(mark)
                    .ok()
                    .and_then(|n| n.id.as_deref())
                    .unwrap_or(id),
            ),
            None => (entity, id),
        };
        let Ok((node, transform, is_visible)) = nodes.get(entity) else {
            continue;
        };
        let scale = node.inverse_scale_factor;
        let middle = transform.transform_point2(Vec2::ZERO) * scale;
        let size = transform.transform_vector2(node.size()).abs() * scale;
        if !is_visible.get() || size.min_element() < 1.0 {
            continue;
        }
        let out = GAP + line();
        let own = node.border_radius.top_left.x * scale;
        let radius = own.max(CORNER.min(size.min_element() / 3.0));
        let place = Place {
            corner: middle - size / 2.0 - out,
            size: size + 2.0 * out,
            radius: radius + out,
        };
        wanted.push((seat, id, place));
    }
    let now = time.elapsed();
    for (entity, mut ring) in &mut rings {
        let Some(i) = wanted.iter().position(|(seat, ..)| *seat == ring.seat) else {
            commands.entity(entity).despawn();
            continue;
        };
        let (_, id, place) = wanted.swap_remove(i);
        ring.follow(id, place, now);
        ring.is_entered = seats.iter().any(|s| s.is_entered(&ring.seat));
        if ring.from.is_some() {
            redraw.write(RequestRedraw);
        }
        let class = Some(ring.class());
        if let Ok(mut props) = views.get_mut(entity)
            && props.class != class
        {
            props.class = class;
            // Layout only sees it in the next one.
            redraw.write(RequestRedraw);
        }
    }
    for (seat, id, place) in wanted {
        let ring = Ring {
            seat: seat.to_owned(),
            target: id.to_owned(),
            now: place,
            is_entered: seats.iter().any(|s| s.is_entered(seat)),
            from: None,
        };
        let mut props = ViewProps::default();
        props.class = Some(ring.class());
        let mut made = commands.spawn(view_parts());
        made.insert((props, BELOW, Pickable::IGNORE, ring));
        redraw.write(RequestRedraw);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_glides_to_the_next_thing() {
        let at = |x| Place {
            corner: Vec2::new(x, 0.0),
            size: Vec2::splat(40.0),
            radius: 8.0,
        };
        let ms = Duration::from_millis;
        let mut ring = Ring {
            seat: "s".into(),
            target: "a".into(),
            now: at(0.0),
            is_entered: false,
            from: None,
        };
        // If the same thing moves, it is there at once.
        ring.follow("a", at(50.0), ms(10));
        assert_eq!(ring.now, at(50.0));
        ring.follow("b", at(150.0), ms(100));
        assert_eq!(ring.now, at(50.0));
        ring.follow("b", at(150.0), ms(160));
        assert!(ring.now.corner.x > 100.0 && ring.now.corner.x < 150.0);
        ring.follow("b", at(150.0), ms(300));
        assert!(ring.now == at(150.0) && ring.from.is_none());
    }
}
