//! Windows that take light as it is, with numbers above 1.
//!
//! Bevy makes the surface of a window in sRGB, and keeps it to itself. But what it draws a window into is only what
//! [`ExtractedWindow`] has, and it leaves windows alone whose handle it doesn't have. So while a window shows HDR, we take
//! that away from Bevy, and make a surface of our own. Afterwards, Bevy gets the handle back, and makes its own again.
//!
//! On macOS, some of this has to be on the main thread, which may be asleep until the next event. So nothing asks for it
//! unless there is something to do.

use bevy::ecs::entity::{EntityHashMap, EntityHashSet};
use bevy::ecs::schedule::ScheduleCleanupPolicy;
#[cfg(target_os = "macos")]
use bevy::ecs::system::NonSendMarker;
use bevy::prelude::*;
use bevy::render::render_resource::{SurfaceTexture, TextureView};
use bevy::render::renderer::{RenderAdapter, RenderDevice, RenderInstance};
use bevy::render::sync_world::{MainEntity, RenderEntity};
use bevy::render::view::{
    ExtractedWindow, SurfaceData, create_surfaces, prepare_view_attachments, prepare_windows,
};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};
use bevy::window::{PresentMode, RawHandleWrapper};
use wgpu::{CurrentSurfaceTexture, SurfaceTargetUnsafe};

use super::{Lights, ShowsHdr};
use crate::wake::Waker;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Light in the primaries of sRGB, where 1 is white
const SPACE: wgpu::SurfaceColorSpace = wgpu::SurfaceColorSpace::ExtendedSrgbLinear;

const SPACES: wgpu::SurfaceColorSpaces = wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR;

/// After so many frames, the first one of a new surface is there, and what was below it can go.
#[cfg(target_os = "macos")]
const SHOWN: u8 = 3;

pub fn build(app: &mut App, lights: Lights, waker: Option<Waker>) {
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .insert_resource(lights)
        .init_resource::<Wanted>()
        .init_resource::<Own>()
        .add_systems(ExtractSchedule, extract)
        .add_systems(
            Render,
            (claim.run_if(has_claims), configure.run_if(has_changes))
                .chain()
                .after(RenderSystems::ExtractCommands)
                .before(create_surfaces),
        )
        .add_systems(
            Render,
            acquire
                .in_set(RenderSystems::PrepareViews)
                .after(prepare_windows)
                .before(prepare_view_attachments),
        );
    #[cfg(target_os = "linux")]
    if let Some(waker) = waker {
        let look = move |new: In<bool>| {
            if *new {
                waker.wake();
            }
        };
        render_app.add_systems(Render, look_at_display.pipe(look).after(prepare_windows));
    }
    #[cfg(not(target_os = "linux"))]
    drop(waker);
}

/// Bevy would always look for surfaces to make while a window has none of its own, and on the main thread.
pub fn finish(app: &mut App) {
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    let policy = ScheduleCleanupPolicy::RemoveSystemsOnly;
    let world = render_app.world_mut();
    let removed = world.schedule_scope(Render, |world, schedule| {
        schedule.remove_systems_in_set(create_surfaces, world, policy)
    });
    if !matches!(removed, Ok(1)) {
        error!("Bevy makes surfaces in another way: {removed:?}");
        return;
    }
    render_app.add_systems(
        Render,
        create_surfaces.run_if(has_work).before(prepare_windows),
    );
}

/// Whether Bevy has a surface to make or change
#[allow(clippy::type_complexity)]
fn has_work(windows: Query<(&ExtractedWindow, Has<SurfaceData>), With<RawHandleWrapper>>) -> bool {
    let mut windows = windows.iter();
    windows.any(|(w, has_surface)| !has_surface || w.size_changed || w.present_mode_changed)
}

/// The windows that should show HDR, as entities of the render world
#[derive(Resource, Default)]
struct Wanted(EntityHashSet);

fn extract(mut wanted: ResMut<Wanted>, windows: Extract<Query<RenderEntity, With<ShowsHdr>>>) {
    wanted.0.clear();
    wanted.0.extend(windows.iter());
}

/// The surfaces that we have instead of Bevy
#[derive(Resource, Default)]
struct Own {
    windows: EntityHashMap<OwnWindow>,
    /// Those that didn't work
    refused: EntityHashSet,
    /// What is below the last surface of these can go, after so many frames.
    #[cfg(target_os = "macos")]
    covered: Vec<(RawHandleWrapper, u8)>,
}

impl Own {
    fn wants(&self, window: Entity, wanted: &Wanted) -> bool {
        wanted.0.contains(&window) && !self.refused.contains(&window)
    }
}

