//! The compositor: our own one with wgpu, and the [`engine`] that hosts of other platforms have in them. See
//! `platforms/PLATFORMS.md`.

mod access;
mod buffer;
mod capture;
#[cfg(feature = "windows")]
mod clipboard;
#[cfg(not(feature = "windows"))]
#[path = "no_clipboard.rs"]
mod clipboard;
mod commands;
mod components;
mod cursor;
#[cfg(target_os = "macos")]
mod cursor_mac;
mod directed;
pub mod engine;
mod events;
mod font;
mod frame;
#[cfg(feature = "gpu")]
mod gpu;
#[cfg(not(feature = "gpu"))]
#[path = "no_gpu.rs"]
mod gpu;
mod hdr;
mod id_map;
mod idle;
mod in_order;
mod io;
mod kitty_gfx;
#[cfg(all(target_os = "linux", feature = "kms"))]
mod kms;
mod locked;
mod measure;
#[cfg(target_os = "macos")]
mod menu_mac;
mod native;
mod parts;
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

pub use font::{folders_of_installed, folders_of_tuned};

use std::f32::consts::FRAC_PI_6;

use bevy::asset::AssetPlugin;
use bevy::camera::CameraMainTextureUsages;
use bevy::prelude::*;
use bevy::window::ExitCondition;
#[cfg(feature = "windows")]
use bevy::winit::{WinitPlugin, WinitSettings};
#[cfg(feature = "gpu")]
use bevy::{
    camera::Hdr, light::GlobalAmbientLight, pbr::ScreenSpaceTransmission,
    post_process::bloom::Bloom,
};
use wgpu_types::TextureUsages;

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
    let kms = start_kms(&args);
    if kms.is_none() && !headless && cfg!(not(feature = "windows")) {
        stop("I was built without windows, so there are only --kms and --headless, see KMS.md");
    }
    if fullscreen {
        // To draw a frame that isn't shown, winit asks D-Bus for the theme. That would start
        // the desktop portals, which need byo-wayland, and that doesn't run yet.
        // SAFETY: There are no other threads yet.
        unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "disabled:") };
    }
    let software = match software::Software::from_args(&args, software::has_gpu) {
        Ok(software) => software,
        Err(software::WrongFlag(flag)) if flag == "--gpu" && cfg!(not(feature = "gpu")) => {
            stop("I was built without GPU support, see SOFTWARE.md");
        }
        Err(software::WrongFlag(flag)) => stop(&format!("I don't know {flag}, see SOFTWARE.md")),
    };
    // A GPU can't show anything there yet.
    let software = match kms {
        Some(_) => software.or_else(|| Some(software::Software::default())),
        None => software,
    };
    if software.is_some() {
        software::keep_little_memory();
    }
    let fonts = font::system_fonts();
    let mut app = App::new();
    parts::register(app.world_mut());
    #[cfg(target_os = "macos")]
    app.add_systems(Update, menu_mac::free_keys);
    // On its own screen, there is nobody else. On a Mac, there always is.
    #[cfg(feature = "windows")]
    if !headless && kms.is_none() && (!fullscreen || cfg!(target_os = "macos")) {
        app.add_plugins(clipboard::ClipboardPlugin);
    }
    let windows = match headless || alone || kms.is_some() {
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
    let plugins = DefaultPlugins.build().set(windows).set(AssetPlugin {
        file_path: font::assets_dir().to_string_lossy().into_owned(),
        ..default()
    });
    #[cfg(feature = "gpu")]
    let plugins = match software {
        Some(_) => plugins.set(software::Software::no_gpu()),
        None => plugins,
    };
    app.insert_resource(fonts);
    #[cfg(feature = "windows")]
    let plugins = match headless || kms.is_some() {
        true => plugins.disable::<WinitPlugin>(),
        false => plugins,
    };
    app.add_plugins(plugins);
    match kms {
        #[cfg(all(target_os = "linux", feature = "kms"))]
        Some(kms) => kms.build(&mut app),
        _ if headless => wake::use_headless_loop(&mut app),
        _ => {
            #[cfg(feature = "windows")]
            wake::use_event_loop(&mut app);
            if fullscreen {
                app.insert_resource(screens::FollowsMonitors)
                    .add_systems(Startup, screens::first_will_fill);
            } else if !alone {
                app.insert_resource(screens::StartScreens(screens::wanted_windows(&args)));
                // To see a phone upright that is on its side
                if args.iter().any(|arg| arg == "--turn-window") {
                    app.insert_resource(screens::Turns::of_windows());
                }
            }
        }
    }
    #[cfg(feature = "windows")]
    if alone {
        app.insert_resource(native::Types(vec!["window".to_owned()]))
            .add_systems(First, (native::read_shapes, native::read_theme));
    }
    #[cfg(feature = "gpu")]
    if std::env::var_os("BYO_GPU_TIMES").is_some() {
        // How long each pass takes, now and then. See `RenderDiagnosticsPlugin` for where this works.
        app.add_plugins((
            bevy::render::diagnostic::RenderDiagnosticsPlugin,
            bevy::diagnostic::LogDiagnosticsPlugin::default(),
        ));
    }
    // What an appearance has behind everything
    app.insert_resource(ClearColor(Color::srgb(0.035, 0.035, 0.043)))
        .insert_resource(plugin::WorldScale(WORLD_SCALE))
        .add_plugins(plugin::ByoPlugin)
        .add_systems(Startup, setup)
        .add_systems(Update, screens::frame_layers);
    font::use_tuned(app.world_mut());
    #[cfg(feature = "windows")]
    app.insert_resource(WinitSettings::desktop_app());
    #[cfg(feature = "gpu")]
    if software.is_none() {
        app.add_systems(Startup, setup_light)
            .add_systems(Update, update_effects);
    }
    match software {
        Some(software) => software.build(&mut app),
        #[cfg(feature = "gpu")]
        None => software::Software::build_later(&mut app),
        #[cfg(not(feature = "gpu"))]
        None => {}
    }
    in_order::run_in_order(&mut app);
    app.run();
}

