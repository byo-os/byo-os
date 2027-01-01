//! `byo-native doctor`: what is missing on this computer to build for a platform, and how to get it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::platforms::{Platform, Requirement};
use crate::words::Words;

/// Programs that install others, by their names in `get`, with how to ask them
const MANAGERS: [(&str, &str, &str); 6] = [
    ("apt", "apt-get", "sudo apt install"),
    ("dnf", "dnf", "sudo dnf install"),
    ("pacman", "pacman", "sudo pacman -S"),
    ("zypper", "zypper", "sudo zypper install"),
    ("brew", "brew", "brew install"),
    ("winget", "winget", "winget install"),
];

/// For those without a package
const ANY: &str = "any";

fn find(program: &str) -> Option<PathBuf> {
    let all = std::env::var_os("PATH")?;
    let name = format!("{program}{}", std::env::consts::EXE_SUFFIX);
    let mut all = std::env::split_paths(&all).map(|folder| folder.join(&name));
    all.find(|path| path.is_file())
}

/// Whether a command works, without showing what it says
fn works(command: &mut Command) -> bool {
    let command = command.stdin(Stdio::null()).stdout(Stdio::null());
    command
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn has_target(platform: &Platform, target: &str, words: &Words) -> bool {
    let mut command = Command::new("rustc");
    platform.prepare(&mut command, words);
    let output = command.args(["--print", "sysroot"]).output();
    let Ok(output) = output else {
        return false;
    };
    let folder = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let libraries = PathBuf::from(folder).join("lib/rustlib").join(target);
    libraries.join("lib").is_dir()
}

fn is_there(platform: &Platform, one: &Requirement, words: &Words) -> bool {
    let has_program = one.program.as_ref().is_none_or(|p| find(p).is_some());
    let has_target = |t: &String| has_target(platform, &words.fill(t), words);
    let has_target = one.target.as_ref().is_none_or(has_target);
    let has_folder = |f: &String| Path::new(&words.fill(f)).is_dir();
    let has_folder = one.folder.as_ref().is_none_or(has_folder);
    let has_library = one.library.as_ref().is_none_or(|library| {
        let mut command = Command::new("pkg-config");
        match &one.version {
            Some(version) => command.arg(format!("--atleast-version={version}")),
            None => command.arg("--exists"),
        };
        works(command.arg(library))
    });
    has_program && has_target && has_folder && has_library
}

fn how_to_get(one: &Requirement) -> Option<String> {
    let mut managers = MANAGERS
        .iter()
        .filter(|(_, program, _)| find(program).is_some());
    let package =
        managers.find_map(|(name, _, ask)| Some(format!("{ask} {}", one.get.get(*name)?)));
    package.or_else(|| one.get.get(ANY).cloned())
}

/// A line for each thing, with how to get it. Without a `target`, it is about the usual one.
pub fn missing(platform: &Platform, target: Option<&str>) -> Vec<String> {
    if !platform.builds_here() {
        let systems = platform.builds_on.join(" or ");
        return vec![format!("A computer with {systems}")];
    }
    let is_for_us = |r: &&Requirement| r.on.as_ref().is_none_or(|on| on == std::env::consts::OS);
    let all = platform.requires.iter().filter(is_for_us);
    let words = Words::of(platform, target);
    let missing = all.filter(|one| !is_there(platform, one, &words));
    let lines = missing.map(|one| match how_to_get(one) {
        Some(how) => format!("{}: {}", one.name, words.fill(&how)),
        None => one.name.clone(),
    });
    lines.collect()
}

/// Returns whether everything is there.
pub fn show(platform: &Platform) -> bool {
    let missing = missing(platform, None);
    if missing.is_empty() {
        println!("{}: all is there.", platform.title);
        return true;
    }
    println!("{}: missing are", platform.title);
    for line in &missing {
        println!("  {line}");
    }
    false
}
