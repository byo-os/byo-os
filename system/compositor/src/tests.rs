//! Tests that run the compositor's systems without a window or GPU.

use std::fmt::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy::window::RequestRedraw;
use byo_orchestrator::process::ProcessId;
use byo_orchestrator::state::{Author, Changes, ObjectTree};
use byo_orchestrator::view::View;

use crate::components::LayerPlane;
use crate::id_map::IdMap;
use crate::io::ByoBatch;
use crate::kitty_gfx::store::KittyGfxImageStore;
use crate::render::layer::LayerRender;
use crate::tree::ByoNode;
use crate::*;

/// The compositor, minus what needs a display: Bevy's layout only.
fn app() -> App {
    app_with_emitter(io::StdoutEmitter::new())
}

/// What the compositor has written.
struct Output(Arc<Mutex<Vec<u8>>>);

impl Output {
    /// Wait until there is something, and take it.
    fn take(&self) -> String {
        for _ in 0..200 {
            let output = std::mem::take(&mut *self.0.lock().unwrap());
            if !output.is_empty() {
                return String::from_utf8(output).unwrap();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        String::new()
    }
}

fn app_with_output() -> (App, Output) {
    let (emitter, output) = io::StdoutEmitter::to_buffer();
    (app_with_emitter(emitter), Output(output))
}

fn app_with_emitter(emitter: io::StdoutEmitter) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin {
            file_path: "../../assets".into(),
            ..default()
        },
        bevy::input::InputPlugin,
        bevy::window::WindowPlugin {
            primary_window: Some(Window {
                resolution: (1280, 720).into(),
                ..default()
            }),
            exit_condition: bevy::window::ExitCondition::DontExit,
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
    app.init_asset::<TextureAtlasLayout>()
        .init_asset::<StandardMaterial>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            30,
        )))
        .insert_resource(plugin::WorldScale(0.001))
        .insert_resource(emitter.clone())
        .insert_resource(events::engine::spawn_engine(emitter, default()))
        .init_resource::<IdMap>()
        .init_resource::<KittyGfxImageStore>()
        .init_resource::<io::DeferredTtyEvents>()
        .init_resource::<scroll::ScrollPhysics>()
        .add_message::<ByoBatch>()
        .add_message::<RequestRedraw>()
        .add_plugins((measure::MeasurePlugin, scroll_message::ScrollMessagePlugin))
        .add_systems(Startup, (font::setup_font_store, tty::setup_root_tty));
    plugin::add_object_systems(&mut app);
    app.world_mut().spawn((
        Camera2d,
        Camera {
            computed: bevy::camera::ComputedCameraValues {
                target_info: Some(bevy::camera::RenderTargetInfo {
                    physical_size: UVec2::new(1280, 720),
                    scale_factor: 1.0,
                }),
                ..default()
            },
            ..default()
        },
    ));
    app.finish();
    app.cleanup();
    app.update();
    app
}

fn queue(app: &mut App, payload: &str) {
    let commands = byo::parser::parse(payload).unwrap();
    app.world_mut().write_message(ByoBatch(commands));
}

fn send(app: &mut App, payload: &str) {
    queue(app, payload);
    app.update();
    app.update();
}

fn find(app: &App, id: &str) -> Option<Entity> {
    app.world().resource::<IdMap>().get_entity(id)
}

/// The top-level object `id` and everything in it, as laid out by Bevy.
fn show(app: &App, id: &str) -> String {
    fn walk(world: &World, entity: Entity, out: &mut String) {
        let node = world.get::<ByoNode>(entity);
        if let Some(node) = node {
            let _ = write!(out, "{}", node.id.as_deref().unwrap_or("_"));
            if let Some(id) = &node.id {
                assert_eq!(world.resource::<IdMap>().get_entity(id), Some(entity));
            }
        }
        let mut children: Vec<Entity> = world
            .get::<Children>(entity)
            .map(|c| c.iter().collect())
            .unwrap_or_default();
        children.extend(world.get::<LayerRender>(entity).map(|l| l.ui_root));
        children.retain(|c| world.get::<LayerPlane>(*c).is_none());
        if node.is_none() || !children.is_empty() {
            out.push('(');
        }
        for (i, child) in children.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            walk(world, *child, out);
        }
        if node.is_none() || !children.is_empty() {
            out.push(')');
        }
    }
    let mut out = String::new();
    if let Some(entity) = find(app, id) {
        walk(app.world(), entity, &mut out);
    }
    out
}

fn count<T: Component>(app: &mut App) -> usize {
    app.world_mut().query::<&T>().iter(app.world()).count()
}

// -- messages ----------------------------------------------------------------