/// Something about how it was started is wrong.
fn stop(why: &str) -> ! {
    eprintln!("byo-compositor: {why}");
    std::process::exit(2);
}

/// Take the console, if someone wants that.
#[cfg(all(target_os = "linux", feature = "kms"))]
fn start_kms(args: &[String]) -> Option<kms::Start> {
    let wanted = std::env::var("BYO_KMS").ok();
    let options = match kms::Options::from_args(args, wanted.as_deref()) {
        Ok(options) => options?,
        Err(flag) => stop(&format!("I don't understand {flag}, see KMS.md")),
    };
    if args.iter().any(|arg| arg == "--gpu") {
        stop("--kms only draws without a GPU, see KMS.md");
    }
    match kms::Start::new(options) {
        Ok(start) => Some(start),
        Err(e) => stop(&e),
    }
}

#[cfg(not(all(target_os = "linux", feature = "kms")))]
fn start_kms(args: &[String]) -> Option<std::convert::Infallible> {
    if args.iter().any(|arg| arg.starts_with("--kms")) {
        stop("I was built without --kms, which is only for Linux, see KMS.md");
    }
    None
}

fn setup(mut commands: Commands) {
    // Camera3d (perspective) for 3D compositing of window/layer planes.
    // Views that aren't in a layer are drawn on top of what it sees.
    // Positioned so a plane at Z=0 maps 1:1 with logical pixels — objects
    // near Z=0 look orthographic, but layers spread in Z get natural
    // perspective foreshortening.
    commands.spawn((
        screens::MainCamera,
        // Its picture is kept, see `render/keep.rs`.
        CameraMainTextureUsages::default().with(TextureUsages::COPY_DST),
        Camera3d::default(),
        gpu::only_ui(), // see `update_effects`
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
}

/// Without a GPU, there is none.
#[cfg(feature = "gpu")]
fn setup_light(mut commands: Commands) {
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
#[cfg(feature = "gpu")]
fn update_effects(
    mut commands: Commands,
    planes: Query<(), With<components::LayerPlane>>,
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
