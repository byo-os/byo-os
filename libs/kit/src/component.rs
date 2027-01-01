//! Programs of others that something here needs, but that aren't a part of BYO/OS: what they are, how they get here, and a
//! view that offers it. See `services/COMPONENTS.md`.
//!
//! Nothing here has the rights of an administrator, or asks for a password: a download goes into the folder of the user, and
//! its script checks what it gets. Packages are installed by the package manager of the system, which checks where they are
//! from, and whether someone may do that. People also see the command for it.
//!
//! What there is stands in the [`list`]. `byo-components` shows it all in Settings, and removes things again.

pub mod items;
pub mod list;

use std::env::consts::EXE_SUFFIX;
use std::io::{BufRead as _, BufReader, Read, Result};
#[cfg(unix)]
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use byo::Prop;

use crate::localized::Domain;
use crate::out::{SharedOut, flag, val};
use crate::page::{Page, cut, flag_if};
use crate::{formats, tr};

/// Where programs are that aren't in the `PATH` of a desktop
const FOLDERS: [&str; 9] = [
    "/usr/bin",
    "/usr/sbin",
    "/usr/local/bin",
    "/usr/local/sbin",
    "/opt/homebrew/bin",
    "/opt/homebrew/sbin",
    "/opt/local/bin",
    "/home/linuxbrew/.linuxbrew/bin",
    "/run/current-system/sw/bin",
];

/// Where the system has its own programs. What gets the rights of an administrator is only looked for here.
/// The last two are those of NixOS, whose programs that become root are in the first of them.
const SYSTEM_FOLDERS: [&str; 6] = [
    "/usr/bin",
    "/usr/sbin",
    "/bin",
    "/sbin",
    "/run/wrappers/bin",
    "/run/current-system/sw/bin",
];

/// Our program for PackageKit, see `services/dbus/src/install.rs`, and what tells D-Bus how to start that
const INSTALL_PACKAGE: &str = "byo-install-package";
const PACKAGEKIT: &str = "/usr/share/dbus-1/system-services/org.freedesktop.PackageKit.service";

/// The task while something is on its way. Each program has at most one.
const TASK: &str = "component-task";

/// The object of `byo-components`
pub const SERVICE: &str = "components:components";

/// Where a program is, if it is installed
pub fn program(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    let paths: Vec<PathBuf> = std::env::split_paths(&paths).collect();
    paths
        .into_iter()
        .chain(FOLDERS.map(PathBuf::from))
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(file_of(name)))
        .find(|path| is_program(path))
}

/// Whether a file with the name of a program is in the `PATH`, or at the path that it says
pub fn is_installed(program: &str) -> bool {
    let file = file_of(program);
    if program.contains(std::path::is_separator) {
        return Path::new(&file).is_file();
    }
    let paths = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&paths).any(|p| p.join(&file).is_file())
}

/// Programs of Windows end with `.exe`, and those of others with nothing.
fn file_of(program: &str) -> String {
    match program.ends_with(EXE_SUFFIX) {
        true => program.to_owned(),
        false => format!("{program}{EXE_SUFFIX}"),
    }
}

/// Only the name of a file says here whether it can be started. In a browser, none can.
#[cfg(not(unix))]
pub fn is_program(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "exe") && path.is_file()
}

/// Nobody knows here who has put it there.
#[cfg(not(unix))]
pub fn system_program(_: &str) -> Option<PathBuf> {
    None
}

/// Whether it is a file that can be started
#[cfg(unix)]
pub fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    let found = std::fs::metadata(path);
    found.is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// A program that nobody but the system itself could have put there
#[cfg(unix)]
pub fn system_program(name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt as _;
    let mut paths = SYSTEM_FOLDERS.iter().map(|f| Path::new(f).join(name));
    paths.find(|path| {
        let found = std::fs::metadata(path);
        is_program(path) && found.is_ok_and(|m| m.uid() == 0 && m.mode() & 0o022 == 0)
    })
}

/// One that someone has installed, where that of the system is no use to us. With Homebrew, it can also be one of a `package`
/// that isn't in the usual folders.
fn added_program(name: &str, package: Option<&str>) -> Option<PathBuf> {
    let of_package = package.into_iter().flat_map(|package| {
        let folders = ["/opt/homebrew/opt", "/usr/local/opt"].into_iter();
        folders.flat_map(move |f| ["bin", "sbin"].map(|b| Path::new(f).join(package).join(b)))
    });
    let known = FOLDERS.iter().filter(|f| !SYSTEM_FOLDERS.contains(f));
    of_package
        .chain(known.map(PathBuf::from))
        .map(|folder| folder.join(name))
        .find(|path| is_program(path))
}

/// What there is on a computer to install something with
struct Here<'a> {
    system: &'a str,
    processor: &'a str,
    /// Finds any program, and those of the system
    find: fn(&str) -> Option<PathBuf>,
    find_system: fn(&str) -> Option<PathBuf>,
    /// Our program for PackageKit, if that is there
    packagekit: Option<PathBuf>,
}

impl Here<'_> {
    fn new() -> Self {
        let ours = || {
            let own = std::env::current_exe().ok()?;
            Some(own.with_file_name(INSTALL_PACKAGE)).filter(|p| is_program(p))
        };
        Self {
            system: std::env::consts::OS,
            processor: std::env::consts::ARCH,
            find: program,
            find_system: system_program,
            packagekit: Path::new(PACKAGEKIT).exists().then(ours).flatten(),
        }
    }

    /// How a package can be installed without anyone typing the command, if its package manager is there
    fn install(&self, package: &'static Package) -> Option<Way> {
        let name = package.manager.program();
        let by = match package.manager {
            Manager::Brew => return Some(Way::Brew((self.find)(name)?, package)),
            Manager::Nix => By::Nix((self.find)(name)?),
            _ => {
                let manager = (self.find_system)(name)?;
                match (&self.packagekit, (self.find_system)("pkexec")) {
                    (Some(ours), _) => By::PackageKit(ours.clone()),
                    (None, Some(pkexec)) => By::Root { pkexec, manager },
                    (None, None) => return None,
                }
            }
        };
        Some(Way::Install(by, package))
    }
}

