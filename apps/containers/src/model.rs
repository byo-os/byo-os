//! Containers, images, volumes and networks, whoever runs them.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Instant;

use byo_kit::find::{compare_names, simplify};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    Running,
    Paused,
    Restarting,
    /// It was never started.
    Created,
    /// It has ended, or nobody knows.
    #[default]
    Stopped,
    /// It is being deleted.
    Leaving,
    Dead,
}

impl State {
    pub fn parse(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "running" | "stopping" => Self::Running,
            "paused" => Self::Paused,
            "restarting" => Self::Restarting,
            "created" | "configured" | "initialized" => Self::Created,
            "removing" => Self::Leaving,
            "dead" => Self::Dead,
            _ => Self::Stopped,
        }
    }

    /// There are processes in it.
    pub fn is_up(self) -> bool {
        matches!(self, Self::Running | Self::Paused | Self::Restarting)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Port {
    /// Where it can be reached on the computer, unless it is only for other containers
    pub outside: Option<u16>,
    pub inside: u16,
    /// Such as `tcp`
    pub protocol: String,
    /// The address on the computer, which is empty or `0.0.0.0` for all
    pub address: String,
}

impl Port {
    pub fn label(&self) -> String {
        let protocol = match &*self.protocol {
            "tcp" | "" => String::new(),
            other => format!("/{other}"),
        };
        match self.outside {
            Some(outside) if outside != self.inside => {
                format!("{outside}:{}{protocol}", self.inside)
            }
            _ => format!("{}{protocol}", self.inside),
        }
    }

    /// Browsers can show what is there, maybe.
    pub fn is_web(&self) -> bool {
        self.outside.is_some() && matches!(&*self.protocol, "tcp" | "")
    }

    /// Where a browser finds it. `host` is the computer that the containers are on.
    pub fn url(&self, host: &str) -> Option<String> {
        let port = self.outside.filter(|_| self.is_web())?;
        let is_any = matches!(&*self.address, "" | "0.0.0.0" | "::" | "127.0.0.1" | "::1");
        let host = match (is_any, self.address.contains(':')) {
            (true, _) => host.to_owned(),
            (_, true) => format!("[{}]", self.address),
            _ => self.address.clone(),
        };
        Some(match port {
            443 | 8443 => format!("https://{host}:{port}"),
            _ => format!("http://{host}:{port}"),
        })
    }
}

/// Without those that are the same for IPv4 and IPv6
pub fn tidy(mut ports: Vec<Port>) -> Vec<Port> {
    let key = |p: &Port| (p.outside.is_none(), p.outside, p.inside, p.protocol.clone());
    ports.sort_by_key(|p| (key(p), p.address.contains(':')));
    ports.dedup_by(|a, b| key(a) == key(b));
    // One that is on the computer needs no second entry.
    let there: HashSet<(u16, String)> = ports
        .iter()
        .filter(|p| p.outside.is_some())
        .map(|p| (p.inside, p.protocol.clone()))
        .collect();
    ports.retain(|p| p.outside.is_some() || !there.contains(&(p.inside, p.protocol.clone())));
    ports
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mount {
    /// `volume`, `bind`, `tmpfs` …
    pub kind: String,
    /// The name of a volume
    pub name: String,
    pub source: String,
    pub target: String,
    pub is_read_only: bool,
    /// Nobody gave the volume a name, so it goes with its container.
    pub is_anonymous: bool,
}

/// Engines give such volumes a long random name.
pub fn is_random(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    pub image_id: String,
    pub state: State,
    /// What the engine says about it, such as `Up 3 hours (healthy)`
    pub status: String,
    /// In seconds since 1970, or 0
    pub created: i64,
    pub ports: Vec<Port>,
    pub mounts: Vec<Mount>,
    pub networks: Vec<String>,
    pub compose: Option<Compose>,
}

/// What Compose has written to a container
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Compose {
    pub project: String,
    pub service: String,
    /// The services that have to run first
    pub needs: Vec<String>,
    pub folder: String,
    pub files: Vec<String>,
}

impl Compose {
    pub fn of(labels: &HashMap<String, String>) -> Option<Self> {
        let of = |name: &str| {
            let get = |start: &str| labels.get(&format!("{start}.{name}")).cloned();
            // The older one is of `podman-compose`, which writes most of the others as well.
            get("com.docker.compose").or_else(|| get("io.podman.compose"))
        };
        let project = of("project").filter(|p| !p.is_empty())?;
        let list = |text: String| -> Vec<String> {
            let parts = text.split(',').map(str::trim);
            parts.filter(|p| !p.is_empty()).map(str::to_owned).collect()
        };
        let needs = list(of("depends_on").unwrap_or_default());
        let first = |n: &String| n.split(':').next().unwrap_or_default().to_owned();
        Some(Self {
            project,
            service: of("service").unwrap_or_default(),
            needs: needs.iter().map(first).collect(),
            folder: of("project.working_dir").unwrap_or_default(),
            files: list(of("project.config_files").unwrap_or_default()),
        })
    }
}

impl Container {
    /// The code that it has ended with
    fn code(&self) -> Option<i32> {
        let rest = self.status.strip_prefix("Exited (")?;
        rest.split(')').next()?.parse().ok()
    }

    pub fn has_failed(&self) -> bool {
        // 137 and 143 are what is left if someone stops it.
        let is_error = |c| !matches!(c, 0 | 130 | 137 | 143);
        self.state == State::Dead
            || self.status.contains("(unhealthy)")
            || (!self.state.is_up() && self.code().is_some_and(is_error))
    }

    pub fn state_label(&self) -> String {
        let health = |usual: &str| {
            if self.status.contains("(unhealthy)") {
                "Unhealthy".to_owned()
            } else if self.status.contains("(health: starting)") {
                "Starting".to_owned()
            } else {
                usual.to_owned()
            }
        };
        match self.state {
            State::Running => health("Running"),
            State::Paused => "Paused".to_owned(),
            State::Restarting => "Restarting".to_owned(),
            State::Created => "Created".to_owned(),
            State::Leaving => "Deleting…".to_owned(),
            State::Dead => "Failed".to_owned(),
            State::Stopped => match self.code() {
                Some(code) if self.has_failed() => format!("Exited ({code})"),
                _ => "Stopped".to_owned(),
            },
        }
    }

    pub fn project(&self) -> &str {
        self.compose.as_ref().map_or("", |c| &c.project)
    }

    /// Those that nobody has named go with it, if someone wants that. All others stay.
    pub fn volumes(&self) -> (Vec<&str>, Vec<&str>) {
        let volumes = self.mounts.iter().filter(|m| m.kind == "volume");
        let (anonymous, named): (Vec<_>, Vec<_>) = volumes.partition(|m| m.is_anonymous);
        (
            anonymous.iter().map(|m| &*m.name).collect(),
            named.iter().map(|m| &*m.name).collect(),
        )
    }

    fn fits(&self, words: &[&str]) -> bool {
        let text = simplify(&format!("{} {} {}", self.name, self.image, self.project()));
        words.iter().all(|w| text.contains(w))
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Image {
    pub id: String,
    /// With their tags
    pub names: Vec<String>,
    pub size: u64,
    pub created: i64,
}

impl Image {
    pub fn name(&self) -> String {
        match self.names.first() {
            Some(name) => name.clone(),
            None => format!("Untagged ({})", short(&self.id)),
        }
    }

    /// The containers that are made of it
    pub fn users<'a>(&self, containers: &'a [Container]) -> Vec<&'a Container> {
        // Podman leaves out the start in some places.
        let plain = |id: &str| id.strip_prefix("sha256:").unwrap_or(id).to_owned();
        let own = plain(&self.id);
        let is_it = |c: &&Container| match c.image_id.is_empty() {
            true => self.names.contains(&c.image),
            false => plain(&c.image_id) == own,
        };
        containers.iter().filter(is_it).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Volume {
    pub name: String,
    pub driver: String,
    pub created: i64,
    pub place: String,
    pub is_anonymous: bool,
    pub size: Option<u64>,
}

impl Volume {
    pub fn users<'a>(&self, containers: &'a [Container]) -> Vec<&'a Container> {
        let uses = |m: &Mount| m.kind == "volume" && m.name == self.name;
        let containers = containers.iter();
        containers.filter(|c| c.mounts.iter().any(uses)).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Network {
    pub id: String,
    pub name: String,
    pub driver: String,
    pub subnet: String,
    /// It has no way out.
    pub is_internal: bool,
    /// It is a part of the engine, and can't be deleted.
    pub is_own: bool,
    pub project: String,
}

impl Network {
    pub fn users<'a>(&self, containers: &'a [Container]) -> Vec<&'a Container> {
        let containers = containers.iter();
        containers
            .filter(|c| c.networks.contains(&self.name))
            .collect()
    }
}

/// What an engine says about itself
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Info {
    pub version: String,
    pub system: String,
    pub processors: u64,
    pub memory: u64,
    pub folder: String,
}

/// All about one container
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Details {
    pub id: String,
    pub command: String,
    pub folder: String,
    pub user: String,
    pub started: i64,
    pub ended: i64,
    pub code: Option<i64>,
    /// Why it couldn't start, or was ended
    pub error: String,
    pub restarts: u64,
    /// As the engine calls it: `no`, `always`, `unless-stopped` or `on-failure`
    pub restart: String,
    /// 0 for no limit
    pub most_memory: u64,
    pub processors: f64,
    pub is_privileged: bool,
    pub variables: Vec<(String, String)>,
    pub mounts: Vec<Mount>,
    /// Names and addresses
    pub networks: Vec<(String, String)>,
}

/// What a container has used up to a moment
#[derive(Debug, Clone, Copy)]
pub struct Sample {
    pub at: Instant,
    /// Nanoseconds on any processor since it was started
    pub busy: u64,
    pub memory: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Usage {
    /// 100 is one processor. It takes two samples to know it.
    pub cpu: Option<f64>,
    pub memory: u64,
}

impl Usage {
    pub fn between(before: Option<&Sample>, now: &Sample) -> Self {
        let cpu = before.and_then(|before| {
            let time = now.at.checked_duration_since(before.at)?.as_nanos() as f64;
            // It has started again if it is less.
            let busy = now.busy.checked_sub(before.busy)?;
            (time > 0.0).then(|| busy as f64 / time * 100.0)
        });
        Self {
            cpu,
            memory: now.memory,
        }
    }

    pub fn cpu_label(&self) -> String {
        match self.cpu {
            None => String::new(),
            Some(cpu) if cpu < 9.95 => format!("{cpu:.1}%"),
            Some(cpu) => format!("{cpu:.0}%"),
        }
    }
}

/// A line in the list of containers
#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    Project {
        name: String,
        running: usize,
        count: usize,
        is_open: bool,
    },
    /// By its ID, and whether it is below a project
    Container(String, bool),
}

impl Row {
    pub fn key(&self) -> String {
        match self {
            Self::Project { name, .. } => format!("project:{name}"),
            Self::Container(id, _) => id.clone(),
        }
    }
}

/// Projects first, with their containers below them, then all others
pub fn rows(all: &[Container], query: &str, closed: &HashSet<String>) -> Vec<Row> {
    let query = simplify(query);
    let words: Vec<_> = query.split_whitespace().collect();
    let mut projects: BTreeMap<&str, Vec<&Container>> = BTreeMap::new();
    for container in all.iter().filter(|c| c.fits(&words)) {
        projects
            .entry(container.project())
            .or_default()
            .push(container);
    }
    for containers in projects.values_mut() {
        containers.sort_by(|a, b| compare_names(&a.name, &b.name));
    }
    let single = projects.remove("").unwrap_or_default();
    let mut rows = Vec::new();
    for (name, containers) in projects {
        // What was found has to be seen.
        let is_open = !words.is_empty() || !closed.contains(name);
        rows.push(Row::Project {
            name: name.to_owned(),
            running: containers.iter().filter(|c| c.state.is_up()).count(),
            count: containers.len(),
            is_open,
        });
        if is_open {
            let ids = containers.iter().map(|c| c.id.clone());
            rows.extend(ids.map(|id| Row::Container(id, true)));
        }
    }
    let ids = single.iter().map(|c| c.id.clone());
    rows.extend(ids.map(|id| Row::Container(id, false)));
    rows
}

/// In the order in which they can be started, so that what others need comes first
pub fn in_order(mut left: Vec<Container>) -> Vec<Container> {
    left.sort_by(|a, b| compare_names(&a.name, &b.name));
    let mut done = Vec::new();
    while !left.is_empty() {
        let is_ready = |c: &Container| {
            let needs = c.compose.iter().flat_map(|c| &c.needs);
            let mut needs = needs.filter(|n| Some(*n) != c.compose.as_ref().map(|c| &c.service));
            !needs.any(|n| {
                let service = |c: &Container| c.compose.as_ref().is_some_and(|c| c.service == **n);
                left.iter().any(service)
            })
        };
        // In a circle, anyone can be the first.
        let at = left.iter().position(is_ready).unwrap_or(0);
        done.push(left.remove(at));
    }
    done
}

/// How much is on the disk, by ID or name
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sizes {
    pub containers: HashMap<String, u64>,
    /// Without what they share with others
    pub images: HashMap<String, u64>,
    pub volumes: HashMap<String, u64>,
    pub cache: u64,
}

/// Something that nobody uses
#[derive(Debug, Clone, PartialEq)]
pub struct Unused {
    /// The ID, or the name of a volume
    pub id: String,
    pub name: String,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Heap {
    Containers,
    Images,
    Volumes,
    Networks,
    Cache,
}

/// What can be deleted without anyone missing it, maybe
pub fn unused(
    containers: &[Container],
    images: &[Image],
    volumes: &[Volume],
    networks: &[Network],
    sizes: &Sizes,
) -> BTreeMap<Heap, Vec<Unused>> {
    let mut all = BTreeMap::new();
    let stopped = containers.iter().filter(|c| !c.state.is_up());
    let stopped = stopped.map(|c| Unused {
        id: c.id.clone(),
        name: c.name.clone(),
        size: sizes.containers.get(&c.id).copied(),
    });
    all.insert(Heap::Containers, stopped.collect::<Vec<_>>());
    let images = images.iter().filter(|i| i.users(containers).is_empty());
    let images = images.map(|i| Unused {
        id: i.id.clone(),
        name: i.name(),
        size: Some(sizes.images.get(&i.id).copied().unwrap_or(i.size)),
    });
    all.insert(Heap::Images, images.collect());
    let volumes = volumes.iter().filter(|v| v.users(containers).is_empty());
    let volumes = volumes.map(|v| Unused {
        id: v.name.clone(),
        name: match v.is_anonymous {
            true => short(&v.name).to_owned(),
            false => v.name.clone(),
        },
        size: sizes.volumes.get(&v.name).copied().or(v.size),
    });
    all.insert(Heap::Volumes, volumes.collect());
    let networks = networks
        .iter()
        .filter(|n| !n.is_own && n.users(containers).is_empty());
    let networks = networks.map(|n| Unused {
        id: n.id.clone(),
        name: n.name.clone(),
        size: None,
    });
    all.insert(Heap::Networks, networks.collect());
    let cache = (sizes.cache > 0).then(|| Unused {
        id: String::new(),
        name: "Build cache".to_owned(),
        size: Some(sizes.cache),
    });
    all.insert(Heap::Cache, cache.into_iter().collect());
    all.retain(|_, all| !all.is_empty());
    all
}

/// An ID as engines show it
pub fn short(id: &str) -> &str {
    let id = id.strip_prefix("sha256:").unwrap_or(id);
    id.get(..12).unwrap_or(id)
}

pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["kB", "MB", "GB", "TB", "PB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut amount = bytes as f64 / 1000.0;
    let mut unit = 0;
    while amount >= 999.5 && unit < UNITS.len() - 1 {
        amount /= 1000.0;
        unit += 1;
    }
    match amount < 9.95 && unit > 0 {
        true => format!("{amount:.1} {}", UNITS[unit]),
        false => format!("{amount:.0} {}", UNITS[unit]),
    }
}

/// `1 image` or `3 images`
pub fn count(count: usize, one: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        _ => format!("{count} {one}s"),
    }
}

/// How long ago something was, both in seconds since 1970
pub fn ago(then: i64, now: i64) -> String {
    if then <= 0 {
        return String::new();
    }
    let seconds = (now - then).max(0) as usize;
    let (amount, unit) = match seconds {
        0..60 => return "Just now".to_owned(),
        60..3600 => (seconds / 60, "minute"),
        3600..86400 => (seconds / 3600, "hour"),
        86400..2_592_000 => (seconds / 86400, "day"),
        2_592_000..31_536_000 => (seconds / 2_592_000, "month"),
        _ => (seconds / 31_536_000, "year"),
    };
    format!("{} ago", count(amount, unit))
}

/// Seconds since 1970 of a time such as `2026-01-31T12:00:00.123Z`. One that never was, such as in the year 1, is 0.
pub fn time(text: &str) -> i64 {
    let time = text.trim().parse::<jiff::Timestamp>();
    time.map_or(0, |t| t.as_second().max(0))
}

/// Something of an ID or a name that can be in the ID of an object
pub fn safe(text: &str) -> String {
    let is_plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    match !text.is_empty() && text.bytes().all(is_plain) {
        true => format!("i{text}"),
        false => {
            let hex = text.bytes().map(|b| format!("{b:02x}"));
            format!("x{}", hex.collect::<String>())
        }
    }
}

/// What others wrote, without what can't be seen, or turns the text around
pub fn shown(text: &str) -> String {
    let is_odd = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}')
    };
    text.chars()
        .map(|c| if is_odd(c) { '\u{fffd}' } else { c })
        .collect()
}

