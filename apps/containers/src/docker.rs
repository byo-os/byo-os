//! Docker, and everything that speaks its API, such as Podman. See <https://docs.docker.com/reference/api/engine/>.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use byo::pty::Size;
use byo_kit::page::cut;
use byo_kit::tr;
use byo_kit::uri::encode_part as encode;
use serde_json::{Map, Value, json};

use crate::backend::{
    Backend, Can, Change, Error, Flow, Output, PATIENCE, Progress, Result, SHELL, Shell, Stop, Tell,
};
use crate::form::New;
use crate::http::{Address, Answer, Request, Socket};
use crate::link::Link;
use crate::model::{
    Compose, Container, Details, Image, Info, Mount, Network, Port, Sample, Sizes, State, Volume,
    is_random, shown, tidy, time,
};

/// The newest version of the API that all here is written for. Engines also understand older ones.
const NEWEST: (u32, u32) = (1, 44);

/// For what needs no work
const SHORT: Duration = Duration::from_secs(20);

/// How large everything is takes a while.
const LONG: Duration = Duration::from_secs(600);

/// So many are asked at the same time how much they use.
const AT_ONCE: usize = 8;

/// A line that says how far a download is isn't longer than that.
const LINE: u64 = 1 << 20;

#[derive(Clone)]
pub struct Docker(Arc<Engine>);

struct Engine {
    link: Link,
    /// What comes before all paths, such as `/v1.44`, once it is known
    version: Mutex<Option<String>>,
}

// -- What is in the answers ------------------------------------------------------

fn text(value: &Value, name: &str) -> String {
    value[name].as_str().unwrap_or_default().to_owned()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[][..], Vec::as_slice)
}

fn fields(value: &Value) -> impl Iterator<Item = (&String, &Value)> {
    value.as_object().into_iter().flatten()
}

fn labels(value: &Value) -> HashMap<String, String> {
    let all = fields(value).filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())));
    all.collect()
}

fn mount(value: &Value) -> Mount {
    let kind = text(value, "Type");
    let name = text(value, "Name");
    Mount {
        is_anonymous: kind == "volume" && is_random(&name),
        kind,
        name,
        source: text(value, "Source"),
        target: text(value, "Destination"),
        is_read_only: value["RW"].as_bool() == Some(false),
    }
}

fn port(value: &Value) -> Option<Port> {
    let number = |name: &str| value[name].as_u64().and_then(|p| u16::try_from(p).ok());
    Some(Port {
        outside: number("PublicPort").filter(|p| *p > 0),
        inside: number("PrivatePort")?,
        protocol: text(value, "Type"),
        address: text(value, "IP"),
    })
}

fn container(value: &Value) -> Container {
    let id = text(value, "Id");
    let name = list(&value["Names"]).first().and_then(Value::as_str);
    let name = name.unwrap_or(&id).trim_start_matches('/').to_owned();
    Container {
        id,
        name,
        image: text(value, "Image"),
        image_id: text(value, "ImageID"),
        state: State::parse(value["State"].as_str().unwrap_or_default()),
        status: text(value, "Status"),
        created: value["Created"].as_i64().unwrap_or(0),
        ports: tidy(list(&value["Ports"]).iter().filter_map(port).collect()),
        mounts: list(&value["Mounts"]).iter().map(mount).collect(),
        networks: fields(&value["NetworkSettings"]["Networks"])
            .map(|(name, _)| name.clone())
            .collect(),
        compose: Compose::of(&labels(&value["Labels"])),
    }
}

fn image(value: &Value) -> Image {
    let names = list(&value["RepoTags"]).iter().filter_map(Value::as_str);
    Image {
        id: text(value, "Id"),
        names: names
            .filter(|n| !n.contains("<none>"))
            .map(str::to_owned)
            .collect(),
        size: value["Size"].as_u64().unwrap_or(0),
        created: value["Created"].as_i64().unwrap_or(0),
    }
}

fn volume(value: &Value) -> Volume {
    let name = text(value, "Name");
    let labels = &value["Labels"];
    Volume {
        is_anonymous: is_random(&name) || !labels["com.docker.volume.anonymous"].is_null(),
        name,
        driver: text(value, "Driver"),
        created: time(&text(value, "CreatedAt")),
        place: text(value, "Mountpoint"),
        size: value["UsageData"]["Size"].as_u64(),
    }
}

