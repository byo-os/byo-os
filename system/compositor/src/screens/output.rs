//! Pictures of screens for other programs: of a `virtual-screen`, which nobody sees otherwise, or
//! of any other with a `screen-copy`, which can also be of a single view. See `SCREENS.md`.
//!
//! When something has changed, the renderer copies that part of the plane into memory. A thread
//! looks which pixels are others than before, writes those into the memory that the program reads,
//! and sends `!frame`. Nothing else happens before the program has answered, so a slow one only
//! gets fewer pictures, and nothing here has to wait for it. The picture of a view is made as if another
//! one showed it, see `render/mirror.rs`.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bevy::ecs::system::{SystemParam, SystemParamItem, SystemState};
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::PointerId;
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    Buffer, BufferDescriptor, BufferUsages, CommandEncoderDescriptor, Extent3d, MapMode, Origin3d,
    PollType, TexelCopyBufferInfo, TexelCopyBufferLayout, TexelCopyTextureInfo, TextureAspect,
    TextureFormat,
};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::texture::GpuImage;
use bevy::render::{ExtractSchedule, MainWorld, Render, RenderApp, RenderSystems};
use bevy::ui::UiGlobalTransform;
use bevy::window::{CursorIcon, PrimaryWindow};
use byo::{FromProps, Prop};

use super::{Screens, Source, VirtualScreenProps, window_of_mouse};
use crate::capture::Secrets;
use crate::cursor::Shown;
use crate::hdr::color::to_sdr;
use crate::io::StdoutEmitter;
use crate::locked::Locked;
use crate::pointer::Pointer;
use crate::render::backdrop::Painted;
use crate::render::keep::Changed;
use crate::render::mirror::Mirror;
use crate::tree::ByoNode;
use crate::wake::Waker;

/// A `screen-copy`: what is on a screen that there is anyway, or in a view
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct CopyProps {
    /// The ID of the `screen` or view
    pub of: Option<String>,
    /// Also draw the pointer
    pub pointer: bool,
}

/// How far someone is with their pictures
#[derive(Default)]
struct State {
    /// There is something that they haven't seen.
    is_stale: bool,
    /// They still have to answer, or a picture is on its way.
    is_busy: bool,
    /// The last one hasn't arrived, so the next one has to have everything.
    is_broken: bool,
    /// Where the pointer was in the last one
    pointer: Option<IVec2>,
    /// The pointer that they know of, and where it is in a view, in tenths of logical pixels
    told: Option<(&'static str, Option<IVec2>)>,
    /// The view that it was of. If that is gone, a screen with such a name isn't meant.
    view: Option<String>,
}

#[derive(Resource, Default)]
pub struct Outputs {
    states: HashMap<Entity, State>,
    /// What the renderer has to copy
    due: Vec<Copy>,
    shared: Arc<Mutex<Shared>>,
    worker: Option<Sender<Work>>,
    /// Without a GPU, nobody else knows it.
    seen: HashMap<Entity, Seen>,
    /// Counts the `!cursor` events
    cursors: u64,
    /// The sign for everyone is there.
    has_sign: bool,
}

/// What the thread tells
#[derive(Default)]
struct Shared {
    /// The number of the next `!frame`
    next: u64,
    /// Those that weren't answered yet, and who has got them
    sent: HashMap<u64, Entity>,
    /// Those who can get another picture. If something went wrong, they need it.
    done: Vec<(Entity, bool)>,
}

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Something to copy, and what to do with it
struct Copy {
    image: AssetId<Image>,
    /// Which pixels of the picture
    part: URect,
    /// Only some of it is enough, if it is known what has changed since the last one.
    can_be_part: bool,
    taken: Taken,
}

struct Taken {
    entity: Entity,
    id: String,
    /// The pixels that the screen has
    size: UVec2,
    scale: f32,
    /// It is of a view, which doesn't have to fill all of it.
    has_alpha: bool,
    /// What to make black, in pixels of the part
    secrets: Vec<Rect>,
    /// In pixels of the screen
    pointer: Option<(IVec2, Arc<Pointer>)>,
    emitter: StdoutEmitter,
    waker: Option<Waker>,
}

enum Work {
    Picture(Box<Picture>),
    /// Nobody wants more of these.
    Forget(Entity),
}

/// Where the pixels are
enum From {
    Gpu {
        device: RenderDevice,
        buffer: Buffer,
        /// 0 while it isn't there yet, 1 if it is, and 2 if it never will be
        state: Arc<AtomicU8>,
    },
    /// Those of each area
    Memory(Vec<Vec<u8>>),
}

/// What the renderer has copied, or soon has
struct Picture {
    from: From,
    size: UVec2,
    /// What of it there is, one after another in the memory
    areas: Vec<URect>,
    /// It has light in floating-point numbers, see [`crate::hdr`]
    is_hdr: bool,
    taken: Taken,
}

pub fn build(app: &mut App) {
    app.init_resource::<Outputs>().init_resource::<Taker>();
    app.add_systems(PostUpdate, tell_all);
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .init_resource::<Copies>()
        .add_systems(ExtractSchedule, extract)
        .add_systems(Render, copy.in_set(RenderSystems::Cleanup));
}

/// `!ack frame`: the program is done with the memory. Returns whether that was one of these.
pub fn answer_ack(world: &mut World, seq: u64) -> bool {
    let Some(mut outputs) = world.get_resource_mut::<Outputs>() else {
        return false;
    };
    let Some(entity) = lock(&outputs.shared).sent.remove(&seq) else {
        return false;
    };
    if let Some(state) = outputs.states.get_mut(&entity) {
        state.is_busy = false;
    }
    true
}

/// PostUpdate system: what the pointer looks like, for those who show it themselves, and a sign for
/// everyone while someone sees a screen of theirs.
fn tell_all(
    mut outputs: ResMut<Outputs>,
    objects: Query<(Entity, &ByoNode), Or<(With<CopyProps>, With<VirtualScreenProps>)>>,
    copies: Query<(), With<CopyProps>>,
    viewed: Viewed,
    screens: Res<Screens>,
    shown: Option<Res<Shown>>,
    emitter: Option<Res<StdoutEmitter>>,
) {
    let Some(emitter) = emitter else {
        return;
    };
    let outputs = outputs.bypass_change_detection();
    outputs.states.retain(|entity, _| {
        let is_there = objects.contains(*entity);
        if let (false, Some(worker)) = (is_there, &outputs.worker) {
            let _ = worker.send(Work::Forget(*entity));
        }
        is_there
    });
    if outputs.has_sign == copies.is_empty() {
        outputs.has_sign = !copies.is_empty();
        let has_sign = outputs.has_sign;
        emitter.frame(|em| match has_sign {
            true => byo::byo_write!(em, +screen-recording screen-copy),
            false => byo::byo_write!(em, -screen-recording screen-copy),
        });
    }
    let name = shown.map_or("default", |s| s.0);
    for (entity, node) in &objects {
        let state = outputs.states.entry(entity).or_insert_with(|| State {
            is_stale: true,
            ..default()
        });
        let at = viewed.of(entity).and_then(|v| v.mouse(&viewed, &screens));
        let told = (name, at.map(|at| (at * 10.0).round().as_ivec2()));
        if let Some(id) = &node.id
            && state.told != Some(told)
        {
            state.told = Some(told);
            let seq = outputs.cursors;
            outputs.cursors += 1;
            let mut props = vec![Prop::val("name", name)];
            if let (_, Some(at)) = told {
                let place = |tenths: i32| (f64::from(tenths) / 10.0).to_string();
                props.push(Prop::val("x", place(at.x)));
                props.push(Prop::val("y", place(at.y)));
            }
            emitter.frame(|em| em.event("cursor", seq, id, &props));
        }
    }
}

/// Finds the views that there is a `screen-copy` of.
#[derive(SystemParam)]
struct Viewed<'w, 's> {
    mirrors: Query<'w, 's, &'static Mirror, With<CopyProps>>,
    nodes: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform)>,
    parents: Query<'w, 's, &'static ChildOf>,
    hover: Option<Res<'w, HoverMap>>,
}

