//! The compositor: our own one with wgpu, and the [`engine`] that hosts of other platforms have in them. See
//! `platforms/PLATFORMS.md`.

mod buffer;
mod capture;
mod clipboard;
mod commands;
mod components;
mod cursor;
#[cfg(target_os = "macos")]
mod cursor_mac;
pub mod engine;
mod events;
mod font;
mod frame;
mod hdr;
mod id_map;
mod idle;
mod in_order;
mod io;
mod kitty_gfx;
mod locked;
mod measure;
#[cfg(target_os = "macos")]
mod menu_mac;
mod native;
mod plugin;
mod pointer;
mod props;
mod render;
mod resize;
mod scale;
mod screens;
mod screenshot;
mod scroll;
mod scroll_message;
mod software;
mod style;
mod terminal;
#[cfg(test)]
mod tests;
mod text;
mod transition;
mod tree;
mod tty;
mod wake;

pub use font::folders_of_tuned;

use std::f32::consts::FRAC_PI_6;

use bevy::asset::AssetPlugin;
use bevy::camera::CameraMainTextureUsages;
use bevy::camera::Hdr;
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::light::GlobalAmbientLight;
use bevy::pbr::ScreenSpaceTransmission;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::render::render_resource::TextureUsages;
use bevy::window::ExitCondition;
use bevy::winit::{WinitPlugin, WinitSettings};

use components::LayerPlane;

/// Vertical field of view for the 3D compositing camera (30°).
/// Narrow enough for near-orthographic behavior at Z≈0, wide enough
/// for visible perspective on layers spread in Z (carousels, tilted cards).
const CAMERA_3D_FOV: f32 = FRAC_PI_6;

/// Assumed logical pixels-per-inch for the display. Combined with
/// 39.3701 inches/meter to derive the world scale factor. Protocol
/// coordinates are in logical pixels; the 3D pipeline converts them
/// to meters using `1.0 / (PPI × 39.3701)`.
/// 96 = Windows/Linux standard; macOS Retina ≈ 127 at default scaling.
const LOGICAL_PPI: f32 = 96.0;

const WORLD_SCALE: f32 = 1.0 / (LOGICAL_PPI * 39.3701);

/// Our own compositor, which is the program `byo-compositor`
pub fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let fullscreen = args.iter().any(|arg| arg == "--fullscreen");
    // Nothing is shown here, only in the pictures that others get of `virtual-screen` objects.
    let headless = args.iter().any(|arg| arg == "--headless");
    // There is no desktop, but a real window for each `native-window`.
    let alone = args.iter().any(|arg| arg == "--alone");
    if fullscreen {
        // To draw a frame that isn't shown, winit asks D-Bus for the theme. That would start
        // the desktop portals, which need byo-wayland, and that doesn't run yet.
        // SAFETY: There are no other threads yet.
        unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "disabled:") };
    }
    let software = match software::Software::from_args(&args, software::has_gpu) {
        Ok(software) => software,
        Err(software::WrongFlag(flag)) => {
            eprintln!("byo-compositor: I don't know {flag}, see SOFTWARE.md");
            std::process::exit(2);
        }
    };
    let fonts = font::system_fonts();
    let mut app = App::new();
    #[cfg(target_os = "macos")]
    app.add_systems(Update, menu_mac::free_keys);
    // On its own screen, there is nobody else. On a Mac, there always is.
    if !headless && (!fullscreen || cfg!(target_os = "macos")) {
        app.add_plugins(clipboard::ClipboardPlugin);
    }
    let windows = match headless || alone {
        true => WindowPlugin {
            primary_window: None,
            exit_condition: ExitCondition::DontExit,
            // Whoever has made it decides that.
            close_when_requested: false,
            ..default()
        },
        false => WindowPlugin {
            primary_window: Some(screens::first_window(
                fullscreen,
                screens::wanted_windows(&args)[0],
            )),
            ..default()
        },
    };
    // Nothing here is for gamepads, and looking for their input all the time costs energy.
    let plugins = DefaultPlugins
        .build()
        .disable::<bevy::gilrs::GilrsPlugin>()
        .set(windows)
        .set(AssetPlugin {
            file_path: font::assets_dir().to_string_lossy().into_owned(),
            ..default()
        });
    let plugins = match software {
        Some(_) => plugins.set(software::Software::no_gpu()),
        None => plugins,
    };
    app.insert_resource(fonts);
    if headless {
        app.add_plugins(plugins.disable::<WinitPlugin>());
        wake::use_headless_loop(&mut app);
    } else {
        app.add_plugins(plugins);
        wake::use_event_loop(&mut app);
        if fullscreen {
            app.insert_resource(screens::FollowsMonitors);
        } else if !alone {
            app.insert_resource(screens::StartScreens(screens::wanted_windows(&args)));
            // To see a phone upright that is on its side
            if args.iter().any(|arg| arg == "--turn-window") {
                app.insert_resource(screens::Turns::of_windows());
            }
        }
    }
    if alone {
        app.insert_resource(native::Types(vec!["window".to_owned()]))
            .add_systems(First, (native::read_shapes, native::read_theme));
    }
    if std::env::var_os("BYO_GPU_TIMES").is_some() {
        // How long each pass takes, now and then. See `RenderDiagnosticsPlugin` for where this works.
        app.add_plugins((
            bevy::render::diagnostic::RenderDiagnosticsPlugin,
            bevy::diagnostic::LogDiagnosticsPlugin::default(),
        ));
    }
    // What an appearance has behind everything
    app.insert_resource(ClearColor(Color::srgb(0.035, 0.035, 0.043)))
        .insert_resource(WinitSettings::desktop_app())
        .insert_resource(plugin::WorldScale(WORLD_SCALE))
        .add_plugins(plugin::ByoPlugin)
        .add_systems(Startup, setup)
        .add_systems(Update, screens::frame_layers);
    font::use_tuned(app.world_mut());
    match software {
        Some(software) => software.build(&mut app),
        None => {
            app.add_systems(Update, update_effects);
        }
    }
    in_order::run_in_order(&mut app);
    app.run();
}

