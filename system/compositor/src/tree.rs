//! The object tree as the compositor holds it.
//!
//! Every BYO object is an entity with a [`ByoNode`], which records its logical
//! parent and children in document order. Bevy's own hierarchy is derived from
//! that: it can differ, because children of a layer live under the layer's UI
//! root, because `order` changes the order they are laid out in, and because
//! parents can have children that aren't BYO objects (e.g. the rows of a tty).
//!
//! All functions change the world at once, so that later commands in the same
//! batch see the result.

use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::world::DeferredWorld;
use bevy::prelude::*;

use crate::events::engine::{EngineHandle, EngineInput};
use crate::id_map::IdMap;
use crate::props::layer::LayerProps;
use crate::props::view::ViewProps;
use crate::render::group::{Effects, Group, NestedLayer};
use crate::render::layer::{LayerRender, spawn_layer_render};
use crate::style::tailwind::TransformStyle;
use crate::transition::state::ActiveTransitions;

/// A BYO object's place in the object tree.
///
/// However the entity goes away, its ID is forgotten with it.
#[derive(Component, Debug)]
#[component(on_remove = forget_id)]
pub struct ByoNode {
    /// `None` for anonymous objects.
    pub id: Option<String>,
    pub kind: String,
    /// Siblings are laid out by this, and those that have the same in document
    /// order. It comes from the `order` prop, or else from the class.
    pub order: i32,
    pub order_prop: Option<i32>,
    pub class_order: Option<i32>,
    pub parent: Option<Entity>,
    /// Children in document order.
    pub children: Vec<Entity>,
}

impl ByoNode {
    pub fn new(id: Option<&str>, kind: &str) -> Self {
        Self {
            id: id.map(str::to_owned),
            kind: kind.to_owned(),
            order: 0,
            order_prop: None,
            class_order: None,
            parent: None,
            children: Vec::new(),
        }
    }
}

fn forget_id(mut world: DeferredWorld, context: HookContext) {
    let entity = context.entity;
    let Some(id) = world.get::<ByoNode>(entity).and_then(|n| n.id.clone()) else {
        return;
    };
    let Some(mut id_map) = world.get_resource_mut::<IdMap>() else {
        return;
    };
    if id_map.get_entity(&id) != Some(entity) {
        return;
    }
    id_map.remove_by_id(&id);
    // Release any pointer captures targeting this object.
    if let Some(engine) = world.get_resource::<EngineHandle>() {
        engine.send(EngineInput::EntityDestroyed { byo_id: id });
    }
}

/// Whether `entity` is `ancestor` or somewhere inside it.
pub fn is_inside(world: &World, entity: Entity, ancestor: Entity) -> bool {
    let mut current = Some(entity);
    while let Some(e) = current {
        if e == ancestor {
            return true;
        }
        current = world.get::<ByoNode>(e).and_then(|n| n.parent);
    }
    false
}

/// The entity that `child` has as its Bevy parent when it is in `parent`.
/// UI nodes in a layer go under its UI root, so that its camera renders them.
fn container(world: &World, parent: Entity, child: Entity) -> Entity {
    match world.get::<LayerRender>(parent) {
        Some(layer) if world.get::<Node>(child).is_some() => layer.ui_root,
        _ => parent,
    }
}

/// Make `child` the last child of `parent`, taking it out of the parent it has.
/// The caller makes sure that `parent` isn't inside `child`.
pub fn attach(world: &mut World, child: Entity, parent: Entity) {
    detach(world, child);
    if let Some(mut node) = world.get_mut::<ByoNode>(parent) {
        node.children.push(child);
    }
    if let Some(mut node) = world.get_mut::<ByoNode>(child) {
        node.parent = Some(parent);
    }
    let container = container(world, parent, child);
    // Among siblings, `sort_children` does what this does for the top level.
    world
        .entity_mut(child)
        .remove::<ZIndex>()
        .insert(ChildOf(container));
    place_layer(world, child);
}