fn network(value: &Value) -> Network {
    let name = text(value, "Name");
    let subnets = list(&value["IPAM"]["Config"]).iter();
    let subnets: Vec<&str> = subnets.filter_map(|c| c["Subnet"].as_str()).collect();
    let is_own = matches!(&*name, "bridge" | "host" | "none" | "podman")
        || value["Ingress"].as_bool() == Some(true);
    Network {
        id: text(value, "Id"),
        name,
        driver: text(value, "Driver"),
        subnet: subnets.join(", "),
        is_internal: value["Internal"].as_bool() == Some(true),
        is_own,
        project: value["Labels"]["com.docker.compose.project"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    }
}

fn details(value: &Value) -> Details {
    let words = |value: &Value| -> Vec<String> {
        let words = list(value).iter().filter_map(Value::as_str);
        words.map(str::to_owned).collect()
    };
    let (config, host, state) = (&value["Config"], &value["HostConfig"], &value["State"]);
    let mut command = vec![text(value, "Path")];
    command.extend(words(&value["Args"]));
    let variables = words(&config["Env"]).into_iter().map(|line| {
        let (name, value) = line.split_once('=').unwrap_or((&line, ""));
        (name.to_owned(), value.to_owned())
    });
    let networks = fields(&value["NetworkSettings"]["Networks"]);
    let has_ended = !State::parse(state["Status"].as_str().unwrap_or_default()).is_up();
    let mut error = text(state, "Error");
    if error.is_empty() && has_ended && state["OOMKilled"].as_bool() == Some(true) {
        error = tr!("Ended because it ran out of memory").to_owned();
    }
    Details {
        id: text(value, "Id"),
        command: words_of(&command),
        folder: text(config, "WorkingDir"),
        user: text(config, "User"),
        started: time(&text(state, "StartedAt")),
        ended: match has_ended {
            true => time(&text(state, "FinishedAt")),
            false => 0,
        },
        code: state["ExitCode"].as_i64().filter(|_| has_ended),
        error,
        restarts: value["RestartCount"].as_u64().unwrap_or(0),
        restart: text(&host["RestartPolicy"], "Name"),
        most_memory: host["Memory"].as_u64().unwrap_or(0),
        processors: host["NanoCpus"].as_f64().unwrap_or(0.0) / 1e9,
        is_privileged: host["Privileged"].as_bool() == Some(true),
        variables: variables.collect(),
        mounts: list(&value["Mounts"]).iter().map(mount).collect(),
        networks: networks
            .map(|(name, n)| (name.clone(), text(n, "IPAddress")))
            .collect(),
    }
}

/// A command as someone could type it
pub fn words_of(words: &[String]) -> String {
    let words = words.iter().filter(|w| !w.is_empty()).map(String::as_str);
    shlex::try_join(words).unwrap_or_default()
}

fn sample(value: &Value, at: Instant) -> Option<Sample> {
    let memory = &value["memory_stats"];
    let used = memory["usage"].as_u64()?;
    // Files that are only kept in case someone needs them again don't count, as with `docker stats`.
    let files = ["total_inactive_file", "inactive_file"];
    let files = files
        .iter()
        .find_map(|name| memory["stats"][*name].as_u64());
    Some(Sample {
        at,
        busy: value["cpu_stats"]["cpu_usage"]["total_usage"].as_u64()?,
        memory: used.saturating_sub(files.unwrap_or(0)),
    })
}

fn sizes(value: &Value) -> Sizes {
    let of = |list_of: &str, id: &str, size: fn(&Value) -> Option<u64>| -> HashMap<String, u64> {
        let all = list(&value[list_of]).iter();
        all.filter_map(|v| Some((text(v, id), size(v)?))).collect()
    };
    let cache = list(&value["BuildCache"]).iter();
    let cache = cache.filter(|c| {
        let is = |name: &str| c[name].as_bool() == Some(true);
        !is("InUse") && !is("Shared")
    });
    Sizes {
        containers: of("Containers", "Id", |v| v["SizeRw"].as_u64()),
        images: of("Images", "Id", |v| {
            let shared = v["SharedSize"].as_u64().unwrap_or(0);
            Some(v["Size"].as_u64()?.saturating_sub(shared))
        }),
        // It is -1 if nobody knows.
        volumes: of("Volumes", "Name", |v| v["UsageData"]["Size"].as_u64()),
        cache: cache.filter_map(|c| c["Size"].as_u64()).sum(),
    }
}

/// The body of a request for a new container
fn body_of(new: &New) -> Value {
    let mut exposed = Map::new();
    let mut bindings = Map::new();
    for port in &new.ports {
        let name = format!("{}/{}", port.inside, port.protocol);
        exposed.insert(name.clone(), json!({}));
        let binding = json!({ "HostIp": port.address, "HostPort": port.outside.to_string() });
        let all = bindings.entry(name).or_insert_with(|| json!([]));
        if let Value::Array(all) = all {
            all.push(binding);
        }
    }
    let mounts = new.mounts.iter().map(|(source, target, is_read_only)| {
        let end = if *is_read_only { ":ro" } else { "" };
        format!("{source}:{target}{end}")
    });
    let mounts: Vec<_> = mounts.collect();
    let mut body = json!({
        "Image": new.image,
        "Env": new.variables,
        "ExposedPorts": exposed,
        "HostConfig": {
            "PortBindings": bindings,
            "Binds": mounts,
            "RestartPolicy": { "Name": new.restart },
        },
    });
    if !new.command.is_empty() {
        body["Cmd"] = json!(new.command);
    }
    body
}

/// What an engine says is wrong
fn problem(status: u16, body: &[u8]) -> Error {
    let value: Value = serde_json::from_slice(body).unwrap_or_default();
    let message = value["message"].as_str().or(value["cause"].as_str());
    let message = match message {
        Some(message) => message.trim().to_owned(),
        None => String::from_utf8_lossy(body).trim().to_owned(),
    };
    match &*message {
        "" => Error::new(tr!("The engine returned error {status}.", status)),
        message => Error::new(cut(&shown(message), 400)),
    }
}

/// The part of a path that is the name of an image, in which slashes stay as they are
fn in_path(image: &str) -> String {
    let encoded = encode(image);
    encoded
        .replace("%2F", "/")
        .replace("%3A", ":")
        .replace("%40", "@")
}

/// The name, and the tag or checksum
fn split_tag(image: &str) -> (&str, &str) {
    if let Some((name, sum)) = image.split_once('@') {
        return (name, sum);
    }
    let start = image.rfind('/').map_or(0, |i| i + 1);
    match image[start..].find(':') {
        Some(at) => (&image[..start + at], &image[start + at + 1..]),
        None => (image, "latest"),
    }
}

/// Of `1.44` and such
fn numbers(version: &str) -> Option<(u32, u32)> {
    let (a, b) = version.split_once('.')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

/// How far all layers of an image are
#[derive(Default)]
struct Layers(HashMap<String, Progress>);

impl Layers {
    /// Read one line. Returns how far all of it is, if that is something new.
    fn read(&mut self, line: &[u8]) -> Result<Option<Progress>> {
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            return Ok(None);
        };
        let error = value["error"].as_str();
        if let Some(why) = error.or_else(|| value["errorDetail"]["message"].as_str()) {
            return Err(Error::new(cut(&shown(why.trim()), 400)));
        }
        let id = text(&value, "id");
        match value["status"].as_str().unwrap_or_default() {
            "Downloading" => {
                let of = |name: &str| value["progressDetail"][name].as_u64().unwrap_or(0);
                let (done, all) = (of("current"), of("total"));
                self.0.insert(
                    id,
                    Progress {
                        done,
                        all: all.max(done),
                    },
                );
            }
            "Download complete" | "Pull complete" => {
                if let Some(layer) = self.0.get_mut(&id) {
                    layer.done = layer.all;
                }
            }
            _ => return Ok(None),
        }
        let sum = |f: fn(&Progress) -> u64| self.0.values().map(f).sum::<u64>();
        Ok(Some(Progress {
            done: sum(|l| l.done),
            all: sum(|l| l.all),
        }))
    }
}

/// What a container without a terminal writes comes in frames: which output it is, how long, and then that much.
struct Frames<R> {
    from: R,
    left: usize,
}

impl<R: Read> Read for Frames<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.left == 0 {
            let mut head = [0; 8];
            // It ends between two of them.
            if self.from.read(&mut head[..1])? == 0 {
                return Ok(0);
            }
            self.from.read_exact(&mut head[1..])?;
            let size = [head[4], head[5], head[6], head[7]];
            self.left = u32::from_be_bytes(size) as usize;
        }
        let most = self.left.min(buffer.len());
        let count = self.from.read(&mut buffer[..most])?;
        if count == 0 && most > 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.left -= count;
        Ok(count)
    }
}

