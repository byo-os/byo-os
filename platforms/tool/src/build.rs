//! `byo-native build` and `run`: cargo builds the programs, and they are put into a folder with all that they need.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::apps::App;
use crate::bundle::{self, Made, Place};
use crate::data::{self, Way};
use crate::packages::Packages;
use crate::platforms::{Kind, Platform, Programs, Step};
use crate::session::{self, System};
use crate::words::{self, Words};
use crate::{Result, Workspace, doctor, icon, linked, serve};

pub const ORCHESTRATOR: &str = "byo-orchestrator";
const CONFIG: &str = "system.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    Byo,
    Native,
}

impl Look {
    pub fn named(name: &str) -> Option<Self> {
        [Self::Byo, Self::Native]
            .into_iter()
            .find(|l| l.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Byo => "byo",
            Self::Native => "native",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub look: Option<Look>,
    pub is_release: bool,
    pub target: Option<String>,
    /// For the app
    pub arguments: Vec<String>,
}

/// Where everything is
pub struct Built {
    pub folder: PathBuf,
    place: Place,
    words: Words,
}

/// Run a program until it ends.
pub fn run_command(command: &mut Command) -> Result<()> {
    let name = command.get_program().to_string_lossy().into_owned();
    match command.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{name} has failed: {status}")),
        Err(e) => Err(format!("{name} can’t be started: {e}")),
    }
}

/// `cargo build`
fn cargo(folder: &Path, platform: &Platform, words: &Words) -> Command {
    // Not `$CARGO`, which would be that of our own toolchain
    let mut command = Command::new("cargo");
    platform.prepare(&mut command, words);
    command.arg("build").current_dir(folder);
    command
}

fn run_steps(root: &Path, steps: &[Step], after: bool, words: &Words) -> Result<()> {
    for step in steps.iter().filter(|s| s.after == after) {
        let Some((program, args)) = step.run.split_first() else {
            continue;
        };
        let mut command = Command::new(words.fill(program));
        command.args(args.iter().map(|a| words.fill(a)));
        run_command(command.current_dir(root.join(&step.folder)))?;
    }
    Ok(())
}

/// Say why an app can't be built, before anything takes long.
fn check(platform: &Platform, app: &App, look: Look, target: Option<&str>) -> Result<()> {
    let title = &platform.title;
    if let Some(whole) = &app.part_of {
        let name = &app.name;
        return Err(format!(
            "{name} is a part of our {whole}, and isn’t there without it."
        ));
    }
    let lacks = platform.lacks_for(app);
    if !lacks.is_empty() {
        let reasons = lacks
            .iter()
            .map(|l| format!("\n  {}: {}", l.need, l.reason));
        let reasons: String = reasons.collect();
        return Err(format!("{} isn’t there on {title}:{reasons}", app.name));
    }
    if !platform.looks.contains(&look) {
        return Err(format!("{title} doesn’t have the look “{}”.", look.name()));
    }
    let missing = doctor::missing(platform, target);
    if !missing.is_empty() {
        let missing = missing.join("\n  ");
        return Err(format!(
            "This can’t be built for {title} here:\n  {missing}"
        ));
    }
    Ok(())
}

pub fn build(all: &Workspace, platform: &Platform, app: &App, options: &Options) -> Result<Built> {
    let usual = platform.looks.first().copied().unwrap_or(Look::Byo);
    let look = options.look.unwrap_or(usual);
    let target = options.target.as_deref().or(platform.target.as_deref());
    check(platform, app, look, target)?;
    let root = &all.root;
    let system = System::read(root)?;
    let packages = Packages::read(root)?;
    let services = all.common.services(app, &platform.without);
    let session = session::make(&system, &all.common, platform, app, &services, look);

    let made = std::env::var_os("CARGO_TARGET_DIR");
    let made = root.join(made.unwrap_or_else(|| "target".into()));
    let profile = if options.is_release {
        "release"
    } else {
        "debug"
    };
    let output = made.join(target.unwrap_or_default()).join(profile);
    let folder = root
        .join("target/native")
        .join(&platform.name)
        .join(&app.folder);
    let work = folder.with_file_name(format!("{}-build", app.folder));
    let is_windows = platform.is_windows(target);
    let is_wasm = target.is_some_and(|t| t.starts_with("wasm"));
    let ending = match (is_windows, is_wasm) {
        (true, _) => ".exe",
        (_, true) => ".wasm",
        _ => "",
    };
    let place = Place::new(platform, &folder, &work, app, target)?;
    let mut words = Words::of(platform, target);
    words.add("app", &app.folder);
    words.add("id", &app.id);
    words.add("name", &app.name);
    words.add("out", folder.display());
    words.add("bundle", place.bundle.display());
    words.add("built", output.display());
    words.add("work", work.display());
    words.add("profile", profile);

    run_steps(root, &platform.step, false, &words)?;
    let mut programs = Vec::new();
    match platform.programs {
        Programs::Processes => {
            let mut names = vec![ORCHESTRATOR.to_owned(), app.program.clone()];
            for service in &services {
                names.push(system.daemon(service)?.package.clone());
            }
            names.extend(platform.host.package.clone());
            names.sort();
            names.dedup();
            let mut command = cargo(root, platform, &words);
            for name in &names {
                let package = packages.find(name)?;
                programs.extend(package.programs.iter().cloned());
                command.args(["-p", name]);
            }
            if let Some(host) = &platform.host.package {
                for feature in &platform.host.features {
                    command.args(["--features", &format!("{host}/{feature}")]);
                }
            }
            command.args(options.is_release.then_some("--release"));
            command.args(target.into_iter().flat_map(|t| ["--target", t]));
            run_command(&mut command)?;
        }
        Programs::Threads => {
            let daemons = services.iter().map(|s| system.daemon(s));
            let daemons = daemons.collect::<Result<Vec<_>>>()?;
            let parts = linked::Parts {
                root,
                packages: &packages,
                platform,
                app,
                daemons: &daemons,
                session: &session.to_string(),
                look,
            };
            linked::write(&parts, &work)?;
            let mut command = cargo(&work, platform, &words);
            command.arg("--target-dir").arg(&made);
            command.args(options.is_release.then_some("--release"));
            command.args(target.into_iter().flat_map(|t| ["--target", t]));
            run_command(&mut command)?;
        }
    }
    run_steps(root, &platform.step, true, &words)?;

    // Nothing of an older version stays.
    for old in [Some(&folder), place.source.as_ref()].into_iter().flatten() {
        if old.exists() {
            let wrong = |e| format!("{} can’t be emptied: {e}", old.display());
            std::fs::remove_dir_all(old).map_err(wrong)?;
        }
    }
    let can_link = !options.is_release && platform.bundle == Kind::Folder && !is_windows;
    let way = if can_link { Way::Link } else { Way::Copy };
    for name in &programs {
        let name = format!("{name}{ending}");
        let from = output.join(&name);
        // Some are only there on one system.
        if from.is_file() {
            data::put_program(&from, &place.programs.join(&name), way)?;
        }
    }
    if let Some(from) = &platform.host.made {
        let to = place
            .programs
            .join(format!("{}{ending}", platform.host.program));
        data::put_program(&root.join(words.fill(from)), &to, way)?;
    }
    if platform.programs == Programs::Threads {
        let (made, name) = match platform.bundle.is_library() {
            true => (linked::LIBRARY.to_owned(), linked::LIBRARY.to_owned()),
            false => (
                format!("{}{ending}", linked::NAME),
                format!("{}{ending}", app.program),
            ),
        };
        data::put_program(&output.join(made), &place.programs.join(name), way)?;
    }
    let mut missing = Vec::new();
    for one in all.common.data(app, &services, &platform.name) {
        let found = data::matching(root, &one.from, &one.to);
        if found.is_empty() {
            missing.push(&*one.from);
        }
        for (from, to) in found {
            data::put(&from, &place.share.join(to), way)?;
        }
    }
    let mut names = vec![app.program.clone()];
    for service in &services {
        names.push(system.daemon(service)?.package.clone());
    }
    names.extend(platform.host.package.clone());
    let parts = packages.parts(names)?;
    for (from, to) in data::translations(root, &parts) {
        data::put(&from, &place.share.join(to), way)?;
    }
    // What we draw in the look of the platform. byo-settings reads it.
    let theme = root
        .join("platforms")
        .join(&platform.name)
        .join("look.toml");
    if theme.is_file() {
        data::put(&theme, &place.share.join("byo-os/looks/platform.toml"), way)?;
    }
    if !missing.is_empty() {
        let missing = missing.join(", ");
        println!("Going on without these files, which ./build.sh gets or makes: {missing}");
    }
    for file in &platform.file {
        let from = words.fill(&file.from);
        let found = data::matching(root, &from, &file.to);
        if found.is_empty() {
            let name = &platform.name;
            return Err(format!(
                "{from} isn’t there, but platforms/{name}/platform.toml wants it."
            ));
        }
        for (from, to) in found {
            data::put(&from, &folder.join(to), Way::Copy)?;
        }
    }
    let entry = place.share.join("applications").join(app.entry_name());
    crate::write(&entry, app.translated_entry(root))?;
    crate::write(&place.config.join(CONFIG), session.to_string())?;
    if let Some(to) = &platform.icon {
        icon::write(root, app, &place.bundle.join(to))?;
    }
    let uses: Vec<String> = all.common.uses(app, &services).cloned().collect();
    let start = bundle::finish(&Made {
        root,
        platform,
        place: &place,
        app,
        uses: &uses,
        look,
        words: &words,
        is_windows,
        is_release: options.is_release,
    })?;
    words.add("start", &start);
    Ok(Built {
        folder,
        place,
        words,
    })
}

/// What the device that is connected needs, if the platform has more than one kind of them
pub fn target_of_device(platform: &Platform) -> Result<Option<String>> {
    let Some(device) = &platform.device else {
        return Ok(None);
    };
    let words = Words::of(platform, None);
    let mut ask = device.ask.iter().map(|w| words.fill(w));
    let mut command = Command::new(ask.next().unwrap_or_default());
    // Without this program, `doctor` says more about it.
    let Ok(output) = command.args(ask).output() else {
        return Ok(None);
    };
    if !output.status.success() {
        let why = String::from_utf8_lossy(&output.stderr);
        return Err(format!("No device can start it: {}", why.trim()));
    }
    let answer = String::from_utf8_lossy(&output.stdout);
    let answer = answer.trim();
    let target = device.targets.get(answer).cloned();
    let title = &platform.title;
    let target = target.ok_or_else(|| {
        format!("The device has the processor “{answer}”, which isn’t supported on {title}.")
    });
    target.map(Some)
}

/// Start what was built, and wait until it ends.
pub fn run(platform: &Platform, built: &Built, options: &Options) -> Result<()> {
    if platform.bundle == Kind::Web {
        return serve::serve(&built.folder);
    }
    if !platform.runs_here() {
        if platform.start.is_empty() {
            let systems = platform.runs_on.join(" or ");
            return Err(format!(
                "It can only be started on {systems}. Take the folder there."
            ));
        }
        let arguments = &options.arguments;
        let mut all = platform.start.iter();
        if !arguments.is_empty() && !all.any(|line| words::takes_arguments(line)) {
            return Err("Arguments for the app are only possible where it runs by itself.".into());
        }
        let list = words::list(arguments).ok_or("An argument has a zero byte in it.")?;
        let mut words = built.words.clone();
        words.add("args-list", list);
        for line in &platform.start {
            let line = words.command(line, arguments);
            let Some((program, args)) = line.split_first() else {
                continue;
            };
            run_command(Command::new(program).args(args).current_dir(&built.folder))?;
        }
        return Ok(());
    }
    let place = &built.place;
    let config = place.config.join(CONFIG);
    let mut command = Command::new(place.programs.join(ORCHESTRATOR));
    let old = std::env::var_os("PATH").unwrap_or_default();
    let paths = std::iter::once(place.programs.clone()).chain(std::env::split_paths(&old));
    let paths = std::env::join_paths(paths).map_err(|e| format!("PATH can’t be set: {e}"))?;
    command.args(&options.arguments).env("PATH", paths);
    command.env("BYO_CONFIG", config);
    command.env("BYO_ASSETS", place.share.join("byo-os/assets"));
    #[cfg(unix)]
    {
        let old = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
        let old = if old.is_empty() {
            bundle::DATA_FOLDERS
        } else {
            &old
        };
        command.env("XDG_DATA_DIRS", format!("{}:{old}", place.share.display()));
    }
    run_command(&mut command)
}
