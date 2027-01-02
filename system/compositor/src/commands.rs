//! Command processing system — translates BYO commands into ECS operations.

use std::collections::HashSet;
use std::time::Duration;

use bevy::ecs::component::Mutable;
use bevy::ecs::message::MessageCursor;
use bevy::prelude::*;
use byo::props::FromProps;
use byo::protocol::MessageKind;
use byo::tree::arrange_children;

use crate::access::grabs::{KeyGrabProps, TouchGrabProps};
use crate::access::keys::KeyFilterProps;
use crate::access::look::{ColorFilterProps, ZoomProps};
use crate::access::pointers::{PointerFilterProps, PointerWatcherProps};
use crate::buffer::{self, BufferProps};
use crate::components::*;
use crate::events::drag::{self, DragProps, DragWatcherProps, Drags, HoldProps};
use crate::events::engine::{Ack, EngineHandle, EngineInput};
use crate::events::seat::{
    KEYBOARD, KeyBindingsProps, POINTER, SeatInput, SeatMember, SeatProps, Seats,
};
use crate::events::shortcut::ShortcutProps;
use crate::font::{FontLibraryProps, FontProps};
use crate::frame::FrameRequests;
use crate::id_map::IdMap;
use crate::idle::{Idle, Wish};
use crate::io::{ByoBatch, StdoutEmitter};
use crate::locked;
use crate::measure::MeasureRequest;
use crate::native::{self, NativeProps};
use crate::parts;
use crate::props::layer::LayerProps;
use crate::props::text::TextProps;
use crate::props::tty::TtyProps;
use crate::props::view::ViewProps;
use crate::props::window::WindowProps;
use crate::scale::DisplaySettingsProps;
use crate::screens::guests::{self, GuestInput, GuestProps};
use crate::screens::{
    self, CopyProps, EdgeProps, Glides, InsetProps, OrientationProps, RemoteHand, RemoteInput,
    RemoteStep, ScreenSettingsProps, Screens, VirtualScreenProps, magnet, remote,
};
use crate::scroll_message::{Reveal, ScrollMessage};
use crate::style::look::{PaletteProps, SkinProps};
use crate::style::tailwind::class_order;
use crate::style::theme::{AppearanceProps, Made};
use crate::text::TextRequest;
use crate::transition::state::ActiveTransitions;
use crate::tree::{self, ByoNode};
use crate::tty::TtyState;

/// PreUpdate system: processes BYO batches and applies them to the ECS.
///
/// Has the world to itself, because each command has to see what the ones
/// before it did.
pub fn process_commands(world: &mut World, mut cursor: Local<MessageCursor<ByoBatch>>) {
    world.resource_scope(|world, batches: Mut<Messages<ByoBatch>>| {
        for batch in cursor.read(&batches) {
            debug!("processing batch of {} commands", batch.0.len());
            process_batch(world, &batch.0);
        }
    });
}

/// An open `{ ... }` block.
struct Block {
    /// The object that the block belongs to. `None` if it doesn't exist, in
    /// which case everything in the block is ignored.
    target: Option<Entity>,
    /// Children named in the block, and whether each was added by it.
    mentioned: Vec<(Entity, bool)>,
}

