//! Propagation engine — dedicated thread driving capture/bubble event dispatch.
//!
//! The engine receives new pointer and key events (with pre-built spines) from ECS
//! and ACKs from the stdin reader thread. It drives the W3C-style propagation
//! model: capture phase (root → leaf), then bubble phase (leaf → root),
//! emitting events one at a time and waiting for ACKs before proceeding.
//! The next event of the same pointer, or of the keys of the same seat, waits until
//! that is done.
//!
//! Non-bubbling events (pointerenter, pointerleave, focus, blur) are emitted
//! directly without propagation.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use byo::channel::{TrackedSender, tracked_channel};

use bevy::prelude::*;
use byo::protocol::{EventKind, Prop};

use super::config::Phase;
use super::gesture::{self, Pinch};
use super::observers::GUESTS;
use crate::io::StdoutEmitter;
use crate::scroll::FingerPhase;
use crate::style::breakpoint::Lines;

/// Timeout for waiting for an ACK before moving to the next spine node.
const ACK_TIMEOUT: Duration = match cfg!(test) {
    false => Duration::from_millis(500),
    // Many tests at once may take longer until they answer.
    true => Duration::from_secs(60),
};

// ---------------------------------------------------------------------------
// Public types shared across threads
// ---------------------------------------------------------------------------

/// Pointer type identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PointerType {
    Mouse,
    #[allow(dead_code)]
    Pen,
    Touch,
}

impl PointerType {
    pub fn as_str(self) -> &'static str {
        match self {
            PointerType::Mouse => "mouse",
            PointerType::Pen => "pen",
            PointerType::Touch => "touch",
        }
    }
}

/// Pointer button identifier (matches W3C spec).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Button {
    /// Primary (left click, touch contact)
    Primary,
    /// Middle (wheel click)
    Middle,
    /// Secondary (right click)
    Secondary,
    /// At the side of a mouse
    Back,
    Forward,
}

impl Button {
    /// Wire format value: 0=primary, 1=middle, 2=secondary, 3=back, 4=forward.
    pub fn wire_value(self) -> i8 {
        match self {
            Button::Primary => 0,
            Button::Middle => 1,
            Button::Secondary => 2,
            Button::Back => 3,
            Button::Forward => 4,
        }
    }

    /// Bitmask bit for this button.
    pub fn bitmask(self) -> u16 {
        match self {
            Button::Primary => 1,
            Button::Middle => 4,
            Button::Secondary => 2,
            Button::Back => 8,
            Button::Forward => 16,
        }
    }
}

/// Modifier key state at the time of the event.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

/// Full pointer event data, collected from Bevy's picking system.
#[derive(Debug, Clone)]
pub struct PointerData {
    pub pointer_id: i64,
    pub pointer_type: PointerType,
    /// Position relative to the compositor viewport.
    pub client_x: f64,
    pub client_y: f64,
    /// Button that changed state (-1 for move events).
    pub button: i8,
    /// Bitmask of currently pressed buttons.
    pub buttons: u16,
    /// Contact geometry (default 1.0 for mouse).
    pub contact_width: f64,
    pub contact_height: f64,
    /// Pressure (0.0–1.0, mouse default: 0.5 when pressed).
    pub pressure: f32,
    pub tangential_pressure: f32,
    pub tilt_x: i32,
    pub tilt_y: i32,
    pub twist: u32,
    /// Altitude angle in radians (π/2 = perpendicular).
    pub altitude: f64,
    /// Azimuth angle in radians.
    pub azimuth: f64,
    /// Is this the primary pointer of its type?
    pub primary: bool,
    pub modifiers: Modifiers,
    /// BYO qualified ID of the actually-hit element.
    pub target: String,
    /// It is in something that can be dragged.
    pub on_draggable: bool,
    /// Someone at another device has pressed it.
    pub is_remote: bool,
    /// Computed width of the hit element.
    pub target_width: f64,
    /// Computed height of the hit element.
    pub target_height: f64,
    /// Scroll delta X (logical pixels). Only set for Scroll events.
    pub scroll_delta_x: f64,
    /// Scroll delta Y (logical pixels). Only set for Scroll events.
    pub scroll_delta_y: f64,
    /// Content width (logical pixels) of the hit element's children. For Scroll events.
    pub content_width: f64,
    /// Content height (logical pixels) of the hit element's children. For Scroll events.
    pub content_height: f64,
    /// Viewport width (logical pixels) of the hit element. For Scroll events.
    pub viewport_width: f64,
    /// Viewport height (logical pixels) of the hit element. For Scroll events.
    pub viewport_height: f64,
    /// Current clamped scroll position X (logical pixels). For Scroll events.
    /// Set by the compositor (authoritative source of scroll state).
    pub scroll_x: f64,
    /// Current clamped scroll position Y (logical pixels). For Scroll events.
    pub scroll_y: f64,
    /// Overscroll amount X (negative = past start, positive = past end).
    pub scroll_overflow_x: f64,
    /// Overscroll amount Y (negative = past start, positive = past end).
    pub scroll_overflow_y: f64,
    /// What the fingers do that scroll, if it is a touchpad that says so.
    pub scroll_phase: Option<FingerPhase>,
    /// How far a locked pointer would have moved.
    pub movement: Option<(f64, f64)>,
}