/// Something that is needed
#[derive(Debug, PartialEq)]
pub struct Component {
    pub name: &'static str,
    /// What people can do then, after “Install … to”, such as `play videos`
    pub to: &'static str,
    /// What else there is to know about it, for those who want to know more. It can be empty.
    pub why: &'static str,
    /// The website of the project
    pub from: &'static str,
    pub license: &'static str,
    /// Such as `100 MB`, or empty if that depends on what is there already
    pub size: &'static str,
    /// If the project has downloads that need no installation
    pub download: Option<Download>,
    /// How it is called elsewhere. The first of them whose package manager is there counts.
    pub packages: &'static [Package],
}

/// What is said about components is in files in `services/components/list`, which have a catalog of their own.
pub const TEXTS: Domain = Domain("components");

impl Component {
    /// In the language of whoever reads it, like the next ones
    pub fn shown_name(&self) -> &'static str {
        TEXTS.of(self.name)
    }

    pub fn shown_to(&self) -> &'static str {
        TEXTS.of(self.to)
    }

    pub fn shown_why(&self) -> &'static str {
        TEXTS.of(self.why)
    }

    pub fn shown_license(&self) -> &'static str {
        TEXTS.of(self.license)
    }
}

#[derive(Debug, PartialEq)]
pub struct Download {
    /// For `sh`. It has the addresses and checksums, and writes `progress <done> <all>` in bytes, and errors to stderr.
    /// If it gets `TERM`, it removes what is there so far.
    pub script: &'static str,
    /// What the script gets as `$1` and so on
    pub arguments: &'static [&'static str],
    /// Those that there are downloads for, as `std::env::consts` calls them: the system, and the processor. It is empty if it
    /// is the same everywhere.
    pub systems: &'static [(&'static str, &'static str)],
}

impl Download {
    /// What gets it. It goes into `byo` in `XDG_DATA_HOME`, or else in the folder of the user.
    pub fn command(&self) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", self.script, "component"]);
        command.args(self.arguments);
        // One of our own programs makes the dictionaries. It doesn't have to be in the `PATH`.
        let own = std::env::current_exe().map(|p| p.with_file_name("byo-conversion-build"));
        if let Some(own) = own.ok().filter(|p| is_program(p)) {
            command.env("BYO_CONVERSION_BUILD", own);
        }
        command
    }
}

#[derive(Debug, PartialEq)]
pub struct Package {
    pub manager: Manager,
    pub name: &'static str,
    /// What else there is to know about it
    pub note: &'static str,
}

impl Package {
    pub const fn new(manager: Manager, name: &'static str) -> Self {
        Self {
            manager,
            name,
            note: "",
        }
    }

    pub fn command(&self) -> String {
        format!("{}{}", self.manager.start(), self.name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Manager {
    Brew,
    Apt,
    Dnf,
    Pacman,
    Zypper,
    Apk,
    Nix,
}

impl Manager {
    /// In the order in which they are tried
    pub const ALL: [Self; 7] = [
        Self::Apt,
        Self::Dnf,
        Self::Pacman,
        Self::Zypper,
        Self::Apk,
        Self::Brew,
        Self::Nix,
    ];

    /// What it is called in the list
    pub fn key(self) -> &'static str {
        match self {
            Self::Brew => "brew",
            Self::Apt => "apt",
            Self::Dnf => "dnf",
            Self::Pacman => "pacman",
            Self::Zypper => "zypper",
            Self::Apk => "apk",
            Self::Nix => "nix",
        }
    }

    pub fn program(self) -> &'static str {
        match self {
            Self::Brew => "brew",
            Self::Apt => "apt-get",
            Self::Dnf => "dnf",
            Self::Pacman => "pacman",
            Self::Zypper => "zypper",
            Self::Apk => "apk",
            Self::Nix => "nix",
        }
    }

    /// The same for a program that can't ask anything. All of them still check whether packages are from who they should be,
    /// and none of them removes others for it.
    fn arguments(self) -> &'static [&'static str] {
        match self {
            Self::Apt => &["-y", "--no-remove", "-o", "APT::Status-Fd=1", "install"],
            Self::Dnf => &["-y", "install"],
            Self::Pacman => &["-S", "--needed", "--noconfirm"],
            Self::Zypper => &["--non-interactive", "install"],
            Self::Apk => &["add"],
            // They aren't run as root.
            Self::Brew | Self::Nix => &[],
        }
    }

    /// What comes before the name of a package
    fn start(self) -> &'static str {
        match self {
            Self::Brew => "brew install ",
            Self::Apt => "sudo apt install ",
            Self::Dnf => "sudo dnf install ",
            Self::Pacman => "sudo pacman -S ",
            Self::Zypper => "sudo zypper install ",
            Self::Apk => "sudo apk add ",
            Self::Nix => "nix profile install nixpkgs#",
        }
    }
}

