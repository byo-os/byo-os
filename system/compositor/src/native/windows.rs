//! `native-window` objects: each is a window of the platform, and a screen of its own for what is in it.

use std::collections::HashMap;

use bevy::ecs::entity::EntityHashMap;
use bevy::math::CompassOctant;
use bevy::prelude::*;
use bevy::window::{WindowCloseRequested, WindowFocused, WindowMode, WindowResizeConstraints};
use byo::Prop;

use super::widgets::NativeProps;
use crate::io::StdoutEmitter;
use crate::screens;
use crate::tree::ByoNode;

/// On a window: which object it is for
#[derive(Component, Clone, Debug, PartialEq)]
pub struct WindowOf {
    pub object: Entity,
    pub id: String,
    pub screen: String,
}

/// What an object says about its window
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowProps {
    pub title: String,
    pub size: Vec2,
    pub min: Vec2,
    pub max: Vec2,
    pub is_fixed: bool,
    pub app_id: Option<String>,
    /// The object of the window that it belongs to
    pub parent: Option<String>,
    pub is_modal: bool,
    /// `overlay` if the content goes below the title bar, or `none`
    pub decorations: Option<String>,
    pub has_no_minimize: bool,
    /// The title bar has a button with the menus of the app.
    pub has_menu_button: bool,
    pub is_waiting: bool,
}

/// Of windows that don't say how large they want to be
const USUAL: Vec2 = Vec2::new(800.0, 600.0);

impl WindowProps {
    pub fn new(props: &NativeProps) -> Self {
        let size = |w: &str, h: &str, usual: Vec2| {
            let limit = |v: f32| v.clamp(1.0, 16384.0);
            Vec2::new(
                props.number(w).map_or(usual.x, limit),
                props.number(h).map_or(usual.y, limit),
            )
        };
        let min = size("min-width", "min-height", Vec2::splat(120.0));
        let max = size("max-width", "max-height", Vec2::INFINITY).max(min);
        Self {
            title: props.get("title").unwrap_or_default().to_owned(),
            size: size("width", "height", USUAL).clamp(min, max),
            min,
            max,
            is_fixed: props.get("resizable") == Some("false"),
            app_id: props.get("app-id").map(str::to_owned),
            parent: props.get("parent").map(str::to_owned),
            is_modal: props.has("modal"),
            decorations: props.get("decorations").map(str::to_owned),
            has_no_minimize: props.get("minimizable") == Some("false"),
            has_menu_button: props.has("menu-button"),
            is_waiting: props.has("waiting"),
        }
    }

    fn apply(&self, old: Option<&Self>, window: &mut Mut<Window>, is_told: bool) {
        if window.title != self.title {
            window.title.clone_from(&self.title);
        }
        // People may have changed it since then.
        let has_new_size = old.is_none_or(|old| old.size != self.size);
        if has_new_size && (old.is_none() || !is_told) {
            let size = window.resolution.size();
            if (size - self.size).abs().max_element() > 0.5 {
                window.resolution.set(self.size.x, self.size.y);
            }
        }
        let limits = WindowResizeConstraints {
            min_width: self.min.x,
            min_height: self.min.y,
            max_width: self.max.x,
            max_height: self.max.y,
        };
        if window.resize_constraints != limits {
            window.resize_constraints = limits;
        }
        if window.resizable == self.is_fixed {
            window.resizable = !self.is_fixed;
        }
        let has_buttons = !self.has_no_minimize;
        if window.enabled_buttons.minimize != has_buttons {
            window.enabled_buttons.minimize = has_buttons;
        }
        let (is_overlay, is_bare) = match self.decorations.as_deref() {
            Some("overlay") => (true, false),
            Some("none") => (false, true),
            _ => (false, false),
        };
        // Only a Mac has such windows. Elsewhere, there is a title bar above it.
        if window.fullsize_content_view != is_overlay || window.decorations == is_bare {
            window.fullsize_content_view = is_overlay;
            window.titlebar_transparent = is_overlay;
            window.titlebar_show_title = !is_overlay;
            window.decorations = !is_bare;
        }
    }
}

/// The ID of the screen that is the window of an object
pub fn screen_of(id: &str) -> String {
    format!("window-{}", screens::id_of(id))
}

/// Something that is done to a window, not a state that it has
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    Minimize,
    Maximize,
    Restore,
    Fullscreen,
    /// In front of the others, with the focus
    Raise,
    /// It is dragged from now on, until the button is released.
    Move,
    Resize(CompassOctant),
}

