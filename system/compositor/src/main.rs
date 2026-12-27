mod buffer;
mod capture;
mod clipboard;
mod commands;
mod components;
mod cursor;
#[cfg(target_os = "macos")]
mod cursor_mac;
mod events;
mod font;
mod frame;
mod id_map;
mod idle;
mod io;
mod kitty_gfx;
mod locked;
mod measure;
#[cfg(target_os = "macos")]
mod menu_mac;
mod plugin;
mod pointer;
mod props;
mod render;
mod resize;
mod scale;
mod screenshot;
mod scroll;
mod scroll_message;
mod style;
mod terminal;
#[cfg(test)]
mod tests;
mod text;
mod transition;
mod tree;
mod tty;

use std::f32::consts::FRAC_PI_6;

use bevy::asset::AssetPlugin;
use bevy::camera::Hdr;
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::light::GlobalAmbientLight;
use bevy::pbr::ScreenSpaceTransmission;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::window::{PrimaryWindow, WindowMode};
use bevy::winit::WinitSettings;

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

fn main() {
    let fullscreen = std::env::args().any(|arg| arg == "--fullscreen");
    if fullscreen {
        // To draw a frame that isn't shown, winit asks D-Bus for the theme. That would start
        // the desktop portals, which need byo-wayland, and that doesn't run yet.
        // SAFETY: There are no other threads yet.
        unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "disabled:") };
    }
    let fonts = font::system_fonts();
    let mut app = App::new();
    #[cfg(target_os = "macos")]
    app.add_systems(Update, menu_mac::free_keys);
    // On its own screen, there is nobody else. On a Mac, there always is.
    if !fullscreen || cfg!(target_os = "macos") {
        app.add_plugins(clipboard::ClipboardPlugin);
    }
    app.insert_resource(fonts)
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "BYO/OS".into(),
                        resolution: (1280, 720).into(),
                        mode: if fullscreen {
                            WindowMode::BorderlessFullscreen(MonitorSelection::Current)
                        } else {
                            WindowMode::Windowed
                        },
                        // Some Wayland servers for a single program, such as cage,
                        // leave space for a title bar even so.
                        decorations: !fullscreen,
                        ..default()
                    }),
                    ..default()
                })
                .set(AssetPlugin {
                    file_path: font::assets_dir().to_string_lossy().into_owned(),
                    ..default()
                }),
        )
        // What an appearance has behind everything
        .insert_resource(ClearColor(Color::srgb(0.035, 0.035, 0.043)))
        .insert_resource(WinitSettings::desktop_app())
        .insert_resource(plugin::WorldScale(1.0 / (LOGICAL_PPI * 39.3701)))
        .add_plugins(plugin::ByoPlugin)
        .add_systems(Startup, setup)
        .add_systems(Update, (frame_camera_3d, update_effects))
        .run();
}

fn setup(mut commands: Commands) {
    // Camera3d (perspective) for 3D compositing of window/layer planes.
    // Views that aren't in a layer are drawn on top of what it sees.
    // Positioned so a plane at Z=0 maps 1:1 with logical pixels — objects
    // near Z=0 look orthographic, but layers spread in Z get natural
    // perspective foreshortening.
    // Tonemapping::None preserves exact UI texture colors.
    commands.spawn((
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
        Transform::from_xyz(0.0, 0.0, 1.0), // updated by frame_camera_3d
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

/// Positions Camera3d so a plane at Z=0 maps 1:1 with logical pixels.
/// The window's logical height is converted to meters via [`WorldScale`],
/// then `camera_z = (height_m / 2) / tan(fov / 2)`.
fn frame_camera_3d(
    windows: Query<&Window, With<PrimaryWindow>>,
    mut cameras: Query<(&mut Transform, &Projection), With<Camera3d>>,
    world_scale: Res<plugin::WorldScale>,
) {
    let Ok(window) = windows.single() else { return };
    let Ok((transform, projection)) = cameras.single_mut() else {
        return;
    };
    let Projection::Perspective(persp) = projection else {
        return;
    };

    let height = window.height() * world_scale.0;
    if height > 0.0 {
        let z = (height / 2.0) / (persp.fov / 2.0).tan();
        let position = transform.translation.with_z(z);
        transform
            .map_unchanged(|t| &mut t.translation)
            .set_if_neq(position);
    }
}
