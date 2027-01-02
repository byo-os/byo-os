//! What a finger on the screen is for: pressing something, scrolling, or holding it, which is what the
//! right button is with a mouse. See “Fingers and pens” in `INPUT.md`.
//!
//! An app doesn't hear of a finger on something that scrolls before it is clear that it doesn't do that. The
//! first system finds that out, before the pointers become events, and the second one tells the objects.
//! In a window that stands for a phone, the mouse is a finger, too, so that one can try things out on a computer.

use bevy::ecs::system::SystemParam;
use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::input::touch::TouchPhase;
use bevy::picking::backend::HitData;
use bevy::picking::events::{Pointer, PointerScroll, pointer_events};
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::{Location, PointerAction, PointerButton, PointerId, PointerInput};
use bevy::prelude::*;
use bevy::ui::ScrollPosition;
use bevy::window::RequestRedraw;
use byo::protocol::{EventKind, Prop};

use super::engine::{Button, EngineHandle, EngineInput};
use super::gesture::{self, Fingers};
use super::observers::{self, Dispatcher, FrameCaptures, PointerEnterState, Scrolling};
use super::seat::{SeatInput, SeatMember};
use crate::props::view::ViewProps;
use crate::render::splash::Press;
use crate::screens::Screens;
use crate::scroll::{FLICK_DECAY, FingerPhase, ScrollPhysics, VELOCITY_THRESHOLD};
use crate::tree::ByoNode;

/// How far a finger moves by accident, in logical pixels
const STILL: f32 = 8.0;

/// How long nobody hears of a finger on something that can be scrolled, unless it is lifted before, in
/// seconds
const UNSURE: f64 = 0.12;

/// How long a finger is held until that is like the right button, in seconds
const HELD: f64 = 0.5;

/// Only what a finger did in this time says how fast it is, and one that hasn't moved for the other stands still, both in
/// seconds.
const RECENT: f64 = 0.1;
const STOPPED: f64 = 0.08;

/// On a phone, a finger that comes from the left edge goes back, instead of scrolling.
const EDGE: f32 = 24.0;

/// What a view with `touch-action` does with fingers
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wish {
    /// All by itself
    None,
    /// It scrolls, though we don't know how far it can.
    Scroll,
}

/// What a finger is for, as far as one knows
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Use {
    /// Nobody has heard of it yet.
    Unsure,
    /// Something is pressed with it.
    Press,
    /// This is scrolled.
    Scroll(Entity),
    /// It was lifted in this frame after it has scrolled.
    Done,
}

struct Stroke {
    pointer: PointerId,
    /// What it was put on
    entity: Entity,
    start: Location,
    at: Location,
    since: f64,
    used: Use,
    /// It could still become something else. Not once it has moved, or was held.
    is_open: bool,
    /// What is scrolled if it goes to the side, or up and down
    scrolls: [Option<Entity>; 2],
    wish: Option<Wish>,
    /// How far it has scrolled in this frame
    moved: Vec2,
    /// It is on a phone, and may go back from there. What it is on only gets the focus if it doesn't move.
    is_at_edge: bool,
    /// Lines begin at the right there, so it goes back from that edge.
    is_rtl: bool,
    /// Where it has been a moment ago
    track: Vec<(f64, Vec2)>,
}

/// What an app scrolls by itself goes on after a finger was lifted. Nobody but us knows how fast that was.
struct Flick {
    view: Entity,
    pointer: PointerId,
    at: Location,
    /// In pixels per second
    speed: Vec2,
    /// The object has heard of it.
    goes_on: bool,
}

impl Stroke {
    /// What it was put on hears of it.
    fn press(&mut self) -> impl Iterator<Item = Tell> + use<> {
        self.used = Use::Press;
        let focus = (!self.is_at_edge).then_some(Tell::Focus(self.entity));
        let down = Tell::Down(self.on(self.start.position));
        focus.into_iter().chain([down])
    }

    fn note(&mut self, now: f64) {
        self.track.retain(|(then, _)| now - then <= RECENT);
        self.track.push((now, self.at.position));
    }

    /// In pixels per second. It is nothing if the finger has stopped.
    fn speed(&self, now: f64) -> Vec2 {
        let (Some((first, from)), Some((last, to))) = (self.track.first(), self.track.last())
        else {
            return Vec2::ZERO;
        };
        let time = last - first;
        // Less time than this says nothing.
        if time < 0.01 || now - last > STOPPED {
            return Vec2::ZERO;
        }
        (*to - *from) / time as f32
    }
}

