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
use byo::FromProps;
use byo::protocol::{EventKind, MessageKind, Prop};

use super::config::{EventSubscriptions, Phase};
use super::dead_keys::{self, KeyboardLayout, Press};
use serde::Serialize;

use super::engine::{Ack, EngineHandle, EngineInput, KeyDone, KeyEvent, Modifiers, SpineNode};
use super::lock::PointerLock;
use super::shortcut::{self, ShortcutProps, Which};
use crate::events::drag::Drags;
use crate::id_map::IdMap;
use crate::idle::Idle;
use crate::io::{Overtaking, Received, StdoutEmitter};
use crate::locked::{Locked, is_usable};
use crate::props::types::Focusable;
use crate::props::view::ViewProps;
use crate::scroll_message::Reveal;
use crate::style::theme::Made;
use crate::tree::ByoNode;

/// Local IDs of the objects that the compositor makes.
pub const SEAT: &str = "seat";
pub const KEYBOARD: &str = "keyboard";
pub const POINTER: &str = "pointer";

/// How long an update can take longer to deliver more than one key: a quarter of what the
/// last one took, within these limits.
const PATIENCE: [Duration; 2] = [Duration::from_millis(3), Duration::from_millis(50)];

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
    /// As the engine knows it.
    pointer_seat: Option<String>,
    /// Keys that nobody had a use for, see [`Self::take_left`]
    left: Vec<KeyLeft>,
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
            pointer_seat: None,
            left: Vec::new(),
        }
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
        };
        run.update_pointer_seat();
        run.forget_what_is_gone();
        for input in inputs {
            run.input(input);
        }
        for key in keys {
            run.window_key(key, is_lost);
        }
        run.finish_keys();
        run.start_keys();
        run.finish_quickly();
        run.update_imes();
        let Run { used, revealed, .. } = run;
        if let Some(mut idle) = world.get_resource_mut::<Idle>() {
            used.iter().for_each(|seat| idle.note(seat));
        }
        if let Some(mut messages) = world.get_resource_mut::<Messages<Reveal>>() {
            for id in revealed {
                messages.write(Reveal(id, None));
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
    fn reachable(&self, focused: Option<Entity>) -> Vec<(Entity, Option<Entity>)> {
        let with_controls = self.navigates_controls();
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
        for (entity, group) in self.reachable(focused) {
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

    /// Left and right go through the controls of a group, such as a toolbar. Returns whether a key was one
    /// of those.
    fn move_in_group(&mut self, seat: &str, key: &KeyInput) -> bool {
        let m = key.modifiers;
        let by = match key.key.as_str() {
            "ArrowLeft" => -1,
            "ArrowRight" => 1,
            _ => return false,
        };
        if !key.down || m.shift || m.ctrl || m.alt || m.meta {
            return false;
        }
        let focused = self.focused(seat);
        let Some(focused) = focused.filter(|e| self.focusable(*e) == Focusable::Controls) else {
            return false;
        };
        let all = self.reachable(Some(focused));
        let group = all.iter().find(|(e, _)| *e == focused).and_then(|f| f.1);
        let Some(around) = group else {
            return false;
        };
        // The next one is at the left there.
        let is_rtl = self.view(around).is_some_and(|v| v.around.is_rtl());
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
    fn click_focused(&self, seat: &str, is_remote: bool) {
        let focused = self.focused(seat);
        let Some(focused) = focused.filter(|e| self.focusable(*e) == Focusable::Controls) else {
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
                    is_rtl: self.view(e).is_some_and(|v| v.around.is_rtl()),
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

    /// Input methods that serve what an object of a seat takes.
    fn imes_for(&self, seat: &str, target: &str) -> Vec<String> {
        let Some(entity) = self.entity(target) else {
            return Vec::new();
        };
        let takes_text = self
            .world
            .get::<EventSubscriptions>(entity)
            .is_some_and(|s| s.get(&EventKind::TextInput).is_some());
        let is_secret = self.is_secret(target);
        if !takes_text || self.world.contains_resource::<Locked>() {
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

    fn window_key(&mut self, input: KeyboardInput, is_lost: bool) {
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
        self.queue_key(KeyInput {
            down,
            repeat: input.repeat,
            keyboard: self.seats.own(KEYBOARD),
            key: key_name(&input.logical_key),
            code: code_name(&input.key_code),
            text: input.text.map(|t| t.to_string()),
            modifiers,
            is_lost: is_lost && !down,
            ..KeyInput::default()
        });
    }

    fn queue_key(&mut self, mut key: KeyInput) {
        let Some(seat) = self.seat_of_device(&key.keyboard) else {
            return;
        };
        let member = self.entity(&key.keyboard);
        let member = member.and_then(|e| self.world.get::<SeatMember>(e));
        key.is_remote = member.is_some_and(|m| m.remote);
        if key.is_remote && key.down && self.world.contains_resource::<Locked>() {
            return;
        }
        self.used.push(seat.clone());
        let is_own = key.keyboard == self.seats.own(KEYBOARD);
        let drags = self.world.get_resource::<Drags>();
        let is_dragging = drags.is_some_and(|d| d.has_guest(&seat));
        let is_real = key.down && is_own;
        let state = self.state(&seat);
        state.is_touched &= !is_real;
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
        match key.key.as_str() {
            "Tab" => self.move_focus(seat, m.shift),
            _ if is_native => self.leave(key),
            // It may still be held from what has given it the focus.
            "Enter" | " " if !key.repeat && !m.shift => self.click_focused(seat, key.is_remote),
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
                for found in std::mem::take(&mut self.state(seat).held) {
                    self.tell(seat, found, "release");
                }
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

    fn activate(&self, seat: &str, shortcut: Entity) {
        self.tell(seat, shortcut, "activate");
    }

    fn tell(&self, seat: &str, shortcut: Entity, kind: &'static str) {
        if let Some(id) = self.id(shortcut) {
            let kind = EventKind::Other(kind.into());
            self.notify(seat, kind, id, &[id.to_owned()]);
        }
    }

    fn start_key(&mut self, seat: &str, key: KeyInput) {
        if self.move_in_group(seat, &key) || self.shortcut(seat, &key) {
            if key.down {
                self.finish_accent(seat);
            }
            return;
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
        spine.extend(self.spine(&target, &kind));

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
fn code_name(code: &KeyCode) -> String {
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
