//! Measures what the computer does, in a thread of its own, and only while someone looks.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use sysinfo::{
    DiskRefreshKind, Disks, Networks, Pid, ProcessRefreshKind, ProcessesToUpdate, Signal, System,
    Uid, UpdateKind, Users,
};

use crate::history::STEP;

/// How busy something is can only be known from two samples, so the second one comes soon.
const SOON: Duration = Duration::from_millis(600);

/// Over less than this, it is only noise.
const LEAST: Duration = Duration::from_millis(300);

pub enum Order {
    /// Measure, also each process if it is true, or stop.
    Watch(Option<bool>),
    Details(u32),
    End(Victim),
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
    Sample(Sample),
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
}

#[derive(Debug, Clone)]
pub struct Sample {
    pub at: Instant,
    pub chip: String,
    /// In percent
    pub cpu: f64,
    pub cores: Vec<f64>,
    /// In use, and all that there is
    pub memory: (u64, u64),
    pub swap: (u64, u64),
    /// Read and written ever
    pub disk: (u64, u64),
    /// Received and sent ever
    pub network: (u64, u64),
    /// In seconds
    pub uptime: u64,
    pub processes: Option<Vec<Process>>,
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
}

/// Networks that only pass on what goes through others, or that never leave the computer
fn is_virtual(name: &str) -> bool {
    const STARTS: [&str; 14] = [
        "lo", "veth", "docker", "br-", "bridge", "virbr", "vmnet", "tun", "tap", "utun", "wg",
        "awdl", "llw", "dummy",
    ];
    STARTS.iter().any(|start| {
        let rest = name.strip_prefix(start);
        // `lo` and `lo0`, but not `local`
        rest.is_some_and(|r| *start != "lo" || r.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// Several volumes can be on the same disk, and each has the numbers of all of it. So only one counts
/// of those with the same key.
fn sum_up<K: std::hash::Hash + Eq>(disks: impl Iterator<Item = (K, u64, u64)>) -> (u64, u64) {
    let mut seen = HashSet::new();
    let once = disks.filter_map(|(key, read, written)| seen.insert(key).then_some((read, written)));
    once.fold((0, 0), |sum, new| (sum.0 + new.0, sum.1 + new.1))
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
        }
    }

    fn sample(&mut self, has_processes: bool) -> Sample {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        // Volumes that share a disk also say that they are as large as all of it.
        let what = DiskRefreshKind::nothing().with_storage().with_io_usage();
        self.disks.refresh_specifics(true, what);
        self.networks.refresh(true);
        let disks = self.disks.list().iter().map(|disk| {
            let key = match cfg!(target_os = "macos") {
                true => disk.total_space().to_string(),
                false => disk.name().to_string_lossy().into_owned(),
            };
            let usage = disk.usage();
            (key, usage.total_read_bytes, usage.total_written_bytes)
        });
        let networks = self.networks.list().iter();
        let networks = networks.filter(|(name, _)| !is_virtual(name));
        let cores = self.system.cpus();
        Sample {
            at: Instant::now(),
            chip: cores.first().map_or("", |c| c.brand()).trim().to_owned(),
            cpu: self.system.global_cpu_usage().into(),
            cores: cores.iter().map(|c| c.cpu_usage().into()).collect(),
            memory: (self.system.used_memory(), self.system.total_memory()),
            swap: (self.system.used_swap(), self.system.total_swap()),
            disk: sum_up(disks),
            network: networks.fold((0, 0), |sum, (_, network)| {
                let (received, sent) = (network.total_received(), network.total_transmitted());
                (sum.0 + received, sum.1 + sent)
            }),
            uptime: System::uptime(),
            processes: has_processes.then(|| self.list()),
        }
    }

    fn list(&mut self) -> Vec<Process> {
        let what = ProcessRefreshKind::nothing()
            .without_tasks()
            .with_cpu()
            .with_memory()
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
                name: p.name().to_string_lossy().into_owned(),
                user: user.map_or(String::new(), |id| name_of(&self.users, id)),
                is_own: user.is_some()
                    && user == self.me.as_ref()
                    && p.effective_user_id().is_none_or(|id| Some(id) == user),
                cpu: p.cpu_usage().into(),
                weight: p.cpu_usage().into(),
                memory: p.memory(),
                started: p.start_time(),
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
            name: process.name().to_string_lossy().into_owned(),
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

/// Do what comes in, until there is nobody any more.
pub fn run(orders: &Receiver<Order>, tell: impl Fn(News)) {
    let mut sampler = Sampler::new();
    let mut watch: Option<bool> = None;
    let mut last: HashMap<bool, Instant> = HashMap::new();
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
                    let last = last.values().max();
                    due = last.map_or_else(Instant::now, |l| *l + LEAST);
                }
                watch = new;
            }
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
            }
            Err(RecvTimeoutError::Timeout) => {
                let has_processes = watch.unwrap_or(false);
                let sample = sampler.sample(has_processes);
                let before = last.insert(has_processes, sample.at);
                let is_first = before.is_none_or(|b| sample.at - b > 2 * STEP);
                due = sample.at + if is_first { SOON } else { STEP };
                tell(News::Sample(sample));
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disks_count_once() {
        let disks = [("a", 10, 1), ("a", 10, 1), ("b", 5, 2)];
        assert_eq!(sum_up(disks.into_iter()), (15, 3));
    }

    #[test]
    fn networks() {
        for name in ["lo", "lo0", "veth12ab", "docker0", "utun3", "br-1f"] {
            assert!(is_virtual(name), "{name}");
        }
        for name in ["en0", "eth0", "wlan0", "wlp3s0", "local"] {
            assert!(!is_virtual(name), "{name}");
        }
    }

    #[test]
    fn oneself() {
        let mut sampler = Sampler::new();
        let sample = sampler.sample(true);
        assert!(sample.memory.1 > 0 && !sample.cores.is_empty());
        let own = std::process::id();
        let processes = sample.processes.unwrap();
        let process = processes.iter().find(|p| p.pid == own).unwrap();
        assert!(process.is_own && process.memory > 0);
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
    }
}