/// How it can get here
#[derive(Debug, Clone, PartialEq)]
pub enum Way {
    Download(&'static Download),
    /// Homebrew does it, which is at this path.
    Brew(PathBuf, &'static Package),
    /// The system does it, and asks for a password by itself.
    Install(By, &'static Package),
    /// Someone has to type it, as there is nothing here that could ask for the password, or no Homebrew.
    Type(&'static Package),
    /// We don't know one here.
    Unknown,
}

/// Who installs a package
#[derive(Debug, Clone, PartialEq)]
pub enum By {
    /// The service of the system for that. Our program at this path talks to it.
    PackageKit(PathBuf),
    /// The package manager, which `pkexec` runs as root
    Root { pkexec: PathBuf, manager: PathBuf },
    /// Nix, which needs no other rights
    Nix(PathBuf),
}

impl By {
    /// All of it is from our own tables. There is no shell in between.
    fn command(&self, package: &Package) -> Command {
        match self {
            Self::PackageKit(ours) => {
                let mut command = Command::new(ours);
                command.arg(package.name);
                command
            }
            Self::Root { pkexec, manager } => {
                let mut command = Command::new(pkexec);
                // Without this, it would ask in the terminal that this was started from.
                command.arg("--disable-internal-agent").arg(manager);
                command.args(package.manager.arguments()).arg(package.name);
                command
            }
            Self::Nix(nix) => {
                let mut command = Command::new(nix);
                let features = "nix-command flakes";
                command.args(["--extra-experimental-features", features]);
                command.args(["profile", "install"]);
                command.arg(format!("nixpkgs#{}", package.name));
                command
            }
        }
    }
}

impl Component {
    /// How it can get onto this computer
    pub fn way(&'static self) -> Way {
        self.way_on(&Here::new())
    }

    fn way_on(&'static self, here: &Here) -> Way {
        let (system, processor) = (here.system, here.processor);
        if let Some(download) = &self.download
            && (download.systems.is_empty() || download.systems.contains(&(system, processor)))
        {
            return Way::Download(download);
        }
        if let Some(way) = self.packages.iter().find_map(|p| here.install(p)) {
            return way;
        }
        let mut packages = self.packages.iter();
        let there = packages.find(|p| (here.find)(p.manager.program()).is_some());
        let brew = || {
            let mut packages = self.packages.iter();
            let brew = packages.find(|p| system == "macos" && p.manager == Manager::Brew);
            brew.map(Way::Type)
        };
        there.map(Way::Type).or_else(brew).unwrap_or(Way::Unknown)
    }

    /// For where there is only space for a sentence or two
    pub fn hint(&'static self) -> String {
        let (name, to) = (self.shown_name(), self.shown_to());
        match self.way() {
            Way::Brew(_, package) | Way::Install(_, package) | Way::Type(package) => {
                let command = package.command();
                // Translators: {to} is such as “play videos”.
                let text = tr!(
                    "Install {name} to {to}, by running {command} in a terminal.",
                    name,
                    to,
                    command
                );
                with_more(text, more(package))
            }
            Way::Download(_) | Way::Unknown => {
                let website = self.from;
                // Translators: {to} is such as “play videos”.
                tr!(
                    "Install {name} to {to}. It’s available from {website}.",
                    name,
                    to,
                    website
                )
            }
        }
    }
}

/// What else there is to know about a package. If there is no `brew`, one has to get that first.
fn more(package: &Package) -> &'static str {
    match package.manager {
        Manager::Brew if program("brew").is_none() => {
            tr!(
                "This command requires Homebrew, which isn’t installed. You can get it from brew.sh."
            )
        }
        _ => TEXTS.of(package.note),
    }
}

/// Two sentences, if there is another one
fn with_more(text: String, more: &str) -> String {
    match more {
        "" => text,
        more => format!("{text} {more}"),
    }
}

/// What a script or program says while it runs
#[derive(Debug, Clone, PartialEq)]
pub enum What {
    /// So many bytes of all of them are there.
    At(u64, u64),
    /// So much of 100 is done.
    Percent(u8),
    /// What it does now
    Does(String),
    Ended(std::result::Result<(), String>),
}

/// The group of processes of something that runs, as scripts start others
#[derive(Debug)]
pub struct Job(u32);

impl Job {
    /// Run something, and hear how far it is. The last one is always `Ended`.
    pub fn start(
        command: &mut Command,
        mut tell: impl FnMut(What) + Send + 'static,
    ) -> Result<Self> {
        #[cfg(unix)]
        command.process_group(0);
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let (said, errors) = (child.stdout.take(), child.stderr.take());
        let job = Self(child.id());
        std::thread::spawn(move || {
            // One that isn't read would wait at some point.
            let errors = std::thread::spawn(move || {
                let mut text = Vec::new();
                if let Some(Err(e)) = errors.map(|mut e| e.read_to_end(&mut text)) {
                    tracing::warn!("can't read what went wrong: {e}");
                }
                String::from_utf8_lossy(&text).into_owned()
            });
            let lines = said
                .into_iter()
                .flat_map(|s| BufReader::new(s).split(b'\n'));
            for line in lines.map_while(Result::ok) {
                if let Some(what) = understand(&String::from_utf8_lossy(&line)) {
                    tell(what);
                }
            }
            let errors = errors.join().unwrap_or_default();
            tell(What::Ended(match child.wait() {
                Ok(status) if status.success() => Ok(()),
                Ok(_) => {
                    tracing::error!("can't get something: {}", errors.trim());
                    Err(why(&errors))
                }
                Err(e) => Err(e.to_string()),
            }));
        });
        Ok(job)
    }

    /// End it. It still says `Ended` then.
    pub fn stop(&self) {
        if !self.try_stop() {
            tracing::warn!("can't stop what runs");
        }
    }

    /// The same. Returns whether it has heard of it, which nothing does that runs as root.
    fn try_stop(&self) -> bool {
        let kill = format!("kill -TERM -{}", self.0);
        let mut command = Command::new("sh");
        let killed = command.args(["-c", &kill]).stderr(Stdio::null()).status();
        killed.is_ok_and(|s| s.success())
    }
}

/// A line such as `progress 1200 90000` or `percent 20`, `==> Pouring …` of Homebrew, or `dlstatus:1:20.0:Retrieving …` of
/// apt, which first gets everything and then installs it, each from 0 to 100
fn understand(line: &str) -> Option<What> {
    if let Some(step) = line.trim().strip_prefix("==> ") {
        return Some(What::Does(cut(step, 80)));
    }
    if let Some(percent) = line.strip_prefix("percent ") {
        let percent: u8 = percent.trim().parse().ok()?;
        return Some(What::Percent(percent.min(100)));
    }
    let apt = [("dlstatus:", 0.0), ("pmstatus:", 50.0)];
    let apt = apt
        .iter()
        .find_map(|(kind, from)| Some((line.strip_prefix(kind)?, *from)));
    if let Some((status, from)) = apt {
        // The name of a package can have a `:amd64` after it.
        let percent: f32 = status.split(':').skip(1).find_map(|p| p.parse().ok())?;
        return Some(What::Percent(
            (from + percent.clamp(0.0, 100.0) / 2.0) as u8,
        ));
    }
    let mut numbers = line.strip_prefix("progress ")?.split_whitespace();
    let mut next = || numbers.next()?.parse().ok();
    Some(What::At(next()?, next()?))
}

/// The one line that says most of what went wrong
fn why(errors: &str) -> String {
    // What `pkexec` says if nobody has entered the password, or nothing could ask for it
    if errors.contains("Request dismissed") {
        return tr!("The change wasn’t authorized.").to_owned();
    }
    if errors.contains("No authentication agent found") {
        return tr!("Your system has no way to ask for a password here.").to_owned();
    }
    let lines = errors.lines().map(str::trim);
    let mut lines = lines.filter(|l| !l.is_empty() && *l != "This incident has been reported.");
    // Homebrew says what to do about it after that.
    let error = lines.clone().find_map(|l| l.strip_prefix("Error: "));
    let line = error.or_else(|| lines.next_back());
    let line = line.map(|l| l.strip_prefix("E: ").unwrap_or(l));
    cut(line.unwrap_or(tr!("Unknown error")), 300)
}

/// Something that was said, and in which run. What comes from one that was stopped doesn't count any more.
#[derive(Debug, Clone, PartialEq)]
pub struct News {
    pub run: u64,
    pub what: What,
}

/// What news mean for the program that they are for
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    Nothing,
    /// It looks different now.
    Changed,
    /// It should be there now.
    Installed,
}

#[derive(Debug, Clone, PartialEq, Default)]
enum State {
    #[default]
    Rests,
    Runs {
        step: String,
        done: u64,
        all: u64,
        percent: Option<u8>,
        stop: Stop,
    },
    Failed(String),
}

/// Whether something can still be stopped. Packages may be half installed, so it can take a while, or be too late.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Stop {
    Can,
    Stops,
    TooLate,
}

/// What there is to say until there is something else
fn may_ask() -> &'static str {
    tr!("Your system may ask for a password first.")
}

