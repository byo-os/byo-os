//! What others may connect to: finds out who decides about that, and changes it, in a thread of its own, as people may take a while to
//! enter their password.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Receiver;

use byo_network_firewall::Incoming;

use crate::firewalld::Firewalld;
use crate::mac;
use crate::ufw::{self, Ufw};
use byo_kit::tr;

/// Where the system has its own programs
const FOLDERS: [&str; 4] = ["/usr/sbin", "/usr/bin", "/sbin", "/bin"];

/// Where systemd has its units
const UNITS: [&str; 4] = [
    "/etc/systemd/system",
    "/usr/lib/systemd/system",
    "/lib/systemd/system",
    "/usr/local/lib/systemd/system",
];

/// What people can do
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// Turn it on or off, also for the next start.
    Power(bool),
    /// Read the rules, which needs the password.
    Unlock,
    /// Which zone networks are in that aren't in another one
    Zone(String),
    /// Allow a service or port.
    Allow { zone: String, what: String },
    /// Take a rule away.
    Remove { zone: String, what: String },
    /// Show where the system has its settings for it.
    Settings,
    /// Start the service for connections of apps.
    StartApps,
}

pub enum Job {
    Look,
    /// With the number of whoever waits for it
    Change(u64, Change),
}

pub enum Found {
    Looked(Incoming),
    Changed(u64, Result<(), String>),
}

/// A program that nobody but the system itself could have put there
pub fn system_program(name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt as _;
    let mut paths = FOLDERS.iter().map(|f| Path::new(f).join(name));
    paths.find(|path| {
        let found = std::fs::metadata(path);
        found.is_ok_and(|m| {
            m.is_file() && m.uid() == 0 && m.mode() & 0o022 == 0 && m.mode() & 0o111 != 0
        })
    })
}

/// Whether systemd knows a service
fn has_unit(name: &str) -> bool {
    UNITS.iter().any(|f| Path::new(f).join(name).exists())
}

/// Turn a service on or off, now and for the next start. The system asks for the password.
fn systemctl(is_on: bool, unit: &str) -> Result<(), String> {
    let systemctl = system_program("systemctl");
    let systemctl = systemctl.ok_or(tr!("This system doesn’t use systemd."))?;
    let what = if is_on { "enable" } else { "disable" };
    let output = Command::new(systemctl)
        .args([what, "--now", "--", unit])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let errors = String::from_utf8_lossy(&output.stderr);
    tracing::warn!("systemctl {what} {unit}: {}", errors.trim());
    Err(explain(&errors))
}

/// The last line of systemctl, as something for people
fn explain(errors: &str) -> String {
    let is_denied = ["Access denied", "authentication required", "Not authorized"]
        .iter()
        .any(|text| errors.contains(text));
    if is_denied {
        return tr!("An administrator password is required.").to_owned();
    }
    let mut lines = errors.lines().map(str::trim);
    let line = lines.rfind(|l| !l.is_empty());
    line.unwrap_or(tr!("Unknown error")).to_owned()
}

/// Who is there on this computer
pub struct System {
    firewalld: Option<Firewalld>,
    ufw: Ufw,
}

const FIREWALLD: &str = "firewalld.service";

/// It isn't called the same everywhere.
const OPENSNITCH: [&str; 2] = ["opensnitchd.service", "opensnitch.service"];

impl System {
    /// `tell` is called if there are other rules now.
    pub fn new(tell: impl Fn() + Send + Sync + 'static) -> Self {
        let is_linux = cfg!(target_os = "linux");
        Self {
            firewalld: is_linux.then(|| Firewalld::new(tell)).flatten(),
            ufw: Ufw::default(),
        }
    }

    /// The one that is on counts, or else one that is installed.
    fn firewalld(&self) -> Option<&Firewalld> {
        let firewalld = self.firewalld.as_ref()?;
        let has_ufw = || ufw::program().is_some() && ufw::is_on();
        let is_it = firewalld.is_on() || (has_unit(FIREWALLD) && !has_ufw());
        is_it.then_some(firewalld)
    }

    fn look(&self) -> Incoming {
        if cfg!(target_os = "macos") {
            return mac::look();
        }
        if let Some(firewalld) = self.firewalld() {
            return firewalld.look();
        }
        match ufw::program() {
            Some(_) => self.ufw.look(),
            None => Incoming::default(),
        }
    }

    fn change(&mut self, change: &Change) -> Result<(), String> {
        if cfg!(target_os = "macos") {
            return match change {
                Change::Settings => mac::open_settings(),
                _ => Err(tr!("Use System Settings to change the firewall.").to_owned()),
            };
        }
        if *change == Change::StartApps {
            let unit = OPENSNITCH.into_iter().find(|u| has_unit(u));
            return systemctl(true, unit.ok_or(tr!("OpenSnitch isn’t installed."))?);
        }
        match self.firewalld() {
            Some(firewalld) => match change {
                Change::Power(is_on) => systemctl(*is_on, FIREWALLD),
                change => firewalld.change(change),
            },
            None => self.ufw.change(change),
        }
    }
}

/// Do one job after the other, until nobody has any more.
pub fn run(mut system: System, jobs: &Receiver<Job>, tell: impl Fn(Found)) {
    while let Ok(job) = jobs.recv() {
        if let Job::Change(number, change) = job {
            tell(Found::Changed(number, system.change(&change)));
        }
        tell(Found::Looked(system.look()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_of_systemctl() {
        let text = "Failed to enable unit: Access denied\n";
        assert_eq!(explain(text), "An administrator password is required.");
        let text = "a\nFailed to start x.service: Unit x.service not found.\n\n";
        assert!(explain(text).starts_with("Failed to start x.service"));
    }

    #[test]
    fn only_programs_of_the_system() {
        assert_eq!(system_program("no-such-program"), None);
        assert_eq!(system_program("../../tmp/x"), None);
    }
}
