//! What a surface shows. Each has a `buffer` and a `view` of the same number.

use std::cell::RefCell;
use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use byo::Prop;
use byo::emitter::Emitter;
use smithay::backend::allocator::Buffer;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_callback::WlCallback;
use smithay::reexports::wayland_server::protocol::wl_output::Transform;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::utils::{Logical, Rectangle, Size};
use smithay::wayland::alpha_modifier::AlphaModifierSurfaceCachedState;
use smithay::wayland::compositor::{
    BufferAssignment, Damage, SurfaceAttributes, SurfaceData, with_states,
};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::drm_syncobj::{DrmSyncPoint, DrmSyncobjCachedState};
use smithay::wayland::presentation::{
    PresentationFeedbackCachedState, PresentationFeedbackCallback,
};
use smithay::wayland::single_pixel_buffer::get_single_pixel_buffer;
use smithay::wayland::viewporter::ViewportCachedState;

use crate::color::Colors;
use crate::color_management::Light;
use crate::dmabuf;
use crate::shm::ShmBuffer;
use crate::timing::{self, Waiting};
use crate::turned;

/// Cursors can't be larger.
pub const MAX_CURSOR: i32 = 256;

/// A picture that the GPU still draws.
pub struct GpuWait {
    pub token: RegistrationToken,
    pub client: Client,
    /// Also if the surface is gone, and nobody looks any more.
    pub is_done: Arc<AtomicBool>,
}

#[derive(Debug, Clone)]
enum Pixels {
    Shm(ShmBuffer),
    Gpu(Dmabuf),
    /// A single color, as red, green, blue, alpha.
    Solid([f32; 4]),
}

#[derive(Debug, Clone)]
struct Attached {
    resource: WlBuffer,
    pixels: Pixels,
    /// To tell the client that we are done with it, if it doesn't use the usual way.
    release: Option<DrmSyncPoint>,
}

impl Attached {
    fn new(resource: WlBuffer, release: Option<DrmSyncPoint>) -> Option<Self> {
        let pixels = if let Some(shm) = resource.data::<ShmBuffer>() {
            Pixels::Shm(shm.clone())
        } else if let Ok(dmabuf) = get_dmabuf(&resource) {
            Pixels::Gpu(dmabuf.clone())
        } else {
            Pixels::Solid(get_single_pixel_buffer(&resource).ok()?.rgba32f())
        };
        Some(Self {
            resource,
            pixels,
            release,
        })
    }

    fn size(&self) -> (i32, i32) {
        match &self.pixels {
            Pixels::Shm(shm) => (shm.width, shm.height),
            Pixels::Gpu(dmabuf) => (dmabuf.width() as i32, dmabuf.height() as i32),
            Pixels::Solid(_) => (1, 1),
        }
    }
}

/// What to tell the client when its picture is on the screen.
#[derive(Default)]
pub struct Callbacks {
    pub frame: Vec<WlCallback>,
    pub feedback: Vec<PresentationFeedbackCallback>,
    pub barriers: Vec<Waiting>,
}

impl Callbacks {
    pub fn is_empty(&self) -> bool {
        self.frame.is_empty() && self.feedback.is_empty() && self.barriers.is_empty()
    }

    pub fn append(&mut self, other: &mut Self) {
        self.frame.append(&mut other.frame);
        self.feedback.append(&mut other.feedback);
        self.barriers.append(&mut other.barriers);
    }
}

pub struct Content {
    /// Where the window has its menus on D-Bus.
    pub bus: Vec<byo::Prop>,
    /// Where buttons go in its own title bar
    pub controls: Option<crate::controls::Controls>,
    pub number: u32,
    attached: Option<Attached>,
    /// Those that the compositor may still have to read, by the number of the frame.
    in_use: Vec<(u64, Attached)>,
    frame: u64,
    /// Whether the buffer has to be sent.
    is_new: bool,
    /// Whether there is a `buffer` object.
    is_shown: bool,
    damage: Vec<Rectangle<i32, Logical>>,
    /// Pixels per unit.
    scale: i32,
    /// How the client has turned what is in the buffer
    transform: Transform,
    /// How large it is on the screen.
    pub size: Size<f64, Logical>,
    /// Which part of the buffer is shown, in pixels.
    source: Option<Rectangle<f64, Logical>>,
    colors: Colors,
    light: Light,
    alpha: f32,
    /// Whether the client wants a frame around it, which it can say before it is a window.
    pub is_framed: bool,
    /// Which of the things that someone has opened it is for, which the client can say before, too
    pub token: String,
    /// How many objects of the app say that whoever sees this isn't idle.
    pub keeps_awake: u32,
    pub callbacks: Callbacks,
    /// What tells us that the GPU is done, and whether it has. It may never be.
    waiting: Vec<GpuWait>,
}

