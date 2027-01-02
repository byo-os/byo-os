//! Seats: who has the focus, and where keys go.
//!
//! A seat is a person, with their keyboards and pointers. Each has its own focus,
//! which has nothing to do with that of others, or with what is on top. See
//! `INPUT.md`.
//!
//! Keys of a seat are delivered one at a time: what one of them does, such as
//! moving the focus, decides where the next goes. [`run_seats`] sends a key to the
//! engine, which takes it through its spine, and goes on once that is done.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use bevy::ecs::message::MessageCursor;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode, KeyboardFocusLost, KeyboardInput};
use bevy::prelude::*;
use bevy::ui::{OverflowAxis, ScrollPosition, UiGlobalTransform};
use byo::FromProps;
use byo::protocol::{EventKind, MessageKind, Prop};

use super::config::{EventSubscriptions, Phase};
use super::dead_keys::{self, KeyboardLayout, Press};
use serde::Serialize;

use super::engine::{Ack, EngineHandle, EngineInput, KeyDone, KeyEvent, Modifiers, SpineNode};
use super::lock::PointerLock;
use super::shortcut::{self, ShortcutProps, Which};
use super::toward::{self, Around, Candidate, Step, Way};
use crate::access::grabs::{Held, Pressed, key_grabs};
use crate::access::keys::{Keyboard, Passed};
use crate::access::pointers::MouseKeys;
use crate::events::drag::Drags;
use crate::id_map::IdMap;
use crate::idle::Idle;
use crate::io::{Overtaking, Received, StdoutEmitter};
use crate::locked::{Locked, is_usable};
use crate::props::types::Focusable;
use crate::props::view::ViewProps;
use crate::render::skip::wake_after;
use crate::screens::{Screen, Screens};
use crate::scroll_message::{Reveal, ScrollMessage};
use crate::style::theme::Made;
use crate::tree::ByoNode;
use crate::wake::Waker;
use byo::screens::Place;

/// Local IDs of the objects that the compositor makes.
pub const SEAT: &str = "seat";
/// The button of a controller that brings a keyboard, if the focus is somewhere one can type
const TYPES: &str = "GamepadNorth";
pub const KEYBOARD: &str = "keyboard";
pub const POINTER: &str = "pointer";

/// What is that far in front are panels, docks and so on, see `WINDOWS.md`.
const PANELS: i32 = 500_000;

/// How long an update can take longer to deliver more than one key: a quarter of what the
/// last one took, within these limits.
const PATIENCE: [Duration; 2] = [Duration::from_millis(3), Duration::from_millis(50)];

/// Props of a `seat` itself
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct SeatProps {
    /// Input methods have nothing to do with it, as what is typed there is what was meant already.
    pub no_ime: bool,
}

/// Props of what belongs to a seat: a `keyboard`, `pointer` or `ime`.
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct SeatMember {
    /// Without one, devices belong to the compositor's seat, and input methods to
    /// all.
    pub seat: Option<String>,
    pub disabled: bool,
    /// For an `ime`: it is a keyboard on the screen, which has to know about fields for passwords, too, but gets no
    /// keys for them.
    pub on_screen: bool,
    /// For a `keyboard`: it is that of someone at another device. It does nothing while the screen is locked, nor for what
    /// only people here may press.
    pub remote: bool,
    /// For a `keyboard`: it is the cross of a controller. What its arrows do if nobody handles them is going to what is closest in
    /// that direction.
    pub directional: bool,
    /// For a `keyboard`, and the `pointer` of a guest: what it can do something in, as the IDs of views. Everything
    /// else isn't there for it.
    pub within: Option<String>,
    /// The same for what it can do nothing in. This counts more.
    pub without: Option<String>,
}

/// What `within` and `without` of a device lead to
#[derive(Debug, Default, PartialEq)]
pub struct Limits {
    within: Option<Vec<Entity>>,
    without: Vec<Entity>,
}

impl Limits {
    /// `id` is that of the device.
    pub fn of(id: &str, member: &SeatMember, ids: &IdMap) -> Self {
        let find = |names: &str| {
            let names = names.split_whitespace();
            let found = names.filter_map(|name| ids.get_entity(&relative_to(id, name)));
            found.collect::<Vec<_>>()
        };
        Self {
            // Those that are gone leave nothing that it may do.
            within: member.within.as_deref().map(find),
            without: member.without.as_deref().map(find).unwrap_or_default(),
        }
    }

    /// Whether there is nothing that it can't reach
    pub fn is_none(&self) -> bool {
        self.within.is_none() && self.without.is_empty()
    }

    /// `path` is an object, and all that it is in.
    pub fn allow(&self, path: impl Iterator<Item = Entity>) -> bool {
        let mut is_in = self.within.is_none();
        for entity in path {
            if self.without.contains(&entity) {
                return false;
            }
            is_in |= self.within.as_ref().is_some_and(|w| w.contains(&entity));
        }
        is_in
    }
}

/// What the compositor has to know of the `key-bindings` object.
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct KeyBindingsProps {
    /// Tab goes to buttons and other controls, too, not only to text fields and lists.
    pub keyboard_navigation: bool,
}

/// Something that happens to a seat.
#[derive(Message, Clone)]
pub enum SeatInput {
    /// A message from another client.
    Message {
        kind: MessageKind,
        target: String,
        props: Vec<Prop>,
    },
    /// The compositor's pointer pressed an object.
    Press(Entity),
    /// The same with a finger.
    Touch(Entity),
    /// The pointer of someone else did, who has this seat.
    Guest(Entity, String),
    /// There is a new object with the `autofocus` prop.
    Autofocus {
        id: String,
        /// Only for these, separated by spaces. Empty for the compositor's own.
        seats: String,
    },
    /// An answer to an event, which has to wait for the messages before it.
    Ack(Ack),
}

/// Something that waits for the keys before it.
#[derive(Debug)]
enum Queued {
    Key(KeyInput),
    Focus(String),
}

#[derive(Debug, Clone, Default)]
struct KeyInput {
    down: bool,
    repeat: bool,
    keyboard: String,
    /// What it means in the layout of the keyboard, as in the W3C's `key`.
    key: String,
    /// Which key it is, as in the W3C's `code`.
    code: String,
    text: Option<String>,
    modifiers: Modifiers,
    /// It is an accent that waits for the next one.
    accent: Option<Accent>,
    /// Nobody has released it, but the window doesn't have the focus any more.
    is_lost: bool,
    is_remote: bool,
    /// It is from a controller, which has no Tab key or mouse, see [`toward`].
    is_directional: bool,
    /// It only sticks for the next key, so it isn't a shortcut by itself.
    is_sticking: bool,
}

/// An accent that waits for its letter
#[derive(Debug, Clone)]
struct Accent {
    /// As the layout calls it
    waiting: u32,
    /// How it looks alone
    text: String,
    code: String,
}

/// An object that has the focus. Those above it in the stack got theirs without
/// taking it away.
#[derive(Debug)]
struct Focus {
    target: String,
    /// The `focus-over` object that it is in.
    scope: Option<String>,
    /// Text that an input method hasn't finished yet.
    composing: String,
    /// It is an accent, and no input method knows about it.
    accent: Option<Accent>,
    /// Input methods that know about it.
    imes: Vec<String>,
}

#[derive(Debug)]
struct Alone {
    code: String,
    since: Duration,
    /// The same one was pressed right before.
    is_second: bool,
}

/// How much later a modifier can be pressed again to count as pressed twice
const TWICE: Duration = Duration::from_millis(500);

#[derive(Debug, Default)]
struct Seat {
    /// Keys go to the last.
    focus: Vec<Focus>,
    queue: VecDeque<Queued>,
    /// The key that is being delivered.
    current: Option<KeyInput>,
    /// Keys whose press was a shortcut, by keyboard and code. Nobody else hears of them.
    taken: HashSet<(String, String)>,
    /// Those that are down on keyboards of others, which can go away before they are released
    down: HashMap<(String, String), KeyInput>,
    /// A modifier that is a shortcut by itself, if nothing else happens until it is released.
    tapped: Option<(String, Entity)>,
    /// A modifier that is down, as long as nothing else was pressed with it.
    alone: Option<Alone>,
    /// One that was pressed and released like that, and when it was pressed.
    last_tap: Option<(String, Duration)>,
    /// Shortcuts that want to know when their modifiers are released.
    held: Vec<Entity>,
    /// The last thing that someone did here was with a finger, not with a mouse or the keyboard of the window.
    is_touched: bool,
    /// Someone has touched or pressed anything since it is there.
    is_used: bool,
    /// The last key was from a controller.
    is_directed: bool,
    /// What arrows of a controller are for now, as someone has pressed Enter on it, see `focus-enter`
    entered: Option<String>,
    /// The last key was an accent, so the system may think that the next one belongs to it.
    had_accent: bool,
}

#[derive(Resource)]
pub struct Seats {
    /// The name that the orchestrator knows the compositor by.
    client: String,
    seats: HashMap<String, Seat>,
    done: Mutex<Receiver<KeyDone>>,
    /// Modifiers that are down on the window's keyboard.
    modifiers: HashSet<KeyCode>,
    /// What someone has set for that, see `access/keys.rs`
    access: Keyboard,
    /// What of it is held for those who get keys before everyone else
    grabbed: Held,
    /// As the engine knows it.
    pointer_seat: Option<String>,
    /// Keys that nobody had a use for, see [`Self::take_left`]
    left: Vec<KeyLeft>,
    /// Who wants to know when all keys of a keyboard have got to what they are for
    typing: Vec<(String, u64)>,
}

/// A key that nobody had a use for
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KeyLeft {
    pub key: String,
    pub code: String,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
    pub repeat: bool,
}

/// If nobody takes them, only so many are kept.
const MOST_LEFT: usize = 16;

impl Seats {
    pub fn new(client: String, done: Receiver<KeyDone>) -> Self {
        Self {
            client,
            seats: HashMap::new(),
            done: Mutex::new(done),
            modifiers: HashSet::new(),
            access: Keyboard::default(),
            grabbed: Held::default(),
            pointer_seat: None,
            left: Vec::new(),
            typing: Vec::new(),
        }
    }

    /// Answer `?typed` once nothing that was typed on a keyboard is on its way any more.
    pub fn tell_when_typed(&mut self, keyboard: String, seq: u64) {
        self.typing.push((keyboard, seq));
    }

    /// Keys that nobody had a use for, so the system can have them, or the widget that has the focus
    pub fn take_left(&mut self) -> Vec<KeyLeft> {
        std::mem::take(&mut self.left)
    }

    /// Whether an object has the focus of any seat
    pub fn has_focus(&self, id: &str) -> bool {
        let mut seats = self.seats.values();
        seats.any(|seat| seat.focus.last().is_some_and(|f| f.target == id))
    }