impl PointerData {
    /// Create a default mouse pointer event data.
    pub fn mouse(client_x: f64, client_y: f64, primary: bool) -> Self {
        Self {
            pointer_id: 1,
            pointer_type: PointerType::Mouse,
            client_x,
            client_y,
            button: -1,
            buttons: 0,
            contact_width: 1.0,
            contact_height: 1.0,
            pressure: 0.0,
            tangential_pressure: 0.0,
            tilt_x: 0,
            tilt_y: 0,
            twist: 0,
            altitude: std::f64::consts::FRAC_PI_2,
            azimuth: 0.0,
            primary,
            modifiers: Modifiers::default(),
            on_draggable: false,
            is_remote: false,
            target: String::new(),
            target_width: 0.0,
            target_height: 0.0,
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
}

/// A node in the propagation spine (pre-built by the ECS system).
#[derive(Debug, Clone)]
pub struct SpineNode {
    /// BYO qualified ID for this entity.
    pub byo_id: String,
    /// Which phases this node subscribes to for this event type.
    pub phase: Phase,
    /// Whether this subscription is passive (won't ACK handled=true).
    pub passive: bool,
    /// Whether to emit all props (verbose mode).
    pub verbose: bool,
    /// Position relative to this element's origin.
    pub local_x: f64,
    pub local_y: f64,
    /// Computed width of this element (dispatch element / currentTarget).
    pub width: f64,
    /// Computed height of this element (dispatch element / currentTarget).
    pub height: f64,
    /// Where lines begin and go in it
    pub lines: Lines,
    /// Pre-built forward spine: when this node is dispatched and not handled,
    /// splice these nodes into the dispatch order for a nested capture/bubble cycle.
    pub forward_spine: Option<Vec<SpineNode>>,
}

impl SpineNode {
    /// Create a spine node for direct delivery (no capture/bubble, non-passive, non-verbose).
    /// Used for synthetic events (capture targets, scroll momentum, etc.).
    pub fn direct(byo_id: String, local_x: f64, local_y: f64, width: f64, height: f64) -> Self {
        Self {
            byo_id,
            phase: Phase::Bubble,
            passive: false,
            verbose: false,
            local_x,
            local_y,
            width,
            height,
            lines: Lines::default(),
            forward_spine: None,
        }
    }
}

/// Spines for the events that a release may turn into.
#[derive(Debug, Default)]
pub struct ClickSpines {
    pub click: Vec<SpineNode>,
    pub aux_click: Vec<SpineNode>,
    pub dbl_click: Vec<SpineNode>,
}

/// What is dragged over an object.
#[derive(Debug)]
pub struct DragOver {
    /// Its object.
    pub id: String,
    pub props: Vec<Prop>,
}

/// What came of a [`DragOver`].
#[derive(Debug)]
pub struct DragAnswer {
    pub id: String,
    /// Who would take it, and what they would do then.
    pub target: Option<(String, Option<String>)>,
}

/// A pointer event to deliver.
#[derive(Debug)]
pub struct PointerEvent {
    pub kind: EventKind,
    pub pointer: Box<PointerData>,
    /// Nodes that subscribe to the event, root → leaf.
    pub spine: Vec<SpineNode>,
    /// The object that was hit and all those it is in. For presses and
    /// releases, which make a click on what they have in common.
    pub path: Vec<String>,
    /// For releases.
    pub clicks: Option<Box<ClickSpines>>,
    /// Made up for the object that has the pointer captured, so it means
    /// nothing if there is no capture any more.
    pub for_capture: bool,
    /// For `dragover`.
    pub drag: Option<Box<DragOver>>,
    /// For `pinch`.
    pub pinch: Option<Pinch>,
    /// When it happened, however long it has to wait for its turn.
    pub at: Instant,
}

impl PointerEvent {
    pub fn new(kind: EventKind, pointer: PointerData, spine: Vec<SpineNode>) -> Self {
        Self {
            kind,
            pointer: Box::new(pointer),
            spine,
            path: Vec::new(),
            clicks: None,
            for_capture: false,
            drag: None,
            pinch: None,
            at: Instant::now(),
        }
    }
}

/// A key, or the text that keys make, for whatever a seat has its focus on.
#[derive(Debug)]
pub struct KeyEvent {
    pub kind: EventKind,
    pub seat: String,
    pub props: Vec<Prop>,
    /// Input methods, and then nodes that subscribe to the event, root → leaf.
    pub spine: Vec<SpineNode>,
    /// Which nodes are input methods.
    pub imes: Vec<String>,
    /// Keyboard and code of the key, for presses and releases.
    pub key: Option<(String, String)>,
    /// What to insert, and where, if nobody handles the press.
    pub text: Option<(Vec<SpineNode>, String)>,
    /// Whether the seat waits for [`KeyDone`].
    pub report: bool,
}

/// A key event has been delivered, so the seat can go on with its next one.
#[derive(Debug, PartialEq, Eq)]
pub struct KeyDone {
    pub seat: String,
    pub handled: bool,
    /// An input method has taken it.
    pub by_ime: bool,
}

/// Something to deliver.
#[derive(Debug)]
enum Event {
    Pointer(PointerEvent),
    Key(KeyEvent),
}

impl Event {
    fn kind(&self) -> &EventKind {
        match self {
            Event::Pointer(e) => &e.kind,
            Event::Key(e) => &e.kind,
        }
    }
    fn spine(&self) -> &[SpineNode] {
        match self {
            Event::Pointer(e) => &e.spine,
            Event::Key(e) => &e.spine,
        }
    }
    fn spine_mut(&mut self) -> &mut Vec<SpineNode> {
        match self {
            Event::Pointer(e) => &mut e.spine,
            Event::Key(e) => &mut e.spine,
        }
    }
}

/// The answer to an event.
#[derive(Debug, Clone)]
pub struct Ack {
    pub kind: EventKind,
    pub seq: u64,
    pub handled: bool,
    pub capture: bool,
    /// What would happen to what is dragged.
    pub action: Option<String>,
}

impl Ack {
    pub fn new(kind: EventKind, seq: u64, props: &[Prop]) -> Self {
        let has = |name| {
            props.iter().any(|p| match p {
                Prop::Value { key, value } => key == name && value == "true",
                Prop::Boolean { key } => key == name,
                Prop::Remove { .. } | Prop::Refer { .. } => false,
            })
        };
        Self {
            kind,
            seq,
            handled: has("handled"),
            capture: has("capture"),
            action: props.iter().find_map(|p| match p {
                Prop::Value { key, value } if key == "action" => Some(value.to_string()),
                _ => None,
            }),
        }
    }
}

/// Messages sent to the propagation engine.
pub enum EngineInput {
    /// A new event from a keyboard or input method.
    Key(KeyEvent),
    /// The seat that the pointers belong to from now on.
    PointerSeat(String),
    /// The seat that a pointer of someone else belongs to. There is one with this number from now on.
    GuestSeat {
        pointer: i64,
        seat: String,
    },
    /// A new event from a pointer.
    Pointer(PointerEvent),
    /// An event for one object, which nobody waits for.
    Direct {
        kind: EventKind,
        id: String,
        props: Vec<Prop>,
    },
    Ack(Ack),
    /// An object wants a pointer that is pressed, or all of them, from now on.
    Capture {
        byo_id: String,
        pointer: Option<i64>,
    },
    /// A pointer drags something from now on. If nobody has captured it, what is dragged does,
    /// so that nothing else reacts to it.
    Drag {
        byo_id: String,
        pointer: i64,
    },
    /// An entity was destroyed — release any captures targeting it.
    EntityDestroyed {
        byo_id: String,
    },
    /// Tell when everything before this is done.
    #[cfg(test)]
    Sync(std::sync::mpsc::Sender<()>),
}

/// The answers to `dragover`, for the ECS.
#[derive(Clone, Default)]
pub struct DragAnswers(Arc<Mutex<Vec<DragAnswer>>>);

impl DragAnswers {
    pub fn take(&self) -> Vec<DragAnswer> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

/// Handle for sending messages to the propagation engine.
#[derive(Resource, Clone)]
pub struct EngineHandle {
    tx: TrackedSender<EngineInput>,
    pub drag_answers: DragAnswers,
}

impl EngineHandle {
    /// Submit a new pointer event for propagation.
    pub fn send(&self, input: EngineInput) {
        let _ = self.tx.send(input);
    }

    /// Wait until it has done everything that it was told so far.
    #[cfg(test)]
    pub fn sync(&self) {
        let (done, is_done) = std::sync::mpsc::channel();
        self.send(EngineInput::Sync(done));
        is_done.recv().unwrap_or_default();
    }
}

/// Shared pointer capture state between propagation engine thread and ECS.
/// Maps pointer_id → captured BYO ID.
#[derive(Resource, Clone, Default)]
pub struct CaptureState(Arc<Mutex<HashMap<i64, String>>>);

impl CaptureState {
    pub fn get(&self, pointer_id: i64) -> Option<String> {
        self.0.lock().unwrap().get(&pointer_id).cloned()
    }
    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.0.lock().unwrap().is_empty()
    }
    pub fn snapshot(&self) -> Vec<(i64, String)> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .map(|(&k, v)| (k, v.clone()))
            .collect()
    }
    fn insert(&self, pointer_id: i64, byo_id: String) {
        self.0.lock().unwrap().insert(pointer_id, byo_id);
    }
    fn remove_and_get(&self, pointer_id: i64) -> Option<String> {
        self.0.lock().unwrap().remove(&pointer_id)
    }
    fn entries_targeting(&self, byo_id: &str) -> Vec<i64> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, id)| id.as_str() == byo_id)
            .map(|(&pid, _)| pid)
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Engine internals
// ---------------------------------------------------------------------------

/// Per-event-type sequence counter.
#[derive(Default)]
struct SeqCounters {
    counters: HashMap<EventKind, u64>,
}

impl SeqCounters {
    fn next(&mut self, kind: &EventKind) -> u64 {
        let counter = self.counters.entry(kind.clone()).or_insert(0);
        let seq = *counter;
        *counter += 1;
        seq
    }
}

/// State of an in-flight propagation.
struct Propagation {
    event: Event,
    /// Spine nodes to visit: capture phase, then bubble phase.
    dispatch_order: Vec<usize>,
    /// Current index into `dispatch_order`.
    current_step: usize,
    /// The event we are waiting on an ACK for.
    waiting_for: Option<(EventKind, u64)>,
    /// When we sent it (for timeout).
    sent_at: Instant,
    /// Forward nesting depth (for cycle detection). Max `MAX_FORWARD_DEPTH`.
    forward_depth: u32,
}

/// Maximum nesting depth for `forward()` event modifiers.
const MAX_FORWARD_DEPTH: u32 = 4;

impl Propagation {
    fn new(event: Event) -> Self {
        // Capture phase: root → leaf, then bubble phase: leaf → root.
        let capture = event.spine().iter().enumerate();
        let bubble = event.spine().iter().enumerate().rev();
        let dispatch_order = capture
            .filter(|(_, node)| node.phase.includes_capture())
            .chain(bubble.filter(|(_, node)| node.phase.includes_bubble()))
            .map(|(i, _)| i)
            .collect();
        Self {
            event,
            dispatch_order,
            current_step: 0,
            waiting_for: None,
            sent_at: Instant::now(),
            forward_depth: 0,
        }
    }

