//! The compositor without anything that draws, for hosts of other platforms. See `ENGINE.md`.
//!
//! It has the same systems as our own one. Only what is at the end differs: instead of a picture, there is a
//! [`Frame`] with what has changed.

pub(crate) mod collect;
mod handed;
mod input;
mod menus;
mod scene;
#[cfg(test)]
mod tests;

use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy::app::{AppExit, PluginsState};
use bevy::asset::AssetPlugin;
use bevy::camera::RenderTargetInfo;
use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;
use bevy::tasks::tick_global_task_pools_on_main_thread;
use bevy::window::{ExitCondition, RequestRedraw};
use byo::Prop;
use byo::protocol::MessageKind;

pub use input::{Input, Phase};
#[cfg(all(target_os = "linux", feature = "kms"))]
pub(crate) use input::{send, write};
pub use scene::{
    BoxLook, Dialog, Element, Font, FontId, Frame, GlyphRun, Gradient, GradientShape, ImageId,
    ImageLook, KeyLeft, Look, Mark, Menu, MenuItem, NodeId, OutlineLook, Picture, Player, Rgba,
    Shadow, Text, Typing, Widget, WindowAsk, WindowState,
};

pub use crate::native::{Measured, NativeProps, Widget as Asking, Widgets};

use crate::cursor::Shown;
use crate::events::config::EventSubscriptions;
use crate::events::seat::{SEAT, Seats};
use crate::io::{ByoBatch, Source, StdoutEmitter};
use crate::native::{
    self, Ask, Asked, Measures, Placed, Room, Surroundings, Types, WindowOf, WindowProps,
};
use crate::props::view::ViewProps;
use crate::tree::ByoNode;
use crate::wake::Waker;
use crate::{buffer, font, io, kitty_gfx, plugin, render, resize, scroll, tty};

/// What an engine needs from its host
pub struct Options {
    /// What the orchestrator says, and where the answers go. Usually stdin and stdout.
    pub input: Box<dyn Read + Send>,
    pub output: Box<dyn Write + Send>,
    /// There is something to do: call [`Engine::update`] soon, from the thread that has the engine.
    pub wake: Box<dyn Fn() + Send + Sync>,
    /// What the platform has, as in `platforms/WIDGETS.md`
    pub types: Vec<String>,
    /// How large these want to be
    pub widgets: Box<dyn Widgets>,
    /// The font that the platform uses for its own windows, such as `Cantarell`. `system-ui` asks the system for it. With our own
    /// look, it isn't used.
    pub font: Option<String>,
    /// Where our fonts are, if not in the usual place
    pub assets: Option<PathBuf>,
}

/// The daemon had this long to say what a widget shows after someone has used it.
const PATIENCE: Duration = Duration::from_secs(1);

pub struct Engine {
    app: App,
    /// Widgets that someone has used, and when they show again what their props say
    used: EntityHashMap<Instant>,
    cursor: String,
    is_dark: Option<bool>,
    is_rtl: bool,
    typing: Typing,
    /// The windows that the platform knows about
    told: EntityHashMap<WindowProps>,
}

/// The parts of Bevy that work without a display, and assets that nobody draws. Tests have them, too.
pub(crate) fn parts(app: &mut App, assets: PathBuf, primary: Option<Window>) {
    // There, Bevy would read them from the package of an app, and only if it had started the app itself.
    #[cfg(target_os = "android")]
    {
        use bevy::asset::AssetApp;
        use bevy::asset::io::{AssetSourceBuilder, AssetSourceId, file::FileAssetReader};
        let folder = assets.clone();
        let source = AssetSourceBuilder::new(move || Box::new(FileAssetReader::new(&folder)));
        app.register_asset_source(AssetSourceId::Default, source);
    }
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: assets.to_string_lossy().into_owned(),
            ..default()
        },
        bevy::input::InputPlugin,
        bevy::window::WindowPlugin {
            primary_window: primary,
            exit_condition: ExitCondition::DontExit,
            close_when_requested: false,
            ..default()
        },
        bevy::transform::TransformPlugin,
        bevy::image::ImagePlugin::default(),
        bevy::mesh::MeshPlugin,
        bevy::camera::CameraPlugin,
        bevy::text::TextPlugin,
        bevy::ui::UiPlugin,
        bevy::a11y::AccessibilityPlugin,
        bevy::picking::DefaultPickingPlugins,
    ));
    render::init_materials(app);
    app.init_asset::<TextureAtlasLayout>()
        .insert_resource(plugin::WorldScale(crate::WORLD_SCALE))
        .init_resource::<crate::id_map::IdMap>()
        .init_resource::<kitty_gfx::store::KittyGfxImageStore>()
        .init_resource::<buffer::Conversions>()
        .init_resource::<io::DeferredTtyEvents>()
        .init_resource::<scroll::ScrollPhysics>()
        .add_message::<ByoBatch>()
        .add_message::<RequestRedraw>()
        .add_plugins((
            crate::measure::MeasurePlugin,
            crate::text::MarksPlugin,
            crate::terminal::TerminalPlugin,
            crate::frame::FramePlugin,
            crate::idle::IdlePlugin,
            crate::screenshot::ScreenshotPlugin,
            crate::scroll_message::ScrollMessagePlugin,
        ));
}

