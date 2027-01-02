//! What pictures of the screen need besides what is on it: windows without what is around them,
//! nothing of any password, and a sign for everyone while someone records it. See `CAPTURE.md`.
//!
//! [`crate::screenshot`] asks the renderer for the pixels. What is done with them here runs in a
//! thread, so that nothing on the screen has to wait for it.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Write as _};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bevy::camera::RenderTarget;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui::{CalculatedClip, ComputedStackIndex, UiGlobalTransform};
use bevy::window::RequestRedraw;
use byo::Prop;
use wgpu_types::TextureFormat;

use crate::gpu::Screenshot;
use crate::id_map::IdMap;
use crate::io::StdoutEmitter;
use crate::pointer::Pointer;
use crate::props::view::ViewProps;
use crate::render::group::{DropShadow, Effects, Group, GroupOrigin, aabb, clipped};
use crate::render::layer::MAX_TEXTURE_SIZE;
use crate::render::skip::Drawn;
use crate::scale::Scale;
use crate::screenshot::Parts;

/// How far around a window its shadow can be seen, in logical pixels
const AROUND: f32 = 240.0;

/// How many pictures can still be read.
const KEPT: usize = 4;

// -- Windows alone -------------------------------------------------------------------

/// On what is drawn into a texture of its own for a moment, so that there is a picture of only
/// that. It gets a [`Group`], as if it had an effect.
#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct Alone;

/// Those who want such pictures. One gets them after the other.
#[derive(Resource, Default)]
pub struct AloneRequests(pub VecDeque<AloneRequest>);

pub struct AloneRequest {
    pub target: String,
    pub seq: u64,
    /// Without the shadow
    pub is_bare: bool,
    /// Views that are black in it
    pub without: Vec<String>,
    pub step: Step,
}

/// It takes three frames, so that what is on the screen looks the same in all of them.
#[derive(Clone, Copy, PartialEq)]
pub enum Step {
    New,
    /// It will have a texture in the next frame.
    Marked,
    /// It has one, but nothing may be in it. That was the time of the last frame.
    HasTexture(u64),
}

/// What of something that is drawn alone goes into its texture. Its content can be much larger.
pub fn reach(drawn: Rect, node: Rect, scale: f32) -> Rect {
    let rect = drawn.intersect(node.inflate(AROUND * scale));
    let most = Vec2::splat(MAX_TEXTURE_SIZE as f32);
    Rect::from_corners(rect.min, rect.max.min(rect.min + most))
}

/// How a window looks that is alone in a picture
#[derive(Clone, Copy)]
pub struct Frame {
    /// Without its shadow, in physical pixels of the screen
    pub node: Rect,
    /// Top left, top right, bottom right, bottom left.
    pub radius: [f32; 4],
    /// One that isn't in the texture yet
    pub shadow: Option<DropShadow>,
    pub is_bare: bool,
}

type AloneNode = (
    &'static ComputedNode,
    &'static UiGlobalTransform,
    &'static InheritedVisibility,
    &'static Effects,
    Option<&'static Group>,
    Has<Alone>,
);

