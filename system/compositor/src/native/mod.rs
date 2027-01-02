//! What the platform has instead of us: a window for each `native-window`, and widgets that are `native`. See `ENGINE.md` and `platforms/WIDGETS.md`.
//!
//! Daemons only make these if there is a `native-widgets` object, which says which there are.

mod widgets;
pub(crate) mod windows;

use std::collections::BTreeMap;

use bevy::prelude::*;
use bevy::ui::UiSystems;
use byo::Prop;

pub use widgets::{
    Aria, Known, Measured, Measures, NativeProps, Placed, Room, Slot, Widget, Widgets, keep_aria,
};
pub use windows::{Ask, Asked, Shape, Told, WindowOf, WindowProps, is_ask};
#[cfg(feature = "windows")]
pub use windows::{read_shapes, read_theme};

use crate::io::StdoutEmitter;
use crate::plugin::ObjectsSet;
use crate::tree::ByoNode;

/// What the platform has, for `types` of `native-widgets`
#[derive(Resource, Clone, Debug, Default)]
pub struct Types(pub Vec<String>);

impl Types {
    /// What is left of it if someone wants to see our look: only windows, as there is no desktop that could have others, and what plays
    /// videos, which has no look. Where programs only see the files that people choose for them, the dialog for that has to be there, too.
    pub fn for_look(mut self, look: Option<&str>) -> Self {
        if look == Some("byo") {
            let only_sees_chosen = self.0.iter().any(|name| name == PHOTOS);
            let is_dialog =
                |name: &str| only_sees_chosen && matches!(name, "file-dialog" | "no-folder");
            self.0.retain(|name| !has_look(name) || is_dialog(name));
        }
        self
    }

    /// Whether something has the look of the platform. Windows always do.
    fn has_look(&self) -> bool {
        self.0.iter().any(|name| has_look(name))
    }
}

fn has_look(name: &str) -> bool {
    !matches!(name, "window" | "player" | "now-playing" | PHOTOS)
}

/// The platform has a picker for the photos on it, and gives programs only what someone has chosen. See “Dialogs” in `platforms/WIDGETS.md`.
const PHOTOS: &str = "photo-picker";

/// What people have chosen in the system around us. Whoever has the settings takes it, unless they have chosen something else here.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Surroundings {
    pub is_dark: Option<bool>,
    /// Such as `#3584e4`
    pub accent: Option<String>,
    /// Colors, fonts and sizes, by their names in themes
    pub palette: BTreeMap<String, String>,
}

/// Which keys people are used to here, as in `style` of `key-bindings`
const KEYS: &str = match cfg!(target_vendor = "apple") {
    true => "mac",
    false => "pc",
};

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
            (widgets::measure, widgets::place, widgets::make_room)
                .chain()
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
    // With a desktop of our own, that is up to us.
    if types.0.iter().any(|name| name == "window") {
        props.push(Prop::val("keys", KEYS));
    }
    if let Some(is_dark) = surroundings.is_dark {
        props.push(Prop::val(
            "color-scheme",
            if is_dark { "dark" } else { "light" },
        ));
    }
    // Our look has colors of its own, which everything in it goes with.
    if types.has_look() {
        let accent = surroundings.accent.as_deref();
        props.extend(accent.map(|a| Prop::val("accent", a)));
        props.push(Prop::val("theme", "platform"));
        let palette = surroundings.palette.iter();
        props.extend(palette.map(|(name, value)| Prop::val(name.clone(), value.clone())));
    }
    emitter.frame(|em| em.upsert("native-widgets", WIDGETS, &props));
    // Only some have a place for these.
    if types.is_changed() && types.0.iter().any(|name| name == "now-playing") {
        emitter.frame(|em| em.observe_many(&["media-player"]));
    }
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
        ) || !is_window && is_place(key)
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

/// Where a widget is, such as a row in a list, how it gets there, and whether people can drag it
fn is_place(key: &str) -> bool {
    matches!(
        key,
        "left"
            | "top"
            | "width"
            | "height"
            | "translate-x"
            | "translate-y"
            | "transition"
            | "enter"
            | "exit"
            | "draggable"
    )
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
