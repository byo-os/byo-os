//! `?screenshot`: what is on the screen where a view is, as shared memory.

use std::sync::Arc;

use bevy::camera::visibility::VisibilitySystems;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::ui::{UiGlobalTransform, UiSystems};
use bevy::window::{CursorIcon, CursorOptions, PrimaryWindow, RequestRedraw};

use crate::frame::now;
use crate::id_map::IdMap;
use crate::io::StdoutEmitter;
use crate::pointer::Pointer;

pub struct ScreenshotPlugin;

impl Plugin for ScreenshotPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ScreenshotRequests>()
            .init_resource::<Shared>()
            .add_systems(
                PostUpdate,
                take.after(VisibilitySystems::VisibilityPropagate)
                    .after(UiSystems::PostLayout),
            );
    }
}

/// The target and sequence number of each request, and whether it is with the pointer.
#[derive(Resource, Default)]
pub struct ScreenshotRequests(pub Vec<(String, u64, bool)>);

/// How many frames can still be read.
const KEPT: usize = 4;

/// The memory of the pictures of the last frames. Whoever has opened one can keep it for longer.
#[derive(Resource, Default)]
struct Shared(std::collections::VecDeque<Vec<std::fs::File>>);

/// Who gets which part of a picture.
#[derive(Component)]
struct Parts {
    /// Also whether it is with the pointer.
    parts: Vec<(u64, URect, bool)>,
    /// Where it is, and what it looks like.
    pointer: Option<(IVec2, Arc<Pointer>)>,
}

/// The last pointer that was drawn. Recordings need the same one again and again.
type Known = Option<(CursorIcon, f32, Option<Arc<Pointer>>)>;

#[allow(clippy::too_many_arguments)]
fn take(
    mut commands: Commands,
    mut requests: ResMut<ScreenshotRequests>,
    ids: Res<IdMap>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform)>,
    waiting: Query<(), With<Parts>>,
    windows: Query<(&Window, Option<&CursorIcon>, &CursorOptions), With<PrimaryWindow>>,
    images: Res<Assets<Image>>,
    mut known: Local<Known>,
    mut redraw: MessageWriter<RequestRedraw>,
    emitter: Res<StdoutEmitter>,
) {
    let mut parts = Vec::new();
    for (target, seq, has_pointer) in std::mem::take(&mut requests.0) {
        let node = ids.get_entity(&target).and_then(|e| nodes.get(e).ok());
        let Some((node, transform)) = node.filter(|(node, _)| !node.is_empty()) else {
            emitter.frame(|em| byo::byo_write!(em, .screenshot {seq} error="not-found"));
            continue;
        };
        let half = node.size() / 2.0;
        let corners = [-half, half].map(|p| transform.transform_point2(p).max(Vec2::ZERO));
        let (a, b) = (corners[0].min(corners[1]), corners[0].max(corners[1]));
        parts.push((
            seq,
            URect::from_corners(a.round().as_uvec2(), b.round().as_uvec2()),
            has_pointer,
        ));
    }
    if !parts.is_empty() {
        let window = windows.single().ok();
        let window = window.filter(|w| w.2.visible && parts.iter().any(|p| p.2));
        let pointer = window.and_then(|(window, icon, _)| {
            let at = window.physical_cursor_position()?.as_ivec2();
            let (icon, scale) = (icon.cloned().unwrap_or_default(), window.scale_factor());
            if !matches!(&*known, Some((i, s, _)) if *i == icon && *s == scale) {
                let pointer = Pointer::of(&icon, &images, scale).map(Arc::new);
                *known = Some((icon, scale, pointer));
            }
            Some((at, known.as_ref()?.2.clone()?))
        });
        commands
            .spawn((Screenshot::primary_window(), Parts { parts, pointer }))
            .observe(answer);
        redraw.write(RequestRedraw);
    } else if !waiting.is_empty() {
        // It is ready some time after the frame, and only an update finds out.
        redraw.write(RequestRedraw);
    }
}

