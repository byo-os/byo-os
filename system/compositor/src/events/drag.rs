//! Dragging something from one place to another. See `CLIPBOARD.md`.
//!
//! Whoever lets someone drag something makes a `drag` object while the pointer is pressed. What
//! is in it follows the pointer. The objects below get `dragover`, and whoever handles that is
//! where it would go. That is asked again and again, even if the pointer doesn't move, because
//! the answer can change. At the end, there is one more `dragover`, whose answer counts.

use std::time::{Duration, Instant};

use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::{PointerId, PointerLocation};
use bevy::prelude::*;
use bevy::window::{RequestRedraw, SystemCursorIcon};

use byo::protocol::EventKind;
use byo::{FromProps, Prop};

use super::engine::{DragOver, EngineHandle, EngineInput};
use super::observers::Dispatcher;
use super::seat::Seats;
use crate::id_map::IdMap;
use crate::style::OwnPointerEvents;

/// How long after the last `dragover` there is another one if nothing happens.
const AGAIN: Duration = Duration::from_millis(100);

#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct DragProps {
    /// Whose pointer it is.
    pub seat: Option<String>,
    /// If they have several, like fingers.
    pub pointer_id: Option<i64>,
    pub types: Option<String>,
    pub actions: Option<String>,
    pub secret: bool,
    /// Where the content is relative to the pointer.
    pub x: f32,
    pub y: f32,
}

impl DragProps {
    fn can(&self, action: &str) -> bool {
        self.actions().any(|a| a == action)
    }

    fn actions(&self) -> impl Iterator<Item = &str> {
        let actions = self.actions.as_deref().unwrap_or("copy");
        actions.split(',').map(str::trim)
    }

    /// What the keys that are down stand for, or else the first.
    fn action(&self, keys: &ButtonInput<KeyCode>) -> &str {
        let first = || self.actions().next().unwrap_or("copy");
        self.chosen(keys).unwrap_or_else(first)
    }

    fn chosen(&self, keys: &ButtonInput<KeyCode>) -> Option<&'static str> {
        let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
        let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
        let wanted = match (ctrl, shift) {
            (true, true) => "link",
            (true, false) => "copy",
            (false, true) => "move",
            (false, false) => return None,
        };
        self.can(wanted).then_some(wanted)
    }
}

/// What a `dragover` was about.
#[derive(Debug, Clone, PartialEq)]
struct Over {
    entity: Option<Entity>,
    at: Vec2,
    action: String,
}

#[derive(Debug)]
struct Drag {
    entity: Entity,
    id: String,
    pointer: PointerId,
    at: Vec2,
    /// Who would take it, and what they would do.
    target: Option<(String, String)>,
    last: Option<(Over, Instant)>,
    /// Nobody has answered the last one yet.
    is_waiting: bool,
    is_released: bool,
    /// What is below it was asked after that, so it is about where it was released.
    is_asked_last: bool,
}

/// What is being dragged now.
#[derive(Resource, Default)]
pub struct Drags {
    active: Vec<Drag>,
    /// The escape key was pressed in this frame, and ended them.
    pub is_cancelled: bool,
}

impl Drags {
    /// The cursor for something that has the pointer itself, because it is dragged.
    pub fn cursor(&self, entity: Entity) -> Option<SystemCursorIcon> {
        let drag = self.active.iter().find(|d| d.entity == entity)?;
        let action = drag.target.as_ref().map(|(_, action)| action.as_str());
        Some(match action {
            None => SystemCursorIcon::Grabbing,
            Some("copy") => SystemCursorIcon::Copy,
            Some("link") => SystemCursorIcon::Alias,
            Some(_) => SystemCursorIcon::Move,
        })
    }
}

/// What an object needs so that it can be drawn.
pub fn parts() -> impl Bundle {
    let node = Node {
        position_type: PositionType::Absolute,
        display: Display::None,
        ..default()
    };
    // What is dragged shouldn't be in the way of what is below.
    let events = OwnPointerEvents::NONE;
    (DragProps::default(), node, GlobalZIndex(i32::MAX), events)
}