fn process_batch(world: &mut World, commands: &[byo::Command]) {
    let mut blocks: Vec<Block> = Vec::new();
    // What a `{` would refer to.
    let mut last: Option<Entity> = None;
    // Objects whose children may have to be put in another order.
    let mut unsorted: HashSet<Entity> = HashSet::new();

    for command in commands {
        let parent = blocks
            .last()
            .and_then(|b| b.target)
            .filter(|t| world.get_entity(*t).is_ok());
        let ignored = !blocks.is_empty() && parent.is_none();

        match command {
            byo::Command::Upsert { .. }
            | byo::Command::Patch { .. }
            | byo::Command::Destroy { .. }
                if ignored =>
            {
                last = None;
            }

            byo::Command::Upsert { kind, id, props } => {
                last = None;
                let Some((entity, added)) = upsert(world, kind, id, props, parent) else {
                    continue;
                };
                debug!("upsert {kind} {id:?} -> {entity:?}");
                unsorted.extend(world.get::<ByoNode>(entity).and_then(|n| n.parent));
                if let Some(block) = blocks.last_mut() {
                    block.mentioned.push((entity, added));
                }
                last = Some(entity);
            }

            byo::Command::Patch { id, props, .. } => {
                last = world.resource::<IdMap>().get_entity(id);
                let Some(entity) = last else {
                    warn!("@ on unknown object {id:?}");
                    continue;
                };
                if !props.is_empty() {
                    set_props(world, entity, props, false);
                }
                let own_parent = world.get::<ByoNode>(entity).and_then(|n| n.parent);
                unsorted.extend(own_parent);
                if let Some(block) = blocks.last_mut()
                    && own_parent == parent
                {
                    block.mentioned.push((entity, false));
                }
            }

            byo::Command::Destroy { id, .. } => {
                last = None;
                if let Some(entity) = world.resource::<IdMap>().get_entity(id) {
                    tree::destroy(world, entity);
                }
            }

            byo::Command::Push { slot } => {
                // The orchestrator resolves slots. Without one, treat their
                // content as ordinary children.
                let target = if slot.is_some() { parent } else { last };
                blocks.push(Block {
                    target,
                    mentioned: Vec::new(),
                });
                last = None;
            }

            byo::Command::Pop => {
                last = None;
                if let Some(Block {
                    target: Some(target),
                    mentioned,
                }) = blocks.pop()
                    && let Some(mut node) = world.get_mut::<ByoNode>(target)
                {
                    arrange_children(&mut node.children, &mentioned);
                    unsorted.insert(target);
                }
            }

            byo::Command::Ack { kind, seq, .. } if kind.as_str() == "frame" => {
                screens::answer_ack(world, *seq);
            }

            byo::Command::Ack { kind, seq, props } => {
                let ack = Ack::new(kind.clone(), *seq, props);
                // What an input method sent before it comes first.
                let inputs = world.get_resource::<Messages<SeatInput>>();
                if inputs.is_some_and(|m| m.iter_current_update_messages().next().is_some()) {
                    world.write_message(SeatInput::Ack(ack));
                } else if let Some(engine) = world.get_resource::<EngineHandle>() {
                    engine.send(EngineInput::Ack(ack));
                }
            }

            byo::Command::Request {
                kind,
                seq,
                targets,
                props,
            } if kind.as_str() == "measure" => {
                if let Some(target) = targets.first() {
                    world.write_message(MeasureRequest {
                        target: target.as_ref().to_string(),
                        seq: *seq,
                        index: prop_f32(props, "index").map(|i| i as usize),
                        is_upstream: props.iter().any(|p| p.key() == "upstream"),
                        is_fit: props.iter().any(|p| p.key() == "fit"),
                    });
                }
            }

            byo::Command::Request {
                kind,
                seq,
                targets,
                props,
            } if kind.as_str() == "places" => {
                let at = prop_f32(props, "x").zip(prop_f32(props, "y"));
                world.write_message(crate::access::places::PlacesRequest {
                    seq: *seq,
                    target: targets.first().map(ToString::to_string).unwrap_or_default(),
                    at: at.map(Vec2::from),
                });
                world.write_message(bevy::window::RequestRedraw);
            }

            byo::Command::Request { kind, seq, .. } if kind.as_str() == "buffer-formats" => {
                buffer::answer_formats(world, *seq);
            }

            byo::Command::Request {
                kind, seq, targets, ..
            } if kind.as_str() == "frame" => {
                if let Some(target) = targets.first() {
                    let mut requests = world.resource_mut::<FrameRequests>();
                    requests.waiting.push((target.to_string(), *seq));
                }
            }

            byo::Command::Request {
                kind,
                seq,
                targets,
                props,
            } if kind.as_str() == "screenshot" => {
                if let Some(target) = targets.first() {
                    crate::screenshot::ask(world, target.to_string(), *seq, props);
                }
            }

            byo::Command::Request {
                kind,
                seq,
                targets,
                props,
            } if matches!(kind.as_str(), "idle" | "active") => {
                let seat = targets.first().map(ToString::to_string).unwrap_or_default();
                let seat = match world.get_resource::<Seats>() {
                    Some(seats) => seats.full_name(&seat),
                    None => seat,
                };
                let after = prop_f32(props, "after").unwrap_or(0.0).max(0.0);
                let wish = match kind.as_str() {
                    // Longer ones are the same as never.
                    "idle" => Wish::Idle(Duration::from_millis(after.min(1e10) as u64)),
                    _ => Wish::Active,
                };
                let only_input = props.iter().any(|p| p.key() == "only-input");
                let mut idle = world.resource_mut::<Idle>();
                idle.ask(seat, *seq, wish, only_input);
            }

            byo::Command::Request {
                kind,
                seq,
                targets,
                props,
            } if kind.as_str() == "text-hit" => {
                if let Some(target) = targets.first() {
                    let point = |name| prop_f32(props, name).unwrap_or(0.0);
                    world.write_message(TextRequest::Hit {
                        target: target.to_string(),
                        seq: *seq,
                        point: Vec2::new(point("client-x"), point("client-y")),
                    });
                }
            }

            byo::Command::Request {
                kind,
                seq,
                targets,
                props,
            } if kind.as_str() == "text-move" => {
                let target = targets.first().map(ToString::to_string).unwrap_or_default();
                match TextRequest::new_move(*seq, target, props) {
                    Some(request) => drop(world.write_message(request)),
                    None => world
                        .resource::<StdoutEmitter>()
                        .frame(|em| byo::byo_write!(em, .text-move {*seq} error="invalid")),
                }
            }

            byo::Command::Request {
                kind, seq, targets, ..
            } if kind.as_str() == "typed" => {
                let keyboard = targets.first().map(ToString::to_string);
                let mut seats = world.resource_mut::<Seats>();
                seats.tell_when_typed(keyboard.unwrap_or_default(), *seq);
                world.write_message(bevy::window::RequestRedraw);
            }

            byo::Command::Request {
                kind, seq, targets, ..
            } if kind.as_str() == "selection" => {
                world.write_message(crate::terminal::SelectionRequest {
                    target: targets.first().map(ToString::to_string).unwrap_or_default(),
                    seq: *seq,
                });
            }

            byo::Command::Request {
                kind,
                seq,
                targets,
                props,
            } if kind.as_str() == "write" => {
                let data = props.iter().find_map(|p| match p {
                    byo::Prop::Value { key, value } if *key == "data" => Some(value.to_string()),
                    _ => None,
                });
                world.write_message(crate::terminal::WriteRequest {
                    target: targets.first().map(ToString::to_string).unwrap_or_default(),
                    seq: *seq,
                    data: data.unwrap_or_default(),
                });
            }

            // Tap copies of scroll events — apply scroll position from
            // another compositor to keep multi-compositor scroll in sync.
            byo::Command::Event {
                kind: byo::protocol::EventKind::Scroll,
                id,
                props,
                ..
            } if props
                .iter()
                .any(|p| matches!(p, byo::Prop::Boolean { key } if key == "tap")) =>
            {
                let sx = prop_f32(props, "scroll-x");
                let sy = prop_f32(props, "scroll-y");
                if sx.is_some() || sy.is_some() {
                    world.write_message(ScrollMessage::ScrollTo {
                        target: id.as_ref().to_string(),
                        x: sx,
                        y: sy,
                        external: true,
                        overflow_x: prop_f32(props, "scroll-overflow-x"),
                        overflow_y: prop_f32(props, "scroll-overflow-y"),
                    });
                }
            }

            byo::Command::Message {
                kind,
                target,
                props,
                ..
            } if native::is_ask(kind.as_str()) && native_window(world, target).is_some() => {
                if let Some(object) = native_window(world, target)
                    && let Some(ask) = native::Ask::new(kind.as_str(), props)
                {
                    world.write_message(native::Asked { object, ask });
                }
            }

            byo::Command::Message {
                kind,
                target,
                props,
                ..
            } if is_own_pointer(world, target) => {
                if let Some(step) = pointer_step(world, None, kind.as_str(), props) {
                    let is_remote = prop_flag(props, "remote");
                    let is_release = matches!(step, RemoteStep::Release(_));
                    // Only who is here can unlock it. Whatever is held is still let go of.
                    if is_remote
                        && !is_release
                        && world.contains_resource::<crate::locked::Locked>()
                    {
                        continue;
                    }
                    if matches!(step, RemoteStep::Press(_)) {
                        world.resource_mut::<RemoteHand>().is_last = is_remote;
                    }
                    if matches!(step, RemoteStep::Point(..) | RemoteStep::Move(_)) {
                        world.resource_mut::<RemoteHand>().is_drawn = prop_flag(props, "shown");
                    }
                    world.resource_mut::<RemoteInput>().0.push(step);
                }
            }

            byo::Command::Message {
                kind,
                target,
                props,
                ..
            } if guest(world, target).is_some() => {
                if let Some(entity) = guest(world, target)
                    && let Some(step) = pointer_step(world, Some(entity), kind.as_str(), props)
                    && let Some(mut input) = world.get_resource_mut::<GuestInput>()
                {
                    input.push(entity, step);
                }
            }

            byo::Command::Message { kind, target, .. }
                if matches!(kind.as_str(), "add" | "remove") =>
            {
                let id = target.split_once(':').map_or(&**target, |(_, id)| id);
                let wish = match kind.as_str() {
                    "add" => screens::Wish::Add,
                    _ => screens::Wish::Remove(id.to_owned()),
                };
                world.resource_mut::<Screens>().wishes.push(wish);
            }

            byo::Command::Message {
                kind: byo::protocol::MessageKind::ScrollTo,
                target,
                props,
                ..
            } => {
                world.write_message(ScrollMessage::ScrollTo {
                    target: target.as_ref().to_string(),
                    x: prop_f32(props, "x"),
                    y: prop_f32(props, "y"),
                    external: false,
                    overflow_x: None,
                    overflow_y: None,
                });
            }

            byo::Command::Message {
                kind: kind @ MessageKind::ScrollBy,
                target,
                props,
                ..
            } if is_keyboard(world, target) => {
                world.write_message(SeatInput::Message {
                    kind: kind.clone(),
                    target: target.to_string(),
                    props: props.clone(),
                });
            }

            byo::Command::Message {
                kind: byo::protocol::MessageKind::ScrollBy,
                target,
                props,
                ..
            } => {
                world.write_message(ScrollMessage::ScrollBy {
                    target: target.as_ref().to_string(),
                    dx: prop_f32(props, "dx").unwrap_or(0.0),
                    dy: prop_f32(props, "dy").unwrap_or(0.0),
                });
            }

            byo::Command::Message {
                kind,
                target,
                props,
                ..
            } if matches!(kind.as_str(), "select" | "extend" | "scroll") => {
                world.write_message(crate::terminal::TtyMessage {
                    target: target.to_string(),
                    kind: kind.as_str().to_owned(),
                    props: props.clone(),
                });
            }

            byo::Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "capture" => {
                if let Some(engine) = world.get_resource::<EngineHandle>() {
                    engine.send(EngineInput::Capture {
                        byo_id: target.to_string(),
                        pointer: prop_f32(props, "pointer-id").map(|id| id as i64),
                    });
                }
            }

            byo::Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "carry" => {
                if let Some(mut drags) = world.get_resource_mut::<Drags>() {
                    let pointer = prop_f32(props, "pointer-id").map(|id| id as i64);
                    drags.carry(target.to_string(), pointer);
                }
            }

            byo::Command::Message {
                kind: MessageKind::Reveal,
                target,
                props,
                ..
            } => {
                world.write_message(Reveal(
                    target.to_string(),
                    prop_f32(props, "index").map(|i| i as usize),
                ));
            }

            byo::Command::Message {
                kind:
                    kind @ (MessageKind::Focus
                    | MessageKind::Blur
                    | MessageKind::Text
                    | MessageKind::Compose
                    | MessageKind::Assign
                    | MessageKind::KeyDown
                    | MessageKind::KeyUp),
                target,
                props,
                ..
            } => {
                world.write_message(SeatInput::Message {
                    kind: kind.clone(),
                    target: target.to_string(),
                    props: props.clone(),
                });
            }

            _ => {}
        }
    }

    for entity in unsorted {
        tree::sort_children(world, entity);
    }
}

