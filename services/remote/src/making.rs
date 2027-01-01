//! Builds the helper for other systems, once for each, when someone needs it.
//!
//! Its source is a part of this program, so it is always the one that fits, whatever has happened to the folder that it is
//! from. It has no dependencies, so nothing is downloaded for it but what Rust itself needs for another system. For Linux, Rust's
//! own linker and C library make a program that runs on all of them.

use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::Duration;
use std::{fs, thread};

use byo_kit::tr;
use byo_kit::{component, files, folders};
use byo_remote_helper::VERSION;

use crate::target::{self, Target};
use crate::work::{Ask, End, Input, Step, Stop, Work};

pub const PROGRAM: &str = "byo-remote-helper";

/// The same as `helper/Cargo.toml`, but on its own
const MANIFEST: &str = r#"[package]
name = "byo-remote-helper"
version = "0.1.0"
edition = "2024"

[lib]
name = "byo_remote_helper"

[profile.release]
opt-level = "s"
lto = true
codegen-units = 1
strip = true

# It is in no other one, wherever this is.
[workspace]
"#;

/// All that is needed to build it
pub const SOURCE: [(&str, &str); 8] = [
    ("Cargo.toml", MANIFEST),
    ("src/apps.rs", include_str!("../helper/src/apps.rs")),
    ("src/folder.rs", include_str!("../helper/src/folder.rs")),
    ("src/keeper.rs", include_str!("../helper/src/keeper.rs")),
    ("src/lib.rs", include_str!("../helper/src/lib.rs")),
    ("src/link.rs", include_str!("../helper/src/link.rs")),
    ("src/main.rs", include_str!("../helper/src/main.rs")),
    ("src/system.rs", include_str!("../helper/src/system.rs")),
];

/// Has the version of Rust that all of our programs are built with
const TOOLCHAIN: &str = include_str!("../../../rust-toolchain.toml");

/// How long it may take. It is a few seconds on most computers.
pub const LONG: Duration = Duration::from_secs(60 * 60);
const SHORT: Duration = Duration::from_secs(60);

/// What would change how it is built, but was meant for something else
const NOT_OURS: [&str; 6] = [
    "RUSTFLAGS",
    "CARGO_BUILD_RUSTFLAGS",
    "CARGO_BUILD_TARGET",
    "CARGO_TARGET_DIR",
    "CARGO_BUILD_TARGET_DIR",
    "CARGO_MAKEFLAGS",
];

/// Two at once would only take longer, and could be for the same system.
static BUILDING: Mutex<()> = Mutex::new(());

/// This computer
pub struct Here {
    /// Where our programs are
    pub programs: PathBuf,
    /// Where what was built stays
    pub cache: PathBuf,
    /// Where Rust can be besides the usual folders
    pub tools: Vec<PathBuf>,
    /// Look in those, too. Tests don't.
    pub has_usual: bool,
}

/// What there is of Rust, as far as it matters here
struct Rust {
    cargo: PathBuf,
    rustc: PathBuf,
    rustup: Option<PathBuf>,
    /// For `rustup`, which could have several
    toolchain: Option<String>,
}

/// A folder that goes again
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn failed(why: impl Into<String>) -> End {
    End::Failed(why.into())
}

/// Another one for each change in the source
fn stamp() -> String {
    let step = |hash: u64, byte: &u8| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    let bytes = SOURCE.iter().flat_map(|(_, content)| content.as_bytes());
    let hash = bytes.fold(0xcbf2_9ce4_8422_2325, step);
    format!("{VERSION}-{hash:016x}")
}

/// The name in `rust-toolchain.toml`
fn wanted_toolchain() -> Option<&'static str> {
    let mut lines = TOOLCHAIN.lines();
    let value = lines.find_map(|l| l.trim().strip_prefix("channel"))?;
    let value = value.trim_start().strip_prefix('=')?.trim();
    Some(value.trim_matches('"')).filter(|v| !v.is_empty())
}