/// PostUpdate system: pictures of windows alone. This runs after groups have their places.
#[allow(clippy::too_many_arguments)]
pub fn take_alone(
    mut commands: Commands,
    mut requests: ResMut<AloneRequests>,
    ids: Res<IdMap>,
    nodes: Query<AloneNode>,
    cameras: Query<(&GroupOrigin, &RenderTarget)>,
    display: Res<Scale>,
    secrets: Secrets,
    drawn: Res<Drawn>,
    locked: Option<Res<crate::locked::Locked>>,
    mut redraw: MessageWriter<RequestRedraw>,
    emitter: Res<StdoutEmitter>,
) {
    let Some(request) = requests.0.front_mut() else {
        return;
    };
    redraw.write(RequestRedraw);
    let entity = ids.get_entity(&request.target);
    let found = entity.and_then(|e| Some((e, nodes.get(e).ok()?)));
    let found = found.filter(|(_, (node, _, visible, ..))| !node.is_empty() && visible.get());
    let error = match (&locked, found) {
        (Some(_), _) => Some("locked"),
        (_, None) => Some("not-found"),
        _ => None,
    };
    let (Some((entity, (node, transform, _, effects, group, is_marked))), None) = (found, error)
    else {
        let (seq, error) = (request.seq, error.unwrap_or("not-found"));
        emitter.frame(|em| byo::byo_write!(em, .screenshot {seq} error={error}));
        if let Some(entity) = entity {
            commands.entity(entity).remove::<Alone>();
        }
        requests.0.pop_front();
        return;
    };
    let group = match (request.step, group) {
        (Step::New, _) => {
            commands.entity(entity).insert(Alone);
            request.step = Step::Marked;
            return;
        }
        (Step::Marked, Some(_)) => {
            request.step = Step::HasTexture(drawn.last);
            return;
        }
        // It was made again, so this begins from the start.
        (Step::Marked | Step::HasTexture(_), None) if !is_marked => {
            request.step = Step::New;
            return;
        }
        (Step::Marked | Step::HasTexture(_), None) => return,
        (Step::HasTexture(since), Some(_)) if drawn.last <= since => return,
        (Step::HasTexture(_), Some(group)) => group,
    };
    let Ok((origin, target)) = cameras.get(group.camera) else {
        request.step = Step::New;
        return;
    };
    let radius = node.border_radius;
    let frame = Frame {
        node: aabb(transform, node.size() / 2.0),
        radius: [
            radius.top_left.x,
            radius.top_right.x,
            radius.bottom_right.x,
            radius.bottom_left.x,
        ],
        // The light around it belongs to the screen.
        shadow: effects.drop_shadow.filter(|s| s.glow <= 0.0),
        is_bare: request.is_bare,
    };
    let hidden: Vec<Entity> = { request.without.iter() }
        .filter_map(|id| ids.get_entity(id))
        .collect();
    let part = Part {
        seq: request.seq,
        area: Rect::new(0.0, 0.0, 1e6, 1e6),
        has_pointer: false,
        secrets: secrets.rects_with(Some(entity), &hidden),
        alone: Some(frame),
        spot: None,
    };
    let parts = Parts::new(vec![part], None, origin.0, display.drawn);
    commands
        // That of the camera, as Bevy only takes a picture of what has the same handle and scale. Otherwise, it is empty.
        .spawn((Screenshot(target.clone()), parts))
        .observe(crate::screenshot::answer);
    // It has its texture until the next frame.
    commands.entity(entity).remove::<Alone>();
    requests.0.pop_front();
}

// -- Passwords -----------------------------------------------------------------------

/// Finds what no picture may show: fields for passwords.
#[derive(SystemParam)]
pub struct Secrets<'w, 's> {
    fields: Query<'w, 's, (Entity, &'static ViewProps)>,
    #[allow(clippy::type_complexity)]
    nodes: Query<
        'w,
        's,
        (
            Entity,
            &'static ComputedNode,
            &'static UiGlobalTransform,
            &'static InheritedVisibility,
            &'static ComputedStackIndex,
            Option<&'static CalculatedClip>,
            Option<&'static BackgroundColor>,
        ),
    >,
    parents: Query<'w, 's, &'static ChildOf>,
    effects: Query<'w, 's, &'static Effects>,
}

impl Secrets<'_, '_> {
    /// Where such fields can be seen, in the pixels that are drawn. If the picture is only of
    /// what is `inside` something, others aren't in front of them.
    pub fn rects(&self, inside: Option<Entity>) -> Vec<Rect> {
        self.rects_with(inside, &[])
    }

    /// The same, with more that the picture shouldn't show
    pub fn rects_with(&self, inside: Option<Entity>, hidden: &[Entity]) -> Vec<Rect> {
        let mut found = Vec::new();
        for (entity, props) in &self.fields {
            let is_secret = props.input_purpose.as_deref() == Some("password");
            if !(is_secret || hidden.contains(&entity))
                || inside.is_some_and(|i| !self.is_in(entity, i))
            {
                continue;
            }
            let Ok((_, node, transform, visible, index, clip, _)) = self.nodes.get(entity) else {
                continue;
            };
            let rect = clipped(aabb(transform, node.size() / 2.0), clip);
            if !visible.get() || rect.is_empty() {
                continue;
            }
            let covers = self.nodes.iter().filter_map(|other| {
                let (other, node, transform, visible, above, clip, color) = other;
                let is_solid = visible.get() && color.is_some_and(|c| c.0.alpha() >= 1.0);
                if !is_solid || above.0 <= index.0 || node.is_empty() {
                    return None;
                }
                let cover = clipped(solid(node, transform)?, clip);
                let is_near = !cover.intersect(rect).is_empty();
                let counts = is_near
                    && !self.is_in(other, entity)
                    && inside.is_none_or(|i| self.is_in(other, i))
                    && self.is_opaque(other);
                counts.then_some(cover)
            });
            found.extend(uncovered(rect, covers));
        }
        found
    }

