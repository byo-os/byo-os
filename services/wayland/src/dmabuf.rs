//! Buffers in memory of the GPU, which is where Mesa and other drivers draw.
//!
//! They are handed on without looking into them. What the GPU can use is up to the
//! compositor, so it is asked first. Clients that connected before that wouldn't find out
//! about it, so nobody can connect until there is an answer.

use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use byo::Prop;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::{Buffer, Format, Fourcc, Modifier};
use smithay::backend::drm::{DrmDeviceFd, DrmNode};
use smithay::reexports::calloop::Interest;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::utils::DeviceFd;
use smithay::wayland::compositor::{
    Blocker, BlockerState, BufferAssignment, SurfaceAttributes, add_blocker, add_pre_commit_hook,
    with_states,
};
use smithay::wayland::dmabuf::{
    DmabufFeedbackBuilder, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier, get_dmabuf,
};
use smithay::wayland::drm_syncobj::{
    DrmSyncobjCachedState, DrmSyncobjHandler, DrmSyncobjState, supports_syncobj_eventfd,
};

use crate::content::{Content, GpuWait};
use crate::out::prop;
use crate::state::{State, client_state};

/// Formats by the names that `buffer` has for them.
const FORMATS: [(&str, Fourcc); 13] = [
    ("argb8888", Fourcc::Argb8888),
    ("xrgb8888", Fourcc::Xrgb8888),
    ("abgr8888", Fourcc::Abgr8888),
    ("xbgr8888", Fourcc::Xbgr8888),
    ("abgr2101010", Fourcc::Abgr2101010),
    ("xbgr2101010", Fourcc::Xbgr2101010),
    ("argb2101010", Fourcc::Argb2101010),
    ("xrgb2101010", Fourcc::Xrgb2101010),
    ("abgr16161616f", Fourcc::Abgr16161616f),
    ("xbgr16161616f", Fourcc::Xbgr16161616f),
    ("nv12", Fourcc::Nv12),
    ("p010", Fourcc::P010),
    ("yuv420", Fourcc::Yuv420),
];

pub fn has_alpha(code: Fourcc) -> bool {
    let name = FORMATS.iter().find(|(_, c)| *c == code);
    name.is_none_or(|(name, _)| name.starts_with('a'))
}

pub struct Gpu {
    state: DmabufState,
    syncobj: Option<DrmSyncobjState>,
    /// Whether clients can connect.
    is_known: bool,
    /// The compositor that may take our descriptors.
    compositor: Option<libc::pid_t>,
    is_asking: bool,
}

impl Default for Gpu {
    fn default() -> Self {
        Self {
            state: DmabufState::new(),
            syncobj: None,
            is_known: false,
            compositor: None,
            is_asking: false,
        }
    }
}

/// `argb8888:0x0,0x100000000000001 nv12:0x0`
fn parse_formats(list: &str) -> Vec<Format> {
    let mut formats = Vec::new();
    for entry in list.split_whitespace() {
        let Some((name, modifiers)) = entry.split_once(':') else {
            continue;
        };
        let Some((_, code)) = FORMATS.iter().find(|(n, _)| *n == name) else {
            continue;
        };
        let modifiers = modifiers.split(',').filter_map(|m| {
            let hex = m.strip_prefix("0x")?;
            u64::from_str_radix(hex, 16).ok()
        });
        formats.extend(modifiers.map(|m| Format {
            code: *code,
            modifier: Modifier::from(m),
        }));
    }
    formats
}

fn parse_device(device: &str) -> Option<libc::dev_t> {
    let (major, minor) = device.split_once(':')?;
    Some(libc::makedev(major.parse().ok()?, minor.parse().ok()?))
}

