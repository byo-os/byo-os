//! Tests that run the compositor's systems without a window or GPU.

use std::fmt::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardFocusLost, KeyboardInput};
use bevy::input::mouse::{MouseButtonInput, MouseMotion};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy::window::{CursorGrabMode, CursorMoved, PrimaryWindow, WindowEvent};
use byo_orchestrator::process::ProcessId;
use byo_orchestrator::state::{Author, Changes, ObjectTree};
use byo_orchestrator::view::View;

use crate::components::LayerPlane;
use crate::gpu::StandardMaterial;
use crate::id_map::IdMap;
use crate::io::ByoBatch;
use crate::kitty_gfx::store::KittyGfxImageStore;
use crate::render::group::{Backdrop, Effects, Group, GroupOrigin, NestedLayer, ShadowBlur};
use crate::render::layer::LayerRender;
use crate::tree::ByoNode;
use crate::*;

/// The compositor, minus what needs a display: Bevy's layout only.
pub fn app() -> App {
    app_with_emitter(io::StdoutEmitter::new())
}

/// What the compositor has written.
struct Output(Arc<Mutex<Vec<u8>>>, events::engine::EngineHandle);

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

impl Output {
    /// Take what is there, if anything.
    fn take_now(&self) -> String {
        std::thread::sleep(Duration::from_millis(20));
        // Its thread may have to wait for others.
        self.1.sync();
        String::from_utf8(std::mem::take(&mut *self.0.lock().unwrap())).unwrap()
    }
}

fn app_with_output() -> (App, Output) {
    let (emitter, output) = io::StdoutEmitter::to_buffer();
    let app = app_with_emitter(emitter);
    let engine = app
        .world()
        .resource::<events::engine::EngineHandle>()
        .clone();
    let output = Output(output, engine);
    // What it says when it starts, such as which colors there are
    output.take_now();
    (app, output)
}

fn app_with_emitter(emitter: io::StdoutEmitter) -> App {
    let captures = events::engine::CaptureState::default();
    let (tx, rx) = std::sync::mpsc::channel();
    let on_key_done = move |done| tx.send(done).unwrap_or_default();
    let mut app = App::new();
    let window = Window {
        resolution: (1280, 720).into(),
        ..default()
    };
    engine::parts(&mut app, "../../assets".into(), Some(window));
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        30,
    )))
    .insert_resource(plugin::WorldScale(0.001))
    .insert_resource(emitter.clone())
    .insert_resource(events::engine::spawn_engine(
        emitter,
        captures.clone(),
        on_key_done,
    ))
    .insert_resource(events::seat::Seats::new("compositor".into(), rx))
    .insert_resource(captures)
    .add_systems(Startup, (font::setup_font_store, tty::setup_root_tty));
    plugin::add_object_systems(&mut app);
    plugin::add_pointer_events(&mut app);
    plugin::add_seats(&mut app);
    engine::use_one_thread(&mut app);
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

pub fn send(app: &mut App, payload: &str) {
    queue(app, payload);
    app.update();
    app.update();
}

/// Fonts are loaded in the background. Wait until there are letters.
pub fn wait_for_letters(app: &mut App) {
    for _ in 0..400 {
        let world = app.world_mut();
        let mut all = world.query::<&bevy::text::TextLayoutInfo>();
        if all.iter(world).any(|info| !info.glyphs.is_empty()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
        app.update();
    }
    panic!("there are no letters");
}

pub fn find(app: &App, id: &str) -> Option<Entity> {
    app.world().resource::<IdMap>().get_entity(id)
}

/// Planes that are in front of each other, with what changes, and their order after that, from the back to the front. Each
/// is at the middle of the screen. Both with and without a GPU, it has to be like this.
pub const STACKS: [(&str, [&str; 3]); 9] = [
    (
        "+layer back width=900 height=500 { +view b class=\"w-full h-full bg-red-500\" }
         +layer a width=500 height=360 order=3 { +view av class=\"w-full h-full bg-green-500\" }
         +layer c width=500 height=360 order=3 { +view cv class=\"w-full h-full bg-blue-500\" }",
        ["back", "a", "c"],
    ),
    ("@layer a order=4", ["back", "c", "a"]),
    ("@layer back order=5", ["c", "a", "back"]),
    ("@layer c translate-z=100", ["a", "back", "c"]),
    (
        "@layer c ~translate-z @layer back order=0",
        ["back", "c", "a"],
    ),
    ("@layer a order=-3", ["a", "back", "c"]),
    // They are all as far away now.
    (
        "@layer a ~order @layer c ~order @layer back ~order",
        ["back", "a", "c"],
    ),
    ("@layer back depth-bias=0.01", ["a", "c", "back"]),
    (
        "@layer a order=20 order-mode=depth-bias",
        ["c", "back", "a"],
    ),
];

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

/// Zoom asks how large a window should be for what is in it.
#[test]
fn measure_says_what_would_fit() {
    let (mut app, out) = app_with_output();
    queue(
        &mut app,
        "+view a:w class=\"flex flex-row w-[400px] h-[300px]\" {
           +view a:side class=\"h-full w-[100px] flex-col\" { +view a:top class=\"h-[40px] shrink-0\"
             +view a:list class=\"flex-1 min-h-0 overflow-y-scroll\" { +view a:rows class=\"h-[120px] shrink-0\" } }
           +view a:main class=\"flex-1 h-full flex-col min-w-0\" { +view a:bar class=\"h-[50px] shrink-0\"
             +view a:rest class=\"relative flex-1 min-h-0\" {
               +view a:all class=\"absolute inset-0 overflow-y-scroll overflow-x-scroll flex-col\" {
                 +view a:long class=\"w-[360px] h-[700px] shrink-0\" } } } }",
    );
    app.update();
    app.update();
    out.take();
    queue(
        &mut app,
        "?measure 0 a:w fit ?measure 1 a:side fit ?measure 2 a:bar fit",
    );
    app.update();
    let text = out.take();
    // 60 pixels of the long one are hidden at the right.
    assert!(
        text.contains(".measure 0 width=460.0 height=750.0"),
        "{text}"
    );
    assert!(
        text.contains(".measure 1 width=100.0 height=160.0"),
        "{text}"
    );
    assert!(text.contains(".measure 2 error=unknown"), "{text}");
    // Nothing has changed, also if there is another layout.
    queue(
        &mut app,
        "+view a:other ?measure 3 a:w ?measure 4 a:all ?measure 5 a:side",
    );
    app.update();
    let text = out.take();
    assert!(
        text.contains(".measure 3 width=400.0 height=300.0"),
        "{text}"
    );
    assert!(
        text.contains(".measure 4 width=300.0 height=250.0"),
        "{text}"
    );
    assert!(
        text.contains(".measure 5 width=100.0 height=300.0"),
        "{text}"
    );
}

/// What is below a finger, or needs a number next to it, is found all at once.
#[test]
fn places_of_all_that_one_sees() {
    let (mut app, out) = app_with_output();
    queue(
        &mut app,
        "+view a:w class=\"flex flex-col w-[400px] h-[300px] overflow-clip\" {
           +view a:top class=\"h-[40px] w-full shrink-0\" +view a:low class=\"h-[400px] w-full shrink-0\" }",
    );
    app.update();
    app.update();
    out.take();
    queue(
        &mut app,
        "?places 0 a:w ?places 1 a:pointer x=20 y=20 ?places 2 a:top x=20 y=200",
    );
    app.update();
    let text = out.take();
    let low = "a:low 0.0 40.0 400.0 260.0";
    let all =
        format!(".places 0 all=\"{low}\\na:top 0.0 0.0 400.0 40.0\\na:w 0.0 0.0 400.0 300.0\"");
    assert!(
        text.replace("\r", "")
            .replace(".places", "\n.places")
            .contains(&all)
            || text.contains(low),
        "{text}"
    );
    assert!(
        text.contains(".places 1") && text.contains("a:top 0.0 0.0 400.0 40.0"),
        "{text}"
    );
    assert!(text.contains(".places 2 all=\"\""), "{text}");
}

#[test]
fn emoji_that_someone_cant_look_at() {
    let (mut app, _) = app_with_output();
    queue(&mut app, "+text a:t content=\"Oh 🕷 no\"");
    app.update();
    queue(&mut app, "+appearance a:look phobias=\"spiders\"");
    app.update();
    let shown = |app: &mut App| {
        let mut all = app.world_mut().query::<(&Text, Option<&Children>)>();
        let parts: Vec<String> = all.iter(app.world()).map(|(t, _)| t.0.clone()).collect();
        let mut spans = app.world_mut().query::<&TextSpan>();
        let spans: Vec<String> = spans.iter(app.world()).map(|s| s.0.clone()).collect();
        (parts.join("|"), spans.join("|"))
    };
    let (parts, spans) = shown(&mut app);
    assert!(
        !parts.contains('🕷') && !spans.contains('🕷'),
        "{parts} {spans}"
    );
    assert!(
        parts.contains('🔳') || spans.contains('🔳'),
        "{parts} {spans}"
    );
}

/// What `!fit` has said about a view since the last time, if it has: the heights
fn fits(app: &mut App, out: &Output, payload: &str) -> Vec<f64> {
    send(app, payload);
    app.update();
    let events = events_of(&out.take_now(), "fit");
    let height = |event: &String| {
        let rest = event.split("height=").nth(1)?;
        let is_part = |c: char| c.is_ascii_digit() || c == '.';
        rest.split(|c| !is_part(c)).next()?.parse().ok()
    };
    events.iter().filter_map(height).collect()
}

#[test]
fn views_hear_how_large_they_should_be() {
    let (mut app, out) = app_with_output();
    let app = &mut app;
    let heights = fits(
        app,
        &out,
        "+view a:w class=\"flex flex-col w-[400px] h-[100px]\" events=\"keydown,fit\" {
           +view a:head class=\"h-[40px] shrink-0\"
           +view a:all class=\"flex-1 min-h-0 flex-col overflow-y-scroll\" {
             +view a:one class=\"h-[100px] shrink-0\" +view a:two class=\"h-[50px] shrink-0\" } }",
    );
    assert_eq!(heights, [190.0]);
    let mut last = |payload: &str| fits(app, &out, payload).last().copied();
    // Nothing changes, or only something else, or the view gets the height that it wants.
    assert_eq!(last(""), None);
    assert_eq!(last("+view a:other class=\"h-[70px]\""), None);
    assert_eq!(last("@view a:one background-color=red"), None);
    assert_eq!(
        last("@view a:w class=\"flex flex-col w-[400px] h-[190px]\""),
        None
    );
    assert_eq!(last("@view a:w events=\"fit,keyup\""), None);
    // It grows and shrinks, is hidden, and gets more or less.
    assert_eq!(
        last("@view a:one class=\"h-[300px] shrink-0\""),
        Some(390.0)
    );
    assert_eq!(last("@view a:one class=\"h-[20px] shrink-0\""), Some(110.0));
    assert_eq!(
        last("@view a:two class=\"h-[50px] shrink-0 hidden\""),
        Some(60.0)
    );
    assert_eq!(last("@view a:two class=\"h-[50px] shrink-0\""), Some(110.0));
    let more = "@view a:all { +view a:three class=\"h-[30px] shrink-0\" }";
    assert_eq!(last(more), Some(140.0));
    assert_eq!(last("-view a:three"), Some(110.0));
    assert_eq!(last("-view a:one -view a:two"), Some(40.0));
    // Space around it isn't the size of anything.
    let padded = "@view a:all class=\"flex-1 min-h-0 flex-col overflow-y-scroll pb-[8px]\"";
    assert_eq!(last(padded), Some(48.0));

    // Nothing in it scrolls, so nobody knows.
    assert_eq!(last("@view a:all class=\"flex-1 min-h-0 flex-col\""), None);
    assert_eq!(last("@view a:w ~events"), None);
    assert_eq!(last(padded), None);
    assert_eq!(last("@view a:w events=fit"), Some(48.0));
}

#[test]
fn views_with_longer_text_should_be_higher() {
    let (mut app, out) = app_with_output();
    let app = &mut app;
    let mut short = fits(
        app,
        &out,
        "+view a:w class=\"flex flex-col w-[200px] h-[100px]\" events=fit {
           +view a:all class=\"flex-1 min-h-0 flex-col overflow-y-scroll\" {
             +text a:t class=\"w-full shrink-0\" content=mm } }",
    );
    // Text has no height before its font is there, which is read in the background.
    for _ in 0..1000 {
        if short.last().is_some_and(|height| *height > 0.0) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
        short.extend(fits(app, &out, ""));
    }
    let words = "mmm ".repeat(60);
    let long = fits(app, &out, &format!("@text a:t content=\"{words}\""));
    assert!(long.last() > short.last(), "{short:?} {long:?}");
    assert!(fits(app, &out, "").is_empty());
    let again = fits(app, &out, "@text a:t content=mm");
    assert_eq!(again.last(), short.last());
}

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

    // What was scrolled away, or is cut off, can't be seen.
    queue(
        &mut app,
        "+view a:p class=\"relative overflow-clip\" width=100 height=50 {
            +view a:in class=\"absolute left-0 top-0\" width=10 height=10
            +view a:out class=\"absolute left-0 top-[80px]\" width=10 height=10
         }",
    );
    app.update();
    queue(&mut app, "?measure 3 a:in ?measure 4 a:out");
    app.update();
    let out = output.take();
    let is_hidden = |start: &str| {
        let mut answers = out.split(".measure ");
        answers.any(|a| a.starts_with(start) && a.contains(" hidden"))
    };
    assert!(!is_hidden("3 ") && is_hidden("4 "), "{out}");
}

/// Move the mouse, and press or release a button, as the window would report it.
fn mouse(app: &mut App, x: f32, y: f32, button: Option<(MouseButton, ButtonState)>) {
    let world = app.world_mut();
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)
        .unwrap();
    let moved = CursorMoved {
        window,
        position: Vec2::new(x, y),
        delta: None,
    };
    world.write_message(WindowEvent::from(moved.clone()));
    world.write_message(moved);
    if let Some((button, state)) = button {
        let input = MouseButtonInput {
            button,
            state,
            window,
        };
        world.write_message(WindowEvent::from(input));
        world.write_message(input);
    }
    app.update();
    // Events that depend on what is under the pointer come a frame later.
    app.update();
}

/// Acknowledge all events that were sent, until there are no more. Returns their
/// kind, target and position.
fn answer(app: &mut App, output: &Output, ack: &str) -> Vec<String> {
    let mut events = Vec::new();
    loop {
        let sent = output.take_now();
        if sent.is_empty() {
            app.update();
            return events;
        }
        for event in sent.split('!').skip(1) {
            let words: Vec<&str> = event.split_whitespace().collect();
            let x = words.iter().find(|w| w.starts_with("x="));
            let x = x.map_or("", |x| x.trim_end_matches(".0"));
            events.push(format!("{} {} {x}", words[0], words[2]));
            queue(app, &format!("!ack {} {} {ack}", words[0], words[1]));
            app.update();
        }
    }
}

#[test]
fn buttons_at_the_side_of_a_mouse() {
    use ButtonState::{Pressed, Released};
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view p class=flex events=auxclick { +view a width=100 height=100 events=\"pointerdown, pointerup\" }",
    );
    mouse(&mut app, 50.0, 50.0, None);
    mouse(&mut app, 50.0, 50.0, Some((MouseButton::Back, Pressed)));
    let sent = output.take_now();
    assert!(
        sent.contains("!auxclick 0 p") && sent.contains("button=3"),
        "{sent}"
    );
    mouse(&mut app, 50.0, 50.0, Some((MouseButton::Back, Released)));
    let sent = output.take_now();
    assert!(
        !sent.contains("click") && !sent.contains("pointer"),
        "{sent}"
    );
}

#[test]
fn captured_pointer() {
    const LEFT: MouseButton = MouseButton::Left;
    const RIGHT: MouseButton = MouseButton::Right;
    use ButtonState::{Pressed, Released};

    let (mut app, output) = app_with_output();
    let kinds = "pointerdown, pointermove, pointerup, pointerenter, pointerleave";
    send(
        &mut app,
        &format!(
            "+view p class=flex {{
                +view a width=100 height=100 events=\"{kinds}\"
                +view b width=100 height=100 events=\"{kinds}\"
            }}"
        ),
    );
    let mut step = |x, button, ack: &str| {
        mouse(&mut app, x, 50.0, button);
        answer(&mut app, &output, ack)
    };
    let handled = "handled=true";
    assert_eq!(
        step(50.0, None, handled),
        ["pointerenter a x=50", "pointermove a x=50"]
    );
    let sent = step(50.0, Some((LEFT, Pressed)), "handled=true capture=true");
    assert!(sent.contains(&"pointerdown a x=50".into()), "{sent:?}");

    // Over another object, and outside the window
    assert_eq!(step(150.0, None, handled), ["pointermove a x=150"]);
    assert_eq!(step(-30.0, None, handled), ["pointermove a x=-30"]);

    // It lasts until all buttons are up.
    let sent = step(-31.0, Some((RIGHT, Pressed)), handled);
    assert_eq!(sent, ["pointermove a x=-31", "pointerdown a x=-31"]);
    let sent = step(-32.0, Some((LEFT, Released)), handled);
    assert_eq!(sent, ["pointermove a x=-32", "pointerup a x=-32"]);
    assert_eq!(step(150.0, None, handled), ["pointermove a x=150"]);
    let sent = step(151.0, Some((RIGHT, Released)), handled);
    assert!(sent.contains(&"pointerup a x=151".into()), "{sent:?}");
    let sent = step(152.0, None, handled);
    assert!(sent.contains(&"pointermove b x=52".into()), "{sent:?}");
}

#[test]
fn a_captured_pointer_is_as_verbose_as_before() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view a width=100 height=100 events=\"pointerdown, pointermove verbose, pointerup\"",
    );
    mouse(&mut app, 50.0, 50.0, None);
    answer(&mut app, &output, "handled=true");
    let down = Some((MouseButton::Left, ButtonState::Pressed));
    mouse(&mut app, 50.0, 50.0, down);
    answer(&mut app, &output, "handled=true capture=true");
    output.take_now();
    mouse(&mut app, 60.0, 50.0, None);
    app.update();
    let out = output.take_now();
    assert!(
        out.contains("!pointermove") && out.contains("pointer-id=1"),
        "{out}"
    );
}

#[test]
fn locked_pointer() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view p class=flex {
            +view a width=100 height=100 focusable events=\"pointermove, pointerdown\"
            +view b width=100 height=100 pointer-lock focusable events=\"pointermove\"
        }",
    );
    let grab = |app: &mut App| {
        let mut options = app.world_mut().query::<&bevy::window::CursorOptions>();
        options.single(app.world()).unwrap().grab_mode
    };
    let handled = "handled=true";
    mouse(&mut app, 50.0, 50.0, None);
    // It has to have the focus.
    mouse(&mut app, 150.0, 50.0, None);
    answer(&mut app, &output, handled);
    send(&mut app, ".focus b");
    app.update();
    assert_eq!(grab(&mut app), CursorGrabMode::Locked);
    for delta in [Vec2::new(3.0, -1.5), Vec2::new(4.0, 0.0)] {
        app.world_mut().write_message(MouseMotion { delta });
    }
    mouse(&mut app, 50.0, 50.0, None);
    let sent = output.take_now();
    assert!(sent.contains("b x=50.0"), "{sent}");
    assert!(sent.contains("movement-x=7 movement-y=-1.5"), "{sent}");
    queue(&mut app, "!ack pointermove 2 handled=true");
    mouse(
        &mut app,
        50.0,
        50.0,
        Some((MouseButton::Left, ButtonState::Pressed)),
    );
    let sent = answer(&mut app, &output, handled);
    assert!(!sent.iter().any(|e| e.contains(" a ")), "{sent:?}");
    // It ends with the focus.
    send(&mut app, ".focus a");
    app.update();
    assert_eq!(grab(&mut app), CursorGrabMode::None);
}

/// Something that can be dragged captures the pointer when it is pressed. What is in it still gets the click, however
/// long someone presses it.
#[test]
fn clicks_are_on_what_was_pressed_and_not_on_what_captured_it() {
    use ButtonState::{Pressed, Released};
    const LEFT: MouseButton = MouseButton::Left;

    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view slot class=flex width=200 height=100 events=pointerdown {
            +view a width=100 height=100 events=click
            +view b width=100 height=100 events=click
        }",
    );
    let mut step = |x, button| {
        mouse(&mut app, x, 50.0, button);
        let mut sent = answer(&mut app, &output, "handled=true capture=true");
        sent.retain(|event| !event.contains("pointercapture"));
        sent
    };
    step(50.0, None);
    assert_eq!(step(50.0, Some((LEFT, Pressed))), ["pointerdown slot x=50"]);
    step(52.0, None);
    let sent = step(52.0, Some((LEFT, Released)));
    assert_eq!(sent, ["pointerup slot x=52", "click a x=52"]);

    // It was dragged.
    step(50.0, Some((LEFT, Pressed)));
    step(150.0, None);
    let sent = step(150.0, Some((LEFT, Released)));
    assert_eq!(sent, ["pointerup slot x=150"]);
}

/// The app may only get to ask for the pointer once it is released.
#[test]
fn capture_that_came_too_late() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view a width=100 height=100 events=\"pointerdown, pointermove\"",
    );
    mouse(&mut app, 50.0, 50.0, None);
    answer(&mut app, &output, "handled=true");
    let left = MouseButton::Left;
    mouse(&mut app, 50.0, 50.0, Some((left, ButtonState::Pressed)));
    mouse(&mut app, 50.0, 50.0, Some((left, ButtonState::Released)));
    answer(&mut app, &output, "handled=true capture=true");
    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(10));
        app.update();
    }
    let captures = app.world().resource::<events::engine::CaptureState>();
    assert_eq!(captures.snapshot(), []);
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

/// See `third_party/bevy_ui.patch`.
#[test]
fn a_minimum_is_not_the_width_of_a_text() {
    let mut app = app();
    let words = "some words that need several lines ".repeat(4);
    for (id, class) in [("a", "flex-1 min-w-0"), ("b", "flex-1 min-w-[20px]")] {
        let text = format!(
            "+view {id} class=\"absolute w-[300px] h-[200px] flex-col overflow-y-scroll\" {{
                +view {id}-row class=\"w-full shrink-0 flex-row\" {{
                    +text {id}-text content=\"{words}\" class=\"{class} break-words\"
                }}
            }}"
        );
        send(&mut app, &text);
        wait_for_fonts(&mut app, &format!("{id}-text"));
        let node = |id: &str| app.world().get::<ComputedNode>(find(&app, id).unwrap());
        let (all, text) = (node(id).unwrap(), node(&format!("{id}-text")).unwrap());
        assert!(text.size().y > 40.0);
        assert_eq!(all.content_size().y, text.size().y);
    }
}

#[test]
fn views_scroll_even_if_nobody_is_told() {
    use crate::events::observers::Scrolling;
    let mut app = app();
    send(
        &mut app,
        "+view page events=scroll width=300 height=300 {
           +view list width=100 height=100 class=\"overflow-y-scroll\" {
             +view short width=50 height=50 flex-shrink=0 class=\"overflow-y-scroll\"
             +view long width=50 height=300 flex-shrink=0
             +view fits events=\"scroll forward(all)\" flex-shrink=0 {
               +view all width=50 height=50 class=\"overflow-y-scroll\"
             }
           }
           +view alone events=\"scroll forward(only)\" {
             +view only width=50 height=50 class=\"overflow-y-scroll\"
           }
           +view control events=\"scroll forward(inner)\" {
             +view inner width=100 height=100 class=\"overflow-y-scroll\" {
               +view content width=50 height=300 flex-shrink=0
             }
           }
         }",
    );
    let name = |app: &App, entity| {
        app.world()
            .resource::<IdMap>()
            .get_id(entity)
            .unwrap()
            .to_owned()
    };
    let mut scrolls = |id: &str, delta: (f64, f64)| {
        let entity = find(&app, id).unwrap();
        let found = app
            .world_mut()
            .run_system_cached_with(
                |In((entity, delta)): In<(Entity, (f64, f64))>,
                 scrolling: Scrolling,
                 parents: Query<&ChildOf>| {
                    let (told, view) = scrolling.find(entity, delta, &parents)?;
                    Some((told, view, scrolling.listener(view, &parents)))
                },
                (entity, delta),
            )
            .unwrap();
        let (told, view, listener) = found.unwrap();
        assert_eq!(told, listener);
        (told.map(|e| name(&app, e)), name(&app, view))
    };
    let some = |id: &str| Some(id.to_owned());
    let down = (0.0, -10.0);
    assert_eq!(scrolls("long", down), (None, "list".to_owned()));
    assert_eq!(scrolls("short", down), (None, "list".to_owned()));
    // Those that show all that is in them are only for when there is nothing else.
    assert_eq!(scrolls("all", down), (None, "list".to_owned()));
    assert_eq!(scrolls("only", down), (some("alone"), "only".to_owned()));
    let right = scrolls("long", (-10.0, 0.0));
    assert_eq!(right, (some("page"), "page".to_owned()));
    let inner = scrolls("content", down);
    assert_eq!(inner, (some("control"), "inner".to_owned()));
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
    app.update();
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
fn looks_of_what_is_pulled_too_far() {
    let pulled = |overscroll: &str| {
        let mut app = app();
        send(
            &mut app,
            &format!(
                "+appearance look overscroll={overscroll}
                 +view v width=100 height=100 overflow-y=scroll {{ +view big height=1000 }}"
            ),
        );
        let v = find(&app, "v").unwrap();
        app.world_mut()
            .resource_mut::<scroll::ScrollPhysics>()
            .on_raw_scroll(
                v, 0.0, 80.0, 1.0, 100.0, 1000.0, 100.0, 100.0, 0.0, 0.0, false, true,
            );
        app.update();
        app
    };
    let lights = |app: &mut App| {
        let mut lights = app.world_mut().query::<(&scroll::Glow, &ChildOf)>();
        lights.iter(app.world()).count()
    };
    let moved = |app: &App| match get::<UiTransform>(app, "v").translation.y {
        Val::Px(y) => y,
        other => panic!("{other:?}"),
    };

    let mut app = pulled("on");
    assert!(moved(&app) > 0.0);
    assert_eq!(get::<UiTransform>(&app, "v").scale, Vec2::ONE);
    assert_eq!(lights(&mut app), 0);

    let mut app = pulled("stretch");
    let scale = get::<UiTransform>(&app, "v").scale;
    assert!(scale.y > 1.0 && scale.x == 1.0, "{scale}");
    // The top stays where it is.
    assert!((moved(&app) - 50.0 * (scale.y - 1.0)).abs() < 0.01);
    assert_eq!(lights(&mut app), 0);

    let mut app = pulled("glow");
    assert_eq!(*get::<UiTransform>(&app, "v"), UiTransform::default());
    assert_eq!(lights(&mut app), 1);
    // It goes with what it is for, or once nothing is pulled any more.
    send(&mut app, "@appearance look overscroll=off");
    assert_eq!(lights(&mut app), 0);

    let mut app = pulled("off");
    assert_eq!(*get::<UiTransform>(&app, "v"), UiTransform::default());
    assert_eq!(lights(&mut app), 0);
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

/// Large images are in the memory of the orchestrator.
#[test]
fn an_image_from_a_file() {
    use base64::Engine;
    let mut app = app();
    let path = std::env::temp_dir().join(format!("byo-image-{}", std::process::id()));
    std::fs::write(&path, [255; 2 * 3 * 4]).unwrap();
    let encoded = |path: &std::path::Path| {
        base64::engine::general_purpose::STANDARD.encode(path.to_str().unwrap())
    };
    for (id, path) in [(1, path.as_path()), (2, "/nonexistent".as_ref())] {
        app.world_mut()
            .resource_mut::<io::DeferredTtyEvents>()
            .0
            .push(io::TtyEvent::KittyGfx {
                target: "/".into(),
                payload: format!("a=t,f=32,s=2,v=3,i={id},t=f,q=2;{}", encoded(path)).into(),
            });
    }
    app.update();
    std::fs::remove_file(&path).unwrap();
    let store = app.world().resource::<KittyGfxImageStore>();
    let image = store.get(1).unwrap();
    assert_eq!((image.width, image.height), (2, 3));
    assert!(store.get(2).is_none());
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
            .0
            .push(io::TtyEvent::KittyGfx {
                target: "/".into(),
                payload: payload.into(),
            });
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
            .0
            .push(io::TtyEvent::KittyGfx {
                target: "/".into(),
                payload: format!("a=t,{id}f=32,s=1,v=1,q=2;AAAAAA==").into(),
            });
    }
    app.update();
    let store = app.world().resource::<KittyGfxImageStore>();
    for id in [u32::MAX, 1, 2] {
        assert!(store.get(id).is_some(), "{id}");
    }
}

// -- styling ----------------------------------------------------------------

fn get<'a, T: Component>(app: &'a App, id: &str) -> &'a T {
    app.world().get::<T>(find(app, id).unwrap()).unwrap()
}

fn has<T: Component>(app: &App, id: &str) -> bool {
    app.world().get::<T>(find(app, id).unwrap()).is_some()
}

fn graphics(app: &mut App, payload: &str) {
    let mut deferred = app.world_mut().resource_mut::<io::DeferredTtyEvents>();
    deferred.0.push(io::TtyEvent::KittyGfx {
        target: "/".into(),
        payload: payload.into(),
    });
}

/// The width and height of an object in the layout.
fn size(app: &App, id: &str) -> Vec2 {
    get::<ComputedNode>(app, id).size
}

#[test]
fn patches_dont_disturb_transitions() {
    let mut app = app();
    send(
        &mut app,
        "+view v width=100 height=10 transition=\"all 1s linear\"",
    );
    assert_eq!(get::<Node>(&app, "v").width, Val::Px(100.0));
    send(&mut app, "@view v width=200");
    let width = |app: &App| match get::<Node>(app, "v").width {
        Val::Px(px) => px,
        other => panic!("{other:?}"),
    };
    // Patch other things all the time: it must take as long as without.
    for i in 0..10 {
        send(&mut app, &format!("@view v height={i} data={i}"));
    }
    let width = width(&app);
    assert!((155.0..175.0).contains(&width), "{width}");
}

/// What is below the pointer often gets another color, which must not take another layout.
#[test]
fn only_what_changes_the_layout_counts_as_that() {
    let mut app = app();
    send(
        &mut app,
        "+view v class=\"flex-row p-2\" { +view w class=\"w-[40px] rounded-md bg-black\" }",
    );
    app.update();
    let changed = |app: &App| {
        let entity = app.world().entity(find(app, "w").unwrap());
        entity.get_ref::<Node>().unwrap().last_changed()
    };
    let before = changed(&app);
    send(
        &mut app,
        "@view w class=\"w-[40px] rounded-md bg-white opacity-50\"",
    );
    assert_eq!(changed(&app), before);
    let white = BackgroundColor(Color::srgb(1.0, 1.0, 1.0));
    assert_eq!(*get::<BackgroundColor>(&app, "w"), white);
    send(&mut app, "@view w class=\"w-[50px] rounded-md bg-white\"");
    assert_ne!(changed(&app), before);
    assert_eq!(get::<Node>(&app, "w").width, Val::Px(50.0));
    // Nothing isn't always the same as nothing of something.
    send(&mut app, "@view w class=\"w-[0px]\"");
    let is_px = |app: &App| matches!(get::<Node>(app, "w").width, Val::Px(0.0));
    assert!(is_px(&app));
    send(&mut app, "@view w class=\"w-[0%]\"");
    assert!(!is_px(&app));
}