/// Create or update an object, in `parent` if there is one. An existing object
/// otherwise stays where it is. Returns the entity and whether it is new to its
/// parent.
fn upsert(
    world: &mut World,
    kind: &str,
    id: &str,
    props: &[byo::Prop],
    parent: Option<Entity>,
) -> Option<(Entity, bool)> {
    // Anonymous objects always create a new entity: they can't be referenced,
    // so they are never looked up or registered.
    let id = (id != byo::protocol::ANON).then_some(id);
    let existing = id.and_then(|id| world.resource::<IdMap>().get_entity(id));

    if let Some(entity) = existing
        && let Some(parent) = parent
        && tree::is_inside(world, parent, entity)
    {
        warn!("can't put {id:?} inside itself");
        return None;
    }

    let entity = match existing {
        Some(entity) if world.get::<ByoNode>(entity).is_some_and(|n| n.kind == kind) => {
            set_props(world, entity, props, true);
            entity
        }
        _ => spawn_object(world, kind, id, props),
    };

    // An object of another type takes the place of the old one.
    if let Some(old) = existing
        && old != entity
    {
        let place = world.get::<ByoNode>(old).and_then(|n| n.parent).map(|p| {
            let siblings = &world
                .get::<ByoNode>(p)
                .expect("parents are objects")
                .children;
            (p, siblings.iter().position(|c| *c == old))
        });
        tree::destroy(world, old);
        if let Some((old_parent, index)) = place {
            tree::attach(world, entity, old_parent);
            if let Some(mut node) = world.get_mut::<ByoNode>(old_parent)
                && let Some(index) = index
                && let Some(new) = node.children.pop()
            {
                node.children.insert(index, new);
            }
        }
    }
    if let Some(id) = id {
        world.resource_mut::<IdMap>().insert(id.to_owned(), entity);
    }

    let added = parent.filter(|_| {
        world
            .get::<ByoNode>(entity)
            .is_some_and(|n| n.parent != parent)
    });
    if let Some(parent) = added {
        tree::attach(world, entity, parent);
    }
    tree::place_layer(world, entity);
    Some((entity, added.is_some()))
}

