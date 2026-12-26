//! `?screenshot`: what is on the screen where a view is, as shared memory.

use std::sync::Arc;
use std::time::Duration;

use bevy::camera::visibility::VisibilitySystems;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::render::render_resource::PollType;
use bevy::render::renderer::RenderDevice;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::ui::{UiGlobalTransform, UiSystems};
use bevy::window::{CursorIcon, CursorOptions, PrimaryWindow, RequestRedraw};

use crate::capture::{
    self, AloneRequest, AloneRequests, Job, Part, Recording, Secrets, Step, Worker, rect_prop,
};
use crate::id_map::IdMap;
use crate::io::StdoutEmitter;
use crate::pointer::Pointer;
use crate::render::group::arrange_groups;
use crate::render::skip::Drawn;

pub struct ScreenshotPlugin;

impl Plugin for ScreenshotPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ScreenshotRequests>()
            .init_resource::<AloneRequests>()
            .init_resource::<Recording>()
            .init_resource::<Worker>()
            .init_resource::<Drawn>()
            .init_resource::<LastPointer>()
            .add_systems(
                PostUpdate,
                take.after(VisibilitySystems::VisibilityPropagate)
                    .after(UiSystems::PostLayout),
            )
            .add_systems(
                PostUpdate,
                capture::take_alone
                    .after(VisibilitySystems::VisibilityPropagate)
                    .after(arrange_groups),
            );
    }
}

#[derive(Resource, Default)]
pub struct ScreenshotRequests(pub Vec<ScreenshotRequest>);

pub struct ScreenshotRequest {
    target: String,
    seq: u64,
    has_pointer: bool,
    /// Wait until there is something newer than a picture of that time.
    since: Option<u64>,
    /// Only this part of it, in logical pixels
    area: Option<Rect>,
}

/// Someone has sent `?screenshot`.
pub fn ask(world: &mut World, target: String, seq: u64, props: &[byo::Prop]) {
    let has = |name: &str| props.iter().any(|p| p.key() == name);
    if has("alone") {
        let mut requests = world.resource_mut::<AloneRequests>();
        requests.0.push_back(AloneRequest {
            target,
            seq,
            is_bare: has("bare"),
            step: Step::New,
        });
        return;
    }
    let since = props.iter().find_map(|p| match p {
        byo::Prop::Value { key, value } if key == "since" => value.parse().ok(),
        _ => None,
    });
    let mut requests = world.resource_mut::<ScreenshotRequests>();
    requests.0.push(ScreenshotRequest {
        target,
        seq,
        has_pointer: has("pointer"),
        since,
        area: rect_prop(props, "area"),
    });
}

/// How often to look whether the renderer is done.
const WAIT: Duration = Duration::from_millis(1);

/// Who gets which part of a picture.
#[derive(Component)]
pub struct Parts {
    parts: Vec<Part>,
    /// Where it is, and what it looks like.
    pointer: Option<(IVec2, Arc<Pointer>)>,
    /// Where the picture is on the screen
    origin: Vec2,
    scale: f32,
    /// When the frame was drawn.
    time: Option<u64>,
}

impl Parts {
    pub fn new(
        parts: Vec<Part>,
        pointer: Option<(IVec2, Arc<Pointer>)>,
        origin: Vec2,
        scale: f32,
    ) -> Self {
        Self {
            parts,
            pointer,
            origin,
            scale,
            time: None,
        }
    }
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
    recording: Res<'w, Recording>,
    secrets: Secrets<'w, 's>,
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
    let is_waiting = requests.0.iter().any(|r| r.since.is_some());
    let has_since = due.iter().any(|r| r.since.is_some());
    if screen.locked.is_none() {
        (screen.recording).note(due.len(), has_since, is_waiting, &emitter);
    }
    let scale = window.map_or(1.0, |w| w.0.scale_factor());
    for ScreenshotRequest {
        target,
        seq,
        has_pointer,
        area,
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
        let whole = Rect::from_corners(corners[0], corners[1]);
        let part = area.map_or(whole, |area| {
            let corners = [area.min, area.max].map(|p| whole.min + p * scale);
            Rect::from_corners(corners[0], corners[1]).intersect(whole)
        });
        parts.push(Part {
            seq,
            area: Rect::from_corners(part.min.round(), part.max.round()),
            has_pointer,
            secrets: screen.secrets.rects(None),
            alone: None,
        });
    }
    if !parts.is_empty() {
        let has_pointer = parts.iter().any(|p| p.has_pointer);
        if has_pointer {
            screen.last_pointer.at.clone_from(&pointer);
        }
        let pointer = pointer.filter(|_| has_pointer).and_then(|(at, icon)| {
            let known = &mut screen.last_pointer.picture;
            if !matches!(known, Some((i, s, _)) if *i == icon && *s == scale) {
                let pointer = Pointer::of(&icon, &screen.images, scale).map(Arc::new);
                *known = Some((icon, scale, pointer));
            }
            Some((at, known.as_ref()?.2.clone()?))
        });
        let parts = Parts::new(parts, pointer, Vec2::ZERO, scale);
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

/// The rest is done elsewhere, so that the next frame doesn't have to wait for it.
pub fn answer(
    mut event: On<ScreenshotCaptured>,
    mut parts: Query<&mut Parts>,
    worker: Res<Worker>,
    drawn: Res<Drawn>,
    emitter: Res<StdoutEmitter>,
) {
    let Ok(mut parts) = parts.get_mut(event.entity) else {
        return;
    };
    let image = &mut event.event_mut().image;
    worker.send(Job {
        size: image.size(),
        format: image.texture_descriptor.format,
        data: image.data.take().unwrap_or_default(),
        parts: std::mem::take(&mut parts.parts),
        pointer: parts.pointer.take(),
        origin: parts.origin,
        scale: parts.scale,
        time: parts.time.unwrap_or(drawn.last),
        emitter: emitter.clone(),
    });
}