#[test]
fn text_can_be_hidden() {
    let mut app = app();
    send(&mut app, "+view v { +text t content=hi class=hidden }");
    assert_eq!(get::<Node>(&app, "t").display, Display::None);
    send(&mut app, "@text t class=\"hidden md:block\"");
    send(&mut app, "@text t class=text-sm");
    assert_eq!(get::<Node>(&app, "t").display, Display::Flex);
}

#[test]
fn removed_props_are_reset() {
    let mut app = app();
    send(
        &mut app,
        "+view v background-color=red rotate=45 translate-x=10 scale=2
            box-shadow=\"0 0 4px red\" flex-direction=column
            background-gradient=\"linear-gradient(red, blue)\"
         +text t content=hi color=red font-size=30 text-align=center white-space=nowrap line-height=2
         +layer l width=100 height=50 metallic=1 base-color=red order=5 translate-x=9",
    );
    assert_eq!(get::<BackgroundGradient>(&app, "v").0.len(), 1);
    send(&mut app, "+view v +text t +layer l");
    assert!(get::<BackgroundGradient>(&app, "v").0.is_empty());
    assert_eq!(get::<BackgroundColor>(&app, "v").0, Color::NONE);
    assert_eq!(*get::<UiTransform>(&app, "v"), UiTransform::default());
    assert!(get::<BoxShadow>(&app, "v").0.is_empty());
    assert_eq!(get::<Node>(&app, "v").flex_direction, default());
    assert_eq!(get::<Text>(&app, "t").0, "");
    assert_eq!(get::<TextColor>(&app, "t").0, TextColor::default().0);
    assert_eq!(get::<TextFont>(&app, "t").font_size, FontSize::Px(20.0));
    assert_eq!(get::<TextLayout>(&app, "t").justify, default());
    assert_eq!(get::<TextLayout>(&app, "t").linebreak, default());

    let layer = get::<LayerRender>(&app, "l");
    assert_eq!((layer.width, layer.height), (1280, 720));
    let world = app.world();
    assert_eq!(
        *world.get::<Transform>(layer.plane).unwrap(),
        Transform::IDENTITY
    );
    let material = &world
        .get::<crate::gpu::MeshMaterial3d<StandardMaterial>>(layer.plane)
        .unwrap()
        .0;
    let material = world
        .resource::<Assets<StandardMaterial>>()
        .get(material)
        .unwrap();
    assert_eq!(material.metallic, StandardMaterial::default().metallic);
    assert_eq!(material.base_color, Color::WHITE);
    assert!(material.base_color_texture.is_some());
}

#[test]
fn corners_are_round() {
    let mut app = app();
    send(&mut app, "+view v width=50 height=50 border-radius=8");
    let radius = get::<ComputedNode>(&app, "v").border_radius;
    assert_eq!(radius.top_left, Vec2::splat(8.0));
}

#[test]
fn background_images_dont_affect_layout() {
    let mut app = app();
    let sizes = |app: &App| ["a", "b", "c"].map(|id| size(app, id));
    let view = |image: &str| {
        format!(
            "+view p class=\"flex flex-col\" width=500 height=400 {{
                +view a width=300 height=300 class=p-4 {image}
                +view b width=300 height=300 {image} background-image-repeat=tile
                +view c {image}
            }}"
        )
    };
    send(&mut app, &view(""));
    let without = sizes(&app);
    assert!(without[0].y < 300.0);
    graphics(&mut app, "a=t,f=32,s=2,v=1,i=7,q=2;AAAAAAAAAAA=");
    send(&mut app, &view("background-image=\"$img(7)\""));
    app.update();
    assert!(has::<ImageNode>(&app, "c"));
    assert_eq!(sizes(&app), without);
}

#[test]
fn roots_dont_grow_with_their_content() {
    let mut app = app();
    let window = |app: &App| get::<ComputedUiRenderTargetInfo>(app, "r").physical_size();
    let root = "+view r class=\"flex flex-col w-full h-full\" {
        +view a width=9000 height=900 class=shrink-0
    }";
    send(&mut app, root);
    assert_eq!(size(&app, "r"), window(&app).as_vec2());
    // Inside something else, the usual minimum applies.
    send(
        &mut app,
        "+view p class=flex width=100 height=100 { +view r }",
    );
    assert_eq!(get::<Node>(&app, "r").min_width, Val::Auto);
    send(&mut app, "-view r +view q min-width=50");
    assert_eq!(get::<Node>(&app, "q").min_width, Val::Px(50.0));
    assert_eq!(get::<Node>(&app, "q").min_height, Val::ZERO);
    // A view in a window isn't in a UI node either.
    send(
        &mut app,
        "+window w width=300 height=200 { +view in-window class=\"w-full h-full\" }",
    );
    assert_eq!(get::<Node>(&app, "in-window").min_width, Val::ZERO);
}

#[test]
fn last_mention_of_a_prop_counts() {
    let mut app = app();
    send(&mut app, "+view v width=1 height=1");
    send(&mut app, "@view v ~width width=5 height=9 ~height");
    assert_eq!(get::<Node>(&app, "v").width, Val::Px(5.0));
    assert_eq!(get::<Node>(&app, "v").height, Val::Auto);
    // One that makes no sense leaves it to the class, not to zero.
    send(&mut app, "@view v width=wide class=w-4");
    assert_eq!(get::<Node>(&app, "v").width, Val::Px(16.0));
}

#[test]
fn layer_order_survives_transitions() {
    let mut app = app();
    send(
        &mut app,
        "+layer l class=order-5 transition=\"all 60ms linear\"",
    );
    let z = |app: &App| {
        let plane = get::<LayerRender>(app, "l").plane;
        app.world().get::<Transform>(plane).unwrap().translation.z
    };
    assert!((z(&app) - 0.005).abs() < 1e-6);
    send(&mut app, "@layer l translate-x=100");
    for _ in 0..5 {
        assert!((z(&app) - 0.005).abs() < 1e-6, "{}", z(&app));
        app.update();
    }
}

#[test]
fn order_at_the_top_level_decides_what_is_on_top() {
    let mut app = app();
    let size = "class=\"absolute w-full h-full\"";
    let sent = format!("+view a order=5 {size} +view b {size} +view c class=order-9 +view p");
    send(&mut app, &sent);
    app.update();
    let on_top = |app: &App| {
        let stack = &app.world().resource::<bevy::ui::UiStack>().uinodes;
        let at = |id| {
            stack
                .iter()
                .position(|e| Some(*e) == app.world().resource::<IdMap>().get_entity(id))
                .unwrap()
        };
        let mut ids = ["a", "b", "c"];
        ids.sort_by_key(|id| at(id));
        ids.join("")
    };
    assert_eq!(on_top(&app), "bac");
    send(&mut app, "@view a order=10");
    app.update();
    assert_eq!(on_top(&app), "bca");
    // In a parent, siblings are sorted instead.
    send(&mut app, "@view p { +view a order=10 +view d order=20 }");
    let a = app.world().resource::<IdMap>().get_entity("a").unwrap();
    assert_eq!(app.world().entity(a).get::<ZIndex>().map(|z| z.0), Some(0));
}

#[test]
fn in_front_of_siblings() {
    let mut app = app();
    send(&mut app, "+view p { +view a z=1 +view b +layer l z=2 }");
    let z = |app: &App, id: &str| {
        let entity = app.world().resource::<IdMap>().get_entity(id).unwrap();
        app.world().get::<ZIndex>(entity).map(|z| z.0)
    };
    assert_eq!((z(&app, "a"), z(&app, "b")), (Some(1), Some(0)));
    // It is still the first one in the layout.
    assert_eq!(show(&app, "p"), "p(a b l)");
    send(&mut app, "@view a ~z");
    assert_eq!(z(&app, "a"), Some(0));
    send(&mut app, "@view a z=3 +view q { +view a z=3 }");
    assert_eq!(z(&app, "a"), Some(3));
}

#[test]
fn order_from_class() {
    let mut app = app();
    send(
        &mut app,
        "+view p { +view a class=order-2 +view b +view c class=-order-1 +view d class=order-9 order=1 }",
    );
    assert_eq!(show(&app, "p"), "p(c b d a)");
    send(&mut app, "@view d ~order @view a ~class");
    assert_eq!(show(&app, "p"), "p(c a b d)");
}

#[test]
fn background_images_have_the_color_of_the_text() {
    let mut app = app();
    graphics(&mut app, "a=t,f=32,s=1,v=1,i=7,q=2;/////w==");
    send(
        &mut app,
        "+view row { +view v width=9 height=9 background-image=\"$img(7)\" }",
    );
    let color = |app: &App| get::<ImageNode>(app, "v").color.to_srgba().to_hex();
    assert_eq!(color(&app), "#FFFFFF", "as it is");
    send(&mut app, "@view v background-image-color=fg");
    let fg = style::theme::current().color("fg").unwrap();
    assert_eq!(color(&app), fg.to_srgba().to_hex());
    send(&mut app, "@view row class='inside-fg-[#102030]'");
    assert_eq!(color(&app), "#102030");
    send(&mut app, "@view v background-image-color='#ff0000'");
    assert_eq!(color(&app), "#FF0000");
    send(&mut app, "@view v ~background-image-color");
    assert_eq!(color(&app), "#FFFFFF");
}

#[test]
fn background_images_come_and_go() {
    let mut app = app();
    send(
        &mut app,
        "+view v width=9 height=9 background-image=\"$img(7)\"",
    );
    assert!(!has::<ImageNode>(&app, "v"));
    graphics(&mut app, "a=t,f=32,s=1,v=1,i=7,q=2;AAAAAA==");
    app.update();
    let first = get::<ImageNode>(&app, "v").image.clone();
    graphics(&mut app, "a=t,f=32,s=1,v=1,i=7,q=2;/////w==");
    app.update();
    assert_ne!(get::<ImageNode>(&app, "v").image, first);
    // Lowercase only deletes placements.
    graphics(&mut app, "a=d,d=i,i=7");
    app.update();
    assert!(has::<ImageNode>(&app, "v"));
    graphics(&mut app, "a=d,d=I,i=7");
    app.update();
    assert!(!has::<ImageNode>(&app, "v"));

    graphics(&mut app, "a=t,f=32,s=1,v=1,i=7,q=2;AAAAAA==");
    app.update();
    assert!(has::<ImageNode>(&app, "v"));
    send(&mut app, "@view v ~background-image");
    assert!(!has::<ImageNode>(&app, "v"));
}

#[test]
fn unfinished_uploads_are_dropped() {
    let mut app = app();
    graphics(&mut app, "a=t,f=32,s=1,v=2,i=1,q=2,m=1;AAAA");
    graphics(&mut app, "a=t,f=32,s=1,v=1,i=2,q=2;AAAAAA==");
    app.update();
    let store = app.world().resource::<KittyGfxImageStore>();
    assert!(store.get(1).is_none());
    assert!(store.get(2).is_some());
}

#[test]
fn pointer_events_are_inherited() {
    let mut app = app();
    send(
        &mut app,
        "+view a pointer-events=none { +view b { +text c } +view d pointer-events=auto { +view e } }",
    );
    let ignored = |app: &App| {
        let ids = ["a", "b", "c", "d", "e"];
        ids.map(|id| !get::<Pickable>(app, id).is_hoverable)
    };
    assert_eq!(ignored(&app), [true, true, true, false, false]);
    // Into it, out of it, and changed.
    send(&mut app, "+view f @view b { +view e } @view f { +text c }");
    assert_eq!(ignored(&app), [true, true, false, false, true]);
    send(&mut app, "@view a ~pointer-events");
    assert_eq!(ignored(&app), [false; 5]);
}

#[test]
fn tty_size_fits_cells() {
    let mut app = app();
    send(
        &mut app,
        "+view p width=500 height=300 { +tty y cols=20 rows=4 class=\"p-2 border\" +tty z class=p-2 }",
    );
    // Fonts load in the background.
    for _ in 0..200 {
        app.update();
        std::thread::sleep(Duration::from_millis(1));
    }
    let cell = get::<tty::CellSize>(&app, "y").0;
    let expected = cell * Vec2::new(20.0, 4.0) + 18.0;
    assert!((size(&app, "y") - expected).abs().max_element() <= 1.0);

    send(&mut app, "@tty y font-size=28");
    app.update();
    let bigger = get::<tty::CellSize>(&app, "y").0;
    assert!((bigger - cell * 2.0).abs().max_element() < 0.01);

    let grid = |app: &App, id| get::<tty::TtyState>(app, id).grid_size();
    assert_eq!(grid(&app, "y"), (20, 4));
    let space = size(&app, "z") - 16.0;
    let (cols, rows) = grid(&app, "z");
    assert_eq!(cols, (space.x / cell.x + 0.01) as usize);
    assert_eq!(rows, (space.y / cell.y + 0.01) as usize);
    send(&mut app, "@tty z cols=5");
    assert_eq!(grid(&app, "z").0, 5);
}

#[test]
fn tty_text_and_images_keep_their_order() {
    let mut app = app();
    graphics(&mut app, "a=t,f=32,s=1,v=1,i=1,q=2;AAAAAA==");
    let text = |app: &mut App, text: &str| {
        let mut deferred = app.world_mut().resource_mut::<io::DeferredTtyEvents>();
        deferred.0.push(io::TtyEvent::Text {
            target: "/".into(),
            data: text.into(),
        });
    };
    graphics(&mut app, "a=p,i=1,p=1,q=2");
    text(&mut app, "abc");
    graphics(&mut app, "a=p,i=1,p=2,q=2");
    text(&mut app, "def");
    app.update();
    let placements = get::<kitty_gfx::placement::TtyPlacements>(&app, "/");
    assert_eq!(placements.column(1, 1), Some(0));
    assert_eq!(placements.column(1, 2), Some(3));

    graphics(&mut app, "a=p,i=1,p=3,q=2");
    graphics(&mut app, "a=d,d=i,i=1,p=3");
    app.update();
    let placements = get::<kitty_gfx::placement::TtyPlacements>(&app, "/");
    assert_eq!(placements.column(1, 3), None);
}

/// Programs can change what a color stands for, also for what is there already.
#[test]
fn tty_colors_follow_the_palette() {
    let mut app = app();
    send(
        &mut app,
        "+view p width=500 height=300 { +tty y cols=20 rows=4 }",
    );
    app.update();
    let mut text = |text: &str| {
        let mut deferred = app.world_mut().resource_mut::<io::DeferredTtyEvents>();
        deferred.0.push(io::TtyEvent::Text {
            target: "y".into(),
            data: text.into(),
        });
        app.update();
        app.update();
        let world = app.world_mut();
        let mut all = world.query::<(&Text, &TextColor)>();
        let found = all.iter(world).find(|(t, _)| t.0.contains("hello"));
        found.map(|(_, c)| c.0.to_srgba().to_hex())
    };
    text("hello\r\n");
    let changed = text("\x1b]10;#ff0000\x07");
    assert_eq!(changed.as_deref(), Some("#FF0000"));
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

// -- nested layers and groups ------------------------------------------------

fn drawn_by(app: &App, id: &str) -> Entity {
    let camera = get::<ComputedUiTargetCamera>(app, id);
    camera.get().unwrap()
}

/// The part of the window that a group's texture shows.
fn drawn_at(app: &App, id: &str) -> Vec2 {
    let camera = get::<Group>(app, id).camera;
    app.world().get::<GroupOrigin>(camera).unwrap().0
}

#[test]
fn nested_layers_take_part_in_layout() {
    let mut app = app();
    send(
        &mut app,
        "+view r class=\"flex flex-row items-start\" {
            +view a width=100 height=20
            +layer l class=\"p-4\" { +view in width=50 height=30 background-color=blue }
            +view b width=100 height=20
        }",
    );
    // It is as large as its content, and pushes what comes after it.
    assert_eq!(size(&app, "l"), Vec2::new(82.0, 62.0));
    let left = |app: &App, id: &str| {
        let x = get::<UiGlobalTransform>(app, id).translation.x;
        x - size(app, id).x / 2.0
    };
    assert_eq!(left(&app, "b"), 182.0);
    assert_eq!(left(&app, "in"), 116.0);
    assert!(!has::<LayerRender>(&app, "l"));

    // It is drawn by itself, and the rest as before.
    let window = drawn_by(&app, "r");
    let group = get::<Group>(&app, "l").camera;
    assert_ne!(window, group);
    assert_eq!(["a", "b"].map(|id| drawn_by(&app, id)), [window; 2]);
    assert_eq!(["l", "in"].map(|id| drawn_by(&app, id)), [group; 2]);
    let stand_in = get::<Group>(&app, "l").stand_in;
    let target = app.world().get::<ComputedUiTargetCamera>(stand_in);
    assert_eq!(target.unwrap().get(), Some(window));

    // Layers in layers, too, and inner ones are drawn first.
    send(
        &mut app,
        "@view in { +layer l2 { +view in2 width=5 height=5 background-color=red } }",
    );
    let inner = get::<Group>(&app, "l2");
    assert_eq!(drawn_by(&app, "in2"), inner.camera);
    let target = app.world().get::<ComputedUiTargetCamera>(inner.stand_in);
    assert_eq!(target.unwrap().get(), Some(group));
    let order = |camera| app.world().get::<Camera>(camera).unwrap().order;
    assert!(order(inner.camera) < order(group));
    assert!(order(group) < order(window));
    assert_eq!(drawn_at(&app, "l2"), Vec2::new(116.0, 16.0));
}

#[test]
fn views_show_others() {
    use crate::render::mirror::{Mirror, Mirrored};
    let mut app = app();
    send(
        &mut app,
        "+view r class=\"w-full h-full\" {
            +view a width=400 height=200 background-color=blue { +view in width=5 height=5 }
            +view b width=100 height=100 background-image=\"$view(a)\"
        }",
    );
    // It is drawn by itself, before whatever shows it.
    let camera = get::<Group>(&app, "a").camera;
    assert_eq!(["a", "in"].map(|id| drawn_by(&app, id)), [camera; 2]);
    assert!(app.world().get::<Camera>(camera).unwrap().order < -1000);
    let image = get::<Mirror>(&app, "b").image.clone();
    let size = |app: &App| {
        let images = app.world().resource::<Assets<Image>>();
        images.get(&image).unwrap().size()
    };
    assert_eq!(size(&app), UVec2::new(100, 100));
    assert_eq!(get::<ImageNode>(&app, "b").image, image);

    // It costs nothing if nobody shows it, and nothing shows what it is in.
    send(&mut app, "-view b");
    assert!(!has::<Mirrored>(&app, "a") && !has::<Group>(&app, "a"));
    let inside = "@view a { +view c width=10 height=10 background-image=\"$view(a)\" }";
    send(&mut app, inside);
    assert!(!has::<Mirror>(&app, "c"));
    assert!(!has::<Mirrored>(&app, "a") && !has::<Group>(&app, "a"));
}

#[test]
fn nested_layers_get_clicks() {
    let (mut app, output) = app_with_output();
    // One group at the top level, where Bevy looks for the camera to pick with.
    send(
        &mut app,
        "+view r class=\"flex w-full h-full opacity-50\" events=click {
            +view a width=100 height=100
            +layer l width=100 height=100 {
                +view b width=100 height=100 events=click
            }
        }",
    );
    let mut click = |x| {
        let button = |state| Some((MouseButton::Left, state));
        mouse(&mut app, x, 50.0, None);
        mouse(&mut app, x, 50.0, button(ButtonState::Pressed));
        mouse(&mut app, x, 50.0, button(ButtonState::Released));
        answer(&mut app, &output, "handled=true")
    };
    assert_eq!(click(150.0), ["click b x=50"]);
    assert_eq!(click(50.0), ["click r x=50"]);
    assert_ne!(drawn_by(&app, "r"), drawn_by(&app, "b"));
}

#[test]
fn layers_change_with_their_place() {
    let mut app = app();
    let is_plane = |app: &App, id| {
        assert_ne!(has::<LayerRender>(app, id), has::<NestedLayer>(app, id));
        assert_eq!(has::<Node>(app, id), has::<NestedLayer>(app, id));
        has::<LayerRender>(app, id)
    };
    send(
        &mut app,
        "+view r +layer l { +view a +view b { +layer m } +view c order=-1 }",
    );
    assert!(is_plane(&app, "l"));
    assert!(!is_plane(&app, "m"));
    assert_eq!(show(&app, "l"), "l((c a b(m)))");

    send(&mut app, "@view r { @layer l +layer l }");
    assert!(!is_plane(&app, "l"));
    assert_eq!(show(&app, "r"), "r(l(c a b(m)))");
    assert_eq!(count::<LayerPlane>(&mut app), 0);

    send(&mut app, "+window w { +layer l { @view a } }");
    assert!(is_plane(&app, "l"));
    assert_eq!(show(&app, "l"), "l((c a b(m)))");

    // Layers in a layer are nested, unless it keeps them in 3D space.
    send(&mut app, "@layer l { +layer n }");
    assert!(!is_plane(&app, "n"));
    send(&mut app, "@layer l transform-style=preserve-3d");
    assert!(is_plane(&app, "n"));
    let plane = |app: &App, id| get::<LayerRender>(app, id).plane;
    let around = app.world().get::<ChildOf>(plane(&app, "n")).unwrap();
    assert_eq!(around.parent(), plane(&app, "l"));
    send(&mut app, "@layer l ~transform-style");
    assert!(!is_plane(&app, "n"));
    assert_eq!(count::<LayerRender>(&mut app), 1);

    send(&mut app, "-window w -view r");
    assert_eq!(count::<Group>(&mut app), 0);
    assert_eq!(count::<GroupOrigin>(&mut app), 0);
    assert_eq!(count::<LayerPlane>(&mut app), 0);
}

#[test]
fn opacity_makes_a_group() {
    let mut app = app();
    send(
        &mut app,
        "+view r { +view v opacity=0.5 width=10 height=10 background-color=red { +text t content=x } }",
    );
    let window = drawn_by(&app, "r");
    assert_eq!(drawn_by(&app, "t"), get::<Group>(&app, "v").camera);
    let before = size(&app, "v");
    send(&mut app, "@view v opacity=1");
    assert!(!has::<Group>(&app, "v"));
    assert_eq!(["v", "t"].map(|id| drawn_by(&app, id)), [window; 2]);
    assert_eq!(size(&app, "v"), before);
    assert_eq!(count::<GroupOrigin>(&mut app), 0);
    // Moving something out of a group
    send(&mut app, "@view v opacity=0.5");
    send(&mut app, "@view r { +text t }");
    assert_eq!(drawn_by(&app, "t"), window);
    send(
        &mut app,
        "@view v opacity=nan backdrop-blur=nan refraction=inf",
    );
    assert!(!has::<Group>(&app, "v"));
}

#[test]
fn outlines_and_drop_shadows() {
    let mut app = app();
    let line = "outline=\"hairline black, inset 2px white\"";
    send(
        &mut app,
        &format!("+view v {line} class=\"absolute left-[100px] top-[100px] w-[50px] h-[50px]\""),
    );
    app.update();
    // The fast way, which changes nothing about the layout
    assert!(!has::<Group>(&app, "v"));
    assert_eq!(get::<ComputedNode>(&app, "v").outline_width(), 1.0);
    assert_eq!(size(&app, "v"), Vec2::splat(50.0));

    send(
        &mut app,
        "@view v background-color=red drop-shadow=\"0 10px 20px black\"",
    );
    app.update();
    assert!(!has::<Outline>(&app, "v"));
    let stand_in = get::<Group>(&app, "v").stand_in;
    assert!(app.world().get::<ShadowBlur>(stand_in).is_some());
    // 25 pixels of blur on each side, moved down by 10
    let place = app.world().get::<UiGlobalTransform>(stand_in).unwrap();
    let half = app.world().get::<ComputedNode>(stand_in).unwrap().size / 2.0;
    let (min, max) = (place.translation - half, place.translation + half);
    assert_eq!(min, Vec2::new(75.0, 85.0));
    assert_eq!(max.y, 185.0);
    send(&mut app, "@view v ~drop-shadow");
    app.update();
    assert!(!has::<Group>(&app, "v") && has::<Outline>(&app, "v"));
}

#[test]
fn glass_on_glass() {
    let mut app = app();
    let glass = "class=\"absolute backdrop-blur-md\" width=100 height=100";
    send(
        &mut app,
        &format!(
            "+view r class=\"w-full h-full bg-white\" {{
                +view a {glass}
                +view b {glass} left=200
                +view c {glass} left=50
            }}"
        ),
    );
    let backdrop = |id| {
        let stand_in = get::<Group>(&app, id).stand_in;
        app.world().get::<Backdrop>(stand_in).unwrap()
    };
    assert_eq!(["a", "b", "c"].map(|id| backdrop(id).level), [0, 0, 1]);
    assert_eq!(backdrop("a").blur, 12.0);
}

#[test]
fn bubbles_next_to_each_other_share_what_they_reflect() {
    let mut app = app();
    let bubble = "class=\"absolute bubble mirror-100\" width=36 height=36";
    send(
        &mut app,
        &format!(
            "+view r class=\"w-full h-full bg-white\" {{
                +view a {bubble}
                +view b {bubble} left=50
                +view c {bubble} left=100
            }}"
        ),
    );
    let image = |app: &App, id| {
        let stand_in = get::<Group>(app, id).stand_in;
        app.world().get::<Backdrop>(stand_in).unwrap().image.id()
    };
    let shared = image(&app, "a");
    assert_eq!([image(&app, "b"), image(&app, "c")], [shared; 2]);
    // The others go on without the one that it was made for.
    send(&mut app, "-view a");
    app.update();
    assert_eq!(image(&app, "b"), image(&app, "c"));
}

#[test]
fn round_corners_that_cut_off_what_is_inside() {
    let mut app = app();
    send(
        &mut app,
        "+view a class=\"rounded-window overflow-clip\" width=36 height=36 clip-corners=true",
    );
    app.update();
    assert!(get::<Effects>(&app, "a").clip_corners);
    assert!(has::<Group>(&app, "a"));
    send(&mut app, "@view a clip-corners=false");
    app.update();
    assert!(!has::<Group>(&app, "a"));
}

#[test]
fn matte_objects_mirror_nothing() {
    let mut app = app();
    send(
        &mut app,
        "+view w { +view p { +view a class=\"bubble mirror-100\" width=36 height=36 } }",
    );
    app.update();
    assert!(has::<Group>(&app, "a"));
    send(&mut app, "@view w matte=true");
    app.update();
    assert!(!has::<Group>(&app, "a"));
    send(&mut app, "@view p matte=false");
    app.update();
    assert!(has::<Group>(&app, "a"));
    send(&mut app, "@view p ~matte @view w matte=false");
    app.update();
    assert!(has::<Group>(&app, "a"));
}

// -- seats -------------------------------------------------------------------

/// Deliver all events, and answer those that `handles` returns something for:
/// whether it was handled, and messages to send before the answer. Returns them as
/// "kind id text".
fn deliver(
    app: &mut App,
    output: &Output,
    handles: impl Fn(&str) -> (bool, &'static str),
) -> Vec<String> {
    let mut events = Vec::new();
    // Keys that nobody listens to take a few frames, too.
    let mut quiet = 0;
    while quiet < 5 {
        app.update();
        let sent = output.take_now();
        quiet = if sent.is_empty() { quiet + 1 } else { 0 };
        for event in sent
            .split("\x1b_B")
            .filter_map(|e| e.trim().strip_prefix('!'))
        {
            let words: Vec<&str> = event.split_whitespace().collect();
            let word = |name: &str| {
                let mut values = words.iter().filter_map(|w| w.strip_prefix(name));
                values.next().map(|v| v.trim_matches('"').to_owned())
            };
            let text = word("text=").or(word("key="));
            let mut line = format!("{} {}", words[0], words[2]);
            if let Some(text) = text {
                line += &format!(" {text}");
            }
            let (handled, messages) = handles(&line);
            if !messages.is_empty() {
                queue(app, messages);
            }
            let (kind, seq) = (words[0], words[1]);
            queue(app, &format!("!ack {kind} {seq} handled={handled}"));
            events.push(line);
        }
    }
    events
}

fn unhandled(_: &str) -> (bool, &'static str) {
    (false, "")
}

const FIELDS: &str = "
    +seat compositor:seat +keyboard compositor:keyboard seat=seat
    +view a:root {
        +view a:one width=50 height=50 focusable events=\"textinput,composition,focus,blur\"
        +view a:two width=50 height=50 focusable events=\"textinput,focus,blur\"
    }";

fn press(app: &mut App, keyboard: &str, key: &str, text: &str) {
    let text = if text.is_empty() {
        String::new()
    } else {
        format!("text={text}")
    };
    queue(
        app,
        &format!(".keydown {keyboard} key={key} code=Key{key} {text}"),
    );
    queue(app, &format!(".keyup {keyboard} key={key} code=Key{key}"));
}

#[test]
fn seats_have_their_own_focus_and_keyboards() {
    let (mut app, output) = app_with_output();
    send(&mut app, FIELDS);
    send(
        &mut app,
        "+seat b:bob +keyboard b:k seat=bob +keyboard b:k2 seat=compositor:seat
         .focus a:one .focus a:two seat=b:bob",
    );
    let sent = deliver(&mut app, &output, unhandled);
    assert_eq!(sent, ["focus a:one", "focus a:two"]);

    press(&mut app, "compositor:keyboard", "x", "x");
    let sent = deliver(&mut app, &output, unhandled);
    assert_eq!(sent, ["textinput a:one x"]);
    press(&mut app, "b:k", "y", "y");
    let sent = deliver(&mut app, &output, unhandled);
    assert_eq!(sent, ["textinput a:two y"]);
    // Two keyboards on one seat, and one that changes seats
    press(&mut app, "b:k2", "z", "z");
    let sent = deliver(&mut app, &output, unhandled);
    assert_eq!(sent, ["textinput a:one z"]);
    send(&mut app, "@keyboard b:k2 seat=bob");
    press(&mut app, "b:k2", "z", "z");
    let sent = deliver(&mut app, &output, unhandled);
    assert_eq!(sent, ["textinput a:two z"]);

    // A keyboard that goes away lets go of its keys.
    send(
        &mut app,
        "@view a:two events=\"focus, blur, textinput, keydown, keyup\"",
    );
    send(&mut app, ".keydown b:k2 key=ArrowRight code=ArrowRight");
    let sent = deliver(&mut app, &output, unhandled);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].starts_with("keydown a:two"), "{sent:?}");
    send(
        &mut app,
        ".keyup b:k2 key=ArrowRight code=ArrowRight -keyboard b:k2",
    );
    let sent = deliver(&mut app, &output, unhandled);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].starts_with("keyup a:two"), "{sent:?}");

    // Bob leaves. That is none of the other's business.
    send(&mut app, "-seat b:bob");
    assert_eq!(deliver(&mut app, &output, unhandled), ["blur a:two"]);
    press(&mut app, "b:k", "y", "y");
    press(&mut app, "compositor:keyboard", "x", "x");
    let sent = deliver(&mut app, &output, unhandled);
    assert_eq!(sent, ["textinput a:one x"]);
}