/// The one that we want, as `rustup toolchain list` calls it. If it isn't there, the default one is as good.
fn toolchain_in(list: &str, wanted: &str) -> Option<String> {
    let mut names = list.lines().filter_map(|l| l.split_whitespace().next());
    let is_it = |name: &&str| {
        let rest = name.strip_prefix(wanted);
        rest.is_some_and(|r| r.is_empty() || r.starts_with('-'))
    };
    names.find(is_it).map(str::to_owned)
}

fn is_running(process: &str) -> bool {
    let mut look = std::process::Command::new("kill");
    look.args(["-0", process])
        .stderr(std::process::Stdio::null());
    look.status().is_ok_and(|s| s.success())
}

impl Here {
    pub fn new() -> io::Result<Self> {
        let own = std::env::current_exe()?;
        let cargo = std::env::var_os("CARGO_HOME").map(PathBuf::from);
        let cargo = cargo.filter(|c| c.is_absolute());
        let cargo = cargo.unwrap_or_else(|| folders::home().join(".cargo"));
        Ok(Self {
            programs: own.parent().unwrap_or(Path::new("/")).to_owned(),
            cache: folders::cache().join("byo-os/remote-helper"),
            tools: vec![cargo.join("bin")],
            has_usual: true,
        })
    }

    fn find(&self, name: &str) -> Option<PathBuf> {
        let usual = self.has_usual.then(|| component::program(name)).flatten();
        let mut others = self.tools.iter().map(|f| f.join(name));
        usual.or_else(|| others.find(|p| p.is_file()))
    }

    /// The helpers next to our programs that are for such a computer
    pub fn next_to_us(&self, target: &Target) -> Vec<PathBuf> {
        let names = [
            Some(format!("{PROGRAM}-{}-{}", target.system, target.kind)),
            target.is_here().then(|| PROGRAM.to_owned()),
        ];
        let paths = names.into_iter().flatten().map(|n| self.programs.join(n));
        paths.filter(|p| p.is_file()).collect()
    }

    fn cached(&self, target: &Target) -> PathBuf {
        let folder = self.cache.join(stamp()).join(target.triple);
        folder.join(PROGRAM)
    }

    /// Forget those of other versions of us, and what was begun but not finished.
    fn tidy(&self) {
        let own = stamp();
        let all = fs::read_dir(&self.cache).into_iter().flatten().flatten();
        for old in all.filter(|f| {
            let name = f.file_name().to_string_lossy().into_owned();
            match name.strip_prefix("build-") {
                // Another one of us may be at it.
                Some(process) => !is_running(process),
                None => name != own,
            }
        }) {
            let _ = fs::remove_dir_all(old.path());
        }
    }