fn setup(mut commands: Commands) {
    // Camera3d (perspective) for 3D compositing of window/layer planes.
    // Views that aren't in a layer are drawn on top of what it sees.
    // Positioned so a plane at Z=0 maps 1:1 with logical pixels — objects
    // near Z=0 look orthographic, but layers spread in Z get natural
    // perspective foreshortening.
    // Tonemapping::None preserves exact UI texture colors.
    commands.spawn((
        screens::MainCamera,
        // Its picture is kept, see `render/keep.rs`.
        CameraMainTextureUsages::default().with(TextureUsages::COPY_DST),
        Camera3d::default(),
        Tonemapping::None,
        DebandDither::Disabled,
        Msaa::Off, // see `update_effects`
        Projection::from(PerspectiveProjection {
            fov: CAMERA_3D_FOV,
            near: 0.01,
            far: 100.0,
            ..default()
        }),
        Camera {
            clear_color: ClearColorConfig::Default,
            ..default()
        },
        Transform::from_xyz(0.0, 0.0, 1.0), // updated by `frame_layers`
    ));

    // Directional light for PBR materials on layers.
    // Hardcoded for now — future: configurable via protocol props.
    commands.spawn((
        DirectionalLight {
            illuminance: 2000.0,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_rotation(Quat::from_euler(EulerRot::XYZ, -0.7, 0.3, 0.0)),
    ));
    commands.insert_resource(GlobalAmbientLight {
        color: Color::WHITE,
        brightness: 100.0,
        ..default()
    });
}

/// Bloom makes HDR emissive layers glow, those with `transmission-*` show what is behind
/// them, and tilted ones have smooth edges. All of that is slow, so it is only done while
/// there are any.
fn update_effects(
    mut commands: Commands,
    planes: Query<(), With<LayerPlane>>,
    cameras: Query<(Entity, Has<Bloom>), With<Camera3d>>,
) {
    let has_planes = !planes.is_empty();
    for (camera, has_effects) in &cameras {
        let mut camera = commands.entity(camera);
        match (has_planes, has_effects) {
            (true, false) => {
                let effects = (Bloom::NATURAL, ScreenSpaceTransmission::default());
                camera.insert((effects, Msaa::default()));
            }
            (false, true) => {
                camera.remove::<(Bloom, Hdr, ScreenSpaceTransmission)>();
                camera.insert(Msaa::Off);
            }
            _ => {}
        }
    }
}