/// Props that say where the pixels are.
pub fn props(dmabuf: &Dmabuf) -> Vec<Prop> {
    let list = |items: Vec<String>| items.join(" ");
    let pid = std::process::id();
    let path = |fd: BorrowedFd<'_>| format!("/proc/{pid}/fd/{}", fd.as_raw_fd());
    let format = dmabuf.format();
    let name = FORMATS.iter().find(|(_, code)| *code == format.code);
    let modifier: u64 = format.modifier.into();
    vec![
        Prop::val("path", list(dmabuf.handles().map(path).collect())),
        Prop::val(
            "offset",
            list(dmabuf.offsets().map(|o| o.to_string()).collect()),
        ),
        Prop::val(
            "stride",
            list(dmabuf.strides().map(|s| s.to_string()).collect()),
        ),
        Prop::val("format", name.map_or("", |(name, _)| name)),
        Prop::val("modifier", format!("{modifier:#x}")),
    ]
}

impl State {
    /// Ask the compositor what its GPU can use.
    pub fn ask_for_formats(&mut self) {
        if std::mem::replace(&mut self.gpu.is_asking, true) {
            return;
        }
        let seq = self.out.next("buffer-formats");
        let none: [Prop; 0] = [];
        self.out
            .batch(|em| em.request("buffer-formats", seq, "screen", &none));
    }

    /// `.buffer-formats`
    pub fn formats_known(&mut self, props: &[Prop]) {
        self.gpu.is_asking = false;
        let Some(formats) = prop(props, "formats") else {
            // There is no compositor yet.
            self.later(State::ask_for_formats);
            return;
        };
        let compositor = prop(props, "pid").and_then(|p| p.parse().ok());
        let is_other = compositor.is_some() && compositor != self.gpu.compositor;
        self.gpu.compositor = compositor;
        if let Some(pid) = compositor {
            // Some systems only let processes take descriptors from their children.
            // SAFETY: It only takes numbers. If the system isn't one of them, it fails.
            unsafe { libc::prctl(libc::PR_SET_PTRACER, pid as libc::c_ulong) };
        }
        if std::mem::replace(&mut self.gpu.is_known, true) {
            if is_other {
                self.send_pictures_again();
            }
            return;
        }
        let formats = parse_formats(formats);
        let device = prop(props, "device").and_then(parse_device);
        if !formats.is_empty() {
            self.offer_dmabuf(formats, device);
        }
        self.listen();
    }

    fn offer_dmabuf(&mut self, formats: Vec<Format>, device: Option<libc::dev_t>) {
        let count = formats.len();
        let feedback = device.and_then(|device| {
            let feedback = DmabufFeedbackBuilder::new(device, formats.iter().copied()).build();
            feedback
                .inspect_err(|e| tracing::warn!("can't tell clients about formats: {e}"))
                .ok()
        });
        let (gpu, display) = (&mut self.gpu.state, &self.display);
        match &feedback {
            Some(feedback) => gpu.create_global_with_default_feedback::<Self>(display, feedback),
            None => gpu.create_global::<Self>(display, formats),
        };
        let syncobj = device.and_then(|device| {
            let node = DrmNode::from_dev_id(device).ok()?;
            let file = std::fs::File::options()
                .read(true)
                .write(true)
                .open(node.dev_path()?)
                .inspect_err(|e| tracing::warn!("can't open the GPU: {e}"))
                .ok()?;
            let device = DrmDeviceFd::new(DeviceFd::from(OwnedFd::from(file)));
            supports_syncobj_eventfd(&device).then_some(device)
        });
        let has_sync = syncobj.is_some();
        self.gpu.syncobj = syncobj.map(|d| DrmSyncobjState::new::<Self>(&self.display, d));
        tracing::info!("clients can use the GPU: {count} formats, explicit sync: {has_sync}");
    }

    /// There is another compositor, which couldn't take our descriptors until now.
    fn send_pictures_again(&mut self) {
        let mut roots = Vec::new();
        for root in &self.roots {
            for placed in &root.surfaces {
                Content::of(&placed.surface, |c| c.send_again());
            }
            roots.push(root.id.clone());
        }
        roots.iter().for_each(|id| self.refresh(id));
    }

    /// The surface doesn't wait for the GPU any more. Others that did so together with it can
    /// go on.
    pub fn stop_waiting(&mut self, surface: &WlSurface) {
        let waiting = Content::of(surface, Content::stop_waiting);
        for GpuWait { token, client, .. } in waiting {
            self.handle.remove(token);
            self.later(move |state| state.unblock(&client));
        }
    }

