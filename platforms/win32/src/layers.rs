//! Window background layers in client pixels. A render target belongs to
//! one UI thread and one HWND. Native children remain above the scene.
use super::*;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct2D::{Common::*, *};

const TIMER: usize = 0x4259;
thread_local! {static SCENES:RefCell<HashMap<HWND,Scene>>=RefCell::new(HashMap::new());}

#[derive(Clone, Copy, PartialEq)]
struct Frame {
    geometry: [f32; 4],
    opacity: f32,
}

pub struct Layer {
    id: String,
    color: u32,
    from: Frame,
    to: Frame,
    start: Instant,
    duration: Duration,
}

impl Layer {
    pub fn new(node: &Node, bounds: [i32; 4]) -> Option<Self> {
        let raw = prop(node, "background-color").strip_prefix('#')?;
        if raw.len() != 6 {
            return None;
        }
        let color = u32::from_str_radix(raw, 16).ok()?;
        let to = Frame {
            geometry: bounds.map(|x| x as f32),
            opacity: number(node, "opacity").unwrap_or(1.).clamp(0., 1.) as f32,
        };
        let ms = prop(node, "transition")
            .split(',')
            .filter_map(|part| {
                let mut words = part.split_whitespace();
                if !matches!(
                    words.next()?,
                    "left" | "top" | "width" | "height" | "opacity"
                ) {
                    return None;
                }
                words.next()?.strip_suffix("ms")?.parse::<u64>().ok()
            })
            .max()
            .unwrap_or(0)
            .min(10000);
        Some(Self {
            id: node.id.clone(),
            color,
            from: to,
            to,
            start: Instant::now(),
            duration: Duration::from_millis(ms),
        })
    }
    fn active(&self, now: Instant) -> bool {
        self.from != self.to && now.saturating_duration_since(self.start) < self.duration
    }
    fn frame(&self, now: Instant) -> Frame {
        if !self.active(now) {
            return self.to;
        }
        let t =
            now.saturating_duration_since(self.start).as_secs_f32() / self.duration.as_secs_f32();
        let mix = |a: f32, b: f32| a + (b - a) * (1. - (1. - t).powi(3));
        Frame {
            geometry: std::array::from_fn(|i| mix(self.from.geometry[i], self.to.geometry[i])),
            opacity: mix(self.from.opacity, self.to.opacity),
        }
    }
}

#[derive(Default)]
struct Scene {
    layers: Vec<Layer>,
    target: Option<ID2D1HwndRenderTarget>,
    fallback: bool,
}
pub fn update(h: HWND, mut layers: Vec<Layer>) {
    if layers.is_empty() {
        remove(h);
        return;
    }
    let now = Instant::now();
    let mut animate = 1i32;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut animate as *mut i32).cast(),
            0,
        );
    }
    SCENES.with_borrow_mut(|scenes| {
        let scene = scenes.entry(h).or_insert_with(|| Scene {
            fallback: std::env::var("BYO_WIN32_RENDERER").as_deref() == Ok("gdi"),
            ..Default::default()
        });
        for layer in &mut layers {
            if animate != 0
                && let Some(old) = scene.layers.iter().find(|o| o.id == layer.id)
            {
                if layer.to == old.to {
                    layer.from = old.from;
                    layer.start = old.start;
                } else {
                    layer.from = old.frame(now);
                }
            }
        }
        scene.layers = layers;
        if scene.layers.iter().any(|l| l.active(now)) {
            unsafe {
                SetTimer(h, TIMER, 16, None);
            }
        }
    });
    unsafe {
        InvalidateRect(h, null_mut(), 0);
    }
}
pub fn remove(h: HWND) {
    if SCENES.with_borrow_mut(|scenes| scenes.remove(&h)).is_some() {
        unsafe {
            KillTimer(h, TIMER);
            InvalidateRect(h, null_mut(), 1);
        }
    }
}
pub fn tick(h: HWND, id: usize) -> bool {
    if id != TIMER {
        return false;
    }
    unsafe {
        InvalidateRect(h, null_mut(), 0);
    }
    true
}
fn color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 255) as f32 / 255.,
        g: ((rgb >> 8) & 255) as f32 / 255.,
        b: (rgb & 255) as f32 / 255.,
        a,
    }
}
fn bgr(rgb: u32) -> u32 {
    (rgb & 255) << 16 | rgb & 0xff00 | (rgb >> 16) & 255
}

