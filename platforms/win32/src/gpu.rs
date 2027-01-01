//! What Direct2D draws into: the frames of a window, and pictures for it

use std::cell::RefCell;
use std::mem::ManuallyDrop;
use std::rc::Rc;

use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, DXGI_STATUS_OCCLUDED, HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{Interface, Result, s, w};

use crate::draw::Cache;

/// The size that Windows calls 100 %
pub const DPI: f32 = 96.0;

/// `BYO_HOST_RENDERER` can be `warp` or `hwnd`, to try out what is only used if a computer has nothing better.
fn wanted() -> String {
    std::env::var("BYO_HOST_RENDERER").unwrap_or_default()
}

/// Wine says that it draws layers, but only leaves them out.
pub fn is_wine() -> bool {
    // SAFETY: ntdll is always there, and nothing is called.
    unsafe {
        GetModuleHandleW(w!("ntdll.dll"))
            .is_ok_and(|ntdll| GetProcAddress(ntdll, s!("wine_get_version")).is_some())
    }
}

/// One for all windows
pub struct Gpu {
    pub factory: ID2D1Factory1,
    device: Option<Device>,
    /// How often a device couldn't be made, or went away
    failures: u32,
    pub has_layers: bool,
}

struct Device {
    d3d: ID3D11Device,
    d2d: ID2D1Device,
    cache: Rc<RefCell<Cache>>,
}

/// After that many, there are only the simpler targets.
const MOST_FAILURES: u32 = 5;

/// What a window shows
pub struct Surface {
    kind: Kind,
    /// Pictures that this one can draw
    pub cache: Rc<RefCell<Cache>>,
}

enum Kind {
    Swap {
        chain: IDXGISwapChain1,
        context: ID2D1DeviceContext,
    },
    Window(ID2D1HwndRenderTarget),
}

pub fn format(alpha: D2D1_ALPHA_MODE) -> D2D1_PIXEL_FORMAT {
    D2D1_PIXEL_FORMAT {
        format: DXGI_FORMAT_B8G8R8A8_UNORM,
        alphaMode: alpha,
    }
}

impl Gpu {
    pub fn new() -> Result<Self> {
        // SAFETY: there is only one thread that draws.
        let factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let mut new = Self {
            factory,
            device: None,
            failures: 0,
            has_layers: !is_wine(),
        };
        if wanted() == "hwnd" {
            new.failures = MOST_FAILURES;
        }
        Ok(new)
    }

    fn device(&mut self) -> Option<&Device> {
        if self.device.is_none() && self.failures < MOST_FAILURES {
            match self.new_device() {
                Ok(device) => self.device = Some(device),
                Err(e) => {
                    eprintln!("Direct3D isn’t available: {e}");
                    self.failures = MOST_FAILURES;
                }
            }
        }
        self.device.as_ref()
    }

    /// The device that all pictures come from, and those that it has, for a host that shows them by other means
    pub fn drawing(&mut self) -> Option<(ID2D1Device, Rc<RefCell<Cache>>)> {
        let device = self.device()?;
        Some((device.d2d.clone(), device.cache.clone()))
    }

    fn new_device(&self) -> Result<Device> {
        let make = |kind: D3D_DRIVER_TYPE| {
            let mut device = None;
            // SAFETY: the pointer is to a value of ours.
            unsafe {
                D3D11CreateDevice(
                    None::<&IDXGIAdapter>,
                    kind,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    None,
                )?;
            }
            device.ok_or_else(windows::core::Error::empty)
        };
        let d3d: ID3D11Device = match wanted().as_str() {
            "warp" => make(D3D_DRIVER_TYPE_WARP)?,
            _ => make(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| make(D3D_DRIVER_TYPE_WARP))?,
        };
        let dxgi: IDXGIDevice = d3d.cast()?;
        // SAFETY: the device lives as long as the call.
        let d2d = unsafe { self.factory.CreateDevice(&dxgi)? };
        Ok(Device {
            d3d,
            d2d,
            cache: Rc::default(),
        })
    }