/// What objects have to be told
enum Tell {
    Focus(Entity),
    Down(Stroked),
    Cancel(Stroked),
    /// As if the right button was pressed
    Hold(Stroked),
    Leave(Stroked),
    Scroll(Entity, PointerId, Location, Vec2),
    Lift(Entity, PointerId, Location),
    /// It scrolls on by itself, or is done with that.
    Flick(FingerPhase, Entity, PointerId, Location, Vec2),
}

/// A pointer on something
struct Stroked {
    entity: Entity,
    pointer: PointerId,
    at: Vec2,
}

#[derive(Resource, Default)]
pub struct Strokes {
    all: Vec<Stroke>,
    flicks: Vec<Flick>,
    tell: Vec<Tell>,
    /// The finger that pulls the keyboard on the screen away, and the `ime` of that
    pull: Option<(PointerId, String, f32)>,
    /// Fingers that were lifted, which aren't over anything any more
    gone: Vec<Stroked>,
}

/// Pointers that nobody hears of in this frame
#[derive(Resource, Default)]
pub struct HeldBack {
    /// All that they do
    pointers: Vec<PointerId>,
    /// Only that they were pressed, as we say that
    presses: Vec<PointerId>,
}

impl HeldBack {
    pub fn has(&self, pointer: &PointerId) -> bool {
        self.pointers.contains(pointer)
    }

    pub fn has_press(&self, pointer: &PointerId) -> bool {
        self.has(pointer) || self.presses.contains(pointer)
    }
}

pub fn build(app: &mut App) {
    app.init_resource::<Strokes>()
        .init_resource::<HeldBack>()
        .add_systems(
            PreUpdate,
            (follow_fingers, pull_keyboard, tell_objects)
                .chain()
                .after(observers::apply_pointer_captures)
                .after(gesture::track_fingers)
                .before(pointer_events),
        );
}

/// What there is to scroll
#[derive(SystemParam)]
struct Surroundings<'w, 's> {
    scrolling: Scrolling<'w, 's>,
    parents: Query<'w, 's, &'static ChildOf>,
    views: Query<'w, 's, &'static ViewProps>,
    positions: Query<'w, 's, (&'static ScrollPosition, &'static ComputedNode)>,
}

impl Surroundings<'_, '_> {
    fn wish(&self, entity: Entity) -> Option<Wish> {
        let mut around = std::iter::once(entity).chain(self.parents.iter_ancestors(entity));
        around.find_map(|e| match self.views.get(e).ok()?.touch_action.as_deref()? {
            "none" => Some(Wish::None),
            "scroll" => Some(Wish::Scroll),
            _ => None,
        })
    }

    /// Whether a page goes back to the right there. Something in it, such as a map, can have the other direction.
    fn is_rtl(&self, entity: Entity) -> bool {
        let mut around = std::iter::once(entity).chain(self.parents.iter_ancestors(entity));
        around.any(|e| self.views.get(e).is_ok_and(|v| v.around.is_rtl()))
    }

    /// What gets the events if `entity` is scrolled to the side, or up and down
    fn scrolled(&self, entity: Entity, is_sideways: bool, wish: Option<Wish>) -> Option<Entity> {
        let direction = if is_sideways { (1.0, 0.0) } else { (0.0, 1.0) };
        let (listener, view) = self.scrolling.find(entity, direction, &self.parents)?;
        let can = wish == Some(Wish::Scroll) || self.scrolling.has_more(view, direction);
        can.then(|| listener.unwrap_or(view))
    }

    /// Whether there is something to see if a finger moves to the left or right. Up and down, one can also
    /// pull at an end.
    fn has_more_at(&self, entity: Entity, moved: f32) -> bool {
        let view = self.scrolling.view_of(entity).unwrap_or(entity);
        self.positions.get(view).is_ok_and(|(position, node)| {
            let most = (node.content_size().x - node.size().x) * node.inverse_scale_factor;
            let is_rtl = (self.views.get(view)).is_ok_and(|v| v.around.is_from_right());
            match (moved > 0.0) != is_rtl {
                true => position.x > 0.5,
                false => position.x < most - 0.5,
            }
        })
    }
}