#[test]
fn keys_after_tab_go_to_the_next_object() {
    let (mut app, output) = app_with_output();
    send(&mut app, FIELDS);
    send(&mut app, ".focus a:one @view a:root events=keydown");
    deliver(&mut app, &output, unhandled);
    for (key, text) in [("p", "p"), ("Tab", ""), ("q", "q")] {
        press(&mut app, "compositor:keyboard", key, text);
    }
    let sent = deliver(&mut app, &output, unhandled);
    let expected = [
        "keydown a:root p",
        "textinput a:one p",
        "keydown a:root Tab",
        "blur a:one",
        "focus a:two",
        "keydown a:root q",
        "textinput a:two q",
    ];
    assert_eq!(sent, expected);

    // An app that handles a key keeps it from doing anything else.
    press(&mut app, "compositor:keyboard", "Tab", "");
    press(&mut app, "compositor:keyboard", "q", "q");
    let sent = deliver(&mut app, &output, |_| (true, ""));
    assert_eq!(sent, ["keydown a:root Tab", "keydown a:root q"]);
}

#[test]
fn focus_stays_with_what_was_clicked_until_something_else_wants_it() {
    let (mut app, output) = app_with_output();
    send(&mut app, FIELDS);
    let left = MouseButton::Left;
    let mut click = |x| {
        mouse(&mut app, x, 25.0, None);
        mouse(&mut app, x, 25.0, Some((left, ButtonState::Pressed)));
        mouse(&mut app, x, 25.0, Some((left, ButtonState::Released)));
        deliver(&mut app, &output, unhandled)
    };
    assert_eq!(click(25.0), ["focus a:one"]);
    assert_eq!(click(400.0), [""; 0]);
    assert_eq!(click(75.0), ["blur a:one", "focus a:two"]);
}

#[test]
fn input_methods_are_clients_like_others() {
    let (mut app, output) = app_with_output();
    send(&mut app, FIELDS);
    send(&mut app, "+ime i:m .focus a:one");
    assert_eq!(
        deliver(&mut app, &output, unhandled),
        ["focus a:one", "focus i:m"]
    );

    // It takes a key, and shows something else instead.
    let ime = |event: &str| match event {
        "keydown i:m k" => (true, ".compose a:one text=か spans=\"0-1 raw\""),
        "keydown i:m Enter" => (true, ".text a:one text=蚊"),
        _ => (false, ""),
    };
    press(&mut app, "compositor:keyboard", "k", "k");
    press(&mut app, "compositor:keyboard", "Enter", "");
    press(&mut app, "compositor:keyboard", "x", "x");
    let expected = [
        "keydown i:m k",
        "composition a:one か",
        "keyup i:m k",
        "keydown i:m Enter",
        "textinput a:one 蚊",
        "keyup i:m Enter",
        "keydown i:m x",
        "textinput a:one x",
        "keyup i:m x",
    ];
    assert_eq!(deliver(&mut app, &output, ime), expected);

    // It ends the composition and lets the key through.
    press(&mut app, "compositor:keyboard", "s", "s");
    let sent = deliver(&mut app, &output, |event| match event {
        "keydown i:m s" => (false, ".text a:one text=か"),
        _ => (false, ""),
    });
    let expected = [
        "keydown i:m s",
        "textinput a:one か",
        "textinput a:one s",
        "keyup i:m s",
    ];
    assert_eq!(sent, expected);

    // What it hasn't finished isn't lost, whether the focus moves or it crashes.
    send(&mut app, ".compose a:one text=k .focus a:two");
    let expected = [
        "composition a:one k",
        "textinput a:one k",
        "blur i:m",
        "blur a:one",
        "focus a:two",
        "focus i:m",
    ];
    assert_eq!(deliver(&mut app, &output, unhandled), expected);
    // This comes too late.
    send(&mut app, ".text a:one text=蚊 .compose a:two text=q");
    send(&mut app, "-ime i:m");
    press(&mut app, "compositor:keyboard", "x", "x");
    let expected = ["textinput a:two q", "textinput a:two x"];
    assert_eq!(deliver(&mut app, &output, unhandled), expected);

    // Passwords are none of its business.
    send(&mut app, "+ime i:m @view a:two input-purpose=password");
    press(&mut app, "compositor:keyboard", "x", "x");
    let sent = deliver(&mut app, &output, unhandled);
    assert!(!sent.contains(&"keydown i:m x".into()), "{sent:?}");
}

#[test]
fn a_seat_can_do_without_input_methods() {
    let (mut app, output) = app_with_output();
    send(&mut app, FIELDS);
    send(
        &mut app,
        "+ime i:m +seat t:s no-ime +keyboard t:k seat=s .focus a:one seat=t:s",
    );
    press(&mut app, "t:k", "x", "x");
    // It is only answered after that.
    send(&mut app, "?typed 5 t:k");
    let sent = deliver(&mut app, &output, unhandled);
    assert!(sent.contains(&"textinput a:one x".into()), "{sent:?}");
    assert!(!sent.iter().any(|s| s.contains("i:m")), "{sent:?}");
}

#[test]
fn keyboards_on_the_screen_know_about_all_fields() {
    let (mut app, output) = app_with_output();
    send(&mut app, FIELDS);
    send(
        &mut app,
        "+ime i:m +ime k:screen on-screen @view a:two input-purpose=password .focus a:two",
    );
    // Others aren't told about passwords.
    let expected = ["focus a:two", "focus k:screen"];
    assert_eq!(deliver(&mut app, &output, unhandled), expected);
    // It doesn't get what someone types there, either.
    press(&mut app, "compositor:keyboard", "x", "x");
    assert_eq!(deliver(&mut app, &output, unhandled), ["textinput a:two x"]);
    // A finger on a field that has the focus already means that a keyboard should be there.
    let entity = find(&app, "a:two").unwrap();
    let mut touch = |input| {
        app.world_mut().write_message(input);
        let mut sent = String::new();
        for _ in 0..5 {
            app.update();
            sent += &output.take_now();
        }
        sent
    };
    let sent = touch(events::seat::SeatInput::Touch(entity));
    assert!(sent.contains("k:screen target=a:two"), "{sent}");
    assert!(sent.contains(" touch"), "{sent}");
    let sent = touch(events::seat::SeatInput::Press(entity));
    assert!(!sent.contains("!focus"), "{sent}");
}

/// An emoji picker has a search field, but the emoji go to the app's.
const CONTROLS: &str = "
    +seat compositor:seat +keyboard compositor:keyboard seat=seat
    +view a:root width=400 height=400 focusable events=\"focus,blur\" {
        +view a:save width=50 height=50 focusable=controls events=\"focus,blur,click\"
        +view a:name width=50 height=50 focusable events=\"textinput,focus,blur\"
        +view a:bar width=200 height=50 focus-group {
            +view a:b1 width=50 height=50 focusable=controls events=\"focus,blur,click\"
            +view a:inner width=50 height=50 focus-group {
                +view a:b2 width=50 height=50 focusable=controls events=\"focus,blur,click\"
            }
            +view a:level width=50 height=50 focusable=controls focus-group events=\"focus,blur,keydown\"
        }
    }";

/// Press a key, and return what got the focus from that.
fn focus_after(app: &mut App, output: &Output, key: &str, flags: &str) -> Vec<String> {
    let keyboard = "compositor:keyboard";
    queue(
        app,
        &format!(".keydown {keyboard} key={key} code={key} {flags}"),
    );
    queue(app, &format!(".keyup {keyboard} key={key} code={key}"));
    let events = deliver(app, output, unhandled);
    let focused = events.iter().filter_map(|e| e.strip_prefix("focus "));
    focused.map(str::to_owned).collect()
}

#[test]
fn tab_goes_to_controls_only_if_someone_wants_that() {
    let (mut app, output) = app_with_output();
    send(&mut app, CONTROLS);
    send(&mut app, "+key-bindings s:keys .focus a:root");
    deliver(&mut app, &output, unhandled);
    let tab = |app: &mut App, flags: &str| focus_after(app, &output, "Tab", flags);
    assert_eq!(tab(&mut app, ""), ["a:name"]);
    assert_eq!(tab(&mut app, ""), ["a:root"]);
    // They can always get it in other ways, and Tab goes on from there.
    send(&mut app, ".focus a:save");
    assert_eq!(tab(&mut app, ""), ["a:save", "a:name"]);

    send(
        &mut app,
        "@key-bindings s:keys keyboard-navigation .focus a:root",
    );
    let order = ["a:save", "a:name", "a:b1", "a:level", "a:root"];
    let got: Vec<_> = (0..5).flat_map(|_| tab(&mut app, "")).collect();
    assert_eq!(got[got.len() - 5..], order);
    assert_eq!(tab(&mut app, "mod-shift"), ["a:level"]);
    // It keeps the focus until the next Tab.
    send(&mut app, "@key-bindings s:keys ~keyboard-navigation");
    assert_eq!(tab(&mut app, "mod-shift"), ["a:name"]);
    // Others mean something else.
    assert!(tab(&mut app, "mod-alt").is_empty());
}

#[test]
fn arrows_go_through_a_group_of_controls() {
    let (mut app, output) = app_with_output();
    send(&mut app, CONTROLS);
    send(&mut app, ".focus a:name");
    deliver(&mut app, &output, unhandled);
    let mut key = |key: &str, flags: &str| focus_after(&mut app, &output, key, flags);
    assert_eq!(key("Tab", ""), ["a:b1"]);
    assert_eq!(key("ArrowRight", ""), ["a:b2"]);
    assert!(key("ArrowRight", "").is_empty());
    // From wherever one is in it, Tab leaves it.
    assert_eq!(key("Tab", "mod-shift"), ["a:name"]);
    assert_eq!(key("Tab", ""), ["a:b1"]);
    assert_eq!(key("ArrowRight", "repeat"), ["a:b2"]);
    assert_eq!(key("ArrowLeft", ""), ["a:b1"]);
    key("ArrowRight", "");
    assert_eq!(key("Tab", ""), ["a:level"]);
    // These are its own.
    assert!(key("ArrowLeft", "").is_empty());
}

#[test]
fn enter_and_space_press_the_control_that_has_the_focus() {
    let (mut app, output) = app_with_output();
    send(&mut app, CONTROLS);
    send(&mut app, ".focus a:save");
    deliver(&mut app, &output, unhandled);
    let mut key = |key: &str, flags: &str| {
        queue(
            &mut app,
            &format!(".keydown compositor:keyboard key={key} code=X {flags}"),
        );
        deliver(&mut app, &output, unhandled)
    };
    assert_eq!(key("Enter", ""), ["click a:save"]);
    assert_eq!(key("\" \"", ""), ["click a:save"]);
    assert!(key("Enter", "repeat").is_empty() && key("Enter", "mod-ctrl").is_empty());
    // The app may have a default button.
    send(&mut app, "@view a:root events=keydown");
    let line = ".keydown compositor:keyboard key=Enter code=Enter";
    queue(&mut app, line);
    let sent = deliver(&mut app, &output, |_| (true, ""));
    assert_eq!(sent, ["keydown a:root Enter"]);
}

#[test]
fn pressing_a_control_does_not_give_it_the_focus() {
    let (mut app, output) = app_with_output();
    send(&mut app, CONTROLS);
    send(
        &mut app,
        "+view b:tool width=50 height=50 focusable=controls .focus a:name",
    );
    deliver(&mut app, &output, unhandled);
    let press = |app: &mut App, id: &str| {
        let entity = find(app, id).unwrap();
        app.world_mut()
            .write_message(events::seat::SeatInput::Press(entity));
        app.update();
        deliver(app, &output, unhandled)
    };
    // Nothing that it is in can have it.
    assert!(press(&mut app, "b:tool").is_empty());
    assert_eq!(press(&mut app, "a:save"), ["blur a:name", "focus a:root"]);

    // What asks for it itself keeps it from what it is in, too, but Tab goes there.
    send(
        &mut app,
        "@view a:name focusable=tab +key-bindings s:keys .focus a:root",
    );
    deliver(&mut app, &output, unhandled);
    assert!(press(&mut app, "a:name").is_empty());
    assert_eq!(focus_after(&mut app, &output, "Tab", ""), ["a:name"]);
}

#[test]
fn focus_over_keeps_the_focus_below() {
    let (mut app, output) = app_with_output();
    send(&mut app, FIELDS);
    let panel = "+view i:panel focus-over {
            +view i:search width=50 height=50 focusable events=\"textinput,focus,blur\"
            +view i:close width=50 height=50 focusable
        }";
    send(&mut app, &format!("{panel} .focus a:one"));
    send(&mut app, ".focus i:search");
    assert_eq!(
        deliver(&mut app, &output, unhandled),
        ["focus a:one", "focus i:search"]
    );
    press(&mut app, "compositor:keyboard", "c", "cat");
    send(&mut app, ".text a:one text=🐈");
    assert_eq!(
        deliver(&mut app, &output, unhandled),
        ["textinput a:one 🐈", "textinput i:search cat"]
    );

    // Tab stays in there. Without the search field, the app gets the keys again.
    for _ in 0..2 {
        press(&mut app, "compositor:keyboard", "Tab", "");
    }
    assert_eq!(
        deliver(&mut app, &output, unhandled),
        ["blur i:search", "focus i:search"]
    );
    send(&mut app, "-view i:panel");
    press(&mut app, "compositor:keyboard", "x", "x");
    assert_eq!(deliver(&mut app, &output, unhandled), ["textinput a:one x"]);

    // It goes when what is below it does, and when the user goes on elsewhere.
    for (gone, expected) in [
        (
            ".focus a:two",
            &["blur i:search", "blur a:one", "focus a:two"][..],
        ),
        ("-view a:one", &["blur i:search"][..]),
    ] {
        send(&mut app, &format!("{panel} .focus a:one .focus i:search"));
        deliver(&mut app, &output, unhandled);
        send(&mut app, gone);
        assert_eq!(deliver(&mut app, &output, unhandled), expected);
        send(&mut app, "-view i:panel");
    }
}

#[test]
fn nothing_has_the_focus_instead_of_a_dialog() {
    let (mut app, output) = app_with_output();
    send(&mut app, FIELDS);
    let dialog = "+view a:dialog focus-instead=root {
            +view a:name width=50 height=50 focusable events=\"focus,blur\"
        }";
    send(&mut app, &format!("{dialog} .focus a:name .focus a:one"));
    assert_eq!(deliver(&mut app, &output, unhandled), ["focus a:name"]);
    // It can also be in what waits for it, and others can't do this to anyone.
    send(&mut app, "-view a:dialog");
    send(
        &mut app,
        &format!("@view a:root {{ {dialog} }} .focus a:name"),
    );
    send(&mut app, "+view b:any focus-instead=root");
    assert_eq!(deliver(&mut app, &output, unhandled), ["focus a:name"]);
    send(&mut app, "-view a:dialog .focus a:one");
    assert_eq!(deliver(&mut app, &output, unhandled), ["focus a:one"]);
}

#[test]
fn autofocus_never_takes_the_focus_away() {
    let (mut app, output) = app_with_output();
    let events = "events=\"focus,blur\"";
    send(&mut app, &format!("+view a:one autofocus {events}"));
    send(&mut app, &format!("+view a:two autofocus {events}"));
    // In a new focus-over, it goes on top.
    send(
        &mut app,
        &format!("+view a:over focus-over {{ +view a:three autofocus {events} }}"),
    );
    let sent = deliver(&mut app, &output, unhandled);
    assert_eq!(sent, ["focus a:one", "focus a:three"]);
}

#[test]
fn pings_wait_for_the_update_to_end() {
    let (emitter, buffer) = io::StdoutEmitter::to_buffer();
    let pings = io::Pings::new(emitter);
    let output = || String::from_utf8(std::mem::take(&mut *buffer.lock().unwrap())).unwrap();
    let ping = |payload: &str| {
        let mut commands = byo::parser::parse(payload).unwrap();
        pings.take(&mut commands);
        commands.len()
    };
    let mut app = App::new();
    app.insert_resource(pings.clone());
    app.add_systems(Last, io::Pings::end_update);

    assert_eq!(ping("!ping 0 _ +view a"), 1);
    assert!(output().contains("!ack ping 0"));
    // As if it was stuck in one.
    app.add_systems(First, io::Pings::start_update);
    app.world_mut().run_schedule(First);
    assert_eq!(ping("!ping 1 _"), 0);
    assert_eq!(output(), "");
    app.world_mut().run_schedule(Last);
    assert!(output().contains("!ack ping 1"));
}

/// What draws something around a field of others doesn't know its ID.
#[test]
fn focus_for_something_inside() {
    let (mut app, output) = app_with_output();
    send(&mut app, FIELDS);
    send(
        &mut app,
        "@view a:root events=\"focus capture,blur capture\" .focus a:root inside",
    );
    let sent = deliver(&mut app, &output, unhandled);
    assert_eq!(sent, ["focus a:one", "focus a:root"]);
    // The field itself is what has it.
    press(&mut app, "compositor:keyboard", "x", "x");
    let sent = deliver(&mut app, &output, unhandled);
    assert_eq!(sent, ["textinput a:one x"]);
    send(&mut app, ".blur a:root inside");
    let sent = deliver(&mut app, &output, unhandled);
    assert_eq!(sent, ["blur a:one", "blur a:root"]);
    // Without `capture`, it is only about the view itself.
    send(&mut app, "@view a:root events=focus .focus a:two");
    let sent = deliver(&mut app, &output, unhandled);
    assert_eq!(sent, ["focus a:two"]);
}

#[test]
fn autofocus_can_be_for_certain_seats() {
    let (mut app, output) = app_with_output();
    let view = |id, seats| format!("+view a:{id} autofocus=\"{seats}\" events=focus");
    send(&mut app, &view("one", "other:seat"));
    send(&mut app, &view("two", "other:seat compositor:seat"));
    let sent = deliver(&mut app, &output, unhandled);
    assert_eq!(sent, ["focus a:two"]);
}

#[test]
fn window_keys_have_names_and_modifiers() {
    let (mut app, output) = app_with_output();
    send(&mut app, FIELDS);
    send(
        &mut app,
        "@view a:one events=\"keydown,textinput\" .focus a:one",
    );
    let world = app.world_mut();
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)
        .unwrap();
    // Faster than a frame
    for (key_code, logical_key, state) in [
        (KeyCode::ControlLeft, Key::Control, ButtonState::Pressed),
        (
            KeyCode::KeyC,
            Key::Character("c".into()),
            ButtonState::Pressed,
        ),
        (KeyCode::ControlLeft, Key::Control, ButtonState::Released),
        (KeyCode::Space, Key::Space, ButtonState::Pressed),
    ] {
        world.write_message(KeyboardInput {
            key_code,
            text: (state == ButtonState::Pressed && key_code == KeyCode::KeyC).then(|| "c".into()),
            logical_key,
            state,
            repeat: false,
            window,
        });
    }
    app.update();
    let mut sent = String::new();
    for seq in 0..3 {
        sent += &output.take();
        send(&mut app, &format!("!ack keydown {seq} handled=false"));
        std::thread::sleep(Duration::from_millis(20));
        app.update();
    }
    assert!(sent.contains("key=c code=KeyC mod-ctrl"), "{sent}");
    assert!(sent.contains("key=\" \" code=Space target"), "{sent}");
    assert!(sent.contains("seat=compositor:seat"), "{sent}");
    assert!(!sent.contains("textinput"), "{sent}");
}

/// Press and release keys of the window, as on an English keyboard. Those for text have it on them.
fn window_keys(app: &mut App, names: &str) {
    let world = app.world_mut();
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)
        .unwrap();
    for name in names.split_whitespace() {
        let (key_code, logical_key) = match name {
            "'" => (KeyCode::Quote, Key::Character("'".into())),
            "`" => (KeyCode::Backquote, Key::Dead(None)),
            "a" => (KeyCode::KeyA, Key::Character("a".into())),
            "e" => (KeyCode::KeyE, Key::Character("e".into())),
            "E" => (KeyCode::KeyE, Key::Character("E".into())),
            "x" => (KeyCode::KeyX, Key::Character("x".into())),
            "Shift" => (KeyCode::ShiftLeft, Key::Shift),
            "Space" => (KeyCode::Space, Key::Space),
            "Enter" => (KeyCode::Enter, Key::Enter),
            "Escape" => (KeyCode::Escape, Key::Escape),
            "Backspace" => (KeyCode::Backspace, Key::Backspace),
            _ => panic!("no key {name}"),
        };
        let text = match &logical_key {
            Key::Character(text) => Some(text.clone()),
            Key::Space => Some(" ".into()),
            _ => None,
        };
        for state in [ButtonState::Pressed, ButtonState::Released] {
            world.write_message(KeyboardInput {
                key_code,
                logical_key: logical_key.clone(),
                text: text.clone().filter(|_| state == ButtonState::Pressed),
                state,
                repeat: false,
                window,
            });
        }
    }
}

/// A field with the focus, and a layout with accents, which are our business
fn app_with_accents() -> (App, Output) {
    use events::dead_keys::{KeyboardLayout, tests::Accents};
    let (mut app, output) = app_with_output();
    app.insert_resource(KeyboardLayout(Some(std::sync::Arc::new(Accents))));
    send(&mut app, FIELDS);
    send(&mut app, ".focus a:one");
    deliver(&mut app, &output, unhandled);
    (app, output)
}

#[test]
fn accents_wait_for_their_letter() {
    let (mut app, output) = app_with_accents();
    for (keys, expected) in [
        ("' a", vec!["composition a:one ´", "textinput a:one á"]),
        ("` a", vec!["composition a:one `", "textinput a:one à"]),
        // Shift doesn't count, and Caps Lock does.
        (
            "' Shift e",
            vec!["composition a:one ´", "textinput a:one é"],
        ),
        ("' E", vec!["composition a:one ´", "textinput a:one É"]),
        // It is only for one letter.
        (
            "' a a",
            vec![
                "composition a:one ´",
                "textinput a:one á",
                "textinput a:one a",
            ],
        ),
        // A space is the accent alone, and a letter that it doesn't fit is both.
        ("' Space", vec!["composition a:one ´", "textinput a:one ´"]),
        ("' x", vec!["composition a:one ´", "textinput a:one ´x"]),
        ("' `", vec!["composition a:one ´", "textinput a:one ´`"]),
        // These drop it.
        (
            "' Backspace a",
            vec![
                "composition a:one ´",
                "composition a:one ",
                "textinput a:one a",
            ],
        ),
        (
            "' Escape a",
            vec![
                "composition a:one ´",
                "composition a:one ",
                "textinput a:one a",
            ],
        ),
        // Nothing gets lost if something else is pressed.
        ("' Enter", vec!["composition a:one ´", "textinput a:one ´"]),
        ("a Space", vec!["textinput a:one a", "textinput a:one  "]),
    ] {
        window_keys(&mut app, keys);
        let sent = deliver(&mut app, &output, unhandled);
        let sent: Vec<&str> = sent.iter().map(|s| s.trim_end()).collect();
        let expected: Vec<&str> = expected.iter().map(|s| s.trim_end()).collect();
        assert_eq!(sent, expected, "{keys}");
    }
}

#[test]
fn accents_are_not_lost_with_the_focus() {
    let (mut app, output) = app_with_accents();
    window_keys(&mut app, "'");
    let sent = deliver(&mut app, &output, unhandled);
    assert_eq!(sent, ["composition a:one ´"]);
    send(&mut app, ".focus a:two");
    let sent = deliver(&mut app, &output, unhandled);
    let expected = ["textinput a:one ´", "blur a:one", "focus a:two"];
    assert_eq!(sent, expected);
    // Something that shows nothing until it is there
    window_keys(&mut app, "a ' a");
    let sent = deliver(&mut app, &output, unhandled);
    assert_eq!(sent, ["textinput a:two a", "textinput a:two á"]);
}

#[test]
fn accents_and_who_wants_keys() {
    let (mut app, output) = app_with_accents();
    send(&mut app, "@view a:root events=keydown");
    // Websites take all of them, and still want the text.
    window_keys(&mut app, "' a");
    let sent = deliver(&mut app, &output, |e| (e.starts_with("keydown"), ""));
    let expected = [
        "keydown a:root Dead",
        "composition a:one ´",
        "textinput a:one á",
    ];
    assert_eq!(sent, expected);

    // An input method that takes it does the rest by itself.
    send(&mut app, "+ime i:m");
    deliver(&mut app, &output, unhandled);
    window_keys(&mut app, "' a");
    let sent = deliver(&mut app, &output, |e| (e == "keydown i:m Dead", ""));
    let expected = [
        "keydown i:m Dead",
        "keyup i:m '",
        "keydown i:m a",
        "keydown a:root a",
        "textinput a:one a",
        "keyup i:m a",
    ];
    assert_eq!(sent, expected);

    // What takes keys, but no text, gets what they mean.
    send(
        &mut app,
        "-ime i:m +view a:game focusable events=keydown .focus a:game",
    );
    deliver(&mut app, &output, unhandled);
    window_keys(&mut app, "' a ' x");
    let sent = deliver(&mut app, &output, unhandled);
    let keys: Vec<&String> = sent.iter().filter(|s| s.starts_with("keydown")).collect();
    let expected = [
        "keydown a:game Dead",
        "keydown a:game á",
        "keydown a:game Dead",
        "keydown a:game ´x",
    ];
    assert_eq!(keys, expected);
}

#[test]
fn text_hit_finds_the_character_in_the_closest_line() {
    let (mut app, output) = app_with_output();
    let hit = |app: &mut App, id: &str, x: f32, y: f32| {
        queue(app, &format!("?text-hit 0 {id} client-x={x} client-y={y}"));
        app.update();
        output.take()
    };
    send(
        &mut app,
        "+view a:v class=\"flex flex-col items-start\" { +text a:t content=\"mmméé\" +text a:u content=mm }",
    );
    // Fonts load in the background.
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(10));
        app.update();
    }
    queue(&mut app, "?measure 0 a:t");
    app.update();
    let measured = output.take();
    let width = measured.split("width=").nth(1).unwrap();
    let width: f32 = width.split(' ').next().unwrap().parse().unwrap();
    assert!(width > 20.0, "{measured}");
    assert!(measured.contains(" x=0.0 y=0.0"), "{measured}");
    for (x, y, expected) in [
        (0.0, 5.0, "target=a:t index=0"),
        (width - 1.0, 5.0, "target=a:t index=5"),
        (900.0, 5.0, "target=a:t index=5"),
        (900.0, 700.0, "target=a:u index=2"),
    ] {
        let answer = hit(&mut app, "a:v", x, y);
        assert!(answer.contains(expected), "{x} {y}: {answer}");
    }
    assert!(hit(&mut app, "a:x", 0.0, 0.0).contains("error="));
}

#[test]
fn views_stay_at_a_caret() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view a:s width=100 height=60 class=\"flex-col overflow-y-scroll\" {
            +view a:one class=\"shrink-0 h-10\"
            +text a:t class=shrink-0 content=mmméé
            +view a:more class=\"shrink-0 h-[500px]\"
        }
        +view a:g class=absolute left=-4 top=2 width=8 height=8 at-text=t at-index=2 { +view a:k width=8 height=8 }
        +view b:g class=absolute width=8 height=8 at-text=a:t",
    );
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(10));
        app.update();
    }
    let ask = |app: &mut App, what: &str| {
        queue(app, what);
        app.update();
        let out = output.take();
        ["x", "y", "height"].map(|name| value(&out, name))
    };
    let [x, y, height] = ask(&mut app, "?measure 0 a:t index=2");
    assert!(x > 5.0, "{x}");
    let close = |a: f32, b: f32| (a - b).abs() < 0.3;
    // Also what is in it, and all in the same frame
    for id in ["a:g", "a:k"] {
        let [at_x, at_y, _] = ask(&mut app, &format!("?measure 0 {id}"));
        assert!(
            close(at_x, x - 4.0) && close(at_y, y + height + 2.0),
            "{at_x} {at_y}"
        );
    }
    let [_, above, _] = ask(&mut app, "@view a:g at-start ?measure 0 a:g");
    assert!(close(above, y + 2.0), "{above}");
    let [moved, ..] = ask(&mut app, "@view a:g at-index=3 ~at-start ?measure 0 a:g");
    assert!(moved > x - 3.0, "{moved}");
    // Nobody finds out with this where the text of others is.
    assert!(ask(&mut app, "?measure 0 b:g")[0] < -1e5);
    // It goes along if that is scrolled, and is gone if nobody sees the caret.
    let [_, at_y, _] = ask(&mut app, "@view a:s scroll-y=20 ?measure 0 a:g");
    assert!(close(at_y, y + height - 18.0), "{at_y}");
    ask(&mut app, "@view a:s scroll-y=200 ?measure 0 a:g");
    assert!(ask(&mut app, "?measure 0 a:g")[0] < -1e5);
    let [back, ..] = ask(&mut app, "@view a:g ~at-text ?measure 0 a:g");
    assert!(close(back, -4.0), "{back}");
}

#[test]
fn text_that_is_cut_off() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view v width=100 height=200 class=\"flex-col items-center\" {
            +view row class=\"w-full flex-row\" {
                +text a class=\"truncate flex-1\" content=\"one two-three four five six seven\"
                +text b class=\"w-6 ml-2 shrink-0\" content=x
            }
            +text c class=\"truncate underline\" content=\"one two-three four five six seven\"
            +text d class=truncate content=ok
        }",
    );
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(10));
        app.update();
    }
    let mut ask = |id: &str| {
        queue(&mut app, &format!("?measure 0 {id}"));
        app.update();
        let out = output.take();
        (value(&out, "width"), value(&out, "height"))
    };
    let line = ask("d").1;
    assert_eq!(ask("a"), (68.0, line));
    assert_eq!(ask("b").0, 24.0);
    assert_eq!(ask("c"), (100.0, line));
    assert!(ask("d").0 < 50.0);
    let world = app.world_mut();
    let mut all = world.query::<(
        &crate::props::text::TextProps,
        &crate::text::Dots,
        &ComputedNode,
        &bevy::text::TextLayoutInfo,
    )>();
    for (props, dots, node, info) in all.iter(world) {
        let is_long = props.content.as_deref() != Some("ok");
        assert_eq!(dots.0.len(), if is_long { 3 } else { 0 });
        let ends = dots.0.iter().map(|d| d.rect.max.x);
        assert!(ends.fold(0.0, f32::max) <= node.size.x);
        let last = info.glyphs.iter().map(|g| g.position.x).fold(0.0, f32::max);
        assert!(last > 0.0 && last < node.size.x);
        // Lines below the letters end with the dots.
        let lines = info.run_geometry.iter().map(|r| r.bounds.max.x);
        let line = lines.fold(0.0, f32::max);
        assert!(line >= last && line <= node.size.x, "{line}");
    }
}

/// Bevy has single lines begin at the left, so they are moved together with what is below them.
#[test]
fn lines_below_a_single_line() {
    let (mut app, _) = app_with_output();
    send(
        &mut app,
        "+view v width=200 height=100 class=\"flex-col\" {
            +text a class=\"truncate underline text-center w-full\" content=ok
            +text b class=\"truncate underline text-right w-full\" content=ok
        }",
    );
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(10));
        app.update();
    }
    for (id, least) in [("a", 80.0), ("b", 170.0)] {
        let info = get::<bevy::text::TextLayoutInfo>(&app, id);
        let (line, first) = (info.run_geometry[0].bounds, info.glyphs[0].position.x);
        assert!(first > least, "{id}: {first}");
        assert!(
            line.min.x > least && line.min.x < first && line.max.x < 201.0,
            "{line:?}"
        );
    }
}