/// Replace all props of an object, or patch them.
fn set_props(world: &mut World, entity: Entity, props: &[byo::Prop], replace: bool) {
    let Some(mut changing) = world.get_mut::<ByoNode>(entity) else {
        return;
    };
    // What goes through the whole tree after each change of it shouldn't do that for any prop.
    let node = changing.bypass_change_detection();
    let of_node = |n: &ByoNode| (n.order_prop, n.class_order, n.z, n.order, n.screen.clone());
    let before = of_node(node);
    if replace {
        node.order_prop = None;
        node.class_order = None;
        node.z = 0;
        node.screen = None;
    }
    for prop in props {
        let value = match prop {
            byo::Prop::Value { value, .. } => Some(value.as_ref()),
            _ => None,
        };
        match prop.key() {
            "order" => node.order_prop = value.and_then(|v| v.parse().ok()),
            "class" => node.class_order = value.and_then(class_order),
            "z" => node.z = value.and_then(|v| v.parse().ok()).unwrap_or(0),
            "screen" => node.screen = value.map(str::to_owned),
            _ => {}
        }
    }
    node.order = node.order_prop.or(node.class_order).unwrap_or(0);
    let (order, is_root) = (node.order, node.parent.is_none());
    let kind = node.kind.clone();
    if of_node(node) != before {
        changing.set_changed();
    }
    // Objects without a parent aren't laid out with others, but may cover them.
    if is_root && world.get::<Node>(entity).is_some() {
        world.entity_mut(entity).insert(ZIndex(order));
    } else if !is_root {
        tree::lift(world, entity);
    }
    if matches!(kind.as_str(), "view" | "text" | "native") {
        native::keep_aria(world, entity, props, replace);
    }
    match kind.as_str() {
        "native-window" | "native" => {
            set_component::<NativeProps>(world, entity, props, replace);
            native::keep_screen(world, entity);
            let props = native::view_props(&kind, props, replace);
            set_component::<ViewProps>(world, entity, &props, replace);
        }
        "native-menu" | "native-dialog" | "native-item" | "native-player" | "native-task"
        | "media-player" => {
            set_component::<NativeProps>(world, entity, props, replace);
        }
        "view" => set_component::<ViewProps>(world, entity, props, replace),
        "lock" => {
            set_component::<ViewProps>(world, entity, props, replace);
            locked::update(world, props, replace);
        }
        "text" => set_component::<TextProps>(world, entity, props, replace),
        "layer" => {
            set_component::<LayerProps>(world, entity, props, replace);
            set_component::<ViewProps>(world, entity, props, replace);
            tree::place_layers_in(world, entity);
        }
        "window" => set_component::<WindowProps>(world, entity, props, replace),
        "buffer" => {
            set_component::<BufferProps>(world, entity, props, replace);
            buffer::update(world, entity);
        }
        "tty" => set_component::<TtyProps>(world, entity, props, replace),
        "keyboard" | "pointer" | "ime" => {
            set_component::<SeatMember>(world, entity, props, replace);
            set_component::<GuestProps>(world, entity, props, replace);
        }
        "seat" => set_component::<SeatProps>(world, entity, props, replace),
        "drag" => set_component::<DragProps>(world, entity, props, replace),
        "drag-watcher" => set_component::<DragWatcherProps>(world, entity, props, replace),
        "hold" => {
            set_component::<ViewProps>(world, entity, props, replace);
            set_component::<HoldProps>(world, entity, props, replace);
        }
        "appearance" => set_component::<AppearanceProps>(world, entity, props, replace),
        "display-settings" => {
            set_component::<DisplaySettingsProps>(world, entity, props, replace);
        }
        "screen-settings" => {
            set_component::<ScreenSettingsProps>(world, entity, props, replace);
        }
        "screen-inset" => set_component::<InsetProps>(world, entity, props, replace),
        "screen-orientation" | "orientation-sensor" => {
            set_component::<OrientationProps>(world, entity, props, replace);
        }
        "virtual-screen" => {
            set_component::<VirtualScreenProps>(world, entity, props, replace);
        }
        "screen-copy" => set_component::<CopyProps>(world, entity, props, replace),
        "screen-edge" => set_component::<EdgeProps>(world, entity, props, replace),
        "zoom" => set_component::<ZoomProps>(world, entity, props, replace),
        "color-filter" => set_component::<ColorFilterProps>(world, entity, props, replace),
        "key-filter" => set_component::<KeyFilterProps>(world, entity, props, replace),
        "pointer-filter" => set_component::<PointerFilterProps>(world, entity, props, replace),
        "pointer-watcher" => set_component::<PointerWatcherProps>(world, entity, props, replace),
        "key-grab" => set_component::<KeyGrabProps>(world, entity, props, replace),
        "touch-grab" => set_component::<TouchGrabProps>(world, entity, props, replace),
        "skin" => set_component::<SkinProps>(world, entity, props, replace),
        "palette" => set_component::<PaletteProps>(world, entity, props, replace),
        "shortcut" => set_component::<ShortcutProps>(world, entity, props, replace),
        "key-bindings" => set_component::<KeyBindingsProps>(world, entity, props, replace),
        "font" => set_component::<FontProps>(world, entity, props, replace),
        "font-library" => set_component::<FontLibraryProps>(world, entity, props, replace),
        _ => {}
    }
}