#[cfg(test)]
pub mod tests {
    use std::time::Duration;

    use super::*;

    pub fn container(name: &str, project: &str) -> Container {
        Container {
            id: format!("{name}0123456789ab"),
            name: name.to_owned(),
            image: "nginx:latest".to_owned(),
            image_id: "sha256:aa".to_owned(),
            state: State::Running,
            status: "Up 2 hours".to_owned(),
            compose: (!project.is_empty()).then(|| Compose {
                project: project.to_owned(),
                service: name.to_owned(),
                ..Compose::default()
            }),
            ..Container::default()
        }
    }

    #[test]
    fn projects_come_first() {
        let mut all = vec![
            container("zebra", ""),
            container("web10", "shop"),
            container("web2", "shop"),
            container("alone", ""),
        ];
        all[1].state = State::Stopped;
        let keys = |query: &str, closed: &[&str]| -> Vec<String> {
            let closed = closed.iter().map(|c| (*c).to_owned()).collect();
            rows(&all, query, &closed).iter().map(Row::key).collect()
        };
        let id = |name: &str| format!("{name}0123456789ab");
        let expected = [
            "project:shop".into(),
            id("web2"),
            id("web10"),
            id("alone"),
            id("zebra"),
        ];
        assert_eq!(keys("", &[]), expected);
        assert_eq!(
            keys("", &["shop"]),
            ["project:shop".into(), id("alone"), id("zebra")]
        );
        assert_eq!(
            keys("WEB2 ngi", &["shop"]),
            ["project:shop".into(), id("web2")]
        );
        let Row::Project { running, count, .. } = &rows(&all, "", &HashSet::new())[0] else {
            panic!();
        };
        assert_eq!((*running, *count), (1, 2));
    }

