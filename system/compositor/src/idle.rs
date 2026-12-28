//! `?idle` and `?active`: whether someone uses the computer. See `INPUT.md`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use bevy::camera::visibility::VisibilitySystems;
use bevy::input::mouse::{MouseButtonInput, MouseMotion, MouseWheel};
use bevy::input::touch::TouchInput;
use bevy::prelude::*;
use bevy::ui::UiSystems;
use bevy::window::CursorMoved;

use crate::events::seat::Seats;
use crate::io::StdoutEmitter;
use crate::props::view::ViewProps;
use crate::wake::Waker;

pub struct IdlePlugin;

impl Plugin for IdlePlugin {
    fn build(&self, app: &mut App) {
        let systems = (note_pointer, find_kept_awake, answer).chain();
        app.init_resource::<Idle>().add_systems(
            PostUpdate,
            systems
                .after(VisibilitySystems::VisibilityPropagate)
                .after(UiSystems::PostLayout),
        );
    }
}

pub enum Wish {
    /// Nobody has done anything for so long.
    Idle(Duration),
    /// Someone does something again.
    Active,
}

struct Request {
    seat: String,
    seq: u64,
    wish: Wish,
    /// Whether views with `keep-awake` don't matter.
    only_input: bool,
    asked: Instant,
}

#[derive(Resource, Default)]
pub struct Idle {
    requests: Vec<Request>,
    /// When each seat was used.
    used: HashMap<String, Instant>,
    /// When a view with `keep-awake` was last seen, and whether it still is.
    kept: Option<Instant>,
    is_kept: bool,
    /// When something wakes the event loop.
    wakes: Option<Instant>,
}

impl Idle {
    pub fn ask(&mut self, seat: String, seq: u64, wish: Wish, only_input: bool) {
        self.requests.push(Request {
            seat,
            seq,
            wish,
            only_input,
            asked: Instant::now(),
        });
    }

    pub fn note(&mut self, seat: &str) {
        self.used.insert(seat.to_owned(), Instant::now());
    }

    /// When the wish is fulfilled, if that is known.
    fn due(&self, request: &Request) -> Option<Instant> {
        let used = self.used.get(&request.seat).copied();
        let kept = self.kept.filter(|_| !request.only_input);
        let last = used.max(kept);
        match request.wish {
            Wish::Idle(_) if self.is_kept && !request.only_input => None,
            Wish::Idle(after) => last.max(Some(request.asked))?.checked_add(after),
            Wish::Active => last.filter(|last| *last >= request.asked),
        }
    }
}

fn note_pointer(
    mut idle: ResMut<Idle>,
    seats: Option<Res<Seats>>,
    mut moved: MessageReader<CursorMoved>,
    mut motion: MessageReader<MouseMotion>,
    mut buttons: MessageReader<MouseButtonInput>,
    mut wheel: MessageReader<MouseWheel>,
    mut touches: MessageReader<TouchInput>,
) {
    let count = moved.read().count() + motion.read().count() + touches.read().count();
    if count + buttons.read().count() + wheel.read().count() > 0
        && let Some(seat) = seats.as_ref().and_then(|s| s.pointer_seat())
    {
        idle.note(seat);
    }
}

fn find_kept_awake(
    mut idle: ResMut<Idle>,
    views: Query<(&ViewProps, &ComputedNode, &InheritedVisibility)>,
) {
    if idle.requests.is_empty() {
        return;
    }
    let is_kept = views
        .iter()
        .any(|(view, node, shown)| view.keep_awake && shown.get() && !node.is_empty());
    if is_kept || idle.is_kept {
        idle.kept = Some(Instant::now());
    }
    idle.is_kept = is_kept;
}

fn answer(mut idle: ResMut<Idle>, emitter: Res<StdoutEmitter>, waker: Option<Res<Waker>>) {
    if idle.requests.is_empty() {
        return;
    }
    let now = Instant::now();
    let requests = std::mem::take(&mut idle.requests);
    let is_due = |r: &Request| idle.due(r).is_some_and(|due| due <= now);
    let (due, waiting): (Vec<_>, Vec<_>) = requests.into_iter().partition(is_due);
    idle.requests = waiting;
    for request in due {
        let kind = match request.wish {
            Wish::Idle(_) => "idle",
            Wish::Active => "active",
        };
        emitter.frame(|em| em.response(kind, request.seq, &[] as &[byo::Prop]));
    }

    // Nothing else may happen until then.
    let next = idle.requests.iter().filter_map(|r| idle.due(r)).min();
    if let (Some(next), Some(waker)) = (next, waker)
        && idle.wakes.is_none_or(|wakes| wakes <= now || next < wakes)
    {
        idle.wakes = Some(next);
        let waker = (*waker).clone();
        let wake = move || {
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
            waker.wake();
        };
        let thread = std::thread::Builder::new().name("idle".into());
        if let Err(e) = thread.spawn(wake) {
            warn!("can't start a thread: {e}");
        }
    }
}