// -- Asking ------------------------------------------------------------------------

impl Docker {
    pub fn new(link: Link) -> Self {
        Self(Arc::new(Engine {
            link,
            version: Mutex::new(None),
        }))
    }

    /// The version of the API that both know
    fn version(&self, address: &Address) -> Result<String> {
        let mut known = self.0.version.lock().expect("nobody panics with it");
        if let Some(version) = &*known {
            return Ok(version.clone());
        }
        let answer = Request::new("GET", "/version").send(address, SHORT, false)?;
        let status = answer.status;
        let body = answer.body.all()?;
        if status >= 400 {
            return Err(problem(status, &body));
        }
        let value: Value = serde_json::from_slice(&body)
            .map_err(|_| Error::new(tr!("This socket doesn’t belong to a container engine.")))?;
        let of = |name: &str| value[name].as_str().and_then(numbers);
        let newest = of("ApiVersion").unwrap_or(NEWEST).min(NEWEST);
        let version = newest.max(of("MinAPIVersion").unwrap_or(newest));
        let version = format!("/v{}.{}", version.0, version.1);
        *known = Some(version.clone());
        Ok(version)
    }

    fn open(&self, request: Request, patience: Duration, goes_on: bool) -> Result<Answer<Socket>> {
        let address = self.0.link.address()?;
        let request = request.below(&self.version(&address)?);
        let answer = match request.send(&address, patience, goes_on) {
            Ok(answer) => answer,
            Err(e) => {
                // It may be another one the next time.
                *self.0.version.lock().expect("nobody panics with it") = None;
                return Err(e.into());
            }
        };
        match answer.status {
            400.. => {
                let status = answer.status;
                Err(problem(status, &answer.body.all().unwrap_or_default()))
            }
            _ => Ok(answer),
        }
    }