/// The theme is that of a thread, and so are the widgets of the platform.
pub(crate) fn use_one_thread(app: &mut App) {
    let single = |schedule: &mut Schedule| {
        schedule.set_executor(bevy::ecs::schedule::SingleThreadedExecutor::new());
    };
    app.edit_schedule(PreUpdate, single)
        .edit_schedule(PostUpdate, single);
}

/// PostUpdate system: with only one window, the layout is as large as that. Bevy's renderer does this otherwise.
fn fit_camera(
    screens: Res<crate::screens::Screens>,
    mut camera: Single<&mut Camera, With<crate::screens::MainCamera>>,
) {
    let Some(main) = screens.main().filter(|_| screens.plane().is_none()) else {
        return;
    };
    let (physical_size, scale_factor) = (main.pixels, main.shown);
    let old = camera.computed.target_info.as_ref();
    if old.is_none_or(|i| i.physical_size != physical_size || i.scale_factor != scale_factor) {
        camera.computed.target_info = Some(RenderTargetInfo {
            physical_size,
            scale_factor,
        });
    }
}

/// Where the caret is in what has the focus, in logical pixels
fn caret_of(world: &World, field: Entity) -> Option<[f32; 4]> {
    let caret = crate::text::caret_inside(world, field)?;
    let node = world.get::<ComputedNode>(field)?;
    let from = world.get::<UiGlobalTransform>(field)?.try_inverse()?;
    let scale = node.inverse_scale_factor();
    let place = |point: Vec2| (from.transform_point2(point) + node.size() / 2.0) * scale;
    let caret = Rect::from_corners(place(caret.min), place(caret.max));
    Some([caret.min.x, caret.min.y, caret.width(), caret.height()])
}

impl Engine {
    pub fn new(options: Options) -> Self {
        let mut app = App::new();
        app.insert_resource(font::system_fonts())
            .insert_resource(Waker::new(options.wake))
            .insert_resource(StdoutEmitter::with(options.output))
            .insert_resource(Source::new(options.input))
            .insert_resource(crate::native::windows::IsTold);
        parts(
            &mut app,
            options.assets.unwrap_or_else(font::assets_dir),
            None,
        );
        let look = std::env::var("BYO_LOOK").ok();
        let is_ours = look.as_deref() == Some("byo");
        if let Some(font) = options.font.filter(|_| !is_ours) {
            app.insert_resource(font::UsualFont(font));
        }
        app.insert_resource(Types(options.types).for_look(look.as_deref()))
            .insert_non_send(Measures(Some(options.widgets)))
            .init_resource::<io::Received>()
            .init_resource::<resize::ResizeSeqCounter>()
            .init_resource::<render::cover::Cover>()
            .init_resource::<render::skip::NeedsFrame>()
            .init_resource::<collect::Known>()
            .init_resource::<handed::Handed>()
            .add_systems(
                Startup,
                (
                    font::setup_font_store,
                    plugin::setup_engine,
                    io::setup_io,
                    handed::observe,
                    tty::setup_root_tty,
                )
                    .chain(),
            )
            .add_systems(
                PreUpdate,
                io::process_stdin_events.before(crate::commands::process_commands),
            )
            .add_systems(
                PostUpdate,
                resize::emit_resize_events.after(bevy::ui::UiSystems::Layout),
            )
            .add_systems(
                PreUpdate,
                scroll::track_scroll_touch_phase.before(bevy::picking::PickingSystems::Hover),
            )
            .add_systems(
                PostUpdate,
                fit_camera
                    .after(crate::screens::fit_plane)
                    .before(bevy::ui::UiSystems::Prepare),
            )
            .add_systems(
                PostUpdate,
                buffer::soft::convert.before(bevy::asset::AssetEventSystems),
            )
            .add_systems(First, io::Pings::start_update)
            .add_systems(
                Last,
                (
                    handed::tell,
                    collect::collect,
                    menus::collect,
                    io::Pings::end_update,
                )
                    .chain(),
            );
        plugin::add_object_systems(&mut app);
        plugin::redraw_until_ready(&mut app);
        plugin::add_pointer_events(&mut app);
        plugin::add_seats(&mut app);
        // What fingers do on a touchpad is only told to those who ask AppKit themselves. It doesn't matter whose window that is.
        #[cfg(target_os = "macos")]
        crate::events::gesture::build_touchpads(&mut app);
        use_one_thread(&mut app);
        app.world_mut()
            .spawn((Camera2d, crate::screens::MainCamera));
        while app.plugins_state() == PluginsState::Adding {
            tick_global_task_pools_on_main_thread();
        }
        app.finish();
        app.cleanup();
        Self {
            app,
            used: EntityHashMap::default(),
            cursor: String::new(),
            is_dark: None,
            is_rtl: false,
            typing: Typing::default(),
            told: EntityHashMap::default(),
        }
    }