#[test]
fn measure_answers_with_the_layout_of_this_frame() {
    let (mut app, output) = app_with_output();
    queue(
        &mut app,
        "+view a:v width=100 height=50 { +view a:c width=300 height=80 flex-shrink=0 }
         ?measure 0 a:v ?measure 1 a:nothing
         +layer a:l width=640 height=480 ?measure 2 a:l",
    );
    app.update();
    let out = output.take();
    assert!(
        out.contains(".measure 0 width=100.0 height=50.0 content-width=300.0"),
        "{out}"
    );
    assert!(out.contains(".measure 1 error="), "{out}");
    assert!(out.contains(".measure 2 width=640.0 height=480.0"), "{out}");
}

#[test]
fn scroll_messages_stay_within_bounds() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view a:v width=100 height=100 class=\"overflow-y-scroll\" {
           +view a:c width=100 height=300 flex-shrink=0
         }",
    );
    let v = find(&app, "a:v").unwrap();
    let y = |app: &App| app.world().get::<ScrollPosition>(v).unwrap().y;

    // The content grows in the same frame.
    send(&mut app, "@view a:c height=400 .scroll-to a:v y=1000");
    assert_eq!(y(&app), 300.0);
    let out = output.take();
    assert!(out.contains("!scroll 0 a:v"), "{out}");
    assert!(out.contains("scroll-y=300.0"), "{out}");

    // So that this works.
    send(&mut app, ".scroll-by a:v dy=-50");
    assert_eq!(y(&app), 250.0);
    assert!(output.take().contains("!scroll 1 a:v"));
}

// -- commands ----------------------------------------------------------------

#[test]
fn commands_see_the_ones_before_them() {
    let mut app = app();
    send(
        &mut app,
        "+view a { +view b } @view a { +view c } -view a +view a { +view b } @view a hidden",
    );
    assert_eq!(show(&app, "a"), "a(b)");
    assert_eq!(show(&app, "c"), "");

    // Props of an object that was created in the same batch.
    send(&mut app, "+view d width=5 @view d width=7");
    let node = app.world().get::<Node>(find(&app, "d").unwrap()).unwrap();
    assert_eq!(node.width, Val::Px(7.0));
}

/// Used to crash: the parent in the second batch was gone already.
#[test]
fn page_recreated_in_one_frame() {
    let mut app = app();
    send(&mut app, "+view page { +view x { +text t } }");
    queue(&mut app, "-view page +view page { +view x { +text t } }");
    queue(&mut app, "@view x { +text u } -view page");
    queue(&mut app, "+view page { +view x { +text v } }");
    app.update();
    assert_eq!(show(&app, "page"), "page(x(v))");
    assert_eq!(show(&app, "u"), "");
}

#[test]
fn top_level_upsert_keeps_parent() {
    let mut app = app();
    send(&mut app, "+view a { +view b +view c }");
    send(&mut app, "+view b width=1");
    assert_eq!(show(&app, "a"), "a(b c)");
}

#[test]
fn blocks_order_children() {
    let mut app = app();
    send(&mut app, "+view a { +view b +view c }");
    send(&mut app, "@view a { +view d @view b }");
    assert_eq!(show(&app, "a"), "a(d b c)");
    send(&mut app, "@view a { @view c @view d }");
    assert_eq!(show(&app, "a"), "a(c b d)");
    send(
        &mut app,
        "+view e { @view a { +view f } @view b { @view c } }",
    );
    assert_eq!(show(&app, "a"), "a(c b d f)");
}

#[test]
fn order_prop() {
    let mut app = app();
    send(
        &mut app,
        "+view a { +view b order=2 +view c order=1 +view d }",
    );
    assert_eq!(show(&app, "a"), "a(d c b)");
    send(&mut app, "@view b order=-1");
    assert_eq!(show(&app, "a"), "a(b d c)");
    // Without it, they are in document order again.
    send(&mut app, "@view b ~order +view c");
    assert_eq!(show(&app, "a"), "a(b c d)");
}

#[test]
fn another_type_replaces_the_object() {
    let mut app = app();
    send(&mut app, "+view a { +view b { +view x } +view c }");
    send(&mut app, "+text b content=hi");
    assert_eq!(show(&app, "a"), "a(b c)");
    assert_eq!(show(&app, "x"), "");
    let b = find(&app, "b").unwrap();
    assert_eq!(app.world().get::<Text>(b).unwrap().0, "hi");
}

#[test]
fn objects_cannot_be_inside_themselves() {
    let mut app = app();
    send(&mut app, "+view a { +view b }");
    send(
        &mut app,
        "@view b { +view a { +view c } } @view a { +view a }",
    );
    assert_eq!(show(&app, "a"), "a(b)");
    assert_eq!(show(&app, "c"), "");
}

