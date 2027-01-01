//! Apple’s `container`, which has a small virtual machine for each container. It has no API but its command line, which can answer in
//! JSON. See <https://github.com/apple/container>. The names in there changed with version 1.0, so both are read here.

use std::collections::HashMap;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use byo::pty::Size;
use byo_kit::programs::{self, Done};
use byo_kit::tr;
use serde_json::Value;

use crate::backend::{
    Backend, Can, Change, Error, Output, PATIENCE, Progress, Result, SHELL, Shell, Stop, Tell,
};
use crate::form::New;
use crate::model::{
    Container, Details, Image, Info, Mount, Network, Port, Sample, Sizes, State, Volume, time,
};
use crate::pty::{self, Program, Pty};
use crate::{docker, tool};

const SHORT: Duration = Duration::from_secs(20);

/// Downloads and the first start of something take their time.
const LONG: Duration = Duration::from_secs(3600);

/// Swift counts seconds from the start of 2001, unless it is told to write a date.
const START_OF_2001: i64 = 978_307_200;

/// A label of volumes that nobody gave a name
const ANONYMOUS: &str = "com.apple.container.resource.anonymous";

pub struct Apple {
    program: PathBuf,
}

fn text(value: &Value, name: &str) -> String {
    value[name].as_str().unwrap_or_default().to_owned()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[][..], Vec::as_slice)
}

fn date(value: &Value) -> i64 {
    match (value.as_f64(), value.as_str()) {
        (Some(seconds), _) => seconds as i64 + START_OF_2001,
        (_, Some(date)) => time(date),
        _ => 0,
    }
}

/// What `status` of a container was before, or what is in it now
fn state(value: &Value) -> State {
    let status = &value["status"];
    let name = status.as_str().or(status["state"].as_str());
    State::parse(name.unwrap_or_default())
}

fn networks(value: &Value) -> Vec<(String, String)> {
    let new = list(&value["status"]["networks"]);
    let all = if new.is_empty() {
        list(&value["networks"])
    } else {
        new
    };
    let address = |n: &Value| {
        let address = n["ipv4Address"].as_str().or(n["address"].as_str());
        let address = address.unwrap_or_default();
        // Without how large the network is
        address.split('/').next().unwrap_or_default().to_owned()
    };
    all.iter()
        .map(|n| (text(n, "network"), address(n)))
        .collect()
}

fn mount(value: &Value) -> Mount {
    // An `enum` of Swift is an object with one field.
    let volume = &value["type"]["volume"];
    let name = text(volume, "name");
    let kind = if volume.is_object() {
        "volume"
    } else if value["type"]["tmpfs"].is_object() {
        "tmpfs"
    } else {
        "bind"
    };
    let options = list(&value["options"]).iter();
    Mount {
        kind: kind.to_owned(),
        name,
        source: text(value, "source"),
        target: text(value, "destination"),
        is_read_only: options.filter_map(Value::as_str).any(|o| o == "ro"),
        is_anonymous: false,
    }
}

fn ports(value: &Value) -> Vec<Port> {
    let number = |value: &Value| value.as_u64().and_then(|p| u16::try_from(p).ok());
    let mut all = Vec::new();
    for port in list(value) {
        let (Some(outside), Some(inside)) =
            (number(&port["hostPort"]), number(&port["containerPort"]))
        else {
            continue;
        };
        for i in 0..number(&port["count"]).unwrap_or(1).min(100) {
            all.push(Port {
                outside: Some(outside.saturating_add(i)),
                inside: inside.saturating_add(i),
                protocol: text(port, "proto"),
                address: text(port, "hostAddress"),
            });
        }
    }
    all
}