    /// The node whose turn it is.
    fn current(&self) -> Option<&SpineNode> {
        self.dispatch_order
            .get(self.current_step)
            .map(|i| &self.event.spine()[*i])
    }

    /// If the current spine node has a `forward_spine`, splice its nodes into
    /// `dispatch_order` right after `current_step` for inline nested dispatch.
    fn splice_forward(&mut self) {
        if self.forward_depth >= MAX_FORWARD_DEPTH {
            return;
        }
        let spine_idx = self.dispatch_order[self.current_step];
        let forward_nodes = match self.event.spine_mut()[spine_idx].forward_spine.take() {
            Some(nodes) if !nodes.is_empty() => nodes,
            _ => return,
        };

        // Append forward spine nodes to the main spine
        let base_idx = self.event.spine().len();
        self.event.spine_mut().extend(forward_nodes);

        // Build capture-then-bubble dispatch order for the forward nodes
        let mut forward_order = Vec::new();
        let forwarded = || self.event.spine().iter().enumerate().skip(base_idx);
        for (i, node) in forwarded() {
            if node.phase.includes_capture() {
                forward_order.push(i);
            }
        }
        for (i, node) in forwarded().rev() {
            if node.phase.includes_bubble() {
                forward_order.push(i);
            }
        }

        if !forward_order.is_empty() {
            let insert_pos = self.current_step + 1;
            self.dispatch_order
                .splice(insert_pos..insert_pos, forward_order);
            self.forward_depth += 1;
        }
    }
}

/// A button that is held down.
struct PressState {
    pressed_at: Instant,
    /// Client coordinates at press (for distance threshold).
    client_x: f64,
    client_y: f64,
    /// See [`PointerEvent::path`].
    path: Vec<String>,
}

/// Which events have to be delivered one after another: all of a pointer, and all
/// of a seat's keys. Scroll events may overtake others, so that a slow click handler
/// doesn't stop it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum LaneId {
    Pointer(i64),
    Scroll(i64),
    /// What a pointer drags.
    Drag(i64),
    Keys(String),
}

#[derive(Default)]
struct Lane {
    /// The event that is being delivered, while it waits for an ACK.
    current: Option<Propagation>,
    queue: VecDeque<Event>,
}

/// Most late ACKs to look out for.
const MAX_LATE_ACKS: usize = 1024;

/// Tracks recent clicks for dblclick derivation.
struct ClickState {
    /// When the last click occurred.
    clicked_at: Instant,
    /// Client coordinates of the last click.
    client_x: f64,
    client_y: f64,
}

/// Maximum distance (logical px) pointer can move between press and release to count as click.
const CLICK_DISTANCE_THRESHOLD: f64 = 10.0;
/// Maximum time between press and release to count as click for fingers, as holding them means something else. With a
/// mouse, it doesn't matter how long someone takes, or how long a slow computer draws in between.
const CLICK_TIME_THRESHOLD: Duration = match cfg!(test) {
    false => Duration::from_millis(500),
    true => Duration::from_secs(60),
};
/// Maximum time between two clicks for dblclick, as in Windows. Frames can be late, too.
const DBLCLICK_TIME_THRESHOLD: Duration = Duration::from_millis(500);
/// Maximum distance between two clicks for dblclick.
const DBLCLICK_DISTANCE_THRESHOLD: f64 = 10.0;

/// What counts as a click or a double one for someone who needs more time or room, instead of the usual
pub struct ClickTimes;

/// In milliseconds and hundredths of a pixel, or 0 for the usual
static DOUBLE: AtomicU32 = AtomicU32::new(0);
static DISTANCE: AtomicU32 = AtomicU32::new(0);

impl ClickTimes {
    pub fn set(double: Option<Duration>, distance: Option<f64>) {
        let ms = double.map_or(0, |d| d.as_millis() as u32);
        DOUBLE.store(ms, Ordering::Relaxed);
        DISTANCE.store((distance.unwrap_or(0.0) * 100.0) as u32, Ordering::Relaxed);
    }

    fn double() -> Duration {
        match DOUBLE.load(Ordering::Relaxed) {
            0 => DBLCLICK_TIME_THRESHOLD,
            ms => Duration::from_millis(ms.into()),
        }
    }

    fn distance(usual: f64) -> f64 {
        match DISTANCE.load(Ordering::Relaxed) {
            0 => usual,
            part => f64::from(part) / 100.0,
        }
    }
}

/// The propagation engine state.
struct Engine {
    emitter: StdoutEmitter,
    seq: SeqCounters,
    lanes: HashMap<LaneId, Lane>,
    /// Map from (event_kind, wire_seq) to the lane that waits for the ACK.
    ack_map: HashMap<(EventKind, u64), LaneId>,
    /// Pointer capture state shared with ECS.
    capture_state: CaptureState,
    /// Buttons that are down, per pointer ID.
    presses: HashMap<i64, HashMap<i8, PressState>>,
    /// Recent click states per (pointer_id, target_id) for dblclick derivation.
    click_states: HashMap<(i64, String), ClickState>,
    /// Clients that let an ACK time out. They still get events, but nobody
    /// waits for them until they send an ACK.
    unresponsive: HashSet<String>,
    /// Events sent to such clients, and the client.
    late_acks: HashMap<(EventKind, u64), String>,
    /// The seat that the pointers belong to.
    pointer_seat: String,
    /// Those of the pointers that others have made. They stay when these are gone, as events may still wait.
    guest_seats: HashMap<i64, String>,
    /// Keys (by seat, keyboard and code) whose press an input method has handled.
    /// It gets the release, too, and nobody else does.
    taken_keys: HashMap<(String, String, String), String>,
    /// Keys that others than input methods know to be pressed.
    known_keys: HashSet<(String, String, String)>,
    on_key_done: Box<dyn Fn(KeyDone) + Send>,
    /// Pointers that drag something, and what it is.
    drags: HashMap<i64, String>,
    drag_answers: DragAnswers,
}

/// The client that owns an object.
fn client(byo_id: &str) -> &str {
    byo_id.split_once(':').map_or("", |(client, _)| client)
}

impl Engine {
    fn new(
        emitter: StdoutEmitter,
        capture_state: CaptureState,
        on_key_done: Box<dyn Fn(KeyDone) + Send>,
    ) -> Self {
        Self {
            emitter,
            seq: SeqCounters::default(),
            lanes: HashMap::new(),
            ack_map: HashMap::new(),
            capture_state,
            presses: HashMap::new(),
            click_states: HashMap::new(),
            unresponsive: HashSet::new(),
            late_acks: HashMap::new(),
            pointer_seat: String::new(),
            guest_seats: HashMap::new(),
            taken_keys: HashMap::new(),
            known_keys: HashSet::new(),
            on_key_done,
            drags: HashMap::new(),
            drag_answers: DragAnswers::default(),
        }
    }

    /// Whether any event waits for an ACK.
    fn is_waiting(&self) -> bool {
        self.lanes.values().any(|l| l.current.is_some())
    }

    fn handle(&mut self, input: EngineInput) {
        match input {
            EngineInput::Pointer(event) => self.handle_pointer(event),
            EngineInput::Key(event) => {
                let id = LaneId::Keys(event.seat.clone());
                let lane = self.lanes.entry(id.clone()).or_default();
                lane.queue.push_back(Event::Key(event));
                self.advance(id);
            }
            EngineInput::PointerSeat(seat) => self.pointer_seat = seat,
            EngineInput::GuestSeat { pointer, seat } => {
                drop(self.guest_seats.insert(pointer, seat))
            }
            EngineInput::Direct { kind, id, props } => {
                self.emit(&kind, &id, &props);
            }
            EngineInput::Ack(Ack {
                kind,
                seq,
                handled,
                capture,
                action,
            }) => self.handle_ack(kind, seq, handled, capture, action),
            EngineInput::Capture { byo_id, pointer } => {
                let mut pressed: Vec<i64> = self.presses.keys().copied().collect();
                pressed.retain(|id| pointer.is_none_or(|p| p == *id));
                if pointer.is_none() && pressed.iter().any(|id| GUESTS.contains(id)) {
                    // Several people press something, so it only means those who have pressed this.
                    let is_on = |id: &i64| {
                        let mut presses = self.presses[id].values();
                        presses.any(|p| p.path.contains(&byo_id))
                    };
                    let on: Vec<i64> = pressed.iter().copied().filter(is_on).collect();
                    if !on.is_empty() {
                        pressed = on;
                    }
                }
                for id in pressed {
                    self.capture(id, byo_id.clone());
                }
            }
            EngineInput::Drag { byo_id, pointer } => {
                for press in self.presses.get_mut(&pointer).into_iter().flatten() {
                    // It can't be a click any more.
                    press.1.path.clear();
                }
                if self.capture_state.get(pointer).is_none() {
                    self.capture_state.insert(pointer, byo_id.clone());
                }
                self.drags.insert(pointer, byo_id);
            }
            EngineInput::EntityDestroyed { byo_id } => self.handle_destroyed(&byo_id),
            #[cfg(test)]
            EngineInput::Sync(done) => done.send(()).unwrap_or_default(),
        }
    }