    fn ask(&self, request: Request, patience: Duration) -> Result<Value> {
        let body = self.open(request, patience, false)?.body.all()?;
        if body.iter().all(u8::is_ascii_whitespace) {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&body)
            .map_err(|_| Error::new(tr!("The engine’s response couldn’t be read.")))
    }

    fn get(&self, path: &str) -> Result<Value> {
        self.ask(Request::new("GET", path), SHORT)
    }

    /// Something of which only matters whether it worked
    fn tell(&self, request: Request, patience: Duration) -> Result<()> {
        self.open(request, patience, false)?;
        Ok(())
    }

    fn sample(&self, id: &str) -> Option<Sample> {
        // Without `one-shot`, it waits for a second one.
        let request = Request::new("GET", format!("/containers/{}/stats", encode(id)))
            .query("stream", "false")
            .query("one-shot", "true");
        let value = self.ask(request, SHORT).ok()?;
        sample(&value, Instant::now())
    }
}

impl Backend for Docker {
    fn can(&self) -> Can {
        Can {
            pause: true,
            compose: true,
            restart_policy: true,
            times: true,
            anonymous: true,
        }
    }

    fn info(&self) -> Result<Info> {
        let version = self.get("/version")?;
        let info = self.get("/info")?;
        let system = [text(&info, "OperatingSystem"), text(&info, "Architecture")];
        let system: Vec<_> = system.into_iter().filter(|s| !s.is_empty()).collect();
        Ok(Info {
            version: text(&version, "Version"),
            system: system.join(", "),
            processors: info["NCPU"].as_u64().unwrap_or(0),
            memory: info["MemTotal"].as_u64().unwrap_or(0),
            folder: text(&info, "DockerRootDir"),
        })
    }

    fn containers(&self) -> Result<Vec<Container>> {
        let all = self.get("/containers/json?all=true")?;
        Ok(list(&all).iter().map(container).collect())
    }

    fn images(&self) -> Result<Vec<Image>> {
        let all = self.get("/images/json")?;
        Ok(list(&all).iter().map(image).collect())
    }

