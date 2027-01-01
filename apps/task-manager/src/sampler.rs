//! Measures what the computer does, in a thread of its own, and only while someone looks.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use sysinfo::{
    CpuRefreshKind, DiskKind, DiskRefreshKind, Disks, Networks, Pid, ProcessRefreshKind,
    ProcessesToUpdate, Signal, System, Uid, UpdateKind, Users,
};

use crate::energy::Meter;
use crate::history::STEP;
use crate::machine::{self, Chip, Disk, Fact, Network};
use crate::words::describe_size;
use byo_kit::{localized, tr};

/// How busy something is can only be known from two samples, so the second one comes soon.
const SOON: Duration = Duration::from_millis(600);

/// Over less than this, it is only noise.
const LEAST: Duration = Duration::from_millis(300);

/// There are many processes, so they aren't measured as often as everything else.
const PROCESSES: Duration = Duration::from_secs(2);

/// Linux cuts names after this many characters.
const CUT: usize = 15;

/// What someone wants to know
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Watch {
    /// The computer as a whole, which all others are told as well
    Computer,
    Processes,
    /// Processes and how much energy they use
    Energy,
}

pub enum Order {
    /// Measure, or stop.
    Watch(Option<Watch>),
    Details(u32),
    End(Victim),
    /// How often to look at the processes
    Every(Duration),
}

/// A process that should end
#[derive(Debug, Clone, PartialEq)]
pub struct Victim {
    pub pid: u32,
    /// When it has started. Another one could have its number by now.
    pub started: u64,
    pub name: String,
    pub force: bool,
}

pub enum News {
    Sample(Box<Sample>),
    Details(Box<Details>),
    /// It couldn't be ended.
    Failed(Victim),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Process {
    pub pid: u32,
    pub parent: Option<u32>,
    pub name: String,
    pub user: String,
    /// It is ours to end.
    pub is_own: bool,
    /// In percent of one core
    pub cpu: f64,
    /// The same, without going up and down as much
    pub weight: f64,
    pub memory: u64,
    /// In seconds since 1970
    pub started: u64,
    /// How much energy it uses now, and over the last minutes. See `energy.rs`.
    pub energy: Option<f64>,
    pub average: Option<f64>,
    /// How often it wakes up a core each second
    pub wakes: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct Sample {
    pub at: Instant,
    pub chip: Arc<Chip>,
    /// In percent
    pub cpu: f64,
    pub cores: Vec<f64>,
    /// In MHz, or 0 if nobody knows
    pub speed: u64,
    /// Processes and threads
    pub counts: Option<(usize, usize)>,
    /// In use, and all that there is
    pub memory: (u64, u64),
    pub swap: (u64, u64),
    /// More about the memory
    pub facts: Vec<Fact>,
    pub disks: Vec<Disk>,
    pub networks: Vec<Network>,
    /// In seconds
    pub uptime: u64,
    pub processes: Option<Vec<Process>>,
    /// Whether the energy of processes is measured, and no guess, if someone wanted to know it
    pub is_measured: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Details {
    pub pid: u32,
    pub name: String,
    pub parent: Option<u32>,
    pub command: Vec<String>,
    pub program: String,
    pub folder: String,
    pub user: String,
    pub started: u64,
    pub memory: u64,
    pub read: u64,
    pub written: u64,
}

struct Sampler {
    system: System,
    /// It has its own idea of when the last sample was, as processes aren't always measured.
    processes: System,
    disks: Disks,
    networks: Networks,
    users: Users,
    me: Option<Uid>,
    chip: Arc<Chip>,
    /// That of the words in there
    language: String,
    meter: Meter,
}

/// The names of files say more than what Linux has of them.
fn full_name(name: &OsStr, program: Option<&Path>, command: &[OsString]) -> String {
    let name = name.to_string_lossy();
    if name.len() < CUT {
        return name.into_owned();
    }
    // Scripts come after what runs them.
    let words = command.iter().take(2).map(Path::new);
    let mut files = program.into_iter().chain(words).filter_map(Path::file_name);
    let full = files.find_map(|file| {
        let file = file.to_string_lossy();
        // The file is gone after an update.
        let file = file.trim_end_matches(" (deleted)");
        let is_it = file.starts_with(&*name) && !file.contains(char::is_whitespace);
        is_it.then(|| file.to_owned())
    });
    full.unwrap_or_else(|| name.into_owned())
}

/// What it is made of never changes, so this is only asked for once.
fn chip() -> Chip {
    let mut system = System::new();
    system.refresh_cpu_specifics(CpuRefreshKind::everything());
    let facts = if cfg!(target_os = "macos") {
        let mut command = std::process::Command::new("sysctl");
        let done = byo_kit::programs::run(command.arg("hw"), Duration::from_secs(5));
        machine::chip_of_sysctl(&done.map_or(String::new(), |d| d.text()))
    } else {
        machine::chip_of_files(Path::new("/"))
    };
    let name = system.cpus().first().map_or("", |c| c.brand());
    Chip {
        name: name.trim().to_owned(),
        facts,
    }
}

fn name_of(users: &Users, id: &Uid) -> String {
    match users.get_user_by_id(id) {
        Some(user) => user.name().to_owned(),
        None => format!("{}", **id),
    }
}

/// One process, with what is only needed for that
fn look_up(pid: u32) -> System {
    let mut system = System::new();
    let what = ProcessRefreshKind::nothing()
        .without_tasks()
        .with_memory()
        .with_disk_usage()
        .with_user(UpdateKind::Always)
        .with_cmd(UpdateKind::Always)
        .with_cwd(UpdateKind::Always)
        .with_exe(UpdateKind::Always);
    let pids = [Pid::from_u32(pid)];
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&pids), true, what);
    system
}

/// Returns whether it could be told to end, or has ended already.
fn end(victim: &Victim) -> bool {
    let system = look_up(victim.pid);
    let process = system.process(Pid::from_u32(victim.pid));
    let is_it = |p: &&sysinfo::Process| p.start_time().abs_diff(victim.started) <= 2;
    let Some(process) = process.filter(is_it) else {
        return true;
    };
    let signal = if victim.force {
        Signal::Kill
    } else {
        Signal::Term
    };
    process.kill_with(signal).unwrap_or(false)
}

impl Sampler {
    fn new() -> Self {
        let own = look_up(std::process::id());
        let own = own.process(Pid::from_u32(std::process::id()));
        Self {
            system: System::new(),
            processes: System::new(),
            disks: Disks::new_with_refreshed_list_specifics(
                DiskRefreshKind::nothing().with_storage().with_io_usage(),
            ),
            networks: Networks::new_with_refreshed_list(),
            users: Users::new_with_refreshed_list(),
            me: own.and_then(|p| p.user_id().cloned()),
            chip: Arc::new(chip()),
            language: localized::code(),
            meter: Meter::default(),
        }
    }

