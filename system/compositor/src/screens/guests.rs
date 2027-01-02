//! Pointers of others: a `pointer` that a client has made, for someone who isn't at this computer. See “Several people”
//! in `INPUT.md`.
//!
//! Each is a pointer of its own for Bevy, so it is over something else than the mouse, presses and drags something else,
//! and gives the focus to its own seat. It only does what its client says, and is gone with its object.

use bevy::camera::NormalizedRenderTarget;
use bevy::input::mouse::{MouseButton, MouseScrollUnit};
use bevy::input::touch::TouchPhase;
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::{
    Location, PointerAction, PointerButton, PointerId, PointerInput, PointerLocation,
    PointerPressState,
};
use bevy::prelude::*;
use bevy::window::{PrimaryWindow, RequestRedraw, WindowRef};
use byo::FromProps;
use byo::protocol::EventKind;

use super::{RemoteHand, RemoteStep, Screens};
use crate::events::engine::{Button, EngineInput, Modifiers};
use crate::events::gesture;
use crate::events::observers::{
    Dispatcher, GUESTS, PointerEnterState, SCROLL_LINE_HEIGHT, guest_pointer,
};
use crate::events::seat::{POINTER, SEAT, SeatMember, Seats, relative_to};
use crate::events::shortcut::client_of;
use crate::id_map::IdMap;
use crate::idle::Idle;
use crate::locked::{BELOW, Locked};
use crate::props::text::TextProps;
use crate::props::types::ByoColor;
use crate::render::splash::Press;
use crate::tree::ByoNode;

/// As much of a name is shown.
const MOST_LETTERS: usize = 32;

/// If there are more steps than that, all of them are done at once.
const MOST_WAITING: usize = 1000;

/// What a `pointer` says besides its seat
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct GuestProps {
    /// Whose it is, which is shown next to it
    pub name: Option<String>,
    pub color: Option<ByoColor>,
}

/// On what is drawn for one, which is also the pointer for Bevy
#[derive(Component, Debug, Clone, PartialEq)]
pub struct Guest {
    /// Its `pointer`
    object: Entity,
    pub number: i64,
    pub seat: String,
    /// Those that are held on the keyboards of its seat
    pub modifiers: Modifiers,
    look: Look,
}

