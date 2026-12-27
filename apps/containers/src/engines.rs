//! Which engines there are on this computer, and how to start them.

use std::collections::HashSet;
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use byo_kit::component::{Component, Manager, Package, program};
use byo_kit::folders;
use serde_json::Value;

use crate::apple::Apple;
use crate::backend::{Backend, Error};
use crate::docker::Docker;
use crate::http::Address;
use crate::link::{Link, Remote};
use crate::tool;

/// What we offer to install if there is nothing
pub static COMPONENT: Component = Component {
    name: "Podman",
    why: "Containers uses this free program to run containers. Docker, OrbStack, Colima, Rancher Desktop and Apple’s \
          container work, too.",
    from: "podman.io",
    license: "Apache 2.0",
    size: "",
    download: None,
    packages: &[
        Package::new(Manager::Apt, "podman"),
        Package::new(Manager::Dnf, "podman"),
        Package::new(Manager::Pacman, "podman"),
        Package::new(Manager::Zypper, "podman"),
        Package::new(Manager::Apk, "podman"),
        Package::new(Manager::Brew, "podman"),
        Package::new(Manager::Nix, "podman"),
    ],
};

/// The first start of something may have to get a virtual machine.
const LONG: Duration = Duration::from_secs(1800);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    At(Address),
    There(Remote),
    /// Apple’s program
    Apple(PathBuf),
    /// We can't use it, and say why.
    Never(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Engine {
    /// It stays the same, so that it can be found again.
    pub id: String,
    pub name: String,
    pub place: Place,
    /// Programs for Docker use this one.
    pub is_default: bool,
}

impl Engine {
    fn new(name: impl Into<String>, place: Place) -> Self {
        let id = match &place {
            Place::At(Address::Unix(path)) => path.to_string_lossy().into_owned(),
            Place::At(Address::Tcp(address)) => format!("tcp://{address}"),
            Place::There(remote) => format!("ssh://{remote:?}"),
            Place::Apple(_) => "apple".to_owned(),
            Place::Never(_) => String::new(),
        };
        let name = name.into();
        Self {
            id: if id.is_empty() { name.clone() } else { id },
            name,
            place,
            is_default: false,
        }
    }

    pub fn open(&self) -> Option<Arc<dyn Backend>> {
        match &self.place {
            Place::At(address) => Some(Arc::new(Docker::new(Link::Here(address.clone())))),
            Place::There(remote) => Some(Arc::new(Docker::new(Link::to(remote.clone())))),
            Place::Apple(program) => Some(Arc::new(Apple::new(program.clone()))),
            Place::Never(_) => None,
        }
    }

    /// The computer that its ports are at
    pub fn host(&self) -> &str {
        match &self.place {
            Place::There(remote) => &remote.host,
            Place::At(Address::Tcp(address)) => {
                let host = address
                    .rsplit_once(':')
                    .map_or(&**address, |(host, _)| host);
                host.trim_matches(['[', ']'])
            }
            _ => "localhost",
        }
    }

    /// Its files are those of this computer.
    pub fn is_here(&self) -> bool {
        matches!(self.place, Place::At(Address::Unix(_)) | Place::Apple(_))
    }
}

/// Where to look
pub struct Here {
    pub home: PathBuf,
    pub runtime: Option<PathBuf>,
    pub temporary: PathBuf,
    pub docker_host: Option<String>,
    /// Where the system has its sockets
    pub system: PathBuf,
    pub apple: Option<PathBuf>,
}

impl Here {
    pub fn new() -> Self {
        let folder = |name| {
            let folder = std::env::var_os(name).map(PathBuf::from);
            folder.filter(|f| f.is_absolute())
        };
        Self {
            home: folders::home(),
            runtime: folder("XDG_RUNTIME_DIR"),
            temporary: std::env::temp_dir(),
            docker_host: std::env::var("DOCKER_HOST").ok().filter(|h| !h.is_empty()),
            system: "/var/run".into(),
            apple: cfg!(target_os = "macos")
                .then(|| program("container"))
                .flatten(),
        }
    }

    /// All that there are, each once, also if it has several sockets or contexts
    pub fn find(&self) -> Vec<Engine> {
        let mut all = Vec::new();
        let contexts = self.contexts();
        let current = match &self.docker_host {
            Some(host) => Some(place_of(host, false)),
            None => {
                let name = self.current_context();
                let found = contexts.iter().find(|e| Some(&e.name) == name.as_ref());
                found.map(|e| e.place.clone())
            }
        };
        all.extend(self.sockets());
        // The names in contexts are those of programs, so ours come first.
        all.extend(contexts);
        if let (Some(place), Some(host)) = (&current, &self.docker_host) {
            all.push(Engine::new(host.clone(), place.clone()));
        }
        all.extend(
            self.apple
                .iter()
                .map(|p| Engine::new("Apple Containers", Place::Apple(p.clone()))),
        );
        let mut seen = HashSet::new();
        all.retain(|e| match &e.place {
            Place::At(Address::Unix(path)) => {
                is_socket(path) && seen.insert(path.canonicalize().unwrap_or(path.clone()))
            }
            _ => seen.insert(e.id.clone().into()),
        });
        // If nobody has said which one, it is that of the system.
        let usual = Place::At(Address::Unix(self.system.join("docker.sock")));
        let current = current.unwrap_or(usual);
        for engine in &mut all {
            engine.is_default = is_same(&engine.place, &current);
        }
        all
    }

    fn sockets(&self) -> Vec<Engine> {
        let home = |path: &str| self.home.join(path);
        let mut all = vec![
            ("OrbStack".to_owned(), home(".orbstack/run/docker.sock")),
            ("Docker Desktop".to_owned(), home(".docker/run/docker.sock")),
            (
                "Docker Desktop".to_owned(),
                home(".docker/desktop/docker.sock"),
            ),
            ("Rancher Desktop".to_owned(), home(".rd/docker.sock")),
        ];
        for folder in [".colima", ".config/colima"] {
            let profiles = std::fs::read_dir(home(folder)).into_iter().flatten();
            let mut profiles: Vec<_> = profiles.flatten().map(|e| e.path()).collect();
            profiles.sort();
            for profile in profiles {
                let name = profile.file_name().unwrap_or_default().to_string_lossy();
                let name = match &*name {
                    "default" => "Colima".to_owned(),
                    name => format!("Colima ({name})"),
                };
                all.push((name, profile.join("docker.sock")));
            }
        }
        let podman = "Podman".to_owned();
        all.push((
            podman.clone(),
            home(".local/share/containers/podman/machine/podman.sock"),
        ));
        let machine = "podman/podman-machine-default-api.sock";
        all.push((podman.clone(), self.temporary.join(machine)));
        if let Some(runtime) = &self.runtime {
            all.push((podman, runtime.join("podman/podman.sock")));
            all.push(("Docker (rootless)".to_owned(), runtime.join("docker.sock")));
        }
        all.push(("Docker".to_owned(), self.system.join("docker.sock")));
        let system = self.system.join("podman/podman.sock");
        all.push(("Podman (system)".to_owned(), system));
        all.into_iter()
            .map(|(name, path)| Engine::new(name, Place::At(Address::Unix(path))))
            .collect()
    }

    fn current_context(&self) -> Option<String> {
        let own = std::fs::read(self.home.join(".docker/config.json")).ok()?;
        let own: Value = serde_json::from_slice(&own).ok()?;
        Some(own["currentContext"].as_str()?.to_owned())
    }

    /// What `docker context` knows
    fn contexts(&self) -> Vec<Engine> {
        let folder = self.home.join(".docker/contexts/meta");
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let mut all: Vec<_> = entries
            .filter_map(|e| {
                let data = std::fs::read(e.path().join("meta.json")).ok()?;
                let value: Value = serde_json::from_slice(&data).ok()?;
                let docker = &value["Endpoints"]["docker"];
                let host = docker["Host"].as_str().filter(|h| !h.is_empty())?;
                // The keys for it are in another folder.
                let id = e.file_name();
                let tls = self.home.join(".docker/contexts/tls").join(id);
                let place = place_of(host, tls.exists());
                Some(Engine::new(value["Name"].as_str()?, place))
            })
            .collect();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        all
    }
}

fn is_socket(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.file_type().is_socket())
}