    /// Send an event. Returns its sequence number.
    fn emit(&mut self, kind: &EventKind, id: &str, props: &[Prop]) -> u64 {
        let seq = self.seq.next(kind);
        self.emitter
            .frame(|em| em.event(kind.as_str(), seq, id, props));
        seq
    }

    fn handle_pointer(&mut self, event: PointerEvent) {
        let pointer = event.pointer.pointer_id;
        let id = match event.kind {
            EventKind::DragOver => LaneId::Drag(pointer),
            EventKind::Scroll => LaneId::Scroll(pointer),
            _ => LaneId::Pointer(pointer),
        };
        let queue = &mut self.lanes.entry(id.clone()).or_default().queue;
        match queue.back_mut() {
            // While waiting, only the latest position matters.
            Some(Event::Pointer(last)) if can_merge(last, &event) => {
                let (dx, dy) = (last.pointer.scroll_delta_x, last.pointer.scroll_delta_y);
                let (moved, pinched) = (last.pointer.movement, last.pinch);
                *last = event;
                if let (Some(pinch), Some(earlier)) = (&mut last.pinch, &pinched) {
                    pinch.replace(earlier);
                }
                if let (Some(sum), Some((x, y))) = (&mut last.pointer.movement, moved) {
                    *sum = (sum.0 + x, sum.1 + y);
                }
                last.pointer.scroll_delta_x += dx;
                last.pointer.scroll_delta_y += dy;
            }
            _ => queue.push_back(Event::Pointer(event)),
        }
        self.advance(id);
    }

    /// Deliver what is queued, until an event has to wait for an ACK.
    fn advance(&mut self, id: LaneId) {
        while let Some(lane) = self.lanes.get_mut(&id)
            && lane.current.is_none()
        {
            let Some(event) = lane.queue.pop_front() else {
                self.lanes.remove(&id);
                return;
            };
            match event {
                Event::Pointer(event) => self.start_pointer(id.clone(), event),
                Event::Key(event) => self.start_key(id.clone(), event),
            }
        }
    }

    fn start_key(&mut self, id: LaneId, mut event: KeyEvent) {
        if event.kind == EventKind::KeyUp
            && let Some((keyboard, code)) = event.key.clone()
            && let Some(ime) = self
                .taken_keys
                .remove(&(event.seat.clone(), keyboard, code))
        {
            event.spine.retain(|n| n.byo_id == ime);
        }
        // Nobody may have wanted to know when it was released the last time.
        let is_new =
            event.kind == EventKind::KeyDown && !event.props.iter().any(|p| p.key() == "repeat");
        if (event.kind == EventKind::KeyUp || is_new)
            && let Some((keyboard, code)) = event.key.clone()
        {
            self.known_keys
                .remove(&(event.seat.clone(), keyboard, code));
        }
        self.dispatch(id, Propagation::new(Event::Key(event)));
    }

    fn start_pointer(&mut self, id: LaneId, mut event: PointerEvent) {
        let pointer_id = event.pointer.pointer_id;
        let captured_by = self.capture_state.get(pointer_id);
        if event.for_capture && captured_by.is_none() {
            return;
        }

        if event.kind == EventKind::PointerDown {
            self.presses.entry(pointer_id).or_default().insert(
                event.pointer.button,
                PressState {
                    pressed_at: event.at,
                    client_x: event.pointer.client_x,
                    client_y: event.pointer.client_y,
                    path: std::mem::take(&mut event.path),
                },
            );
        }

        if !event.kind.bubbles() {
            // Non-bubbling events (pointerenter, pointerleave, focus, blur):
            // fire directly on each subscribed spine node, no propagation.
            for node in &event.spine {
                let props = self.pointer_props(&event.pointer, node);
                self.emit(&event.kind, &node.byo_id, &props);
            }
            return;
        }

        // A captured pointer only concerns the object that has it. Clicks go to
        // what was pressed, though.
        let clicked = matches!(
            event.kind,
            EventKind::Click
                | EventKind::AuxClick
                | EventKind::DblClick
                | EventKind::Scroll
                | EventKind::DragOver
        ) || event.pinch.is_some();
        if let Some(target) = captured_by
            && !clicked
        {
            let node = event.spine.iter().find(|n| n.byo_id == target).cloned();
            let is_dragged = self.drags.get(&pointer_id) == Some(&target);
            event.spine = if is_dragged {
                Vec::new()
            } else {
                vec![node.unwrap_or_else(|| {
                    let (x, y) = (event.pointer.client_x, event.pointer.client_y);
                    SpineNode::direct(target, x, y, 0.0, 0.0)
                })]
            };
        }

        self.dispatch(id, Propagation::new(Event::Pointer(event)));
    }

    /// Send the event to the current node and those after it, until one has to
    /// be waited for.
    fn dispatch(&mut self, id: LaneId, mut prop: Propagation) {
        while let Some(node) = prop.current() {
            let kind = prop.event.kind().clone();
            let props = match &prop.event {
                Event::Pointer(event) => {
                    let mut props = self.pointer_props(&event.pointer, node);
                    props.extend(event.drag.iter().flat_map(|d| d.props.iter().cloned()));
                    props.extend(event.pinch.iter().flat_map(Pinch::props));
                    props
                }
                Event::Key(event) => {
                    let mut props = event.props.clone();
                    props.extend(node.lines.props());
                    props
                }
            };
            let (byo_id, passive) = (node.byo_id.clone(), node.passive);
            let key = (kind.clone(), self.emit(&kind, &byo_id, &props));

            if !passive {
                if !self.unresponsive.contains(client(&byo_id)) {
                    self.ack_map.insert(key.clone(), id.clone());
                    prop.waiting_for = Some(key);
                    prop.sent_at = Instant::now();
                    self.lanes.entry(id).or_default().current = Some(prop);
                    return;
                }
                if self.late_acks.len() < MAX_LATE_ACKS {
                    self.late_acks.insert(key, client(&byo_id).to_owned());
                }
            }
            prop.splice_forward();
            prop.current_step += 1;
        }
        self.complete(&id, prop.event, None, None);
    }

    fn pointer_props(&self, pointer: &PointerData, node: &SpineNode) -> Vec<Prop> {
        let mut props = build_event_props(pointer, node, node.verbose);
        if GUESTS.contains(&pointer.pointer_id) {
            if !node.verbose {
                // Nobody knows which one it is otherwise.
                props.push(Prop::val("pointer-id", pointer.pointer_id.to_string()));
            }
            let seat = self.guest_seats.get(&pointer.pointer_id);
            props.extend(seat.map(|seat| Prop::val("seat", seat.as_str())));
        } else if !self.pointer_seat.is_empty() {
            props.push(Prop::val("seat", self.pointer_seat.as_str()));
        }
        props
    }

    /// Take the event that a lane waits on, to go on with it.
    fn take_current(&mut self, id: &LaneId) -> Option<Propagation> {
        let mut prop = self.lanes.get_mut(id)?.current.take()?;
        if let Some(key) = prop.waiting_for.take() {
            self.ack_map.remove(&key);
        }
        Some(prop)
    }