    /// What has the focus while someone goes from one thing to the next with a controller, for each seat where that is so
    pub fn directed(&self) -> impl Iterator<Item = (&str, &str)> {
        let all = self.seats.iter().filter(|(_, s)| s.is_directed);
        all.filter_map(|(name, s)| s.focus.last().map(|f| (&**name, &*f.target)))
    }

    /// Whether the arrows of a controller are for what has the focus, instead of going on to what is next
    pub fn is_entered(&self, seat: &str) -> bool {
        let entered = self.seats.get(seat).and_then(|s| s.entered.as_deref());
        entered.is_some() && entered == self.focus_of(seat)
    }

    /// What has the focus of a seat
    pub fn focus_of(&self, seat: &str) -> Option<&str> {
        Some(&self.seats.get(seat)?.focus.last()?.target)
    }

    /// What has the focus of whoever uses the pointer.
    pub fn pointer_focus(&self) -> Option<&str> {
        let seat = self.seats.get(self.pointer_seat.as_ref()?)?;
        Some(&seat.focus.last()?.target)
    }

    /// The seat of whoever uses the pointer.
    pub fn pointer_seat(&self) -> Option<&str> {
        self.pointer_seat.as_deref().filter(|s| !s.is_empty())
    }

    /// Someone with a controller moves the pointer now, so nothing has to show where the focus is.
    pub fn use_pointer(&mut self, seat: &str) {
        if let Some(seat) = self.seats.get_mut(seat) {
            seat.is_directed = false;
        }
    }

    /// What is held on the keyboards that others have made for a seat
    pub fn modifiers_of(&self, seat: &str) -> Modifiers {
        let seat = self.seats.get(seat);
        let has = |name: &str| seat.is_some_and(|s| s.down.values().any(|key| key.key == name));
        Modifiers {
            shift: has("Shift"),
            ctrl: has("Control"),
            alt: has("Alt"),
            meta: has("Meta"),
        }
    }

    /// Whether someone with such a keyboard has pressed Escape while they were dragging something
    pub fn is_escaping(&self, seat: &str) -> bool {
        self.seats.get(seat).is_some_and(|s| {
            let mut down = s.down.iter();
            down.any(|(held, key)| key.key == "Escape" && s.taken.contains(held))
        })
    }

    pub fn own(&self, id: &str) -> String {
        format!("{}:{id}", self.client)
    }

    /// The name of a seat in a request, which leaves out the compositor's own.
    pub fn full_name(&self, id: &str) -> String {
        match id.contains(':') {
            true => id.to_owned(),
            false => self.own(id),
        }
    }
}

/// The name that the orchestrator gave this process.
pub fn client_name() -> String {
    std::env::var("BYO_CLIENT").unwrap_or_else(|_| "compositor".into())
}

/// Where [`run_seats`] left off.
#[derive(Default)]
pub struct Cursors {
    inputs: MessageCursor<SeatInput>,
    keys: MessageCursor<KeyboardInput>,
    lost: MessageCursor<KeyboardFocusLost>,
}

pub fn run_seats(world: &mut World, mut cursors: Local<Cursors>) {
    let inputs = world.resource::<Messages<SeatInput>>();
    let inputs: Vec<SeatInput> = cursors.inputs.read(inputs).cloned().collect();
    let keys = world.resource::<Messages<KeyboardInput>>();
    let keys: Vec<KeyboardInput> = cursors.keys.read(keys).cloned().collect();
    // All that is down is released together with this.
    let lost = world.get_resource::<Messages<KeyboardFocusLost>>();
    let is_lost = lost.is_some_and(|lost| cursors.lost.read(lost).count() > 0);

    world.resource_scope(|world, mut seats: Mut<Seats>| {
        let mut run = Run {
            world,
            seats: &mut seats,
            used: Vec::new(),
            revealed: Vec::new(),
            scrolled: Vec::new(),
        };
        run.update_pointer_seat();
        run.forget_what_is_gone();
        for input in inputs {
            run.input(input);
        }
        run.window_keys(keys, is_lost);
        run.finish_keys();
        run.start_keys();
        run.finish_quickly();
        run.update_imes();
        run.tell_typed();
        let Run {
            used,
            revealed,
            scrolled,
            ..
        } = run;
        if let Some(mut idle) = world.get_resource_mut::<Idle>() {
            used.iter().for_each(|seat| idle.note(seat));
        }
        if let Some(mut messages) = world.get_resource_mut::<Messages<Reveal>>() {
            for id in revealed {
                messages.write(Reveal(id, None));
            }
        }
        if let Some(mut messages) = world.get_resource_mut::<Messages<ScrollMessage>>() {
            for (target, by) in scrolled {
                let (dx, dy) = by.into();
                messages.write(ScrollMessage::ScrollBy { target, dx, dy });
            }
        }
    });
    if let Some(overtaking) = world.get_resource::<Overtaking>().cloned() {
        overtaking.catch_up(&mut world.resource_mut::<Received>());
    }
}

struct Run<'a> {
    world: &'a World,
    seats: &'a mut Seats,
    /// Those that got keys.
    used: Vec<String>,
    /// What got the focus from a key, and has to be seen
    revealed: Vec<String>,
    /// What is scrolled as there is nothing else to go to, and how far
    scrolled: Vec<(String, Vec2)>,
}

fn prop<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.as_ref()),
        _ => None,
    })
}

fn has_flag(props: &[Prop], name: &str) -> bool {
    props.iter().any(|p| match p {
        Prop::Boolean { key } => key == name,
        Prop::Value { key, value } => key == name && value == "true",
        _ => false,
    })
}

/// `id` as an object of `owner`'s client means it.
pub fn relative_to(owner: &str, id: &str) -> String {
    match owner.split_once(':') {
        Some((client, _)) if !id.contains(':') => format!("{client}:{id}"),
        _ => id.to_owned(),
    }
}

