//! `commit-timing-v1` and `fifo-v1`: pictures that are for a certain time, or for the frame
//! after the one before.

use std::time::Duration;

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::rustix::fs::Timespec;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::utils::{Monotonic, Time};
use smithay::wayland::commit_timing::{CommitTimerStateUserData, CommitTimingManagerState};
use smithay::wayland::compositor::{
    Barrier, CompositorHandler, SurfaceData, add_blocker, add_pre_commit_hook, with_states,
};
use smithay::wayland::fifo::{FifoBarrierCachedState, FifoManagerState};

use crate::state::{State, now};

/// What is in a window that nobody sees goes on, but not as often.
const HIDDEN: Duration = Duration::from_millis(250);

/// Something that the next picture of a client waits for.
pub struct Waiting {
    client: Client,
    barrier: Barrier,
}

pub fn create_globals(state: &State) {
    FifoManagerState::new::<State>(&state.display);
    CommitTimingManagerState::unmanaged::<State>(&state.display);
}

/// What has to happen before the next picture of a surface, if that waits for it.
pub fn take_barrier(surface: &WlSurface, states: &SurfaceData) -> Option<Waiting> {
    let mut fifo = states.cached_state.get::<FifoBarrierCachedState>();
    let barrier = fifo.current().barrier.take()?;
    Some(Waiting {
        client: surface.client()?,
        barrier,
    })
}

impl State {
    pub fn signal(&mut self, waiting: &Waiting) {
        if waiting.barrier.is_signaled() {
            return;
        }
        waiting.barrier.signal();
        let display = self.display.clone();
        let compositor = self.client_compositor_state(&waiting.client);
        compositor.blocker_cleared(self, &display);
    }

    fn signal_after(&mut self, delay: Duration, waiting: Waiting) {
        let timer = Timer::from_duration(delay);
        let result = self.handle.insert_source(timer, move |_, _, state| {
            state.signal(&waiting);
            TimeoutAction::Drop
        });
        if let Err(e) = result {
            tracing::warn!("can't wait: {e}");
        }
    }

    /// It could be that no frame comes that ends this.
    pub fn signal_later(&mut self, waiting: &Waiting) {
        let waiting = Waiting {
            client: waiting.client.clone(),
            barrier: waiting.barrier.clone(),
        };
        self.signal_after(HIDDEN, waiting);
    }

    /// Hold back what is for a later time.
    pub fn wait_for_time(&mut self, surface: &WlSurface) {
        add_pre_commit_hook::<Self, _>(surface, |state, _, surface| {
            let time = with_states(surface, |states| {
                let timer = states.data_map.get::<CommitTimerStateUserData>()?;
                timer.borrow_mut().timestamp.take()
            });
            let (Some(time), Some(client)) = (time, surface.client()) else {
                return;
            };
            // It is seen at the end of the frame that comes after it.
            // Clients can say anything.
            let time = Timespec::from(Time::<Monotonic>::from(time));
            let Ok(nanos @ 0..1_000_000_000) = u32::try_from(time.tv_nsec) else {
                return;
            };
            let time = Duration::new(time.tv_sec.max(0) as u64, nanos);
            let delay = time.saturating_sub(now() + state.refresh);
            if delay.is_zero() {
                return;
            }
            let barrier = Barrier::new(false);
            add_blocker(surface, barrier.clone());
            state.signal_after(delay, Waiting { client, barrier });
        });
    }
}

smithay::delegate_fifo!(State);
smithay::delegate_commit_timing!(State);