    #[test]
    fn what_others_need_starts_first() {
        let mut all = vec![
            container("a", "p"),
            container("b", "p"),
            container("c", "p"),
        ];
        let need = |c: &mut Container, needs: &[&str]| {
            c.compose.as_mut().unwrap().needs = needs.iter().map(|n| (*n).to_owned()).collect();
        };
        need(&mut all[0], &["b"]);
        need(&mut all[1], &["c", "gone"]);
        let names = |all: &[Container]| -> String {
            in_order(all.to_vec()).iter().map(|c| &*c.name).collect()
        };
        assert_eq!(names(&all), "cba");
        need(&mut all[2], &["a"]);
        assert_eq!(names(&all).len(), 3);
    }

    #[test]
    fn compose() {
        let labels = [
            ("com.docker.compose.project", "shop"),
            ("com.docker.compose.service", "web"),
            (
                "com.docker.compose.depends_on",
                "db:service_healthy:false,cache:service_started:false",
            ),
            ("com.docker.compose.project.working_dir", "/srv/shop"),
            (
                "com.docker.compose.project.config_files",
                "/srv/a.yaml,/srv/b.yaml",
            ),
        ];
        let labels = labels.map(|(k, v)| (k.to_owned(), v.to_owned())).into();
        let compose = Compose::of(&labels).unwrap();
        assert_eq!(compose.needs, ["db", "cache"]);
        assert_eq!(compose.files, ["/srv/a.yaml", "/srv/b.yaml"]);
        assert_eq!(Compose::of(&HashMap::new()), None);
    }