    fn volumes(&self) -> Result<Vec<Volume>> {
        let all = self.get("/volumes")?;
        Ok(list(&all["Volumes"]).iter().map(volume).collect())
    }

    fn networks(&self) -> Result<Vec<Network>> {
        let all = self.get("/networks")?;
        Ok(list(&all).iter().map(network).collect())
    }

    fn sizes(&self) -> Result<Sizes> {
        let all = self.ask(Request::new("GET", "/system/df"), LONG)?;
        Ok(sizes(&all))
    }

    fn details(&self, id: &str) -> Result<Details> {
        let value = self.get(&format!("/containers/{}/json", encode(id)))?;
        Ok(details(&value))
    }

    fn samples(&self, ids: &[String]) -> HashMap<String, Sample> {
        let mut all = HashMap::new();
        for some in ids.chunks(AT_ONCE) {
            let found = std::thread::scope(|scope| {
                let ask = |id: &String| {
                    let (own, id) = (self.clone(), id.clone());
                    scope.spawn(move || own.sample(&id).map(|sample| (id, sample)))
                };
                let threads: Vec<_> = some.iter().map(ask).collect();
                let found = threads.into_iter().filter_map(|t| t.join().ok().flatten());
                found.collect::<Vec<_>>()
            });
            all.extend(found);
        }
        all
    }

    fn change(&self, id: &str, change: Change) -> Result<()> {
        let path = format!("/containers/{}", encode(id));
        let name = match change {
            Change::Start => "start",
            Change::Stop => "stop",
            Change::Restart => "restart",
            Change::Pause => "pause",
            Change::Resume => "unpause",
            Change::Kill => "kill",
            Change::Delete { with_volumes } => {
                let request = Request::new("DELETE", path)
                    .query("force", "true")
                    .query("v", &with_volumes.to_string());
                return self.tell(request, PATIENCE);
            }
        };
        self.tell(Request::new("POST", format!("{path}/{name}")), PATIENCE)
    }

    fn delete_image(&self, image: &Image) -> Result<()> {
        // The last name takes the image with it.
        let own = [image.id.clone()];
        let names = match image.names.is_empty() {
            true => &own[..],
            false => &image.names,
        };
        names.iter().try_for_each(|name| {
            let path = format!("/images/{}", in_path(name));
            self.tell(Request::new("DELETE", path), PATIENCE)
        })
    }

    fn create_volume(&self, name: &str) -> Result<()> {
        let request = Request::new("POST", "/volumes/create").json(&json!({ "Name": name }));
        self.tell(request, SHORT)
    }

    fn delete_volume(&self, name: &str) -> Result<()> {
        let path = format!("/volumes/{}", encode(name));
        self.tell(Request::new("DELETE", path), PATIENCE)
    }

    fn create_network(&self, name: &str) -> Result<()> {
        let body = json!({ "Name": name, "Driver": "bridge", "CheckDuplicate": true });
        self.tell(Request::new("POST", "/networks/create").json(&body), SHORT)
    }

    fn delete_network(&self, id: &str) -> Result<()> {
        let path = format!("/networks/{}", encode(id));
        self.tell(Request::new("DELETE", path), SHORT)
    }

    fn delete_cache(&self) -> Result<()> {
        let request = Request::new("POST", "/build/prune").query("all", "true");
        self.tell(request, LONG)
    }

    fn run(&self, new: &New) -> Result<()> {
        let mut request = Request::new("POST", "/containers/create").json(&body_of(new));
        if !new.name.is_empty() {
            request = request.query("name", &new.name);
        }
        let id = text(&self.ask(request, PATIENCE)?, "Id");
        self.change(&id, Change::Start).inspect_err(|_| {
            let all = Change::Delete { with_volumes: true };
            if let Err(e) = self.change(&id, all) {
                tracing::warn!("can't delete a container that didn't start: {e}");
            }
        })
    }

    fn exposed(&self, image: &str) -> Vec<String> {
        let found = self.get(&format!("/images/{}/json", in_path(image)));
        let found = found.unwrap_or_default();
        let ports = fields(&found["Config"]["ExposedPorts"]);
        ports.map(|(name, _)| name.clone()).collect()
    }