    fn unblock(&mut self, client: &Client) {
        let display = self.display.clone();
        client_state(client).blocker_cleared(self, &display);
    }

    /// What a client commits is only looked at when the GPU has drawn it.
    pub fn wait_for_gpu(&mut self, surface: &WlSurface) {
        add_pre_commit_hook::<Self, _>(surface, |state, _, surface| {
            let (buffer, acquire) = with_states(surface, |states| {
                let mut sync = states.cached_state.get::<DrmSyncobjCachedState>();
                let mut attributes = states.cached_state.get::<SurfaceAttributes>();
                let buffer = match &attributes.pending().buffer {
                    Some(BufferAssignment::NewBuffer(buffer)) => get_dmabuf(buffer).ok().cloned(),
                    _ => None,
                };
                (buffer, sync.pending().acquire_point.clone())
            });
            let (Some(buffer), Some(client)) = (buffer, surface.client()) else {
                return;
            };
            let handle = state.handle.clone();
            let waiting_client = client.clone();
            let ready = move |state: &mut State| state.unblock(&client);
            if let Some(Ok((blocker, source))) = acquire.map(|a| a.generate_blocker()) {
                let ready = ready.clone();
                let is_done = Arc::new(AtomicBool::new(false));
                let done = is_done.clone();
                let waiting = handle.insert_source(source, move |_, _, state| {
                    done.store(true, Ordering::Relaxed);
                    ready(state);
                    Ok(())
                });
                if let Ok(token) = waiting {
                    let is_over = is_done.clone();
                    add_blocker(surface, UnlessOver { blocker, is_over });
                    Content::of(surface, |c| {
                        c.waits_for_gpu(GpuWait {
                            token,
                            client: waiting_client,
                            is_done,
                        })
                    });
                }
                return;
            }
            // It fails if the picture is finished already.
            if let Ok((blocker, source)) = buffer.generate_blocker(Interest::READ) {
                let waiting = handle.insert_source(source, move |_, _, state| {
                    ready(state);
                    Ok(())
                });
                if waiting.is_ok() {
                    add_blocker(surface, blocker);
                }
            }
        });
    }
}

/// Nobody looks whether the GPU is done once the surface is gone.
struct UnlessOver<B> {
    blocker: B,
    is_over: Arc<AtomicBool>,
}

impl<B: Blocker> Blocker for UnlessOver<B> {
    fn state(&self) -> BlockerState {
        match self.is_over.load(Ordering::Relaxed) {
            true => BlockerState::Released,
            false => self.blocker.state(),
        }
    }
}

impl DmabufHandler for State {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.gpu.state
    }

    fn dmabuf_imported(&mut self, _: &DmabufGlobal, dmabuf: Dmabuf, notifier: ImportNotifier) {
        // Nobody knows for sure until the compositor tries.
        let is_arranged = dmabuf.format().modifier != Modifier::Invalid;
        if dmabuf.y_inverted() || !is_arranged {
            notifier.failed();
        } else if let Err(e) = notifier.successful::<Self>() {
            tracing::debug!("a client is gone: {e}");
        }
    }
}

impl DrmSyncobjHandler for State {
    fn drm_syncobj_state(&mut self) -> Option<&mut DrmSyncobjState> {
        self.gpu.syncobj.as_mut()
    }
}

smithay::delegate_dmabuf!(State);
smithay::delegate_drm_syncobj!(State);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        let formats = parse_formats("argb8888:0x0,0x100000000000001 unknown:0x0 nv12:0x0");
        assert_eq!(formats.len(), 3);
        assert_eq!(formats[0].modifier, Modifier::Linear);
        assert_eq!(u64::from(formats[1].modifier), 0x100000000000001);
        assert_eq!(formats[2].code, Fourcc::Nv12);
        assert_eq!(parse_device("226:128"), Some(libc::makedev(226, 128)));
        assert_eq!(parse_device("?"), None);
    }
}