/// The first kana that someone types is from another font, which may be higher.
#[test]
fn letters_of_other_fonts_dont_move_the_line() {
    let (mut app, _) = app_with_output();
    let texts = |class: &str| {
        format!(
            "+text _ class=\"{class}\" content=Hkab +text _ class=\"{class}\" content=\"Hkabｋ漢字かな\""
        )
    };
    let all = [
        texts("text-lg leading-none"),
        texts("text-sm"),
        texts("text-base leading-7"),
    ];
    let all = all.join(" ");
    send(
        &mut app,
        &format!("+view v class=\"flex-col items-start\" {{ {all} }}"),
    );
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(10));
        app.update();
    }
    let world = app.world_mut();
    let mut found = world.query::<(
        Entity,
        &bevy::text::ComputedTextBlock,
        &bevy::text::TextLayoutInfo,
        &ComputedNode,
    )>();
    let mut found: Vec<_> = found
        .iter(world)
        .filter(|f| !f.2.glyphs.is_empty())
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(found.len(), 6);
    for pair in found.chunks_mut(2) {
        // Which one was made first isn't said.
        pair.sort_by_key(|f| f.2.glyphs.len());
        let [
            (_, plain, plain_info, plain_node),
            (_, mixed, mixed_info, mixed_node),
        ] = pair
        else {
            unreachable!();
        };
        let count = |i: &bevy::text::TextLayoutInfo| i.glyphs.len();
        assert!(
            count(mixed_info) > count(plain_info),
            "{} {}",
            count(mixed_info),
            count(plain_info)
        );
        assert_eq!(plain.line_box(0), mixed.line_box(0));
        assert_eq!(plain_node.size.y, mixed_node.size.y);
        for (a, b) in plain_info.glyphs.iter().zip(&mixed_info.glyphs) {
            assert_eq!(a.position, b.position);
        }
    }
}

/// The value of a prop in what was written
fn value(out: &str, name: &str) -> f32 {
    let rest = out
        .split(&format!(" {name}="))
        .nth(1)
        .unwrap_or_else(|| panic!("no {name}: {out}"));
    let end = rest.find([' ', '\n', '\x1b']).unwrap_or(rest.len());
    rest[..end].parse().unwrap()
}

#[test]
fn carets_do_not_lay_text_out_again() {
    use crate::style::SpanPart;
    let mut app = app();
    let text = "+text a content=\"one two\" spans=\"0-3 font-bold\"";
    send(&mut app, &format!("+view v {{ {text} }}"));
    app.update();
    app.update();
    let parts = |app: &mut App| {
        let mut all = app.world_mut().query_filtered::<Entity, With<SpanPart>>();
        all.iter(app.world()).collect::<Vec<_>>()
    };
    let before = parts(&mut app);
    assert_eq!(before.len(), 1);
    send(&mut app, "@text a marks=\"3 bg-fg\"");
    assert_eq!(parts(&mut app), before);
    send(&mut app, "@text a spans=\"0-3 italic\"");
    assert_ne!(parts(&mut app), before);
}

#[test]
fn moving_in_vertical_text() {
    // The same text in lines that go down: forward is the next line, whichever side that is on.
    for writing in ["vertical-lr", "vertical-rl"] {
        let (mut app, output) = app_with_output();
        send(
            &mut app,
            &format!(
                "+view v width=200 height=120 class=\"flex-col items-stretch writing-{writing}\" {{
                    +text a class=text-sm content=\"one two three four five six seven\"
                    +text b class=text-sm content=mm
                }}"
            ),
        );
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(10));
            app.update();
        }
        let mut ask = |payload: &str| {
            queue(&mut app, payload);
            app.update();
            output.take()
        };
        let first = ask("?measure 0 a index=0");
        let last = ask("?measure 0 a index=33");
        let is_later = match writing {
            "vertical-lr" => value(&last, "x") > value(&first, "x"),
            _ => value(&last, "x") < value(&first, "x"),
        };
        assert!(is_later, "{writing}: {first} {last}");
        let mut go = |text: &str, index: usize, more: &str| {
            ask(&format!("?text-move 0 v text={text} index={index} {more}"))
        };
        let next = go("a", 0, "to=forward");
        assert!(next.contains("target=a"), "{writing}: {next}");
        let second = value(&next, "index");
        assert!(second > 5.0, "{writing}: {next}");
        let end = go("a", 0, "by=edge to=forward");
        assert_eq!(value(&end, "index") + 1.0, second, "{writing}: {end}");
        let back = go("a", second as usize, "to=backward");
        assert_eq!(value(&back, "index"), 0.0, "{writing}: {back}");
        let other = go("a", 33, "to=forward");
        assert!(other.contains("target=b"), "{writing}: {other}");
    }
}

#[test]
fn moving_in_text() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view v width=120 height=200 class=\"flex-col items-stretch\" {
            +text a class=text-sm content=\"one two three four five six seven\"
            +text dot class=\"text-sm select-none\" content=x
            +text b class=text-sm content=mm
            +text c class=\"text-sm\" content=\"mm mm mm\" spans=\"0-4 font-bold underline, 3-5 text-red-500\"
                marks=\"2 bg-fg, 3-8 bg-selected border-b-2 border-dotted border-danger\"
        }",
    );
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(10));
        app.update();
    }
    let mut ask = |payload: &str| {
        queue(&mut app, payload);
        app.update();
        output.take()
    };
    // It has several lines, and the carets are in them.
    let first = ask("?measure 0 a index=0");
    let last = ask("?measure 0 a index=33");
    assert!(
        value(&last, "y") >= value(&first, "y") + value(&first, "height"),
        "{last}"
    );
    let all = ask("?measure 0 a");
    assert!(value(&all, "height") >= 2.0 * value(&first, "height"));

    let mut go = |text: &str, index: usize, more: &str| {
        ask(&format!("?text-move 0 v text={text} index={index} {more}"))
    };
    // Along the lines, and to the next text, but not to what can't be selected
    let out = go("a", 0, "to=forward");
    assert!(
        out.contains("target=a") && value(&out, "index") > 5.0,
        "{out}"
    );
    let end = go("a", 0, "by=edge to=forward");
    // Before the space that the line ends with
    let second = value(&out, "index");
    assert_eq!(value(&end, "index") + 1.0, second, "{end}");
    assert_eq!(
        value(
            &go("a", second as usize + 1, "by=edge to=backward"),
            "index"
        ),
        second
    );
    let out = go("a", 33, "to=forward");
    assert!(out.contains("target=b index=2"), "{out}");
    let out = go("b", 0, "to=backward x=0");
    assert!(out.contains("target=a") && !out.contains(" end"), "{out}");
    let out = go("a", 3, "to=backward count=3");
    assert!(
        out.contains("target=a index=3") && out.contains(" end"),
        "{out}"
    );
    let out = go("a", 0, "to=forward by=page");
    assert!(out.contains("target=c"), "{out}");
    assert!(go("dot", 0, "").contains("error="));

    // Spans don't change what the text is.
    let out = ask("?text-hit 0 c client-x=999 client-y=999");
    assert!(out.contains("target=c index=8"), "{out}");
    let c = find(&app, "c").unwrap();
    assert_eq!(app.world().get::<Text>(c).unwrap().0, "mm ");
    assert_eq!(app.world().get::<Children>(c).unwrap().len(), 3);
    let drawn = &app.world().get::<text::DrawnMarks>(c).unwrap().0;
    assert!(drawn.len() > 5, "{drawn:?}");
    assert!(
        drawn[0].rect.width() == 2.0 && drawn[0].rect.height() > 10.0,
        "{drawn:?}"
    );
    send(&mut app, "@text c ~spans ~marks content=m");
    assert_eq!(app.world().get::<Text>(c).unwrap().0, "m");
    assert!(app.world().get::<Children>(c).is_none_or(|c| c.is_empty()));
    assert!(app.world().get::<text::DrawnMarks>(c).unwrap().0.is_empty());
}

/// See `VERTICAL.md`. There are only letters that lie on their side here, as all of our fonts have those.
#[test]
fn lines_from_top_to_bottom() {
    let (mut app, out) = app_with_output();
    let text = "content=\"mm mm mm mm\"";
    let page =
        |width, height| format!("absolute left-0 top-0 items-start w-[{width}px] h-[{height}px]");
    send(
        &mut app,
        &format!(
            "+view a class=\"{}\" {{ +text across {text} class=\"w-full\" }}
             +view b class=\"{}\" {{ +text rl {text} class=\"writing-vertical-rl h-full\" }}
             +view c class=\"{}\" {{ +text lr {text} class=\"writing-vertical-lr h-full\" }}
             +view d class=\"flow-vertical {}\" {{ +text turned {text} class=\"w-full\" }}",
            page(70, 400),
            page(400, 70),
            page(400, 70),
            // Its own size is as on the screen, as what is around it isn't turned.
            page(400, 70),
        ),
    );
    // Fonts load in the background.
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(10));
        app.update();
    }
    let across = size(&app, "across");
    assert!(across.y > 30.0, "it has several lines: {across}");
    for id in ["rl", "lr", "turned"] {
        assert_eq!(size(&app, id), Vec2::new(across.y, across.x), "{id}");
    }

    let glyphs = |app: &App, id: &str| -> Vec<Vec2> {
        let info = get::<bevy::text::TextLayoutInfo>(app, id);
        info.glyphs.iter().map(|g| g.position).collect()
    };
    let (rl, lr) = (glyphs(&app, "rl"), glyphs(&app, "lr"));
    let (first, last) = (0, rl.len() - 1);
    assert!(rl[first].y < rl[first + 1].y, "{rl:?}");
    assert!(rl[first].x > rl[last].x && lr[first].x < lr[last].x);
    assert_eq!(rl[first].y, lr[first].y);
    assert!(rl.iter().all(|p| p.x > 0.0 && p.x < across.y), "{rl:?}");

    // Each place is found again where it is drawn.
    for index in [0, 1, 4, 10] {
        for id in ["rl", "lr"] {
            send(&mut app, &format!("@text {id} marks=\"{index} bg-fg\""));
            app.update();
            let rect = get::<text::DrawnMarks>(&app, id).0[0].rect;
            assert!(rect.width() > rect.height(), "{rect:?}");
            let at = rect.center();
            let ask = format!("?text-hit 0 {id} client-x={} client-y={}", at.x, at.y);
            out.take_now();
            queue(&mut app, &ask);
            app.update();
            let answer = out.take();
            assert!(answer.contains(&format!("index={index}")), "{id}: {answer}");
        }
    }
}

#[test]
fn moving_where_text_changes_its_direction() {
    let (mut app, output) = app_with_output();
    // Hebrew in Latin text, and the other way around
    send(
        &mut app,
        "+view v width=300 height=200 class=\"flex-col items-stretch\" {
            +text a class=\"text-sm text-auto\" content=\"abc אבג def\" marks=\"2-6 bg-selected\"
            +text b class=\"text-sm text-auto\" content=\"אבג abc דה\"
        }
        +view r width=300 height=200 class=\"flex-col items-stretch dir-rtl\" {
            +text c class=\"text-sm text-auto\" content=\"abc אבג\"
            +text d class=\"text-sm text-auto\" content=\"12\"
        }",
    );
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(10));
        app.update();
    }
    let mut ask = |payload: &str| {
        queue(&mut app, payload);
        app.update();
        output.take()
    };
    let mut place = |text: &str, (index, more): (usize, &str)| {
        value(
            &ask(&format!("?measure 0 {text} index={index} {more}")),
            "x",
        )
    };
    // The start of a paragraph is where one begins to read it.
    assert!(place("a", (0, "")) < 5.0);
    assert!(place("b", (0, "")) > 295.0);
    // So it is in a layout from right to left, where what has no letters begins as the rest does.
    assert!(place("c", (0, "")) < 5.0);
    // Digits go to the right, so the place before them is at their left.
    let d = place("d", (0, ""));
    assert!(d > 270.0 && d < 295.0, "{d}");
    let mut walk = |text: &str, from: (usize, &'static str), to: &str, count: usize| {
        let mut at = from;
        let mut places = vec![];
        for _ in 0..count {
            let (index, more) = at;
            let out = ask(&format!(
                "?text-move 0 v text={text} index={index} by=character to={to} {more}"
            ));
            assert!(out.contains(&format!("target={text}")), "{out}");
            let more = if out.contains(" upstream") {
                "upstream"
            } else {
                ""
            };
            at = (value(&out, "index") as usize, more);
            let out = ask(&format!("?measure 0 {text} index={} {more}", at.0));
            places.push(value(&out, "x"));
        }
        (at, places)
    };
    for text in ["a", "b"] {
        let length = if text == "a" { 11 } else { 10 };
        let (left, right) = match text {
            "a" => ((0, ""), (11, "")),
            _ => ((10, ""), (0, "")),
        };
        let (end, places) = walk(text, left, "right", length);
        assert!(places.is_sorted_by(|a, b| a < b), "{text}: {places:?}");
        assert_eq!(end.0, right.0);
        let (end, places) = walk(text, end, "left", length);
        assert!(places.is_sorted_by(|a, b| a > b), "{text}: {places:?}");
        assert_eq!(end.0, left.0);
    }
    // To the next one where it ends
    let out = ask("?text-move 0 v text=a index=11 by=character to=right");
    assert!(out.contains("target=b index=0"), "{out}");
    let out = ask("?text-move 0 v text=b index=0 by=character to=right");
    assert!(out.contains("target=a index=11"), "{out}");
    // `c `, and two letters that are at the other end of the word
    let a = find(&app, "a").unwrap();
    let drawn = &app.world().get::<text::DrawnMarks>(a).unwrap().0;
    assert_eq!(drawn.len(), 2, "{drawn:?}");
    assert!(drawn[0].rect.max.x + 3.0 < drawn[1].rect.min.x, "{drawn:?}");
}

#[test]
fn reveal_scrolls_as_little_as_possible() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view v width=100 height=50 class=\"flex overflow-x-scroll\" {
            +view a width=150 height=50 flex-shrink=0
            +view b width=30 height=50 flex-shrink=0
            +view c width=100 height=50 flex-shrink=0
        }",
    );
    let v = find(&app, "v").unwrap();
    let mut scrolled = |id: &str| {
        send(&mut app, &format!(".reveal {id}"));
        output.take_now();
        app.world().get::<ScrollPosition>(v).unwrap().x
    };
    assert_eq!(scrolled("b"), 80.0);
    assert_eq!(scrolled("b"), 80.0);
    assert_eq!(scrolled("c"), 180.0);
    assert_eq!(scrolled("b"), 150.0);
    // The start of what is too big
    assert_eq!(scrolled("a"), 0.0);
}

#[test]
fn reveal_waits_for_a_size() {
    let mut app = app();
    send(
        &mut app,
        "+view w width=100 height=50 class=hidden { +view v width=100 height=50 class=\"flex overflow-x-scroll\" {
            +view a width=150 height=50 flex-shrink=0
            +view b width=30 height=50 flex-shrink=0
        } }",
    );
    send(&mut app, ".reveal b");
    let v = find(&app, "v").unwrap();
    let at = |app: &App| app.world().get::<ScrollPosition>(v).unwrap().x;
    assert_eq!(at(&app), 0.0);
    send(&mut app, "@view w ~class");
    app.update();
    assert_eq!(at(&app), 80.0);
    // Sizes still change, as in a window that opens.
    app.update();
    send(&mut app, "@view v width=60");
    app.update();
    assert_eq!(at(&app), 120.0);
    // Someone has scrolled.
    app.update();
    send(&mut app, ".scroll-to v x=20");
    send(&mut app, "@view v width=50");
    app.update();
    assert_eq!(at(&app), 20.0);
}

/// Fonts load in the background. Until then, a text has no height.
fn wait_for_fonts(app: &mut App, text: &str) {
    let text = find(app, text).unwrap();
    for _ in 0..1000 {
        app.update();
        if app.world().get::<ComputedNode>(text).unwrap().size().y > 0.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    // What is around it follows.
    app.update();
    app.update();
}

#[test]
fn a_caret_stays_in_sight_when_the_keyboard_comes() {
    for content in ["Name", "''"] {
        for scale in [1.0, 0.5, 2.0] {
            caret_stays_in_sight(content, scale);
        }
    }
}

fn caret_stays_in_sight(content: &str, scale: f32) {
    let mut app = app();
    send(
        &mut app,
        &format!(
            "+view s width=200 height=300 class=flex scale={scale} {{
                +view v width=200 height=300 class=\"flex flex-col overflow-y-scroll\" {{
                    +view above width=100 height=200 flex-shrink=0
                    +text t content={content} flex-shrink=0
                }}
            }}"
        ),
    );
    app.update();
    wait_for_fonts(&mut app, "t");
    let v = find(&app, "v").unwrap();
    let at = |app: &App| app.world().get::<ScrollPosition>(v).unwrap().y;
    send(&mut app, ".reveal t index=0");
    app.update();
    assert_eq!(at(&app), 0.0);
    // There is less space only after that.
    send(&mut app, "@view v height=100");
    app.update();
    app.update();
    // All of the line, and nothing more, whatever scale it is drawn at
    let end = at(&app);
    assert!((110.0..150.0).contains(&end), "{content} {scale}: {end}");
}

#[test]
fn clipping_along_one_axis() {
    let mut app = app();
    send(
        &mut app,
        "+view v width=100 height=50 class=\"px-3 border overflow-x-scroll\" {
            +view a width=500 height=500 flex-shrink=0 class=\"bg-white opacity-50\"
        }
        +view w width=0 height=10 class=\"px-3 overflow-hidden\" {
            +view b width=50 height=50 flex-shrink=0 class=\"bg-white opacity-50\"
        }",
    );
    app.update();
}

/// The parts of a buffer that the render world gets.
fn read_buffer(app: &mut App, output: &Output, payload: &str) -> (Vec<Vec<u8>>, String) {
    output.take_now();
    app.world_mut()
        .resource_mut::<buffer::Conversions>()
        .new
        .clear();
    send(app, payload);
    let conversions = &app.world().resource::<buffer::Conversions>().new;
    let uploads = conversions.iter().flat_map(|c| c.data());
    (uploads.collect(), output.take_now())
}

#[test]
fn buffers_are_read_and_shown() {
    let (mut app, output) = app_with_output();
    // 2 x 300 pixels, with 4 bytes between the rows. Smaller ones are always read whole.
    let path = std::env::temp_dir().join(format!("byo-buffer-{}", std::process::id()));
    let pixels: Vec<u8> = (0..3600).map(|i| i as u8).collect();
    std::fs::write(&path, &pixels).unwrap();
    let buffer = format!(
        "+buffer a:b path=\"{}\" width=2 height=300 stride=12 frame=1",
        path.display()
    );
    let row = |y: usize| pixels[y * 12..y * 12 + 8].to_vec();
    let rows = |rows: std::ops::Range<usize>| rows.flat_map(row).collect::<Vec<u8>>();

    let (read, sent) = read_buffer(&mut app, &output, &buffer);
    assert_eq!(read, [rows(0..300)]);
    assert!(sent.contains(".release a:b frame=1"), "{sent}");

    send(
        &mut app,
        "+view a:v width=9 height=9 background-image=\"$buf(a:b)\"",
    );
    let view = find(&app, "a:v").unwrap();
    let shown = app.world().get::<ImageNode>(view).unwrap().image.clone();

    // Only what is new, unless a frame is missing.
    let next = "@buffer a:b frame=2 damage=\"0 1 1 1 1 3 1 1\"";
    assert_eq!(read_buffer(&mut app, &output, next).0, [row(1), row(3)]);
    let later = "@buffer a:b frame=4";
    assert_eq!(read_buffer(&mut app, &output, later).0, [rows(0..300)]);
    let part = "@buffer a:b frame=5 height=257 @view a:v background-image-source=\"1 0 1 1\"";
    assert_eq!(read_buffer(&mut app, &output, part).0, [rows(0..257)]);
    let image = app.world().get::<ImageNode>(view).unwrap();
    assert_eq!(image.rect, Some(Rect::new(1.0, 0.0, 2.0, 1.0)));
    assert_ne!(image.image, shown);

    // What leaves can still be seen without it.
    let sheet = "+view a:s transition=\"opacity 9s\" exit=opacity-0 {
        +view a:in background-image=\"$buf(a:b)\" }";
    send(&mut app, sheet);
    app.update();
    let inside = find(&app, "a:in").unwrap();
    send(&mut app, "-view a:s @view a:v ~background-image");
    app.update();
    assert!(app.world().get::<ImageNode>(inside).is_some());
    assert!(app.world().get::<ImageNode>(view).is_none());

    // Planes follow each other.
    let yuv = "@buffer a:b frame=6 format=yuv420 width=4 height=2 ~stride ~damage";
    let expected = [(0..8).collect(), vec![8, 9], vec![10, 11]];
    assert_eq!(read_buffer(&mut app, &output, yuv).0, expected);

    let too_large = "@buffer a:b frame=7 height=9000";
    let (read, sent) = read_buffer(&mut app, &output, too_large);
    assert_eq!(read.len(), 0);
    assert!(sent.contains(".release a:b frame=7 error="), "{sent}");
    // Whatever is said about the memory, no more is allocated than there is.
    let wide = "@buffer a:b frame=8 height=9 format=argb8888 stride=4000000000";
    let (read, sent) = read_buffer(&mut app, &output, wide);
    assert_eq!(read.len(), 0);
    assert!(sent.contains(".release a:b frame=8 error="), "{sent}");

    // The same picture is the same cursor.
    let mut known = buffer::KnownImages::default();
    let mut cursor = |frame: u32, offset: u32| {
        let next = format!("@buffer a:b frame={frame} width=2 height=2 stride=8 offset={offset}");
        read_buffer(&mut app, &output, &next);
        let picture = app
            .world()
            .get::<buffer::Picture>(find(&app, "a:b").unwrap());
        let small = picture.unwrap().small.clone().unwrap();
        known.handle(&mut app.world_mut().resource_mut::<Assets<Image>>(), &small)
    };
    let (first, second, again) = (cursor(9, 0), cursor(10, 4), cursor(11, 0));
    assert_ne!(first, second);
    assert_eq!(first, again);
    std::fs::remove_file(path).unwrap();

    send(&mut app, "-buffer a:b");
    assert!(app.world().get::<ImageNode>(view).is_none());
}

#[test]
fn frames_are_for_what_can_be_seen() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view a:v width=9 height=9 hidden ?frame 0 a:v ?frame 1 a:nothing",
    );
    let sent = output.take_now();
    assert!(sent.contains(".frame 1 error="), "{sent}");
    let due = |app: &App| {
        app.world()
            .resource::<frame::FrameRequests>()
            .visible
            .clone()
    };
    assert!(due(&app).is_empty());
    send(&mut app, "@view a:v ~hidden");
    assert_eq!(due(&app), [0]);
}

/// What the pointer looks like over a view, and whether it can be seen
fn cursor_over(app: &mut App, id: &str) -> (bevy::window::CursorIcon, bool) {
    use bevy::picking::{backend::HitData, hover::HoverMap, pointer::PointerId};
    use bevy::window::{CursorIcon, CursorOptions, PrimaryWindow};
    let hit = HitData::new(Entity::PLACEHOLDER, 0.0, None, None);
    let entity = find(app, id).unwrap();
    let world = app.world_mut();
    let hits = [(entity, hit)].into_iter().collect();
    world
        .resource_mut::<HoverMap>()
        .insert(PointerId::Mouse, hits);
    world.run_system_cached(cursor::update_cursor).unwrap();
    let mut window = world.query_filtered::<(&CursorIcon, &CursorOptions), With<PrimaryWindow>>();
    let (icon, options) = window.single(world).unwrap();
    (icon.clone(), options.visible)
}

#[test]
fn a_mouse_that_is_a_finger_is_round() {
    use bevy::window::{MonitorSelection, PrimaryWindow, WindowMode};
    let mut app = app();
    send(&mut app, "+view t cursor=text +view v +view n cursor=none");
    let arrow = cursor_over(&mut app, "v");
    assert_ne!(cursor_over(&mut app, "t"), arrow);
    send(&mut app, "+appearance a device=phone");
    let finger = cursor_over(&mut app, "v");
    assert!(finger != arrow && finger.1);
    assert_eq!(
        cursor_over(&mut app, "t"),
        finger,
        "it is the same everywhere"
    );
    assert!(!cursor_over(&mut app, "n").1);
    // It is a mouse if someone connects one to a real phone.
    let world = app.world_mut();
    let mut windows = world.query_filtered::<&mut Window, With<PrimaryWindow>>();
    windows.single_mut(world).unwrap().mode =
        WindowMode::BorderlessFullscreen(MonitorSelection::Current);
    assert_eq!(cursor_over(&mut app, "v"), arrow);
}

#[test]
fn cursors_are_those_of_what_the_pointer_is_over() {
    use bevy::window::{CursorIcon, SystemCursorIcon};
    let mut app = app();
    let path = std::env::temp_dir().join(format!("byo-cursor-{}", std::process::id()));
    std::fs::write(&path, [10, 20, 40, 128]).unwrap();
    send(
        &mut app,
        &format!(
            "+view a class=\"cursor-text\" {{ +view b +view c cursor=none +view d cursor=\"$buf(x) 9 0\" }}
             +buffer x path=\"{}\" width=1 height=1",
            path.display()
        ),
    );
    std::fs::remove_file(path).unwrap();
    // They are pictures of ours.
    let size = |app: &App, icon: &CursorIcon| {
        let CursorIcon::Custom(bevy::window::CustomCursor::Image(image)) = icon else {
            panic!("not an image");
        };
        let image = app.world().resource::<Assets<Image>>().get(&image.handle);
        image.unwrap().size().x
    };
    let (text, is_visible) = cursor_over(&mut app, "b");
    assert!(is_visible);
    assert_eq!(cursor_over(&mut app, "c"), (text.clone(), false));
    let (CursorIcon::Custom(bevy::window::CustomCursor::Image(image)), true) =
        cursor_over(&mut app, "d")
    else {
        panic!("not an image");
    };
    assert_eq!(image.hotspot, (0, 0));
    let image = app.world().resource::<Assets<Image>>().get(&image.handle);
    assert_eq!(image.unwrap().data.as_deref(), Some(&[79, 39, 19, 128][..]));
    assert_eq!(size(&app, &text), 32);
    send(&mut app, "+appearance look pointer-size=2");
    let (large, _) = cursor_over(&mut app, "b");
    assert_eq!(size(&app, &large), 64);
    send(&mut app, "+appearance look pointer-theme=system");
    let (system, _) = cursor_over(&mut app, "b");
    assert_eq!(system, SystemCursorIcon::Text.into());
}

#[test]
fn cursors_stay_while_something_is_held() {
    use bevy::window::SystemCursorIcon as Icon;
    let left = MouseButton::Left;
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+appearance look pointer-theme=system
         +view a:both class=flex {
           +view a:edge width=100 height=100 cursor=ew-resize events=pointerdown
           +view a:text width=100 height=100 cursor=text
         }",
    );
    mouse(&mut app, 50.0, 50.0, None);
    app.world_mut()
        .resource_mut::<ButtonInput<MouseButton>>()
        .press(left);
    assert_eq!(cursor_over(&mut app, "a:edge").0, Icon::EwResize.into());
    // Nobody holds on to it yet.
    assert_eq!(cursor_over(&mut app, "a:text").0, Icon::Text.into());
    cursor_over(&mut app, "a:edge");
    mouse(&mut app, 50.0, 50.0, Some((left, ButtonState::Pressed)));
    answer(&mut app, &output, "handled=true capture=true");
    let captures = |app: &App| {
        let state = app.world().resource::<events::engine::CaptureState>();
        state.snapshot().len()
    };
    assert_eq!(captures(&app), 1);
    assert_eq!(cursor_over(&mut app, "a:text").0, Icon::EwResize.into());
    mouse(&mut app, 50.0, 50.0, Some((left, ButtonState::Released)));
    answer(&mut app, &output, "handled=true");
    assert_eq!(captures(&app), 0);
    assert_eq!(cursor_over(&mut app, "a:text").0, Icon::Text.into());
}

#[test]
fn seats_become_idle() {
    let (mut app, output) = app_with_output();
    let wait = |app: &mut App| {
        std::thread::sleep(Duration::from_millis(450));
        app.update();
        app.update();
        output.take_now()
    };
    send(&mut app, "+view a:v width=9 height=9 keep-awake");
    send(
        &mut app,
        "?idle 0 seat after=400 ?idle 1 seat after=400 only-input",
    );
    let sent = wait(&mut app);
    assert!(
        sent.contains(".idle 1") && !sent.contains(".idle 0"),
        "{sent}"
    );

    // It begins when nobody can see it any more.
    send(&mut app, "@view a:v hidden");
    assert!(!output.take_now().contains(".idle"));
    let sent = wait(&mut app);
    assert!(sent.contains(".idle 0"), "{sent}");

    send(&mut app, "?active 0 compositor:seat ?active 1 a:other");
    let sent = wait(&mut app);
    assert!(!sent.contains(".active"), "{sent}");
    mouse(&mut app, 5.0, 5.0, None);
    let sent = wait(&mut app);
    assert!(
        sent.contains(".active 0") && !sent.contains(".active 1"),
        "{sent}"
    );
}

/// All that is sent until nothing else comes for a while. Events are answered with what
/// `ack` says to them.
fn talk(app: &mut App, output: &Output, ack: impl Fn(&str) -> &'static str) -> String {
    let mut all = String::new();
    for _ in 0..12 {
        std::thread::sleep(Duration::from_millis(3));
        app.update();
        let sent = output.take_now();
        for event in sent.split('!').skip(1) {
            let words: Vec<&str> = event.split_whitespace().collect();
            let answer = ack(event);
            queue(app, &format!("!ack {} {} {answer}", words[0], words[1]));
        }
        all += &sent;
    }
    all
}

