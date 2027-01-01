//! Writes `bindings/src/bindings.rs`, with what `types.txt` names. It gets a folder with the packages of NuGet that the Windows App SDK
//! consists of, as `generate.sh` puts them there.

use std::path::Path;

/// Where the metadata is in the packages
const METADATA: [&str; 3] = [
    "InteractiveExperiences/metadata/10.0.18362.0",
    "WinUI/metadata",
    "Foundation/metadata",
];

/// What the host implements itself
const OURS: [&str; 11] = [
    "Microsoft.UI.Xaml.Automation.Peers.IAutomationPeerOverrides",
    "Microsoft.UI.Xaml.Automation.Provider.IExpandCollapseProvider",
    "Microsoft.UI.Xaml.Automation.Provider.IInvokeProvider",
    "Microsoft.UI.Xaml.Automation.Provider.IRangeValueProvider",
    "Microsoft.UI.Xaml.Automation.Provider.ISelectionItemProvider",
    "Microsoft.UI.Xaml.Automation.Provider.ISelectionProvider",
    "Microsoft.UI.Xaml.Automation.Provider.IToggleProvider",
    "Microsoft.UI.Xaml.Automation.Provider.IValueProvider",
    "Microsoft.UI.Xaml.IApplicationOverrides",
    "Microsoft.UI.Xaml.IUIElementOverrides",
    "Microsoft.UI.Xaml.Markup.IXamlMetadataProvider",
];

/// Those of its classes that ours are made from
const COMPOSED: [&str; 3] = [
    "Microsoft.UI.Xaml.Application",
    "Microsoft.UI.Xaml.Automation.Peers.FrameworkElementAutomationPeer",
    "Microsoft.UI.Xaml.Controls.Grid",
];

/// The signature that windows-bindgen gives to delegates, which is that of other interfaces
const WRONG: &str = "windows_core::imp::ConstBuffer::for_interface::<Self>();\n}\n";
const RIGHT: &str = r#"windows_core::imp::ConstBuffer::from_slice(b"delegate(")
            .push_other(windows_core::imp::ConstBuffer::for_interface::<Self>())
            .push_slice(b")");
}
"#;

/// Give delegates their own signature. The ID of an `IReference` of one depends on it, so XAML wouldn't know ours otherwise.
fn with_signatures(bindings: &str) -> String {
    let mut parts = bindings.split(WRONG);
    let mut all = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        // Only they can be made from a closure.
        let mut lines = part.lines();
        let is_delegate = lines.next().is_some_and(|l| l.starts_with("impl "))
            && lines.next() == Some("    pub fn new<");
        all.push_str(if is_delegate { RIGHT } else { WRONG });
        all.push_str(part);
    }
    all
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let packages = std::env::args_os().nth(1);
    let packages = packages.ok_or("say where the packages are, or use generate.sh")?;
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let types = std::fs::read_to_string(here.join("types.txt"))?;
    let mut builder = windows_bindgen::builder();
    for folder in METADATA {
        builder.input(Path::new(&packages).join(folder));
    }
    let to = here.join("bindings/src/bindings.rs");
    builder
        .input_default()
        .filters(types.split_whitespace())
        .composes(COMPOSED)
        .implements(OURS)
        .output(&to)
        .write();
    let bindings = std::fs::read_to_string(&to)?;
    std::fs::write(&to, with_signatures(&bindings))?;
    Ok(())
}
