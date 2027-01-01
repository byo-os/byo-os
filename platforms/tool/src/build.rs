//! `byo-native build` and `run`: cargo builds the programs, and they are put into a folder with all that they need.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::apps::App;
use crate::bundle::{self, Place};
use crate::data::{self, Way};
use crate::packages::Packages;
use crate::platforms::{Kind, Platform, Programs, Step};
use crate::session::{self, System};
use crate::{Result, Workspace, doctor, linked, serve};

pub const ORCHESTRATOR: &str = "byo-orchestrator";
const CONFIG: &str = "system.toml";

/// The configuration if someone has given arguments to the app, which only count once
const CONFIG_ONCE: &str = "system-run.toml";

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

#[derive(Debug, Default)]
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
    /// What starts it, in there
    pub start: String,
    place: Place,
}

/// What can stand for something in a command or path of `platform.toml`
struct Words<'a> {
    all: Vec<(&'a str, String)>,
}

impl Words<'_> {
    fn fill(&self, text: &str) -> String {
        let all = self.all.iter();
        all.fold(text.to_owned(), |text, (name, value)| {
            text.replace(&format!("{{{name}}}"), value)
        })
    }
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
fn cargo(folder: &Path, platform: &Platform) -> Command {
    // Not `$CARGO`, which would be that of our own toolchain
    let mut command = Command::new("cargo");
    platform.prepare(&mut command);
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
fn check(platform: &Platform, app: &App, look: Look) -> Result<()> {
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
    let missing = doctor::missing(platform);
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
    check(platform, app, look)?;
    let root = &all.root;
    let system = System::read(root)?;
    let packages = Packages::read(root)?;
    let services = all.common.services(app, &platform.without);
    let session = session::make(&system, &all.common, platform, app, &services, look);

    let target = options.target.as_deref().or(platform.target.as_deref());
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
    let place = Place::new(platform, &folder, app);
    let words = Words {
        all: vec![
            ("app", app.folder.clone()),
            ("id", app.id.clone()),
            ("name", app.name.clone()),
            ("out", folder.display().to_string()),
            ("bundle", place.bundle.display().to_string()),
            ("built", output.display().to_string()),
            ("work", work.display().to_string()),
            ("profile", profile.to_owned()),
            ("target", target.unwrap_or_default().to_owned()),
        ],
    };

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
            let mut command = cargo(root, platform);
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
            let mut command = cargo(&work, platform);
            command.arg("--target-dir").arg(&made);
            command.args(options.is_release.then_some("--release"));
            command.args(target.into_iter().flat_map(|t| ["--target", t]));
            run_command(&mut command)?;
        }
    }
    run_steps(root, &platform.step, true, &words)?;

    // Nothing of an older version stays.
    if folder.exists() {
        let wrong = |e| format!("{} can’t be emptied: {e}", folder.display());
        std::fs::remove_dir_all(&folder).map_err(wrong)?;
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
        let from = output.join(format!("{}{ending}", linked::NAME));
        let to = place.programs.join(format!("{}{ending}", app.program));
        data::put_program(&from, &to, way)?;
    }
    let mut missing = Vec::new();
    for one in all.common.data(app, &services) {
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
    let start = bundle::finish(platform, &place, app, look, is_windows)?;
    Ok(Built {
        folder,
        start,
        place,
    })
}

/// Start what was built, and wait until it ends.
pub fn run(platform: &Platform, app: &App, built: &Built, options: &Options) -> Result<()> {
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
        if !options.arguments.is_empty() {
            return Err("Arguments for the app are only possible where it runs by itself.".into());
        }
        let words = Words {
            all: vec![
                ("id", app.id.clone()),
                ("out", built.folder.display().to_string()),
                ("bundle", built.place.bundle.display().to_string()),
                ("start", built.start.clone()),
            ],
        };
        for line in &platform.start {
            let Some((program, args)) = line.split_first() else {
                continue;
            };
            let mut command = Command::new(words.fill(program));
            command.args(args.iter().map(|a| words.fill(a)));
            run_command(command.current_dir(&built.folder))?;
        }
        return Ok(());
    }
    let place = &built.place;
    let mut config = place.config.join(CONFIG);
    if !options.arguments.is_empty() {
        let mut session: toml::Table = crate::parse(&config)?;
        session::add_arguments(&mut session, app, &options.arguments);
        config = place.config.join(CONFIG_ONCE);
        crate::write(&config, session.to_string())?;
    }
    let mut command = Command::new(place.programs.join(ORCHESTRATOR));
    let old = std::env::var_os("PATH").unwrap_or_default();
    let paths = std::iter::once(place.programs.clone()).chain(std::env::split_paths(&old));
    let paths = std::env::join_paths(paths).map_err(|e| format!("PATH can’t be set: {e}"))?;
    command.env("PATH", paths);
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