impl Stroke {
    fn on(&self, at: Vec2) -> Stroked {
        Stroked {
            entity: self.entity,
            pointer: self.pointer,
            at,
        }
    }

    /// What is scrolled if it has moved so far
    fn scrolled_by(&self, moved: Vec2, around: &Surroundings) -> Option<Entity> {
        let is_sideways = moved.x.abs() > moved.y.abs();
        let [sideways, along] = self.scrolls;
        if self.wish == Some(Wish::Scroll) {
            return along.or(sideways);
        }
        if !is_sideways {
            return along;
        }
        let goes_back = self.is_at_edge && (moved.x < 0.0) == self.is_rtl;
        sideways.filter(|view| !goes_back && around.has_more_at(*view, moved.x))
    }

    /// Without what it is locked to, something would move a bit to the side, too.
    fn along(&self, view: Entity, moved: Vec2) -> Vec2 {
        match self.scrolls {
            _ if self.wish == Some(Wish::Scroll) => moved,
            [Some(both), Some(other)] if both == other => moved,
            [Some(sideways), _] if sideways == view => Vec2::new(moved.x, 0.0),
            _ => Vec2::new(0.0, moved.y),
        }
    }
}

impl Flick {
    fn tell(&self, phase: FingerPhase, by: Vec2) -> Tell {
        Tell::Flick(phase, self.view, self.pointer, self.at.clone(), by)
    }
}

/// End what goes on in a view, or everywhere.
fn stop(flicks: &mut Vec<Flick>, view: Option<Entity>) -> Vec<Tell> {
    let gone = flicks.extract_if(.., |f| view.is_none_or(|view| f.view == view));
    let gone = gone.filter(|flick| flick.goes_on);
    gone.map(|flick| flick.tell(FingerPhase::End, Vec2::ZERO))
        .collect()
}