#[test]
fn things_can_be_dragged() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view all class=\"flex flex-col\" {
             +view a:from width=100 height=100 events=pointermove
             +view b:to width=100 height=100 events=dragover { +view b:in width=100 height=50 }
         }",
    );
    let press = Some((MouseButton::Left, ButtonState::Pressed));
    let release = Some((MouseButton::Left, ButtonState::Released));
    let takes = |event: &str| match event.starts_with("dragover") {
        true => "handled=true action=move",
        false => "handled=false",
    };
    let begin = |app: &mut App, props: &str| {
        mouse(app, 50.0, 50.0, press);
        talk(app, &output, takes);
        send(
            app,
            &format!("+drag a:d types=image/png {props} {{ +view a:picture width=9 height=9 }}"),
        );
    };

    begin(&mut app, "actions=\"copy,move\" x=-4 y=-4");
    let sent = talk(&mut app, &output, takes);
    assert!(
        !sent.contains("dragtarget") && !sent.contains("dragend"),
        "{sent}"
    );
    // What is below it doesn't get the pointer any more, only the drag.
    mouse(&mut app, 50.0, 120.0, None);
    let sent = talk(&mut app, &output, takes);
    let over = "!dragover 0 b:to";
    assert!(sent.contains(over), "{sent}");
    assert!(sent.contains("types=image/png") && sent.contains("target=b:in"));
    assert!(sent.contains("!dragtarget 0 a:d action=move"), "{sent}");
    assert!(!sent.contains("pointermove"), "{sent}");
    let node = app.world().get::<Node>(find(&app, "a:d").unwrap()).unwrap();
    assert_eq!((node.left, node.top), (Val::Px(46.0), Val::Px(116.0)));

    mouse(&mut app, 50.0, 50.0, None);
    let sent = talk(&mut app, &output, takes);
    assert!(sent.contains("!dragleave 0 b:to drag=a:d"), "{sent}");
    assert!(sent.contains("!dragtarget 1 a:d") && !sent.contains("action=move"));

    mouse(&mut app, 50.0, 180.0, None);
    mouse(&mut app, 50.0, 180.0, release);
    let sent = talk(&mut app, &output, takes);
    let drop = sent.find("!drop 0 b:to").expect(&sent);
    assert!(sent[drop..].contains("action=move") && sent[drop..].contains("y=80"));
    let end = sent.find("!dragend 0 a:d action=move target=b:to");
    assert!(end.is_some_and(|end| end > drop), "{sent}");
    let sent = talk(&mut app, &output, takes);
    assert!(sent.is_empty(), "{sent}");
    send(&mut app, "-drag a:d");

    // Nobody wants it, or not in that way.
    begin(&mut app, "");
    mouse(&mut app, 50.0, 120.0, None);
    let sent = talk(&mut app, &output, takes);
    assert!(sent.contains("!dragtarget 3 a:d action=copy"), "{sent}");
    mouse(&mut app, 50.0, 120.0, release);
    let sent = talk(&mut app, &output, |_| "handled=false");
    assert!(sent.contains("!dragend 1 a:d") && !sent.contains("!drop"));

    // A late answer about another place doesn't count.
    send(&mut app, "-drag a:d");
    begin(&mut app, "");
    talk(&mut app, &output, takes);
    mouse(&mut app, 50.0, 120.0, None);
    mouse(&mut app, 50.0, 50.0, None);
    mouse(&mut app, 50.0, 50.0, release);
    let sent = talk(&mut app, &output, takes);
    assert!(sent.contains("!dragover"), "{sent}");
    assert!(
        sent.contains("!dragend 2 a:d") && !sent.contains("!drop"),
        "{sent}"
    );

    // The source or the escape key ends it.
    for by_key in [false, true] {
        send(&mut app, "-drag a:d");
        begin(&mut app, "");
        mouse(&mut app, 50.0, 120.0, None);
        talk(&mut app, &output, takes);
        if by_key {
            let world = app.world_mut();
            let mut windows = world.query_filtered::<Entity, With<PrimaryWindow>>();
            let window = windows.single(world).unwrap();
            world.write_message(KeyboardInput {
                key_code: KeyCode::Escape,
                logical_key: Key::Escape,
                state: ButtonState::Pressed,
                text: None,
                repeat: false,
                window,
            });
        } else {
            send(&mut app, "-drag a:d");
        }
        let sent = talk(&mut app, &output, takes);
        assert!(
            sent.contains("!dragleave") && !sent.contains("!drop"),
            "{sent}"
        );
        assert_eq!(sent.contains("!dragend"), by_key, "{sent}");
        mouse(&mut app, 50.0, 120.0, release);
        talk(&mut app, &output, takes);
    }

    // It was already released.
    send(&mut app, "+drag a:late types=text/plain");
    let sent = talk(&mut app, &output, takes);
    assert!(sent.contains("a:late") && sent.contains("!dragend"));
}

#[test]
fn what_is_dragged_can_be_held() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+drag-watcher s:w
         +view all class=\"flex flex-col\" {
             +view a:from width=100 height=100
             +view b:to width=100 height=100 events=dragover
             +view s:shelf width=100 height=100 events=dragover
         }",
    );
    let press = Some((MouseButton::Left, ButtonState::Pressed));
    let release = Some((MouseButton::Left, ButtonState::Released));
    let takes = |event: &str| match event {
        e if e.contains(" s:shelf ") => "handled=true action=hold",
        e if e.contains(" b:to ") => "handled=true action=move",
        _ => "handled=false",
    };
    let hold = |app: &mut App| {
        mouse(app, 50.0, 50.0, press);
        talk(app, &output, takes);
        send(
            app,
            "+drag a:d types=image/png actions=\"copy,move\" name=x {
                 +view a:picture width=200 height=20
             }",
        );
        mouse(app, 50.0, 280.0, None);
        let mut sent = talk(app, &output, takes);
        mouse(app, 50.0, 280.0, release);
        sent += &talk(app, &output, takes);
        send(
            app,
            "@view s:shelf { +hold s:h drag=a:d width=50 height=50 }",
        );
        sent + &talk(app, &output, takes)
    };
    let parent = |app: &App| {
        let picture = find(app, "a:d").unwrap();
        app.world().get::<ChildOf>(picture).map(|c| c.parent())
    };

    // Its source doesn't hear of it.
    let sent = hold(&mut app);
    assert!(sent.contains("!dragwatch 0 s:w what=start drag=a:d"));
    assert!(sent.contains("what=end"), "{sent}");
    let drop = sent.find("!drop 0 s:shelf drag=a:d").expect(&sent);
    assert!(sent[drop..].contains("action=hold") && sent[drop..].contains("name=x"));
    assert!(
        !sent.contains("dragend") && !sent.contains("dragtarget"),
        "{sent}"
    );
    // The picture is in there, as large as there is space.
    assert_eq!(parent(&app), find(&app, "s:h"));
    let picture = find(&app, "a:d").unwrap();
    let transform = app.world().get::<UiTransform>(picture).unwrap();
    assert_eq!(transform.scale, Vec2::splat(0.25));

    // Also with something else next to it
    send(&mut app, "@hold s:h { +view s:badge }");
    app.update();
    assert_eq!(parent(&app), find(&app, "s:h"));
    send(&mut app, "-view s:badge");

    // Dragged on to where nobody wants it, it goes back.
    let carry = |app: &mut App| {
        mouse(app, 25.0, 225.0, press);
        talk(app, &output, takes);
        send(app, ".carry s:h");
        talk(app, &output, takes)
    };
    carry(&mut app);
    assert_eq!(parent(&app), None);
    mouse(&mut app, 50.0, 50.0, None);
    talk(&mut app, &output, takes);
    mouse(&mut app, 50.0, 50.0, release);
    let sent = talk(&mut app, &output, takes);
    assert!(sent.contains("!dragend 0 s:h"), "{sent}");
    assert_eq!(sent.matches("!dragend").count(), 1, "{sent}");
    assert_eq!(parent(&app), find(&app, "s:h"));

    // From then on, it is as if it had never been released.
    carry(&mut app);
    mouse(&mut app, 50.0, 150.0, None);
    let sent = talk(&mut app, &output, takes);
    assert!(sent.contains("!dragtarget 0 a:d action=move"), "{sent}");
    mouse(&mut app, 50.0, 150.0, release);
    let sent = talk(&mut app, &output, takes);
    assert!(sent.contains("!drop 1 b:to drag=a:d"), "{sent}");
    assert!(
        sent.contains("!dragend 1 a:d action=move target=b:to"),
        "{sent}"
    );
    assert!(sent.contains("!dragend 2 s:h action=move"), "{sent}");
    send(&mut app, "-hold s:h -drag a:d");
    assert!(!talk(&mut app, &output, takes).contains("dragend"));

    // Whoever holds it lets go of it, or its source ends.
    hold(&mut app);
    send(&mut app, "-hold s:h");
    let sent = talk(&mut app, &output, takes);
    assert!(sent.contains("!dragend 3 a:d"), "{sent}");
    assert!(!sent.contains("action="), "{sent}");
    send(&mut app, "-drag a:d");
    hold(&mut app);
    send(&mut app, "-drag a:d");
    let sent = talk(&mut app, &output, takes);
    assert!(sent.contains("!dragend 4 s:h gone"), "{sent}");

    // It is still held after this has started again.
    send(
        &mut app,
        "+drag a:old types=text/plain @view s:shelf { +hold s:old drag=a:old width=9 height=9 }",
    );
    assert!(!talk(&mut app, &output, takes).contains("dragend"));
    // Nothing is pressed.
    send(&mut app, ".carry s:old");
    let sent = talk(&mut app, &output, takes);
    assert!(sent.contains("!dragend 5 s:old"), "{sent}");
}

#[test]
fn dragging_can_be_watched() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+drag-watcher s:w edge=left +view a:from width=300 height=100",
    );
    mouse(
        &mut app,
        200.0,
        50.0,
        Some((MouseButton::Left, ButtonState::Pressed)),
    );
    send(&mut app, "+drag a:d types=text/plain hold=none");
    let quiet = |_: &str| "handled=false";
    let sent = talk(&mut app, &output, quiet);
    assert!(
        sent.contains("what=start") && sent.contains("hold=none"),
        "{sent}"
    );
    for x in [100.0, 200.0, 100.0, 200.0, 100.0, 200.0] {
        mouse(&mut app, x, 50.0, None);
    }
    let sent = talk(&mut app, &output, quiet);
    assert_eq!(sent.matches("what=shake").count(), 1, "{sent}");
    mouse(&mut app, 1.0, 50.0, None);
    app.update();
    std::thread::sleep(Duration::from_millis(200));
    let sent = talk(&mut app, &output, quiet);
    assert_eq!(sent.matches("what=edge").count(), 1, "{sent}");
}

#[test]
fn colors_follow_the_appearance() {
    let mut app = app();
    let color = |app: &App, id| {
        let entity = find(app, id).unwrap();
        app.world().get::<BackgroundColor>(entity).unwrap().0
    };
    send(
        &mut app,
        "+view a class=bg-surface +appearance x color-scheme=light",
    );
    let light = color(&app, "a");
    // The last one counts, until it is gone.
    send(&mut app, "+appearance y color-scheme=dark");
    let dark = color(&app, "a");
    assert_ne!(light, dark);
    send(&mut app, "-appearance y");
    assert_eq!(color(&app, "a"), light);
    send(&mut app, "-appearance x");
    assert_eq!(
        color(&app, "a"),
        dark,
        "it is dark if nobody says otherwise"
    );
}

#[test]
fn others_can_know_the_colors() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+appearance x color-scheme=light accent='#ff0000'",
    );
    let out = output.take();
    assert!(
        out.contains("+theme theme-light color-scheme=light current"),
        "{out}"
    );
    assert!(out.contains("accent=\"#ff0000\""), "{out}");
    assert!(out.contains("surface=\"#fafafa\""), "{out}");
    assert!(out.contains("control-radius=6"), "{out}");
    assert!(out.contains("control-padding=12"), "{out}");
    send(&mut app, "-appearance x");
}

#[test]
fn classes_depend_on_the_appearance() {
    let mut app = app();
    send(
        &mut app,
        "+view a class=\"w-4 dark:w-8 light:contrast-more:w-12 h-control px-control rounded-menu\" +text t content=x class=text-base",
    );
    let width = |app: &App| get::<Node>(app, "a").width;
    let size = |app: &App| get::<TextFont>(app, "t").font_size;
    assert_eq!(width(&app), Val::Px(32.0));
    send(&mut app, "+appearance x color-scheme=light text-scale=1.5");
    assert_eq!(width(&app), Val::Px(16.0));
    assert_eq!(size(&app), FontSize::Px(24.0));
    assert_eq!(get::<Node>(&app, "a").height, Val::Px(36.0));
    assert_eq!(get::<Node>(&app, "a").padding.left, Val::Px(12.0));
    let round = BorderRadius::all(Val::Px(12.0));
    assert_eq!(get::<Node>(&app, "a").border_radius, round);
    send(&mut app, "@appearance x contrast=high ~text-scale");
    assert_eq!(width(&app), Val::Px(48.0));
    assert_eq!(size(&app), FontSize::Px(16.0));
    send(&mut app, "-appearance x");
}

/// The material of what has edges
fn edges_of(app: &App, id: &str) -> Handle<render::edges::EdgesMaterial> {
    type Node = crate::gpu::MaterialNode<render::edges::EdgesMaterial>;
    get::<Node>(app, id).0.clone()
}

#[test]
fn skins_are_classes() {
    let mut app = app();
    send(
        &mut app,
        "+view a class='w-4 skin-button skin-button-hover' +view b class='skin-nothing w-8 skin-mine'
         +text t content=x class='skin-control-label text-lg'",
    );
    let hex = |color: Color| color.to_srgba().to_hex();
    let color = |app: &App, id| hex(get::<BackgroundColor>(app, id).0);
    let text = |app: &App| hex(get::<TextColor>(app, "t").0);
    let named = |name| hex(style::theme::current().color(name).unwrap());
    assert_eq!(color(&app, "a"), named("control-hover"));
    assert_eq!(text(&app), named("fg"));
    assert_eq!(get::<Node>(&app, "a").width, Val::Px(16.0));
    let before = get::<Node>(&app, "a").clone();
    send(
        &mut app,
        "+skin s1 name=button class='rounded-full bg-black w-6 skin-list-selected'
         +skin s2 name=button-hover class='dark:bg-white light:bg-black'
         +skin s3 name=control-label class=text-danger
         +skin s4 name=mine class='w-12 border-2'",
    );
    assert_eq!(color(&app, "a"), "#FFFFFF");
    assert_eq!(text(&app), named("danger"));
    assert_eq!(get::<TextFont>(&app, "t").font_size, FontSize::Px(18.0));
    let width = |app: &App, id| get::<Node>(app, id).width;
    assert_eq!(width(&app, "a"), Val::Px(24.0), "it comes later");
    assert_eq!(width(&app, "b"), Val::Px(48.0));
    // The label of a button can move.
    send(&mut app, "@skin s3 class=translate-y-px");
    let shift = |app: &App| get::<UiTransform>(app, "t").translation;
    assert_eq!(shift(&app), Val2::new(Val::ZERO, Val::Px(1.0)));
    send(&mut app, "@skin s3 class=text-shadow-[1px_2px_0_white]");
    let shadow = get::<TextShadow>(&app, "t");
    assert_eq!(shadow.offset, Vec2::new(1.0, 2.0));
    assert_eq!(hex(shadow.color), "#FFFFFF");
    send(&mut app, "@skin s3 class=''");
    assert!(!has::<TextShadow>(&app, "t"));
    // The last one of a name counts.
    send(&mut app, "+skin s5 name=mine class=w-16 @skin s2 class=''");
    assert_eq!(width(&app, "b"), Val::Px(64.0));
    assert_eq!(color(&app, "a"), "#000000");
    send(&mut app, "-skin s1 -skin s2 -skin s3 -skin s4 -skin s5");
    // Buttons fade from one color to another again.
    for _ in 0..10 {
        app.update();
    }
    assert_eq!(get::<Node>(&app, "a"), &before);
    assert_eq!(color(&app, "a"), named("control-hover"));
    assert_eq!(width(&app, "b"), Val::Px(32.0));
}

#[test]
fn palettes_change_colors_and_sizes() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view a class='h-control bg-control rounded-control bubble shadow-md backdrop-blur-md'
         +view b class='rounded-full rounded-always'",
    );
    output.take_now();
    send(
        &mut app,
        "+palette p color-scheme=dark control='#112233' control-size=23 control-radius=3
           edge-dark='#010203'",
    );
    let height = |app: &App| get::<Node>(app, "a").height;
    let corners = |app: &App, id| get::<Node>(app, id).border_radius;
    assert_eq!(
        get::<BackgroundColor>(&app, "a").0.to_srgba().to_hex(),
        "#112233"
    );
    assert_eq!(height(&app), Val::Px(23.0));
    assert_eq!(corners(&app, "a"), BorderRadius::all(Val::Px(3.0)));
    assert!(has::<Group>(&app, "a"));
    let out = output.take_now();
    for part in [
        "control=\"#112233\"",
        "control-size=23",
        "edge-dark=\"#010203\"",
    ] {
        assert!(out.contains(part), "{part}: {out}");
    }
    send(&mut app, "@palette p corners=square effects=flat");
    assert_eq!(corners(&app, "a"), BorderRadius::all(Val::Px(0.0)));
    assert_ne!(corners(&app, "b"), BorderRadius::all(Val::Px(0.0)));
    assert!(!has::<Group>(&app, "a"), "there is no blur");
    let out = output.take_now();
    for part in ["control-radius=0", "corners=square", "effects=flat"] {
        assert!(out.contains(part), "{part}: {out}");
    }
    // There is only this one, whatever someone has chosen.
    send(&mut app, "+appearance x color-scheme=light");
    assert_eq!(height(&app), Val::Px(23.0));
    send(&mut app, "-palette p -appearance x");
    assert_eq!(height(&app), Val::Px(24.0));
    assert_eq!(corners(&app, "a"), BorderRadius::all(Val::Px(6.0)));
}

#[test]
fn text_in_something_selected() {
    let mut app = app();
    send(
        &mut app,
        "+view row class=skin-list-item { +view in {
           +text a content=x class=text-fg +text b content=x class=text-fg-muted
           +text c content=x class=text-danger +view sign class='w-2 h-2 bg-fg/40'
           +view field class=skin-field { +text d content=x class=text-fg }
         } }",
    );
    let hex = |color: Color| color.to_srgba().to_hex();
    let text = |app: &App, id| hex(get::<TextColor>(app, id).0);
    let ids = ["a", "b", "c", "d"];
    let before = ids.map(|id| text(&app, id));
    let named = |name| hex(style::theme::current().color(name).unwrap());
    assert_eq!(before[0], named("fg"));
    send(
        &mut app,
        "+skin s name=list-selected class='bg-accent inside-fg-[#102030]'",
    );
    assert_eq!(ids.map(|id| text(&app, id)), before, "it isn't selected");
    send(
        &mut app,
        "@view row class='skin-list-item skin-list-selected'",
    );
    assert_eq!(text(&app, "a"), "#102030");
    assert_eq!(text(&app, "b"), "#102030BF");
    assert_eq!(text(&app, "c"), before[2]);
    assert_eq!(text(&app, "d"), before[3], "fields are as always");
    let sign = |app: &App| hex(get::<BackgroundColor>(app, "sign").0);
    assert_eq!(sign(&app), "#10203066");
    // Something new, and something that moves away
    send(
        &mut app,
        "@view in { +text e content=x class=text-fg } +view other { +text b class=text-fg-muted content=x }",
    );
    assert_eq!(text(&app, "e"), "#102030");
    assert_eq!(text(&app, "b"), before[1]);
    send(&mut app, "@view row class=skin-list-item");
    assert_eq!(text(&app, "a"), before[0]);
    assert_eq!(text(&app, "e"), before[0]);
    send(
        &mut app,
        "@view row class='skin-list-item skin-list-selected'",
    );
    assert_eq!(text(&app, "a"), "#102030");
    send(&mut app, "-skin s");
    assert_eq!(text(&app, "a"), before[0]);
    // Ours has muted text in the color of the rest, which follows the appearance.
    let faint = |app: &App| {
        let fg = style::theme::current().color("fg").unwrap();
        assert_eq!(text(app, "e"), hex(fg));
        assert_eq!(text(app, "f"), hex(fg.with_alpha(0.75)));
    };
    send(
        &mut app,
        "@view in { +text f content=x class=text-fg-muted }",
    );
    faint(&app);
    send(&mut app, "+appearance all color-scheme=light");
    faint(&app);
}

#[test]
fn edges_come_and_go() {
    let mut app = app();
    send(
        &mut app,
        "+view g opacity=0.5 {
           +view a class='w-20 h-6 edge-raised' +view b class='w-10 h-4 edge-raised'
           +view c class='w-10 h-4' edges='white black' +view d class='w-10 h-4 bg-checks'
         }",
    );
    assert_eq!(edges_of(&app, "a"), edges_of(&app, "b"), "they share it");
    assert_ne!(edges_of(&app, "a"), edges_of(&app, "c"));
    assert!(has::<style::edges::Edges>(&app, "d"));
    let node = get::<Node>(&app, "a");
    assert_eq!(node.border, UiRect::DEFAULT, "they take no space");
    send(
        &mut app,
        "@view b class='w-10 h-4 edge-raised edge-pressed'",
    );
    assert_ne!(edges_of(&app, "a"), edges_of(&app, "b"));
    send(&mut app, "@view b class='w-10 h-4 edge-raised'");
    assert_eq!(edges_of(&app, "a"), edges_of(&app, "b"));
    let before = edges_of(&app, "a");
    send(&mut app, "+palette p edge-light='#ff0000'");
    assert_ne!(edges_of(&app, "a"), before, "the colors are others");
    send(
        &mut app,
        "-palette p @view a class=edge-none @view c ~edges @view d class=w-4",
    );
    for id in ["a", "c", "d"] {
        assert!(!has::<style::edges::Edges>(&app, id), "{id}");
    }
}

#[test]
fn ink_spreads_from_where_it_is_pressed() {
    use crate::gpu::MaterialNode;
    use ButtonState::{Pressed, Released};
    use render::splash::{SplashMaterial, Spreading};
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view p class=flex {
           +view a class=splash-white/25 width=100 height=100 events=pointerdown { +view in width=100 height=100 }
           +view b width=100 height=100 events=pointerdown
           +view c class=splash width=100 height=100 {
             +view d width=100 height=100 events=pointerdown
           }
         }",
    );
    let press = |app: &mut App, x, state| {
        mouse(app, x, 50.0, None);
        mouse(app, x, 50.0, Some((MouseButton::Left, state)));
        answer(app, &output, "handled=true");
        app.update();
    };
    let is_drawn = |app: &App, id: &str| has::<MaterialNode<SplashMaterial>>(app, id);
    press(&mut app, 50.0, Pressed);
    assert!(is_drawn(&app, "a") && !is_drawn(&app, "in"));
    for _ in 0..20 {
        app.update();
    }
    assert!(has::<Spreading>(&app, "a"), "it stays while it is held");
    press(&mut app, 50.0, Released);
    for _ in 0..20 {
        app.update();
    }
    assert!(!is_drawn(&app, "a") && !has::<Spreading>(&app, "a"));

    // Nothing without the class, nor below something else that is pressed
    for (x, id) in [(150.0, "b"), (250.0, "c"), (250.0, "d")] {
        press(&mut app, x, Pressed);
        assert!(!has::<Spreading>(&app, id), "{id}");
        press(&mut app, x, Released);
    }
    send(&mut app, "+appearance look reduced-motion");
    press(&mut app, 50.0, Pressed);
    assert!(!has::<Spreading>(&app, "a"));
}

#[test]
fn shortcuts_come_before_the_focus() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+keyboard keyboard +seat seat +view v events=\"keydown, keyup\" focusable
         +shortcut old keys=Meta+Space +shortcut s keys=\"Meta+Space F5\" +shortcut tap keys=Meta
         +shortcut held keys=\"Meta+F5\" hold +shortcut twice keys=Control*2",
    );
    app.world_mut()
        .write_message(events::seat::SeatInput::Autofocus {
            id: "v".into(),
            seats: String::new(),
        });
    app.update();
    output.take_now();
    let mut keys = |keys: &str| {
        for key in keys.split(' ') {
            if key == "lost" {
                app.world_mut().write_message(KeyboardFocusLost);
                continue;
            }
            let (logical_key, key_code) = match &key[1..] {
                "M" => (Key::Super, KeyCode::SuperLeft),
                "C" => (Key::Control, KeyCode::ControlLeft),
                "S" => (Key::Space, KeyCode::Space),
                "F5" => (Key::F5, KeyCode::F5),
                _ => (Key::Character("a".into()), KeyCode::KeyA),
            };
            let world = app.world_mut();
            let mut windows = world.query_filtered::<Entity, With<PrimaryWindow>>();
            let window = windows.single(world).unwrap();
            let is_down = key.starts_with('+');
            world.write_message(KeyboardInput {
                key_code,
                text: None,
                logical_key,
                state: if is_down {
                    ButtonState::Pressed
                } else {
                    ButtonState::Released
                },
                repeat: false,
                window,
            });
        }
        let mut sent = Vec::new();
        for _ in 0..12 {
            app.update();
            let out = output.take_now();
            let lines = out.lines().filter(|l| l.contains('!'));
            for line in lines.map(str::to_owned) {
                let words: Vec<&str> = line.split_whitespace().collect();
                let at = words.iter().position(|w| w.starts_with('!')).unwrap();
                if words[at].starts_with("!key") {
                    let kind = words[at].trim_start_matches('!');
                    send(
                        &mut app,
                        &format!("!ack {kind} {} handled=true", words[at + 1]),
                    );
                    let key = words.iter().find(|w| w.starts_with("key=")).unwrap();
                    sent.push(format!("{kind} {key}"));
                } else if words[at] == "!activate" {
                    sent.push(words[at + 2].to_owned());
                } else if words[at] == "!release" {
                    sent.push(format!("release {}", words[at + 2]));
                }
            }
        }
        sent.join(", ")
    };
    // The one that was made last gets it, and the app no part of the key.
    assert_eq!(keys("+M +S -S -M"), "keydown key=Meta, s, keyup key=Meta");
    assert_eq!(keys("+F5 -F5"), "s");
    assert_eq!(keys("+M -M"), "keydown key=Meta, tap, keyup key=Meta");
    assert_eq!(
        keys("+M +a -a -M"),
        "keydown key=Meta, keydown key=a, keyup key=a, keyup key=Meta"
    );
    // It is over once Meta is released, however often it was pressed.
    assert_eq!(
        keys("+M +F5 -F5 +F5 -F5 -M"),
        "keydown key=Meta, held, held, release held, keyup key=Meta"
    );
    let once = "keydown key=Control, keyup key=Control";
    let twice =
        "keydown key=Control, keyup key=Control, keydown key=Control, twice, keyup key=Control";
    assert_eq!(keys("+C -C +C -C"), twice);
    // Someone goes to another window with Meta+Tab, of which we only hear this.
    let lost = "keydown key=Meta, keyup key=Meta";
    assert_eq!(keys("+M") + ", " + &keys("lost -M"), lost);
    assert_eq!(keys("+C"), "keydown key=Control");
    assert_eq!(keys("lost -C"), "keyup key=Control");
    assert_eq!(keys("+C -C"), once);
    keys("+a -a");
    // The third time begins from the start.
    assert_eq!(keys("+C -C +C -C"), twice);
    assert_eq!(keys("+C -C"), once);
    assert!(!keys("+a -a +C -C").contains("twice"));
    assert!(!keys("+C +a -a -C +C -C +M -M +C -C").contains("twice"));
}

/// What a program in a terminal asks for gets to the owner of the tty.
#[test]
fn interactive_ttys() {
    let mut app = app();
    send(
        &mut app,
        "+view p width=500 height=300 { +tty y interactive caret=outline +tty z cols=9 rows=2 }",
    );
    let feed = |app: &mut App, id: &str, text: &str| {
        let tty = find(app, id).unwrap();
        let mut state = app.world_mut().get_mut::<tty::TtyState>(tty).unwrap();
        state.feed(text.as_bytes());
        app.update();
    };
    let handles = |app: &App| get::<tty::TtyState>(app, "y").has_caret_entity();
    assert!(handles(&app));
    feed(&mut app, "y", "\x1b[?25l");
    assert!(!handles(&app));

    // Line feeds are only that here.
    feed(&mut app, "y", "ab\ncd");
    assert_eq!(get::<tty::TtyState>(&app, "y").cursor_point(), (4, 1));
    feed(&mut app, "z", "ab\ncd");
    assert_eq!(get::<tty::TtyState>(&app, "z").cursor_point(), (2, 1));

    send(
        &mut app,
        ".select y column=0 row=0 .extend y column=1.6 row=0",
    );
    let text = |app: &App| {
        let state = get::<tty::TtyState>(app, "y");
        state.term().selection_to_string()
    };
    assert_eq!(text(&app).as_deref(), Some("ab"));
    send(&mut app, ".select y by=word column=2 row=1");
    assert_eq!(text(&app).as_deref(), Some("cd"));
    send(&mut app, ".select y by=none");
    assert_eq!(text(&app), None);
    feed(&mut app, "y", &"line\r\n".repeat(100));
    let offset = |app: &App| {
        let state = get::<tty::TtyState>(app, "y");
        state.term().grid().display_offset()
    };
    send(&mut app, ".scroll y lines=7");
    assert_eq!(offset(&app), 7);
    send(&mut app, ".scroll y to=bottom");
    assert_eq!(offset(&app), 0);

    // What programs write is never a command, even if it looks like one.
    use base64::Engine;
    let evil = "\x1bcA\x1b_B-view p +view q\x1b\\\x1b_Ga=d\x1b\\BC";
    let data = base64::engine::general_purpose::STANDARD.encode(evil);
    send(&mut app, &format!("?write 0 y data={data:?}"));
    assert!(find(&app, "p").is_some() && find(&app, "q").is_none());
    send(&mut app, ".select y by=all");
    let all = text(&app).unwrap();
    assert!(all.trim_end() == "ABC", "{all:?}");
    send(
        &mut app,
        "?write 1 y data=\"%\" ?write 2 p data=\"\" ?write 3 none",
    );
}

/// What a program begins to draw is seen once it is done, or if it takes too long.
#[test]
fn updates_of_terminals() {
    let mut app = app();
    send(
        &mut app,
        "+view p width=500 height=300 { +tty y interactive }",
    );
    let mut feed = |text: &str, wait: u64| {
        let tty = find(&app, "y").unwrap();
        let mut state = app.world_mut().get_mut::<tty::TtyState>(tty).unwrap();
        state.feed(text.as_bytes());
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(wait));
        app.update();
        get::<tty::TtyState>(&app, "y").cursor_point().0
    };
    assert_eq!(feed("ab", 0), 2);
    assert_eq!(feed("\x1b[?2026h\rcde", 0), 2);
    assert_eq!(feed("f\x1b[?2026l", 0), 4);
    assert_eq!(feed("\x1b[?2026h\rx", 160), 1);
}

/// Classes for how much space there is
#[test]
fn breakpoints() {
    let mut app = app();
    let inside = "class='w-[10px] md:w-[20px] max-lg:h-[5px] @sm:w-[30px]'";
    send(
        &mut app,
        &format!(
            "+view screen {inside}
             +view win class='@window w-[700px] h-[300px]' {{
               +view box class='@container w-[300px]' {{ +view a {inside} }}
               +view b {inside}
             }}"
        ),
    );
    app.update();
    let size = |app: &App, id: &str| get::<ComputedNode>(app, id).size;
    // The screen has 1280.
    assert_eq!(size(&app, "screen"), Vec2::new(30.0, 0.0));
    assert_eq!(size(&app, "a"), Vec2::new(10.0, 5.0));
    assert_eq!(size(&app, "b"), Vec2::new(30.0, 5.0));
    send(&mut app, "@view win class='@window w-[1100px] h-[300px]'");
    app.update();
    assert_eq!(size(&app, "a").x, 20.0);
    assert_ne!(size(&app, "a").y, 5.0);
    send(
        &mut app,
        "@view box class='@container w-[400px]' { +view c class='w-1 @sm:w-2' }",
    );
    app.update();
    assert_eq!(size(&app, "a").x, 30.0);
    assert_eq!(size(&app, "c").x, 8.0);
    // Somewhere else
    send(
        &mut app,
        "@view box class='w-[400px]' @view win class='w-[100px]'",
    );
    app.update();
    assert_eq!(size(&app, "c").x, 8.0);
}