    /// Volumes that share a disk have the numbers of all of it, so only one of them counts.
    fn disks(&mut self) -> Vec<Disk> {
        if cfg!(target_os = "linux") {
            let text = std::fs::read_to_string("/proc/diskstats").unwrap_or_default();
            let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
            return machine::disks_of(&text, &mounts, Path::new("/"));
        }
        // Volumes that share a disk also say that they are as large as all of it.
        let what = DiskRefreshKind::nothing().with_storage().with_io_usage();
        self.disks.refresh_specifics(true, what);
        let mut seen = HashSet::new();
        let mut disks: Vec<_> = self.disks.list().iter().collect();
        // The one with the system counts for all that share its disk.
        disks.sort_by_key(|disk| disk.mount_point() != Path::new("/"));
        let disks = disks.into_iter();
        let disks = disks.filter(|disk| disk.total_space() > 0 && seen.insert(disk.total_space()));
        let disks = disks.enumerate().map(|(i, disk)| {
            let usage = disk.usage();
            let kind = match disk.kind() {
                DiskKind::SSD => "SSD",
                DiskKind::HDD => tr!("Hard disk"),
                DiskKind::Unknown(_) => "",
            };
            Disk {
                name: i.to_string(),
                model: disk.name().to_string_lossy().into_owned(),
                kind: kind.to_owned(),
                size: disk.total_space(),
                read: usage.total_read_bytes,
                written: usage.total_written_bytes,
                busy: None,
                mount: disk.mount_point().to_string_lossy().into_owned(),
            }
        });
        disks.collect()
    }

    fn networks(&mut self) -> Vec<Network> {
        self.networks.refresh(true);
        let networks = self.networks.list().iter().filter(|(name, network)| {
            // Macs have many that nothing is ever connected to.
            let is_used = network.total_received() + network.total_transmitted() > 0;
            is_used && !machine::is_virtual(name)
        });
        let networks = networks.map(|(name, network)| Network {
            name: name.clone(),
            kind: machine::kind_of(name, Path::new("/")),
            addresses: network
                .ip_networks()
                .iter()
                .map(|ip| ip.addr.to_string())
                .collect(),
            hardware: network.mac_address().to_string(),
            received: network.total_received(),
            sent: network.total_transmitted(),
        });
        let mut networks: Vec<_> = networks.collect();
        networks.sort_by(|a, b| a.name.cmp(&b.name));
        networks
    }