impl Content {
    fn new() -> Self {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        Self {
            bus: Vec::new(),
            controls: None,
            number: NUMBER.fetch_add(1, Ordering::Relaxed),
            attached: None,
            in_use: Vec::new(),
            frame: 0,
            is_new: false,
            is_shown: false,
            damage: Vec::new(),
            scale: 1,
            transform: Transform::Normal,
            size: Size::default(),
            source: None,
            colors: Colors::default(),
            light: Light::default(),
            alpha: 1.0,
            is_framed: false,
            token: String::new(),
            keeps_awake: 0,
            callbacks: Callbacks::default(),
            waiting: Vec::new(),
        }
    }

    /// Do something with the content of a surface.
    pub fn with<T>(states: &SurfaceData, f: impl FnOnce(&mut Content) -> T) -> T {
        let content = states.data_map.get_or_insert(|| RefCell::new(Self::new()));
        f(&mut content.borrow_mut())
    }

    pub fn of<T>(surface: &WlSurface, f: impl FnOnce(&mut Content) -> T) -> T {
        with_states(surface, |states| Self::with(states, f))
    }

    pub fn waits_for_gpu(&mut self, wait: GpuWait) {
        self.waiting.retain(|w| !w.is_done.load(Ordering::Relaxed));
        self.waiting.push(wait);
    }

    /// What isn't needed any more, as the surface is gone.
    pub fn stop_waiting(&mut self) -> Vec<GpuWait> {
        // The parent may wait for the same.
        let waiting = self.waiting.drain(..);
        let waiting = waiting.filter(|w| !w.is_done.swap(true, Ordering::Relaxed));
        waiting.collect()
    }

    pub fn has_buffer(&self) -> bool {
        self.attached.is_some()
    }

