//! Pictures that Direct2D draws and the compositor of WinUI shows

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use byo_compositor::engine::NodeId;
use byo_host_win32::draw::{self, Cache, Painter, WHITE};
use byo_host_win32::geometry::Affine;
use byo_host_win32::gpu::Gpu;
use byo_host_win32::scene::Scene;
use byo_host_win32::text::Fonts;
use byo_winui_bindings::*;
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET,
};
use windows_core::{Error, GUID, IUnknown, Interface, Result, interface_decl};

use crate::plan::{Item, Portion};

interface_decl! {
    unsafe trait ICompositorInterop(ICompositorInterop_Vtbl, ICompositorInterop_Impl): IUnknown = 0xFAB19398_6D19_4D8A_B752_8F096C396069 {
        unsafe fn create_graphics_device(&self, device: *mut core::ffi::c_void, result: *mut *mut core::ffi::c_void) -> Result<()>;
    }
}
interface_decl! {
    unsafe trait ISurfaceInterop(ISurfaceInterop_Vtbl, ISurfaceInterop_Impl): IUnknown = 0x2D6355C2_AD57_4EAE_92E4_4C3EFF65D578 {
        unsafe fn begin_draw(&self, rect: *const RECT, iid: *const GUID, object: *mut *mut core::ffi::c_void, offset: *mut POINT) -> Result<()>;
        unsafe fn end_draw(&self) -> Result<()>;
        unsafe fn resize(&self, size: SIZE) -> Result<()>;
    }
}

/// All that it takes to draw
pub struct Ink {
    pub compositor: ICompositor,
    pub fonts: Fonts,
    gpu: Gpu,
    device: Option<Device>,
}

struct Device {
    graphics: ICompositionGraphicsDevice,
    cache: Rc<RefCell<Cache>>,
}

/// The graphics card is gone, so all pictures have to be made again.
pub fn is_lost(e: &Error) -> bool {
    [
        D2DERR_RECREATE_TARGET,
        DXGI_ERROR_DEVICE_REMOVED,
        DXGI_ERROR_DEVICE_RESET,
        DXGI_ERROR_DEVICE_HUNG,
    ]
    .contains(&e.code())
}

/// What a picture is of
pub struct Subject<'a> {
    pub scene: &'a Scene,
    /// Those whose background is left out
    pub clear: &'a HashSet<NodeId>,
    pub scale: f32,
}

impl Ink {
    pub fn new() -> Result<Self> {
        Ok(Self {
            compositor: CompositionTarget::GetCompositorForCurrentThread()?.cast()?,
            fonts: Fonts::new()?,
            gpu: Gpu::new()?,
            device: None,
        })
    }

    fn device(&mut self) -> Result<&Device> {
        if self.device.is_none() {
            let (d2d, cache) = self.gpu.drawing().ok_or_else(Error::empty)?;
            let mut graphics = std::ptr::null_mut();
            let interop = self.compositor.cast::<ICompositorInterop>()?;
            // SAFETY: the device lives as long as the call, and what comes back is ours.
            let graphics = unsafe {
                interop.create_graphics_device(d2d.as_raw(), &mut graphics)?;
                if graphics.is_null() {
                    return Err(Error::empty());
                }
                CompositionGraphicsDevice::from_raw(graphics)
            };
            self.device = Some(Device {
                graphics: graphics.cast()?,
                cache,
            });
        }
        self.device.as_ref().ok_or_else(Error::empty)
    }

    /// Make everything again with the next picture.
    pub fn lose(&mut self) {
        self.device = None;
        self.gpu.lose();
    }

    /// Nothing uses this picture of the engine any more.
    pub fn forget(&mut self, image: u64) {
        if let Some(device) = &self.device {
            device.cache.borrow_mut().forget(image);
        }
    }

    /// Something will be drawn. What hasn't been used for long is given back.
    pub fn next_turn(&mut self) {
        if let Some(device) = &self.device {
            device.cache.borrow_mut().next_turn();
        }
    }

    pub fn surface(&mut self, [width, height]: [i32; 2]) -> Result<CompositionDrawingSurface> {
        self.device()?.graphics.CreateDrawingSurface(
            Size {
                width: width as f32,
                height: height as f32,
            },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )
    }

    /// Draw all of a picture. Each item has its place from the corner of that.
    pub fn draw(
        &mut self,
        surface: &CompositionDrawingSurface,
        [width, height]: [i32; 2],
        subject: &Subject,
        items: &[Item],
    ) -> Result<()> {
        let cache = self.device()?.cache.clone();
        let inner: ISurfaceInterop = surface.cast()?;
        let (mut context, mut at) = (std::ptr::null_mut(), POINT::default());
        // SAFETY: all pointers are to values of ours, and what comes back is ours. It is the kind that was asked for.
        let context = unsafe {
            inner.begin_draw(
                std::ptr::null(),
                &ID2D1DeviceContext::IID,
                &mut context,
                &mut at,
            )?;
            if context.is_null() {
                let _ = inner.end_draw();
                return Err(Error::empty());
            }
            ID2D1DeviceContext::from_raw(context)
        };
        let all: Vec<(NodeId, Affine, draw::Portion)> = items
            .iter()
            .map(|item| {
                let portion = match item.portion {
                    Portion::Whole => draw::Portion::Whole,
                    Portion::Below => draw::Portion::Below,
                    Portion::Above => draw::Portion::Above,
                };
                (item.id, item.to, portion)
            })
            .collect();
        if let Ok(target) = context.cast() {
            let mut cache = cache.borrow_mut();
            let mut painter = Painter {
                gpu: &self.gpu,
                scene: subject.scene,
                fonts: &self.fonts,
                native: None,
                clear: Some(subject.clear),
                cache: &mut cache,
                target,
                size: [width, height].map(|v| v.max(1) as u32),
                scale: subject.scale,
                behind: WHITE,
            };
            // Small pictures share a large one, so there is an offset.
            painter.parts([at.x, at.y, width, height], &all);
        }
        drop(context);
        // SAFETY: nothing uses the context any more.
        unsafe { inner.end_draw() }
    }

    /// Something that shows a picture
    pub fn sprite(&self, surface: &CompositionDrawingSurface) -> Result<SpriteVisual> {
        let brush = self
            .compositor
            .CreateSurfaceBrushWithSurface(&surface.cast::<ICompositionSurface>()?)?;
        brush.SetStretch(CompositionStretch::Fill)?;
        let sprite = self.compositor.CreateSpriteVisual()?;
        sprite.SetBrush(&brush)?;
        Ok(sprite)
    }
}