    /// The helper for a system, which is built if that hasn't happened yet. `may_add` says that someone has allowed
    /// `rustup` to get what is missing for it.
    pub fn make(
        &self,
        target: &'static Target,
        may_add: bool,
        work: &Work,
    ) -> Result<PathBuf, End> {
        let _alone = wait(work)?;
        let cached = self.cached(target);
        if cached.is_file() {
            return Ok(cached);
        }
        let system = target.shown();
        // Its linker and libraries only exist there, and may not be used elsewhere.
        if target.system == "macos" && !cfg!(target_os = "macos") {
            return Err(failed(tr!(
                "The helper for macOS can only be built on a Mac."
            )));
        }
        let missing = || {
            failed(tr!(
                "Rust isn’t installed on this computer, which is needed to build the helper for {system}.",
                system
            ))
        };
        let folder = Folder(self.cache.join(format!("build-{}", std::process::id())));
        let _ = fs::remove_dir_all(&folder.0);
        let written = SOURCE.iter().try_for_each(|(name, content)| {
            // This makes the folders, too.
            files::store(&folder.0.join(name), content)
        });
        written.map_err(|e| failed(tr!("The source couldn’t be written: {error}.", error = e)))?;
        let rust = self.rust(&folder.0, work)?.ok_or_else(missing)?;
        if !rust.knows(target, &folder.0, work)? {
            let Some(rustup) = &rust.rustup else {
                return Err(failed(tr!(
                    "Rust on this computer can’t build for {system}, as its target {target} isn’t installed.",
                    system,
                    target = target.triple
                )));
            };
            if !may_add {
                return Err(End::Ask(Ask::AddTarget(target)));
            }
            work.step(Step::Adding(target));
            let mut add = rust.command(rustup, &folder.0);
            add.args(["target", "add", target.triple]);
            work.note(&format!("rustup target add {}", target.triple));
            if !work.run(add, Input::Nothing, LONG)?.is_fine() {
                return Err(failed(tr!(
                    "The Rust target {target} couldn’t be downloaded.",
                    target = target.triple
                )));
            }
        }
        work.step(Step::Building(target));
        work.note(&format!("cargo build --release --target {}", target.triple));
        let build = self.build(&rust, target, &folder.0);
        let is_fine = work.run(build, Input::Nothing, LONG)?.is_fine();
        let built = folder.0.join("target").join(target.triple);
        let built = built.join("release").join(PROGRAM);
        let data = is_fine.then(|| fs::read(built).ok()).flatten();
        let data = data.ok_or_else(|| {
            failed(tr!(
                "The helper for {system} couldn’t be built on this computer.",
                system
            ))
        })?;
        files::store(&cached, data)
            .map_err(|e| failed(tr!("The helper couldn’t be saved: {error}.", error = e)))?;
        self.tidy();
        Ok(cached)
    }

    fn rust(&self, folder: &Path, work: &Work) -> Result<Option<Rust>, End> {
        let Some(cargo) = self.find("cargo") else {
            return Ok(None);
        };
        // They belong together.
        let near = |name: &str| Some(cargo.with_file_name(name)).filter(|p| p.is_file());
        let Some(rustc) = near("rustc").or_else(|| self.find("rustc")) else {
            return Ok(None);
        };
        let mut rust = Rust {
            rustup: near("rustup"),
            cargo,
            rustc,
            toolchain: None,
        };
        if let (Some(rustup), Some(wanted)) = (&rust.rustup, wanted_toolchain()) {
            let mut list = rust.command(rustup, folder);
            list.args(["toolchain", "list"]);
            let list = work.run(list, Input::Nothing, SHORT)?;
            rust.toolchain = toolchain_in(&list.text, wanted);
        }
        Ok(Some(rust))
    }

    fn build(&self, rust: &Rust, target: &Target, folder: &Path) -> Command {
        let mut build = match self.find("nice") {
            Some(nice) => {
                let mut command = rust.command(&nice, folder);
                command.args(["-n", "19"]).arg(&rust.cargo);
                command
            }
            None => rust.command(&rust.cargo, folder),
        };
        build
            .args(["build", "--release", "--offline"])
            .args(["--target", target.triple, "--target-dir"])
            .arg(folder.join("target"));
        // This counts more than what is in the configuration of cargo.
        let mut flags = "";
        if target.system == "linux" {
            let linker = format!("CARGO_TARGET_{}_LINKER", target.variable());
            build.env(linker, "rust-lld");
            flags = "-Ctarget-feature=+crt-static";
        }
        build.env("CARGO_ENCODED_RUSTFLAGS", flags);
        build
    }
}

impl Rust {
    fn command(&self, program: &Path, folder: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(folder)
            .env("CARGO_TERM_COLOR", "never")
            // It must not get another Rust without asking.
            .env("RUSTUP_AUTO_INSTALL", "0")
            // We may have been started by cargo ourselves.
            .env_remove("RUSTUP_TOOLCHAIN");
        for name in NOT_OURS {
            command.env_remove(name);
        }
        if let Some(toolchain) = &self.toolchain {
            command.env("RUSTUP_TOOLCHAIN", toolchain);
        }
        // cargo looks for the others there.
        let own = self.cargo.parent().map(Path::to_owned);
        let path = std::env::var_os("PATH").unwrap_or_default();
        let all = own.into_iter().chain(std::env::split_paths(&path));
        if let Ok(path) = std::env::join_paths(all) {
            command.env("PATH", path);
        }
        command
    }

