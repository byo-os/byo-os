//! Widgets of the platform. Whoever draws them says how large they want to be, and the layout is ours, as for everything else.

use std::collections::BTreeMap;

use bevy::prelude::*;
use bevy::ui::{ContentSize, InlineDirection, Measure, MeasureArgs, NodeMeasure};
use byo::Prop;
use byo::props::FromProps;

use crate::props::view::ViewProps;
use crate::tree::ByoNode;

/// All props of a `native` or `native-window` as they were given, except for those of the layout
#[derive(Component, Clone, Debug, Default, PartialEq)]
#[component(storage = "SparseSet")]
pub struct NativeProps(pub BTreeMap<String, String>);

impl FromProps for NativeProps {
    fn from_props(props: &[Prop]) -> Self {
        let mut new = Self::default();
        new.apply_props(props);
        new
    }

    fn apply_props(&mut self, props: &[Prop]) {
        for prop in props {
            match prop {
                Prop::Value { key, value } => {
                    self.0.insert(key.to_string(), value.to_string());
                }
                Prop::Boolean { key } => {
                    self.0.insert(key.to_string(), "true".to_owned());
                }
                Prop::Remove { key } | Prop::Refer { key, .. } => {
                    self.0.remove(&**key);
                }
            }
        }
        self.0.remove("class");
        self.0.remove("order");
    }
}

impl NativeProps {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    pub fn has(&self, key: &str) -> bool {
        self.get(key).is_some_and(|v| v != "false")
    }

    pub fn number(&self, key: &str) -> Option<f32> {
        self.get(key)?.parse().ok().filter(|n: &f32| n.is_finite())
    }
}

/// The `role` and all `aria-…` props of an object, which only screen readers need
#[derive(Component, Clone, Debug, Default, PartialEq)]
#[component(storage = "SparseSet")]
pub struct Aria(pub BTreeMap<String, String>);

/// The `slot` of an object, which says what it is in a widget
#[derive(Component, Clone, Debug, PartialEq)]
#[component(storage = "SparseSet")]
pub struct Slot(pub String);

/// Keep what is new of these.
pub fn keep_aria(world: &mut World, entity: Entity, props: &[Prop], is_all: bool) {
    let slot = props.iter().rev().find(|p| p.key() == "slot");
    match slot {
        Some(Prop::Value { value, .. }) => {
            let new = Slot(value.to_string());
            if world.get::<Slot>(entity) != Some(&new) {
                world.entity_mut(entity).insert(new);
            }
        }
        _ if slot.is_some() || is_all => {
            world.entity_mut(entity).remove::<Slot>();
        }
        _ => {}
    }
    let mut new = match world.get::<Aria>(entity) {
        Some(old) if !is_all => old.clone(),
        _ => Aria::default(),
    };
    for prop in props {
        let key = prop.key();
        if key != "role" && !key.starts_with("aria-") {
            continue;
        }
        match prop {
            Prop::Value { value, .. } => new.0.insert(key.to_owned(), value.to_string()),
            Prop::Boolean { .. } => new.0.insert(key.to_owned(), "true".to_owned()),
            Prop::Remove { .. } | Prop::Refer { .. } => new.0.remove(key),
        };
    }
    let old = world.get::<Aria>(entity);
    if old.map_or(!new.0.is_empty(), |old| *old != new) {
        world.entity_mut(entity).insert(new);
    }
}

/// One that has to be measured
pub struct Widget<'a> {
    pub entity: Entity,
    /// Such as `button`
    pub name: &'a str,
    pub props: &'a NativeProps,
    /// How many physical pixels there are for a logical one
    pub scale: f32,
}

/// How large a widget wants to be, in logical pixels
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Measured {
    pub width: f32,
    pub height: f32,
    /// It can be narrower than it wants to be, but not less than this. Without it, it can't.
    pub min_width: Option<f32>,
    /// What is around the content of one with something in it: top, right, bottom and left
    pub insets: [f32; 4],
}

/// Whoever knows how large widgets are. It is only asked by the thread that updates the engine.
pub trait Widgets {
    fn measure(&mut self, widget: &Widget) -> Measured;
}

/// Without a backend that has widgets, this is never asked.
#[derive(Default)]
pub struct Measures(pub Option<Box<dyn Widgets>>);

struct Fixed(Vec2);

impl Measure for Fixed {
    fn measure(&mut self, args: MeasureArgs) -> Vec2 {
        // A minimum isn't a size.
        let width = args.resolve_width().for_text(args.known_width).effective;
        let height = args.resolve_height().for_text(args.known_height).effective;
        Vec2::new(width.unwrap_or(self.0.x), height.unwrap_or(self.0.y))
    }
}

/// The platform has said where something is, instead of our layout, in logical pixels. See [`Input::Place`](crate::engine::Input).
#[derive(Component, Clone, Copy, Debug, PartialEq)]
#[component(storage = "SparseSet")]
pub struct Placed {
    pub at: [f32; 2],
    pub size: [Option<f32>; 2],
}