    /// Take over what the client has committed. X11 apps have pixels where others have units:
    /// `client_scale` of them.
    pub fn commit(&mut self, surface: &WlSurface, states: &SurfaceData, client_scale: f64) {
        self.callbacks
            .barriers
            .extend(timing::take_barrier(surface, states));
        let mut alpha = states.cached_state.get::<AlphaModifierSurfaceCachedState>();
        self.alpha = alpha.current().multiplier_f32().unwrap_or(1.0);
        self.colors = *states.cached_state.get::<Colors>().current();
        self.light = *states.cached_state.get::<Light>().current();
        let mut attributes = states.cached_state.get::<SurfaceAttributes>();
        let attributes = attributes.current();
        self.scale = attributes.buffer_scale.max(1);
        self.transform = attributes.buffer_transform;
        let viewport = *states.cached_state.get::<ViewportCachedState>().current();
        let is_attached = match attributes.buffer.take() {
            Some(BufferAssignment::NewBuffer(buffer)) => {
                let mut sync = states.cached_state.get::<DrmSyncobjCachedState>();
                let release = sync.current().release_point.take();
                self.attached = Attached::new(buffer, release);
                true
            }
            Some(BufferAssignment::Removed) => {
                self.attached = None;
                false
            }
            None => false,
        };
        self.callbacks.frame.append(&mut attributes.frame_callbacks);
        let mut feedback = states.cached_state.get::<PresentationFeedbackCachedState>();
        // What was there before won't be seen any more.
        let old = std::mem::take(&mut self.callbacks.feedback);
        old.into_iter().for_each(|f| f.discarded());
        self.callbacks
            .feedback
            .append(&mut feedback.current().callbacks);

        let damage = std::mem::take(&mut attributes.damage);
        let Some(attached) = &self.attached else {
            self.damage.clear();
            return;
        };
        let scale = self.scale as f64 * client_scale;
        let (width, height) = attached.size();
        let transform = self.transform;
        let upright = turned::size(transform, (width as f64, height as f64).into());
        let full = upright.downscale(scale);
        // Both are in pixels of the upright picture.
        // Smithay only converts the size of the surface for X11 apps, and not this.
        let source = viewport.src.map(|src| {
            let scale = self.scale as f64;
            Rectangle::new(src.loc.upscale(scale), src.size.upscale(scale))
        });
        let pixels = source.unwrap_or(Rectangle::from_size(full.upscale(scale)));
        self.size = match viewport.dst {
            Some(size) => size.to_f64(),
            None => pixels.size.downscale(scale),
        };
        self.source = viewport
            .src
            .map(|_| turned::to_buffer(transform, pixels, upright));

        if is_attached {
            self.frame += 1;
            self.is_new = true;
            self.in_use.push((self.frame, attached.clone()));
            let bounds = Rectangle::from_size(Size::<i32, Logical>::from((width, height)));
            let size = self.size;
            let damage = damage.into_iter().filter_map(|damage| {
                let rect = match damage {
                    Damage::Buffer(r) => {
                        Rectangle::new((r.loc.x, r.loc.y).into(), (r.size.w, r.size.h).into())
                    }
                    Damage::Surface(r) => {
                        let x = pixels.size.w / size.w.max(1.0);
                        let y = pixels.size.h / size.h.max(1.0);
                        let (loc, end) = (r.loc.to_f64(), (r.loc.to_f64() + r.size.to_f64()));
                        let loc = ((loc.x * x + pixels.loc.x), (loc.y * y + pixels.loc.y));
                        let end = ((end.x * x + pixels.loc.x), (end.y * y + pixels.loc.y));
                        let limit = |v: f64| v.clamp(-1e9, 1e9) as i32;
                        // Scaling mixes neighbors.
                        let margin = if x == x.trunc() && y == y.trunc() {
                            0
                        } else {
                            1
                        };
                        let loc = (limit(loc.0.floor()) - margin, limit(loc.1.floor()) - margin);
                        let end = (limit(end.0.ceil()) + margin, limit(end.1.ceil()) + margin);
                        let rect = Rectangle::<i32, Logical>::from_extremities(loc, end);
                        turned::to_buffer(transform, rect.to_f64(), upright).to_i32_round()
                    }
                };
                // `None` if it is outside.
                rect.intersection(bounds)
            });
            self.damage.extend(damage);
        }
    }

    /// The compositor has read all frames up to this one.
    pub fn release(&mut self, frame: u64) {
        let count = self.in_use.iter().take_while(|(f, _)| *f <= frame).count();
        let done: Vec<_> = self.in_use.drain(..count).collect();
        let mut released: Vec<WlBuffer> = Vec::new();
        for (_, attached) in done {
            if let Some(point) = attached.release {
                if let Err(e) = point.signal() {
                    tracing::warn!("can't give a buffer back: {e}");
                }
                continue;
            }
            let resource = attached.resource;
            let is_used = self.in_use.iter().any(|(_, a)| a.resource == resource);
            if !is_used && !released.contains(&resource) {
                resource.release();
                released.push(resource);
            }
        }
    }

    /// The surface is gone, but something could still have a reference to it.
    pub fn let_go(&mut self) {
        self.attached = None;
        self.release(u64::MAX);
    }

    /// Whether its pixels have no alpha.
    pub fn is_opaque(&self) -> bool {
        let Some(attached) = &self.attached else {
            return false;
        };
        self.alpha >= 1.0
            && match &attached.pixels {
                Pixels::Shm(shm) => shm.format.starts_with('x'),
                Pixels::Gpu(dmabuf) => !dmabuf::has_alpha(dmabuf.format().code),
                Pixels::Solid(_) => false,
            }
    }

    pub fn buffer_id(&self) -> String {
        format!("s{}", self.number)
    }

    pub fn view_id(&self) -> String {
        format!("v{}", self.number)
    }