    /// Something that someone has done. It counts from the next update on.
    pub fn input(&mut self, input: Input) {
        match input {
            Input::Widget { node, event, props } => {
                self.widget_event(Entity::from_bits(node), &event, props);
                return;
            }
            Input::TakeFocus { node } => {
                let node = self.app.world().get::<ByoNode>(Entity::from_bits(node));
                if let Some(id) = node.and_then(|n| n.id.clone()) {
                    self.message(MessageKind::Focus, &id, Vec::new());
                }
                return;
            }
            Input::Text { text } => {
                self.type_text(MessageKind::Text, vec![Prop::val("text", text)]);
                return;
            }
            Input::Compose { text, caret } => {
                let caret = Prop::val("cursor", caret.to_string());
                self.type_text(MessageKind::Compose, vec![Prop::val("text", text), caret]);
                return;
            }
            Input::Surroundings {
                is_dark,
                accent,
                palette,
            } => {
                let mut old = self.app.world_mut().resource_mut::<Surroundings>();
                old.set_if_neq(Surroundings {
                    is_dark: Some(is_dark),
                    accent,
                    palette,
                });
                return;
            }
            Input::Open { paths, urls } => {
                let mut handed = self.app.world_mut().resource_mut::<handed::Handed>();
                handed.open(&paths, &urls);
                return;
            }
            Input::Share {
                text,
                url,
                title,
                paths,
            } => {
                let mut handed = self.app.world_mut().resource_mut::<handed::Handed>();
                handed.share([("text", text), ("url", url), ("title", title)], &paths);
                return;
            }
            Input::Menu { window, at } => {
                let world = self.app.world_mut();
                let mut windows = world.query::<&WindowOf>();
                let of = windows.iter(world).find(|of| of.object.to_bits() == window);
                let Some(id) = of.map(|of| of.id.clone()) else {
                    return;
                };
                let seq = world.resource_mut::<native::Told>().next("menu");
                let names = ["x", "y", "width", "height"].into_iter();
                let props: Vec<_> = names
                    .zip(at)
                    .map(|(name, v)| Prop::val(name, v.to_string()))
                    .collect();
                let emitter = world.resource::<StdoutEmitter>();
                emitter.frame(|em| em.event("menu", seq, &id, &props));
                return;
            }
            Input::Place { node, at, size } => {
                let entity = Entity::try_from_bits(node);
                let entity = entity.and_then(|e| self.app.world_mut().get_entity_mut(e).ok());
                let Some(mut entity) = entity.filter(|e| e.contains::<Node>()) else {
                    return;
                };
                let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
                let new = at.map(|at| Placed {
                    at: at.map(finite),
                    size: size.map(|s| s.map(|s| finite(s).max(0.0))),
                });
                match new {
                    Some(new) if entity.get() == Some(&new) => {}
                    Some(new) => {
                        entity.insert(new);
                    }
                    None => {
                        entity.remove::<Placed>();
                        // Its classes count again.
                        if let Some(mut view) = entity.get_mut::<ViewProps>() {
                            view.set_changed();
                        }
                    }
                }
                return;
            }
            Input::Room { node, start } => {
                let entity = Entity::try_from_bits(node);
                let entity = entity.and_then(|e| self.app.world_mut().get_entity_mut(e).ok());
                let Some(mut entity) = entity.filter(|e| e.contains::<Node>()) else {
                    return;
                };
                let new = Room(if start.is_finite() {
                    start.max(0.0)
                } else {
                    0.0
                });
                if new.0 > 0.0 {
                    entity.insert(new);
                } else if entity.take::<Room>().is_some()
                    && let Some(mut view) = entity.get_mut::<ViewProps>()
                {
                    // Its classes count again.
                    view.set_changed();
                }
                return;
            }
            Input::Restyle => {
                let world = self.app.world_mut();
                let mut widgets = world.query::<(Entity, &mut NativeProps)>();
                for (_, mut props) in widgets.iter_mut(world) {
                    props.set_changed();
                }
                return;
            }
            _ => {}
        }
        let world = self.app.world_mut();
        let mut windows = world.query::<(Entity, &WindowOf)>();
        let window = input.window();
        let window = windows
            .iter(world)
            .find(|(_, of)| of.object.to_bits() == window)
            .map(|(window, _)| window);
        if let Some(window) = window {
            input::write(world, window, input);
        }
    }

