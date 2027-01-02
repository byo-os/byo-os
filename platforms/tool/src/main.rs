//! `byo-native`: builds and starts one of our apps on its own, on any platform. See `TOOL.md`, and `APPS.md` for `app.toml`.

mod apps;
mod build;
mod bundle;
mod check;
mod common;
mod data;
mod doctor;
mod icon;
mod linked;
mod packages;
mod platforms;
mod relocations;
mod serve;
mod session;
#[cfg(test)]
mod tests;
mod words;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use apps::App;
use build::{Look, Options};
use common::Common;
use platforms::Platform;

const HELP: &str = "\
Build and start apps of BYO/OS on their own, on any platform.

  byo-native build <platform> <app>…      make what is needed to run it, in target/native/<platform>/<app>
  byo-native run <platform> <app> [-- …]  the same, and start it, with these arguments
  byo-native apps <platform>              which apps there are on a platform, and why others aren’t there
  byo-native list                         all platforms and apps
  byo-native doctor [platform]            what is missing on this computer to build for it
  byo-native check                        find mistakes in all app.toml and platform.toml
  byo-native entries [folder]             write the .desktop files of all apps, next to them or into a folder

  --look byo|native   with our own controls, or those of the platform, which is the default if it has some
  --release           faster programs that take longer to build, with everything in one folder that can be moved
  --target <triple>   another processor or system than the usual one of the platform, or of the phone that is connected";

pub type Result<T> = std::result::Result<T, String>;

/// Everything that is described in files
pub struct Workspace {
    pub root: PathBuf,
    pub common: Common,
    pub apps: Vec<App>,
    pub platforms: Vec<Platform>,
}

impl Workspace {
    pub fn read(root: &Path) -> Result<Self> {
        Ok(Self {
            root: root.to_owned(),
            common: Common::read(root)?,
            apps: apps::read_all(root)?,
            platforms: platforms::read_all(root)?,
        })
    }

    fn app(&self, name: &str) -> Result<&App> {
        let is_it = |app: &&App| app.folder == name || app.program == name || app.id == name;
        let found = self.apps.iter().find(is_it);
        found.ok_or_else(|| format!("There is no app “{name}”. “byo-native list” shows all."))
    }

    fn platform(&self, name: &str) -> Result<&Platform> {
        let found = self.platforms.iter().find(|p| p.name == name);
        found.ok_or_else(|| {
            let names: Vec<&str> = self.platforms.iter().map(|p| &*p.name).collect();
            let names = names.join(", ");
            format!("There is no platform “{name}”. These are there: {names}.")
        })
    }
}

/// The folder with all of our code: this one, one that it is in, or the one where this was built
fn root() -> Result<PathBuf> {
    let is_root = |f: &&Path| f.join(common::FILE).is_file();
    let here = std::env::current_dir().map_err(|e| format!("This folder can’t be read: {e}"))?;
    let built = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut all = here.ancestors().chain(built.ancestors());
    let found = all.find(is_root).map(Path::to_owned);
    found.ok_or_else(|| "Run this in the folder with the code of BYO/OS.".into())
}

/// Read a file with its path in the error.
pub fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).map_err(|e| format!("{} can’t be read: {e}", path.display()))
}

pub fn write(path: &Path, content: impl AsRef<[u8]>) -> Result<()> {
    if let Some(folder) = path.parent() {
        make_folder(folder)?;
    }
    std::fs::write(path, content).map_err(|e| format!("{} can’t be written: {e}", path.display()))
}

pub fn make_folder(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path).map_err(|e| format!("{} can’t be made: {e}", path.display()))
}

/// What is in a file with TOML
pub fn parse<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    toml::from_str(&read(path)?)
        .map_err(|e| format!("There is a mistake in {}: {e}", path.display()))
}

struct Args {
    words: Vec<String>,
    options: Options,
}

fn arguments(mut all: impl Iterator<Item = String>) -> Result<Args> {
    let mut words = Vec::new();
    let mut options = Options::default();
    while let Some(word) = all.next() {
        let mut value = || all.next().ok_or(format!("“{word}” needs a value."));
        match word.as_str() {
            "--release" => options.is_release = true,
            "--look" => {
                let look = value()?;
                let known = Look::named(&look);
                let known = known.ok_or(format!("There is no look “{look}”, only byo and native."));
                options.look = Some(known?);
            }
            "--target" => options.target = Some(value()?),
            "--" => options.arguments = all.by_ref().collect(),
            "-h" | "--help" => words.insert(0, "help".into()),
            _ if word.starts_with('-') => return Err(format!("There is no option “{word}”.")),
            _ => words.push(word),
        }
    }
    Ok(Args { words, options })
}