/// What covers the edges of a window is known to all that is in it.
#[test]
fn safe_areas() {
    let mut app = app();
    send(
        &mut app,
        "+view w class='absolute w-[400px] h-[300px] flex flex-col' safe-area='36 0 20' safe-corners='0 90 0 0' {
           +view bar class='w-full shrink-0 h-safe-top-or-10 px-safe-top-or-2' {
             +view inner class='w-full h-1 px-safe-top'
           }
           +layer rest class='w-full flex-1 pb-safe' safe-area='0 inherit inherit' {
             +view deep class='w-2 h-2 pt-safe pb-safe'
           }
         }
         +view other class='pt-safe'",
    );
    let padding = |app: &App, id: &str| {
        let p = get::<ComputedNode>(app, id).padding;
        [p.min_inset.y, p.max_inset.x, p.max_inset.y, p.min_inset.x]
    };
    assert_eq!(get::<ComputedNode>(&app, "bar").size.y, 40.0);
    assert_eq!(padding(&app, "bar"), [0.0, 90.0, 0.0, 8.0]);
    assert_eq!(padding(&app, "inner"), [0.0; 4]);
    assert_eq!(padding(&app, "rest"), [0.0, 0.0, 20.0, 0.0]);
    assert_eq!(padding(&app, "deep"), [0.0; 4]);
    assert_eq!(padding(&app, "other"), [0.0; 4]);
    // Everyone hears about it when that changes, and those that are new or come from elsewhere.
    send(
        &mut app,
        "@view w safe-area='50 0 30' safe-corners='70 0 0 0' { @view other }
         @layer rest class='w-full flex-1' { +view new class='w-1 pb-safe' }",
    );
    assert_eq!(padding(&app, "bar"), [0.0, 8.0, 0.0, 70.0]);
    assert_eq!(padding(&app, "deep"), [0.0, 0.0, 30.0, 0.0]);
    assert_eq!(padding(&app, "new"), [0.0, 0.0, 30.0, 0.0]);
    send(&mut app, "@view w { +view other class='pt-safe' }");
    assert_eq!(padding(&app, "other"), [50.0, 0.0, 0.0, 0.0]);
    send(&mut app, "@view w ~safe-area ~safe-corners");
    for id in ["bar", "deep", "other"] {
        assert_eq!(
            padding(&app, id)[2..],
            [0.0, if id == "bar" { 8.0 } else { 0.0 }]
        );
        assert_eq!(padding(&app, id)[0], 0.0);
    }
}

/// What a keyboard pushes up goes back down together with it.
#[test]
fn safe_areas_with_a_transition() {
    let mut app = app();
    let bottom = |app: &App| get::<ComputedNode>(app, "foot").padding.max_inset.y;
    send(
        &mut app,
        "+view w class='absolute w-[400px] h-[300px] transition-all' safe-area='0 0 200' {
           +view foot class='w-full pb-safe' }",
    );
    // Only with a transition of its own
    send(&mut app, "@view w safe-area='0 0 100' transition=none");
    assert_eq!(bottom(&app), 100.0);
    send(
        &mut app,
        "@view w safe-area='0 0 20' transition='safe-area 60ms linear'",
    );
    assert!(bottom(&app) > 20.0, "{}", bottom(&app));
    let mut steps = vec![bottom(&app)];
    for _ in 0..100 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        app.update();
        steps.push(bottom(&app));
        if bottom(&app) == 20.0 {
            break;
        }
    }
    assert!(steps.is_sorted_by(|a, b| a >= b), "{steps:?}");
    assert!(steps.iter().any(|s| (25.0..95.0).contains(s)), "{steps:?}");
    assert_eq!(steps.last(), Some(&20.0));
}

/// Corners with the center of those of the closest rounded thing around them
#[test]
fn concentric_corners() {
    let mut app = app();
    send(
        &mut app,
        "+view card class='absolute w-[200px] h-[200px] rounded-2xl border p-2 flex flex-col' {
           +view plain class='w-full flex flex-col' {
             +view a class='w-full h-10 shrink-0 rounded-concentric' {
               +view inner class='absolute left-1 top-1 w-5 h-5 rounded-concentric-sm'
             }
             +view b class='w-full h-10 shrink-0 rounded-concentric'
             +view c class='absolute left-[60px] top-[60px] w-10 h-10 rounded-concentric-md'
             +layer d class='absolute left-0 top-0 w-10 h-10 rounded-tl-concentric rounded-br'
           }
         }",
    );
    let radii = |app: &App, id: &str| {
        let r = get::<ComputedNode>(app, id).border_radius;
        [r.top_left, r.top_right, r.bottom_right, r.bottom_left].map(|r| r.x)
    };
    // The border and the padding take 9 of 16.
    assert_eq!(radii(&app, "a"), [7.0; 4]);
    assert_eq!(radii(&app, "b"), [7.0; 4]);
    assert_eq!(radii(&app, "inner"), [3.0, 3.0, 2.0, 3.0]);
    assert_eq!(radii(&app, "c"), [6.0; 4]);
    assert_eq!(radii(&app, "d"), [7.0, 0.0, 4.0, 0.0]);
    // It follows what is around it, also when that gets less round.
    send(
        &mut app,
        "@view card class='absolute w-[200px] h-[200px] rounded-xl p-2'",
    );
    assert_eq!(radii(&app, "a"), [4.0; 4]);
    send(
        &mut app,
        "@view b class='w-full h-10 rounded-lg' @view a class='h-10 w-full' border-radius='concentric(5) 1 1 0'",
    );
    assert_eq!(radii(&app, "b"), [8.0; 4]);
    assert_eq!(radii(&app, "a"), [5.0, 1.0, 1.0, 0.0]);

    // Scrolling doesn't bring anything closer to the corners.
    send(
        &mut app,
        "+view list class='absolute w-[100px] h-[100px] rounded-2xl p-1 overflow-y-scroll' scroll-y=30 {
           +view content class='w-full shrink-0 flex flex-col' {
             +view one class='w-full h-10 shrink-0 rounded-concentric'
             +view two class='w-full h-10 shrink-0 rounded-concentric'
             +view three class='w-full h-10 shrink-0 rounded-concentric'
           }
         }",
    );
    for id in ["one", "two", "three"] {
        assert_eq!(radii(&app, id), [12.0; 4], "{id}");
    }
}

/// With `clip-corners`, only those are round that are in the corners of what is around it.
#[test]
fn corners_that_cut_off_pages() {
    let mut app = app();
    send(
        &mut app,
        "+view body class='absolute w-[400px] h-[200px] rounded-2xl flex flex-col' {
           +view bar class='w-full h-10 shrink-0'
           +view row class='w-full flex-1 min-h-0 flex flex-row' {
             +view side class='w-24 h-full shrink-0'
             +view pages class='flex-1 h-full rounded-concentric overflow-clip' clip-corners=true
           }
         }",
    );
    app.update();
    let radii = |app: &App| {
        let r = get::<ComputedNode>(app, "pages").border_radius;
        [r.top_left, r.top_right, r.bottom_right, r.bottom_left].map(|r| r.x)
    };
    // Below the bar, and next to a sidebar
    assert_eq!(radii(&app), [0.0, 0.0, 16.0, 0.0]);
    send(&mut app, "-view bar -view side");
    app.update();
    assert_eq!(radii(&app), [16.0; 4]);
    // The window fills the screen.
    send(
        &mut app,
        "@view body class='absolute w-[400px] h-[200px] flex flex-col'",
    );
    app.update();
    assert_eq!(radii(&app), [0.0; 4]);
}

/// How far down something is drawn, in its own height
fn moved(app: &App, entity: Entity) -> f32 {
    match app
        .world()
        .get::<UiTransform>(entity)
        .unwrap()
        .translation
        .y
    {
        Val::Percent(y) => y,
        Val::Px(0.0) => 0.0,
        other => panic!("{other:?}"),
    }
}

#[test]
fn views_come_and_go() {
    let mut app = app();
    let sheet = "+view clip class=overflow-clip {
        +view sheet class=\"h-10 translate-y-0 transition-all duration-300 ease-linear\"
            enter=-translate-y-full exit=\"-translate-y-full opacity-0\" events=pointerdown {
            +text t content=Hello
        }
    }";
    send(&mut app, sheet);
    let entity = find(&app, "sheet").unwrap();
    let at = moved(&app, entity);
    assert!((-100.0..-80.0).contains(&at), "{at}");
    (0..12).for_each(|_| app.update());
    assert_eq!(moved(&app, entity), 0.0);
    // It only comes once.
    send(&mut app, sheet);
    assert_eq!(moved(&app, entity), 0.0);

    // Its ID is free at once, and it goes on without anyone being able to reach it.
    send(&mut app, "-view clip");
    assert!(find(&app, "sheet").is_none() && find(&app, "t").is_none());
    let at = moved(&app, entity);
    assert!((-40.0..0.0).contains(&at), "{at}");
    assert_eq!(
        app.world()
            .get::<crate::props::view::ViewProps>(entity)
            .unwrap()
            .events,
        None
    );
    send(&mut app, sheet);
    let new = find(&app, "sheet").unwrap();
    assert_ne!(new, entity);
    (0..12).for_each(|_| app.update());
    assert!(app.world().get_entity(entity).is_err());
    assert_eq!(moved(&app, new), 0.0);

    // It goes with what it is in.
    send(
        &mut app,
        "+view all { +view it transition=\"opacity 9s\" exit=opacity-0 }",
    );
    let it = find(&app, "it").unwrap();
    send(&mut app, "-view it");
    assert!(app.world().get_entity(it).is_ok());
    // Its siblings don't put it somewhere else.
    send(&mut app, "@view all { +view other order=-1 }");
    assert!(app.world().get::<ChildOf>(it).is_some());
    send(&mut app, "-view all");
    assert!(app.world().get_entity(it).is_err());
    // It doesn't take forever.
    send(
        &mut app,
        "+view it transition=\"opacity 9s\" exit=opacity-0",
    );
    let it = find(&app, "it").unwrap();
    send(&mut app, "-view it");
    (0..80).for_each(|_| app.update());
    assert!(app.world().get_entity(it).is_err());
}

#[test]
fn a_lock_covers_everything() {
    let (mut app, output) = app_with_output();
    let is_locked = |app: &App| app.world().contains_resource::<crate::locked::Locked>();
    let x = |app: &mut App, text: &str| {
        send(app, text);
        press(app, "compositor:keyboard", "x", "x");
        deliver(app, &output, unhandled)
    };
    let sent = x(
        &mut app,
        "+seat compositor:seat +keyboard compositor:keyboard seat=seat
        +view a:one focusable events=keydown .focus a:one",
    );
    assert_eq!(sent, ["keydown a:one x"]);
    let lock = "+lock l:lock focus-over { +view l:p focusable autofocus events=keydown }";
    assert_eq!(x(&mut app, lock), ["keydown l:p x"]);
    // Whatever others do
    let other = ".focus a:one +view a:two focusable autofocus order=99999 events=keydown";
    assert_eq!(x(&mut app, other), ["keydown l:p x"]);
    // Whoever has locked it crashes.
    assert!(x(&mut app, "-lock l:lock").is_empty() && is_locked(&app));
    assert_eq!(x(&mut app, lock), ["keydown l:p x"]);
    let sent = x(
        &mut app,
        "@lock l:lock open @lock l:lock class=h-full -lock l:lock",
    );
    assert_eq!(sent, ["keydown a:one x"]);
    assert!(!is_locked(&app));
}

#[test]
fn fonts_of_objects_are_there_as_long_as_these() {
    let (mut app, _) = app_with_output();
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/fonts/Felipa-Regular.ttf"
    );
    let count = |app: &mut App, name: &str| {
        let mut cx = app.world_mut().resource_mut::<bevy::text::FontCx>();
        let family = cx.collection.family_by_name(name);
        family.map_or(0, |f| f.fonts().len())
    };
    send(
        &mut app,
        &format!(
            "+font a:f path=\"{file}\" +font a:broken path=\"/dev/null\"
             +text a:t content=Hello font-family=\"$font(a:f), serif\""
        ),
    );
    assert_eq!(count(&mut app, "$font(a:f)"), 1);
    assert_eq!(count(&mut app, "$font(a:broken)"), 0);
    let font = get::<TextFont>(&app, "a:t").font.clone();
    let expected = FontSource::family("$font(a:f)");
    assert_eq!(font.flatten().first(), Some(&&expected));

    // The second one in a file with only one isn't there.
    send(&mut app, "@font a:f index=1");
    assert_eq!(count(&mut app, "$font(a:f)"), 0);
    send(&mut app, "@font a:f index=0");
    assert_eq!(count(&mut app, "$font(a:f)"), 1);
    send(&mut app, "-font a:f");
    assert_eq!(count(&mut app, "$font(a:f)"), 0);
}

#[test]
fn other_fonts_are_found_without_losing_ours() {
    let (mut app, _) = app_with_output();
    let is_loading = |app: &App| {
        let store = app.world().resource::<crate::font::FontStore>();
        store.is_updating()
    };
    send(&mut app, "+font-library fonts:all version=1");
    assert!(!is_loading(&app), "it knows these");
    send(&mut app, "@font-library fonts:all version=2");
    for _ in 0..600 {
        if !is_loading(&app) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        app.update();
    }
    assert!(!is_loading(&app));
    let mut cx = app.world_mut().resource_mut::<bevy::text::FontCx>();
    assert!(cx.collection.family_id("BYO Symbols").is_some());
}

/// See `third_party/parley.patch`. The arrows are from another font.
#[test]
fn ligatures_after_another_font_are_measured() {
    let mut app = app();
    send(
        &mut app,
        "+text t content=\"▸▸▸fixffi\" font-family=\"Source Serif 4\"",
    );
    wait_for_fonts(&mut app, "t");
    let block = get::<bevy::text::ComputedTextBlock>(&app, "t");
    let text = block.buffer();
    let all = text.calculate_content_widths().max;
    let line = text.lines().next().unwrap().metrics().advance;
    assert!(all > 10.0);
    assert!((all - line).abs() < 0.01, "{line} instead of {all}");
}

/// Put a finger on the screen, move it or lift it, as the window would report it.
fn finger(app: &mut App, id: u64, phase: bevy::input::touch::TouchPhase, x: f32, y: f32) {
    let world = app.world_mut();
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)
        .unwrap();
    let touch = bevy::input::touch::TouchInput {
        phase,
        position: Vec2::new(x, y),
        window,
        force: None,
        id,
    };
    world.write_message(WindowEvent::from(touch));
    world.write_message(touch);
}

#[test]
fn fingers_pinch() {
    use bevy::input::touch::TouchPhase::{Ended, Moved, Started};
    let (mut app, output) = app_with_output();
    let kinds = "pointerdown, pointermove, pointerup, pointercancel, click";
    send(
        &mut app,
        &format!(
            "+view outer width=400 height=200 events=\"pinch, {kinds}\" {{
                +view inner width=400 height=200
            }}"
        ),
    );
    let update = |app: &mut App| {
        app.update();
        app.update();
        answer(app, &output, "handled=true")
    };
    finger(&mut app, 1, Started, 100.0, 50.0);
    let sent = update(&mut app);
    assert!(sent.contains(&"pointerdown outer x=100".into()), "{sent:?}");
    // With the second one, neither is a pointer any more.
    finger(&mut app, 2, Started, 200.0, 50.0);
    let sent = update(&mut app);
    assert_eq!(sent, ["pointercancel outer x=100", "pinch outer x=150"]);
    finger(&mut app, 2, Moved, 300.0, 50.0);
    app.update();
    app.update();
    let sent = output.take_now();
    for part in [
        "!pinch 1 outer x=200.0",
        "phase=move",
        "scale=2.0",
        "source=touch",
    ] {
        assert!(sent.contains(part), "{part}: {sent}");
    }
    assert!(!sent.contains("pointermove"), "{sent}");
    send(&mut app, "!ack pinch 1 handled=true");
    finger(&mut app, 2, Ended, 300.0, 50.0);
    let sent = update(&mut app);
    assert_eq!(sent, ["pinch outer x=200"]);
    // The one that is left does nothing.
    finger(&mut app, 1, Moved, 120.0, 50.0);
    finger(&mut app, 1, Ended, 120.0, 50.0);
    assert!(update(&mut app).is_empty());
    finger(&mut app, 3, Started, 100.0, 50.0);
    let sent = update(&mut app);
    assert!(sent.contains(&"pointerdown outer x=100".into()), "{sent:?}");
}

/// Turn the wheel, as the window would report it.
const FINGER_KINDS: &str =
    "pointerdown, pointermove, pointerup, pointercancel, pointerleave, click, auxclick";

/// A list of 300 px in 100, with one row that hears of everything
fn list_for_fingers() -> (App, Output) {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        &format!(
            "+view list width=200 height=100 class=\"overflow-y-scroll\" {{
               +view row width=200 height=300 flex-shrink=0 events=\"{FINGER_KINDS}\"
             }}"
        ),
    );
    output.take_now();
    (app, output)
}

#[test]
fn a_finger_pulls_the_keyboard_away() {
    use bevy::input::touch::TouchPhase::{Ended, Moved, Started};
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view list width=200 height=100 class=\"overflow-y-scroll\" {
            +view row width=200 height=300 flex-shrink=0
         }
         +ime k:ime on-screen
         +view k:keys class=\"absolute left-0 top-[60px] w-[200px] h-[40px] overflow-y-scroll\" {
            +view k:tall width=200 height=90 flex-shrink=0
         }",
    );
    output.take_now();
    let pulls = |app: &mut App, phase, y| {
        finger(app, 1, phase, 100.0, y);
        app.update();
        app.update();
        let out = output.take();
        let all = out.lines().filter(|l| l.contains("!pull"));
        all.map(|l| l.trim().to_owned())
            .collect::<Vec<_>>()
            .join(" ")
    };
    for y in [20.0, 35.0, 50.0] {
        let phase = if y == 20.0 { Started } else { Moved };
        assert_eq!(pulls(&mut app, phase, y), "");
    }
    let out = pulls(&mut app, Moved, 70.0);
    assert!(out.contains("k:ime client-y=70 type=start"), "{out}");
    let out = pulls(&mut app, Moved, 90.0);
    assert!(out.contains("client-y=90 type=move"), "{out}");
    let out = pulls(&mut app, Ended, 90.0);
    assert!(out.contains("type=end speed="), "{out}");
    // What is in the keyboard itself only scrolls.
    for (phase, y) in [(Started, 95.0), (Moved, 80.0), (Moved, 70.0), (Ended, 70.0)] {
        assert_eq!(pulls(&mut app, phase, y), "");
    }
}

/// Move a finger, and return which events there were.
fn touch(
    app: &mut App,
    output: &Output,
    phase: bevy::input::touch::TouchPhase,
    (x, y): (f32, f32),
) -> Vec<String> {
    finger(app, 1, phase, x, y);
    app.update();
    let sent = answer(app, output, "handled=true");
    let kind = |event: String| event.split(' ').next().unwrap_or_default().to_owned();
    sent.into_iter().map(kind).collect()
}

fn scrolled(app: &App, id: &str) -> f32 {
    let view = find(app, id).unwrap();
    app.world().get::<ScrollPosition>(view).unwrap().y
}

#[test]
fn a_finger_scrolls_and_flicks() {
    use bevy::input::touch::TouchPhase::{Ended, Moved, Started};
    let (mut app, output) = list_for_fingers();
    let mut sent = touch(&mut app, &output, Started, (100.0, 90.0));
    for y in [80.0, 70.0, 60.0] {
        sent.extend(touch(&mut app, &output, Moved, (101.0, y)));
    }
    // The first step only says what it is for.
    let moved = scrolled(&app, "list");
    assert!((15.0..25.0).contains(&moved), "{moved}");
    sent.extend(touch(&mut app, &output, Ended, (101.0, 50.0)));
    // It goes on by itself.
    for _ in 0..10 {
        app.update();
    }
    assert!(scrolled(&app, "list") > moved + 5.0);
    // Nobody thinks that the row was pressed.
    assert!(
        !sent.iter().any(|e| e == "pointerup" || e == "click"),
        "{sent:?}"
    );
}

#[test]
fn a_finger_presses_what_scrolls() {
    use bevy::input::touch::TouchPhase::{Ended, Moved, Started};
    let (mut app, output) = list_for_fingers();
    // Nobody knows yet.
    finger(&mut app, 1, Started, 100.0, 50.0);
    app.update();
    assert!(!output.take_now().contains("pointerdown"));
    let sent = touch(&mut app, &output, Ended, (100.0, 52.0));
    assert_eq!(sent, ["pointerdown", "pointerup", "click", "pointerleave"]);

    // It can't be scrolled to the side.
    finger(&mut app, 1, Started, 100.0, 50.0);
    app.update();
    let sent = touch(&mut app, &output, Moved, (60.0, 52.0));
    assert_eq!(sent, ["pointerdown", "pointermove"]);
    let sent = touch(&mut app, &output, Ended, (60.0, 90.0));
    assert!(sent.contains(&"pointerup".to_owned()), "{sent:?}");
    assert_eq!(scrolled(&app, "list"), 0.0);
}

#[test]
fn a_finger_that_is_held_is_the_right_button() {
    use bevy::input::touch::TouchPhase::{Ended, Started};
    let (mut app, output) = list_for_fingers();
    finger(&mut app, 1, Started, 100.0, 50.0);
    // More than half a second
    for _ in 0..20 {
        app.update();
    }
    let kinds = |sent: Vec<String>| -> Vec<String> {
        let kind = |event: &String| event.split(' ').next().unwrap_or_default().to_owned();
        sent.iter().map(kind).collect()
    };
    let sent = kinds(answer(&mut app, &output, "handled=true"));
    assert_eq!(
        sent,
        ["pointerdown", "pointerdown", "pointerup", "auxclick"]
    );
    let sent = touch(&mut app, &output, Ended, (100.0, 50.0));
    assert_eq!(sent[0], "pointerup");
}

#[test]
fn views_say_what_fingers_do() {
    use bevy::input::touch::TouchPhase::{Moved, Started};
    let (mut app, output) = list_for_fingers();
    send(&mut app, "@view row touch-action=none");
    let sent = touch(&mut app, &output, Started, (100.0, 90.0));
    assert_eq!(sent, ["pointerdown"]);
    let sent = touch(&mut app, &output, Moved, (100.0, 40.0));
    assert_eq!(sent, ["pointermove"]);
    assert_eq!(scrolled(&app, "list"), 0.0);
}

/// A page that scrolls by itself, and captures the pointer to select text with a mouse
const PAGE: &str = "+view a:page width=200 height=200 touch-action=scroll \
    events=\"pointerdown, pointermove, pointerup, pointercancel, scroll\"";

/// The events that there were, or their phase, until there are no more, or as often as `most` says. All are handled, and
/// `a:page` captures what it is pressed with.
fn page_events(app: &mut App, output: &Output, most: usize) -> Vec<String> {
    let mut events = Vec::new();
    for _ in 0..most {
        let sent = output.take_now();
        if sent.is_empty() {
            break;
        }
        for event in sent.split('!').skip(1) {
            let words: Vec<&str> = event.split_whitespace().collect();
            let phase = words.iter().find_map(|w| w.strip_prefix("phase="));
            events.push(phase.unwrap_or(words[0]).to_owned());
            let capture = if words[0] == "pointerdown" {
                "capture"
            } else {
                ""
            };
            let ack = format!("!ack {} {} handled=true {capture}", words[0], words[1]);
            queue(app, &ack);
        }
        app.update();
    }
    events
}

#[test]
fn what_scrolls_by_itself_goes_on_after_a_finger() {
    use bevy::input::touch::TouchPhase::{Ended, Moved, Started};
    let (mut app, output) = app_with_output();
    send(&mut app, PAGE);
    let mut go = |phase, y: f32, frames: usize| {
        finger(&mut app, 1, phase, 100.0, y);
        (0..frames).for_each(|_| app.update());
    };
    go(Started, 180.0, 1);
    for y in [160.0, 130.0, 100.0] {
        go(Moved, y, 1);
    }
    go(Ended, 100.0, 1);
    app.update();
    let mut events = page_events(&mut app, &output, 6);
    events.dedup();
    assert_eq!(events[..3], ["move", "end", "momentum"], "{events:?}");
    assert!(!events.contains(&"pointerdown".to_owned()), "{events:?}");

    // Whoever touches it holds it, and presses nothing.
    finger(&mut app, 1, Started, 100.0, 100.0);
    app.update();
    let events = page_events(&mut app, &output, 20);
    let end = events.iter().rposition(|e| e == "end");
    assert!(
        end.is_some_and(|end| events[end + 1] == "move"),
        "{events:?}"
    );
    for _ in 0..8 {
        app.update();
    }
    finger(&mut app, 1, Ended, 100.0, 100.0);
    app.update();
    app.update();
    assert_eq!(page_events(&mut app, &output, 20), ["end"]);
}

#[test]
fn a_page_that_captures_scrolls_nevertheless() {
    use ButtonState::{Pressed, Released};
    let (mut app, output) = app_with_output();
    send(&mut app, &format!("+appearance a device=phone {PAGE}"));
    let drag = |app: &mut App, frames: usize| {
        mouse(app, 100.0, 150.0, Some((MouseButton::Left, Pressed)));
        (0..frames).for_each(|_| app.update());
        let mut events = page_events(app, &output, 200);
        for y in [120.0, 90.0, 60.0] {
            mouse(app, 100.0, y, None);
            events.extend(page_events(app, &output, 200));
        }
        mouse(app, 100.0, 60.0, Some((MouseButton::Left, Released)));
        events.extend(page_events(app, &output, 200));
        events
    };
    // It is held for so long that it is pressed first, but not for the menu.
    let events = drag(&mut app, 5);
    let has = |events: &[String], kind: &str| events.iter().any(|e| e == kind);
    assert!(
        has(&events, "pointerdown") && has(&events, "pointercancel"),
        "{events:?}"
    );
    assert!(
        has(&events, "move") && !has(&events, "pointerup"),
        "{events:?}"
    );
    // After that, it is for the page, such as to select more.
    let events = drag(&mut app, 30);
    assert!(
        !has(&events, "move") && has(&events, "pointerup"),
        "{events:?}"
    );

    // On a computer, a mouse never scrolls like that.
    send(&mut app, "+appearance a device=desktop");
    let events = drag(&mut app, 5);
    assert!(
        !has(&events, "move") && has(&events, "pointermove"),
        "{events:?}"
    );
}

#[test]
fn the_mouse_is_a_finger_on_a_phone() {
    use ButtonState::{Pressed, Released};
    let (mut app, output) = list_for_fingers();
    mouse(&mut app, 100.0, 90.0, Some((MouseButton::Left, Pressed)));
    mouse(&mut app, 100.0, 50.0, None);
    mouse(&mut app, 100.0, 20.0, Some((MouseButton::Left, Released)));
    assert_eq!(scrolled(&app, "list"), 0.0);
    answer(&mut app, &output, "handled=true");
    send(&mut app, "+appearance a device=phone");
    mouse(&mut app, 100.0, 90.0, Some((MouseButton::Left, Pressed)));
    mouse(&mut app, 100.0, 50.0, None);
    mouse(&mut app, 100.0, 20.0, None);
    assert_eq!(scrolled(&app, "list"), 30.0);
}

#[test]
fn only_a_window_that_stands_for_a_phone_has_such_fingers() {
    use ButtonState::{Pressed, Released};
    use bevy::window::{MonitorSelection, WindowMode};
    let real = WindowMode::BorderlessFullscreen(MonitorSelection::Current);
    for (mode, is_finger) in [(WindowMode::Windowed, true), (real, false)] {
        let (mut app, output) = list_for_fingers();
        let world = app.world_mut();
        let mut windows = world.query_filtered::<&mut Window, With<PrimaryWindow>>();
        windows.single_mut(world).unwrap().mode = mode;
        send(
            &mut app,
            "+appearance a device=phone
             +view b class=absolute left=300 width=100 height=100 events=\"pointerdown,pointerup\"",
        );
        mouse(&mut app, 350.0, 50.0, None);
        mouse(&mut app, 350.0, 50.0, Some((MouseButton::Left, Pressed)));
        mouse(&mut app, 350.0, 50.0, Some((MouseButton::Left, Released)));
        // It isn't clear at once what a finger wants.
        app.update();
        let sent = output.take_now();
        assert!(sent.contains("!pointerdown"), "{sent}");
        assert_eq!(sent.contains("pointer-type=touch"), is_finger, "{sent}");
        // A mouse that is connected to a real one selects and drags as anywhere else.
        mouse(&mut app, 100.0, 90.0, Some((MouseButton::Left, Pressed)));
        mouse(&mut app, 100.0, 50.0, None);
        mouse(&mut app, 100.0, 20.0, None);
        assert_eq!(scrolled(&app, "list") > 0.0, is_finger);
    }
}

#[test]
fn going_back_gives_no_focus() {
    use ButtonState::{Pressed, Released};
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+appearance a device=phone
         +view a:text width=200 height=100 focusable events=\"focus,pointerdown\"",
    );
    let mut go = |from: f32, to: f32| {
        mouse(&mut app, from, 50.0, Some((MouseButton::Left, Pressed)));
        mouse(&mut app, to, 50.0, None);
        mouse(&mut app, to, 50.0, Some((MouseButton::Left, Released)));
        output.take_now()
    };
    let sent = go(6.0, 150.0);
    assert!(sent.contains("!pointerdown"), "{sent}");
    assert!(!sent.contains("!focus"), "{sent}");
    let sent = go(6.0, 6.0);
    assert!(sent.contains("!focus"), "{sent}");
}

fn wheel(app: &mut App, lines: f32) {
    let world = app.world_mut();
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)
        .unwrap();
    let event = bevy::input::mouse::MouseWheel {
        unit: bevy::input::mouse::MouseScrollUnit::Line,
        x: 0.0,
        y: lines,
        window,
        phase: bevy::input::touch::TouchPhase::Moved,
    };
    world.write_message(WindowEvent::from(event));
    world.write_message(event);
    app.update();
    app.update();
}

#[test]
fn the_wheel_pinches_with_ctrl() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view a:v width=100 height=100 events=\"pinch passive\"
         +view b:v class=absolute left=200 width=100 height=100 events=\"scroll passive\"",
    );
    mouse(&mut app, 40.0, 50.0, None);
    output.take_now();
    wheel(&mut app, 1.0);
    let sent = output.take_now();
    assert!(!sent.contains("pinch"), "{sent}");
    let keys = |app: &mut App, is_held: bool| {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        match is_held {
            true => keys.press(KeyCode::ControlLeft),
            false => keys.release(KeyCode::ControlLeft),
        }
    };
    keys(&mut app, true);
    wheel(&mut app, 1.0);
    let sent = output.take_now();
    for part in [
        "phase=start",
        "phase=move",
        "source=wheel",
        "scale=1.22140",
        "mod-ctrl",
    ] {
        assert!(sent.contains(part), "{part}: {sent}");
    }
    keys(&mut app, false);
    app.update();
    assert!(output.take_now().contains("phase=end"));
    // Those who don't know about it get what they always got.
    keys(&mut app, true);
    mouse(&mut app, 240.0, 50.0, None);
    wheel(&mut app, 1.0);
    let sent = output.take_now();
    assert!(sent.contains(" b:v") && !sent.contains("pinch"), "{sent}");
}