    fn is_in(&self, entity: Entity, outer: Entity) -> bool {
        entity == outer || self.parents.iter_ancestors(entity).any(|e| e == outer)
    }

    /// Whether nothing makes it transparent that it is in
    fn is_opaque(&self, entity: Entity) -> bool {
        let mut path = std::iter::once(entity).chain(self.parents.iter_ancestors(entity));
        path.all(|e| {
            let effects = self.effects.get(e).ok();
            effects.is_none_or(|e| e.opacity >= 1.0 && e.emerge >= 1.0 && e.curl.is_none())
        })
    }
}

/// The part of a node that hides all that is behind it: without what its round corners leave out.
fn solid(node: &ComputedNode, transform: &UiGlobalTransform) -> Option<Rect> {
    let m = transform.affine().matrix2;
    if m.x_axis.y.abs() > 1e-3 || m.y_axis.x.abs() > 1e-3 {
        return None;
    }
    let r = node.border_radius;
    let corners = [r.top_left, r.top_right, r.bottom_right, r.bottom_left];
    let radius = corners
        .iter()
        .fold(0.0, |most: f32, c| most.max(c.x).max(c.y));
    // A square that touches the circle in its corners is that much smaller.
    let rect = aabb(transform, node.size() / 2.0).inflate(-radius * m.x_axis.x.abs() * 0.3);
    (!rect.is_empty()).then_some(rect)
}

/// What is left of a rectangle that others are in front of
pub fn uncovered(rect: Rect, covers: impl Iterator<Item = Rect>) -> Vec<Rect> {
    let mut left = vec![rect];
    for cover in covers {
        left = left.into_iter().flat_map(|r| without(r, cover)).collect();
        if left.is_empty() {
            break;
        }
    }
    left
}

fn without(rect: Rect, cover: Rect) -> Vec<Rect> {
    let cut = rect.intersect(cover);
    if cut.is_empty() {
        return vec![rect];
    }
    let around = [
        Rect::new(rect.min.x, rect.min.y, rect.max.x, cut.min.y),
        Rect::new(rect.min.x, cut.max.y, rect.max.x, rect.max.y),
        Rect::new(rect.min.x, cut.min.y, cut.min.x, cut.max.y),
        Rect::new(cut.max.x, cut.min.y, rect.max.x, cut.max.y),
    ];
    around.into_iter().filter(|r| !r.is_empty()).collect()
}

// -- The sign ------------------------------------------------------------------------

/// Without anything new for this long, a recording is over.
const OVER: Duration = Duration::from_secs(3);

/// So many pictures within this time are a recording, too, even if nobody says so.
const MANY: usize = 5;
const SHORT: Duration = Duration::from_secs(2);

/// Tells everyone while someone records the screen: with an object of the type
/// `screen-recording`, whoever it is that does it.
#[derive(Resource, Clone, Default)]
pub struct Recording(Arc<Mutex<Watch>>);

#[derive(Default)]
struct Watch {
    is_shown: bool,
    /// Someone waits for something new on the screen.
    is_waiting: bool,
    last: Option<Instant>,
    /// When the last pictures were asked for
    recent: VecDeque<Instant>,
}

impl Watch {
    /// Returns whether this is a recording.
    fn note(&mut self, now: Instant, taken: usize, has_since: bool, is_waiting: bool) -> bool {
        self.is_waiting = is_waiting;
        self.recent
            .extend(std::iter::repeat_n(now, taken.min(MANY)));
        while self.recent.front().is_some_and(|at| now - *at > SHORT) || self.recent.len() > MANY {
            self.recent.pop_front();
        }
        let is_recording = has_since || is_waiting || self.recent.len() >= MANY;
        if is_recording {
            self.last = Some(now);
        }
        is_recording
    }