impl Run<'_> {
    // -- objects -------------------------------------------------------------

    fn entity(&self, id: &str) -> Option<Entity> {
        self.world.resource::<IdMap>().get_entity(id)
    }

    fn node(&self, entity: Entity) -> Option<&ByoNode> {
        self.world.get::<ByoNode>(entity)
    }

    fn id(&self, entity: Entity) -> Option<&str> {
        self.node(entity)?.id.as_deref()
    }

    fn is_a(&self, id: &str, kind: &str) -> bool {
        let node = self.entity(id).and_then(|e| self.node(e));
        node.is_some_and(|n| n.kind == kind)
    }

    /// An object and all it is in, innermost first.
    fn path(&self, entity: Entity) -> impl Iterator<Item = Entity> + '_ {
        std::iter::successors(Some(entity), |e| {
            let parent = self.node(*e).and_then(|n| n.parent);
            // Not everything is an object, e.g. the rows of a tty.
            parent.or_else(|| match self.node(*e) {
                Some(_) => None,
                None => self.world.get::<ChildOf>(*e).map(|c| c.parent()),
            })
        })
    }

    /// It isn't behind a lock.
    fn is_usable(&self, id: &str) -> bool {
        self.entity(id).is_none_or(|e| is_usable(self.world, e))
    }

    /// Whether an object is in a view that waits for another one, see `focus-instead`.
    fn is_waiting(&self, id: &str) -> bool {
        let Some(mut views) = self.world.try_query::<(Entity, &ViewProps)>() else {
            return false;
        };
        let blocking = views.iter(self.world);
        let mut blocking = blocking
            .filter_map(|(e, v)| {
                let client = crate::events::shortcut::client_of(self.id(e)?);
                let waits = format!("{client}:{}", v.focus_instead.as_ref()?);
                Some((e, waits))
            })
            .peekable();
        if blocking.peek().is_none() {
            return false;
        }
        let path: Vec<Entity> = self
            .entity(id)
            .map_or(Vec::new(), |e| self.path(e).collect());
        blocking.any(|(e, waits)| {
            let at = path.iter().position(|p| self.id(*p) == Some(&*waits));
            at.is_some_and(|at| !path[..at].contains(&e))
        })
    }

    fn view(&self, entity: Entity) -> Option<&ViewProps> {
        self.world.get::<ViewProps>(entity)
    }

    fn scope_of(&self, entity: Entity) -> Option<Entity> {
        self.path(entity)
            .find(|e| self.view(*e).is_some_and(|v| v.focus_over))
    }

    fn send_to_engine(&self, input: EngineInput) {
        self.world.resource::<EngineHandle>().send(input);
    }

    // -- seats ---------------------------------------------------------------

    /// The seat with that name, if there is one, or the compositor's own.
    fn seat(&self, name: Option<&str>) -> Option<String> {
        let own = self.seats.own(SEAT);
        match name {
            None => Some(own),
            Some(name) if name == own || self.is_a(name, "seat") => Some(name.to_owned()),
            Some(name) => {
                warn!("there is no seat {name:?}");
                None
            }
        }
    }

    fn seat_of_device(&self, id: &str) -> Option<String> {
        let member = self
            .entity(id)
            .and_then(|e| self.world.get::<SeatMember>(e));
        if member.is_some_and(|m| m.disabled) {
            return None;
        }
        let seat = member.and_then(|m| m.seat.as_deref());
        self.seat(seat.map(|s| relative_to(id, s)).as_deref())
    }

    fn state(&mut self, seat: &str) -> &mut Seat {
        self.seats.seats.entry(seat.to_owned()).or_default()
    }

    fn update_pointer_seat(&mut self) {
        let seat = self.seat_of_device(&self.seats.own(POINTER));
        let seat = seat.unwrap_or_default();
        if self.seats.pointer_seat.as_ref() != Some(&seat) {
            self.seats.pointer_seat = Some(seat.clone());
            self.send_to_engine(EngineInput::PointerSeat(seat));
        }
    }

    fn forget_what_is_gone(&mut self) {
        let names: Vec<String> = self.seats.seats.keys().cloned().collect();
        for name in names {
            if name != self.seats.own(SEAT) && !self.is_a(&name, "seat") {
                self.unfocus(&name, 0);
                self.seats.seats.remove(&name);
                continue;
            }
            let focus = &self.seats.seats[&name].focus;
            let gone = focus.iter().position(|f| self.entity(&f.target).is_none());
            if let Some(level) = gone {
                self.unfocus(&name, level);
            }
            // A keyboard that is gone doesn't hold anything any more.
            let down = &self.seats.seats[&name].down;
            let gone = down.keys().filter(|(k, _)| !self.is_a(k, "keyboard"));
            for held in gone.cloned().collect::<Vec<_>>() {
                let state = self.state(&name);
                if let Some(key) = state.down.remove(&held) {
                    state.queue.push_back(Queued::Key(KeyInput {
                        down: false,
                        repeat: false,
                        text: None,
                        modifiers: Modifiers::default(),
                        accent: None,
                        ..key
                    }));
                }
            }
        }
    }

    // -- focus ---------------------------------------------------------------

    /// Send an event about the focus on `target`, which nobody has to answer.
    fn notify(&self, seat: &str, kind: EventKind, target: &str, ids: &[String]) {
        let spine: Vec<SpineNode> = ids
            .iter()
            .map(|id| SpineNode {
                passive: true,
                ..SpineNode::direct(id.clone(), 0.0, 0.0, 0.0, 0.0)
            })
            .collect();
        if spine.is_empty() {
            return;
        }
        let mut props = vec![Prop::val("target", target), Prop::val("seat", seat)];
        let view = self.entity(target).and_then(|e| self.view(e));
        if let Some(purpose) = view.and_then(|v| v.input_purpose.as_deref()) {
            props.push(Prop::val("purpose", purpose));
        }
        // Something below it still has the focus.
        let level = |s: &Seat| s.focus.iter().position(|f| f.target == target);
        let level = self.seats.seats.get(seat).and_then(level);
        if kind == EventKind::Focus && level.is_some_and(|l| l > 0) {
            props.push(Prop::flag("over"));
        }
        let is_touched = self.seats.seats.get(seat).is_some_and(|s| s.is_touched);
        if kind == EventKind::Focus && is_touched {
            props.push(Prop::flag("touch"));
        }
        // The compositor draws something around it, so it doesn't have to show that itself.
        let is_directed = self.seats.seats.get(seat).is_some_and(|s| s.is_directed);
        if kind == EventKind::Focus && is_directed {
            props.push(Prop::flag("directional"));
            let entered = self
                .seats
                .seats
                .get(seat)
                .and_then(|s| s.entered.as_deref());
            if entered == Some(target) {
                props.push(Prop::flag("entered"));
            }
        }
        self.send_to_engine(EngineInput::Key(KeyEvent {
            kind,
            seat: seat.to_owned(),
            props,
            spine,
            imes: Vec::new(),
            key: None,
            text: None,
            report: false,
        }));
    }

    /// Tell the object itself, if it wants to know, and then what is around it, if that wants to know with `capture`.
    /// Others around it never hear of it, as these events don't bubble.
    fn notify_target(&self, seat: &str, kind: EventKind, target: &str) {
        let Some(entity) = self.entity(target) else {
            return;
        };
        let wants = |e: &Entity| {
            let subscriptions = self.world.get::<EventSubscriptions>(*e);
            let subscription = subscriptions.and_then(|s| s.get(&kind));
            subscription.is_some_and(|s| *e == entity || s.phase.includes_capture())
        };
        let ids = self.path(entity).filter(wants);
        let mut ids: Vec<String> = ids.filter_map(|e| self.id(e).map(str::to_owned)).collect();
        ids.reverse();
        self.notify(seat, kind, target, &ids);
    }

    /// What `.focus` and `.blur` with `inside` are about: the first object in another one that the focus can go to, or the
    /// one that has it. Buttons and so on don't count.
    fn inside(&self, seat: &str, kind: &MessageKind, around: &str) -> Option<String> {
        let around = self.entity(around)?;
        if *kind != MessageKind::Focus {
            let mut stack = self.seats.seats.get(seat)?.focus.iter().rev();
            let is_inside = |f: &&Focus| {
                let entity = self.entity(&f.target);
                entity.is_some_and(|e| self.path(e).any(|p| p == around))
            };
            return stack.find(is_inside).map(|f| f.target.clone());
        }
        let mut stack = vec![around];
        while let Some(entity) = stack.pop() {
            let can = matches!(self.focusable(entity), Focusable::Yes | Focusable::Tab);
            if can && entity != around {
                return self.id(entity).map(str::to_owned);
            }
            if let Some(node) = self.node(entity) {
                let mut children = node.children.clone();
                children.sort_by_key(|c| self.node(*c).map_or(0, |n| n.order));
                stack.extend(children.into_iter().rev());
            }
        }
        None
    }

    /// Take away the focus of a level and all that are above it.
    fn unfocus(&mut self, seat: &str, level: usize) {
        while self.state(seat).focus.len() > level {
            // What was typed isn't lost.
            let top = self.state(seat).focus.len() - 1;
            self.finish_composition(seat, top);
            let Some(focus) = self.state(seat).focus.pop() else {
                return;
            };
            self.notify(seat, EventKind::Blur, &focus.target, &focus.imes);
            self.notify_target(seat, EventKind::Blur, &focus.target);
        }
    }

    /// The `focus-over` that an object is in, and the level of the stack where it would
    /// have the focus.
    fn level(&mut self, seat: &str, target: &str) -> Option<(Option<String>, usize)> {
        let entity = self.entity(target)?;
        let scope = self.scope_of(entity).and_then(|e| self.id(e));
        let scope = scope.map(str::to_owned);
        let stack = &self.state(seat).focus;
        let level = match stack.iter().position(|f| f.scope == scope) {
            Some(level) => level,
            None if scope.is_none() => 0,
            None => stack.len(),
        };
        Some((scope, level))
    }

    /// Give an object the focus. What had it loses it, unless the object is in a
    /// `focus-over` that wasn't in the stack yet.
    fn focus(&mut self, seat: &str, target: &str) {
        let Some((scope, level)) = self.level(seat, target) else {
            warn!("can't focus {target:?}, which doesn't exist");
            return;
        };
        if !self.is_usable(target) {
            debug!("can't focus {target:?} while the screen is locked");
            return;
        }
        if self.is_waiting(target) {
            debug!("can't focus {target:?}, as it waits for something else");
            return;
        }
        let stack = &self.state(seat).focus;
        if stack.get(level).is_some_and(|f| f.target == target) {
            self.unfocus(seat, level + 1);
            // Someone touches the field once more, as they want a keyboard back that they have hidden.
            if self.state(seat).is_touched {
                let mut imes = self.state(seat).focus[level].imes.clone();
                imes.retain(|i| self.is_on_screen(i));
                self.notify(seat, EventKind::Focus, target, &imes);
            }
            return;
        }
        self.unfocus(seat, level);
        self.state(seat).entered = None;
        self.state(seat).focus.push(Focus {
            target: target.to_owned(),
            scope,
            composing: String::new(),
            accent: None,
            imes: Vec::new(),
        });
        self.notify_target(seat, EventKind::Focus, target);
    }

    /// Whether Tab goes to controls such as buttons, too. Without anyone who says so, there would be
    /// no way to turn it on.
    fn navigates_controls(&self) -> bool {
        let Some(mut bindings) = self.world.try_query::<(&KeyBindingsProps, &Made)>() else {
            return true;
        };
        let last = bindings.iter(self.world).max_by_key(|(_, made)| made.0);
        last.is_none_or(|(b, _)| b.keyboard_navigation)
    }

    fn focused(&self, seat: &str) -> Option<Entity> {
        let focus = self.seats.seats.get(seat)?.focus.last()?;
        self.entity(&focus.target)
    }

    fn focusable(&self, entity: Entity) -> Focusable {
        self.view(entity).map_or(Focusable::No, |v| v.focusable)
    }

    /// Objects that keys can go to, in the order of the tree, each with the outermost `focus-group`
    /// that it is a part of. They are in the same `focus-over` or window as what has the focus.
    fn reachable(
        &self,
        focused: Option<Entity>,
        with_controls: bool,
    ) -> Vec<(Entity, Option<Entity>)> {
        let around = focused.and_then(|e| {
            self.scope_of(e).or_else(|| {
                self.path(e)
                    .find(|e| self.node(*e).is_some_and(|n| n.kind == "window"))
            })
        });
        let roots = match around {
            Some(around) => vec![around],
            None => {
                let nodes = self.world.iter_entities();
                let mut roots: Vec<Entity> = nodes
                    .filter(|e| {
                        let node = e.get::<ByoNode>();
                        node.is_some_and(|n| {
                            n.parent.is_none() && (focused.is_none() || n.kind != "window")
                        })
                    })
                    .map(|e| e.id())
                    .collect();
                roots.sort_by_key(|e| (self.node(*e).map_or(0, |n| n.order), *e));
                roots
            }
        };

        let mut order = Vec::new();
        let mut stack: Vec<_> = roots.iter().rev().map(|e| (*e, None)).collect();
        while let Some((entity, group)) = stack.pop() {
            let view = self.view(entity);
            if !roots.contains(&entity) || around.is_none() {
                let is_window = self.node(entity).is_some_and(|n| n.kind == "window");
                let other_scope = is_window && focused.is_some();
                if other_scope || view.is_some_and(|v| v.focus_over) {
                    continue;
                }
            }
            let is_there = self.is_visible(entity) && is_usable(self.world, entity);
            let has_group = view.is_some_and(|v| v.focus_group);
            match self.focusable(entity) {
                _ if !is_there => {}
                Focusable::Yes | Focusable::Tab => order.push((entity, None)),
                // What has the focus is where Tab goes on, even if it couldn't have got there.
                Focusable::Controls if with_controls || focused == Some(entity) => {
                    order.push((entity, group.filter(|_| !has_group)));
                }
                _ => {}
            }
            let group = group.or(has_group.then_some(entity));
            if let Some(node) = self.node(entity) {
                let mut children = node.children.clone();
                children.sort_by_key(|c| self.node(*c).map_or(0, |n| n.order));
                stack.extend(children.into_iter().rev().map(|c| (c, group)));
            }
        }
        order
    }

    /// Where Tab stops. Of each group, that is the one that has the focus, or else the first.
    fn tab_order(&self, focused: Option<Entity>) -> Vec<Entity> {
        let mut order: Vec<(Entity, Option<Entity>)> = Vec::new();
        for (entity, group) in self.reachable(focused, self.navigates_controls()) {
            let stop = order.iter_mut().find(|(_, g)| g.is_some() && *g == group);
            match stop {
                Some(stop) if focused == Some(entity) => stop.0 = entity,
                Some(_) => {}
                None => order.push((entity, group)),
            }
        }
        order.into_iter().map(|(entity, _)| entity).collect()
    }

    fn is_visible(&self, entity: Entity) -> bool {
        let visible = self.world.get::<InheritedVisibility>(entity);
        let size = self.world.get::<ComputedNode>(entity);
        visible.is_none_or(|v| v.get()) && size.is_none_or(|n| !n.is_empty())
    }

    fn move_focus(&mut self, seat: &str, backwards: bool) {
        let focused = self.focused(seat);
        let order = self.tab_order(focused);
        if order.is_empty() {
            return;
        }
        let current = focused.and_then(|e| order.iter().position(|o| *o == e));
        let next = match (current, backwards) {
            (Some(i), false) => (i + 1) % order.len(),
            (Some(i), true) => (i + order.len() - 1) % order.len(),
            (None, false) => 0,
            (None, true) => order.len() - 1,
        };
        self.go_to(seat, order[next]);
    }

    fn go_to(&mut self, seat: &str, entity: Entity) {
        if let Some(id) = self.id(entity).map(str::to_owned) {
            self.focus(seat, &id);
            self.revealed.push(id);
        }
    }

    /// Where something is in the window
    fn bounds(&self, entity: Entity) -> Option<Rect> {
        let node = self.world.get::<ComputedNode>(entity)?;
        let transform = self.world.get::<UiGlobalTransform>(entity)?;
        let half = node.size() / 2.0;
        let corners = [-half, half].map(|p| transform.transform_point2(p));
        Some(Rect::from_corners(corners[0], corners[1]))
    }

    /// What scrolls it, from the inside out
    fn scrolling(&self, entity: Entity) -> Vec<Around<Entity>> {
        let around = self.path(entity).skip(1);
        around.filter_map(|e| self.scrolls(e)).collect()
    }

    fn scrolls(&self, e: Entity) -> Option<Around<Entity>> {
        let (node, sizes) = (
            self.world.get::<Node>(e)?,
            self.world.get::<ComputedNode>(e)?,
        );
        let at = self.world.get::<ScrollPosition>(e)?;
        let scrolls = |axis| axis == OverflowAxis::Scroll;
        let (across, down) = (scrolls(node.overflow.x), scrolls(node.overflow.y));
        let rest = (sizes.content_size() - sizes.size()) * sizes.inverse_scale_factor;
        let of = |is_it: bool, v: f32| if is_it { v.max(0.0) } else { 0.0 };
        (across || down).then_some(())?;
        Some(Around {
            id: e,
            view: self.bounds(e)?,
            rest: [
                of(down, at.y),
                of(down, rest.y - at.y),
                of(across, at.x),
                of(across, rest.x - at.x),
            ],
        })
    }

    /// Apps often have the focus as a whole, to get keys. Those of `all` aren't something to go to, but what is in them is.
    fn containers(&self, all: &[Entity]) -> HashSet<Entity> {
        let area = |e: Entity| {
            let size = self.bounds(e).map_or(Vec2::ZERO, |b| b.size());
            size.x * size.y
        };
        let is_known: HashSet<Entity> = all.iter().copied().collect();
        let mut containers = HashSet::default();
        for inner in all {
            let is_stop = matches!(self.focusable(*inner), Focusable::Yes | Focusable::Tab);
            let root = self.path(*inner).last().unwrap_or(*inner);
            for outer in self.path(*inner).skip(1).filter(|e| is_known.contains(e)) {
                // A button in a list or a field is only a part of that.
                if is_stop || area(outer) > area(root) * 0.7 {
                    containers.insert(outer);
                }
            }
        }
        containers
    }

    /// Everything that someone with a controller can get to: also what can only be clicked, as there is no mouse
    fn directed_to(&self, focused: Option<Entity>) -> Vec<Entity> {
        let mut all: Vec<Entity> = { self.reachable(focused, true).into_iter() }
            .map(|(e, _)| e)
            .collect();
        let whole = self.containers(&all);
        all.retain(|e| !whole.contains(e));
        let known: HashSet<Entity> = all.iter().copied().collect();
        let scope = |e: Entity| {
            self.scope_of(e).or_else(|| {
                let is_window = |e: &Entity| self.node(*e).is_some_and(|n| n.kind == "window");
                self.path(e).find(is_window)
            })
        };
        let around = focused.or_else(|| all.first().copied()).and_then(scope);
        let has_known = |e: Entity| {
            let mut stack = vec![e];
            while let Some(next) = stack.pop() {
                if next != e && known.contains(&next) {
                    return true;
                }
                stack.extend(self.node(next).into_iter().flat_map(|n| &n.children));
            }
            false
        };
        for node in self.world.iter_entities() {
            let Some(events) = node.get::<EventSubscriptions>() else {
                continue;
            };
            let entity = node.id();
            let is_it = events.get(&EventKind::Click).is_some()
                && !known.contains(&entity)
                && self.focusable(entity) != Focusable::Never
                && self.view(entity).is_some()
                && scope(entity) == around
                && self.is_visible(entity)
                && is_usable(self.world, entity);
            // A part of something that has the focus as a whole isn't one of its own, nor is what closes something if one clicks next to it.
            if is_it && !self.path(entity).skip(1).any(|e| known.contains(&e)) && !has_known(entity)
            {
                all.push(entity);
            }
        }
        // Nobody would see that the whole screen has the focus, or know what to do with it.
        if all.iter().any(|e| !self.fills_screen(*e)) {
            all.retain(|e| !self.fills_screen(*e));
        }
        all
    }

    /// Whether it is as large as a screen, such as a desktop, and nothing in it shows where one is
    fn fills_screen(&self, entity: Entity) -> bool {
        let (Some(at), Some(screens)) = (self.bounds(entity), self.world.get_resource::<Screens>())
        else {
            return false;
        };
        let scale = self.world.get::<ComputedNode>(entity);
        let at = scale.map_or(at, |n| {
            let [min, max] = [at.min, at.max].map(|p| p * n.inverse_scale_factor);
            Rect::from_corners(min, max)
        });
        let fills = |screen: &Screen| {
            let Place {
                x,
                y,
                width,
                height,
                ..
            } = screen.place;
            let all = Rect::new(x as f32, y as f32, (x + width) as f32, (y + height) as f32);
            let part = all.intersect(at).size();
            part.cmpgt(all.size() * 0.9).all()
        };
        if !screens.iter().any(fills) {
            return false;
        }
        self.marked_in(entity).is_none()
    }

    /// What shows where one is in something, such as the current row of a list
    fn marked_in(&self, entity: Entity) -> Option<Entity> {
        let mut stack = vec![entity];
        while let Some(next) = stack.pop() {
            if self.view(next).is_some_and(|v| v.focus_mark && !v.hidden) {
                return Some(next);
            }
            let children = self.node(next).into_iter().flat_map(|n| &n.children);
            stack.extend(children.rev());
        }
        None
    }

    /// If a whole window has the focus, the list in it that already has a ring around its current row gets it. Otherwise, the app would
    /// have to move that row, and one couldn't leave it.
    fn focus_marked(&mut self, seat: &str) {
        let Some(whole) = self.focused(seat).filter(|e| self.is_visible(*e)) else {
            return;
        };
        let Some(mark) = self.marked_in(whole) else {
            return;
        };
        let all = self.directed_to(Some(whole));
        if all.contains(&whole) {
            return;
        }
        let list = { self.path(mark).take_while(|e| *e != whole) }.find(|e| all.contains(e));
        if let Some(id) = list.and_then(|e| self.id(e)).map(str::to_owned) {
            self.focus(seat, &id);
        }
    }

    /// Go to what is closest in a direction, or see more of what is there.
    fn go_toward(&mut self, seat: &str, way: Way) {
        let focused = self.focused(seat).filter(|e| self.is_visible(*e));
        let all = self.directed_to(focused);
        // What it is in at the top level, and whether that is a panel
        let root = |e: Entity| {
            let root = self.path(e).last().unwrap_or(e);
            let order = self.node(root).map_or(0, |n| n.order);
            (order >= PANELS, order, root)
        };
        // The window in front
        let windows = all
            .iter()
            .map(|e| root(*e))
            .filter(|(is_panel, ..)| !is_panel);
        let front = windows.max();
        // A whole app or window has the focus if nobody has chosen anything in it yet.
        let is_inside = |e: Entity, around: Entity| self.path(e).skip(1).any(|a| a == around);
        let whole = focused.filter(|f| !all.contains(f));
        if let Some(whole) = whole {
            let mut inside = all.iter().filter(|e| is_inside(**e, whole));
            if let Some(first) = inside.find(|e| self.is_seen(**e)).copied() {
                return self.go_to(seat, first);
            }
        }
        let Some((focused, from)) = focused.and_then(|e| {
            let at = self.marked_in(e).unwrap_or(e);
            Some((e, self.bounds(at)?))
        }) else {
            // The first that one sees in it. Panels can wait.
            let is_first = |e: &&Entity| Some(root(**e)) == front && self.is_seen(**e);
            let first = all.iter().find(is_first);
            if let Some(first) = first.or(all.first()).copied() {
                self.go_to(seat, first);
            }
            return;
        };
        let around = self.scrolling(focused);
        let own = root(focused);
        let candidates: Vec<Candidate<Entity>> = all
            .into_iter()
            .filter(|e| *e != focused && !self.path(*e).any(|a| a == focused))
            .filter_map(|id| {
                let theirs = root(id);
                // One doesn't get to windows behind this one.
                let is_same = theirs == own;
                if !is_same && !theirs.0 && (!own.0 || Some(theirs) != front) {
                    return None;
                }
                let mut at = self.bounds(id)?;
                let theirs = self.scrolling(id);
                let is_shared = |view: &Around<Entity>| around.iter().position(|a| a.id == view.id);
                let outside = theirs.iter().find_map(is_shared);
                // What one can't see in another view isn't there yet.
                for view in theirs.iter().take_while(|v| is_shared(v).is_none()) {
                    at = at.intersect(view.view);
                }
                (!at.is_empty()).then_some(Candidate {
                    id,
                    at,
                    outside: outside.unwrap_or(around.len() + usize::from(!is_same)),
                })
            })
            .collect();
        match toward::go(way, from, &candidates, &around) {
            Some(Step::Focus(entity)) => self.go_to(seat, entity),
            Some(Step::Scroll(entity, by)) => {
                let id = self.id(entity).map(str::to_owned);
                self.scrolled.extend(id.map(|id| (id, by)));
            }
            None => {}
        }
    }

    /// Scroll what is around the focus and has more to see there, or else the largest view in front.
    fn scroll_focused(&mut self, seat: &str, by: Vec2) {
        let has_more = |view: &Around<Entity>| {
            let [up, down, left, right] = view.rest.map(|r| r > 0.5);
            let is_across = by.x.abs() > by.y.abs();
            match is_across {
                true => (by.x < 0.0 && left) || (by.x > 0.0 && right),
                false => (by.y < 0.0 && up) || (by.y > 0.0 && down),
            }
        };
        let focused = self.focused(seat);
        let around = focused.and_then(|e| self.scrolling(e).into_iter().find(has_more));
        let largest = || {
            let order = |e| {
                let root = self.path(e).last().and_then(|r| self.node(r));
                root.map_or(0, |n| n.order)
            };
            let all = self.world.iter_entities().map(|e| e.id());
            all.filter(|e| self.view(*e).is_some() && self.is_visible(*e))
                .filter_map(|e| Some((order(e), self.scrolls(e)?)))
                .filter(|(order, view)| *order < PANELS && has_more(view))
                .max_by(|(a, x), (b, y)| {
                    let size = |v: &Around<Entity>| v.view.width() * v.view.height();
                    a.cmp(b).then(size(x).total_cmp(&size(y)))
                })
                .map(|(_, view)| view)
        };
        if let Some(view) = around.or_else(largest)
            && let Some(id) = self.id(view.id).map(str::to_owned)
        {
            self.scrolled.push((id, by));
        }
    }

    /// Whether nothing that scrolls hides it
    fn is_seen(&self, entity: Entity) -> bool {
        let Some(at) = self.bounds(entity) else {
            return false;
        };
        let all = self.scrolling(entity);
        all.iter().all(|a| !a.view.intersect(at).is_empty())
    }

    /// Left and right go through the controls of a group, such as a toolbar. Returns whether a key was one
    /// of those.
    fn move_in_group(&mut self, seat: &str, key: &KeyInput) -> bool {
        let m = key.modifiers;
        let (by, is_sideways) = match key.key.as_str() {
            "ArrowLeft" => (-1, true),
            "ArrowRight" => (1, true),
            "ArrowUp" => (-1, false),
            "ArrowDown" => (1, false),
            _ => return false,
        };
        if !key.down || key.is_directional || m.shift || m.ctrl || m.alt || m.meta {
            return false;
        }
        let focused = self.focused(seat);
        let Some(focused) = focused.filter(|e| self.focusable(*e) == Focusable::Controls) else {
            return false;
        };
        let all = self.reachable(Some(focused), self.navigates_controls());
        let group = all.iter().find(|(e, _)| *e == focused).and_then(|f| f.1);
        let Some(around) = group else {
            return false;
        };
        // The next one is at the left there, or below.
        let is_rtl = self.view(around).is_some_and(|v| v.around.is_rtl());
        let writing = self.view(around).map_or_default(|v| v.around.writing());
        if writing.is_vertical() == is_sideways {
            return false;
        }
        let by = if is_rtl { -by } else { by };
        let members = all.iter().filter(|(_, g)| *g == group);
        let members: Vec<Entity> = members.map(|(e, _)| *e).collect();
        if members.len() < 2 {
            return false;
        }
        let at = members.iter().position(|e| *e == focused);
        let next = at.and_then(|at| at.checked_add_signed(by));
        if let Some(next) = next.and_then(|next| members.get(next)) {
            self.go_to(seat, *next);
        }
        let held = (key.keyboard.clone(), key.code.clone());
        self.state(seat).taken.insert(held);
        true
    }

    /// Press the control that has the focus, as if someone had clicked on it.
    fn click_focused(&self, seat: &str, key: &KeyInput) {
        let is_remote = key.is_remote;
        // With a controller, one gets to everything that can be clicked.
        let can_be = |e: &Entity| key.is_directional || self.focusable(*e) == Focusable::Controls;
        let Some(focused) = self.focused(seat).filter(can_be) else {
            return;
        };
        let subscriptions = self.world.get::<EventSubscriptions>(focused);
        if subscriptions.is_some_and(|s| s.get(&EventKind::Click).is_some())
            && let Some(id) = self.id(focused)
        {
            let mut props = vec![Prop::val("target", id)];
            props.extend(is_remote.then(|| Prop::flag("remote")));
            self.send_text(seat, id, EventKind::Click, props);
        }
    }

    // -- text ----------------------------------------------------------------

    /// Nodes that a key event on `target` goes through, root → leaf.
    fn spine(&self, target: &str, kind: &EventKind) -> Vec<SpineNode> {
        let Some(entity) = self.entity(target) else {
            return Vec::new();
        };
        let mut spine: Vec<SpineNode> = self
            .path(entity)
            .filter_map(|e| {
                let sub = self.world.get::<EventSubscriptions>(e)?.get(kind)?;
                Some(SpineNode {
                    phase: sub.phase,
                    passive: sub.passive,
                    lines: self.view(e).map_or_default(|v| v.around.lines()),
                    ..SpineNode::direct(self.id(e)?.to_owned(), 0.0, 0.0, 0.0, 0.0)
                })
            })
            .collect();
        spine.reverse();
        spine
    }

    fn send_text(&self, seat: &str, target: &str, kind: EventKind, mut props: Vec<Prop>) {
        let spine = self.spine(target, &kind);
        props.push(Prop::val("seat", seat));
        self.send_to_engine(EngineInput::Key(KeyEvent {
            kind,
            seat: seat.to_owned(),
            props,
            spine,
            imes: Vec::new(),
            key: None,
            text: None,
            report: false,
        }));
    }

    /// Insert what an input method was composing, because it can't go on.
    fn finish_composition(&mut self, seat: &str, level: usize) {
        let focus = &mut self.state(seat).focus[level];
        focus.accent = None;
        let text = std::mem::take(&mut focus.composing);
        if !text.is_empty() {
            let target = focus.target.clone();
            let props = vec![Prop::val("text", text)];
            self.send_text(seat, &target, EventKind::TextInput, props);
        }
    }

    // -- accents -------------------------------------------------------------

    /// What a key means together with the accent before it, and whether it is one itself. Returns nothing if that is all
    /// that there was to do with it.
    fn compose(&mut self, seat: &str, mut key: KeyInput) -> Option<KeyInput> {
        let is_modifier = |key: &str| {
            shortcut::is_modifier(key) || matches!(key, "CapsLock" | "NumLock" | "Fn" | "FnLock")
        };
        let layout = self.world.get_resource::<KeyboardLayout>();
        let Some(layout) = layout.and_then(|l| l.0.clone()) else {
            return Some(key);
        };
        if !key.down || is_modifier(&key.key) {
            return Some(key);
        }
        let m = key.modifiers;
        let is_command = m.ctrl || m.meta;
        // Other keyboards say themselves what their keys mean.
        if is_command || key.keyboard != self.seats.own(KEYBOARD) {
            self.finish_accent(seat);
            return Some(key);
        }

        let had_accent = std::mem::take(&mut self.state(seat).had_accent);
        let focus = self.state(seat).focus.last()?;
        let before = focus.accent.clone();
        let (target, takes_text) = (focus.target.clone(), !focus.composing.is_empty());
        let held = (key.keyboard.clone(), key.code.clone());
        if let Some(before) = &before {
            if key.repeat && key.code == before.code {
                self.state(seat).had_accent = true;
                return None;
            }
            if !m.alt && matches!(key.key.as_str(), "Backspace" | "Escape") {
                self.replace_accent(seat, &target, "");
                let state = self.state(seat);
                state.had_accent = true;
                state.taken.insert(held);
                return None;
            }
        }

        let last = key.key.chars().last();
        let press = Press {
            code: &key.code,
            key: &key.key,
            shift: m.shift,
            alt: m.alt,
            caps: !m.shift && last.is_some_and(char::is_uppercase),
        };
        let waiting = before.as_ref().map_or(0, |a| a.waiting);
        let Some(typed) = layout.press(&press, waiting) else {
            self.finish_accent(seat);
            return Some(key);
        };
        if before.is_some() {
            self.replace_accent(seat, &target, &typed.text);
        }
        if typed.waiting != 0 {
            key.accent = Some(Accent {
                waiting: typed.waiting,
                text: dead_keys::alone(&*layout, typed.waiting),
                code: key.code.clone(),
            });
            key.key = "Dead".into();
            key.text = None;
            self.state(seat).had_accent = true;
            return Some(key);
        }
        if before.is_some() && takes_text {
            // It has got the text, as from an input method.
            self.state(seat).taken.insert(held);
            return None;
        }
        // The system may have added the accent, even if that is gone.
        if (before.is_some() || had_accent) && !typed.text.is_empty() {
            if typed.text.chars().count() == 1 && key.key != " " {
                key.key.clone_from(&typed.text);
            }
            key.text = Some(typed.text);
        }
        Some(key)
    }

    /// Nothing waits any more, and there is this text instead.
    fn replace_accent(&mut self, seat: &str, target: &str, text: &str) {
        let Some(focus) = self.state(seat).focus.last_mut() else {
            return;
        };
        focus.accent = None;
        if std::mem::take(&mut focus.composing).is_empty() {
            return;
        }
        match text {
            "" => self.show_accent(seat, target, ""),
            _ => {
                let props = vec![Prop::val("text", text)];
                self.send_text(seat, target, EventKind::TextInput, props);
            }
        }
    }

    /// An accent has gone to who wants to know about keys, and is for the next one now.
    fn wait_for_letter(&mut self, seat: &str, accent: Accent) {
        let Some(target) = self.state(seat).focus.last().map(|f| f.target.clone()) else {
            return;
        };
        let takes_text = !self.spine(&target, &EventKind::TextInput).is_empty();
        if takes_text {
            self.show_accent(seat, &target, &accent.text);
        }
        if let Some(focus) = self.state(seat).focus.last_mut() {
            if takes_text {
                focus.composing.clone_from(&accent.text);
            }
            focus.accent = Some(accent);
        }
    }

    /// Insert an accent as it is, because what comes next has nothing to do with it.
    fn finish_accent(&mut self, seat: &str) {
        let focus = &self.state(seat).focus;
        if focus.last().is_some_and(|f| f.accent.is_some()) {
            let top = focus.len() - 1;
            self.finish_composition(seat, top);
        }
    }

    fn show_accent(&self, seat: &str, target: &str, text: &str) {
        if self.spine(target, &EventKind::Composition).is_empty() {
            return;
        }
        let length = text.chars().count();
        let mut props = vec![
            Prop::val("text", text),
            Prop::val("cursor", length.to_string()),
        ];
        if length > 0 {
            props.push(Prop::val("spans", format!("0-{length} dead")));
        }
        self.send_text(seat, target, EventKind::Composition, props);
    }

    /// Whether an input method is a keyboard on the screen
    fn is_on_screen(&self, ime: &str) -> bool {
        let member = self
            .entity(ime)
            .and_then(|e| self.world.get::<SeatMember>(e));
        member.is_some_and(|m| m.on_screen)
    }

    /// Whether nobody may see what is typed there
    fn is_secret(&self, target: &str) -> bool {
        let view = self.entity(target).and_then(|e| self.view(e));
        view.and_then(|v| v.input_purpose.as_deref()) == Some("password")
    }

    /// A keyboard would cover half of a phone for an app that was only opened, and nobody has said yet that they want to type.
    fn would_surprise(&mut self, seat: &str, target: &str) -> bool {
        crate::style::theme::current().is_phone
            && !self.world.contains_resource::<Locked>()
            && self.entity(target).is_some_and(|e| self.takes_text(e))
            && !self.state(seat).is_used
    }

    fn takes_text(&self, entity: Entity) -> bool {
        let subscriptions = self.world.get::<EventSubscriptions>(entity);
        subscriptions.is_some_and(|s| s.get(&EventKind::TextInput).is_some())
    }

    /// Input methods that serve what an object of a seat takes.
    fn imes_for(&self, seat: &str, target: &str) -> Vec<String> {
        let Some(entity) = self.entity(target) else {
            return Vec::new();
        };
        let takes_text = self.takes_text(entity);
        let is_secret = self.is_secret(target);
        let seat_props = self
            .entity(seat)
            .and_then(|e| self.world.get::<SeatProps>(e));
        let has_none = seat_props.is_some_and(|s| s.no_ime);
        if !takes_text || has_none || self.world.contains_resource::<Locked>() {
            return Vec::new();
        }
        // This is so in each update, so it must not look at everything that there is.
        let Some(mut members) = self.world.try_query::<(&ByoNode, &SeatMember)>() else {
            return Vec::new();
        };
        let mut imes: Vec<String> = members
            .iter(self.world)
            .filter(|(node, _)| node.kind == "ime")
            .filter_map(|(node, member)| {
                let id = node.id.as_deref()?;
                let own = member.seat.as_deref().map(|s| relative_to(id, s));
                let may_know = !is_secret || member.on_screen;
                let serves = may_know && !member.disabled && own.is_none_or(|s| s == seat);
                serves.then(|| id.to_owned())
            })
            .collect();
        imes.sort();
        imes
    }

    /// Tell input methods what they have to do with from now on. They come and go,
    /// and so does whether the object takes text.
    fn update_imes(&mut self) {
        let names: Vec<String> = self.seats.seats.keys().cloned().collect();
        for seat in names {
            for level in 0..self.seats.seats[&seat].focus.len() {
                let focus = &self.seats.seats[&seat].focus[level];
                let target = focus.target.clone();
                let imes = self.imes_for(&seat, &target);
                if imes == focus.imes {
                    continue;
                }
                let only_in = |a: &[String], b: &[String]| -> Vec<String> {
                    a.iter().filter(|i| !b.contains(i)).cloned().collect()
                };
                let left = only_in(&focus.imes, &imes);
                let new = only_in(&imes, &focus.imes);
                if !left.is_empty() {
                    self.finish_composition(&seat, level);
                }
                let left: Vec<String> = left
                    .into_iter()
                    .filter(|i| self.entity(i).is_some())
                    .collect();
                self.notify(&seat, EventKind::Blur, &target, &left);
                self.notify(&seat, EventKind::Focus, &target, &new);
                self.state(&seat).focus[level].imes = imes;
            }
        }
    }

    // -- input ---------------------------------------------------------------

    fn input(&mut self, input: SeatInput) {
        let is_touch = matches!(input, SeatInput::Touch(_));
        let guest = match &input {
            SeatInput::Guest(_, seat) => Some(seat.clone()),
            _ => None,
        };
        let (kind, target, props) = match input {
            SeatInput::Press(entity) | SeatInput::Touch(entity) | SeatInput::Guest(entity, _) => {
                // What has `Tab` asks for the focus itself, so nothing around it gets it, either.
                let focusable = self
                    .path(entity)
                    .find(|e| matches!(self.focusable(*e), Focusable::Yes | Focusable::Tab))
                    .filter(|e| self.focusable(*e) == Focusable::Yes);
                let id = focusable.and_then(|e| self.id(e)).map(str::to_owned);
                let seat = match guest {
                    Some(guest) => self.seat(Some(guest.as_str())),
                    None => self.seat_of_device(&self.seats.own(POINTER)),
                };
                if let Some(seat) = &seat {
                    let state = self.state(seat);
                    state.is_touched = is_touch;
                    state.is_used = true;
                    state.is_directed = false;
                    state.tapped = None;
                    (state.alone, state.last_tap) = (None, None);
                }
                if let (Some(id), Some(seat)) = (id, seat) {
                    self.state(&seat).queue.push_back(Queued::Focus(id));
                }
                return;
            }
            SeatInput::Ack(ack) => {
                self.send_to_engine(EngineInput::Ack(ack));
                return;
            }
            SeatInput::Autofocus { id, seats } => {
                // Other seats may belong to another compositor.
                let seat = self.seats.own(SEAT);
                if !seats.is_empty() && !seats.split_whitespace().any(|s| s == seat) {
                    return;
                }
                // It never takes the focus away.
                if let Some((_, level)) = self.level(&seat, &id)
                    && level == self.state(&seat).focus.len()
                    && !self.would_surprise(&seat, &id)
                {
                    self.focus(&seat, &id);
                }
                return;
            }
            SeatInput::Message {
                kind,
                target,
                props,
            } => (kind, target, props),
        };
        match kind {
            MessageKind::Assign => {
                // The orchestrator leaves out the compositor's own name.
                let id = target.rsplit(':').next().unwrap_or(&target);
                let seat = self.seat(Some(prop(&props, "seat").unwrap_or(&self.seats.own(SEAT))));
                if let (KEYBOARD | POINTER, Some(seat)) = (id, seat) {
                    let emitter = self.world.resource::<StdoutEmitter>();
                    emitter.frame(|em| byo::byo_write!(em, @{id} {id} seat={seat.as_str()}));
                }
                return;
            }
            MessageKind::ScrollBy => {
                let number = |name| prop(&props, name).and_then(|v| v.parse::<f32>().ok());
                let by = [number("dx"), number("dy")].map(|v| v.filter(|v| v.is_finite()));
                let by = Vec2::from(by.map(Option::unwrap_or_default));
                if let Some(seat) = self.seat_of_device(&target)
                    && self.is_a(&target, "keyboard")
                {
                    self.scroll_focused(&seat, by);
                }
                return;
            }
            MessageKind::KeyDown | MessageKind::KeyUp => {
                if self.is_a(&target, "keyboard") {
                    self.queue_key(KeyInput {
                        down: kind == MessageKind::KeyDown,
                        repeat: has_flag(&props, "repeat"),
                        keyboard: target,
                        key: prop(&props, "key").unwrap_or("Unidentified").to_owned(),
                        code: prop(&props, "code").unwrap_or_default().to_owned(),
                        text: prop(&props, "text").map(str::to_owned),
                        modifiers: Modifiers {
                            shift: has_flag(&props, "mod-shift"),
                            ctrl: has_flag(&props, "mod-ctrl"),
                            alt: has_flag(&props, "mod-alt"),
                            meta: has_flag(&props, "mod-meta"),
                        },
                        ..KeyInput::default()
                    });
                }
                return;
            }
            _ => {}
        }

        let Some(seat) = self.seat(prop(&props, "seat")) else {
            return;
        };
        let target = match has_flag(&props, "inside") {
            true => match self.inside(&seat, &kind, &target) {
                Some(found) => found,
                None => return debug!("nothing in {target:?} for .{}", kind.as_str()),
            },
            false => target,
        };
        let stack = &self.state(&seat).focus;
        let level = stack.iter().position(|f| f.target == target);
        match (kind, level) {
            (MessageKind::Focus, _) if self.would_surprise(&seat, &target) => {
                debug!("nobody has touched anything yet, so {target:?} has to wait for that");
            }
            (MessageKind::Focus, _) => self.focus(&seat, &target),
            (MessageKind::Blur, Some(level)) => self.unfocus(&seat, level),
            (MessageKind::Text, Some(level)) => {
                let focus = &mut self.state(&seat).focus[level];
                focus.composing.clear();
                focus.accent = None;
                let text = prop(&props, "text").unwrap_or_default().to_owned();
                let mut event = vec![Prop::val("text", text)];
                for name in ["delete-before", "delete-after"] {
                    if let Some(count) = prop(&props, name) {
                        event.push(Prop::val(name, count));
                    }
                }
                let props = event;
                self.send_text(&seat, &target, EventKind::TextInput, props);
            }
            (MessageKind::Compose, Some(level)) => {
                let text = prop(&props, "text").unwrap_or_default().to_owned();
                let length = text.chars().count();
                let cursor = prop(&props, "cursor").and_then(|c| c.parse().ok());
                let cursor = cursor.unwrap_or(length).min(length);
                let focus = &mut self.state(&seat).focus[level];
                focus.composing.clone_from(&text);
                focus.accent = None;
                let mut event = vec![
                    Prop::val("text", text),
                    Prop::val("cursor", cursor.to_string()),
                ];
                if let Some(spans) = prop(&props, "spans") {
                    event.push(Prop::val("spans", spans));
                }
                let props = event;
                self.send_text(&seat, &target, EventKind::Composition, props);
            }
            // It came too late: the text belongs to what had the focus.
            (kind, _) => debug!(".{} for {target:?} without focus", kind.as_str()),
        }
    }

    /// What was pressed here, after all that someone has set for it
    fn window_keys(&mut self, mut inputs: Vec<KeyboardInput>, is_lost: bool) {
        let now = Instant::now();
        self.seats.access.update(self.world);
        for input in &mut inputs {
            self.seats.grabbed.correct(input);
        }
        if let Some(buttons) = self.world.get_resource::<ButtonInput<MouseButton>>()
            && buttons.get_just_released().next().is_some()
        {
            self.seats.access.clicked();
        }
        let mouse = self.world.get_resource::<MouseKeys>();
        for key in self.seats.access.pass(inputs, mouse, now) {
            self.window_key(key, is_lost);
        }
        if std::mem::take(&mut self.seats.access.has_let_go)
            && let Some(seat) = self.seat_of_device(&self.seats.own(KEYBOARD))
        {
            self.release_held(&seat);
        }
        if let (Some(props), Some(id)) = (self.seats.access.news(), self.seats.access.id.clone())
            && let Some(engine) = self.world.get_resource::<EngineHandle>()
        {
            let kind = EventKind::Other("sticky".into());
            engine.send(EngineInput::Direct { kind, id, props });
        }
        if let (Some(next), Some(waker)) =
            (self.seats.access.next(), self.world.get_resource::<Waker>())
        {
            wake_after(waker, next.saturating_duration_since(now));
        }
    }

    fn window_key(&mut self, passed: Passed, is_lost: bool) {
        let is_sticking = passed.is_sticking;
        let input = passed.input.clone();
        let drags = self.world.get_resource::<Drags>();
        if input.key_code == KeyCode::Escape && drags.is_some_and(|d| d.is_cancelled) {
            // It was meant for what was being dragged.
            return;
        }
        let down = input.state == ButtonState::Pressed;
        let held = &mut self.seats.modifiers;
        if down {
            // AltGr is there to type characters, unlike Alt.
            if input.logical_key != Key::AltGraph {
                held.insert(input.key_code);
            }
        } else {
            held.remove(&input.key_code);
        }
        let any = |keys: [KeyCode; 2]| keys.iter().any(|k| held.contains(k));
        let modifiers = Modifiers {
            shift: any([KeyCode::ShiftLeft, KeyCode::ShiftRight]),
            ctrl: any([KeyCode::ControlLeft, KeyCode::ControlRight]),
            alt: any([KeyCode::AltLeft, KeyCode::AltRight]),
            meta: any([KeyCode::SuperLeft, KeyCode::SuperRight]),
        };
        let key = KeyInput {
            down,
            repeat: input.repeat,
            keyboard: self.seats.own(KEYBOARD),
            key: key_name(&input.logical_key),
            code: code_name(&input.key_code),
            text: input.text.map(|t| t.to_string()),
            modifiers: passed.modifiers(modifiers),
            is_lost: is_lost && !down,
            is_sticking,
            ..KeyInput::default()
        };
        self.queue_key(key);
    }

    /// Whether a `key-grab` takes it, whatever keyboard it is from. What its owner types itself isn't for it.
    fn is_grabbed(&mut self, seat: &str, key: &KeyInput) -> bool {
        let is_own = key.keyboard == self.seats.own(KEYBOARD);
        let owner = |id: &str| id.split_once(':').map(|(owner, _)| owner.to_owned());
        let by = owner(&key.keyboard);
        let mut grabs = key_grabs(self.world);
        grabs.retain(|(id, _)| is_own || owner(id) != by);
        if grabs.is_empty() && self.seats.grabbed.is_empty() {
            return false;
        }
        let target = self.seats.focus_of(seat).map(str::to_owned);
        let pressed = Pressed {
            key: &key.key,
            code: &key.code,
            text: key.text.as_deref().filter(|_| inserts_text(key)),
            down: key.down,
            repeat: key.repeat,
            modifiers: key.modifiers,
            is_secret: target.is_some_and(|target| self.is_secret(&target)),
            is_own,
        };
        let engine = self.world.get_resource::<EngineHandle>();
        self.seats.grabbed.take(&grabs, &pressed, engine)
    }

    fn queue_key(&mut self, mut key: KeyInput) {
        let Some(seat) = self.seat_of_device(&key.keyboard) else {
            return;
        };
        let member = self.entity(&key.keyboard);
        let member = member.and_then(|e| self.world.get::<SeatMember>(e));
        key.is_remote = member.is_some_and(|m| m.remote);
        key.is_directional = member.is_some_and(|m| m.directional);
        if key.is_remote && key.down && self.world.contains_resource::<Locked>() {
            return;
        }
        if self.is_grabbed(&seat, &key) {
            return;
        }
        self.used.push(seat.clone());
        let is_own = key.keyboard == self.seats.own(KEYBOARD);
        let drags = self.world.get_resource::<Drags>();
        let is_dragging = drags.is_some_and(|d| d.has_guest(&seat));
        let is_real = key.down && is_own;
        self.state(&seat).is_touched &= !is_real;
        self.state(&seat).is_used |= is_real;
        if key.down && !self.is_typed_with_controller(&seat, &key) {
            self.state(&seat).is_directed = key.is_directional;
            if !key.is_directional {
                self.enter(&seat, None);
            }
        }
        let state = self.state(&seat);
        if !is_own {
            let held = (key.keyboard.clone(), key.code.clone());
            match key.down {
                true => state.down.insert(held, key.clone()),
                false => state.down.remove(&held),
            };
            if key.down && key.key == "Escape" && is_dragging {
                // It was meant for what they drag, and so is its release.
                state.taken.insert((key.keyboard, key.code));
                return;
            }
        }
        let queue = &mut state.queue;
        // Don't go on repeating after the key is up, just because an app is slow.
        let is_behind = queue
            .iter()
            .any(|q| matches!(q, Queued::Key(k) if k.repeat && k.code == key.code));
        if !(key.repeat && is_behind) {
            queue.push_back(Queued::Key(key));
        }
    }

    fn finish_keys(&mut self) {
        let done: Vec<KeyDone> = {
            let receiver = self.seats.done.lock().unwrap();
            receiver.try_iter().collect()
        };
        for done in done {
            self.finish_key(done);
        }
    }

    fn finish_key(&mut self, done: KeyDone) {
        let Some(state) = self.seats.seats.get_mut(&done.seat) else {
            return;
        };
        let Some(key) = state.current.take() else {
            return;
        };
        match key.accent {
            // Some programs take all keys, and still want the text.
            Some(accent) if !done.by_ime => self.wait_for_letter(&done.seat, accent),
            Some(_) => {}
            None if !done.handled => self.default_action(&done.seat, &key),
            None => {}
        }
    }

    /// Deliver as many keys as possible in this update. Most answers come at once.
    fn finish_quickly(&mut self) {
        let start = Instant::now();
        let last = self.world.get_resource::<Time<Real>>().map(Time::delta);
        let patience = (last.unwrap_or_default() / 4).clamp(PATIENCE[0], PATIENCE[1]);
        while let Some(rest) = patience.checked_sub(start.elapsed()) {
            let mut seats = self.seats.seats.values();
            let is_behind = seats.any(|s| s.current.is_some() && !s.queue.is_empty());
            let overtaking = self.world.get_resource::<Overtaking>();
            if !is_behind || overtaking.is_none_or(|o| o.is_blocked()) {
                return;
            }
            let done = self.seats.done.lock().unwrap().recv_timeout(rest);
            let Ok(done) = done else {
                return;
            };
            self.finish_key(done);
            self.start_keys();
        }
    }

    /// What a key does if nobody handles it, apart from inserting text.
    fn default_action(&mut self, seat: &str, key: &KeyInput) {
        if let Some(accent) = &key.accent {
            self.wait_for_letter(seat, accent.clone());
            return;
        }
        let m = key.modifiers;
        if !key.down {
            return;
        }
        if m.ctrl || m.alt || m.meta {
            self.leave(key);
            return;
        }
        let is_native = self
            .focused(seat)
            .is_some_and(|e| self.kind(e) == Some("native"));
        if key.is_directional
            && let Some(way) = Way::of_key(&key.key)
        {
            // At the end of a slider, it stays there.
            if self.seats.is_entered(seat) {
                return;
            }
            return self.go_toward(seat, way);
        }
        // Nothing was there to close, so it means going back to the page before.
        if key.is_directional && key.key == "Escape" && !key.repeat {
            for down in [false, true] {
                let back = KeyInput {
                    down,
                    key: "BrowserBack".to_owned(),
                    code: "BrowserBack".to_owned(),
                    ..key.clone()
                };
                self.state(seat).queue.push_front(Queued::Key(back));
            }
            return;
        }
        match key.key.as_str() {
            "Tab" => self.move_focus(seat, m.shift),
            _ if is_native => self.leave(key),
            // It may still be held from what has given it the focus.
            "Enter" | " " if !key.repeat && !m.shift => self.click_focused(seat, key),
            _ => self.leave(key),
        }
    }

    fn leave(&mut self, key: &KeyInput) {
        let left = &mut self.seats.left;
        if key.is_remote || left.len() >= MOST_LEFT {
            return;
        }
        let Modifiers {
            shift,
            ctrl,
            alt,
            meta,
        } = key.modifiers;
        left.push(KeyLeft {
            key: key.key.clone(),
            code: key.code.clone(),
            shift,
            ctrl,
            alt,
            meta,
            repeat: key.repeat,
        });
    }

    fn kind(&self, entity: Entity) -> Option<&str> {
        self.world.get::<ByoNode>(entity).map(|n| n.kind.as_str())
    }

    fn start_keys(&mut self) {
        let names: Vec<String> = self.seats.seats.keys().cloned().collect();
        for seat in names {
            while self.state(&seat).current.is_none()
                && let Some(next) = self.state(&seat).queue.pop_front()
            {
                match next {
                    Queued::Focus(target) => self.focus(&seat, &target),
                    Queued::Key(key) => self.start_key(&seat, key),
                }
            }
        }
    }

    /// See [`Seats::tell_when_typed`].
    fn tell_typed(&mut self) {
        for (keyboard, seq) in std::mem::take(&mut self.seats.typing) {
            let seat = self.seat_of_device(&keyboard);
            let state = seat.and_then(|seat| self.seats.seats.get(&seat));
            if state.is_some_and(|s| s.current.is_some() || !s.queue.is_empty()) {
                self.seats.typing.push((keyboard, seq));
                continue;
            }
            let emitter = self.world.resource::<StdoutEmitter>();
            emitter.frame(|em| byo::byo_write!(em, .typed {seq}));
        }
    }

    /// The client whose view gets all keys now: it has the focus and the mouse, and isn't behind a lock.
    fn all_keys(&self, seat: &str) -> Option<String> {
        let (held, _) = self.world.get_resource::<PointerLock>()?.0?;
        let focused = self.focused(seat).filter(|e| *e == held)?;
        let view = self.view(focused)?;
        let has_all = view.all_keys && view.pointer_lock;
        if !has_all || self.world.contains_resource::<Locked>() {
            return None;
        }
        Some(shortcut::client_of(self.id(focused)?).to_owned())
    }

    /// Whether a key is a shortcut, or was when it was pressed.
    fn shortcut(&mut self, seat: &str, key: &KeyInput) -> bool {
        let held = (key.keyboard.clone(), key.code.clone());
        let is_modifier = shortcut::is_modifier(&key.key);
        if key.is_sticking {
            let m = key.modifiers;
            if !key.down && !(m.ctrl || m.alt || m.meta) && !self.seats.access.sticks() {
                self.release_held(seat);
            }
            return false;
        }
        let has_all = self.all_keys(seat);
        let which = has_all.as_deref().map_or(Which::All, Which::Only);
        if key.is_lost {
            // Such as Meta+Tab of the system around us, which nobody has meant for us
            let state = self.state(seat);
            state.tapped = None;
            (state.alone, state.last_tap) = (None, None);
        }
        if self.is_twice(seat, key, is_modifier)
            && let Some(found) = shortcut::find_twice(self.world, which, &key.key)
        {
            self.activate(seat, found);
        }
        if !key.down {
            let state = self.state(seat);
            if let Some((_, found)) = state.tapped.take_if(|(code, _)| *code == key.code) {
                self.activate(seat, found);
            }
            let Modifiers {
                ctrl, alt, meta, ..
            } = key.modifiers;
            if is_modifier && !(ctrl || alt || meta) {
                self.release_held(seat);
            }
            return self.state(seat).taken.remove(&held);
        }
        if key.repeat && !self.state(seat).taken.contains(&held) {
            return false;
        }
        // It says that it is held itself.
        let modifiers = match is_modifier {
            true => Modifiers::default(),
            false => key.modifiers,
        };
        let found = shortcut::find(self.world, which, &key.key, &key.code, modifiers);
        if is_modifier {
            let is_first = self.state(seat).tapped.is_none();
            let found = found.filter(|_| is_first && !key.repeat);
            self.state(seat).tapped = found.map(|e| (key.code.clone(), e));
            // It is still a modifier for everyone else.
            return false;
        }
        self.state(seat).tapped = None;
        let Some(found) = found else {
            return key.repeat;
        };
        let repeats = self.world.get::<ShortcutProps>(found);
        if !key.repeat || repeats.is_some_and(|s| s.repeat) {
            self.activate(seat, found);
        }
        let holds = self.world.get::<ShortcutProps>(found);
        if holds.is_some_and(|s| s.hold) && !self.state(seat).held.contains(&found) {
            self.state(seat).held.push(found);
        }
        self.state(seat).taken.insert(held);
        true
    }

    /// Whether a modifier was just released for the second time in a row, with nothing else in between.
    fn is_twice(&mut self, seat: &str, key: &KeyInput, is_modifier: bool) -> bool {
        if key.repeat {
            return false;
        }
        // That of the frame, as all that came with it is as old
        let time = self.world.get_resource::<Time<Real>>();
        let now = time.map(Time::elapsed).unwrap_or_default();
        let state = self.state(seat);
        let last = state.last_tap.take();
        let alone = state.alone.take();
        if !is_modifier {
            return false;
        }
        if key.down {
            let m = key.modifiers;
            // One of them is the key itself.
            let held = [m.shift, m.ctrl, m.alt, m.meta].into_iter().filter(|h| *h);
            if alone.is_none() && held.count() < 2 {
                let is_second = last
                    .is_some_and(|(k, since)| k == key.key && now.saturating_sub(since) < TWICE);
                state.alone = Some(Alone {
                    code: key.code.clone(),
                    since: now,
                    is_second,
                });
            }
            return false;
        }
        let Some(alone) = alone.filter(|a| a.code == key.code) else {
            return false;
        };
        if !alone.is_second {
            state.last_tap = Some((key.key.clone(), alone.since));
        }
        alone.is_second
    }

    /// Shortcuts that wait for that hear that nothing is held any more.
    fn release_held(&mut self, seat: &str) {
        for found in std::mem::take(&mut self.state(seat).held) {
            self.tell(seat, found, "release");
        }
    }

    fn activate(&self, seat: &str, shortcut: Entity) {
        self.tell(seat, shortcut, "activate");
    }

    fn tell(&self, seat: &str, shortcut: Entity, kind: &'static str) {
        if let Some(id) = self.id(shortcut) {
            let kind = EventKind::Other(kind.into());
            self.notify(seat, kind, id, &[id.to_owned()]);
        }
    }

    /// Arrows of a controller are for this from now on. A keyboard on the screen gets to know it, as one types with it then.
    fn enter(&mut self, seat: &str, target: Option<String>) {
        let old = std::mem::replace(&mut self.state(seat).entered, target);
        let now = self.state(seat).entered.clone();
        if old == now {
            return;
        }
        self.update_imes();
        if let Some(target) = now.or(old) {
            let mut imes = self.imes_for(seat, &target);
            imes.retain(|i| self.is_on_screen(i));
            self.notify(seat, EventKind::Focus, &target, &imes);
        }
    }

    /// Whether a key is from the keyboard on the screen that someone goes through with a controller
    fn is_typed_with_controller(&self, seat: &str, key: &KeyInput) -> bool {
        let entered = self
            .seats
            .seats
            .get(seat)
            .and_then(|s| s.entered.as_deref());
        let client = shortcut::client_of(&key.keyboard);
        entered.is_some_and(|target| {
            let imes = self.imes_for(seat, target);
            imes.iter()
                .any(|i| self.is_on_screen(i) && shortcut::client_of(i) == client)
        })
    }

    /// Whether there is a keyboard on the screen for it, which someone with a controller goes through
    fn steers(&self, seat: &str, target: &str) -> bool {
        self.imes_for(seat, target)
            .iter()
            .any(|i| self.is_on_screen(i))
    }

    /// With a controller, Enter begins and ends using what has arrows of its own, and Escape ends it, too. Until then, arrows go past
    /// it. Returns whether a key was for that.
    fn enters(&mut self, seat: &str, target: &str, key: &KeyInput) -> bool {
        let view = self.entity(target).and_then(|e| self.view(e));
        let is_entered = self.seats.is_entered(seat);
        // There is always a button for the keyboard, as not all that takes text says that it has to be entered.
        let is_typing = key.key == TYPES && !is_entered && self.steers(seat, target);
        if !key.is_directional || !(is_entered || is_typing || view.is_some_and(|v| v.focus_enter))
        {
            return false;
        }
        let m = key.modifiers;
        let has_mods = m.shift || m.ctrl || m.alt || m.meta;
        match key.key.as_str() {
            // It presses keys of the keyboard on the screen now.
            _ if is_entered && key.key != "Escape" && self.steers(seat, target) => return false,
            "Enter" | TYPES if key.down && !has_mods && (key.key != TYPES || is_typing) => {
                self.enter(seat, (!is_entered).then(|| target.to_owned()));
            }
            "Escape" if key.down && is_entered => self.enter(seat, None),
            arrow if Way::of_key(arrow).is_some() && !is_entered => {
                self.default_action(seat, key);
                return true;
            }
            _ => return false,
        }
        // So is its release.
        let held = (key.keyboard.clone(), key.code.clone());
        self.state(seat).taken.insert(held);
        true
    }

    /// What the keyboard of a key can do something in
    fn limits(&self, key: &KeyInput) -> Limits {
        let member = self.entity(&key.keyboard);
        let member = member.and_then(|e| self.world.get::<SeatMember>(e));
        member.map_or(Limits::default(), |member| {
            Limits::of(&key.keyboard, member, self.world.resource::<IdMap>())
        })
    }

    /// Whether a key would go to something that isn't there for its keyboard. It is looked at right before, as the one
    /// before it may have moved the focus.
    fn is_kept_out(&self, seat: &str, limits: &Limits) -> bool {
        let Some(focused) = self.focused(seat) else {
            return limits.within.is_some();
        };
        let around = |e: &Entity| self.world.get::<ChildOf>(*e).map(ChildOf::parent);
        !limits.allow(std::iter::successors(Some(focused), around))
    }

    fn start_key(&mut self, seat: &str, key: KeyInput) {
        // What is held is still let go of.
        let limits = match key.down {
            true => self.limits(&key),
            false => Limits::default(),
        };
        if !limits.is_none() && self.is_kept_out(seat, &limits) {
            return;
        }
        // Shortcuts do something elsewhere.
        let has_shortcuts = limits.within.is_none();
        // While someone types with a controller, its buttons are for that.
        let target = { self.seats.focus_of(seat) }
            .filter(|t| key.is_directional && self.is_usable(t))
            .map(str::to_owned);
        if let Some(target) = target
            && self.enters(seat, &target, &key)
        {
            return;
        }
        let is_steering = key.is_directional && self.seats.is_entered(seat);
        if !is_steering
            && (self.move_in_group(seat, &key) || (has_shortcuts && self.shortcut(seat, &key)))
        {
            if key.down {
                self.finish_accent(seat);
            }
            return;
        }
        let is_going = Way::of_key(&key.key).is_some() || key.key == "Enter";
        if key.is_directional && key.down && is_going {
            self.focus_marked(seat);
        }
        let Some(target) = self.state(seat).focus.last().map(|f| f.target.clone()) else {
            self.default_action(seat, &key);
            return;
        };
        if !self.is_usable(&target) {
            self.default_action(seat, &key);
            return;
        }
        let Some(key) = self.compose(seat, key) else {
            return;
        };
        // Input methods that are new have to know the object first.
        self.update_imes();
        let kind = match key.down {
            true => EventKind::KeyDown,
            false => EventKind::KeyUp,
        };
        let imes = match self.is_secret(&target) {
            // It is told which of its keys someone goes to, not what is typed.
            true if key.is_directional && self.seats.is_entered(seat) => {
                let mut imes = self.imes_for(seat, &target);
                imes.retain(|i| self.is_on_screen(i));
                imes
            }
            true => Vec::new(),
            false => self.imes_for(seat, &target),
        };
        let mut spine: Vec<SpineNode> = imes
            .iter()
            .map(|id| SpineNode {
                phase: Phase::Capture,
                ..SpineNode::direct(id.clone(), 0.0, 0.0, 0.0, 0.0)
            })
            .collect();
        let mut own = self.spine(&target, &kind);
        if key.is_directional && Way::of_key(&key.key).is_some() {
            // An app that hears all keys would turn a page or so instead of going to what is next to this.
            let is_whole = |id: &str| {
                let is_stop = |e| matches!(self.focusable(e), Focusable::Yes | Focusable::Tab);
                id != target && self.entity(id).is_some_and(is_stop)
            };
            own.retain(|node| !is_whole(&node.byo_id));
        }
        spine.extend(own);

        let text = key.text.as_ref().filter(|_| key.down && inserts_text(&key));
        let text = text.map(|t| (self.spine(&target, &EventKind::TextInput), t.clone()));
        // Don't take a frame for what nobody wants.
        if spine.is_empty() && text.is_none() {
            self.default_action(seat, &key);
            return;
        }
        self.send_to_engine(EngineInput::Key(KeyEvent {
            kind,
            seat: seat.to_owned(),
            props: key_props(seat, &target, &key),
            spine,
            imes,
            key: Some((key.keyboard.clone(), key.code.clone())),
            text,
            report: true,
        }));
        self.state(seat).current = Some(key);
    }
}