fn answer(
    event: On<ScreenshotCaptured>,
    parts: Query<&Parts>,
    mut shared: ResMut<Shared>,
    emitter: Res<StdoutEmitter>,
) {
    let Ok(parts) = parts.get(event.entity) else {
        return;
    };
    let time = now().to_string();
    let mut files = Vec::new();
    for (seq, part, has_pointer) in &parts.parts {
        let part = part.intersect(URect::from_corners(UVec2::ZERO, event.image.size()));
        let mut picture = pixels(&event.image, part);
        if let (Ok(data), Some((at, pointer)), true) = (&mut picture, &parts.pointer, has_pointer) {
            pointer.draw(data, part.size(), part.min, *at);
        }
        let picture = picture.and_then(|data| share(&data));
        let file = match picture {
            Ok(file) => file,
            Err(e) => {
                let e = e.to_string();
                emitter.frame(|em| byo::byo_write!(em, .screenshot {*seq} error={e}));
                continue;
            }
        };
        let path = path_of(&file);
        let stride = (part.width() * 4).to_string();
        let (width, height) = (part.width().to_string(), part.height().to_string());
        emitter.frame(|em| {
            byo::byo_write!(em, .screenshot {*seq} path={path} width={width} height={height}
                stride={stride} format=xrgb8888 time={time.as_str()})
        });
        files.push(file);
    }
    shared.0.push_back(files);
    while shared.0.len() > KEPT {
        shared.0.pop_front();
    }
}

/// A part of a picture, as blue, green, red and a byte that is 255.
fn pixels(image: &Image, part: URect) -> std::io::Result<Vec<u8>> {
    let other = |e: &str| std::io::Error::other(e.to_owned());
    let is_bgra = match image.texture_descriptor.format {
        TextureFormat::Bgra8Unorm | TextureFormat::Bgra8UnormSrgb => true,
        TextureFormat::Rgba8Unorm | TextureFormat::Rgba8UnormSrgb => false,
        format => return Err(other(&format!("the screen has the format {format:?}"))),
    };
    let data = image.data.as_ref().ok_or_else(|| other("no data"))?;
    let row = image.width() as usize * 4;
    let (from, to) = (part.min.x as usize * 4, part.max.x as usize * 4);
    let rows = data.chunks_exact(row);
    let rows = rows.skip(part.min.y as usize).take(part.height() as usize);
    let mut part: Vec<u8> = rows.flat_map(|row| &row[from..to]).copied().collect();
    for pixel in part.as_chunks_mut::<4>().0 {
        if !is_bgra {
            pixel.swap(0, 2);
        }
        pixel[3] = 255;
    }
    Ok(part)
}

#[cfg(target_os = "linux")]
fn share(data: &[u8]) -> std::io::Result<std::fs::File> {
    use std::io::Write as _;
    use std::os::fd::FromRawFd as _;
    // SAFETY: The name ends with 0.
    let fd = unsafe { libc::memfd_create(c"byo-screenshot".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: It is new, so nobody else owns it.
    let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
    file.write_all(data)?;
    Ok(file)
}

#[cfg(target_os = "linux")]
fn path_of(file: &std::fs::File) -> String {
    use std::os::fd::AsRawFd as _;
    format!("/proc/{}/fd/{}", std::process::id(), file.as_raw_fd())
}

#[cfg(not(target_os = "linux"))]
fn share(_: &[u8]) -> std::io::Result<std::fs::File> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(not(target_os = "linux"))]
fn path_of(_: &std::fs::File) -> String {
    String::new()
}

#[cfg(test)]
mod tests {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension};

    use super::*;

    #[test]
    fn a_part_of_the_screen() {
        let size = Extent3d {
            width: 3,
            height: 2,
            depth_or_array_layers: 1,
        };
        let data: Vec<u8> = (0..24).collect();
        let image = |format| {
            let usage = RenderAssetUsages::MAIN_WORLD;
            Image::new(size, TextureDimension::D2, data.clone(), format, usage)
        };
        let part = URect::new(1, 1, 3, 2);
        let bgra = pixels(&image(TextureFormat::Bgra8UnormSrgb), part).unwrap();
        assert_eq!(bgra, [16, 17, 18, 255, 20, 21, 22, 255]);
        let rgba = pixels(&image(TextureFormat::Rgba8UnormSrgb), part).unwrap();
        assert_eq!(rgba, [18, 17, 16, 255, 22, 21, 20, 255]);
    }
}