    fn is_over(&self, now: Instant) -> bool {
        !self.is_waiting && self.last.is_none_or(|last| now - last > OVER)
    }
}

impl Recording {
    fn lock(&self) -> std::sync::MutexGuard<'_, Watch> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// So many pictures are taken now, some for someone who has the one before, and whether others
    /// still wait.
    pub fn note(&self, taken: usize, has_since: bool, is_waiting: bool, emitter: &StdoutEmitter) {
        let mut watch = self.lock();
        if taken == 0 && !is_waiting && !watch.is_waiting {
            return;
        }
        let is_new = watch.note(Instant::now(), taken, has_since, is_waiting) && !watch.is_shown;
        if !is_new {
            return;
        }
        watch.is_shown = true;
        // While it is locked, so that the end of the last one doesn't come after it
        emitter.frame(|em| byo::byo_write!(em, +screen-recording recording));
        drop(watch);
        let (this, emitter) = (self.clone(), emitter.clone());
        // Nothing else may happen on the screen when it is over.
        let wait = move || {
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let mut watch = this.lock();
                if watch.is_over(Instant::now()) {
                    watch.is_shown = false;
                    emitter.frame(|em| byo::byo_write!(em, -screen-recording recording));
                    break;
                }
            }
        };
        let thread = std::thread::Builder::new().name("recording".into());
        if let Err(e) = thread.spawn(wait) {
            // It stays then, which is better than none.
            warn!("can't start a thread: {e}");
        }
    }
}

// -- Pixels --------------------------------------------------------------------------

/// Who gets which part of a picture.
pub struct Part {
    pub seq: u64,
    /// In physical pixels of the picture
    pub area: Rect,
    pub has_pointer: bool,
    /// In physical pixels of the screen
    pub secrets: Vec<Rect>,
    pub alone: Option<Frame>,
    /// The pixel of the screen that it is around
    pub spot: Option<IVec2>,
}

/// A picture that the renderer is done with, and what to do with it
pub struct Job {
    pub data: Vec<u8>,
    pub size: UVec2,
    pub format: TextureFormat,
    pub parts: Vec<Part>,
    /// Where it is, and what it looks like.
    pub pointer: Option<(IVec2, Arc<Pointer>)>,
    /// Where the picture is on the screen
    pub origin: Vec2,
    pub scale: f32,
    pub time: u64,
    pub emitter: StdoutEmitter,
}

/// The thread that turns them into what others can read.
#[derive(Resource)]
pub struct Worker(Sender<Job>);

impl Default for Worker {
    fn default() -> Self {
        let (sender, jobs) = channel::<Job>();
        let work = move || {
            // The memory of the last pictures. Whoever has opened one can keep it for longer.
            let mut kept: VecDeque<Vec<File>> = VecDeque::new();
            for job in jobs {
                kept.push_back(finish(&job));
                while kept.len() > KEPT {
                    kept.pop_front();
                }
            }
        };
        let thread = std::thread::Builder::new().name("screenshots".into());
        if let Err(e) = thread.spawn(work) {
            warn!("can't start a thread: {e}");
        }
        Self(sender)
    }
}

impl Worker {
    pub fn send(&self, job: Job) {
        if self.0.send(job).is_err() {
            warn!("nobody is there to finish a screenshot");
        }
    }
}

fn finish(job: &Job) -> Vec<File> {
    let mut files = Vec::new();
    for part in &job.parts {
        let seq = part.seq;
        let shared = picture_of(job, part).and_then(|(data, size)| Ok((share(&data)?, size)));
        let (file, size) = match shared {
            Ok(shared) => shared,
            Err(e) => {
                let e = e.to_string();
                (job.emitter).frame(|em| byo::byo_write!(em, .screenshot {seq} error={e}));
                continue;
            }
        };
        let path = byo::memory::path_of(&file);
        let format = match part.alone {
            Some(_) => "argb8888",
            None => "xrgb8888",
        };
        let [width, height, stride] = [size.x, size.y, size.x * 4].map(|n| n.to_string());
        let (scale, time) = (job.scale.to_string(), job.time.to_string());
        job.emitter.frame(|em| match part.spot {
            Some(spot) => {
                let (x, y) = (spot.x.to_string(), spot.y.to_string());
                byo::byo_write!(em, .screenshot {seq} path={path} width={width} height={height}
                    stride={stride} format={format} scale={scale} time={time} x={x} y={y})
            }
            None => byo::byo_write!(em, .screenshot {seq} path={path} width={width} height={height}
                stride={stride} format={format} scale={scale} time={time}),
        });
        files.push(file);
    }
    files
}

fn share(data: &[u8]) -> io::Result<File> {
    let mut file = byo::memory::anonymous()?;
    file.write_all(data)?;
    Ok(file)
}

