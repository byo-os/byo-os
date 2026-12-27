//! `lock`: nothing else is seen, or gets any input, while there is one. See `INPUT.md`.
//!
//! It doesn't end with the object, as whoever made that may have crashed. Only its prop `open` ends it.

use bevy::prelude::*;

use crate::commands::prop_flag;
use crate::events::engine::{CaptureState, EngineHandle, EngineInput};
use crate::screens::OnAllScreens;
use crate::tree::ByoNode;

/// What covers everything while the screen is locked. A `lock` is on top of it.
#[derive(Resource)]
pub struct Locked {
    curtain: Entity,
}

/// Pictures of what is dragged are below both.
pub const BELOW: GlobalZIndex = GlobalZIndex(i32::MAX - 2);
const CURTAIN: GlobalZIndex = GlobalZIndex(i32::MAX - 1);
pub const LOCK: GlobalZIndex = GlobalZIndex(i32::MAX);

/// A `lock` was made or replaced, or some of its props have changed.
pub fn update(world: &mut World, props: &[byo::Prop], replace: bool) {
    if prop_flag(props, "open") {
        if let Some(locked) = world.remove_resource::<Locked>() {
            world.despawn(locked.curtain);
            info!("the screen is unlocked");
        }
        return;
    }
    if world.contains_resource::<Locked>() || !replace {
        return;
    }
    let node = Node {
        position_type: PositionType::Absolute,
        width: Val::Percent(100.0),
        height: Val::Percent(100.0),
        ..default()
    };
    let curtain = world
        .spawn((
            node,
            BackgroundColor(Color::BLACK),
            CURTAIN,
            OnAllScreens,
            Pickable::default(),
        ))
        .id();
    world.insert_resource(Locked { curtain });
    info!("the screen is locked");
    // Whoever has a pointer that is pressed doesn't hear of it any more.
    let captures = world
        .get_resource::<CaptureState>()
        .map(CaptureState::snapshot);
    if let Some(engine) = world.get_resource::<EngineHandle>() {
        for (_, byo_id) in captures.unwrap_or_default() {
            engine.send(EngineInput::EntityDestroyed { byo_id });
        }
    }
}

/// Whether an object may be used now
pub fn is_usable(world: &World, entity: Entity) -> bool {
    if !world.contains_resource::<Locked>() {
        return true;
    }
    let node = |e: Entity| world.get::<ByoNode>(e);
    let mut path = std::iter::successors(Some(entity), |e| match node(*e) {
        Some(node) => node.parent,
        None => world.get::<ChildOf>(*e).map(ChildOf::parent),
    });
    path.any(|e| node(e).is_some_and(|n| n.kind == "lock"))
}
