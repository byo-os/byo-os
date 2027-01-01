//! Systems run one after the other.
//!
//! Bevy gives each system to whichever thread is free. There are hundreds of them here, and most have nothing to do, so
//! waking up threads took longer than all of them together: 12 ms for each frame instead of 5 while the size of a window
//! changes, on a computer with four cores. What draws still is on a thread of its own.

use bevy::app::App;
use bevy::ecs::schedule::{Schedules, SingleThreadedExecutor};
use bevy::ecs::world::World;
#[cfg(feature = "gpu")]
use bevy::render::{Render, RenderApp};

/// Has to come after everything that adds systems.
pub fn run_in_order(app: &mut App) {
    in_order(app.world_mut(), |_| true);
    #[cfg(feature = "gpu")]
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        // On a Mac, surfaces can only be made on the main thread, while this one is on another. Only the other executor
        // can give a system to it.
        let is_render = format!("{:?}", Render);
        let can = |name: &str| !cfg!(target_os = "macos") || name != is_render;
        in_order(render.world_mut(), can);
    }
}

fn in_order(world: &mut World, can: impl Fn(&str) -> bool) {
    let Some(mut schedules) = world.get_resource_mut::<Schedules>() else {
        return;
    };
    for (label, schedule) in schedules.iter_mut() {
        if can(&format!("{label:?}")) {
            schedule.set_executor(SingleThreadedExecutor::new());
        }
    }
}