struct ViewOf<'a> {
    mirror: &'a Mirror,
    node: &'a ComputedNode,
    transform: &'a UiGlobalTransform,
}

impl Viewed<'_, '_> {
    fn of(&self, copy: Entity) -> Option<ViewOf<'_>> {
        let mirror = self.mirrors.get(copy).ok()?;
        let (node, transform) = self.nodes.get(mirror.target()).ok()?;
        Some(ViewOf {
            mirror,
            node,
            transform,
        })
    }

    fn is_over(&self, view: Entity) -> bool {
        let below = (self.hover.as_ref()).and_then(|hover| hover.0.get(&PointerId::Mouse));
        below.is_some_and(|below| {
            let mut all = below.keys().copied();
            all.any(|e| e == view || self.parents.iter_ancestors(e).any(|e| e == view))
        })
    }
}

impl ViewOf<'_> {
    /// Where the mouse is in it, in logical pixels, if it is over it and nothing else is in front
    fn mouse(&self, viewed: &Viewed, screens: &Screens) -> Option<Vec2> {
        let unit = self.node.inverse_scale_factor;
        let at = screens.mouse.filter(|_| unit > 0.0)? / unit;
        let inverse = self.transform.try_inverse()?;
        let at = inverse.transform_point2(at) + self.node.size / 2.0;
        let is_inside = Rect::from_corners(Vec2::ZERO, self.node.size).contains(at);
        (is_inside && viewed.is_over(self.mirror.target())).then_some(at * unit)
    }
}

/// Before a frame may be left out: whether someone needs a picture of it. If `is_new`, it looks
/// different from the last one. Also whether a picture was finished, which is no news by itself.
pub fn is_due(world: &mut World, is_new: bool) -> (bool, bool) {
    let Some(mut outputs) = world.get_resource_mut::<Outputs>() else {
        return (false, false);
    };
    let outputs = outputs.bypass_change_detection();
    if outputs.states.is_empty() {
        return (false, false);
    }
    let done = std::mem::take(&mut lock(&outputs.shared).done);
    let has_done = !done.is_empty();
    for (entity, has_failed) in done {
        if let Some(state) = outputs.states.get_mut(&entity) {
            state.is_busy = false;
            state.is_stale |= has_failed;
            state.is_broken |= has_failed;
        }
    }
    for state in outputs.states.values_mut() {
        state.is_stale |= is_new;
    }
    // Bevy would keep the system in an entity, which changes each time.
    let is_due = world.resource_scope(|world, mut taker: Mut<Taker>| {
        let taker = &mut taker.bypass_change_detection().0;
        let state = taker.get_or_insert_with(|| SystemState::new(world));
        match state.get_mut(world) {
            Ok(params) => take(params),
            Err(e) => {
                warn!("can't copy a screen: {e}");
                false
            }
        }
    });
    (is_due, has_done)
}