#[test]
fn block_of_unknown_object_is_ignored() {
    let mut app = app();
    send(
        &mut app,
        "+view a @view nope { +view b { +view c } } +view d",
    );
    assert_eq!(show(&app, "a"), "a");
    assert_eq!(show(&app, "b"), "");
    assert_eq!(show(&app, "d"), "d");
}

#[test]
fn destroying_a_layer_destroys_all_of_it() {
    let mut app = app();
    // The first time, Bevy creates things that it keeps.
    send(&mut app, "+layer l { +view v { +text t } }");
    send(&mut app, "-layer l");
    let entities = app.world_mut().query::<Entity>().iter(app.world()).count();
    let images = app.world().resource::<Assets<Image>>().len();

    send(&mut app, "+window w { +layer l { +view v { +text t } } }");
    assert_eq!(show(&app, "w"), "w(l((v(t))))");
    assert_eq!(count::<LayerPlane>(&mut app), 1);
    send(&mut app, "-layer l");
    assert_eq!(show(&app, "v"), "");
    assert_eq!(show(&app, "w"), "w");

    send(&mut app, "+window w { +layer l { +view v { +text t } } }");
    send(&mut app, "-window w");
    app.update();
    assert_eq!(show(&app, "t"), "");
    assert_eq!(
        app.world_mut().query::<Entity>().iter(app.world()).count(),
        entities
    );
    assert_eq!(app.world().resource::<Assets<Image>>().len(), images);
}

// -- values that used to crash -----------------------------------------------

#[test]
fn view_removed_while_scrolling() {
    let mut app = app();
    send(
        &mut app,
        "+view v width=100 height=100 overflow-y=scroll { +view big height=1000 }",
    );
    let v = find(&app, "v").unwrap();
    app.world_mut()
        .resource_mut::<scroll::ScrollPhysics>()
        .on_raw_scroll(
            v, 0.0, 80.0, 1.0, 100.0, 1000.0, 100.0, 100.0, 0.0, 0.0, false, true,
        );
    app.update();
    assert!(app.world().get::<scroll::OverscrollState>(v).is_some());
    send(&mut app, "-view v");
}

#[test]
fn extreme_props() {
    let mut app = app();
    let sizes = [
        "0",
        "-5",
        "0.1",
        "1e30",
        "-1e30",
        "NaN",
        "inf",
        "-inf",
        "100%",
        "auto",
        "é",
        "4294967295",
        "x",
    ];
    for size in sizes {
        send(
            &mut app,
            &format!(
                "+layer l width={size} height={size} order={size} {{
                    +view lv width={size}
                }}
                +view v width={size} min-width=50 max-width={size} order={size}
                    border-radius={size} transition=\"all 30ms\" padding={size}
                    margin={size} border-width={size} gap={size} flex-grow={size} left={size}
                    class=\"p-[{size}] rounded-[{size}] text-[{size}]\" {{
                    +text t content=hello font-size={size} line-height={size}
                }}
                +tty y cols={size} rows={size} font-size={size} scrollback={size}"
            ),
        );
        send(
            &mut app,
            &format!(
                "@view v width=10 min-width={size} max-width=5 opacity={size}
                 @layer l height=10 @tty y ~cols ~rows"
            ),
        );
    }
    let layers = app.world_mut().query::<&LayerRender>();
    let images = app.world().resource::<Assets<Image>>();
    for layer in { layers }.iter(app.world()) {
        let size = images.get(&layer.image).unwrap().size();
        assert!(size.min_element() >= 1 && size.max_element() <= 8192);
    }
}

#[test]
fn odd_strings() {
    let mut app = app();
    for s in [
        "#é1", "#ééé", "#+f+f+f", "\\\"", "'", "\\\"\\\"", ",", "", "[", "-", "(", "é",
    ] {
        send(
            &mut app,
            &format!(
                "+view v background-color=\"{s}\" border-color=\"{s}\" class=\"bg-[{s}] w-[{s}] {s} p-{s} -{s} bg-{s}/{s} grid-cols-[{s}]\"
                    transition=\"{s}\" box-shadow=\"{s}\" border-radius=\"{s}\" background-image=\"{s}\" events=\"{s}\"
                 +text t color=\"{s}\" font-family=\"{s}\" class=\"text-[{s}] font-[{s}] {s}\" font-weight=\"{s}\" font-style=\"{s}\" content=\"{s}\"
                 +layer l class=\"{s} w-[{s}] rotate-[{s}] scale-{s}\" rotate=\"{s}\""
            ),
        );
    }
}

