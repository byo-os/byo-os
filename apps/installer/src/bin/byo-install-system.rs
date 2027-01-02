//! `byo-install-system` puts the system on a disk, as root. The installer starts it with `pkexec`, and gives it a plan in JSON as its
//! input. It writes `==> …` for each step and `percent 40` or `percent unknown`, and at the end an error to stderr. See `INSTALLER.md`.
//!
//! ```text
//! byo-install-system --install             the plan is the input
//! byo-install-system --check               only say whether the plan could be done
//! byo-install-system --keyboard <layout>   use this layout in the live system, which starts the session again
//! ```

use std::fs::{self, File, OpenOptions};
use std::io::{Read as _, Write as _};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

use byo_installer::engine::{self, Engine, Say, System};
use byo_installer::plan::Plan;
use byo_installer::{disks, flavor, live_marker};

const LOG: &str = "/var/log/byo-install.log";

/// This computer. All that programs say goes to the log.
struct Here {
    log: File,
}

impl Here {
    fn new() -> std::io::Result<Self> {
        let mut options = OpenOptions::new();
        let log = options.create(true).append(true).mode(0o600).open(LOG)?;
        Ok(Self { log })
    }

    fn note(&mut self, text: &str) {
        // Without a log, it can still be installed.
        let _ = writeln!(self.log, "{text}");
    }

    fn command(&mut self, program: &str, arguments: &[&str]) -> Command {
        // Arguments never have passwords in them.
        self.note(&format!("+ {program} {}", arguments.join(" ")));
        let mut command = Command::new(program);
        command.args(arguments).env("LC_ALL", "C.UTF-8");
        command
    }

    fn log(&self) -> std::io::Result<Stdio> {
        self.log.try_clone().map(Stdio::from)
    }
}

/// What to say if a program fails. The reason is in the log, in the words of that program.
fn failed(program: &str, why: impl std::fmt::Display) -> String {
    format!("“{program}” failed: {why}. Details are in {LOG}.")
}

impl System for Here {
    fn run(&mut self, program: &str, arguments: &[&str], input: &str) -> Result<String, String> {
        // The one that matters is in the new system.
        let name = match (program, arguments) {
            ("chroot", [_, inside, ..]) => *inside,
            _ => program,
        };
        let mut command = self.command(program, arguments);
        let mut run = || -> std::io::Result<(std::process::ExitStatus, String)> {
            command.stdin(Stdio::piped()).stdout(Stdio::piped());
            let mut child = command.stderr(self.log()?).spawn()?;
            if let Some(mut stdin) = child.stdin.take() {
                // One that doesn't read it says by itself whether that matters.
                let _ = stdin.write_all(input.as_bytes());
            }
            let output = child.wait_with_output()?;
            let text = String::from_utf8_lossy(&output.stdout).into_owned();
            Ok((output.status, text))
        };
        let (status, text) = run().map_err(|e| failed(name, e))?;
        self.note(text.trim_end());
        match status.success() {
            true => Ok(text),
            false => Err(failed(name, status)),
        }
    }

    fn run_with(
        &mut self,
        variables: &[(&str, String)],
        program: &str,
        arguments: &[&str],
        input: &str,
    ) -> Result<(), String> {
        let name = arguments.last().unwrap_or(&program).to_string();
        let mut command = self.command(program, arguments);
        command.envs(variables.iter().map(|(n, v)| (n, v)));
        let mut run = || -> std::io::Result<std::process::ExitStatus> {
            command.stdin(Stdio::piped()).stdout(self.log()?);
            let mut child = command.stderr(self.log()?).spawn()?;
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(input.as_bytes());
            }
            child.wait()
        };
        let status = run().map_err(|e| failed(&name, e))?;
        match status.success() {
            true => Ok(()),
            false => Err(failed(&name, status)),
        }
    }

    fn unpack(&mut self, image: &Path, to: &Path, tell: &mut dyn FnMut(u8)) -> Result<(), String> {
        const PROGRAM: &str = "unsquashfs";
        let (image, to) = (image.to_string_lossy(), to.to_string_lossy());
        let mut command = self.command(PROGRAM, &["-force", "-percentage", "-dest", &to, &image]);
        let wrong = |e: std::io::Error| failed(PROGRAM, e);
        command.stdin(Stdio::null()).stdout(Stdio::piped());
        let mut child = command.stderr(self.log().map_err(wrong)?).spawn();
        let child = child.as_mut().map_err(|e| failed(PROGRAM, e))?;
        // It writes numbers, each in a line or over the one before.
        let (mut number, mut last) = (None::<u32>, None);
        for byte in child
            .stdout
            .take()
            .into_iter()
            .flat_map(std::io::Read::bytes)
        {
            let byte = byte.map_err(wrong)?;
            if byte.is_ascii_digit() {
                let digit = u32::from(byte - b'0');
                number = Some(number.unwrap_or(0).saturating_mul(10).saturating_add(digit));
                continue;
            }
            let percent = number.take().filter(|n| *n <= 100 && Some(*n) > last);
            if let Some(percent) = percent {
                last = Some(percent);
                tell(percent as u8);
            }
        }
        match child.wait().map_err(wrong)? {
            status if status.success() => Ok(()),
            status => Err(failed(PROGRAM, status)),
        }
    }

    fn write(&mut self, path: &Path, text: &str) -> Result<(), String> {
        self.note(&format!("+ write {}", path.display()));
        let write = || {
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            // What it was a link to stays as it is.
            if path.is_symlink() {
                fs::remove_file(path)?;
            }
            fs::write(path, text)?;
            fs::set_permissions(path, fs::Permissions::from_mode(0o644))
        };
        write().map_err(|e| format!("{} can’t be written: {e}", path.display()))
    }

    fn make_folder(&mut self, path: &Path) -> Result<(), String> {
        fs::create_dir_all(path).map_err(|e| format!("{} can’t be made: {e}", path.display()))
    }

    fn read(&self, path: &Path) -> Option<String> {
        fs::read_to_string(path).ok()
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn has_uefi(&self) -> bool {
        Path::new("/sys/firmware/efi").is_dir()
    }

    fn memory(&self) -> u64 {
        let all = fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let line = all.lines().find_map(|l| l.strip_prefix("MemTotal:"));
        let number = line.and_then(|l| l.split_whitespace().next()?.parse::<u64>().ok());
        number.unwrap_or(0) * 1024
    }
}