fn picture_of(job: &Job, part: &Part) -> io::Result<(Vec<u8>, UVec2)> {
    let area = part
        .area
        .intersect(Rect::from_corners(Vec2::ZERO, job.size.as_vec2()));
    let area = area.as_urect();
    if area.is_empty() {
        return Err(io::Error::other("the area is empty"));
    }
    let mut data = pixels(job, area, part.alone.is_some())?;
    let mut size = area.size();
    let origin = job.origin + area.min.as_vec2();
    hide(&mut data, size, origin, &part.secrets);
    if let (Some((at, pointer)), true) = (&job.pointer, part.has_pointer) {
        pointer.draw(&mut data, size, area.min, *at);
    }
    if let Some(frame) = part.alone {
        premultiply(&mut data);
        let corners = [frame.node.min, frame.node.max].map(|c| (c - origin).round());
        let node = Rect::from_corners(corners[0], corners[1]);
        match (frame.is_bare, frame.shadow) {
            // It has any shape, and nothing around it.
            (true, Some(_)) => {}
            (true, None) => {
                (data, size) = cut(&data, size, node.as_irect());
                round(&mut data, size, frame.radius);
            }
            (false, Some(shadow)) => (data, size) = with_shadow(&data, size, shadow, job.scale),
            (false, None) => {}
        }
        (data, size) = trim(data, size);
    }
    Ok((data, size))
}

fn pixels_of(size: UVec2) -> usize {
    size.x as usize * size.y as usize
}

/// A part of a picture, as blue, green, red and alpha, or 255 if there is none
fn pixels(job: &Job, part: URect, has_alpha: bool) -> io::Result<Vec<u8>> {
    let is_bgra = match job.format {
        TextureFormat::Bgra8Unorm | TextureFormat::Bgra8UnormSrgb => true,
        TextureFormat::Rgba8Unorm | TextureFormat::Rgba8UnormSrgb => false,
        TextureFormat::Rgba16Float if job.data.len() == pixels_of(job.size) * 8 => false,
        format => {
            let error = format!("the screen has the format {format:?}");
            return Err(io::Error::other(error));
        }
    };
    let is_hdr = job.format == TextureFormat::Rgba16Float;
    let bytes = if is_hdr { 8 } else { 4 };
    let row = job.size.x as usize * bytes;
    let (from, to) = (part.min.x as usize * bytes, part.max.x as usize * bytes);
    let rows = job.data.chunks_exact(row);
    let rows = rows.skip(part.min.y as usize).take(part.height() as usize);
    let mut data = Vec::with_capacity(pixels_of(part.size()) * bytes);
    rows.for_each(|row| data.extend_from_slice(&row[from..to]));
    if is_hdr {
        data = crate::hdr::color::to_sdr(&data);
    }
    for pixel in data.as_chunks_mut::<4>().0 {
        if !is_bgra {
            pixel.swap(0, 2);
        }
        if !has_alpha {
            pixel[3] = 255;
        }
    }
    Ok(data)
}

/// Make these parts black. `origin` is where the picture is on the screen.
pub fn hide(data: &mut [u8], size: UVec2, origin: Vec2, rects: &[Rect]) {
    let all = Rect::from_corners(Vec2::ZERO, size.as_vec2());
    for rect in rects {
        let rect = Rect::from_corners((rect.min - origin).floor(), (rect.max - origin).ceil());
        let rect = rect.intersect(all).as_urect();
        for y in rect.min.y..rect.max.y {
            let row = (y * size.x) as usize;
            let row = &mut data[(row + rect.min.x as usize) * 4..(row + rect.max.x as usize) * 4];
            row.as_chunks_mut::<4>().0.fill([0, 0, 0, 255]);
        }
    }
}

/// The renderer has multiplied by alpha what light there is, but others do that with the numbers
/// that stand for it.
fn premultiply(data: &mut [u8]) {
    let light: Vec<f32> = (0..=255_u8)
        .map(|n| Srgba::gamma_function(f32::from(n) / 255.0))
        .collect();
    for pixel in data.as_chunks_mut::<4>().0 {
        let alpha = f32::from(pixel[3]) / 255.0;
        if pixel[3] == 255 {
            continue;
        }
        for color in &mut pixel[..3] {
            if *color > 0 && alpha > 0.0 {
                let light = (light[usize::from(*color)] / alpha).min(1.0);
                *color = (Srgba::gamma_function_inverse(light) * alpha * 255.0).round() as u8;
            }
        }
        if pixel[3] == 0 {
            *pixel = [0; 4];
        }
    }
}