pub fn is_ask(kind: &str) -> bool {
    Ask::new(kind, &[]).is_some()
}

impl Ask {
    pub fn new(kind: &str, props: &[Prop]) -> Option<Self> {
        let edge = props.iter().find_map(|p| match p {
            Prop::Value { key, value } if key == "edge" => Some(value.as_ref()),
            _ => None,
        });
        Some(match kind {
            "minimize" => Self::Minimize,
            "maximize" => Self::Maximize,
            "restore" => Self::Restore,
            "fullscreen" => Self::Fullscreen,
            "raise" => Self::Raise,
            "move" => Self::Move,
            "resize" => Self::Resize(match edge.unwrap_or("bottom-right") {
                "top" => CompassOctant::North,
                "top-right" => CompassOctant::NorthEast,
                "right" => CompassOctant::East,
                "bottom" => CompassOctant::South,
                "bottom-left" => CompassOctant::SouthWest,
                "left" => CompassOctant::West,
                "top-left" => CompassOctant::NorthWest,
                _ => CompassOctant::SouthEast,
            }),
            _ => return None,
        })
    }
}

/// Someone wants something of the window of an object.
#[derive(Message, Clone, Debug)]
pub struct Asked {
    pub object: Entity,
    pub ask: Ask,
}

/// Somebody else has the windows, and says how large they really are, which isn't always what was wanted.
#[derive(Resource)]
pub struct IsTold;

/// PreUpdate system: a window for each object, as it wants to have it.
pub fn open_and_close(
    objects: Query<(Entity, &ByoNode, Ref<NativeProps>)>,
    mut windows: Query<(Entity, &WindowOf, &mut Window)>,
    mut known: Local<EntityHashMap<WindowProps>>,
    is_told: Option<Res<IsTold>>,
    mut commands: Commands,
) {
    known.retain(|object, _| objects.contains(*object));
    for (window, of, _) in &windows {
        if !objects.contains(of.object) {
            commands.entity(window).try_despawn();
        }
    }
    for (object, node, props) in &objects {
        let Some(id) = node.id.as_deref().filter(|_| node.kind == "native-window") else {
            continue;
        };
        if !props.is_changed() && known.contains_key(&object) {
            continue;
        }
        let new = WindowProps::new(&props);
        let found = windows.iter_mut().find(|(_, of, _)| of.object == object);
        match found {
            Some((_, _, mut window)) => {
                new.apply(known.get(&object), &mut window, is_told.is_some());
            }
            None if !known.contains_key(&object) => {
                let mut window = Window {
                    resolution: (new.size.x as u32, new.size.y as u32).into(),
                    name: new.app_id.clone(),
                    ..default()
                };
                fill(&new, &mut window);
                let of = WindowOf {
                    object,
                    id: id.to_owned(),
                    screen: screen_of(id),
                };
                commands.spawn((window, of, Shape::default()));
            }
            None => {}
        }
        known.insert(object, new);
    }
}

/// The same as for one that is there already
fn fill(props: &WindowProps, window: &mut Window) {
    let mut world = World::new();
    let entity = world.spawn(std::mem::take(window)).id();
    if let Some(mut new) = world.get_mut::<Window>(entity) {
        props.apply(None, &mut new, false);
        *window = new.clone();
    }
}

/// PreUpdate system: do what was asked of windows.
pub fn do_asked(mut asked: MessageReader<Asked>, mut windows: Query<(&WindowOf, &mut Window)>) {
    for Asked { object, ask } in asked.read() {
        let found = windows.iter_mut().find(|(of, _)| of.object == *object);
        let Some((_, mut window)) = found else {
            continue;
        };
        match ask {
            Ask::Minimize => window.set_minimized(true),
            Ask::Maximize => {
                window.mode = WindowMode::Windowed;
                window.set_maximized(true);
            }
            Ask::Restore => {
                window.mode = WindowMode::Windowed;
                window.set_minimized(false);
                window.set_maximized(false);
            }
            Ask::Fullscreen => {
                window.mode = WindowMode::BorderlessFullscreen(MonitorSelection::Current);
            }
            Ask::Raise => {
                window.set_minimized(false);
                window.focused = true;
            }
            Ask::Move => window.start_drag_move(),
            Ask::Resize(edge) => window.start_drag_resize(*edge),
        }
    }
}