    /// The same as what comes from the orchestrator, such as from an input method there
    fn message(&mut self, kind: MessageKind, target: &str, props: Vec<Prop>) {
        let command = byo::Command::Message {
            kind,
            target: target.into(),
            props,
            body: None,
        };
        self.app.world_mut().write_message(ByoBatch(vec![command]));
    }

    /// Whatever has the focus gets text.
    fn type_text(&mut self, kind: MessageKind, mut props: Vec<Prop>) {
        let Some(seats) = self.app.world().get_resource::<Seats>() else {
            return;
        };
        let seat = seats.own(SEAT);
        if let Some(target) = seats.focus_of(&seat).map(str::to_owned) {
            props.push(Prop::val("seat", seat));
            self.message(kind, &target, props);
        }
    }

    /// Whether what has the focus takes text, if that is different from the last time
    fn typing(&mut self) -> Option<Typing> {
        let world = self.app.world();
        let seats = world.get_resource::<Seats>()?;
        let target = seats.focus_of(&seats.own(SEAT));
        let target = target.and_then(|id| world.resource::<crate::id_map::IdMap>().get_entity(id));
        let events = target.and_then(|e| world.get::<EventSubscriptions>(e));
        let takes_text =
            events.is_some_and(|s| s.get(&byo::protocol::EventKind::TextInput).is_some());
        let target = target.filter(|_| takes_text);
        let view = target.and_then(|e| world.get::<crate::props::view::ViewProps>(e));
        let new = Typing {
            is_on: takes_text,
            node: target.map(Entity::to_bits),
            caret: target.and_then(|e| caret_of(world, e)),
            purpose: view.and_then(|v| v.input_purpose.clone()),
        };
        (new != self.typing).then(|| {
            self.typing = new.clone();
            new
        })
    }

    /// Tell the daemon that has made a widget what someone does with it.
    fn widget_event(&mut self, node: Entity, event: &str, props: Vec<(String, String)>) {
        let world = self.app.world_mut();
        let Some(id) = world.get::<ByoNode>(node).and_then(|n| n.id.clone()) else {
            return;
        };
        let seat = world.get_resource::<Seats>();
        let seat = seat.map(|s| s.own(SEAT));
        let mut all: Vec<Prop> = seat.map(|s| Prop::val("seat", s)).into_iter().collect();
        all.extend(props.into_iter().map(|(key, value)| Prop::val(key, value)));
        let seq = world.resource_mut::<native::Told>().next(event);
        let emitter = world.resource::<StdoutEmitter>();
        emitter.frame(|em| em.event(event, seq, &id, &all));
        self.used.insert(node, Instant::now() + PATIENCE);
    }