/// Make a layer what it has to be where it is, if it isn't: a node in the layout of
/// its parent, or a plane in 3D space.
pub fn place_layer(world: &mut World, layer: Entity) {
    if world.get::<LayerProps>(layer).is_none() {
        return;
    }
    let parent = world.get::<ByoNode>(layer).and_then(|n| n.parent);
    let nested = parent.is_some_and(|parent| {
        let preserves_3d = world.get::<LayerRender>(parent).is_some()
            && world.get::<LayerProps>(parent).is_some_and(preserves_3d);
        let is_ui = world.get::<Node>(parent).is_some();
        is_ui || (world.get::<LayerRender>(parent).is_some() && !preserves_3d)
    });
    let is_nested = world.get::<NestedLayer>(layer).is_some();
    let is_plane = world.get::<LayerRender>(layer).is_some();

    if nested != is_nested || nested == is_plane {
        // What is in it moves along, and must not go away with the old root.
        let children = world.get::<ByoNode>(layer).map(|n| n.children.clone());
        let children = children.unwrap_or_default();
        for child in &children {
            world.entity_mut(*child).remove::<ChildOf>();
        }
        let mut entity = world.entity_mut(layer);
        if nested {
            entity.remove::<LayerRender>().insert((
                NestedLayer,
                Node::default(),
                BackgroundColor::default(),
                BorderColor::default(),
                BoxShadow::default(),
                Effects::default(),
                ActiveTransitions::default(),
            ));
        } else {
            entity.remove::<(NestedLayer, Group, Effects, ImageNode, BoxShadow)>();
            entity.remove_with_requires::<Node>();
            entity.insert(ActiveTransitions::default());
            let props = world.get::<LayerProps>(layer).cloned();
            let render = spawn_layer_render(world, &props.unwrap_or_default());
            world.entity_mut(layer).insert(render);
        }
        if let Some(mut props) = world.get_mut::<ViewProps>(layer) {
            props.set_changed();
        }
        for child in children {
            let container = container(world, layer, child);
            world.entity_mut(child).insert(ChildOf(container));
        }
        sort_children(world, layer);
        place_layers_in(world, layer);
    }

    // As a UI node, a layer is in the UI root of a plane that it is in.
    if let Some(parent) = parent {
        let wanted = container(world, parent, layer);
        if world.get::<ChildOf>(layer).map(|c| c.parent()) != Some(wanted) {
            world.entity_mut(layer).insert(ChildOf(wanted));
            sort_children(world, parent);
        }
        // A plane moves with what the layer is in: a window, or another plane.
        let around = world.get::<LayerRender>(parent).map_or(parent, |l| l.plane);
        if let Some(plane) = world.get::<LayerRender>(layer).map(|l| l.plane)
            && let Ok(mut plane) = world.get_entity_mut(plane)
        {
            plane.insert(ChildOf(around));
        }
    }
}

/// Do that for layers directly in an object.
pub fn place_layers_in(world: &mut World, parent: Entity) {
    let children = world.get::<ByoNode>(parent).map(|n| n.children.clone());
    for child in children.unwrap_or_default() {
        place_layer(world, child);
    }
}

fn preserves_3d(props: &LayerProps) -> bool {
    let class = TransformStyle::from_class(props.class.as_deref());
    let style = props.transform_style.as_deref();
    style.map_or(class.preserve_3d.unwrap_or(false), |s| s == "preserve-3d")
}

fn detach(world: &mut World, child: Entity) {
    let Some(mut node) = world.get_mut::<ByoNode>(child) else {
        return;
    };
    let Some(parent) = node.parent.take() else {
        return;
    };
    if let Some(mut node) = world.get_mut::<ByoNode>(parent) {
        node.children.retain(|c| *c != child);
    }
    world.entity_mut(child).remove::<ChildOf>();
    if let Some(plane) = world.get::<LayerRender>(child).map(|l| l.plane)
        && let Ok(mut plane) = world.get_entity_mut(plane)
    {
        plane.remove::<ChildOf>();
    }
}

/// Destroy an object with everything in it.
pub fn destroy(world: &mut World, entity: Entity) {
    detach(world, entity);
    world.despawn(entity);
}

/// Bring the Bevy children of `parent` in line with the order of its objects.
/// Children that aren't BYO objects come first.
pub fn sort_children(world: &mut World, parent: Entity) {
    let Some(node) = world.get::<ByoNode>(parent) else {
        return;
    };
    let mut sorted = node.children.clone();
    sorted.sort_by_key(|c| world.get::<ByoNode>(*c).map_or(0, |n| n.order));

    let mut containers = vec![parent];
    containers.extend(world.get::<LayerRender>(parent).map(|l| l.ui_root));
    for entity in containers {
        let Some(current) = world.get::<Children>(entity) else {
            continue;
        };
        let wanted: Vec<Entity> = current
            .iter()
            .filter(|c| world.get::<ByoNode>(*c).is_none())
            .chain(
                sorted
                    .iter()
                    .copied()
                    .filter(|c| container(world, parent, *c) == entity),
            )
            .collect();
        if !current.iter().eq(wanted.iter().copied()) {
            world.entity_mut(entity).replace_children(&wanted);
        }
    }
}