impl Scene {
    fn accelerated(
        &mut self,
        h: HWND,
        size: D2D_SIZE_U,
        now: Instant,
        bg: u32,
    ) -> windows::core::Result<()> {
        unsafe {
            if self.target.is_none() {
                let factory: ID2D1Factory =
                    D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
                self.target = Some(factory.CreateHwndRenderTarget(
                    &D2D1_RENDER_TARGET_PROPERTIES {
                        dpiX: 96.,
                        dpiY: 96.,
                        ..Default::default()
                    },
                    &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                        hwnd: windows::Win32::Foundation::HWND(h),
                        pixelSize: size,
                        ..Default::default()
                    },
                )?);
            }
            let target = self.target.as_ref().unwrap();
            let old = target.GetPixelSize();
            if old.width != size.width || old.height != size.height {
                target.Resize(&size)?;
            }
            let brush = target.CreateSolidColorBrush(&color(0, 1.), None)?;
            target.BeginDraw();
            target.Clear(Some(&color(bgr(bg), 1.)));
            for layer in &self.layers {
                let frame = layer.frame(now);
                let [left, top, w, h] = frame.geometry;
                brush.SetColor(&color(layer.color, frame.opacity));
                target.FillRectangle(
                    &D2D_RECT_F {
                        left,
                        top,
                        right: left + w,
                        bottom: top + h,
                    },
                    &brush,
                );
            }
            target.EndDraw(None, None)
        }
    }
    fn software(&self, dc: HDC, rect: &RECT, now: Instant, bg: u32) {
        unsafe {
            FillRect(dc, rect, GetSysColorBrush(COLOR_BTNFACE));
            for layer in &self.layers {
                let frame = layer.frame(now);
                let [x, y, w, h] = frame.geometry.map(|v| v.round() as i32);
                let rgb = bgr(layer.color);
                let channel = |shift: u32| {
                    ((((rgb >> shift) & 255) as f32 * frame.opacity
                        + ((bg >> shift) & 255) as f32 * (1. - frame.opacity))
                        as u32)
                        << shift
                };
                let brush = CreateSolidBrush(channel(0) | channel(8) | channel(16));
                FillRect(
                    dc,
                    &RECT {
                        left: x,
                        top: y,
                        right: x.saturating_add(w),
                        bottom: y.saturating_add(h),
                    },
                    brush,
                );
                DeleteObject(brush);
            }
        }
    }
}
pub fn paint(h: HWND) -> bool {
    // Do not hold a RefCell borrow across calls into Direct2D or the driver.
    let Some(mut scene) = SCENES.with_borrow_mut(|scenes| scenes.remove(&h)) else {
        return false;
    };
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        let mut rect = RECT::default();
        GetClientRect(h, &mut rect);
        let now = Instant::now();
        if !scene.layers.iter().any(|l| l.active(now)) {
            KillTimer(h, TIMER);
        }
        if rect.right > 0 && rect.bottom > 0 {
            let size = D2D_SIZE_U {
                width: rect.right as u32,
                height: rect.bottom as u32,
            };
            let bg = GetSysColor(COLOR_BTNFACE);
            if !scene.fallback
                && let Err(error) = scene.accelerated(h, size, now, bg)
            {
                scene.target = None;
                scene.fallback = error.code() != windows::Win32::Foundation::D2DERR_RECREATE_TARGET;
            }
            if scene.target.is_none() {
                scene.software(dc, &rect, now, bg);
            }
        }
        EndPaint(h, &ps);
    }
    SCENES.with_borrow_mut(|scenes| scenes.insert(h, scene));
    true
}

#[test]
fn tween_finishes_at_requested_geometry() {
    let start = Instant::now();
    let from = Frame {
        geometry: [0.; 4],
        opacity: 0.,
    };
    let to = Frame {
        geometry: [10., 20., 100., 40.],
        opacity: 1.,
    };
    let layer = Layer {
        id: "test".into(),
        color: 0,
        from,
        to,
        start,
        duration: Duration::from_millis(200),
    };
    let mid = layer.frame(start + Duration::from_millis(100));
    assert!(mid.geometry[2] > 0. && mid.geometry[2] < 100.);
    assert!(mid.opacity > 0. && mid.opacity < 1.);
    assert!(layer.frame(start + Duration::from_millis(200)) == to);
}

#[cfg(test)]
pub fn backend(h: HWND) -> &'static str {
    SCENES.with_borrow(|scenes| {
        if scenes[&h].target.is_some() {
            "Direct2D"
        } else {
            "GDI"
        }
    })
}