#[derive(Resource, Default)]
struct Taker(Option<SystemState<TakeParams>>);

type TakeParams = (
    ResMut<'static, Outputs>,
    Res<'static, Screens>,
    Query<'static, 'static, Wants>,
    Query<'static, 'static, (Entity, &'static Window, Has<PrimaryWindow>)>,
    Query<'static, 'static, &'static CursorIcon>,
    Res<'static, Assets<Image>>,
    Secrets<'static, 'static>,
    Res<'static, StdoutEmitter>,
    Option<Res<'static, Waker>>,
    Option<Res<'static, Shown>>,
    (Viewed<'static, 'static>, Option<Res<'static, Locked>>),
);

type Wants = (
    Entity,
    &'static ByoNode,
    Option<&'static CopyProps>,
    Option<&'static VirtualScreenProps>,
);

/// Have the renderer copy what is stale.
fn take(params: SystemParamItem<TakeParams>) -> bool {
    let (
        mut outputs,
        screens,
        objects,
        windows,
        icons,
        images,
        secrets,
        emitter,
        waker,
        shown,
        (viewed, locked),
    ) = params;
    let outputs = outputs.bypass_change_detection();
    let mut picture: Option<Option<Arc<Pointer>>> = None;
    let mut pointer_at = |spot: IVec2, density: f32| {
        let known = picture.get_or_insert_with(|| {
            let all = windows.iter();
            let icon = window_of_mouse(all).and_then(|w| icons.get(w).ok());
            let name = shown.as_ref().map_or("default", |s| s.0);
            let pointer = match icon {
                Some(icon) => Pointer::of(icon, &images, density),
                // Without windows, the system doesn't know of any.
                None => Pointer::named(name, density),
            };
            pointer.map(Arc::new)
        });
        Some((spot, known.clone()?))
    };
    for (entity, node, copy, own) in &objects {
        let (Some(state), Some(id)) = (outputs.states.get_mut(&entity), &node.id) else {
            continue;
        };
        if let Some(view) = viewed.of(entity) {
            state.view = copy.and_then(|c| c.of.clone());
            // While the screen is locked, nothing says what is behind that.
            let picture = view.mirror.picture().filter(|_| locked.is_none());
            let Some((size, hidden)) = picture.filter(|_| view.node.size.min_element() > 0.0)
            else {
                continue;
            };
            // Only what is too large for the GPU is smaller.
            let shrink = (size.as_vec2() / view.node.size).min_element();
            let shrink = if shrink < 0.99 { shrink } else { 1.0 };
            let scale = shrink / view.node.inverse_scale_factor.max(f32::EPSILON);
            let mouse = view.mouse(&viewed, &screens);
            let mouse = mouse.filter(|_| copy.is_some_and(|c| c.pointer));
            let spot = mouse.map(|at| (at * scale).round().as_ivec2());
            state.is_stale |= spot != state.pointer;
            if state.is_busy || !state.is_stale {
                continue;
            }
            (state.is_busy, state.is_stale, state.pointer) = (true, false, spot);
            outputs.due.push(Copy {
                image: view.mirror.image.id(),
                part: URect::from_corners(UVec2::ZERO, size),
                can_be_part: false,
                taken: Taken {
                    entity,
                    id: id.clone(),
                    size,
                    scale,
                    has_alpha: true,
                    secrets: hidden.to_vec(),
                    pointer: spot.and_then(|spot| pointer_at(spot, scale)),
                    emitter: emitter.clone(),
                    waker: waker.as_ref().map(|w| (**w).clone()),
                },
            });
            continue;
        }
        let Some(plane) = screens.plane() else {
            continue;
        };
        let screen = match copy {
            Some(copy) => {
                let of = copy.of.as_deref();
                let of = of.filter(|of| state.view.as_deref() != Some(*of));
                of.and_then(|id| screens.get(id))
            }
            None => screens.iter().find(|s| s.source == Source::Virtual(entity)),
        };
        let Some(screen) = screen else {
            continue;
        };
        let has_pointer = copy.map_or_else(|| own.is_some_and(|o| o.pointer), |c| c.pointer);
        let corner = Vec2::new(screen.place.x as f32, screen.place.y as f32);
        let spot = screens.mouse.filter(|_| has_pointer);
        let spot = spot.map(|at| ((at - corner) * screen.shown).round().as_ivec2());
        state.is_stale |= spot != state.pointer;
        if state.is_busy || !state.is_stale {
            continue;
        }
        (state.is_busy, state.is_stale, state.pointer) = (true, false, spot);

        let pointer = spot.and_then(|spot| pointer_at(spot, screen.base));
        let drawn = screen.drawn(plane.density);
        let min = plane.min.as_vec2();
        let all = Rect::from_corners(Vec2::ZERO, plane.size.as_vec2());
        let part = Rect::from_corners(drawn.min - min, drawn.max - min).intersect(all);
        // Whoever has a screen of their own sees what is on it, as with any other.
        let secrets = match copy {
            Some(_) => secrets.rects(None),
            None => Vec::new(),
        };
        let secrets = secrets
            .into_iter()
            .map(|r| Rect::from_corners(r.min - drawn.min, r.max - drawn.min));
        let part = part.as_urect();
        let is_exact = part.size() == screen.pixels && pointer.is_none() && copy.is_none();
        let was_broken = std::mem::take(&mut state.is_broken);
        outputs.due.push(Copy {
            image: plane.image.id(),
            part,
            can_be_part: is_exact && !was_broken,
            taken: Taken {
                entity,
                id: id.clone(),
                size: screen.pixels,
                scale: screen.shown,
                has_alpha: false,
                secrets: secrets.collect(),
                pointer,
                emitter: emitter.clone(),
                waker: waker.as_ref().map(|w| (**w).clone()),
            },
        });
    }
    if outputs.due.is_empty() {
        return false;
    }
    if outputs.worker.is_none() {
        outputs.worker = start(outputs.shared.clone());
    }
    true
}

// -- The renderer --------------------------------------------------------------------

#[derive(Resource, Default)]
struct Copies {
    due: Vec<Copy>,
    seen: HashMap<Entity, Seen>,
    worker: Option<Sender<Work>>,
    shared: Arc<Mutex<Shared>>,
}

const MOST_SEEN: usize = 32;

const MOST_PARTS: usize = 4;

/// What was copied last for someone
struct Seen {
    image: AssetId<Image>,
    part: URect,
    /// What of the picture was drawn again since then. `None` is for all of it.
    drawn: Option<Vec<URect>>,
}

impl Seen {
    /// Something was drawn again.
    fn add(&mut self, parts: Option<&[URect]>) {
        let (Some(drawn), Some(parts)) = (&mut self.drawn, parts) else {
            self.drawn = None;
            return;
        };
        let min = self.part.min;
        let parts = parts.iter().map(|p| p.intersect(self.part));
        for mut part in parts.filter(|p| !p.is_empty()) {
            part = URect::from_corners(part.min - min, part.max - min);
            // They must not overlap. If there are many, a few large ones are less work.
            loop {
                let is_full = drawn.len() >= MOST_PARTS;
                let near = drawn.iter();
                let near = near.map(|d| is_full || !d.intersect(part).is_empty());
                let Some(at) = near.into_iter().position(|is_near| is_near) else {
                    break;
                };
                part = part.union(drawn.swap_remove(at));
            }
            drawn.push(part);
        }
    }
}

fn extract(mut world: ResMut<MainWorld>, mut copies: ResMut<Copies>) {
    let Some(mut outputs) = world.get_resource_mut::<Outputs>() else {
        return;
    };
    let outputs = outputs.bypass_change_detection();
    if outputs.due.is_empty() {
        return;
    }
    copies.due.append(&mut outputs.due);
    copies.worker = outputs.worker.clone();
    copies.shared = outputs.shared.clone();
}

/// The same without a GPU: what `picture` has is drawn, and `drawn` of the screens was just now.
pub fn copy_now<'a>(
    world: &mut World,
    drawn: &[URect],
    picture: impl Fn(AssetId<Image>) -> Option<(&'a [u32], UVec2)>,
) {
    let Some(mut outputs) = world.get_resource_mut::<Outputs>() else {
        return;
    };
    let outputs = outputs.bypass_change_detection();
    let seen = &mut outputs.seen;
    if seen.len() > MOST_SEEN {
        seen.clear();
    }
    seen.values_mut().for_each(|seen| seen.add(Some(drawn)));
    for due in std::mem::take(&mut outputs.due) {
        let entity = due.taken.entity;
        let areas = areas(seen, &due);
        if areas.as_ref().is_some_and(Vec::is_empty) {
            lock(&outputs.shared).done.push((entity, false));
            if let Some(waker) = &due.taken.waker {
                waker.wake();
            }
            continue;
        }
        let picture = picture(due.image).and_then(|(pixels, size)| {
            let part = due.part.intersect(URect::from_corners(UVec2::ZERO, size));
            let whole = URect::from_corners(UVec2::ZERO, part.size());
            let areas = areas.filter(|_| part == due.part);
            let areas = areas.unwrap_or_else(|| vec![whole]);
            let data = areas.iter().map(|area| {
                let (from, to) = (area.min + part.min, area.max + part.min);
                let row =
                    |y: u32| &pixels[(y * size.x + from.x) as usize..(y * size.x + to.x) as usize];
                (from.y..to.y)
                    .flat_map(|y| crate::software::pictures::bytes(row(y)))
                    .collect()
            });
            (!part.is_empty()).then(|| Picture {
                from: From::Memory(data.collect()),
                size: part.size(),
                areas: areas.clone(),
                is_hdr: false,
                taken: due.taken,
            })
        });
        let is_sent = match (picture, &outputs.worker) {
            (Some(picture), Some(worker)) => worker.send(Work::Picture(Box::new(picture))).is_ok(),
            _ => false,
        };
        if !is_sent {
            seen.remove(&entity);
            lock(&outputs.shared).done.push((entity, true));
        }
    }
}

/// Which parts of something to copy, if that is known
fn areas(seen: &mut HashMap<Entity, Seen>, due: &Copy) -> Option<Vec<URect>> {
    let new = Seen {
        image: due.image,
        part: due.part,
        drawn: Some(Vec::new()),
    };
    let old = seen.insert(due.taken.entity, new);
    let old = old.filter(|s| due.can_be_part && (s.image, s.part) == (due.image, due.part));
    old.and_then(|s| s.drawn)
}

/// Everything of this frame was sent to the GPU, so the copies are of what is on the screen now.
fn copy(
    mut copies: ResMut<Copies>,
    (changed, painted): (Res<Changed>, Res<Painted>),
    images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    let copies = &mut *copies;
    // Nobody says here which are gone. Without knowing, all of them only get a whole one once.
    if copies.seen.len() > MOST_SEEN {
        copies.seen.clear();
    }
    let parts = painted.parts(changed.frame);
    for seen in copies.seen.values_mut() {
        seen.add(parts.as_deref());
    }
    for due in std::mem::take(&mut copies.due) {
        let entity = due.taken.entity;
        let areas = areas(&mut copies.seen, &due);
        if areas.as_ref().is_some_and(Vec::is_empty) {
            // It was only drawn for something else.
            lock(&copies.shared).done.push((entity, false));
            if let Some(waker) = &due.taken.waker {
                waker.wake();
            }
            continue;
        }
        let picture = images.get(due.image).and_then(|image| {
            let all = URect::new(0, 0, image.texture.width(), image.texture.height());
            let part = due.part.intersect(all);
            let whole = URect::from_corners(UVec2::ZERO, part.size());
            let areas = areas.filter(|_| part == due.part);
            let areas = areas.unwrap_or_else(|| vec![whole]);
            (!part.is_empty()).then(|| read(&device, &queue, image, part, areas, due.taken))
        });
        let is_sent = match (picture, &copies.worker) {
            (Some(picture), Some(worker)) => worker.send(Work::Picture(Box::new(picture))).is_ok(),
            _ => false,
        };
        if !is_sent {
            copies.seen.remove(&entity);
            lock(&copies.shared).done.push((entity, true));
        }
    }
}

/// Rows in memory have to be a multiple of this.
const ROW: usize = 256;

fn read(
    device: &RenderDevice,
    queue: &RenderQueue,
    image: &GpuImage,
    part: URect,
    areas: Vec<URect>,
    taken: Taken,
) -> Picture {
    let size = part.size();
    let is_hdr = image.texture.format() == TextureFormat::Rgba16Float;
    let length: usize = areas.iter().map(|a| length_of(a, is_hdr)).sum();
    let buffer = device.create_buffer(&BufferDescriptor {
        label: Some("byo_screen"),
        size: length as u64,
        usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("byo_screen"),
    });
    let mut offset = 0;
    for area in &areas {
        encoder.copy_texture_to_buffer(
            TexelCopyTextureInfo {
                texture: &image.texture,
                mip_level: 0,
                origin: Origin3d {
                    x: part.min.x + area.min.x,
                    y: part.min.y + area.min.y,
                    z: 0,
                },
                aspect: TextureAspect::All,
            },
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: offset as u64,
                    bytes_per_row: Some(row(area, is_hdr) as u32),
                    rows_per_image: None,
                },
            },
            Extent3d {
                width: area.width(),
                height: area.height(),
                depth_or_array_layers: 1,
            },
        );
        offset += length_of(area, is_hdr);
    }
    queue.submit([encoder.finish()]);
    let state = Arc::new(AtomicU8::new(0));
    let new = state.clone();
    buffer.slice(..).map_async(MapMode::Read, move |result| {
        new.store(if result.is_ok() { 1 } else { 2 }, Ordering::Release);
    });
    Picture {
        from: From::Gpu {
            device: device.clone(),
            buffer,
            state,
        },
        size,
        areas,
        is_hdr,
        taken,
    }
}