fn show_apps(all: &Workspace, platform: &Platform) -> Result<()> {
    let is_offered = |app: &&App| app.part_of.is_none();
    let (there, others): (Vec<&App>, Vec<&App>) =
        (all.apps.iter().filter(is_offered)).partition(|app| platform.lacks_for(app).is_empty());
    let unready = linked::unready(all, platform, there.iter().copied())?;
    let is_ready = |app: &&&App| unready.iter().all(|(other, _)| other.folder != app.folder);
    println!("On {}:\n", platform.title);
    for app in there.iter().filter(is_ready) {
        println!("  {:<18} {}", app.folder, app.name);
    }
    if !unready.is_empty() {
        println!("\nNot yet, as all programs have to be in one there:\n");
    }
    for (app, programs) in &unready {
        let programs = programs.join(", ");
        println!("  {:<18} {programs} can only run on their own", app.folder);
    }
    if !others.is_empty() {
        println!("\nNot there:\n");
    }
    for app in others {
        for (at, why) in platform.lacks_for(app).into_iter().enumerate() {
            let name = if at == 0 { &*app.folder } else { "" };
            println!("  {name:<18} {}: {}", why.need, why.reason);
        }
    }
    Ok(())
}

fn show_all(all: &Workspace) {
    println!("Platforms:\n");
    for platform in &all.platforms {
        println!("  {:<18} {}", platform.name, platform.title);
    }
    println!("\nApps:\n");
    for app in all.apps.iter().filter(|a| a.part_of.is_none()) {
        println!("  {:<18} {}: {}", app.folder, app.name, app.comment);
    }
}

fn build_all(all: &Workspace, words: &[&str], options: &Options, is_run: bool) -> Result<()> {
    let [platform, apps @ ..] = words else {
        return Err("Say for which platform, such as “byo-native build gtk notes”.".into());
    };
    let platform = all.platform(platform)?;
    if apps.is_empty() {
        return Err(format!(
            "Say which app. “byo-native apps {}” shows all.",
            platform.name
        ));
    }
    if is_run && apps.len() > 1 {
        return Err(
            "Only one app can be started at a time. Arguments for it come after “--”.".into(),
        );
    }
    if !is_run && !options.arguments.is_empty() {
        return Err("Only “run” takes arguments for the app.".into());
    }
    // All names first, before one of them takes long
    let apps = apps.iter().map(|name| all.app(name));
    let apps = apps.collect::<Result<Vec<_>>>()?;
    let unready = linked::unready(all, platform, apps.iter().copied())?;
    if !unready.is_empty() {
        let list = unready.iter();
        let list = list.map(|(app, programs)| format!("\n  {}: {}", app.name, programs.join(", ")));
        return Err(format!(
            "On {}, all programs have to be in one, but these can only run on their own so far:{}\n\
             Each needs a library with “run”, see “One process” in platforms/PLATFORMS.md.",
            platform.title,
            list.collect::<String>()
        ));
    }
    let mut options = options.clone();
    if is_run && options.target.is_none() {
        options.target = build::target_of_device(platform)?;
    }
    for app in apps {
        let built = build::build(all, platform, app, &options)?;
        println!("{} is in {}", app.name, built.folder.display());
        if is_run {
            build::run(platform, &built, &options)?;
        }
    }
    Ok(())
}

fn act(args: &Args) -> Result<()> {
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    let Some((&command, rest)) = words.split_first().filter(|(first, _)| **first != "help") else {
        println!("{HELP}");
        return Ok(());
    };
    let all = Workspace::read(&root()?)?;
    match (command, rest) {
        ("build" | "run", _) => build_all(&all, rest, &args.options, command == "run"),
        ("apps", [platform]) => show_apps(&all, all.platform(platform)?),
        ("apps", _) => Err("Say on which platform, such as “byo-native apps ios”.".into()),
        ("list", []) => {
            show_all(&all);
            Ok(())
        }
        ("doctor", []) => {
            for platform in &all.platforms {
                doctor::show(platform);
            }
            Ok(())
        }
        ("doctor", [platform]) => match doctor::show(all.platform(platform)?) {
            true => Ok(()),
            false => Err("Something is missing.".into()),
        },
        ("check", []) => {
            let mistakes = check::find(&all)?;
            if mistakes.is_empty() {
                println!("No mistakes.");
                return Ok(());
            }
            Err(mistakes.join("\n"))
        }
        ("entries", []) => apps::write_entries(&all, None),
        ("entries", [folder]) => apps::write_entries(&all, Some(Path::new(folder))),
        _ => Err(format!(
            "This isn’t possible: “{}”.\n\n{HELP}",
            words.join(" ")
        )),
    }
}

fn main() -> ExitCode {
    match arguments(std::env::args().skip(1)).and_then(|args| act(&args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
