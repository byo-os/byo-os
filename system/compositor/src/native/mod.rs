//! What the platform has instead of us: a window for each `native-window`, and widgets that are `native`. See `ENGINE.md` and `platforms/WIDGETS.md`.
//!
//! Daemons only make these if there is a `native-widgets` object, which says which there are.

mod widgets;
mod windows;

use bevy::prelude::*;
use bevy::ui::UiSystems;
use byo::Prop;

pub use widgets::{Aria, Measured, Measures, NativeProps, Widget, Widgets, keep_aria};
pub use windows::{
    Ask, Asked, Shape, Told, WindowOf, WindowProps, is_ask, read_shapes, read_theme,
};

use crate::io::StdoutEmitter;
use crate::plugin::ObjectsSet;
use crate::tree::ByoNode;

/// What the platform has, for `types` of `native-widgets`
#[derive(Resource, Clone, Debug, Default)]
pub struct Types(pub Vec<String>);

impl Types {
    /// What is left of it if someone wants to see our look: only windows, as there is no desktop that could have others.
    pub fn for_look(mut self, look: Option<&str>) -> Self {
        if look == Some("byo") {
            self.0.retain(|name| name == "window");
        }
        self
    }
}

/// What people have chosen in the system around us. Whoever has the settings takes it, unless they have chosen something else here.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Surroundings {
    pub is_dark: Option<bool>,
    /// Such as `#3584e4`
    pub accent: Option<String>,
}

/// The ID of the `native-widgets` object
const WIDGETS: &str = "widgets";

pub fn build(app: &mut App) {
    app.init_resource::<windows::Told>()
        .init_resource::<Surroundings>()
        .add_message::<Asked>()
        .add_systems(Update, announce)
        .add_systems(
            PreUpdate,
            (windows::open_and_close, windows::do_asked)
                .chain()
                .after(crate::commands::process_commands),
        )
        .add_systems(First, windows::tell)
        .add_systems(
            PostUpdate,
            widgets::measure
                .after(ObjectsSet)
                .before(UiSystems::Prepare),
        );
}

/// System: say what there is, once and whenever it changes.
fn announce(
    types: Option<Res<Types>>,
    surroundings: Res<Surroundings>,
    emitter: Option<Res<StdoutEmitter>>,
) {
    let (Some(types), Some(emitter)) = (types, emitter) else {
        return;
    };
    if types.0.is_empty() || !(types.is_changed() || surroundings.is_changed()) {
        return;
    }
    let mut props = vec![Prop::val("types", types.0.join(" "))];
    if let Some(is_dark) = surroundings.is_dark {
        props.push(Prop::val(
            "color-scheme",
            if is_dark { "dark" } else { "light" },
        ));
    }
    props.extend(
        surroundings
            .accent
            .as_deref()
            .map(|a| Prop::val("accent", a)),
    );
    emitter.frame(|em| em.upsert("native-widgets", WIDGETS, &props));
}

/// What of the props of a native object is for the layout, as if it were a view. Most of them mean something else there,
/// such as the `width` of a window.
pub fn view_props(kind: &str, props: &[Prop], is_new: bool) -> Vec<Prop> {
    let is_window = kind == "native-window";
    let is_layout = |key: &str| {
        matches!(
            key,
            "class"
                | "events"
                | "order"
                | "autofocus"
                | "focusable"
                | "focus-group"
                | "focus-over"
                | "accent"
                | "device"
        )
    };
    let mut new: Vec<Prop> = props
        .iter()
        .filter(|p| is_layout(p.key()) && !(is_window && p.key() == "class"))
        .cloned()
        .collect();
    let class = props.iter().find(|p| p.key() == "class");
    if is_window && (is_new || class.is_some()) {
        let own = match class {
            Some(Prop::Value { value, .. }) => value.as_ref(),
            _ => "",
        };
        // It is all that is in the window.
        let all =
            format!("absolute left-0 top-0 w-full h-full flex flex-col overflow-hidden {own}");
        new.push(Prop::val("class", all));
    }
    new
}

/// What is in a window of the platform is on the screen that is this window, whatever its props say.
pub fn keep_screen(world: &mut World, entity: Entity) {
    let Some(mut node) = world.get_mut::<ByoNode>(entity) else {
        return;
    };
    if node.kind == "native-window" {
        let screen = node.id.as_deref().map(windows::screen_of);
        if node.screen != screen {
            node.screen = screen;
        }
    }
}