/// Whether the text of a key is meant to be inserted, not to be a shortcut.
fn inserts_text(key: &KeyInput) -> bool {
    let text = key.text.as_deref().unwrap_or_default();
    let m = key.modifiers;
    // Option is how to type many characters on a Mac.
    let alt = m.alt && !cfg!(target_os = "macos");
    !text.is_empty() && !text.contains(char::is_control) && !(m.ctrl || m.meta || alt)
}

fn key_props(seat: &str, target: &str, key: &KeyInput) -> Vec<Prop> {
    let mut props = vec![
        Prop::val("key", key.key.as_str()),
        Prop::val("code", key.code.as_str()),
    ];
    if key.down && inserts_text(key) {
        props.push(Prop::val("text", key.text.as_deref().unwrap_or_default()));
    }
    let m = key.modifiers;
    let flags = [
        (key.repeat, "repeat"),
        (m.shift, "mod-shift"),
        (m.ctrl, "mod-ctrl"),
        (m.alt, "mod-alt"),
        (m.meta, "mod-meta"),
    ];
    props.extend(
        flags
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, f)| Prop::flag(*f)),
    );
    props.push(Prop::val("target", target));
    props.push(Prop::val("keyboard", key.keyboard.as_str()));
    if key.is_remote {
        props.push(Prop::flag("remote"));
    }
    if key.is_directional {
        props.push(Prop::flag("directional"));
    }
    props.push(Prop::val("seat", seat));
    props
}

/// The W3C's name for what a key means. Bevy's names are mostly the same.
fn key_name(key: &Key) -> String {
    match key {
        Key::Character(text) => text.to_string(),
        Key::Space => " ".into(),
        Key::Super => "Meta".into(),
        Key::Dead(_) => "Dead".into(),
        Key::Unidentified(_) => "Unidentified".into(),
        key => format!("{key:?}"),
    }
}

/// The W3C's name for a key.
pub fn code_name(code: &KeyCode) -> String {
    match code {
        KeyCode::SuperLeft => "MetaLeft".into(),
        KeyCode::SuperRight => "MetaRight".into(),
        KeyCode::Unidentified(native) => {
            // Different keys have to stay different.
            let digits = format!("{native:?}");
            let digits: String = digits.chars().filter(char::is_ascii_digit).collect();
            format!("Unidentified{digits}")
        }
        code => format!("{code:?}"),
    }
}
