//! `?screenshot`: what is on the screen where a view is, as shared memory.

use std::sync::Arc;
use std::time::Duration;

use bevy::camera::RenderTarget;
use bevy::camera::visibility::VisibilitySystems;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui::{UiGlobalTransform, UiSystems};
use bevy::window::{CursorIcon, CursorOptions, PrimaryWindow, RequestRedraw};

use crate::capture::{
    self, AloneRequest, AloneRequests, Job, Part, Recording, Secrets, Step, Worker, rect_prop,
};
use crate::gpu::{self, RenderDevice, Screenshot, ScreenshotCaptured};
use crate::id_map::IdMap;
use crate::io::StdoutEmitter;
use crate::pointer::Pointer;
use crate::render::group::arrange_groups;
use crate::render::skip::Drawn;
use crate::scale::Scale;
use crate::screens::{Screens, window_of_mouse};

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
    around: Option<Around>,
    /// Views that are black in it
    without: Vec<String>,
}

/// Only the pixels around the pointer, so that whoever shows them doesn't have to know where that is before
#[derive(Clone, Copy, Debug, PartialEq)]
struct Around {
    /// How many, in physical pixels
    size: Vec2,
    /// Another place than that of the pointer, in one direction or both
    x: Option<i32>,
    y: Option<i32>,
    /// Where it was the last time
    last: Option<IVec2>,
}

impl Around {
    /// More than this is a picture of the screen, which has other ways.
    const MOST: f32 = 256.0;

    fn from_props(props: &[byo::Prop]) -> Option<Self> {
        let value = |name: &str| {
            props.iter().find_map(|p| match p {
                byo::Prop::Value { key, value } if key == name => Some(value.to_string()),
                _ => None,
            })
        };
        let two = |name: &str| -> Option<[i32; 2]> {
            let value = value(name)?;
            let numbers: Option<Vec<i32>> = value.split(' ').map(|n| n.parse().ok()).collect();
            numbers?.try_into().ok()
        };
        let one = |name: &str| value(name)?.parse().ok();
        let size = IVec2::from_array(two("around")?).as_vec2();
        Some(Self {
            size: size.clamp(Vec2::ONE, Vec2::splat(Self::MOST)),
            x: one("x"),
            y: one("y"),
            last: two("last").map(IVec2::from_array),
        })
    }

    /// The pixel in the middle
    fn spot(&self, pointer: IVec2) -> IVec2 {
        IVec2::new(self.x.unwrap_or(pointer.x), self.y.unwrap_or(pointer.y))
    }

    fn rect(&self, spot: IVec2) -> Rect {
        let min = spot.as_vec2() - (self.size / 2.0).floor();
        Rect::from_corners(min, min + self.size)
    }
}