    fn sample(&mut self, what: Watch, has_processes: bool) -> Sample {
        let cpu = CpuRefreshKind::nothing().with_cpu_usage().with_frequency();
        self.system.refresh_cpu_specifics(cpu);
        let language = localized::code();
        if language != self.language {
            self.chip = Arc::new(chip());
            self.language = language;
        }
        self.system.refresh_memory();
        let mut processes = has_processes.then(|| self.list());
        let is_measured = match &mut processes {
            Some(all) if what == Watch::Energy => Some(self.meter.measure(all)),
            _ => None,
        };
        let (disks, networks) = (self.disks(), self.networks());
        let cores = self.system.cpus();
        let speeds = cores.iter().map(|c| c.frequency());
        let mut facts = vec![(tr!("Available").to_owned(), self.system.available_memory())];
        // Translators: How much memory nothing uses
        facts.push((tr!("Free").to_owned(), self.system.free_memory()));
        let facts = facts.into_iter();
        let facts = facts.map(|(label, size)| (label, describe_size(size as f64)));
        let more = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        Sample {
            at: Instant::now(),
            chip: self.chip.clone(),
            speed: speeds.sum::<u64>() / cores.len().max(1) as u64,
            counts: machine::count(),
            facts: facts.chain(machine::memory_of(&more)).collect(),
            disks,
            networks,
            is_measured,
            cpu: self.system.global_cpu_usage().into(),
            cores: cores.iter().map(|c| c.cpu_usage().into()).collect(),
            memory: (self.system.used_memory(), self.system.total_memory()),
            swap: (self.system.used_swap(), self.system.total_swap()),
            uptime: System::uptime(),
            processes,
        }
    }

    fn list(&mut self) -> Vec<Process> {
        let what = ProcessRefreshKind::nothing()
            .without_tasks()
            .with_cpu()
            .with_memory()
            .with_exe(UpdateKind::OnlyIfNotSet)
            .with_cmd(UpdateKind::OnlyIfNotSet)
            .with_user(UpdateKind::Always);
        self.processes
            .refresh_processes_specifics(ProcessesToUpdate::All, true, what);
        let all = self.processes.processes().values();
        // Those of the kernel can't be ended, and use no memory.
        let all = all.filter(|p| p.thread_kind().is_none());
        let all = all.map(|p| {
            let user = p.user_id();
            Process {
                pid: p.pid().as_u32(),
                parent: p.parent().map(Pid::as_u32),
                name: full_name(p.name(), p.exe(), p.cmd()),
                user: user.map_or(String::new(), |id| name_of(&self.users, id)),
                is_own: user.is_some()
                    && user == self.me.as_ref()
                    && p.effective_user_id().is_none_or(|id| Some(id) == user),
                cpu: p.cpu_usage().into(),
                weight: p.cpu_usage().into(),
                memory: p.memory(),
                started: p.start_time(),
                ..Process::default()
            }
        });
        all.collect()
    }

    fn details(&self, pid: u32) -> Option<Details> {
        let system = look_up(pid);
        let process = system.process(Pid::from_u32(pid))?;
        let path = |p: Option<&std::path::Path>| {
            p.map_or(String::new(), |p| p.to_string_lossy().into_owned())
        };
        let words = process.cmd().iter();
        let user = process.user_id();
        let usage = process.disk_usage();
        Some(Details {
            pid,
            name: full_name(process.name(), process.exe(), process.cmd()),
            parent: process.parent().map(Pid::as_u32),
            command: words.map(|w| w.to_string_lossy().into_owned()).collect(),
            program: path(process.exe()),
            folder: path(process.cwd()),
            user: user.map_or(String::new(), |id| name_of(&self.users, id)),
            started: process.start_time(),
            memory: process.memory(),
            read: usage.total_read_bytes,
            written: usage.total_written_bytes,
        })
    }
}

/// When everything was measured last, and when the processes were
struct Last {
    all: Option<Instant>,
    processes: Option<Instant>,
    /// How long until the processes are measured again
    every: Duration,
}

impl Default for Last {
    fn default() -> Self {
        Self {
            all: None,
            processes: None,
            every: PROCESSES,
        }
    }
}

impl Last {
    /// Whether it is time for the processes, too. Clocks aren't that exact.
    fn wants_processes(&self, what: Watch, now: Instant) -> bool {
        let is_time = |at: Instant| now.saturating_duration_since(at) + LEAST >= self.every;
        what != Watch::Computer && self.processes.is_none_or(is_time)
    }