#[test]
fn small_groups_are_drawn_with_more_pixels() {
    use crate::render::detail::Drawing;
    let mut app = app();
    send(
        &mut app,
        "+view r class=\"w-full h-full\" { +layer l class=\"absolute\" width=400 height=200 scale=0.5 background-color=red }",
    );
    app.update();
    let drawing = |app: &App| {
        *app.world()
            .get::<Drawing>(get::<Group>(app, "l").camera)
            .unwrap()
    };
    assert_eq!(drawing(&app).drawn.density, 2.0);
    assert_eq!(drawing(&app).image.density, 1.0);
    // It counts what is around it, too.
    send(&mut app, "@layer l scale=1 @view r scale=0.25");
    app.update();
    assert_eq!(drawing(&app).drawn.density, 4.0);
    send(&mut app, "@view r scale=0.8");
    app.update();
    assert_eq!(drawing(&app).reduction(), None);
    // A view that is small itself gets a picture of its own.
    assert!(app.world().get::<Group>(find(&app, "r").unwrap()).is_none());
    send(&mut app, "@view r scale=0.5");
    app.update();
    assert_eq!(
        app.world()
            .get::<Drawing>(get::<Group>(&app, "r").camera)
            .unwrap()
            .drawn
            .density,
        2.0
    );
    send(&mut app, "@view r scale=1");
    app.update();
    assert!(app.world().get::<Group>(find(&app, "r").unwrap()).is_none());
}

#[test]
fn the_size_of_everything() {
    use crate::render::detail::Drawing;
    use crate::scale::Scale;
    use bevy::camera::RenderTarget;

    let (mut app, output) = app_with_output();
    let main = Camera {
        order: 1,
        computed: bevy::camera::ComputedCameraValues {
            target_info: Some(bevy::camera::RenderTargetInfo {
                physical_size: UVec2::new(1280, 720),
                scale_factor: 1.0,
            }),
            ..default()
        },
        ..default()
    };
    let main = app.world_mut().spawn((Camera3d::default(), main)).id();
    send(
        &mut app,
        "+view v class=\"w-full h-full\" +layer l width=100 height=50",
    );
    let drawn = |app: &App| {
        let info = app.world().get::<Camera>(main).unwrap().computed.clone();
        let info = info.target_info.unwrap();
        (info.physical_size, info.scale_factor)
    };
    let window = |app: &mut App| {
        let mut windows = app.world_mut().query::<&Window>();
        let window = windows.single(app.world()).unwrap();
        (window.scale_factor(), window.width())
    };
    let layer = |app: &App| {
        let render = get::<LayerRender>(app, "l");
        let images = app.world().resource::<Assets<Image>>();
        let target = app.world().get::<RenderTarget>(render.camera).unwrap();
        let RenderTarget::Image(target) = target else {
            panic!("it has an image");
        };
        let image = images.get(&render.image).unwrap();
        assert_eq!(target.scale_factor, render.scale_factor);
        (image.size(), render.width)
    };
    assert_eq!(drawn(&app), (UVec2::new(1280, 720), 1.0));
    assert_eq!(window(&mut app), (1.0, 1280.0));

    send(&mut app, "+display-settings s:display scale=1.25");
    assert_eq!(window(&mut app), (1.25, 1024.0));
    assert_eq!(drawn(&app), (UVec2::new(1280, 720), 1.25));
    assert_eq!(layer(&app), (UVec2::new(125, 62), 100));
    assert!(!app.world().entity(main).contains::<Drawing>());
    let told = output.take_now();
    let wanted = "+display display width=1280 height=720 pixel-ratio=1 scale=1.25 drawn-scale=1.25";
    assert!(told.contains(wanted), "{told}");

    // The camera draws more, but nobody notices anything of that.
    send(&mut app, "@display-settings s:display rendering=composited");
    app.update();
    assert_eq!(window(&mut app), (1.25, 1024.0));
    assert_eq!(drawn(&app), (UVec2::new(2048, 1152), 2.0));
    assert_eq!(layer(&app), (UVec2::new(200, 100), 100));
    let node = get::<ComputedNode>(&app, "v");
    assert_eq!(node.inverse_scale_factor, 0.5);
    assert_eq!(node.size(), Vec2::new(2048.0, 1152.0));
    let drawing = app.world().get::<Drawing>(main).unwrap();
    assert_eq!(drawing.reduction(), Some((Vec2::ZERO, 1.6)));
    assert!(output.take_now().contains("scale=1.25 drawn-scale=2"));

    send(&mut app, "-display-settings s:display");
    app.update();
    assert_eq!(window(&mut app), (1.0, 1280.0));
    assert_eq!(drawn(&app), (UVec2::new(1280, 720), 1.0));
    assert_eq!(*app.world().resource::<Scale>(), Scale::default());
    assert!(!app.world().entity(main).contains::<Drawing>());
}

#[test]
fn a_screen_shows_hdr_while_there_is_some() {
    use bevy::camera::Hdr;
    use wgpu_types::TextureFormat;
    let (mut app, output) = app_with_output();
    let world = app.world_mut();
    let mut cameras = world.query_filtered::<Entity, With<Camera2d>>();
    let camera = cameras.single(world).unwrap();
    world.entity_mut(camera).insert(screens::MainCamera);
    let mut windows = world.query_filtered::<Entity, With<PrimaryWindow>>();
    let window = windows.single(world).unwrap();
    app.insert_resource(hdr::Lights::for_test(window, 4.0));

    let path = std::env::temp_dir().join(format!("byo-hdr-{}", std::process::id()));
    std::fs::write(&path, [0; 8]).unwrap();
    let buffer = format!(
        "+buffer a:b path=\"{}\" width=2 height=1 format=xrgb2101010 color=bt2020-pq frame=1",
        path.display()
    );
    let state = |app: &App| {
        let plane = app.world().resource::<screens::Screens>().plane().cloned();
        let picture = app
            .world()
            .get::<buffer::Picture>(find(app, "a:b").unwrap());
        let image = picture.unwrap().image.clone().unwrap();
        let images = app.world().resource::<Assets<Image>>();
        let format = |image: &Handle<Image>| images.get(image).unwrap().texture_descriptor.format;
        (
            plane.as_ref().map(|plane| format(&plane.image)),
            format(&image),
            app.world().get::<Hdr>(camera).is_some(),
        )
    };
    let off = (None, TextureFormat::Rgba8UnormSrgb, false);
    let on = (
        Some(TextureFormat::Rgba16Float),
        TextureFormat::Rgba16Float,
        true,
    );
    // Without the setting, it is only known that it could.
    send(&mut app, &buffer);
    assert_eq!(state(&app), off);
    let told = output.take_now();
    assert!(
        told.contains("hdr-capable headroom=4 gamut=display-p3"),
        "{told}"
    );
    send(&mut app, "+display-settings s:display hdr=auto");
    app.update();
    assert_eq!(state(&app), on);
    let told = output.take_now();
    assert!(told.contains("hdr-capable hdr headroom=4"), "{told}");
    send(&mut app, "@buffer a:b color=srgb frame=2");
    app.update();
    assert_eq!(state(&app), off);
    let own = "+screen-settings s:one name=screen-1 hdr=off";
    send(
        &mut app,
        &format!("{own} @display-settings s:display hdr=on @buffer a:b color=scrgb-linear frame=3"),
    );
    app.update();
    assert_eq!(state(&app), off);
    send(&mut app, "@screen-settings s:one hdr=on");
    app.update();
    assert_eq!(state(&app), on);
    std::fs::remove_file(path).unwrap();
}

/// Open one more window next to the first one, and have the camera draw both.
/// Each pixel that is drawn is four of the window, and pointers are still where they are seen.
#[test]
fn larger_pixels() {
    let mut app = app();
    let world = app.world_mut();
    let mut cameras = world.query_filtered::<Entity, With<Camera>>();
    let camera = cameras.iter(world).next().unwrap();
    world.entity_mut(camera).insert(screens::MainCamera);
    send(&mut app, "+display-settings d pixel-size=2");
    app.update();
    let screens = app.world().resource::<screens::Screens>();
    let only = screens.main().unwrap();
    assert_eq!((only.pixels, only.shown), (UVec2::new(640, 360), 1.0));
    assert_eq!((only.place.width, only.place.height), (640.0, 360.0));
    assert!(screens.plane().is_some_and(|p| p.density == 1.0));
    let world = app.world_mut();
    let mut windows = world.query::<&Window>();
    assert_eq!(windows.single(world).unwrap().scale_factor(), 2.0);
    let mut shows = world.query::<&screens::Shows>();
    let parts = &shows.single(world).unwrap().parts;
    assert_eq!((parts[0].ratio, parts[0].offset), (0.5, Vec2::ZERO));
    send(&mut app, "@display-settings d ~pixel-size");
    app.update();
    let screens = app.world().resource::<screens::Screens>();
    assert_eq!(screens.main().unwrap().pixels, UVec2::new(1280, 720));
    assert!(screens.plane().is_none());
}

/// Bevy quits if a camera that it has drawn with has no size anymore.
#[test]
fn the_camera_keeps_its_size_without_screens() {
    let mut app = app();
    let world = app.world_mut();
    let mut cameras = world.query_filtered::<Entity, With<Camera>>();
    let camera = cameras.iter(world).next().unwrap();
    world.entity_mut(camera).insert(screens::MainCamera);
    send(&mut app, "+display-settings d pixel-size=2");
    app.update();
    let world = app.world_mut();
    let mut windows = world.query_filtered::<Entity, With<PrimaryWindow>>();
    let window = windows.single(world).unwrap();
    world.despawn(window);
    app.update();
    let screens = app.world().resource::<screens::Screens>();
    assert!(screens.main().is_none() && screens.plane().is_none());
    let size = app.world().get::<Camera>(camera).unwrap();
    assert_eq!(size.physical_target_size(), Some(UVec2::new(640, 360)));
}

fn second_screen(app: &mut App) -> Entity {
    let world = app.world_mut();
    let mut cameras = world.query_filtered::<Entity, With<Camera2d>>();
    let camera = cameras.single(world).unwrap();
    world.entity_mut(camera).insert(screens::MainCamera);
    let window = Window {
        resolution: (800, 600).into(),
        ..default()
    };
    let window = world.spawn(window).id();
    for _ in 0..4 {
        app.update();
    }
    window
}

#[test]
fn several_screens() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view a class=\"w-full h-full\"
         +view b screen=compositor:screen-2 class=\"w-full h-full\" events=pointerdown {
             +view c class=\"absolute right-0 top-0\" width=10 height=10
         }",
    );
    output.take_now();
    assert_eq!(
        get::<ComputedNode>(&app, "b").size(),
        Vec2::new(1280.0, 720.0),
        "there is no such screen yet"
    );

    let window = second_screen(&mut app);
    // Nothing is new about the first one.
    let told = output.take_now();
    assert_eq!(told.matches("+screen ").count(), 1, "{told}");
    let second =
        "x=1280 y=0 width=800 height=600 scale=1 pixel-ratio=1 pixels=\"800 600\" renderer=gpu";
    assert!(told.contains(second), "{told}");
    assert!(told.contains(" colors=all window"), "{told}");
    let place = |app: &App, id: &str| {
        let middle = get::<bevy::ui::UiGlobalTransform>(app, id).translation;
        (middle, get::<ComputedNode>(app, id).size())
    };
    let all = (Vec2::new(640.0, 360.0), Vec2::new(1280.0, 720.0));
    assert_eq!(place(&app, "a"), all);
    let other = (Vec2::new(1680.0, 300.0), Vec2::new(800.0, 600.0));
    assert_eq!(place(&app, "b"), other);
    assert_eq!(place(&app, "c").0, Vec2::new(2075.0, 5.0));
    assert_eq!(count::<screens::Shows>(&mut app), 2);
    app.update();
    assert_eq!(place(&app, "c").0, Vec2::new(2075.0, 5.0), "it stays there");

    // The mouse in the second window is on the second screen.
    let input = MouseButtonInput {
        button: MouseButton::Left,
        state: ButtonState::Pressed,
        window,
    };
    let moved = CursorMoved {
        window,
        position: Vec2::new(30.0, 40.0),
        delta: None,
    };
    let world = app.world_mut();
    world.write_message(WindowEvent::from(moved));
    world.write_message(WindowEvent::from(input));
    app.update();
    app.update();
    let told = output.take_now();
    assert!(told.contains("!pointerdown 0 b"), "{told}");
    assert!(told.contains("client-x=1310"), "{told}");

    // The other way round
    send(
        &mut app,
        "+screen-settings s name=screen-2 x=-800 y=0 +screen-settings t name=screen-1 x=0 y=0",
    );
    app.update();
    app.update();
    assert_eq!(place(&app, "a"), all);
    let other = (Vec2::new(-400.0, 300.0), Vec2::new(800.0, 600.0));
    assert_eq!(place(&app, "b"), other);

    app.world_mut().despawn(window);
    for _ in 0..4 {
        app.update();
    }
    assert!(output.take_now().contains("-screen screen-2"));
    assert_eq!(place(&app, "b"), all);
    assert_eq!(count::<screens::Shows>(&mut app), 0);
}

/// One can say what a part of everything is on, and all that is in it has the sizes for that.
#[test]
fn a_device_for_a_part() {
    let mut app = app();
    let inside = "class='w-1 phone:w-2 h-control'";
    send(
        &mut app,
        &format!(
            "+view out {inside}
             +view a device=phone {{
               +view b class='@container w-[300px]' {{ +view c {inside} +text t class='text-sm' }}
               +view d device=desktop {{ +view e {inside} }}
             }}"
        ),
    );
    app.update();
    let size = |app: &App, id: &str| get::<ComputedNode>(app, id).size;
    let font = |app: &App| get::<TextFont>(app, "t").font_size;
    let (small, large) = (size(&app, "out"), size(&app, "c"));
    assert_eq!((small.x, large), (4.0, Vec2::new(8.0, 34.0)));
    assert!(small.y < 34.0);
    assert_eq!(size(&app, "e"), small);
    let for_fingers = font(&app);
    // It changes, and something comes from elsewhere.
    let moves = format!("@view a device=desktop {{ +view out {inside} }}");
    send(&mut app, &moves);
    assert_eq!(size(&app, "c"), small);
    assert_ne!(font(&app), for_fingers);
    send(&mut app, "@view a device=watch");
    for id in ["c", "out"] {
        assert_eq!(size(&app, id), large, "{id}");
    }
    assert_eq!(size(&app, "e"), small);
    assert_eq!(font(&app), for_fingers);
    send(&mut app, "@view a device=toaster");
    assert_eq!(size(&app, "c"), small);
    // All of it is a phone, but for what says something else.
    send(&mut app, "+appearance x device=phone @view a ~device");
    assert_eq!(size(&app, "c"), large);
    assert_eq!(size(&app, "e"), small);
}

/// An app can have an accent color of its own, if that is allowed, and all that is in it has it.
#[test]
fn an_accent_for_a_part() {
    let mut app = app();
    let inside = "class='w-4 h-4 bg-accent'";
    send(
        &mut app,
        &format!(
            "+appearance x accent=multicolor
             +view out {inside}
             +view a accent='#00ff00' {{
               +view b {{ +view c {inside} +text t content=a class='text-accent' }}
               +view d accent=usual {{ +view e {inside} }}
               +layer l {{ +view f {inside} }}
             }}"
        ),
    );
    app.update();
    let back = |app: &App, id: &str| get::<BackgroundColor>(app, id).0.to_srgba().to_hex();
    let (usual, green) = ("#3B82F5", "#00FF00");
    let all = |app: &App| ["out", "c", "e", "f"].map(|id| back(app, id));
    let blue = back(&app, "out");
    assert!(blue.starts_with(&usual[..5]), "{blue}");
    assert_eq!(all(&app), [&*blue; 4], "nobody has allowed it");
    send(&mut app, "@appearance x app-accents");
    app.update();
    assert_eq!(all(&app), [&*blue, green, &*blue, green]);
    let text = |app: &App| get::<TextColor>(app, "t").0.to_srgba().to_hex();
    assert_eq!(text(&app), green);
    // What opens somewhere else has it as well.
    send(
        &mut app,
        &format!("+view m accent-from=b {{ +view n {inside} }}"),
    );
    app.update();
    assert_eq!(back(&app, "n"), green);
    send(&mut app, "@view a accent='#ff0000'");
    app.update();
    assert_eq!(all(&app), [&*blue, "#FF0000", &*blue, "#FF0000"]);
    // With a theme, it is the one of its accents that is the nearest.
    send(
        &mut app,
        "+palette p accent='#111111'
         +palette q for-accent='#802020' accent='#902020' surface='#ffeeee'
         +palette r for-accent='#208020' accent='#209020'",
    );
    app.update();
    assert_eq!(all(&app), ["#111111", "#902020", "#111111", "#902020"]);
    send(&mut app, "@view a ~accent");
    app.update();
    assert_eq!(all(&app), ["#111111"; 4]);
}

/// Have the camera draw all screens, as in the real compositor.
fn main_camera(app: &mut App) {
    let world = app.world_mut();
    let mut cameras = world.query_filtered::<Entity, With<Camera2d>>();
    let camera = cameras.single(world).unwrap();
    world.entity_mut(camera).insert(screens::MainCamera);
}

/// A keyboard that is always there takes a part of the screen away from all others.
#[test]
fn a_screen_that_ends_above_a_keyboard() {
    let (mut app, output) = app_with_output();
    main_camera(&mut app);
    let size = |app: &mut App, id: &str| {
        let size = get::<ComputedNode>(app, id).size();
        (size.x, size.y)
    };
    let (w, h) = (1280.0, 720.0);
    let full = "class='absolute inset-0'";
    send(
        &mut app,
        &format!("+view a:app {full} +view k:keys {full} +view d:wall {full} whole-screen"),
    );
    assert_eq!(size(&mut app, "a:app"), (w, h));
    output.take_now();
    send(&mut app, "+screen-inset k:i bottom=200");
    app.update();
    let out = output.take_now();
    assert!(
        out.contains("height=520") && out.contains("inset-bottom=200"),
        "{out}"
    );
    assert_eq!(size(&mut app, "a:app"), (w, h - 200.0));
    assert_eq!(size(&mut app, "k:keys"), (w, h));
    assert_eq!(size(&mut app, "d:wall"), (w, h));
    // Something always stays for the others.
    send(&mut app, "+screen-inset k:i bottom=5000");
    app.update();
    assert_eq!(size(&mut app, "a:app"), (w, h / 4.0));
    // All of it is locked.
    send(&mut app, "+lock l:lock class='absolute inset-0'");
    app.update();
    assert_eq!(size(&mut app, "l:lock"), (w, h));
    send(&mut app, "@lock l:lock open -lock l:lock");
    send(&mut app, "-screen-inset k:i");
    app.update();
    assert_eq!(size(&mut app, "a:app"), (w, h));
}

/// The same with several screens, where everything is drawn into one picture
#[test]
fn one_of_several_screens_ends_above_a_keyboard() {
    let mut app = app();
    main_camera(&mut app);
    let full = "class='absolute inset-0'";
    send(
        &mut app,
        &format!(
            "+virtual-screen v:s width=400 height=300 +screen-inset k:i bottom=100 screen=c:virtual-v-s
             +view a:one {full} +view a:two {full} screen=c:virtual-v-s +view k:keys {full} screen=c:virtual-v-s"
        ),
    );
    app.update();
    let height = |app: &mut App, id: &str| get::<ComputedNode>(app, id).size().y;
    assert_eq!(height(&mut app, "a:one"), 720.0);
    assert_eq!(height(&mut app, "a:two"), 200.0);
    assert_eq!(height(&mut app, "k:keys"), 300.0);
}

/// A phone next to a computer: nothing goes from one to the other.
#[test]
fn a_phone_among_screens() {
    use ButtonState::{Pressed, Released};
    let (mut app, output) = app_with_output();
    let inside = "class='w-1 phone:w-2 h-control'";
    send(
        &mut app,
        &format!(
            "+view a {inside}
             +view b screen=compositor:screen-2 class='w-full h-full' {{
               +view c {inside}
               +view d class='absolute left-[-200px] top-0 w-[300px] h-10'
               +view list class='absolute top-[100px] w-[200px] h-[100px] overflow-y-scroll' {{
                 +view long class='w-full h-[400px] shrink-0' events=pointerdown
               }}
             }}"
        ),
    );
    let window = second_screen(&mut app);
    let size = |app: &App, id: &str| get::<ComputedNode>(app, id).size;
    let small = size(&app, "a");
    assert_eq!(size(&app, "c"), small);
    output.take_now();
    send(
        &mut app,
        "+screen-settings s name=screen-2 device=phone cutout='300 0 200 30'",
    );
    for _ in 0..3 {
        app.update();
    }
    let told = output.take_now();
    for part in ["x=1344 y=0", "device=phone", "cutout=\"300 0 200 30\""] {
        assert!(told.contains(part), "no {part} in {told}");
    }
    assert_eq!(size(&app, "a"), small);
    assert_eq!(size(&app, "c"), Vec2::new(8.0, 34.0));

    // What is beyond the edge isn't on the other screen.
    let clip = |app: &App, id: &str| {
        let clip = app
            .world()
            .get::<bevy::ui::CalculatedClip>(find(app, id).unwrap());
        clip.cloned()
    };
    let of_leak = clip(&app, "d").unwrap();
    assert!(of_leak.contains_point(Vec2::new(1350.0, 5.0)));
    assert!(!of_leak.contains_point(Vec2::new(1200.0, 5.0)));
    assert!(clip(&app, "c").is_none());

    // The mouse is a finger there.
    let mut go = |window: Entity, y: f32, state: Option<ButtonState>| {
        let world = app.world_mut();
        world.write_message(WindowEvent::from(CursorMoved {
            window,
            position: Vec2::new(100.0, y),
            delta: None,
        }));
        if let Some(state) = state {
            world.write_message(WindowEvent::from(MouseButtonInput {
                button: MouseButton::Left,
                state,
                window,
            }));
        }
        app.update();
        app.update();
        scrolled(&app, "list")
    };
    go(window, 190.0, None);
    go(window, 190.0, Some(Pressed));
    go(window, 150.0, None);
    assert!(go(window, 120.0, None) > 0.0);
    go(window, 120.0, Some(Released));

    // As it was
    send(&mut app, "@screen-settings s ~device");
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(size(&app, "c"), small);
    let told = output.take_now();
    assert!(told.contains("x=1280 y=0"), "{told}");
    assert!(clip(&app, "d").is_none());
}

/// The window stays as it is, and what is in it is turned.
#[test]
fn a_turned_screen() {
    let (mut app, output) = app_with_output();
    let world = app.world_mut();
    let mut cameras = world.query_filtered::<Entity, With<Camera2d>>();
    let camera = cameras.single(world).unwrap();
    world.entity_mut(camera).insert(screens::MainCamera);
    let mut windows = world.query_filtered::<Entity, With<Window>>();
    let window = windows.single(world).unwrap();
    send(
        &mut app,
        "+view a class='w-full h-full' events=pointerdown
         +screen-settings s name=screen-1 cutout='0 0 100 20'",
    );
    app.update();
    let told = output.take_now();
    assert!(told.contains("cutout=\"0 0 100 20\""), "{told}");
    assert!(!told.contains("orientation="), "{told}");
    assert_eq!(count::<screens::Shows>(&mut app), 0);

    let settle = |app: &mut App| {
        for _ in 0..30 {
            app.update();
            std::thread::sleep(Duration::from_millis(40));
        }
    };
    let size = |app: &App| get::<ComputedNode>(app, "a").size;
    send(&mut app, "@screen-settings s orientation=portrait");
    settle(&mut app);
    let told = output.take_now();
    for part in [
        "width=720 height=1280",
        "pixels=\"720 1280\"",
        "cutout=\"700 0 20 100\"",
        "orientation=portrait",
    ] {
        assert!(told.contains(part), "no {part} in {told}");
    }
    assert_eq!(size(&app), Vec2::new(720.0, 1280.0));
    assert_eq!(count::<screens::Shows>(&mut app), 1);

    let world = app.world_mut();
    world.write_message(WindowEvent::from(CursorMoved {
        window,
        position: Vec2::new(30.0, 40.0),
        delta: None,
    }));
    world.write_message(WindowEvent::from(MouseButtonInput {
        button: MouseButton::Left,
        state: ButtonState::Pressed,
        window,
    }));
    app.update();
    app.update();
    let told = output.take_now();
    assert!(told.contains("client-x=680.0 client-y=30.0"), "{told}");

    // As it was
    send(&mut app, "@screen-settings s ~orientation");
    settle(&mut app);
    assert_eq!(size(&app), Vec2::new(1280.0, 720.0));
    assert_eq!(count::<screens::Shows>(&mut app), 0);
}

#[test]
fn a_mouse_from_somewhere_else() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view a width=100 height=100 events=\"pointerdown, pointerup\"",
    );
    output.take_now();
    send(
        &mut app,
        ".point compositor:pointer x=20 y=30 .press compositor:pointer",
    );
    app.update();
    let told = output.take_now();
    assert!(told.contains("!pointerdown 0 a"), "{told}");
    send(&mut app, "!ack pointerdown 0 handled=true");
    send(&mut app, ".release compositor:pointer");
    app.update();
    assert!(output.take_now().contains("!pointerup 0 a"));
}

#[test]
fn a_trackpad_on_the_screen_has_a_pointer() {
    let mut app = app();
    send(&mut app, ".point compositor:pointer x=20 y=30");
    app.update();
    assert_eq!(count::<screens::guests::Drawn>(&mut app), 0);
    send(&mut app, ".point compositor:pointer dx=5 dy=0 shown");
    app.update();
    let world = app.world_mut();
    let mut all = world.query_filtered::<&Node, With<screens::guests::Drawn>>();
    assert_eq!(all.single(world).unwrap().left, Val::Px(25.0));
    app.update();
    assert_eq!(count::<screens::guests::Drawn>(&mut app), 1);
    // A mouse
    let window = world_window(&mut app);
    app.world_mut().write_message(bevy::window::CursorMoved {
        window,
        position: Vec2::new(4.0, 4.0),
        delta: None,
    });
    app.update();
    app.update();
    assert_eq!(count::<screens::guests::Drawn>(&mut app), 0);
}

fn world_window(app: &mut App) -> Entity {
    let world = app.world_mut();
    let mut windows = world.query_filtered::<Entity, With<PrimaryWindow>>();
    windows.single(world).unwrap()
}

/// Bevy only draws what has changed. The camera of a view at the top changes twice in each frame if it is in a
/// group, which must neither count as a change by itself nor hide that the group is gone.
#[test]
fn a_view_is_drawn_again_when_its_group_is_gone() {
    use bevy::ui::ComputedUiTargetCamera;
    let mut app = app();
    send(
        &mut app,
        r#"+view box class="absolute w-20 h-20 bg-red-500 opacity-50""#,
    );
    app.update();
    let node = find(&app, "box").unwrap();
    assert!(app.world().get::<Group>(node).is_some());
    let changed = |app: &App| {
        let node = app.world().entity(node);
        let ticks = node.get_change_ticks::<ComputedUiTargetCamera>();
        ticks.unwrap().changed
    };
    let before = changed(&app);
    app.update();
    assert_eq!(changed(&app), before);
    send(
        &mut app,
        r#"@view box class="absolute w-20 h-20 bg-red-500""#,
    );
    assert!(app.world().get::<Group>(node).is_none());
    app.update();
    assert_ne!(changed(&app), before);
}

/// The lines with an event of this kind
fn events_of(sent: &str, kind: &str) -> Vec<String> {
    let start = format!("{kind} ");
    let events = sent.split('!').skip(1);
    let events = events.filter(|e| e.starts_with(&start));
    events.map(|e| e.trim().to_owned()).collect()
}

#[test]
fn pushing_against_an_edge() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+view v width=100 height=100
         +screen-edge e side=right from=100 to=300
         +screen-edge other side=left +screen-edge nowhere side=up",
    );
    output.take_now();
    let point = |app: &mut App, by: &str| {
        send(app, &format!(".point compositor:pointer {by}"));
        output.take_now()
    };
    // Going there is no push yet, nor is moving along it.
    assert!(events_of(&point(&mut app, "x=1200 y=200"), "push").is_empty());
    let sent = events_of(&point(&mut app, "dx=0 dy=20"), "push");
    assert!(sent.is_empty(), "{sent:?}");
    // The pointer stops at the edge, but the mouse doesn't.
    point(&mut app, "dx=100 dy=0");
    let sent = events_of(&point(&mut app, "dx=30 dy=0"), "push");
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(
        sent[0].contains(" e ") && sent[0].contains("y=220"),
        "{sent:?}"
    );
    let by = |event: &str| -> f32 {
        let by = event.split_whitespace().find_map(|w| w.strip_prefix("by="));
        by.unwrap().parse().unwrap()
    };
    let before = by(&sent[0]);
    let sent = events_of(&point(&mut app, "dx=12 dy=0"), "push");
    assert_eq!(by(&sent[0]), before + 12.0, "{sent:?}");
    // Back again
    let sent = events_of(&point(&mut app, "dx=-40 dy=0"), "push");
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("by=0") && sent[0].contains(" end"));

    // Another part of the edge isn't meant, and nothing is while the screen is locked.
    point(&mut app, "x=1279 y=600");
    assert!(events_of(&point(&mut app, "dx=50 dy=0"), "push").is_empty());
    point(&mut app, "x=1279 y=200");
    send(&mut app, "+lock l");
    assert!(events_of(&point(&mut app, "dx=50 dy=0"), "push").is_empty());
}

#[test]
fn an_edge_next_to_another_screen_is_none() {
    let (mut app, output) = app_with_output();
    second_screen(&mut app);
    send(
        &mut app,
        "+screen-edge a of=compositor:screen-1 side=right
         +screen-edge b of=compositor:screen-2 side=right",
    );
    let mut push = |at: &str| {
        send(&mut app, &format!(".point compositor:pointer {at}"));
        output.take_now();
        send(&mut app, ".point compositor:pointer dx=20 dy=0");
        events_of(&output.take_now(), "push")
    };
    assert!(push("x=1279 y=100").is_empty());
    let sent = push("x=2079 y=100");
    assert!(sent.len() == 1 && sent[0].contains(" b "), "{sent:?}");
}

#[test]
fn a_view_can_have_all_keys() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+seat compositor:seat +keyboard compositor:keyboard seat=seat
         +view a:root class=\"flex flex-row\" {
             +view a:v width=100 height=100 pointer-lock all-keys focusable events=\"keydown, focus\"
             +view a:other width=100 height=100 focusable events=\"keydown, focus\"
         }
         +shortcut b:s keys=F5 +shortcut b:out keys=F6 always +shortcut a:own keys=F7",
    );
    let keys = |app: &mut App| -> Vec<String> {
        for key in ["F5", "F6", "F7"] {
            queue(
                app,
                &format!(".keydown compositor:keyboard key={key} code={key}"),
            );
            queue(
                app,
                &format!(".keyup compositor:keyboard key={key} code={key}"),
            );
        }
        let sent = deliver(app, &output, unhandled);
        let is_wanted = |e: &String| e.starts_with("activate") || e.starts_with("keydown");
        sent.into_iter().filter(is_wanted).collect()
    };
    let has = |sent: &[String], what: &str| sent.iter().any(|e| e.starts_with(what));

    // Only while the pointer is locked to it
    mouse(&mut app, 150.0, 50.0, None);
    send(&mut app, ".focus a:other");
    app.update();
    let sent = keys(&mut app);
    assert!(has(&sent, "activate b:s"), "{sent:?}");
    mouse(&mut app, 50.0, 50.0, None);
    send(&mut app, ".focus a:v");
    app.update();
    app.update();
    let sent = keys(&mut app);
    assert!(!has(&sent, "activate b:s"), "{sent:?}");
    assert!(has(&sent, "keydown a:v F5"), "{sent:?}");
    assert!(has(&sent, "activate b:out") && has(&sent, "activate a:own"));

    send(&mut app, "@view a:v ~all-keys");
    app.update();
    let sent = keys(&mut app);
    assert!(has(&sent, "activate b:s"), "{sent:?}");
}

