//! How large the pictures of cameras are, which Bevy's renderer finds out otherwise.

use bevy::asset::AssetEventSystems;
use bevy::camera::visibility::update_frusta;
use bevy::camera::{CameraUpdateSystems, NormalizedRenderTarget, RenderTarget, RenderTargetInfo};
use bevy::platform::collections::HashSet;
use bevy::prelude::*;
use bevy::window::{PrimaryWindow, WindowCreated, WindowResized, WindowScaleFactorChanged};

pub fn build(app: &mut App) {
    app.add_systems(PostStartup, measure.in_set(CameraUpdateSystems))
        .add_systems(
            PostUpdate,
            measure
                .in_set(CameraUpdateSystems)
                .before(AssetEventSystems)
                .before(update_frusta),
        );
}

/// PostUpdate system: this is only done if something about them has changed, as others say it differently later, such as
/// if everything is larger.
#[allow(clippy::too_many_arguments)]
fn measure(
    mut resized: MessageReader<WindowResized>,
    mut created: MessageReader<WindowCreated>,
    mut scaled: MessageReader<WindowScaleFactorChanged>,
    mut changed: MessageReader<AssetEvent<Image>>,
    primary: Query<Entity, With<PrimaryWindow>>,
    windows: Query<&Window>,
    images: Res<Assets<Image>>,
    mut cameras: Query<(&mut Camera, &RenderTarget, &mut Projection)>,
) {
    let created = created.read().map(|m| m.window);
    let resized = resized.read().map(|m| m.window);
    let scaled = scaled.read().map(|m| m.window);
    let new_windows: HashSet<Entity> = created.chain(resized).chain(scaled).collect();
    let new_images = changed.read().filter_map(|m| match m {
        AssetEvent::Added { id } | AssetEvent::Modified { id } => Some(*id),
        _ => None,
    });
    let new_images: HashSet<AssetId<Image>> = new_images.collect();
    let primary = primary.iter().next();
    for (mut camera, target, mut projection) in &mut cameras {
        let target = target.normalize(primary);
        let is_other = match &target {
            Some(NormalizedRenderTarget::Window(w)) => new_windows.contains(&w.entity()),
            Some(NormalizedRenderTarget::Image(i)) => new_images.contains(&i.handle.id()),
            _ => continue,
        };
        if !(is_other || camera.is_added() || projection.is_changed()) {
            continue;
        }
        let info = match &target {
            Some(NormalizedRenderTarget::Window(w)) => {
                windows.get(w.entity()).ok().map(|window| RenderTargetInfo {
                    physical_size: window.physical_size(),
                    scale_factor: window.scale_factor(),
                })
            }
            Some(NormalizedRenderTarget::Image(i)) => {
                images.get(&i.handle).map(|image| RenderTargetInfo {
                    physical_size: image.size(),
                    scale_factor: i.scale_factor,
                })
            }
            _ => None,
        };
        // It is gone, and so is the camera soon.
        let Some(info) = info else {
            continue;
        };
        camera.computed.target_info = Some(info);
        if let Some(size) = camera
            .logical_viewport_size()
            .filter(|s| s.min_element() > 0.0)
        {
            projection.update(size.x, size.y);
            camera.computed.clip_from_view = projection.get_clip_from_view();
        }
    }
}
