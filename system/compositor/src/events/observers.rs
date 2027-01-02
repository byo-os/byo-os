//! Bevy observer integration — intercepts picking events and submits them
//! to the propagation engine with pre-built spines.

use std::collections::HashMap;
use std::ops::RangeInclusive;

use bevy::asset::uuid::Uuid;
use bevy::ecs::system::SystemParam;
use bevy::input::keyboard::KeyCode;
use bevy::input::mouse::{MouseButton, MouseScrollUnit};
use bevy::picking::backend::HitData;
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::{PointerId, PointerLocation, PointerPressState};
use bevy::prelude::*;
use bevy::text::Writing;
use bevy::ui::{InlineDirection, OverflowAxis, ScrollPosition, UiGlobalTransform};
use bevy::window::CursorLeft;

use crate::components::{ByoLayer, ByoText, ByoView, ByoWindow};
use crate::events::config::EventSubscriptions;
use crate::id_map::IdMap;
use crate::props::view::ViewProps;
use crate::render::splash::Press;
use crate::screens::Screens;
use crate::screens::guests::Guest;
use crate::scroll::FingerPhase;
use crate::style::FromRight;
use crate::style::breakpoint::Lines;
use crate::tree::ByoNode;

/// Query filter matching any BYO entity type.
type ByoEntityFilter = Or<(
    With<ByoView>,
    With<ByoText>,
    With<ByoLayer>,
    With<ByoWindow>,
)>;

use super::gesture::{self, Fingers, Gestures, Pinch};
use super::lock::PointerLock;
use super::seat::{Limits, SeatInput, SeatMember};
use super::touch::HeldBack;

use super::engine::{
    Button, CaptureState, ClickSpines, DragOver, EngineHandle, EngineInput, Modifiers, PointerData,
    PointerEvent, PointerType, SpineNode,
};

use byo::Prop;
use byo::protocol::EventKind;

/// Tracks which entities each pointer is currently "inside" for proper
/// W3C pointerenter/pointerleave semantics (subtree-aware, non-bubbling).
///
/// Unlike pointerover/pointerout (which fire when crossing any element boundary,
/// even parent↔child), pointerenter/pointerleave only fire when the pointer
/// truly enters or exits the element's subtree.
#[derive(Resource, Default)]
pub struct PointerEnterState {
    /// Per pointer ID, the ordered chain of BYO entities the pointer is inside (root → leaf).
    chains: HashMap<i64, Vec<Entity>>,
}

/// Register all global pointer event observers.
pub fn register_observers(app: &mut App) {
    app.add_observer(on_pointer_down)
        .add_observer(on_pointer_up)
        .add_observer(on_pointer_move)
        .add_observer(on_pointer_over)
        .add_observer(on_pointer_out)
        .add_observer(on_pointer_scroll);
}

/// Where objects are, and at which side their lines begin
type Places<'w, 's> = Query<
    'w,
    's,
    (
        &'static UiGlobalTransform,
        Has<FromRight>,
        Option<&'static ViewProps>,
    ),
>;

/// Where lines in it begin and go
fn lines(entity: Entity, places: &Places) -> Lines {
    let Ok((_, is_from_right, props)) = places.get(entity) else {
        return default();
    };
    let lines = props.map_or_default(|p| p.around.lines());
    Lines {
        is_rtl: is_from_right && !lines.writing.is_vertical(),
        ..lines
    }
}

/// Build the propagation spine from a hit entity up to the root.
/// Returns spine ordered root → leaf, filtering only BYO entities
/// that have event subscriptions for the given event kind.
#[allow(clippy::too_many_arguments)]
fn build_spine(
    entity: Entity,
    kind: &EventKind,
    pointer: &PointerData,
    id_map: &IdMap,
    parent_query: &Query<&ChildOf>,
    subs_query: &Query<&EventSubscriptions>,
    byo_entities: &Query<(), ByoEntityFilter>,
    node_query: &Query<&ComputedNode>,
    ui_transforms: &Places,
) -> Vec<SpineNode> {
    let mut spine = Vec::new();
    let mut current = Some(entity);

    while let Some(e) = current {
        // Only include BYO entities that are in the IdMap
        if byo_entities.get(e).is_ok()
            && let Some(byo_id) = id_map.get_id(e)
        {
            // Compute local coordinates and dimensions relative to this element
            let (local_x, local_y, w, h) = compute_local_coords(
                e,
                pointer.client_x,
                pointer.client_y,
                node_query,
                ui_transforms,
            );

            if let Ok(subs) = subs_query.get(e)
                && let Some(sub) = subs.get(kind)
            {
                // Build forward spine if this node has a forward target
                let forward_spine = sub.forward_target.as_ref().and_then(|target_id| {
                    let target_entity = resolve_forward_target(target_id, byo_id, id_map)?;
                    let fwd = build_forward_spine(
                        target_entity,
                        e, // stop before reaching the forwarding node
                        kind,
                        pointer,
                        id_map,
                        parent_query,
                        subs_query,
                        byo_entities,
                        node_query,
                        ui_transforms,
                    );
                    if fwd.is_empty() { None } else { Some(fwd) }
                });

                spine.push(SpineNode {
                    byo_id: byo_id.to_string(),
                    phase: sub.phase,
                    passive: sub.passive,
                    verbose: sub.verbose,
                    local_x,
                    local_y,
                    width: w,
                    height: h,
                    lines: lines(e, ui_transforms),
                    forward_spine,
                });
            }
            // Even if no subscription, we still walk up the tree
        }

        // Walk up to parent
        current = parent_query.get(e).ok().map(|c| c.parent());
    }

    // Reverse so it's root → leaf
    spine.reverse();
    spine
}

/// Resolve a forward target local ID to an Entity.
///
/// The target ID from `forward(id)` is local (e.g. `viewport`). We qualify
/// it using the forwarding node's client prefix (e.g. `controls:viewport`).
pub(crate) fn resolve_forward_target(
    target_local_id: &str,
    forwarding_node_qid: &str,
    id_map: &IdMap,
) -> Option<Entity> {
    if let Some((prefix, _)) = forwarding_node_qid.split_once(':') {
        let qualified = format!("{prefix}:{target_local_id}");
        id_map.get_entity(&qualified)
    } else {
        id_map.get_entity(target_local_id)
    }
}