    /// Do all that there is to do, and say what has to be drawn differently.
    pub fn update(&mut self) -> Frame {
        let now = Instant::now();
        let late: Vec<Entity> = self
            .used
            .extract_if(|_, until| *until <= now)
            .map(|(node, _)| node)
            .collect();
        self.app
            .world_mut()
            .resource_mut::<collect::Known>()
            .again
            .extend(late);

        // What the last update was about is on the screen now.
        crate::frame::answer_now(self.app.world_mut());
        self.app.update();

        let world = self.app.world_mut();
        let redraws = world.get_resource::<Messages<RequestRedraw>>();
        let is_moving = redraws.is_some_and(|m| m.iter_current_update_messages().next().is_some());
        let mut frame = std::mem::take(&mut world.resource_mut::<collect::Known>().frame);
        // Who waits for a frame gets to know about it with the next update.
        frame.is_moving = is_moving || crate::frame::is_awaited(world);
        let cursor = world.resource::<Shown>().0;
        if self.cursor != cursor {
            cursor.clone_into(&mut self.cursor);
            frame.cursor = Some(cursor.to_owned());
        }
        let theme = crate::style::theme::current();
        if self.is_rtl != theme.is_rtl {
            self.is_rtl = theme.is_rtl;
            frame.is_rtl = Some(theme.is_rtl);
        }
        let is_dark = Some(!theme.is_light);
        if self.is_dark != is_dark {
            self.is_dark = is_dark;
            frame.is_dark = is_dark;
        }
        frame.typing = self.typing();
        if let Some(mut seats) = self.app.world_mut().get_resource_mut::<Seats>() {
            frame.keys = seats.take_left();
        }
        self.windows(&mut frame);
        frame
    }

    fn windows(&mut self, frame: &mut Frame) {
        let world = self.app.world_mut();
        let mut asked = Vec::new();
        for ask in world.resource_mut::<Messages<Asked>>().drain() {
            asked.push((ask.object.to_bits(), WindowAsk::from(ask.ask)));
        }
        frame.asked = asked;
        let mut objects = world.query::<(Entity, &ByoNode, &NativeProps)>();
        let ids = world.resource::<crate::id_map::IdMap>();
        let mut there = Vec::new();
        for (entity, node, props) in objects.iter(world) {
            if node.kind != "native-window" {
                continue;
            }
            there.push(entity);
            let new = WindowProps::new(props);
            let known = self.told.get(&entity);
            if known == Some(&new) {
                continue;
            }
            let parent = new.parent.as_deref().and_then(|id| ids.get_entity(id));
            frame.windows.push(WindowState {
                id: entity.to_bits(),
                name: node.id.clone().unwrap_or_default(),
                title: new.title.clone(),
                size: new.size.to_array(),
                min: new.min.to_array(),
                max: new.max.to_array().map(|m| m.is_finite().then_some(m)),
                is_resizable: !new.is_fixed,
                can_minimize: !new.has_no_minimize,
                app_id: new.app_id.clone(),
                parent: parent.map(Entity::to_bits),
                is_modal: new.is_modal,
                decorations: new.decorations.clone(),
                has_menu_button: new.has_menu_button,
                is_waiting: new.is_waiting,
                is_new_size: known.is_none_or(|known| known.size != new.size),
            });
            self.told.insert(entity, new);
        }
        // Those with a parent come after it.
        frame.windows.sort_by_key(|w| w.parent.is_some());
        frame.closed.extend(
            self.told
                .extract_if(|entity, _| !there.contains(entity))
                .map(|(entity, _)| entity.to_bits()),
        );
    }

    /// When [`Self::update`] has to be called again at the latest, even if nothing happens
    pub fn next(&self) -> Option<Instant> {
        self.used.values().min().copied()
    }

    /// The orchestrator is gone, or wants this to end.
    pub fn is_over(&self) -> bool {
        self.app
            .should_exit()
            .is_some_and(|exit| exit == AppExit::Success || exit.is_error())
    }

    /// What was said last about a node
    pub fn node(&self, id: NodeId) -> Option<&Element> {
        self.app.world().resource::<collect::Known>().node(id)
    }
}

impl From<Ask> for WindowAsk {
    fn from(ask: Ask) -> Self {
        use bevy::math::CompassOctant as Edge;
        match ask {
            Ask::Minimize => Self::Minimize,
            Ask::Maximize => Self::Maximize,
            Ask::Restore => Self::Restore,
            Ask::Fullscreen => Self::Fullscreen,
            Ask::Raise => Self::Raise,
            Ask::Move => Self::Move,
            Ask::Resize(edge) => Self::Resize(match edge {
                Edge::North => "top",
                Edge::NorthEast => "top-right",
                Edge::East => "right",
                Edge::SouthEast => "bottom-right",
                Edge::South => "bottom",
                Edge::SouthWest => "bottom-left",
                Edge::West => "left",
                Edge::NorthWest => "top-left",
            }),
        }
    }
}