    #[test]
    fn states() {
        let mut one = container("a", "");
        one.status = "Up 2 hours (unhealthy)".to_owned();
        assert_eq!(
            (one.state_label(), one.has_failed()),
            ("Unhealthy".into(), true)
        );
        one.state = State::parse("exited");
        one.status = "Exited (1) 3 hours ago".to_owned();
        assert_eq!(
            (one.state_label(), one.has_failed()),
            ("Exited (1)".into(), true)
        );
        one.status = "Exited (143) 3 hours ago".to_owned();
        assert_eq!(
            (one.state_label(), one.has_failed()),
            ("Stopped".into(), false)
        );
    }

    fn port(outside: Option<u16>, inside: u16, address: &str) -> Port {
        Port {
            outside,
            inside,
            protocol: "tcp".into(),
            address: address.into(),
        }
    }

    #[test]
    fn ports() {
        let all = tidy(vec![
            port(None, 80, ""),
            port(Some(8080), 80, "::"),
            port(Some(8080), 80, "0.0.0.0"),
            port(None, 9000, ""),
        ]);
        assert_eq!(all, [port(Some(8080), 80, "0.0.0.0"), port(None, 9000, "")]);
        assert_eq!(all[0].label(), "8080:80");
        assert_eq!(all[0].url("localhost").unwrap(), "http://localhost:8080");
        assert_eq!(all[1].url("localhost"), None);
        let other = port(Some(443), 443, "10.0.0.2");
        assert_eq!(other.url("localhost").unwrap(), "https://10.0.0.2:443");
    }