/// Build a spine from `target_entity` upward, stopping before `stop_at`.
///
/// Used to create the nested capture/bubble cycle for `forward()` targets.
/// The `stop_at` entity (the forwarding node) is excluded to prevent cycles.
#[allow(clippy::too_many_arguments)]
fn build_forward_spine(
    target_entity: Entity,
    stop_at: Entity,
    kind: &EventKind,
    pointer: &PointerData,
    id_map: &IdMap,
    parent_query: &Query<&ChildOf>,
    subs_query: &Query<&EventSubscriptions>,
    byo_entities: &Query<(), ByoEntityFilter>,
    node_query: &Query<&ComputedNode>,
    ui_transforms: &Places,
) -> Vec<SpineNode> {
    let mut spine = Vec::new();
    let mut current = Some(target_entity);

    while let Some(e) = current {
        if e == stop_at {
            break;
        }
        if byo_entities.get(e).is_ok()
            && let Some(byo_id) = id_map.get_id(e)
        {
            let (local_x, local_y, w, h) = compute_local_coords(
                e,
                pointer.client_x,
                pointer.client_y,
                node_query,
                ui_transforms,
            );
            if let Ok(subs) = subs_query.get(e)
                && let Some(sub) = subs.get(kind)
            {
                spine.push(SpineNode {
                    byo_id: byo_id.to_string(),
                    phase: sub.phase,
                    passive: sub.passive,
                    verbose: sub.verbose,
                    local_x,
                    local_y,
                    width: w,
                    height: h,
                    lines: lines(e, ui_transforms),
                    forward_spine: None, // No nested forwards in forward spines
                });
            }
        }
        current = parent_query.get(e).ok().map(|c| c.parent());
    }

    spine.reverse();
    spine
}

/// Build the full chain of BYO entities from `entity` up to root.
/// Returns entities in root → leaf order. Includes ALL BYO entities
/// in the ancestry, not filtered by event subscription.
fn build_ancestor_chain(
    entity: Entity,
    id_map: &IdMap,
    parent_query: &Query<&ChildOf>,
    byo_entities: &Query<(), ByoEntityFilter>,
) -> Vec<Entity> {
    let mut chain = Vec::new();
    let mut current = Some(entity);
    while let Some(e) = current {
        if byo_entities.get(e).is_ok() && id_map.get_id(e).is_some() {
            chain.push(e);
        }
        current = parent_query.get(e).ok().map(|c| c.parent());
    }
    chain.reverse(); // root → leaf
    chain
}

/// Build a SpineNode for a single entity, if it has a subscription for the given event kind.
fn build_spine_node(
    entity: Entity,
    kind: &EventKind,
    pointer: &PointerData,
    id_map: &IdMap,
    subs_query: &Query<&EventSubscriptions>,
    node_query: &Query<&ComputedNode>,
    ui_transforms: &Places,
) -> Option<SpineNode> {
    let byo_id = id_map.get_id(entity)?;
    let subs = subs_query.get(entity).ok()?;
    let sub = subs.get(kind)?;
    let (local_x, local_y, w, h) = compute_local_coords(
        entity,
        pointer.client_x,
        pointer.client_y,
        node_query,
        ui_transforms,
    );
    Some(SpineNode {
        byo_id: byo_id.to_string(),
        phase: sub.phase,
        passive: sub.passive,
        verbose: sub.verbose,
        local_x,
        local_y,
        width: w,
        height: h,
        lines: lines(entity, ui_transforms),
        forward_spine: None,
    })
}

/// Compute coordinates relative to a UI node's top-left corner and its dimensions.
/// Returns (local_x, local_y, width, height) in logical pixels.
///
/// Uses Bevy's `ComputedNode::normalize_point()` with `UiGlobalTransform` for correct
/// coordinate mapping. `normalize_point` returns center-based [-0.5, 0.5] coordinates;
/// we convert to top-left-based [0, size] coordinates in logical pixels.
fn compute_local_coords(
    entity: Entity,
    client_x: f64,
    client_y: f64,
    node_query: &Query<&ComputedNode>,
    ui_transforms: &Places,
) -> (f64, f64, f64, f64) {
    if let Ok(computed) = node_query.get(entity)
        && let Ok((&transform, _, _)) = ui_transforms.get(entity)
    {
        let isf = computed.inverse_scale_factor as f64;
        let phys_size = computed.size();
        let w = phys_size.x as f64 * isf;
        let h = phys_size.y as f64 * isf;

        // client_x/client_y are logical pixels (from Bevy picking Location.position),
        // but normalize_point expects physical pixels (ComputedNode is in physical space).
        let scale_factor = 1.0 / computed.inverse_scale_factor;
        if let Some(normalized) = computed.normalize_point(
            transform,
            Vec2::new(
                client_x as f32 * scale_factor,
                client_y as f32 * scale_factor,
            ),
        ) {
            // normalize_point returns center-based: (0,0)=center, ±0.5=edges
            // Convert to top-left-based local coordinates
            let local_x = (normalized.x as f64 + 0.5) * w;
            let local_y = (normalized.y as f64 + 0.5) * h;
            (local_x, local_y, w, h)
        } else {
            (client_x, client_y, w, h)
        }
    } else {
        (client_x, client_y, 0.0, 0.0)
    }
}

/// Resolve the BYO ID for an entity, walking up the tree if needed.
fn resolve_target_id(entity: Entity, id_map: &IdMap, parent_query: &Query<&ChildOf>) -> String {
    let mut current = Some(entity);
    while let Some(e) = current {
        if let Some(id) = id_map.get_id(e) {
            return id.to_string();
        }
        current = parent_query.get(e).ok().map(|c| c.parent());
    }
    String::new()
}

/// Compute element dimensions for a given entity in logical pixels.
pub(crate) fn compute_element_size(
    entity: Entity,
    node_query: &Query<&ComputedNode>,
) -> (f64, f64) {
    if let Ok(computed) = node_query.get(entity) {
        let isf = computed.inverse_scale_factor as f64;
        let size = computed.size();
        (size.x as f64 * isf, size.y as f64 * isf)
    } else {
        (0.0, 0.0)
    }
}

/// Keeps the IDs of fingers apart from that of the mouse.
const TOUCH_ID_OFFSET: i64 = 100;

/// The IDs of pointers that others have made, between that of the mouse and those of fingers
pub const GUESTS: RangeInclusive<i64> = 2..=TOUCH_ID_OFFSET - 1;

/// What Bevy calls the one with this ID
pub fn guest_pointer(number: i64) -> PointerId {
    PointerId::Custom(Uuid::from_u128(number.unsigned_abs().into()))
}

fn touch_id_to_i64(id: u64) -> i64 {
    (id as i64).wrapping_add(TOUCH_ID_OFFSET)
}

/// Convert Bevy PointerId to our i64 pointer ID.
pub fn pointer_id_to_i64(id: &PointerId) -> i64 {
    match id {
        PointerId::Mouse => 1,
        PointerId::Touch(tid) => touch_id_to_i64(*tid),
        PointerId::Custom(uuid) => uuid.as_u128() as i64,
    }
}

/// Convert Bevy PointerId to our PointerType.
fn pointer_id_to_type(id: &PointerId) -> PointerType {
    match id {
        PointerId::Mouse => PointerType::Mouse,
        PointerId::Touch(_) => PointerType::Touch,
        PointerId::Custom(_) => PointerType::Mouse,
    }
}

/// Convert Bevy PointerButton to our Button.
fn bevy_button(b: PointerButton) -> Button {
    match b {
        PointerButton::Primary => Button::Primary,
        PointerButton::Secondary => Button::Secondary,
        PointerButton::Middle => Button::Middle,
    }
}

/// Read current modifier key state.
fn read_modifiers(keys: &ButtonInput<KeyCode>) -> Modifiers {
    crate::access::keys::with_stuck(Modifiers {
        shift: keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]),
        ctrl: keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]),
        alt: keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]),
        meta: keys.any_pressed([KeyCode::SuperLeft, KeyCode::SuperRight]),
    })
}