fn container(value: &Value) -> Container {
    let config = &value["configuration"];
    let id = text(config, "id");
    let image = &config["image"];
    Container {
        name: id.clone(),
        id,
        image: text(image, "reference"),
        image_id: text(&image["descriptor"], "digest"),
        state: state(value),
        status: String::new(),
        created: date(&config["creationDate"]),
        ports: ports(&config["publishedPorts"]),
        mounts: list(&config["mounts"]).iter().map(mount).collect(),
        networks: networks(value).into_iter().map(|(name, _)| name).collect(),
        compose: None,
    }
}

fn details(value: &Value) -> Details {
    let config = &value["configuration"];
    let process = &config["initProcess"];
    let words = |value: &Value| -> Vec<String> {
        let words = list(value).iter().filter_map(Value::as_str);
        words.map(str::to_owned).collect()
    };
    let mut command = vec![text(process, "executable")];
    command.extend(words(&process["arguments"]));
    let variables = words(&process["environment"]).into_iter().map(|line| {
        let (name, value) = line.split_once('=').unwrap_or((&line, ""));
        (name.to_owned(), value.to_owned())
    });
    let started = match &value["status"]["startedDate"] {
        Value::Null => &value["startedDate"],
        date => date,
    };
    let user = &process["user"];
    let user = match user["raw"]["userString"].as_str() {
        Some(name) => name.to_owned(),
        None => user["id"]["uid"]
            .as_u64()
            .map_or(String::new(), |id| id.to_string()),
    };
    Details {
        id: text(config, "id"),
        command: docker::words_of(&command),
        folder: text(process, "workingDirectory"),
        user,
        started: date(started),
        most_memory: config["resources"]["memoryInBytes"].as_u64().unwrap_or(0),
        processors: config["resources"]["cpus"].as_f64().unwrap_or(0.0),
        variables: variables.collect(),
        mounts: list(&config["mounts"]).iter().map(mount).collect(),
        networks: networks(value),
        ..Details::default()
    }
}

fn image(value: &Value) -> Option<Image> {
    let config = &value["configuration"];
    let name = [&config["name"], &value["name"], &value["reference"]];
    let name = name.iter().find_map(|n| n.as_str())?.to_owned();
    let digests = [
        &config["descriptor"]["digest"],
        &value["index"]["digest"],
        &value["descriptor"]["digest"],
    ];
    let id = digests.iter().find_map(|d| d.as_str()).unwrap_or(&name);
    // It can be there for several kinds of processors. The one of this computer counts.
    let own = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        _ => "amd64",
    };
    let variants = list(&value["variants"]);
    let is_own = |v: &&Value| v["platform"]["architecture"].as_str() == Some(own);
    let variant = variants.iter().find(is_own).or(variants.first());
    let created = match date(&config["creationDate"]) {
        0 => variant.map_or(0, |v| date(&v["config"]["created"])),
        date => date,
    };
    Some(Image {
        id: id.to_owned(),
        size: variant.and_then(|v| v["size"].as_u64()).unwrap_or(0),
        created,
        names: vec![name],
    })
}

fn volume(value: &Value) -> Volume {
    // Newer versions have it in another object, as with everything else.
    let config = match &value["configuration"] {
        Value::Null => value,
        config => config,
    };
    let created = match date(&config["creationDate"]) {
        0 => date(&config["createdAt"]),
        date => date,
    };
    Volume {
        name: text(config, "name"),
        driver: text(config, "driver"),
        created,
        place: text(config, "source"),
        is_anonymous: !config["labels"][ANONYMOUS].is_null(),
        // `sizeInBytes` is only how large it may get.
        size: None,
    }
}

fn network(value: &Value) -> Network {
    let config = match (&value["configuration"], &value["config"]) {
        (Value::Null, Value::Null) => value,
        (Value::Null, config) | (config, _) => config,
    };
    let id = ["name", "id"].iter().find_map(|n| config[*n].as_str());
    let id = id.or(value["id"].as_str()).unwrap_or_default().to_owned();
    let subnets = [
        &value["status"]["ipv4Subnet"],
        &value["status"]["address"],
        &config["ipv4Subnet"],
    ];
    let subnet = subnets.iter().find_map(|s| s.as_str()).unwrap_or_default();
    let mode = text(config, "mode");
    Network {
        subnet: subnet.to_owned(),
        is_internal: mode == "hostOnly",
        driver: mode,
        is_own: id == "default",
        name: id.clone(),
        id,
        project: String::new(),
    }
}