fn read_plan() -> Result<Plan, String> {
    let mut text = String::new();
    let read = std::io::stdin().take(1 << 20).read_to_string(&mut text);
    read.map_err(|e| e.to_string())?;
    // The error of the library could have a part of a password in it.
    let mut plan: Plan = serde_json::from_str(&text).map_err(|_| "This isn’t a plan".to_owned())?;
    plan.check()?;
    plan.disk = plan.check_disk(&disks::list()?)?;
    Ok(plan)
}

fn install() -> Result<(), String> {
    let flavor = flavor::find()?;
    let plan = read_plan()?;
    // The window translates the names of the steps, but can't do that for errors with names in them. `pkexec` doesn't pass on its language.
    byo_kit::localized::set(&byo_kit::language::wanted(&plan.language));
    let mut here = Here::new().map_err(|e| format!("{LOG} can’t be written: {e}"))?;
    let mut say = |say: Say| match say {
        Say::Step(name) => println!("==> {name}"),
        Say::Percent(percent) => println!("percent {percent}"),
        Say::Unknown => println!("percent unknown"),
    };
    Engine::new(&mut here, &plan, &flavor, &mut say).install()?;
    println!("percent 100");
    Ok(())
}

/// The layout comes from whatever shows our compositor, which only reads it when it starts.
fn set_keyboard(keyboard: &str) -> Result<(), String> {
    if !byo_installer::layouts::all()
        .iter()
        .any(|l| l.id == keyboard)
    {
        return Err(format!("There is no keyboard layout “{keyboard}”"));
    }
    let mut here = Here::new().map_err(|e| format!("{LOG} can’t be written: {e}"))?;
    engine::set_keyboard(&mut here, Path::new("/"), keyboard)?;
    // greetd only logs someone in by itself once, and remembers that there.
    let _ = fs::remove_file("/run/greetd.run");
    // It would wait for the session that this is a part of otherwise.
    let arguments = ["--no-block", "restart", "greetd.service"];
    here.run("systemctl", &arguments, "").map(|_| ())
}

/// Do this again where nobody else sees what is mounted. Otherwise, services that have their own view of the files would get the
/// new system as well, keep it, and with it the disk, which couldn't be closed in the end. What others unmount is gone here, too.
fn apart() -> Result<(), String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let apart = ["unshare", "--mount", "--propagation", "slave"];
    // A disk that is only half written doesn't start, so the computer doesn't sleep meanwhile, also if it is closed.
    let mut awake = Command::new("systemd-inhibit");
    awake.args(["--what=sleep:handle-lid-switch", "--who=Installer"]);
    awake.arg("--why=The system is being installed").args(apart);
    let _ = awake.arg(&program).args(["--install", "apart"]).exec();
    // It only gets here without that program.
    let mut command = Command::new(apart[0]);
    command.args(&apart[1..]);
    let why = command.arg(program).args(["--install", "apart"]).exec();
    Err(format!("unshare can’t be started: {why}"))
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    // An installed system has no use for this, and could only lose something.
    if !live_marker().exists() {
        eprintln!("Start the computer from a disc or USB drive to install the system.");
        return ExitCode::FAILURE;
    }
    let done = match arguments.as_slice() {
        ["--install"] => apart(),
        ["--install", "apart"] => install(),
        ["--check"] => read_plan().map(|_| ()),
        ["--keyboard", keyboard] => set_keyboard(keyboard),
        _ => {
            eprintln!("byo-install-system --install, --check or --keyboard <layout>");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}