impl Guest {
    pub fn object(&self) -> Entity {
        self.object
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Look {
    name: String,
    color: Srgba,
    /// How many pixels are drawn for a logical one
    density: f32,
}

/// What is done with the next update
#[derive(Resource, Default)]
pub struct GuestInput {
    steps: Vec<(Entity, RemoteStep)>,
    /// The last number that one has got
    last: i64,
    /// Where those were that are `disabled` now, or hidden by a lock. They go on from there.
    rested: Vec<(Entity, Vec2)>,
}

impl GuestInput {
    pub fn push(&mut self, object: Entity, step: RemoteStep) {
        // Only where it is in the end matters.
        if matches!(step, RemoteStep::Point(..))
            && let Some((last, old)) = self.steps.last_mut()
            && *last == object
            && matches!(old, RemoteStep::Point(..))
        {
            *old = step;
            return;
        }
        self.steps.push((object, step));
    }

    /// Whether there is something that it will do
    pub fn is_for(&self, object: Entity) -> bool {
        self.steps.iter().any(|(o, _)| *o == object)
    }

    /// One that nobody has now. The next one is another, as something may still be going on with the last.
    fn next(&mut self, used: &[i64]) -> Option<i64> {
        let count = GUESTS.end() - GUESTS.start() + 1;
        let after = |n: i64| GUESTS.start() + (n - GUESTS.start() + 1).rem_euclid(count);
        let mut number = after(self.last.max(GUESTS.start() - 1));
        for _ in 0..count {
            if !used.contains(&number) {
                self.last = number;
                return Some(number);
            }
            number = after(number);
        }
        None
    }
}

/// What a pointer has done so far
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Hand {
    at: Option<Vec2>,
    held: [bool; 3],
    /// It has pressed or released something in this frame.
    is_busy: bool,
    /// It was moved in this frame. Bevy releases what was below in the one before.
    has_moved: bool,
}

/// What a step means
#[derive(Clone, Copy, Debug, PartialEq)]
enum Does {
    Move(Vec2),
    Press(PointerButton),
    Release(PointerButton),
    /// In lines, as a wheel does
    Scroll(Vec2, TouchPhase),
    /// Bevy's pointers don't have this button.
    Side(Button),
    Nothing,
    /// Bevy looks once in a frame what is below. So what is pressed has to be there until then.
    Wait,
}

impl Hand {
    /// `place` says where a step leads to from where it is.
    fn step(&mut self, step: &RemoteStep, place: impl FnOnce(&RemoteStep) -> Vec2) -> Does {
        let button = match step {
            RemoteStep::Point(..) | RemoteStep::Move(_) => {
                if self.is_busy {
                    return Does::Wait;
                }
                let new = place(step);
                let delta = self.at.map_or(Vec2::ZERO, |at| new - at);
                self.at = Some(new);
                self.has_moved = true;
                return Does::Move(delta);
            }
            // It isn't anywhere yet.
            _ if self.at.is_none() => return Does::Nothing,
            RemoteStep::Scroll(by, _) if *by == Vec2::ZERO => return Does::Nothing,
            RemoteStep::Scroll(by, phase) => {
                // As with a wheel: whether there are fingers on the touchpad here has nothing to do with it.
                return Does::Scroll(-*by / SCROLL_LINE_HEIGHT, *phase);
            }
            RemoteStep::Press(button) | RemoteStep::Release(button) => *button,
        };
        let is_pressed = matches!(step, RemoteStep::Press(_));
        if !is_pressed && self.has_moved {
            return Does::Wait;
        }
        let (index, button) = match button {
            MouseButton::Left => (0, PointerButton::Primary),
            MouseButton::Right => (1, PointerButton::Secondary),
            MouseButton::Middle => (2, PointerButton::Middle),
            MouseButton::Back if is_pressed => return Does::Side(Button::Back),
            MouseButton::Forward if is_pressed => return Does::Side(Button::Forward),
            _ => return Does::Nothing,
        };
        if std::mem::replace(&mut self.held[index], is_pressed) == is_pressed {
            return Does::Nothing;
        }
        self.is_busy = true;
        match is_pressed {
            true => Does::Press(button),
            false => Does::Release(button),
        }
    }
}

/// Without what could change how the rest is read, and not too long
fn shown_name(name: &str) -> String {
    let is_direction = |c: char| {
        matches!(c, '\u{200e}' | '\u{200f}' | '\u{061c}')
            || ('\u{202a}'..='\u{202e}').contains(&c)
            || ('\u{2066}'..='\u{2069}').contains(&c)
    };
    let shown = name
        .chars()
        .filter(|c| !c.is_control() && !is_direction(*c));
    let shown: String = shown.take(MOST_LETTERS).collect();
    shown.trim().to_owned()
}

/// Whether an object is one that `.point` and so on are for
pub fn is_one(world: &World, entity: Entity) -> bool {
    world.get::<GuestProps>(entity).is_some()
}

/// Where one is, and what Bevy calls it. `None` if it isn't anywhere yet
pub fn whereabouts(world: &mut World, object: Entity) -> Option<(PointerId, Vec2)> {
    let mut all = world.query::<(&Guest, &PointerLocation)>();
    let (guest, location) = all.iter(world).find(|(guest, _)| guest.object == object)?;
    let at = location.location.as_ref()?.position;
    Some((guest_pointer(guest.number), at))
}

/// The name of the seat that one says
pub fn seat(world: &World, object: Entity) -> Option<String> {
    let id = world.get::<ByoNode>(object)?.id.as_deref()?;
    let seat = world.get::<SeatMember>(object)?.seat.as_deref()?;
    Some(relative_to(id, seat))
}

/// Which seat a pointer is for. It has to be one of the same client, or the one of whoever is here, who can have another one
/// for a trackpad on the screen. Whoever may make pointers may move the mouse as well.
fn seat_of(
    node: &ByoNode,
    member: &SeatMember,
    seats: &Seats,
    ids: &IdMap,
    nodes: &Query<&ByoNode>,
) -> Option<String> {
    let id = node.id.as_deref()?;
    if member.disabled || seats.full_name(id) == seats.own(POINTER) {
        return None;
    }
    let seat = relative_to(id, member.seat.as_deref()?);
    let is_seat = |e| nodes.get(e).is_ok_and(|n| n.kind == "seat");
    let is_there = ids.get_entity(&seat).is_some_and(is_seat);
    let is_ours = client_of(&seat) == client_of(id) || seat == seats.own(SEAT);
    (is_there && is_ours).then_some(seat)
}

/// One that is there after this frame
struct Present {
    object: Entity,
    /// `None` if it is new
    old: Option<Entity>,
    guest: Guest,
    hand: Hand,
}

type Writers<'w> = (
    MessageWriter<'w, PointerInput>,
    MessageWriter<'w, Press>,
    MessageWriter<'w, RequestRedraw>,
);

/// First system: make pointers for those of others, do what they do, and take away those that are gone.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update(
    mut input: ResMut<GuestInput>,
    objects: Query<(Entity, &ByoNode, &SeatMember, &GuestProps)>,
    (nodes, ids): (Query<&ByoNode>, Res<IdMap>),
    (seats, locked): (Option<Res<Seats>>, Option<Res<Locked>>),
    screens: Res<Screens>,
    windows: Query<Entity, With<PrimaryWindow>>,
    guests: Query<(Entity, &Guest, &PointerLocation, &PointerPressState)>,
    mut pictures: Query<&mut Node, With<Guest>>,
    (dispatcher, hover): (Dispatcher, Res<HoverMap>),
    mut enter_state: ResMut<PointerEnterState>,
    (mut inputs, mut presses, mut redraw): Writers,
    mut images: ResMut<Assets<Image>>,
    mut idle: Option<ResMut<Idle>>,
    mut commands: Commands,
) {
    // Nearly always, there are none.
    if objects.is_empty() && guests.is_empty() {
        if !input.steps.is_empty() {
            input.steps.clear();
        }
        return;
    }
    let Some(seats) = seats else {
        return;
    };
    let density = match screens.plane() {
        Some(plane) => plane.density,
        None => screens.main().map_or(1.0, |main| main.shown),
    };
    let mut wanted: Vec<(Entity, String, Look)> = Vec::new();
    for (object, node, member, props) in objects.iter().filter(|_| locked.is_none()) {
        let Some(seat) = seat_of(node, member, &seats, &ids, &nodes) else {
            continue;
        };
        let color = props.color.as_ref().map(|c| c.0.to_srgba());
        let color = color.filter(|c| [c.red, c.green, c.blue].iter().all(|v| v.is_finite()));
        let color = color.map(|c| {
            let [red, green, blue] = [c.red, c.green, c.blue].map(|c| c.clamp(0.0, 1.0));
            Srgba::rgb(red, green, blue)
        });
        let look = Look {
            name: shown_name(props.name.as_deref().unwrap_or_default()),
            color: color.unwrap_or(Srgba::rgb(0.23, 0.51, 0.96)),
            density,
        };
        wanted.push((object, seat, look));
    }

    let mut all: Vec<Present> = Vec::new();
    let mut used: Vec<i64> = Vec::new();
    for (entity, guest, location, pressed) in &guests {
        used.push(guest.number);
        let is_it = |(object, seat, _): &(Entity, String, Look)| {
            *object == guest.object && *seat == guest.seat
        };
        let held = [
            pressed.is_primary_pressed(),
            pressed.is_secondary_pressed(),
            pressed.is_middle_pressed(),
        ];
        if let Some(index) = wanted.iter().position(is_it) {
            let (object, seat, look) = wanted.swap_remove(index);
            let guest = Guest {
                object,
                number: guest.number,
                modifiers: seats.modifiers_of(&seat),
                seat,
                look,
            };
            let hand = Hand {
                at: location.location.as_ref().map(|l| l.position),
                held,
                is_busy: false,
                has_moved: false,
            };
            all.push(Present {
                object,
                old: Some(entity),
                guest,
                hand,
            });
            continue;
        }
        // It is gone, or may not do anything any more. Nobody else says that to what it was over.
        let pointer = guest_pointer(guest.number);
        if let Some(location) = &location.location {
            let at = location.position;
            input.rested.retain(|(o, _)| nodes.contains(*o));
            if nodes.contains(guest.object) {
                input.rested.push((guest.object, at));
            }
            if held.contains(&true) {
                let below = gesture::front(&hover, &pointer).unwrap_or(entity);
                dispatcher.cancel(below, &pointer, at);
                presses.write(Press::Cancel(pointer));
            }
            dispatcher.go_to(&mut enter_state, None, &pointer, at);
            let cancel = PointerAction::Cancel;
            inputs.write(PointerInput::new(pointer, location.clone(), cancel));
        }
        commands.entity(entity).despawn();
    }
    for (object, seat, look) in wanted {
        let Some(number) = input.next(&used) else {
            debug!("there are too many pointers");
            break;
        };
        used.push(number);
        dispatcher.engine().send(EngineInput::GuestSeat {
            pointer: number,
            seat: seat.clone(),
        });
        let guest = Guest {
            object,
            number,
            modifiers: seats.modifiers_of(&seat),
            seat,
            look,
        };
        all.push(Present {
            object,
            old: None,
            guest,
            hand: Hand::default(),
        });
    }

    let window = windows.single().ok();
    let target = match screens.plane() {
        Some(plane) => Some(NormalizedRenderTarget::Image(plane.target())),
        None => WindowRef::Primary
            .normalize(window)
            .map(NormalizedRenderTarget::Window),
    };
    let mut later: Vec<(Entity, RemoteStep)> = Vec::new();
    let steps = match input.steps.is_empty() {
        true => Vec::new(),
        false => std::mem::take(&mut input.steps),
    };
    let is_behind = steps.len() > MOST_WAITING;
    for (object, step) in steps {
        let Some(target) = &target else {
            break;
        };
        let Some(present) = all.iter_mut().find(|p| p.object == object) else {
            continue;
        };
        if later.iter().any(|(o, _)| *o == object) {
            later.push((object, step));
            continue;
        }
        present.hand.is_busy &= !is_behind;
        present.hand.has_moved &= !is_behind;
        if let Some(idle) = &mut idle {
            idle.note(&present.guest.seat);
        }
        let rested = input.rested.iter().position(|(o, _)| *o == object);
        let rested = rested.map(|index| input.rested.swap_remove(index).1);
        let from = present.hand.at.or(rested);
        let place = |step: &RemoteStep| place(&screens, step, from);
        let does = present.hand.step(&step, place);
        let Some(at) = present.hand.at else {
            continue;
        };
        let pointer = guest_pointer(present.guest.number);
        let action = match does {
            Does::Move(delta) => PointerAction::Move { delta },
            Does::Press(button) => PointerAction::Press(button),
            Does::Release(button) => PointerAction::Release(button),
            Does::Scroll(by, phase) => PointerAction::Scroll {
                unit: MouseScrollUnit::Line,
                x: by.x,
                y: by.y,
                phase,
            },
            Does::Side(button) => {
                if let Some(below) = gesture::front(&hover, &pointer) {
                    let kind = EventKind::AuxClick;
                    dispatcher.tell(below, kind, &pointer, at, Some(button));
                }
                continue;
            }
            Does::Wait => {
                later.push((object, step));
                continue;
            }
            Does::Nothing => continue,
        };
        let location = Location {
            target: target.clone(),
            position: at,
        };
        inputs.write(PointerInput::new(pointer, location, action));
    }
    if !later.is_empty() {
        input.steps = later;
        redraw.write(RequestRedraw);
    }

    for present in all {
        let at = present.hand.at;
        let Some(entity) = present.old else {
            let picture = (
                guest_pointer(present.guest.number),
                root(at),
                BELOW,
                Pickable::IGNORE,
            );
            let entity = commands.spawn(picture).id();
            draw(&mut commands, &mut images, entity, &present.guest.look);
            commands.entity(entity).insert(present.guest);
            continue;
        };
        let new = root(at);
        if let Ok(mut node) = pictures.get_mut(entity)
            && (node.left, node.top, node.display) != (new.left, new.top, new.display)
        {
            *node = new;
        }
        if let Ok((_, old, ..)) = guests.get(entity)
            && *old != present.guest
        {
            if old.look != present.guest.look {
                commands.entity(entity).despawn_children();
                draw(&mut commands, &mut images, entity, &present.guest.look);
            }
            commands.entity(entity).insert(present.guest);
        }
    }
}