    fn pull(&self, name: &str, tell: &mut dyn FnMut(Progress), stop: &Stop) -> Result<()> {
        let (from, tag) = split_tag(name);
        let request = Request::new("POST", "/images/create")
            .query("fromImage", from)
            .query("tag", tag);
        let answer = self.open(request, LONG, true)?;
        let socket = answer.body.socket()?;
        stop.with(move || socket.end());
        let mut layers = Layers::default();
        let mut lines = BufReader::new(answer.body);
        loop {
            let mut line = Vec::new();
            let read = lines.by_ref().take(LINE).read_until(b'\n', &mut line);
            if stop.is_over() {
                return Err(Error::Stopped);
            }
            if read? == 0 {
                return Ok(());
            }
            if let Some(progress) = layers.read(&line)? {
                tell(progress);
            }
        }
    }

    fn logs(
        &self,
        id: &str,
        lines: usize,
        with_times: bool,
        stop: &Stop,
    ) -> Result<Box<dyn Read + Send>> {
        let path = format!("/containers/{}", encode(id));
        let has_terminal = self.get(&format!("{path}/json"))?["Config"]["Tty"].as_bool();
        let request = Request::new("GET", format!("{path}/logs"))
            .query("stdout", "true")
            .query("stderr", "true")
            .query("follow", "true")
            .query("tail", &lines.to_string())
            .query("timestamps", &with_times.to_string());
        let answer = self.open(request, SHORT, true)?;
        let socket = answer.body.socket()?;
        stop.with(move || socket.end());
        Ok(match has_terminal {
            Some(true) => Box::new(answer.body),
            _ => Box::new(Frames {
                from: answer.body,
                left: 0,
            }),
        })
    }

    fn shell(&self, id: &str, size: Size, tell: Tell) -> Result<Box<dyn Shell>> {
        let body = json!({
            "AttachStdin": true,
            "AttachStdout": true,
            "AttachStderr": true,
            "Tty": true,
            "ConsoleSize": [size.rows, size.cols],
            "Env": ["TERM=xterm-256color", "COLORTERM=truecolor"],
            "Cmd": SHELL,
        });
        let request = Request::new("POST", format!("/containers/{}/exec", encode(id))).json(&body);
        let exec = encode(&text(&self.ask(request, SHORT)?, "Id"));
        let request = Request::new("POST", format!("/exec/{exec}/start"))
            .json(&json!({ "Detach": false, "Tty": true }))
            .upgrade();
        let mut answer = self.open(request, SHORT, true)?;
        let socket = answer.body.socket()?;
        let mut typed = socket.try_clone()?;
        let flow = Flow::default();

        let (own, name, used) = (self.clone(), exec.clone(), flow.clone());
        std::thread::spawn(move || {
            let mut buffer = vec![0; 48 * 1024];
            while let Ok(count @ 1..) = answer.body.read(&mut buffer) {
                used.wait_and_add(count);
                if !tell(Output::Data(buffer[..count].to_vec())) {
                    return;
                }
            }
            let end = own.get(&format!("/exec/{name}/json")).unwrap_or_default();
            // What shells return if there is no such program
            let why = matches!(end["ExitCode"].as_i64(), Some(126 | 127))
                .then(|| tr!("This container has no shell.").to_owned());
            tell(Output::Ended(why));
        });

        let (input, inputs) = mpsc::channel();
        let own = self.clone();
        std::thread::spawn(move || {
            while let Ok(what) = inputs.recv() {
                match what {
                    Typed::Data(data) => {
                        if typed.write_all(&data).is_err() {
                            break;
                        }
                    }
                    Typed::Size(size) => {
                        let request = Request::new("POST", format!("/exec/{exec}/resize"))
                            .query("h", &size.rows.to_string())
                            .query("w", &size.cols.to_string());
                        if let Err(e) = own.tell(request, SHORT) {
                            tracing::debug!("can't set the size of a terminal: {e}");
                        }
                    }
                }
            }
        });
        let shell = Exec {
            input,
            flow,
            socket,
        };
        shell.resize(size);
        Ok(Box::new(shell))
    }

    fn docker_host(&self) -> Option<String> {
        Some(match self.0.link.address().ok()? {
            Address::Unix(path) => format!("unix://{}", path.to_str()?),
            Address::Tcp(address) => format!("tcp://{address}"),
        })
    }
}