    #[test]
    fn how_busy() {
        let at = Instant::now();
        let before = Sample {
            at,
            busy: 1_000_000_000,
            memory: 5,
        };
        let now = Sample {
            at: at + Duration::from_secs(2),
            busy: 4_000_000_000,
            memory: 7,
        };
        let usage = Usage::between(Some(&before), &now);
        assert_eq!((usage.cpu_label(), usage.memory), ("150%".into(), 7));
        assert_eq!(Usage::between(Some(&now), &before).cpu, None);
        assert_eq!(Usage::between(None, &now).cpu_label(), "");
    }

    #[test]
    fn what_nobody_uses() {
        let mut stopped = container("old", "");
        stopped.state = State::Stopped;
        stopped.mounts.push(Mount {
            kind: "volume".into(),
            name: "data".into(),
            ..Mount::default()
        });
        stopped.networks = vec!["net".into()];
        let image = |id: &str| Image {
            id: format!("sha256:{id}"),
            size: 9,
            ..Image::default()
        };
        let volume = |name: &str| Volume {
            name: name.into(),
            ..Volume::default()
        };
        let network = |name: &str, is_own| Network {
            id: name.into(),
            name: name.into(),
            is_own,
            ..Network::default()
        };
        let sizes = Sizes {
            volumes: [("spare".to_owned(), 5)].into(),
            ..Sizes::default()
        };
        let all = unused(
            &[stopped],
            &[image("aa"), image("bb")],
            &[volume("data"), volume("spare")],
            &[
                network("net", false),
                network("x", false),
                network("bridge", true),
            ],
            &sizes,
        );
        let names = |heap| -> Vec<&str> { all[&heap].iter().map(|u| &*u.name).collect() };
        assert_eq!(names(Heap::Containers), ["old"]);
        assert_eq!(names(Heap::Images), ["Untagged (bb)"]);
        assert_eq!(names(Heap::Volumes), ["spare"]);
        assert_eq!(all[&Heap::Volumes][0].size, Some(5));
        assert_eq!(names(Heap::Networks), ["x"]);
        assert!(!all.contains_key(&Heap::Cache));
    }

    #[test]
    fn words() {
        assert_eq!(size(999), "999 B");
        assert_eq!(size(1_500), "2 kB");
        assert_eq!(size(1_500_000), "1.5 MB");
        assert_eq!(size(187_000_000), "187 MB");
        assert_eq!(size(999_900_000), "1.0 GB");
        assert_eq!(count(1, "image") + &count(0, "image"), "1 image0 images");
        assert_eq!(ago(100, 130), "Just now");
        assert_eq!(ago(100, 100 + 7200), "2 hours ago");
        assert_eq!(ago(0, 5), "");
        assert_eq!(time("2026-01-01T00:00:00.5Z"), 1_767_225_600);
        assert_eq!(time("0001-01-01T00:00:00Z"), 0);
        assert_eq!(safe("ab12"), "iab12");
        assert_eq!(safe("a.b"), "x612e62");
        assert_eq!(shown("a\u{202e}\nb"), "a\u{fffd}\u{fffd}b");
        assert_eq!(short("sha256:0123456789abcdef"), "0123456789ab");
    }
}