fn samples(value: &Value, at: Instant) -> HashMap<String, Sample> {
    let one = |value: &Value| {
        let sample = Sample {
            at,
            busy: value["cpuUsageUsec"].as_u64()?.saturating_mul(1000),
            memory: value["memoryUsageBytes"].as_u64()?,
        };
        Some((text(value, "id"), sample))
    };
    list(value).iter().filter_map(one).collect()
}

/// What starts a new container. All that someone has entered was checked before.
fn run_words(new: &New) -> Vec<String> {
    let mut words = vec!["run".to_owned(), "--detach".to_owned()];
    let mut option = |name: &str, value: String| words.extend([name.to_owned(), value]);
    if !new.name.is_empty() {
        option("--name", new.name.clone());
    }
    for port in &new.ports {
        let address = match port.address.contains(':') {
            true => format!("[{}]", port.address),
            false => port.address.clone(),
        };
        let (outside, inside) = (port.outside, port.inside);
        let value = format!("{address}:{outside}:{inside}/{}", port.protocol);
        option("--publish", value);
    }
    for (source, target, is_read_only) in &new.mounts {
        let end = if *is_read_only { ":ro" } else { "" };
        option("--volume", format!("{source}:{target}{end}"));
    }
    for variable in &new.variables {
        option("--env", variable.clone());
    }
    // All after the image is for the program in it.
    words.push(new.image.clone());
    words.extend(new.command.iter().cloned());
    words
}

impl Apple {
    pub fn new(program: PathBuf) -> Self {
        Self { program }
    }

    fn command<S: AsRef<std::ffi::OsStr>>(&self, words: &[S]) -> Command {
        let mut command = Command::new(&self.program);
        command.args(words);
        command
    }

    fn call<S: AsRef<std::ffi::OsStr>>(&self, words: &[S], patience: Duration) -> Result<Vec<u8>> {
        let done = programs::run(&mut self.command(words), patience)?;
        match done.is_right() {
            true => Ok(done.output),
            false if is_off(&done.errors) => Err(Error::Gone),
            false => Err(Error::new(tool::problem(&done))),
        }
    }

    fn ask(&self, words: &[&str]) -> Result<Value> {
        let output = self.call(words, SHORT)?;
        serde_json::from_slice(&output)
            .map_err(|_| Error::new(tr!("The response of “container” couldn’t be read.")))
    }

    fn tell(&self, words: &[&str]) -> Result<()> {
        self.call(words, PATIENCE).map(drop)
    }
}

/// Whether its service isn't there, from what the program says about that
fn is_off(errors: &str) -> bool {
    [
        "container system start",
        "XPC connection error",
        "apiserver is not running",
    ]
    .iter()
    .any(|part| errors.contains(part))
}

impl Backend for Apple {
    fn can(&self) -> Can {
        Can::NOTHING
    }

    fn info(&self) -> Result<Info> {
        let version = self.call(&["--version"], SHORT)?;
        let version = String::from_utf8_lossy(&version);
        // Such as `container CLI version 1.0.0 (build: release, commit: ee848e3)`
        let version = version
            .split_whitespace()
            .find(|w| w.starts_with(|c: char| c.is_ascii_digit()));
        Ok(Info {
            version: version.unwrap_or_default().to_owned(),
            system: tr!("macOS, one virtual machine for each container").to_owned(),
            ..Info::default()
        })
    }

    fn containers(&self) -> Result<Vec<Container>> {
        let all = self.ask(&["list", "--all", "--format", "json"])?;
        Ok(list(&all).iter().map(container).collect())
    }

