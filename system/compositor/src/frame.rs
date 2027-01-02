//! `?frame`: tells programs when to draw their next picture.
//!
//! The answer comes once a frame with everything that was sent before is on its way to the
//! screen, so a program that waits for it draws as often as the screen can show, and not at
//! all while nobody can see it.

use bevy::camera::visibility::VisibilitySystems;
use bevy::prelude::*;
#[cfg(feature = "gpu")]
use bevy::render::{ExtractSchedule, MainWorld, Render, RenderApp, RenderSystems};
use bevy::ui::UiSystems;
use bevy::window::Monitor;

use crate::components::ByoWindow;
use crate::id_map::IdMap;
use crate::io::StdoutEmitter;
use crate::render::layer::LayerRender;

pub struct FramePlugin;

impl Plugin for FramePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FrameRequests>().add_systems(
            PostUpdate,
            find_visible
                .after(VisibilitySystems::VisibilityPropagate)
                .after(UiSystems::PostLayout),
        );
        #[cfg(feature = "gpu")]
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .init_resource::<Due>()
                .add_systems(ExtractSchedule, extract)
                .add_systems(Render, answer.in_set(RenderSystems::Cleanup));
        }
    }
}

#[derive(Resource, Default)]
pub struct FrameRequests {
    /// The target and sequence number of each request.
    pub waiting: Vec<(String, u64)>,
    /// Those that the next frame is for.
    pub visible: Vec<u64>,
    refresh_rate: Option<u32>,
}

#[allow(clippy::type_complexity)]
fn find_visible(
    mut requests: ResMut<FrameRequests>,
    ids: Res<IdMap>,
    nodes: Query<(&ComputedNode, &InheritedVisibility)>,
    others: Query<(), Or<(With<LayerRender>, With<ByoWindow>)>>,
    monitors: Query<&Monitor>,
    emitter: Res<StdoutEmitter>,
) {
    if requests.waiting.is_empty() {
        return;
    }
    let rates = monitors.iter().filter_map(|m| m.refresh_rate_millihertz);
    requests.refresh_rate = rates.max();
    for (target, seq) in std::mem::take(&mut requests.waiting) {
        let Some(entity) = ids.get_entity(&target) else {
            emitter.frame(|em| byo::byo_write!(em, .frame {seq} error="not-found"));
            continue;
        };
        let node = nodes.get(entity);
        let is_visible = others.contains(entity)
            || node.is_ok_and(|(node, visibility)| !node.is_empty() && visibility.get());
        if is_visible {
            requests.visible.push(seq);
        } else {
            requests.waiting.push((target, seq));
        }
    }
}

/// What to answer once the frame is drawn.
#[cfg(feature = "gpu")]
#[derive(Resource, Default)]
struct Due {
    seqs: Vec<u64>,
    refresh_rate: Option<u32>,
    emitter: Option<StdoutEmitter>,
}

/// Whether someone has to be told when this frame is drawn
pub fn is_awaited(world: &World) -> bool {
    !world.resource::<FrameRequests>().visible.is_empty()
}

/// The same for a renderer that isn't in another world: answer after the frame is drawn.
pub fn answer_now(world: &mut World) {
    let mut requests = world.resource_mut::<FrameRequests>();
    let requests = requests.bypass_change_detection();
    let seqs = std::mem::take(&mut requests.visible);
    let refresh_rate = requests.refresh_rate;
    if let Some(emitter) = world.get_resource::<StdoutEmitter>() {
        tell(seqs, refresh_rate, emitter);
    }
}

#[cfg(feature = "gpu")]
fn extract(mut world: ResMut<MainWorld>, mut due: ResMut<Due>) {
    if due.emitter.is_none() {
        due.emitter = world.get_resource::<StdoutEmitter>().cloned();
    }
    let mut requests = world.resource_mut::<FrameRequests>();
    due.seqs.append(&mut requests.visible);
    due.refresh_rate = requests.refresh_rate;
}

#[cfg(feature = "gpu")]
fn answer(mut due: ResMut<Due>) {
    let seqs = std::mem::take(&mut due.seqs);
    if let Some(emitter) = &due.emitter {
        tell(seqs, due.refresh_rate, emitter);
    }
}

fn tell(seqs: Vec<u64>, refresh_rate: Option<u32>, emitter: &StdoutEmitter) {
    if seqs.is_empty() {
        return;
    }
    let time = now();
    // Microseconds between frames.
    let refresh = refresh_rate.filter(|r| *r > 0);
    let refresh = refresh.map(|r| 1_000_000_000 / r as u64);
    let mut props = vec![byo::Prop::val("time", time.to_string())];
    props.extend(refresh.map(|r| byo::Prop::val("refresh", r.to_string())));
    emitter.frame(|em| {
        let mut seqs = seqs.into_iter();
        seqs.try_for_each(|seq| em.response("frame", seq, &props))
    });
}

/// Microseconds on the system's monotonic clock, which is the same for all processes.
#[cfg(unix)]
pub fn now() -> u64 {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: It only writes to `time`.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) };
    time.tv_sec as u64 * 1_000_000 + time.tv_nsec as u64 / 1000
}

/// This counts for the whole computer, too.
#[cfg(windows)]
pub fn now() -> u64 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryPerformanceCounter(count: *mut i64) -> i32;
        fn QueryPerformanceFrequency(frequency: *mut i64) -> i32;
    }
    let (mut count, mut frequency) = (0, 0);
    // SAFETY: They only write to these.
    unsafe {
        QueryPerformanceCounter(&mut count);
        QueryPerformanceFrequency(&mut frequency);
    }
    let time = count.max(0) as u128 * 1_000_000 / frequency.max(1) as u128;
    time as u64
}

#[cfg(not(any(unix, windows)))]
pub fn now() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_micros() as u64
}