struct OwnWindow {
    // It has to go before the window does.
    surface: Option<(wgpu::Surface<'static>, wgpu::SurfaceConfiguration)>,
    handle: RawHandleWrapper,
}

/// Whether [`claim`] has something to do
fn has_claims(
    wanted: Res<Wanted>,
    own: Res<Own>,
    windows: Query<(Entity, Has<RawHandleWrapper>), With<ExtractedWindow>>,
) -> bool {
    let is_gone = |window: &Entity| !windows.contains(*window);
    let is_wrong = |(window, is_bevys): (Entity, bool)| match is_bevys {
        true => own.wants(window, &wanted),
        false => own.windows.contains_key(&window) && !own.wants(window, &wanted),
    };
    windows.iter().any(is_wrong) || own.windows.keys().any(is_gone)
}

/// Whether [`configure`] has something to do
fn has_changes(own: Res<Own>, windows: Query<&ExtractedWindow>) -> bool {
    #[cfg(target_os = "macos")]
    if !own.covered.is_empty() {
        return true;
    }
    own.windows.iter().any(|(window, own)| {
        let is_other = |w: &ExtractedWindow| w.size_changed || w.present_mode_changed;
        own.surface.is_none() || windows.get(*window).is_ok_and(is_other)
    })
}

/// Take windows from Bevy, or give them back.
fn claim(
    wanted: Res<Wanted>,
    mut own: ResMut<Own>,
    mut windows: Query<(Entity, &mut ExtractedWindow, Option<&RawHandleWrapper>)>,
    mut commands: Commands,
    #[cfg(target_os = "macos")] _main_thread: NonSendMarker,
) {
    let own = &mut *own;
    for (entity, mut window, handle) in &mut windows {
        match (own.wants(entity, &wanted), handle) {
            (true, Some(handle)) => {
                (window.swap_chain_texture, window.swap_chain_texture_view) = (None, None);
                let new = OwnWindow {
                    surface: None,
                    handle: handle.clone(),
                };
                own.windows.insert(entity, new);
                // There can only be one surface that draws, so that of Bevy goes first.
                commands
                    .entity(entity)
                    .remove::<(SurfaceData, RawHandleWrapper)>();
            }
            (false, None) => {
                if let Some(old) = own.windows.remove(&entity) {
                    (window.swap_chain_texture, window.swap_chain_texture_view) = (None, None);
                    drop(old.surface);
                    #[cfg(target_os = "macos")]
                    own.covered.push((old.handle.clone(), SHOWN));
                    commands.entity(entity).insert(old.handle);
                }
            }
            _ => {}
        }
    }
    // Bevy doesn't need them anymore if they are closed.
    own.windows.retain(|entity, _| windows.contains(*entity));
}

/// Make the surfaces, or have them follow their windows.
#[allow(clippy::too_many_arguments)]
fn configure(
    mut own: ResMut<Own>,
    mut windows: Query<(&mut ExtractedWindow, &MainEntity)>,
    instance: Res<RenderInstance>,
    adapter: Res<RenderAdapter>,
    device: Res<RenderDevice>,
    lights: Res<Lights>,
    mut commands: Commands,
    #[cfg(target_os = "macos")] _main_thread: NonSendMarker,
) {
    let own = &mut *own;
    let mut failed = Vec::new();
    for (entity, own_window) in &mut own.windows {
        let Ok((mut window, main)) = windows.get_mut(*entity) else {
            continue;
        };
        if own_window.surface.is_some() && !window.size_changed && !window.present_mode_changed {
            continue;
        }
        (window.swap_chain_texture, window.swap_chain_texture_view) = (None, None);
        let (surface, latency) = match own_window.surface.take() {
            Some((surface, old)) => (surface, old.desired_maximum_frame_latency),
            None => {
                let handle = &own_window.handle;
                let target = SurfaceTargetUnsafe::RawHandle {
                    raw_display_handle: Some(handle.get_display_handle()),
                    raw_window_handle: handle.get_window_handle(),
                };
                // SAFETY: We keep the handle as long as the surface, and are on the main thread where that matters.
                let surface = match unsafe { instance.create_surface_unsafe(target) } {
                    Ok(surface) => surface,
                    Err(e) => {
                        warn!("no surface for HDR: {e}");
                        failed.push((*entity, main.id()));
                        continue;
                    }
                };
                #[cfg(target_os = "macos")]
                own.covered.push((handle.clone(), SHOWN));
                let latency = window.desired_maximum_frame_latency;
                (surface, latency.map_or(2, |l| l.get()))
            }
        };
        let can = surface.get_capabilities(&adapter);
        if !can.color_spaces(FORMAT).contains(SPACES) {
            warn!("the window can't show HDR");
            failed.push((*entity, main.id()));
            continue;
        }
        let wanted = match window.present_mode {
            PresentMode::AutoNoVsync => wgpu::PresentMode::AutoNoVsync,
            PresentMode::Fifo => wgpu::PresentMode::Fifo,
            PresentMode::FifoRelaxed => wgpu::PresentMode::FifoRelaxed,
            PresentMode::Immediate => wgpu::PresentMode::Immediate,
            PresentMode::Mailbox => wgpu::PresentMode::Mailbox,
            _ => wgpu::PresentMode::AutoVsync,
        };
        let is_auto = matches!(
            wanted,
            wgpu::PresentMode::AutoVsync | wgpu::PresentMode::AutoNoVsync
        );
        let configuration = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: FORMAT,
            color_space: SPACE,
            width: window.physical_width,
            height: window.physical_height,
            present_mode: match is_auto || can.present_modes.contains(&wanted) {
                true => wanted,
                false => wgpu::PresentMode::Fifo,
            },
            desired_maximum_frame_latency: latency,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: Vec::new(),
        };
        device.configure_surface(&surface, &configuration);
        own_window.surface = Some((surface, configuration));
    }
    for (entity, main) in failed {
        lights.refuse(main);
        own.refused.insert(entity);
        if let Some(old) = own.windows.remove(&entity) {
            #[cfg(target_os = "macos")]
            own.covered.push((old.handle.clone(), SHOWN));
            commands.entity(entity).insert(old.handle);
        }
    }
    #[cfg(target_os = "macos")]
    own.covered.retain_mut(|(handle, frames)| {
        *frames -= 1;
        if *frames == 0 {
            super::mac::drop_old_layers(handle);
        }
        *frames > 0
    });
}

