//! Programs of others that something here needs, but that aren't a part of BYO/OS: what they are, how they get here, and a
//! view that offers it. See `services/COMPONENTS.md`.
//!
//! Something of our own is only done if it needs no rights of an administrator: a download into the folder of the user,
//! whose script checks what it gets, or `brew install`. For anything else, people see the command.

use std::io::{BufRead as _, BufReader, Read, Result};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use byo::Prop;

use crate::out::{SharedOut, flag, val};
use crate::page::{Page, cut};

/// Where programs are that aren't in the `PATH` of a desktop
const FOLDERS: [&str; 8] = [
    "/usr/bin",
    "/usr/sbin",
    "/usr/local/bin",
    "/usr/local/sbin",
    "/opt/homebrew/bin",
    "/opt/homebrew/sbin",
    "/opt/local/bin",
    "/home/linuxbrew/.linuxbrew/bin",
];

/// The task while something is on its way. Each program has at most one.
const TASK: &str = "component-task";

/// Where a program is, if it is installed
pub fn program(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    let paths: Vec<PathBuf> = std::env::split_paths(&paths).collect();
    paths
        .into_iter()
        .chain(FOLDERS.map(PathBuf::from))
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(name))
        .find(|path| is_program(path))
}

fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    let found = std::fs::metadata(path);
    found.is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Something that is needed
#[derive(Debug, PartialEq)]
pub struct Component {
    pub name: &'static str,
    /// What it is needed for, in a sentence or two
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
    fn program(self) -> &'static str {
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
    /// Someone has to type it, as that needs their password or Homebrew.
    Type(&'static Package),
    /// We don't know one here.
    Unknown,
}

impl Component {
    /// How it can get onto this computer
    pub fn way(&'static self) -> Way {
        self.way_on(std::env::consts::OS, std::env::consts::ARCH, program)
    }

    fn way_on(
        &'static self,
        system: &str,
        processor: &str,
        find: fn(&str) -> Option<PathBuf>,
    ) -> Way {
        if let Some(download) = &self.download
            && (download.systems.is_empty() || download.systems.contains(&(system, processor)))
        {
            return Way::Download(download);
        }
        let there = self.packages.iter().find_map(|package| {
            let program = find(package.manager.program())?;
            Some(match package.manager {
                Manager::Brew => Way::Brew(program, package),
                _ => Way::Type(package),
            })
        });
        let brew = || {
            let mut packages = self.packages.iter();
            let brew = packages.find(|p| system == "macos" && p.manager == Manager::Brew);
            brew.map(Way::Type)
        };
        there.or_else(brew).unwrap_or(Way::Unknown)
    }

    /// For where there is only space for a sentence or two
    pub fn hint(&'static self) -> String {
        let name = self.name;
        match self.way() {
            Way::Brew(_, package) | Way::Type(package) => format!(
                "This needs {name}, which isn’t installed. In a terminal: {}. {}",
                package.command(),
                more(package)
            )
            .trim_end()
            .to_owned(),
            Way::Download(_) | Way::Unknown => {
                format!(
                    "This needs {name}, which isn’t installed. It is from {}.",
                    self.from
                )
            }
        }
    }
}

/// What else there is to know about a package. If there is no `brew`, one has to get that first.
fn more(package: &Package) -> &'static str {
    match package.manager {
        Manager::Brew if program("brew").is_none() => {
            "This needs Homebrew, which isn’t installed either. It is at brew.sh."
        }
        _ => package.note,
    }
}

/// What a script or program says while it runs
#[derive(Debug, Clone, PartialEq)]
pub enum What {
    /// So many bytes of all of them are there.
    At(u64, u64),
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
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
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
        let kill = format!("kill -TERM -{}", self.0);
        let killed = Command::new("sh").args(["-c", &kill]).status();
        if !killed.is_ok_and(|s| s.success()) {
            tracing::warn!("can't stop what runs");
        }
    }
}

/// A line such as `progress 1200 90000`, or `==> Pouring …` of Homebrew
fn understand(line: &str) -> Option<What> {
    if let Some(step) = line.trim().strip_prefix("==> ") {
        return Some(What::Does(cut(step, 80)));
    }
    let mut numbers = line.strip_prefix("progress ")?.split_whitespace();
    let mut next = || numbers.next()?.parse().ok();
    Some(What::At(next()?, next()?))
}

/// The one line that says most of what went wrong
fn why(errors: &str) -> String {
    let mut lines = errors.lines().map(str::trim).filter(|l| !l.is_empty());
    // Homebrew says what to do about it after that.
    let error = lines.clone().find_map(|l| l.strip_prefix("Error: "));
    let line = error.or_else(|| lines.next_back());
    cut(line.unwrap_or("It didn’t say why."), 300)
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
    },
    Failed(String),
}