/// PostUpdate system: put these where they are, whatever their classes say.
pub fn place(mut nodes: Query<(&Placed, &mut Node), Or<(Changed<Placed>, Changed<Node>)>>) {
    for (placed, mut node) in &mut nodes {
        let [width, height] = placed.size.map(|s| s.map_or(Val::Auto, Val::Px));
        let new = Node {
            position_type: PositionType::Absolute,
            left: Val::Px(placed.at[0]),
            top: Val::Px(placed.at[1]),
            right: Val::Auto,
            bottom: Val::Auto,
            width,
            height,
            min_width: Val::Auto,
            min_height: Val::Auto,
            max_width: Val::Auto,
            max_height: Val::Auto,
            margin: UiRect::ZERO,
            ..node.clone()
        };
        node.set_if_neq(new);
    }
}

/// How much space there is before something, for what the platform has there, in logical pixels. See
/// [`Input::Room`](crate::engine::Input).
#[derive(Component, Clone, Copy, Debug, PartialEq)]
#[component(storage = "SparseSet")]
pub struct Room(pub f32);

/// PostUpdate system: leave that space.
pub fn make_room(mut nodes: Query<(&Room, &mut Node), Or<(Changed<Room>, Changed<Node>)>>) {
    for (room, mut node) in &mut nodes {
        let room = Val::Px(room.0);
        // In languages from right to left, it begins at the right.
        let is_rtl = node.direction == InlineDirection::Rtl;
        let now = if is_rtl {
            node.margin.right
        } else {
            node.margin.left
        };
        if now != room {
            match is_rtl {
                true => node.margin.right = room,
                false => node.margin.left = room,
            }
        }
    }
}

/// What was said about a widget the last time
#[derive(Component, Clone, Copy, PartialEq)]
#[component(storage = "SparseSet")]
pub struct Known {
    measured: Measured,
    scale: f32,
    is_empty: bool,
}

/// PostUpdate system: ask how large widgets are that are new or have changed.
#[allow(clippy::type_complexity)]
pub fn measure(
    measures: Option<NonSendMut<Measures>>,
    mut widgets: Query<(
        Entity,
        &ByoNode,
        Ref<NativeProps>,
        Ref<ViewProps>,
        &ComputedNode,
        &mut Node,
        &mut ContentSize,
        Option<&Known>,
    )>,
    scale: Res<crate::scale::Scale>,
    mut commands: Commands,
) {
    let Some(mut measures) = measures else {
        return;
    };
    let Some(measures) = &mut measures.0 else {
        return;
    };
    let scale = scale.drawn;
    for (entity, own, props, view, _, mut node, mut size, known) in &mut widgets {
        if own.kind != "native" {
            continue;
        }
        let is_new = known.is_none_or(|k| k.scale != scale);
        let is_empty = own.children.is_empty();
        let is_same = known.is_some_and(|k| k.is_empty == is_empty);
        if !is_new && is_same && !props.is_changed() && !view.is_changed() {
            continue;
        }
        let measured = match known {
            Some(known) if !is_new && !props.is_changed() => known.measured,
            _ => measures.measure(&Widget {
                entity,
                name: props.get("widget").unwrap_or_default(),
                props: &props,
                scale,
            }),
        };
        let [top, right, bottom, left] = measured.insets.map(Val::Px);
        let padding = UiRect {
            left,
            right,
            top,
            bottom,
        };
        let had_insets = known.is_some_and(|k| k.measured.insets != [0.0; 4]);
        if (had_insets || measured.insets != [0.0; 4]) && node.padding != padding {
            node.padding = padding;
        }
        // Our layout knows how large one is with something in it, but it has to be as large as without that.
        if !is_empty {
            let old = known.map(|k| k.measured);
            let mut least = |side: fn(&mut Node) -> &mut Val, new: f32, old: Option<f32>| {
                let own = *side(&mut node);
                if own == Val::Auto || old.is_some_and(|old| own == Val::Px(old)) {
                    let new = Val::Px(new);
                    if own != new {
                        *side(&mut node) = new;
                    }
                }
            };
            least(
                |n| &mut n.min_height,
                measured.height,
                old.map(|m| m.height),
            );
            if measured.min_width.is_none() {
                least(|n| &mut n.min_width, measured.width, old.map(|m| m.width));
            }
        }
        // The usual minimum of something in a row is its content.
        if let Some(min) = measured.min_width
            && node.min_width == Val::Auto
        {
            node.min_width = Val::Px(min);
        }
        let new = Known {
            measured,
            scale,
            is_empty,
        };
        if known == Some(&new) {
            continue;
        }
        commands.entity(entity).insert(new);
        if is_empty {
            let wanted = Vec2::new(measured.width, measured.height) * scale;
            size.set(NodeMeasure::Custom(Box::new(Fixed(wanted.ceil()))));
        } else {
            size.clear();
        }
    }
}