/// For a pixel
fn bytes(is_hdr: bool) -> usize {
    if is_hdr { 8 } else { 4 }
}

/// From one row of an area to the next, in bytes
fn row(area: &URect, is_hdr: bool) -> usize {
    (area.width() as usize * bytes(is_hdr)).next_multiple_of(ROW)
}

fn length_of(area: &URect, is_hdr: bool) -> usize {
    row(area, is_hdr) * area.height() as usize
}

// -- The thread ----------------------------------------------------------------------

/// How often to look whether the GPU is done, and for how long at most
const WAIT: Duration = Duration::from_millis(1);
const PATIENCE: Duration = Duration::from_secs(5);

fn start(shared: Arc<Mutex<Shared>>) -> Option<Sender<Work>> {
    let (sender, work) = channel::<Work>();
    let run = move || {
        let mut memory: HashMap<Entity, Memory> = HashMap::new();
        let mut gone: HashSet<Entity> = HashSet::new();
        for work in work {
            let mut picture = match work {
                // The renderer still had it.
                Work::Picture(picture) if gone.contains(&picture.taken.entity) => continue,
                Work::Picture(picture) => picture,
                Work::Forget(entity) => {
                    gone.insert(entity);
                    memory.remove(&entity);
                    lock(&shared).sent.retain(|_, e| *e != entity);
                    continue;
                }
            };
            let entity = picture.taken.entity;
            let began = Instant::now();
            let mut copied = Duration::ZERO;
            let result = pixels(&mut picture).and_then(|parts| {
                copied = began.elapsed();
                let memory = memory.entry(entity).or_default();
                memory.update(parts, picture.taken.size)
            });
            debug!(
                "{} pixels of {} came after {copied:?}, and were written after {:?}",
                picture
                    .areas
                    .iter()
                    .map(|a| a.size().element_product())
                    .sum::<u32>(),
                picture.size,
                began.elapsed()
            );
            let has_failed = result.is_err();
            let damage = result.unwrap_or_else(|e| {
                warn!("can't copy a screen: {e}");
                Vec::new()
            });
            match memory.get(&entity) {
                Some(memory) if !damage.is_empty() => {
                    tell(&shared, &picture.taken, memory, &damage);
                }
                _ => lock(&shared).done.push((entity, has_failed)),
            }
            if let Some(waker) = &picture.taken.waker {
                waker.wake();
            }
        }
    };
    let thread = std::thread::Builder::new().name("screens".into());
    match thread.spawn(run) {
        Ok(_) => Some(sender),
        Err(e) => {
            warn!("can't start a thread: {e}");
            None
        }
    }
}