/// All pointers that others have made
type Guests<'w, 's> = Query<
    'w,
    's,
    (
        &'static PointerId,
        &'static Guest,
        &'static PointerPressState,
    ),
>;

fn guest<'a>(
    guests: &'a Guests,
    pointer: &PointerId,
) -> Option<(&'a Guest, &'a PointerPressState)> {
    // Nearly always, it is the mouse.
    if !pointer.is_custom() {
        return None;
    }
    let mut all = guests.iter();
    all.find_map(|(id, guest, pressed)| (id == pointer).then_some((guest, pressed)))
}

/// Modifiers of whoever has a pointer. The keyboard here has nothing to do with those of others.
fn modifiers_of(pointer: &PointerId, keys: &ButtonInput<KeyCode>, guests: &Guests) -> Modifiers {
    match pointer {
        PointerId::Custom(_) => {
            guest(guests, pointer).map_or(Modifiers::default(), |(g, _)| g.modifiers)
        }
        _ => read_modifiers(keys),
    }
}

/// Create PointerData from Bevy pointer event fields.
#[allow(clippy::too_many_arguments)]
fn make_pointer_data(
    pointer_id: &PointerId,
    position: Vec2,
    button: i8,
    buttons: u16,
    pressure: f32,
    modifiers: Modifiers,
    target: String,
    target_width: f64,
    target_height: f64,
) -> PointerData {
    PointerData {
        pointer_id: pointer_id_to_i64(pointer_id),
        pointer_type: pointer_id_to_type(pointer_id),
        client_x: position.x as f64,
        client_y: position.y as f64,
        button,
        buttons,
        pressure,
        modifiers,
        target,
        on_draggable: false,
        is_remote: false,
        target_width,
        target_height,
        primary: true,
        contact_width: 1.0,
        contact_height: 1.0,
        tangential_pressure: 0.0,
        tilt_x: 0,
        tilt_y: 0,
        twist: 0,
        altitude: std::f64::consts::FRAC_PI_2,
        azimuth: 0.0,
        scroll_delta_x: 0.0,
        scroll_delta_y: 0.0,
        content_width: 0.0,
        content_height: 0.0,
        viewport_width: 0.0,
        viewport_height: 0.0,
        scroll_x: 0.0,
        scroll_y: 0.0,
        scroll_overflow_x: 0.0,
        scroll_overflow_y: 0.0,
        scroll_phase: None,
        movement: None,
    }
}

/// Build PointerData, spine, and dispatch to the engine in one step.
/// Used by the simple pointer observers (down, up, move, out).
#[allow(clippy::too_many_arguments)]
fn dispatch_pointer_event(
    entity: Entity,
    kind: EventKind,
    pointer: PointerData,
    engine: &EngineHandle,
    id_map: &IdMap,
    parent_query: &Query<&ChildOf>,
    subs_query: &Query<&EventSubscriptions>,
    byo_entities: &Query<(), ByoEntityFilter>,
    node_query: &Query<&ComputedNode>,
    ui_transforms: &Places,
) {
    let spine = build_spine(
        entity,
        &kind,
        &pointer,
        id_map,
        parent_query,
        subs_query,
        byo_entities,
        node_query,
        ui_transforms,
    );
    if !spine.is_empty() {
        engine.send(EngineInput::Pointer(PointerEvent::new(
            kind, pointer, spine,
        )));
    }
}

/// What the observers need to turn a hit into an event.
#[derive(SystemParam)]
pub struct Dispatcher<'w, 's> {
    engine: Res<'w, EngineHandle>,
    id_map: Res<'w, IdMap>,
    keys: Res<'w, ButtonInput<KeyCode>>,
    mouse_buttons: Res<'w, ButtonInput<MouseButton>>,
    captures: Res<'w, FrameCaptures>,
    lock: Res<'w, PointerLock>,
    hand: Option<Res<'w, crate::screens::RemoteHand>>,
    touches: Res<'w, Touches>,
    fingers: Res<'w, Fingers>,
    held_back: Res<'w, HeldBack>,
    parent_query: Query<'w, 's, &'static ChildOf>,
    subs_query: Query<'w, 's, &'static EventSubscriptions>,
    byo_entities: Query<'w, 's, (), ByoEntityFilter>,
    views: Query<'w, 's, &'static ViewProps>,
    node_query: Query<'w, 's, &'static ComputedNode>,
    ui_transforms: Places<'w, 's>,
    guests: Guests<'w, 's>,
    screens: Option<Res<'w, crate::screens::Screens>>,
    windows: Query<'w, 's, &'static Window>,
}

impl Dispatcher<'_, '_> {
    /// The seat of a pointer that someone else has made, as long as it is there
    pub fn guest_seat(&self, pointer: &PointerId) -> Option<&str> {
        guest(&self.guests, pointer).map(|(guest, _)| guest.seat.as_str())
    }

    pub fn modifiers(&self, pointer: &PointerId) -> Modifiers {
        modifiers_of(pointer, &self.keys, &self.guests)
    }

    fn spine(&self, entity: Entity, kind: &EventKind, pointer: &PointerData) -> Vec<SpineNode> {
        build_spine(
            entity,
            kind,
            pointer,
            &self.id_map,
            &self.parent_query,
            &self.subs_query,
            &self.byo_entities,
            &self.node_query,
            &self.ui_transforms,
        )
    }

    /// Whether something is in a view with `draggable`
    fn is_draggable(&self, entity: Entity) -> bool {
        let mut around = std::iter::once(entity).chain(self.parent_query.iter_ancestors(entity));
        around.any(|e| self.views.get(e).is_ok_and(|v| v.draggable))
    }

    pub fn engine(&self) -> &EngineHandle {
        &self.engine
    }

    pub fn number(&self, pointer: &PointerId) -> i64 {
        pointer_id_to_i64(pointer)
    }

    pub fn is_pointer(&self, pointer: &PointerId, id: i64) -> bool {
        self.number(pointer) == id
    }

    pub fn is_pressed(&self, pointer: &PointerId) -> bool {
        match pointer {
            PointerId::Touch(finger) => self.touches.get_pressed(*finger).is_some(),
            _ => self.buttons(pointer) != 0,
        }
    }

    /// Something is dragged over `entity`.
    pub fn drag_over(&self, entity: Option<Entity>, pointer: &PointerId, at: Vec2, drag: DragOver) {
        let kind = EventKind::DragOver;
        let target = entity.map(|e| resolve_target_id(e, &self.id_map, &self.parent_query));
        let size = entity.map(|e| compute_element_size(e, &self.node_query));
        let (width, height) = size.unwrap_or_default();
        let pointer = make_pointer_data(
            pointer,
            at,
            -1,
            self.buttons(pointer),
            0.0,
            self.modifiers(pointer),
            target.unwrap_or_default(),
            width,
            height,
        );
        let spine = entity.map(|entity| self.spine(entity, &kind, &pointer));
        self.engine.send(EngineInput::Pointer(PointerEvent {
            drag: Some(Box::new(drag)),
            ..PointerEvent::new(kind, pointer, spine.unwrap_or_default())
        }));
    }