/// Find out what each finger is for.
#[allow(clippy::too_many_arguments)]
fn follow_fingers(
    mut inputs: MessageReader<PointerInput>,
    mut strokes: ResMut<Strokes>,
    mut held_back: ResMut<HeldBack>,
    hover: Res<HoverMap>,
    fingers: Res<Fingers>,
    captures: Res<FrameCaptures>,
    physics: Res<ScrollPhysics>,
    (screens, windows): (Res<Screens>, Query<&Window>),
    around: Surroundings,
    time: Res<Time>,
    mut wheels: MessageReader<MouseWheel>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let strokes = &mut *strokes;
    let now = time.elapsed_secs_f64();
    held_back.presses.clear();
    let gone = strokes.gone.drain(..).map(Tell::Leave);
    strokes.tell.extend(gone);
    strokes.all.retain(|s| s.used != Use::Done);
    for input in inputs.read() {
        let pointer = input.pointer_id;
        let is_finger = matches!(pointer, PointerId::Touch(_));
        let position = strokes.all.iter().position(|s| s.pointer == pointer);
        match input.action {
            PointerAction::Press(PointerButton::Primary) => {
                let at = input.location.position;
                // The pointers of others are never fingers, nor is a mouse that is connected to a real phone.
                let phone = screens.at(at).filter(|s| s.is_phone());
                let is_finger = is_finger
                    || pointer == PointerId::Mouse && screens.is_simulated_at(at, &windows);
                if !is_finger || fingers.has(&pointer) || captures.has(&pointer) {
                    continue;
                }
                let Some(entity) = gesture::front(&hover, &pointer) else {
                    continue;
                };
                strokes.all.retain(|s| s.pointer != pointer);
                held_back.presses.push(pointer);
                let wish = around.wish(entity);
                let scrolls = match wish {
                    Some(Wish::None) => [None; 2],
                    _ => {
                        [true, false].map(|is_sideways| around.scrolled(entity, is_sideways, wish))
                    }
                };
                // Something that still moves is only held, not pressed.
                let flicks = &strokes.flicks;
                let moving = scrolls.into_iter().flatten().find(|view| {
                    flicks.iter().any(|f| f.view == *view)
                        || physics.is_moving(around.scrolling.view_of(*view).unwrap_or(*view))
                });
                let is_rtl = around.is_rtl(entity);
                let mut stroke = Stroke {
                    pointer,
                    entity,
                    start: input.location.clone(),
                    at: input.location.clone(),
                    since: now,
                    used: Use::Unsure,
                    is_open: wish != Some(Wish::None),
                    scrolls,
                    wish,
                    moved: Vec2::ZERO,
                    is_at_edge: phone.is_some_and(|s| {
                        let inside = at.x - s.place.x as f32;
                        EDGE > if is_rtl { s.width() - inside } else { inside }
                    }),
                    is_rtl,
                    track: vec![(now, at)],
                };
                if let Some(view) = moving {
                    stroke.used = Use::Scroll(view);
                    strokes.tell.extend(stop(&mut strokes.flicks, Some(view)));
                    let still = Tell::Scroll(view, pointer, stroke.at.clone(), Vec2::ZERO);
                    strokes.tell.push(still);
                } else if scrolls == [None; 2] {
                    strokes.tell.extend(stroke.press());
                }
                strokes.all.push(stroke);
            }
            PointerAction::Move { .. } => {
                let Some(index) = position else {
                    continue;
                };
                let stroke = &mut strokes.all[index];
                let last = std::mem::replace(&mut stroke.at, input.location.clone());
                stroke.note(now);
                if let Use::Scroll(_) = stroke.used {
                    stroke.moved += stroke.at.position - last.position;
                    continue;
                }
                let moved = stroke.at.position - stroke.start.position;
                if !stroke.is_open || moved.length() <= STILL {
                    continue;
                }
                stroke.is_open = false;
                let scrolled = stroke.scrolled_by(moved, &around);
                // An app that says that fingers scroll it means that also if it has captured them, as it does for a
                // mouse.
                let is_own = stroke.wish == Some(Wish::Scroll)
                    && scrolled
                        .and_then(|view| around.scrolling.id_of(view))
                        .is_some_and(|id| captures.is_by(&pointer, id));
                let is_free = (is_own || !captures.has(&pointer)) && !fingers.has(&pointer);
                // A menu that has opened since is in front of what would scroll, and the finger goes on in there.
                let is_covered = stroke.used == Use::Press
                    && gesture::front(&hover, &pointer).zip(scrolled).is_some_and(
                        |(front, view)| {
                            let mut above = around.parents.iter_ancestors(front);
                            front != view && !above.any(|e| e == view)
                        },
                    );
                if let Some(view) = scrolled.filter(|_| is_free && !is_covered) {
                    if stroke.used == Use::Press {
                        strokes
                            .tell
                            .push(Tell::Cancel(stroke.on(stroke.at.position)));
                    }
                    strokes
                        .tell
                        .push(Tell::Leave(stroke.on(stroke.at.position)));
                    stroke.used = Use::Scroll(view);
                } else if stroke.used == Use::Unsure {
                    strokes.tell.extend(stroke.press());
                }
            }
            PointerAction::Release(PointerButton::Primary) | PointerAction::Cancel => {
                let Some(index) = position else {
                    continue;
                };
                let stroke = &mut strokes.all[index];
                let is_lost = matches!(input.action, PointerAction::Cancel);
                if is_finger {
                    strokes.gone.push(stroke.on(stroke.at.position));
                }
                let is_still = (stroke.at.position - stroke.start.position).length() <= STILL;
                if stroke.is_at_edge
                    && is_still
                    && !is_lost
                    && !matches!(stroke.used, Use::Scroll(_))
                {
                    strokes.tell.push(Tell::Focus(stroke.entity));
                }
                match stroke.used {
                    Use::Scroll(view) => {
                        let moved = std::mem::take(&mut stroke.moved);
                        let (at, by) = (stroke.at.clone(), stroke.along(view, moved));
                        if by != Vec2::ZERO {
                            strokes
                                .tell
                                .push(Tell::Scroll(view, pointer, at.clone(), by));
                        }
                        stroke.used = Use::Done;
                        let speed = match is_lost || around.scrolling.is_ours(view) {
                            true => Vec2::ZERO,
                            false => stroke.speed(now),
                        };
                        let is_last =
                            !(strokes.all.iter()).any(|s| matches!(s.used, Use::Scroll(_)));
                        if is_last {
                            strokes.tell.push(Tell::Lift(view, pointer, at.clone()));
                            strokes.flicks.push(Flick {
                                view,
                                pointer,
                                at,
                                speed,
                                goes_on: false,
                            });
                        }
                        continue;
                    }
                    Use::Unsure if !is_lost => strokes.tell.extend(stroke.press()),
                    Use::Press if is_lost => strokes
                        .tell
                        .push(Tell::Cancel(stroke.on(stroke.at.position))),
                    _ => {}
                }
                strokes.all.remove(index);
            }
            _ => {}
        }
    }

    let mut others = Vec::new();
    for stroke in &mut strokes.all {
        // Two fingers on something that can be pinched aren't pointers any more.
        if fingers.has(&stroke.pointer) && !matches!(stroke.used, Use::Scroll(_)) {
            stroke.used = Use::Done;
            continue;
        }
        let length = now - stroke.since;
        if let Use::Scroll(view) = stroke.used {
            let moved = std::mem::take(&mut stroke.moved);
            let by = stroke.along(view, moved);
            if by != Vec2::ZERO {
                let at = stroke.at.clone();
                others.push(Tell::Scroll(view, stroke.pointer, at, by));
            }
            continue;
        }
        if stroke.used == Use::Unsure && length >= UNSURE {
            others.extend(stroke.press());
        }
        if stroke.is_open && length >= HELD {
            stroke.is_open = false;
            others.push(Tell::Hold(stroke.on(stroke.at.position)));
        }
        if stroke.is_open {
            redraw.write(RequestRedraw);
        }
    }
    strokes.tell.extend(others);

    // Fingers on a touchpad, or a wheel, take over.
    if wheels.read().count() > 0 {
        strokes.tell.extend(stop(&mut strokes.flicks, None));
    }
    let dt = time.delta_secs();
    let decay = FLICK_DECAY.powf(f64::from(dt) * 60.0) as f32;
    let tell = &mut strokes.tell;
    strokes.flicks.retain_mut(|flick| {
        let is_new = !flick.goes_on;
        flick.speed *= decay;
        let goes_on = f64::from(flick.speed.length()) >= VELOCITY_THRESHOLD;
        if goes_on {
            flick.goes_on = true;
            tell.push(flick.tell(FingerPhase::Momentum, flick.speed * dt));
            redraw.write(RequestRedraw);
        } else if !is_new {
            tell.push(flick.tell(FingerPhase::End, Vec2::ZERO));
        }
        goes_on
    });
    if !strokes.gone.is_empty() {
        redraw.write(RequestRedraw);
    }
    held_back.pointers.clear();
    let quiet = strokes.all.iter().filter(|s| s.used != Use::Press);
    held_back.pointers.extend(quiet.map(|s| s.pointer));
}

