//! Starts WinUI: finds the Windows App Runtime, makes the application, and gives it the styles of its controls.

use byo_winui_bindings::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::Security::PSID;
use windows::Win32::Storage::Packaging::Appx::{
    AddPackageDependency, PACKAGE_VERSION, PackageDependencyLifetimeKind_Process,
    TryCreatePackageDependency,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TDCBF_CANCEL_BUTTON, TaskDialogIndirect,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows_core::{Array, HSTRING, Interface, PCWSTR, PWSTR, Ref, Result, implement_decl, w};

use crate::host::Host;
use crate::xaml::OrSay;

/// Which version our bindings are for
const RUNTIME: PCWSTR = w!("Microsoft.WindowsAppRuntime.2_8wekyb3d8bbwe");
const GET_IT: PCWSTR = w!("https://aka.ms/windowsappsdk");
const GET: i32 = 100;

struct App(XamlControlsXamlMetaDataProvider);
implement_decl! { #[compose] impl App as App_Impl: [IApplicationOverrides, IXamlMetadataProvider] }

impl IApplicationOverrides_Impl for App_Impl {
    fn OnLaunched(&self, _: Ref<LaunchActivatedEventArgs>) -> Result<()> {
        if let Err(e) = open() {
            eprintln!("byo-host-winui: {e}");
            std::process::exit(1);
        }
        Ok(())
    }
}

/// WinUI asks for the classes of its own controls here.
impl IXamlMetadataProvider_Impl for App_Impl {
    fn GetXamlType(&self, of: &TypeName) -> Result<IXamlType> {
        self.0.cast::<IXamlMetadataProvider>()?.GetXamlType(of)
    }

    fn GetXamlTypeByFullName(&self, name: &HSTRING) -> Result<IXamlType> {
        self.0
            .cast::<IXamlMetadataProvider>()?
            .GetXamlTypeByFullName(&name.to_string_lossy())
    }

    fn GetXmlnsDefinitions(&self) -> Result<Array<XmlnsDefinition>> {
        self.0
            .cast::<IXamlMetadataProvider>()?
            .GetXmlnsDefinitions()
    }
}

fn open() -> Result<()> {
    let app: IApplication = Application::Current()?.cast()?;
    let styles: ResourceDictionary = XamlControlsResources::new()?.cast()?;
    app.Resources()?
        .cast::<IResourceDictionary>()?
        .MergedDictionaries()?
        .Append(&styles)?;
    // The program ends with the engine, not with its last window.
    app.cast::<IApplication3>()?
        .SetDispatcherShutdownMode(DispatcherShutdownMode::OnExplicitShutdown)?;
    let errors = app.UnhandledException(|_, args| {
        if let Some(args) = args.as_ref() {
            let kept = args
                .cast::<IUnhandledExceptionEventArgs>()
                .and_then(|args| {
                    eprintln!("an error in WinUI: {}", args.Message()?);
                    args.SetHandled(true)
                });
            kept.or_say("go on after an error in WinUI");
        }
    })?;
    // It stays for as long as the program runs.
    std::mem::forget(errors);
    eprintln!("WinUI has started");
    Host::start()
}

/// Make the packages of the runtime a part of this process.
fn find_runtime() -> Result<()> {
    // SAFETY: the texts live as long as the calls, and what comes back is only read.
    unsafe {
        let id = TryCreatePackageDependency(
            PSID::default(),
            RUNTIME,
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
    }
    Ok(())
}

/// Ask whether someone wants to get the runtime.
fn offer_runtime() {
    let get = [TASKDIALOG_BUTTON {
        nButtonID: GET,
        pszButtonText: w!("Download…"),
    }];
    let question = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        dwCommonButtons: TDCBF_CANCEL_BUTTON,
        pszWindowTitle: w!("Windows App Runtime"),
        pszMainInstruction: w!("The Windows App Runtime isn’t installed"),
        pszContent: w!(
            "This app needs version 2 of it. Microsoft has it at aka.ms/windowsappsdk. Open the app again after you have installed it."
        ),
        cButtons: 1,
        pButtons: get.as_ptr(),
        nDefaultButton: GET,
        ..Default::default()
    };
    let mut answer = 0;
    // SAFETY: all texts, and the button, live as long as the calls.
    unsafe {
        if let Err(e) = TaskDialogIndirect(&question, Some(&mut answer), None, None) {
            eprintln!("can’t show a message: {e}");
        }
        if answer == GET {
            ShellExecuteW(None::<HWND>, w!("open"), GET_IT, None, None, SW_SHOWNORMAL);
        }
    }
}

pub fn run() -> Result<()> {
    // SAFETY: only calls, before there is any window
    unsafe {
        // The manifest says the same, so this may be known already.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    if let Err(e) = find_runtime() {
        eprintln!("the Windows App Runtime is missing: {e}");
        offer_runtime();
        return Err(e);
    }
    Application::Start(&ApplicationInitializationCallback::new(|_| {
        let app =
            XamlControlsXamlMetaDataProvider::new().and_then(|all| Application::compose(App(all)));
        match app {
            // The same goes for this.
            Ok(app) => std::mem::forget(app),
            Err(e) => {
                eprintln!("can’t start WinUI: {e}");
                std::process::exit(1);
            }
        }
    }))
}