    /// Two fingers move apart or together, which has started on `entity`.
    pub fn pinch(&self, entity: Entity, pointer: &PointerId, at: Vec2, pinch: Pinch) {
        let kind = gesture::kind();
        let (width, height) = compute_element_size(entity, &self.node_query);
        let pointer = make_pointer_data(
            pointer,
            at,
            -1,
            0,
            0.0,
            read_modifiers(&self.keys),
            resolve_target_id(entity, &self.id_map, &self.parent_query),
            width,
            height,
        );
        let spine = self.spine(entity, &kind, &pointer);
        if !spine.is_empty() {
            self.engine.send(EngineInput::Pointer(PointerEvent {
                pinch: Some(pinch),
                ..PointerEvent::new(kind, pointer, spine)
            }));
        }
    }

    /// Whatever a pointer does is for something else from now on.
    pub fn cancel(&self, entity: Entity, pointer: &PointerId, at: Vec2) {
        let kind = EventKind::PointerCancel;
        self.send_event(entity, kind, pointer, at, None, false, None);
    }

    /// The position relative to an object.
    pub fn place_on(&self, id: &str, at: Vec2) -> Vec<Prop> {
        let Some(entity) = self.id_map.get_entity(id) else {
            return Vec::new();
        };
        let (x, y) = (at.x as f64, at.y as f64);
        let nodes = &self.node_query;
        let (x, y, width, height) = compute_local_coords(entity, x, y, nodes, &self.ui_transforms);
        let props = [("x", x), ("y", y), ("width", width), ("height", height)];
        let props = props.map(|(name, value)| Prop::val(name, value.to_string()));
        let lines = lines(entity, &self.ui_transforms);
        props.into_iter().chain(lines.props()).collect()
    }

    /// The object that has captured a pointer, as of the start of the frame.
    fn captured_by(&self, pointer_id: i64) -> Option<Entity> {
        let (_, id) = self.captures.all.iter().find(|(p, _)| *p == pointer_id)?;
        self.id_map.get_entity(id)
    }

    /// Buttons that are down. A finger is one while it touches.
    fn buttons(&self, pointer_id: &PointerId) -> u16 {
        match pointer_id {
            PointerId::Mouse => [
                (MouseButton::Left, Button::Primary),
                (MouseButton::Right, Button::Secondary),
                (MouseButton::Middle, Button::Middle),
            ]
            .into_iter()
            .filter(|(b, _)| self.mouse_buttons.pressed(*b))
            .fold(0, |mask, (_, b)| mask | b.bitmask()),
            PointerId::Custom(_) => guest(&self.guests, pointer_id).map_or(0, |(_, pressed)| {
                [
                    (pressed.is_primary_pressed(), Button::Primary),
                    (pressed.is_secondary_pressed(), Button::Secondary),
                    (pressed.is_middle_pressed(), Button::Middle),
                ]
                .into_iter()
                .filter(|(is_pressed, _)| *is_pressed)
                .fold(0, |mask, (_, b)| mask | b.bitmask())
            }),
            PointerId::Touch(_) => 0,
        }
    }

    /// Send a press, release or move at `location` on `entity`.
    fn send(
        &self,
        entity: Entity,
        kind: EventKind,
        pointer_id: &PointerId,
        position: Vec2,
        button: Option<Button>,
        only_if_captured: bool,
    ) {
        let is_quiet = match kind {
            EventKind::PointerDown => {
                button == Some(Button::Primary) && self.held_back.has_press(pointer_id)
            }
            _ => self.held_back.has(pointer_id),
        };
        if is_quiet || self.fingers.has(pointer_id) {
            return;
        }
        let locked = self.lock.of(pointer_id);
        // How far it has moved is sent instead.
        if locked.is_some() && kind == EventKind::PointerMove {
            return;
        }
        let position = locked.map_or(position, |(_, at)| at);
        self.send_event(
            entity,
            kind,
            pointer_id,
            position,
            button,
            only_if_captured,
            None,
        );
    }

    /// Say what a finger does, also to those that haven't heard of it before.
    pub fn tell(
        &self,
        entity: Entity,
        kind: EventKind,
        pointer: &PointerId,
        at: Vec2,
        button: Option<Button>,
    ) {
        self.send_event(entity, kind, pointer, at, button, false, None);
    }

    /// Say what a pointer is over from now on, and what it isn't over any more.
    pub fn go_to(
        &self,
        state: &mut PointerEnterState,
        entity: Option<Entity>,
        pointer_id: &PointerId,
        at: Vec2,
    ) {
        let (target, size, chain) = match entity {
            Some(entity) => (
                resolve_target_id(entity, &self.id_map, &self.parent_query),
                compute_element_size(entity, &self.node_query),
                build_ancestor_chain(entity, &self.id_map, &self.parent_query, &self.byo_entities),
            ),
            None => Default::default(),
        };
        let modifiers = self.modifiers(pointer_id);
        let pointer = make_pointer_data(
            pointer_id, at, -1, 0, 0.0, modifiers, target, size.0, size.1,
        );
        let last = state.chains.entry(pointer.pointer_id).or_default();
        let left = last.iter().rev().filter(|e| !chain.contains(e)).copied();
        let entered = chain.iter().filter(|e| !last.contains(e)).copied();
        // As in browsers: leave → over → enter. None but `pointerover` bubbles.
        let spines = [
            self.each(left, &EventKind::PointerLeave, &pointer),
            entity.map_or_else(Vec::new, |e| {
                self.spine(e, &EventKind::PointerOver, &pointer)
            }),
            self.each(entered, &EventKind::PointerEnter, &pointer),
        ];
        let kinds = [
            EventKind::PointerLeave,
            EventKind::PointerOver,
            EventKind::PointerEnter,
        ];
        for (kind, spine) in kinds.into_iter().zip(spines) {
            if !spine.is_empty() {
                let event = PointerEvent::new(kind, pointer.clone(), spine);
                self.engine.send(EngineInput::Pointer(event));
            }
        }
        match chain.is_empty() {
            true => drop(state.chains.remove(&pointer.pointer_id)),
            false => *last = chain,
        }
    }

    /// Those that want to know about something that doesn't bubble
    fn each(
        &self,
        entities: impl Iterator<Item = Entity>,
        kind: &EventKind,
        pointer: &PointerData,
    ) -> Vec<SpineNode> {
        let node = |entity| {
            build_spine_node(
                entity,
                kind,
                pointer,
                &self.id_map,
                &self.subs_query,
                &self.node_query,
                &self.ui_transforms,
            )
        };
        entities.filter_map(node).collect()
    }