/// A finger that scrolls something, and gets to a keyboard on the screen, takes that along. It hears of this with `!pull` for
/// its `ime`.
fn pull_keyboard(
    mut strokes: ResMut<Strokes>,
    hover: Res<HoverMap>,
    nodes: Query<&ByoNode>,
    members: Query<(&ByoNode, &SeatMember)>,
    parents: Query<&ChildOf>,
    engine: Res<EngineHandle>,
    time: Res<Time>,
) {
    let strokes = &mut *strokes;
    let tell = |ime: &str, stroke: &Stroke, phase: &str, speed: Option<f32>| {
        let mut props = vec![
            Prop::val("client-y", stroke.at.position.y.to_string()),
            Prop::val("type", phase),
        ];
        props.extend(speed.map(|s| Prop::val("speed", format!("{s:.0}"))));
        engine.send(EngineInput::Direct {
            kind: EventKind::Other("pull".into()),
            id: ime.to_owned(),
            props,
        });
    };
    if let Some((pointer, ime, last)) = &mut strokes.pull {
        let Some(stroke) = strokes.all.iter().find(|s| s.pointer == *pointer) else {
            strokes.pull = None;
            return;
        };
        if matches!(stroke.used, Use::Scroll(_)) {
            if std::mem::replace(last, stroke.at.position.y) != stroke.at.position.y {
                tell(ime, stroke, "move", None);
            }
            return;
        }
        let speed = stroke.speed(time.elapsed_secs_f64()).y;
        tell(ime, stroke, "end", Some(speed));
        strokes.pull = None;
        return;
    }
    // Whose objects it is on, as there can be others in them
    let is_of = |entity: Entity, client: &str| {
        let mut around = std::iter::once(entity).chain(parents.iter_ancestors(entity));
        around.any(|e| {
            let id = nodes.get(e).ok().and_then(|n| n.id.as_deref());
            id.and_then(|id| id.split_once(':'))
                .is_some_and(|(c, _)| c == client)
        })
    };
    for stroke in strokes
        .all
        .iter()
        .filter(|s| matches!(s.used, Use::Scroll(_)))
    {
        let Some(front) = gesture::front(&hover, &stroke.pointer) else {
            continue;
        };
        let mut keyboards = members
            .iter()
            .filter(|(node, m)| node.kind == "ime" && m.on_screen);
        let ime = keyboards.find_map(|(node, _)| {
            let id = node.id.as_deref()?;
            let (client, _) = id.split_once(':')?;
            (is_of(front, client) && !is_of(stroke.entity, client)).then(|| id.to_owned())
        });
        if let Some(ime) = ime {
            tell(&ime, stroke, "start", None);
            strokes.pull = Some((stroke.pointer, ime.to_owned(), stroke.at.position.y));
            return;
        }
    }
}