    /// Go on with the next node.
    fn skip_current(&mut self, id: LaneId, mut prop: Propagation) {
        prop.splice_forward();
        prop.current_step += 1;
        self.dispatch(id.clone(), prop);
        self.advance(id);
    }

    fn handle_ack(
        &mut self,
        kind: EventKind,
        seq: u64,
        handled: bool,
        capture: bool,
        action: Option<String>,
    ) {
        let key = (kind, seq);
        if let Some(client) = self.late_acks.remove(&key) {
            info!("{client} responds again");
            self.late_acks.retain(|_, c| *c != client);
            self.unresponsive.remove(&client);
        }
        let Some(id) = self.ack_map.get(&key).cloned() else {
            return;
        };
        let Some(prop) = self.take_current(&id) else {
            return;
        };

        // Only a pointer with a button down can be captured.
        if capture
            && let LaneId::Pointer(pointer) = id
            && self.presses.contains_key(&pointer)
            && let Some(node) = prop.current()
        {
            self.capture(pointer, node.byo_id.clone());
        }

        if handled {
            let by = prop.current().map(|n| n.byo_id.clone());
            self.complete(&id, prop.event, by, action);
            self.advance(id);
        } else {
            self.skip_current(id, prop);
        }
    }

    /// Don't wait for an object that is gone, or send it anything else.
    fn handle_destroyed(&mut self, byo_id: &str) {
        for pointer_id in self.capture_state.entries_targeting(byo_id) {
            self.release_capture(pointer_id);
        }
        let mut waiting = Vec::new();
        for (id, lane) in &mut self.lanes {
            for event in &mut lane.queue {
                event.spine_mut().retain(|n| n.byo_id != byo_id);
            }
            if let Some(prop) = &lane.current
                && prop.current().is_some_and(|n| n.byo_id == byo_id)
            {
                waiting.push(id.clone());
            }
        }
        for id in waiting {
            if let Some(prop) = self.take_current(&id) {
                self.skip_current(id, prop);
            }
        }
    }

    /// Check for timed-out propagations and advance them.
    fn check_timeouts(&mut self, now: Instant) {
        let timed_out: Vec<LaneId> = self
            .lanes
            .iter()
            .filter(|(_, lane)| {
                let current = lane.current.as_ref();
                current.is_some_and(|p| now.saturating_duration_since(p.sent_at) > ACK_TIMEOUT)
            })
            .map(|(id, _)| id.clone())
            .collect();

        for id in timed_out {
            let key = self.lanes[&id]
                .current
                .as_ref()
                .and_then(|p| p.waiting_for.clone());
            let Some(prop) = self.take_current(&id) else {
                continue;
            };
            if let Some(node) = prop.current() {
                warn!(
                    "ACK timeout for {} on {}",
                    prop.event.kind().as_str(),
                    node.byo_id
                );
                let client = client(&node.byo_id).to_owned();
                self.unresponsive.insert(client.clone());
                self.late_acks.extend(key.map(|k| (k, client)));
            }
            self.skip_current(id, prop);
        }

        // Evict stale click_states (entries older than dblclick threshold + margin)
        self.click_states.retain(|_, cs| {
            now.saturating_duration_since(cs.clicked_at) < ClickTimes::double() * 2
        });
    }

    /// Called when an event has been delivered, with who handled it.
    fn complete(
        &mut self,
        id: &LaneId,
        event: Event,
        handled_by: Option<String>,
        action: Option<String>,
    ) {
        match event {
            Event::Pointer(PointerEvent {
                drag: Some(drag), ..
            }) => self.drag_answers.0.lock().unwrap().push(DragAnswer {
                id: drag.id,
                target: handled_by.map(|by| (by, action)),
            }),
            Event::Pointer(event) => self.complete_pointer(id, event),
            Event::Key(event) => self.complete_key(id, event, handled_by),
        }
    }

    /// Presses that nobody handled insert their text.
    fn complete_key(&mut self, id: &LaneId, mut event: KeyEvent, handled_by: Option<String>) {
        let by_ime = handled_by
            .as_ref()
            .is_some_and(|by| event.imes.contains(by));
        let mut taken_away = None;
        if event.kind == EventKind::KeyDown
            && let Some((keyboard, code)) = event.key.take()
        {
            let key = (event.seat.clone(), keyboard, code);
            match &handled_by {
                Some(by) if event.imes.contains(by) => {
                    if self.known_keys.remove(&key) {
                        // It was held until an input method wanted it. For the others it is
                        // released, or they would go on repeating it.
                        let is_state = |p: &Prop| matches!(p.key(), "text" | "repeat");
                        event.props.retain(|p| !is_state(p));
                        event.spine.retain(|n| !event.imes.contains(&n.byo_id));
                        taken_away = Some(KeyEvent {
                            kind: EventKind::KeyUp,
                            seat: event.seat.clone(),
                            props: std::mem::take(&mut event.props),
                            spine: std::mem::take(&mut event.spine),
                            imes: Vec::new(),
                            key: None,
                            text: None,
                            report: false,
                        });
                    }
                    self.taken_keys.insert(key, by.clone());
                }
                _ => {
                    self.taken_keys.remove(&key);
                    self.known_keys.insert(key);
                }
            }
        }
        if let Some(event) = taken_away {
            let queue = &mut self.lanes.entry(id.clone()).or_default().queue;
            queue.push_front(Event::Key(event));
        }
        if handled_by.is_none()
            && let Some((spine, text)) = event.text
        {
            let queue = &mut self.lanes.entry(id.clone()).or_default().queue;
            // An input method may have sent text of its own while it had the key.
            let mut props = vec![
                Prop::val("text", text),
                Prop::val("seat", event.seat.as_str()),
            ];
            let is_remote = event.props.iter().any(|p| p.key() == "remote");
            props.extend(is_remote.then(|| Prop::flag("remote")));
            queue.push_back(Event::Key(KeyEvent {
                kind: EventKind::TextInput,
                props,
                seat: event.seat,
                spine,
                imes: Vec::new(),
                key: None,
                text: None,
                report: event.report,
            }));
        } else if event.report {
            (self.on_key_done)(KeyDone {
                seat: event.seat,
                handled: handled_by.is_some(),
                by_ime,
            });
        }
    }

    /// Releases end captures, and may be clicks.
    fn complete_pointer(&mut self, id: &LaneId, event: PointerEvent) {
        let pointer_id = event.pointer.pointer_id;
        if event.kind == EventKind::PointerCancel {
            self.presses.remove(&pointer_id);
            self.release_capture(pointer_id);
        }
        if event.kind != EventKind::PointerUp {
            return;
        }

        let press = self
            .presses
            .get_mut(&pointer_id)
            .and_then(|p| p.remove(&event.pointer.button));
        if event.pointer.buttons == 0 {
            self.presses.remove(&pointer_id);
            self.release_capture(pointer_id);
        }

        let Some(press) = press else { return };
        let clicks = self.derive_clicks(event, press);
        let queue = &mut self.lanes.entry(id.clone()).or_default().queue;
        for click in clicks.into_iter().rev() {
            queue.push_front(Event::Pointer(click));
        }
    }

    /// The click/auxclick/dblclick events that a press and release make.
    fn derive_clicks(&mut self, event: PointerEvent, press: PressState) -> Vec<PointerEvent> {
        let PointerEvent {
            pointer,
            path,
            clicks,
            at,
            ..
        } = event;
        let near =
            |x: f64, y: f64, max: f64| (pointer.client_x - x).hypot(pointer.client_y - y) <= max;
        let is_held = pointer.pointer_type != PointerType::Mouse
            && at.saturating_duration_since(press.pressed_at) > CLICK_TIME_THRESHOLD;
        if !near(
            press.client_x,
            press.client_y,
            ClickTimes::distance(CLICK_DISTANCE_THRESHOLD),
        ) || is_held
        {
            return Vec::new();
        }

        // The click is on the innermost object that was both pressed and
        // released on.
        let common = path.iter().zip(&press.path).take_while(|(a, b)| a == b);
        let common: Vec<&String> = common.map(|(a, _)| a).collect();
        let Some(target) = common.last().map(|t| t.to_string()) else {
            return Vec::new();
        };
        let clicks = *clicks.unwrap_or_default();
        let click = |kind, spine: Vec<SpineNode>| {
            let spine = spine
                .into_iter()
                .filter(|n| common.contains(&&n.byo_id))
                .collect();
            let mut pointer = pointer.clone();
            pointer.target = target.clone();
            PointerEvent {
                at,
                ..PointerEvent::new(kind, *pointer, spine)
            }
        };

        if pointer.button != 0 {
            return vec![click(EventKind::AuxClick, clicks.aux_click)];
        }
        let mut events = vec![click(EventKind::Click, clicks.click)];
        let key = (pointer.pointer_id, target.clone());
        let is_double = self.click_states.remove(&key).is_some_and(|last| {
            near(
                last.client_x,
                last.client_y,
                ClickTimes::distance(DBLCLICK_DISTANCE_THRESHOLD),
            ) && at.saturating_duration_since(last.clicked_at) <= ClickTimes::double()
        });
        if is_double {
            // Reset — next click starts fresh
            events.push(click(EventKind::DblClick, clicks.dbl_click));
        } else {
            self.click_states.insert(
                key,
                ClickState {
                    clicked_at: at,
                    client_x: pointer.client_x,
                    client_y: pointer.client_y,
                },
            );
        }
        events
    }

