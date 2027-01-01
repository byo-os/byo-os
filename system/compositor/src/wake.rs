//! Has the app update, from any thread and wherever it gets its events from: the windows, or nowhere
//! if there are none (see [`headless`]).

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use bevy::app::{AppExit, PluginsState};
use bevy::prelude::*;
use bevy::tasks::tick_global_task_pools_on_main_thread;
use bevy::window::RequestRedraw;
#[cfg(feature = "windows")]
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};

/// Wakes the event loop. An update that is under way is followed by another one.
#[derive(Resource, Clone)]
pub struct Waker(Arc<dyn Fn() + Send + Sync>);

impl Waker {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(wake))
    }

    pub fn wake(&self) {
        (self.0)();
    }
}

/// With windows, the event loop is theirs.
#[cfg(feature = "windows")]
pub fn use_event_loop(app: &mut App) {
    let Some(proxy) = app.world().get_resource::<EventLoopProxyWrapper>() else {
        return;
    };
    let proxy = (**proxy).clone();
    app.insert_resource(Waker::new(move || {
        let _ = proxy.send_event(WinitUserEvent::WakeUp);
    }));
}

/// No display says when it is time for the next frame.
const FRAME: Duration = Duration::from_micros(16_667);

/// It updates at least this often, like an app with windows that nobody uses.
const REST: Duration = Duration::from_secs(5);

/// Without any window, and so without a system that has to have a display.
pub fn use_headless_loop(app: &mut App) {
    let (sender, wakes) = channel();
    app.insert_resource(Waker::new(move || {
        let _ = sender.send(());
    }));
    app.set_runner(move |app| run(app, &wakes));
}

fn run(mut app: App, wakes: &Receiver<()>) -> AppExit {
    while app.plugins_state() == PluginsState::Adding {
        tick_global_task_pools_on_main_thread();
    }
    app.finish();
    app.cleanup();
    loop {
        let start = Instant::now();
        app.update();
        if let Some(exit) = app.should_exit() {
            return exit;
        }
        let redraws = app.world().get_resource::<Messages<RequestRedraw>>();
        let is_moving = redraws.is_some_and(|m| m.iter_current_update_messages().next().is_some());
        if !is_moving && let Err(RecvTimeoutError::Disconnected) = wakes.recv_timeout(REST) {
            return AppExit::Success;
        }
        std::thread::sleep(FRAME.saturating_sub(start.elapsed()));
        // One update is enough for all of them.
        while wakes.try_recv().is_ok() {}
    }
}
