//! One program that has all others in it, for where programs can't start others, see “One process” in `PLATFORMS.md`. It is a crate that
//! is made here, as only we know which programs an app needs.

use std::path::Path;

use toml::{Table, Value};

use crate::Result;
use crate::apps::App;
use crate::build::{Look, ORCHESTRATOR};
use crate::packages::{Package, Packages};
use crate::platforms::Platform;
use crate::session::Daemon;

/// What the crate is called, and so what cargo makes
pub const NAME: &str = "byo-app";

/// What cargo makes if something of the system loads it
pub const LIBRARY: &str = "libbyo_app.so";

/// What of our `Cargo.toml` it has as well, as it isn't one of our workspace
const SHARED: [&str; 2] = ["profile", "patch"];

/// Without a host in here, the compositor is whoever has started it, on stdin and stdout.
const NO_HOST: &str = "\
fn run() -> Result<i32, String> {
    let config = byo_orchestrator::config::Config::parse(SESSION).map_err(|e| e.to_string())?;
    byo_orchestrator::threads::run(config, PROGRAMS, std::io::stdin(), std::io::stdout())
}

fn main() {
    let code = run().unwrap_or_else(|e| {
        eprintln!(\"{e}\");
        1
    });
    std::process::exit(code)
}
";

/// How it begins. `host` is the library of the host.
fn start(host: Option<&str>, look: &str, is_library: bool) -> String {
    let Some(host) = host else {
        return NO_HOST.to_owned();
    };
    if is_library {
        // Java calls it when it loads the library. `loaded` knows what the pointer is.
        return format!(
            "#[unsafe(no_mangle)]\n\
             pub extern \"system\" fn JNI_OnLoad(\n    \
                 vm: *mut std::ffi::c_void,\n    \
                 _: *mut std::ffi::c_void,\n\
             ) -> i32 {{\n    \
                 {host}::loaded(vm.cast(), SESSION, PROGRAMS, {look:?})\n\
             }}\n"
        );
    }
    format!("fn main() {{\n    std::process::exit({host}::run(SESSION, PROGRAMS, {look:?}))\n}}\n")
}

pub struct Parts<'a> {
    pub root: &'a Path,
    pub packages: &'a Packages,
    pub platform: &'a Platform,
    pub app: &'a App,
    pub daemons: &'a [&'a Daemon],
    pub session: &'a str,
    pub look: Look,
}

/// Paths in there are about our folder, and not about that of the new crate.
fn make_absolute(value: &mut Value, root: &Path) {
    let Some(table) = value.as_table_mut() else {
        return;
    };
    for (key, value) in table.iter_mut() {
        match value {
            Value::String(path) if key == "path" => {
                *path = root.join(&*path).display().to_string();
            }
            _ => make_absolute(value, root),
        }
    }
}

/// Whether a program can be a thread
fn has_run(package: &Package) -> bool {
    let library = std::fs::read_to_string(package.folder.join("src/lib.rs"));
    library.is_ok_and(|code| code.contains("pub fn run("))
}

fn dependency(package: &Package) -> (String, Value) {
    let mut table = Table::new();
    let path = package.folder.display().to_string();
    table.insert("path".into(), path.into());
    (package.name.clone(), table.into())
}

/// Write the crate into a folder.
pub fn write(parts: &Parts, folder: &Path) -> Result<()> {
    let host = &parts.platform.host;
    let title = &parts.platform.title;
    let mut programs = vec![(&parts.app.program, parts.packages.find(&parts.app.program)?)];
    for daemon in parts.daemons {
        programs.push((&daemon.program, parts.packages.find(&daemon.package)?));
    }
    let unready = programs.iter().filter(|(_, package)| !has_run(package));
    let unready: Vec<&str> = unready.map(|(program, _)| program.as_str()).collect();
    if !unready.is_empty() {
        return Err(format!(
            "On {title}, all programs have to be in one, but these can only run on their own so \
             far: {}. Each needs a library with “run”, see “One process” in \
             platforms/PLATFORMS.md.",
            unready.join(", ")
        ));
    }

    let mut dependencies = Table::new();
    dependencies.extend(programs.iter().map(|(_, package)| dependency(package)));
    for name in ["byo", ORCHESTRATOR]
        .into_iter()
        .chain(host.package.as_deref())
    {
        dependencies.extend([dependency(parts.packages.find(name)?)]);
    }
    if let Some(name) = &host.package
        && let Some(Value::Table(own)) = dependencies.get_mut(name)
    {
        own.insert("features".into(), host.features.clone().into());
    }
    let mut package = Table::new();
    package.insert("name".into(), NAME.into());
    package.insert("version".into(), "0.0.0".into());
    package.insert("edition".into(), "2024".into());
    let is_library = parts.platform.bundle.is_library();
    let mut manifest = Table::new();
    manifest.insert("package".into(), package.into());
    if is_library {
        let mut library = Table::new();
        library.insert("name".into(), NAME.replace('-', "_").into());
        library.insert("crate-type".into(), vec!["cdylib"].into());
        manifest.insert("lib".into(), library.into());
    }
    manifest.insert("dependencies".into(), dependencies.into());
    manifest.insert("workspace".into(), Table::new().into());
    for key in SHARED {
        if let Some(value) = parts.packages.workspace.get(key) {
            let mut value = value.clone();
            make_absolute(&mut value, parts.root);
            manifest.insert(key.into(), value);
        }
    }

    let list = programs.iter().map(|(program, package)| {
        let library = package.name.replace('-', "_");
        format!("    ({program:?}, {library}::run),\n")
    });
    let list: String = list.collect();
    let library = host.package.as_ref().map(|name| name.replace('-', "_"));
    let main = start(library.as_deref(), parts.look.name(), is_library);
    let session = parts.session;
    let code = format!(
        "//! Made by byo-native.\n\n\
         static PROGRAMS: &[(&str, byo::pipes::Program)] = &[\n{list}];\n\n\
         /// The configuration of the orchestrator\n\
         const SESSION: &str = {session:?};\n\n\
         {main}"
    );
    crate::write(&folder.join("Cargo.toml"), manifest.to_string())?;
    // The same versions as in our programs
    let lock = crate::read(&parts.root.join("Cargo.lock"))?;
    crate::write(&folder.join("Cargo.lock"), lock)?;
    let file = if is_library { "lib.rs" } else { "main.rs" };
    crate::write(&folder.join("src").join(file), code)
}
