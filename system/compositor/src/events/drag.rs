//! Dragging something from one place to another. See `CLIPBOARD.md`.
//!
//! Whoever lets someone drag something makes a `drag` object while the pointer is pressed. What
//! is in it follows the pointer. The objects below get `dragover`, and whoever handles that is
//! where it would go. That is asked again and again, even if the pointer doesn't move, because
//! the answer can change. At the end, there is one more `dragover`, whose answer counts.
//!
//! Someone can also hold it for a while. Then it is in a `hold` object, until that is carried on
//! with the next press. Whoever let someone drag it doesn't hear of any of this.

use std::time::{Duration, Instant};

use bevy::camera::NormalizedRenderTarget;
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::{Location, PointerId, PointerLocation};
use bevy::prelude::*;
use bevy::window::{RequestRedraw, SystemCursorIcon};

use byo::protocol::EventKind;
use byo::{FromProps, Prop};

use super::engine::{DragOver, EngineHandle, EngineInput, Modifiers};
use super::observers::Dispatcher;
use super::seat::Seats;
use crate::cursor::Shaking;
use crate::id_map::IdMap;
use crate::style::OwnPointerEvents;

/// How long after the last `dragover` there is another one if nothing happens.
const AGAIN: Duration = Duration::from_millis(100);

/// The action of whoever only wants to hold something
const HOLD: &str = "hold";

/// How long they can take to make a `hold` for it
const HOLDING: Duration = Duration::from_secs(5);

/// How close to an edge the pointer has to be, and for how long, to tell a `drag-watcher`
const EDGE: f32 = 6.0;
const RESTS: Duration = Duration::from_millis(150);

#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct DragProps {
    /// Whose pointer it is.
    pub seat: Option<String>,
    /// If they have several, like fingers.
    pub pointer_id: Option<i64>,
    pub types: Option<String>,
    pub actions: Option<String>,
    pub name: Option<String>,
    pub secret: bool,
    /// Whether someone may hold it: always, unless this is `copy` or `none`
    pub hold: Option<String>,
    /// Where the content is relative to the pointer.
    pub x: f32,
    pub y: f32,
}

/// Where something is that was dragged there, until someone drags it on
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct HoldProps {
    /// The ID of the `drag`
    pub drag: Option<String>,
}

/// Whoever has one is told that something is dragged.
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct DragWatcherProps {
    /// `left` or `right`, to know when it is dragged there
    pub edge: Option<String>,
}

impl DragProps {
    fn can(&self, action: &str) -> bool {
        self.actions().any(|a| a == action)
    }

    fn actions(&self) -> impl Iterator<Item = &str> {
        let actions = self.actions.as_deref().unwrap_or("copy");
        actions.split(',').map(str::trim)
    }

    fn can_be_held(&self) -> bool {
        self.hold.is_none()
    }

    /// What the keys that are down stand for, or else the first.
    fn action(&self, held: Modifiers) -> &str {
        let first = || self.actions().next().unwrap_or("copy");
        self.chosen(held).unwrap_or_else(first)
    }