    /// `is_glass`: what isn't drawn shows the frame of the window. Only the older kind of target can do that.
    pub fn surface(&mut self, window: HWND, size: [u32; 2], is_glass: bool) -> Result<Surface> {
        if !is_glass && let Some(device) = self.device() {
            match swap(device, window, size) {
                Ok(surface) => return Ok(surface),
                Err(e) => {
                    eprintln!("DXGI can’t draw into a window: {e}");
                    self.failures = MOST_FAILURES;
                    self.device = None;
                }
            }
        }
        let alpha = match is_glass {
            true => D2D1_ALPHA_MODE_PREMULTIPLIED,
            false => D2D1_ALPHA_MODE_IGNORE,
        };
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: format(alpha),
            dpiX: DPI,
            dpiY: DPI,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let of_window = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: window,
            pixelSize: size_u(size),
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        // SAFETY: both structures live as long as the call.
        let target = unsafe {
            self.factory
                .CreateHwndRenderTarget(&properties, &of_window)?
        };
        Ok(Surface {
            kind: Kind::Window(target),
            cache: Rc::default(),
        })
    }

    /// The graphics card is gone, or its driver is new. All that it had is made again.
    pub fn lose(&mut self) {
        self.device = None;
        self.failures += 1;
    }
}

fn size_u([width, height]: [u32; 2]) -> D2D_SIZE_U {
    D2D_SIZE_U { width, height }
}

fn swap(device: &Device, window: HWND, [width, height]: [u32; 2]) -> Result<Surface> {
    let wanted = DXGI_SWAP_CHAIN_DESC1 {
        Width: width,
        Height: height,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        // While people change the size, nothing is stretched.
        Scaling: DXGI_SCALING_NONE,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        AlphaMode: DXGI_ALPHA_MODE_IGNORE,
        ..Default::default()
    };
    let dxgi: IDXGIDevice = device.d3d.cast()?;
    // SAFETY: only calls with values that live long enough
    unsafe {
        let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
        let chain = factory.CreateSwapChainForHwnd(
            &device.d3d,
            window,
            &wanted,
            None,
            None::<&IDXGIOutput>,
        )?;
        let _ = factory
            .MakeWindowAssociation(window, DXGI_MWA_NO_WINDOW_CHANGES | DXGI_MWA_NO_ALT_ENTER);
        let context = device
            .d2d
            .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
        set_target(&chain, &context)?;
        Ok(Surface {
            kind: Kind::Swap { chain, context },
            cache: device.cache.clone(),
        })
    }
}

fn set_target(chain: &IDXGISwapChain1, context: &ID2D1DeviceContext) -> Result<()> {
    let properties = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: format(D2D1_ALPHA_MODE_IGNORE),
        dpiX: DPI,
        dpiY: DPI,
        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        colorContext: ManuallyDrop::new(None),
    };
    // SAFETY: only calls with values that live long enough
    unsafe {
        let buffer: IDXGISurface = chain.GetBuffer(0)?;
        let bitmap = context.CreateBitmapFromDxgiSurface(&buffer, Some(&properties))?;
        context.SetTarget(&bitmap);
    }
    Ok(())
}

/// How it went with a frame
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Yes,
    /// Nobody can see the window, so nothing has waited for the display.
    Hidden,
    /// It has to be made again.
    Lost,
}

impl Surface {
    pub fn target(&self) -> Result<ID2D1RenderTarget> {
        match &self.kind {
            Kind::Swap { context, .. } => context.cast(),
            Kind::Window(target) => target.cast(),
        }
    }

    pub fn resize(&self, size: [u32; 2]) -> Result<()> {
        // SAFETY: nothing else holds the buffers after `SetTarget`.
        unsafe {
            match &self.kind {
                Kind::Swap { chain, context } => {
                    context.SetTarget(None::<&ID2D1Image>);
                    let none = DXGI_SWAP_CHAIN_FLAG(0);
                    chain.ResizeBuffers(0, size[0], size[1], DXGI_FORMAT_UNKNOWN, none)?;
                    set_target(chain, context)
                }
                Kind::Window(target) => target.Resize(&size_u(size)),
            }
        }
    }

    /// Show what was drawn. `waits`: not before the display is ready for it.
    pub fn show(&self, drawn: Result<()>, waits: bool) -> Shown {
        if let Err(e) = drawn {
            if e.code() != D2DERR_RECREATE_TARGET {
                eprintln!("Direct2D couldn’t draw: {e}");
            }
            return Shown::Lost;
        }
        // SAFETY: only calls
        unsafe {
            match &self.kind {
                Kind::Swap { chain, .. } => {
                    let done = chain.Present(u32::from(waits), DXGI_PRESENT(0));
                    match done {
                        DXGI_STATUS_OCCLUDED => Shown::Hidden,
                        _ if done.is_err() => Shown::Lost,
                        _ => Shown::Yes,
                    }
                }
                Kind::Window(target) => match target.CheckWindowState() {
                    D2D1_WINDOW_STATE_OCCLUDED => Shown::Hidden,
                    _ => Shown::Yes,
                },
            }
        }
    }
}