    /// How long until the next time. How busy something is can only be known from two samples.
    fn wait(&self, has_processes: bool, now: Instant) -> Duration {
        let before = if has_processes {
            self.processes
        } else {
            self.all
        };
        let is_fresh = before.is_some_and(|b| now.saturating_duration_since(b) <= 2 * self.every);
        if is_fresh { STEP } else { SOON }
    }
}

/// Do what comes in, until there is nobody any more.
pub fn run(orders: &Receiver<Order>, tell: impl Fn(News)) {
    let mut sampler = Sampler::new();
    let mut watch: Option<Watch> = None;
    let mut last = Last::default();
    let mut due = Instant::now();
    loop {
        let order = match watch {
            Some(_) => orders.recv_timeout(due.saturating_duration_since(Instant::now())),
            None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match order {
            Ok(Order::Watch(new)) => {
                // Whoever comes to look doesn't want to wait.
                if new.is_some() && new != watch {
                    due = last.all.map_or_else(Instant::now, |l| l + LEAST);
                    last.processes = None;
                }
                watch = new;
            }
            Ok(Order::Every(every)) => last.every = every,
            Ok(Order::Details(pid)) => {
                if let Some(details) = sampler.details(pid) {
                    tell(News::Details(Box::new(details)));
                }
            }
            Ok(Order::End(victim)) => {
                if !end(&victim) {
                    tell(News::Failed(victim));
                }
                due = due.min(Instant::now() + LEAST);
                last.processes = None;
            }
            Err(RecvTimeoutError::Timeout) => {
                let Some(what) = watch else {
                    continue;
                };
                let now = Instant::now();
                let has_processes = last.wants_processes(what, now);
                let sample = sampler.sample(what, has_processes);
                let wait = last.wait(has_processes, now);
                due = sample.at + wait;
                last.all = Some(sample.at);
                if has_processes {
                    // The second one comes with the next sample.
                    last.processes = (wait != SOON).then_some(sample.at);
                    last.processes = last
                        .processes
                        .or((sample.at + SOON).checked_sub(last.every));
                }
                tell(News::Sample(Box::new(sample)));
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_names() {
        let name = |name: &str, program: &str, command: &[&str]| {
            let command: Vec<OsString> = command.iter().map(OsString::from).collect();
            let program = (!program.is_empty()).then(|| Path::new(program));
            full_name(OsStr::new(name), program, &command)
        };
        let long = "byo-orchestrator";
        assert_eq!(
            name("byo-orchestrato", "/usr/bin/byo-orchestrator", &[]),
            long
        );
        assert_eq!(
            name("byo-orchestrato", "", &["./byo-orchestrator", "x"]),
            long
        );
        let deleted = "/usr/bin/byo-orchestrator (deleted)";
        assert_eq!(name("byo-orchestrato", deleted, &[]), long);
        let script = ["/usr/bin/python3", "/opt/networkd-dispatcher"];
        assert_eq!(
            name("networkd-dispat", "/usr/bin/python3.12", &script),
            "networkd-dispatcher"
        );
        assert_eq!(
            name("Web Content of ", "/usr/lib/firefox", &["f"]),
            "Web Content of "
        );
        assert_eq!(name("bash", "/usr/bin/bash-5", &[]), "bash");
    }

    #[test]
    fn times() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let last = Last {
            all: Some(at(1000)),
            processes: Some(at(0)),
            ..Last::default()
        };
        assert!(!last.wants_processes(Watch::Processes, at(1000)));
        assert!(last.wants_processes(Watch::Processes, at(1990)));
        assert!(!last.wants_processes(Watch::Computer, at(9000)));
        assert_eq!(last.wait(true, at(2000)), STEP);
        assert_eq!(last.wait(true, at(60_000)), SOON);
        assert_eq!(Last::default().wait(false, at(0)), SOON);
    }

    #[test]
    fn oneself() {
        let mut sampler = Sampler::new();
        let sample = sampler.sample(Watch::Energy, true);
        assert!(sample.memory.1 > 0 && !sample.cores.is_empty());
        assert!(sample.counts.is_some() && !sample.chip.facts.is_empty());
        let own = std::process::id();
        let processes = sample.processes.unwrap();
        let process = processes.iter().find(|p| p.pid == own).unwrap();
        assert!(process.is_own && process.memory > 0);
        assert!(process.name.starts_with("byo_task_manager"));
        let details = sampler.details(own).unwrap();
        assert!(!details.command.is_empty() && !details.program.is_empty());
        assert_eq!(details.parent, process.parent);
        // Not the one that was meant
        let other = Victim {
            pid: own,
            started: 1,
            name: String::new(),
            force: true,
        };
        assert!(end(&other));
        assert!(sampler.sample(Watch::Computer, false).processes.is_none());
    }
}