    fn chosen(&self, held: Modifiers) -> Option<&'static str> {
        let wanted = match (held.ctrl, held.shift) {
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

/// A `hold` object
#[derive(Debug, Clone)]
struct Holder {
    entity: Entity,
    id: String,
}

#[derive(Debug)]
struct Drag {
    entity: Entity,
    id: String,
    pointer: PointerId,
    /// The seat of the pointer, if someone else has made that
    guest: Option<String>,
    at: Vec2,
    /// Where it was held, if it was. It goes back there if nobody takes it.
    from: Option<Holder>,
    /// Who would take it, and what they would do.
    target: Option<(String, String)>,
    last: Option<(Over, Instant)>,
    /// What is below the pointer
    front: Option<Entity>,
    /// Nobody has answered the last one yet.
    is_waiting: bool,
    is_released: bool,
    /// What is below it was asked after that, so it is about where it was released.
    is_asked_last: bool,
    watched: Watched,
}

/// What each `drag-watcher` knows of something that is dragged
#[derive(Debug)]
struct Watched {
    since: Instant,
    shaking: Shaking,
    /// Since when the pointer is at the edge of a watcher
    at_edge: Option<Instant>,
    is_told: bool,
    is_shake_told: bool,
    is_edge_told: bool,
}

impl Drag {
    fn new(entity: Entity, id: &str, pointer: PointerId, at: Vec2) -> Self {
        let mut shaking = Shaking::default();
        shaking.moved(at.x, Duration::ZERO);
        Self {
            entity,
            id: id.to_owned(),
            pointer,
            guest: None,
            at,
            from: None,
            target: None,
            last: None,
            front: None,
            is_waiting: false,
            is_released: false,
            is_asked_last: false,
            watched: Watched {
                since: Instant::now(),
                shaking,
                at_edge: None,
                is_told: false,
                is_shake_told: false,
                is_edge_told: false,
            },
        }
    }

    /// Who takes it, and what they do. Those who only hold it are none of the source's business.
    fn taker(&self) -> Option<&(String, String)> {
        self.target.as_ref().filter(|(_, action)| action != HOLD)
    }
}

/// Something that was released where someone holds it. Its source thinks that it is still dragged.
#[derive(Debug)]
struct Held {
    entity: Entity,
    id: String,
    /// Until they have made one, there is none.
    holder: Option<Holder>,
    since: Instant,
    /// How large its picture was while it was dragged
    size: Option<Vec2>,
    /// Its picture is in there.
    is_placed: bool,
}

impl Held {
    fn new(entity: Entity, id: &str, holder: Option<Holder>, size: Option<Vec2>) -> Self {
        Self {
            entity,
            id: id.to_owned(),
            holder,
            since: Instant::now(),
            size,
            is_placed: false,
        }
    }
}

/// What is being dragged now.
#[derive(Resource, Default)]
pub struct Drags {
    active: Vec<Drag>,
    held: Vec<Held>,
    /// What to carry on: the `hold`, and with which pointer
    carried: Vec<(String, Option<i64>)>,
    /// The escape key was pressed in this frame, and ended them.
    pub is_cancelled: bool,
}

impl Drags {
    /// `.carry`: what is in a `hold` follows the pointer that is pressed, as it did before.
    pub fn carry(&mut self, hold: String, pointer: Option<i64>) {
        self.carried.push((hold, pointer));
    }

    /// Whether someone drags something with a pointer that others have made for this seat
    pub fn has_guest(&self, seat: &str) -> bool {
        let mut active = self.active.iter();
        active.any(|d| d.guest.as_deref() == Some(seat))
    }

    /// The cursor for something that has the pointer itself, because it is dragged.
    pub fn cursor(&self, entity: Entity) -> Option<SystemCursorIcon> {
        let drag = self.active.iter().find(|d| d.entity == entity)?;
        let action = drag.target.as_ref().map(|(_, action)| action.as_str());
        Some(match action {
            None | Some(HOLD) => SystemCursorIcon::Grabbing,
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
    (DragProps::default(), node, crate::locked::BELOW, events)
}

/// Tell the source what would happen if it was released.
fn tell_source(engine: &EngineHandle, kind: EventKind, drag: &Drag, is_done: bool) {
    let mut props = Vec::new();
    if let Some((target, action)) = drag.taker() {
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

/// Tell whoever holds something what became of it.
fn tell_holder(engine: &EngineHandle, holder: &Holder, props: Vec<Prop>) {
    engine.send(EngineInput::Direct {
        kind: EventKind::DragEnd,
        id: holder.id.clone(),
        props,
    });
}

/// Nobody takes it. It goes back to where it was held, or else it is over.
fn cancel(
    engine: &EngineHandle,
    ids: &IdMap,
    node: &mut Node,
    held: &mut Vec<Held>,
    drag: &mut Drag,
    size: Option<Vec2>,
) {
    change_target(engine, drag, None);
    match drag.from.take().filter(|f| ids.get_id(f.entity).is_some()) {
        Some(holder) => {
            tell_holder(engine, &holder, Vec::new());
            held.push(Held::new(drag.entity, &drag.id, Some(holder), size));
        }
        None => {
            tell_source(engine, EventKind::DragEnd, drag, true);
            node.display = Display::None;
        }
    }
}

/// How wide the screen is that a pointer is on
fn width_of(location: &Location, windows: &Query<&Window>) -> Option<f32> {
    match &location.target {
        NormalizedRenderTarget::Window(window) => {
            windows.get(window.entity()).ok().map(Window::width)
        }
        _ => None,
    }
}

/// Before captures hide what is below the pointers.
#[allow(clippy::too_many_arguments)]
pub fn update_drags(
    mut drags: ResMut<Drags>,
    added: Query<Entity, Added<DragProps>>,
    mut objects: Query<(&DragProps, &mut Node)>,
    holds: Query<(Entity, &HoldProps)>,
    watchers: Query<(Entity, &DragWatcherProps)>,
    ids: Res<IdMap>,
    hover: Res<HoverMap>,
    seats: Option<Res<Seats>>,
    keys: Res<ButtonInput<KeyCode>>,
    pointers: Query<(&PointerId, &PointerLocation)>,
    windows: Query<&Window>,
    nodes: Query<&ComputedNode>,
    dispatcher: Dispatcher,
    mut commands: Commands,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let engine = dispatcher.engine();
    let location = |pointer: &PointerId| {
        let (_, place) = pointers.iter().find(|(id, _)| *id == pointer)?;
        place.location.as_ref()
    };
    let place = |pointer: &PointerId| location(pointer).map(|l| l.position);
    let guest_of = |pointer: &PointerId| dispatcher.guest_seat(pointer).map(str::to_owned);
    let ours = seats.as_ref().and_then(|s| s.pointer_seat());
    let pressed = |wanted: Option<i64>, seat: Option<&str>| {
        let is_it = |pointer: &&PointerId| {
            let is_wanted = |id| dispatcher.is_pointer(pointer, id);
            let of = dispatcher.guest_seat(pointer).or(ours);
            let has_seat = seat.is_none() || of.is_none() || seat == of;
            has_seat && dispatcher.is_pressed(pointer) && wanted.is_none_or(is_wanted)
        };
        let all = || pointers.iter().map(|(id, _)| id).filter(is_it);
        // Whoever doesn't say whose it is mostly means the person who is here.
        let own = all().find(|id| !id.is_custom());
        own.or_else(|| all().next()).copied()
    };
    let size_of = |entity: Entity| {
        let node = nodes.get(entity).ok()?;
        let size = node.size() * node.inverse_scale_factor;
        (size.min_element() > 0.0).then_some(size)
    };
    let holder_of = |drag: &str| {
        let mut holds = holds
            .iter()
            .filter(|(_, h)| h.drag.as_deref() == Some(drag));
        holds.find_map(|(entity, _)| {
            let id = ids.get_id(entity)?.to_owned();
            Some(Holder { entity, id })
        })
    };
    let Drags {
        active,
        held,
        carried,
        is_cancelled: was_cancelled,
    } = &mut *drags;

    let mut new = Vec::new();
    for entity in &added {
        let (Some(id), Ok((props, _))) = (ids.get_id(entity), objects.get(entity)) else {
            continue;
        };
        let name = |seat: &str| seats.as_ref().map(|s| s.full_name(seat));
        let wanted = props.seat.as_deref().and_then(name);
        let holder = holder_of(id);
        if holder.is_some() {
            // We have started again, and it was there before.
            held.push(Held::new(entity, id, holder, None));
            continue;
        }
        match pressed(props.pointer_id, wanted.as_deref()) {
            Some(pointer) => {
                let at = place(&pointer).unwrap_or_default();
                new.push(Drag {
                    guest: guest_of(&pointer),
                    ..Drag::new(entity, id, pointer, at)
                });
            }
            // It was released before we heard of it.
            None => {
                let drag = Drag::new(entity, id, PointerId::Mouse, Vec2::ZERO);
                tell_source(engine, EventKind::DragEnd, &drag, true);
            }
        }
    }
    for (id, pointer) in carried.drain(..) {
        let Some(entity) = ids.get_entity(&id) else {
            continue;
        };
        let holder = Holder { entity, id };
        let is_it = |h: &Held| h.holder.as_ref().is_some_and(|h| h.entity == entity);
        let found = held.iter().position(is_it).zip(pressed(pointer, None));
        let Some((index, pointer)) = found else {
            // It was only clicked, or is on its way already.
            if !active
                .iter()
                .any(|d| d.from.as_ref().is_some_and(|f| f.entity == entity))
            {
                tell_holder(engine, &holder, Vec::new());
            }
            continue;
        };
        let held = held.swap_remove(index);
        if let Ok((_, mut node)) = objects.get_mut(held.entity) {
            (node.width, node.height) = (Val::Auto, Val::Auto);
            let mut picture = commands.entity(held.entity);
            picture.remove::<ChildOf>();
            picture.insert((crate::locked::BELOW, UiTransform::IDENTITY));
        }
        let at = place(&pointer).unwrap_or_default();
        let mut drag = Drag::new(held.entity, &held.id, pointer, at);
        drag.from = Some(holder);
        drag.guest = guest_of(&pointer);
        new.push(drag);
    }
    for drag in new {
        // Each seat only drags one thing.
        for mut old in active.extract_if(.., |old| old.guest == drag.guest) {
            if let Ok((_, mut node)) = objects.get_mut(old.entity) {
                let size = size_of(old.entity);
                cancel(engine, &ids, &mut node, held, &mut old, size);
            }
            watch(engine, &watchers, &ids, None, &old, "end");
        }
        engine.send(EngineInput::Drag {
            byo_id: drag.id.clone(),
            pointer: dispatcher.number(&drag.pointer),
        });
        active.push(drag);
    }

    for answer in engine.drag_answers.take() {
        let Some(drag) = active.iter_mut().find(|d| d.id == answer.id) else {
            continue;
        };
        drag.is_waiting = false;
        let asked = drag.last.as_ref().map(|(over, _)| over.action.clone());
        let props = objects.get(drag.entity).ok().map(|(props, _)| props);
        let target = answer.target.map(|(target, action)| {
            let can = |p: &DragProps, a: &str| match a {
                HOLD => p.can_be_held(),
                _ => p.can(a),
            };
            let action = action.filter(|a| props.is_some_and(|p| can(p, a)));
            (target, action.or(asked).unwrap_or_default())
        });
        change_target(engine, drag, target);
    }

    let is_escaped = keys.just_pressed(KeyCode::Escape);
    *was_cancelled = is_escaped && active.iter().any(|d| d.guest.is_none());
    active.retain_mut(|drag| {
        let Ok((props, mut node)) = objects.get_mut(drag.entity) else {
            // The source doesn't want to any more.
            if let Some((target, _)) = &drag.target {
                leave(engine, &drag.id, target);
            }
            if let Some(holder) = &drag.from {
                tell_holder(engine, holder, vec![Prop::flag("gone")]);
            }
            watch(engine, &watchers, &ids, None, drag, "end");
            return false;
        };
        if !drag.is_released
            && let Some(at) = place(&drag.pointer)
        {
            drag.at = at;
        }
        let is_cancelled = match &drag.guest {
            None => is_escaped,
            // It is also over if the pointer is gone, instead of dropping what it had.
            Some(seat) => {
                dispatcher.guest_seat(&drag.pointer).is_none()
                    || seats.as_ref().is_some_and(|s| s.is_escaping(seat))
            }
        };
        let width = location(&drag.pointer).and_then(|l| width_of(l, &windows));
        watch_place(engine, &watchers, &ids, props, drag, width);
        let is_last = drag.is_asked_last && !drag.is_waiting;
        drag.is_released |= !dispatcher.is_pressed(&drag.pointer);
        if is_last || is_cancelled {
            watch(engine, &watchers, &ids, Some(props), drag, "end");
            let size = size_of(drag.entity);
            // Holding what one holds already changes nothing.
            let is_back = drag.taker().is_none() && drag.from.is_some();
            let target = drag.target.clone().filter(|_| !is_cancelled && !is_back);
            let Some((target, action)) = target else {
                cancel(engine, &ids, &mut node, held, drag, size);
                return false;
            };
            let mut over = over_props(&drag.id, props, &action);
            let at = [("client-x", drag.at.x), ("client-y", drag.at.y)];
            over.extend(at.map(|(name, value)| Prop::val(name, value.to_string())));
            over.extend(dispatcher.place_on(&target, drag.at));
            let seat = drag.guest.as_deref().or(ours);
            over.extend(seat.map(|seat| Prop::val("seat", seat)));
            engine.send(EngineInput::Direct {
                kind: EventKind::Drop,
                id: target,
                props: over,
            });
            if action == HOLD {
                held.push(Held::new(drag.entity, &drag.id, None, size));
                return false;
            }
            tell_source(engine, EventKind::DragEnd, drag, true);
            if let Some(holder) = &drag.from {
                tell_holder(engine, holder, vec![Prop::val("action", action)]);
            }
            node.display = Display::None;
            return false;
        }

        let (left, top) = (Val::Px(drag.at.x + props.x), Val::Px(drag.at.y + props.y));
        if (node.left, node.top, node.display) != (left, top, Display::Flex) {
            (node.left, node.top, node.display) = (left, top, Display::Flex);
        }
        // The pointer of a finger is gone as soon as it is lifted, but it still counts where that was.
        if !(drag.is_released && drag.pointer.is_touch()) {
            let hits = hover.get(&drag.pointer).into_iter().flatten();
            let front = hits.min_by(|a, b| a.1.depth.total_cmp(&b.1.depth));
            drag.front = front.map(|(entity, _)| *entity);
        }
        if !drag.is_waiting {
            let modifiers = dispatcher.modifiers(&drag.pointer);
            let props_chosen = props.chosen(modifiers).map(|_| Prop::flag("chosen"));
            let over = Over {
                entity: drag.front,
                at: drag.at,
                action: props.action(modifiers).to_owned(),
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

    held.retain_mut(|held| {
        if held.holder.is_none() {
            held.holder = holder_of(&held.id);
        }
        let is_gone = ids.get_entity(&held.id) != Some(held.entity);
        let is_over = match &held.holder {
            None => {
                redraw.write(RequestRedraw);
                held.since.elapsed() > HOLDING
            }
            Some(holder) => ids.get_id(holder.entity).is_none(),
        };
        if is_over {
            // Whoever held it doesn't any more. For its source, it was never dropped anywhere.
            let drag = Drag::new(held.entity, &held.id, PointerId::Mouse, Vec2::ZERO);
            tell_source(engine, EventKind::DragEnd, &drag, true);
            if let Ok((_, mut node)) = objects.get_mut(held.entity)
                && !held.is_placed
            {
                node.display = Display::None;
            }
        } else if is_gone && let Some(holder) = &held.holder {
            tell_holder(engine, holder, vec![Prop::flag("gone")]);
        }
        !is_over && !is_gone
    });
}

/// Put the pictures of what is held into the middle of where that is, as large as there is space.
pub fn place_held(
    mut drags: ResMut<Drags>,
    mut objects: Query<(&mut Node, &mut UiTransform), With<DragProps>>,
    nodes: Query<&ComputedNode>,
    mut commands: Commands,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    for held in &mut drags.bypass_change_detection().held {
        let (Some(holder), Ok((mut node, mut transform))) =
            (&held.holder, objects.get_mut(held.entity))
        else {
            continue;
        };
        if !held.is_placed {
            held.is_placed = true;
            let mut picture = commands.entity(held.entity);
            // It has to be in front of what it is in, and nothing else.
            picture.remove::<GlobalZIndex>();
            picture.insert(ChildOf(holder.entity));
            // Otherwise, text would only be as wide as the space.
            if let Some(size) = held.size {
                (node.width, node.height) = (Val::Px(size.x), Val::Px(size.y));
            }
            // Where it was on the screen says nothing in there. The layout comes later.
            (node.left, node.top, node.display) = (Val::ZERO, Val::ZERO, Display::Flex);
            redraw.write(RequestRedraw);
        }
        let (Ok(around), Ok(own)) = (nodes.get(holder.entity), nodes.get(held.entity)) else {
            continue;
        };
        if around.size().min_element() <= 0.0 {
            continue;
        }
        let size = own.size();
        let fits = (around.size() / size.max(Vec2::ONE)).min_element().min(1.0);
        let at = (around.size() - size) / 2.0 * own.inverse_scale_factor;
        let (left, top) = (Val::Px(at.x), Val::Px(at.y));
        if (node.left, node.top, node.display) != (left, top, Display::Flex) {
            (node.left, node.top, node.display) = (left, top, Display::Flex);
            redraw.write(RequestRedraw);
        }
        let scale = Vec2::splat(fits);
        if transform.scale != scale {
            transform.scale = scale;
            redraw.write(RequestRedraw);
        }
    }
}

/// Tell each watcher something about what is dragged.
fn watch(
    engine: &EngineHandle,
    watchers: &Query<(Entity, &DragWatcherProps)>,
    ids: &IdMap,
    props: Option<&DragProps>,
    drag: &Drag,
    what: &'static str,
) {
    for (entity, _) in watchers {
        let Some(id) = ids.get_id(entity) else {
            continue;
        };
        let mut news = vec![
            Prop::val("what", what),
            Prop::val("drag", drag.id.as_str()),
            Prop::val("client-x", drag.at.x.to_string()),
            Prop::val("client-y", drag.at.y.to_string()),
        ];
        let hold = props.and_then(|p| p.hold.as_deref());
        news.extend(hold.map(|hold| Prop::val("hold", hold)));
        engine.send(EngineInput::Direct {
            kind: EventKind::from_wire("dragwatch"),
            id: id.to_owned(),
            props: news,
        });
    }
}

/// Tell them that it has started, was shaken, or is at the edge, each only once.
fn watch_place(
    engine: &EngineHandle,
    watchers: &Query<(Entity, &DragWatcherProps)>,
    ids: &IdMap,
    props: &DragProps,
    drag: &mut Drag,
    width: Option<f32>,
) {
    let at = drag.at.x;
    let is_at_edge = watchers.iter().any(|(_, w)| match w.edge.as_deref() {
        Some("left") => at <= EDGE,
        Some("right") => width.is_some_and(|width| at >= width - EDGE),
        _ => false,
    });
    let watched = &mut drag.watched;
    watched.shaking.moved(at, watched.since.elapsed());
    watched.at_edge = match is_at_edge {
        true => watched.at_edge.or_else(|| Some(Instant::now())),
        false => None,
    };
    let rests = watched.at_edge.is_some_and(|t| t.elapsed() >= RESTS);
    let is_new = !std::mem::replace(&mut watched.is_told, true);
    let is_shaken = watched.shaking.is_shaken() && !watched.is_shake_told;
    let is_there = rests && !watched.is_edge_told;
    watched.is_shake_told |= is_shaken;
    watched.is_edge_told |= is_there;
    for (is_so, what) in [(is_new, "start"), (is_shaken, "shake"), (is_there, "edge")] {
        if is_so {
            watch(engine, watchers, ids, Some(props), drag, what);
        }
    }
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
    let before = drag.taker().map(|(_, action)| action.clone());
    drag.target = target;
    if before.as_ref() != drag.taker().map(|(_, action)| action) {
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
    over.extend(props.name.as_deref().map(|name| Prop::val("name", name)));
    over.extend(props.hold.as_deref().map(|hold| Prop::val("hold", hold)));
    over
}