fn set_component<T: Component<Mutability = Mutable> + FromProps>(
    world: &mut World,
    entity: Entity,
    props: &[byo::Prop],
    replace: bool,
) {
    if let Some(mut component) = world.get_mut::<T>(entity) {
        if replace {
            *component = T::from_props(props);
        } else {
            component.apply_props(props);
        }
    }
}

/// Create the entity for a new object. It isn't in any parent yet.
fn spawn_object(world: &mut World, kind: &str, id: Option<&str>, props: &[byo::Prop]) -> Entity {
    let node = ByoNode::new(id, kind);
    let entity = match kind {
        "view" | "lock" | "hold" | "native" | "native-window" => {
            let entity = world.spawn((node, parts::view_parts())).id();
            if kind.starts_with("native") {
                world.entity_mut(entity).insert(NativeProps::default());
            }
            if kind == "lock" {
                world.entity_mut(entity).insert(locked::LOCK);
            }
            if kind == "hold" {
                world.entity_mut(entity).insert(HoldProps::default());
            }
            if let Some(id) = id
                && let Some(prop) = props.iter().find(|p| p.key() == "autofocus")
            {
                let seats = match prop {
                    byo::Prop::Value { value, .. } => value.to_string(),
                    _ => String::new(),
                };
                let id = id.to_owned();
                world.write_message(SeatInput::Autofocus { id, seats });
            }
            entity
        }
        "text" => {
            let props = TextProps::from_props(props);
            world.spawn((node, parts::text_parts(props))).id()
        }
        "layer" => {
            // `place_layer` adds the rest, which depends on where it is.
            let props = LayerProps::from_props(props);
            let parts = (ByoLayer, props, ViewProps::default());
            world.spawn((node, parts, parts::pointer_parts())).id()
        }
        "window" => {
            let parts = (
                ByoWindow,
                WindowProps::default(),
                Transform::IDENTITY,
                Visibility::default(),
                ActiveTransitions::default(),
            );
            world.spawn((node, parts)).id()
        }
        "tty" => {
            let props = TtyProps::from_props(props);
            let resolved = crate::style::resolve_tty_props(&props);
            let parts = (
                ByoTty,
                props,
                TtyState::new(80, 24, resolved.scrollback as usize),
                crate::kitty_gfx::placement::TtyPlacements::default(),
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    min_width: Val::ZERO,
                    min_height: Val::ZERO,
                    overflow: Overflow::clip(),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Start,
                    ..default()
                },
                parts::box_parts(),
            );
            world.spawn((node, parts)).id()
        }
        "native-menu" | "native-dialog" | "native-item" | "native-player" | "native-task"
        | "media-player" => world.spawn((node, NativeProps::default())).id(),
        "keyboard" | "ime" => world.spawn((node, SeatMember::default())).id(),
        "pointer" => {
            let parts = (SeatMember::default(), GuestProps::default());
            world.spawn((node, parts)).id()
        }
        "seat" => world.spawn((node, SeatProps::default())).id(),
        "clipboard" | "app" => world.spawn(node).id(),
        "screen-copy" => world.spawn((node, CopyProps::default())).id(),
        "screen-edge" => world.spawn((node, EdgeProps::default())).id(),
        "key-grab" => world.spawn((node, KeyGrabProps::default())).id(),
        "touch-grab" => world.spawn((node, TouchGrabProps::default())).id(),
        "screen-inset" => world.spawn((node, InsetProps::default())).id(),
        "appearance" | "display-settings" | "skin" | "palette" | "shortcut" | "key-bindings"
        | "zoom" | "color-filter" | "key-filter" | "pointer-filter" | "pointer-watcher"
        | "screen-settings" | "virtual-screen" | "screen-orientation" | "orientation-sensor" => {
            let mut all = world.query::<&Made>();
            let last = all.iter(world).map(|m| m.0).max().unwrap_or(0);
            let node = (node, Made(last + 1));
            match kind {
                "appearance" => world.spawn((node, AppearanceProps::default())),
                "display-settings" => world.spawn((node, DisplaySettingsProps::default())),
                "screen-settings" => world.spawn((node, ScreenSettingsProps::default())),
                "virtual-screen" => world.spawn((node, VirtualScreenProps::default())),
                "screen-orientation" | "orientation-sensor" => {
                    world.spawn((node, OrientationProps::default()))
                }
                "zoom" => world.spawn((node, ZoomProps::default())),
                "color-filter" => world.spawn((node, ColorFilterProps::default())),
                "key-filter" => world.spawn((node, KeyFilterProps::default())),
                "pointer-filter" => world.spawn((node, PointerFilterProps::default())),
                "pointer-watcher" => world.spawn((node, PointerWatcherProps::default())),
                "skin" => world.spawn((node, SkinProps::default())),
                "palette" => world.spawn((node, PaletteProps::default())),
                "key-bindings" => world.spawn((node, KeyBindingsProps::default())),
                _ => world.spawn((node, ShortcutProps::default())),
            }
            .id()
        }
        "drag" => world.spawn((node, drag::parts())).id(),
        "drag-watcher" => world.spawn((node, DragWatcherProps::default())).id(),
        "buffer" => {
            let parts = (BufferProps::default(), buffer::Picture::default());
            world.spawn((node, parts)).id()
        }
        "font" => world.spawn((node, FontProps::default())).id(),
        "font-library" => world.spawn((node, FontLibraryProps::default())).id(),
        _ => world.spawn((node, Node::default())).id(),
    };
    set_props(world, entity, props, true);
    entity
}