/// A part of a picture. What is outside of it is transparent.
fn cut(data: &[u8], size: UVec2, to: IRect) -> (Vec<u8>, UVec2) {
    let new = to.size().max(IVec2::ONE).as_uvec2();
    let mut out = vec![0; (new.x * new.y) as usize * 4];
    let from = to.min.max(IVec2::ZERO);
    let until = to.max.min(size.as_ivec2());
    let width = (until.x - from.x).max(0) as usize * 4;
    for y in from.y..until.y {
        let old = (y as usize * size.x as usize + from.x as usize) * 4;
        let at = (y - to.min.y) as usize * new.x as usize + (from.x - to.min.x) as usize;
        if width > 0 {
            out[at * 4..][..width].copy_from_slice(&data[old..][..width]);
        }
    }
    (out, new)
}

/// Make the corners transparent: top left, top right, bottom right, bottom left.
fn round(data: &mut [u8], size: UVec2, radius: [f32; 4]) {
    let (width, height) = (size.x as f32, size.y as f32);
    for (i, radius) in radius.into_iter().enumerate() {
        let radius = radius.min(width / 2.0).min(height / 2.0);
        let steps = radius.ceil() as u32;
        for (x, y) in (0..steps).flat_map(|y| (0..steps).map(move |x| (x, y))) {
            let from = Vec2::splat(radius) - (Vec2::new(x as f32, y as f32) + 0.5);
            if from.min_element() <= 0.0 {
                continue;
            }
            let covered = (radius - from.length() + 0.5).clamp(0.0, 1.0);
            let x = if i == 1 || i == 2 { size.x - 1 - x } else { x };
            let y = if i >= 2 { size.y - 1 - y } else { y };
            let at = (y * size.x + x) as usize * 4;
            for value in &mut data[at..at + 4] {
                *value = (f32::from(*value) * covered).round() as u8;
            }
        }
    }
}

/// A picture with a shadow of its shape below it, and space for that around it
fn with_shadow(data: &[u8], size: UVec2, shadow: DropShadow, scale: f32) -> (Vec<u8>, UVec2) {
    let (offset, blur) = (
        (shadow.offset * scale).round().as_ivec2(),
        shadow.blur * scale,
    );
    let space = (blur * 2.5).ceil() as i32 + offset.abs().max_element();
    let all = IRect::from_corners(IVec2::splat(-space), size.as_ivec2() + space);
    let (mut out, new) = cut(data, size, all);
    let (width, height) = (new.x as usize, new.y as usize);
    let mut alpha: Vec<f32> = out
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| f32::from(p[3]))
        .collect();
    // Three averages after each other are close to a normal distribution.
    let reach = ((4.0 * blur * blur + 1.0).sqrt() / 2.0 - 0.5).round() as usize;
    for _ in 0..3 {
        average(&mut alpha, width, height, reach, 1);
        average(&mut alpha, height, width, reach, width);
    }
    let color = shadow.color.to_srgba();
    let color = [color.blue, color.green, color.red, 1.0].map(|c| c * color.alpha);
    for (i, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let at = IVec2::new((i % width) as i32, (i / width) as i32) - offset;
        if pixel[3] == 255 || at.min_element() < 0 || at.x >= width as i32 || at.y >= height as i32
        {
            continue;
        }
        let shade = alpha[at.y as usize * width + at.x as usize];
        let below = 1.0 - f32::from(pixel[3]) / 255.0;
        for (value, color) in pixel.iter_mut().zip(color) {
            *value = (f32::from(*value) + shade * color * below)
                .round()
                .min(255.0) as u8;
        }
    }
    (out, new)
}

/// Replace each value in a line by the average of those around it. There are `lines` of `length`,
/// and the next value of a line is `step` further.
fn average(values: &mut [f32], length: usize, lines: usize, reach: usize, step: usize) {
    let next_line = if step == 1 { length } else { 1 };
    let count = (2 * reach + 1) as f32;
    let mut line = vec![0.0; length];
    for start in (0..lines).map(|l| l * next_line) {
        for (i, value) in line.iter_mut().enumerate() {
            *value = values[start + i * step];
        }
        let mut sum: f32 = line.iter().take(reach).sum();
        for i in 0..length {
            sum += line.get(i + reach).unwrap_or(&0.0);
            values[start + i * step] = (sum / count).max(0.0);
            sum -= if i >= reach { line[i - reach] } else { 0.0 };
        }
    }
}

/// Without empty rows and columns around it
fn trim(data: Vec<u8>, size: UVec2) -> (Vec<u8>, UVec2) {
    let width = size.x as usize;
    let (mut min, mut max) = (size, UVec2::ZERO);
    for (i, pixel) in data.as_chunks::<4>().0.iter().enumerate() {
        if pixel[3] > 0 {
            let at = UVec2::new((i % width) as u32, (i / width) as u32);
            (min, max) = (min.min(at), max.max(at + 1));
        }
    }
    if min.cmpge(max).any() || (min == UVec2::ZERO && max == size) {
        return (data, size);
    }
    cut(&data, size, URect::from_corners(min, max).as_irect())
}