#[test]
fn wide_characters_in_a_tiny_tty() {
    let mut app = app();
    send(&mut app, "+tty y cols=1 rows=1");
    let tty = find(&app, "y").unwrap();
    for text in [
        "漢字漢字",
        "\n\n漢",
        "\x1b[5000;5000H漢",
        "\x1b[?7l漢漢\x1b[2J",
    ] {
        let mut state = app.world_mut().get_mut::<tty::TtyState>(tty).unwrap();
        state.feed(text.as_bytes());
        state.resize(0, 0);
        app.update();
    }
}

#[test]
fn bad_images() {
    let mut app = app();
    for payload in [
        // 65536 * 65536 * 4 overflows to 0.
        "a=t,f=32,s=65536,v=65536,i=1,q=2;",
        "a=t,f=24,s=2147483648,v=2,i=1,q=2;",
        // Wider than a texture can be.
        &format!("a=t,f=32,s=10000,v=1,i=1,q=2;{}", "A".repeat(53336)),
    ] {
        app.world_mut()
            .resource_mut::<io::DeferredTtyEvents>()
            .kitty_gfx
            .push((payload.into(), "/".into()));
        app.update();
        assert!(
            app.world()
                .resource::<KittyGfxImageStore>()
                .get(1)
                .is_none()
        );
    }

    // The highest ID, and then ones without.
    for id in ["i=4294967295,", "", ""] {
        app.world_mut()
            .resource_mut::<io::DeferredTtyEvents>()
            .kitty_gfx
            .push((
                format!("a=t,{id}f=32,s=1,v=1,q=2;AAAAAA==").into(),
                "/".into(),
            ));
    }
    app.update();
    let store = app.world().resource::<KittyGfxImageStore>();
    for id in [u32::MAX, 1, 2] {
        assert!(store.get(id).is_some(), "{id}");
    }
}

// -- live versus late --------------------------------------------------------

/// Random numbers that are the same on every run.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % n
    }
}

fn random_commands(rng: &mut Rng, depth: usize, out: &mut String) {
    for _ in 0..1 + rng.below(3) {
        let id = rng.below(8);
        let kind = ["view", "view", "view", "text", "layer"][rng.below(5)];
        let order = ["", "", "order=1", "order=-1", "~order"][rng.below(5)];
        let _ = match rng.below(6) {
            0 => write!(out, "-{kind} n{id} "),
            1 | 2 => write!(out, "@{kind} n{id} {order} "),
            _ => write!(out, "+{kind} n{id} {} ", order.replace("~order", "")),
        };
        if depth < 3 && !out.ends_with(&format!("-{kind} n{id} ")) && rng.below(2) == 0 {
            out.push_str("{ ");
            random_commands(rng, depth + 1, out);
            out.push_str("} ");
        }
    }
}

/// A compositor that follows what the orchestrator sends must show the same as
/// one that joins at that point.
#[test]
fn live_and_late_compositors_agree() {
    let author = Author {
        pid: ProcessId(1),
        name: "app",
        privileged: false,
    };
    for seed in 1..=12 {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ (seed << 20));
        let mut tree = ObjectTree::default();
        let mut live = app();
        let mut live_view = View::default();
        for kind in ["view", "text", "layer"] {
            live_view.observe(kind);
        }
        let mut history = String::new();
        for step in 0..40 {
            let mut payload = String::new();
            random_commands(&mut rng, 0, &mut payload);
            let _ = writeln!(history, "{payload}");
            let mut changes = Changes::default();
            let commands = byo::parser::parse(&payload).unwrap();
            tree.apply(author, &commands, &mut changes);
            let update = live_view.update(&tree, &changes);
            live.world_mut().write_message(ByoBatch(update));
            // Sometimes several batches arrive in one frame.
            if rng.below(3) > 0 {
                live.update();
            }
            if step % 10 != 9 {
                continue;
            }
            live.update();
            let mut late = app();
            let mut late_view = View::default();
            for kind in ["view", "text", "layer"] {
                late_view.observe(kind);
            }
            late.world_mut()
                .write_message(ByoBatch(late_view.reset(&tree)));
            late.update();
            for n in 0..8 {
                let id = format!("app:n{n}");
                assert_eq!(show(&live, &id), show(&late, &id), "seed {seed}\n{history}");
            }
            assert_eq!(count::<ByoNode>(&mut live), count::<ByoNode>(&mut late));
            assert_eq!(
                count::<LayerRender>(&mut live),
                count::<LayerPlane>(&mut live)
            );
        }
    }
}
