//! `?screenshot`: what is on the screen where a view is, as shared memory.

use std::sync::Arc;
use std::time::Duration;

use bevy::camera::visibility::VisibilitySystems;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::render::render_resource::{PollType, TextureFormat};
use bevy::render::renderer::RenderDevice;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::ui::{UiGlobalTransform, UiSystems};
use bevy::window::{CursorIcon, CursorOptions, PrimaryWindow, RequestRedraw};

use crate::id_map::IdMap;
use crate::io::StdoutEmitter;
use crate::pointer::Pointer;
use crate::render::skip::Drawn;

pub struct ScreenshotPlugin;

impl Plugin for ScreenshotPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ScreenshotRequests>()
            .init_resource::<Shared>()
            .init_resource::<Drawn>()
            .init_resource::<LastPointer>()
            .add_systems(
                PostUpdate,
                take.after(VisibilitySystems::VisibilityPropagate)
                    .after(UiSystems::PostLayout),
            );
    }
}

#[derive(Resource, Default)]
pub struct ScreenshotRequests(pub Vec<ScreenshotRequest>);

pub struct ScreenshotRequest {
    pub target: String,
    pub seq: u64,
    pub has_pointer: bool,
    /// Wait until there is something newer than a picture of that time.
    pub since: Option<u64>,
}

/// How often to look whether the renderer is done.
const WAIT: Duration = Duration::from_millis(1);

/// How many frames can still be read.
const KEPT: usize = 4;

/// The memory of the pictures of the last frames. Whoever has opened one can keep it for longer.
#[derive(Resource, Default)]
struct Shared(std::collections::VecDeque<Vec<std::fs::File>>);

/// Who gets which part of a picture.
#[derive(Component)]
pub struct Parts {
    /// Also whether it is with the pointer.
    parts: Vec<(u64, URect, bool)>,
    /// Where it is, and what it looks like.
    pointer: Option<(IVec2, Arc<Pointer>)>,
    /// When the frame was drawn.
    time: Option<u64>,
}

/// What was asked, and what is there to look at.
#[derive(SystemParam)]
pub struct Screen<'w, 's> {
    ids: Res<'w, IdMap>,
    nodes: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform)>,
    windows: Query<
        'w,
        's,
        (
            &'static Window,
            Option<&'static CursorIcon>,
            &'static CursorOptions,
        ),
        With<PrimaryWindow>,
    >,
    locked: Option<Res<'w, crate::locked::Locked>>,
    images: Res<'w, Assets<Image>>,
    drawn: Res<'w, Drawn>,
    last_pointer: ResMut<'w, LastPointer>,
}

/// The last pointer that was drawn.
#[derive(Resource, Default)]
pub struct LastPointer {
    at: Option<(IVec2, CursorIcon)>,
    /// Its picture, by icon and scale. Recordings need the same one again and again.
    picture: Option<(CursorIcon, f32, Option<Arc<Pointer>>)>,
}

/// It runs before each frame, and once more if there is something new in it.
pub fn take(
    mut commands: Commands,
    mut requests: ResMut<ScreenshotRequests>,
    mut screen: Screen,
    mut waiting: Query<&mut Parts>,
    device: Option<Res<RenderDevice>>,
    mut redraw: MessageWriter<RequestRedraw>,
    emitter: Res<StdoutEmitter>,
) {
    for mut parts in &mut waiting {
        if parts.time.is_none() {
            parts.time = Some(screen.drawn.last);
        }
    }
    let window = screen.windows.single().ok().filter(|w| w.2.visible);
    let pointer = window.and_then(|(window, icon, _)| {
        let at = window.physical_cursor_position()?.as_ivec2();
        Some((at, icon.cloned().unwrap_or_default()))
    });
    let has_moved = pointer != screen.last_pointer.at;
    let mut parts = Vec::new();
    let is_due = |r: &mut ScreenshotRequest| {
        let is_new = r.since.is_none_or(|since| since < screen.drawn.new);
        is_new || (r.has_pointer && has_moved)
    };
    let due: Vec<_> = requests.0.extract_if(.., is_due).collect();
    for ScreenshotRequest {
        target,
        seq,
        has_pointer,
        ..
    } in due
    {
        if screen.locked.is_some() {
            emitter.frame(|em| byo::byo_write!(em, .screenshot {seq} error="locked"));
            continue;
        }
        let node = screen.ids.get_entity(&target);
        let node = node.and_then(|e| screen.nodes.get(e).ok());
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
        let has_pointer = parts.iter().any(|p| p.2);
        if has_pointer {
            screen.last_pointer.at.clone_from(&pointer);
        }
        let scale = window.map_or(1.0, |w| w.0.scale_factor());
        let pointer = pointer.filter(|_| has_pointer).and_then(|(at, icon)| {
            let known = &mut screen.last_pointer.picture;
            if !matches!(known, Some((i, s, _)) if *i == icon && *s == scale) {
                let pointer = Pointer::of(&icon, &screen.images, scale).map(Arc::new);
                *known = Some((icon, scale, pointer));
            }
            Some((at, known.as_ref()?.2.clone()?))
        });
        let time = None;
        let parts = Parts {
            parts,
            pointer,
            time,
        };
        commands
            .spawn((Screenshot::primary_window(), parts))
            .observe(answer);
        redraw.write(RequestRedraw);
    } else if !waiting.is_empty() {
        // It is ready some time after the frame, and only an update finds out. The renderer
        // has to look for it, which it would only do with the next frame.
        if let Some(device) = device {
            // Waiting for the GPU with a timeout can fail an assertion in wgpu.
            std::thread::sleep(WAIT);
            let _ = device.poll(PollType::Poll);
        }
        redraw.write(RequestRedraw);
    }
}

fn answer(
    event: On<ScreenshotCaptured>,
    parts: Query<&Parts>,
    mut shared: ResMut<Shared>,
    drawn: Res<Drawn>,
    emitter: Res<StdoutEmitter>,
) {
    let Ok(parts) = parts.get(event.entity) else {
        return;
    };
    let time = parts.time.unwrap_or(drawn.last).to_string();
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