    /// Send a pointer's events only to `target` from now on.
    fn capture(&mut self, pointer: i64, target: String) {
        if self.capture_state.get(pointer).as_ref() == Some(&target) {
            return;
        }
        self.release_capture(pointer);
        self.capture_state.insert(pointer, target.clone());
        self.emit(
            &EventKind::GotPointerCapture,
            &target,
            &[Prop::val("pointer-id", pointer.to_string())],
        );
    }

    /// Release pointer capture for a given pointer ID.
    fn release_capture(&mut self, pointer_id: i64) {
        let dragged = self.drags.remove(&pointer_id);
        if let Some(target_id) = self.capture_state.remove_and_get(pointer_id)
            && dragged.as_ref() != Some(&target_id)
        {
            self.emit(
                &EventKind::LostPointerCapture,
                &target_id,
                &[Prop::val("pointer-id", pointer_id.to_string())],
            );
        }
    }
}

/// Whether `new` makes `old`, which is still queued, irrelevant.
fn can_merge(old: &PointerEvent, new: &PointerEvent) -> bool {
    let ids = |e: &PointerEvent| e.spine.iter().map(|n| n.byo_id.clone()).collect::<Vec<_>>();
    let moves = |e: &PointerEvent| e.pinch.is_some_and(|p| p.phase == gesture::Phase::Move);
    (matches!(new.kind, EventKind::PointerMove | EventKind::Scroll) || moves(old) && moves(new))
        && old.kind == new.kind
        && old.for_capture == new.for_capture
        && old.pointer.movement.is_some() == new.pointer.movement.is_some()
        && old.pointer.scroll_phase == new.pointer.scroll_phase
        && old.pointer.target == new.pointer.target
        && ids(old) == ids(new)
}

/// Build wire-format props for a pointer event.
///
/// Standard mode (optimized for LLM one-shot app development):
///   x, y          — currentTarget-relative position
///   width, height — currentTarget's computed size
///   rtl           — flag: its lines begin at the right
///   target        — hit element's BYO ID
///   target-width, target-height — hit element's computed size
///   client-x, client-y — viewport-relative position
///   button        — only when >= 0 (down/up/click)
///   buttons       — only when > 0
///   mod-*         — modifier flags
///
/// Verbose mode adds:
///   pointer-id, pointer-type, primary, pressure,
///   contact-width, contact-height, tangential-pressure,
///   tilt-x, tilt-y, twist, altitude, azimuth
fn build_event_props(pointer: &PointerData, node: &SpineNode, verbose: bool) -> Vec<Prop> {
    let mut props = Vec::with_capacity(16);

    // CurrentTarget-relative position and size
    props.push(Prop::val("x", format!("{:.1}", node.local_x)));
    props.push(Prop::val("y", format!("{:.1}", node.local_y)));
    props.push(Prop::val("width", format!("{:.1}", node.width)));
    props.push(Prop::val("height", format!("{:.1}", node.height)));
    props.extend(node.lines.props());

    // Hit target info
    if !pointer.target.is_empty() {
        props.push(Prop::val("target", pointer.target.as_str()));
        props.push(Prop::val(
            "target-width",
            format!("{:.1}", pointer.target_width),
        ));
        props.push(Prop::val(
            "target-height",
            format!("{:.1}", pointer.target_height),
        ));
    }

    // Viewport-relative position
    props.push(Prop::val("client-x", format!("{:.1}", pointer.client_x)));
    props.push(Prop::val("client-y", format!("{:.1}", pointer.client_y)));

    if let Some((x, y)) = pointer.movement {
        props.push(Prop::val("movement-x", format!("{x}")));
        props.push(Prop::val("movement-y", format!("{y}")));
    }

    // Button (only for down/up/click where button >= 0)
    if pointer.button >= 0 {
        props.push(Prop::val("button", pointer.button.to_string()));
    }

    // Buttons bitmask (skip if 0)
    if pointer.buttons > 0 {
        props.push(Prop::val("buttons", pointer.buttons.to_string()));
    }

    // A mouse, unless it says something else
    let is_mouse = pointer.pointer_type == PointerType::Mouse;
    if verbose || !is_mouse {
        props.push(Prop::val("pointer-type", pointer.pointer_type.as_str()));
    }

    // Modifier flags
    if pointer.modifiers.shift {
        props.push(Prop::flag("mod-shift"));
    }
    if pointer.modifiers.ctrl {
        props.push(Prop::flag("mod-ctrl"));
    }
    if pointer.modifiers.alt {
        props.push(Prop::flag("mod-alt"));
    }
    if pointer.modifiers.meta {
        props.push(Prop::flag("mod-meta"));
    }

    if pointer.on_draggable {
        props.push(Prop::flag("on-draggable"));
    }
    if pointer.is_remote {
        props.push(Prop::flag("remote"));
    }

    // Scroll-specific props (delta + content/viewport dimensions).
    // Include when any scroll field is set (content/viewport dimensions are non-zero
    // for scroll events even when deltas are near zero during momentum tail).
    if pointer.content_width > 0.0
        || pointer.content_height > 0.0
        || pointer.scroll_delta_x.abs() > f64::EPSILON
        || pointer.scroll_delta_y.abs() > f64::EPSILON
        || pointer.scroll_phase.is_some()
    {
        // Use full precision for deltas to avoid rounding small values to 0
        props.push(Prop::val("delta-x", format!("{}", pointer.scroll_delta_x)));
        props.push(Prop::val("delta-y", format!("{}", pointer.scroll_delta_y)));
        if let Some(phase) = pointer.scroll_phase {
            props.push(Prop::val("phase", phase.as_str()));
        }
        props.push(Prop::val(
            "content-width",
            format!("{:.1}", pointer.content_width),
        ));
        props.push(Prop::val(
            "content-height",
            format!("{:.1}", pointer.content_height),
        ));
        props.push(Prop::val(
            "viewport-width",
            format!("{:.1}", pointer.viewport_width),
        ));
        props.push(Prop::val(
            "viewport-height",
            format!("{:.1}", pointer.viewport_height),
        ));
        props.push(Prop::val("scroll-x", format!("{:.1}", pointer.scroll_x)));
        props.push(Prop::val("scroll-y", format!("{:.1}", pointer.scroll_y)));
        props.push(Prop::val(
            "scroll-overflow-x",
            format!("{:.1}", pointer.scroll_overflow_x),
        ));
        props.push(Prop::val(
            "scroll-overflow-y",
            format!("{:.1}", pointer.scroll_overflow_y),
        ));
    }

    // Verbose: all pointer spec properties
    if verbose {
        props.push(Prop::val("pointer-id", pointer.pointer_id.to_string()));
        if pointer.primary {
            props.push(Prop::flag("primary"));
        }
        props.push(Prop::val("pressure", format!("{:.2}", pointer.pressure)));
        props.push(Prop::val(
            "contact-width",
            format!("{:.1}", pointer.contact_width),
        ));
        props.push(Prop::val(
            "contact-height",
            format!("{:.1}", pointer.contact_height),
        ));
        props.push(Prop::val(
            "tangential-pressure",
            format!("{:.2}", pointer.tangential_pressure),
        ));
        props.push(Prop::val("tilt-x", pointer.tilt_x.to_string()));
        props.push(Prop::val("tilt-y", pointer.tilt_y.to_string()));
        props.push(Prop::val("twist", pointer.twist.to_string()));
        props.push(Prop::val("altitude", format!("{:.4}", pointer.altitude)));
        props.push(Prop::val("azimuth", format!("{:.4}", pointer.azimuth)));
    } else {
        // Non-verbose: only emit pressure if non-default
        if pointer.pressure.abs() > f32::EPSILON {
            props.push(Prop::val("pressure", format!("{:.2}", pointer.pressure)));
        }
    }

    props
}