/// Tell the objects what we have found out.
fn tell_objects(
    mut commands: Commands,
    mut strokes: ResMut<Strokes>,
    mut enter_state: ResMut<PointerEnterState>,
    dispatcher: Dispatcher,
    mut seats: MessageWriter<SeatInput>,
    mut presses: MessageWriter<Press>,
    screens: Res<Screens>,
) {
    if strokes.tell.is_empty() {
        return;
    }
    for tell in std::mem::take(&mut strokes.tell) {
        match tell {
            Tell::Focus(entity) => {
                seats.write(SeatInput::Touch(entity));
            }
            Tell::Down(Stroked {
                entity,
                pointer,
                at,
            }) => {
                dispatcher.go_to(&mut enter_state, Some(entity), &pointer, at);
                let button = Some(Button::Primary);
                dispatcher.tell(entity, EventKind::PointerDown, &pointer, at, button);
                presses.write(Press::Down {
                    entity,
                    pointer,
                    at,
                });
            }
            Tell::Cancel(on) => {
                dispatcher.cancel(on.entity, &on.pointer, on.at);
                presses.write(Press::Cancel(on.pointer));
            }
            Tell::Hold(Stroked {
                entity,
                pointer,
                at,
            }) => {
                for kind in [EventKind::PointerDown, EventKind::PointerUp] {
                    dispatcher.tell(entity, kind, &pointer, at, Some(Button::Secondary));
                }
            }
            Tell::Leave(on) => dispatcher.go_to(&mut enter_state, None, &on.pointer, on.at),
            Tell::Scroll(view, pointer, at, by) => {
                let by = by * screens.scale_at(at.position);
                scroll(&mut commands, FingerPhase::Move, view, pointer, at, by);
            }
            Tell::Lift(view, pointer, at) => {
                scroll(
                    &mut commands,
                    FingerPhase::End,
                    view,
                    pointer,
                    at,
                    Vec2::ZERO,
                );
                commands.queue(|world: &mut World| {
                    world.resource_mut::<ScrollPhysics>().lift_finger();
                });
            }
            Tell::Flick(phase, view, pointer, at, by) => {
                let by = by * screens.scale_at(at.position);
                // Another finger may do something else meanwhile.
                commands.queue(move |world: &mut World| {
                    let mut physics = world.resource_mut::<ScrollPhysics>();
                    let before = physics.replace_finger(Some(phase));
                    trigger_scroll(world, view, pointer, at, by);
                    world.resource_mut::<ScrollPhysics>().replace_finger(before);
                });
            }
        }
    }
}

/// The same as if a touchpad was used there
fn scroll(
    commands: &mut Commands,
    phase: FingerPhase,
    entity: Entity,
    pointer: PointerId,
    at: Location,
    by: Vec2,
) {
    commands.queue(move |world: &mut World| {
        world.resource_mut::<ScrollPhysics>().put_finger(phase);
        trigger_scroll(world, entity, pointer, at, by);
    });
}

fn trigger_scroll(world: &mut World, entity: Entity, pointer: PointerId, at: Location, by: Vec2) {
    // It may be gone since then.
    if world.get_entity(entity).is_ok() {
        world.trigger(PointerScroll {
            entity,
            pointer: Pointer::new(pointer, at),
            unit: MouseScrollUnit::Pixel,
            x: by.x,
            y: by.y,
            hit: HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
            phase: TouchPhase::Moved,
        });
    }
}
