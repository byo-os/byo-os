//! Sound, networks, Bluetooth, the battery and the screen's light, as objects for others to show
//! and change. See `HARDWARE.md`.

mod bluetooth;
mod bus;
mod network;
mod power;
mod sound;

use std::collections::{HashMap, HashSet};
use std::io;
use std::time::Duration;

use byo::protocol::Command;
use byo::{Prop, byo_write};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::props::get;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use zbus::Connection;

use bluetooth::Agent;
use bus::{Change, Service, Source};
use network::{Network, Saved};
use power::Backlight;
use sound::Sound;

/// What the main loop waits for
pub enum Input {
    Commands(Vec<Command>),
    End,
    /// Of a service, by its place in [`SERVICES`]
    Bus(usize, Change),
    Saved(String, Saved),
    /// `None` if there is no PipeWire (any more)
    Sound(Option<serde_json::Value>),
}

const NETWORKS: usize = 0;
const BLUETOOTH: usize = 1;
const BATTERY: usize = 2;
const PROFILES: usize = 3;

const SERVICES: [Source; 4] = [
    Source {
        name: network::NAME,
        manager: Some("/org/freedesktop"),
        objects: &[],
    },
    Source {
        name: bluetooth::NAME,
        manager: Some("/"),
        objects: &[],
    },
    power::BATTERY,
    power::PROFILES,
];