/// Someone else has a pointer and a keyboard of their own.
const ANA: &str = "+seat b:ana +keyboard b:k seat=ana
    +pointer b:p seat=ana name=\"Ana\" color=\"#ff0000\"";

fn guests(app: &mut App) -> Vec<Entity> {
    let world = app.world_mut();
    let mut all = world.query_filtered::<Entity, With<screens::guests::Guest>>();
    all.iter(world).collect()
}

#[test]
fn pointers_of_others() {
    let (mut app, output) = app_with_output();
    send(&mut app, FIELDS);
    send(
        &mut app,
        "+view a:p class=\"absolute left-0 top-[200px] flex flex-row\" {
             +view a:l width=100 height=100 events=\"pointerdown, pointerup, pointerenter, pointerleave, click\"
             +view a:r width=100 height=100 events=\"pointerdown, pointerup, pointerenter, pointerleave, click\"
         }",
    );
    send(&mut app, ANA);
    let ana = guests(&mut app);
    assert_eq!(ana.len(), 1);
    let node = |app: &App| app.world().get::<Node>(ana[0]).unwrap().clone();
    assert_eq!(node(&app).display, Display::None, "it isn't anywhere yet");
    let run = |app: &mut App, payload: &str| -> Vec<String> {
        send(app, payload);
        app.update();
        let mut events = Vec::new();
        loop {
            let sent = output.take_now();
            if sent.is_empty() {
                return events;
            }
            for event in sent.split('!').skip(1) {
                let words: Vec<&str> = event.split_whitespace().collect();
                let ack = format!("!ack {} {} handled=true", words[0], words[1]);
                queue(app, &ack);
                events.push(event.trim().to_owned());
            }
            app.update();
            app.update();
        }
    };
    let has = |events: &[String], kind: &str, id: &str, seat: &str| {
        let seat = format!("seat={seat}");
        let mut all = events.iter();
        all.any(|e| e.starts_with(kind) && e.contains(&format!(" {id} ")) && e.contains(&seat))
    };

    // Each is over something else, and nobody leaves because of the other.
    let sent = run(&mut app, ".point compositor:pointer x=50 y=250");
    assert!(
        has(&sent, "pointerenter", "a:l", "compositor:seat"),
        "{sent:?}"
    );
    let sent = run(&mut app, ".point b:p x=150 y=250");
    assert!(has(&sent, "pointerenter", "a:r", "b:ana"), "{sent:?}");
    assert!(
        !sent.iter().any(|e| e.starts_with("pointerleave")),
        "{sent:?}"
    );
    assert!(sent.iter().all(|e| e.contains("pointer-id=")), "{sent:?}");
    let place = node(&app);
    assert_eq!((place.left, place.top), (Val::Px(150.0), Val::Px(250.0)));
    assert_eq!(place.display, Display::Flex);

    let sent = run(&mut app, ".press b:p");
    assert!(has(&sent, "pointerdown", "a:r", "b:ana"), "{sent:?}");
    let sent = run(
        &mut app,
        ".press compositor:pointer .release compositor:pointer",
    );
    assert!(has(&sent, "click", "a:l", "compositor:seat"), "{sent:?}");
    // Whatever comes at once happens one after the other.
    let sent = run(
        &mut app,
        ".release b:p .point b:p x=50 y=250 .press b:p .release b:p",
    );
    assert!(has(&sent, "click", "a:r", "b:ana"), "{sent:?}");
    assert!(has(&sent, "pointerenter", "a:l", "b:ana"), "{sent:?}");
    assert!(has(&sent, "click", "a:l", "b:ana"), "{sent:?}");
    assert!(
        sent.iter()
            .filter(|e| e.starts_with("click"))
            .all(|e| e.contains(" remote")),
        "{sent:?}"
    );
    let sent = run(
        &mut app,
        ".point compositor:pointer x=150 y=250 .press compositor:pointer .release compositor:pointer .point compositor:pointer x=50 y=250",
    );
    assert!(has(&sent, "click", "a:r", "compositor:seat"), "{sent:?}");
    assert!(!sent.iter().any(|e| e.contains(" remote")), "{sent:?}");

    // What they press gets their focus, and their keys.
    run(&mut app, ".focus a:two");
    let sent = run(&mut app, ".point b:p x=25 y=25 .press b:p .release b:p");
    assert!(has(&sent, "focus", "a:one", "b:ana"), "{sent:?}");
    press(&mut app, "b:k", "x", "x");
    press(&mut app, "compositor:keyboard", "y", "y");
    let mut sent = deliver(&mut app, &output, unhandled);
    sent.retain(|e| e.starts_with("textinput"));
    sent.sort();
    assert_eq!(sent, ["textinput a:one x", "textinput a:two y"]);

    // It is gone with its object, and lets go of everything.
    run(&mut app, ".point b:p x=150 y=250 .press b:p");
    let sent = run(&mut app, "-pointer b:p");
    assert!(has(&sent, "pointerleave", "a:r", "b:ana"), "{sent:?}");
    assert!(guests(&mut app).is_empty());
    assert!(run(&mut app, ".point b:p x=50 y=250").is_empty());
}

/// An agent may only use one window, or all but some.
#[test]
fn guests_that_may_not_use_everything() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+seat compositor:seat +keyboard compositor:keyboard seat=seat
         +shortcut c:s keys=\"Ctrl+k\"
         +view a:w class=\"absolute left-0 top-0 flex flex-col\" width=100 height=100 {
             +view a:in width=100 height=50 focusable events=\"click,textinput,pointerdown\"
         }
         +view b:w class=\"absolute left-0 top-[100px] flex flex-col\" width=100 height=100 {
             +view b:in width=100 height=50 focusable events=\"click,textinput,pointerdown\"
             +view b:own width=100 height=50 events=\"click,pointerdown\"
         }
         +view a:over order=5 class=\"absolute left-0 top-0\" width=20 height=200 events=\"click,pointerdown\"",
    );
    send(
        &mut app,
        "+seat g:seat +keyboard g:k seat=seat remote within=\"b:w\" +pointer g:p seat=seat within=\"b:w\"",
    );
    let click = |app: &mut App, x: u32, y: u32| -> Vec<String> {
        for step in [
            format!(".point g:p x={x} y={y}"),
            ".press g:p".to_owned(),
            ".release g:p".to_owned(),
        ] {
            queue(app, &step);
        }
        let sent = deliver(app, &output, unhandled);
        let sent = sent.into_iter().filter(|e| e.starts_with("click"));
        sent.map(|e| e.split_whitespace().nth(1).unwrap().to_owned())
            .collect()
    };
    let typed = |app: &mut App, key: &str| -> Vec<String> {
        press(app, "g:k", key, key);
        let sent = deliver(app, &output, unhandled);
        sent.into_iter()
            .filter(|e| e.starts_with("textinput"))
            .collect()
    };
    let none: [&str; 0] = [];
    assert_eq!(click(&mut app, 50, 25), none);
    assert_eq!(typed(&mut app, "x"), none, "nothing has the focus");
    assert_eq!(click(&mut app, 50, 125), ["b:in"]);
    assert_eq!(typed(&mut app, "x"), ["textinput b:in x"]);
    // What is in front of it isn't clicked through.
    assert_eq!(click(&mut app, 10, 125), none);

    // Something else gives it the focus, and shortcuts are for elsewhere.
    send(&mut app, ".focus a:in seat=g:seat");
    assert_eq!(typed(&mut app, "x"), none);
    send(&mut app, ".focus b:in seat=g:seat");
    queue(
        &mut app,
        ".keydown g:k key=k code=KeyK mod-ctrl .keyup g:k key=k code=KeyK",
    );
    let sent = deliver(&mut app, &output, unhandled);
    assert!(!sent.iter().any(|e| e.starts_with("activate")), "{sent:?}");

    send(
        &mut app,
        "@pointer g:p ~within without=\"b:own c:gone\" @keyboard g:k ~within without=\"a:w\"",
    );
    assert_eq!(click(&mut app, 50, 175), none);
    assert_eq!(click(&mut app, 50, 125), ["b:in"]);
    assert_eq!(typed(&mut app, "x"), ["textinput b:in x"]);
    assert_eq!(click(&mut app, 50, 25), ["a:in"]);
    assert_eq!(typed(&mut app, "x"), none);
    queue(
        &mut app,
        ".focus b:in seat=g:seat .keydown g:k key=k code=KeyK mod-ctrl",
    );
    let sent = deliver(&mut app, &output, unhandled);
    assert!(
        sent.iter().any(|e| e.starts_with("activate c:s")),
        "{sent:?}"
    );

    // What is gone leaves nothing.
    send(&mut app, "@pointer g:p within=\"c:gone\" ~without");
    assert_eq!(click(&mut app, 50, 125), none);
}

#[test]
fn nobody_gets_a_pointer_with_the_seat_of_another() {
    let mut app = app();
    send(
        &mut app,
        "+seat compositor:seat +pointer compositor:pointer seat=seat",
    );
    send(
        &mut app,
        "+seat b:ana +seat c:eve
         +pointer b:none name=\"x\"
         +pointer b:theirs seat=c:eve +pointer b:gone seat=no",
    );
    assert!(guests(&mut app).is_empty());
    send(&mut app, "@pointer b:none seat=ana");
    assert_eq!(guests(&mut app).len(), 1);
    send(&mut app, "@pointer b:none disabled");
    assert!(guests(&mut app).is_empty());
    send(&mut app, "@pointer b:none ~disabled");
    assert_eq!(guests(&mut app).len(), 1);
    // Whoever isn't here can't do anything while the screen is locked.
    send(&mut app, "+lock compositor:l");
    assert!(guests(&mut app).is_empty());
}

/// A trackpad on a screen has one, while the mouse is the finger on it.
#[test]
fn another_pointer_of_whoever_is_here() {
    let (mut app, output) = app_with_output();
    send(&mut app, FIELDS);
    send(&mut app, "+pointer b:p seat=compositor:seat");
    assert_eq!(guests(&mut app).len(), 1);
    output.take_now();
    for step in [".point b:p x=25 y=25", ".press b:p", ".release b:p"] {
        send(&mut app, step);
        app.update();
    }
    let out = output.take_now();
    let focus = out.split('!').find(|e| e.starts_with("focus"));
    assert!(
        focus.is_some_and(|e| e.contains("seat=compositor:seat")),
        "{out}"
    );
}

#[test]
fn several_people_can_drag() {
    let (mut app, output) = app_with_output();
    send(&mut app, FIELDS);
    send(
        &mut app,
        "+view b:to class=\"absolute left-0 top-[200px]\" width=200 height=100 events=dragover",
    );
    send(&mut app, ANA);
    let takes = |event: &str| match event.starts_with("dragover") {
        true => "handled=true action=copy",
        false => "handled=false",
    };
    let step = |app: &mut App, payload: &str| {
        send(app, payload);
        app.update();
        talk(app, &output, takes)
    };
    step(
        &mut app,
        ".point b:p x=25 y=25 .point compositor:pointer x=25 y=75",
    );
    step(&mut app, ".press b:p .press compositor:pointer");
    step(
        &mut app,
        "+drag a:hers types=text/plain seat=b:ana +drag a:ours types=text/plain seat=compositor:seat",
    );
    let sent = step(&mut app, ".point b:p x=50 y=250");
    assert!(
        sent.contains("drag=a:hers") && sent.contains("seat=b:ana"),
        "{sent}"
    );
    assert!(!sent.contains("drag=a:ours"), "{sent}");
    let sent = step(&mut app, ".point compositor:pointer x=150 y=250");
    assert!(sent.contains("drag=a:ours"), "{sent}");

    // Each only drops their own.
    let sent = step(&mut app, ".release compositor:pointer");
    assert!(sent.contains("a:ours action=copy"), "{sent}");
    assert_eq!(events_of(&sent, "dragend").len(), 1, "{sent}");
    // Whoever is gone doesn't drop anything.
    let sent = step(&mut app, "-pointer b:p");
    assert!(
        sent.contains("a:hers") && sent.contains("!dragend"),
        "{sent}"
    );
    assert!(!sent.contains("!drop"), "{sent}");
}

#[test]
fn a_picture_can_leave_views_out() {
    use bevy::ecs::system::RunSystemOnce;
    let (mut app, _) = app_with_output();
    send(
        &mut app,
        "+view w:a class=\"absolute left-[100px] top-[50px]\" width=400 height=200 {
             +view w:inside class=\"bg-red-500\" width=50 height=50
         }
         +view w:over order=5 class=\"absolute left-[300px] top-0 bg-red-500\" width=400 height=400",
    );
    let (entity, other) = (find(&app, "w:a").unwrap(), find(&app, "w:over").unwrap());
    let mut rects = |hidden: Vec<Entity>| {
        let find = move |all: crate::capture::Secrets| all.rects_with(None, &hidden);
        app.world_mut().run_system_once(find).unwrap()
    };
    assert!(rects(vec![]).is_empty());
    // Not what is in front of it, as anyone can see that.
    assert_eq!(rects(vec![entity]), [Rect::new(100.0, 50.0, 300.0, 250.0)]);
    assert_eq!(rects(vec![other]), [Rect::new(300.0, 0.0, 700.0, 400.0)]);

    // The same in a picture of a window alone, where others aren't in front
    let inside = find(&app, "w:inside").unwrap();
    let alone = move |all: crate::capture::Secrets| all.rects_with(Some(entity), &[inside, other]);
    let rects = app.world_mut().run_system_once(alone).unwrap();
    assert_eq!(rects, [Rect::new(100.0, 50.0, 150.0, 100.0)]);
    let props = "+x x alone bare without=\"w:inside w:gone\"";
    let byo::protocol::Command::Upsert { props, .. } = byo::parser::parse(props).unwrap().remove(0)
    else {
        panic!("not an object");
    };
    crate::screenshot::ask(app.world_mut(), "w:a".into(), 1, &props);
    let asked = &app.world().resource::<crate::capture::AloneRequests>().0[0];
    assert_eq!(asked.without, ["w:inside", "w:gone"]);
}

#[test]
fn a_view_can_be_copied() {
    use crate::render::mirror::{Mirror, Mirrored};
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+seat compositor:seat +pointer compositor:pointer seat=seat
         +view w:r class=\"relative w-full h-full\" {
             +view w:a class=\"absolute left-[100px] top-[50px]\" width=400 height=200 background-color=blue {
                 +view w:pw class=\"absolute left-[10px] top-[20px]\" width=50 height=30 input-purpose=password
             }
             +view w:over class=\"absolute left-[300px] top-0 bg-red-500\" width=400 height=400
         }",
    );
    output.take_now();
    send(&mut app, "+screen-copy c:s of=w:a");
    app.update();
    let sent = output.take_now();
    assert!(sent.contains("+screen-recording screen-copy"), "{sent}");
    let cursors = events_of(&sent, "cursor");
    assert!(cursors[0].contains(" c:s name=default"), "{sent}");
    assert!(!cursors[0].contains("x="), "{sent}");
    // It is drawn alone, and nothing else about the screen changes.
    assert!(has::<Mirrored>(&app, "w:a") && has::<Group>(&app, "w:a"));
    assert!(app.world().resource::<screens::Screens>().plane().is_none());
    let mirror = get::<Mirror>(&app, "c:s");
    let (size, hidden) = mirror.picture().unwrap();
    assert_eq!(size, UVec2::new(400, 200));
    assert_eq!(hidden, [Rect::new(10.0, 20.0, 60.0, 50.0)]);
    let image = app.world().resource::<Assets<Image>>().get(&mirror.image);
    let usage = image.unwrap().texture_descriptor.usage;
    assert!(usage.contains(wgpu_types::TextureUsages::COPY_SRC));

    // Where the pointer is on it, unless something else is in front
    let point = |app: &mut App, at: &str| {
        send(app, &format!(".point compositor:pointer {at}"));
        app.update();
        app.update();
        events_of(&output.take_now(), "cursor")
    };
    let sent = point(&mut app, "x=150 y=60");
    assert!(sent.last().unwrap().contains("x=50 y=10"), "{sent:?}");
    let sent = point(&mut app, "x=350 y=60");
    assert!(!sent.last().unwrap().contains("x="), "{sent:?}");

    // Another size is another picture.
    send(&mut app, "@view w:a width=300");
    app.update();
    let mirror = get::<Mirror>(&app, "c:s");
    assert_eq!(mirror.picture().unwrap().0, UVec2::new(300, 200));

    send(&mut app, "-screen-copy c:s");
    assert!(!has::<Mirrored>(&app, "w:a") && !has::<Group>(&app, "w:a"));
    assert!(output.take_now().contains("-screen-recording screen-copy"));
}

#[test]
fn places_from_the_start() {
    let mut app = app();
    send(
        &mut app,
        "+view v width=100 height=50 class=\"dir-auto relative\" {
            +view a width=10 height=10 start=20 class=absolute
            +view b width=10 height=10 end=5 class=\"absolute start-0\"
            +view c width=30 height=10 start=1 end=4 class=\"absolute dir-ltr\"
            +view d width=10 height=10 translate-start=7
        }",
    );
    let shift = |app: &App| get::<UiTransform>(app, "d").translation.x;
    assert_eq!(shift(&app), Val::Px(7.0));
    let sides = |app: &App, id: &str| {
        let node = get::<Node>(app, id);
        (node.left, node.right)
    };
    let px = Val::Px;
    assert_eq!(sides(&app, "a"), (px(20.0), Val::Auto));
    assert_eq!(sides(&app, "b"), (px(0.0), px(5.0)));
    assert_eq!(sides(&app, "c"), (px(1.0), px(4.0)));
    send(&mut app, "+appearance look direction=rtl");
    assert_eq!(sides(&app, "a"), (Val::Auto, px(20.0)));
    assert_eq!(sides(&app, "b"), (px(5.0), px(0.0)));
    assert_eq!(sides(&app, "c"), (px(1.0), px(4.0)));
    assert_eq!(shift(&app), Val::Px(-7.0));
    // `left` is the left side for everyone.
    send(&mut app, "@view a left=3 ~start");
    assert_eq!(sides(&app, "a"), (px(3.0), Val::Auto));
}

/// Whoever computes something from where a pointer is, or an arrow on the keyboard, has to know where lines begin.
#[test]
fn events_say_if_lines_begin_at_the_right() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+seat compositor:seat +keyboard compositor:keyboard seat=seat
         +view a:v width=200 height=100 class=dir-rtl events=\"pointermove, keydown\" {
            +view a:w width=100 height=100 class=dir-ltr focusable events=\"pointermove, keydown\"
        } .focus a:w",
    );
    output.take_now();
    mouse(&mut app, 150.0, 50.0, None);
    let sent = talk(&mut app, &output, |_| "handled=false");
    let is_rtl = |sent: &str, start: &str| {
        let found = sent.split('!').find(|e| e.starts_with(start));
        let found = found.unwrap_or_else(|| panic!("{start}: {sent}"));
        found.split_whitespace().any(|w| w == "rtl")
    };
    assert!(!is_rtl(&sent, "pointermove 0 a:w"), "{sent}");
    assert!(is_rtl(&sent, "pointermove 1 a:v"), "{sent}");
    send(
        &mut app,
        ".keydown compositor:keyboard key=ArrowLeft code=ArrowLeft",
    );
    let sent = talk(&mut app, &output, |_| "handled=false");
    assert!(!is_rtl(&sent, "keydown 0 a:w"), "{sent}");
    assert!(is_rtl(&sent, "keydown 1 a:v"), "{sent}");
}

#[test]
fn arrows_follow_what_one_sees() {
    let (mut app, output) = app_with_output();
    send(&mut app, CONTROLS);
    send(&mut app, "@view a:root class=dir-rtl .focus a:b1");
    deliver(&mut app, &output, unhandled);
    let mut key = |key: &str| focus_after(&mut app, &output, key, "");
    assert!(key("ArrowRight").is_empty());
    assert_eq!(key("ArrowLeft"), ["a:b2"]);
    assert_eq!(key("ArrowRight"), ["a:b1"]);
}

#[test]
fn text_from_the_right_is_cut_off_at_the_left() {
    let mut app = app();
    send(
        &mut app,
        "+view v width=100 height=200 class=\"flex-col dir-rtl\" {
            +text a class=truncate content=\"אחת שתיים שלוש ארבע חמש שש שבע\"
            +text b class=truncate content=\"one two-three four five six seven\"
            +text c class=whitespace-nowrap content=שלום
        }",
    );
    for id in ["a", "b", "c"] {
        wait_for_fonts(&mut app, id);
    }
    let places = |app: &App, id: &str| -> Vec<f32> {
        let info = get::<bevy::text::TextLayoutInfo>(app, id);
        info.glyphs.iter().map(|g| g.position.x).collect()
    };
    let least = |all: &[f32]| all.iter().copied().fold(f32::MAX, f32::min);
    let most = |all: &[f32]| all.iter().copied().fold(0.0, f32::max);
    for (id, is_rtl) in [("a", true), ("b", false)] {
        let dots = &get::<text::Dots>(&app, id).0;
        assert_eq!(dots.len(), 3, "{id}");
        let (letters, width) = (places(&app, id), get::<ComputedNode>(&app, id).size.x);
        let dots: Vec<f32> = dots.iter().map(|d| d.rect.center().x).collect();
        assert!(least(&dots) >= 0.0 && most(&dots) <= width, "{dots:?}");
        match is_rtl {
            true => assert!(most(&dots) < least(&letters) && most(&letters) > width - 12.0),
            false => assert!(least(&dots) > most(&letters) && least(&letters) < 12.0),
        }
    }
    // It is as wide as all there is, and begins at the right.
    assert!(most(&places(&app, "c")) > 85.0);
    // Nothing moves further if it is only drawn in another color.
    let before = places(&app, "a");
    send(&mut app, "@text a class=\"truncate text-red-500\"");
    app.update();
    assert_eq!(places(&app, "a"), before);
}

/// Press a key of a controller. Returns what has the focus then, and how far its view is scrolled.
fn go_with_controller(app: &mut App, key: &str) -> (String, f32) {
    press(app, "pads:cross", key, "");
    for _ in 0..4 {
        app.update();
    }
    let seats = app.world().resource::<events::seat::Seats>();
    let focus = seats
        .focus_of("compositor:seat")
        .unwrap_or_default()
        .to_owned();
    let scrolled = app
        .world()
        .get::<bevy::ui::ScrollPosition>(find(app, "a:root").unwrap());
    (focus, scrolled.unwrap().y)
}

#[test]
fn a_controller_goes_past_what_has_arrows_of_its_own() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+seat compositor:seat +keyboard pads:cross seat=compositor:seat directional
         +view a:root class=\"flex-col w-[200px] h-[200px]\" {
             +view a:one width=50 height=40 focusable=controls events=\"click\"
             +view a:slider width=50 height=40 focusable=controls focus-group focus-enter
                 events=\"keydown,keyup\"
             +view a:two width=50 height=40 focusable=controls events=\"click\"
         }",
    );
    app.update();
    app.update();
    let mut go = |key: &str| {
        for kind in ["keydown", "keyup"] {
            send(
                &mut app,
                &format!(".{kind} pads:cross key={key} code={key}"),
            );
            for _ in 0..3 {
                app.update();
            }
            let out = output.take_now();
            for kind in ["keydown", "keyup"] {
                if let Some((_, rest)) = out.split_once(&format!("!{kind} ")) {
                    let seq = rest.split(' ').next().unwrap();
                    send(&mut app, &format!("!ack {kind} {seq} handled=false"));
                    app.update();
                    app.update();
                }
            }
            if kind == "keydown" && out.contains("!keydown") {
                return "heard".to_owned();
            }
        }
        let seats = app.world().resource::<crate::events::seat::Seats>();
        seats
            .focus_of("compositor:seat")
            .unwrap_or_default()
            .to_owned()
    };
    assert_eq!(go("ArrowDown"), "a:one");
    assert_eq!(go("ArrowDown"), "a:slider");
    assert_eq!(go("ArrowDown"), "a:two");
    assert_eq!(go("ArrowUp"), "a:slider");
    assert_eq!(go("Enter"), "a:slider");
    assert_eq!(go("ArrowDown"), "heard");
    // Nobody has used that one, and it still doesn't go away.
    assert_eq!(go("Escape"), "a:slider");
    assert_eq!(go("ArrowDown"), "a:two");
}

#[test]
fn a_controller_begins_at_the_current_row_of_a_window() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+seat compositor:seat +keyboard pads:cross seat=compositor:seat directional
         +view a:body class=\"flex-row w-[400px] h-[300px]\" focusable events=\"keydown\" {
             +view a:side class=\"flex-col w-[100px]\" {
                 +view a:find width=100 height=40 focusable=controls events=\"click\"
                 +view a:list class=\"flex-col w-[100px] h-[200px]\" focusable events=\"keydown\" {
                     +view a:first width=100 height=40
                     +view a:second width=100 height=40 focus-mark
                 }
             }
             +view a:page class=\"flex-col w-[200px]\" {
                 +view a:over width=100 height=40 focusable=controls events=\"click\"
                 +view a:off width=100 height=40 focusable=controls events=\"click\"
                 +view a:beside width=100 height=40 focusable=controls events=\"click\"
             }
         }
         .focus a:body seat=compositor:seat",
    );
    app.update();
    app.update();
    output.take_now();
    send(
        &mut app,
        ".keydown pads:cross key=ArrowRight code=ArrowRight",
    );
    for _ in 0..3 {
        app.update();
    }
    // The list hears it, and not the window.
    let out = output.take_now();
    assert!(out.contains("!keydown 0 a:list"), "{out}");
    assert!(!out.contains(" a:body key"), "{out}");
    send(&mut app, "!ack keydown 0 handled=false");
    app.update();
    app.update();
    let seats = app.world().resource::<crate::events::seat::Seats>();
    assert_eq!(seats.focus_of("compositor:seat"), Some("a:beside"));
}

#[test]
fn a_controller_goes_to_what_is_next_to_something() {
    let (mut app, output) = app_with_output();
    send(
        &mut app,
        "+seat compositor:seat +keyboard compositor:keyboard seat=seat
         +keyboard pads:cross seat=compositor:seat directional
         +view a:root class=\"flex-col w-[200px] h-[100px] overflow-y-scroll\" {
             +view a:row class=\"flex-row shrink-0\" {
                 +view a:one width=50 height=40 class=\"shrink-0\" focusable=controls events=\"click\"
                 +view a:two width=50 height=40 class=\"shrink-0\" events=\"click\"
             }
             +view a:text width=50 height=300 class=\"shrink-0\"
             +view a:three width=50 height=40 class=\"shrink-0\" focusable=controls events=\"click\"
         }",
    );
    app.update();
    app.update();
    assert_eq!(
        go_with_controller(&mut app, "ArrowDown"),
        ("a:one".to_owned(), 0.0)
    );
    send(&mut app, "@view a:root focusable .focus a:root");
    app.update();
    // All of it has the focus, so this begins in it.
    assert_eq!(
        go_with_controller(&mut app, "ArrowDown"),
        ("a:one".to_owned(), 0.0)
    );
    // It can only be clicked, but there is no other way to it.
    assert_eq!(
        go_with_controller(&mut app, "ArrowRight"),
        ("a:two".to_owned(), 0.0)
    );
    // Something to read comes before what is below it.
    assert_eq!(
        go_with_controller(&mut app, "ArrowDown"),
        ("a:two".to_owned(), 40.0)
    );
    for _ in 0..7 {
        go_with_controller(&mut app, "ArrowDown");
    }
    assert_eq!(go_with_controller(&mut app, "ArrowDown").0, "a:three");
    output.take_now();
    go_with_controller(&mut app, "Enter");
    assert!(output.take_now().contains("!click 0 a:three"));
    assert_eq!(count::<crate::directed::Ring>(&mut app), 1);
    // With Tab, controls show it themselves.
    press(&mut app, "compositor:keyboard", "Tab", "");
    app.update();
    app.update();
    assert_eq!(count::<crate::directed::Ring>(&mut app), 0);
}

#[test]
fn a_pointer_of_a_controller_gets_onto_what_is_close() {
    let mut app = app();
    send(
        &mut app,
        "+seat compositor:seat
         +view a:page class=\"w-[300px] h-[300px]\" {
             +view a:button class=\"absolute left-[100px] top-[100px] w-[60px] h-[30px]\" focusable=controls {
                 +view a:label class=\"w-[10px] h-[10px]\"
             }
         }",
    );
    app.update();
    let mut go = |payload: &str| {
        send(&mut app, payload);
        for _ in 0..25 {
            app.update();
        }
        app.world().resource::<screens::Screens>().mouse.unwrap()
    };
    let far = go(".point compositor:pointer x=200 y=200 .point compositor:pointer snap");
    assert_eq!(far, Vec2::new(200.0, 200.0));
    // It counts where it is after the last movement.
    let middle = Vec2::new(130.0, 115.0);
    let close = go(".point compositor:pointer x=170 y=120 .point compositor:pointer snap");
    assert!((close - middle).length() < 0.1, "{close}");
    // It is slower there.
    let on_it = go(".point compositor:pointer dx=10 snap");
    assert!((on_it.x - 135.5).abs() < 0.1, "{on_it}");
}

#[test]
fn a_pointer_of_its_own_gets_onto_what_is_close() {
    let mut app = app();
    send(
        &mut app,
        "+seat compositor:seat
         +pointer b:p seat=compositor:seat
         +view a:page class=\"w-[300px] h-[300px]\" {
             +view a:button class=\"absolute left-[100px] top-[100px] w-[60px] h-[30px]\" focusable=controls {
                 +view a:label class=\"w-[10px] h-[10px]\"
             }
         }",
    );
    app.update();
    let mut go = |payload: &str| {
        send(&mut app, payload);
        for _ in 0..25 {
            app.update();
        }
        let world = app.world_mut();
        let object = world.resource::<IdMap>().get_entity("b:p");
        let at = screens::remote::whereabouts(world, object).map(|(_, at)| at);
        assert_eq!(world.resource::<screens::Screens>().mouse, None);
        at
    };
    assert_eq!(go(".point b:p snap"), None);
    let far = go(".point b:p x=200 y=200 .point b:p snap");
    assert_eq!(far, Some(Vec2::new(200.0, 200.0)));
    let close = go(".point b:p x=170 y=120 .point b:p snap").unwrap();
    assert!((close - Vec2::new(130.0, 115.0)).length() < 0.1, "{close}");
    let on_it = go(".point b:p dx=10 snap").unwrap();
    assert!((on_it.x - 135.5).abs() < 0.1, "{on_it}");
    // After it was away, it goes on from there.
    assert_eq!(go("@pointer b:p disabled"), None);
    let again = go("@pointer b:p ~disabled .point b:p dx=20").unwrap();
    assert!((again.x - 155.5).abs() < 0.1, "{again}");
}