// ---------------------------------------------------------------------------
// Public API: spawn the engine thread
// ---------------------------------------------------------------------------

/// Spawn the propagation engine thread and return a handle.
///
/// - `emitter`: shared stdout emitter for writing events
/// - `capture_state`: shared capture state for ECS systems to read
/// - `on_key_done`: called when a key event has been delivered
pub fn spawn_engine(
    emitter: StdoutEmitter,
    capture_state: CaptureState,
    on_key_done: impl Fn(KeyDone) + Send + 'static,
) -> EngineHandle {
    let (tx, rx) = tracked_channel::<EngineInput>("events", 256, 128);
    let drag_answers = DragAnswers::default();
    let answers = drag_answers.clone();

    std::thread::Builder::new()
        .name("byo-propagation".into())
        .spawn(move || {
            info!("propagation engine started");
            let mut engine = Engine::new(emitter, capture_state, Box::new(on_key_done));
            engine.drag_answers = answers;

            loop {
                // Block indefinitely when idle; use timeout only when
                // ACKs are outstanding (need periodic timeout checks).
                let input = if engine.is_waiting() {
                    rx.recv_timeout(Duration::from_millis(50))
                } else {
                    rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
                };
                match input {
                    Ok(input) => engine.handle(input),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => {
                        debug!("propagation engine channel disconnected");
                        break;
                    }
                }
                engine.check_timeouts(Instant::now());
            }
        })
        .expect("failed to spawn propagation engine thread");

    EngineHandle { tx, drag_answers }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Test {
        engine: Engine,
        output: Arc<Mutex<Vec<u8>>>,
        done: std::sync::mpsc::Receiver<KeyDone>,
    }

    fn node(id: &str) -> SpineNode {
        SpineNode::direct(id.into(), 0.0, 0.0, 10.0, 10.0)
    }

    fn event(kind: EventKind, spine: &[&str]) -> PointerEvent {
        let mut pointer = PointerData::mouse(5.0, 5.0, true);
        if matches!(kind, EventKind::PointerDown | EventKind::PointerUp) {
            pointer.button = 0;
        }
        pointer.buttons = u16::from(kind == EventKind::PointerDown);
        let mut event = PointerEvent::new(kind, pointer, spine.iter().map(|i| node(i)).collect());
        event.path = vec!["a:root".into(), "a:b".into()];
        event
    }

    fn release(spine: &[&str], click: &[&str]) -> PointerEvent {
        PointerEvent {
            clicks: Some(Box::new(ClickSpines {
                click: click.iter().map(|i| node(i)).collect(),
                ..default()
            })),
            ..event(EventKind::PointerUp, spine)
        }
    }

    impl Test {
        fn new() -> Self {
            let (emitter, output) = StdoutEmitter::to_buffer();
            let (tx, done) = std::sync::mpsc::channel();
            let on_key_done = Box::new(move |d| tx.send(d).unwrap());
            Self {
                engine: Engine::new(emitter, CaptureState::default(), on_key_done),
                output,
                done,
            }
        }
        /// Press or release A, with an input method.
        fn key(&mut self, kind: EventKind, seat: &str) {
            self.key_with(kind, seat, Vec::new());
        }
        /// It is still held.
        fn repeat(&mut self, seat: &str) {
            self.key_with(EventKind::KeyDown, seat, vec![Prop::flag("repeat")]);
        }
        fn key_with(&mut self, kind: EventKind, seat: &str, props: Vec<Prop>) {
            let ime = SpineNode {
                phase: Phase::Capture,
                ..node("ime:i")
            };
            self.engine.handle(EngineInput::Key(KeyEvent {
                text: (kind == EventKind::KeyDown).then(|| (vec![node("a:b")], "a".into())),
                kind,
                seat: seat.into(),
                props,
                spine: vec![ime, node("a:root"), node("a:b")],
                imes: vec!["ime:i".into()],
                key: Some(("k".into(), "KeyA".into())),
                report: true,
            }));
        }
        fn pointer(&mut self, event: PointerEvent) {
            self.engine.handle(EngineInput::Pointer(event));
        }
        fn ack(&mut self, kind: EventKind, seq: u64, handled: bool, capture: bool) {
            self.engine.handle(EngineInput::Ack(Ack {
                kind,
                seq,
                handled,
                capture,
                action: None,
            }));
        }
        fn time_out(&mut self) {
            self.engine.check_timeouts(Instant::now() + ACK_TIMEOUT * 2);
        }
        /// Events sent since the last call, as "kind seq id".
        fn sent(&mut self) -> Vec<String> {
            let output = std::mem::take(&mut *self.output.lock().unwrap());
            let output = String::from_utf8(output).unwrap();
            let events = output.split("\x1b_B").skip(1);
            events
                .map(|e| {
                    let words: Vec<&str> = e.split_whitespace().take(3).collect();
                    words.join(" ").trim_start_matches('!').to_owned()
                })
                .collect()
        }
    }

    #[test]
    fn click_without_pointer_events() {
        let mut t = Test::new();
        t.pointer(event(EventKind::PointerDown, &[]));
        t.pointer(release(&[], &["a:b"]));
        assert_eq!(t.sent(), ["click 0 a:b"]);
    }

    #[test]
    fn slow_ack_still_clicks() {
        let mut t = Test::new();
        t.pointer(event(EventKind::PointerDown, &["a:b"]));
        std::thread::sleep(Duration::from_millis(5));
        t.pointer(release(&["a:b"], &["a:b"]));
        assert_eq!(t.sent(), ["pointerdown 0 a:b"]);
        // The app takes longer than a click may.
        for press in t.engine.presses.values_mut().flat_map(|p| p.values_mut()) {
            press.pressed_at += Duration::from_millis(1);
        }
        t.ack(EventKind::PointerDown, 0, true, false);
        assert_eq!(t.sent(), ["pointerup 0 a:b"]);
        t.ack(EventKind::PointerUp, 0, true, false);
        assert_eq!(t.sent(), ["click 0 a:b"]);
    }

    #[test]
    fn only_fingers_have_to_be_quick() {
        for (kind, clicks) in [(PointerType::Mouse, 1), (PointerType::Touch, 0)] {
            let mut t = Test::new();
            let mut down = event(EventKind::PointerDown, &[]);
            let mut up = release(&[], &["a:b"]);
            (down.pointer.pointer_type, up.pointer.pointer_type) = (kind, kind);
            up.at = down.at + CLICK_TIME_THRESHOLD * 2;
            t.pointer(down);
            t.pointer(up);
            assert_eq!(t.sent().len(), clicks, "{kind:?}");
        }
    }

    #[test]
    fn click_is_on_common_ancestor() {
        let mut t = Test::new();
        t.pointer(event(EventKind::PointerDown, &[]));
        let mut up = release(&[], &["a:root", "a:c"]);
        up.path = vec!["a:root".into(), "a:c".into()];
        t.pointer(up);
        assert_eq!(t.sent(), ["click 0 a:root"]);
    }

    #[test]
    fn events_wait_for_their_turn_and_moves_merge() {
        let mut t = Test::new();
        t.pointer(event(EventKind::PointerDown, &["a:b"]));
        for x in [1.0, 2.0, 3.0] {
            let mut e = event(EventKind::PointerMove, &["a:b"]);
            e.pointer.client_x = x;
            t.pointer(e);
        }
        t.pointer(event(EventKind::PointerLeave, &["a:b"]));
        assert_eq!(t.sent(), ["pointerdown 0 a:b"]);
        // Scrolling goes on meanwhile.
        t.pointer(event(EventKind::Scroll, &["a:s"]));
        assert_eq!(t.sent(), ["scroll 0 a:s"]);
        t.ack(EventKind::PointerDown, 0, true, false);
        assert_eq!(t.sent(), ["pointermove 0 a:b"]);
        t.ack(EventKind::PointerMove, 0, true, false);
        assert_eq!(t.sent(), ["pointerleave 0 a:b"]);
    }

    #[test]
    fn ack_from_passive_subscriber_is_ignored() {
        let mut t = Test::new();
        let mut e = event(EventKind::PointerDown, &["a:root", "a:b"]);
        e.spine[1].passive = true;
        t.pointer(e);
        assert_eq!(t.sent(), ["pointerdown 0 a:b", "pointerdown 1 a:root"]);
        t.ack(EventKind::PointerDown, 0, true, true);
        assert!(t.engine.capture_state.is_empty());
        assert!(t.engine.is_waiting());
        t.ack(EventKind::PointerDown, 1, true, true);
        assert_eq!(t.engine.capture_state.get(1).unwrap(), "a:root");
    }

    #[test]
    fn captures_can_be_taken_over() {
        let mut t = Test::new();
        let take = || EngineInput::Capture {
            byo_id: "wm:frame".into(),
            pointer: None,
        };
        // There is nothing to take.
        t.engine.handle(take());
        assert!(t.engine.capture_state.is_empty());
        t.pointer(event(EventKind::PointerDown, &["a:b"]));
        t.ack(EventKind::PointerDown, 0, true, true);
        t.sent();
        t.engine.handle(take());
        assert_eq!(
            t.sent(),
            ["lostpointercapture 0 a:b", "gotpointercapture 1 wm:frame"]
        );
    }

    #[test]
    fn capture_ends_with_the_last_button() {
        let mut t = Test::new();
        t.pointer(event(EventKind::PointerDown, &["a:b"]));
        // The release is there before the ACK that asks for the capture.
        t.pointer(release(&[], &[]));
        t.ack(EventKind::PointerDown, 0, true, true);
        assert_eq!(
            t.sent(),
            [
                "pointerdown 0 a:b",
                "gotpointercapture 0 a:b",
                "pointerup 0 a:b"
            ]
        );
        t.ack(EventKind::PointerUp, 0, true, true);
        assert_eq!(t.sent(), ["lostpointercapture 0 a:b"]);
        assert!(t.engine.capture_state.is_empty());

        // Without a button there is nothing to capture, and leftovers of the
        // last capture mean nothing.
        t.pointer(event(EventKind::PointerMove, &["a:b"]));
        t.ack(EventKind::PointerMove, 0, true, true);
        assert!(t.engine.capture_state.is_empty());
        t.sent();
        t.pointer(PointerEvent {
            for_capture: true,
            ..release(&["a:b"], &["a:b"])
        });
        assert_eq!(t.sent(), [""; 0]);
    }

    #[test]
    fn destroyed_target_is_not_waited_for() {
        let mut t = Test::new();
        t.pointer(event(EventKind::PointerDown, &["a:root", "a:b"]));
        t.pointer(event(EventKind::PointerMove, &["a:b"]));
        t.ack(EventKind::PointerDown, 0, false, true);
        t.sent();
        t.engine.handle(EngineInput::EntityDestroyed {
            byo_id: "a:b".into(),
        });
        assert_eq!(t.sent(), ["lostpointercapture 0 a:b"]);
        t.ack(EventKind::PointerDown, 1, true, false);
        assert_eq!(t.sent(), [""; 0]);
        assert!(!t.engine.is_waiting());
    }

    #[test]
    fn hung_client_is_waited_for_once() {
        let mut t = Test::new();
        t.pointer(event(EventKind::PointerMove, &["ok:x", "hung:x"]));
        t.time_out();
        t.ack(EventKind::PointerMove, 1, false, false);
        assert_eq!(t.sent(), ["pointermove 0 hung:x", "pointermove 1 ok:x"]);
        t.pointer(event(EventKind::PointerMove, &["ok:x", "hung:x"]));
        assert_eq!(t.sent(), ["pointermove 2 hung:x", "pointermove 3 ok:x"]);
        t.ack(EventKind::PointerMove, 3, false, false);
        // It is back.
        t.ack(EventKind::PointerMove, 0, true, false);
        t.pointer(event(EventKind::PointerMove, &["ok:x", "hung:x"]));
        assert_eq!(t.sent(), ["pointermove 4 hung:x"]);
    }

    #[test]
    fn double_click() {
        let mut t = Test::new();
        for _ in 0..2 {
            t.pointer(event(EventKind::PointerDown, &[]));
            let mut up = release(&[], &[]);
            up.clicks.as_mut().unwrap().dbl_click = vec![node("a:b")];
            t.pointer(up);
        }
        assert_eq!(t.sent(), ["dblclick 0 a:b"]);
    }

    #[test]
    fn keys_insert_text_unless_handled() {
        use EventKind::{KeyDown, KeyUp, TextInput};
        let mut t = Test::new();
        t.key(KeyDown, "s");
        assert_eq!(t.sent(), ["keydown 0 ime:i"]);
        t.ack(KeyDown, 0, false, false);
        t.ack(KeyDown, 1, false, false);
        t.ack(KeyDown, 2, false, false);
        assert_eq!(
            t.sent(),
            ["keydown 1 a:b", "keydown 2 a:root", "textinput 0 a:b"]
        );
        // The seat goes on once the text has arrived, too.
        assert!(t.done.try_recv().is_err());
        t.ack(TextInput, 0, true, false);
        assert!(t.done.try_recv().unwrap().handled);

        t.key(KeyUp, "s");
        t.ack(KeyUp, 0, false, false);
        t.ack(KeyUp, 1, true, false);
        assert_eq!(t.sent(), ["keyup 0 ime:i", "keyup 1 a:b"]);
        assert!(t.done.try_recv().unwrap().handled);
    }

    #[test]
    fn input_methods_get_the_release_of_what_they_took() {
        use EventKind::{KeyDown, KeyUp};
        let mut t = Test::new();
        t.key(KeyDown, "s");
        t.ack(KeyDown, 0, true, false);
        t.key(KeyUp, "s");
        t.ack(KeyUp, 0, false, false);
        assert_eq!(t.sent(), ["keydown 0 ime:i", "keyup 0 ime:i"]);
        assert_eq!(t.done.try_iter().count(), 2);
    }

    #[test]
    fn keys_that_an_input_method_takes_later_are_released() {
        use EventKind::{KeyDown, KeyUp};
        let mut t = Test::new();
        t.key(KeyDown, "s");
        t.ack(KeyDown, 0, false, false);
        t.ack(KeyDown, 1, true, false);
        assert_eq!(t.sent(), ["keydown 0 ime:i", "keydown 1 a:b"]);
        // It is still held, and now the input method wants it.
        t.repeat("s");
        t.ack(KeyDown, 2, true, false);
        assert_eq!(t.sent(), ["keydown 2 ime:i", "keyup 0 a:b"]);
        t.ack(KeyUp, 0, true, false);
        t.repeat("s");
        t.ack(KeyDown, 3, true, false);
        t.key(KeyUp, "s");
        assert_eq!(t.sent(), ["keydown 3 ime:i", "keyup 1 ime:i"]);
        t.ack(KeyUp, 1, true, false);
        assert_eq!(t.done.try_iter().count(), 4);
    }

    #[test]
    fn seats_do_not_wait_for_each_other() {
        let mut t = Test::new();
        t.key(EventKind::KeyDown, "one");
        t.key(EventKind::KeyUp, "one");
        t.key(EventKind::KeyDown, "two");
        assert_eq!(t.sent(), ["keydown 0 ime:i", "keydown 1 ime:i"]);
        t.ack(EventKind::KeyDown, 1, true, false);
        assert_eq!(t.done.try_recv().unwrap().seat, "two");
    }

    #[test]
    fn typing_survives_an_input_method_that_crashes() {
        let mut t = Test::new();
        t.key(EventKind::KeyDown, "s");
        t.engine.handle(EngineInput::EntityDestroyed {
            byo_id: "ime:i".into(),
        });
        assert_eq!(t.sent(), ["keydown 0 ime:i", "keydown 1 a:b"]);
    }
}