/// What to draw the next frame into
fn acquire(
    mut all: ResMut<Own>,
    mut windows: Query<&mut ExtractedWindow>,
    device: Res<RenderDevice>,
) {
    let mut lost = None;
    for (entity, own) in &all.windows {
        let (Ok(mut window), Some((surface, configuration))) =
            (windows.get_mut(*entity), &own.surface)
        else {
            continue;
        };
        if window.swap_chain_texture.is_some() && window.swap_chain_texture_view.is_some() {
            // Nobody has drawn the last one.
            continue;
        }
        let mut next = surface.get_current_texture();
        if matches!(next, CurrentSurfaceTexture::Outdated) {
            device.configure_surface(surface, configuration);
            next = surface.get_current_texture();
        }
        match next {
            CurrentSurfaceTexture::Success(texture)
            | CurrentSurfaceTexture::Suboptimal(texture) => {
                let view = texture.texture.create_view(&default());
                window.swap_chain_texture_view = Some(TextureView::from(view));
                window.swap_chain_texture_view_format = Some(FORMAT);
                window.swap_chain_texture = Some(SurfaceTexture::from(texture));
            }
            CurrentSurfaceTexture::Occluded | CurrentSurfaceTexture::Timeout => {}
            CurrentSurfaceTexture::Lost => lost = Some(*entity),
            other => error!("can't draw HDR: {other:?}"),
        }
        window.swap_chain_texture_format = Some(FORMAT);
    }
    // It is made again before the next picture.
    if let Some(own) = lost.and_then(|window| all.windows.get_mut(&window)) {
        own.surface = None;
    }
}

/// Look once for each window whether it could show HDR. Returns whether one can that nobody knew of.
#[cfg(target_os = "linux")]
fn look_at_display(
    windows: Query<(Entity, &MainEntity, &RawHandleWrapper), With<SurfaceData>>,
    instance: Res<RenderInstance>,
    adapter: Res<RenderAdapter>,
    lights: Res<Lights>,
    mut seen: Local<EntityHashSet>,
) -> bool {
    use super::{Ability, UNKNOWN};
    let mut is_new = false;
    if adapter.get_info().backend != wgpu::Backend::Vulkan {
        return false;
    }
    for (entity, main, handle) in &windows {
        if !seen.insert(entity) {
            continue;
        }
        let target = SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(handle.get_display_handle()),
            raw_window_handle: handle.get_window_handle(),
        };
        // SAFETY: The window is there, and the surface goes right away.
        let Ok(surface) = (unsafe { instance.create_surface_unsafe(target) }) else {
            continue;
        };
        let can = surface.get_capabilities(&adapter);
        if can.color_spaces(FORMAT).contains(SPACES) {
            let ability = Ability {
                potential: UNKNOWN,
                now: None,
                gamut: Some("bt2020"),
            };
            is_new |= lights.set(main.id(), ability);
        }
    }
    is_new
}