/// What only the platform knows about a window
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct Shape {
    pub is_maximized: bool,
    pub is_minimized: bool,
    /// How much its buttons and so on cover at the top, right, bottom and left of what is in it
    pub covered: [f32; 4],
    /// How wide those in the corners are, from the top left one clockwise
    pub corners: [f32; 4],
}

/// PreUpdate system: ask winit for it. Other hosts say it themselves.
#[cfg(feature = "windows")]
pub fn read_shapes(
    mut windows: Query<(Entity, &mut Shape), With<WindowOf>>,
    _main: bevy::ecs::system::NonSendMarker,
) {
    bevy::winit::WINIT_WINDOWS.with_borrow(|winit| {
        for (entity, mut shape) in &mut windows {
            let Some(window) = winit.get_window(entity) else {
                continue;
            };
            let (is_maximized, is_minimized) =
                (window.is_maximized(), window.is_minimized() == Some(true));
            if (shape.is_maximized, shape.is_minimized) != (is_maximized, is_minimized) {
                shape.is_maximized = is_maximized;
                shape.is_minimized = is_minimized;
            }
        }
    });
}

/// First system: whether the system is dark, which winit says for each window.
#[cfg(feature = "windows")]
pub fn read_theme(
    windows: Query<&Window, With<WindowOf>>,
    mut changes: MessageReader<bevy::window::WindowThemeChanged>,
    mut surroundings: ResMut<super::Surroundings>,
) {
    let new = changes.read().last().map(|change| change.theme);
    let first = || windows.iter().find_map(|window| window.window_theme);
    let new = new.or_else(|| surroundings.is_dark.is_none().then(first).flatten());
    if let Some(theme) = new {
        let is_dark = Some(theme == bevy::window::WindowTheme::Dark);
        if surroundings.is_dark != is_dark {
            surroundings.is_dark = is_dark;
        }
    }
}

/// What was said about windows, and which numbers events have
#[derive(Resource, Default)]
pub struct Told {
    sizes: EntityHashMap<(Vec2, &'static str, Shape)>,
    seqs: HashMap<String, u64>,
}

impl Told {
    pub fn next(&mut self, kind: &str) -> u64 {
        let seq = self.seqs.entry(kind.to_owned()).or_default();
        *seq += 1;
        *seq - 1
    }
}

/// First system: tell those who have made windows what someone does with them.
pub fn tell(
    windows: Query<(Entity, &WindowOf, &Window, &Shape)>,
    mut closed: MessageReader<WindowCloseRequested>,
    mut focused: MessageReader<WindowFocused>,
    mut told: ResMut<Told>,
    emitter: Option<Res<StdoutEmitter>>,
) {
    let Some(emitter) = emitter else {
        return;
    };
    let mut events: Vec<(&'static str, &str, Vec<Prop>)> = Vec::new();
    told.sizes.retain(|window, _| windows.contains(*window));
    for (entity, of, window, shape) in &windows {
        let size = window.resolution.size();
        let state = match window.mode {
            _ if shape.is_minimized => "minimized",
            WindowMode::Windowed if shape.is_maximized => "maximized",
            WindowMode::Windowed => "normal",
            _ => "fullscreen",
        };
        let new = (size, state, shape.clone());
        if size.min_element() < 1.0 || told.sizes.get(&entity) == Some(&new) {
            continue;
        }
        told.sizes.insert(entity, new);
        let four = |all: [f32; 4]| all.map(|v| v.to_string()).join(" ");
        let mut props = vec![
            Prop::val("width", size.x.round().to_string()),
            Prop::val("height", size.y.round().to_string()),
            Prop::val("state", state),
        ];
        for (name, all) in [
            ("safe-area", shape.covered),
            ("safe-corners", shape.corners),
        ] {
            props.extend((all != [0.0; 4]).then(|| Prop::val(name, four(all))));
        }
        events.push(("resize", &of.id, props));
    }
    for event in focused.read() {
        if let Ok((_, of, ..)) = windows.get(event.window) {
            let kind = if event.focused { "focus" } else { "blur" };
            events.push((kind, &of.id, Vec::new()));
        }
    }
    for event in closed.read() {
        if let Ok((_, of, ..)) = windows.get(event.window) {
            events.push(("close", &of.id, Vec::new()));
        }
    }
    for (kind, id, props) in events {
        // The engine numbers those of ordinary objects.
        let seq = told.next(kind);
        emitter.frame(|em| em.event(kind, seq, id, &props));
    }
}