/// Where a step leads to on the plane. A pointer that hasn't been anywhere begins in the middle of the main screen.
fn place(screens: &Screens, step: &RemoteStep, from: Option<Vec2>) -> Vec2 {
    let corner = |s: &super::Screen| Vec2::new(s.place.x as f32, s.place.y as f32);
    let middle = || {
        let main = screens.main();
        main.map_or(Vec2::ZERO, |s| {
            corner(s) + Vec2::new(s.width(), s.height()) / 2.0
        })
    };
    match step {
        RemoteStep::Point(to, screen) => {
            let screen = screen.as_deref().and_then(|id| screens.get(id));
            screens.onto(*to + screen.map(corner).unwrap_or_default(), |_| true)
        }
        RemoteStep::Move(by) => {
            let from = from.unwrap_or_else(middle);
            // It doesn't get to a phone or away from it that way, as with a mouse.
            let last = screens.at(from).filter(|_| screens.is_apart());
            screens.onto(from + *by, |s| last.is_none_or(|l| s.is_next_to(l)))
        }
        _ => from.unwrap_or_else(middle),
    }
}

/// The pointer that people have here, while it is moved by something that isn't a mouse, and wants it to be seen
#[derive(Component)]
pub struct Drawn;

pub fn draw_own(
    hand: Res<RemoteHand>,
    screens: Res<Screens>,
    locked: Option<Res<Locked>>,
    mut drawn: Query<(Entity, &mut Node), With<Drawn>>,
    mut images: ResMut<Assets<Image>>,
    mut commands: Commands,
) {
    let at = screens.mouse.filter(|_| hand.is_drawn && locked.is_none());
    match (at, drawn.single_mut()) {
        (Some(_), Ok((_, mut node))) => {
            node.set_if_neq(root(at));
        }
        (Some(_), Err(_)) => {
            let density = match screens.plane() {
                Some(plane) => plane.density,
                None => screens.main().map_or(1.0, |main| main.shown),
            };
            let look = Look {
                name: String::new(),
                color: Srgba::rgb(0.09, 0.09, 0.11),
                density,
            };
            let above = (BELOW, Pickable::IGNORE);
            let parent = commands.spawn((Drawn, root(at), above)).id();
            draw(&mut commands, &mut images, parent, &look);
        }
        (None, Ok((entity, _))) => commands.entity(entity).despawn(),
        (None, Err(_)) => {}
    }
}