    /// Whether the standard library for a system is there
    fn knows(&self, target: &Target, folder: &Path, work: &Work) -> Result<bool, End> {
        let mut command = self.command(&self.rustc, folder);
        command.args(["--print", "target-libdir", "--target", target.triple]);
        let said = work.run(command, Input::Nothing, SHORT)?;
        let folder = said.text.lines().last().unwrap_or_default().trim();
        let files = fs::read_dir(folder).into_iter().flatten().flatten();
        let mut names = files.map(|f| f.file_name());
        let is_there = names.any(|n| n.to_string_lossy().starts_with("libstd-"));
        Ok(said.is_fine() && is_there)
    }
}

/// Wait until nothing else is being built.
fn wait(work: &Work) -> Result<MutexGuard<'static, ()>, End> {
    loop {
        match BUILDING.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(TryLockError::Poisoned(guard)) => return Ok(guard.into_inner()),
            Err(TryLockError::WouldBlock) if work.stop.is_set() => return Err(End::Stopped),
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(200)),
        }
    }
}

// -- For ./build.sh --helpers --------------------------------------------------------------

/// `byo-remote --helpers <folder>`: build all of them, and put them where this program looks first.
pub fn main(folder: &Path) -> ExitCode {
    let here = match Here::new() {
        Ok(here) => here,
        Err(e) => {
            eprintln!("byo-remote: {e}");
            return ExitCode::FAILURE;
        }
    };
    all(&here, folder, &mut agree)
}

/// Whether to get what Rust needs for these systems
fn agree(missing: &[&Target]) -> bool {
    let triples: Vec<_> = missing.iter().map(|t| t.triple).collect();
    let command = format!("rustup target add {}", triples.join(" "));
    if !io::stdin().is_terminal() {
        println!("Rust needs more for these. Get it with: {command}");
        return false;
    }
    print!("Rust needs more for these. Run “{command}”? [y/N] ");
    let mut line = String::new();
    let _ = io::stdout().flush();
    let read = io::stdin().read_line(&mut line);
    read.is_ok() && matches!(line.trim(), "y" | "Y" | "yes")
}

fn all(here: &Here, folder: &Path, agree: &mut dyn FnMut(&[&Target]) -> bool) -> ExitCode {
    let is_possible = |t: &&'static Target| t.system != "macos" || cfg!(target_os = "macos");
    let mut left: Vec<&'static Target> = target::ALL.iter().filter(is_possible).collect();
    let mut may_add = false;
    let mut is_fine = true;
    loop {
        let mut missing = Vec::new();
        for target in left {
            let tell = |step: Step| {
                if step.is_long() {
                    println!("{}", step.text());
                }
            };
            let work = Work::new(Stop::default(), &tell);
            let made = here.make(target, may_add, &work).and_then(|path| {
                let name = format!("{PROGRAM}-{}-{}", target.system, target.kind);
                put(&path, &folder.join(name)).map_err(|e| failed(e.to_string()))
            });
            match made {
                Ok(()) => println!("The helper for {} is there", target.name),
                Err(End::Ask(_)) => missing.push(target),
                Err(End::Stopped) => {}
                Err(End::Failed(why)) => {
                    eprint!("{}", work.log());
                    eprintln!("{why}");
                    is_fine = false;
                }
            }
        }
        if missing.is_empty() {
            break;
        }
        let names: Vec<_> = missing.iter().map(|t| t.name).collect();
        println!("Not built yet: {}", names.join(", "));
        if !agree(&missing) {
            is_fine = false;
            break;
        }
        (left, may_add) = (missing, true);
    }
    match is_fine {
        true => ExitCode::SUCCESS,
        false => ExitCode::FAILURE,
    }
}

