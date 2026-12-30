//! Asks the computer, in a thread of its own, as some of that is slow.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use sysinfo::{
    Components, CpuRefreshKind, DiskRefreshKind, Disks, MemoryRefreshKind, Networks, System,
};

use crate::linux::Linux;
use crate::live::{Disk, Live, Traffic};
use crate::mac::{self, Mac};
use crate::model::{Group, SECTIONS};

/// What the window wants to know
pub enum Ask {
    Everything,
    /// One section, for what has changed since then
    Section(&'static str),
}

/// What it gets
pub enum News {
    Found(&'static str, Vec<Group>),
    /// How much of everything was asked, and how much there is
    At(usize, usize),
    Done,
}

enum Source {
    Linux(Box<Linux>),
    Mac(Box<Mac>),
}

pub struct Machine {
    source: Source,
    system: System,
    disks: Disks,
    networks: Networks,
    sensors: Components,
    /// How busy the cores are is only known from the second time on.
    has_asked_cores: bool,
    live: Live,
    /// Programs that the desktop uses, and which version there is
    tools: Group,
}

/// What a program writes, unless that takes too long
fn output(
    program: &str,
    args: &[&str],
    is_error: bool,
    most: Duration,
    stop: &AtomicBool,
) -> Option<String> {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null());
    match is_error {
        true => command.stdout(Stdio::null()).stderr(Stdio::piped()),
        false => command.stdout(Stdio::piped()).stderr(Stdio::null()),
    };
    let mut child = command.spawn().ok()?;
    let (sender, texts) = channel();
    let mut pipe: Box<dyn Read + Send> = match is_error {
        true => Box::new(child.stderr.take()?),
        false => Box::new(child.stdout.take()?),
    };
    std::thread::spawn(move || {
        let mut text = Vec::new();
        let result = pipe.read_to_end(&mut text);
        let _ = sender.send(result.map(|_| text));
    });
    let until = Instant::now() + most;
    let text = loop {
        match texts.recv_timeout(Duration::from_millis(100)) {
            Ok(text) => break text.ok(),
            Err(RecvTimeoutError::Timeout)
                if Instant::now() < until && !stop.load(Ordering::Relaxed) => {}
            Err(_) => break None,
        }
    };
    if text.is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    Some(String::from_utf8_lossy(&text?).into_owned())
}

/// The first word of a text that looks like a version
pub fn version_in(text: &str) -> Option<String> {
    let words = text
        .split_whitespace()
        .map(|w| w.trim_start_matches(['v', 'n']));
    let mut words = words.map(|w| w.trim_matches([',', '(', ')']));
    let is_version = |w: &&str| w.contains('.') && w.starts_with(|c: char| c.is_ascii_digit());
    words.find(is_version).map(str::to_owned)
}

impl Machine {
    pub fn new() -> Self {
        let source = match cfg!(target_os = "macos") {
            true => Source::Mac(Box::default()),
            false => Source::Linux(Box::new(Linux::new("/"))),
        };
        Self {
            source,
            system: System::new(),
            disks: Disks::new(),
            networks: Networks::new(),
            sensors: Components::new(),
            has_asked_cores: false,
            live: Live::default(),
            tools: Group::default(),
        }
    }

    /// Answer until nobody asks any more.
    pub fn run(mut self, asks: &Receiver<Ask>, stop: &Arc<AtomicBool>, mut tell: impl FnMut(News)) {
        while let Ok(ask) = asks.recv() {
            if cfg!(target_os = "wasi") {
                let group = Group::new("Browser sandbox")
                    .row("Runtime", "WASIX".to_owned())
                    .row("Architecture", std::env::consts::ARCH.to_owned())
                    .row("BYO/OS", env!("CARGO_PKG_VERSION").to_owned())
                    .row("Language", std::env::var("LANG").ok());
                match ask {
                    Ask::Everything => {
                        tell(News::Found("overview", vec![group]));
                        tell(News::Done);
                    }
                    Ask::Section("overview") => tell(News::Found("overview", vec![group])),
                    Ask::Section(section) => tell(News::Found(section, vec![])),
                }
                continue;
            }
            match ask {
                Ask::Section(section) => {
                    self.refresh(section, stop);
                    tell(News::Found(section, self.section(section)));
                }
                Ask::Everything => {
                    for (section, ..) in SECTIONS {
                        self.refresh(section, stop);
                    }
                    self.ask_all(stop, &mut tell);
                    tell(News::Done);
                }
            }
        }
    }

    fn section(&self, section: &'static str) -> Vec<Group> {
        let mut groups = match &self.source {
            Source::Linux(linux) => linux.section(section, &self.live),
            Source::Mac(mac) => mac.section(section, &self.live),
        };
        if section == "software" && !self.tools.rows.is_empty() {
            groups.push(self.tools.clone());
        }
        groups
    }