enum Typed {
    Data(Vec<u8>),
    Size(Size),
}

struct Exec {
    input: Sender<Typed>,
    flow: Flow,
    socket: Socket,
}

impl Shell for Exec {
    fn write(&self, data: Vec<u8>) {
        // It only fails if the program is gone.
        let _ = self.input.send(Typed::Data(data));
    }

    fn resize(&self, size: Size) {
        let _ = self.input.send(Typed::Size(size));
    }

    fn shown(&self, count: usize) {
        self.flow.shown(count);
    }
}

impl Drop for Exec {
    fn drop(&mut self) {
        self.socket.end();
        self.flow.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::form::Published;

    #[test]
    fn containers() {
        let value = json!({
            "Id": "8dfafdbc3a40", "Names": ["/shop-web-1"], "Image": "nginx:latest", "ImageID": "sha256:ab",
            "Created": 1_767_225_600, "State": "running", "Status": "Up 2 hours (healthy)",
            "Ports": [
                { "IP": "0.0.0.0", "PrivatePort": 80, "PublicPort": 8080, "Type": "tcp" },
                { "IP": "::", "PrivatePort": 80, "PublicPort": 8080, "Type": "tcp" },
                { "PrivatePort": 443, "Type": "tcp" },
            ],
            "Labels": { "com.docker.compose.project": "shop", "com.docker.compose.service": "web" },
            "NetworkSettings": { "Networks": { "shop_default": { "IPAddress": "172.18.0.2" } } },
            "Mounts": [
                { "Type": "volume", "Name": "a".repeat(64), "Source": "", "Destination": "/a", "RW": true },
                { "Type": "volume", "Name": "shop_data", "Source": "/x", "Destination": "/b", "RW": false },
            ],
        });
        let one = container(&value);
        assert_eq!((&*one.name, one.project()), ("shop-web-1", "shop"));
        assert_eq!(one.state, State::Running);
        let ports: Vec<_> = one.ports.iter().map(Port::label).collect();
        assert_eq!(ports, ["8080:80", "443"]);
        assert_eq!(one.networks, ["shop_default"]);
        assert_eq!(one.volumes(), (vec![&*"a".repeat(64)], vec!["shop_data"]));
        assert!(one.mounts[1].is_read_only);
        // Something that has nothing of all that
        assert_eq!(container(&json!({ "Id": "x", "Names": null })).name, "x");
    }

    #[test]
    fn one_container() {
        let value = json!({
            "Id": "8d", "Path": "nginx", "Args": ["-g", "daemon off;"], "RestartCount": 2,
            "State": { "Status": "exited", "ExitCode": 137, "OOMKilled": true, "Error": "",
                "StartedAt": "2026-01-01T00:00:00Z", "FinishedAt": "2026-01-01T00:01:00Z" },
            "Config": { "Env": ["PATH=/bin", "TOKEN=a=b", "ODD"], "WorkingDir": "/srv", "User": "" },
            "HostConfig": { "RestartPolicy": { "Name": "always" }, "Memory": 0, "NanoCpus": 1_500_000_000 },
        });
        let one = details(&value);
        assert_eq!(one.command, "nginx -g 'daemon off;'");
        assert_eq!(one.variables[1], ("TOKEN".into(), "a=b".into()));
        assert_eq!(one.variables[2], ("ODD".into(), String::new()));
        assert_eq!((one.code, one.ended - one.started), (Some(137), 60));
        assert!(one.error.contains("memory") && one.processors == 1.5);
    }

    #[test]
    fn everything_else() {
        let one = image(
            &json!({ "Id": "sha256:a", "RepoTags": ["a:1", "<none>:<none>"], "Size": 5, "Created": 1 }),
        );
        assert_eq!((one.names, one.size), (vec!["a:1".to_owned()], 5));
        assert_eq!(
            image(&json!({ "Id": "a", "RepoTags": null })).names.len(),
            0
        );
        let one = volume(&json!({ "Name": "data", "Driver": "local", "Labels": null }));
        assert!(!one.is_anonymous && one.size.is_none());
        let one = network(
            &json!({ "Name": "bridge", "Id": "b", "IPAM": { "Config": [{ "Subnet": "172.17.0.0/16" }] } }),
        );
        assert!(one.is_own && one.subnet == "172.17.0.0/16");
        let value = json!({
            "Containers": [{ "Id": "a", "SizeRw": 3 }, { "Id": "b" }],
            "Images": [{ "Id": "i", "Size": 10, "SharedSize": 4 }],
            "Volumes": [{ "Name": "v", "UsageData": { "Size": -1 } }, { "Name": "w", "UsageData": { "Size": 7 } }],
            "BuildCache": [{ "Size": 1, "InUse": true }, { "Size": 2, "InUse": false, "Shared": false }],
        });
        let sizes = sizes(&value);
        assert_eq!((sizes.containers["a"], sizes.containers.len()), (3, 1));
        assert_eq!((sizes.images["i"], sizes.volumes.len()), (6, 1));
        assert_eq!(sizes.cache, 2);
    }

    #[test]
    fn how_much_it_uses() {
        let value = json!({
            "cpu_stats": { "cpu_usage": { "total_usage": 99 } },
            "memory_stats": { "usage": 100, "stats": { "inactive_file": 30 } },
        });
        let sample = sample(&value, Instant::now()).unwrap();
        assert_eq!((sample.busy, sample.memory), (99, 70));
        // It has ended.
        assert!(super::sample(&json!({ "memory_stats": {} }), Instant::now()).is_none());
    }

    #[test]
    fn downloads() {
        let mut layers = Layers::default();
        let mut read = |line: Value| layers.read(line.to_string().as_bytes());
        assert_eq!(
            read(json!({ "status": "Pulling fs layer", "id": "a" })),
            Ok(None)
        );
        let at = |id: &str, current: u64| json!({ "status": "Downloading", "id": id, "progressDetail": { "current": current, "total": 10 } });
        read(at("a", 5)).unwrap();
        let both = Progress { done: 7, all: 20 };
        assert_eq!(read(at("b", 2)), Ok(Some(both)));
        let both = Progress { done: 12, all: 20 };
        assert_eq!(
            read(json!({ "status": "Download complete", "id": "a" })),
            Ok(Some(both))
        );
        let error = read(json!({ "error": "pull access denied" }));
        assert_eq!(error, Err(Error::new("pull access denied")));
    }

    #[test]
    fn output_in_frames() {
        let frame = |which: u8, text: &str| {
            let mut data = vec![which, 0, 0, 0];
            data.extend((text.len() as u32).to_be_bytes());
            data.extend(text.bytes());
            data
        };
        let all = [frame(1, "one\n"), frame(2, ""), frame(2, "two\n")].concat();
        let read = |data: &[u8]| {
            let mut out = String::new();
            let mut frames = Frames {
                from: data,
                left: 0,
            };
            frames.read_to_string(&mut out).map(|_| out)
        };
        assert_eq!(read(&all).unwrap(), "one\ntwo\n");
        assert!(read(&all[..all.len() - 1]).is_err());
    }

    #[test]
    fn a_new_one() {
        let new = New {
            image: "nginx:latest".into(),
            ports: vec![Published {
                address: "127.0.0.1".into(),
                outside: 8080,
                inside: 80,
                protocol: "tcp".into(),
            }],
            mounts: vec![("data".into(), "/data".into(), true)],
            restart: "always".into(),
            ..New::default()
        };
        let body = body_of(&new);
        assert_eq!(
            body["HostConfig"]["PortBindings"]["80/tcp"][0],
            json!({ "HostIp": "127.0.0.1", "HostPort": "8080" })
        );
        assert_eq!(body["HostConfig"]["Binds"], json!(["data:/data:ro"]));
        // The one of the image counts.
        assert!(body["Cmd"].is_null());
    }

    #[test]
    fn names_and_versions() {
        assert_eq!(split_tag("a:5000/b/c:2"), ("a:5000/b/c", "2"));
        assert_eq!(split_tag("b"), ("b", "latest"));
        assert_eq!(split_tag("b@sha256:1"), ("b", "sha256:1"));
        assert_eq!(in_path("a.b/c:1?x"), "a.b/c:1%3Fx");
        assert_eq!(numbers("1.41"), Some((1, 41)));
        assert_eq!(
            problem(409, br#"{"message":"name is taken\n"}"#),
            Error::new("name is taken")
        );
        assert_eq!(
            problem(500, b""),
            Error::new("The engine returned error 500.")
        );
    }
}