fn tell(shared: &Mutex<Shared>, taken: &Taken, memory: &Memory, damage: &[URect]) {
    let Some(file) = &memory.file else {
        return;
    };
    let seq = {
        let mut shared = lock(shared);
        let seq = shared.next;
        shared.next += 1;
        // The answer may be there before this goes on.
        shared.sent.insert(seq, taken.entity);
        seq
    };
    let size = memory.size;
    let rects: Vec<String> = damage
        .iter()
        .map(|r| format!("{} {} {} {}", r.min.x, r.min.y, r.width(), r.height()))
        .collect();
    let props = [
        Prop::val("path", byo::memory::path_of(file)),
        Prop::val("width", size.x.to_string()),
        Prop::val("height", size.y.to_string()),
        Prop::val("stride", (size.x * 4).to_string()),
        Prop::val(
            "format",
            if taken.has_alpha {
                "argb8888"
            } else {
                "xrgb8888"
            },
        ),
        Prop::val("scale", taken.scale.to_string()),
        Prop::val("damage", rects.join(", ")),
    ];
    (taken.emitter).frame(|em| em.event("frame", seq, &taken.id, &props));
}

/// What the GPU has copied into memory, as pixels for each area
fn read_back(
    picture: &Picture,
    device: &RenderDevice,
    buffer: &Buffer,
    state: &AtomicU8,
) -> io::Result<Vec<(URect, Vec<u8>)>> {
    let since = Instant::now();
    while state.load(Ordering::Acquire) == 0 {
        if since.elapsed() > PATIENCE {
            return Err(io::Error::other("the GPU doesn't answer"));
        }
        // Waiting for the GPU with a timeout can fail an assertion in wgpu.
        let _ = device.poll(PollType::Poll);
        std::thread::sleep(WAIT);
    }
    if state.load(Ordering::Acquire) != 1 {
        return Err(io::Error::other("the GPU has no memory for it"));
    }
    let mapped = buffer.slice(..).get_mapped_range();
    let mapped = mapped.map_err(|e| io::Error::other(format!("{e:?}")))?;
    let mut all = Vec::with_capacity(picture.areas.len());
    let mut offset = 0;
    for area in &picture.areas {
        let width = area.width() as usize * bytes(picture.is_hdr);
        let length = length_of(area, picture.is_hdr);
        let mut data = Vec::with_capacity(width * area.height() as usize);
        for row in mapped[offset..offset + length].chunks_exact(row(area, picture.is_hdr)) {
            data.extend_from_slice(&row[..width]);
        }
        offset += length;
        all.push((*area, data));
    }
    drop(mapped);
    buffer.unmap();
    Ok(all)
}