/// Tell the source what would happen if it was released.
fn tell_source(engine: &EngineHandle, kind: EventKind, drag: &Drag, is_done: bool) {
    let mut props = Vec::new();
    if let Some((target, action)) = &drag.target {
        props.push(Prop::val("action", action.as_str()));
        if is_done {
            props.push(Prop::val("target", target.as_str()));
        }
    }
    let id = drag.id.clone();
    engine.send(EngineInput::Direct { kind, id, props });
}

fn leave(engine: &EngineHandle, drag: &str, target: &str) {
    engine.send(EngineInput::Direct {
        kind: EventKind::DragLeave,
        id: target.to_owned(),
        props: vec![Prop::val("drag", drag)],
    });
}

/// Before captures hide what is below the pointers.
#[allow(clippy::too_many_arguments)]
pub fn update_drags(
    mut drags: ResMut<Drags>,
    added: Query<Entity, Added<DragProps>>,
    mut objects: Query<(&DragProps, &mut Node)>,
    ids: Res<IdMap>,
    hover: Res<HoverMap>,
    seats: Option<Res<Seats>>,
    keys: Res<ButtonInput<KeyCode>>,
    pointers: Query<(&PointerId, &PointerLocation)>,
    dispatcher: Dispatcher,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let engine = dispatcher.engine();
    let place = |pointer: &PointerId| {
        let (_, place) = pointers.iter().find(|(id, _)| *id == pointer)?;
        place.location.as_ref().map(|l| l.position)
    };
    for entity in &added {
        let (Some(id), Ok((props, _))) = (ids.get_id(entity), objects.get(entity)) else {
            continue;
        };
        // Only the seat of the compositor has pointers so far.
        let name = |seat: &str| seats.as_ref().map(|s| s.full_name(seat));
        let wanted = props.seat.as_deref().and_then(name);
        let ours = seats.as_ref().and_then(|s| s.pointer_seat());
        let is_ours = wanted.is_none() || ours.is_none() || wanted.as_deref() == ours;
        let mut pressed = pointers.iter().map(|(id, _)| id).filter(|pointer| {
            let is_it = |id| dispatcher.is_pointer(pointer, id);
            dispatcher.is_pressed(pointer) && props.pointer_id.is_none_or(is_it)
        });
        let pointer = pressed.next().filter(|_| is_ours).copied();
        let drag = Drag {
            entity,
            id: id.to_owned(),
            pointer: pointer.unwrap_or(PointerId::Mouse),
            at: pointer.as_ref().and_then(place).unwrap_or_default(),
            target: None,
            last: None,
            is_waiting: false,
            is_released: false,
            is_asked_last: false,
        };
        // Each seat only drags one thing.
        if pointer.is_some() {
            for old in drags.active.drain(..) {
                if let Some((target, _)) = &old.target {
                    leave(engine, &old.id, target);
                }
                let ended = Drag {
                    target: None,
                    ..old
                };
                tell_source(engine, EventKind::DragEnd, &ended, true);
                if let Ok((_, mut node)) = objects.get_mut(ended.entity) {
                    node.display = Display::None;
                }
            }
            engine.send(EngineInput::Drag {
                byo_id: drag.id.clone(),
                pointer: dispatcher.number(&drag.pointer),
            });
            drags.active.push(drag);
        } else {
            // It was released before we heard of it.
            tell_source(engine, EventKind::DragEnd, &drag, true);
        }
    }

    for answer in engine.drag_answers.take() {
        let Some(drag) = drags.active.iter_mut().find(|d| d.id == answer.id) else {
            continue;
        };
        drag.is_waiting = false;
        let asked = drag.last.as_ref().map(|(over, _)| over.action.clone());
        let props = objects.get(drag.entity).ok().map(|(props, _)| props);
        let target = answer.target.map(|(target, action)| {
            let action = action.filter(|a| props.is_some_and(|p| p.can(a)));
            (target, action.or(asked).unwrap_or_default())
        });
        change_target(engine, drag, target);
    }

    let is_cancelled = keys.just_pressed(KeyCode::Escape);
    drags.is_cancelled = is_cancelled && !drags.active.is_empty();
    drags.active.retain_mut(|drag| {
        let Ok((props, mut node)) = objects.get_mut(drag.entity) else {
            // The source doesn't want to any more.
            if let Some((target, _)) = &drag.target {
                leave(engine, &drag.id, target);
            }
            return false;
        };
        if !drag.is_released
            && let Some(at) = place(&drag.pointer)
        {
            drag.at = at;
        }
        let is_last = drag.is_asked_last && !drag.is_waiting;
        drag.is_released |= !dispatcher.is_pressed(&drag.pointer);
        if is_last || is_cancelled {
            if is_cancelled {
                change_target(engine, drag, None);
            }
            if let Some((target, action)) = &drag.target {
                let mut over = over_props(&drag.id, props, action);
                let at = [("client-x", drag.at.x), ("client-y", drag.at.y)];
                over.extend(at.map(|(name, value)| Prop::val(name, value.to_string())));
                over.extend(dispatcher.place_on(target, drag.at));
                over.extend(
                    seats
                        .as_ref()
                        .and_then(|s| s.pointer_seat())
                        .map(|seat| Prop::val("seat", seat)),
                );
                engine.send(EngineInput::Direct {
                    kind: EventKind::Drop,
                    id: target.clone(),
                    props: over,
                });
            }
            tell_source(engine, EventKind::DragEnd, drag, true);
            node.display = Display::None;
            return false;
        }

        let (left, top) = (Val::Px(drag.at.x + props.x), Val::Px(drag.at.y + props.y));
        if (node.left, node.top, node.display) != (left, top, Display::Flex) {
            (node.left, node.top, node.display) = (left, top, Display::Flex);
        }
        if !drag.is_waiting {
            let hits = hover.get(&drag.pointer);
            let front = hits.and_then(|h| h.iter().min_by(|a, b| a.1.depth.total_cmp(&b.1.depth)));
            let props_chosen = props.chosen(&keys).map(|_| Prop::flag("chosen"));
            let over = Over {
                entity: front.map(|(entity, _)| *entity),
                at: drag.at,
                action: props.action(&keys).to_owned(),
            };
            let is_same = |(last, at): &(Over, Instant)| *last == over && at.elapsed() < AGAIN;
            if drag.is_released || !drag.last.as_ref().is_some_and(is_same) {
                let mut props = over_props(&drag.id, props, &over.action);
                props.extend(props_chosen);
                let about = DragOver {
                    id: drag.id.clone(),
                    props,
                };
                // It is answered, even if nobody wants to hear of it.
                dispatcher.drag_over(over.entity, &drag.pointer, over.at, about);
                drag.last = Some((over, Instant::now()));
                drag.is_waiting = true;
                drag.is_asked_last = drag.is_released;
            }
        }
        redraw.write(RequestRedraw);
        true
    });
}

fn change_target(engine: &EngineHandle, drag: &mut Drag, target: Option<(String, String)>) {
    if drag.target == target {
        return;
    }
    let id = target.as_ref().map(|(id, _)| id);
    if let Some((old, _)) = &drag.target
        && Some(old) != id
    {
        leave(engine, &drag.id, old);
    }
    let action = |target: &Option<(String, String)>| target.as_ref().map(|(_, a)| a.clone());
    let is_news = action(&drag.target) != action(&target);
    drag.target = target;
    if is_news {
        tell_source(engine, EventKind::DragTarget, drag, false);
    }
}

fn over_props(id: &str, props: &DragProps, action: &str) -> Vec<Prop> {
    let mut over = vec![
        Prop::val("drag", id),
        Prop::val("types", props.types.as_deref().unwrap_or_default()),
        Prop::val("actions", props.actions.as_deref().unwrap_or("copy")),
        Prop::val("action", action),
    ];
    over.extend(props.secret.then(|| Prop::flag("secret")));
    over
}