fn put(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    // Writing to one that runs wouldn't work.
    let new = to.with_extension("new");
    fs::copy(from, &new)?;
    fs::set_permissions(&new, fs::Permissions::from_mode(0o755))?;
    fs::rename(new, to)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// The first one, which can be built for from everywhere
    pub static LINUX: &Target = &target::ALL[0];

    /// Stands for the helper
    pub fn helper(version: u32) -> String {
        format!(
            "#!/bin/sh\n\
             case $1 in\n\
             --version) echo 'byo-remote-helper {version}' ;;\n\
             apps) printf 'byo-remote-answer {version}\\nversion\\t{version}\\nend\\n' ;;\n\
             esac\n"
        )
    }

    pub fn program(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Stands for cargo, and builds `helper`. It writes down what it was asked for in `cargo.log` next to itself.
    pub fn cargo(folder: &Path, helper: &str) {
        let script = format!(
            "#!/bin/sh\n\
             echo \"$@\" >>\"$0.log\"\n\
             env | grep -e LINKER -e RUSTFLAGS -e TOOLCHAIN >>\"$0.log\"\n\
             [ -f Cargo.toml ] && [ -f src/main.rs ] || exit 1\n\
             echo Compiling >&2\n\
             to=target\n\
             while [ $# -gt 0 ]; do\n\
             case $1 in --target) kind=$2 ;; --target-dir) to=$2 ;; esac\n\
             shift\n\
             done\n\
             mkdir -p \"$to/$kind/release\"\n\
             cat >\"$to/$kind/release/{PROGRAM}\" <<'END'\n{helper}END\n"
        );
        program(&folder.join("cargo"), &script);
    }

    /// The rest of Rust, with these targets
    fn rust(folder: &Path, targets: &[&str], has_rustup: bool) {
        let lib = folder.join("lib");
        for target in targets {
            fs::create_dir_all(lib.join(target)).unwrap();
            fs::write(lib.join(target).join("libstd-1.rlib"), "").unwrap();
        }
        let lib = lib.display();
        program(
            &folder.join("rustc"),
            &format!("#!/bin/sh\necho \"{lib}/$4\"\n"),
        );
        if has_rustup {
            let own = wanted_toolchain().unwrap();
            let script = format!(
                "#!/bin/sh\necho \"$@\" >>\"$0.log\"\n\
                 case $1 in\n\
                 toolchain) echo 'stable-x (default)'; echo '{own}-x' ;;\n\
                 target) mkdir -p \"{lib}/$3\"; echo >\"{lib}/$3/libstd-1.rlib\" ;;\n\
                 esac\n"
            );
            program(&folder.join("rustup"), &script);
        }
    }

    /// A folder for a test, and a computer that has all of its programs there
    pub fn here(name: &str) -> (PathBuf, Here) {
        let root = std::env::temp_dir().join(format!("byo-making-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("programs")).unwrap();
        let here = Here {
            programs: root.join("programs"),
            cache: root.join("cache"),
            tools: vec![root.join("tools")],
            has_usual: false,
        };
        (root, here)
    }

    pub fn with_rust(root: &Path, targets: &[&str], has_rustup: bool, built: &str) {
        cargo(&root.join("tools"), built);
        rust(&root.join("tools"), targets, has_rustup);
    }

    fn log(root: &Path, name: &str) -> String {
        fs::read_to_string(root.join("tools").join(name)).unwrap_or_default()
    }

    fn make(here: &Here, may_add: bool) -> Result<PathBuf, End> {
        here.make(LINUX, may_add, &Work::new(Stop::default(), &|_| ()))
    }

    #[track_caller]
    fn why(result: Result<PathBuf, End>) -> String {
        match result {
            Err(End::Failed(why)) => why,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn all_of_the_source_is_there() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("helper");
        let all = fs::read_dir(root.join("src")).unwrap().flatten();
        let mut all: Vec<_> = all
            .map(|f| format!("src/{}", f.file_name().to_string_lossy()))
            .collect();
        all.sort();
        let ours: Vec<_> = SOURCE.iter().skip(1).map(|(name, _)| *name).collect();
        assert_eq!(all, ours);
        // Nothing could be downloaded for it.
        let manifest = fs::read_to_string(root.join("Cargo.toml")).unwrap();
        assert!(!manifest.contains("dependencies]"), "{manifest}");
        let manifest: toml::Table = toml::from_str(MANIFEST).unwrap();
        assert_eq!(manifest["package"]["name"].as_str(), Some(PROGRAM));
    }

    #[test]
    fn which_toolchain() {
        let list = "stable-x86_64-unknown-linux-gnu (default)\n1.80.0-x\n1.8-x\n";
        assert_eq!(toolchain_in(list, "1.8").as_deref(), Some("1.8-x"));
        assert_eq!(toolchain_in(list, "1.99"), None);
        assert!(wanted_toolchain().is_some_and(|w| w.starts_with("1.")));
    }

    #[test]
    fn it_is_built_once() {
        let (root, here) = here("once");
        with_rust(&root, &[LINUX.triple], true, &helper(VERSION));
        fs::create_dir_all(here.cache.join("0-old")).unwrap();
        let path = make(&here, false).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), helper(VERSION));
        let first = log(&root, "cargo.log");
        for one in [
            "build --release --offline --target x86_64-unknown-linux-musl --target-dir ",
            "CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld",
            "CARGO_ENCODED_RUSTFLAGS=-Ctarget-feature=+crt-static",
            &format!("RUSTUP_TOOLCHAIN={}-x", wanted_toolchain().unwrap()),
        ] {
            assert!(first.contains(one), "no {one} in {first}");
        }
        assert_eq!(make(&here, false), Ok(path));
        assert_eq!(log(&root, "cargo.log"), first);
        // Neither what is only needed to build it nor older ones stay.
        assert_eq!(fs::read_dir(&here.cache).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_target_is_only_added_if_someone_agrees() {
        let (root, here) = here("target");
        with_rust(&root, &[], true, &helper(VERSION));
        assert_eq!(make(&here, false), Err(End::Ask(Ask::AddTarget(LINUX))));
        assert!(!log(&root, "rustup.log").contains("add"));
        assert_eq!(log(&root, "cargo.log"), "");
        make(&here, true).unwrap();
        let said = log(&root, "rustup.log");
        assert!(
            said.contains("target add x86_64-unknown-linux-musl"),
            "{said}"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn what_is_missing() {
        let (root, here) = here("missing");
        assert!(why(make(&here, false)).starts_with("Rust isn’t installed on this computer"));
        // One of a distribution, without rustup
        with_rust(&root, &[], false, "");
        let said = why(make(&here, false));
        assert!(said.contains("x86_64-unknown-linux-musl"), "{said}");
        with_rust(&root, &[LINUX.triple], false, "");
        program(
            &root.join("tools/cargo"),
            "#!/bin/sh\necho 'error: no' >&2\nexit 101\n",
        );
        let work = Work::new(Stop::default(), &|_| ());
        let said = why(here.make(LINUX, false, &work));
        assert!(said.contains("couldn’t be built"), "{said}");
        assert!(work.log().contains("error: no"));
        if cfg!(not(target_os = "macos")) {
            let said = why(here.make(&target::ALL[4], false, &work));
            assert!(said.contains("on a Mac"), "{said}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn all_of_them() {
        let (root, here) = here("all");
        with_rust(&root, &[LINUX.triple], true, &helper(VERSION));
        let mut asked = 0;
        let mut agree = |missing: &[&Target]| {
            asked += 1;
            assert!(!missing.contains(&LINUX));
            true
        };
        let _ = all(&here, &here.programs, &mut agree);
        assert_eq!(asked, 1);
        for target in target::ALL.iter().filter(|t| t.system == "linux") {
            let found = here.next_to_us(target);
            let name = format!("{PROGRAM}-linux-{}", target.kind);
            assert!(found[0].ends_with(name), "{found:?}");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