    /// Send the picture, if it is a new one.
    pub fn write_buffer<W: Write>(&mut self, em: &mut Emitter<W>) -> io::Result<()> {
        if !std::mem::take(&mut self.is_new) {
            return Ok(());
        }
        let damage = std::mem::take(&mut self.damage);
        let Some(attached) = &self.attached else {
            return Ok(());
        };
        let mut props = match &attached.pixels {
            Pixels::Shm(shm) => vec![
                Prop::val("path", shm.path()),
                Prop::val("offset", shm.offsets()),
                Prop::val("stride", shm.strides()),
                Prop::val("format", shm.format),
            ],
            Pixels::Gpu(dmabuf) => dmabuf::props(dmabuf),
            // There is nothing that anyone would read.
            Pixels::Solid(_) => return self.hide(em),
        };
        let (width, height) = attached.size();
        props.push(Prop::val("width", width.to_string()));
        props.push(Prop::val("height", height.to_string()));
        props.extend(self.colors.props());
        props.extend(self.light.props());
        props.push(Prop::val("frame", self.frame.to_string()));
        if !damage.is_empty() {
            let rects = damage.iter().map(|r| {
                let (loc, size) = (r.loc, r.size);
                format!("{} {} {} {}", loc.x, loc.y, size.w, size.h)
            });
            props.push(Prop::val("damage", rects.collect::<Vec<_>>().join(" ")));
        }
        self.is_shown = true;
        em.upsert("buffer", &self.buffer_id(), &props)
    }

    /// The next time, the picture is sent even if it isn't new.
    pub fn send_again(&mut self) {
        self.is_new = self.attached.is_some();
    }

    /// The buffer isn't needed any more.
    pub fn hide<W: Write>(&mut self, em: &mut Emitter<W>) -> io::Result<()> {
        // If it is shown again, that is needed.
        let is_kept = matches!(&self.attached, Some(a) if !matches!(a.pixels, Pixels::Solid(_)));
        self.release(self.frame - u64::from(is_kept));
        self.is_new = is_kept;
        match std::mem::take(&mut self.is_shown) {
            true => em.destroy("buffer", &self.buffer_id()),
            false => Ok(()),
        }
    }

    /// Props that put its view somewhere, upright.
    pub fn placed(&self, rect: Rectangle<f64, Logical>) -> Vec<Prop> {
        turned::place(self.transform, rect)
    }

    /// The side of its view that is at the bottom
    pub fn bottom(&self) -> char {
        turned::bottom(self.transform)
    }

    /// Props that make a view show it.
    pub fn picture(&self) -> Vec<Prop> {
        let mut props = self.pixels();
        if self.alpha < 1.0 {
            props.push(Prop::val("opacity", format!("{}", self.alpha)));
        }
        props
    }

    fn pixels(&self) -> Vec<Prop> {
        match self.attached.as_ref().map(|a| &a.pixels) {
            Some(Pixels::Solid([r, g, b, a])) => {
                // Colors are multiplied by alpha.
                let part = |v: &f32| (v / a.max(1e-6) * 255.0).round().clamp(0.0, 255.0) as u8;
                let alpha = (a * 255.0).round() as u8;
                let (r, g, b) = (part(r), part(g), part(b));
                let color = format!("#{r:02x}{g:02x}{b:02x}{alpha:02x}");
                vec![Prop::val("background-color", color)]
            }
            Some(Pixels::Shm(_) | Pixels::Gpu(_)) => {
                let image = format!("$buf({})", self.buffer_id());
                let mut props = vec![Prop::val("background-image", image)];
                if let Some(Rectangle { loc, size }) = self.source {
                    let source = format!("{} {} {} {}", loc.x, loc.y, size.w, size.h);
                    props.push(Prop::val("background-image-source", source));
                }
                props
            }
            None => Vec::new(),
        }
    }

    /// As a mouse cursor, if there is a picture.
    pub fn cursor(&self, hotspot: (i32, i32)) -> Option<String> {
        let attached = self.attached.as_ref()?;
        if matches!(attached.pixels, Pixels::Gpu(_)) {
            // The compositor can't read these.
            return Some("default".to_owned());
        }
        let (width, height) = attached.size();
        if !matches!(attached.pixels, Pixels::Shm(_)) || width.max(height) > MAX_CURSOR {
            return None;
        }
        // From units to pixels.
        let shown = Rectangle::from_size((width as f64, height as f64).into());
        let shown = self.source.unwrap_or(shown);
        let pixel = |v: i32, size: f64, start: f64, length: f64, most: i32| {
            let pixel = start + v as f64 * length / size.max(1.0);
            (pixel.round() as i32).clamp(0, most - 1)
        };
        let (loc, size) = (shown.loc, shown.size);
        let x = pixel(hotspot.0, self.size.w, loc.x, size.w, width);
        let y = pixel(hotspot.1, self.size.h, loc.y, size.h, height);
        Some(format!("$buf({}) {x} {y}", self.buffer_id()))
    }
}