fn is_same(a: &Place, b: &Place) -> bool {
    match (a, b) {
        (Place::At(Address::Unix(a)), Place::At(Address::Unix(b))) => {
            a == b
                || a.canonicalize()
                    .is_ok_and(|a| Some(a) == b.canonicalize().ok())
        }
        _ => a == b,
    }
}

/// What a `DOCKER_HOST` means
fn place_of(host: &str, has_tls: bool) -> Place {
    if let Some(path) = host.strip_prefix("unix://") {
        return Place::At(Address::Unix(path.into()));
    }
    if host.starts_with("ssh://") {
        let wrong = || Place::Never("The address of this computer isn’t valid.".to_owned());
        return Remote::parse(host).map_or_else(wrong, Place::There);
    }
    let is_encrypted = has_tls || std::env::var_os("DOCKER_TLS_VERIFY").is_some();
    match host.strip_prefix("tcp://") {
        Some(address) if !is_encrypted => {
            let address = address.trim_end_matches('/');
            let has_port = address
                .rsplit_once(':')
                .is_some_and(|(_, p)| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
            Place::At(Address::Tcp(match has_port {
                true => address.to_owned(),
                false => format!("{address}:2375"),
            }))
        }
        Some(_) => {
            Place::Never("Connections with TLS aren’t supported. Use ssh instead.".to_owned())
        }
        None => Place::Never("This kind of connection isn’t supported.".to_owned()),
    }
}

/// How one is, as far as it is known
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// Nobody has asked it.
    Unknown,
    Runs,
    Is(Error),
}