/// What was copied, with all that belongs to it: where each part is on the screen, and its pixels
fn pixels(picture: &mut Picture) -> io::Result<Vec<(URect, Vec<u8>)>> {
    let mut all = match &mut picture.from {
        From::Memory(data) => {
            let data = std::mem::take(data);
            picture.areas.iter().copied().zip(data).collect()
        }
        From::Gpu { .. } => Vec::new(),
    };
    if let From::Gpu {
        device,
        buffer,
        state,
    } = &picture.from
    {
        all = read_back(picture, device, buffer, state)?;
    }
    let taken = &picture.taken;
    for (area, data) in &mut all {
        if picture.is_hdr {
            *data = to_sdr(data);
        }
        if taken.has_alpha {
            premultiply(data);
        }
        for pixel in data.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            if !taken.has_alpha {
                pixel[3] = 255;
            }
        }
        if area.size() != picture.size {
            continue;
        }
        // The rest is only for whole ones, see `can_be_part`.
        crate::capture::hide(data, picture.size, Vec2::ZERO, &taken.secrets);
        *data = reduce(std::mem::take(data), picture.size, taken.size);
        if let Some((at, pointer)) = &taken.pointer {
            pointer.draw(data, taken.size, UVec2::ZERO, *at);
        }
        *area = URect::from_corners(UVec2::ZERO, taken.size);
    }
    Ok(all)
}

/// Multiply colors by alpha, as others expect it.
fn premultiply(data: &mut [u8]) {
    for pixel in data.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        if alpha < 255 {
            for color in &mut pixel[..3] {
                *color = ((u16::from(*color) * alpha + 127) / 255) as u8;
            }
        }
    }
}