/// What the picture and the name are in, whose corner is where it points to
fn root(at: Option<Vec2>) -> Node {
    let (left, top) = at.map_or((0.0, 0.0), |at| (at.x, at.y));
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(left),
        top: Val::Px(top),
        display: match at {
            Some(_) => Display::Flex,
            None => Display::None,
        },
        ..default()
    }
}

/// Put an arrow and the name in there.
fn draw(commands: &mut Commands, images: &mut Assets<Image>, parent: Entity, look: &Look) {
    use wgpu_types::{Extent3d, TextureDimension, TextureFormat};
    let Srgba {
        red, green, blue, ..
    } = look.color;
    let density = look.density.clamp(0.5, 4.0);
    let colors = byo_pointers::Look::colored([red, green, blue]);
    if let Some(picture) = byo_pointers::draw("default", density, &colors, 0.0) {
        let mut pixels = picture.pixels;
        // Bevy multiplies them by alpha again.
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let alpha = u32::from(pixel[3]).max(1);
            for color in &mut pixel[..3] {
                *color = (u32::from(*color) * 255 / alpha).min(255) as u8;
            }
        }
        let size = Extent3d {
            width: picture.width,
            height: picture.height,
            ..default()
        };
        let image = Image::new(
            size,
            TextureDimension::D2,
            pixels,
            TextureFormat::Rgba8UnormSrgb,
            bevy::asset::RenderAssetUsages::default(),
        );
        let px = |pixels: u32| Val::Px(pixels as f32 / density);
        let node = Node {
            position_type: PositionType::Absolute,
            left: Val::Px(-(picture.hotspot.0 as f32) / density),
            top: Val::Px(-(picture.hotspot.1 as f32) / density),
            width: px(picture.width),
            height: px(picture.height),
            ..default()
        };
        let image = ImageNode::new(images.add(image));
        commands.spawn((image, node, Pickable::IGNORE, ChildOf(parent)));
    }
    if look.name.is_empty() {
        return;
    }
    let tag = Node {
        position_type: PositionType::Absolute,
        left: Val::Px(14.0),
        top: Val::Px(18.0),
        padding: UiRect::axes(Val::Px(6.0), Val::Px(1.0)),
        border_radius: BorderRadius::all(Val::Px(8.0)),
        ..default()
    };
    let is_light = red * 0.3 + green * 0.59 + blue * 0.11 > 0.65;
    let ink = if is_light { Color::BLACK } else { Color::WHITE };
    let text = TextProps {
        content: Some(look.name.clone()),
        class: Some("text-xs font-medium whitespace-nowrap".to_owned()),
        color: Some(ByoColor(ink)),
        ..default()
    };
    let color = BackgroundColor(look.color.into());
    let tag = commands.spawn((tag, color, Pickable::IGNORE, ChildOf(parent)));
    let tag = tag.id();
    commands.spawn((
        Text::new(look.name.clone()),
        text,
        TextColor(ink),
        Pickable::IGNORE,
        ChildOf(tag),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f32, y: f32) -> RemoteStep {
        RemoteStep::Point(Vec2::new(x, y), None)
    }

    fn to(step: &RemoteStep) -> Vec2 {
        match step {
            RemoteStep::Point(to, _) | RemoteStep::Move(to) => *to,
            _ => Vec2::ZERO,
        }
    }

    #[test]
    fn what_a_hand_does() {
        let (left, back) = (MouseButton::Left, MouseButton::Back);
        let mut hand = Hand::default();
        // It has to be somewhere first.
        assert_eq!(hand.step(&RemoteStep::Press(left), to), Does::Nothing);
        assert_eq!(hand.step(&point(5.0, 5.0), to), Does::Move(Vec2::ZERO));
        let press = Does::Press(PointerButton::Primary);
        assert_eq!(hand.step(&RemoteStep::Press(left), to), press);
        // It is pressed already.
        assert_eq!(hand.step(&RemoteStep::Press(left), to), Does::Nothing);
        assert_eq!(hand.step(&point(9.0, 5.0), to), Does::Wait);
        assert_eq!(hand.at, Some(Vec2::splat(5.0)));
        hand.is_busy = false;
        let moved = Does::Move(Vec2::new(4.0, 0.0));
        assert_eq!(hand.step(&point(9.0, 5.0), to), moved);
        assert_eq!(hand.step(&RemoteStep::Release(left), to), Does::Wait);
        hand.has_moved = false;
        let release = Does::Release(PointerButton::Primary);
        assert_eq!(hand.step(&RemoteStep::Release(left), to), release);
        assert_eq!(hand.step(&RemoteStep::Release(left), to), Does::Nothing);
        let side = hand.step(&RemoteStep::Press(back), to);
        assert_eq!(side, Does::Side(Button::Back));
        assert_eq!(hand.step(&RemoteStep::Release(back), to), Does::Nothing);
        let down = RemoteStep::Scroll(Vec2::new(0.0, 40.0), TouchPhase::Moved);
        let up = Does::Scroll(Vec2::new(0.0, -2.0), TouchPhase::Moved);
        assert_eq!(hand.step(&down, to), up);
        let end = RemoteStep::Scroll(Vec2::ZERO, TouchPhase::Ended);
        assert_eq!(hand.step(&end, to), Does::Nothing);
    }

    /// Whatever comes, each press has one release, and it never moves in between two of them in one frame.
    #[test]
    fn presses_and_releases_take_turns() {
        let buttons = [MouseButton::Left, MouseButton::Right, MouseButton::Middle];
        let mut hand = Hand::default();
        let mut held = [false; 3];
        let mut seed = 3_u32;
        for _ in 0..5000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let bits = seed >> 16;
            let button = buttons[(bits % 3) as usize];
            let step = match bits / 3 % 4 {
                0 => RemoteStep::Press(button),
                1 => RemoteStep::Release(button),
                2 => point((bits % 50) as f32, 1.0),
                _ => RemoteStep::Move(Vec2::new((bits % 9) as f32, 0.0)),
            };
            let index = (bits % 3) as usize;
            match hand.step(&step, to) {
                Does::Press(_) => {
                    assert!(!std::mem::replace(&mut held[index], true));
                }
                Does::Release(_) => {
                    assert!(!hand.has_moved);
                    assert!(std::mem::replace(&mut held[index], false));
                }
                Does::Move(_) => assert!(!hand.is_busy),
                Does::Wait => {
                    assert!(hand.is_busy || hand.has_moved);
                    (hand.is_busy, hand.has_moved) = (false, false);
                }
                _ => {}
            }
            assert_eq!(hand.held, held);
        }
    }

    #[test]
    fn each_gets_another_number() {
        let mut input = GuestInput::default();
        let first = input.next(&[]).unwrap();
        assert_eq!(first, *GUESTS.start());
        assert_eq!(input.next(&[]), Some(first + 1));
        assert_eq!(input.next(&[first + 2]), Some(first + 3));
        input.last = *GUESTS.end();
        assert_eq!(input.next(&[first]), Some(first + 1));
        let all: Vec<i64> = GUESTS.collect();
        assert_eq!(input.next(&all), None);
    }

    #[test]
    fn names_that_are_shown() {
        assert_eq!(shown_name(" Ana\n\u{202e}x "), "Anax");
        assert_eq!(shown_name(&"a".repeat(100)).len(), MOST_LETTERS);
        assert_eq!(shown_name("\u{7}"), "");
    }

    #[test]
    fn only_the_last_place_counts() {
        let mut input = GuestInput::default();
        let mut world = World::new();
        let (a, b) = (world.spawn_empty().id(), world.spawn_empty().id());
        input.push(a, point(1.0, 1.0));
        input.push(a, point(2.0, 1.0));
        input.push(b, point(3.0, 1.0));
        input.push(a, RemoteStep::Press(MouseButton::Left));
        input.push(a, point(4.0, 1.0));
        assert_eq!(input.steps.len(), 4);
        assert_eq!(input.steps[0], (a, point(2.0, 1.0)));
    }
}
