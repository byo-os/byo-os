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
const OURS: [&str; 2] = [
    "Microsoft.UI.Xaml.IApplicationOverrides",
    "Microsoft.UI.Xaml.Markup.IXamlMetadataProvider",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let packages = std::env::args_os().nth(1);
    let packages = packages.ok_or("say where the packages are, or use generate.sh")?;
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let types = std::fs::read_to_string(here.join("types.txt"))?;
    let mut builder = windows_bindgen::builder();
    for folder in METADATA {
        builder.input(Path::new(&packages).join(folder));
    }
    builder
        .input_default()
        .filters(types.split_whitespace())
        .compose("Microsoft.UI.Xaml.Application")
        .implements(OURS)
        .output(here.join("bindings/src/bindings.rs"))
        .write();
    Ok(())
}