/// `x y width height`, as in `area`
pub fn rect_prop(props: &[Prop], name: &str) -> Option<Rect> {
    let text = props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.to_string()),
        _ => None,
    })?;
    let numbers: Option<Vec<f32>> = text.split_whitespace().map(|n| n.parse().ok()).collect();
    let [x, y, w, h] = numbers?.try_into().ok()?;
    let rect = Rect::from_corners(Vec2::new(x, y), Vec2::new(x + w, y + h));
    (w > 0.0 && h > 0.0 && rect.min.is_finite() && rect.max.is_finite()).then_some(rect)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(format: TextureFormat) -> Job {
        Job {
            data: (0..24).collect(),
            size: UVec2::new(3, 2),
            format,
            parts: Vec::new(),
            pointer: None,
            origin: Vec2::ZERO,
            scale: 1.0,
            time: 0,
            emitter: StdoutEmitter::to_buffer().0,
        }
    }

    #[test]
    fn a_part_of_the_screen() {
        let part = URect::new(1, 1, 3, 2);
        let bgra = pixels(&job(TextureFormat::Bgra8UnormSrgb), part, false).unwrap();
        assert_eq!(bgra, [16, 17, 18, 255, 20, 21, 22, 255]);
        let rgba = pixels(&job(TextureFormat::Rgba8UnormSrgb), part, true).unwrap();
        assert_eq!(rgba, [18, 17, 16, 19, 22, 21, 20, 23]);
        assert!(pixels(&job(TextureFormat::Rgba16Float), part, true).is_err());
        // Light, where 1 is white
        let light = [2.0, 2.0, 2.0, 1.0, 0.0, 0.5, 1.0, 1.0].map(half::f16::from_f32);
        let job = Job {
            size: UVec2::new(2, 1),
            data: light.iter().flat_map(|v| v.to_le_bytes()).collect(),
            ..job(TextureFormat::Rgba16Float)
        };
        let all = URect::new(0, 0, 2, 1);
        let bgra = pixels(&job, all, false).unwrap();
        assert_eq!(bgra, [255, 255, 255, 255, 255, 188, 0, 255]);
    }

    #[test]
    fn what_is_covered_is_not_hidden() {
        let field = Rect::new(10.0, 10.0, 110.0, 30.0);
        let left = |covers: &[Rect]| uncovered(field, covers.iter().copied());
        assert_eq!(left(&[]), [field]);
        assert_eq!(left(&[Rect::new(200.0, 0.0, 300.0, 100.0)]), [field]);
        assert!(
            left(&[
                Rect::new(0.0, 0.0, 60.0, 50.0),
                Rect::new(60.0, 0.0, 200.0, 50.0)
            ])
            .is_empty()
        );
        let half = left(&[Rect::new(0.0, 0.0, 60.0, 50.0)]);
        assert_eq!(half, [Rect::new(60.0, 10.0, 110.0, 30.0)]);
        let hole = left(&[Rect::new(40.0, 15.0, 60.0, 20.0)]);
        let area: f32 = hole.iter().map(|r| r.width() * r.height()).sum();
        assert_eq!((hole.len(), area), (4, 1900.0));
    }

    #[test]
    fn passwords_are_black() {
        let mut data = vec![200; 4 * 3 * 4];
        let rect = Rect::new(11.4, 20.0, 12.2, 21.0);
        hide(
            &mut data,
            UVec2::new(4, 3),
            Vec2::new(10.0, 20.0),
            &[rect, Rect::new(0.0, 0.0, 5.0, 5.0)],
        );
        assert_eq!(data[..4], [200; 4]);
        assert_eq!(data[4..12], [0, 0, 0, 255, 0, 0, 0, 255]);
        assert_eq!(data[12..], [200; 36]);
    }

    #[test]
    fn parts_of_pictures() {
        let data: Vec<u8> = (1..=4).flat_map(|n| [n; 4]).collect();
        let size = UVec2::new(2, 2);
        let (out, new) = cut(&data, size, IRect::new(1, 1, 3, 3));
        assert_eq!(new, UVec2::new(2, 2));
        assert_eq!(out[..4], [4; 4]);
        assert_eq!(out[4..], [0; 12]);
        // What was added is taken away again.
        let (out, new) = cut(&data, size, IRect::new(-3, -2, 5, 6));
        assert_eq!(new, UVec2::new(8, 8));
        assert_eq!(trim(out, new), (data.clone(), size));
        assert_eq!(cut(&data, size, IRect::new(7, 7, 8, 8)).0, [0; 4]);
    }

    #[test]
    fn corners_are_transparent() {
        let size = UVec2::new(20, 10);
        let mut data = vec![255; 800];
        round(&mut data, size, [4.0, 0.0, 4.0, 0.0]);
        let alpha = |x: usize, y: usize| data[(y * 20 + x) * 4 + 3];
        assert_eq!((alpha(0, 0), alpha(19, 9)), (0, 0));
        assert_eq!((alpha(19, 0), alpha(0, 9), alpha(4, 4)), (255, 255, 255));
        assert_eq!((alpha(3, 3), alpha(10, 0)), (255, 255));
    }

    #[test]
    fn shadows_are_below_and_around() {
        let shadow = DropShadow {
            atop: false,
            offset: Vec2::new(0.0, 4.0),
            blur: 3.0,
            color: Color::srgba(0.0, 0.0, 0.0, 0.5),
            glow: 0.0,
        };
        let size = UVec2::new(40, 40);
        let data = [10, 20, 30, 255].repeat(1600);
        let (out, new) = with_shadow(&data, size, shadow, 1.0);
        assert_eq!(new, size + 2 * 12);
        let pixel = |x: u32, y: u32| {
            let at = (y * new.x + x) as usize * 4;
            <[u8; 4]>::try_from(&out[at..at + 4]).unwrap()
        };
        assert_eq!(pixel(32, 32), [10, 20, 30, 255]);
        let (above, below) = (pixel(32, 11)[3], pixel(32, 52)[3]);
        assert!(
            above < below && (60..128).contains(&below),
            "{above} {below}"
        );
        assert_eq!(pixel(0, 0)[3], 0);
    }

    #[test]
    fn averages_keep_the_sum() {
        let mut values = vec![0.0; 21];
        values[10] = 9.0;
        average(&mut values, 21, 1, 1, 1);
        assert_eq!(values[8..13], [0.0, 3.0, 3.0, 3.0, 0.0]);
    }

    #[test]
    fn colors_that_were_multiplied() {
        let mut data = vec![0, 0, 0, 128, 255, 128, 0, 255, 9, 9, 9, 0];
        // Half of the light of white
        data.extend([188, 188, 188, 128]);
        premultiply(&mut data);
        assert_eq!(data[..12], [0, 0, 0, 128, 255, 128, 0, 255, 0, 0, 0, 0]);
        assert!(
            data[12..15].iter().all(|c| c.abs_diff(128) <= 1),
            "{data:?}"
        );
    }

    #[test]
    fn what_a_recording_is() {
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let mut watch = Watch::default();
        assert!(!watch.note(start, 1, false, false), "a single picture");
        assert!(!watch.note(after(3000), 1, false, false));
        for i in 0..3 {
            assert!(!watch.note(after(3100 + i * 100), 1, false, false));
        }
        assert!(
            watch.note(after(3500), 1, false, false),
            "one after the other"
        );
        assert!(!watch.is_over(after(5000)));
        assert!(watch.is_over(after(7000)));
        // Nothing has changed for a long time.
        assert!(watch.note(after(8000), 0, false, true));
        assert!(!watch.is_over(after(60_000)));
        assert!(watch.note(after(60_000), 1, true, false));
        assert!(watch.is_over(after(64_000)));
    }

    #[test]
    fn parts_that_were_asked_for() {
        let area = |text: &'static str| rect_prop(&[Prop::val("area", text)], "area");
        assert_eq!(area("1 2 3.5 4"), Some(Rect::new(1.0, 2.0, 4.5, 6.0)));
        assert_eq!(area("1 2 0 4"), None);
        assert_eq!(area("1 2 3"), None);
        assert_eq!(area("1 2 NaN 4"), None);
    }

    #[test]
    fn large_content_is_cut_off() {
        let window = Rect::new(100.0, 100.0, 500.0, 400.0);
        let rect = reach(Rect::new(-1e6, -1e6, 1e6, 1e6), window, 2.0);
        assert_eq!(rect, window.inflate(480.0));
        let large = Rect::new(0.0, 0.0, 9000.0, 10.0);
        assert_eq!(reach(large, large, 1.0).width(), 8192.0);
    }
}