    fn images(&self) -> Result<Vec<Image>> {
        let all = self.ask(&["image", "list", "--format", "json"])?;
        Ok(list(&all).iter().filter_map(image).collect())
    }

    fn volumes(&self) -> Result<Vec<Volume>> {
        let all = self.ask(&["volume", "list", "--format", "json"])?;
        Ok(list(&all).iter().map(volume).collect())
    }

    fn networks(&self) -> Result<Vec<Network>> {
        // There are none before macOS 26.
        match self.ask(&["network", "list", "--format", "json"]) {
            Ok(all) => Ok(list(&all).iter().map(network).collect()),
            Err(Error::Refused(why)) => {
                tracing::debug!("no networks: {why}");
                Ok(Vec::new())
            }
            Err(e) => Err(e),
        }
    }

    fn sizes(&self) -> Result<Sizes> {
        Ok(Sizes::default())
    }

    fn details(&self, id: &str) -> Result<Details> {
        let all = self.ask(&["inspect", "--", id])?;
        match list(&all) {
            [one, ..] => Ok(details(one)),
            [] => Err(Error::new(tr!("This container doesn’t exist anymore."))),
        }
    }

    fn samples(&self, ids: &[String]) -> HashMap<String, Sample> {
        if ids.is_empty() {
            return HashMap::new();
        }
        let mut words = vec!["stats", "--no-stream", "--format", "json", "--"];
        words.extend(ids.iter().map(String::as_str));
        match self.ask(&words) {
            Ok(all) => samples(&all, Instant::now()),
            Err(_) => HashMap::new(),
        }
    }

    fn change(&self, id: &str, change: Change) -> Result<()> {
        match change {
            Change::Start => self.tell(&["start", "--", id]),
            Change::Stop => self.tell(&["stop", "--", id]),
            Change::Restart => {
                self.tell(&["stop", "--", id])?;
                self.tell(&["start", "--", id])
            }
            Change::Kill => self.tell(&["kill", "--", id]),
            Change::Delete { .. } => self.tell(&["delete", "--force", "--", id]),
            Change::Pause | Change::Resume => {
                Err(Error::new(tr!("This engine can’t pause containers.")))
            }
        }
    }

    fn delete_image(&self, image: &Image) -> Result<()> {
        let mut names = image.names.iter();
        names.try_for_each(|name| self.tell(&["image", "delete", "--", name]))
    }

    fn create_volume(&self, name: &str) -> Result<()> {
        self.tell(&["volume", "create", "--", name])
    }

    fn delete_volume(&self, name: &str) -> Result<()> {
        self.tell(&["volume", "delete", "--", name])
    }

    fn create_network(&self, name: &str) -> Result<()> {
        self.tell(&["network", "create", "--", name])
    }

    fn delete_network(&self, id: &str) -> Result<()> {
        self.tell(&["network", "delete", "--", id])
    }

    fn delete_cache(&self) -> Result<()> {
        Ok(())
    }

    fn run(&self, new: &New) -> Result<()> {
        self.call(&run_words(new), LONG).map(drop)
    }

    fn exposed(&self, _: &str) -> Vec<String> {
        Vec::new()
    }

    /// How far it is, it only says to people.
    fn pull(&self, name: &str, _: &mut dyn FnMut(Progress), stop: &Stop) -> Result<()> {
        let mut child = self
            .command(&["image", "pull", "--", name])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut errors = String::new();
        let said = child.stderr.take();
        let alive = Alive::new(child.id(), stop);
        if let Some(said) = said {
            // The rest of what isn't text doesn't matter.
            let mut data = Vec::new();
            said.take(1 << 20).read_to_end(&mut data)?;
            errors = String::from_utf8_lossy(&data).into_owned();
        }
        let status = alive.wait(&mut child)?;
        if stop.is_over() {
            return Err(Error::Stopped);
        }
        let done = Done {
            code: status.code(),
            output: Vec::new(),
            errors,
        };
        match done.is_right() {
            true => Ok(()),
            false => Err(Error::new(tool::problem(&done))),
        }
    }