/// Someone has sent `?screenshot`.
pub fn ask(world: &mut World, target: String, seq: u64, props: &[byo::Prop]) {
    let has = |name: &str| props.iter().any(|p| p.key() == name);
    let without = props.iter().find_map(|p| match p {
        byo::Prop::Value { key, value } if key == "without" => Some(value.as_ref()),
        _ => None,
    });
    let without = without.unwrap_or_default().split_whitespace();
    let without = without.map(str::to_owned).collect();
    if has("alone") {
        let mut requests = world.resource_mut::<AloneRequests>();
        requests.0.push_back(AloneRequest {
            target,
            seq,
            is_bare: has("bare"),
            without,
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
        around: Around::from_props(props),
        without,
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
            Entity,
            Has<PrimaryWindow>,
        ),
    >,
    screens: Res<'w, Screens>,
    locked: Option<Res<'w, crate::locked::Locked>>,
    display: Res<'w, Scale>,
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
    /// Where it was on the screen, even if it can't be seen or has left
    spot: Option<IVec2>,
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
    let all = screen.windows.iter().map(|w| (w.3, w.0, w.4));
    let window = window_of_mouse(all).and_then(|w| screen.windows.get(w).ok());
    let plane = screen.screens.plane().cloned();
    // With several screens, it counts on all of them.
    let cursor = match &plane {
        Some(_) => screen.screens.mouse_drawn(),
        None => window.and_then(|w| w.0.physical_cursor_position()),
    };
    let spot = cursor;
    let last = &mut screen.last_pointer.bypass_change_detection().spot;
    *last = spot.map(|s| s.as_ivec2()).or(*last);
    let spot = last.or_else(|| Some(window?.0.physical_size().as_ivec2() / 2));
    let spot = spot.unwrap_or_default();
    let window = window.filter(|w| w.2.visible);
    let pointer = window.and_then(|(_, icon, ..)| {
        let at = cursor?.as_ivec2();
        Some((at, icon.cloned().unwrap_or_default()))
    });
    let has_moved = pointer != screen.last_pointer.at;
    let mut parts = Vec::new();
    let is_due = |r: &mut ScreenshotRequest| {
        let is_new = r.since.is_none_or(|since| since < screen.drawn.new);
        let is_elsewhere = r.around.is_some_and(|a| a.last != Some(a.spot(spot)));
        is_new || is_elsewhere || (r.has_pointer && has_moved)
    };
    let due: Vec<_> = requests.0.extract_if(.., is_due).collect();
    let is_waiting = requests.0.iter().any(|r| r.since.is_some());
    let has_since = due.iter().any(|r| r.since.is_some());
    if screen.locked.is_none() {
        (screen.recording).note(due.len(), has_since, is_waiting, &emitter);
    }
    let display = *screen.display;
    let scale = display.shown;
    // The pointer has its own size, whatever that of the rest is.
    let density = window.map_or(1.0, |w| w.0.resolution.base_scale_factor());
    for ScreenshotRequest {
        target,
        seq,
        has_pointer,
        area,
        around,
        without,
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
        let least = plane.as_ref().map_or(Vec2::ZERO, |p| p.min.as_vec2());
        let corners = [-half, half].map(|p| transform.transform_point2(p).max(least));
        let whole = display.on_display(Rect::from_corners(corners[0], corners[1]));
        let hidden = without.iter().filter_map(|id| screen.ids.get_entity(id));
        let hidden: Vec<Entity> = hidden.collect();
        let secrets = screen.secrets.rects_with(None, &hidden);
        let secrets = secrets.into_iter().map(|r| display.on_display(r));
        let spot = around.map(|a| (a.spot(spot), a));
        let part = match (spot, area) {
            (Some((spot, around)), _) => around.rect(spot).intersect(whole),
            (None, Some(area)) => {
                let corners = [area.min, area.max].map(|p| whole.min + p * scale);
                Rect::from_corners(corners[0], corners[1]).intersect(whole)
            }
            (None, None) => whole,
        };
        parts.push(Part {
            seq,
            area: Rect::from_corners(part.min.round() - least, part.max.round() - least),
            has_pointer,
            secrets: secrets.collect(),
            alone: None,
            spot: spot.map(|(spot, _)| spot),
        });
    }
    if !parts.is_empty() {
        let origin = plane.as_ref().map_or(Vec2::ZERO, |p| p.min.as_vec2());
        let has_pointer = parts.iter().any(|p| p.has_pointer);
        if has_pointer {
            screen.last_pointer.at.clone_from(&pointer);
        }
        let pointer = pointer.filter(|_| has_pointer).and_then(|(at, icon)| {
            let known = &mut screen.last_pointer.picture;
            if !matches!(known, Some((i, d, _)) if *i == icon && *d == density) {
                let pointer = Pointer::of(&icon, &screen.images, density).map(Arc::new);
                *known = Some((icon, density, pointer));
            }
            Some((at - origin.as_ivec2(), known.as_ref()?.2.clone()?))
        });
        let parts = Parts::new(parts, pointer, origin, scale);
        let picture = match &plane {
            // With its scale, as Bevy only takes a picture of what has exactly the same target
            Some(plane) => Screenshot(RenderTarget::Image(plane.target())),
            None => Screenshot::primary_window(),
        };
        commands.spawn((picture, parts)).observe(answer);
        redraw.write(RequestRedraw);
    } else if !waiting.is_empty() {
        // It is ready some time after the frame, and only an update finds out. The renderer
        // has to look for it, which it would only do with the next frame.
        if let Some(device) = device {
            // Waiting for the GPU with a timeout can fail an assertion in wgpu.
            std::thread::sleep(WAIT);
            gpu::poll(&device);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn around(props: &str) -> Option<Around> {
        let commands = byo::parser::parse(&format!("?screenshot 0 v {props}")).unwrap();
        let byo::Command::Request { props, .. } = &commands[0] else {
            panic!("a request");
        };
        Around::from_props(props)
    }

    #[test]
    fn around_the_pointer() {
        let pointer = IVec2::new(100, 50);
        assert_eq!(around("area=\"0 0 5 5\""), None);
        assert_eq!(around("around=9"), None);
        let free = around("around=\"17 17\" last=\"100 50\"").unwrap();
        assert_eq!(free.last, Some(free.spot(pointer)));
        // As many on each side, and the one that counts in the middle
        assert_eq!(free.rect(pointer), Rect::new(92.0, 42.0, 109.0, 59.0));
        let held = around("around=\"17 9000\" x=7").unwrap();
        assert_eq!(held.spot(pointer), IVec2::new(7, 50));
        assert_eq!(held.size, Vec2::new(17.0, 256.0));
    }
}