/// An object that others see: its type, ID and props
type Shown = (&'static str, String, Vec<Prop>);

struct Hardware {
    out: SharedOut,
    sender: UnboundedSender<Input>,
    /// The system's D-Bus
    connection: Option<Connection>,
    services: [Service; 4],
    saved: HashMap<String, Saved>,
    asked: HashSet<String>,
    sound: Sound,
    backlight: Option<Backlight>,
    agent: Agent,
    /// Numbers for what has an ID that isn't one for us
    numbers: HashMap<String, u32>,
    networks: Vec<Network>,
    shown: Vec<Shown>,
}

impl Hardware {
    fn new(out: SharedOut, sender: UnboundedSender<Input>, connection: Option<Connection>) -> Self {
        Self {
            agent: Agent::new(out.clone()),
            out,
            sender,
            connection,
            services: Default::default(),
            saved: HashMap::new(),
            asked: HashSet::new(),
            sound: Sound::default(),
            backlight: Backlight::find(),
            numbers: HashMap::new(),
            networks: Vec::new(),
            shown: Vec::new(),
        }
    }

    fn id(&mut self, kind: &str, key: &str) -> String {
        let next = self.numbers.len() as u32 + 1;
        let number = self.numbers.entry(format!("{kind}:{key}"));
        format!("{kind}{}", number.or_insert(next))
    }

    fn key(&self, kind: &str, id: &str) -> Option<String> {
        let number: u32 = id.strip_prefix(kind)?.parse().ok()?;
        let mut numbers = self.numbers.iter();
        let (key, _) = numbers.find(|(key, n)| **n == number && key.starts_with(kind))?;
        Some(key[kind.len() + 1..].to_owned())
    }

    /// All there is now
    fn objects(&mut self) -> Vec<Shown> {
        let mut all = self.sound.objects();
        let on = |is_on: bool| is_on.then(|| flag("on"));
        let wifi = &self.services[NETWORKS];
        if network::has_wifi(wifi) {
            let mut props = vec![val("kind", "wifi"), val("name", "Wi-Fi")];
            props.extend(on(network::is_wifi_on(wifi)));
            all.push(("radio", "wifi".to_owned(), props));
        }
        self.networks = network::networks(wifi, &self.saved);
        for network in self.networks.clone() {
            let id = self.id("net", &network.key);
            all.push(("network", id, network.props()));
        }
        let service = &self.services[BLUETOOTH];
        if let Some((_, adapter)) = bluetooth::adapter(service) {
            let mut props = vec![val("kind", "bluetooth"), val("name", "Bluetooth")];
            props.extend(on(bus::is(adapter, "Powered")));
            props.extend(bluetooth::is_scanning(service).then(|| flag("scanning")));
            all.push(("radio", "bluetooth".to_owned(), props));
        }
        for (path, props) in bluetooth::devices(&self.services[BLUETOOTH]) {
            let id = self.id("blue", &path);
            all.push(("bluetooth-device", id, props));
        }
        let battery = power::battery(&self.services[BATTERY]);
        all.extend(battery.map(|props| ("battery", "battery".to_owned(), props)));
        let profile = power::profile(&self.services[PROFILES]);
        all.extend(profile.map(|props| ("power-profile", "profile".to_owned(), props)));
        all.extend(self.backlight.as_ref().map(|light| {
            let props = vec![val("level", light.level.to_string())];
            ("backlight", "backlight".to_owned(), props)
        }));
        all
    }

    /// Tell others what is new.
    fn show(&mut self) {
        let new = self.objects();
        if new == self.shown {
            return;
        }
        self.out.batch(|em| {
            for (kind, id, _) in &self.shown {
                if !new.iter().any(|(_, i, _)| i == id) {
                    em.destroy(kind, id)?;
                }
            }
            for one in new.iter().filter(|one| !self.shown.contains(one)) {
                em.upsert(one.0, &one.1, &one.2)?;
            }
            Ok(())
        });
        self.shown = new;
    }

    /// Returns whether to go on.
    fn input(&mut self, input: Input) -> bool {
        match input {
            Input::End => return false,
            Input::Commands(commands) => commands.into_iter().for_each(|c| self.command(c)),
            Input::Sound(objects) => self.sound.change(objects),
            Input::Saved(path, saved) => drop(self.saved.insert(path, saved)),
            Input::Bus(index, change) => {
                if index == NETWORKS
                    && let Change::Props(path, interface, _) = &change
                    && interface == network::SAVED
                {
                    self.asked.remove(path);
                }
                let had_adapter = bluetooth::adapter(&self.services[BLUETOOTH]).is_some();
                self.services[index].apply(change);
                match index {
                    NETWORKS => self.ask_about_saved(),
                    BLUETOOTH if !had_adapter => self.register(),
                    _ => {}
                }
            }
        }
        true
    }

    /// What is saved doesn't say what it is for by itself.
    fn ask_about_saved(&mut self) {
        let service = &self.services[NETWORKS];
        let paths: HashSet<String> = (service.with(network::SAVED))
            .map(|(path, _)| path.to_owned())
            .collect();
        self.saved.retain(|path, _| paths.contains(path));
        self.asked.retain(|path| paths.contains(path));
        let Some(connection) = &self.connection else {
            return;
        };
        for path in paths {
            if self.asked.insert(path.clone()) {
                let (connection, sender) = (connection.clone(), self.sender.clone());
                tokio::spawn(async move {
                    match network::describe(&connection, &path).await {
                        Ok(saved) => drop(sender.send(Input::Saved(path, saved))),
                        Err(e) => tracing::warn!("can't read {path}: {e}"),
                    }
                });
            }
        }
    }

    fn register(&self) {
        let has_adapter = bluetooth::adapter(&self.services[BLUETOOTH]).is_some();
        if let Some(connection) = self.connection.clone().filter(|_| has_adapter) {
            self.go(self.agent.clone().register(connection));
        }
    }

    /// Do something that only matters if it goes wrong.
    fn go(&self, task: impl Future<Output = zbus::Result<()>> + Send + 'static) {
        tokio::spawn(async move {
            if let Err(e) = task.await {
                tracing::warn!("{e}");
            }
        });
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Event { kind, seq, id, .. } => {
                let kind = kind.as_str();
                self.out
                    .batch(|em| byo_write!(em, !ack {kind} {seq} handled=true));
                let id = id.to_string();
                self.agent.event(kind, id.rsplit(':').next().unwrap_or(&id));
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let target = target.rsplit(':').next().unwrap_or(&target);
                self.request(kind.as_str(), seq, target, props);
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => {
                let target = target.to_string();
                let target = target.rsplit(':').next().unwrap_or(&target);
                self.message(kind.as_str(), target, &props);
            }
            _ => {}
        }
    }

    fn network(&self, id: &str) -> Option<Network> {
        let key = self.key("net", id)?;
        self.networks.iter().find(|n| n.key == key).cloned()
    }

    /// `?connect` is answered once it is known whether that works.
    fn request(&mut self, kind: &str, seq: u64, target: &str, props: Vec<Prop>) {
        let out = self.out.clone();
        let kind = kind.to_owned();
        let answer = move |result: Result<(), String>| {
            let error = result.err().map(|e| val("error", e));
            out.batch(|em| em.response(&kind, seq, error.as_slice()));
        };
        let is_connect = matches!(
            self.shown.iter().find(|(_, id, _)| id == target),
            Some(("network" | "bluetooth-device", ..))
        );
        let connection = self.connection.clone().filter(|_| is_connect);
        let Some(connection) = connection else {
            return answer(Err("unhandled".to_owned()));
        };
        if let Some(network) = self.network(target) {
            tokio::spawn(async move {
                answer(network::connect(connection, network, props).await);
            });
        } else if let Some(path) = self.key("blue", target) {
            let paired = self.services[BLUETOOTH].0.get(&path);
            let paired = paired.and_then(|o| o.get("org.bluez.Device1"));
            let is_paired = paired.is_some_and(|d| bus::is(d, "Paired"));
            tokio::spawn(async move {
                answer(bluetooth::connect(connection, path, is_paired).await);
            });
        } else {
            answer(Err("unhandled".to_owned()));
        }
    }

    fn message(&mut self, kind: &str, target: &str, props: &[Prop]) {
        let level = get(props, "level").and_then(|l| l.parse::<f64>().ok());
        let on = get(props, "on").map(|on| on == "true");
        if let Some(id) = target.strip_prefix("sound") {
            if let (Ok(id), "set") = (id.parse(), kind) {
                self.sound.set(id, props);
            }
            return;
        }
        if let ("set", "backlight", Some(level), Some(light)) =
            (kind, target, level, &mut self.backlight)
        {
            light.set(level, self.connection.clone());
            return;
        }
        let Some(connection) = self.connection.clone() else {
            return;
        };
        let adapter = bluetooth::adapter(&self.services[BLUETOOTH]);
        let adapter = adapter.map(|(path, _)| path.to_owned());
        match (kind, target) {
            ("set", "wifi") => {
                if let Some(on) = on {
                    self.go(async move {
                        let name = network::NAME;
                        bus::set(
                            &connection,
                            name,
                            network::ROOT,
                            name,
                            "WirelessEnabled",
                            on,
                        )
                        .await
                    });
                }
            }
            ("set", "bluetooth") => {
                if let (Some(on), Some(adapter)) = (on, adapter) {
                    self.go(bluetooth::power(connection, adapter, on));
                }
            }
            ("set", "profile") => {
                if let Some(chosen) = get(props, "chosen").map(str::to_owned) {
                    self.go(async move {
                        let (name, path) = (power::PROFILES_NAME, power::PROFILES_PATH);
                        bus::set(&connection, name, path, name, "ActiveProfile", chosen).await
                    });
                }
            }
            ("scan", "wifi") => {
                let devices = network::wifi_devices(&self.services[NETWORKS]);
                self.go(network::scan(connection, devices));
            }
            ("scan", "bluetooth") if !bluetooth::is_scanning(&self.services[BLUETOOTH]) => {
                if let Some(adapter) = adapter {
                    self.go(bluetooth::scan(connection, adapter));
                }
            }
            ("disconnect" | "forget", target) => {
                let is_over = kind == "forget";
                if let Some(network) = self.network(target) {
                    match is_over {
                        true => self.go(network::forget(connection, network)),
                        false => self.go(network::disconnect(connection, network)),
                    }
                } else if let Some(path) = self.key("blue", target) {
                    match (is_over, adapter) {
                        (true, Some(adapter)) => {
                            self.go(bluetooth::forget(connection, adapter, path));
                        }
                        _ => self.go(bluetooth::disconnect(connection, path)),
                    }
                }
            }
            _ => {}
        }
    }
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, mut inputs) = unbounded_channel();
    let commands = sender.clone();
    std::thread::spawn(move || {
        byo_kit::input::read(|all| drop(commands.send(Input::Commands(all))));
        let _ = commands.send(Input::End);
    });
    let sounds = sender.clone();
    std::thread::spawn(move || sound::listen(&sounds));

    let connection = match Connection::system().await {
        Ok(connection) => Some(connection),
        Err(e) => {
            tracing::info!("there is no D-Bus of the system: {e}");
            None
        }
    };
    if let Some(connection) = &connection {
        for (index, source) in SERVICES.into_iter().enumerate() {
            let following = bus::follow(connection.clone(), source, index, sender.clone());
            tokio::spawn(async move {
                if let Err(e) = following.await {
                    tracing::warn!("can't listen to {}: {e}", source.name);
                }
            });
        }
    }

    let mut hardware = Hardware::new(SharedOut::new(io::stdout()), sender, connection);
    hardware.show();
    let mut often = tokio::time::interval(Duration::from_secs(5));
    loop {
        tokio::select! {
            input = inputs.recv() => {
                let Some(input) = input else {
                    return;
                };
                if !hardware.input(input) {
                    return;
                }
                while let Ok(input) = inputs.try_recv() {
                    if !hardware.input(input) {
                        return;
                    }
                }
            }
            // The firmware changes it by itself, too, and doesn't tell anyone.
            _ = often.tick() => {
                if let Some(light) = &mut hardware.backlight {
                    light.update();
                }
            }
        }
        hardware.show();
    }
}