    fn logs(&self, id: &str, lines: usize, _: bool, stop: &Stop) -> Result<Box<dyn Read + Send>> {
        let (ours, theirs) = io::pipe()?;
        let count = lines.to_string();
        let mut child = self
            .command(&["logs", "--follow", "-n", &count, "--", id])
            .stdin(Stdio::null())
            .stderr(theirs.try_clone()?)
            .stdout(theirs)
            .spawn()?;
        let alive = Alive::new(child.id(), stop);
        // Someone has to hear that it has ended.
        std::thread::spawn(move || alive.wait(&mut child));
        Ok(Box::new(ours))
    }

    fn shell(&self, id: &str, size: Size, tell: Tell) -> Result<Box<dyn Shell>> {
        let start = [
            "exec",
            "--interactive",
            "--tty",
            "--env",
            "TERM=xterm-256color",
            id,
        ];
        let mut command = vec![self.program.to_string_lossy().into_owned()];
        command.extend(start.iter().chain(&SHELL).map(|w| (*w).to_owned()));
        let program = Program {
            command,
            ..Program::default()
        };
        let tell = Arc::new(tell);
        let pty = Pty::start(&program, size, move |output| match output {
            pty::Output::Data(data) => tell(Output::Data(data)),
            pty::Output::Ended(status) => {
                let is_missing = status.is_some_and(|s| matches!(s.code(), Some(126 | 127)));
                let why = is_missing.then(|| tr!("This container has no shell.").to_owned());
                tell(Output::Ended(why))
            }
        })?;
        Ok(Box::new(pty))
    }
}

impl Shell for Pty {
    fn write(&self, data: Vec<u8>) {
        Pty::write(self, data);
    }

    fn resize(&self, size: Size) {
        Pty::resize(self, size);
    }

    fn shown(&self, count: usize) {
        self.arrived(count);
    }
}

/// The ID of a program that we have started, until it has ended, as others can get the same one after that
#[derive(Clone)]
struct Alive(Arc<Mutex<Option<u32>>>);

impl Alive {
    /// End it if someone wants to stop what it does.
    fn new(process: u32, stop: &Stop) -> Self {
        let own = Self(Arc::new(Mutex::new(Some(process))));
        let alive = own.clone();
        stop.with(move || {
            let process = *alive.0.lock().expect("nobody panics with it");
            if let Some(process) = process {
                // SAFETY: It only sends a signal, to a program that we have started.
                unsafe { libc::kill(process as i32, libc::SIGTERM) };
            }
        });
        own
    }