    fn ask_all(&mut self, stop: &AtomicBool, tell: &mut impl FnMut(News)) {
        let is_stopped = || stop.load(Ordering::Relaxed);
        if let Source::Mac(mac) = &mut self.source {
            let short = Duration::from_secs(10);
            let args = ["hw", "machdep.cpu", "kern.osproductversion"];
            let all = output("/usr/sbin/sysctl", &args, false, short, stop);
            mac.learn_sysctl(&all.unwrap_or_default());
            let all = output(
                "/usr/bin/hidutil",
                &["list", "--ndjson"],
                false,
                short,
                stop,
            );
            mac.learn_input(&all.unwrap_or_default());
        }
        // What is known without asking `system_profiler`, which is everything elsewhere
        for (section, ..) in SECTIONS {
            tell(News::Found(section, self.section(section)));
        }
        if matches!(self.source, Source::Mac(_)) {
            for (i, (kind, sections)) in mac::KINDS.into_iter().enumerate() {
                tell(News::At(i, mac::KINDS.len()));
                if is_stopped() {
                    return;
                }
                let args = ["-json", kind];
                let most = Duration::from_secs(60);
                let answer = output("/usr/sbin/system_profiler", &args, false, most, stop);
                if let (Some(answer), Source::Mac(mac)) = (answer, &mut self.source) {
                    mac.learn(&answer);
                }
                for &section in sections {
                    tell(News::Found(section, self.section(section)));
                }
            }
        }
        if !is_stopped() {
            self.ask_tools(stop);
            tell(News::Found("software", self.section("software")));
        }
    }

    fn ask_tools(&mut self, stop: &AtomicBool) {
        // What to call it, the program, how to ask, and whether it answers to stderr
        const TOOLS: [(&str, &str, &str, bool); 6] = [
            ("Xwayland", "Xwayland", "-version", true),
            ("PipeWire", "pipewire", "--version", false),
            ("BlueZ", "bluetoothctl", "--version", false),
            ("mpv", "mpv", "--version", false),
            ("FFmpeg", "ffmpeg", "-version", false),
            ("Wine", "wine", "--version", false),
        ];
        let mut tools = Group::new("Supporting software");
        for (name, program, arg, is_error) in TOOLS {
            let text = output(program, &[arg], is_error, Duration::from_secs(5), stop);
            // Wine has its name in front of it.
            let text = text.unwrap_or_default().replace("wine-", "");
            tools = tools.row(name, version_in(&text));
        }
        self.tools = tools;
    }

    /// Look at what a section has that changes.
    fn refresh(&mut self, section: &str, stop: &AtomicBool) {
        let live = &mut self.live;
        match section {
            "overview" => {
                live.host = System::host_name().unwrap_or_default();
                live.uptime = System::uptime();
            }
            "processor" => {
                let kind = CpuRefreshKind::everything();
                self.system.refresh_cpu_specifics(kind);
                let cores = self.system.cpus();
                let share = |c: &sysinfo::Cpu| f64::from(c.cpu_usage()) / 100.0;
                if self.has_asked_cores {
                    live.cores = cores.iter().map(share).collect();
                }
                live.speeds = cores.iter().map(|c| c.frequency() * 1_000_000).collect();
                let load = System::load_average();
                live.load = [load.one, load.five, load.fifteen];
                self.has_asked_cores = true;
            }
            "memory" => {
                let kind = MemoryRefreshKind::everything();
                self.system.refresh_memory_specifics(kind);
                live.memory = self.system.total_memory();
                live.used = self.system.used_memory();
                live.swap = self.system.total_swap();
                live.used_swap = self.system.used_swap();
            }
            "storage" => {
                let kind = DiskRefreshKind::nothing().with_storage();
                self.disks.refresh_specifics(true, kind);
                let disks = self.disks.list().iter().map(|disk| Disk {
                    name: disk.name().to_string_lossy().into_owned(),
                    mount: disk.mount_point().to_string_lossy().into_owned(),
                    format: disk.file_system().to_string_lossy().into_owned(),
                    total: disk.total_space(),
                    available: disk.available_space(),
                    is_removable: disk.is_removable(),
                    is_read_only: disk.is_read_only(),
                });
                live.disks = disks.collect();
            }
            "network" => {
                self.networks.refresh(true);
                let networks = self.networks.list().iter().map(|(name, data)| {
                    let addresses = data.ip_networks().iter().map(|n| n.addr);
                    let mut addresses: Vec<_> = addresses.collect();
                    // Those of IPv4 are what people look for.
                    addresses.sort_by_key(|a| (a.is_ipv6(), *a));
                    let hardware = data.mac_address();
                    let traffic = Traffic {
                        addresses: addresses.iter().map(ToString::to_string).collect(),
                        hardware: (!hardware.is_unspecified()).then(|| hardware.to_string()),
                        received: data.total_received(),
                        sent: data.total_transmitted(),
                    };
                    (name.clone(), traffic)
                });
                live.networks = networks.collect();
            }
            "sensors" => {
                if matches!(self.source, Source::Mac(_)) {
                    self.sensors.refresh(true);
                    let sensors = self.sensors.list().iter();
                    // Some sensors don't measure anything.
                    let known = sensors.filter_map(|s| {
                        let degrees = s.temperature().filter(|t| *t > 0.0 && *t < 200.0)?;
                        Some((s.label().to_owned(), f64::from(degrees)))
                    });
                    live.temperatures = known.collect();
                    live.temperatures.sort_by(|a, b| a.0.cmp(&b.0));
                }
            }
            "battery" => {
                if let Source::Mac(mac) = &mut self.source {
                    let most = Duration::from_secs(5);
                    let text = output("/usr/bin/pmset", &["-g", "batt"], false, most, stop);
                    mac.learn_power(text.unwrap_or_default());
                }
            }
            _ => {}
        }
    }
}