/// What people see of it
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    component: &'static Component,
    way: Way,
    state: State,
    can_copy: bool,
    is_detailed: bool,
}

type Tell = Arc<dyn Fn(News) + Send + Sync>;

/// Show the list of all in the settings, at this one, or at one of the [`KINDS`](list::KINDS).
pub fn show(id: &str, out: &SharedOut) {
    out.batch(|em| em.message("show", SERVICE, &[val("id", id)]));
}

fn id_of(component: &'static Component) -> &'static str {
    let mut all = list::all().iter();
    let entry = all.find(|e| std::ptr::eq(&e.component, component));
    entry.map_or("", |e| e.id)
}

/// Gets a component if someone wants that. Whoever has it passes on events and news, and draws what is `shown`.
pub struct Installer {
    component: &'static Component,
    /// The app that the task is of
    app: &'static str,
    pub way: Way,
    /// The program puts the command onto the clipboard if `do-copy-command` is pressed.
    pub can_copy: bool,
    /// Someone wants to know more, such as the command.
    is_detailed: bool,
    state: State,
    tell: Option<Tell>,
    run: u64,
    job: Option<Job>,
}

impl Installer {
    pub fn new(component: &'static Component, app: &'static str) -> Self {
        Self {
            component,
            app,
            way: component.way(),
            can_copy: false,
            is_detailed: false,
            state: State::Rests,
            tell: None,
            run: 0,
            job: None,
        }
    }

    /// Who gets the news, from another thread, to give them to `hear`. Without anyone, nothing is ever started.
    pub fn tell(&mut self, tell: impl Fn(News) + Send + Sync + 'static) {
        self.tell = Some(Arc::new(tell));
    }

    /// Someone may have installed a package manager.
    pub fn look_again(&mut self) {
        if !self.is_running() {
            (self.way, self.state) = (self.component.way(), State::Rests);
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self.state, State::Runs { .. })
    }

    /// What someone would have to type
    pub fn command(&self) -> Option<String> {
        self.shown().command()
    }

    /// How much of 100 is done, if that is known
    pub fn percent(&self) -> Option<u8> {
        match self.state {
            State::Runs { done, all, .. } if all > 0 => {
                Some((done.saturating_mul(100) / all).min(100) as u8)
            }
            State::Runs { percent, .. } => percent,
            _ => None,
        }
    }

    /// Why it failed the last time
    pub fn trouble(&self) -> Option<&str> {
        match &self.state {
            State::Failed(why) => Some(why),
            _ => None,
        }
    }

    pub fn shown(&self) -> Shown {
        Shown {
            component: self.component,
            way: self.way.clone(),
            state: self.state.clone(),
            can_copy: self.can_copy,
            is_detailed: self.is_detailed,
        }
    }

    /// Something was pressed, without the `do-`. Returns whether that was for this.
    pub fn act(&mut self, name: &str, out: &SharedOut) -> bool {
        match name {
            "get-component" => self.start(out),
            "stop-component" => self.stop(out),
            "component-info" => self.is_detailed = !self.is_detailed,
            "show-components" => show(id_of(self.component), out),
            _ => return false,
        }
        true
    }

    /// An event of the task. Returns whether it was for this.
    pub fn event(&mut self, kind: &str, id: &str, out: &SharedOut) -> bool {
        if (id, kind) == (TASK, "cancel") {
            self.stop(out);
        }
        id == TASK
    }

    fn start(&mut self, out: &SharedOut) {
        if self.is_running() {
            return;
        }
        let mut command = match &self.way {
            Way::Download(download) => download.command(),
            Way::Brew(brew, package) => {
                let mut command = Command::new(brew);
                command.args(["install", package.name]);
                // It asks nothing, and leaves other packages as they are where it can.
                command.env("NONINTERACTIVE", "1");
                command.env("HOMEBREW_NO_ENV_HINTS", "1");
                command.env("HOMEBREW_NO_INSTALL_CLEANUP", "1");
                command
            }
            Way::Install(by, package) => by.command(package),
            Way::Type(_) | Way::Unknown => return,
        };
        let step = match &self.way {
            Way::Install(By::PackageKit(_) | By::Root { .. }, _) => may_ask(),
            _ => "",
        };
        self.run += 1;
        self.state = State::Runs {
            step: step.to_owned(),
            done: 0,
            all: 0,
            percent: None,
            stop: Stop::Can,
        };
        out.batch(|em| em.upsert("task", TASK, &self.task()));
        let Some(tell) = self.tell.clone() else {
            // Only in tests
            return;
        };
        let run = self.run;
        match Job::start(&mut command, move |what| tell(News { run, what })) {
            Ok(job) => self.job = Some(job),
            Err(e) => self.end(State::Failed(e.to_string()), out),
        }
    }

    fn stop(&mut self, out: &SharedOut) {
        let State::Runs { step, stop, .. } = &mut self.state else {
            return;
        };
        if let (Way::Install(..), Some(job)) = (&self.way, &self.job) {
            // Only once it has ended is it clear what is installed.
            if *stop == Stop::Can {
                let (next, text) = match job.try_stop() {
                    true => (Stop::Stops, tr!("Stopping…")),
                    false => (
                        Stop::TooLate,
                        tr!("The installation can’t be stopped anymore."),
                    ),
                };
                (*stop, *step) = (next, text.to_owned());
                out.batch(|em| em.patch("task", TASK, &self.task()));
            }
            return;
        }
        // It ends some time, but nobody waits for that.
        self.run += 1;
        if let Some(job) = &self.job {
            job.stop();
        }
        self.end(State::Rests, out);
    }

    fn end(&mut self, state: State, out: &SharedOut) {
        (self.state, self.job) = (state, None);
        out.batch(|em| em.destroy("task", TASK));
    }

    pub fn hear(&mut self, news: News, out: &SharedOut) -> Heard {
        let State::Runs {
            step,
            done,
            all,
            percent,
            stop,
        } = &mut self.state
        else {
            return Heard::Nothing;
        };
        if news.run != self.run {
            return Heard::Nothing;
        }
        match news.what {
            What::At(now, of) => (*done, *all) = (now, of),
            What::Percent(now) => {
                *percent = Some(now);
                if *step == may_ask() {
                    step.clear();
                }
            }
            What::Does(now) if *stop == Stop::Can => *step = now,
            What::Does(_) => {}
            What::Ended(Ok(())) => {
                self.end(State::Rests, out);
                // It has a list of what is there.
                out.batch(|em| em.message("look", SERVICE, &[] as &[Prop]));
                return Heard::Installed;
            }
            What::Ended(Err(_)) if *stop == Stop::Stops => {
                self.end(State::Rests, out);
                return Heard::Changed;
            }
            What::Ended(Err(why)) => {
                self.end(State::Failed(why), out);
                return Heard::Changed;
            }
        }
        out.batch(|em| em.patch("task", TASK, &self.task()));
        Heard::Changed
    }

    fn task(&self) -> Vec<Prop> {
        let mut props = vec![
            val("title", self.component.shown_name()),
            val("app-id", self.app),
            val("icon", "sf:arrow.down.circle fd:folder-download"),
            val("can", "cancel"),
        ];
        if let State::Runs {
            step,
            done,
            all,
            percent,
            ..
        } = &self.state
        {
            props.push(val("status", step.as_str()));
            props.extend(percent.map(|p| val("progress", p.to_string())));
            if *all > 0 {
                props.push(val("done", done.to_string()));
                props.push(val("total", all.to_string()));
                props.push(val("unit", "bytes"));
            }
        }
        props
    }
}

impl Shown {
    pub fn is_running(&self) -> bool {
        matches!(self.state, State::Runs { .. })
    }

    fn command(&self) -> Option<String> {
        match &self.way {
            Way::Brew(_, package) | Way::Install(_, package) | Way::Type(package) => {
                Some(package.command())
            }
            Way::Download(_) | Way::Unknown => None,
        }
    }

    /// What one has to know about how it gets here, or before typing a command
    fn note(&self) -> String {
        let (name, from) = (self.component.shown_name(), self.component.from);
        match &self.way {
            Way::Download(_) => String::new(),
            Way::Brew(..) => tr!("Homebrew runs this command:").to_owned(),
            Way::Install(By::Nix(_), Package { name, .. }) => tr!(
                "Installs the package “{name}” from Nixpkgs for your account only. You can also run this command in a terminal, then try again:",
                name
            ),
            Way::Install(_, package) => {
                let name = package.name;
                let text = tr!(
                    "Installs the package “{name}” and its dependencies from your system’s package sources.",
                    name
                );
                let text = with_more(text, TEXTS.of(package.note));
                with_more(
                    text,
                    tr!("You can also run this command in a terminal, then try again:"),
                )
            }
            Way::Type(package) => {
                let text = tr!("Run this command in a terminal, then try again.");
                with_more(text.to_owned(), more(package))
            }
            Way::Unknown if self.component.packages.is_empty() => {
                tr!("{from} doesn’t offer {name} for this computer.", from, name)
            }
            Way::Unknown => {
                tr!(
                    "Install {name} with your system’s package manager, then try again.",
                    name
                )
            }
        }
    }

    /// What it is and how to get it, one below the other. The IDs end with `end`, if there can be several. Besides those of
    /// [`Installer::act`], there are the buttons `do-again`, and `do-copy-command` with `can_copy`.
    pub fn draw(&self, end: &str, page: &mut Page) {
        let id = |name: &str| format!("{name}{end}");
        let of = self.component;
        let (name, to, why) = (of.shown_name(), of.shown_to(), of.shown_why());
        if let State::Runs {
            step,
            done,
            all,
            percent,
            stop,
        } = &self.state
        {
            let title = match self.way {
                Way::Download(_) => tr!("Downloading {name}…", name),
                _ => tr!("Installing {name}…", name),
            };
            let class = "text-lg font-semibold text-fg text-center";
            page.text(&id("component-title"), &title, class);
            let mut bar = vec![val("class", "w-full max-w-xs")];
            if *all > 0 {
                bar.push(val("value", done.to_string()));
                bar.push(val("max", all.to_string()));
                bar.push(val("detail", formats::part(*done, *all)));
            } else if let Some(percent) = percent {
                bar.push(val("value", percent.to_string()));
                bar.push(val("max", "100"));
                bar.push(val("detail", formats::percent(f64::from(*percent) / 100.0)));
            }
            page.put("progress-bar", &id("component-bar"), &bar);
            if !step.is_empty() {
                let class = "text-xs text-fg-muted text-center max-w-md";
                page.text(&id("component-step"), step, class);
            }
            let mut props = vec![val("label", tr!("Stop"))];
            flag_if(&mut props, "disabled", *stop != Stop::Can);
            return page.put("button", &id("do-stop-component"), &props);
        }
        // Translators: {to} is such as “play videos”.
        let title = tr!("Install {name} to {to}", name, to);
        let class = "text-lg font-semibold text-fg text-center max-w-md";
        page.text(&id("component-title"), &title, class);
        if let State::Failed(why) = &self.state {
            let class = "text-sm text-danger text-center max-w-md break-words";
            let why = self.failure(why);
            page.text(&id("component-error"), &why, class);
        }
        let can_get = !matches!(self.way, Way::Type(_) | Way::Unknown);
        let button = |name: &str, label: &str, variant: &str, page: &mut Page| {
            let props = [val("label", label), val("variant", variant)];
            page.put("button", &id(name), &props);
        };
        page.view(&id("component-buttons"), "flex-row gap-2", |page| {
            let more = if self.is_detailed {
                tr!("Less Info")
            } else {
                tr!("More Info")
            };
            match can_get {
                true => {
                    button("do-component-info", more, "default", page);
                    button("do-get-component", tr!("Install"), "primary", page);
                }
                // There is nothing to press for it, so what one has to do is the first thing.
                false => {
                    let more = if self.is_detailed {
                        tr!("Hide Instructions")
                    } else {
                        tr!("Show Instructions")
                    };
                    button("do-again", tr!("Try Again"), "default", page);
                    button("do-component-info", more, "primary", page);
                }
            }
        });
        if !self.is_detailed {
            return self.draw_manage(end, page);
        }
        let class = "w-full max-w-md flex-col items-center gap-3 pt-2";
        page.view(&id("component-details"), class, |page| {
            let small = "text-sm text-fg-muted text-center";
            if !why.is_empty() {
                page.text(&id("component-why"), why, small);
            }
            let note = self.note();
            if !note.is_empty() {
                page.text(&id("component-note"), &note, small);
            }
            if let Some(command) = self.command() {
                page.view(
                    &id("component-line"),
                    "w-full flex-row items-center gap-2",
                    |page| {
                        let props = [
                            val("value", command),
                            flag("read-only"),
                            val("spelling", "off"),
                            val("class", "flex-1 min-w-0"),
                            val("text-class", "font-mono"),
                        ];
                        page.put("text-field", &id("component-command"), &props);
                        if self.can_copy {
                            button("do-copy-command", tr!("Copy"), "default", page);
                        }
                    },
                );
                if can_get {
                    // For those who have typed it
                    button("do-again", tr!("Try Again"), "default", page);
                }
            }
            let class = "text-xs text-fg-muted text-center";
            page.text(&id("component-facts"), &self.facts(), class);
        });
        self.draw_manage(end, page);
    }

    /// The small button that leads to the list of all, which is there for people who want to know what they have
    /// installed, or remove it
    fn draw_manage(&self, end: &str, page: &mut Page) {
        let props = [
            val("label", tr!("Manage Components…")),
            val("variant", "ghost"),
            val("size", "sm"),
        ];
        page.put("button", &format!("do-show-components{end}"), &props);
    }

    /// What to say of it in a row, where there is little space
    pub fn status(&self) -> String {
        let (license, size) = (self.component.shown_license(), self.component.size);
        match &self.state {
            State::Rests => format!("{license} · {size}"),
            State::Runs {
                percent: Some(percent),
                all: 0,
                ..
            } => formats::percent(f64::from(*percent) / 100.0),
            State::Runs { all: 0, .. } => match self.way {
                Way::Download(_) => tr!("Downloading…").to_owned(),
                _ => tr!("Installing…").to_owned(),
            },
            State::Runs { done, all, .. } => formats::part(*done, *all),
            State::Failed(why) => self.failure(why),
        }
    }

    /// The small button of such a row, with the same names as in [`Self::draw`]. There is none for what we can't get.
    pub fn draw_button(&self, end: &str, page: &mut Page) {
        let (name, label) = match (&self.state, &self.way) {
            (State::Runs { .. }, _) => ("do-stop-component", tr!("Stop")),
            (_, Way::Type(_) | Way::Unknown) => return,
            (State::Failed(_), _) => ("do-get-component", tr!("Try Again")),
            (State::Rests, Way::Install(..)) => ("do-get-component", tr!("Install")),
            (State::Rests, _) => ("do-get-component", tr!("Download")),
        };
        let props = [val("label", label), val("size", "sm")];
        page.put("button", &format!("{name}{end}"), &props);
    }

    fn failure(&self, why: &str) -> String {
        let name = self.component.shown_name();
        match self.way {
            Way::Download(_) => tr!("Couldn’t download {name}: {why}", name, why),
            _ => tr!("Couldn’t install {name}: {why}", name, why),
        }
    }

    fn facts(&self) -> String {
        let of = self.component;
        let parts = [of.from, of.shown_license(), of.size];
        let parts: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out::test_out;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    static TEST: Component = Component {
        name: "Thing",
        to: "do things",
        why: "It does things.",
        from: "thing.example",
        license: "MIT",
        size: "2 MB",
        download: Some(Download {
            script: "echo progress 1 2; echo '==> Unpacking'; echo oh no >&2; exit 1",
            arguments: &[],
            systems: &[("linux", "x86_64")],
        }),
        packages: &[
            Package::new(Manager::Apt, "thing-daemon"),
            Package::new(Manager::Brew, "thing"),
        ],
    };

    fn nothing(_: &str) -> Option<PathBuf> {
        None
    }

    /// A computer with these programs, all of which are from the system
    fn here<'a>(
        system: &'a str,
        processor: &'a str,
        find: fn(&str) -> Option<PathBuf>,
    ) -> Here<'a> {
        Here {
            system,
            processor,
            find,
            find_system: find,
            packagekit: None,
        }
    }

    fn apt(name: &str) -> Option<PathBuf> {
        (name == "apt-get").then(|| PathBuf::from("/usr/bin/apt-get"))
    }

    fn apt_and_pkexec(name: &str) -> Option<PathBuf> {
        ["apt-get", "pkexec"]
            .contains(&name)
            .then(|| Path::new("/usr/bin").join(name))
    }

    #[test]
    fn how_it_gets_here() {
        type Find = fn(&str) -> Option<PathBuf>;
        let way = |system, processor, find: Find| TEST.way_on(&here(system, processor, find));
        assert!(matches!(way("linux", "x86_64", nothing), Way::Download(_)));
        assert_eq!(way("linux", "riscv64", nothing), Way::Unknown);
        let Way::Type(package) = way("linux", "aarch64", apt) else {
            panic!("nothing here can ask for a password");
        };
        assert_eq!(package.command(), "sudo apt install thing-daemon");
        let brew = |name: &str| (name == "brew").then(|| PathBuf::from("/opt/homebrew/bin/brew"));
        assert!(matches!(way("macos", "aarch64", brew), Way::Brew(_, p) if p.name == "thing"));
        assert_eq!(
            way("macos", "aarch64", nothing),
            Way::Type(&TEST.packages[1])
        );
    }

    fn arguments(command: &Command) -> Vec<&str> {
        let all = std::iter::once(command.get_program()).chain(command.get_args());
        all.map(|a| a.to_str().unwrap()).collect()
    }

    #[test]
    fn the_system_installs_packages() {
        let mut linux = here("linux", "aarch64", apt_and_pkexec);
        let Way::Install(by, package) = TEST.way_on(&linux) else {
            panic!("pkexec can do it");
        };
        let all = "/usr/bin/pkexec --disable-internal-agent /usr/bin/apt-get -y --no-remove -o \
                   APT::Status-Fd=1 install thing-daemon";
        assert_eq!(arguments(&by.command(package)).join(" "), all);
        // A program that someone has put into their own folder isn't run as root.
        linux.find_system = nothing;
        assert!(matches!(TEST.way_on(&linux), Way::Type(_)));
        // PackageKit counts more than `pkexec`, but only where we know the names of packages.
        linux.packagekit = Some("/usr/bin/byo-install-package".into());
        assert!(matches!(TEST.way_on(&linux), Way::Type(_)));
        linux.find_system = apt_and_pkexec;
        let Way::Install(by, package) = TEST.way_on(&linux) else {
            panic!("PackageKit can do it");
        };
        let all = "/usr/bin/byo-install-package thing-daemon";
        assert_eq!(arguments(&by.command(package)).join(" "), all);
        let nix = By::Nix("/n/nix".into());
        let command = nix.command(&Package::new(Manager::Nix, "thing"));
        let args = arguments(&command);
        assert_eq!(
            args[2..],
            ["nix-command flakes", "profile", "install", "nixpkgs#thing"]
        );
    }

    #[test]
    fn nobody_turns_off_checks() {
        use Manager::{Apk, Apt, Brew, Dnf, Nix, Pacman, Zypper};
        for manager in [Apk, Apt, Brew, Dnf, Nix, Pacman, Zypper] {
            for argument in manager.arguments() {
                let bad = [
                    "unauth",
                    "untrusted",
                    "nogpg",
                    "no-gpg",
                    "force",
                    "insecure",
                ];
                assert!(!bad.iter().any(|b| argument.contains(b)), "{argument}");
            }
        }
    }

    #[test]
    fn what_is_said() {
        assert_eq!(understand("progress 50 100"), Some(What::At(50, 100)));
        assert_eq!(understand("progress 50"), None);
        assert_eq!(understand("Unpacking 50 100"), None);
        assert_eq!(understand("percent 40"), Some(What::Percent(40)));
        let half = "dlstatus:2:50.00:Retrieving file 2 of 3";
        assert_eq!(understand(half), Some(What::Percent(25)));
        let nearly = "pmstatus:thing:90.0:Installing thing (amd64)";
        assert_eq!(understand(nearly), Some(What::Percent(95)));
        assert_eq!(
            understand("==> Pouring x"),
            Some(What::Does("Pouring x".into()))
        );
        assert_eq!(
            why("Warning: a\nError: No network\nTry it later\n"),
            "No network"
        );
        assert_eq!(why("a\nb\n\n"), "b");
        assert_eq!(
            why("W: a\nE: Unable to locate package x\n"),
            "Unable to locate package x"
        );
        let pkexec = "Error executing command as another user: ";
        let end = "\n\nThis incident has been reported.\n";
        assert_eq!(
            why(&format!("{pkexec}Request dismissed{end}")),
            "The change wasn’t authorized."
        );
        assert!(why(&format!("{pkexec}Not authorized{end}")).ends_with("Not authorized"));
    }

    #[test]
    fn a_job_that_fails() {
        let (say, said) = channel();
        let mut command = Command::new("sh");
        command.args(["-c", TEST.download.as_ref().unwrap().script]);
        Job::start(&mut command, move |what| drop(say.send(what))).unwrap();
        let next = || said.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(next(), What::At(1, 2));
        assert_eq!(next(), What::Does("Unpacking".into()));
        assert_eq!(next(), What::Ended(Err("oh no".into())));
    }

    /// All of it, also what one only sees after More Info
    fn drawn(installer: &Installer) -> String {
        let mut page = Page::new(());
        let is_detailed = true;
        Shown {
            is_detailed,
            ..installer.shown()
        }
        .draw("-1", &mut page);
        String::from_utf8(page.commands).unwrap()
    }

    #[test]
    fn from_a_click_to_the_end() {
        let (out, take) = test_out();
        let mut it = Installer::new(&TEST, "app");
        it.way = Way::Download(TEST.download.as_ref().unwrap());
        assert!(drawn(&it).contains("+button do-get-component-1"));
        assert!(it.act("get-component", &out));
        assert!(take().contains("+task component-task title=Thing"));
        assert!(drawn(&it).contains("+button do-stop-component-1"));
        let news = |run, what| News { run, what };
        assert_eq!(it.hear(news(0, What::At(1, 2)), &out), Heard::Nothing);
        assert_eq!(it.hear(news(1, What::At(1, 2)), &out), Heard::Changed);
        assert!(take().contains("done=1 total=2"));
        let failed = What::Ended(Err("No network".into()));
        assert_eq!(it.hear(news(1, failed), &out), Heard::Changed);
        assert!(take().contains("-task component-task"));
        assert!(drawn(&it).contains("No network"));
        assert_eq!(it.shown().status(), "Couldn’t download Thing: No network");
        let mut page = Page::new(());
        it.shown().draw_button("-1", &mut page);
        let row = String::from_utf8(page.commands).unwrap();
        assert!(
            row.contains("+button do-get-component-1 label=\"Try Again\""),
            "{row}"
        );

        it.act("get-component", &out);
        assert!(it.event("cancel", "component-task", &out));
        assert!(!it.is_running());
        let late = What::Ended(Ok(()));
        assert_eq!(it.hear(news(2, late.clone()), &out), Heard::Nothing);
        it.act("get-component", &out);
        assert_eq!(it.hear(news(4, late), &out), Heard::Installed);
    }

    #[test]
    fn the_list_of_all() {
        let (out, take) = test_out();
        let mut it = Installer::new(list::component("ffmpeg"), "app");
        assert!(drawn(&it).contains("+button do-show-components-1"));
        assert!(it.act("show-components", &out));
        let shown = take();
        assert!(
            shown.contains(".show components:components id=ffmpeg"),
            "{shown}"
        );
        // It isn't in the list.
        Installer::new(&TEST, "app").act("show-components", &out);
        assert!(!take().contains("id=ffmpeg"));
    }

    #[test]
    fn nothing_runs_that_needs_a_password() {
        let (out, take) = test_out();
        let mut it = Installer::new(&TEST, "app");
        it.way = Way::Type(&TEST.packages[0]);
        it.act("get-component", &out);
        assert!(!it.is_running() && take().is_empty());
        let shown = drawn(&it);
        assert!(shown.contains("sudo apt install thing-daemon"), "{shown}");
        assert!(shown.contains("do-again-1") && !shown.contains("do-get-component"));
        assert!(!shown.contains("do-copy-command"));
        // At first, there is only what it is for.
        let at_first = |it: &Installer| {
            let mut page = Page::new(());
            it.shown().draw("", &mut page);
            String::from_utf8(page.commands).unwrap()
        };
        let shown = at_first(&it);
        assert!(shown.contains("Install Thing to do things") && !shown.contains("sudo"));
        it.act("component-info", &out);
        assert!(at_first(&it).contains("sudo"));
        it.can_copy = true;
        assert!(drawn(&it).contains("do-copy-command-1"));
    }

    #[test]
    fn packages_with_a_password() {
        let (out, take) = test_out();
        let mut it = Installer::new(&TEST, "app");
        it.way = TEST.way_on(&here("linux", "aarch64", apt_and_pkexec));
        let shown = drawn(&it);
        for part in [
            "“thing-daemon”",
            "sudo apt install thing-daemon",
            "+button do-get-component-1",
            "+button do-again-1",
        ] {
            assert!(shown.contains(part), "no {part} in {shown}");
        }
        it.act("get-component", &out);
        assert!(drawn(&it).contains(may_ask()));
        let news = |what| News { run: 1, what };
        it.hear(news(What::Percent(25)), &out);
        assert!(take().contains("progress=25"));
        let shown = drawn(&it);
        assert!(
            shown.contains("25%") && !shown.contains(may_ask()),
            "{shown}"
        );

        // It has ended only when it says so.
        let mut sleeps = Command::new("sleep");
        it.job = Some(Job::start(sleeps.arg("60"), |_| ()).unwrap());
        it.act("stop-component", &out);
        assert!(it.is_running() && drawn(&it).contains("Stopping…"));
        it.hear(news(What::Does("Something".into())), &out);
        assert!(drawn(&it).contains("Stopping…"));
        let ended = What::Ended(Err("Stopped".into()));
        assert_eq!(it.hear(news(ended), &out), Heard::Changed);
        assert!(!it.is_running() && !drawn(&it).contains("Couldn’t"));
    }
}