/// Ask all that are on this computer whether they run.
pub fn ask_all(engines: Vec<Engine>) -> Vec<(Engine, Status)> {
    std::thread::scope(|scope| {
        let ask = |engine: Engine| {
            scope.spawn(move || {
                let status = match engine.open().filter(|_| engine.is_here()) {
                    None => Status::Unknown,
                    Some(backend) => match backend.containers() {
                        Ok(_) => Status::Runs,
                        Err(e) => Status::Is(e),
                    },
                };
                (engine, status)
            })
        };
        let threads: Vec<_> = engines.into_iter().map(ask).collect();
        threads.into_iter().filter_map(|t| t.join().ok()).collect()
    })
}

// -- Starting them -----------------------------------------------------------------

/// Something that is installed, and that we can start
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Starter {
    pub name: String,
    how: How,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum How {
    /// A program and its arguments
    Run(Vec<String>),
    /// Podman on a Mac needs a virtual machine, which has to be made first.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Machine(PathBuf),
}

impl Starter {
    fn new(name: &str, words: &[&str]) -> Self {
        Self {
            name: name.to_owned(),
            how: How::Run(words.iter().map(|w| (*w).to_owned()).collect()),
        }
    }

    /// Start it, and wait for that. What was opened as an app may still take a while after that.
    pub fn start(&self) -> Result<(), String> {
        let run = |words: &[String]| -> Result<Vec<u8>, String> {
            let (program, arguments) = words.split_first().ok_or("Nothing to start")?;
            let done = tool::run(Command::new(program).args(arguments), LONG);
            let done = done.map_err(|e| e.to_string())?;
            match done.is_right {
                true => Ok(done.output),
                false => Err(done.problem()),
            }
        };
        let podman = |program: &Path, words: &[&str]| {
            let mut all = vec![program.to_string_lossy().into_owned(), "machine".to_owned()];
            all.extend(words.iter().map(|w| (*w).to_owned()));
            run(&all)
        };
        match &self.how {
            How::Run(words) => run(words).map(drop),
            How::Machine(program) => {
                let machines = podman(program, &["list", "--format", "json"])?;
                let machines: Value = serde_json::from_slice(&machines).unwrap_or_default();
                let has_one = machines.as_array().is_some_and(|m| !m.is_empty());
                let words: &[&str] = match has_one {
                    true => &["start"],
                    false => &["init", "--now"],
                };
                podman(program, words).map(drop)
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub fn starters() -> Vec<Starter> {
    let mut all = Vec::new();
    for (name, app) in [
        ("OrbStack", "OrbStack"),
        ("Docker Desktop", "Docker"),
        ("Rancher Desktop", "Rancher Desktop"),
    ] {
        let folders = [
            PathBuf::from("/Applications"),
            folders::home().join("Applications"),
        ];
        if folders
            .iter()
            .any(|f| f.join(format!("{app}.app")).is_dir())
        {
            all.push(Starter::new(name, &["/usr/bin/open", "-g", "-a", app]));
        }
    }
    if let Some(path) = program("colima") {
        all.push(Starter::new("Colima", &[&path.to_string_lossy(), "start"]));
    }
    if let Some(path) = program("podman") {
        all.push(Starter {
            name: "Podman".to_owned(),
            how: How::Machine(path),
        });
    }
    if let Some(path) = program("container") {
        let path = path.to_string_lossy();
        // It would ask whether to get a kernel otherwise.
        let words = [&*path, "system", "start", "--enable-kernel-install"];
        all.push(Starter::new("Apple Containers", &words));
    }
    all
}

#[cfg(not(target_os = "macos"))]
pub fn starters() -> Vec<Starter> {
    let Some(systemctl) = program("systemctl") else {
        return Vec::new();
    };
    let systemctl = systemctl.to_string_lossy();
    let units =
        |folders: &[&str], unit: &str| folders.iter().any(|f| Path::new(f).join(unit).exists());
    let own = folders::config().join("systemd/user");
    let own = own.to_string_lossy();
    let user = [
        &*own,
        "/usr/lib/systemd/user",
        "/lib/systemd/user",
        "/etc/systemd/user",
    ];
    let system = [
        "/usr/lib/systemd/system",
        "/lib/systemd/system",
        "/etc/systemd/system",
    ];
    let mut all = Vec::new();
    for (name, unit) in [
        ("Docker Desktop", "docker-desktop.service"),
        ("Docker (rootless)", "docker.service"),
        ("Podman", "podman.socket"),
    ] {
        if units(&user, unit) {
            all.push(Starter::new(name, &[&systemctl, "--user", "start", unit]));
        }
    }
    if units(&system, "docker.service") {
        // The system asks for a password, if it has to.
        all.push(Starter::new(
            "Docker",
            &[&systemctl, "start", "docker.service"],
        ));
    }
    all
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;

    #[test]
    fn hosts() {
        let tcp = |address: &str| Place::At(Address::Tcp(address.into()));
        assert_eq!(place_of("tcp://10.0.0.2", false), tcp("10.0.0.2:2375"));
        assert_eq!(place_of("tcp://10.0.0.2:99/", false), tcp("10.0.0.2:99"));
        assert!(matches!(place_of("tcp://a:2376", true), Place::Never(_)));
        assert!(matches!(place_of("npipe:////./x", false), Place::Never(_)));
        assert!(matches!(place_of("ssh://-x", false), Place::Never(_)));
        let there = Engine::new("box", place_of("ssh://ana@box", false));
        assert_eq!((there.host(), there.is_here()), ("box", false));
        assert_eq!(Engine::new("x", tcp("[::1]:5")).host(), "::1");
    }

    #[test]
    fn what_is_there() {
        // Paths of sockets can't be long.
        let folder = std::env::temp_dir().join(format!("byo-ce-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let home = folder.join("h");
        let system = folder.join("s");
        for path in [
            home.join(".colima/default"),
            home.join(".colima/work"),
            home.join(".docker/contexts/meta/a"),
            home.join(".docker/contexts/meta/b"),
            system.clone(),
        ] {
            std::fs::create_dir_all(path).unwrap();
        }
        let socket = home.join(".colima/default/docker.sock");
        let _listener = UnixListener::bind(&socket).unwrap();
        // Not a socket
        std::fs::write(home.join(".colima/work/docker.sock"), "").unwrap();
        std::os::unix::fs::symlink(&socket, system.join("docker.sock")).unwrap();
        let context = |id: &str, name: &str, host: &str| {
            let text =
                format!(r#"{{"Name":"{name}","Endpoints":{{"docker":{{"Host":"{host}"}}}}}}"#);
            let path = home
                .join(".docker/contexts/meta")
                .join(id)
                .join("meta.json");
            std::fs::write(path, text).unwrap();
        };
        context("a", "colima", &format!("unix://{}", socket.display()));
        context("b", "server", "ssh://ana@server");
        let mut here = Here {
            home: home.clone(),
            runtime: None,
            temporary: folder.join("t"),
            docker_host: None,
            system,
            apple: None,
        };
        let names = |here: &Here| -> Vec<(String, bool)> {
            here.find()
                .into_iter()
                .map(|e| (e.name, e.is_default))
                .collect()
        };
        let of = |name: &str, is: bool| (name.to_owned(), is);
        assert_eq!(names(&here), [of("Colima", true), of("server", false)]);
        let config = r#"{"currentContext":"server"}"#;
        std::fs::write(home.join(".docker/config.json"), config).unwrap();
        assert_eq!(names(&here), [of("Colima", false), of("server", true)]);
        here.docker_host = Some("tcp://10.0.0.1:5".into());
        let all = names(&here);
        assert_eq!(all[2], of("tcp://10.0.0.1:5", true));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
