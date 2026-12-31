//! Widgets of the platform. Whoever draws them says how large they want to be, and the layout is ours, as for everything else.

use std::collections::BTreeMap;

use bevy::prelude::*;
use bevy::ui::{ContentSize, Measure, MeasureArgs, NodeMeasure};
use byo::Prop;
use byo::props::FromProps;

use crate::props::view::ViewProps;
use crate::tree::ByoNode;

/// All props of a `native` or `native-window` as they were given, except for those of the layout
#[derive(Component, Clone, Debug, Default, PartialEq)]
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
                Prop::Remove { key } => {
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
pub struct Aria(pub BTreeMap<String, String>);

/// Keep what is new of these.
pub fn keep_aria(world: &mut World, entity: Entity, props: &[Prop], is_all: bool) {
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
            Prop::Remove { .. } => new.0.remove(key),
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

/// What was said about a widget the last time
#[derive(Component, Clone, Copy, PartialEq)]
pub struct Known {
    measured: Measured,
    scale: f32,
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
        Option<&mut ContentSize>,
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
    for (entity, own, props, view, _, mut node, size, known) in &mut widgets {
        if own.kind != "native" {
            continue;
        }
        let is_new = known.is_none_or(|k| k.scale != scale);
        if !is_new && !props.is_changed() && !view.is_changed() {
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
        if measured.insets != [0.0; 4] && node.padding != padding {
            node.padding = padding;
        }
        // The usual minimum of something in a row is its content.
        if let Some(min) = measured.min_width
            && node.min_width == Val::Auto
        {
            node.min_width = Val::Px(min);
        }
        let new = Known { measured, scale };
        if known == Some(&new) {
            continue;
        }
        commands.entity(entity).insert(new);
        if own.children.is_empty() {
            let wanted = Vec2::new(measured.width, measured.height) * scale;
            let measure = NodeMeasure::Custom(Box::new(Fixed(wanted.ceil())));
            match size {
                Some(mut size) => size.set(measure),
                None => {
                    let mut size = ContentSize::default();
                    size.set(measure);
                    commands.entity(entity).insert(size);
                }
            }
        } else {
            commands.entity(entity).remove::<ContentSize>();
        }
    }
}