/// Which old values become each new one, and how much of them
fn weights(from: u32, to: u32) -> Vec<Vec<(usize, f32)>> {
    let ratio = from as f32 / to as f32;
    let part = |i: u32| -> Vec<(usize, f32)> {
        let (least, most) = (i as f32 * ratio, (i + 1) as f32 * ratio);
        let all = least.floor() as u32..(most.ceil() as u32).min(from);
        all.map(|old| {
            let part = most.min(old as f32 + 1.0) - least.max(old as f32);
            (old as usize, part.max(0.0) / ratio)
        })
        .collect()
    };
    (0..to).map(part).collect()
}

/// Make each pixel the average of those that it covers, as `reduce.wgsl` does it on a window.
fn reduce(data: Vec<u8>, from: UVec2, to: UVec2) -> Vec<u8> {
    if from == to {
        return data;
    }
    let to = to.max(UVec2::ONE);
    let light: Vec<f32> = (0..=255_u8)
        .map(|n| Srgba::gamma_function(f32::from(n) / 255.0))
        .collect();
    // Finer than anyone can see, and much faster than to calculate each
    const STEPS: usize = 4096;
    let shade: Vec<u8> = (0..=STEPS)
        .map(|n| (Srgba::gamma_function_inverse(n as f32 / STEPS as f32) * 255.0).round() as u8)
        .collect();
    let columns = weights(from.x, to.x);
    let mut out = Vec::with_capacity((to.x * to.y) as usize * 4);
    let mut row = vec![0.0_f32; to.x as usize * 3];
    for rows in weights(from.y, to.y) {
        row.fill(0.0);
        for (y, height) in rows {
            let old = &data[y * from.x as usize * 4..][..from.x as usize * 4];
            for (new, parts) in row.as_chunks_mut::<3>().0.iter_mut().zip(&columns) {
                for (x, width) in parts {
                    for (new, old) in new.iter_mut().zip(&old[x * 4..x * 4 + 3]) {
                        *new += light[usize::from(*old)] * width * height;
                    }
                }
            }
        }
        for pixel in row.as_chunks::<3>().0 {
            let shade = |v: f32| shade[((v * STEPS as f32).round() as usize).min(STEPS)];
            out.extend([shade(pixel[0]), shade(pixel[1]), shade(pixel[2]), 255]);
        }
    }
    out
}

/// What a program can read, and the same here, to compare the next one with
#[derive(Default)]
struct Memory {
    file: Option<File>,
    data: Vec<u8>,
    size: UVec2,
}

impl Memory {
    /// Write what has changed, and say where that is. Another size gets other memory, and needs all of it.
    fn update(&mut self, parts: Vec<(URect, Vec<u8>)>, size: UVec2) -> io::Result<Vec<URect>> {
        let all = URect::from_corners(UVec2::ZERO, size);
        let mut damage = Vec::new();
        for (area, data) in parts {
            if self.file.is_some() && self.size == size {
                let changed = changes(&self.data, size, &data, area);
                for rect in &changed {
                    let length = rect.width() as usize * 4;
                    for y in rect.min.y..rect.max.y {
                        let from = at(rect.min.x - area.min.x, y - area.min.y, area.width());
                        let to = at(rect.min.x, y, size.x);
                        self.data[to..to + length].copy_from_slice(&data[from..from + length]);
                    }
                }
                damage.extend(changed);
            } else if area == all {
                self.file = None;
                self.file = Some(byo::memory::anonymous()?);
                (self.data, self.size) = (data, size);
                damage.push(all);
            } else {
                return Err(io::Error::other("only a part is there"));
            }
        }
        let Some(file) = &mut self.file else {
            return Ok(Vec::new());
        };
        // Whole rows, so that there are only a few writes
        let mut rows: Vec<(u32, u32)> = damage.iter().map(|r| (r.min.y, r.max.y)).collect();
        rows.sort_unstable();
        let mut done = 0;
        for (from, to) in rows {
            let from = from.max(done);
            if from >= to {
                continue;
            }
            let (from, end) = (at(0, from, size.x), at(0, to, size.x));
            file.seek(SeekFrom::Start(from as u64))?;
            file.write_all(&self.data[from..end])?;
            done = to;
        }
        Ok(damage)
    }
}

/// Where a pixel is in memory that is so wide
fn at(x: u32, y: u32, width: u32) -> usize {
    (y as usize * width as usize + x as usize) * 4
}

/// The size of the tiles that are compared
const TILE: u32 = 64;

