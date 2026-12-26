//! Writes the list of what our programs are made of, with all licenses, for `byo-licenses`. See `LICENSES.md`.
//!
//!   byo-licenses-collect [--root FOLDER] [--target TRIPLE] [FILE]

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use byo_licenses::cargo::Metadata;
use byo_licenses::collect::{BY_HAND, ByHand, collect};
use byo_licenses::data;

const USAGE: &str = "byo-licenses-collect [--root FOLDER] [--target TRIPLE] [FILE]";

#[derive(Default)]
struct Args {
    root: Option<PathBuf>,
    target: Option<String>,
    file: Option<PathBuf>,
}

fn other(text: impl Into<String>) -> io::Error {
    io::Error::other(text.into())
}

fn args() -> io::Result<Args> {
    let mut args = Args::default();
    let mut words = std::env::args().skip(1);
    while let Some(word) = words.next() {
        let mut value = || words.next().ok_or_else(|| other(USAGE));
        match word.as_str() {
            "--root" => args.root = Some(value()?.into()),
            "--target" => args.target = Some(value()?),
            _ if word.starts_with('-') || args.file.is_some() => return Err(other(USAGE)),
            _ => args.file = Some(word.into()),
        }
    }
    Ok(args)
}

/// The folder with our code: this one, or one that it is in, or that where this was built
fn root() -> io::Result<PathBuf> {
    let here = std::env::current_dir()?;
    let mut folders = here.ancestors();
    let found = folders.find(|f| f.join(BY_HAND).is_file());
    let found = found.map(Path::to_owned).or_else(data::checkout);
    found.ok_or_else(|| other("The folder with our code isn’t here. Say where it is with --root"))
}

fn output(command: &mut Command) -> io::Result<Vec<u8>> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command
        .output()
        .map_err(|e| other(format!("{name} can’t be started: {e}")))?;
    match output.status.success() {
        true => Ok(output.stdout),
        false => Err(other(format!(
            "{name} has failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))),
    }
}

fn run() -> io::Result<()> {
    let args = args()?;
    let root = match args.root {
        Some(root) => root.canonicalize()?,
        None => root()?,
    };
    // In the folder, so that rustup takes the version that we use.
    let command = |variable: &str, name: &str| {
        let program = std::env::var_os(variable).unwrap_or_else(|| name.into());
        let mut command = Command::new(program);
        command.current_dir(&root);
        command
    };
    let version = output(command("RUSTC", "rustc").arg("-vV"))?;
    let version = String::from_utf8_lossy(&version).into_owned();
    let host = version.lines().find_map(|l| l.strip_prefix("host: "));
    let target = args.target.as_deref().or(host);
    let target = target.ok_or_else(|| other("rustc doesn’t say what this computer is"))?;
    let sysroot = output(command("RUSTC", "rustc").args(["--print", "sysroot"]))?;
    let sysroot = PathBuf::from(String::from_utf8_lossy(&sysroot).trim());
    let metadata = output(command("CARGO", "cargo").args([
        "metadata",
        "--format-version",
        "1",
        "--locked",
        "--offline",
        "--filter-platform",
        target,
    ]))?;
    let metadata = Metadata::parse(&metadata)?;
    let by_hand = std::fs::read_to_string(root.join(BY_HAND))?;
    let by_hand = ByHand::parse(&by_hand)?;
    let rust = sysroot.join("share/doc/rust");
    let (shipped, missing) = collect(&root, &metadata, &by_hand, Some(&rust));
    for line in missing {
        eprintln!("{line}");
    }
    let file = args.file.or_else(data::own_file);
    let file = file.ok_or_else(|| other(USAGE))?;
    shipped.write(&file)?;
    eprintln!(
        "{}: {} programs, {} parts, {} texts",
        file.display(),
        shipped.programs.len(),
        shipped.items.len(),
        shipped.texts.len()
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