/// What scrolls with a controller is what has the focus.
fn is_keyboard(world: &World, target: &str) -> bool {
    let entity = world.resource::<IdMap>().get_entity(target);
    let node = entity.and_then(|e| world.get::<ByoNode>(e));
    node.is_some_and(|n| n.kind == KEYBOARD)
}

/// Whether it is the pointer of the seat here, which others can move
fn is_own_pointer(world: &World, target: &str) -> bool {
    let seats = world.get_resource::<Seats>();
    seats.is_some_and(|s| s.full_name(target) == s.own(POINTER))
}

/// What a pointer does: the mouse, or one that a program has made. With `snap`, it is moved with the stick of a controller, so it is
/// slower on some things, and glides to what is close if there is nothing else in the message.
fn pointer_step(
    world: &mut World,
    guest: Option<Entity>,
    kind: &str,
    props: &[byo::Prop],
) -> Option<RemoteStep> {
    let snaps = kind == "point" && prop_flag(props, "snap");
    let Some(step) = RemoteStep::from_message(kind, props) else {
        if snaps {
            world.resource_mut::<Glides>().start(guest);
            world.write_message(bevy::window::RequestRedraw);
        }
        return None;
    };
    world.resource_mut::<Glides>().stop(guest);
    if !snaps {
        return Some(step);
    }
    // Nothing has to show where the focus is now.
    let seats = world.get_resource::<Seats>();
    let seat = match guest {
        None => seats.and_then(|s| s.pointer_seat()).map(str::to_owned),
        Some(entity) => guests::seat(world, entity),
    };
    if let (Some(seat), Some(mut seats)) = (seat, world.get_resource_mut::<Seats>()) {
        seats.use_pointer(&seat);
    }
    let pointer = remote::whereabouts(world, guest).map(|(pointer, _)| pointer);
    let speed = pointer.map_or(1.0, |pointer| magnet::speed(world, &pointer));
    Some(match step {
        RemoteStep::Move(by) => RemoteStep::Move(by * speed),
        step => step,
    })
}

/// The `native-window` with this ID
fn native_window(world: &World, target: &str) -> Option<Entity> {
    let entity = world.resource::<IdMap>().get_entity(target)?;
    let node = world.get::<ByoNode>(entity)?;
    (node.kind == "native-window").then_some(entity)
}

/// The `pointer` with this ID, if someone else has made it
fn guest(world: &World, target: &str) -> Option<Entity> {
    let entity = world.resource::<IdMap>().get_entity(target)?;
    guests::is_one(world, entity).then_some(entity)
}

/// Whether there is a flag, which can have a value.
pub fn prop_flag(props: &[byo::Prop], key: &str) -> bool {
    props.iter().any(|p| match p {
        byo::Prop::Boolean { key: k } => k == key,
        byo::Prop::Value { key: k, value } => k == key && value != "false",
        _ => false,
    })
}

/// Extract a named f32 prop value from a prop slice.
fn prop_f32(props: &[byo::Prop], key: &str) -> Option<f32> {
    props.iter().find_map(|p| match p {
        byo::Prop::Value { key: k, value } if k.as_ref() == key => value.parse().ok(),
        _ => None,
    })
}