/// What people see of it
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    component: &'static Component,
    way: Way,
    state: State,
    can_copy: bool,
}

type Tell = Arc<dyn Fn(News) + Send + Sync>;

/// Gets a component if someone wants that. Whoever has it passes on events and news, and draws what is `shown`.
pub struct Installer {
    component: &'static Component,
    /// The app that the task is of
    app: &'static str,
    pub way: Way,
    /// The program puts the command onto the clipboard if `do-copy-command` is pressed.
    pub can_copy: bool,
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

    pub fn shown(&self) -> Shown {
        Shown {
            component: self.component,
            way: self.way.clone(),
            state: self.state.clone(),
            can_copy: self.can_copy,
        }
    }

    /// Something was pressed, without the `do-`. Returns whether that was for this.
    pub fn act(&mut self, name: &str, out: &SharedOut) -> bool {
        match name {
            "get-component" => self.start(out),
            "stop-component" => self.stop(out),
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
            Way::Download(download) => {
                let mut command = Command::new("sh");
                command.args(["-c", download.script, "component"]);
                command.args(download.arguments);
                command
            }
            Way::Brew(brew, package) => {
                let mut command = Command::new(brew);
                command.args(["install", package.name]);
                // It asks nothing, and leaves other packages as they are where it can.
                command.env("NONINTERACTIVE", "1");
                command.env("HOMEBREW_NO_ENV_HINTS", "1");
                command.env("HOMEBREW_NO_INSTALL_CLEANUP", "1");
                command
            }
            Way::Type(_) | Way::Unknown => return,
        };
        self.run += 1;
        self.state = State::Runs {
            step: String::new(),
            done: 0,
            all: 0,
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
        if !self.is_running() {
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
        let State::Runs { step, done, all } = &mut self.state else {
            return Heard::Nothing;
        };
        if news.run != self.run {
            return Heard::Nothing;
        }
        match news.what {
            What::At(now, of) => (*done, *all) = (now, of),
            What::Does(now) => *step = now,
            What::Ended(Ok(())) => {
                self.end(State::Rests, out);
                return Heard::Installed;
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
            val("title", self.component.name),
            val("app-id", self.app),
            val("icon", "sf:arrow.down.circle fd:folder-download"),
            val("can", "cancel"),
        ];
        if let State::Runs { step, done, all } = &self.state {
            props.push(val("status", step.as_str()));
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
            Way::Brew(_, package) | Way::Type(package) => Some(package.command()),
            Way::Download(_) | Way::Unknown => None,
        }
    }

    /// Below what it is for: whose it is, or what one has to know before typing a command
    fn note(&self) -> String {
        let Component { name, from, .. } = self.component;
        match &self.way {
            Way::Download(_) => String::new(),
            Way::Brew(..) => "Homebrew installs it, with this command:".to_owned(),
            Way::Type(package) => {
                let note = format!(
                    "Type this in a terminal, and then try again. {}",
                    more(package)
                );
                note.trim_end().to_owned()
            }
            Way::Unknown if self.component.packages.is_empty() => {
                format!("There is no {name} for this computer at {from}.")
            }
            Way::Unknown => {
                format!("Install {name} as is usual on this system, and then try again.")
            }
        }
    }

    /// What it is and how to get it, one below the other. The IDs end with `end`, if there can be several. Besides those of
    /// [`Installer::act`], there are the buttons `do-again`, and `do-copy-command` with `can_copy`.
    pub fn draw(&self, end: &str, page: &mut Page) {
        let id = |name: &str| format!("{name}{end}");
        let Component { name, why, .. } = self.component;
        if let State::Runs { step, done, all } = &self.state {
            let title = format!("Getting {name}…");
            let class = "text-lg font-semibold text-fg text-center";
            page.text(&id("component-title"), &title, class);
            let mut bar = vec![val("class", "w-full max-w-xs")];
            if *all > 0 {
                let mega = |bytes: u64| bytes as f64 / 1e6;
                bar.push(val("value", done.to_string()));
                bar.push(val("max", all.to_string()));
                let detail = format!("{:.0} of {:.0} MB", mega(*done), mega(*all));
                bar.push(val("detail", detail));
            }
            page.put("progress-bar", &id("component-bar"), &bar);
            if !step.is_empty() {
                let class = "text-xs text-fg-muted text-center max-w-md";
                page.text(&id("component-step"), step, class);
            }
            let stop = [val("label", "Stop")];
            return page.put("button", &id("do-stop-component"), &stop);
        }
        let small = "text-sm text-fg-muted text-center max-w-md";
        let title = format!("{name} isn’t installed");
        let class = "text-lg font-semibold text-fg text-center";
        page.text(&id("component-title"), &title, class);
        page.text(&id("component-why"), why, small);
        let class = "text-xs text-fg-muted text-center max-w-md";
        page.text(&id("component-facts"), &self.facts(), class);
        let note = self.note();
        if !note.is_empty() {
            page.text(&id("component-note"), &note, small);
        }
        if let Some(command) = self.command() {
            let props = [
                val("value", command),
                flag("read-only"),
                val("spelling", "off"),
                val("class", "w-full max-w-md"),
                val("text-class", "font-mono"),
            ];
            page.put("text-field", &id("component-command"), &props);
        }
        if let State::Failed(why) = &self.state {
            let class = "text-sm text-danger text-center max-w-md break-words";
            let why = format!("It didn’t work: {why}");
            page.text(&id("component-error"), &why, class);
        }
        page.view(&id("component-buttons"), "flex-row gap-2", |page| {
            let mut button = |name: &str, label: &str, variant: &str| {
                let props = [val("label", label), val("variant", variant)];
                page.put("button", &id(name), &props);
            };
            let is_ours = match &self.way {
                Way::Download(_) => Some("Download it"),
                Way::Brew(..) => Some("Install it"),
                Way::Type(_) | Way::Unknown => None,
            };
            if self.can_copy && self.command().is_some() {
                button("do-copy-command", "Copy", "default");
            }
            match is_ours {
                Some(label) => button("do-get-component", label, "primary"),
                None => button("do-again", "Try again", "primary"),
            }
        });
    }

    /// What to say of it in a row, where there is little space
    pub fn status(&self) -> String {
        let Component { license, size, .. } = self.component;
        match &self.state {
            State::Rests => format!("{license} · {size}"),
            State::Runs { all: 0, .. } => "Getting it…".to_owned(),
            State::Runs { done, all, .. } => {
                let mega = |bytes: u64| bytes as f64 / 1e6;
                format!("{:.1} of {:.1} MB", mega(*done), mega(*all))
            }
            State::Failed(why) => format!("It didn’t work: {why}"),
        }
    }

    /// The small button of such a row, with the same names as in [`Self::draw`]. There is none for what we can't get.
    pub fn draw_button(&self, end: &str, page: &mut Page) {
        let (name, label) = match (&self.state, &self.way) {
            (State::Runs { .. }, _) => ("do-stop-component", "Stop"),
            (_, Way::Type(_) | Way::Unknown) => return,
            (State::Failed(_), _) => ("do-get-component", "Try again"),
            (State::Rests, _) => ("do-get-component", "Download"),
        };
        let props = [val("label", label), val("size", "sm")];
        page.put("button", &format!("{name}{end}"), &props);
    }

    fn facts(&self) -> String {
        let of = self.component;
        let parts = [of.from, of.license, of.size];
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

    #[test]
    fn how_it_gets_here() {
        type Find = fn(&str) -> Option<PathBuf>;
        let way = |system, processor, find: Find| TEST.way_on(system, processor, find);
        assert!(matches!(way("linux", "x86_64", nothing), Way::Download(_)));
        assert_eq!(way("linux", "riscv64", nothing), Way::Unknown);
        let apt = |name: &str| (name == "apt-get").then(|| PathBuf::from("/usr/bin/apt-get"));
        let Way::Type(package) = way("linux", "aarch64", apt) else {
            panic!("it needs a password");
        };
        assert_eq!(package.command(), "sudo apt install thing-daemon");
        let brew = |name: &str| (name == "brew").then(|| PathBuf::from("/opt/homebrew/bin/brew"));
        assert!(matches!(way("macos", "aarch64", brew), Way::Brew(_, p) if p.name == "thing"));
        assert_eq!(
            way("macos", "aarch64", nothing),
            Way::Type(&TEST.packages[1])
        );
    }

    #[test]
    fn what_is_said() {
        assert_eq!(understand("progress 50 100"), Some(What::At(50, 100)));
        assert_eq!(understand("progress 50"), None);
        assert_eq!(understand("Unpacking 50 100"), None);
        assert_eq!(
            understand("==> Pouring x"),
            Some(What::Does("Pouring x".into()))
        );
        assert_eq!(
            why("Warning: a\nError: No network\nTry it later\n"),
            "No network"
        );
        assert_eq!(why("a\nb\n\n"), "b");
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

    fn drawn(installer: &Installer) -> String {
        let mut page = Page::new(());
        installer.shown().draw("-1", &mut page);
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
        assert_eq!(it.shown().status(), "It didn’t work: No network");
        let mut page = Page::new(());
        it.shown().draw_button("-1", &mut page);
        let row = String::from_utf8(page.commands).unwrap();
        assert!(
            row.contains("+button do-get-component-1 label=\"Try again\""),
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
        it.can_copy = true;
        assert!(drawn(&it).contains("do-copy-command-1"));
    }
}
