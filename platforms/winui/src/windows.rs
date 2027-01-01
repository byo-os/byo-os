//! For now: whether WinUI 3 works from Rust: Mica, native controls, and something drawn by us between them
use byo_winui_bindings::*;
use std::cell::RefCell;
use windows::Win32::Foundation::{POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Storage::Packaging::Appx::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::HiDpi::*;
use windows_core::*;

interface_decl! {
    unsafe trait ICompositorInterop(ICompositorInterop_Vtbl, ICompositorInterop_Impl): IUnknown = 0xFAB19398_6D19_4D8A_B752_8F096C396069 {
        unsafe fn CreateGraphicsDevice(&self, device: *mut core::ffi::c_void, result: *mut *mut core::ffi::c_void) -> Result<()>;
    }
}
interface_decl! {
    unsafe trait ISurfaceInterop(ISurfaceInterop_Vtbl, ISurfaceInterop_Impl): IUnknown = 0x2D6355C2_AD57_4EAE_92E4_4C3EFF65D578 {
        unsafe fn BeginDraw(&self, rect: *const RECT, iid: *const GUID, object: *mut *mut core::ffi::c_void, offset: *mut POINT) -> Result<()>;
        unsafe fn EndDraw(&self) -> Result<()>;
        unsafe fn Resize(&self, size: SIZE) -> Result<()>;
    }
}

struct App(XamlControlsXamlMetaDataProvider);
implement_decl! { #[compose] impl App as App_Impl: [IApplicationOverrides, IXamlMetadataProvider] }

impl IApplicationOverrides_Impl for App_Impl {
    fn OnLaunched(&self, _: Ref<LaunchActivatedEventArgs>) -> Result<()> {
        eprintln!("launched");
        open().inspect_err(|e| eprintln!("open: {e:?}"))
    }
}
impl IXamlMetadataProvider_Impl for App_Impl {
    fn GetXamlType(&self, t: &TypeName) -> Result<IXamlType> {
        self.0.cast::<IXamlMetadataProvider>()?.GetXamlType(t)
    }
    fn GetXamlTypeByFullName(&self, n: &HSTRING) -> Result<IXamlType> {
        self.0
            .cast::<IXamlMetadataProvider>()?
            .GetXamlTypeByFullName(&n.to_string_lossy())
    }
    fn GetXmlnsDefinitions(&self) -> Result<Array<XmlnsDefinition>> {
        self.0
            .cast::<IXamlMetadataProvider>()?
            .GetXmlnsDefinitions()
    }
}

thread_local!(static KEPT: RefCell<Vec<IInspectable>> = RefCell::default());

fn put(canvas: &Canvas, what: &impl Interface, x: f64, y: f64, w: f64, h: f64) -> Result<()> {
    let element: UIElement = what.cast()?;
    let frame: IFrameworkElement = what.cast()?;
    Canvas::SetLeft(&element, x)?;
    Canvas::SetTop(&element, y)?;
    frame.SetWidth(w)?;
    frame.SetHeight(h)?;
    canvas.cast::<IPanel>()?.Children()?.Append(&element)
}

fn open() -> Result<()> {
    let app = Application::Current()?;
    let resources: ResourceDictionary = XamlControlsResources::new()?.cast()?;
    app.cast::<IApplication>()?
        .Resources()?
        .cast::<IResourceDictionary>()?
        .MergedDictionaries()?
        .Append(&resources)?;
    eprintln!("resources");
    let window = Window::new()?;
    window.cast::<IWindow>()?.SetTitle("WinUI from Rust")?;
    window
        .cast::<IWindow2>()?
        .SetSystemBackdrop(&MicaBackdrop::new()?.cast::<SystemBackdrop>()?)?;
    window
        .cast::<IWindow>()?
        .SetExtendsContentIntoTitleBar(true)?;
    let canvas = Canvas::new()?;
    let button = Button::new()?;
    button
        .cast::<IContentControl>()?
        .SetContent(&IInspectable::from(PropertyValue::CreateString(
            "Press me",
        )?))?;
    let switch = ToggleSwitch::new()?;
    let slider = Slider::new()?;
    put(&canvas, &drawn()?, 20.0, 60.0, 400.0, 200.0)?;
    put(&canvas, &button, 40.0, 80.0, 160.0, 40.0)?;
    put(&canvas, &switch, 40.0, 130.0, 160.0, 40.0)?;
    put(&canvas, &slider, 40.0, 180.0, 300.0, 40.0)?;
    window
        .cast::<IWindow>()?
        .SetContent(&canvas.cast::<UIElement>()?)?;
    window.cast::<IWindow>()?.Activate()?;
    KEPT.with_borrow_mut(|k| k.push(window.cast().unwrap()));
    eprintln!("shown");
    Ok(())
}

/// A box that Direct2D draws into a surface
fn drawn() -> Result<Canvas> {
    let holder = Canvas::new()?;
    let element: UIElement = holder.cast()?;
    let compositor = ElementCompositionPreview::GetElementVisual(&element)?
        .cast::<ICompositionObject>()?
        .Compositor()?;
    let mut d3d = None;
    // SAFETY: only calls
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            Default::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut d3d),
            None,
            None,
        )?;
        let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let device = factory.CreateDevice(&d3d.unwrap().cast::<IDXGIDevice>()?)?;
        let mut graphics = core::ptr::null_mut();
        compositor
            .cast::<ICompositorInterop>()?
            .CreateGraphicsDevice(device.as_raw(), &mut graphics)?;
        let graphics = CompositionGraphicsDevice::from_raw(graphics);
        let surface = graphics
            .cast::<ICompositionGraphicsDevice>()?
            .CreateDrawingSurface(
                Size {
                    width: 400.0,
                    height: 200.0,
                },
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                DirectXAlphaMode::Premultiplied,
            )?;
        let inner: ISurfaceInterop = surface.cast()?;
        let (mut context, mut at) = (core::ptr::null_mut(), POINT::default());
        inner.BeginDraw(
            core::ptr::null(),
            &ID2D1DeviceContext::IID,
            &mut context,
            &mut at,
        )?;
        let context = ID2D1DeviceContext::from_raw(context);
        context.Clear(None);
        let brush = context.CreateSolidColorBrush(
            &D2D1_COLOR_F {
                r: 1.0,
                g: 0.6,
                b: 0.1,
                a: 0.5,
            },
            None,
        )?;
        let (x, y) = (at.x as f32, at.y as f32);
        let round = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: x,
                top: y,
                right: x + 400.0,
                bottom: y + 200.0,
            },
            radiusX: 20.0,
            radiusY: 20.0,
        };
        context.FillRoundedRectangle(&round, &brush);
        inner.EndDraw()?;
        let brush = compositor
            .cast::<ICompositor>()?
            .CreateSurfaceBrushWithSurface(&surface.cast::<ICompositionSurface>()?)?;
        let sprite = compositor.cast::<ICompositor>()?.CreateSpriteVisual()?;
        sprite
            .cast::<ISpriteVisual>()?
            .SetBrush(&brush.cast::<CompositionBrush>()?)?;
        sprite
            .cast::<IVisual>()?
            .SetSize(windows_numerics::Vector2 { x: 400.0, y: 200.0 })?;
        ElementCompositionPreview::SetElementChildVisual(&element, &sprite.cast::<Visual>()?)?;
        KEPT.with_borrow_mut(|k| k.push(graphics.cast().unwrap()));
    }
    eprintln!("drawn");
    Ok(holder)
}

pub fn run() -> Result<()> {
    // SAFETY: only calls
    unsafe {
        let family = w!("Microsoft.WindowsAppRuntime.2_8wekyb3d8bbwe");
        let id = TryCreatePackageDependency(
            windows::Win32::Security::PSID::default(),
            family,
            PACKAGE_VERSION::default(),
            Default::default(),
            PackageDependencyLifetimeKind_Process,
            None,
            Default::default(),
        )?;
        let (mut context, mut name) = (Default::default(), PWSTR::null());
        AddPackageDependency(
            PCWSTR(id.0),
            0,
            Default::default(),
            &mut context,
            Some(&mut name),
        )?;
        eprintln!("runtime: {}", name.to_string().unwrap_or_default());
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    Application::Start(&ApplicationInitializationCallback::new(|_| {
        let app =
            XamlControlsXamlMetaDataProvider::new().and_then(|p| Application::compose(App(p)));
        match app {
            Ok(app) => KEPT.with_borrow_mut(|k| k.push(app.cast().unwrap())),
            Err(e) => eprintln!("compose: {e:?}"),
        }
    }))
}