    /// The mouse has moved while `entity` has locked it.
    pub fn send_movement(&self, entity: Entity, kind: EventKind, moved: Vec2) {
        if let Some((_, at)) = self.lock.0 {
            self.send_event(
                entity,
                kind,
                &PointerId::Mouse,
                at,
                None,
                false,
                Some(moved),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn send_event(
        &self,
        entity: Entity,
        kind: EventKind,
        pointer_id: &PointerId,
        position: Vec2,
        button: Option<Button>,
        only_if_captured: bool,
        movement: Option<Vec2>,
    ) {
        let mut buttons = self.buttons(pointer_id);
        let bit = button.map_or(0, |b| b.bitmask());
        let is_other = button.is_some_and(|b| b != Button::Primary);
        match (&kind, pointer_id) {
            // It is held, and still on the screen.
            (_, PointerId::Touch(_)) if is_other => buttons = 1,
            (EventKind::PointerDown, _) => buttons |= bit,
            (EventKind::PointerUp, _) => buttons &= !bit,
            (_, PointerId::Touch(_)) => buttons = 1,
            _ => {}
        }
        let on_draggable = kind == EventKind::PointerDown && self.is_draggable(entity);
        let (width, height) = compute_element_size(entity, &self.node_query);
        let mut pointer = make_pointer_data(
            pointer_id,
            position,
            button.map_or(-1, |b| b.wire_value()),
            buttons,
            // Default for devices that don't measure it.
            if buttons == 0 { 0.0 } else { 0.5 },
            self.modifiers(pointer_id),
            resolve_target_id(entity, &self.id_map, &self.parent_query),
            width,
            height,
        );

        // In a window that stands for a phone, the mouse is a finger.
        let is_finger = |s: &crate::screens::Screens| s.is_simulated_at(position, &self.windows);
        if *pointer_id == PointerId::Mouse && self.screens.as_deref().is_some_and(is_finger) {
            pointer.pointer_type = PointerType::Touch;
        }
        pointer.movement = movement.map(|m| (m.x as f64, m.y as f64));
        let is_remote = self.hand.as_ref().is_some_and(|h| h.is_last);
        // Pointers that others have made are never those of someone here.
        pointer.is_remote =
            pointer_id.is_custom() || (is_remote && *pointer_id == PointerId::Mouse);

        // While captured, events go to one object, wherever the pointer is.
        let locked = self.lock.of(pointer_id).map(|(entity, _)| entity);
        let spine = match self.captured_by(pointer.pointer_id).or(locked) {
            Some(captured) => {
                let (x, y, w, h) = compute_local_coords(
                    captured,
                    pointer.client_x,
                    pointer.client_y,
                    &self.node_query,
                    &self.ui_transforms,
                );
                let id = resolve_target_id(captured, &self.id_map, &self.parent_query);
                let mut node = SpineNode::direct(id, x, y, w, h);
                node.lines = lines(captured, &self.ui_transforms);
                // It gets what it has asked for, such as `pointer-id`, also while it has captured the pointer.
                if let Ok(subs) = self.subs_query.get(captured)
                    && let Some(sub) = subs.get(&kind)
                {
                    (node.verbose, node.passive) = (sub.verbose, sub.passive);
                }
                vec![node]
            }
            None => self.spine(entity, &kind, &pointer),
        };

        pointer.on_draggable = on_draggable;
        // The engine has to know about all presses and releases, because it
        // derives clicks and the end of captures from them.
        let is_button = matches!(
            kind,
            EventKind::PointerDown | EventKind::PointerUp | EventKind::PointerCancel
        );
        if spine.is_empty() && !is_button {
            return;
        }
        // A click is on what was pressed, such as a button in something that can be dragged, and not on what
        // has captured the pointer since then.
        let entity = match kind {
            EventKind::PointerUp => self.captures.below(pointer.pointer_id).unwrap_or(entity),
            _ => entity,
        };
        let clicks = (kind == EventKind::PointerUp).then(|| {
            Box::new(ClickSpines {
                click: self.spine(entity, &EventKind::Click, &pointer),
                aux_click: self.spine(entity, &EventKind::AuxClick, &pointer),
                dbl_click: self.spine(entity, &EventKind::DblClick, &pointer),
            })
        });
        let path = if is_button {
            let chain =
                build_ancestor_chain(entity, &self.id_map, &self.parent_query, &self.byo_entities);
            chain
                .into_iter()
                .filter_map(|e| self.id_map.get_id(e).map(str::to_owned))
                .collect()
        } else {
            Vec::new()
        };
        self.engine.send(EngineInput::Pointer(PointerEvent {
            path,
            clicks,
            for_capture: only_if_captured,
            ..PointerEvent::new(kind, pointer, spine)
        }));
    }
}

/// Pointer captures as of the start of the frame. The engine changes them at any
/// time, but the systems that split events between them have to agree.
#[derive(Resource, Default)]
pub struct FrameCaptures {
    all: Vec<(i64, String)>,
    /// What is in front below each captured pointer. Bevy only knows about the object that has captured it.
    below: Vec<(i64, Entity)>,
}

impl FrameCaptures {
    pub fn has(&self, pointer: &PointerId) -> bool {
        let id = pointer_id_to_i64(pointer);
        self.all.iter().any(|(captured, _)| *captured == id)
    }

    /// Whether this object has captured it
    pub fn is_by(&self, pointer: &PointerId, target: &str) -> bool {
        let id = pointer_id_to_i64(pointer);
        let mut all = self.all.iter();
        all.any(|(captured, by)| *captured == id && by == target)
    }

    fn below(&self, pointer_id: i64) -> Option<Entity> {
        let found = self.below.iter().find(|(id, _)| *id == pointer_id);
        found.map(|(_, entity)| *entity)
    }
}

pub fn update_frame_captures(state: Res<CaptureState>, mut captures: ResMut<FrameCaptures>) {
    captures.all = state.snapshot();
    captures.below.clear();
}

// ---------------------------------------------------------------------------
// Global observers
// ---------------------------------------------------------------------------

fn on_pointer_down(
    mut event: On<PointerPress>,
    dispatcher: Dispatcher,
    mut seats: MessageWriter<SeatInput>,
    mut presses: MessageWriter<Press>,
) {
    event.propagate(false);
    let is_primary = event.button == PointerButton::Primary;
    if is_primary && dispatcher.held_back.has_press(&event.pointer.id) {
        return;
    }
    let pressed = match event.pointer.id {
        PointerId::Touch(_) => Some(SeatInput::Touch(event.entity)),
        PointerId::Mouse => Some(SeatInput::Press(event.entity)),
        // If it is gone by now, nobody else gets the focus from it.
        PointerId::Custom(_) => dispatcher
            .guest_seat(&event.pointer.id)
            .map(|seat| SeatInput::Guest(event.entity, seat.to_owned())),
    };
    if let Some(pressed) = pressed {
        seats.write(pressed);
    }
    dispatcher.send(
        event.entity,
        EventKind::PointerDown,
        &event.pointer.id,
        event.pointer.position,
        Some(bevy_button(event.button)),
        false,
    );
    if is_primary {
        presses.write(Press::Down {
            entity: event.entity,
            pointer: event.pointer.id,
            at: event.pointer.position,
        });
    }
}

fn on_pointer_up(mut event: On<PointerRelease>, dispatcher: Dispatcher) {
    event.propagate(false);
    dispatcher.send(
        event.entity,
        EventKind::PointerUp,
        &event.pointer.id,
        event.pointer.position,
        Some(bevy_button(event.button)),
        false,
    );
}

/// The buttons at the side of a mouse, which Bevy's pointers don't have. They are only an `auxclick`, as
/// nobody holds something with them.
pub fn send_side_buttons(
    dispatcher: Dispatcher,
    hover: Res<HoverMap>,
    pointers: Query<(&PointerId, &PointerLocation)>,
) {
    let buttons = [
        (MouseButton::Back, Button::Back),
        (MouseButton::Forward, Button::Forward),
    ];
    let mouse = PointerId::Mouse;
    for (_, button) in buttons
        .into_iter()
        .filter(|(b, _)| dispatcher.mouse_buttons.just_pressed(*b))
    {
        let place = pointers.iter().find(|(id, _)| **id == mouse);
        let place = place.and_then(|(_, place)| place.location.as_ref());
        if let (Some(entity), Some(place)) = (gesture::front(&hover, &mouse), place) {
            let kind = EventKind::AuxClick;
            dispatcher.send(entity, kind, &mouse, place.position, Some(button), false);
        }
    }
}

fn on_pointer_move(mut event: On<PointerMove>, dispatcher: Dispatcher) {
    event.propagate(false);
    dispatcher.send(
        event.entity,
        EventKind::PointerMove,
        &event.pointer.id,
        event.pointer.position,
        None,
        false,
    );
}

fn on_pointer_over(
    mut event: On<PointerOver>,
    dispatcher: Dispatcher,
    mut enter_state: ResMut<PointerEnterState>,
) {
    // Stop Bevy's built-in bubbling — we handle propagation ourselves via the
    // engine's spine-based dispatch. Without this, the observer fires once per
    // ancestor in the hierarchy, each time with a shorter chain, undoing the
    // enter state set by the previous invocation.
    event.propagate(false);
    // It is over what it presses. Objects hear of that when they hear of the press.
    if dispatcher.held_back.has_press(&event.pointer.id) {
        return;
    }
    let at = event.pointer.position;
    dispatcher.go_to(&mut enter_state, Some(event.entity), &event.pointer.id, at);
}

#[allow(clippy::too_many_arguments)]
fn on_pointer_out(
    mut event: On<PointerOut>,
    engine: Res<EngineHandle>,
    id_map: Res<IdMap>,
    (keys, guests): (Res<ButtonInput<KeyCode>>, Guests),
    parent_query: Query<&ChildOf>,
    subs_query: Query<&EventSubscriptions>,
    byo_entities: Query<(), ByoEntityFilter>,
    node_query: Query<&ComputedNode>,
    ui_transforms: Places,
) {
    // Stop Bevy's built-in bubbling (same reason as on_pointer_over).
    event.propagate(false);

    let (tw, th) = compute_element_size(event.entity, &node_query);
    let pointer = make_pointer_data(
        &event.pointer.id,
        event.pointer.position,
        -1,
        0,
        0.0,
        modifiers_of(&event.pointer.id, &keys, &guests),
        resolve_target_id(event.entity, &id_map, &parent_query),
        tw,
        th,
    );
    dispatch_pointer_event(
        event.entity,
        EventKind::PointerOut,
        pointer,
        &engine,
        &id_map,
        &parent_query,
        &subs_query,
        &byo_entities,
        &node_query,
        &ui_transforms,
    );

    // NOTE: We do NOT update the enter chain here. The enter/leave chain diff
    // is handled entirely by on_pointer_over — when the pointer moves to a
    // new target, Over fires and the chain diff fires pointerleave for entities
    // that left the subtree. If the cursor leaves the window entirely (no Over
    // follows), handle_cursor_left cleans up the chain.
}

/// Pixels per discrete scroll line (matches browser convention).
pub const SCROLL_LINE_HEIGHT: f32 = 20.0;

#[allow(clippy::too_many_arguments)]
fn on_pointer_scroll(
    mut event: On<PointerScroll>,
    engine: Res<EngineHandle>,
    id_map: Res<IdMap>,
    (keys, guests): (Res<ButtonInput<KeyCode>>, Guests),
    parent_query: Query<&ChildOf>,
    subs_query: Query<&EventSubscriptions>,
    byo_entities: Query<(), ByoEntityFilter>,
    node_query: Query<&ComputedNode>,
    style_node_query: Query<&Node>,
    ui_transforms: Places,
    scroll_pos_query: Query<&ScrollPosition>,
    scrolling: Scrolling,
    mut scroll_physics: ResMut<crate::scroll::ScrollPhysics>,
    mut gestures: ResMut<Gestures>,
    time: Res<Time>,
    screens: Res<Screens>,
) {
    // Stop bubbling — Bevy fires this observer for every entity in the
    // hit chain (deepest → root). We handle the event once on the first
    // (deepest) entity and prevent duplicate processing on ancestors.
    event.propagate(false);

    let modifiers = modifiers_of(&event.pointer.id, &keys, &guests);
    let target = resolve_target_id(event.entity, &id_map, &parent_query);
    let (tw, th) = compute_element_size(event.entity, &node_query);

    // Convert scroll deltas to logical pixels
    let (delta_x, delta_y) = match event.unit {
        MouseScrollUnit::Pixel => {
            let scale = f64::from(screens.scale_at(event.pointer.position));
            (event.x as f64 / scale, event.y as f64 / scale)
        }
        MouseScrollUnit::Line => (
            event.x as f64 * SCROLL_LINE_HEIGHT as f64,
            event.y as f64 * SCROLL_LINE_HEIGHT as f64,
        ),
    };

    debug!(
        "raw_scroll: hit={} entity={:?} unit={:?} raw=({:.4},{:.4}) delta=({delta_x:.4},{delta_y:.4})",
        target, event.entity, event.unit, event.x, event.y
    );

    // When fingers are gone, everyone hears of it at once, even if the system goes on by itself already.
    let is_touchpad = event.unit == MouseScrollUnit::Pixel;
    let lifts = is_touchpad && scroll_physics.take_lift((delta_x, delta_y));
    // The touchpad here has nothing to do with the pointers of others, nor has what is pinched.
    let is_guest = event.pointer.id.is_custom();
    let is_native_momentum = !lifts && !is_guest && scroll_physics.is_native_momentum();
    let place = (event.entity, event.pointer.position);
    if !is_native_momentum
        && !is_guest
        && gestures.turn_wheel(place, delta_y, modifiers, &parent_query, &subs_query)
    {
        return;
    }

    let (delta_x, delta_y) = scrolling.turned(event.entity, (delta_x, delta_y), &parent_query);
    let Some((event_target, scroll_entity)) =
        scrolling.find(event.entity, (delta_x, delta_y), &parent_query)
    else {
        return;
    };

    debug!(
        "raw_scroll: event_target={:?} scroll_entity={:?} byo_id={} (hit={:?})",
        event_target,
        scroll_entity,
        id_map.get_id(scroll_entity).unwrap_or_default(),
        event.entity
    );

    // Compute content/viewport dimensions from the scrollable viewport
    let (content_width, content_height, viewport_width, viewport_height) =
        if let Ok(computed) = node_query.get(scroll_entity) {
            let isf = computed.inverse_scale_factor as f64;
            let size = computed.size();
            let content = computed.content_size();
            (
                content.x as f64 * isf,
                content.y as f64 * isf,
                size.x as f64 * isf,
                size.y as f64 * isf,
            )
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };

    // Read the current scroll position from Bevy so physics state starts
    // at the correct offset (not 0) when freshly created.
    let (cur_scroll_x, cur_scroll_y) = scroll_pos_query
        .get(scroll_entity)
        .map(|sp| (sp.x as f64, sp.y as f64))
        .unwrap_or((0.0, 0.0));

    // Determine which axes are scrollable from the viewport's overflow config.
    // Only axes with OverflowAxis::Scroll allow scrolling/overscrolling.
    let (scroll_x_enabled, scroll_y_enabled, is_turned) = style_node_query
        .get(scroll_entity)
        .map(|node| {
            (
                node.overflow.x == OverflowAxis::Scroll,
                node.overflow.y == OverflowAxis::Scroll,
                node.direction == InlineDirection::Rtl,
            )
        })
        .unwrap_or_default();

    // Filter out native OS momentum events — we generate our own synthetic
    // momentum with consistent physics across all platforms. What scrolls by
    // itself, such as a website, still gets them.
    if is_native_momentum && (scroll_x_enabled || scroll_y_enabled) {
        return;
    }

    // Feed into scroll physics keyed by the viewport entity
    scroll_physics.on_raw_scroll(
        scroll_entity,
        if is_turned { -delta_x } else { delta_x },
        delta_y,
        time.elapsed_secs_f64(),
        content_width,
        content_height,
        viewport_width,
        viewport_height,
        cur_scroll_x,
        cur_scroll_y,
        scroll_x_enabled,
        scroll_y_enabled,
    );
    scroll_physics.set_rtl(scroll_entity, is_turned);

    // Read authoritative clamped position and overflow from scroll physics
    let (scroll_x, scroll_y) = scroll_physics.clamped_position(scroll_entity);
    let (overflow_x, overflow_y) = scroll_physics.overflow(scroll_entity);
    let Some(event_target) = event_target else {
        return;
    };

    let mut pointer = make_pointer_data(
        &event.pointer.id,
        event.pointer.position,
        -1,
        0,
        0.0,
        modifiers,
        target,
        tw,
        th,
    );
    pointer.scroll_delta_x = delta_x;
    pointer.scroll_delta_y = delta_y;
    pointer.content_width = content_width;
    pointer.content_height = content_height;
    pointer.viewport_width = viewport_width;
    pointer.viewport_height = viewport_height;
    pointer.scroll_x = scroll_x;
    pointer.scroll_y = scroll_y;
    pointer.scroll_overflow_x = overflow_x;
    pointer.scroll_overflow_y = overflow_y;
    // Also the mouse on a phone, which others can't tell from a touchpad there.
    if scroll_physics.has_finger() && !is_guest {
        pointer.pointer_type = PointerType::Touch;
    }
    pointer.scroll_phase = match event.unit {
        MouseScrollUnit::Pixel if lifts => Some(FingerPhase::End),
        MouseScrollUnit::Pixel => scroll_physics.phase_of((delta_x, delta_y)),
        MouseScrollUnit::Line => None,
    };

    // Build spine from the event target (which may forward to the viewport).
    dispatch_pointer_event(
        event_target,
        EventKind::Scroll,
        pointer,
        &engine,
        &id_map,
        &parent_query,
        &subs_query,
        &byo_entities,
        &node_query,
        &ui_transforms,
    );
}

/// What scrolls, and who is told about it
#[derive(SystemParam)]
pub struct Scrolling<'w, 's> {
    subscriptions: Query<'w, 's, &'static EventSubscriptions>,
    nodes: Query<'w, 's, (&'static Node, &'static ComputedNode)>,
    views: Query<'w, 's, &'static ViewProps>,
    ids: Res<'w, IdMap>,
}

impl Scrolling<'_, '_> {
    /// What scrolls if this gets the events for it, such as one in it with `forward()`
    pub fn view_of(&self, entity: Entity) -> Option<Entity> {
        let subscriptions = self.subscriptions.get(entity).ok()?;
        let subscription = subscriptions.get(&EventKind::Scroll)?;
        let forward = subscription.forward_target.as_ref().and_then(|target| {
            let id = self.ids.get_id(entity)?;
            resolve_forward_target(target, id, &self.ids)
        });
        Some(forward.unwrap_or(entity))
    }

    pub fn id_of(&self, entity: Entity) -> Option<&str> {
        self.ids.get_id(entity)
    }

    /// Whether the compositor scrolls it. If not, that is for the app.
    pub fn is_ours(&self, entity: Entity) -> bool {
        let view = self.view_of(entity).unwrap_or(entity);
        self.nodes.get(view).is_ok_and(|(node, _)| {
            [node.overflow.x, node.overflow.y].contains(&OverflowAxis::Scroll)
        })
    }

    /// Whether there is more to see in it in this direction
    pub fn has_more(&self, entity: Entity, delta: (f64, f64)) -> bool {
        self.nodes.get(entity).is_ok_and(|(node, computed)| {
            let more = computed.content_size() - computed.size();
            match delta.0.abs() > delta.1.abs() {
                true => node.overflow.x == OverflowAxis::Scroll && more.x > 0.5,
                false => node.overflow.y == OverflowAxis::Scroll && more.y > 0.5,
            }
        })
    }

    /// Whether it scrolls in this direction, but all that is in it can be seen
    fn is_all_shown(&self, entity: Entity, delta: (f64, f64)) -> bool {
        let scrolls = self.nodes.get(entity).is_ok_and(|(node, _)| {
            let axis = match delta.0.abs() > delta.1.abs() {
                true => node.overflow.x,
                false => node.overflow.y,
            };
            axis == OverflowAxis::Scroll
        });
        scrolls && !self.has_more(entity, delta)
    }

    /// What a wheel does there. It only turns up and down, so if lines go that way, and what is around the pointer only goes on to
    /// the side, it goes to the next line.
    fn turned(&self, entity: Entity, delta: (f64, f64), parents: &Query<&ChildOf>) -> (f64, f64) {
        if delta.0.abs() >= delta.1.abs() {
            return delta;
        }
        let mut around = std::iter::once(entity).chain(parents.iter_ancestors(entity));
        let found = around.find_map(|e| {
            let sideways = self.has_more(e, (1.0, 0.0));
            (sideways || self.has_more(e, (0.0, 1.0))).then(|| {
                let is_both = self.has_more(e, (0.0, 1.0));
                let writing = self.views.get(e).ok().map(|v| v.around.writing());
                writing.filter(|_| !is_both).unwrap_or_default()
            })
        });
        match found.unwrap_or_default() {
            Writing::Horizontal => delta,
            Writing::VerticalLr => (delta.1, 0.0),
            Writing::VerticalRl => (-delta.1, 0.0),
        }
    }

    /// The nearest object that wants to know if something is scrolled there, and what scrolls.
    /// Views that can scroll do that even if nobody wants to know. One that has nothing to scroll
    /// leaves it to those around it that have.
    pub fn find(
        &self,
        entity: Entity,
        delta: (f64, f64),
        parents: &Query<&ChildOf>,
    ) -> Option<(Option<Entity>, Entity)> {
        let mut alone = None;
        let mut without_more = None;
        for entity in std::iter::once(entity).chain(parents.iter_ancestors(entity)) {
            if let Some(view) = self.view_of(entity) {
                let found = match alone {
                    Some(inner) if inner != view => (None, inner),
                    _ => (Some(entity), view),
                };
                if alone.is_none() && self.is_all_shown(view, delta) {
                    without_more = without_more.or(Some(found));
                    continue;
                }
                let has_more = alone.is_some() || self.has_more(view, delta);
                return without_more.filter(|_| !has_more).or(Some(found));
            }
            if alone.is_none() && self.has_more(entity, delta) {
                alone = Some(entity);
            }
        }
        alone.map(|view| (None, view)).or(without_more)
    }

    /// Who is told that a view scrolls
    pub fn listener(&self, view: Entity, parents: &Query<&ChildOf>) -> Option<Entity> {
        std::iter::once(view)
            .chain(parents.iter_ancestors(view))
            .find_map(|entity| Some((entity, self.view_of(entity)?)))
            .filter(|(_, found)| *found == view)
            .map(|(entity, _)| entity)
    }
}

// ---------------------------------------------------------------------------
// Pointer captures
// ---------------------------------------------------------------------------

/// The opposite of [`pointer_id_to_i64`], for the pointers that windows have.
fn pointer_id_from_i64(id: i64) -> PointerId {
    if GUESTS.contains(&id) {
        return guest_pointer(id);
    }
    match u64::try_from(id.wrapping_sub(TOUCH_ID_OFFSET)) {
        Ok(finger) => PointerId::Touch(finger),
        Err(_) => PointerId::Mouse,
    }
}

/// Make Bevy see captured pointers over the object that captured them, wherever
/// they are, even outside the window. So the observers get all their events.
///
/// This is what Bevy's `PointerCaptureMap` does, too, but it drops captures for
/// the frame of any release. Ours last until all buttons are up.
pub fn apply_pointer_captures(
    mut captures: ResMut<FrameCaptures>,
    id_map: Res<IdMap>,
    mut hover_map: ResMut<HoverMap>,
) {
    let FrameCaptures { all, below } = &mut *captures;
    for (id, target) in all.iter() {
        let Some(entity) = id_map.get_entity(target) else {
            continue;
        };
        let pointer = pointer_id_from_i64(*id);
        below.extend(gesture::front(&hover_map, &pointer).map(|entity| (*id, entity)));
        only_over(&mut hover_map, pointer, entity);
    }
}

/// First of these systems: what isn't there for the pointer of a guest is nothing that it is over, see `within` of
/// [`SeatMember`]. What is behind that isn't, either, as nobody sees it there.
pub fn limit_guests(
    guests: Query<&crate::screens::guests::Guest>,
    members: Query<(&ByoNode, &SeatMember)>,
    parents: Query<&ChildOf>,
    ids: Res<IdMap>,
    mut hover_map: ResMut<HoverMap>,
) {
    for guest in &guests {
        let Ok((node, member)) = members.get(guest.object()) else {
            continue;
        };
        let limits = Limits::of(node.id.as_deref().unwrap_or_default(), member, &ids);
        if limits.is_none() {
            continue;
        }
        let pointer = guest_pointer(guest.number);
        let allows = |e: Entity| limits.allow(std::iter::once(e).chain(parents.iter_ancestors(e)));
        let is_fine = gesture::front(&hover_map, &pointer).is_some_and(allows);
        if let Some(hovered) = hover_map.get_mut(&pointer) {
            hovered.retain(|entity, _| is_fine && allows(*entity));
        }
    }
}

pub(super) fn only_over(hover_map: &mut HoverMap, pointer: PointerId, entity: Entity) {
    let hovered = hover_map.entry(pointer).or_default();
    // Only the entity matters to us.
    let hit = hovered.drain().next().map(|(_, hit)| hit);
    let hit = hit.unwrap_or(HitData::new(Entity::PLACEHOLDER, 0.0, None, None));
    hovered.insert(entity, hit);
}

/// End captures of pointers that aren't pressed. An app may ask for one when the
/// release has already happened, and it would last forever.
pub fn release_stale_captures(dispatcher: Dispatcher, touches: Res<Touches>) {
    for (id, _) in &dispatcher.captures.all {
        let Some(entity) = dispatcher.captured_by(*id) else {
            continue;
        };
        let pointer = pointer_id_from_i64(*id);
        // If it was released in this frame, the observers have sent that.
        let active = match pointer {
            PointerId::Touch(finger) => {
                touches.get_pressed(finger).is_some() || touches.just_released(finger)
            }
            PointerId::Custom(_) => dispatcher.buttons(&pointer) != 0,
            PointerId::Mouse => {
                let mouse = &dispatcher.mouse_buttons;
                dispatcher.buttons(&pointer) != 0 || mouse.get_just_released().next().is_some()
            }
        };
        if !active {
            let button = Some(Button::Primary);
            dispatcher.send(
                entity,
                EventKind::PointerUp,
                &pointer,
                Vec2::ZERO,
                button,
                true,
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Cursor-left-window cleanup
// ---------------------------------------------------------------------------

/// System that clears enter state and fires pointerleave when the cursor
/// leaves the compositor window entirely (no `Over` will follow).
pub fn handle_cursor_left(
    mut messages: MessageReader<CursorLeft>,
    windows: Query<&Window>,
    engine: Res<EngineHandle>,
    id_map: Res<IdMap>,
    mut enter_state: ResMut<PointerEnterState>,
    subs_query: Query<&EventSubscriptions>,
    node_query: Query<&ComputedNode>,
    ui_transforms: Places,
) {
    for event in messages.read() {
        // It may be in the window of another screen now.
        let others = windows
            .iter()
            .any(|w| w.physical_cursor_position().is_some());
        if others
            && windows
                .get(event.window)
                .is_ok_and(|w| w.physical_cursor_position().is_none())
        {
            continue;
        }
        // Clear all pointer chains and fire pointerleave for all entered entities
        let is_here = |id: &i64, _: &mut Vec<Entity>| !GUESTS.contains(id);
        let chains: Vec<(i64, Vec<Entity>)> = enter_state.chains.extract_if(is_here).collect();
        for (pointer_id, chain) in chains {
            let mut pointer = PointerData::mouse(0.0, 0.0, true);
            pointer.pointer_id = pointer_id;

            // Fire pointerleave in leaf→root order
            let leave_spine: Vec<SpineNode> = chain
                .iter()
                .rev()
                .filter_map(|&e| {
                    build_spine_node(
                        e,
                        &EventKind::PointerLeave,
                        &pointer,
                        &id_map,
                        &subs_query,
                        &node_query,
                        &ui_transforms,
                    )
                })
                .collect();
            if !leave_spine.is_empty() {
                engine.send(EngineInput::Pointer(PointerEvent::new(
                    EventKind::PointerLeave,
                    pointer,
                    leave_spine,
                )));
            }
        }
    }
}