    fn wait(&self, child: &mut Child) -> io::Result<ExitStatus> {
        let status = child.wait();
        *self.0.lock().expect("nobody panics with it") = None;
        status
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::form::Published;
    use serde_json::json;

    /// As version 1.0 and later say it
    fn new() -> Value {
        json!({
            "id": "web",
            "configuration": {
                "id": "web",
                "image": { "reference": "docker.io/library/nginx:latest", "descriptor": { "digest": "sha256:ab" } },
                "publishedPorts": [
                    { "hostAddress": "127.0.0.1", "hostPort": 8080, "containerPort": 80, "proto": "tcp", "count": 2 },
                ],
                "mounts": [
                    { "type": { "volume": { "name": "data", "format": "ext4" } }, "source": "/v", "destination": "/data", "options": ["ro"] },
                    { "type": { "virtiofs": {} }, "source": "/Users/ana", "destination": "/home", "options": [] },
                ],
                "initProcess": {
                    "executable": "nginx", "arguments": ["-x"], "environment": ["A=1"],
                    "workingDirectory": "/", "user": { "id": { "uid": 0, "gid": 0 } },
                },
                "resources": { "cpus": 4, "memoryInBytes": 1_073_741_824 },
                "creationDate": "2026-01-01T00:00:00Z",
            },
            "status": {
                "state": "running",
                "networks": [{ "network": "default", "ipv4Address": "192.168.64.3/24" }],
                "startedDate": "2026-01-01T00:00:01Z",
            },
        })
    }

    #[test]
    fn containers() {
        let one = container(&new());
        assert_eq!((&*one.name, one.state), ("web", State::Running));
        let ports: Vec<_> = one.ports.iter().map(Port::label).collect();
        assert_eq!(ports, ["8080:80", "8081:81"]);
        assert_eq!(
            (&*one.mounts[0].name, one.mounts[0].is_read_only),
            ("data", true)
        );
        assert_eq!(one.mounts[1].kind, "bind");
        assert_eq!(one.networks, ["default"]);
        let one = details(&new());
        assert_eq!((&*one.command, &*one.user), ("nginx -x", "0"));
        assert_eq!(one.networks, [("default".into(), "192.168.64.3".into())]);
        assert_eq!(one.started, 1_767_225_601);

        let old = json!({
            "status": "stopped", "networks": [{ "network": "x", "address": "10.0.0.2/24" }],
            "configuration": { "id": "old", "image": { "reference": "a:1" } },
        });
        let one = container(&old);
        assert_eq!(
            (one.state, &one.networks[..]),
            (State::Stopped, &["x".to_owned()][..])
        );
    }

    #[test]
    fn everything_else() {
        let new = json!({
            "id": "ab", "configuration": { "name": "a:1", "creationDate": "2026-01-01T00:00:00Z",
                "descriptor": { "digest": "sha256:ab", "size": 9 } },
            "variants": [{ "platform": { "os": "linux", "architecture": "other" }, "size": 70 }],
        });
        let one = image(&new).unwrap();
        assert_eq!(
            (&*one.id, one.size, &one.names[..]),
            ("sha256:ab", 70, &["a:1".to_owned()][..])
        );
        let old = json!({ "reference": "a:1", "descriptor": { "digest": "sha256:ab" } });
        assert_eq!(image(&old).unwrap().id, "sha256:ab");
        let one = volume(&json!({ "name": "v", "createdAt": 0.0, "labels": { ANONYMOUS: "" } }));
        assert_eq!((one.is_anonymous, one.created), (true, START_OF_2001));
        let one = network(&json!({
            "id": "default", "configuration": { "name": "default", "mode": "nat" },
            "status": { "ipv4Subnet": "192.168.64.0/24" },
        }));
        assert_eq!((one.is_own, &*one.subnet), (true, "192.168.64.0/24"));
        let old = json!({ "id": "x", "config": { "id": "x", "mode": "nat" }, "state": "running" });
        assert_eq!(network(&old).name, "x");
        let all = json!([{ "id": "web", "cpuUsageUsec": 5, "memoryUsageBytes": 7 }]);
        let all = samples(&all, Instant::now());
        assert_eq!((all["web"].busy, all["web"].memory), (5000, 7));
        assert!(is_off(
            "Error: interrupted: \"XPC connection error: Connection invalid\""
        ));
    }

    #[test]
    fn a_new_one() {
        let new = New {
            image: "nginx:latest".into(),
            name: "web".into(),
            ports: vec![Published {
                address: "127.0.0.1".into(),
                outside: 8080,
                inside: 80,
                protocol: "tcp".into(),
            }],
            variables: vec!["A=b c".into()],
            command: vec!["--help".into()],
            ..New::default()
        };
        let expected = [
            "run",
            "--detach",
            "--name",
            "web",
            "--publish",
            "127.0.0.1:8080:80/tcp",
            "--env",
            "A=b c",
            "nginx:latest",
            "--help",
        ];
        assert_eq!(run_words(&new), expected);
    }
}