/// Where an area of a picture is another one now, in rectangles that don't overlap
fn changes(old: &[u8], size: UVec2, new: &[u8], area: URect) -> Vec<URect> {
    let mut found: Vec<URect> = Vec::new();
    // Those that end where the next tiles begin
    let mut open: Vec<usize> = Vec::new();
    for top in (area.min.y..area.max.y).step_by(TILE as usize) {
        let bottom = (top + TILE).min(area.max.y);
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for left in (area.min.x..area.max.x).step_by(TILE as usize) {
            let right = (left + TILE).min(area.max.x);
            let length = (right - left) as usize * 4;
            let is_other = (top..bottom).any(|y| {
                let before = at(left, y, size.x);
                let now = at(left - area.min.x, y - area.min.y, area.width());
                old[before..before + length] != new[now..now + length]
            });
            match runs.last_mut() {
                _ if !is_other => {}
                Some((_, end)) if *end == left => *end = right,
                _ => runs.push((left, right)),
            }
        }
        let mut next = Vec::new();
        for (left, right) in runs {
            let above = open
                .iter()
                .copied()
                .find(|i| (found[*i].min.x, found[*i].max.x) == (left, right));
            let index = above.unwrap_or_else(|| {
                found.push(URect::new(left, top, right, bottom));
                found.len() - 1
            });
            found[index].max.y = bottom;
            next.push(index);
        }
        open = next;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_has_changed() {
        let size = UVec2::new(200, 150);
        let old = vec![7; (size.x * size.y) as usize * 4];
        let mut new = old.clone();
        let all = URect::from_corners(UVec2::ZERO, size);
        assert!(changes(&old, size, &new, all).is_empty());
        let mut change = |x: u32, y: u32| new[((y * size.x + x) * 4) as usize] = 8;
        // Two tiles next to each other, the same ones below them, and the last one
        for (x, y) in [(63, 0), (64, 63), (0, 64), (100, 100), (199, 149)] {
            change(x, y);
        }
        let found = changes(&old, size, &new, all);
        assert_eq!(
            found,
            [URect::new(0, 0, 128, 128), URect::new(192, 128, 200, 150)]
        );
        // Only a part of the new one is there.
        let area = URect::new(90, 90, 110, 120);
        let part: Vec<u8> = (area.min.y..area.max.y)
            .flat_map(|y| new[at(90, y, 200)..at(110, y, 200)].to_vec())
            .collect();
        assert_eq!(changes(&old, size, &part, area), [area]);
        let mut memory = Memory::default();
        memory.update(vec![(all, old.clone())], size).unwrap();
        assert_eq!(memory.update(vec![(area, part)], size).unwrap(), [area]);
        let is_new = |x, y| memory.data[at(x, y, 200)] == 8;
        assert!(is_new(100, 100) && !is_new(63, 0));
        assert!(memory.update(vec![(area, vec![])], UVec2::ONE).is_err());
    }

    #[test]
    fn what_is_drawn_adds_up() {
        let mut seen = Seen {
            image: AssetId::default(),
            part: URect::new(100, 0, 300, 200),
            drawn: Some(Vec::new()),
        };
        seen.add(Some(&[
            URect::new(0, 0, 50, 50),
            URect::new(90, 10, 120, 20),
        ]));
        assert_eq!(seen.drawn, Some(vec![URect::new(0, 10, 20, 20)]));
        seen.add(Some(&[
            URect::new(110, 15, 130, 40),
            URect::new(200, 50, 210, 60),
        ]));
        let two = [URect::new(0, 10, 30, 40), URect::new(100, 50, 110, 60)];
        assert_eq!(seen.drawn, Some(two.to_vec()));
        for x in 0..20 {
            seen.add(Some(&[URect::new(100 + x * 10, 190, 105 + x * 10, 200)]));
        }
        let drawn = seen.drawn.clone().unwrap();
        assert!(drawn.len() <= MOST_PARTS, "{drawn:?}");
        for (i, a) in drawn.iter().enumerate() {
            assert!(drawn[..i].iter().all(|b| a.intersect(*b).is_empty()));
        }
        seen.add(None);
        seen.add(Some(&[]));
        assert_eq!(seen.drawn, None, "all of it");
    }

    #[test]
    fn memory_has_the_last_picture() {
        use std::io::Read as _;
        let size = UVec2::new(2, 2);
        let mut memory = Memory::default();
        let read = |memory: &Memory| {
            let mut file = File::open(byo::memory::path_of(memory.file.as_ref().unwrap())).unwrap();
            let mut data = Vec::new();
            file.read_to_end(&mut data).unwrap();
            data
        };
        let all = URect::new(0, 0, 2, 2);
        assert_eq!(
            memory.update(vec![(all, vec![1; 16])], size).unwrap(),
            [all]
        );
        assert_eq!(read(&memory), [1; 16]);
        assert!(
            memory
                .update(vec![(all, vec![1; 16])], size)
                .unwrap()
                .is_empty()
        );
        let mut new = vec![1; 16];
        new[9] = 2;
        assert_eq!(
            memory.update(vec![(all, new.clone())], size).unwrap(),
            [all]
        );
        assert_eq!(read(&memory), new);
        let other = UVec2::new(1, 2);
        let all = URect::new(0, 0, 1, 2);
        assert_eq!(
            memory.update(vec![(all, vec![3; 8])], other).unwrap(),
            [all]
        );
        assert_eq!(read(&memory), [3; 8]);
    }

    #[test]
    fn colors_are_multiplied_by_alpha() {
        let mut data = vec![200, 100, 0, 255, 200, 100, 0, 128, 200, 100, 9, 0];
        premultiply(&mut data);
        assert_eq!(data, [200, 100, 0, 255, 100, 50, 0, 128, 0, 0, 0, 0]);
    }

    #[test]
    fn smaller_pictures_are_averages() {
        let size = UVec2::new(4, 2);
        let mut data = vec![255; 32];
        assert_eq!(reduce(data.clone(), size, size), data);
        assert_eq!(
            reduce(data.clone(), size, UVec2::new(3, 1)),
            [255; 12],
            "nothing gets lost at the edges"
        );
        // Half of the light of white is brighter than half of its number.
        data[0..4].copy_from_slice(&[0, 0, 0, 255]);
        data[20..24].copy_from_slice(&[0, 0, 0, 255]);
        let half = reduce(data, size, UVec2::new(2, 1));
        assert_eq!(half, [188, 188, 188, 255, 255, 255, 255, 255]);
    }
}
